// Game types on Live (docs/live/live-server/api/live-api-rules.md "Game
// types", docs/formats/rules/rules-presets.md): a preset's name and about
// rules, the file name, option values coerced and written as a script
// writes them, the preset blocks found, rendered and spliced as
// `rules::preset` does, answers read defensively, the calls with their
// token scope, the Blob download, the check's options and carrier, and
// the mock's routes. Every gamertag and game type is invented.

import { describe, expect, test } from "bun:test";
import {
  PRESET_ABOUT_MAX, PRESET_NAME_MAX, aboutProblem, bundleHref, bundleText, coerceOption, coerceOptions, defaultOptions, deleteGameType,
  downloadBundle, fetchGameType, fetchGameTypes, gameTypeHref, isBundle, makePresetFile, optionPreset, optionSource, parseGameType,
  parsePresetFile, parseSummaries, parseSummary, presetBlocks, presetFileUrl, presetNameProblem, presetNames, publishGameType, renderPreset,
  scriptHref, splicePreset, variantFileName, type H2Variant,
} from "../src/lib/gameTypes";
import { CONTENT_WRITE, carrierOf, parseCheck, parseOptions, type ScriptOption } from "../src/lib/rules";
import type { LocalAccount } from "../src/state/account";
import { parseJws } from "../src/state/verify";

const RFC = { d: "nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A", x: "11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo", kid: "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k" };
const account = (xuid = "0009000000000042", gamertag = "afr"): LocalAccount => ({ xuid, gamertag, id: `acct:${xuid}@localhost`, server: "http://127.0.0.1:8074", server_id: "localhost", kid: RFC.kid, key: RFC.d, x: RFC.x });

function recorder(reply: (url: string, init: RequestInit) => Response) {
  const calls: Array<{ url: string; init: RequestInit }> = [];
  const f = (async (url: string, init: RequestInit = {}) => { calls.push({ url, init }); return reply(url, init); }) as unknown as typeof fetch;
  return { f, calls };
}
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
const headerOf = (init: RequestInit, name: string): string | undefined => (init.headers as Record<string, string> | undefined)?.[name];
const lxmOf = (init: RequestInit): string => (parseJws(headerOf(init, "authorization")!.slice(7))!.payload as { lxm: string }).lxm;

const HASH = "ab".repeat(32);
const RECORD = "00".repeat(0x130);
const SUMMARY = { hash: HASH, name: "Count", version: 1, author: "0009000000000042", gamertag: "afr", saved_at: "2026-11-20T10:00:00Z", position: 7, presets: ["Pro", "Quick"], visibility: "unlisted" };
const VIEW = {
  ...SUMMARY, source: 'rules "Count" 1\n', eligible: ["custom", "hopper"],
  variants: [{ name: "Pro", description: "Fifty kills.", settings: [{ label: "Score to win", value: "50" }], bundle_url: `/v1/game-types/${HASH}/presets/Pro/h2variant` }],
};
const BUNDLE: H2Variant = { format: "h2recomp-game-variant", version: 2, name: "Pro", description: "", game_type: "Slayer", engine: 2, record_hex: RECORD };

const INT: ScriptOption = { name: "kill_points", label: "Kill points", description: null, kind: "int", lo: 1, hi: 5, default: 1, values: [] };
const BOOL: ScriptOption = { name: "suicide_costs", label: "Suicide penalty", description: null, kind: "bool", lo: 0, hi: 1, default: true, values: [] };
const ENUM: ScriptOption = { name: "pace", label: "Pace", description: null, kind: "enum", lo: 0, hi: 1, default: "slow", values: ["slow", "fast"] };
const TIME: ScriptOption = { name: "grace", label: "Grace (seconds)", description: null, kind: "int", lo: 0, hi: 30, default: 5, values: [] };

// `rules::preset`'s own test source (crates/formats/rules/src/preset.rs, SRC).
const SRC = "rules \"Count\" 1\ntype slayer\npoints \"Kills\"\n\noption kill_points: int 1..5 = 1\nenum Pace { slow, fast }\noption pace: Pace = Pace.slow\noption grace: time 0s..30s = 5s\n\nsettings {\n    score_limit = 25\n}\n\npreset \"Pro\" {\n    about \"Fifty kills, no radar.\"\n    score_limit = 50\n    motion_sensor = false\n    kill_points = 2\n    pace = fast\n    grace = 10s\n    setting_15 = 1\n}\n\npreset \"Quick\" { time_limit = 300s }\n\non kill(victim, killer) {\n    if let k = killer {\n        score(k, kill_points)\n    }\n}\n";

