## MODIFIED Requirements

### Requirement: Keyring-cached passphrase

The desktop SHALL offer a setting, off by default, to remember the passphrase in
the OS keyring (macOS Keychain, Windows Credential Manager, Secret Service on
Linux). While it is on, the app SHALL unlock silently on launch. While it is off,
no passphrase SHALL be stored. A stored passphrase SHALL survive a relaunch; if
the keyring is unavailable, turning the setting on SHALL fail with an error
rather than appear to work. Locking SHALL forget the stored passphrase, and the
next unlock by passphrase SHALL store it again while the setting is on.

#### Scenario: First launch

- **WHEN** no passphrase is in the keyring
- **THEN** `try_auto_unlock` reports that it did not unlock and the UI shows setup or unlock

#### Scenario: Later launches

- **WHEN** the user turned remembering on and relaunches without locking
- **THEN** the app unlocks without prompting

#### Scenario: Setting never touched

- **WHEN** a user who never turned remembering on updates and relaunches the app
- **THEN** the app asks for the passphrase and the keyring holds no entry

#### Scenario: No keyring service

- **WHEN** the user turns remembering on and the OS offers no working keyring
- **THEN** an error is shown and the setting stays off

#### Scenario: Stored passphrase is stale

- **WHEN** the stored passphrase does not open the vault at launch
- **THEN** it is removed and the unlock screen is shown

## ADDED Requirements

### Requirement: Changing the desktop passphrase is all-or-nothing

Changing the passphrase SHALL check the current one, persist the vault under the
new one, and only then treat the new one as current. If persisting fails, the old
passphrase SHALL remain the only valid one, in memory and on disk. No edit, import
or bridge write running at the same time SHALL leave the vault sealed under the
old passphrase after the change succeeds, or be lost.

#### Scenario: Successful change

- **WHEN** the passphrase is changed and the app is relaunched
- **THEN** the new passphrase opens the vault with every account, and the old one is rejected

#### Scenario: The save fails

- **WHEN** the vault cannot be written during a change
- **THEN** an error is shown, a retry with the old passphrase is accepted, and later edits stay under the old passphrase

#### Scenario: Edit during a change

- **WHEN** an account is added while the passphrase is being changed
- **THEN** the saved vault opens with the new passphrase and contains the added account

#### Scenario: Remembering is off

- **WHEN** the passphrase is changed while remembering is off
- **THEN** nothing is written to the keyring

### Requirement: Touch ID unlock on macOS

On a Mac with usable Touch ID, the desktop SHALL offer quick unlock by
fingerprint, enforced by the Secure Enclave and not only by a prompt in the app.
Changing the set of enrolled fingerprints SHALL invalidate it. Elsewhere it SHALL
NOT be offered. The passphrase SHALL never reach the webview. Turning Touch ID on
SHALL turn remembering off and remove the keyring entry, and turning remembering
on SHALL turn Touch ID off.

#### Scenario: Unlocking by fingerprint

- **WHEN** the user picks Touch ID on the unlock screen and the fingerprint matches
- **THEN** the vault opens, and the popup has not hidden behind the system prompt

#### Scenario: Passphrase changed in the app

- **WHEN** the passphrase is changed while Touch ID is on
- **THEN** Touch ID opens the vault under the new passphrase without enrolling again

#### Scenario: No silent unlock beside Touch ID

- **WHEN** Touch ID is turned on while remembering is on
- **THEN** the next launch shows the unlock screen instead of opening silently

#### Scenario: Unsupported machine

- **WHEN** the app runs on Windows, Linux, or a Mac without usable Touch ID
- **THEN** no Touch ID setting or button is shown
