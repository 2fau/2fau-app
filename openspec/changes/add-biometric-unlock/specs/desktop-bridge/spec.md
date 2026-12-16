## ADDED Requirements

### Requirement: Passphrase mismatch is reported

In `sync` mode, when the desktop cannot open the browser's vault because the two
passphrases differ, the extension SHALL show that state in its Sync settings and
say that both sides need the same passphrase. Both vaults SHALL stay unchanged,
and the state SHALL clear after the next successful pass. A pass against an absent
or locked desktop SHALL stay silent.

#### Scenario: Passphrase changed on one side

- **WHEN** the passphrase is changed in the browser or on the desktop and a pass runs
- **THEN** the Sync settings show the mismatch and neither vault is modified

#### Scenario: Passphrases match again

- **WHEN** the other side is changed to the same passphrase and a pass succeeds
- **THEN** the message disappears and edits from both sides are merged
