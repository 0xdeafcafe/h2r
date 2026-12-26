// Forge map variants on Live (docs/live/live-server/api/live-api-rules.md,
// "Map variants"): the routes' answers read defensively, what a variant
// changes in words, the calls with their token scope, the pages rendered
// from the same fixtures, and the mock's routes. Every map, name and
// gamertag is invented.

import { beforeAll, describe, expect, test } from "bun:test";
import { plugin } from "bun";
import {
  changeRows, changesText, deleteMapVariant, fetchMapVariant, fetchMapVariantList, fetchMapVariants, keepMapVariant, mapHref, mapVariantHref,
  parseMapVariant, parseMapVariants, variantLookup, type MapVariant,
} from "../src/lib/mapVariants";
import { notFound } from "../src/lib/gameTypes";
import { CONTENT_WRITE } from "../src/lib/rules";
import { issueToken } from "../src/admin/token";
import type { LocalAccount } from "../src/state/account";
import { parseJws } from "../src/state/verify";
import { MockMapVariants, mockVariantMap } from "../mock/mapVariants";
import { World } from "../mock/world";

const RFC = { d: "nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A", x: "11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo", kid: "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k" };
const account = (xuid = "0009000000000042", gamertag = "Maker"): LocalAccount => ({ xuid, gamertag, id: `acct:${xuid}@localhost`, server: "http://127.0.0.1:8074", server_id: "localhost", kid: RFC.kid, key: RFC.d, x: RFC.x });

const ID = "ab".repeat(32), MAP_ID = "cd".repeat(32);
/** `GET /v1/map-variants/{id}`, as `live_proto::map_variants::MapVariant` writes it. */
const CASTLE = {
  id: ID, map_id: MAP_ID, name: "Castle", description: "Hold the keep", author: { xuid: "0009000000000042", gamertag: "Maker" },
  base_map: "orchard", base: "11".repeat(32), tier: "variant", counts: { weapons: 3, "entry edits": 2, scenery: 1 },
  created: "2026-12-20T10:00:00Z", document_url: `/v1/map-variants/${ID}/document`, preview_url: `/v1/content/${"ef".repeat(32)}`,
};
const KEEP = { ...CASTLE, id: "12".repeat(32), name: "Keep", description: "", counts: {}, preview_url: undefined };
const castle = parseMapVariant(CASTLE)!;

function recorder(reply: (url: string, init: RequestInit) => Response) {
  const calls: Array<{ url: string; init: RequestInit }> = [];
  const f = (async (url: string, init: RequestInit = {}) => { calls.push({ url, init }); return reply(url, init); }) as unknown as typeof fetch;
  return { f, calls };
}
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
const lxmOf = (init: RequestInit): string => (parseJws((init.headers as Record<string, string>).authorization!.slice(7))!.payload as { lxm: string }).lxm;

describe("reading the answers", () => {
  test("a variant, with and without a preview", () => {
    expect(castle).toEqual({
      id: ID, map_id: MAP_ID, name: "Castle", description: "Hold the keep", author: { xuid: "0009000000000042", gamertag: "Maker" },
      base_map: "orchard", base: "11".repeat(32), counts: { weapons: 3, "entry edits": 2, scenery: 1 }, created: "2026-12-20T10:00:00Z",
      preview_url: `/v1/content/${"ef".repeat(32)}`, unlisted: false,
    });
    expect(parseMapVariant(KEEP)!.preview_url).toBeNull();
    expect(parseMapVariant({ ...CASTLE, unlisted: true })!.unlisted).toBe(true);
  });

  test("a list keeps the server's order and drops what it can't read", () => {
    expect(parseMapVariants({ items: [KEEP, { name: "no id" }, null, { ...CASTLE, map_id: "x" }, CASTLE] }).map((v) => v.name)).toEqual(["Keep", "Castle"]);
    expect(parseMapVariants(null)).toEqual([]);
  });

  test("what it changes, in words", () => {
    expect(changeRows(CASTLE.counts)).toEqual([{ label: "Scenery", count: 1 }, { label: "Weapons", count: 3 }, { label: "Edits to the map's objects", count: 2 }]);
    expect(changesText(CASTLE.counts)).toBe("4 objects added, 2 edits");
    expect(changesText({ "forge edits": 1 })).toBe("1 edit");
    expect(changesText({})).toBe("No changes to the map");
  });
});

