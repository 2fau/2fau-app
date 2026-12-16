import { b64ToBytes, bytesToB64 } from "./base64";

/** What is kept in chrome.storage.local. The vault key is encrypted; the key
 * for that comes out of the authenticator and is never stored. */
interface PasskeyRecord {
  credentialId: string;
  prfInput: string;
  /** Salt of the vault the key opens. It changes only with the passphrase. */
  vaultSalt: string;
  nonce: string;
  ciphertext: string;
}

export type PasskeyUnlock =
  | { outcome: "unlocked"; key: string }
  | { outcome: "cancelled" | "failed" | "gone" | "stale" };

const INFO = new TextEncoder().encode("2fau passkey unlock v1");

function random(length: number): Uint8Array<ArrayBuffer> {
  return crypto.getRandomValues(new Uint8Array(length));
}

const bytes = (b64: string) => new Uint8Array(b64ToBytes(b64));

/** The browser reports a dismissed prompt, a timeout and a missing credential
 * alike, on purpose, so a site can't probe for credentials. */
function isCancelled(err: unknown): boolean {
  return (err as DOMException | null)?.name === "NotAllowedError";
}

function prfSecret(credential: PublicKeyCredential): BufferSource | undefined {
  return credential.getClientExtensionResults().prf?.results?.first;
}

async function wrappingKey(secret: BufferSource): Promise<CryptoKey> {
  const material = await crypto.subtle.importKey("raw", secret, "HKDF", false, ["deriveKey"]);
  return crypto.subtle.deriveKey(
    { name: "HKDF", hash: "SHA-256", salt: new Uint8Array(), info: INFO },
    material,
    { name: "AES-GCM", length: 256 },
    false,
    ["encrypt", "decrypt"],
  );
}

async function assertPasskey(
  credentialId: BufferSource,
  prfInput: BufferSource,
): Promise<PublicKeyCredential> {
  // No rpId anywhere: it defaults to this extension's own origin, so no host
  // permission is needed.
  return (await navigator.credentials.get({
    publicKey: {
      challenge: random(32),
      allowCredentials: [{ type: "public-key", id: credentialId }],
      userVerification: "required",
      extensions: { prf: { eval: { first: prfInput } } },
    },
  })) as PublicKeyCredential;
}

/**
 * Opens a vault with a WebAuthn passkey. The PRF extension makes the
 * authenticator derive a secret after user verification; that secret encrypts
 * the vault key. A plain signature would only prove presence, leaving a usable
 * key on disk.
 */
export class Passkey {
  private readonly storageKey: string;

  /** One per storage area, since each area can hold its own vault. */
  constructor(area: "sync" | "local") {
    this.storageKey = `passkey.${area}`;
  }

  static async available(): Promise<boolean> {
    if (typeof PublicKeyCredential === "undefined") return false;
    try {
      const caps = await PublicKeyCredential.getClientCapabilities?.();
      return caps?.["extension:prf"] !== false;
    } catch {
      return true; // can't tell; enrolling reports it if it isn't
    }
  }

  async enrolled(): Promise<boolean> {
    return (await this.read()) !== null;
  }

  /** False if the user cancels. Stores nothing unless every step worked. */
  async enrol(vaultKey: string, vaultSalt: string): Promise<boolean> {
    const prfInput = random(32);
    let credentialId: ArrayBuffer;
    let secret: BufferSource | undefined;
    try {
      const created = (await navigator.credentials.create({
        publicKey: {
          challenge: random(32),
          rp: { name: "2FAu" },
          user: { id: random(16), name: "2FAu vault", displayName: "2FAu vault" },
          pubKeyCredParams: [
            { type: "public-key", alg: -7 },
            { type: "public-key", alg: -257 },
          ],
          authenticatorSelection: { residentKey: "preferred", userVerification: "required" },
          extensions: { prf: { eval: { first: prfInput } } },
        },
      })) as PublicKeyCredential;
      credentialId = created.rawId;
      secret = prfSecret(created);
      // Many authenticators only evaluate it on use, which takes a second prompt.
      if (!secret && created.getClientExtensionResults().prf?.enabled) {
        secret = prfSecret(await assertPasskey(credentialId, prfInput));
      }
    } catch (cause) {
      if (isCancelled(cause)) return false;
      throw new Error("This browser can't use a passkey here.", { cause });
    }
    if (!secret) throw new Error("This passkey or security key is not supported.");

    const nonce = random(12);
    const ciphertext = await crypto.subtle.encrypt(
      { name: "AES-GCM", iv: nonce },
      await wrappingKey(secret),
      new TextEncoder().encode(vaultKey),
    );
    const record: PasskeyRecord = {
      credentialId: bytesToB64(new Uint8Array(credentialId)),
      prfInput: bytesToB64(prfInput),
      vaultSalt,
      nonce: bytesToB64(nonce),
      ciphertext: bytesToB64(new Uint8Array(ciphertext)),
    };
    await chrome.storage.local.set({ [this.storageKey]: record });
    return true;
  }

  /** Recover the vault key. `gone` and `stale` also turn the passkey off. */
  async unlock(vaultSalt: string): Promise<PasskeyUnlock> {
    const record = await this.read();
    if (!record) return { outcome: "failed" };
    if (record.vaultSalt !== vaultSalt) {
      await this.remove();
      return { outcome: "stale" };
    }

    let secret: BufferSource | undefined;
    try {
      secret = prfSecret(await assertPasskey(bytes(record.credentialId), bytes(record.prfInput)));
    } catch (err) {
      return { outcome: isCancelled(err) ? "cancelled" : "failed" };
    }
    if (!secret) return { outcome: "failed" };

    try {
      const plain = await crypto.subtle.decrypt(
        { name: "AES-GCM", iv: bytes(record.nonce) },
        await wrappingKey(secret),
        bytes(record.ciphertext),
      );
      return { outcome: "unlocked", key: new TextDecoder().decode(plain) };
    } catch {
      await this.remove();
      return { outcome: "gone" };
    }
  }

  async remove(): Promise<void> {
    await chrome.storage.local.remove(this.storageKey);
  }

  private async read(): Promise<PasskeyRecord | null> {
    const got = await chrome.storage.local.get(this.storageKey);
    return (got[this.storageKey] as PasskeyRecord | undefined) ?? null;
  }
}
