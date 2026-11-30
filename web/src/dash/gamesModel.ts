// What the Games screen (src/xdash/games.ts) shows, from the site's own data
// (docs/live/web/dash-concepts.md): one row, Halo 2, its pod the
// box art. Its first line: badges to open an ISO (or play the one remembered
// in this browser), to use the editor and to open h2 Uplink. Its next lines,
// read only: the signed-in player's cloud saves, or what the cloud keeps.
// Each badge shows its kind's picture from Halo 2's menus (`GLYPH_ART`).

import { createMemo, type Accessor } from "solid-js";
import { blocks } from "../api/cloudsaves";
import type { CloudSave } from "../api/cloudsaves";
import { createCloudSaves } from "../state/cloudsaves";
import { gameHistory } from "../state/derive";
import { gameImage } from "../state/gameart";
import { identity } from "../state/identity";
import { live } from "../state/live";
import type { GamesItem, GamesModel, Glyph } from "../xdash/games";
import { STATS_NAME } from "../brand";

/** The disc's lines on the meta panel: set up, or how to set it up. */
export const DISC_LINES = {
  ready: (name: string) => [name, "Play in the browser,", "or use the editor"],
  none: ["Add your Halo 2 ISO", "to play in the browser,", "or use the editor"],
};

/** The box art's square in a Halo 2 pod: the cover's top middle, under the
 * Xbox banner (fractions of room/cover.webp, 540 x 760). */
export const BOX_ART_CROP = [0.15, 0.11, 0.6, 0.426] as const;

/** The keys `pick` gives back, for the dashboard to act on. */
export const PICK = { play: "play", open: "open", editor: "editor", uplink: "uplink" } as const;

/** What a player keeps in the cloud (docs/live/cloud-saves/live-cloud-saves.md,
 * "What is synced"), each kind with its icon: shown signed out, and for a
 * kind a signed-in player has none of. */
export const CLOUD_KINDS = [
  { key: "profiles", name: "Profiles", badge: "PROFILES", glyph: "profile", lines: ["Settings, controls,", "emblem and campaign"] },
  { key: "variants", name: "Game variants", badge: "VARIANTS", glyph: "variant", lines: ["The variants you", "saved in the game"] },
  { key: "campaign", name: "Campaign saves", badge: "CAMPAIGN", glyph: "campaign", lines: ["Save and Quit"] },
  { key: "settings", name: "Skulls and choices", badge: "SKULLS", glyph: "settings", lines: ["Collected skulls and", "per-profile choices"] },
] as const satisfies readonly { key: string; name: string; badge: string; glyph: Glyph; lines: readonly string[] }[];

/** Each kind's picture from Halo 2's own menus, as the server's game art
 * keys it (crates/apps/cli/src/live_art.rs `MENU_PICTURES`): drawn on the
 * kind's badges in place of its glyph when the server has the art. The
 * editor has no counterpart in the game's menus and keeps its glyph.
 * (docs/live/web/xdash/games.md, "The badges".) */
export const GLYPH_ART: Partial<Record<Glyph, string>> = {
  disc: "menu/profile/controller",
  stats: "menu/live_menu/standings",
  profile: "menu/profile/appearance",
  variant: "menu/live/variants",
  campaign: "menu/difficulty/heroic",
  settings: "menu/difficulty/legendary",
  save: "menu/live_menu/download",
};

/** A cloud save as the grid shows it: a game variant (its one payload is the
 * variant's 0x144 bytes) or another save. */
export interface SaveSlot { key: string; title: string | null; size: number; modified: number; picture: string | null; variant: boolean }

/** A variant container's one payload: 0x130 record and 0x14 signature. */
export const VARIANT_BYTES = 0x144;