describe("the calls", () => {
  test("lists of a map, of every map and of an account; one by id", async () => {
    const { f, calls } = recorder((url) => json(url.endsWith(ID) ? CASTLE : { items: [CASTLE] }));
    expect((await fetchMapVariants("/v1", "orchard", f))[0]).toEqual(castle);
    await fetchMapVariants("/v1", null, f);
    await fetchMapVariantList("/v1", "Sneaky Pete", null, f);
    await fetchMapVariantList("/v1", "Sneaky Pete", "tok", f);
    expect(await fetchMapVariant("/v1", ID, f)).toEqual(castle);
    expect(calls.map((c) => c.url)).toEqual(["/v1/map-variants?map=orchard", "/v1/map-variants", "/v1/accounts/Sneaky%20Pete/map-variants", "/v1/accounts/Sneaky%20Pete/map-variants", `/v1/map-variants/${ID}`]);
    expect(calls.map((c) => (c.init.headers as Record<string, string>).authorization)).toEqual([undefined, undefined, undefined, "Bearer tok", undefined]);
    const gone = recorder(() => json({ error: "not_found", message: "no such map variant" }, 404));
    expect(notFound(await fetchMapVariant("/v1", ID, gone.f).catch((e: unknown) => e))).toBe(true);
  });

  test("Download, its undo and Delete sign a content.write token", async () => {
    const { f, calls } = recorder(() => json({ ok: true }));
    await keepMapVariant("/v1", "localhost", account(), ID, true, f);
    await keepMapVariant("/v1", "localhost", account(), ID, false, f);
    await deleteMapVariant("/v1", "localhost", account(), ID, f);
    expect(calls.map((c) => [c.init.method, c.url])).toEqual([["PUT", `/v1/map-variants/${ID}/saved`], ["DELETE", `/v1/map-variants/${ID}/saved`], ["DELETE", `/v1/map-variants/${ID}`]]);
    for (const c of calls) expect(lxmOf(c.init)).toBe(CONTENT_WRITE);
  });
});

describe("the map a game names", () => {
  test("is the variant that builds it, unknown when none does, gone when it was deleted", () => {
    expect(variantLookup(200, CASTLE)).toEqual({ state: "variant", variant: castle });
    expect(variantLookup(404, { error: "not_found" })).toEqual({ state: "unknown" });
    expect(variantLookup(410, { error: "gone" })).toEqual({ state: "gone" });
    expect(variantLookup(200, { name: "Castle" })).toEqual({ state: "error" });
    expect(variantLookup(500, null)).toEqual({ state: "error" });
  });
});

describe("the mock's routes", () => {
  test("a list by map, Download into the caller's own list, Delete by its author alone", async () => {
    const w = new World();
    w.seed(10_000);
    const m = new MockMapVariants(w);
    const pete = w.accountByTag("Sneaky Pete")!, other = [...w.accounts.values()].find((a) => a.xuid !== pete.xuid)!;
    const call = (method: string, path: string, token?: string) =>
      m.handle(new Request(`http://m${path}`, { method, headers: token ? { authorization: `Bearer ${token}` } : {} }), new URL(`http://m${path}`))!;
    const token = (a: { xuid: string; gamertag: string }, scope = CONTENT_WRITE) => issueToken(account(a.xuid, a.gamertag), "localhost", scope);
    const list = (path: string) => parseMapVariants(call("GET", path).body).map((v) => v.name);
    expect(list("/v1/map-variants")).toEqual(["Storm Teacup", "Bridge Trouble", "Bare Teacup"]);
    expect(list("/v1/map-variants?map=teacup")).toEqual(["Storm Teacup", "Bare Teacup"]);
    // An unlisted one is in its author's own list alone, read as the author.
    const petes = `/v1/accounts/${pete.xuid}/map-variants`;
    const read = async (a: { xuid: string; gamertag: string }) => parseMapVariants(call("GET", petes, await token(a, "read")).body).map((v) => v.name);
    expect(list(petes)).not.toContain("Teacup Draft");
    expect(await read(other)).not.toContain("Teacup Draft");
    expect(await read(pete)).toContain("Teacup Draft");
    expect(variantLookup(200, call("GET", `/v1/map-variants/by-map/${mockVariantMap("Storm Teacup")}`).body)).toMatchObject({ state: "variant", variant: { name: "Storm Teacup" } });
    expect(call("GET", `/v1/map-variants/by-map/${MAP_ID}`).status).toBe(404);
    const id = parseMapVariants(call("GET", "/v1/map-variants?map=orchard").body)[0]!.id;
    expect(call("PUT", `/v1/map-variants/${id}/saved`).status).toBe(401);
    expect(call("PUT", `/v1/map-variants/${id}/saved`, await token(other)).status).toBe(200);
    expect(list(`/v1/accounts/${other.xuid}/map-variants`)).toEqual(["Bridge Trouble"]);
    expect(call("DELETE", `/v1/map-variants/${id}`, await token(other)).status).toBe(403);
    expect(call("DELETE", `/v1/map-variants/${id}`, await token(pete)).status).toBe(200);
    expect(call("GET", `/v1/map-variants/${id}`).status).toBe(404);
    expect(list(`/v1/accounts/${other.xuid}/map-variants`)).toEqual([]);
  });
});

