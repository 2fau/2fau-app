import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { SettingsView } from "@/components/settings-view";
import { DEFAULT_QUICK_COPY } from "@/lib/hotkeys";
import type { SettingsBackend } from "@/core/settings";

function backend(over: Partial<SettingsBackend> = {}): SettingsBackend {
  return {
    version: "9.9.9",
    links: { feedback: "f", translate: "t", sourceCode: "s" },
    exportVault: async () => true,
    import: { kind: "native", run: async () => 0 },
    changePassphrase: async () => {},
    autoLock: { get: async () => 5, set: async () => {} },
    locale: { get: async () => "en", set: async () => {} },
    sync: { summary: "x", screen: <div /> },
    openLink: () => {},
    hotkeys: {
      getQuickCopy: async () => DEFAULT_QUICK_COPY,
      setQuickCopy: async () => {},
      summon: { kind: "rebindable", get: async () => "CmdOrCtrl+Shift+U", set: async () => {} },
    },
    ...over,
  };
}

describe("SettingsView hotkeys", () => {
  it("drills into Hotkeys and writes a new quick-copy config on toggle", async () => {
    const setQuickCopy = vi.fn().mockResolvedValue(undefined);
    const b = backend({
      hotkeys: {
        getQuickCopy: async () => DEFAULT_QUICK_COPY,
        setQuickCopy,
        summon: { kind: "rebindable", get: async () => "CmdOrCtrl+Shift+U", set: async () => {} },
      },
    });
    render(<SettingsView backend={b} />);
    fireEvent.click(await screen.findByText("Hotkeys"));
    const toggle = await screen.findByRole("button", { name: /quick-copy/i });
    fireEvent.click(toggle);
    await waitFor(() => expect(setQuickCopy).toHaveBeenCalled());
    expect(setQuickCopy.mock.calls[0][0].enabled).toBe(false);
  });

  it("offers Never in the Auto-Lock picker and writes 0 when chosen", async () => {
    const set = vi.fn().mockResolvedValue(undefined);
    const b = backend({ autoLock: { get: async () => 5, set } });
    render(<SettingsView backend={b} />);
    fireEvent.click(await screen.findByText("Auto-Lock"));
    fireEvent.click(await screen.findByText("Never"));
    await waitFor(() => expect(set).toHaveBeenCalledWith(0));
  });

  it("shows the external summon binding and a change-in-browser row", async () => {
    const open = vi.fn();
    const b = backend({
      hotkeys: {
        getQuickCopy: async () => DEFAULT_QUICK_COPY,
        setQuickCopy: async () => {},
        summon: { kind: "external", get: async () => "⌘⇧U", open },
      },
    });
    render(<SettingsView backend={b} />);
    fireEvent.click(await screen.findByText("Hotkeys"));
    expect(await screen.findByText("⌘⇧U")).toBeInTheDocument();
    fireEvent.click(screen.getByText("Change in browser…"));
    expect(open).toHaveBeenCalledTimes(1);
  });
});

