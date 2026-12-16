import { Fingerprint, KeyRound } from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";
import { useT } from "@twofau/i18n/react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { AppIcon } from "@/components/ui/logo";
import type { QuickUnlockMethod } from "@/core/vault-service";
import { useVault } from "@/state/vault-provider";

/** Net-new screen (no Swift equivalent): passphrase unlock, since the
 * cross-platform root of trust is a passphrase, not the Secure Enclave. */
export function UnlockView() {
  const { t } = useT();
  const { service, unlock, quickUnlock } = useVault();
  const [passphrase, setPassphrase] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [method, setMethod] = useState<QuickUnlockMethod | null>(null);

  useEffect(() => {
    void service.quickUnlock?.enabled().then(setMethod, () => {});
  }, [service]);

  // Only ever from the button: a popup opened by accident must not raise a
  // system prompt.
  async function submitQuick() {
    setBusy(true);
    setError(null);
    try {
      const outcome = await quickUnlock();
      if (outcome === "failed") {
        setError(t("That didn’t work. Try again or enter your passphrase."));
      } else if (outcome === "gone") {
        setMethod(null);
        setError(
          t("Quick unlock no longer works on this device and was turned off. Enter your passphrase."),
        );
      } else if (outcome === "stale") {
        setMethod(null);
        setError(
          t("The passphrase was changed, so quick unlock was turned off. Enter the new passphrase."),
        );
      }
    } catch (err) {
      setError(
        t("Could not unlock: {error}", {
          error: err instanceof Error ? err.message : String(err),
        }),
      );
    } finally {
      setBusy(false);
    }
  }

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await unlock(passphrase);
    } catch (err) {
      setError(
        t("Could not unlock: {error}", {
          error: err instanceof Error ? err.message : String(err),
        }),
      );
    } finally {
      setBusy(false);
    }
  }

  return (
    <form
      className="flex min-h-[320px] flex-col items-center justify-center gap-5 px-8 py-10"
      onSubmit={submit}
    >
      <div className="flex flex-col items-center gap-3">
        <AppIcon size={60} />
        <div className="flex flex-col items-center gap-1">
          <span className="text-[19px] font-semibold tracking-[-0.02em]">
            2FA<span style={{ color: "var(--primary)" }}>u</span>
          </span>
          <p className="text-[12px] text-muted-foreground">
            {service.passphraseChanged?.()
              ? t("The passphrase was changed elsewhere. Enter the new one.")
              : t("Enter your passphrase to unlock")}
          </p>
        </div>
      </div>

      <div className="flex w-full flex-col gap-2.5">
        <Input
          type="password"
          autoFocus
          placeholder={t("Passphrase")}
          aria-invalid={!!error}
          value={passphrase}
          onChange={(e) => {
            setPassphrase(e.target.value);
            if (error) setError(null);
          }}
        />
        {error && (
          <p role="alert" className="text-center text-[11px] text-destructive">
            {error}
          </p>
        )}
        <Button
          type="submit"
          className="w-full"
          disabled={busy || passphrase.length === 0}
        >
          {busy ? t("Unlocking…") : t("Unlock")}
        </Button>
        {method && (
          <Button
            type="button"
            variant="outline"
            className="w-full"
            disabled={busy}
            onClick={() => void submitQuick()}
          >
            {method === "touch-id" ? <Fingerprint /> : <KeyRound />}
            {method === "touch-id" ? t("Unlock with Touch ID") : t("Unlock with a passkey")}
          </Button>
        )}
      </div>
    </form>
  );
}