// ---------- the pages, rendered to HTML ----------

const ROUTER = `${import.meta.dir}/../node_modules/@solidjs/router/dist/index.jsx`;
let list: (map: string | null, items: MapVariant[]) => string;
let unlisted: (items: MapVariant[]) => string;
let detail: (v: MapVariant, kept: string, message?: string) => string;

beforeAll(async () => {
  const babel = await import("@babel/core");
  const solid = (await import("babel-preset-solid")).default;
  plugin({
    name: "solid-ssr",
    setup(build) {
      build.onLoad({ filter: /(\/src\/.*\.tsx|\/@solidjs\/router\/dist\/.*\.jsx)$/ }, async ({ path }) => {
        const src = await Bun.file(path).text();
        const out = await babel.transformAsync(src, {
          filename: path, babelrc: false, configFile: false, parserOpts: { plugins: ["jsx", "typescript"] },
          presets: [[solid, { generate: "ssr", hydratable: false }]],
        });
        return { contents: out!.code!.replaceAll('"@solidjs/router"', JSON.stringify(ROUTER)), loader: "ts" };
      });
    },
  });
  const { renderToString } = await import("solid-js/web");
  const { Router, Route } = await import(ROUTER);
  const { createComponent } = await import("solid-js");
  const pages = await import("../src/stats/MapVariants");
  const page = (component: () => unknown) => renderToString(() => createComponent(Router, {
    url: "/v",
    get children() { return createComponent(Route, { path: "/v", component }); },
  }));
  list = (map, items) => page(() => createComponent(pages.VariantList, { map, items }));
  unlisted = (items) => page(() => createComponent(pages.UnlistedPanel, { items }));
  detail = (variant, kept, message) => page(() => createComponent(pages.VariantDetail, {
    variant, kept: kept as Parameters<typeof pages.VariantDetail>[0]["kept"], busy: false, message, onKeep() {}, onDelete() {},
  }));
});

describe("a map's page", () => {
  test("each variant links to its page, with its author and what it changes", () => {
    const html = list("orchard", [parseMapVariant(KEEP)!, castle]);
    expect(html.indexOf("Keep")).toBeLessThan(html.indexOf("Castle"));
    expect(html).toContain(`href="${mapVariantHref(ID)}"`);
    expect(html).toContain('href="/games/halo2/players/Maker"');
    expect(html).toContain("4 objects added, 2 edits");
    expect(html).toContain("No changes to the map");
    expect(html).toContain(`/v1/content/${"ef".repeat(32)}`);
    expect(html).not.toContain(`href="${mapHref("orchard")}"`);
  });

  test("every map's page names each variant's map; an empty one says how to share", () => {
    expect(list(null, [castle])).toContain(`href="${mapHref("orchard")}"`);
    expect(list(null, [])).toContain("Upload to Xbox Live");
    expect(list("orchard", [])).toContain("Nobody has shared a variant of");
  });
});

test("the account's unlisted variants are beside the list, each a link to its page", () => {
  const html = unlisted([castle, parseMapVariant({ ...KEEP, unlisted: true })!]);
  expect(html).toContain(`href="${mapVariantHref(KEEP.id)}"`);
  expect(html).not.toContain(`href="${mapVariantHref(ID)}"`);
  expect(unlisted([castle])).not.toContain("Your Unlisted Variants");
});

describe("a variant's page", () => {
  const button = (html: string, label: string) => new RegExp(`<button[^>]*>${label}</button>`).exec(html)?.[0] ?? null;

  test("Download for a signed-in reader who hasn't it; off signed out", () => {
    const html = detail(castle, "out");
    expect(button(html, "Download")).not.toContain("disabled");
    expect(html).toContain("Hold the keep");
    expect(html).toContain("Scenery");
    expect(button(html, "Delete")).toBeNull();
    const signedOut = detail(castle, "signed-out");
    expect(button(signedOut, "Download")).toContain("disabled");
    expect(signedOut).toContain("Sign in to put it in your list.");
  });

  test("one in the list comes out of it; its author can delete it; a refusal shows", () => {
    expect(button(detail(castle, "in"), "Remove from my list")).not.toBeNull();
    expect(button(detail(castle, "in"), "Download")).toBeNull();
    expect(button(detail(castle, "mine"), "Delete")).not.toBeNull();
    expect(button(detail(castle, "unlisted"), "Download")).toContain("disabled");
    expect(button(detail(castle, "unlisted"), "Delete")).toBeNull();
    expect(button(detail(castle, "mine-unlisted"), "Delete")).not.toBeNull();
    expect(detail(castle, "out", "couldn't download it: too many")).toContain("couldn't download it: too many");
  });
});
