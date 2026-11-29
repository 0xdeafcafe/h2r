// Seton Kim's Xbox dashboard screens on the room's TV: the site's dashboard,
// with our own drawing (./dashboard.ts) behind it as the fallback. He designed the original Xbox dashboard's look
// (https://setonkim.com/xboxdashboard) and gave this project permission to
// use these designs: credited with a link to his site, non-commercial, his
// to review and to have removed at any time. The terms, and how to remove
// his work, are in docs/runtime/web-room.md, "Credits".
//
// Each screen is one of his 640 x 480 pictures (the plates in
// ../public/room/seton/) with our rows, our cover and our words painted where his
// mock-up had other people's work: a game's portrait, other games' names,
// their saved games. web/halo2/scripts/seton-plates.ts makes the plates from his
// pictures and paints those parts out, so none of it ships. This file holds
// where everything sits on each plate (PLATES) and paints what changes.

import type { Screen, Skin } from "./dashboard";
import type { Phase, RoomState } from "./roomState";

/** Four corners of a row on a plate: top left, top right, bottom right, bottom left. */
export type Quad = readonly [number, number, number, number, number, number, number, number];
export type Point = readonly [number, number];

export type PlateName = "home" | "games" | "saved" | "memory";

/** The pictures the skin paints from. */
export interface SetonArt {
  plates: Record<PlateName, CanvasImageSource>;
  /** Our cover for the picture orbs (public/room/cover.webp), once it has loaded. */
  cover: (CanvasImageSource & { width: number; height: number }) | null;
}

export const MONO = '"Share Tech Mono", "Andale Mono", "Menlo", monospace';
export const SQUARE = '"Michroma", "Eurostile", "Arial Black", sans-serif';

/** Where things sit on each plate, in the picture's pixels. */
export const PLATES = {
  /** His home screen, as he drew it. `games` is the orb that lights. */
  home: { games: [116, 268, 64] as const },
  /** His games list: eight bars, the picture orb on the left, a text plate under it. */
  games: {
    rows: [
      [279, 75, 484, 64, 485, 93, 279, 100],
      [278, 104, 486, 97, 487, 123, 278, 128.5],
      [277, 133, 488, 126, 489, 151.5, 277, 157],
      [277, 161, 491, 156, 492, 182.5, 277, 186.5],
      [276.5, 191, 494, 186.5, 495, 214, 276.5, 217],
      [276, 222, 497, 218.5, 498, 247.5, 276, 248.5],
      [275, 254, 502, 251.5, 503, 282.5, 275, 281.5],
      [275, 286.5, 505, 286, 506, 319, 275, 316.5],
    ] as readonly Quad[],
    text: 18,
    orb: [175.5, 163.5, 97] as const,
    /** The orb shows through this outline only: the list's frame and the text plate lie over it. */
    orbClip: [[60, 50], [264, 50], [264, 262], [190, 257], [96, 254], [60, 258]] as readonly Point[],
    cover: { tilt: -0.07, height: 1.62 },
    /** The text plate's inside, and its lines: a heading, then up to three lines, twice. */
    plate: [[64, 268], [254, 268], [258, 300], [264, 332], [266, 392], [52, 388], [57, 300]] as readonly Point[],
    words: { at: [66, 270] as const, turn: 0.012, slant: -0.085, heading: 15, body: 11.5, wide: 196, step: 12.4, gap: 21 },
  },
  /** His saved game screen: five pills, the picture orb on the right, a details plate under it. */
  saved: {
    rows: [
      [152, 73, 297, 64, 297, 88, 152, 98],
      [151, 106.5, 297, 98, 297, 124, 151, 131],
      [150, 139, 297, 132.5, 297, 156, 150, 161.5],
      [149, 171.5, 296, 166.5, 296, 190, 149, 194.5],
      [148, 205, 296, 202, 296, 225, 148, 228],
    ] as readonly Quad[],
    text: 16,
    orb: [418, 176, 80] as const,
    orbClip: null,
    cover: { tilt: 0.05, height: 1.6 },
    plate: [[284, 292], [297, 277], [486, 277], [512, 301], [514, 446], [284, 444]] as readonly Point[],
    words: { at: [286, 280] as const, turn: 0.028, slant: 0, label: 11, value: 20, wide: 222, step: 39 },
  },
  /** His memory screen, for the wait: the console's orb, and the plate under it. */
  memory: {
    plate: [[202, 329], [312, 329], [323, 343], [448, 343], [453, 352], [453, 409], [447, 415], [214, 415], [196, 397], [196, 338]] as readonly Point[],
    label: [205, 339] as const,
    title: [205, 359] as const,
    line: [448, 382] as const,
    bar: [214, 395, 232, 9] as const,
  },
} as const;

