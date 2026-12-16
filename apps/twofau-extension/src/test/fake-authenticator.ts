import { vi } from "vitest";

/** What the user or the hardware does at the next prompt. */
type Answer = "approve" | "cancel" | "no-prf";

export interface FakeAuthenticator {
  answer: Answer;
  prompts: number;
  /** Forget every credential's secret, as a replaced key would. */
  reset(): void;
}

function hex(buffer: BufferSource): string {
  const view = new Uint8Array(buffer as ArrayBuffer);
  return Array.from(view, (b) => b.toString(16).padStart(2, "0")).join("");
}

/** Stands in for `navigator.credentials`: each credential derives a stable
 * secret from the PRF input, and only once the prompt is approved. */
export function installFakeAuthenticator(): FakeAuthenticator {
  const secrets = new Map<string, Uint8Array>();
  const fake: FakeAuthenticator = {
    answer: "approve",
    prompts: 0,
    reset: () => {
      for (const id of secrets.keys()) secrets.set(id, crypto.getRandomValues(new Uint8Array(32)));
    },
  };

  function prompt() {
    fake.prompts += 1;
    if (fake.answer === "cancel") throw new DOMException("dismissed", "NotAllowedError");
  }

  const credentials = {
    async create() {
      prompt();
      const id = crypto.getRandomValues(new Uint8Array(16));
      secrets.set(hex(id), crypto.getRandomValues(new Uint8Array(32)));
      return {
        rawId: id.buffer,
        getClientExtensionResults: () => ({ prf: { enabled: fake.answer !== "no-prf" } }),
      };
    },
    async get({ publicKey }: CredentialRequestOptions) {
      prompt();
      if (publicKey?.userVerification !== "required") throw new Error("must verify the user");
      const id = publicKey.allowCredentials?.[0].id as BufferSource;
      const secret = secrets.get(hex(id));
      if (!secret) throw new DOMException("unknown credential", "NotAllowedError");
      const input = new Uint8Array(publicKey.extensions?.prf?.eval?.first as ArrayBuffer);
      const first = await crypto.subtle.digest("SHA-256", new Uint8Array([...secret, ...input]));
      return { getClientExtensionResults: () => ({ prf: { results: { first } } }) };
    },
  };
  vi.stubGlobal("navigator", { credentials });
  vi.stubGlobal("PublicKeyCredential", class {});
  return fake;
}
