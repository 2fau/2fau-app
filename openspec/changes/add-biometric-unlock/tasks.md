## 1. Spikes (stop and revise design.md if either fails)

- [ ] 1.1 On a Mac with Touch ID, confirm a fingerprint releases the Secure Enclave key in the *bundled, ad-hoc signed* app, including after a rebuild. Verify by unwrapping a test string in both builds and recording the result in design.md.
- [ ] 1.2 In Chrome, create and use a PRF passkey from an extension page, with Touch ID and with a FIDO2 key if available, and check whether the popup survives the prompt. Try Firefox too. Verify by recording in design.md the surface to use and which browsers pass.

## 2. Desktop: passphrase change and keyring

- [x] 2.1 Give `AppVault` an injected secret store, with an in-memory one for tests. Verify `cargo test -p twofau-app` passes and no test constructs the OS-backed store.
- [x] 2.2 Add failing tests for a change whose save fails: the old passphrase is still accepted and later edits stay under it. Then save before swapping the in-memory passphrase. Verify the tests fail before the fix and pass after.
- [x] 2.3 Add the writer mutex to every read-change-save path. Verify a test that runs edits and a change concurrently, then reopens with the new passphrase and finds every account.
- [ ] 2.4 Enable the platform keyring features. Verify with an `#[ignore]` test, under a test-only service name, that a value written by one `Entry` is read by another; run it on macOS by hand and confirm Linux and Windows compile in CI.
- [x] 2.5 Replace the hard-coded `remember: true` with a persisted setting, default off, plus get/set commands. Verify tests: off writes nothing on unlock or change, on survives a reopened `AppVault`, a store error leaves it off, a stale entry is removed.

## 3. Shared UI

- [x] 3.1 Add the optional `quickUnlock` and `rememberPassphrase` members to both ports, and quick unlock to `MockVaultService`. Verify `pnpm -r typecheck` passes with the hosts unchanged.
- [x] 3.2 Add the quick-unlock button to `UnlockView`. Verify Vitest cases: shown only when enabled, no automatic prompt, cancel shows no error, failure shows one, passphrase still works.
- [x] 3.3 Add the two settings rows and the enable screen with its passphrase field. Verify Vitest cases: hidden without host support, wrong passphrase leaves it off, a failed toggle shows the true state.
- [x] 3.4 Tell the user on the change-passphrase screen when quick unlock was turned off. Verify a Vitest case for both outcomes.
- [x] 3.5 Add Storybook stories for the unlock screen with quick unlock and for the enable screen. Verify the Storybook build passes.
- [x] 3.6 Wrap new strings in `t()`, re-extract the catalog and add translations. Verify `node scripts/check-i18n.mjs` passes.

## 4. Desktop: Touch ID

- [ ] 4.1 Add the Swift file and compile it from `build.rs` on macOS only. Verify `cargo build` on macOS for the release target, and that Linux and Windows CI builds are unaffected.
- [x] 4.2 Add enrol, unlock and disable to `AppVault` behind a trait with a fake for tests, storing the wrapped passphrase in a `0600` file. Verify tests: wrong passphrase enrols nothing, lock keeps it, delete and disable remove it, a stale secret is removed, file mode is `0600`.
- [x] 4.3 Re-wrap on passphrase change, and make Touch ID and remembering exclude each other. Verify tests for both, including that the keyring entry is gone after enrolling.
- [x] 4.4 Add the Tauri commands, with unlock on the blocking pool under `DialogGuard`, and wire both ports. Verify `pnpm -r typecheck`, and that no command returns the passphrase.

## 5. Extension

- [x] 5.1 Make the options page build its service through `createVaultService()`. Verify Vitest cases: changing the passphrase works in the `local` area, and in `client` mode reaches the bridge and leaves a local vault untouched.
- [x] 5.2 Treat a key that no longer opens the vault as locked, with its own message. Verify a Vitest case where another browser changed the passphrase: the key is dropped and `isLocked()` is true.
- [x] 5.3 Return a distinct mismatch outcome from `syncOnce` on `422`, store it, and show it in the Sync screen. Verify Vitest cases: set on `422`, cleared on success, not set when the desktop is offline or locked.
- [x] 5.4 Add the passkey module: enrol, unlock, disable, over a fakeable `navigator.credentials`. Verify Vitest cases: round trip, no PRF result enrols nothing, cancel changes nothing, `local` holds no usable key and `sync` holds nothing.
- [x] 5.5 Wire it into both ports, omitted in `client` mode and where unsupported, using the surface from 1.2. Turn it off on passphrase change, vault deletion and salt mismatch. Verify a Vitest case for each.

## 6. Docs and release

- [x] 6.1 Update `docs/ARCHITECTURE.md` (unlock section, keyring, new device secrets) and `apps/twofau-extension/MANUAL-CHECKS.md`. Verify they match the final behaviour.
- [x] 6.2 Update the site's security copy on what a device may store, in every locale. Verify `node scripts/check-i18n.mjs` and the site build pass.
- [x] 6.3 Add a `minor` changeset for quick unlock, the passphrase fixes, and remembering now being an opt-in setting. Verify its format matches the existing change files.

## 7. Verification

- [x] 7.1 Run the full gate: `cargo fmt --check && cargo clippy --all-targets -D warnings && cargo test && pnpm -r test && pnpm -r typecheck`. Verify it passes, listing pre-existing drift separately.
- [ ] 7.2 By hand, desktop on macOS: change the passphrase and relaunch; turn remembering on and relaunch; enable Touch ID, lock, unlock by fingerprint, cancel once, change the passphrase, unlock again. Verify the popup stays open during the prompt.
- [ ] 7.3 By hand, desktop on Windows and Linux: turn remembering on, relaunch, lock. Verify no Touch ID row appears.
- [ ] 7.4 By hand, Chrome: change the passphrase in each storage area and mode; enable a passkey, unlock, cancel, change the passphrase. Verify with a FIDO2 key if available.
- [ ] 7.5 By hand, sync mode: change the passphrase on one side only. Verify the mismatch message appears, then clears once both match.