describe("names and abouts", () => {
  test("a good name passes", () => {
    expect(presetNameProblem("Pro")).toBeNull();
    expect(presetNameProblem("x".repeat(PRESET_NAME_MAX))).toBeNull();
  });

  test("each rule refuses", () => {
    expect(presetNameProblem("")).not.toBeNull();
    expect(presetNameProblem("x".repeat(PRESET_NAME_MAX + 1))).toContain("31");
    expect(presetNameProblem(" Pro")).toContain("space");
    expect(presetNameProblem("Pro\tX")).toContain("control");
    expect(presetNameProblem("Pro|X")).toContain("|");
    expect(presetNameProblem("Pro \u{1F600}")).toContain("U+FFFF");
    expect(presetNameProblem("A \ue405 B")).toContain("glyph");
    expect(presetNameProblem("A \ue404 B")).toBeNull();
  });

  test("a name the file holds, in any case, is taken", () => {
    expect(presetNameProblem("pro", ["Pro", "Quick"])).toContain('"Pro"');
    expect(presetNameProblem("Long", ["Pro", "Quick"])).toBeNull();
  });

  test("abouts", () => {
    expect(aboutProblem("")).toBeNull();
    expect(aboutProblem("x".repeat(PRESET_ABOUT_MAX))).toBeNull();
    expect(aboutProblem("x".repeat(PRESET_ABOUT_MAX + 1))).toContain("150");
    expect(aboutProblem("two\nlines")).toContain("control");
    expect(aboutProblem("a|b")).toContain("|");
  });

  test("file names replace what file systems refuse", () => {
    expect(variantFileName("Pillow Fight")).toBe("Pillow Fight.h2variant");
    expect(variantFileName('a/b\\c:d*e?f"g<h>i|j')).toBe("a_b_c_d_e_f_g_h_i_j.h2variant");
    expect(variantFileName("trailing dots...")).toBe("trailing dots.h2variant");
    expect(variantFileName("")).toBe("game variant.h2variant");
  });
});

describe("options", () => {
  test("an int is whole and in range", () => {
    expect(coerceOption(INT, "3")).toBe(3);
    expect(coerceOption(INT, 9)).toBe(5);
    expect(coerceOption(INT, -2)).toBe(1);
    expect(coerceOption(INT, 2.6)).toBe(3);
    expect(coerceOption(INT, "x")).toBe(1);
  });

  test("a bool and an enum", () => {
    expect(coerceOption(BOOL, "false")).toBe(false);
    expect(coerceOption(BOOL, undefined)).toBe(true);
    expect(coerceOption(ENUM, "fast")).toBe("fast");
    expect(coerceOption(ENUM, 0)).toBe("slow");
    expect(coerceOption(ENUM, "nope")).toBe("slow");
  });

  test("every declared option, and only those", () => {
    expect(coerceOptions([INT, BOOL, ENUM], { kill_points: "4", other: 1 })).toEqual({ kill_points: 4, suicide_costs: true, pace: "slow" });
    expect(defaultOptions([INT, BOOL])).toEqual({ kill_points: 1, suicide_costs: true });
  });

  test("each is written as a script writes it", () => {
    expect(optionSource(INT, 2)).toBe("2");
    expect(optionSource(BOOL, false)).toBe("false");
    expect(optionSource(ENUM, "fast")).toBe("fast");
    expect(optionSource(TIME, 10)).toBe("10s");
  });

  test("the check's options and carrier", () => {
    const c = parseCheck({
      ok: true, hash: HASH, name: "Test", version: 1, errors: [], report: null,
      options: [
        { name: "kill_points", label: "Kill points", description: "Points for each kill", kind: "int", lo: 1, hi: 5, default: 1 },
        { name: "mode", label: "Mode", kind: "enum", lo: 0, hi: 2, default: "fast", values: ["slow", "fast", "wild"] },
        { name: "odd", kind: "float" },
      ],
    });
    expect(c.options.map((o) => o.name)).toEqual(["kill_points", "mode"]);
    expect(c.options[1]!.default).toBe("fast");
    expect(parseCheck({ ok: true, carrier: "king" }).carrier!.engine).toBe(4);
    expect(parseOptions(undefined)).toEqual([]);
    expect(carrierOf('rules "X" 1\ntype territories\n')!.label).toBe("Territories");
  });
});

