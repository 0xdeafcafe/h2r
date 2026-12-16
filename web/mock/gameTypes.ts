// Published game types for the mock (docs/live/live-server/api/live-api-rules.md
// "Game types"), so the workbench's Save and presets, its My Game Types
// tab, the game type page and the player page's Game Types run with
// `bun run dev` and no server. Kept in memory, two seeded for Sneaky Pete
// (one public with presets, one unlisted). MockRules hands it every
// `/v1/game-types` route it doesn't answer itself:
// - `POST /v1/game-types` (a `content.write` token): `{source, modules?,
//   visibility?}`; 201 new, 200 `saved: true` when its author publishes it
//   again with other presets or visibility, 200 `saved: false` unchanged
//   or another author's hash.
// - `GET /v1/game-types?author=` (unlisted ones too for the author's `read`
//   token), `GET /v1/game-types/{hash}` (with `eligible` and a variant a
//   preset), `DELETE /v1/game-types/{hash}` by its author.
// - `POST /v1/game-types/h2variant` `{source, preset?}`, and
//   `GET /v1/game-types/{hash}/presets/{name}/h2variant` of a published game
//   type or a built-in: the preset's `.h2variant`, and
//   `GET /v1/game-types/{hash}/h2variant`: its own variant (the script's,
//   named by it).
// The record is invented: the name as UTF-16LE and the engine index at
// 0x40, zeros after. The server builds the real 0x130 bytes; the mock's
// settings in words are the preset's own lines.

import { createHash } from "node:crypto";
import { parseJws } from "../src/state/verify";
import { presetBlocks, variantFileName, type H2Variant, type Visibility } from "../src/lib/gameTypes";
import type { Reply } from "./admin";
import type { World } from "./world";
import { builtinScripts, carrierOfSource, mockCheck, optionsOf } from "./rules";

export type GameTypeReply = Reply & { headers?: Record<string, string> };

const ok = (body: unknown, status = 200): GameTypeReply => ({ status, body });
const fail = (status: number, error: string, message: string): GameTypeReply => ({ status, body: { error, message } });
const RECORD_BYTES = 0x130;
const ENGINES: Record<number, string> = { 1: "Capture the Flag", 2: "Slayer", 3: "Oddball", 4: "King of the Hill", 7: "Juggernaut", 8: "Territories", 9: "Assault" };

const sha = (s: string) => createHash("sha256").update(s).digest("hex");

/** The mock's record: the name as UTF-16LE, the engine at 0x40. */
export function mockRecord(name: string, engine: number): string {
  const b = new Uint8Array(RECORD_BYTES);
  for (let i = 0; i < Math.min(name.length, 31); i++) {
    const c = name.charCodeAt(i);
    b[i * 2] = c & 0xff;
    b[i * 2 + 1] = c >> 8;
  }
  b[0x40] = engine & 0xff;
  return [...b].map((x) => x.toString(16).padStart(2, "0")).join("");
}

/** One preset block read off the text: its about and `name = value` lines. */
interface MockPreset { name: string; about: string; lines: Array<[string, string]> }

/** The presets of a source as the mock reads them. */
export function presetsOf(source: string): MockPreset[] {
  return (presetBlocks(source) ?? []).map((b) => {
    const inner = source.slice(source.indexOf("{", b.start) + 1, b.end - 1);
    let about = "";
    const lines: Array<[string, string]> = [];
    for (const raw of inner.split(/[\n;]/)) {
      const l = raw.replace(/\/\/.*$/, "").trim();
      const a = /^about\s+"((?:[^"\\]|\\.)*)"$/.exec(l);
      if (a) { about = a[1]!.replace(/\\(.)/g, "$1"); continue; }
      const m = /^([A-Za-z_]\w*)\s*=\s*(.+)$/.exec(l);
      if (m) lines.push([m[1]!, m[2]!.trim()]);
    }
    return { name: b.name, about, lines };
  });
}

interface Stored {
  hash: string;
  name: string;
  version: number;
  author: string;
  gamertag: string;
  saved_at: string;
  position: number;
  source: string;
  modules: Record<string, string>;
  visibility: Visibility;
}

const words = (name: string): string => {
  const w = name.replace(/_/g, " ");
  return w.charAt(0).toUpperCase() + w.slice(1);
};
const valueWords = (v: string): string => (v === "true" ? "On" : v === "false" ? "Off" : v === "none" ? "None" : words(v));

export class MockGameTypes {
  readonly stored = new Map<string, Stored>();
  private seeded = false;
  private clock = 0;

  constructor(private world: World) {}

  private summary(s: Stored) {
    return {
      hash: s.hash, name: s.name, version: s.version, author: s.author, gamertag: s.gamertag, saved_at: s.saved_at,
      position: s.position, presets: presetsOf(s.source).map((p) => p.name), visibility: s.visibility,
    };
  }