/** The plate a screen is painted on. */
export function plateOf(screen: Screen, phase: Phase): PlateName {
  if (screen === "home") return "home";
  if (screen === "wait") return "memory";
  return phase === "disc" ? "saved" : "games";
}

const HEADINGS: Record<Phase, string> = { title: "", nodisc: "", reading: "reading disc", disc: "", boot: "loading" };

type G = CanvasRenderingContext2D;

export function trace(g: G, points: readonly Point[]) {
  g.beginPath();
  points.forEach(([x, y], i) => (i ? g.lineTo(x, y) : g.moveTo(x, y)));
  g.closePath();
}

/** Paint in a row's own frame: its top left at the origin, `w` along its top edge and `h` down its left. */
export function onQuad(g: G, q: Quad, paint: (w: number, h: number) => void) {
  const [tlx, tly, trx, try_, , , blx, bly] = q;
  const w = Math.hypot(trx - tlx, try_ - tly), h = Math.hypot(blx - tlx, bly - tly);
  g.save();
  g.transform((trx - tlx) / w, (try_ - tly) / w, (blx - tlx) / h, (bly - tly) / h, tlx, tly);
  paint(w, h);
  g.restore();
}

/** Is a point inside a row? */
export function inQuad(q: Quad, x: number, y: number): boolean {
  const [tlx, tly, trx, try_, , , blx, bly] = q;
  const ux = trx - tlx, uy = try_ - tly, vx = blx - tlx, vy = bly - tly;
  const det = ux * vy - uy * vx;
  const a = ((x - tlx) * vy - (y - tly) * vx) / det, b = (ux * (y - tly) - uy * (x - tlx)) / det;
  return a >= 0 && a <= 1 && b >= -0.06 && b <= 1.06;
}

function spaced(g: G, px: number) {
  (g as G & { letterSpacing: string }).letterSpacing = `${px}px`;
}

/** Words set to fit `room`: narrowed, never past it. */
function fit(g: G, text: string, x: number, y: number, room: number) {
  const wide = g.measureText(text).width;
  if (wide <= room) { g.fillText(text, x, y); return; }
  g.save();
  g.translate(x, y);
  g.scale(room / wide, 1);
  g.fillText(text, 0, 0);
  g.restore();
}

/** One row's bar, in the manner of the plate it sits on: `lit` is the chosen row, `empty` a row with nothing on it. */
export function bar(g: G, plate: "games" | "saved", q: Quad, label: string, look: "idle" | "lit" | "empty") {
  const size = PLATES[plate].text;
  onQuad(g, q, (w, h) => {
    g.beginPath();
    if (plate === "saved") g.roundRect(-1, -1, w + 2, h + 2, h * 0.3);
    else {
      const cut = 7;
      g.moveTo(-1, -1); g.lineTo(w - cut, -1); g.lineTo(w + 1, cut); g.lineTo(w + 1, h + 1); g.lineTo(cut, h + 1); g.lineTo(-1, h - cut);
      g.closePath();
    }
    const face = g.createLinearGradient(0, 0, 0, h);
    if (look === "lit" && plate === "saved") { face.addColorStop(0, "#fbffd2"); face.addColorStop(0.45, "#e2f884"); face.addColorStop(1, "#9ecd3a"); }
    else if (look === "lit") { face.addColorStop(0, "#fdff58"); face.addColorStop(0.5, "#f0f220"); face.addColorStop(1, "#bccb0c"); }
    else if (plate === "saved") { face.addColorStop(0, "#3d7c25"); face.addColorStop(0.18, "#275a16"); face.addColorStop(1, "#143a0b"); }
    else { face.addColorStop(0, "#3f8f24"); face.addColorStop(0.22, "#2f7419"); face.addColorStop(1, "#1d520f"); }
    if (look === "lit") { g.shadowColor = plate === "saved" ? "rgba(226,255,130,.9)" : "rgba(255,255,60,.85)"; g.shadowBlur = 9; }
    g.fillStyle = face;
    g.fill();
    g.shadowBlur = 0;
    g.lineWidth = look === "lit" ? 1.4 : 1;
    g.strokeStyle = look === "lit" ? (plate === "saved" ? "#f8ffcc" : "#ffff96") : "rgba(150,228,92,.55)";
    g.stroke();
    if (look === "empty") { g.fillStyle = "rgba(2,14,1,.5)"; g.fill(); return; }
    if (!label) return;
    g.font = `${size}px ${MONO}`;
    spaced(g, plate === "saved" ? 0.5 : 0.9);
    g.textAlign = "left";
    g.textBaseline = "middle";
    g.fillStyle = look === "lit" ? (plate === "saved" ? "#1b3a09" : "#4a5608") : "#d6efae";
    const inset = plate === "saved" ? 12 : 17;
    fit(g, label, inset, h * 0.54, w - inset - 12);
    spaced(g, 0);
  });
}

