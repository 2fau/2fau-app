import type { Account } from "./types";

/** Which host-specific actions the UI should surface (capability-gated). */
export interface Capabilities {
  /** Grab a QR code off the screen (desktop only). */
  scanScreen: boolean;
  /** Import a QR code from an image file. */
  qrImage: boolean;
  /** Import an otpauth:// URI / QR from the clipboard. */
  paste: boolean;
}

export interface AddManualFields {
  issuer: string;
  label: string;
  secretBase32: string;
  type: "totp" | "hotp" | "steam";
}

/** How this host opens a vault without the passphrase being typed. */
export type QuickUnlockMethod = "touch-id" | "passkey";

/** `failed` may work on a retry. After `gone` (the authenticator no longer
 * works) and `stale` (the passphrase was changed elsewhere) the host has turned
 * quick unlock off. */
export type QuickUnlockOutcome = "unlocked" | "cancelled" | "failed" | "gone" | "stale";

/**
 * The only backend the UI talks to. Implemented in-memory by
 * `MockVaultService`, over Tauri IPC by the desktop app, and over WASM +
 * chrome.storage / HTTP by the extension.
 */
export interface VaultService {
  capabilities(): Capabilities;
  isLocked(): boolean;
  /** Re-read the *real* lock state from the host and return it. The desktop
   * vault can be locked out-of-band (its inactivity watchdog fires while the
   * persistent popup is hidden), leaving a stale unlocked view whose next write
   * fails; the UI calls this on show/focus to resync. Optional — hosts whose UI
   * remounts fresh each open (the extension popup) don't need it. */
  refreshLockState?(): Promise<boolean>;
  /** True on first run (no vault yet) — the UI shows the passphrase-setup screen
   * instead of the unlock screen. */
  needsSetup(): boolean;
  unlock(passphrase: string): Promise<void>;
  /** Forget the decrypted vault + any remembered key, returning to the locked
   * (unlock-screen) state. Safe to call when already locked. */
  lock(): Promise<void>;
  list(): Promise<Account[]>;
  addUri(otpauthUri: string): Promise<Account>;
  addManual(fields: AddManualFields): Promise<Account>;
  update(account: Account): Promise<void>;
  /** Persist a new list order. `orderedIds` lists account ids top-to-bottom;
   * any account not named keeps its relative position after the named ones. */
  reorder(orderedIds: string[]): Promise<void>;
  remove(id: string): Promise<void>;
  /** Current OTP for `account` at `unixTimeMs`. */
  code(account: Account, unixTimeMs: number): Promise<string>;
  advanceHotp(id: string): Promise<void>;
  /** The account's `otpauth://` URI (secret included) for rendering its QR so it
   * can be re-added on another device. Rejects if `id` is unknown. */
  secretUri(id: string): Promise<string>;
  /** Milliseconds to add to the local clock to correct machine-clock drift
   * (trusted time − local time, from a network time sync). Optional: hosts
   * without time-sync omit it and the UI falls back to the raw local clock. */
  getTimeOffsetMs?(): Promise<number>;
  /** True when the vault locked because its passphrase was changed elsewhere, so
   * the unlock screen can say why. Optional: the desktop owns its vault. */
  passphraseChanged?(): boolean;
  /** Unlock with the device's authenticator instead of the passphrase. Omitted
   * by hosts without one. */
  quickUnlock?: {
    /** The method the user turned on here, or null. */
    enabled(): Promise<QuickUnlockMethod | null>;
    /** Shows the system prompt. */
    unlock(): Promise<QuickUnlockOutcome>;
  };
}
