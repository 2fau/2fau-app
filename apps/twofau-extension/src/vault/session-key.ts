import { readSettings } from "./settings";

export { DEFAULT_AUTO_LOCK_MINUTES } from "./settings";
export const AUTO_LOCK_ALARM = "2fau.auto-lock";

const KEY = "vault.key";
const STALE_KEY = "vault.passphrase-changed";

/**
 * The derived vault key lives in chrome.storage.session: memory-only, wiped
 * when the browser closes, and — unlike a service-worker global — it survives
 * the worker being torn down and restarted.
 */
export async function getSessionKey(): Promise<string | null> {
  const got = await chrome.storage.session.get(KEY);
  return (got[KEY] as string | undefined) ?? null;
}

export async function setSessionKey(keyB64: string): Promise<void> {
  await chrome.storage.session.set({ [KEY]: keyB64 });
  await chrome.storage.session.remove(STALE_KEY);
  await armAutoLock();
}

export async function clearSessionKey(): Promise<void> {
  await chrome.storage.session.remove([KEY, STALE_KEY]);
  await chrome.alarms.clear(AUTO_LOCK_ALARM);
}

/** Drop a key that no longer opens the vault, and note why. Whichever context
 * notices first drops it, usually the service worker, so the popup has to find
 * the reason in storage. */
export async function dropStaleSessionKey(): Promise<void> {
  await clearSessionKey();
  await chrome.storage.session.set({ [STALE_KEY]: true });
}

/** True from the moment a stale key was dropped until the next unlock. */
export async function wasPassphraseChanged(): Promise<boolean> {
  return (await chrome.storage.session.get(STALE_KEY))[STALE_KEY] === true;
}

/** Push the auto-lock deadline back after vault activity. No-op when locked. */
export async function touchSessionKey(): Promise<void> {
  if ((await getSessionKey()) === null) return;
  await armAutoLock();
}

async function armAutoLock(): Promise<void> {
  const { autoLockMinutes } = await readSettings();
  // 0 is "never lock". Handing it to chrome.alarms would arm a deadline that
  // has already passed, locking the vault seconds after it was unlocked.
  if (autoLockMinutes <= 0) {
    await chrome.alarms.clear(AUTO_LOCK_ALARM);
    return;
  }
  chrome.alarms.create(AUTO_LOCK_ALARM, { delayInMinutes: autoLockMinutes });
}
