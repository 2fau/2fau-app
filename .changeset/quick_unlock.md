---
default: minor
---

# Unlock without typing your passphrase

You can now open your vault with Touch ID in the Mac app, and with a passkey in
the browser extension: a fingerprint, Windows Hello or a FIDO2 security key,
where your browser supports it. Both are off until you turn them on in
Settings, work only on that device, and leave your passphrase working as before.

**Remember Passphrase** is now a setting in the desktop app, off by default. It
keeps the passphrase in your system keyring and opens the vault when the app
starts. Earlier versions tried to do this every time but never kept it.
