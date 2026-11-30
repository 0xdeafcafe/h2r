// What the Games screen (src/xdash/games.ts) shows, from the site's own data
// (docs/live/web/dash-concepts.md, "Games"). Signed out: the disc (its badge
// opens an ISO, or plays the one remembered in this browser) and the stats
// site (its badge opens h2 Uplink). Signed in: the disc and one Halo 2
// section with the player's hours, the Uplink badge, their cloud saves and
// their recent matches, each kind with its own icon.

import { createMemo, type Accessor } from "solid-js";
import { blocks } from "../api/cloudsaves";
import { ago } from "../lib/format";
import { now } from "../lib/now";
import type { CloudSave } from "../api/cloudsaves";
import { createCloudSaves } from "../state/cloudsaves";
import { gameHistory } from "../state/derive";
import { gameImage } from "../state/gameart";
import { gameTypeLine } from "../state/gametype";
import { identity } from "../state/identity";
import { live } from "../state/live";
import { gameMapTitle } from "../state/maps";
import type { GamesItem, GamesModel } from "../xdash/games";
import { STATS_NAME } from "../brand";

/** How many recent matches the list holds. */
export const RECENT_MATCHES = 12;

/** The disc's lines on the meta panel: set up, or how to set it up. */
export const DISC_LINES = {
  ready: (name: string) => [name, "A to play", ""],
  none: ["Add your Halo 2 ISO", "to play it in the browser", "and in the editor"],
};

/** The box art's square in a Halo 2 pod: the title's orange "2" (fractions
 * of room/cover.webp, 663 x 1000). */
export const BOX_ART_CROP = [0.76, 0.52, 0.24, 0.159] as const;

/** The keys `pick` gives back, for the dashboard to act on. */
export const PICK = { play: "play", open: "open", uplink: "uplink", stats: "stats", halo2: "halo2" } as const;

/** A recent match as the grid shows it. */
export interface MatchRow { key: string; map: string; type: string; ended: string }
/** A cloud save as the grid shows it. */
export interface SaveSlot { key: string; title: string | null; size: number; modified: number; picture: string | null }

/** "41 HOURS PLAYED", "35 MINUTES PLAYED", or the signed-out line. */
export function playedLine(ms: number | null): string {
  if (ms === null) return "NOT SIGNED IN";
  const minutes = Math.floor(ms / 60_000);
  if (minutes < 60) return `${minutes} ${minutes === 1 ? "MINUTE" : "MINUTES"} PLAYED`;
  const hours = Math.floor(minutes / 60);
  return `${hours} ${hours === 1 ? "HOUR" : "HOURS"} PLAYED`;
}

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** The stats site's badge: A opens it. */
const uplink = (): GamesItem => ({ key: PICK.uplink, name: STATS_NAME, lines: ["Games, players and", "leaderboards"], badge: "UPLINK", glyph: "stats" });

/** The model from plain data, for the dashboard and the tests. Signed out,
 * two rows: the disc and the stats site, each one badge to press. Signed in,
 * the disc and one section for the game, its things side by side, each kind
 * with its own icon, as the retail lists a game's saves under its title. */
export function gamesModelFrom(input: {
  disc: { name: string } | null;
  boxArt: string | null;
  signedIn: boolean;
  playedMs: number | null;
  matches: MatchRow[];
  saves: SaveSlot[];
  day: (ms: number) => string;
}): GamesModel {
  const blocksOf = (n: number) => plural(n, "block", "blocks");
  const discItem: GamesItem = input.disc
    ? { key: PICK.play, name: "Play Halo 2", lines: [input.disc.name], badge: "PLAY", glyph: "disc" }
    : { key: PICK.open, name: "Open your ISO", lines: ["to play it in the browser", "and in the editor"], badge: "OPEN ISO", glyph: "disc" };
  const disc = {
    name: "Halo 2 disc",
    badge: "H2",
    picture: input.boxArt,
    crop: BOX_ART_CROP,
    lines: input.disc ? DISC_LINES.ready(input.disc.name) : DISC_LINES.none,
    items: [discItem],
  };
  if (!input.signedIn) {
    return {
      header: { title: "HALO 2", line: playedLine(null) },
      disc,
      lists: [{ key: PICK.stats, name: "Halo 2 stats", badge: "UPLINK", glyph: "stats", lines: [STATS_NAME, "Games, players and", "leaderboards"], items: [uplink()] }],
    };
  }
  const saves: GamesItem[] = input.saves.map((s) => ({
    key: `save:${s.key}`,
    name: s.title ?? "Saved game",
    lines: [input.day(s.modified), blocksOf(blocks(s.size))],
    badge: "SAVE",
    glyph: "save",
    picture: s.picture,
  }));
  const matches: GamesItem[] = input.matches.map((m) => ({
    key: `match:${m.key}`, name: m.map, lines: [m.type, m.ended], badge: m.map, glyph: "match",
  }));
  return {
    header: { title: "HALO 2", line: playedLine(input.playedMs) },
    disc,
    lists: [{
      key: PICK.halo2,
      name: "Halo 2",
      badge: "H2",
      picture: input.boxArt,
      crop: BOX_ART_CROP,
      lines: [plural(saves.length, "cloud save", "cloud saves"), plural(matches.length, "recent match", "recent matches")],
      items: [uplink(), ...saves, ...matches],
    }],
  };
}

/** The disc's own tile (crates/apps/cli/src/live_art.rs `TITLE_IMAGES`). */
const TITLE_IMAGE = "title/image";

/** "18 Nov 2026" in the reader's own words. */
const day = (ms: number) => new Date(ms).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });

/** The Games screen's model, kept current. Call inside a component. */
export function createGamesModel(disc: Accessor<{ name: string } | null>, boxArt: Accessor<string | null>): Accessor<GamesModel> {
  const saves = createCloudSaves();
  return createMemo(() => {
    const me = identity.me();
    const s = live.state;
    const history = me ? gameHistory(s, me.xuid).map((h) => h.game) : null;
    const played = history ? history.reduce((ms, g) => ms + (g.ended_at ? Math.max(0, Date.parse(g.ended_at) - Date.parse(g.started_at)) : 0), 0) : null;
    const games = (history ?? []).filter((g) => g.ended_at).slice(0, RECENT_MATCHES);
    const t = now();
    return gamesModelFrom({
      disc: disc(),
      boxArt: boxArt() ?? gameImage(TITLE_IMAGE)?.url ?? null,
      signedIn: !!me,
      playedMs: played,
      matches: games.map((g) => ({ key: String(g.game_id), map: gameMapTitle(g), type: gameTypeLine(g), ended: ago(g.ended_at, t) })),
      saves: saves.rows().map((r: CloudSave & { title: string | null; picture: string | null }) => ({ key: r.dir, title: r.title, size: r.size, modified: r.modified, picture: r.picture })),
      day,
    });
  });
}
