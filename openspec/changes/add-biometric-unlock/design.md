## Context

Motivation and the reproduced failures are in proposal.md. What shapes the approach:

- `AppVault` (desktop) keeps the **passphrase** in memory, not a key: each save uses
  a fresh salt, and `merge_incoming` opens blobs sealed under the browser's salt.
- `ExtensionVaultService` keeps only the **derived key**. Its salt is stable across
  saves and changes only with the passphrase.
- `change_passphrase` sets the in-memory passphrase before saving. `mutate` clones
  the document and passphrase, releases the lock, then spends about a second in
  PBKDF2 before writing, so two writers can finish out of order.
- `keyring = "3"` has no default backend. Without a platform feature it compiles its
  mock store, where every `Entry` starts empty. `TauriVaultService.unlock` always
  passes `remember: true`.
- `options-view.tsx` calls `ExtensionVaultService.create()` with no repo, which is
  always the `sync` area. The popup uses `createVaultService()`.
- The desktop already answers a mismatched merge with `422`; `syncOnce` folds it into
  `"error"`, which nobody sees.
- The macOS build has no Developer ID signature.

Probe run for this design (macOS 15, ad-hoc signed binary, no entitlements): a
CryptoKit Secure Enclave key with `.biometryCurrentSet` was created, reloaded from
its data blob, and refused use without a fingerprint. The successful-fingerprint
path was not exercised.

Passkey spike (task 1.2, Chrome 159, macOS, built extension in a temporary profile):

- With a virtual authenticator, the whole flow passed through the real pages: a
  wrong passphrase is refused, enrolling works, the popup unlocks, and a passphrase
  change turns it off. The RP ID defaults to `chrome-extension://<id>`.
- With the real system prompt open, the popup stayed alive (a control popup closed
  on focus loss). So the popup is the surface; no separate window is needed.
- Not tried: a real fingerprint, a FIDO2 key, Windows, and Firefox.

## Goals / Non-Goals

**Goals:**

- One writer at a time on the desktop vault, so a passphrase change is atomic.
- Quick unlock that is cryptographically tied to the authenticator.
- Optional port members, so a host without support simply omits them.

**Non-Goals:**

- Changing the vault format or adding key slots to it. Quick unlock is device state.
- Desktop FIDO2 or Windows Hello. Each needs its own native integration.
- Rolling back the in-memory document when an ordinary edit fails to save. It is an
  existing, separate flaw.

## Decisions

**Desktop writes are serialized by one writer mutex.** Every path that reads,
changes and saves (`mutate`, `import_blob`, `merge_incoming`, `replace_sealed`,
`change_passphrase`, `delete_vault`) holds it from the read to the commit. `inner`
is still released during PBKDF2, so codes keep rendering. *Alternative:* hold
`inner` throughout; rejected because the list would freeze for a second per save.

**Passphrase change order on desktop:** check current → seal and save the file →
swap the in-memory passphrase → update the keyring entry if remembering is on →
re-wrap for Touch ID if enrolled. The file is the commit point. A crash right after
it leaves stale device secrets, which fail to open the vault and are then removed.
The revision marker is written before the vault, not after: otherwise a marker that
could not be written reported a failed change when the file was already replaced.

**Platform keyring features, with an injected store in tests.** Use `apple-native`,
`windows-native`, and on Linux `async-secret-service` + `async-io` + `crypto-rust`,
which avoids a libdbus build dependency. `AppVault` takes its secret store as a
constructor argument. This is necessary: with a real backend, the existing delete
tests would erase the developer's own keychain entry. *Alternative:* drop the
keyring entirely; rejected because it is the only option on Windows and Linux.

**Remembering defaults to off.** Nobody has a stored passphrase today, so nothing is
lost, and no one's vault starts opening silently after an update.

