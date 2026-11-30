// The Games screen (docs/live/web/xdash.md, "The Games screen"): the
// replica's first menu behind the main menu, after the retail Memory
// screen's list of the titles on a disk (x_memory3.xap, theFilesMenu). It is
// a level of its own at the retail files level's place: its shell and its
// viewpoint are that level's numbers. On it, built from the kit: a header
// plate, a column of title tiles (a pod with the game's picture, a name bar
// and its lines), the selected title's panel (its section bars, and the
// highlighted section's rows beside them), and the B and A pods.
//
// The retail screen's own meshes (Memory_Files2.xip) are not among the
// reference files, so every place and size on the picture below is set by
// eye against the retail captures of the Memory screen, and says so.

import * as THREE from "three";
import { Builder, type Bar, createKitMaterials, dataText, type KitMaterials, type Pod, pictureRig } from "./kit";
import { fadeWithLevel, type Level } from "./level";
import type { Viewpoint } from "./scene";
import { createWall, type Shell, WALL } from "./wall";

/** The retail files level (x_memory3.xap, theFilesMenu): its viewpoint
 * (fileListView) and its shell's transform. */
export const FILES_LEVEL = {
  viewpoint: {
    position: [34.529999, 15.29, -212.300003],
    orientation: [-0.2393, 0.9709, -0.003803, -0.03274],
    fov: 1.287,
  } satisfies Viewpoint,
  /** fileDetailView, which the retail binds for a title's file menu. */
  detailView: {
    position: [34.389999, 15.3, -212.899994],
    orientation: [-0.002557, 1, 0.00004, -0.1197],
    fov: 1.287,
  } satisfies Viewpoint,
  /** The shell: scale 2.4672 at (34.56, 15.22, -214.2), swaying with
   * theMemoryMenuWaver (rpm 0.75, the Waver's field pi/4). */
  shell: {
    ...WALL,
    scale: 2.4672,
    centre: [34.559999, 15.22, -214.199997],
    // The Inner_cell mesh isn't among the reference files: its tile counts
    // are set by eye against the Memory screen's capture (the cells' size).
    tiles: [32, 16],
  } satisfies Shell,
} as const;

/** How far in front of the eye the picture's plane sits (scene units):
 * inside the shell (its far wall is 4.4 ahead). Set by eye; the plane's
 * pixels land where the capture's do whatever the depth. */
export const PICTURE_DEPTH = 1.6;

/** An Inline's first fade in, per second (CInline::Render: `(now - timeOfLoad) * 0.5`). */
export const INLINE_FADE = 0.5;

/** A section of a title's panel: its bar's word, and the rows it lists. */
export interface Section {
  key: string;
  label: string;
  /** A line or two under the bars about what A does here. */
  note: string;
  rows: { label: string; meta?: string }[];
  /** What the rows say when there are none. */
  empty: string;
}

/** A title in the column: its name, the lines under it, its sections. */
export interface Title {
  key: string;
  name: string;
  /** A short word for the pod until the title's picture arrives ("H2"). */
  badge?: string;
  lines: string[];
  sections: Section[];
}

/** What the screen shows. */
export interface GamesModel {
  /** The header's big word, and the line above it (the retail TOTAL and FREE). */
  header: { title: string; line: string };
  titles: Title[];
}

/** Where the screen's focus is: the column of titles or the title's panel. */
export type GamesFocus = "titles" | "panel";

export type GamesInput = "up" | "down" | "left" | "right" | "select" | "back";

/** What an input came to: nothing, a move on the screen, out to the main
 * menu, or a section picked (the caller acts on it). */
export type GamesOutcome =
  | { kind: "none" }
  | { kind: "moved" }
  | { kind: "back" }
  | { kind: "pick"; title: string; section: string };

/** The picture's layout, in the original's 640 x 480 pixels. All by eye
 * against the Memory screen's capture (video frames 35 to 39 s,
 * retail-web-xboxdisk.png) and the owner's spec (a title column on the left,
 * the title's panel beside it). */
