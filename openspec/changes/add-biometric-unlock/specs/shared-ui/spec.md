## ADDED Requirements

### Requirement: Quick unlock on the unlock screen

The unlock screen SHALL show a quick-unlock button, named for the host's method,
only when the host reports it enabled. The passphrase field SHALL stay present.
The system prompt SHALL appear only after the user activates the button.

#### Scenario: Enabled

- **WHEN** the host reports quick unlock enabled
- **THEN** the button and the passphrase field are both shown, and no prompt opens by itself

#### Scenario: Not offered

- **WHEN** the host has no quick unlock or it is off
- **THEN** the unlock screen looks as it does today

### Requirement: Unlock settings

Settings SHALL render a quick-unlock row and a remember-passphrase row, each only
for a host that supplies it. Turning quick unlock on SHALL ask for the current
passphrase. A failed change SHALL show the error and the true state of the setting.

#### Scenario: Wrong passphrase while enabling

- **WHEN** quick unlock is turned on with a wrong passphrase
- **THEN** the error is shown and the setting stays off

#### Scenario: Host without either

- **WHEN** the host supplies neither operation
- **THEN** neither row is rendered
