// Where the stats site lives (src/routes.ts), its old address, and the
// servers' copy of the same root (crates/live/live-server/src/page_meta.rs).

import { describe, expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { dashboardPlayerHref, GAMES_ROOT, OLD_STATS_ROOT, STATS_ROOT, gameHref, movedStatsPath, movedTheaterPath, statsPath, theaterHref, ROOMS, STUDIO_PAGE, isPlayPath, movedPlayPath, roomOf, roomPath } from "../src/routes";

const ROOT = resolve(import.meta.dir, "../..");

test("a Live account link opens the dashboard player and encodes the gamertag", () => {
  expect(dashboardPlayerHref("Sneaky Pete")).toBe("/dash/players/Sneaky%20Pete");
  expect(dashboardPlayerHref("R&D #1")).toBe("/dash/players/R%26D%20%231");
});

describe("the stats site's address", () => {
  test("it is Halo 2's, under /games", () => {
    expect(STATS_ROOT).toBe("/games/halo2");
    expect(STATS_ROOT.startsWith(`${GAMES_ROOT}/`)).toBe(true);
    expect(statsPath()).toBe("/games/halo2");
    expect(statsPath("/players/x")).toBe("/games/halo2/players/x");
  });

  test("the old /stats pages move to the same page", () => {
    expect(movedStatsPath("/stats")).toBe("/games/halo2");
    expect(movedStatsPath("/stats/")).toBe("/games/halo2");
    expect(movedStatsPath("/stats/players/Two%20Words/career")).toBe("/games/halo2/players/Two%20Words/career");
    expect(movedStatsPath("/stats/games/abc/3d")).toBe("/games/halo2/games/abc/3d");
    for (const not of ["/", "/statsx", "/games/halo2", "/dash/stats", "/v1/stats/summary"]) expect(movedStatsPath(not)).toBeNull();
  });

  test("the servers know the same addresses", () => {
    const rs = readFileSync(join("crates/live/live-server/src/page_meta.rs"), "utf8");
    expect(rs).toContain(`pub const STATS_ROOT: &str = "${STATS_ROOT}";`);
    expect(rs).toContain(`pub const OLD_STATS_ROOT: &str = "${OLD_STATS_ROOT}";`);
    // The Worker is sent the old pages (to redirect them) and the new.
    const toml = readFileSync(join("crates/live/live-worker/wrangler.toml"), "utf8");
    for (const p of [`"${OLD_STATS_ROOT}"`, `"${OLD_STATS_ROOT}/*"`, `"${GAMES_ROOT}"`, `"${GAMES_ROOT}/*"`]) expect(toml).toContain(p);
    // The editor's page too, and its older addresses, which the servers redirect.
    expect(rs).toContain(`pub const EDITOR_PAGE: &str = "${STUDIO_PAGE}";`);
    expect(rs).toContain('OLD_EDITOR_PAGES: [&str; 3] = ["/couch/halo2/edit", "/sofa/halo2/edit", "/halo2/editor"]');
    for (const p of [STUDIO_PAGE, "/couch", "/sofa", "/halo2/editor"]) {
      expect(toml).toContain(`"${p}"`);
      expect(toml).toContain(`"${p}/*"`);
    }
    // Vite and the static assets serve `ick.html` at that address.
    expect(existsSync(join(`web/${STUDIO_PAGE.slice(1)}.html`))).toBe(true);
  });

  test("the app redirects the old root and /games, replacing the entry", () => {
    const src = readFileSync(join("web/src/index.tsx"), "utf8");
    expect(src).toContain("<Route path={[OLD_STATS_ROOT, `${OLD_STATS_ROOT}/*rest`]} component={OldStats} />");
    expect(src).toContain('<Route path="/theater/:id" component={OldTheater} />');
    expect(src).toContain("<Route path={GAMES_ROOT} component={() => <Navigate href={STATS_ROOT} />} />");
  });
});

describe("whole-film links", () => {
  test("the old URL and Watch in Theater lead to the Game Details viewer", () => {
    expect(movedTheaterPath("/theater/abc")).toBe(theaterHref("abc"));
    expect(movedTheaterPath("/theater/a%2Fb/", "?t=2.5&view=3d"))
      .toBe("/games/halo2/games/a%2Fb?t=2.5&view=3d#game-viewer");
  });

  test("shared clips keep their separate link and playback range", () => {
    expect(movedTheaterPath("/theater/abc/clip/xyz")).toBeNull();
    expect(theaterHref("abc", "xyz")).toBe("/theater/abc/clip/xyz");
    expect(movedTheaterPath("/theater/")).toBeNull();
  });
});

function join(p: string): string {
  return resolve(ROOT, p);
}

test("game links encode the game id and opening player", () => {
  expect(gameHref("g/1")).toBe("/games/halo2/games/g%2F1");
  expect(gameHref("g/1", { player: "Two & Co" })).toBe("/games/halo2/games/g%2F1?player=Two%20%26%20Co");
});

describe("the room's addresses", () => {
  test("either name opens the room, the game on its TV, or Studio on its PC", () => {
    for (const root of ROOMS) {
      expect(roomOf(root)).toEqual({ root, at: "room" });
      expect(roomOf(`${root}/`)).toEqual({ root, at: "room" });
      expect(roomOf(`${root}/halo2`)).toEqual({ root, at: "play" });
      expect(roomOf(`${root}/halo2/`)).toEqual({ root, at: "play" });
      expect(roomOf(`${root}/halo2/edit`)).toEqual({ root, at: "edit" });
      expect(roomOf(`${root}/halo2/edit/`)).toEqual({ root, at: "edit" });
      expect(roomOf(`${root}/anything`)).toEqual({ root, at: "room" });
    }
    expect(roomOf("/couches")).toBeNull();
    expect(roomOf("/")).toBeNull();
    expect(roomOf("/halo2/")).toBeNull();
  });

  test("a place's address keeps the room's name, and Studio has one page", () => {
    expect(roomPath("/sofa", "room")).toBe("/sofa");
    expect(roomPath("/sofa", "play")).toBe("/sofa/halo2");
    expect(roomPath("/sofa", "edit")).toBe(STUDIO_PAGE);
    expect(STUDIO_PAGE).toBe("/ick");
  });

  test("old links to /halo2/ go to the room, and its editor's to Studio", () => {
    expect(movedPlayPath("/halo2")).toBe("/couch");
    expect(movedPlayPath("/halo2/")).toBe("/couch");
    expect(movedPlayPath("/halo2/editor/")).toBe(STUDIO_PAGE);
    expect(movedPlayPath("/halo2/editor")).toBe(STUDIO_PAGE);
    expect(movedPlayPath("/halo2/editorial")).toBe("/couch");
  });

  test("the page's colour covers the room and the old addresses", () => {
    for (const p of ["/couch", "/sofa/halo2", "/halo2/", "/halo2"]) expect(isPlayPath(p)).toBe(true);
    for (const p of ["/", "/dash/games", "/couchx"]) expect(isPlayPath(p)).toBe(false);
  });
});
