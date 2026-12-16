import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { CrashReport, SettingsBackend, Translator } from "@twofau/ui";
import { BridgeSettings } from "./bridge-settings";
import { getAutoLockMinutes, setAutoLockMinutes } from "./auto-lock";
import { getQuickCopy, setQuickCopy } from "./hotkeys";
import { getLocale, setLocale } from "./locale";
import { type QuickUnlockStatus, touchIdReason } from "./tauri-vault-service";

/** External links surfaced in Settings. Edit these to point at the real repo. */
const LINKS = {
  sourceCode: "https://github.com/2fau/2fau-app",
  feedback: "https://github.com/2fau/2fau-app/issues",
  translate: "https://github.com/2fau/2fau-app",
};

/** The desktop's SettingsBackend: vault ops are Tauri commands (secrets stay in
 * Rust), auto-lock is the webview watchdog, and Sync is the bridge panel. */
export function tauriSettingsBackend(version: string, tr: Translator): SettingsBackend {
  return {
    version,
    links: LINKS,
    exportVault: () => invoke<boolean>("export_vault"),
    import: {
      kind: "native",
      run: (passphrase) => invoke<number | null>("import_vault", { passphrase }),
    },
    changePassphrase: (current, next) =>
      invoke("change_passphrase", { current, next }),
    deleteVault: async (passphrase) => {
      await invoke("delete_vault", { passphrase });
      // Rust now reports no vault; reload so the webview re-bootstraps into the
      // first-run wizard instead of showing a settings screen over nothing.
      window.location.reload();
    },
    quickUnlock: {
      method: "touch-id",
      status: () => invoke<QuickUnlockStatus>("quick_unlock_status"),
      enable: (passphrase) =>
        invoke<boolean>("enable_quick_unlock", { passphrase, reason: touchIdReason(tr) }),
      disable: () => invoke("disable_quick_unlock"),
    },
    rememberPassphrase: {
      get: () => invoke<boolean>("get_remember_passphrase"),
      set: (enabled) => invoke("set_remember_passphrase", { enabled }),
    },
    autoLock: {
      get: async () => getAutoLockMinutes(),
      set: async (minutes) => setAutoLockMinutes(minutes),
    },
    locale: {
      get: async () => getLocale(),
      set: async (l) => setLocale(l),
    },
    autostart: {
      get: () => invoke<boolean>("get_autostart"),
      set: (enabled) => invoke("set_autostart", { enabled }),
    },
    crashReports: {
      pending: () => invoke<CrashReport | null>("crash_pending"),
      dismiss: (id) => invoke("crash_dismiss", { id }),
      // Rust emits this from the panic hook when the app survived the panic.
      subscribe: (onCrash) => {
        const unlisten = listen("crash://reported", () => onCrash());
        return () => void unlisten.then((un) => un());
      },
    },
    sync: { summary: "Desktop bridge", screen: <BridgeSettings /> },
    openLink: (url) => void openUrl(url),
    hotkeys: {
      getQuickCopy: async () => getQuickCopy(),
      setQuickCopy: async (c) => setQuickCopy(c),
      summon: {
        kind: "rebindable",
        get: () => invoke<string>("get_global_shortcut"),
        set: (accelerator) => invoke("set_global_shortcut", { accelerator }),
      },
    },
  };
}
