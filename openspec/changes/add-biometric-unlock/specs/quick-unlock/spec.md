## Purpose

Opening a vault on a device the user has enrolled, with a fingerprint, passkey or
security key instead of typing the passphrase, without weakening the passphrase
as the vault's root of trust.

## ADDED Requirements

### Requirement: Quick unlock is opt-in and authorized by the passphrase

Quick unlock SHALL be off until the user enables it on that device. Enabling it
SHALL require the vault's current passphrase and a successful check with the
authenticator. A wrong passphrase or a cancelled check SHALL enable nothing.

#### Scenario: Enabling

- **WHEN** the user enters the current passphrase and completes the authenticator check
- **THEN** quick unlock is enabled on this device only

#### Scenario: Cancelling the check

- **WHEN** the user cancels the authenticator prompt while enabling
- **THEN** quick unlock stays off and nothing is stored

### Requirement: The stored secret needs the authenticator to open

The secret kept for quick unlock SHALL be encrypted so that recovering it needs
the enrolled authenticator and user verification. It SHALL NOT be stored in the
clear, synced, exported, or sent over the bridge.

#### Scenario: Copying the app's files

- **WHEN** the app's stored data is copied to another machine
- **THEN** the quick-unlock data cannot open the vault there, and the passphrase still can

### Requirement: The passphrase always works

The unlock screen SHALL accept the passphrase whenever quick unlock is enabled. A
cancelled, failed or unavailable authenticator SHALL leave the vault locked and
usable by passphrase, and a cancellation SHALL NOT be shown as an error.

#### Scenario: Cancelled prompt

- **WHEN** the user dismisses the authenticator prompt
- **THEN** the unlock screen stays open with the passphrase field and no error

#### Scenario: Authenticator gone

- **WHEN** the enrolled fingerprints changed or the security key was lost
- **THEN** the app, or the browser's own prompt, says it cannot be used, and the passphrase still unlocks the vault

### Requirement: Quick unlock never outlives its passphrase

After the passphrase changes, quick unlock on this device SHALL either open the
vault under the new passphrase or be turned off, and the user SHALL be told if it
was turned off. A stored secret that no longer opens the vault SHALL be removed.

#### Scenario: Passphrase changed on another device

- **WHEN** quick unlock succeeds but its secret no longer opens the vault
- **THEN** the vault stays locked, quick unlock is turned off, and the user is asked for the passphrase

### Requirement: Locking keeps enrolment; deleting and disabling remove it

Manual and automatic locking SHALL keep quick unlock enabled. Disabling it, or
deleting the vault, SHALL remove the stored secret.

#### Scenario: After auto-lock

- **WHEN** the vault auto-locks
- **THEN** quick unlock is offered on the unlock screen

#### Scenario: After deleting the vault

- **WHEN** the vault is deleted and a new one is created
- **THEN** quick unlock is off for the new vault

### Requirement: Sensitive actions still need the passphrase

Changing the passphrase and deleting the vault SHALL require typing the current
passphrase, even when the vault was opened with quick unlock.

#### Scenario: Deleting after a fingerprint unlock

- **WHEN** a vault opened by fingerprint is about to be deleted
- **THEN** the current passphrase is required
