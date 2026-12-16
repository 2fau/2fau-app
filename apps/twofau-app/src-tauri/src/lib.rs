pub mod bridge;
pub mod crash;
pub mod device;
pub mod native;
pub mod time_sync;
#[cfg(target_os = "macos")]
mod touch_id;
pub mod vault;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use bridge::{BridgeController, BridgeStatus};
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, State, WindowEvent,
};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_positioner::{Position, WindowExt};
use time_sync::TimeSync;
use twofau_core::{Account, ParsedOtp};
use vault::{fallback_vault_path, AppVault, QuickUnlockOutcome, QuickUnlockStatus};

/// Tray menu id for looking it up to rebuild after the vault changes.
const TRAY_ID: &str = "main";
/// How many recent accounts to surface in the tray's quick-copy section.
const TRAY_RECENT: usize = 5;
/// Default global summon accelerator, matching the extension's suggested key.
const DEFAULT_SHORTCUT: &str = "CmdOrCtrl+Shift+U";

/// Filesystem location of the persisted summon accelerator (beside vault.dat).
struct ShortcutPath(std::path::PathBuf);

/// Set while a native dialog (file picker, Touch ID) is open. The popup hides on focus loss
/// (menu-bar behaviour), but a save/open dialog steals focus — without this the
/// window would hide and take the dialog with it, so the export/import silently
/// aborts. The window-event handler skips hiding while this is set.
#[derive(Clone, Default)]
struct DialogOpen(Arc<AtomicBool>);

/// RAII marker: flags a dialog open for its lifetime and clears it on drop, so
/// the flag resets even on an early return or error.
struct DialogGuard(Arc<AtomicBool>);

impl DialogGuard {
    fn new(flag: &DialogOpen) -> Self {
        flag.0.store(true, Ordering::SeqCst);
        Self(flag.0.clone())
    }
}

