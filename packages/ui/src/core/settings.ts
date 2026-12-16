import type { ReactNode } from "react";
import type { QuickUnlockMethod } from "@/core/vault-service";
import type { QuickCopyConfig } from "@/lib/hotkeys";

/** External links surfaced in the second settings section. */
export interface SettingsLinks {
  feedback: string;
  translate: string;
  sourceCode: string;
}

/**
 * How the host imports a vault file. The two platforms differ:
 * - `native`: the host opens its own file picker (desktop → Tauri dialog).
 * - `file`: the shared UI renders an `<input type="file">` and hands the File
 *   back (extension → browser download/upload).
 * Both resolve with the resulting account count; `native.run` resolves `null`
 * when the user cancels the picker.
 */
export type ImportSpec =
  | { kind: "native"; run: (passphrase: string) => Promise<number | null> }
  | { kind: "file"; run: (file: File, passphrase: string) => Promise<number> };

/** A recorded native crash, as the host renders it for the crash dialog.
 * `text` is the full report (shown and copied); `issueUrl` is a prefilled
 * GitHub new-issue link whose body may be truncated to fit a URL. */
export interface CrashReport {
  id: string;
  message: string;
  text: string;
  issueUrl: string;
}

/** Everything the shared `SettingsView` needs from a host. Sync is a platform
 * component (the desktop bridge vs. the extension's mode + pairing), injected as
 * a ready-made sub-screen. */
export interface SettingsBackend {
  /** App/extension version, shown in the footer and About screen. */
  version: string;
  links: SettingsLinks;
  /** Save the encrypted vault. Resolves true if saved, false if cancelled. */
  exportVault: () => Promise<boolean>;
  import: ImportSpec;
  changePassphrase: (current: string, next: string) => Promise<void>;
  /** Destroy this device's vault and the secrets that unlock it, after checking
   * `passphrase` against the stored blob. Rejects — deleting nothing — when it
   * doesn't open the vault. Optional: a host omits it where the vault on screen
   * isn't its own to delete (the extension in Desktop-vault mode), and the row
   * then isn't rendered at all. */
  deleteVault?: (passphrase: string) => Promise<void>;
  autoLock: {
    get: () => Promise<number>;
    set: (minutes: number) => Promise<void>;
  };
  /** UI language. `get` resolves the stored (or navigator-negotiated) locale;
   * `set` persists a new choice. */
  locale: {
    get: () => Promise<string>;
    set: (locale: string) => Promise<void>;
  };
  /** Turn the authenticator unlock on and off. Omitted where the host has none;
   * `available` is false where this machine can't do it, and the row is hidden. */
  quickUnlock?: {
    method: QuickUnlockMethod;
    status: () => Promise<{ available: boolean; enabled: boolean }>;
    /** Checks `passphrase`, then shows the system prompt. Resolves false if the
     * user cancels it. */
    enable: (passphrase: string) => Promise<boolean>;
    disable: () => Promise<void>;
  };
  /** Keep the passphrase in the OS keyring and unlock silently at launch.
   * Desktop-only. */
  rememberPassphrase?: {
    get: () => Promise<boolean>;
    set: (enabled: boolean) => Promise<void>;
  };
  /** Launch-on-login toggle. Desktop-only; omitted where the platform can't
   * self-register at startup (e.g. the browser extension). */
  autostart?: {
    get: () => Promise<boolean>;
    set: (enabled: boolean) => Promise<void>;
  };
  /** Platform-specific Sync sub-screen, plus a short summary for its row. */
  sync: { summary?: string; screen: ReactNode };
  /** Crash reports from the host's native process. Desktop-only; omitted where
   * there is no native process to crash (the extension), and then no crash
   * dialog renders. `subscribe` reports crashes that didn't kill the app and
   * returns an unsubscribe function. */
  crashReports?: {
    pending: () => Promise<CrashReport | null>;
    dismiss: (id: string) => Promise<void>;
    subscribe: (onCrash: () => void) => () => void;
  };
  /** Open an external URL (opener plugin on desktop, `window.open` in the ext). */
  openLink: (url: string) => void;
  /** Configurable hotkeys. `summon` differs by platform: desktop rebinds in
   * place; the extension can only show the binding and open the browser page. */
  hotkeys: {
    getQuickCopy: () => Promise<QuickCopyConfig>;
    setQuickCopy: (c: QuickCopyConfig) => Promise<void>;
    summon:
      | { kind: "rebindable"; get: () => Promise<string>; set: (accelerator: string) => Promise<void> }
      | { kind: "external"; get: () => Promise<string | null>; open: () => void };
  };
}

/** Auto-lock choices offered in the picker, in minutes. `0` means never. */
export const AUTO_LOCK_OPTIONS = [1, 5, 15, 30, 60, 0] as const;
