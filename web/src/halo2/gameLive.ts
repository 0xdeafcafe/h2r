// The game's Xbox Live (docs/apps/h2-web/web-play.md, "Xbox Live"): the
// runtime's options that sign the game in to the page's own Live server as
// the visitor's signed-in account, as `h2 play --live` does natively. The
// server is the page's origin (live.forbes.red, or the dev server that
// proxies /v1 and the well-known to the mock or to live.forbes.red); the
// account is the one the site has signed in for that server (identity.ts's
// `h2live.active`), in the accounts file `h2` reads (account.ts,
// `accountsFile`). With no account signed in the game is still on Live;
// either way its sign-in lists "New Account". The options are the web runtime's
// (crates/apps/web-runtime/src/options.rs: `live`, `live_accounts`,
// `live_seed`). An account made or recovered in the game's own sign-in
// comes back from the worker as an accounts file (`h2rt_live_account`,
// crates/apps/web-runtime/src/page_accounts.rs); `accountsFromFile`
// reads it into the site's records, which the page keeps and signs in as
// its own sign-up does (LiftedGame.tsx, identity.ts `add`).

import { accountsFile, loadAccounts, type LocalAccount } from "../state/account";

/** identity.ts's localStorage key: the signed-in xuid per server. */
export const ACTIVE_KEY = "h2live.active";

const hex = (b: Uint8Array) => Array.from(b, (v) => v.toString(16).padStart(2, "0")).join("");

/** The account signed in on `origin`'s server, if any. */
export function signedIn(origin: string, accounts: LocalAccount[], active: Record<string, string>): LocalAccount | null {
  const xuid = active[origin];
  return accounts.find((a) => a.server === origin && a.xuid === xuid) ?? null;
}

/** The options for `origin`, `me` and a 32-byte `seed`. */
export function liveOptions(origin: string, me: LocalAccount | null, seed: Uint8Array): string {
  if (seed.length !== 32) throw new Error("the Live seed is 32 bytes");
  const parts = [`live=${origin}`, `live_seed=${hex(seed)}`];
  if (me) parts.push(`live_accounts=${hex(new TextEncoder().encode(accountsFile(me)))}`);
  return parts.join("&");
}

/** Which account is signed in, per server. */
export function readActive(): Record<string, string> {
  try {
    const m = JSON.parse(localStorage.getItem(ACTIVE_KEY) ?? "{}");
    return m && typeof m === "object" ? m : {};
  } catch {
    return {};
  }
}

/** The page's options: its origin, the account signed in there, a fresh seed. */
export async function gameLiveOptions(): Promise<string> {
  const origin = location.origin;
  const accounts = await loadAccounts().catch(() => [] as LocalAccount[]);
  return liveOptions(origin, signedIn(origin, accounts, readActive()), crypto.getRandomValues(new Uint8Array(32)));
}

/** An accounts file's entries (`accountsFile`'s form, which the game's own
 *  sign-in writes too: the key a private Ed25519 JWK) as the site's
 *  records. An entry without every field or a usable key is left out; a
 *  file that is not a JSON array has none. */
export function accountsFromFile(text: string): LocalAccount[] {
  let file: unknown;
  try {
    file = JSON.parse(text);
  } catch {
    return [];
  }
  if (!Array.isArray(file)) return [];
  const str = (v: unknown): v is string => typeof v === "string" && v.length > 0;
  const out: LocalAccount[] = [];
  for (const e of file as Record<string, unknown>[]) {
    const k = (e?.key ?? null) as Record<string, unknown> | null;
    if (!k || k.kty !== "OKP" || k.crv !== "Ed25519" || !str(k.x) || !str(k.d)) continue;
    const { xuid, gamertag, id, server, server_id, kid } = e;
    if (![xuid, gamertag, id, server, server_id, kid].every(str)) continue;
    out.push({ xuid, gamertag, id, server, server_id, kid, key: k.d, x: k.x } as LocalAccount);
  }
  return out;
}
