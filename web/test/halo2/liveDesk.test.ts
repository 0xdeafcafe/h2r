import { expect, test } from "bun:test";
import { generateKey, type LocalAccount } from "../../src/state/account";
import { live, MOVED, type Env, type LiveAsk } from "../../src/halo2/studio/liveDesk";

const ORIGIN = "https://live.example";
const XUID = "0009000000000001";
const none = new Uint8Array();

interface Asked { verb: string; path: string; kind: string | null; claims: Record<string, unknown>; body: unknown }

const claims = (token: string) => JSON.parse(Buffer.from(token.split(".")[1]!, "base64url").toString()) as Record<string, unknown>;

/** A server that answers `answers` by verb and path, and what it was asked. */
async function desk(answers: Record<string, () => Response>, active = XUID) {
  const key = await generateKey();
  const me: LocalAccount = { xuid: XUID, gamertag: "Test Er", id: "acct", server: ORIGIN, server_id: "srv", kid: key.publicJwk.kid, key: key.d, x: key.publicJwk.x };
  const asked: Asked[] = [];
  const waits: number[] = [];
  const env: Env = {
    origin: ORIGIN,
    accounts: async () => [me],
    active: () => ({ [ORIGIN]: active }),
    wait: async (ms) => { waits.push(ms); },
    async fetch(url, init) {
      if (url === `${ORIGIN}/.well-known/h2live.json`) return Response.json({ id: "srv" });
      const headers = new Headers(init?.headers);
      const path = url.slice(`${ORIGIN}/v1/`.length);
      asked.push({ verb: init!.method!, path, kind: headers.get("content-type"), claims: claims(headers.get("authorization")!.slice("Bearer ".length)), body: init?.body });
      const answer = answers[`${init!.method} ${path}`];
      return answer ? answer() : new Response("{}", { status: 404 });
    },
  };
  return { env, asked, waits };
}

const FILE = "titles/4D530064/files/multiplayer_hopper.dat";
const HOPPER = "titles/4D530064/hopper";
const served = { [`GET ${FILE}?map_pack=1`]: () => new Response(new Uint8Array([1, 2, 3])), [`GET ${HOPPER}`]: () => Response.json({ hoppers: [] }) };
const SEEN = "039058c6f2c0cb492c533b0a4d14ef77cc0f78abccced5287d84a1a2011cfb81";

test("Studio is told a gamertag, an xuid and what Live says of it, never the key", async () => {
  const { env, asked } = await desk({ "GET accounts/Test%20Er": () => Response.json({ admin: true }) });
  expect(JSON.parse((await live(env, { do: "who" }, none, () => {})).json)).toEqual({ gamertag: "Test Er", xuid: XUID, admin: true });
  expect(asked[0]!.claims).toMatchObject({ aud: "srv", iss: "acct", lxm: "read" });
  const quiet = await desk({});
  expect(JSON.parse((await live(quiet.env, { do: "who" }, none, () => {})).json).admin).toBeNull();
  const out = await desk({}, "someone");
  expect((await live(out.env, { do: "who" }, none, () => {})).json).toBe("null");
  expect(out.asked).toEqual([]);
});

test("nothing is done as another account than the one Studio showed", async () => {
  const { env, asked } = await desk(served);
  await expect(live(env, { do: "playlists", as: "0009000000000002" }, none, () => {})).rejects.toThrow("Test Er is signed in now");
  expect(asked).toEqual([]);
});

test("playlists are replaced only while Live has the ones that were seen", async () => {
  const took = { ...served, [`PUT ${FILE}`]: () => Response.json({}), [`PUT ${HOPPER}/map-variants`]: () => Response.json({ message: "no such map\nmore" }, { status: 400 }) };
  const replace: LiveAsk = { do: "replace", as: XUID, seen: SEEN, variants: { file: "x", entries: [] } };
  const { env, asked } = await desk(took);
  await expect(live(env, { ...replace, seen: "other" }, none, () => {})).rejects.toThrow(MOVED);
  expect(asked.every((a) => a.verb === "GET")).toBe(true);
  asked.length = 0;
  const done = await live(env, replace, new Uint8Array([9]), () => {});
  expect(done.bytes).toEqual(new Uint8Array([1, 2, 3]));
  expect(JSON.parse(done.json)).toEqual({ before: { hoppers: [] }, refused: "Live refused: no such map" });
  expect(asked.filter((a) => a.verb === "PUT").map((a) => [a.path, a.claims.lxm])).toEqual([[FILE, "titles.write"], [`${HOPPER}/map-variants`, "titles.write"]]);
});

test("a share stores each file, waits when Live says to, and signs the document last", async () => {
  let slow = 2;
  const { env, asked, waits } = await desk({
    "PUT content/aa": () => (slow-- > 0 ? new Response("", { status: 429 }) : new Response("{}")),
    "PUT content/bb": () => new Response("{}"),
    "PUT packages": () => new Response("{}", { status: 201 }),
  });
  const sent: number[] = [];
  const ask: LiveAsk = { do: "share", as: XUID, files: [{ name: "a", hash: "aa", len: 1 }, { name: "b", hash: "bb", len: 2 }], stream: "pkg-1", type: "PackagePublished", data: { b: 1, a: 2 } };
  expect(JSON.parse((await live(env, ask, new Uint8Array([1, 2, 3]), (n) => sent.push(n))).json)).toEqual({ created: true });
  expect(sent).toEqual([1, 2]);
  expect(waits).toEqual([2500, 2500]);
  expect(asked.map((a) => a.path)).toEqual(["content/aa", "content/aa", "content/aa", "content/bb", "packages"]);
  expect(asked[3]!.body).toEqual(new Uint8Array([2, 3]));
  expect(new Set(asked.map((a) => a.claims.jti)).size).toBe(asked.length);
  expect(asked[4]!.kind).toBe("application/jose");
  expect(claims(asked[4]!.body as string)).toMatchObject({ stream: "pkg-1", type: "PackagePublished", data: { a: 2, b: 1 }, author: "acct" });
});

test("a package Live does not have is no error, and a refusal is", async () => {
  const { env } = await desk({ "GET packages": () => new Response("", { status: 503 }) });
  expect((await live(env, { do: "package", as: XUID, id: "x" }, none, () => {})).json).toBe("null");
  await expect(live(env, { do: "packages", as: XUID }, none, () => {})).rejects.toThrow("Live refused (503)");
});
