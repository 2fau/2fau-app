## MODIFIED Requirements

### Requirement: Session-held derived key and auto-lock

The derived key — not the passphrase — SHALL be held in
`chrome.storage.session`, read per operation by every context that needs it, and
never persisted to `local` or `sync` in usable form. The one permitted persistent
copy is the quick-unlock copy: encrypted by the user's passkey, in
`chrome.storage.local` only. Decrypted accounts SHALL never be persisted. A
`chrome.alarms` auto-lock (default 15 minutes, configurable) SHALL remove the
session key, and any vault operation SHALL reschedule it.

#### Scenario: Service worker restart

- **WHEN** the service worker is torn down and restarted while unlocked
- **THEN** the next operation reads the key from session storage and succeeds without re-deriving it

#### Scenario: Auto-lock fires

- **WHEN** the auto-lock alarm fires
- **THEN** the session key is removed and `isLocked()` reports true

#### Scenario: Inspecting persistent storage

- **WHEN** `chrome.storage.local` and `chrome.storage.sync` are read with quick unlock enabled
- **THEN** `local` holds only an encrypted key and `sync` holds nothing about quick unlock

## ADDED Requirements

### Requirement: Settings act on the active vault

Changing the passphrase, exporting, importing and deleting from the options page
SHALL operate on the vault the popup shows, for every storage area and mode.

#### Scenario: Vault kept on this browser only

- **WHEN** the storage area is `local` and the passphrase is changed in settings
- **THEN** the vault in local storage is re-encrypted and opens only with the new passphrase

#### Scenario: Desktop-vault mode

- **WHEN** the mode is `client` and the passphrase is changed in settings
- **THEN** the desktop's vault is re-encrypted and any vault left in this browser's storage is untouched

### Requirement: A key that no longer opens the vault locks it

When the session key does not open the stored vault because the passphrase was
changed elsewhere, the extension SHALL drop the key and show the unlock screen,
saying the passphrase was changed. It SHALL NOT report itself unlocked.

#### Scenario: Passphrase changed in another browser

- **WHEN** another browser on the same profile changes the passphrase and the popup is opened here
- **THEN** the unlock screen explains the change and accepts the new passphrase

### Requirement: Passkey unlock

The extension SHALL offer quick unlock with a WebAuthn passkey, on the device or
on a FIDO2 security key, when the browser and the chosen authenticator can derive
a secret from it. User verification SHALL be required. Where that is unsupported,
or in `client` mode, it SHALL NOT be offered. It SHALL add no manifest permission.

#### Scenario: Unlocking with a passkey

- **WHEN** the user picks the passkey on the unlock screen and verifies
- **THEN** the vault opens and auto-lock runs as after a passphrase unlock

#### Scenario: Authenticator cannot derive a secret

- **WHEN** the user tries to enrol a security key without that support
- **THEN** quick unlock stays off and the message says this key is not supported

#### Scenario: Passphrase changed in this browser

- **WHEN** the passphrase is changed while passkey unlock is on
- **THEN** passkey unlock is turned off and the screen says to enable it again
