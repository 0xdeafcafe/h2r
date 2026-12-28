// Where the sites live. The stats site is Halo 2's, under /games/ so
// another game's (Halo 1's) can sit beside it. The servers know the same
// root (crates/live/live-server/src/page_meta.rs, STATS_ROOT) for link previews
// and the old /stats redirect.

/** Each game's stats site sits under this. Alone, it goes to Halo 2's. */
export const GAMES_ROOT = "/games";

/** The stats site (STATS_NAME): Halo 2's games, players and leaderboards. */
export const STATS_ROOT = `${GAMES_ROOT}/halo2`;

/** Where the stats site lived first; its links redirect to STATS_ROOT. */
export const OLD_STATS_ROOT = "/stats";

/** h2r in the browser's public files (web/public/halo2/: the manifest,
 *  the heavy files, the game's modules, Studio's): served from here. The
 *  page itself is the room's (ROOMS); an old link to a page here
 *  (`/halo2/`, `/halo2/editor/`) goes on to the room or Studio. */
export const PLAY_ROOT = "/halo2/";

/** The room with the Xbox, the TV and the PC (src/halo2/, docs/apps/h2-web/web-room.md):
 *  either name opens it, and the room keeps the one the visitor used. */
export const ROOMS = ["/couch", "/sofa"] as const;
export type RoomRoot = (typeof ROOMS)[number];

/** Where in the room an address puts you: the room, Halo 2 playing on its
 *  TV (`<room>/halo2`), or Studio on its PC (`<room>/halo2/edit`, which
 *  goes on to STUDIO_PAGE). */
export type RoomAt = "room" | "play" | "edit";

/** Studio in the browser's page, a page of its own (web/ick.html). The
 *  servers answer its older addresses (`<room>/halo2/edit`,
 *  `/halo2/editor`) and `/ick/` with a redirect here (page_meta.rs,
 *  EDITOR_PAGE); the app sends on any that reach it. */
export const STUDIO_PAGE = "/ick";

/** Where `path` is in the room, or null outside it. An address under a
 *  room that names nothing there is the room. */
export function roomOf(path: string): { root: RoomRoot; at: RoomAt } | null {
  const root = ROOMS.find((r) => path === r || path.startsWith(`${r}/`));
  if (!root) return null;
  const rest = path.slice(root.length).replace(/\/+$/, "");
  if (rest === "/halo2") return { root, at: "play" };
  if (rest === "/halo2/edit" || rest.startsWith("/halo2/edit/")) return { root, at: "edit" };
  return { root, at: "room" };
}

/** The address of a place in the room under `root`. */
export const roomPath = (root: RoomRoot, at: RoomAt): string =>
  at === "edit" ? STUDIO_PAGE : at === "play" ? `${root}/halo2` : root;

/** Where an old link to a page under PLAY_ROOT goes now: Studio's to
 *  Studio, the rest to the room. */
export const movedPlayPath = (path: string): string =>
  /^\/halo2\/editor(\/|$)/.test(path) ? STUDIO_PAGE : ROOMS[0];

/** Whether `path` is h2r in the browser's: the room, or under PLAY_ROOT. */
export const isPlayPath = (path: string): boolean =>
  roomOf(path) !== null || path === PLAY_ROOT.slice(0, -1) || path.startsWith(PLAY_ROOT);

export const LIVE_ADMIN = "/dash/admin";
export const DASH_PLAYERS = "/dash/players";

/** A Live account's profile on the dashboard. */
export const dashboardPlayerHref = (tag: string): string => `${DASH_PLAYERS}/${encodeURIComponent(tag)}`;

/** A page of the stats site: `statsPath("/players/x")` is
 *  `/games/halo2/players/x`; no argument is its home. */
export const statsPath = (page = ""): string => `${STATS_ROOT}${page}`;

/** The same page under STATS_ROOT for a path under OLD_STATS_ROOT, or
 *  null for any other path. Query and hash are the caller's to keep. */
export function movedStatsPath(path: string): string | null {
  if (path !== OLD_STATS_ROOT && !path.startsWith(`${OLD_STATS_ROOT}/`)) return null;
  const rest = path.slice(OLD_STATS_ROOT.length);
  return statsPath(rest === "/" ? "" : rest);
}

export const GAME_VIEWER_ID = "game-viewer";
const GAME_VIEWER_HASH = `#${GAME_VIEWER_ID}`;

export function gameHref(game: string, options?: { player?: string }): string {
  const path = statsPath(`/games/${encodeURIComponent(game)}`);
  return options?.player ? `${path}?player=${encodeURIComponent(options.player)}` : path;
}

/** Whole films open in Game Details. Shared clips keep their distinct URL. */
export function theaterHref(game: string, clip?: string): string {
  return clip === undefined
    ? gameHref(game) + GAME_VIEWER_HASH
    : `/theater/${encodeURIComponent(game)}/clip/${encodeURIComponent(clip)}`;
}

export function movedTheaterPath(path: string, search = ""): string | null {
  const match = /^\/theater\/([^/]+)\/?$/.exec(path);
  return match ? statsPath(`/games/${match[1]}`) + search + GAME_VIEWER_HASH : null;
}

export function clipShareUrl(origin: string, game: string, clip: string): string {
  return new URL(theaterHref(game, clip), origin).toString();
}
