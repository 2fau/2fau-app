// @vitest-environment node
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { type FakeAuthenticator, installFakeAuthenticator } from "../test/fake-authenticator";
import { installFakeChrome } from "../test/fake-chrome";
import { createVaultService } from "./backend";
import { Passkey } from "./passkey";
import { clearSessionKey, getSessionKey } from "./session-key";
import { writeSettings } from "./settings";

const PASS = "correct-horse-battery";
const NEXT = "next-passphrase";
const URI = "otpauth://totp/Acme:me@example.com?secret=JBSWY3DPEHPK3PXP&issuer=Acme";

let authenticator: FakeAuthenticator;

beforeEach(() => {
  installFakeChrome();
  authenticator = installFakeAuthenticator();
});
afterEach(() => {
  vi.unstubAllGlobals();
});

/** A vault with one account, and the passkey on. */
async function enrolled() {
  const service = await createVaultService();
  await service.unlock(PASS);
  await service.addUri(URI);
  expect(await service.enablePasskey(PASS)).toBe(true);
  return service;
}

const isOn = async () => (await createVaultService()).quickUnlock?.enabled();

describe("passkey unlock", () => {
  it("opens a locked vault, and auto-lock keeps it on", async () => {
    expect(await isOn()).toBeNull(); // off until enabled
    await enrolled();
    await clearSessionKey(); // what the auto-lock alarm does

    const service = await createVaultService();
    expect(service.isLocked()).toBe(true);
    expect(await service.quickUnlock?.enabled()).toBe("passkey");
    expect(await service.quickUnlock?.unlock()).toBe("unlocked");
    expect(service.isLocked()).toBe(false);
    expect(await service.list()).toHaveLength(1);
    expect((await chrome.alarms.clear("2fau.auto-lock")) as boolean).toBe(true); // was armed
  });

  it("stores no usable key, and nothing in sync storage", async () => {
    await enrolled();
    const key = (await getSessionKey()) as string;
    const local = JSON.stringify(await chrome.storage.local.get(null));
    const sync = JSON.stringify(await chrome.storage.sync.get(null));
    expect(local).toContain("passkey.sync");
    expect(local).not.toContain(key);
    expect(local).not.toContain(btoa(key));
    expect(sync).not.toContain("passkey");
  });

  it("enrols nothing with a wrong passphrase, a cancel, or no PRF support", async () => {
    const service = await createVaultService();
    await service.unlock(PASS);

    await expect(service.enablePasskey("wrong")).rejects.toThrow(/wrong passphrase/i);
    expect(authenticator.prompts).toBe(0);
    authenticator.answer = "cancel";
    expect(await service.enablePasskey(PASS)).toBe(false);
    authenticator.answer = "no-prf";
    await expect(service.enablePasskey(PASS)).rejects.toThrow(/not supported/i);
    expect(await isOn()).toBeNull();
  });

  it("stays locked and enrolled when the prompt is cancelled", async () => {
    await enrolled();
    await clearSessionKey();
    authenticator.answer = "cancel";
    const service = await createVaultService();
    expect(await service.quickUnlock?.unlock()).toBe("cancelled");
    expect(service.isLocked()).toBe(true);
    expect(await isOn()).toBe("passkey");
    await service.unlock(PASS); // the passphrase still works
  });

  it("is turned off when the authenticator no longer yields the same secret", async () => {
    await enrolled();
    await clearSessionKey();
    authenticator.reset();
    expect(await (await createVaultService()).quickUnlock?.unlock()).toBe("gone");
    expect(await isOn()).toBeNull();
  });

  it("is turned off by a passphrase change here", async () => {
    const service = await enrolled();
    await service.changePassphrase(PASS, NEXT);
    expect(await isOn()).toBeNull();
  });

  it("is turned off, without a prompt, after a passphrase change elsewhere", async () => {
    const service = await enrolled();
    const record = await chrome.storage.local.get("passkey.sync");
    await service.changePassphrase(PASS, NEXT);
    await chrome.storage.local.set(record); // the other browser couldn't touch ours
    await clearSessionKey();

    const prompts = authenticator.prompts;
    const reopened = await createVaultService();
    expect(await reopened.quickUnlock?.unlock()).toBe("stale");
    expect(authenticator.prompts).toBe(prompts);
    expect(reopened.isLocked()).toBe(true);
    expect(await isOn()).toBeNull();
  });

  it("is removed with the vault, and by turning it off", async () => {
    const service = await enrolled();
    await service.disablePasskey();
    expect(await isOn()).toBeNull();
    await service.enablePasskey(PASS);
    await service.deleteVault(PASS);
    expect(await isOn()).toBeNull();
  });

  it("belongs to one storage area's vault", async () => {
    await enrolled();
    await writeSettings({ storageArea: "local" });
    expect(await isOn()).toBeNull();
  });

  it("is not offered for the desktop's vault or without WebAuthn", async () => {
    expect(await Passkey.available()).toBe(true);
    vi.stubGlobal("PublicKeyCredential", undefined);
    expect(await Passkey.available()).toBe(false);

    vi.stubGlobal("fetch", async () => new Response("{}", { status: 404 }));
    await chrome.storage.local.set({ "bridge.token": "tok" });
    await writeSettings({ mode: "client" });
    expect((await createVaultService()).quickUnlock).toBeUndefined();
  });
});
