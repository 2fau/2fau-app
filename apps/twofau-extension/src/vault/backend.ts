import { ExtensionVaultService } from "./extension-vault-service";
import { HttpVaultRepo } from "./http-vault-repo";
import { Passkey } from "./passkey";
import { readSettings } from "./settings";
import { VaultRepo } from "./vault-repo";

/**
 * Picks the backend every page talks to, from the saved mode.
 *
 * - `client`: no local vault — proxy everything to the desktop bridge.
 * - `independent` (and, until Phase C, `sync`): the local chrome.storage vault.
 *
 * Every backend is the same `ExtensionVaultService` over a different repo, so
 * the revision-guard and merge logic is shared. Only a vault of this browser's
 * own gets a passkey: the desktop re-salts on every save, which would leave the
 * key it protects stale after each desktop edit.
 */
export async function createVaultService(): Promise<ExtensionVaultService> {
  const { mode, storageArea } = await readSettings();
  if (mode === "client") {
    return ExtensionVaultService.create(new HttpVaultRepo());
  }
  return ExtensionVaultService.create(new VaultRepo(storageArea), new Passkey(storageArea));
}