describe("preset blocks", () => {
  test("found by name, in order, past strings and comments", () => {
    expect(presetNames(SRC)).toEqual(["Pro", "Quick"]);
    const [pro] = presetBlocks(SRC)!;
    expect(SRC.slice(pro!.start, pro!.end).startsWith('preset "Pro" {')).toBe(true);
    expect(SRC.slice(pro!.start, pro!.end).endsWith("setting_15 = 1\n}")).toBe(true);
    const tricky = 'rules "T" 1\n// preset "No" {}\non tick {\n    let preset = "x}"\n}\npreset "A \\"b\\"" { lives = 1 }\n';
    expect(presetNames(tricky)).toEqual(['A "b"']);
  });

  test("text it can't read has none", () => {
    expect(presetBlocks('rules "T" 1\nsettings {')).toBeNull();
    expect(presetBlocks('rules "T" 1\n}')).toBeNull();
    expect(presetBlocks('rules "T\n')).toBeNull();
    expect(presetNames('rules "T" 1\nsettings {')).toEqual([]);
  });

  test("render writes rules::preset's text", () => {
    const pro = { name: "Pro", about: "Fifty kills, no radar.", lines: [["score_limit", "50"], ["motion_sensor", "false"], ["kill_points", "2"], ["pace", "fast"], ["grace", "10s"], ["setting_15", "1"]] as Array<[string, string]> };
    const text = renderPreset(pro);
    expect(text).toBe("preset \"Pro\" {\n    about \"Fifty kills, no radar.\"\n    score_limit = 50\n    motion_sensor = false\n    kill_points = 2\n    pace = fast\n    grace = 10s\n    setting_15 = 1\n}");
    // The same block back in its place is the same source.
    expect(splicePreset(SRC, "Pro", text)).toBe(SRC);
    expect(renderPreset({ name: 'Say "hi"\\', lines: [] })).toBe('preset "Say \\"hi\\"\\\\" {\n}');
  });

  test("an option preset sets what is off its default", () => {
    const p = optionPreset("Fast", "Quick rounds.", [INT, BOOL, ENUM, TIME], { kill_points: 1, suicide_costs: false, pace: "fast", grace: 10 });
    expect(p).toEqual({ name: "Fast", about: "Quick rounds.", lines: [["suicide_costs", "false"], ["pace", "fast"], ["grace", "10s"]] });
    expect(optionPreset("Plain", "", [INT], { kill_points: 1 })).toEqual({ name: "Plain", lines: [] });
  });

  test("splice replaces, adds and removes one block, as rules::preset does", () => {
    const replaced = splicePreset(SRC, "Quick", renderPreset({ name: "Quick", about: "Five minutes.", lines: [["time_limit", "300s"]] }))!;
    expect(replaced).toContain("preset \"Quick\" {\n    about \"Five minutes.\"\n    time_limit = 300s\n}\n\non kill");
    const added = splicePreset(SRC, "Long", renderPreset({ name: "Long", lines: [] }))!;
    expect(presetNames(added)).toEqual(["Pro", "Quick", "Long"]);
    expect(added).toContain("preset \"Quick\" { time_limit = 300s }\n\npreset \"Long\" {\n}\n\non kill");
    const removed = splicePreset(SRC, "Pro", null)!;
    expect(presetNames(removed)).toEqual(["Quick"]);
    expect(removed).toContain("    score_limit = 25\n}\n\npreset \"Quick\"");
    expect(splicePreset(SRC, "Nope", null)).toBe(SRC);
    // A script with no preset gets its first at the end.
    const bare = "rules \"T\" 1\ntype slayer\nuses slayer\n";
    expect(splicePreset(bare, "Pro", "preset \"Pro\" {\n    lives = 1\n}")).toBe("rules \"T\" 1\ntype slayer\nuses slayer\n\npreset \"Pro\" {\n    lives = 1\n}\n");
    // A file that is one preset loses it whole.
    expect(splicePreset('preset "A" { lives = 1 }\n', "A", null)).toBe("");
    expect(splicePreset('rules "T" 1\nsettings {', "Pro", null)).toBeNull();
  });
});