/** The glass of a picture orb with nothing in it: what the plates carry where his mock-up had a portrait. */
export function orbGlass(g: G, at: readonly [number, number, number], clip: readonly Point[] | null) {
  const [cx, cy, r] = at;
  g.save();
  if (clip) { trace(g, clip); g.clip(); }
  g.beginPath();
  g.arc(cx, cy, r, 0, Math.PI * 2);
  const glass = g.createRadialGradient(cx - r * 0.2, cy - r * 0.25, r * 0.05, cx, cy, r);
  glass.addColorStop(0, "#3f9a22");
  glass.addColorStop(0.5, "#22690f");
  glass.addColorStop(0.86, "#114607");
  glass.addColorStop(1, "#44a524");
  g.fillStyle = glass;
  g.fill();
  g.restore();
}

/** Our cover inside a picture orb, under the orb's own shine. */
function orbPicture(g: G, at: readonly [number, number, number], clip: readonly Point[] | null, look: { tilt: number; height: number }, cover: SetonArt["cover"]) {
  const [cx, cy, r] = at;
  g.save();
  if (clip) { trace(g, clip); g.clip(); }
  g.beginPath();
  g.arc(cx, cy, r, 0, Math.PI * 2);
  g.clip();
  if (cover) {
    const h = r * look.height, w = (h * cover.width) / cover.height;
    g.save();
    g.translate(cx, cy + r * 0.02);
    g.rotate(look.tilt);
    g.shadowColor = "rgba(0,12,0,.85)";
    g.shadowBlur = 14;
    g.drawImage(cover, -w / 2, -h / 2, w, h);
    g.shadowBlur = 0;
    g.strokeStyle = "rgba(190,255,130,.55)";
    g.lineWidth = 1;
    g.strokeRect(-w / 2, -h / 2, w, h);
    g.restore();
    // The glass tints what it holds.
    g.globalCompositeOperation = "multiply";
    g.fillStyle = "#c4f6a2";
    g.fillRect(cx - r, cy - r, r * 2, r * 2);
    g.globalCompositeOperation = "source-over";
  }
  const dark = g.createRadialGradient(cx, cy, r * 0.55, cx, cy, r);
  dark.addColorStop(0, "rgba(0,20,0,0)");
  dark.addColorStop(1, "rgba(0,24,0,.6)");
  g.fillStyle = dark;
  g.fillRect(cx - r, cy - r, r * 2, r * 2);
  g.globalCompositeOperation = "screen";
  const shine = g.createRadialGradient(cx - r * 0.5, cy - r * 0.56, 0, cx - r * 0.5, cy - r * 0.56, r * 0.72);
  shine.addColorStop(0, "rgba(214,255,150,.5)");
  shine.addColorStop(0.5, "rgba(130,255,70,.16)");
  shine.addColorStop(1, "rgba(90,255,40,0)");
  g.fillStyle = shine;
  g.fillRect(cx - r, cy - r, r * 2, r * 2);
  g.lineWidth = r * 0.07;
  g.strokeStyle = "rgba(170,255,90,.34)";
  g.beginPath();
  g.arc(cx, cy, r * 0.93, 0.25, 1.35);
  g.stroke();
  g.lineWidth = 2.5;
  g.strokeStyle = "rgba(186,255,104,.75)";
  g.beginPath();
  g.arc(cx, cy, r - 1, 0, Math.PI * 2);
  g.stroke();
  g.globalCompositeOperation = "source-over";
  g.restore();
}

