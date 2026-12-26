// Published Forge map variants for the mock (docs/live/live-server/api/
// live-api-rules.md, "Map variants"), so the map variant pages run with
// `bun run dev` and no server: the list (`?map=`), one by id or by the map
// it builds, an account's
// list, Download (`PUT`/`DELETE …/saved`) and Delete with a `content.write`
// token. Kept in memory, seeded for Sneaky Pete on invented maps; nothing
// uploads here, since only the game and Studio do.

import { createHash } from "node:crypto";
import { parseJws } from "../src/state/verify";
import type { MapVariant } from "../src/lib/mapVariants";
import type { Reply } from "./admin";
import type { World } from "./world";

const ok = (body: unknown, status = 200): Reply => ({ status, body });
const fail = (status: number, error: string, message: string): Reply => ({ status, body: { error, message } });
const sha = (s: string) => createHash("sha256").update(s).digest("hex");

/** The map_id a seeded variant builds, fixed so games seeded before the
 *  server starts can name it (mock/content.ts, `customFor`). */
export const mockVariantMap = (name: string): string => sha(`map ${name}`);

export class MockMapVariants {
  /** Newest first, as the lists answer. */
  private items: MapVariant[] | null = null;
  /** The ids each account downloaded, the last first. */
  private readonly saved = new Map<string, string[]>();

  constructor(private world: World) {}

  private all(): MapVariant[] {
    if (this.items) return this.items;
    const pete = this.world.accountByTag("Sneaky Pete");
    if (!pete) return [];
    const make = (name: string, map: string, description: string, counts: Record<string, number>, days: number, unlisted = false): MapVariant => ({
      id: sha(`document ${name}`), map_id: mockVariantMap(name), name, description, author: { xuid: pete.xuid, gamertag: pete.gamertag },
      base_map: map, base: sha(map), counts, created: new Date(Date.now() - days * 86_400_000).toISOString(), preview_url: null, unlisted,
    });
    this.items = [
      make("Storm Teacup", "teacup", "Heavy weapons on the balconies.", { weapons: 6, equipment: 4, "entry edits": 2 }, 1),
      make("Bridge Trouble", "orchard", "One bridge, both teams.", { scenery: 12 }, 3),
      make("Bare Teacup", "teacup", "", { "entry edits": 9 }, 8),
      make("Teacup Draft", "teacup", "", { weapons: 1 }, 9, true),
    ];
    return this.items;
  }

  /** The caller's xuid, with a token of `scope`. */
  private caller(req: Request, scope = "content.write"): string | null {
    const claims = parseJws((req.headers.get("authorization") ?? "").replace(/^Bearer /, "").trim())?.payload as { iss?: string; lxm?: string } | undefined;
    const xuid = /^acct:([0-9a-f]{16})@/.exec(claims?.iss ?? "")?.[1];
    return xuid && claims?.lxm === scope ? xuid : null;
  }

  handle(req: Request, u: URL): Reply | null {
    const list = /^\/v1\/accounts\/([^/]+)\/map-variants$/.exec(u.pathname);
    if (list && req.method === "GET") {
      const who = decodeURIComponent(list[1]!);
      const a = this.world.accounts.get(who) ?? this.world.accountByTag(who);
      if (!a) return fail(404, "not_found", "no such account");
      const kept = (this.saved.get(a.xuid) ?? []).map((id) => this.all().find((v) => v.id === id)).filter((v) => v !== undefined);
      return ok({ items: [...this.all().filter((v) => v.author.xuid === a.xuid && (!v.unlisted || this.caller(req, "read") === a.xuid)), ...kept] });
    }
    if (u.pathname === "/v1/map-variants" && req.method === "GET") {
      const map = u.searchParams.get("map")?.toLowerCase();
      return ok({ items: this.all().filter((v) => !v.unlisted && (!map || v.base_map === map)) });
    }
    const built = /^\/v1\/map-variants\/by-map\/([0-9a-f]{64})$/.exec(u.pathname);
    if (built && req.method === "GET") {
      const v = this.all().find((x) => x.map_id === built[1]);
      return v ? ok(v) : fail(404, "not_found", "no map variant builds that map");
    }
    const m = /^\/v1\/map-variants\/([0-9a-f]{64})(\/saved)?$/.exec(u.pathname);
    if (!m) return null;
    const v = this.all().find((x) => x.id === m[1]);
    if (!v) return fail(404, "not_found", "no such map variant");
    if (req.method === "GET" && !m[2]) return ok(v);
    const caller = this.caller(req);
    if (!caller) return fail(401, "unauthorized", "this needs a content.write token");
    if (m[2] && (req.method === "PUT" || req.method === "DELETE")) {
      const rest = (this.saved.get(caller) ?? []).filter((id) => id !== v.id);
      const keep = req.method === "PUT";
      this.saved.set(caller, keep && v.author.xuid !== caller ? [v.id, ...rest] : rest);
      return ok({ saved: keep, id: v.id });
    }
    if (req.method === "DELETE" && !m[2]) {
      if (v.author.xuid !== caller) return fail(403, "forbidden", "only its author or an admin can delete a map variant");
      this.items = this.all().filter((x) => x !== v);
      return ok({ ok: true, id: v.id });
    }
    return null;
  }
}