describe("reading answers", () => {
  test("a summary list", () => {
    const s = parseSummary(SUMMARY)!;
    expect(s).toMatchObject({ name: "Count", presets: ["Pro", "Quick"], visibility: "unlisted", author: "0009000000000042" });
    expect(parseSummary({ ...SUMMARY, visibility: undefined })!.visibility).toBe("public");
    expect(parseSummary({ hash: "nope" })).toBeNull();
    expect(parseSummaries({ items: [SUMMARY, { hash: 3 }, null] }).length).toBe(1);
    expect(parseSummaries(null)).toEqual([]);
  });

  test("a game type, a variant a preset", () => {
    const g = parseGameType(VIEW)!;
    expect(g.eligible).toEqual(["custom", "hopper"]);
    expect(g.modules).toEqual({});
    expect(g.variants.map((v) => v.name)).toEqual(["Pro", "Quick"]);
    expect(g.variants[0]!.settings).toEqual([{ label: "Score to win", value: "50" }]);
    // A preset the server named without its variant still gets its link.
    expect(g.variants[1]!.bundle_url).toBe(`/v1/game-types/${HASH}/presets/Quick/h2variant`);
    expect(parseGameType({ ...VIEW, modules: { "lib.rules": "x", bad: 2 } })!.modules).toEqual({ "lib.rules": "x" });
    expect(parseGameType(SUMMARY)).toBeNull();
  });

  test("a preset file answer", () => {
    expect(isBundle(BUNDLE)).toBe(true);
    expect(isBundle({ ...BUNDLE, version: 1 })).toBe(false);
    expect(parsePresetFile({ id: "x", bundle: BUNDLE }).file_name).toBe("Pro.h2variant");
    expect(() => parsePresetFile({ bundle: {} })).toThrow("unreadable");
  });

  test("links", () => {
    expect(gameTypeHref(HASH)).toBe(`/games/halo2/game-types/${HASH}`);
    expect(scriptHref(HASH)).toBe(`/games/halo2/rules?script=${HASH}`);
    expect(presetFileUrl("http://x/v1", HASH, "Team Slayer")).toBe(`http://x/v1/game-types/${HASH}/presets/Team%20Slayer/h2variant`);
    expect(bundleHref("http://live.test", VIEW.variants[0]!.bundle_url)).toBe(`http://live.test/v1/game-types/${HASH}/presets/Pro/h2variant`);
    expect(bundleHref("http://live.test", "https://cdn.test/x")).toBe("https://cdn.test/x");
  });

  test("download goes through a Blob link", () => {
    const clicked: Array<{ href: string; download: string }> = [];
    const doc = { createElement: () => { const a = { href: "", download: "", click() { clicked.push({ href: a.href, download: a.download }); } }; return a; } } as unknown as Pick<Document, "createElement">;
    downloadBundle(BUNDLE, "Pro.h2variant", doc);
    expect(clicked[0]!.download).toBe("Pro.h2variant");
    expect(clicked[0]!.href.startsWith("blob:")).toBe(true);
    expect(JSON.parse(bundleText(BUNDLE))).toEqual(BUNDLE);
  });
});

