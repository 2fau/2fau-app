# Architecture

## Layout

```
crates/
  twofau-core/          pure Rust — no I/O, no clock, no RNG
    otp.rs              RFC 4226/6238 HOTP + TOTP
    base32.rs           RFC 4648 base32 (no padding, lenient input)
    otpauth.rs          otpauth:// URI  ->  ParsedOtp
    model.rs            Account, StoredAccount, Tombstone, VaultDocument, ParsedOtp,
                        OtpType, OtpAlgorithm   (+ ts-rs exports to packages/core-wasm/bindings)
    vault.rs            PBKDF2 -> AES-256-GCM seal/open of the whole vault
    merge.rs            newest-wins merge with tombstones
    store.rs            VaultStore trait, InMemoryVaultStore, FileVaultStore (non-wasm)
    error.rs            OtpError / VaultError
  twofau-wasm/          wasm-bindgen wrapper; the ONLY crate with getrandom + uuid v4

packages/
  core-wasm/            wasm-pack output (pkg/), ts-rs bindings/, typed index.ts, smoke test
  ui/                   shared React UI (see below)

apps/
  twofau-app/           Tauri 2 desktop app
    src/                thin frontend: bootstrap, TauriVaultService, styles
    src-tauri/          Rust shell: tray, popup window, commands, AppVault
```

## Data flow

```
React component
  └─ useVault()                     packages/ui/src/state/vault-provider.tsx
       └─ VaultService (port)       packages/ui/src/core/vault-service.ts
            ├─ MockVaultService     in-memory, for Storybook + tests
            ├─ TauriVaultService    apps/twofau-app/src/tauri-vault-service.ts  -> invoke()
            └─ (planned) extension  chrome.storage + WASM, and an HTTP client for sync
```

`VaultProvider` owns the account list and re-derives codes once per second from a shared
`useNow()` tick, so N rows cause one timer, not N.

On the desktop side, `invoke()` lands in `src-tauri/src/lib.rs` commands, which delegate to
`AppVault` (`src-tauri/src/vault.rs`). `AppVault` holds the decrypted `VaultDocument` in
memory behind a lock, computes codes with `twofau-core`, and re-seals the whole blob to disk
on every mutation.

## Vault format & crypto

```
b"2FAU" | version:u8 | kdf_id:u8 | salt[16] | nonce[12] | AES-256-GCM ciphertext
^-------------------- 6-byte header, bound as AEAD associated data --------------^
```

- KDF: PBKDF2-HMAC-SHA256, 600 000 iterations, `kdf_id = 1`. The id is versioned so a
  future Argon2id can be added without breaking existing vaults.
- Cipher: AES-256-GCM. Key material is `Zeroize`d on drop.
- The plaintext is a JSON `VaultDocument` (accounts + tombstones + revision metadata).
- `salt` and `nonce` are supplied by the caller — the core never generates them.

Rationale for PBKDF2 over Argon2: available everywhere including WASM without threads, and
identical behaviour across the three desktop OSes and the browser.

## Passphrase & unlock

The Swift app used a Secure Enclave key and unlocked silently. Cross-platform has no such
primitive, so the vault is passphrase-derived, and the passphrase always opens it:

- **First run** → `SetupView` (create passphrase, confirm).
- **Later runs** → `UnlockView`, unless the user turned on one of the options below.

Changing the passphrase is all-or-nothing. On the desktop the saved file is the commit
point: the in-memory passphrase and the device secrets follow it. `AppVault.writer`
serializes every read-change-save path, because key derivation takes about a second and
runs without holding `inner`; a new write path must take it first.

### Device secrets

Opt-in, off by default, never synced or exported, and removed with the vault. None of them
changes the vault format. `device.rs` puts the desktop ones behind traits, so tests never
touch the real keychain (`Device::in_memory()`).

