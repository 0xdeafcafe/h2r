// Live, for Studio on the page (docs/apps/studio-web/web-editor.md, "Live").
// Studio asks for one of a few things by name; this signs the request as the
// account the site has signed in on this server, as the site's own pages do.
// The account's key stays here: Studio is told a gamertag, an xuid and whether
// Live counts the account an admin, and nothing here signs anyone in.
//
// The requests are h2studio's (crates/apps/studio/src/app/live_account/send.rs),
// each with the narrowest scope that does it. What may be shared is Studio's
// check, made before it asks; Live makes its own.

import { issueToken } from "../../admin/token";
import { fetchWellKnown, requireCredentialTransport, targetFor } from "../../api/server";
import { loadAccounts, type LocalAccount } from "../../state/account";
import { eventBody, signEvent } from "../../state/sign";
import { ACTIVE_KEY, readActive, signedIn } from "../gameLive";

/** An event on a package, which the account signs. */
interface Signed { stream: string; type: string; data: unknown }

/** What Studio asks. `as` is the xuid it was told: another account by then is
 *  refused, so nothing is done in a name the person did not see. */
export type LiveAsk =
  | { do: "who" }
  | { do: "playlists"; as: string }
  | { do: "replace"; as: string; seen: string; variants: unknown }
  | { do: "packages"; as: string }
  | { do: "package"; as: string; id: string }
  | ({ do: "share"; as: string; files: { name: string; hash: string; len: number }[] } & Signed)
  | ({ do: "reword"; as: string; id: string; hash: string | null } & Signed);

/** An answer: `json` as text, and the bytes of a file when there is one. */
export interface Answer { json: string; bytes?: Uint8Array }

export type LiveHeard =
  | { state: "answer"; turn: number; json: string; bytes?: Uint8Array }
  /** How many files of a share Live has. */
  | { state: "sent"; turn: number; n: number }
  | { state: "failed"; turn: number; why: string }
  /** Someone signed in or out, here or in another tab. */
  | { state: "changed" };

/** What the desk stands on: the browser's own, or a test's. */
export interface Env {
  origin: string;
  accounts(): Promise<LocalAccount[]>;
  /** The signed-in xuid per server (gameLive.ts, `ACTIVE_KEY`). */
  active(): Record<string, string>;
  fetch: (url: string, init?: RequestInit) => Promise<Response>;
  wait(ms: number): Promise<void>;
}

/** Where the site signs in and out (src/dash). */
export const SIGN_IN = "/dash/signin";

/** The browser's own. */
export const pageEnv = (): Env => ({
  origin: location.origin,
  accounts: loadAccounts,
  active: readActive,
  fetch: (url, init) => fetch(url, init),
  wait: (ms) => new Promise((done) => setTimeout(done, ms)),
});

/** Calls `changed` when another tab of the site signs in or out. */
export function onSignIn(changed: () => void) {
  window.addEventListener("storage", (e) => {
    if (e.key === ACTIVE_KEY || e.key === null) changed();
  });
}

/** Live takes a burst of uploads, then one every two seconds. */
const SLOW_DOWN = 2500;
/** How often one request is asked again before its refusal stands. */
const TRIES = 20;
/** Halo 2's playlists. Without the query the server leaves out the entries on
 *  Map Pack maps, and publishing what came back would delete them. */
const TITLE = "titles/4D530064";
const FILE = `${TITLE}/files/multiplayer_hopper.dat`;
const WHOLE_FILE = `${FILE}?map_pack=1`;
/** The largest one the server serves (live-proto, `hopper::MAX_FILE`). */
const MOST = 0x20000;

const READ = "read", TITLES_WRITE = "titles.write", CONTENT_WRITE = "content.write";
const UNREADABLE = "Live answered something unreadable";
/** Studio knows this one by its words (`PLAYLISTS_MOVED`). */
export const MOVED = "The playlists on Live changed since you read them. Read them again to see what this replaces";

class Refused extends Error {
  constructor(readonly status: number, message: string) { super(message); }
}

/** A refusal in a line: the server's `message`, else its status. */
async function refusal(r: Response): Promise<Refused> {
  if (r.status === 401) return new Refused(401, "Live did not accept the sign-in: sign in again on this site");
  const body: unknown = await r.json().catch(() => null);
  const said = (body as { message?: unknown } | null)?.message;
  const line = typeof said === "string" ? said.split("\n")[0]!.trim() : "";
  return new Refused(r.status, line ? `Live refused: ${line}` : `Live refused (${r.status})`);
}

async function sha256(bytes: Uint8Array): Promise<string> {
  const sum = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes.slice()));
  return Array.from(sum, (b) => b.toString(16).padStart(2, "0")).join("");
}

async function json(r: Response): Promise<unknown> {
  try {
    return await r.json();
  } catch {
    throw new Error(UNREADABLE);
  }
}

/** One account's requests to this page's server. */
class Caller {
  private constructor(private env: Env, readonly me: LocalAccount, private api: string, private server: string) {}