/** Break words into lines no wider than `room`, at most `most` of them. */
function wrapped(g: G, text: string, room: number, most: number): string[] {
  const lines: string[] = [];
  let line = "";
  for (const word of text.split(/\s+/).filter(Boolean)) {
    const next = line ? `${line} ${word}` : word;
    if (line && g.measureText(next).width > room) { lines.push(line); line = word; } else line = next;
  }
  if (line) lines.push(line);
  return lines.slice(0, most);
}

/** The games list's text plate: two headings, a few lines under each. */
function gamesWords(g: G, blocks: readonly (readonly [string, string])[]) {
  const w = PLATES.games.words;
  g.save();
  g.translate(w.at[0], w.at[1]);
  g.transform(1, 0, w.slant, 1, 0, 0);
  g.rotate(w.turn);
  g.textAlign = "left";
  g.textBaseline = "top";
  let y = 0;
  for (const [heading, body] of blocks) {
    g.font = `${w.heading}px ${MONO}`;
    spaced(g, 1);
    g.fillStyle = "#b9ea6c";
    fit(g, `${heading.toUpperCase()}:`, 0, y, w.wide);
    y += w.heading + 3;
    g.font = `${w.body}px ${MONO}`;
    spaced(g, 0.6);
    g.fillStyle = "#e9f8dc";
    for (const line of wrapped(g, body.toUpperCase(), w.wide, 3)) { g.fillText(line, -2, y); y += w.step; }
    y += w.gap - w.step;
  }
  spaced(g, 0);
  g.restore();
}

/** The saved game's details plate: a small label over each value. */
function savedWords(g: G, fields: readonly (readonly [string, string])[]) {
  const w = PLATES.saved.words;
  g.save();
  g.translate(w.at[0], w.at[1]);
  g.rotate(w.turn);
  g.textAlign = "left";
  g.textBaseline = "top";
  fields.slice(0, 4).forEach(([label, value], i) => {
    const y = i * w.step;
    g.font = `${w.label}px ${MONO}`;
    spaced(g, 0.8);
    g.fillStyle = "#8fcf4c";
    g.fillText(`${label.toUpperCase()}:`, 1, y);
    g.font = `${w.value}px ${MONO}`;
    spaced(g, 0.8);
    g.fillStyle = "#eefcea";
    fit(g, value.toUpperCase(), 0, y + w.label + 3, w.wide);
  });
  spaced(g, 0);
  g.restore();
}

/** The wait's plate: what is happening, the disc's name, one line and a bar. */
function memoryWords(g: G, s: RoomState, seconds: number) {
  const m = PLATES.memory;
  g.textAlign = "left";
  g.textBaseline = "alphabetic";
  g.font = `9.5px ${SQUARE}`;
  spaced(g, 1.4);
  g.fillStyle = "#b6f04a";
  g.fillText(HEADINGS[s.phase], m.label[0], m.label[1]);
  g.font = `19px ${SQUARE}`;
  spaced(g, 1);
  g.fillStyle = "#e9f24c";
  g.shadowColor = "rgba(200,255,60,.5)";
  g.shadowBlur = 6;
  fit(g, (s.title || "your disc").toLowerCase(), m.title[0], m.title[1] + 6, 240);
  g.shadowBlur = 0;
  // One line, as his are: the label in green, its value in white, set from the right.
  const [label = "", value = ""] = s.note.split("·").map((part) => part.trim().toUpperCase());
  g.font = `13px ${MONO}`;
  spaced(g, 0.5);
  const room = 236;
  const valueWide = Math.min(g.measureText(value).width, room * 0.55);
  if (value) { g.fillStyle = "#f2fff0"; fit(g, value, m.line[0] - valueWide, m.line[1], valueWide); }
  const labelText = value ? `${label}:` : label;
  const labelWide = Math.min(g.measureText(labelText).width, room - valueWide - 8);
  g.fillStyle = "#a9df3e";
  fit(g, labelText, m.line[0] - valueWide - (value ? 8 : 0) - labelWide, m.line[1], labelWide);
  spaced(g, 0);
  // The bar: as far as the read has got, or a sweep while it cannot say.
  const [bx, by, bw, bh] = m.bar;
  g.beginPath();
  g.roundRect(bx, by, bw, bh, 2);
  g.fillStyle = "rgba(2,18,0,.7)";
  g.fill();
  g.lineWidth = 1;
  g.strokeStyle = "rgba(150,230,90,.7)";
  g.stroke();
  const sweep = 0.3, p = s.progress;
  const at = p === null ? ((seconds * 0.8) % 1) * (1 + sweep) - sweep : 0;
  const from = Math.max(0, at), to = p === null ? Math.min(1, at + sweep) : Math.min(1, Math.max(0, p));
  if (to > from) {
    g.fillStyle = "#e6f43a";
    g.fillRect(bx + 2 + from * (bw - 4), by + 2, (to - from) * (bw - 4), bh - 4);
  }
}

