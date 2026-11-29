// The browser half of seton-plates.mjs: turns four of Seton Kim's dashboard
// pictures into the plates src/setonSkin.ts paints on. His mock-ups hold
// other people's work (a game's portrait, other games' names, their saved
// games); `clean` paints those parts out with the plate's own colours and
// empty rows, so the files the page ships hold his design and nothing else.
// `preview` paints a finished screen for a state, for looking at.

import { PLATES, bar, makeSkin, orbGlass, plateOf, trace, type PlateName, type Point, type Quad, type SetonArt } from "../src/setonSkin";
import { screenOf } from "../src/dashboard";
import type { RoomState } from "../src/roomState";

type G = CanvasRenderingContext2D;

function load(url: string): Promise<HTMLImageElement> {
  return new Promise((done, failed) => {
    const image = new Image();
    image.onload = () => done(image);
    image.onerror = () => failed(new Error("could not read a picture"));
    image.src = url;
  });
}

function canvas(): [HTMLCanvasElement, G] {
  const c = document.createElement("canvas");
  c.width = 640;
  c.height = 480;
  return [c, c.getContext("2d", { willReadFrequently: true })!];
}

/** The plate's colour about a point. */
function colourAt(g: G, [x, y]: Point): string {
  const px = g.getImageData(Math.round(x) - 2, Math.round(y) - 2, 5, 5).data;
  const sum = [0, 0, 0];
  for (let i = 0; i < px.length; i += 4) for (let c = 0; c < 3; c++) sum[c]! += px[i + c]!;
  return `rgb(${sum.map((v) => Math.round(v / 25)).join(",")})`;
}

/** Fill an outline with the plate's own colour, run between two clear points of it, its edge softened. */
function smudge(g: G, outline: readonly Point[], from: Point, to: Point) {
  const run = g.createLinearGradient(from[0], from[1], to[0], to[1]);
  run.addColorStop(0, colourAt(g, from));
  run.addColorStop(1, colourAt(g, to));
  g.save();
  g.filter = "blur(1.2px)";
  trace(g, outline);
  g.fillStyle = run;
  g.fill();
  g.restore();
}

/** Empty rows over his: the ground between two rows first, so no lit row's glow is left. */
function rows(g: G, plate: "games" | "saved", between: Point) {
  const ground = colourAt(g, between);
  const grown = (q: Quad, by: number): Point[] => [[q[0] - by, q[1] - by], [q[2] + by, q[3] - by], [q[4] + by, q[5] + by], [q[6] - by, q[7] + by]];
  for (const q of PLATES[plate].rows) {
    g.save();
    g.filter = "blur(1px)";
    trace(g, grown(q, 3.5));
    g.fillStyle = ground;
    g.fill();
    g.restore();
  }
  for (const q of PLATES[plate].rows) bar(g, plate, q, "", "idle");
}

const CLEAN: Record<PlateName, (g: G) => void> = {
  home: () => {},
  games: (g) => {
    rows(g, "games", [300, 131]);
    orbGlass(g, PLATES.games.orb, PLATES.games.orbClip);
    smudge(g, PLATES.games.plate, [242, 284], [240, 381]);
  },
  saved: (g) => {
    rows(g, "saved", [222, 100]);
    orbGlass(g, PLATES.saved.orb, PLATES.saved.orbClip);
    smudge(g, PLATES.saved.plate, [498, 316], [452, 426]);
  },
  memory: (g) => smudge(g, PLATES.memory.plate, [216, 378], [436, 359]),
};

/** One of his pictures in, the plate out, as a WebP data URL. */
export async function clean(name: PlateName, picture: string): Promise<string> {
  const [c, g] = canvas();
  g.drawImage(await load(picture), 0, 0, 640, 480);
  CLEAN[name](g);
  return c.toDataURL("image/webp", 0.93);
}

const ROWS = {
  nodisc: [
    { label: "OPEN DISC IMAGE", hint: "An .iso or .xiso of your own disc" },
    { label: "OPEN GAME FOLDER", hint: "A folder with default.xbe and the maps folder" },
    { label: "EDITOR", hint: "Edit your own maps' tags, in the browser" },
  ],
  disc: [
    { label: "HALO 2", plain: "Play", hint: "Load the game from your disc" },
    { label: "MEMORY", plain: "Browse tags", hint: "13 maps on this disc" },
    { label: "MUSIC", plain: "Music", hint: "Turn the menu music on or off" },
    { label: "XBOX LIVE", plain: "h2 live", hint: "Games, players and maps at live.forbes.red" },
    { label: "SETTINGS", plain: "Open another disc", hint: "Pick a different image or folder" },
  ],
};

/** The states `preview` paints, by name. */
export const PREVIEWS: Record<string, { state: RoomState; list?: boolean }> = {
  title: { state: { phase: "title", rows: [{ label: "PRESS START" }], sel: 0, title: "", note: "Press start", progress: null } },
  home: { state: { phase: "nodisc", rows: ROWS.nodisc, sel: 0, title: "", note: "Insert a disc, or drop one on the page", progress: null } },
  choose: { state: { phase: "nodisc", rows: ROWS.nodisc, sel: 0, title: "", note: "Insert a disc, or drop one on the page", progress: null }, list: true },
  disc: { state: { phase: "disc", rows: ROWS.disc, sel: 0, title: "Halo 2", note: "Disc image  ·  13 maps", progress: null } },
  reading: { state: { phase: "reading", rows: [], sel: 0, title: "", note: "Map 6 of 13 · coagulation.map", progress: 5 / 13 } },
  boot: { state: { phase: "boot", rows: ROWS.disc, sel: 0, title: "Halo 2", note: "", progress: 0.7 } },
};

/** A finished screen for a named state, from plates as data URLs, as a PNG data URL. */
export async function preview(name: string, plates: Record<PlateName, string>, cover: string, fonts: Record<string, string>): Promise<string> {
  for (const [family, url] of Object.entries(fonts)) {
    const face = new FontFace(family, `url(${url})`);
    document.fonts.add(await face.load());
  }
  await document.fonts.load('16px "Michroma"');
  const art: SetonArt = {
    plates: Object.fromEntries(await Promise.all(Object.entries(plates).map(async ([key, url]) => [key, await load(url)]))) as SetonArt["plates"],
    cover: await load(cover),
  };
  const { state, list } = PREVIEWS[name]!;
  const [c, g] = canvas();
  makeSkin(art).draw(g, state, screenOf(state.phase, !!list), 1.2);
  void plateOf;
  return c.toDataURL("image/png");
}
