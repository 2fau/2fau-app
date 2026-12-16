# Changelog

## 0.1.3 (2026-12-16)

### Features

- unlock with Touch ID or a passkey, and fix passphrase changes
- unlock with Touch ID or a passkey, and fix passphrase changes

#### Unlock without typing your passphrase

You can now open your vault with Touch ID in the Mac app, and with a passkey in
the browser extension: a fingerprint, Windows Hello or a FIDO2 security key,
where your browser supports it. Both are off until you turn them on in
Settings, work only on that device, and leave your passphrase working as before.

**Remember Passphrase** is now a setting in the desktop app, off by default. It
keeps the passphrase in your system keyring and opens the vault when the app
starts. Earlier versions tried to do this every time but never kept it.

### Fixes

- make time sync reach its providers and time out
- make time sync reach its providers and time out

#### Reliable time sync in the browser extension

The extension now declares access to the two time services it uses,
timeapi.io and worldtimeapi.org, so it can correct codes when your device
clock is wrong. Your browser may ask you to accept this new permission when
the extension updates. If one service hangs, the extension tries the other;
if both fail, it keeps the last known correction.

#### Changing your passphrase is reliable

- If the desktop app can't save the vault, your old passphrase stays in force
  instead of being rejected.
- The extension's settings now change, export and import the vault you are
  using, also when it is kept in this browser only or in the desktop app.
- If you change the passphrase in another browser, the extension asks for the
  new one instead of failing to decrypt.
- If the extension and the desktop app have different passphrases, the Sync
  settings say so. Change one of them so both are the same.

## 0.1.2 (2026-11-26)

### Features

- record crashes and offer a prefilled GitHub issue
- record crashes and offer a prefilled GitHub issue

#### Crash reports

When the desktop app crashes, it now saves a crash report with the stack trace
and shows it on the next launch (or right away, if the app kept running). From
the dialog you can copy the report or open a prefilled GitHub issue to review
and submit yourself; nothing is sent automatically. A crash during network time
sync no longer stops time sync for the rest of the session.

Native crashes (segfaults, illegal instructions, Windows access violations) are
caught too: a small helper process saves a minidump and a readable stack trace,
shown in the same dialog. The minidump stays on your machine; it is never added
to the GitHub issue.

### Fixes

- keep the crash monitor socket in the owner-only crashes dir

## 0.1.1 (2026-10-25)

### Features

- add @twofau/i18n core runtime (English-as-key)
- wire I18nProvider + wrap most shared UI strings
- translate shared UI, add locale setting + selector
- localize extension manifest via generated _locales
- localize the marketing site with routed locales
- machine-translate ui strings for de, es, zh-CN
- machine-translate ui + site for Russian
- introduce language selection
- migrate to openspec release
- add changeset
- migrate to openspec release
- openspec, initial wizard setup
- delete vault
- first-run setup wizard
- first run wizard + delete vault
- impeccable
- improve site
- live app popup demo on the homepage
- translate app, extension and site into all site locales
- improve site 

#### First-run setup wizard

A fresh install now asks where your vault should come from instead of only
offering to create one: start a new vault, import a vault file you exported
elsewhere, or — in the extension — use the vault in the desktop app. Importing
on first run adopts the file, so the passphrase that opens it unlocks this
device too. After creating a vault the desktop app offers to turn on the browser
bridge and show a pairing code.

#### Introduce language support

Now you can select lanugage in Settings

### Fixes

- claude
- fall back to source for empty-string stubs
- translation
- keep the popup open while a native file dialog is up
- link Windows download to setup.exe; build macOS dmg headless
- migrate to openspec

#### Accurate security claims and a mobile layout for the site

The home page now matches the vault the app actually uses (PBKDF2, a 34-byte header) and drops unverified ratings. The site works on phones, every call to action is a real link, and text contrast meets WCAG AA.

## 0.1.0

Initial release baseline.