export const LAYOUT = {
  header: { x0: 104, y0: 24, x1: 556, y1: 106, nub: [80, 74, 150, 112] as const, line: { y: 50, cap: 10 }, title: { y: 90, cap: 19 } },
  titles: { podX: 70, podR: 46, x0: 112, x1: 262, y0: 132, bar: 28, body: 76, pitch: 124, cap: 12, lineCap: 10, line: 18 },
  panel: { x0: 276, y0: 122, x1: 616, y1: 420, title: { x: 292, y: 156, cap: 15 } },
  sections: { x0: 288, x1: 430, y0: 172, h: 28, pitch: 36, cap: 11 },
  detail: { x0: 440, y0: 170, x1: 604, y1: 408, row: 26, cap: 10, rows: 8 },
  note: { x: 292, y: 336, cap: 9.5, line: 16, width: 138 },
  prompts: { b: [104, 440] as const, a: [150, 418] as const, r: 17 },
} as const;

export interface GamesScreen {
  readonly level: Level;
  readonly focus: GamesFocus;
  readonly title: number;
  readonly section: number;
  setModel(m: GamesModel): void;
  /** A title's picture in its pod (null for none). */
  picture(key: string, t: THREE.Texture | null): void;
  act(input: GamesInput, now: number): GamesOutcome;
  /** Set the focus and selection straight (a pointer). */
  point(target: { title?: number; section?: number }): void;
  /** The meshes to point at: each title tile, each section bar, the A and B pods. */
  targets(): { key: string; meshes: THREE.Mesh[] }[];
  /** Entering the screen at the clock: the first title, the focus on the
   * column; the first entry starts the content's load fade. */
  enter(now: number): void;
  advance(now: number): void;
}

