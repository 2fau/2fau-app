export { TwoFAUApp } from "@/app";
export { RootView } from "@/components/root-view";
export { MenuBarView } from "@/components/menu-bar-view";
export { AccountRow } from "@/components/account-row";
export { AddView } from "@/components/add-view";
export { EditView } from "@/components/edit-view";
export { ImportView } from "@/components/import-view";
export { UnlockView } from "@/components/unlock-view";
export { SetupView } from "@/components/setup-view";
export { SetupWizard } from "@/components/setup-wizard";
export { StatusScreen } from "@/components/status-screen";
export { SettingsView } from "@/components/settings-view";
export { CrashDialog } from "@/components/crash-dialog";
export {
  SettingsPage,
  SettingsGroup,
  SettingsRow,
} from "@/components/ui/settings-list";
export {
  AUTO_LOCK_OPTIONS,
  type SettingsBackend,
  type SettingsLinks,
  type ImportSpec,
  type CrashReport,
} from "@/core/settings";
export {
  adoptFailure,
  type AdoptError,
  type AdoptFailure,
  type ConnectStep,
  type SetupBackend,
} from "@/core/setup";

export { I18nProvider, useT } from "@twofau/i18n/react";
export {
  createTranslator,
  type Translator,
  loadMessages,
  resolveLocale,
  SUPPORTED_LOCALES,
  DEFAULT_LOCALE,
  LOCALE_NAMES,
  type Locale,
  type Messages,
  type Namespace,
} from "@twofau/i18n";

export { VaultProvider, useVault } from "@/state/vault-provider";
export { MockVaultService, type MockOptions } from "@/core/mock-vault-service";
export type {
  VaultService,
  Capabilities,
  AddManualFields,
  QuickUnlockMethod,
  QuickUnlockOutcome,
} from "@/core/vault-service";
export type {
  Account,
  StoredAccount,
  Tombstone,
  VaultDocument,
  ParsedOtp,
  OtpType,
  OtpAlgorithm,
} from "@/core/types";

// Host apps need these to render account names and call the WASM OTP functions
// exactly the way the shared components do.
export { algorithmArg, formatCode, primaryName, secondaryName } from "@/lib/format";
export {
  type Chord,
  type Mods,
  type QuickCopyConfig,
  DEFAULT_SUMMON,
  DEFAULT_QUICK_COPY,
  isMac,
  formatChord,
  toAccelerator,
  modsToToken,
  modsFromToken,
} from "@/lib/hotkeys";
export { base32Encode, base32FromBase64, buildOtpauthUri } from "@/lib/otpauth";
export { type AddPrefill, prefillFromClipboardText } from "@/lib/prefill";
export { decodeQrDataUrl, decodeQrImage, decodeQrRegion, type PixelRect } from "@/lib/qr";
