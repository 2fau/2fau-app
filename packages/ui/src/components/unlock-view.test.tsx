import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { QuickUnlockOutcome, VaultService } from "@/core/vault-service";
import { fakeService, renderWithVault } from "@/test/test-utils";
import { UnlockView } from "./unlock-view";

function renderLocked(over: Partial<VaultService> = {}) {
  const service: VaultService = {
    ...fakeService([]),
    isLocked: () => true,
    unlock: vi.fn(async () => {}),
    ...over,
  };
  renderWithVault(<UnlockView />, service);
  return service;
}

function quickUnlock(outcome: QuickUnlockOutcome) {
  return {
    enabled: vi.fn(async () => "touch-id" as const),
    unlock: vi.fn(async () => outcome),
  };
}

const button = () => screen.findByRole("button", { name: /touch id/i });

describe("UnlockView quick unlock", () => {
  it("offers nothing when the host has no quick unlock or it is off", async () => {
    const off = { enabled: vi.fn(async () => null), unlock: vi.fn() };
    renderLocked({ quickUnlock: off });
    await waitFor(() => expect(off.enabled).toHaveBeenCalled());
    expect(screen.getAllByRole("button")).toHaveLength(1);
    expect(screen.getByPlaceholderText("Passphrase")).toBeInTheDocument();
  });

  it("prompts only after the button is pressed, beside the passphrase field", async () => {
    const quick = quickUnlock("unlocked");
    renderLocked({ quickUnlock: quick });
    const b = await button();
    expect(screen.getByPlaceholderText("Passphrase")).toBeInTheDocument();
    expect(quick.unlock).not.toHaveBeenCalled();
    await userEvent.click(b);
    expect(quick.unlock).toHaveBeenCalledTimes(1);
  });

  it("treats a cancelled prompt as no error, and still takes the passphrase", async () => {
    const service = renderLocked({ quickUnlock: quickUnlock("cancelled") });
    await userEvent.click(await button());
    await waitFor(async () => expect(await button()).toBeEnabled());
    expect(screen.queryByRole("alert")).toBeNull();
    await userEvent.type(screen.getByPlaceholderText("Passphrase"), "correct-horse");
    await userEvent.click(screen.getByRole("button", { name: "Unlock" }));
    expect(service.unlock).toHaveBeenCalledWith("correct-horse");
  });

  it("keeps the button after a failure that may pass on a retry", async () => {
    renderLocked({ quickUnlock: quickUnlock("failed") });
    await userEvent.click(await button());
    expect(await screen.findByRole("alert")).toHaveTextContent(/try again/i);
    expect(await button()).toBeEnabled();
  });

  it.each([
    ["gone", /no longer works/i],
    ["stale", /passphrase was changed/i],
  ] as const)("drops the button and explains when quick unlock is %s", async (outcome, message) => {
    renderLocked({ quickUnlock: quickUnlock(outcome) });
    await userEvent.click(await button());
    expect(await screen.findByRole("alert")).toHaveTextContent(message);
    expect(screen.queryByRole("button", { name: /touch id/i })).toBeNull();
  });

  it("says why when the passphrase was changed elsewhere", () => {
    renderLocked({ passphraseChanged: () => true });
    expect(screen.getByText(/changed elsewhere/i)).toBeInTheDocument();
  });
});