describe("the calls", () => {
  test("a list sends the reader's token when there is one", async () => {
    const { f, calls } = recorder(() => json({ items: [SUMMARY] }));
    expect((await fetchGameTypes("http://x/v1", "Sneaky Pete", null, f))[0]!.hash).toBe(HASH);
    expect(calls[0]!.url).toBe("http://x/v1/game-types?author=Sneaky%20Pete");
    expect(headerOf(calls[0]!.init, "authorization")).toBeUndefined();
    await fetchGameTypes("http://x/v1", "afr", "tok", f);
    expect(headerOf(calls[1]!.init, "authorization")).toBe("Bearer tok");
  });

  test("publishing and deleting sign content.write; a preset file signs nothing", async () => {
    const { f, calls } = recorder((url, init) => {
      if (url.endsWith("/h2variant")) return json({ id: "x", file_name: "Pro.h2variant", bundle: BUNDLE });
      if (init.method === "DELETE") return json({ ok: true, hash: HASH });
      if (url.endsWith(`/game-types/${HASH}`)) return json(VIEW);
      return json({ ok: true, saved: true, script: SUMMARY }, 201);
    });
    const made = await makePresetFile("http://x/v1", { source: "src", preset: "Pro" }, f);
    expect(made.bundle.name).toBe("Pro");
    expect(calls[0]!.url).toBe("http://x/v1/game-types/h2variant");
    expect(JSON.parse(String(calls[0]!.init.body))).toEqual({ source: "src", preset: "Pro" });
    expect(headerOf(calls[0]!.init, "authorization")).toBeUndefined();
    await makePresetFile("http://x/v1", { source: "src" }, f);
    expect(JSON.parse(String(calls[1]!.init.body))).toEqual({ source: "src" });

    const p = await publishGameType("http://x/v1", "localhost", account(), { source: "src", visibility: "unlisted" }, f);
    expect(p).toMatchObject({ created: true, saved: true });
    expect(p.script!.presets).toEqual(["Pro", "Quick"]);
    expect(calls[2]!.url).toBe("http://x/v1/game-types");
    expect(JSON.parse(String(calls[2]!.init.body))).toEqual({ source: "src", visibility: "unlisted" });
    expect(lxmOf(calls[2]!.init)).toBe(CONTENT_WRITE);

    expect((await fetchGameType("http://x/v1", HASH, f)).variants[0]!.name).toBe("Pro");

    await deleteGameType("http://x/v1", "localhost", account(), HASH, f);
    expect(calls[4]!.url).toBe(`http://x/v1/game-types/${HASH}`);
    expect(calls[4]!.init.method).toBe("DELETE");
    expect(lxmOf(calls[4]!.init)).toBe(CONTENT_WRITE);
  });

  test("a republish is saved but not created; an unchanged one is neither", async () => {
    let saved = true;
    const { f } = recorder(() => json({ saved, script: SUMMARY }));
    expect(await publishGameType("http://x/v1", "localhost", account(), { source: "s", visibility: "public" }, f)).toMatchObject({ created: false, saved: true });
    saved = false;
    expect(await publishGameType("http://x/v1", "localhost", account(), { source: "s", visibility: "public" }, f)).toMatchObject({ created: false, saved: false });
    const { f: bad } = recorder(() => json({ error: "invalid", message: 'preset "Pro": kill_points is 1 to 5' }, 400));
    await expect(publishGameType("http://x/v1", "localhost", account(), { source: "s", visibility: "public" }, bad)).rejects.toThrow("kill_points");
  });
});

