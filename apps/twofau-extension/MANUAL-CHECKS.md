# Manual checks

Automated tests cover the vault, storage, and menu construction. These behaviours
involve real Chrome surfaces and cannot be verified headlessly — run them before
calling a change done, and report the actual outcome.

Load: `pnpm --filter @twofau/extension build`, then `chrome://extensions` →
Developer mode → Load unpacked → `apps/twofau-extension/dist`.

- [ ] First run shows "Create a passphrase"; a vault is created.
- [ ] Adding an `otpauth://` URI by paste produces a code that rotates.
- [ ] Reopening the popup keeps the vault unlocked.
- [ ] `chrome.storage.sync.get(console.log)` in the service-worker console shows
      only `vault.manifest` and `v*.chunk.*` — nothing readable.
- [ ] Right-click on a normal page → 2FAU → an account copies its code; the
      badge flashes green.
- [ ] The same works on a `chrome://extensions` tab (offscreen clipboard path).
- [ ] While locked, the submenu holds one disabled "Locked" item.
- [ ] `Ctrl+Shift+U` / `Cmd+Shift+U` opens the popup.
- [ ] Auto-lock: set it to 1 minute in Options, wait, confirm the popup asks for
      the passphrase again.
- [ ] Options: export the vault, change the passphrase, confirm the old one is
      rejected, re-import the exported file with the old passphrase, accounts survive.
- [ ] The same passphrase change with "Sync across my Chrome profile" off, and in
      Desktop-vault mode (the desktop then locks and takes the new passphrase).
- [ ] Passkey: turn on "Unlock with a passkey" in Options with Touch ID or Windows
      Hello, lock, unlock from the popup. The popup stays open during the prompt.
      Cancel once: no error, and the passphrase still works.
- [ ] The same with a FIDO2 security key. One without PRF (hmac-secret) support is
      refused and the setting stays off.
- [ ] Change the passphrase with the passkey on: the screen says quick unlock was
      turned off.
- [ ] Firefox: the passkey row either works or reports that it isn't supported.
- [ ] Two browsers on one profile: change the passphrase in one, open the popup in
      the other. It asks for the new passphrase and says why.
- [ ] Sync mode: change the passphrase on one side only. Within a minute Options →
      Sync says the passphrases differ; it clears after both match.
- [ ] Two browsers signed into the same Chrome profile: add an account in each
      while both are unlocked, confirm both accounts survive (revision guard).
- [ ] QR capture: open a live 2FA enrolment page, open the popup, use the scan
      action, confirm the account is added. (Task 11 spike confirmed the popup
      button carries the `activeTab` grant — 2026-07-23.)
