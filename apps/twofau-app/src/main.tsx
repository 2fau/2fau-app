import { invoke } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
import { TwoFAUApp, createTranslator, loadMessages } from "@twofau/ui";
import type { Messages, ParsedOtp } from "@twofau/ui";
import { useEffect, useMemo, useRef, useState } from "react";
import ReactDOM from "react-dom/client";
import { initAutoLock } from "./auto-lock";
import { getQuickCopy } from "./hotkeys";
import { getLocale } from "./locale";
import { tauriSettingsBackend } from "./settings-backend";
import { tauriSetupBackend } from "./setup-backend";
import { TauriVaultService } from "./tauri-vault-service";
import "./index.css";

function Root({
  startUnlocked,
  needsSetup,
  version,
  locale,
  messages,
}: {
  startUnlocked: boolean;
  needsSetup: boolean;
  version: string;
  locale: string;
  messages: Messages;
}) {
  const containerRef = useRef<HTMLDivElement>(null);
  const translator = useMemo(() => createTranslator(locale, messages), [locale, messages]);
  const service = useRef(new TauriVaultService(startUnlocked, needsSetup, translator)).current;
  const settingsBackend = useMemo(
    () => tauriSettingsBackend(version, translator),
    [version, translator],
  );
  const setupBackend = useMemo(() => tauriSetupBackend(), []);
  const quickCopy = useMemo(() => getQuickCopy(), []);

  // Keep the OS window's height matched to the panel content (like the Swift
  // resizePanelToFit) so the popup never has dead space or clips.
  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const win = getCurrentWindow();
    const observer = new ResizeObserver(() => {
      const height = Math.ceil(el.getBoundingClientRect().height);
      if (height > 0) void win.setSize(new LogicalSize(320, height));
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  // Inactivity watchdog: locks the vault (and forgets the passphrase) after the
  // configured idle time.
  useEffect(() => initAutoLock(), []);

  // Bump a nonce each time the window gains focus (summon hotkey or tray click)
  // so the panel drops keyboard focus into the search box. The window is reshown
  // rather than remounted, so the input's autofocus alone won't fire again.
  const [focusNonce, setFocusNonce] = useState(0);
  useEffect(() => {
    const unlisten = getCurrentWindow().onFocusChanged(({ payload: focused }) => {
      if (focused) setFocusNonce((n) => n + 1);
    });
    return () => {
      void unlisten.then((un) => un());
    };
  }, []);

  return (
    <div
      ref={containerRef}
      className="w-[320px] min-h-[458px] overflow-hidden rounded-xl border bg-background shadow-2xl"
    >
      <TwoFAUApp
        service={service}
        locale={locale}
        messages={messages}
        onQuit={() => void invoke("quit")}
        settingsBackend={settingsBackend}
        setupBackend={setupBackend}
        parseMigration={(uri) => invoke<ParsedOtp[]>("parse_migration", { uri })}
        readClipboard={async () => (await readText()) ?? ""}
        writeClipboard={(text) => writeText(text)}
        requestClose={() => void getCurrentWindow().hide()}
        focusNonce={focusNonce}
        quickCopy={quickCopy}
      />
    </div>
  );
}

async function bootstrap() {
  let startUnlocked = false;
  let needsSetup = false;
  try {
    startUnlocked = await invoke<boolean>("try_auto_unlock");
    if (!startUnlocked) {
      // First run (no vault file) → show the setup screen, not unlock.
      needsSetup = !(await invoke<boolean>("has_vault"));
    }
  } catch {
    // stay locked; the unlock screen will handle it
  }
  const version = await getVersion().catch(() => "0.0.0");
  const locale = getLocale();
  const messages = await loadMessages(locale, "ui");
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <Root
      startUnlocked={startUnlocked}
      needsSetup={needsSetup}
      version={version}
      locale={locale}
      messages={messages}
    />,
  );
}

void bootstrap();