/** "41 HOURS PLAYED", "35 MINUTES PLAYED", or the signed-out line. */
export function playedLine(ms: number | null): string {
  if (ms === null) return "NOT SIGNED IN";
  const minutes = Math.floor(ms / 60_000);
  if (minutes < 60) return `${minutes} ${minutes === 1 ? "MINUTE" : "MINUTES"} PLAYED`;
  const hours = Math.floor(minutes / 60);
  return `${hours} ${hours === 1 ? "HOUR" : "HOURS"} PLAYED`;
}

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** The model from plain data, for the dashboard and the tests. One row,
 * Halo 2. Its first line: a badge to open an ISO (to play it once one is
 * remembered), one for the editor once there is one, and one for h2 Uplink.
 * Its next lines, read only: the signed-in player's cloud saves, each kind
 * with its icon, or one slot for each kind the cloud keeps. */
export function gamesModelFrom(input: {
  disc: { name: string } | null;
  boxArt: string | null;
  signedIn: boolean;
  playedMs: number | null;
  saves: SaveSlot[];
  day: (ms: number) => string;
  /** A kind's picture from the game (`GLYPH_ART`), or null. */
  art?: (glyph: Glyph) => string | null;
}): GamesModel {
  const withArt = (it: GamesItem): GamesItem => {
    const url = it.glyph && input.art ? input.art(it.glyph) : null;
    return url ? { ...it, art: url } : it;
  };
  const items: GamesItem[] = [
    input.disc
      ? { key: PICK.play, name: "Play Halo 2", lines: ["in the browser", input.disc.name], badge: "PLAY", glyph: "disc" }
      : { key: PICK.open, name: "Open your ISO", lines: ["to play in the browser,", "or use the editor"], badge: "OPEN ISO", glyph: "disc" },
    ...(input.disc ? [{ key: PICK.editor, name: "Halo 2 editor", lines: ["Studio, on the", "room's PC"], badge: "EDITOR", glyph: "editor" as const }] : []),
    { key: PICK.uplink, name: STATS_NAME, lines: ["Games, players and", "leaderboards"], badge: "UPLINK", glyph: "stats" },
  ];
  const blocksOf = (n: number) => plural(n, "block", "blocks");
  const saved: GamesItem[] = input.saves.map((s) => ({
    key: `save:${s.key}`,
    name: s.title ?? (s.variant ? "Game variant" : "Saved game"),
    lines: [input.day(s.modified), blocksOf(blocks(s.size))],
    badge: s.variant ? "VARIANT" : "SAVE",
    glyph: s.variant ? "variant" : "save",
    picture: s.picture,
    inert: true,
  }));
  const kinds: GamesItem[] = CLOUD_KINDS.map((k) => ({
    key: `kind:${k.key}`, name: k.name, lines: [...k.lines], badge: k.badge, glyph: k.glyph, inert: true,
  }));
  const cloud = (input.signedIn && saved.length ? saved : kinds).map((it, i) => (i === 0 ? { ...it, newLine: true } : it));
  return {
    header: { title: "GAMES", line: playedLine(input.signedIn ? input.playedMs : null) },
    disc: {
      name: "Halo 2",
      badge: "H2",
      picture: input.boxArt,
      crop: BOX_ART_CROP,
      lines: input.disc ? DISC_LINES.ready(input.disc.name) : DISC_LINES.none,
      items: [...items, ...cloud].map(withArt),
    },
    lists: [],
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
    return gamesModelFrom({
      disc: disc(),
      boxArt: boxArt() ?? gameImage(TITLE_IMAGE)?.url ?? null,
      signedIn: !!me,
      playedMs: played,
      saves: saves.rows().map((r: CloudSave & { title: string | null; picture: string | null }) => ({
        key: r.dir, title: r.title, size: r.size, modified: r.modified, picture: r.picture,
        variant: r.files.filter((f) => f !== r.meta && f !== r.image).length === 1 && r.files.some((f) => f !== r.meta && f !== r.image && f.size === VARIANT_BYTES),
      })),
      day,
      art: (glyph) => {
        const key = GLYPH_ART[glyph];
        return key ? gameImage(key)?.url ?? null : null;
      },
    });
  });
}
