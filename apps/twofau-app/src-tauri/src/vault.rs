//! The desktop vault: decrypts and computes codes entirely in the Rust process.
//! Secrets never cross to the webview — only account metadata and code strings
//! do. The passphrase is kept in memory while unlocked; keeping it on the device
//! is opt-in and goes through [`crate::device`].

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::device::{Device, UnwrapError};
use serde::{Deserialize, Serialize};
use twofau_core::{
    base32_decode, build_otpauth, derive_key, hotp, merge, open_with_passphrase, parse_otpauth,
    salt_of, seal, seal_with_passphrase, steam, totp, Account, FileVaultStore, OtpAlgorithm,
    OtpType, StoredAccount, Tombstone, VaultDocument, VaultError, VaultStore, NONCE_LEN, SALT_LEN,
};
use uuid::Uuid;

/// Fallback vault location if Tauri's app-data dir can't be resolved. Uses the
/// bundle identifier (not the legacy Swift app's `2fau` dir) to avoid collision.
pub fn fallback_vault_path() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("dev.artkost.2fau")
        .join("vault.dat")
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::getrandom(&mut bytes).expect("OS RNG unavailable");
    bytes
}

fn str_err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

struct Unlocked {
    passphrase: String,
    doc: VaultDocument,
}

/// Result of writing an externally-supplied sealed blob under the revision guard.
pub enum ReplaceOutcome {
    Committed { revision: u64 },
    Conflict { revision: u64, blob: Vec<u8> },
}

/// Result of a desktop-mediated merge: the new desktop revision and the merged
/// document re-sealed under the *sender's* salt so they can open it themselves.
#[derive(Debug)]
pub struct MergeResult {
    pub revision: u64,
    pub blob: Vec<u8>,
}

/// The passphrase encrypted to a biometric key. Useless without this device's
/// secure hardware and a biometric check.
#[derive(Serialize, Deserialize)]
struct QuickUnlockRecord {
    key: Vec<u8>,
    wrapped: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickUnlockStatus {
    pub available: bool,
    pub enabled: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum QuickUnlockOutcome {
    Unlocked,
    Cancelled,
    /// The check failed this time; trying again may work.
    Failed,
    /// The key is unusable for good, so quick unlock was turned off.
    Gone,
    /// The passphrase was changed elsewhere, so quick unlock was turned off.
    Stale,
}

/// Write through a fresh temp file, so the content is never readable by others
/// and an interrupted write leaves the old file.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("tmp");
    remove_if_present(&tmp)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&tmp)?.write_all(bytes)?;
    std::fs::rename(&tmp, path)
}