impl Drop for DialogGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Read the persisted summon accelerator, falling back to the default when the
/// file is missing or empty.
fn read_shortcut(path: &std::path::Path) -> String {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_SHORTCUT.to_string())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Build the tray context menu: Show, then up to `TRAY_RECENT` quick-copy
/// accounts (only while unlocked), then Quit.
fn build_tray_menu<M: Manager<tauri::Wry>>(
    manager: &M,
    vault: &AppVault,
) -> tauri::Result<Menu<tauri::Wry>> {
    let show = MenuItem::with_id(manager, "show", "Show", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(manager, "quit", "Quit", true, None::<&str>)?;

    let menu = Menu::new(manager)?;
    menu.append(&show)?;

    let recent = vault.recent(TRAY_RECENT);
    if !recent.is_empty() {
        menu.append(&PredefinedMenuItem::separator(manager)?)?;
        for a in &recent {
            let title = if a.issuer.is_empty() {
                &a.label
            } else {
                &a.issuer
            };
            let item =
                MenuItem::with_id(manager, format!("otp:{}", a.id), title, true, None::<&str>)?;
            menu.append(&item)?;
        }
    }

    menu.append(&PredefinedMenuItem::separator(manager)?)?;
    menu.append(&quit_item)?;
    Ok(menu)
}

/// Rebuild the tray menu to reflect the current vault. macOS menu mutations must
/// happen on the main thread, so this hops there; it is a no-op if the tray or
/// vault state has gone away.
fn refresh_tray(handle: &AppHandle) {
    let app = handle.clone();
    let _ = handle.run_on_main_thread(move || {
        let vault = app.state::<Arc<AppVault>>().inner().clone();
        if let (Ok(menu), Some(tray)) = (build_tray_menu(&app, &vault), app.tray_by_id(TRAY_ID)) {
            let _ = tray.set_menu(Some(menu));
        }
    });
}

/// Compute an account's current code and put it on the clipboard. Uses the
/// network-corrected time so a wrong machine clock doesn't copy a stale code.
fn copy_code(app: &AppHandle, id: &str) {
    let vault = app.state::<Arc<AppVault>>();
    let offset = app.state::<Arc<TimeSync>>().offset_ms();
    let now = (now_ms() as i64 + offset).max(0) as u64;
    if let Ok(code) = vault.code(id, now) {
        let _ = app.clipboard().write_text(code);
    }
}

#[tauri::command]
fn is_locked(vault: State<Arc<AppVault>>) -> bool {
    vault.is_locked()
}

// Off the main thread: try_auto_unlock derives the key (600k PBKDF2 rounds,
// ~1s), which would otherwise freeze the webview. A JoinError only happens if
// the blocking task panics — treat that as "couldn't unlock".
#[tauri::command]
async fn try_auto_unlock(app: AppHandle, vault: State<'_, Arc<AppVault>>) -> Result<bool, String> {
    let v = vault.inner().clone();
    let ok = tauri::async_runtime::spawn_blocking(move || v.try_auto_unlock())
        .await
        .unwrap_or(false);
    if ok {
        refresh_tray(&app);
    }
    Ok(ok)
}

#[tauri::command]
fn has_vault(vault: State<Arc<AppVault>>) -> bool {
    vault.has_vault()
}

#[tauri::command]
async fn unlock(
    app: AppHandle,
    vault: State<'_, Arc<AppVault>>,
    passphrase: String,
) -> Result<(), String> {
    let v = vault.inner().clone();
    tauri::async_runtime::spawn_blocking(move || v.unlock(passphrase))
        .await
        .map_err(|e| e.to_string())??;
    refresh_tray(&app);
    Ok(())
}

#[tauri::command]
fn lock(app: AppHandle, vault: State<Arc<AppVault>>) {
    vault.lock();
    refresh_tray(&app);
}

#[tauri::command]
fn list_accounts(vault: State<Arc<AppVault>>) -> Result<Vec<Account>, String> {
    vault.list()
}

/// Save the encrypted vault to a file the user picks. Returns false if they
/// cancel the dialog. The blob is sealed with the current passphrase.
// `async` so Tauri runs these off the main thread — the blocking file dialog
// deadlocks the event loop if invoked on it (macOS).
#[tauri::command]
async fn export_vault(
    app: AppHandle,
    vault: State<'_, Arc<AppVault>>,
    dialog_open: State<'_, DialogOpen>,
) -> Result<bool, String> {
    let blob = vault.export_blob()?;
    let _guard = DialogGuard::new(&dialog_open);
    let Some(path) = app
        .dialog()
        .file()
        .set_file_name("2fau-vault.dat")
        .add_filter("2FAU vault", &["dat"])
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = path.into_path().map_err(|e| e.to_string())?;
    std::fs::write(&path, &blob).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Pick an exported vault file and merge it in under `passphrase` (the one the
/// file was sealed with). Returns the resulting account count, or None if the
/// user cancels the file picker.
#[tauri::command]
async fn import_vault(
    app: AppHandle,
    vault: State<'_, Arc<AppVault>>,
    dialog_open: State<'_, DialogOpen>,
    passphrase: String,
) -> Result<Option<usize>, String> {
    let _guard = DialogGuard::new(&dialog_open);
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("2FAU vault", &["dat"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = path.into_path().map_err(|e| e.to_string())?;
    let blob = std::fs::read(&path).map_err(|e| e.to_string())?;
    let count = vault.import_blob(&blob, &passphrase)?;
    refresh_tray(&app);
    Ok(Some(count))
}

/// First run only: adopt a picked vault file as this device's vault, keeping
/// the passphrase it was sealed with. Returns the account count, or None if the
/// user cancels the picker. Errors are the codes `AppVault::adopt_blob` returns,
/// which the setup wizard turns into its own messages.
#[tauri::command]
async fn adopt_vault(
    app: AppHandle,
    vault: State<'_, Arc<AppVault>>,
    dialog_open: State<'_, DialogOpen>,
    passphrase: String,
) -> Result<Option<usize>, String> {
    let _guard = DialogGuard::new(&dialog_open);
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("2FAU vault", &["dat"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = path.into_path().map_err(|e| e.to_string())?;
    let blob = std::fs::read(&path).map_err(|_| "bad-file".to_string())?;
    let count = vault.adopt_blob(&blob, &passphrase)?;
    refresh_tray(&app);
    Ok(Some(count))
}

/// Destroy this device's vault, authorized by the current passphrase. Runs on
/// the blocking pool: verifying the passphrase is a full PBKDF2 derivation.
#[tauri::command]
async fn delete_vault(
    app: AppHandle,
    vault: State<'_, Arc<AppVault>>,
    passphrase: String,
) -> Result<(), String> {
    let v = vault.inner().clone();
    tauri::async_runtime::spawn_blocking(move || v.delete_vault(&passphrase))
        .await
        .map_err(|e| e.to_string())??;
    refresh_tray(&app);
    Ok(())
}

#[tauri::command]
async fn change_passphrase(
    vault: State<'_, Arc<AppVault>>,
    current: String,
    next: String,
) -> Result<(), String> {
    let v = vault.inner().clone();
    tauri::async_runtime::spawn_blocking(move || v.change_passphrase(&current, &next))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_remember_passphrase(vault: State<Arc<AppVault>>) -> bool {
    vault.remembers_passphrase()
}

// Off the main thread: the keyring may show its own permission prompt.
#[tauri::command]
async fn set_remember_passphrase(
    vault: State<'_, Arc<AppVault>>,
    dialog_open: State<'_, DialogOpen>,
    enabled: bool,
) -> Result<(), String> {
    let _guard = DialogGuard::new(&dialog_open);
    let v = vault.inner().clone();
    tauri::async_runtime::spawn_blocking(move || v.set_remember_passphrase(enabled))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn quick_unlock_status(vault: State<Arc<AppVault>>) -> QuickUnlockStatus {
    vault.quick_unlock_status()
}

/// `reason` is the localized text of the system prompt. False if the user
/// cancelled it.
#[tauri::command]
async fn enable_quick_unlock(
    vault: State<'_, Arc<AppVault>>,
    dialog_open: State<'_, DialogOpen>,
    passphrase: String,
    reason: String,
) -> Result<bool, String> {
    let _guard = DialogGuard::new(&dialog_open);
    let v = vault.inner().clone();
    tauri::async_runtime::spawn_blocking(move || v.enable_quick_unlock(&passphrase, &reason))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn disable_quick_unlock(vault: State<Arc<AppVault>>) -> Result<(), String> {
    vault.disable_quick_unlock()
}

// The system prompt takes focus, hence the guard: the popup hides on blur.
#[tauri::command]
async fn quick_unlock(
    app: AppHandle,
    vault: State<'_, Arc<AppVault>>,
    dialog_open: State<'_, DialogOpen>,
    reason: String,
) -> Result<QuickUnlockOutcome, String> {
    let _guard = DialogGuard::new(&dialog_open);
    let v = vault.inner().clone();
    let outcome = tauri::async_runtime::spawn_blocking(move || v.quick_unlock(&reason))
        .await
        .map_err(|e| e.to_string())??;
    refresh_tray(&app);
    Ok(outcome)
}

/// Decode a Google Authenticator `otpauth-migration://` export into accounts.
/// Pure parsing — no vault access, so it works before unlock.
#[tauri::command]
fn parse_migration(uri: String) -> Result<Vec<ParsedOtp>, String> {
    twofau_core::parse_migration(&uri).map_err(|e| e.to_string())
}

#[tauri::command]
fn code(vault: State<Arc<AppVault>>, id: String, unix_ms: u64) -> Result<String, String> {
    vault.code(&id, unix_ms)
}

// Every write below re-seals the vault, which re-derives the key (600k PBKDF2
// rounds, ~1s). Run that on the blocking pool so the webview's main thread
// stays responsive instead of freezing on each save/delete/reorder.
#[tauri::command]
async fn add_uri(
    app: AppHandle,
    vault: State<'_, Arc<AppVault>>,
    uri: String,
) -> Result<Account, String> {
    let v = vault.inner().clone();
    let account = tauri::async_runtime::spawn_blocking(move || v.add_uri(&uri))
        .await
        .map_err(|e| e.to_string())??;
    refresh_tray(&app);
    Ok(account)
}

#[tauri::command]
async fn add_manual(
    app: AppHandle,
    vault: State<'_, Arc<AppVault>>,
    issuer: String,
    label: String,
    secret_base32: String,
    kind: String,
) -> Result<Account, String> {
    let v = vault.inner().clone();
    let account = tauri::async_runtime::spawn_blocking(move || {
        v.add_manual(issuer, label, secret_base32, kind)
    })
    .await
    .map_err(|e| e.to_string())??;
    refresh_tray(&app);
    Ok(account)
}

#[tauri::command]
async fn update_account(
    app: AppHandle,
    vault: State<'_, Arc<AppVault>>,
    account: Account,
) -> Result<(), String> {
    let v = vault.inner().clone();
    tauri::async_runtime::spawn_blocking(move || v.update(account))
        .await
        .map_err(|e| e.to_string())??;
    refresh_tray(&app);
    Ok(())
}

#[tauri::command]
async fn remove_account(
    app: AppHandle,
    vault: State<'_, Arc<AppVault>>,
    id: String,
) -> Result<(), String> {
    let v = vault.inner().clone();
    tauri::async_runtime::spawn_blocking(move || v.remove(&id))
        .await
        .map_err(|e| e.to_string())??;
    refresh_tray(&app);
    Ok(())
}

#[tauri::command]
async fn reorder(
    app: AppHandle,
    vault: State<'_, Arc<AppVault>>,
    ids: Vec<String>,
) -> Result<(), String> {
    let v = vault.inner().clone();
    tauri::async_runtime::spawn_blocking(move || v.reorder(&ids))
        .await
        .map_err(|e| e.to_string())??;
    refresh_tray(&app);
    Ok(())
}

#[tauri::command]
async fn advance_hotp(
    app: AppHandle,
    vault: State<'_, Arc<AppVault>>,
    id: String,
) -> Result<(), String> {
    let v = vault.inner().clone();
    tauri::async_runtime::spawn_blocking(move || v.advance_hotp(&id))
        .await
        .map_err(|e| e.to_string())??;
    refresh_tray(&app);
    Ok(())
}

#[tauri::command]
fn secret_uri(vault: State<Arc<AppVault>>, id: String) -> Result<String, String> {
    vault.secret_uri(&id)
}

/// The webview adds this to its local clock so displayed + copied codes match
/// the network-corrected time the tray uses.
#[tauri::command]
fn time_offset(time: State<Arc<TimeSync>>) -> i64 {
    time.offset_ms()
}

#[tauri::command]
fn bridge_status(bridge: State<BridgeController>) -> BridgeStatus {
    bridge.status()
}

#[tauri::command]
fn bridge_enable(bridge: State<BridgeController>, on: bool, port: u16) -> Result<(), String> {
    bridge.enable(on, port)
}

#[tauri::command]
fn bridge_pairing_code(bridge: State<BridgeController>) -> String {
    bridge.pairing_code()
}

#[tauri::command]
fn bridge_revoke(bridge: State<BridgeController>, id: String) -> Result<(), String> {
    bridge.revoke(&id)
}

#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
fn get_global_shortcut(path: State<ShortcutPath>) -> String {
    read_shortcut(&path.0)
}

/// Re-register the summon shortcut and persist it. On an invalid accelerator or
/// an OS registration failure, restore the previous binding and return the error
/// so the UI can show it and keep the old value.
#[tauri::command]
fn set_global_shortcut(
    app: AppHandle,
    path: State<ShortcutPath>,
    accelerator: String,
) -> Result<(), String> {
    let gs = app.global_shortcut();
    let previous = read_shortcut(&path.0);
    gs.unregister_all().map_err(|e| e.to_string())?;

    let register = |accel: &str| {
        app.global_shortcut()
            .on_shortcut(accel, |app, _shortcut, event| {
                if event.state() == ShortcutState::Pressed {
                    toggle_window(app);
                }
            })
    };

    if let Err(e) = register(accelerator.as_str()) {
        let _ = register(previous.as_str()); // best-effort rollback
        return Err(e.to_string());
    }
    std::fs::write(&path.0, &accelerator).map_err(|e| e.to_string())?;
    Ok(())
}

/// Whether the app is registered to launch on login. Backed by the OS
/// (LaunchAgent on macOS, registry Run key on Windows, autostart .desktop on
/// Linux) via the autostart plugin — the source of truth is the OS, not a file.
#[tauri::command]
fn get_autostart(app: AppHandle) -> Result<bool, String> {
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

/// Register or unregister launch-on-login. Idempotent: the plugin no-ops when
/// the requested state already holds.
#[tauri::command]
fn set_autostart(app: AppHandle, enabled: bool) -> Result<(), String> {
    let manager = app.autolaunch();
    if enabled {
        manager.enable().map_err(|e| e.to_string())
    } else {
        manager.disable().map_err(|e| e.to_string())
    }
}

/// Show the popup anchored at the tray, or hide it if already visible.
fn toggle_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
    } else {
        // TrayCenter flips per-OS: below a top macOS menu-bar tray, above a
        // bottom Windows/Linux taskbar tray. The *constrained* variant also
        // clamps to the monitor so the popup is never cut off at a screen edge.
        let _ = window.move_window_constrained(Position::TrayCenter);
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Newest crash report the user hasn't dismissed, rendered for the dialog.
#[tauri::command]
fn crash_pending() -> Option<crash::CrashView> {
    crash::newest_unseen(&crash::crashes_dir()).map(|r| crash::view(&r))
}

#[tauri::command]
fn crash_dismiss(id: String) -> Result<(), String> {
    crash::mark_seen(&crash::crashes_dir(), &id)
}

pub fn run() {
    // First, so a panic anywhere below (setup, plugins, threads) is recorded.
    crash::install_hook(crash::crashes_dir());
    native::start();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_positioner::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .setup(|app| {
            // Menu-bar agent: no Dock icon on macOS.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            crash::set_app(app.handle().clone());

            // Use this app's own data dir (keyed by the bundle identifier), NOT
            // the legacy Swift app's ~/Library/Application Support/2fau — the two
            // share a magic+version but differ after, so colliding paths make the
            // old blob unreadable here.
            let vault_path = app
                .path()
                .app_data_dir()
                .map(|dir| dir.join("vault.dat"))
                .unwrap_or_else(|_| fallback_vault_path());
            let bridge_state_path = vault_path.with_file_name("bridge-state.json");
            let time_path = vault_path.with_file_name("time-offset");
            let shortcut_path = vault_path.with_file_name("shortcut");
            app.manage(ShortcutPath(shortcut_path.clone()));
            app.manage(DialogOpen::default());
            let vault = Arc::new(AppVault::new(vault_path, device::Device::os()));
            app.manage(vault.clone());

            let bridge = BridgeController::new(vault.clone(), bridge_state_path);
            // Resume the last enabled/port choice across restarts.
            let status = bridge.status();
            if status.enabled {
                let _ = bridge.enable(true, status.port);
            }
            app.manage(bridge);

            // Network time correction: start from the last persisted offset, then
            // keep it fresh on a background thread (immediate first sync, then
            // every REFRESH). Failures are silent — we simply keep the last
            // known offset (or zero) until a sync succeeds. A panicking pass is
            // recorded by the crash hook and must not end the loop.
            let time_sync = Arc::new(TimeSync::new(time_path));
            app.manage(time_sync.clone());
            std::thread::Builder::new()
                .name("time-sync".into())
                .spawn(move || loop {
                    let _ = crash::guard(|| time_sync.sync_once());
                    std::thread::sleep(time_sync::REFRESH);
                })?;

            let menu = build_tray_menu(app, &vault)?;

            TrayIconBuilder::with_id(TRAY_ID)
                .icon(
                    app.default_window_icon()
                        .expect("bundled window icon")
                        .clone(),
                )
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => toggle_window(app),
                    "quit" => app.exit(0),
                    other => {
                        if let Some(id) = other.strip_prefix("otp:") {
                            copy_code(app, id);
                        }
                    }
                })
                .on_tray_icon_event(|tray, event| {
                    tauri_plugin_positioner::on_tray_event(tray.app_handle(), &event);
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_window(tray.app_handle());
                    }
                })
                .build(app)?;

            // Global summon: shows/hides the popup from anywhere. The accelerator
            // is user-configurable (persisted beside the vault); this registers
            // the saved one, or the default on first run. Registered in Rust (not
            // via the JS/IPC ACL), so no capability entry is needed. Interactive —
            // GUI-verified, not covered by cargo test.
            #[cfg(desktop)]
            {
                let accel = read_shortcut(&shortcut_path);
                app.global_shortcut()
                    .on_shortcut(accel.as_str(), |app, _shortcut, event| {
                        if event.state() == ShortcutState::Pressed {
                            toggle_window(app);
                        }
                    })?;
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            // Dismiss the popup when it loses focus (menu-bar behaviour) — but not
            // when a native file dialog stole focus, or hiding would take the
            // dialog with it and abort the export/import.
            if let WindowEvent::Focused(false) = event {
                let dialog_open = window
                    .try_state::<DialogOpen>()
                    .is_some_and(|s| s.0.load(Ordering::SeqCst));
                if !dialog_open {
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            is_locked,
            try_auto_unlock,
            has_vault,
            unlock,
            lock,
            list_accounts,
            export_vault,
            import_vault,
            adopt_vault,
            delete_vault,
            change_passphrase,
            get_remember_passphrase,
            set_remember_passphrase,
            quick_unlock_status,
            enable_quick_unlock,
            disable_quick_unlock,
            quick_unlock,
            parse_migration,
            code,
            add_uri,
            add_manual,
            update_account,
            remove_account,
            reorder,
            advance_hotp,
            secret_uri,
            time_offset,
            bridge_status,
            bridge_enable,
            bridge_pairing_code,
            bridge_revoke,
            quit,
            get_global_shortcut,
            set_global_shortcut,
            get_autostart,
            set_autostart,
            crash_pending,
            crash_dismiss,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