**Touch ID uses a Secure Enclave key, not a keychain item.** The passphrase is
encrypted to the key's public half (ephemeral ECDH, HKDF-SHA256, AES-GCM) and kept
with the key's device-bound blob in a `0600` file beside `vault.dat`. Encrypting
needs only the public half, so a passphrase change re-wraps without a prompt.
CryptoKit sets the bundle's minimum to macOS 10.15.
*Alternatives:* a biometric keychain item needs an entitlement this unsigned build
cannot have; an `LAContext` check in front of an ordinary keychain item is only an
app-level gate that other code can skip.

**A small Swift file, compiled by `build.rs` on macOS only.** The supported API for
persistent enclave keys without a keychain is CryptoKit, which is Swift-only. It
exposes four C functions: available, enrol, wrap, unwrap. macOS builders already
have `swiftc`. The unwrap runs on the blocking pool, under the existing
`DialogGuard`, because the system prompt takes focus and the popup hides on blur.

**The extension uses the WebAuthn PRF extension.** A signature alone proves presence
but yields no key. PRF gives a stable secret per credential, which through
HKDF-SHA256 becomes an AES-GCM key that encrypts the derived vault key. The record
in `chrome.storage.local` holds the credential id, PRF input, vault salt, nonce and
ciphertext. `userVerification` is `required`, and the RP ID is left to the
extension's own origin, so no host permission is needed. *Alternative:* a stored key
released after a successful assertion; rejected as an app-level gate.

**The extension turns the passkey off when the passphrase changes.** The new key
would need another authenticator prompt to wrap, and that prompt can be cancelled
mid-change. Turning it off is predictable and one step to undo. The stored vault
salt also detects a change made in another browser: a different salt means stale.
There is one record per storage area, since each area can hold its own vault.

**A stale key in the extension is recorded in session storage.** The service worker
usually reads the changed vault first and drops the key, so the popup needs the
reason left for it; `VaultService.passphraseChanged?` carries it to the unlock
screen. In `client` mode a key also goes stale when the desktop re-salts, so there
the extension locks without claiming that the passphrase changed.

**No passkey in `client` mode.** The desktop re-salts on every save, so a wrapped
derived key would go stale after each desktop edit.

**Ports.** `VaultService.quickUnlock?` offers "which method is enabled" and "unlock".
`SettingsBackend.quickUnlock?` offers status, enable(passphrase), disable, and
`SettingsBackend.rememberPassphrase?` offers get/set. Unlocking lives on
`VaultService` because the unlock screen has no settings backend. The change screen
compares the quick-unlock status before and after to tell the user it was turned
off, so `changePassphrase` keeps its signature.

**No automatic prompt.** The popup opens often, sometimes by accident; a system
dialog each time is worse than one click.

## Risks / Trade-offs

- [The WebAuthn prompt may close the extension popup on another OS or browser] → It
  does not in Chrome on macOS (see the spike). If it does elsewhere, run the prompt in
  a small extension window. Behaviour in the specs is the same.
- [WebAuthn reports a lost passkey exactly like a cancelled prompt] → The browser's own
  dialog says that no passkey matches; the app shows no error of its own.
- [PRF support varies by browser, OS and key, Firefox extensions especially] →
  Detect at enrolment, hide or refuse with a clear message.
- [A Keychain item may ask for permission again after each unsigned update] →
  Remembering is opt-in, Touch ID does not use the keychain, and signing fixes it.
- [The extension ID changes between unpacked or throwaway-key builds, which orphans
  the passkey] → The passphrase still works; re-enable.
- [Malware running as the user] → It cannot use the enclave key without a
  fingerprint, but it could read an unlocked app's memory, as it can today.
- [Removing a passkey leaves the credential in the authenticator] → Harmless without
  our record; the UI says it can be deleted in the system's passkey settings.

## Migration Plan

No data migration. Updating changes nothing visible until a setting is turned on.
Rollback: an older version ignores the new files and records, and the passphrase
opens the vault as before.