  /** A preset's settings in words: the game type, the script's options
   *  it sets (the rest at their defaults), and its other lines. */
  private settings(source: string, p: MockPreset) {
    const engine = carrierOfSource(source)?.engine ?? 2;
    const options = optionsOf(source);
    const set = new Map(p.lines);
    return [
      { label: "Game type", value: ENGINES[engine] ?? `Engine ${engine}` },
      ...options.map((o) => {
        const v = set.get(o.name);
        return { label: o.label, value: v === undefined ? valueWords(String(o.default)) : valueWords(v) };
      }),
      ...p.lines.filter(([n]) => !options.some((o) => o.name === n)).map(([n, v]) => ({ label: words(n), value: valueWords(v) })),
    ];
  }

  private view(s: Stored) {
    return {
      ...this.summary(s),
      source: s.source,
      ...(Object.keys(s.modules).length ? { modules: s.modules } : {}),
      // The mock runs no policy: every kind of game.
      eligible: ["custom", "hopper", "ranked"],
      variants: presetsOf(s.source).map((p) => ({
        name: p.name,
        description: p.about,
        settings: this.settings(s.source, p),
        bundle_url: `/v1/game-types/${s.hash}/presets/${encodeURIComponent(p.name)}/h2variant`,
      })),
    };
  }

  /** The `.h2variant` of a preset of `source` (its own variant with no
   *  preset), or null when it has no such preset. */
  private file(source: string, hash: string, scriptName: string, preset: string | null, author?: { xuid: string; gamertag: string }): H2Variant | null {
    const p = preset === null ? null : presetsOf(source).find((x) => x.name === preset);
    if (p === undefined) return null;
    const engine = carrierOfSource(source)?.engine ?? builtinScripts().find((b) => b.hash === hash)?.engine ?? 2;
    const name = p?.name ?? scriptName;
    return {
      format: "h2recomp-game-variant",
      version: 2,
      name,
      description: p?.about ?? "",
      ...(author ? { author } : {}),
      game_type: ENGINES[engine] ?? `Engine ${engine}`,
      engine,
      record_hex: mockRecord(name, engine),
      script: { name: scriptName, hash, ir_b64: Buffer.from(source).toString("base64"), source },
    };
  }

  private fileReply(bundle: H2Variant) {
    return { status: 200, body: bundle, headers: { "content-disposition": `attachment; filename="${variantFileName(bundle.name)}"` } };
  }

  /** Publishes `source` as `xuid`: what POST answers. */
  publish(source: string, xuid: string, visibility: Visibility, modules: Record<string, string> = {}, at = new Date(Date.now() + this.clock++).toISOString()): GameTypeReply {
    const c = mockCheck(source);
    if (!c.ok || !c.hash) return fail(400, "invalid", `the script does not verify: ${c.errors[0]?.message ?? "it does not verify"}`);
    const had = this.stored.get(c.hash);
    if (had) {
      if (had.author !== xuid || (had.source === source && had.visibility === visibility)) return ok({ saved: false, script: this.summary(had) });
      Object.assign(had, { source, modules, visibility, name: c.name ?? had.name, version: c.version ?? had.version, saved_at: at, position: this.world.log.length });
      return ok({ saved: true, script: this.summary(had) });
    }
    const s: Stored = {
      hash: c.hash, name: c.name ?? "", version: c.version ?? 0, author: xuid, gamertag: this.world.accounts.get(xuid)?.gamertag ?? "",
      saved_at: at, position: this.world.log.length, source, modules, visibility,
    };
    this.stored.set(c.hash, s);
    return ok({ ok: true, saved: true, script: this.summary(s) }, 201);
  }

  private seed() {
    if (this.seeded) return;
    const a = this.world.accountByTag("Sneaky Pete");
    if (!a) return;
    this.seeded = true;
    const day = 86_400_000;
    this.publish(SEED_PILLOW, a.xuid, "unlisted", {}, new Date(Date.now() - 3 * day).toISOString());
    this.publish(SEED_POINTS, a.xuid, "public", {}, new Date(Date.now() - day).toISOString());
  }

  private caller(req: Request, method: string): string | null {
    const claims = parseJws((req.headers.get("authorization") ?? "").replace(/^Bearer /, "").trim())?.payload as { iss?: string; lxm?: string } | undefined;
    const xuid = /^acct:([0-9a-f]{16})@/.exec(claims?.iss ?? "")?.[1];
    return xuid && claims?.lxm === method ? xuid : null;
  }