describe("the mock's game types", async () => {
  const { MockRules } = await import("../mock/rules");
  const { presetsOf } = await import("../mock/gameTypes");
  const { World } = await import("../mock/world");
  const { issueToken } = await import("../src/admin/token");

  const setup = () => {
    const w = new World();
    w.seed(10_000);
    return { w, m: new MockRules(w) };
  };
  const call = (m: InstanceType<typeof MockRules>, method: string, path: string, body?: unknown, token?: string) =>
    m.handle(new Request(`http://m${path}`, { method, headers: token ? { authorization: `Bearer ${token}` } : {}, ...(body === undefined ? {} : { body: JSON.stringify(body) }) }), new URL(`http://m${path}`));

  test("a preset block's about and lines", () => {
    expect(presetsOf(SRC)[0]).toMatchObject({ name: "Pro", about: "Fifty kills, no radar." });
    expect(presetsOf(SRC)[1]!.lines).toEqual([["time_limit", "300s"]]);
  });

  test("the seeded public game type lists with its presets; its files download", async () => {
    const { m } = setup();
    const items = parseSummaries((await call(m, "GET", `/v1/game-types?author=${encodeURIComponent("Sneaky Pete")}`))!.body);
    expect(items.map((g) => g.name)).toEqual(["Double Points"]);
    expect(items[0]!.presets).toEqual(["Pro", "Casual"]);
    const g = parseGameType((await call(m, "GET", `/v1/game-types/${items[0]!.hash}`))!.body)!;
    expect(g.variants[0]).toMatchObject({ name: "Pro", description: "Three points a kill, first to 50." });
    expect(g.variants[0]!.settings).toContainEqual({ label: "Kill points", value: "3" });
    const file = await call(m, "GET", g.variants[0]!.bundle_url);
    expect(isBundle(file!.body)).toBe(true);
    expect(file!.headers!["content-disposition"]).toContain("Pro.h2variant");
    expect((await call(m, "GET", `/v1/game-types/${g.hash}/presets/Nope/h2variant`))!.status).toBe(404);
    // The game type's own variant, named by its script.
    const own = await call(m, "GET", `/v1/game-types/${g.hash}/h2variant`);
    expect(own!.status).toBe(200);
    expect((own!.body as { name: string }).name).toBe("Double Points");
    expect((await call(m, "GET", `/v1/game-types/${g.hash}/ir`))!.status).toBe(404);
  });

  test("publish, republish with a preset, unlisted for the author only, delete", async () => {
    const { w, m } = setup();
    const pete = w.accountByTag("Sneaky Pete")!;
    const me = account(pete.xuid, pete.gamertag);
    const write = async () => issueToken(me, "localhost", CONTENT_WRITE);
    const src = 'rules "Mine" 1\ntype koth\non kill(v, k) {\n    score(k, 1)\n}\n';
    expect((await call(m, "POST", "/v1/game-types", { source: src }))!.status).toBe(401);
    const first = await call(m, "POST", "/v1/game-types", { source: src, visibility: "unlisted" }, await write());
    expect(first!.status).toBe(201);
    const hash = parseSummary((first!.body as { script: unknown }).script)!.hash;
    const same = await call(m, "POST", "/v1/game-types", { source: src, visibility: "unlisted" }, await write());
    expect(same!.body).toMatchObject({ saved: false });
    const withPreset = splicePreset(src, "Big", renderPreset({ name: "Big", lines: [["score_limit", "50"]] }))!;
    const again = await call(m, "POST", "/v1/game-types", { source: withPreset, visibility: "unlisted" }, await write());
    expect(again!.status).toBe(200);
    expect(again!.body).toMatchObject({ saved: true, script: { hash, presets: ["Big"] } });
    // Someone else's publish of the hash keeps the first.
    const other = [...w.accounts.values()].find((a) => a.xuid !== pete.xuid)!;
    const theirs = await call(m, "POST", "/v1/game-types", { source: src }, await issueToken(account(other.xuid, other.gamertag), "localhost", CONTENT_WRITE));
    expect(theirs!.body).toMatchObject({ saved: false, script: { author: pete.xuid } });
    const anon = parseSummaries((await call(m, "GET", `/v1/game-types?author=${pete.xuid}`))!.body);
    expect(anon.some((g) => g.hash === hash)).toBe(false);
    const read = parseSummaries((await call(m, "GET", `/v1/game-types?author=${pete.xuid}`, undefined, await issueToken(me, "localhost", "read")))!.body);
    expect(read.map((g) => g.name)).toEqual(["Mine", "Double Points", "Pillow Fight"]);
    // Unlisted is readable by hash.
    expect((await call(m, "GET", `/v1/game-types/${hash}`))!.status).toBe(200);
    expect((await call(m, "DELETE", `/v1/game-types/${hash}`, undefined, await issueToken(account(other.xuid, other.gamertag), "localhost", CONTENT_WRITE)))!.status).toBe(403);
    const del = await call(m, "DELETE", `/v1/game-types/${hash}`, undefined, await write());
    expect(del!.body).toEqual({ ok: true, hash });
    expect((await call(m, "GET", `/v1/game-types/${hash}`))!.status).toBe(404);
    expect((await call(m, "GET", `/v1/game-types/${hash}/presets/Big/h2variant`))!.status).toBe(404);
  });

  test("a preset file of a source, unpublished; a built-in's preset by hash", async () => {
    const { m } = setup();
    const made = parsePresetFile((await call(m, "POST", "/v1/game-types/h2variant", { source: SEEDLESS, preset: "Big" }))!.body);
    expect(made.bundle).toMatchObject({ name: "Big", engine: 4 });
    expect(made.file_name).toBe("Big.h2variant");
    const own = parsePresetFile((await call(m, "POST", "/v1/game-types/h2variant", { source: SEEDLESS }))!.body);
    expect(own.bundle.name).toBe("Mine");
    expect((await call(m, "POST", "/v1/game-types/h2variant", { source: SEEDLESS, preset: "Nope" }))!.status).toBe(400);
    expect((await call(m, "POST", "/v1/game-types/h2variant", { source: "type slayer" }))!.status).toBe(400);
    const builtin = (await call(m, "GET", "/v1/game-types/builtin"))!.body as { items: Array<{ hash: string; source: string }> };
    const slayer = builtin.items[0]!;
    const first = presetNames(slayer.source)[0];
    if (first) expect(isBundle((await call(m, "GET", `/v1/game-types/${slayer.hash}/presets/${encodeURIComponent(first)}/h2variant`))!.body)).toBe(true);
  });
});

const SEEDLESS = 'rules "Mine" 1\ntype koth\non kill(v, k) {\n    score(k, 1)\n}\n\npreset "Big" {\n    score_limit = 50\n}\n';
