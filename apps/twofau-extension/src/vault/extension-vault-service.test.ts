import type { Account } from "@twofau/ui";
import { beforeEach, describe, expect, it } from "vitest";
import { installFakeChrome } from "../test/fake-chrome";
import { ExtensionVaultService } from "./extension-vault-service";
import { clearSessionKey, getSessionKey, setSessionKey } from "./session-key";
import { type SaveResult, VaultRepo } from "./vault-repo";

const PASSPHRASE = "correct-horse-battery";
const URI = "otpauth://totp/Acme:me@example.com?secret=JBSWY3DPEHPK3PXP&issuer=Acme";

const MANUAL = {
  issuer: "Other",
  label: "them",
  secretBase32: "JBSWY3DPEHPK3PXP",
  type: "totp",
} as const;

async function freshService(repo: VaultRepo = new VaultRepo()) {
  return ExtensionVaultService.create(repo);
}

beforeEach(() => {
  installFakeChrome();
});

describe("ExtensionVaultService", () => {
  it("asks for setup on first run and creates the vault on unlock", async () => {
    const service = await freshService();
    expect(service.needsSetup()).toBe(true);
    expect(service.isLocked()).toBe(true);

    await service.unlock(PASSPHRASE);
    expect(service.isLocked()).toBe(false);
    expect(await service.list()).toEqual([]);

    const reopened = await freshService();
    expect(reopened.needsSetup()).toBe(false);
  });

  it("adopts an exported vault as this browser's, keeping its passphrase", async () => {
    // A vault that came from somewhere else (another browser, the desktop).
    const source = await freshService();
    await source.unlock("the-other-devices-passphrase");
    await source.addUri(URI);
    const blob = await source.exportBlob();

    // A browser with nothing of its own takes it over.
    installFakeChrome();
    await clearSessionKey();
    const fresh = await freshService();
    expect(fresh.needsSetup()).toBe(true);
    expect(await fresh.adoptBlob(blob, "the-other-devices-passphrase")).toBe(1);

    expect(fresh.needsSetup()).toBe(false);
    expect((await fresh.list())[0].issuer).toBe("Acme");

    // And that same passphrase unlocks it from now on.
    await clearSessionKey();
    const reopened = await freshService();
    await reopened.unlock("the-other-devices-passphrase");
    expect(await reopened.list()).toHaveLength(1);
  });

  it("refuses to adopt with the wrong passphrase or a foreign file, writing nothing", async () => {
    const source = await freshService();
    await source.unlock(PASSPHRASE);
    const blob = await source.exportBlob();

    installFakeChrome();
    await clearSessionKey();
    const fresh = await freshService();

    await expect(fresh.adoptBlob(blob, "not-the-passphrase")).rejects.toMatchObject({
      code: "wrong-passphrase",
    });
    await expect(fresh.adoptBlob(new Uint8Array([1, 2, 3]), PASSPHRASE)).rejects.toMatchObject({
      code: "bad-file",
    });
    expect(fresh.needsSetup()).toBe(true);
    expect((await freshService()).needsSetup()).toBe(true);
  });

  it("refuses to adopt over an existing vault", async () => {
    const source = await freshService();
    await source.unlock(PASSPHRASE);
    const blob = await source.exportBlob();

    await expect(source.adoptBlob(blob, PASSPHRASE)).rejects.toThrow(/already has a vault/i);
  });

  it("deletes the vault, its mirror, and the session key", async () => {
    const service = await freshService();
    await service.unlock(PASSPHRASE);
    await service.addUri(URI);

    await service.deleteVault(PASSPHRASE);

    expect(service.needsSetup()).toBe(true);
    expect(service.isLocked()).toBe(true);
    expect(await getSessionKey()).toBeNull();

    // Nothing left in either area that a read could resurrect: no manifest, no
    // chunks, no mirror.
    const local = await chrome.storage.local.get(null);
    const sync = await chrome.storage.sync.get(null);
    for (const area of [local, sync]) {
      expect(area["vault.manifest"]).toBeUndefined();
      expect(area["vault.mirror"]).toBeUndefined();
      expect(Object.keys(area).filter((k) => k.includes(".chunk."))).toEqual([]);
    }

    const reopened = await freshService();
    expect(reopened.needsSetup()).toBe(true);
    expect(await reopened.exportBlob().catch((e: Error) => e.message)).toMatch(/no vault/i);
  });

  it("refuses to delete with the wrong passphrase, keeping every copy", async () => {
    const service = await freshService();
    await service.unlock(PASSPHRASE);
    await service.addUri(URI);

    await expect(service.deleteVault("not-the-passphrase")).rejects.toThrow(/wrong passphrase/i);

    expect(service.needsSetup()).toBe(false);
    expect(await service.list()).toHaveLength(1);
    const reopened = await freshService();
    await reopened.unlock(PASSPHRASE);
    expect(await reopened.list()).toHaveLength(1);
  });

  it("runs the caller's hook after the wipe, before dropping local state", async () => {
    const service = await freshService();
    await service.unlock(PASSPHRASE);

    const seen: boolean[] = [];
    await service.deleteVault(PASSPHRASE, async () => {
      // The vault is already gone when the hook runs — that is what lets the
      // options page leave Sync mode before anything can reconcile.
      seen.push((await new VaultRepo().hasVault()) === false);
    });

    expect(seen).toEqual([true]);
  });

  it("rejects the wrong passphrase and stays locked", async () => {
    await (await freshService()).unlock(PASSPHRASE);
    await clearSessionKey();

    const service = await freshService();
    await expect(service.unlock("not-the-passphrase")).rejects.toThrow(/passphrase/i);
    expect(service.isLocked()).toBe(true);
  });

  it("adds, lists, updates, and removes accounts across instances", async () => {
    const service = await freshService();
    await service.unlock(PASSPHRASE);

    const added = await service.addUri(URI);
    expect(added.issuer).toBe("Acme");

    const reloaded = await freshService();
    await reloaded.unlock(PASSPHRASE);
    const [account] = await reloaded.list();
    expect(account.id).toBe(added.id);

    await reloaded.update({ ...account, label: "renamed" });
    expect((await reloaded.list())[0].label).toBe("renamed");

    await reloaded.remove(account.id);
    expect(await reloaded.list()).toEqual([]);
  });

  it("produces a six-digit code for a known secret and time", async () => {
    const service = await freshService();
    await service.unlock(PASSPHRASE);
    const account = await service.addUri(URI);
    expect(await service.code(account, 59_000)).toMatch(/^\d{6}$/);
  });

  it("advances the HOTP counter", async () => {
    const service = await freshService();
    await service.unlock(PASSPHRASE);
    const account = await service.addManual({ ...MANUAL, label: "counter", type: "hotp" });
    await service.advanceHotp(account.id);
    expect((await service.list())[0].counter).toBe(1);
  });

  it("refuses vault operations while locked", async () => {
    const service = await freshService();
    await expect(service.list()).rejects.toThrow(/locked/i);
  });

  it("drops its decrypted copy on lock", async () => {
    const service = await freshService();
    await service.unlock(PASSPHRASE);
    await service.addUri(URI);

    await service.lock();

    expect(service.isLocked()).toBe(true);
    await expect(service.list()).rejects.toThrow(/locked/i);
  });

  // The merge path only runs when a writer commits between our read and our
  // write. A second service instance used sequentially never triggers it —
  // every call re-reads storage — so the race has to be injected.
  it("merges instead of clobbering when another browser commits mid-write", async () => {
    const repo = new RacingRepo();
    const service = await freshService(repo);
    await service.unlock(PASSPHRASE);
    const mine = await service.addUri(URI);

    const other = await freshService();
    await other.unlock(PASSPHRASE);

    let theirs: Account | undefined;
    repo.raceOnce(async () => {
      theirs = await other.addManual(MANUAL);
    });
    await service.update({ ...mine, label: "mine-renamed" });

    // Two writes for one update: the guarded one that lost, then the retry.
    // Without this the test would still pass if the conflict never happened.
    expect(repo.saves).toBe(2);

    const final = await freshService();
    await final.unlock(PASSPHRASE);
    const accounts = await final.list();
    expect(accounts.map((a) => a.id).sort()).toEqual([mine.id, theirs?.id].sort());
    expect(accounts.find((a) => a.id === mine.id)?.label).toBe("mine-renamed");
  });

  // What another browser on the profile does to us: the vault moves to the new
  // passphrase while this browser's session still holds the old key.
  async function changedElsewhere() {
    const service = await freshService();
    await service.unlock(PASSPHRASE);
    await service.addUri(URI);
    const oldKey = (await getSessionKey()) as string;
    await service.changePassphrase(PASSPHRASE, "next-passphrase");
    await setSessionKey(oldKey);
  }

  it("locks, and says why, when the passphrase was changed in another browser", async () => {
    await changedElsewhere();

    const service = await freshService();
    expect(service.isLocked()).toBe(true);
    expect(await getSessionKey()).toBeNull();
    // The worker usually notices first, so a later popup has to know as well.
    const popup = await freshService();
    expect(popup.passphraseChanged()).toBe(true);

    await popup.unlock("next-passphrase");
    expect(await popup.list()).toHaveLength(1);
    expect((await freshService()).passphraseChanged()).toBe(false);
  });

  it("locks an open view when the passphrase changes under it", async () => {
    const open = await freshService();
    await open.unlock(PASSPHRASE);
    await changedElsewhere();
    await expect(open.list()).rejects.toThrow(/changed in another browser/i);
    expect(open.isLocked()).toBe(true);
    expect(await open.refreshLockState()).toBe(true);
    expect(open.passphraseChanged()).toBe(true);
  });

  it("waits for the key when this browser is the one changing the passphrase", async () => {
    await changedElsewhere();
    const oldKey = (await getSessionKey()) as string;
    const { deriveKey, vaultSalt } = await import("@twofau/core-wasm");
    const blob = (await new VaultRepo().load())?.blob as Uint8Array;
    const newKey = await deriveKey("next-passphrase", await vaultSalt(blob));

    // The vault is saved first and the key a moment later: a reader in between
    // must not throw the new key away.
    class SlowRepo extends VaultRepo {
      override async load() {
        const loaded = await super.load();
        if ((await getSessionKey()) === oldKey) await setSessionKey(newKey);
        return loaded;
      }
    }
    const service = await freshService(new SlowRepo());
    expect(service.isLocked()).toBe(false);
    expect(await getSessionKey()).toBe(newKey);
  });

  it("does not blame a passphrase change when the desktop re-salted its vault", async () => {
    await changedElsewhere();
    class DesktopRepo extends VaultRepo {
      readonly resalts = true;
    }
    const service = await freshService(new DesktopRepo());
    expect(service.isLocked()).toBe(true);
    expect(service.passphraseChanged()).toBe(false);
  });

  // Codes are recomputed for every account on every tick. Decrypting the whole
  // vault per call would mean N storage reads a second.
  it("reuses one decryption across repeated reads at the same revision", async () => {
    const repo = new CountingRepo();
    const service = await freshService(repo);
    await service.unlock(PASSPHRASE);
    const account = await service.addUri(URI);

    repo.loads = 0;
    await service.code(account, 59_000);
    await service.code(account, 60_000);
    await service.list();

    expect(repo.loads).toBe(0);
  });

  // ...but a cache that outlives its revision would hide another browser's
  // writes until the popup is reopened.
  it("sees a write made by another instance", async () => {
    const service = await freshService();
    await service.unlock(PASSPHRASE);
    expect(await service.list()).toEqual([]);

    const other = await freshService();
    await other.unlock(PASSPHRASE);
    await other.addUri(URI);

    expect(await service.list()).toHaveLength(1);
  });
});

/** Lets another writer slip in between our read and our write, exactly once. */
class RacingRepo extends VaultRepo {
  saves = 0;
  private pending: (() => Promise<void>) | null = null;

  raceOnce(writer: () => Promise<void>): void {
    this.saves = 0;
    this.pending = writer;
  }

  override async save(
    blob: Uint8Array,
    salt: string,
    kdfId: number,
    baseRevision: number,
  ): Promise<SaveResult> {
    this.saves += 1;
    const writer = this.pending;
    this.pending = null;
    if (writer) await writer();
    return super.save(blob, salt, kdfId, baseRevision);
  }
}

/** Counts full vault reads (chunk fetch + decrypt), not manifest peeks. */
class CountingRepo extends VaultRepo {
  loads = 0;

  override async load() {
    this.loads += 1;
    return super.load();
  }
}