/** A row's name on his screens: the page's own words for it. */
const named = (row: RoomState["rows"][number]) => (row.plain ?? row.label).toUpperCase();

export function makeSkin(art: SetonArt): Skin {
  return {
    draw(g, s, screen, seconds) {
      const name = plateOf(screen, s.phase);
      g.globalAlpha = 1;
      g.globalCompositeOperation = "source-over";
      g.clearRect(0, 0, 640, 480);
      g.drawImage(art.plates[name], 0, 0, 640, 480);
      if (name === "home") {
        if (s.phase === "title") {
          // Before Start the set idles on his home screen, dimmed.
          g.fillStyle = "rgba(0,6,0,.42)";
          g.fillRect(0, 0, 640, 480);
        } else {
          // Games is the way in: it glows, slowly.
          const [cx, cy, r] = PLATES.home.games;
          const lit = 0.3 + 0.12 * Math.sin(seconds * 1.9);
          const halo = g.createRadialGradient(cx, cy, r * 0.2, cx, cy, r * 1.25);
          halo.addColorStop(0, `rgba(236,255,150,${lit})`);
          halo.addColorStop(0.7, `rgba(150,255,70,${lit * 0.45})`);
          halo.addColorStop(1, "rgba(120,255,50,0)");
          g.globalCompositeOperation = "screen";
          g.fillStyle = halo;
          g.fillRect(cx - r * 1.3, cy - r * 1.3, r * 2.6, r * 2.6);
          g.globalCompositeOperation = "source-over";
        }
        return;
      }
      if (name === "memory") { memoryWords(g, s, seconds); return; }
      const plate = PLATES[name];
      plate.rows.forEach((q, i) => {
        const row = s.rows[i];
        if (!row) { if (name === "games") bar(g, name, q, "", "empty"); return; }
        if (row.off) g.globalAlpha = 0.45;
        bar(g, name, q, named(row), i === s.sel && !row.off ? "lit" : "idle");
        g.globalAlpha = 1;
      });
      orbPicture(g, plate.orb, plate.orbClip, plate.cover, art.cover);
      const chosen = s.rows[s.sel];
      if (name === "games") {
        gamesWords(g, [
          ["Your own disc", "Slide your own Halo 2 disc in. Nothing is uploaded; it stays on your machine."],
          ...(chosen ? [[named(chosen), chosen.hint ?? s.note] as const] : []),
        ]);
      } else {
        const [source = "", contents = ""] = s.note.split("·").map((part) => part.trim());
        savedWords(g, [
          ["Game", s.title],
          ["Source", source],
          ["Contents", contents],
          ...(chosen ? [[named(chosen), chosen.hint ?? ""] as const] : []),
        ]);
      }
    },
    rowAt(x, y, s, screen) {
      if (screen !== "list") return -1;
      const rows = PLATES[plateOf(screen, s.phase) as "games" | "saved"].rows;
      return rows.findIndex((q, i) => i < s.rows.length && inQuad(q, x, y));
    },
    moves(s, screen) {
      return screen === "wait" ? s.progress === null : screen === "home" && s.phase !== "title";
    },
  };
}
