import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { installFakeChrome } from "../test/fake-chrome";
import { createVaultService } from "../vault/backend";
import { bytesToB64 } from "../vault/base64";
import { ExtensionVaultService } from "../vault/extension-vault-service";
import { clearSessionKey } from "../vault/session-key";
import { writeSettings } from "../vault/settings";
import { VaultRepo } from "../vault/vault-repo";
import { OptionsView } from "./options-view";

const PASS = "correct-horse-battery";
const NEXT = "next-passphrase";

beforeEach(() => {
  installFakeChrome();
  Object.assign(chrome, { commands: { getAll: async () => [] }, i18n: { getUILanguage: () => "en" } });
  Object.assign(chrome.runtime, { getManifest: () => ({ version: "0" }) });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
});
afterEach(() => {
  vi.unstubAllGlobals();
  document.body.innerHTML = "";
});

/** Change the passphrase through the page itself: what broke was which vault
 * the page opened, not the change. */
async function changeInSettings() {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(createElement(OptionsView)));
  const button = () =>
    [...host.querySelectorAll("button")].filter((b) => b.textContent === "Change Passphrase").at(-1);
  await act(async () => button()?.click());
  const setValue = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
  await act(async () => {
    [PASS, NEXT, NEXT].forEach((value, i) => {
      const input = host.querySelectorAll("input")[i];
      setValue?.call(input, value);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
  });
  await act(async () => button()?.click());
  await vi.waitFor(() => expect(host.textContent).toMatch(/Passphrase changed|no vault|Wrong/), {
    timeout: 10_000,
  });
  const text = host.textContent;
  await act(async () => root.unmount());
  return text;
}

async function opens(passphrase: string) {
  await clearSessionKey();
  const service = await createVaultService();
  return service.unlock(passphrase).then(
    () => true,
    () => false,
  );
}

it("changes the passphrase of a vault kept on this browser only", async () => {
  await writeSettings({ storageArea: "local" });
  await (await createVaultService()).unlock(PASS);
  expect(await changeInSettings()).toContain("Passphrase changed.");
  expect(await opens(PASS)).toBe(false);
  expect(await opens(NEXT)).toBe(true);
}, 20_000);

it("changes the desktop's vault in Desktop-vault mode, leaving the local one", async () => {
  await (await createVaultService()).unlock(PASS);
  const untouched = await chrome.storage.sync.get(null);
  const sealed = (await new VaultRepo().load())?.blob as Uint8Array;

  let desktop = { revision: 1, blob: bytesToB64(sealed) };
  vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
    if (init?.method === "PUT") {
      desktop = { revision: 2, blob: (JSON.parse(String(init.body)) as { blob: string }).blob };
    }
    return new Response(JSON.stringify(url.includes("/vault") ? desktop : {}), { status: 200 });
  });
  await chrome.storage.local.set({ "bridge.token": "tok" });
  await writeSettings({ mode: "client" });

  expect(await changeInSettings()).toContain("Passphrase changed.");
  expect(desktop.revision).toBe(2);
  expect(await chrome.storage.sync.get(null)).toEqual(untouched);
  expect(await opens(NEXT)).toBe(true);
  const local = await ExtensionVaultService.create(new VaultRepo());
  await expect(local.unlock(PASS)).resolves.toBeUndefined();
}, 20_000);