| Host | What is kept | Where | Opens with |
| --- | --- | --- | --- |
| Desktop, "Remember Passphrase" | the passphrase | OS keyring (`dev.artkost.2fau` / `vault-passphrase`); the setting is the file `remember-passphrase` | nothing: `try_auto_unlock()` is silent |
| Desktop on macOS, Touch ID | the passphrase, encrypted to a Secure Enclave key | `quick-unlock.json` beside `vault.dat`, mode `0600` | a fingerprint enrolled when it was turned on |
| Extension, passkey | the derived key, encrypted by a WebAuthn PRF secret | `passkey.<area>` in `chrome.storage.local` | the passkey plus user verification |

- `keyring` needs a platform feature per OS. Without one it compiles its mock store, which
  accepts a passphrase and forgets it. `set_remember_passphrase` reads back to catch that.
- Touch ID is enforced by the Secure Enclave, not by an app-level check. CryptoKit is
  Swift-only, so `build.rs` compiles `touch_id.swift` on macOS. No entitlement is needed.
- Remembering and Touch ID exclude each other: a silent unlock would defeat the fingerprint.
- After a passphrase change the desktop re-wraps for Touch ID without a prompt. The
  extension turns the passkey off, because re-wrapping needs a prompt that can be cancelled.
- The extension has no passkey in `client` mode: the desktop re-salts on every save, so a
  wrapped derived key would go stale after each desktop edit.

### A stale key in the extension

A passphrase change in another browser leaves this one with a key that no longer opens the
vault. `ExtensionVaultService` drops it on the first failed read and records why in session
storage, because the service worker usually notices before the popup opens. In `client` mode
the same failure only means the desktop re-salted, so it locks without blaming a change.

## Merge (for sync, SP5)

`merge.rs` is newest-wins per account id, with tombstones beating a same-timestamp edit so a
delete is never resurrected by a stale device. Tombstones are pruned past a retention
window. This mirrors the Swift `VaultMerge` semantics exactly, so the two implementations
can interoperate.

## Desktop shell specifics

- macOS: `ActivationPolicy::Accessory` (no Dock icon), `macOSPrivateApi` for transparency.
- The popup is a borderless, transparent, always-on-top, non-resizable `main` window that
  starts hidden and hides on blur.
- Positioning: `move_window_constrained(Position::TrayCenter)` — `TrayCenter` has the
  per-OS flip (below a top macOS menu bar, above a bottom Windows/Linux taskbar) and the
  `_constrained` variant clamps to the monitor. Do not switch to `TrayBottomCenter`: it
  anchors unconditionally and pushes the popup off-screen on bottom-taskbar systems.
- Height is driven from the frontend via a `ResizeObserver` that resizes the window to the
  content.
- Crash reports: `run()` installs a panic hook first thing; every panic (any thread) is
  written to `<data_dir>/dev.artkost.2fau/crashes/crash-*.json` (newest 10 kept) and shown
  by the shared `CrashDialog` via `SettingsBackend.crashReports`. The report holds the panic
  string verbatim, so never `Debug`/`Display` secret-bearing types (`StoredAccount`, secrets,
  the passphrase) into `panic!`/`expect`/`unwrap` messages.
- Native crashes: `run()` re-launches the binary as `--crash-monitor <socket>` (handled in
  `main()` before Tauri). On a signal/exception the monitor writes `<id>.dmp`, walks it with
  `minidump-processor` and writes a normal `<id>.json`; app frames are named via an anchor
  address the app sends at startup. Dumps can hold memory contents: never upload them.
  x86_64 builds under Rosetta produce empty dumps.

## Type generation

`cargo test -p twofau-core` runs the ts-rs export tests, writing
`packages/core-wasm/bindings/*.ts`. The UI's `core/types.ts` re-exports those, so **Rust is
the single source of truth for shared types** — never hand-edit `bindings/`.

The `export_to` paths are relative to the *crate* (`../../../packages/core-wasm/bindings/`);
getting them wrong once created a bogus `crates/packages/` tree that broke the Cargo
workspace glob. That's why workspace members are listed explicitly.