/** The Games screen as a level: built once, its words and rows updated by `setModel`. */
export function createGamesScreen(model: GamesModel, firstOrder = 1000): GamesScreen {
  const alpha = { value: 0 };
  const group = new THREE.Group();
  group.name = "gamesLevel";
  const wall = createWall(FILES_LEVEL.shell);
  group.add(wall.group);
  for (const m of [...wall.group.children] as THREE.Mesh[]) m.renderOrder += firstOrder;
  fadeWithLevel(wall.group, alpha);
  const rig = pictureRig(FILES_LEVEL.viewpoint, PICTURE_DEPTH);
  group.add(rig);
  const plane = rig.getObjectByName("pixels")!;
  const mats: KitMaterials = createKitMaterials();
  // The screen's content sits in the level's Inline, the shell outside it:
  // the first time it shows it fades in over two seconds (CInline::Render,
  // `a = (now - timeOfLoad) * 0.5`), on top of the level's own fade.
  const content = { value: 0 };
  let loadedAt: number | null = null;
  const b = new Builder(plane, mats, firstOrder + 10, content);
  const L = LAYOUT;

  // The tubes first, under everything (the retail wires run behind the plates).
  const p = L.prompts;
  b.tube([[L.header.nub[0] + 8, L.header.nub[3], -4], [70, 116, -4], [L.titles.podX - 20, L.titles.y0 - 4, -4]], 0.9);
  b.tube([[L.titles.podX - 30, L.titles.y0 + 60, -4], [40, 300, -4], [60, 380, -4], [p.b[0] - 10, p.b[1] - 8, -4]], 0.9);
  b.tube([[p.b[0] + 6, p.b[1] - 12, -4], [p.a[0] - 30, 380, -4], [L.titles.x0 + 10, 320, -4], [L.panel.x0 + 8, L.panel.y1 - 30, -4]], 0.8);

  // The header plate: a nub on its left with two dots, the line, the title.
  const h = L.header;
  b.panel([[h.nub[0] + 8, h.nub[1]], [h.nub[2], h.nub[1]], [h.nub[2], h.nub[3]], [h.nub[0], h.nub[3]], [h.nub[0], h.nub[1] + 8]], { depth: 2.5 });
  for (const dx of [12, 22]) {
    const dot = b.add(new THREE.CircleGeometry(3, 16), mats.get("CellEgg/Parts"));
    dot.position.set(h.nub[0] + dx, -(h.nub[3] - 12), 3);
  }
  b.panel([[h.x0, h.y0], [h.x1 - 26, h.y0], [h.x1, h.y0 + 26], [h.x1, h.y1 - 8], [h.x1 - 8, h.y1], [h.x0, h.y1]], { depth: 3 });
  const mid = (h.x0 + h.x1) / 2;
  const headLine = b.text("body", "", { x: mid, y: h.line.y, cap: h.line.cap, colour: "XBoxGreen", justify: "middle", data: true }) as ReturnType<typeof dataText>;
  let headTitle: THREE.Mesh | null = null;
  let headWord = "";

  // The panel behind the selected title's sections and rows.
  const P = L.panel;
  b.panel([[P.x0, P.y0], [P.x1 - 22, P.y0], [P.x1, P.y0 + 22], [P.x1, P.y1 - 12], [P.x1 - 12, P.y1], [P.x0, P.y1]], { depth: 3 });
  const D = L.detail;
  b.panel([[D.x0 + 8, D.y0], [D.x1, D.y0], [D.x1, D.y1 - 8], [D.x1 - 8, D.y1], [D.x0, D.y1], [D.x0, D.y0 + 8]], { depth: 1.5, mat: "DarkSurfaces", backing: [4, 20, 0, 200] });
  const panelTitle = b.text("body", "", { x: P.title.x, y: P.title.y, cap: P.title.cap, colour: "NavType", data: true, maxWidth: P.x1 - P.title.x - 30 }) as ReturnType<typeof dataText>;

  // The title column: built for as many titles as the model has (rebuilt when that changes).
  const column = new THREE.Group();
  plane.add(column);
  let tiles: { bar: Bar; name: ReturnType<typeof dataText>; lines: ReturnType<typeof dataText>[]; pod: Pod; body: THREE.Mesh }[] = [];
  const T = L.titles;
  const columnOrder = b.order;
  b.order += 400;

  // The section bars and their words (as many as the most a title has, up to 6).
  const S = L.sections;
  const bars: { bar: Bar; word: ReturnType<typeof dataText> }[] = [];
  for (let i = 0; i < 6; i++) {
    const y0 = S.y0 + i * S.pitch;
    const bar = b.bar(S.x0, y0, S.x1, y0 + S.h, { cut: [0, 8, 0, 0] });
    const word = b.text("body", "", { x: S.x0 + 10, y: y0 + S.h / 2 + S.cap / 2, cap: S.cap, colour: "NavType", data: true }) as ReturnType<typeof dataText>;
    bars.push({ bar, word });
  }
  const N = L.note;
  const noteLines = [0, 1, 2, 3].map((i) => b.text("body", "", { x: N.x, y: N.y + i * N.line, cap: N.cap, colour: "XBoxGreen", data: true }) as ReturnType<typeof dataText>);
  const rows = Array.from({ length: D.rows }, (_, i) => {
    const y = D.y0 + 20 + i * D.row;
    return {
      label: b.text("body", "", { x: D.x0 + 10, y, cap: D.cap, colour: "NavType", data: true, maxWidth: (D.x1 - D.x0) * 0.62 }) as ReturnType<typeof dataText>,
      meta: b.text("body", "", { x: D.x1 - 10, y, cap: D.cap * 0.9, colour: "XBoxGreen", data: true, justify: "end", maxWidth: (D.x1 - D.x0) * 0.34 }) as ReturnType<typeof dataText>,
    };
  });

  // The prompts, last: B (back) and A (select), as the retail screen has them.
  const bPod = b.prompt("B", p.b[0], p.b[1], p.r, "BACK");
  const aPod = b.prompt("A", p.a[0], p.a[1], p.r, "SELECT");

  const level: Level = { name: "games", group, viewpoint: FILES_LEVEL.viewpoint, alpha };
  let current = model;
  let focus: GamesFocus = "titles";
  let title = 0, section = 0;
  const pictures = new Map<string, THREE.Texture | null>();

  const buildColumn = () => {
    for (const c of [...column.children]) column.remove(c);
    const keep = b.order;
    b.order = columnOrder;
    tiles = current.titles.map((t, i) => {
      const y0 = T.y0 + i * T.pitch;
      const body = b.panel([[T.x0, y0 + T.bar], [T.x1, y0 + T.bar], [T.x1, y0 + T.bar + T.body - 8], [T.x1 - 8, y0 + T.bar + T.body], [T.x0, y0 + T.bar + T.body]], { depth: 2, parent: column });
      const pod = b.pod(T.podX, y0 + T.bar + T.body / 2 - 6, T.podR, column, t.badge);
      pod.picture(pictures.get(t.key) ?? null);
      const bar = b.bar(T.x0, y0, T.x1, y0 + T.bar, { cut: [0, 8, 0, 0], parent: column });
      const name = b.text("body", t.name, { x: T.x0 + 8, y: y0 + T.bar / 2 + T.cap / 2, cap: T.cap, colour: "NavType", data: true, parent: column, maxWidth: T.x1 - T.x0 - 16 }) as ReturnType<typeof dataText>;
      const lines = [0, 1, 2].map((k) => b.text("body", t.lines[k] ?? "", { x: T.x0 + 8, y: y0 + T.bar + 16 + k * T.line, cap: T.lineCap, colour: "NavType", data: true, parent: column, maxWidth: T.x1 - T.x0 - 16 }) as ReturnType<typeof dataText>);
      return { bar, name, lines, pod, body };
    });
    b.order = keep;
  };

  const wrap = (text: string, width: number, cap: number): string[] => {
    // The data face runs about 0.42 of its cap height a character.
    const per = Math.max(4, Math.floor(width / (cap * 0.62)));
    const out: string[] = [];
    let line = "";
    for (const w of text.split(/\s+/)) {
      if (line && (line + " " + w).length > per) { out.push(line); line = w; } else line = line ? `${line} ${w}` : w;
    }
    if (line) out.push(line);
    return out;
  };

  const show = () => {
    const m = current;
    headLine.setText(m.header.line);
    if (m.header.title !== headWord) {
      headWord = m.header.title;
      if (headTitle) { headTitle.parent?.remove(headTitle); }
      const keep = b.order;
      b.order = headLine.renderOrder;
      headTitle = b.text("heading", headWord, { x: mid, y: h.title.y, cap: h.title.cap, colour: "NavType", justify: "middle" });
      b.order = keep;
    }
    title = Math.min(title, Math.max(0, m.titles.length - 1));
    const t = m.titles[title];
    tiles.forEach((tile, i) => {
      const on = i === title;
      tile.bar.light(on ? (focus === "titles" ? "lit" : "chosen") : "rest");
      tile.name.setColour(on && focus === "titles" ? "HilightedType" : "NavType");
      tile.name.setText(m.titles[i]!.name);
      tile.lines.forEach((l, k) => l.setText(m.titles[i]!.lines[k] ?? ""));
    });
    panelTitle.setText(t ? t.name.toUpperCase() : "");
    const secs = t?.sections ?? [];
    section = Math.min(section, Math.max(0, secs.length - 1));
    bars.forEach(({ bar, word }, i) => {
      const s = secs[i];
      bar.mesh.visible = word.visible = !!s;
      if (!s) return;
      const on = i === section;
      // The sections light only once the focus is on the panel (the
      // retail file menu shows its buttons only in the detail view).
      bar.light(on && focus === "panel" ? "lit" : "rest");
      word.setText(s.label);
      word.setColour(on && focus === "panel" ? "HilightedType" : "NavType");
    });
    const s = secs[section];
    const note = s ? wrap(s.note, N.width, N.cap) : [];
    noteLines.forEach((l, i) => l.setText(note[i] ?? ""));
    const list = s?.rows ?? [];
    rows.forEach((r, i) => {
      const row = list[i];
      if (!row && i === 0 && s) { r.label.setText(s.empty); r.meta.setText(""); return; }
      r.label.setText(row?.label ?? "");
      r.meta.setText(row?.meta ?? "");
    });
  };

  buildColumn();
  show();

  return {
    level,
    get focus() { return focus; },
    get title() { return title; },
    get section() { return section; },
    setModel(m) {
      const rebuild = m.titles.length !== current.titles.length;
      current = m;
      if (rebuild) buildColumn();
      show();
    },
    picture(key, t) {
      pictures.set(key, t);
      const i = current.titles.findIndex((x) => x.key === key);
      tiles[i]?.pod.picture(t);
    },
    act(input, now) {
      const t = current.titles[title];
      const secs = t?.sections ?? [];
      if (focus === "titles") {
        switch (input) {
          case "up": if (title <= 0) return { kind: "none" }; title--; break;
          case "down": if (title >= current.titles.length - 1) return { kind: "none" }; title++; break;
          case "select": case "right":
            if (!secs.length) return { kind: "none" };
            if (input === "select") mats.flash("A", now);
            focus = "panel";
            break;
          case "back": mats.flash("B", now); return { kind: "back" };
          default: return { kind: "none" };
        }
      } else {
        switch (input) {
          case "up": if (section <= 0) return { kind: "none" }; section--; break;
          case "down": if (section >= secs.length - 1) return { kind: "none" }; section++; break;
          case "select":
            mats.flash("A", now);
            return { kind: "pick", title: t!.key, section: secs[section]!.key };
          case "back": case "left":
            if (input === "back") mats.flash("B", now);
            focus = "titles";
            break;
          default: return { kind: "none" };
        }
      }
      show();
      return { kind: "moved" };
    },
    point(target) {
      if (target.title !== undefined) { title = target.title; focus = "titles"; }
      if (target.section !== undefined) { section = target.section; focus = "panel"; }
      show();
    },
    targets() {
      const out: { key: string; meshes: THREE.Mesh[] }[] = tiles.map((tile, i) => ({ key: `title:${i}`, meshes: [tile.bar.mesh, tile.body] }));
      const secs = current.titles[title]?.sections ?? [];
      bars.forEach(({ bar }, i) => { if (secs[i]) out.push({ key: `section:${i}`, meshes: [bar.mesh] }); });
      const meshes = (g: THREE.Object3D) => { const m: THREE.Mesh[] = []; g.traverse((o) => { if ((o as THREE.Mesh).isMesh && !(o as THREE.Mesh & { setText?: unknown }).setText) m.push(o as THREE.Mesh); }); return m; };
      out.push({ key: "B", meshes: meshes(bPod) }, { key: "A", meshes: meshes(aPod) });
      return out;
    },
    enter(now) {
      title = 0; section = 0; focus = "titles"; show();
      loadedAt ??= now;
    },
    advance(now) {
      wall.advance(now);
      mats.advance(now);
      const load = loadedAt === null ? 1 : Math.min(1, Math.max(0, (now - loadedAt) * INLINE_FADE));
      content.value = alpha.value * load;
    },
  };
}