  async handle(req: Request, u: URL): Promise<GameTypeReply | null> {
    const path = u.pathname;
    if (path !== "/v1/game-types" && !path.startsWith("/v1/game-types/")) return null;
    this.seed();
    const body = async (): Promise<Record<string, unknown> | null> => {
      try { const b = await req.json(); return b && typeof b === "object" ? b as Record<string, unknown> : null; } catch { return null; }
    };
    const modulesOf = (v: unknown): Record<string, string> =>
      Object.fromEntries(Object.entries(v && typeof v === "object" ? v as Record<string, unknown> : {}).filter((e): e is [string, string] => typeof e[1] === "string"));

    if (path === "/v1/game-types" && req.method === "GET") {
      const author = u.searchParams.get("author")?.trim();
      if (!author) return fail(400, "invalid", "?author= (a gamertag or xuid) is required");
      const a = this.world.accounts.get(author) ?? this.world.accountByTag(author);
      if (!a) return fail(404, "not_found", "no such account");
      const reader = this.caller(req, "read");
      const items = [...this.stored.values()]
        .filter((s) => s.author === a.xuid && (s.visibility === "public" || reader === a.xuid))
        .sort((x, y) => y.saved_at.localeCompare(x.saved_at))
        .map((s) => this.summary(s));
      return ok({ items });
    }
    if (path === "/v1/game-types" && req.method === "POST") {
      const caller = this.caller(req, "content.write");
      if (!caller) return fail(401, "unauthorized", "this needs a content.write token");
      const b = await body();
      if (typeof b?.source !== "string") return fail(400, "invalid", "body: missing field `source`");
      if (b.visibility !== undefined && b.visibility !== "public" && b.visibility !== "unlisted") return fail(400, "invalid", "visibility: public or unlisted");
      return this.publish(b.source, caller, b.visibility === "unlisted" ? "unlisted" : "public", modulesOf(b.modules));
    }
    if (path === "/v1/game-types/h2variant" && req.method === "POST") {
      const b = await body();
      if (typeof b?.source !== "string") return fail(400, "invalid", "body: missing field `source`");
      const c = mockCheck(b.source);
      if (!c.ok || !c.hash) return fail(400, "invalid", `the script does not verify: ${c.errors[0]?.message ?? "it does not verify"}`);
      const preset = typeof b.preset === "string" ? b.preset : null;
      const made = this.file(b.source, c.hash, c.name ?? "Script", preset);
      if (!made) return fail(400, "invalid", `the script has no preset "${preset}"`);
      return ok({ id: sha(JSON.stringify(made)), file_name: variantFileName(made.name), bundle: made });
    }
    const m = path.match(/^\/v1\/game-types\/([0-9a-f]{64})(?:\/(h2variant)|\/presets\/([^/]+)\/h2variant)?$/);
    if (!m) return fail(404, "not_found", "no such game type");
    const hash = m[1]!;
    const s = this.stored.get(hash);
    if ((m[2] || m[3] !== undefined) && req.method === "GET") {
      const preset = m[3] === undefined ? null : decodeURIComponent(m[3]);
      const b = s ? null : builtinScripts().find((x) => x.hash === hash);
      const source = s?.source ?? b?.source;
      if (source === undefined) return fail(404, "not_found", "no such game type");
      const made = this.file(source, hash, s?.name ?? b?.name ?? "Script", preset, s ? { xuid: s.author, gamertag: s.gamertag } : undefined);
      return made ? this.fileReply(made) : fail(404, "not_found", `the game type has no preset "${preset}"`);
    }
    if (!s) return fail(404, "not_found", "no such game type");
    if (req.method === "GET") return ok(this.view(s));
    if (req.method === "DELETE" && !m[2] && m[3] === undefined) {
      const caller = this.caller(req, "content.write");
      if (!caller) return fail(401, "unauthorized", "this needs a content.write token");
      if (caller !== s.author) return fail(403, "forbidden", "only its author or an admin can delete it");
      this.stored.delete(hash);
      return ok({ ok: true, hash });
    }
    return fail(405, "method_not_allowed", "not on this route");
  }
}

const SEED_POINTS = `rules "Double Points" 1
type slayer
about "Kills score more; suicides cost."

option kill_points: int 1..5 = 2 "Kill points" "Points for each kill"
option suicide_costs: bool = true "Suicide penalty" "A suicide costs a point"

on kill(victim, killer) {
    if killer == none or killer == victim {
        if suicide_costs { score(victim, -1) }
    } else {
        score(killer, kill_points)
    }
}

preset "Pro" {
    about "Three points a kill, first to 50."
    kill_points = 3
    score_limit = 50
}

preset "Casual" {
    about "No suicide penalty."
    suicide_costs = false
}
`;

const SEED_PILLOW = `rules "Pillow Fight" 1
type slayer

on kill(victim, killer) {
    if killer != none and killer != victim {
        score(killer, 1)
    }
}

preset "Swords Only" {
    about "Swords only, low gravity, first to 15."
    starting_weapon = energy_sword
    score_limit = 15
}
`;
