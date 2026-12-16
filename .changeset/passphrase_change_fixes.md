---
default: patch
---

# Changing your passphrase is reliable

- If the desktop app can't save the vault, your old passphrase stays in force
  instead of being rejected.
- The extension's settings now change, export and import the vault you are
  using, also when it is kept in this browser only or in the desktop app.
- If you change the passphrase in another browser, the extension asks for the
  new one instead of failing to decrypt.
- If the extension and the desktop app have different passphrases, the Sync
  settings say so. Change one of them so both are the same.