fn remove_if_present(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

pub struct AppVault {
    store: FileVaultStore,
    path: PathBuf,
    rev_path: PathBuf,
    revision: Mutex<u64>,
    inner: Mutex<Option<Unlocked>>,
    /// Held from reading the vault to committing it, so writers can't finish out
    /// of order. Separate from `inner`, which is released during key derivation
    /// so codes keep rendering. Always taken before `inner` and `revision`.
    writer: Mutex<()>,
    device: Device,
    /// Present while the user wants the passphrase kept in the OS keyring.
    remember_path: PathBuf,
    quick_unlock_path: PathBuf,
}

impl AppVault {
    pub fn new(path: PathBuf, device: Device) -> AppVault {
        let rev_path = path.with_extension("rev");
        let remember_path = path.with_file_name("remember-passphrase");
        let quick_unlock_path = path.with_file_name("quick-unlock.json");
        let revision = std::fs::read_to_string(&rev_path)
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        AppVault {
            store: FileVaultStore::new(path.clone()),
            path,
            rev_path,
            revision: Mutex::new(revision),
            inner: Mutex::new(None),
            writer: Mutex::new(()),
            device,
            remember_path,
            quick_unlock_path,
        }
    }

    pub fn revision(&self) -> u64 {
        *self.revision.lock().expect("revision mutex")
    }

    /// The raw sealed blob on disk (ciphertext), or None on first run.
    pub fn sealed_blob(&self) -> Result<Option<Vec<u8>>, String> {
        self.store.load().map_err(str_err)
    }

    pub fn is_locked(&self) -> bool {
        self.inner.lock().expect("vault mutex").is_none()
    }

    /// Whether an encrypted vault file already exists (first-run detection).
    pub fn has_vault(&self) -> bool {
        matches!(self.store.load(), Ok(Some(_)))
    }

    fn writer(&self) -> std::sync::MutexGuard<'_, ()> {
        self.writer.lock().expect("writer mutex")
    }

    pub fn unlock(&self, passphrase: String) -> Result<(), String> {
        if !self.open(&passphrase, true)? {
            return Err(str_err(VaultError::DecryptFailed));
        }
        if self.remembers_passphrase() {
            // Best effort: the vault is open either way.
            let _ = self.remember(&passphrase);
        }
        Ok(())
    }

    /// Decrypt the stored vault into memory. False if `passphrase` doesn't open
    /// it. With no vault yet, `create` starts an empty one under `passphrase`.
    fn open(&self, passphrase: &str, create: bool) -> Result<bool, String> {
        let _writer = self.writer();
        let doc = match self.store.load().map_err(str_err)? {
            Some(blob) => match open_with_passphrase(&blob, passphrase) {
                Ok(doc) => doc,
                Err(VaultError::DecryptFailed) => return Ok(false),
                Err(e) => return Err(str_err(e)),
            },
            None if create => {
                let doc = VaultDocument::default();
                self.seal_and_save(&doc, passphrase)?;
                doc
            }
            None => return Ok(false),
        };
        *self.inner.lock().expect("vault mutex") = Some(Unlocked {
            passphrase: passphrase.to_string(),
            doc,
        });
        Ok(true)
    }

    /// Forget the decrypted vault and the remembered passphrase, so the next
    /// access requires re-entering it. Mirrors the extension's manual lock.
    /// Quick unlock stays enrolled: it can't open anything unattended.
    pub fn lock(&self) {
        *self.inner.lock().expect("vault mutex") = None;
        let _ = self.device.keyring.delete();
    }

    /// Try to unlock silently with the remembered passphrase. One that no longer
    /// opens the vault is removed.
    pub fn try_auto_unlock(&self) -> bool {
        if !self.remembers_passphrase() {
            return false;
        }
        let Some(passphrase) = self.device.keyring.get() else {
            return false;
        };
        let opened = self.open(&passphrase, false);
        if opened == Ok(false) {
            let _ = self.device.keyring.delete();
        }
        opened == Ok(true)
    }

    pub fn remembers_passphrase(&self) -> bool {
        self.remember_path.exists()
    }

    /// Turn remembering on or off. On an error the setting keeps its old value.
    pub fn set_remember_passphrase(&self, on: bool) -> Result<(), String> {
        let _writer = self.writer();
        if !on {
            self.device.keyring.delete()?;
            return remove_if_present(&self.remember_path).map_err(str_err);
        }
        let passphrase = self.current_passphrase()?;
        let turned_on = self.remember(&passphrase).and_then(|()| {
            std::fs::write(&self.remember_path, "").map_err(str_err)?;
            // A silent unlock would make the fingerprint pointless.
            remove_if_present(&self.quick_unlock_path).map_err(str_err)
        });
        if turned_on.is_err() {
            let _ = self.device.keyring.delete();
            let _ = std::fs::remove_file(&self.remember_path);
        }
        turned_on
    }

    fn current_passphrase(&self) -> Result<String, String> {
        let guard = self.inner.lock().expect("vault mutex");
        Ok(guard.as_ref().ok_or("vault is locked")?.passphrase.clone())
    }

    fn remember(&self, passphrase: &str) -> Result<(), String> {
        let keyring = &self.device.keyring;
        keyring.set(passphrase)?;
        // A keyring that accepts a secret and loses it must not look like success.
        if keyring.get().as_deref() != Some(passphrase) {
            return Err("The system keyring did not keep the passphrase.".to_string());
        }
        // `lock` clears `inner` first, so this catches one that ran meanwhile.
        if self.is_locked() {
            keyring.delete()?;
        }
        Ok(())
    }

    fn quick_unlock_record(&self) -> Option<QuickUnlockRecord> {
        let bytes = std::fs::read(&self.quick_unlock_path).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    fn save_quick_unlock(&self, record: &QuickUnlockRecord) -> Result<(), String> {
        let json = serde_json::to_vec(record).map_err(str_err)?;
        write_private(&self.quick_unlock_path, &json).map_err(str_err)
    }

    pub fn quick_unlock_status(&self) -> QuickUnlockStatus {
        let available = self.device.biometrics.available();
        QuickUnlockStatus {
            available,
            enabled: available && self.quick_unlock_record().is_some(),
        }
    }

    /// Enrol this device's biometrics. Prompts once, to prove the key can be
    /// released before anyone relies on it. False if the user cancels.
    pub fn enable_quick_unlock(&self, passphrase: &str, reason: &str) -> Result<bool, String> {
        let check = |current: String| {
            if current == passphrase {
                Ok(())
            } else {
                Err("Wrong passphrase.".to_string())
            }
        };
        check(self.current_passphrase()?)?;

        let biometrics = &self.device.biometrics;
        let key = biometrics.create()?;
        let wrapped = biometrics.wrap(&key, passphrase.as_bytes())?;
        match biometrics.unwrap(&key, &wrapped, reason) {
            Ok(secret) if secret == passphrase.as_bytes() => {}
            Err(UnwrapError::Cancelled) => return Ok(false),
            _ => return Err("The fingerprint check failed. Try again.".to_string()),
        }

        // The passphrase may have changed while the prompt was open.
        let _writer = self.writer();
        check(self.current_passphrase()?)?;
        self.save_quick_unlock(&QuickUnlockRecord { key, wrapped })?;
        let forgotten = self
            .device
            .keyring
            .delete()
            .and_then(|()| remove_if_present(&self.remember_path).map_err(str_err));
        if forgotten.is_err() {
            let _ = std::fs::remove_file(&self.quick_unlock_path);
        }
        forgotten.map(|()| true)
    }

    pub fn disable_quick_unlock(&self) -> Result<(), String> {
        let _writer = self.writer();
        remove_if_present(&self.quick_unlock_path).map_err(str_err)
    }

    /// Blocks on the system prompt, so call it off the main thread.
    pub fn quick_unlock(&self, reason: &str) -> Result<QuickUnlockOutcome, String> {
        let record = self
            .quick_unlock_record()
            .ok_or("Quick unlock is not enabled.")?;
        let secret = self
            .device
            .biometrics
            .unwrap(&record.key, &record.wrapped, reason);
        let passphrase = match secret.map(String::from_utf8) {
            Ok(Ok(passphrase)) => passphrase,
            Err(UnwrapError::Cancelled) => return Ok(QuickUnlockOutcome::Cancelled),
            Err(UnwrapError::Failed) => return Ok(QuickUnlockOutcome::Failed),
            Ok(Err(_)) | Err(UnwrapError::Gone) => {
                self.disable_quick_unlock()?;
                return Ok(QuickUnlockOutcome::Gone);
            }
        };
        if self.open(&passphrase, false)? {
            return Ok(QuickUnlockOutcome::Unlocked);
        }
        self.disable_quick_unlock()?;
        Ok(QuickUnlockOutcome::Stale)
    }

    pub fn list(&self) -> Result<Vec<Account>, String> {
        let guard = self.inner.lock().expect("vault mutex");
        let u = guard.as_ref().ok_or("vault is locked")?;
        Ok(u.doc.entries.iter().map(|e| e.account.clone()).collect())
    }

    /// Up to `limit` accounts for the tray's quick-copy menu: those with an
    /// issuer or label, most-recently-modified first. Empty when locked.
    pub fn recent(&self, limit: usize) -> Vec<Account> {
        let guard = self.inner.lock().expect("vault mutex");
        let Some(u) = guard.as_ref() else {
            return Vec::new();
        };
        let mut entries: Vec<&StoredAccount> = u
            .doc
            .entries
            .iter()
            .filter(|e| !e.account.issuer.is_empty() || !e.account.label.is_empty())
            .collect();
        entries.sort_by_key(|e| std::cmp::Reverse(e.modified_at));
        entries
            .into_iter()
            .take(limit)
            .map(|e| e.account.clone())
            .collect()
    }

    pub fn code(&self, id: &str, unix_ms: u64) -> Result<String, String> {
        let uuid = Uuid::parse_str(id).map_err(str_err)?;
        let guard = self.inner.lock().expect("vault mutex");
        let u = guard.as_ref().ok_or("vault is locked")?;
        let entry = u
            .doc
            .entries
            .iter()
            .find(|e| e.account.id == uuid)
            .ok_or("no such account")?;
        let a = &entry.account;
        Ok(match a.otp_type {
            OtpType::Totp => totp(
                &entry.secret,
                unix_ms / 1000,
                a.period,
                a.digits,
                a.algorithm,
            ),
            OtpType::Hotp => hotp(&entry.secret, a.counter, a.digits, a.algorithm),
            OtpType::Steam => steam(&entry.secret, unix_ms / 1000),
        })
    }

    /// The account's `otpauth://` URI (secret included), for rendering its QR.
    /// The secret never leaves this process except inside the URI the user asked
    /// to reveal. Errors if locked or the id is unknown.
    pub fn secret_uri(&self, id: &str) -> Result<String, String> {
        let uuid = Uuid::parse_str(id).map_err(str_err)?;
        let guard = self.inner.lock().expect("vault mutex");
        let u = guard.as_ref().ok_or("vault is locked")?;
        let entry = u
            .doc
            .entries
            .iter()
            .find(|e| e.account.id == uuid)
            .ok_or("no such account")?;
        Ok(build_otpauth(&entry.account, &entry.secret))
    }

    pub fn add_uri(&self, uri: &str) -> Result<Account, String> {
        let parsed = parse_otpauth(uri).map_err(str_err)?;
        let account = Account {
            id: Uuid::new_v4(),
            issuer: parsed.issuer,
            label: parsed.label,
            otp_type: parsed.otp_type,
            algorithm: parsed.algorithm,
            digits: parsed.digits,
            period: parsed.period,
            counter: parsed.counter,
            color: String::new(),
        };
        let stored = StoredAccount {
            account: account.clone(),
            secret: parsed.secret,
            modified_at: now_ms(),
        };
        self.mutate(|doc| doc.entries.push(stored))?;
        Ok(account)
    }

    pub fn add_manual(
        &self,
        issuer: String,
        label: String,
        secret_base32: String,
        kind: String,
    ) -> Result<Account, String> {
        let secret = base32_decode(&secret_base32).map_err(str_err)?;
        let otp_type = match kind.as_str() {
            "hotp" => OtpType::Hotp,
            "steam" => OtpType::Steam,
            _ => OtpType::Totp,
        };
        let account = Account {
            id: Uuid::new_v4(),
            issuer,
            label,
            otp_type,
            algorithm: OtpAlgorithm::Sha1,
            // Steam codes are 5 alphabet chars; everything else defaults to 6.
            digits: if otp_type == OtpType::Steam { 5 } else { 6 },
            period: 30,
            counter: 0,
            color: String::new(),
        };
        let stored = StoredAccount {
            account: account.clone(),
            secret,
            modified_at: now_ms(),
        };
        self.mutate(|doc| doc.entries.push(stored))?;
        Ok(account)
    }

    pub fn update(&self, account: Account) -> Result<(), String> {
        let ts = now_ms();
        self.mutate(|doc| {
            if let Some(e) = doc.entries.iter_mut().find(|e| e.account.id == account.id) {
                e.account = account;
                e.modified_at = ts;
            }
        })
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let uuid = Uuid::parse_str(id).map_err(str_err)?;
        let ts = now_ms();
        self.mutate(|doc| {
            doc.entries.retain(|e| e.account.id != uuid);
            doc.tombstones.push(Tombstone {
                id: uuid,
                deleted_at: ts,
            });
        })
    }

    /// Reorder entries to match `ids` (top-to-bottom); accounts not named keep
    /// their relative position after the named ones. A stable sort by rank.
    pub fn reorder(&self, ids: &[String]) -> Result<(), String> {
        let rank: std::collections::HashMap<Uuid, usize> = ids
            .iter()
            .enumerate()
            .filter_map(|(i, s)| Uuid::parse_str(s).ok().map(|u| (u, i)))
            .collect();
        self.mutate(|doc| {
            doc.entries
                .sort_by_key(|e| *rank.get(&e.account.id).unwrap_or(&usize::MAX));
        })
    }

    pub fn advance_hotp(&self, id: &str) -> Result<(), String> {
        let uuid = Uuid::parse_str(id).map_err(str_err)?;
        let ts = now_ms();
        self.mutate(|doc| {
            if let Some(e) = doc.entries.iter_mut().find(|e| e.account.id == uuid) {
                e.account.counter += 1;
                e.modified_at = ts;
            }
        })
    }

    /// Re-seal the current vault under its passphrase with a fresh salt/nonce
    /// and hand the ciphertext back for the user to save. Requires unlocking —
    /// the export is the encrypted blob, openable only with the passphrase.
    pub fn export_blob(&self) -> Result<Vec<u8>, String> {
        let guard = self.inner.lock().expect("vault mutex");
        let u = guard.as_ref().ok_or("vault is locked")?;
        let salt = random::<SALT_LEN>();
        let nonce = random::<NONCE_LEN>();
        seal_with_passphrase(&u.doc, &u.passphrase, &salt, &nonce).map_err(str_err)
    }

    /// Open an exported blob with the passphrase it was sealed under (which may
    /// differ from this vault's) and merge its accounts in, re-sealing under the
    /// current passphrase. Returns the resulting account count.
    pub fn import_blob(&self, blob: &[u8], passphrase: &str) -> Result<usize, String> {
        let _writer = self.writer();
        let (merged, pass, count) = {
            let mut guard = self.inner.lock().expect("vault mutex");
            let u = guard.as_mut().ok_or("vault is locked")?;
            let incoming = open_with_passphrase(blob, passphrase)
                .map_err(|_| "Wrong passphrase for the imported file.".to_string())?;
            let merged = merge(&u.doc, &incoming);
            u.doc = merged.clone();
            (merged.clone(), u.passphrase.clone(), merged.entries.len())
        };
        self.seal_and_save(&merged, &pass)?;
        Ok(count)
    }

    /// Adopt an exported blob as *this* device's vault, before one exists. The
    /// file's own bytes are written verbatim, so its salt, nonce and KDF id
    /// carry over and the passphrase that opens the file becomes this device's.
    /// Unlike `import_blob` (which merges into an unlocked vault) this replaces,
    /// so it refuses once a vault is there. Leaves the vault locked: the caller
    /// unlocks through the ordinary path.
    ///
    /// Errors are machine-readable codes — the first-run UI tells "wrong
    /// passphrase" (retry) from "not a vault file" (pick another).
    pub fn adopt_blob(&self, blob: &[u8], passphrase: &str) -> Result<usize, String> {
        let _writer = self.writer();
        if self.has_vault() {
            return Err("vault-exists".to_string());
        }
        let doc = open_with_passphrase(blob, passphrase).map_err(|e| match e {
            VaultError::DecryptFailed => "wrong-passphrase".to_string(),
            _ => "bad-file".to_string(),
        })?;
        let count = doc.entries.len();
        let mut rev = self.revision.lock().expect("revision mutex");
        self.write_blob_locked(&mut rev, blob)?;
        Ok(count)
    }

    /// Destroy this device's vault: the blob, its revision marker, the decrypted
    /// copy in memory, the remembered passphrase and quick unlock, with both
    /// settings back to off. `passphrase` must open the stored blob — being unlocked is not enough — and a wrong one deletes
    /// nothing.
    ///
    /// The device secrets go last on purpose. Interrupted after the file but
    /// before them, the worst state is a secret with no vault, which never opens
    /// anything and is removed when tried; the other order could forget the
    /// passphrase of a vault that still exists.
    pub fn delete_vault(&self, passphrase: &str) -> Result<(), String> {
        let _writer = self.writer();
        let blob = self
            .store
            .load()
            .map_err(str_err)?
            .ok_or("There is no vault to delete.")?;
        open_with_passphrase(&blob, passphrase).map_err(|_| "Wrong passphrase.".to_string())?;

        let mut rev = self.revision.lock().expect("revision mutex");
        std::fs::remove_file(&self.path).map_err(str_err)?;
        // A missing .rev is what a fresh install looks like, so that is fine.
        remove_if_present(&self.rev_path).map_err(str_err)?;
        *rev = 0;
        *self.inner.lock().expect("vault mutex") = None;
        let _ = self.device.keyring.delete();
        let _ = remove_if_present(&self.remember_path);
        remove_if_present(&self.quick_unlock_path).map_err(str_err)
    }

    /// Re-seal the vault under a new passphrase after checking the current one.
    /// The saved file is the commit point: until then the old passphrase stays in
    /// force everywhere. The device's own copies follow it.
    pub fn change_passphrase(&self, current: &str, next: &str) -> Result<(), String> {
        let _writer = self.writer();
        let doc = {
            let guard = self.inner.lock().expect("vault mutex");
            let u = guard.as_ref().ok_or("vault is locked")?;
            if u.passphrase != current {
                return Err("Current passphrase is incorrect.".to_string());
            }
            u.doc.clone()
        };
        self.seal_and_save(&doc, next)?;
        if let Some(u) = self.inner.lock().expect("vault mutex").as_mut() {
            u.passphrase = next.to_string();
        }

        // The change is done, so a failure here only costs the convenience. The
        // UI reads the quick-unlock status again to tell the user.
        if self.remembers_passphrase() && self.remember(next).is_err() {
            let _ = self.device.keyring.delete();
        }
        if let Some(QuickUnlockRecord { key, .. }) = self.quick_unlock_record() {
            let rewrapped = self
                .device
                .biometrics
                .wrap(&key, next.as_bytes())
                .and_then(|wrapped| self.save_quick_unlock(&QuickUnlockRecord { key, wrapped }));
            if rewrapped.is_err() {
                let _ = std::fs::remove_file(&self.quick_unlock_path);
            }
        }
        Ok(())
    }

    // Apply `f` to the in-memory doc, then re-seal and persist under the same
    // passphrase with a fresh random salt + nonce.
    fn mutate<T>(&self, f: impl FnOnce(&mut VaultDocument) -> T) -> Result<T, String> {
        let _writer = self.writer();
        let mut guard = self.inner.lock().expect("vault mutex");
        let u = guard.as_mut().ok_or("vault is locked")?;
        let out = f(&mut u.doc);
        let doc = u.doc.clone();
        let pass = u.passphrase.clone();
        drop(guard);
        self.seal_and_save(&doc, &pass)?;
        Ok(out)
    }

    /// Persist the next revision, then the sealed blob. The single choke point
    /// every write goes through. The blob goes last because saving it commits the
    /// write: a marker left one ahead only costs a sync client a re-read, while
    /// an error after the blob was replaced would report a failure that happened.
    fn write_blob_locked(&self, rev: &mut u64, blob: &[u8]) -> Result<u64, String> {
        if let Some(dir) = self.rev_path.parent() {
            std::fs::create_dir_all(dir).map_err(str_err)?;
        }
        std::fs::write(&self.rev_path, (*rev + 1).to_string()).map_err(str_err)?;
        self.store.save(blob).map_err(str_err)?;
        *rev += 1;
        Ok(*rev)
    }

    fn seal_and_save(&self, doc: &VaultDocument, passphrase: &str) -> Result<(), String> {
        let salt = random::<SALT_LEN>();
        let nonce = random::<NONCE_LEN>();
        let blob = seal_with_passphrase(doc, passphrase, &salt, &nonce).map_err(str_err)?;
        let mut rev = self.revision.lock().expect("revision mutex");
        self.write_blob_locked(&mut rev, &blob)?;
        Ok(())
    }

    /// Write an externally-supplied sealed blob under the revision guard. If the
    /// vault is unlocked, re-open the new blob so the desktop UI reflects it;
    /// if it can't be opened (a genuinely different passphrase), lock the vault
    /// rather than show stale data.
    pub fn replace_sealed(
        &self,
        blob: &[u8],
        base_revision: u64,
    ) -> Result<ReplaceOutcome, String> {
        let _writer = self.writer();
        let mut rev = self.revision.lock().expect("revision mutex");
        if base_revision != *rev {
            let current = self.store.load().map_err(str_err)?.unwrap_or_default();
            return Ok(ReplaceOutcome::Conflict {
                revision: *rev,
                blob: current,
            });
        }
        let new_rev = self.write_blob_locked(&mut rev, blob)?;
        drop(rev);

        let mut guard = self.inner.lock().expect("vault mutex");
        if let Some(u) = guard.as_mut() {
            match open_with_passphrase(blob, &u.passphrase) {
                Ok(doc) => u.doc = doc,
                Err(_) => *guard = None,
            }
        }
        Ok(ReplaceOutcome::Committed { revision: new_rev })
    }

    /// Fold an externally-sealed blob (same passphrase, any salt) into this
    /// vault and return the merged document re-sealed under the sender's salt.
    /// Requires the vault unlocked — only the passphrase can open a foreign salt.
    pub fn merge_incoming(&self, incoming: &[u8]) -> Result<MergeResult, String> {
        let _writer = self.writer();
        let (merged, pass, sender_salt) = {
            let mut guard = self.inner.lock().expect("vault mutex");
            let u = guard.as_mut().ok_or("vault is locked")?;
            let doc_ext = open_with_passphrase(incoming, &u.passphrase)
                .map_err(|_| "passphrase mismatch".to_string())?;
            let merged = merge(&u.doc, &doc_ext);
            u.doc = merged.clone();
            let sender_salt = salt_of(incoming).map_err(str_err)?;
            (merged, u.passphrase.clone(), sender_salt)
        };
        // Persist the merged doc as our own next generation (fresh salt + rev).
        self.seal_and_save(&merged, &pass)?;
        // Re-seal it under the sender's salt so the extension's existing key opens it.
        let key = derive_key(&pass, &sender_salt);
        let nonce = random::<NONCE_LEN>();
        let blob = seal(&merged, &key, &sender_salt, &nonce).map_err(str_err)?;
        Ok(MergeResult {
            revision: self.revision(),
            blob,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::{BiometricKey, SecretStore};
    use std::sync::Arc;
    use tempfile::tempdir;

    const PASS: &str = "correct-horse-battery";

    fn fresh() -> (AppVault, tempfile::TempDir) {
        let dir = tempdir().unwrap();
        let vault = AppVault::new(dir.path().join("vault.dat"), Device::in_memory());
        (vault, dir)
    }

    const ACME: &str = "otpauth://totp/Acme:me?secret=JBSWY3DPEHPK3PXP&issuer=Acme";

    /// Make the next saves fail, on every OS: the store's temp file can't be
    /// written while a directory has its name.
    fn break_saves(dir: &tempfile::TempDir) -> PathBuf {
        let blocker = dir.path().join("vault.tmp");
        std::fs::create_dir(&blocker).unwrap();
        blocker
    }

    fn opens_with(dir: &tempfile::TempDir, passphrase: &str) -> bool {
        AppVault::new(dir.path().join("vault.dat"), Device::in_memory())
            .unlock(passphrase.into())
            .is_ok()
    }

    #[test]
    fn changing_the_passphrase_replaces_the_old_one_and_keeps_accounts() {
        let (vault, dir) = fresh();
        vault.unlock(PASS.into()).unwrap();
        vault.add_uri(ACME).unwrap();
        vault.change_passphrase(PASS, "next-passphrase").unwrap();

        assert!(!opens_with(&dir, PASS));
        let reopened = AppVault::new(dir.path().join("vault.dat"), Device::in_memory());
        reopened.unlock("next-passphrase".into()).unwrap();
        assert_eq!(reopened.list().unwrap().len(), 1);
    }

    #[test]
    fn a_passphrase_change_that_cannot_be_saved_changes_nothing() {
        let (vault, dir) = fresh();
        vault.unlock(PASS.into()).unwrap();
        let blocker = break_saves(&dir);
        assert!(vault.change_passphrase(PASS, "next-passphrase").is_err());
        std::fs::remove_dir(blocker).unwrap();

        // Later edits stay under the old passphrase, which is still accepted.
        vault.add_uri(ACME).unwrap();
        assert!(opens_with(&dir, PASS));
        vault.change_passphrase(PASS, "next-passphrase").unwrap();
        assert!(opens_with(&dir, "next-passphrase"));
    }

    #[test]
    fn an_unwritable_revision_marker_fails_the_change_before_the_vault_is_replaced() {
        let (vault, dir) = fresh();
        vault.unlock(PASS.into()).unwrap();
        let rev = dir.path().join("vault.rev");
        std::fs::remove_file(&rev).unwrap();
        std::fs::create_dir(&rev).unwrap();

        assert!(vault.change_passphrase(PASS, "next-passphrase").is_err());
        assert!(opens_with(&dir, PASS));
    }

    #[test]
    fn edits_racing_a_passphrase_change_are_kept_under_the_new_one() {
        let (vault, dir) = fresh();
        vault.unlock(PASS.into()).unwrap();
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| vault.add_uri(ACME).unwrap());
            }
            s.spawn(|| vault.change_passphrase(PASS, "next-passphrase").unwrap());
            for _ in 0..4 {
                s.spawn(|| vault.add_uri(ACME).unwrap());
            }
        });

        let reopened = AppVault::new(dir.path().join("vault.dat"), Device::in_memory());
        reopened.unlock("next-passphrase".into()).unwrap();
        assert_eq!(reopened.list().unwrap().len(), 8);
    }

    const NEXT: &str = "next-passphrase";

    /// Reopen the same vault file with the same device secrets, as a relaunch does.
    fn relaunch(dir: &tempfile::TempDir, device: &Device) -> AppVault {
        AppVault::new(dir.path().join("vault.dat"), device.clone())
    }

    #[test]
    fn nothing_is_remembered_unless_the_setting_is_on() {
        let (dir, device) = (tempdir().unwrap(), Device::in_memory());
        let vault = relaunch(&dir, &device);
        assert!(!vault.remembers_passphrase(), "off by default");
        vault.unlock(PASS.into()).unwrap();
        vault.change_passphrase(PASS, NEXT).unwrap();
        assert_eq!(device.keyring.get(), None);
        assert!(!relaunch(&dir, &device).try_auto_unlock());
    }

    #[test]
    fn a_remembered_passphrase_survives_a_relaunch_and_follows_a_change() {
        let (dir, device) = (tempdir().unwrap(), Device::in_memory());
        let vault = relaunch(&dir, &device);
        vault.unlock(PASS.into()).unwrap();
        vault.set_remember_passphrase(true).unwrap();
        assert!(relaunch(&dir, &device).try_auto_unlock());
        vault.change_passphrase(PASS, NEXT).unwrap();
        assert!(relaunch(&dir, &device).try_auto_unlock());

        // Locking forgets the passphrase but not the setting.
        vault.lock();
        assert!(!relaunch(&dir, &device).try_auto_unlock());
        vault.unlock(NEXT.into()).unwrap();
        assert!(relaunch(&dir, &device).try_auto_unlock());

        vault.set_remember_passphrase(false).unwrap();
        assert_eq!(device.keyring.get(), None);
        assert!(!relaunch(&dir, &device).remembers_passphrase());
    }

    #[test]
    fn a_stale_remembered_passphrase_is_removed() {
        let (dir, device) = (tempdir().unwrap(), Device::in_memory());
        let vault = relaunch(&dir, &device);
        vault.unlock(PASS.into()).unwrap();
        vault.set_remember_passphrase(true).unwrap();
        device.keyring.set("not-the-passphrase").unwrap();

        let reopened = relaunch(&dir, &device);
        assert!(!reopened.try_auto_unlock());
        assert!(reopened.is_locked());
        assert_eq!(device.keyring.get(), None);
    }

    #[test]
    fn a_remembered_passphrase_never_creates_a_vault() {
        let (dir, device) = (tempdir().unwrap(), Device::in_memory());
        let vault = relaunch(&dir, &device);
        vault.unlock(PASS.into()).unwrap();
        vault.set_remember_passphrase(true).unwrap();
        std::fs::remove_file(dir.path().join("vault.dat")).unwrap();

        let reopened = relaunch(&dir, &device);
        assert!(!reopened.try_auto_unlock());
        assert!(!reopened.has_vault());
    }

    /// What keyring's mock backend does: accept everything, keep nothing.
    struct ForgetfulStore;

    impl SecretStore for ForgetfulStore {
        fn get(&self) -> Option<String> {
            None
        }
        fn set(&self, _secret: &str) -> Result<(), String> {
            Ok(())
        }
        fn delete(&self) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn remembering_stays_off_when_the_keyring_does_not_keep_it() {
        let dir = tempdir().unwrap();
        let device = Device {
            keyring: Arc::new(ForgetfulStore),
            ..Device::in_memory()
        };
        let vault = relaunch(&dir, &device);
        vault.unlock(PASS.into()).unwrap();
        assert!(vault.set_remember_passphrase(true).is_err());
        assert!(!vault.remembers_passphrase());
    }

    /// XORs with the key; `answer` is what the user does at the prompt.
    struct FakeBiometrics {
        answer: Mutex<Result<(), UnwrapError>>,
        wrap_works: std::sync::atomic::AtomicBool,
    }

    impl BiometricKey for FakeBiometrics {
        fn available(&self) -> bool {
            true
        }
        fn create(&self) -> Result<Vec<u8>, String> {
            Ok(b"key".to_vec())
        }
        fn wrap(&self, key: &[u8], secret: &[u8]) -> Result<Vec<u8>, String> {
            if !self.wrap_works.load(std::sync::atomic::Ordering::SeqCst) {
                return Err("wrap failed".into());
            }
            let mix = |(i, b): (usize, &u8)| b ^ key[i % key.len()];
            Ok(secret.iter().enumerate().map(mix).collect())
        }
        fn unwrap(&self, key: &[u8], wrapped: &[u8], _: &str) -> Result<Vec<u8>, UnwrapError> {
            match &*self.answer.lock().unwrap() {
                Ok(()) => Ok(self.wrap(key, wrapped).unwrap()),
                Err(UnwrapError::Cancelled) => Err(UnwrapError::Cancelled),
                Err(UnwrapError::Failed) => Err(UnwrapError::Failed),
                Err(UnwrapError::Gone) => Err(UnwrapError::Gone),
            }
        }
    }

    fn with_biometrics() -> (Device, Arc<FakeBiometrics>) {
        let fake = Arc::new(FakeBiometrics {
            answer: Mutex::new(Ok(())),
            wrap_works: true.into(),
        });
        let device = Device {
            biometrics: fake.clone(),
            ..Device::in_memory()
        };
        (device, fake)
    }

    fn quick_unlock_on(vault: &AppVault) -> bool {
        vault.quick_unlock_status().enabled
    }

    #[test]
    fn quick_unlock_opens_the_vault_after_a_lock_and_a_passphrase_change() {
        let (dir, (device, _)) = (tempdir().unwrap(), with_biometrics());
        let vault = relaunch(&dir, &device);
        vault.unlock(PASS.into()).unwrap();
        assert!(!quick_unlock_on(&vault), "off by default");
        assert_eq!(vault.enable_quick_unlock(PASS, ""), Ok(true));

        vault.lock();
        assert!(quick_unlock_on(&vault));
        assert_eq!(vault.quick_unlock(""), Ok(QuickUnlockOutcome::Unlocked));
        vault.change_passphrase(PASS, NEXT).unwrap();

        let reopened = relaunch(&dir, &device);
        assert_eq!(reopened.quick_unlock(""), Ok(QuickUnlockOutcome::Unlocked));
        assert!(reopened.delete_vault(PASS).is_err(), "still needs typing");
    }

    #[test]
    fn enabling_quick_unlock_needs_the_passphrase_and_the_check() {
        let (dir, (device, fake)) = (tempdir().unwrap(), with_biometrics());
        let vault = relaunch(&dir, &device);
        assert!(vault.enable_quick_unlock(PASS, "").is_err(), "locked");
        vault.unlock(PASS.into()).unwrap();
        assert!(vault.enable_quick_unlock("wrong", "").is_err());
        *fake.answer.lock().unwrap() = Err(UnwrapError::Cancelled);
        assert_eq!(vault.enable_quick_unlock(PASS, ""), Ok(false));
        *fake.answer.lock().unwrap() = Err(UnwrapError::Failed);
        assert!(vault.enable_quick_unlock(PASS, "").is_err());
        assert!(!dir.path().join("quick-unlock.json").exists());
    }

    #[cfg(unix)]
    #[test]
    fn the_quick_unlock_file_is_private_and_holds_no_passphrase() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, (device, _)) = (tempdir().unwrap(), with_biometrics());
        let vault = relaunch(&dir, &device);
        vault.unlock(PASS.into()).unwrap();
        vault.enable_quick_unlock(PASS, "").unwrap();
        let path = dir.path().join("quick-unlock.json");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(!std::fs::read_to_string(&path).unwrap().contains(PASS));
    }

    #[test]
    fn a_failed_check_leaves_the_vault_locked() {
        let (dir, (device, fake)) = (tempdir().unwrap(), with_biometrics());
        let vault = relaunch(&dir, &device);
        vault.unlock(PASS.into()).unwrap();
        vault.enable_quick_unlock(PASS, "").unwrap();
        vault.lock();

        for (answer, outcome, still_on) in [
            (UnwrapError::Cancelled, QuickUnlockOutcome::Cancelled, true),
            (UnwrapError::Failed, QuickUnlockOutcome::Failed, true),
            (UnwrapError::Gone, QuickUnlockOutcome::Gone, false),
        ] {
            *fake.answer.lock().unwrap() = Err(answer);
            assert_eq!(vault.quick_unlock(""), Ok(outcome));
            assert!(vault.is_locked());
            assert_eq!(quick_unlock_on(&vault), still_on);
        }
        vault.unlock(PASS.into()).unwrap();
    }

    #[test]
    fn a_stale_quick_unlock_secret_is_removed() {
        let (dir, (device, _)) = (tempdir().unwrap(), with_biometrics());
        let vault = relaunch(&dir, &device);
        vault.unlock(PASS.into()).unwrap();
        vault.enable_quick_unlock(PASS, "").unwrap();
        // The bridge can replace the vault with one under another passphrase.
        let (other, _other_dir) = fresh();
        other.unlock(NEXT.into()).unwrap();
        let blob = other.export_blob().unwrap();
        vault.replace_sealed(&blob, vault.revision()).unwrap();

        assert_eq!(vault.quick_unlock(""), Ok(QuickUnlockOutcome::Stale));
        assert!(vault.is_locked() && !quick_unlock_on(&vault));
    }

    #[test]
    fn disabling_or_deleting_removes_the_quick_unlock_secret() {
        let (dir, (device, _)) = (tempdir().unwrap(), with_biometrics());
        let vault = relaunch(&dir, &device);
        vault.unlock(PASS.into()).unwrap();
        vault.enable_quick_unlock(PASS, "").unwrap();
        vault.disable_quick_unlock().unwrap();
        assert!(!dir.path().join("quick-unlock.json").exists());

        vault.enable_quick_unlock(PASS, "").unwrap();
        vault.delete_vault(PASS).unwrap();
        assert!(!dir.path().join("quick-unlock.json").exists());
    }

    #[test]
    fn deleting_the_vault_turns_remembering_off() {
        let (dir, device) = (tempdir().unwrap(), Device::in_memory());
        let vault = relaunch(&dir, &device);
        vault.unlock(PASS.into()).unwrap();
        vault.set_remember_passphrase(true).unwrap();
        vault.delete_vault(PASS).unwrap();
        assert_eq!(device.keyring.get(), None);
        assert!(!vault.remembers_passphrase());
    }

    #[test]
    fn quick_unlock_is_turned_off_when_a_change_cannot_re_wrap() {
        let (dir, (device, fake)) = (tempdir().unwrap(), with_biometrics());
        let vault = relaunch(&dir, &device);
        vault.unlock(PASS.into()).unwrap();
        vault.enable_quick_unlock(PASS, "").unwrap();
        fake.wrap_works
            .store(false, std::sync::atomic::Ordering::SeqCst);
        vault.change_passphrase(PASS, NEXT).unwrap();
        assert!(!quick_unlock_on(&vault));
        assert!(opens_with(&dir, NEXT));
    }

    #[test]
    fn quick_unlock_and_remembering_exclude_each_other() {
        let (dir, (device, _)) = (tempdir().unwrap(), with_biometrics());
        let vault = relaunch(&dir, &device);
        vault.unlock(PASS.into()).unwrap();

        vault.set_remember_passphrase(true).unwrap();
        vault.enable_quick_unlock(PASS, "").unwrap();
        assert_eq!(device.keyring.get(), None);
        assert!(!vault.remembers_passphrase());

        vault.set_remember_passphrase(true).unwrap();
        assert!(!quick_unlock_on(&vault));
    }

    #[test]
    fn revision_starts_at_zero_and_bumps_on_each_save() {
        let (vault, _dir) = fresh();
        assert_eq!(vault.revision(), 0);
        vault.unlock(PASS.into()).unwrap(); // creates + saves the empty vault
        assert_eq!(vault.revision(), 1);
        vault
            .add_uri("otpauth://totp/Acme:me?secret=JBSWY3DPEHPK3PXP&issuer=Acme")
            .unwrap();
        assert_eq!(vault.revision(), 2);
    }

    #[test]
    fn recent_is_empty_when_locked_and_lists_accounts_when_unlocked() {
        let (vault, _dir) = fresh();
        assert!(vault.recent(5).is_empty(), "locked vault has no recents");

        vault.unlock(PASS.into()).unwrap();
        vault
            .add_uri("otpauth://totp/Acme:me?secret=JBSWY3DPEHPK3PXP&issuer=Acme")
            .unwrap();
        vault
            .add_uri("otpauth://totp/Beta:you?secret=JBSWY3DPEHPK3PXP&issuer=Beta")
            .unwrap();

        let recent = vault.recent(5);
        assert_eq!(recent.len(), 2);
        let issuers: Vec<_> = recent.iter().map(|a| a.issuer.as_str()).collect();
        assert!(issuers.contains(&"Acme") && issuers.contains(&"Beta"));
    }

    #[test]
    fn recent_caps_at_the_limit() {
        let (vault, _dir) = fresh();
        vault.unlock(PASS.into()).unwrap();
        for i in 0..7 {
            vault
                .add_uri(&format!(
                    "otpauth://totp/I{i}:a?secret=JBSWY3DPEHPK3PXP&issuer=I{i}"
                ))
                .unwrap();
        }
        assert_eq!(vault.recent(5).len(), 5);
    }

    #[test]
    fn revision_survives_reopening_the_vault() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("vault.dat");
        {
            let vault = AppVault::new(path.clone(), Device::in_memory());
            vault.unlock(PASS.into()).unwrap();
            vault
                .add_uri("otpauth://totp/A:b?secret=JBSWY3DPEHPK3PXP")
                .unwrap();
            assert_eq!(vault.revision(), 2);
        }
        let reopened = AppVault::new(path, Device::in_memory());
        assert_eq!(reopened.revision(), 2);
    }

    #[test]
    fn export_then_import_merges_across_passphrases() {
        // Vault A holds two accounts and exports its (encrypted) blob.
        let (a, _da) = fresh();
        a.unlock(PASS.into()).unwrap();
        a.add_uri("otpauth://totp/Acme:me?secret=JBSWY3DPEHPK3PXP&issuer=Acme")
            .unwrap();
        a.add_uri("otpauth://totp/Beta:you?secret=JBSWY3DPEHPK3PXP&issuer=Beta")
            .unwrap();
        let blob = a.export_blob().unwrap();

        // Vault B has a *different* passphrase but imports A's blob under A's.
        let (b, _db) = fresh();
        b.unlock("a-different-passphrase".into()).unwrap();
        let count = b.import_blob(&blob, PASS).unwrap();
        assert_eq!(count, 2);
        assert_eq!(b.list().unwrap().len(), 2);
        // B's own passphrase still opens the merged, re-sealed vault.
        let reopened = AppVault::new(_db.path().join("vault.dat"), Device::in_memory());
        reopened.unlock("a-different-passphrase".into()).unwrap();
        assert_eq!(reopened.list().unwrap().len(), 2);
    }

    #[test]
    fn adopt_takes_over_an_exported_vault_with_its_own_passphrase() {
        let (a, _da) = fresh();
        a.unlock(PASS.into()).unwrap();
        a.add_uri("otpauth://totp/Acme:me?secret=JBSWY3DPEHPK3PXP&issuer=Acme")
            .unwrap();
        a.add_uri("otpauth://totp/Beta:you?secret=JBSWY3DPEHPK3PXP&issuer=Beta")
            .unwrap();
        let blob = a.export_blob().unwrap();

        // A device with no vault of its own adopts the file, then unlocks with
        // the passphrase the file was sealed under.
        let dir = tempdir().unwrap();
        let path = dir.path().join("vault.dat");
        let b = AppVault::new(path.clone(), Device::in_memory());
        assert_eq!(b.adopt_blob(&blob, PASS).unwrap(), 2);
        assert!(b.is_locked(), "adopting does not unlock");
        b.unlock(PASS.into()).unwrap();
        assert_eq!(b.list().unwrap().len(), 2);

        // And it survives a restart under that same passphrase.
        let reopened = AppVault::new(path, Device::in_memory());
        reopened.unlock(PASS.into()).unwrap();
        assert_eq!(reopened.list().unwrap().len(), 2);
    }

    #[test]
    fn adopt_reports_a_wrong_passphrase_apart_from_a_foreign_file() {
        let (a, _da) = fresh();
        a.unlock(PASS.into()).unwrap();
        let blob = a.export_blob().unwrap();

        let dir = tempdir().unwrap();
        let b = AppVault::new(dir.path().join("vault.dat"), Device::in_memory());
        assert_eq!(
            b.adopt_blob(&blob, "not-the-passphrase"),
            Err("wrong-passphrase".into())
        );
        assert_eq!(
            b.adopt_blob(b"not a vault at all", PASS),
            Err("bad-file".into())
        );
        assert!(!b.has_vault(), "a failed adopt writes nothing");
    }

    #[test]
    fn adopt_refuses_once_a_vault_exists() {
        let (a, _da) = fresh();
        a.unlock(PASS.into()).unwrap();
        a.add_uri("otpauth://totp/Acme:me?secret=JBSWY3DPEHPK3PXP&issuer=Acme")
            .unwrap();
        let blob = a.export_blob().unwrap();

        // B already has its own vault: adopting is refused and B is untouched.
        let (b, _db) = fresh();
        b.unlock("a-different-passphrase".into()).unwrap();
        b.add_uri("otpauth://totp/Beta:you?secret=JBSWY3DPEHPK3PXP&issuer=Beta")
            .unwrap();
        assert_eq!(b.adopt_blob(&blob, PASS), Err("vault-exists".into()));
        let accounts = b.list().unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].issuer, "Beta");
    }

    #[test]
    fn delete_removes_the_vault_and_restarts_the_revision() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("vault.dat");
        let vault = AppVault::new(path.clone(), Device::in_memory());
        vault.unlock(PASS.into()).unwrap();
        vault
            .add_uri("otpauth://totp/Acme:me?secret=JBSWY3DPEHPK3PXP&issuer=Acme")
            .unwrap();
        assert!(vault.has_vault());

        vault.delete_vault(PASS).unwrap();
        assert!(!vault.has_vault(), "the blob is gone");
        assert!(vault.is_locked(), "the decrypted copy is dropped");
        assert!(
            !path.with_extension("rev").exists(),
            "the revision marker is gone"
        );
        assert_eq!(vault.revision(), 0);

        // A reopened vault is a first run, and the next vault starts its own
        // revision line rather than resuming the deleted one's.
        let reopened = AppVault::new(path, Device::in_memory());
        assert!(!reopened.has_vault());
        reopened.unlock("a-new-passphrase".into()).unwrap();
        assert_eq!(reopened.revision(), 1);
        assert!(reopened.list().unwrap().is_empty());
    }

    #[test]
    fn delete_refuses_a_wrong_passphrase_and_keeps_everything() {
        let (vault, dir) = fresh();
        vault.unlock(PASS.into()).unwrap();
        vault
            .add_uri("otpauth://totp/Acme:me?secret=JBSWY3DPEHPK3PXP&issuer=Acme")
            .unwrap();
        let revision = vault.revision();

        assert_eq!(
            vault.delete_vault("not-the-passphrase"),
            Err("Wrong passphrase.".into())
        );
        assert!(vault.has_vault());
        assert!(dir.path().join("vault.dat.rev").exists() || dir.path().join("vault.rev").exists());
        assert_eq!(vault.revision(), revision);
        assert_eq!(vault.list().unwrap().len(), 1);
    }

    #[test]
    fn delete_works_from_a_locked_vault() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("vault.dat");
        {
            let vault = AppVault::new(path.clone(), Device::in_memory());
            vault.unlock(PASS.into()).unwrap();
            vault
                .add_uri("otpauth://totp/Acme:me?secret=JBSWY3DPEHPK3PXP&issuer=Acme")
                .unwrap();
        }
        // A fresh handle on the same file: locked, but the passphrase authorizes.
        let locked = AppVault::new(path, Device::in_memory());
        assert!(locked.is_locked());
        assert_eq!(locked.delete_vault("nope"), Err("Wrong passphrase.".into()));
        locked.delete_vault(PASS).unwrap();
        assert!(!locked.has_vault());
    }

    #[test]
    fn delete_reports_when_there_is_no_vault() {
        let (vault, _dir) = fresh();
        assert_eq!(
            vault.delete_vault(PASS),
            Err("There is no vault to delete.".into())
        );
    }

    #[test]
    fn import_rejects_a_wrong_file_passphrase() {
        let (a, _da) = fresh();
        a.unlock(PASS.into()).unwrap();
        a.add_uri("otpauth://totp/Acme:me?secret=JBSWY3DPEHPK3PXP&issuer=Acme")
            .unwrap();
        let blob = a.export_blob().unwrap();

        let (b, _db) = fresh();
        b.unlock(PASS.into()).unwrap();
        assert!(b.import_blob(&blob, "not-the-file-passphrase").is_err());
        assert_eq!(
            b.list().unwrap().len(),
            0,
            "a rejected import changes nothing"
        );
    }

    #[test]
    fn export_requires_an_unlocked_vault() {
        let (vault, _dir) = fresh();
        assert!(vault.export_blob().is_err());
    }

    #[test]
    fn sealed_blob_round_trips_through_replace() {
        let (vault, _dir) = fresh();
        vault.unlock(PASS.into()).unwrap();
        let rev = vault.revision();
        let blob = vault.sealed_blob().unwrap().expect("a vault exists");

        // Re-sealing the same doc under the same passphrase is a valid new blob.
        let outcome = vault.replace_sealed(&blob, rev).unwrap();
        match outcome {
            ReplaceOutcome::Committed { revision } => assert_eq!(revision, rev + 1),
            ReplaceOutcome::Conflict { .. } => panic!("expected commit"),
        }
        assert_eq!(vault.revision(), rev + 1);
    }

    #[test]
    fn replace_with_stale_base_revision_conflicts() {
        let (vault, _dir) = fresh();
        vault.unlock(PASS.into()).unwrap();
        let blob = vault.sealed_blob().unwrap().unwrap();
        let current = vault.revision();

        let outcome = vault.replace_sealed(&blob, current - 1).unwrap();
        match outcome {
            ReplaceOutcome::Conflict {
                revision,
                blob: got,
            } => {
                assert_eq!(revision, current);
                assert_eq!(got, blob);
            }
            ReplaceOutcome::Committed { .. } => panic!("expected conflict"),
        }
        assert_eq!(vault.revision(), current, "a conflict must not bump");
    }

    #[test]
    fn merge_incoming_merges_both_sides_and_replies_under_the_senders_salt() {
        let (desktop, _d) = fresh();
        desktop.unlock(PASS.into()).unwrap();
        let d = desktop
            .add_uri("otpauth://totp/D:d?secret=JBSWY3DPEHPK3PXP")
            .unwrap();

        // A second vault stands in for the extension: same passphrase, its own salt.
        let (ext, _e) = fresh();
        ext.unlock(PASS.into()).unwrap();
        let e = ext
            .add_uri("otpauth://totp/E:e?secret=JBSWY3DPEHPK3PXP")
            .unwrap();
        let ext_blob = ext.sealed_blob().unwrap().unwrap();
        let ext_salt = salt_of(&ext_blob).unwrap();

        let before = desktop.revision();
        let res = desktop.merge_incoming(&ext_blob).unwrap();
        assert!(res.revision > before);

        // The desktop now holds both accounts.
        let ids: Vec<_> = desktop.list().unwrap().into_iter().map(|a| a.id).collect();
        assert!(ids.contains(&d.id) && ids.contains(&e.id));

        // The reply is sealed under the sender's salt (so the extension's key
        // opens it) and carries the merged document.
        assert_eq!(salt_of(&res.blob).unwrap(), ext_salt);
        let doc = open_with_passphrase(&res.blob, PASS).unwrap();
        assert_eq!(doc.entries.len(), 2);
    }

    #[test]
    fn merge_incoming_rejects_a_different_passphrase() {
        let (desktop, _d) = fresh();
        desktop.unlock(PASS.into()).unwrap();
        let (ext, _e) = fresh();
        ext.unlock("a-different-passphrase".into()).unwrap();
        let ext_blob = ext.sealed_blob().unwrap().unwrap();
        let err = desktop.merge_incoming(&ext_blob).unwrap_err();
        assert!(err.contains("passphrase"), "got {err}");
    }

    #[test]
    fn merge_incoming_needs_an_unlocked_vault() {
        let (desktop, _d) = fresh(); // never unlocked
        let (ext, _e) = fresh();
        ext.unlock(PASS.into()).unwrap();
        let ext_blob = ext.sealed_blob().unwrap().unwrap();
        let err = desktop.merge_incoming(&ext_blob).unwrap_err();
        assert!(err.contains("locked"), "got {err}");
    }
}