  static async of(env: Env, me: LocalAccount): Promise<Caller> {
    const wk = await fetchWellKnown(env.origin, undefined, env.fetch).catch(() => {
      throw new Error("Can't reach Live");
    });
    const { api } = targetFor(env.origin, wk);
    requireCredentialTransport(env.origin, api);
    return new Caller(env, me, api, wk.id);
  }

  /** Signed for this one request: the server takes a token once. */
  private async send(verb: string, path: string, scope: string, kind?: string, body?: BodyInit): Promise<Response> {
    for (let n = 1; ; n++) {
      const headers: Record<string, string> = { authorization: `Bearer ${await issueToken(this.me, this.server, scope)}` };
      if (kind) headers["content-type"] = kind;
      const r = await this.env.fetch(`${this.api}/${path}`, { method: verb, redirect: "error", cache: "no-store", headers, body }).catch(() => {
        throw new Error("Can't reach Live");
      });
      if (r.ok) return r;
      if (r.status !== 429 || n === TRIES) throw await refusal(r);
      await this.env.wait(SLOW_DOWN);
    }
  }

  get = (path: string) => this.send("GET", path, READ);
  put = (path: string, scope: string, kind: string, body: BodyInit) => this.send("PUT", path, scope, kind, body);

  store = (hash: string, bytes: Uint8Array) => this.put(`content/${hash}`, CONTENT_WRITE, "application/octet-stream", bytes.slice());

  /** `path` takes the event, signed. */
  async sign(path: string, { stream, type, data }: Signed): Promise<Response> {
    const jws = await signEvent(this.me, eventBody(this.me, { stream, type, data }, Date.now()));
    return this.put(path, CONTENT_WRITE, "application/jose", jws);
  }

  /** The playlists Live serves: the file, and what the editors read of it,
   *  which has the Forge maps the file cannot hold. */
  async playlists(): Promise<{ bytes: Uint8Array; hopper: unknown }> {
    const bytes = new Uint8Array(await (await this.get(WHOLE_FILE)).arrayBuffer());
    if (bytes.length > MOST) throw new Error(UNREADABLE);
    return { bytes, hopper: await json(await this.get(`${TITLE}/hopper`)) };
  }
}

/** Does what Studio asks. `sent` counts the files of a share as they go. */
export async function live(env: Env, ask: LiveAsk, bytes: Uint8Array, sent: (n: number) => void): Promise<Answer> {
  const me = signedIn(env.origin, await env.accounts(), env.active());
  if (ask.do === "who") {
    if (!me) return { json: "null" };
    // Null when Live did not say.
    const admin = await Caller.of(env, me).then((c) => c.get(`accounts/${encodeURIComponent(me.gamertag)}`)).then(json)
      .then((a) => (a as { admin?: unknown } | null)?.admin === true).catch(() => null);
    return { json: JSON.stringify({ gamertag: me.gamertag, xuid: me.xuid, admin }) };
  }
  if (!me) throw new Error("Sign in to Live first, on this site");
  if (me.xuid !== ask.as) throw new Error(`${me.gamertag} is signed in now. Look again before you go on`);
  const caller = await Caller.of(env, me);
  switch (ask.do) {
    case "playlists": {
      const { bytes: file, hopper } = await caller.playlists();
      return { json: JSON.stringify(hopper), bytes: file };
    }
    case "replace": {
      const before = await caller.playlists();
      if ((await sha256(before.bytes)) !== ask.seen) throw new Error(MOVED);
      await caller.put(FILE, TITLES_WRITE, "application/octet-stream", bytes.slice());
      // The file is served from here on, so what stops its Forge maps is an
      // answer and not a failure.
      const refused = await caller.put(`${TITLE}/hopper/map-variants`, TITLES_WRITE, "application/json", JSON.stringify(ask.variants))
        .then(() => null, (e: Error) => e.message);
      return { json: JSON.stringify({ before: before.hopper, refused }), bytes: before.bytes };
    }
    case "packages":
      return { json: JSON.stringify(await json(await caller.get("packages"))) };
    case "package":
      return caller.get(`packages/${encodeURIComponent(ask.id)}`).then(json).then(
        (had) => ({ json: JSON.stringify(had) }),
        (e) => {
          if (e instanceof Refused && e.status === 404) return { json: "null" };
          throw e;
        },
      );
    case "share": {
      let at = 0, n = 0;
      for (const { name, hash, len } of ask.files) {
        await caller.store(hash, bytes.subarray(at, at + len)).catch((e: Error) => { throw new Error(`${name}: ${e.message}`); });
        at += len;
        sent(++n);
      }
      const r = await caller.sign("packages", ask);
      return { json: JSON.stringify({ created: r.status === 201 }) };
    }
    case "reword":
      if (ask.hash) await caller.store(ask.hash, bytes).catch((e: Error) => { throw new Error(`The picture: ${e.message}`); });
      await caller.sign(`packages/${encodeURIComponent(ask.id)}/words`, ask);
      return { json: "null" };
  }
}