/** A model for the dev page and the tests: one title, every section filled. */
export function sampleGames(): GamesModel {
  return {
    header: { title: "GAMES", line: "CLOUD: 3 SAVES  USED: 1.2 MB OF 50 MB" },
    titles: [{
      key: "halo2",
      name: "Halo 2",
      badge: "H2",
      lines: ["3 saves", "42 games played", "2 live now"],
      sections: [
        { key: "play", label: "PLAY", note: "Play Halo 2 in this browser, from your own disc.", rows: [{ label: "Your disc", meta: "remembered" }], empty: "" },
        { key: "saves", label: "CLOUD SAVES", note: "Your saved games on this server. A to manage them.", rows: [{ label: "Campaign", meta: "12 blocks" }, { label: "Profile: Chief", meta: "3 blocks" }, { label: "Settings", meta: "1 block" }], empty: "No saves on this server yet." },
        { key: "record", label: "SERVICE RECORD", note: "Your games, wins and kills. A for the full record.", rows: [{ label: "Played", meta: "42" }, { label: "Wins", meta: "19" }, { label: "Kills", meta: "611" }], empty: "Sign in for a service record." },
        { key: "live", label: "H2 LIVE", note: "Games being played on this server now. A to watch.", rows: [{ label: "Lockout", meta: "Slayer 4:12" }, { label: "Midship", meta: "CTF 9:40" }], empty: "No games right now." },
      ],
    }],
  };
}
