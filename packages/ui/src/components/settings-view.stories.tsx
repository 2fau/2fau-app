import type { Meta, StoryObj } from "@storybook/react";
import { useEffect, useRef } from "react";
import { SettingsView } from "@/components/settings-view";
import type { SettingsBackend } from "@/core/settings";
import { DEFAULT_QUICK_COPY } from "@/lib/hotkeys";

function backend(method: "touch-id" | "passkey"): SettingsBackend {
  let enabled = false;
  let remember = false;
  return {
    version: "0.0.0",
    links: { feedback: "#", translate: "#", sourceCode: "#" },
    exportVault: async () => true,
    import: { kind: "native", run: async () => 0 },
    changePassphrase: async () => {},
    autoLock: { get: async () => 5, set: async () => {} },
    locale: { get: async () => "en", set: async () => {} },
    quickUnlock: {
      method,
      status: async () => ({ available: true, enabled }),
      enable: async () => (enabled = true),
      disable: async () => {
        enabled = false;
      },
    },
    rememberPassphrase:
      method === "touch-id"
        ? {
            get: async () => remember,
            set: async (on) => {
              remember = on;
            },
          }
        : undefined,
    sync: { summary: "Off", screen: <p>Sync</p> },
    openLink: () => {},
    hotkeys: {
      getQuickCopy: async () => DEFAULT_QUICK_COPY,
      setQuickCopy: async () => {},
      summon: { kind: "rebindable", get: async () => "CmdOrCtrl+Shift+U", set: async () => {} },
    },
  };
}

const meta: Meta<typeof SettingsView> = {
  title: "App/SettingsView",
  component: SettingsView,
  parameters: { layout: "centered" },
};
export default meta;

type Story = StoryObj<typeof SettingsView>;

const panel = "flex h-[458px] w-[320px] flex-col overflow-hidden bg-background text-foreground";

export const DesktopWithTouchId: Story = {
  render: () => (
    <div className={panel}>
      <SettingsView backend={backend("touch-id")} onClose={() => {}} />
    </div>
  ),
};

/** Opens the enable screen by pressing the toggle once it has loaded. */
function EnableScreen({ method }: { method: "touch-id" | "passkey" }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const id = setInterval(() => {
      const toggle = ref.current?.querySelector<HTMLElement>('[aria-label^="Unlock with"]');
      if (!toggle) return;
      clearInterval(id);
      toggle.click();
    }, 50);
    return () => clearInterval(id);
  }, []);
  return (
    <div ref={ref} className={panel}>
      <SettingsView backend={backend(method)} onClose={() => {}} />
    </div>
  );
}

export const EnableTouchId: Story = { render: () => <EnableScreen method="touch-id" /> };
export const EnablePasskey: Story = { render: () => <EnableScreen method="passkey" /> };
