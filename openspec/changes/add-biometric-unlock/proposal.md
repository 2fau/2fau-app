## Why

Changing the passphrase works only on the happy path. Off it, people are refused
with a passphrase they know is right, or the wrong vault is targeted. And every
unlock means typing that passphrase again: the desktop's "remembered passphrase"
has never worked, and there is no Touch ID, passkey or security-key option.

What was checked, and what happened:

| Host | Situation | Result today |
| --- | --- | --- |
| Desktop | Normal change | Works: old passphrase rejected, new one accepted |
| Desktop | The save fails (disk full, no permission) | The app keeps the *new* passphrase in memory while the file has the old one. The real passphrase is then "incorrect", and the next edit silently re-encrypts the vault under the new one |
| Desktop | Relaunch after "remember" | Never unlocks. The keyring library is built without an OS backend, so it stores nothing |
| Extension | Vault kept on this browser only (`local` storage) | "There is no vault to re-encrypt." Settings always opens the `sync` vault |
| Extension | Passphrase changed in another browser | Still claims to be unlocked, then fails with "decryption failed" |
| Extension | Sync mode, passphrase changed on one side | Read from code, not run: the desktop answers "passphrase mismatch" and the extension drops it, so sync stops without a word |

## What Changes

**Fix changing the passphrase**

- Desktop: a failed change leaves the old passphrase fully in force, and no
  concurrent edit can write the vault back under the old one.
- Extension: every Settings action (change, export, import, delete) targets the
  vault the popup shows, whichever storage area or mode is selected.
- Extension: a passphrase changed elsewhere returns the app to the unlock screen.
- Sync: a passphrase mismatch is shown in the Sync settings with what to do.

**Make "remember" real, and opt-in**

- The desktop stores the passphrase in the actual OS keyring.
- **Behaviour change:** remembering becomes a setting, **off by default**. Today the
  app asks to remember on every unlock without telling anyone; fixing the storage
  alone would make every desktop vault open silently at launch.

**Unlock without typing the passphrase**

- Desktop on macOS: Touch ID.
- Extension: a passkey through WebAuthn, which covers Touch ID, Windows Hello and
  FIDO2 security keys, where the browser and authenticator support it.
- Both are opt-in, per device, and sit beside the passphrase, never replacing it.
  Changing the passphrase and deleting the vault still require typing it.

**Not included:** Windows Hello and FIDO2 keys in the *desktop* app, biometrics on
Linux, and passkeys for the extension's Desktop-vault (`client`) mode. Windows and
Linux desktop users get the keyring option.

## Secret handling

- The vault format does not change, and exported files stay compatible.
- **New secret at rest:** enabling quick unlock stores an encrypted copy of the
  unlock secret on that device (the passphrase on desktop, the derived key in the
  extension). Opening it needs the Secure Enclave plus a fingerprint, or the
  authenticator plus user verification. It is never synced or exported.
- This relaxes the extension's rule that the derived key is never persisted: an
  encrypted copy may be, in `chrome.storage.local` only.
- No data-loss path is added. If quick unlock breaks, the passphrase still opens
  the vault.

## Capabilities

### New Capabilities

- `quick-unlock`: rules shared by every host for opening a vault without typing the
  passphrase: opt-in, device-bound, always with passphrase fallback, and never
  outliving the passphrase it stands for.

### Modified Capabilities

- `desktop-app`: the keyring passphrase becomes a real, opt-in setting; changing the
  passphrase becomes all-or-nothing; Touch ID unlock on macOS.
- `chrome-extension`: Settings act on the active vault; a stale key locks the vault;
  passkey unlock; the derived key may be persisted only in encrypted form.
- `desktop-bridge`: a passphrase mismatch during sync is reported to the user.
- `shared-ui`: quick unlock on the unlock screen, and its settings rows.

`vault-crypto` needs no delta: blob layout and key derivation are unchanged.

## Impact

- **Desktop** (`apps/twofau-app`): `vault.rs`, new Tauri commands, the keyring
  dependency's features, and a small Swift file compiled in `build.rs` on macOS.
- **Extension** (`apps/twofau-extension`): options page, vault service, sync engine,
  a new passkey module. No new manifest permissions.
- **Shared UI** (`packages/ui`): both ports gain optional members, `VaultService`
  (unlock) and `SettingsBackend` (enable/disable, remember).
- **Core / WASM**: unchanged.
- **Site**: security copy on what is stored on the device.
- **Docs**: `docs/ARCHITECTURE.md`, which says no Secure Enclave path exists.