describe("SettingsView unlocking", () => {
  type QuickUnlock = NonNullable<SettingsBackend["quickUnlock"]>;

  function touchId(over: Partial<QuickUnlock> = {}, enabled = false) {
    const state = { available: true, enabled };
    return {
      state,
      method: "touch-id" as const,
      status: vi.fn(async () => ({ ...state })),
      enable: vi.fn(async () => (state.enabled = true)),
      disable: vi.fn(async () => {
        state.enabled = false;
      }),
      ...over,
    };
  }

  const toggle = (name: RegExp) => screen.findByRole("button", { name });

  it("renders neither row without host support", async () => {
    const unavailable = touchId({ status: vi.fn(async () => ({ available: false, enabled: false })) });
    const { rerender } = render(<SettingsView backend={backend()} />);
    expect(screen.queryByText("Unlocking")).not.toBeInTheDocument();
    rerender(<SettingsView backend={backend({ quickUnlock: unavailable })} />);
    await waitFor(() => expect(unavailable.status).toHaveBeenCalled());
    expect(screen.queryByText("Unlocking")).not.toBeInTheDocument();
  });

  it("asks for the passphrase before turning quick unlock on", async () => {
    const quickUnlock = touchId();
    render(<SettingsView backend={backend({ quickUnlock })} />);
    fireEvent.click(await toggle(/touch id/i));
    expect(quickUnlock.enable).not.toHaveBeenCalled();
    fireEvent.change(await screen.findByPlaceholderText(/current passphrase/i), {
      target: { value: "correct-horse" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Turn On" }));
    await waitFor(() => expect(quickUnlock.enable).toHaveBeenCalledWith("correct-horse"));
    await waitFor(async () =>
      expect(await toggle(/touch id/i)).toHaveAttribute("aria-pressed", "true"),
    );
  });

  it("stays off and says why on a wrong passphrase", async () => {
    const quickUnlock = touchId({ enable: vi.fn().mockRejectedValue("Wrong passphrase.") });
    render(<SettingsView backend={backend({ quickUnlock })} />);
    fireEvent.click(await toggle(/touch id/i));
    fireEvent.change(await screen.findByPlaceholderText(/current passphrase/i), {
      target: { value: "nope" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Turn On" }));
    expect(await screen.findByText("Wrong passphrase.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /settings/i }));
    expect(await toggle(/touch id/i)).toHaveAttribute("aria-pressed", "false");
  });

  it("shows the true state when a toggle fails", async () => {
    const rememberPassphrase = {
      get: vi.fn(async () => false),
      set: vi.fn().mockRejectedValue(new Error("no keyring")),
    };
    render(<SettingsView backend={backend({ rememberPassphrase })} />);
    const row = await toggle(/remember passphrase/i);
    await waitFor(() => expect(row).toBeEnabled());
    fireEvent.click(row);
    expect(await screen.findByText("no keyring")).toBeInTheDocument();
    expect(row).toHaveAttribute("aria-pressed", "false");
  });

  it("re-reads both rows after a change, since one can turn the other off", async () => {
    const quickUnlock = touchId({}, true);
    let remembered = false;
    const rememberPassphrase = {
      get: async () => remembered,
      set: async (on: boolean) => {
        remembered = on;
        quickUnlock.state.enabled = false;
      },
    };
    render(<SettingsView backend={backend({ quickUnlock, rememberPassphrase })} />);
    const row = await toggle(/remember passphrase/i);
    await waitFor(() => expect(row).toBeEnabled());
    fireEvent.click(row);
    await waitFor(() => expect(row).toHaveAttribute("aria-pressed", "true"));
    expect(await toggle(/touch id/i)).toHaveAttribute("aria-pressed", "false");
  });

  it.each([
    [true, /quick unlock was turned off/i],
    [false, /^passphrase changed\.$/i],
  ])("reports a passphrase change (turns quick unlock off: %s)", async (turnsOff, message) => {
    const quickUnlock = touchId({}, true);
    const changePassphrase = async () => {
      if (turnsOff) quickUnlock.state.enabled = false;
    };
    render(<SettingsView backend={backend({ quickUnlock, changePassphrase })} />);
    fireEvent.click(screen.getByText("Change Passphrase"));
    const type = (placeholder: RegExp, value: string) =>
      fireEvent.change(screen.getByPlaceholderText(placeholder), { target: { value } });
    type(/^current/i, "old-passphrase");
    type(/^new/i, "next-passphrase");
    type(/^confirm/i, "next-passphrase");
    fireEvent.click(screen.getByRole("button", { name: "Change Passphrase" }));
    expect(await screen.findByText(message)).toBeInTheDocument();
  });
});

describe("SettingsView delete vault", () => {
  it("renders no delete row when the host cannot delete", () => {
    render(<SettingsView backend={backend()} />);
    expect(screen.queryByText(/delete vault/i)).not.toBeInTheDocument();
    // The rest of the screen is untouched.
    expect(screen.getByText(/export vault/i)).toBeInTheDocument();
  });

  it("deletes with the entered passphrase and leaves the confirmation", async () => {
    const deleteVault = vi.fn().mockResolvedValue(undefined);
    render(<SettingsView backend={backend({ deleteVault })} />);

    fireEvent.click(screen.getByText("Delete Vault"));
    fireEvent.change(await screen.findByPlaceholderText(/current passphrase/i), {
      target: { value: "correct-horse" },
    });
    fireEvent.click(screen.getByRole("button", { name: /^delete vault$/i }));

    await waitFor(() => expect(deleteVault).toHaveBeenCalledWith("correct-horse"));
    await waitFor(() => expect(screen.getByText(/export vault/i)).toBeInTheDocument());
  });

  it("shows the error and stays put when the passphrase is refused", async () => {
    const deleteVault = vi.fn().mockRejectedValue(new Error("Wrong passphrase."));
    render(<SettingsView backend={backend({ deleteVault })} />);

    fireEvent.click(screen.getByText("Delete Vault"));
    fireEvent.change(await screen.findByPlaceholderText(/current passphrase/i), {
      target: { value: "nope" },
    });
    fireEvent.click(screen.getByRole("button", { name: /^delete vault$/i }));

    expect(await screen.findByText(/wrong passphrase/i)).toBeInTheDocument();
    expect(screen.getByPlaceholderText(/current passphrase/i)).toBeInTheDocument();
  });

  it("deletes nothing when the user backs out", async () => {
    const deleteVault = vi.fn();
    render(<SettingsView backend={backend({ deleteVault })} />);

    fireEvent.click(screen.getByText("Delete Vault"));
    // The sub-screen's back button is labelled with the parent screen's name.
    fireEvent.click(await screen.findByRole("button", { name: /settings/i }));

    expect(deleteVault).not.toHaveBeenCalled();
  });
});
