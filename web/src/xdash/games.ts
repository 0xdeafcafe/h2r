// The Games screen (docs/live/web/xdash/games.md, "The Games screen"): the
// replica's first menu behind the main menu, the retail Memory files screen
// (x_memory3.xap's theFilesMenu, the Memory_Files2 scene) with a game's
// things in place of a disk's saved games. It is a level of its own at the
// retail files level's place, with that level's shell and viewpoint. On it:
// the scene's B and A pods, arms and wires, header plate and meta panel
// (filesLayout.ts FILES_SCENE), and the saved-game grid, run as the retail
// grid runs (Theseus's reconstruction of CSavedGameGrid: RenderLoop,
// SelectTitle, selectUp, selectDown, selectLeft, selectRight). The grid's top
// row (the retail's device row) is the game's disc; its titles are the
// game's lists (game variants, map variants, ...), its icons their items.

import * as THREE from "three";
import { createFilesMaterials, type FilesMaterials } from "./filesMaterials";
import { FILES_GRID, FILES_GRID_PARTS, FILES_SCENE } from "./filesLayout";
import { DATA_FONT, dataText } from "./kit";
import { type Group, isShape } from "./layout";
import { fadeWithLevel, type Level, patch } from "./level";
import { transformMatrix } from "./menu";
import { partGeometry } from "./parts";
import type { Viewpoint } from "./scene";
import { BODY_CAP, textMesh } from "./text";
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

/** An Inline's first fade in, per second (CInline::Render: `(now - timeOfLoad) * 0.5`). */
export const INLINE_FADE = 0.5;

/** The scene's text widths (its Text nodes' `width`, in node units): the
 * header's word and line, the meta panel's lines, and a grid name's
 * (GetTextNode's -11.2). A word wider than its width is squeezed to it. */
export const TEXT_WIDTH = { heading: 14, line: 17, meta: [8.7, 8.7, 9, 9], name: 11.2 } as const;

/** One of a list's things: an icon on the grid, and the meta panel's lines
 * when it is selected (its name first). */
export interface GamesItem {
  key: string;
  name: string;
  lines: string[];
  /** A word or two for the icon until its picture arrives. */
  badge?: string;
  /** The icon's picture (a URL), or none for the badge. */
  picture?: string | null;
  /** The kind of thing, drawn on its icon (`GLYPHS`) under its badge. */
  glyph?: Glyph;
  /** The kind's picture from Halo 2's own menus (a URL, the server's game
   * art), drawn on the badge in place of the glyph; none for the glyph. */
  art?: string | null;
  /** A on it does nothing: an empty list's slot (`emptySlot`), or a thing
   * shown read only. */
  inert?: boolean;
  /** It starts a new icon row: the row before it ends early. */
  newLine?: boolean;
}

/** The icons' drawings: one per kind of thing, as the retail's saves each
 * carry their game's picture for their kind (a profile, a variant, a map). */
export const GLYPHS = ["disc", "editor", "stats", "profile", "save", "campaign", "match", "variant", "map", "film", "settings"] as const;
export type Glyph = (typeof GLYPHS)[number];

/** What a list with nothing in it shows: one slot, its icon the words
 * "None yet", as the retail shows a title with no saves as a title still. */
export const NONE_YET = "None yet";
export function emptySlot(list: string): GamesItem {
  return { key: `${list}-none`, name: NONE_YET, lines: [], badge: NONE_YET, inert: true };
}

/** A list's things as the grid's slots: a thing that starts a new line
 * pads the row before it with empty slots (null), drawn as nothing and
 * never selected. */
export function lineSlots(things: readonly GamesItem[]): (GamesItem | null)[] {
  const out: (GamesItem | null)[] = [];
  for (const it of things) {
    if (it.newLine) while (out.length % PER !== 0) out.push(null);
    out.push(it);
  }
  return out;
}

/** A part of a picture, as fractions of it: x, y, width, height. */
export type Crop = readonly [number, number, number, number];

/** A list (a grid title): its name, its pod's word until its picture
 * arrives, the meta panel's lines when it is selected, and its things. */
export interface GamesList {
  key: string;
  name: string;
  badge: string;
  lines: string[];
  items: GamesItem[];
  /** The pod's picture (a URL) and the part of it shown, or the badge (and
   * glyph) drawn. */
  picture?: string | null;
  crop?: Crop;
  glyph?: Glyph;
}

/** What the screen shows: the header's word and line (the retail disk's
 * name and its TOTAL and FREE), the disc (the grid's top row) and the lists. */
export interface GamesModel {
  header: { title: string; line: string };
  /** The disc: its pod's picture (a URL) and the part of it shown, and its
   * things (its row's icons, as a list's). */
  disc: { name: string; badge: string; lines: string[]; picture?: string | null; crop?: Crop; items?: GamesItem[] };
  lists: GamesList[];
}

export type GamesInput = "up" | "down" | "left" | "right" | "select" | "back";

/** What an input came to: nothing, a move on the grid, out to the main
 * menu, or A on the disc, a list or a list's thing (the caller acts on it). */
export type GamesOutcome =
  | { kind: "none" }
  | { kind: "moved" }
  | { kind: "back" }
  | { kind: "pick"; list: string; item?: string };

/** The key `pick` gives for the disc row. */
export const DISC = "disc";

/** Where the grid's selection lands once the model changes: the title
 * keyed `title` (DISC for the disc's row) and, in it, the item keyed `item`,
 * while they are still there; else the title with no item (-1), else the
 * disc (-1). By identity, never by the old indices. */
export function gridPlace(m: GamesModel, title: string, item?: string): { title: number; item: number } {
  const t = title === DISC ? -1 : m.lists.findIndex((l) => l.key === title);
  if (item === undefined) return { title: t, item: -1 };
  const slots = lineSlots(t < 0 ? m.disc.items ?? [] : m.lists[t]!.items);
  return { title: t, item: slots.findIndex((s) => s?.key === item) };
}

const G = FILES_GRID;
const PER = G.iconsPerRow;
const VISIBLE = G.visibleRows;

/** The grid's selection and scroll, as CSavedGameGrid keeps them: the title
 * (-1 the device row, here the disc), the item in it (-1 the title itself),
 * the preferred column, the first icon row shown, and the scroll easing to
 * its target. `count(n)` is title n's number of items (0 for -1). */
export class GridSelection {
  title = -1;
  prevTitle = -1;
  item = -1;
  prefColumn = -1;
  iconRowScroll = 0;
  scroll = 0;
  scrollTarget = 0;
  /** When the scroll started easing, or null when it is still. */
  scrollStart: number | null = null;

  /** `gap(n, i)`: title n's slot i is empty (`lineSlots`). */
  constructor(public titles: number, public count: (n: number) => number, public gap: (n: number, i: number) => boolean = () => false) {}

  /** Off an empty slot: the nearest thing to its left. */
  private settle(): void {
    while (this.item > 0 && this.gap(this.title, this.item)) this.item--;
  }

  rows(n: number): number { return Math.ceil(this.count(n) / PER); }

  /** RenderLoop(false): how far below the list's top the current title's
   * row lies, with the rows above it showing their last rows. */
  offset(): number {
    let y = 0;
    for (let n = -1; n < this.title; n++) {
      const items = this.count(n), rows = this.rows(n);
      const first = rows > VISIBLE ? rows - VISIBLE : 0;
      y -= G.step.header + G.step.first;
      if (items > PER) {
        y -= G.step.next;
        if (items > PER * 2) for (let row = 2; row < rows - first && row < VISIBLE; row++) y -= G.step.next;
      }
      y -= G.step.gap;
    }
    return y;
  }

  /** SelectTitle: take title n (clamped), scroll it to the top (at once or
   * from now), and land on the preferred column: in the first row coming
   * down, in the last coming up. */
  selectTitle(n: number, now: number, instant = false): void {
    this.prevTitle = this.title;
    this.title = Math.min(n, this.titles - 1);
    const items = this.count(this.title), rows = this.rows(this.title);
    const target = -this.offset();
    if (target !== this.scrollTarget) {
      this.scrollTarget = target;
      if (instant) { this.scroll = target; this.scrollStart = null; } else this.scrollStart = now;
    }
    if (this.prefColumn !== -1) this.prefColumn = this.item !== -1 ? this.item % PER : 0;
    if (this.prefColumn === -1) { this.item = -1; this.iconRowScroll = 0; return; }
    if (this.title > this.prevTitle) {
      this.item = Math.min(this.prefColumn, items - 1);
      this.iconRowScroll = 0;
      this.settle();
      return;
    }
    this.item = items === 0 ? -1 : Math.min(this.prefColumn + (rows - 1) * PER, items - 1);
    this.iconRowScroll = rows > VISIBLE ? rows - VISIBLE : 0;
    this.settle();
  }

  /** selectUp: a row up inside the grid, else the title above. */
  up(now: number): boolean {
    if (this.item !== -1 && Math.floor(this.item / PER) > 0) {
      const row = Math.floor(this.item / PER) - 1;
      this.item = row * PER + this.prefColumn;
      this.settle();
      if (row < this.iconRowScroll) this.iconRowScroll = row;
      this.prefColumn = this.item % PER;
      return true;
    }
    let moved = false;
    if (this.title > -1) { this.selectTitle(this.title - 1, now); moved = true; }
    this.prefColumn = this.item % PER;
    return moved;
  }

  /** selectDown: a row down inside the grid (clamped to the last item), else the next title. */
  down(now: number): boolean {
    if (this.item !== -1) {
      const items = this.count(this.title);
      let row = Math.floor(this.item / PER);
      if (row < Math.ceil(items / PER) - 1) {
        row++;
        this.item = Math.min(this.item + PER, items - 1);
        this.settle();
        if (row >= this.iconRowScroll + VISIBLE - 1) this.iconRowScroll = row - (VISIBLE - 1);
        this.prefColumn = this.item % PER;
        return true;
      }
    }
    let moved = false;
    if (this.title < this.titles - 1) { this.selectTitle(this.title + 1, now); moved = true; }
    this.prefColumn = this.item % PER;
    return moved;
  }

  /** selectLeft: from the first column back out to the title, else an item left. */
  left(): boolean {
    const before = this.item;
    if (this.item >= 0) {
      if (this.prefColumn === 0) { this.prefColumn = -1; this.item = -1; this.iconRowScroll = 0; }
      else { this.item--; this.prefColumn = this.item % PER; }
    }
    return this.item !== before;
  }

  /** selectRight: an item right while there is one (not an empty slot) and the column is under 3. */
  right(): boolean {
    const before = this.item;
    if (this.item < this.count(this.title) - 1 && this.prefColumn < VISIBLE && !this.gap(this.title, this.item + 1)) {
      this.item++;
      this.prefColumn = this.item % PER;
      if (this.item >= (this.iconRowScroll + VISIBLE) * PER) this.iconRowScroll = Math.floor(this.item / PER) - (VISIBLE - 1);
    }
    return this.item !== before;
  }

  /** Advance: ease the scroll a step towards its target, `(1 - t) * scroll + t * target`. */
  advance(now: number): void {
    if (this.scrollStart === null) return;
    let t = (now - this.scrollStart) / G.scrollTime;
    if (t >= 1) { t = 1; this.scrollStart = null; }
    this.scroll = (1 - t) * this.scroll + t * this.scrollTarget;
  }

  /** How strongly title n draws: 1 selected, 0.5 the rest, easing from the
   * last title to the new one as the scroll starts. */
  strength(n: number, now: number): number {
    const t = this.scrollStart === null ? 1 : Math.min(1, (now - this.scrollStart) / G.scrollTime);
    let selected = 0;
    if (n === this.title) selected = this.scrollStart !== null ? t : 1;
    else if (n === this.prevTitle && this.scrollStart !== null) selected = 1 - t;
    return G.restAlpha + (1 - G.restAlpha) * selected;
  }
}

export interface GamesScreen {
  readonly level: Level;
  /** The selected title (-1 the disc) and item (-1 the title itself). */
  readonly title: number;
  readonly item: number;
  setModel(m: GamesModel): void;
  /** A picture: the disc's (key DISC), a list's pod, or a thing's icon
   * (`list/item`); null for none. */
  picture(key: string, t: THREE.Texture | null): void;
  act(input: GamesInput, now: number): GamesOutcome;
  /** Select straight (a pointer): a title (-1 the disc), and an item in it. */
  point(target: { title: number; item?: number }, now: number): void;
  /** The meshes to point at, of what is drawn: `title:n`, `item:n:i`, `A` and `B`. */
  targets(): { key: string; meshes: THREE.Mesh[] }[];
  /** The pointer on the A or B pod (null for neither): its glow held lit. */
  hover(which: "A" | "B" | null): void;
  /** Entering the screen at the clock: the disc row selected; the first
   * entry starts the content's load fade. */
  enter(now: number): void;
  advance(now: number): void;
  /** The view's height over the retail one (scene.ts, `lens`): the grid
   * draws its rows that much further up and down, so a tall window has no
   * edge where they stop. */
  tall: number;
}

type Word = THREE.Mesh & { setText(s: string): void; setColour(name: string): void };

/** The kinds' icons from the editor's Lucide subset (crates/apps/studio/src/theme.rs
 * `icon`), for a badge without the game's picture (`GamesItem.art`): a kind
 * it has no icon for is drawn (`drawGlyph`). */
const LUCIDE: Partial<Record<Glyph, string>> = {
  disc: "\u{e494}", editor: "\u{e529}", profile: "\u{e1a4}", save: "\u{e14d}", campaign: "\u{e231}",
  match: "\u{e0ac}", variant: "\u{e2b4}", map: "\u{e110}", film: "\u{e0ba}", settings: "\u{e29a}",
};
const LUCIDE_FAMILY = "Lucide Studio";
let lucide: "none" | "loading" | "ready" = "none";
/** Load the icon face once; repaint every badge when it arrives. */
function loadLucide(): void {
  if (lucide !== "none" || typeof FontFace === "undefined" || typeof document === "undefined" || !document.fonts) return;
  lucide = "loading";
  const url = new URL("../dash/fonts/lucide-subset.ttf", import.meta.url).href;
  new FontFace(LUCIDE_FAMILY, `url(${url})`).load().then((f) => {
    document.fonts.add(f);
    lucide = "ready";
    for (const b of badges.values()) b.paint();
  }, () => {});
}

/** Draw a kind's glyph in pale strokes, centred at (x, y), `r` across. */
function drawGlyph(g: CanvasRenderingContext2D, glyph: Glyph, x: number, y: number, r: number): void {
  const code = LUCIDE[glyph];
  if (code && lucide === "ready") {
    g.save();
    g.fillStyle = "#e4ffb0";
    g.textAlign = "center";
    g.textBaseline = "middle";
    g.font = `${Math.round(r * 0.95)}px "${LUCIDE_FAMILY}"`;
    g.fillText(code, x, y);
    g.restore();
    return;
  }
  if (code) return; // its icon is on the way
  g.save();
  g.translate(x, y);
  g.strokeStyle = g.fillStyle = "#e4ffb0";
  g.lineWidth = r * 0.09;
  g.lineJoin = g.lineCap = "round";
  // Stats: the one kind the editor's icons don't cover.
  for (const [i, h] of [0.35, 0.7, 0.5, 0.95].entries()) g.fillRect(-r * 0.45 + i * r * 0.25, r * 0.45 - h * r * 0.9, r * 0.16, h * r * 0.9);
  g.restore();
}

/** The pale tint the badges' glyphs and words are drawn in (BADGE_INK's
 * channels are repeated in `inked`). */
const BADGE_INK = "#e4ffb0";

/** The game's pictures for the badges (`GamesItem.art`), each loaded once:
 * cut to its drawing (the part with alpha) and inked (`inked`). Null while it loads, "failed" when it can't be read. */
const arts = new Map<string, HTMLCanvasElement | "loading" | "failed">();
function artPicture(url: string): HTMLCanvasElement | "failed" | null {
  const hit = arts.get(url);
  if (hit) return hit === "loading" ? null : hit;
  arts.set(url, "loading");
  const img = new Image();
  img.crossOrigin = "anonymous";
  img.decoding = "async";
  const done = (v: HTMLCanvasElement | "failed") => {
    arts.set(url, v);
    for (const b of badges.values()) if (b.art === url) b.paint();
  };
  img.onload = () => {
    try { done(inked(img)); } catch { done("failed"); }
  };
  img.onerror = () => done("failed");
  img.src = url;
  return null;
}

/** A picture cut to its alpha's bounds (alpha over 8 of 255) and inked:
 * the badge's ink, darkened where the picture is dark (its lightness, 0.5
 * to 1), and its alpha raised by `ART_ALPHA` so its thin lines read at the
 * badge's size [by-eye: the gain and the lightness range]. */
const ART_ALPHA = 1.8;
function inked(img: HTMLImageElement): HTMLCanvasElement {
  const w = img.naturalWidth, h = img.naturalHeight;
  const src = document.createElement("canvas");
  src.width = w; src.height = h;
  const s = src.getContext("2d", { willReadFrequently: true })!;
  s.drawImage(img, 0, 0);
  const all = s.getImageData(0, 0, w, h);
  const px = all.data;
  let x0 = w, y0 = h, x1 = -1, y1 = -1;
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    if (px[(y * w + x) * 4 + 3]! <= 8) continue;
    x0 = Math.min(x0, x); x1 = Math.max(x1, x);
    y0 = Math.min(y0, y); y1 = Math.max(y1, y);
  }
  if (x1 < 0) throw new Error("an empty picture");
  const ink = [0xe4, 0xff, 0xb0];
  for (let i = 0; i < px.length; i += 4) {
    const light = 0.5 + 0.5 * Math.max(px[i]!, px[i + 1]!, px[i + 2]!) / 255;
    for (let c = 0; c < 3; c++) px[i + c] = ink[c]! * light;
    px[i + 3] = Math.min(255, px[i + 3]! * ART_ALPHA);
  }
  const cw = x1 - x0 + 1, ch = y1 - y0 + 1;
  const out = document.createElement("canvas");
  out.width = cw; out.height = ch;
  out.getContext("2d")!.putImageData(all, -x0, -y0, x0, y0, cw, ch);
  return out;
}

/** Draw a picture fitted into an `r`-square box centred at (x, y). */
function drawPicture(g: CanvasRenderingContext2D, pic: HTMLCanvasElement, x: number, y: number, r: number): void {
  const k = r / Math.max(pic.width, pic.height);
  const w = pic.width * k, h = pic.height * k;
  g.drawImage(pic, x - w / 2, y - h / 2, w, h);
}

/** The picture for something without one: its kind's glyph, or the game's
 * own picture for it (`art`), and its word on a lit glass (the retail's
 * icons are bright pictures, not dark ones). */
const badges = new Map<string, { texture: THREE.Texture; art?: string; paint(): void }>();
function badgeTexture(word: string, w = 128, h = 128, glyph?: Glyph, art?: string | null): THREE.Texture | null {
  if (typeof document === "undefined") return null;
  const key = `${word}@${w}x${h}:${glyph ?? ""}:${art ?? ""}`;
  const hit = badges.get(key);
  if (hit) return hit.texture;
  const c = document.createElement("canvas");
  c.width = w; c.height = h;
  const g = c.getContext("2d");
  if (!g) return null;
  loadLucide();
  const texture = new THREE.CanvasTexture(c);
  texture.colorSpace = THREE.SRGBColorSpace;
  const paint = () => {
    const grad = g.createRadialGradient(w / 2, h * 0.42, 0, w / 2, h / 2, Math.max(w, h) * 0.6);
    grad.addColorStop(0, "#5fc22a");
    grad.addColorStop(0.6, "#2e8a12");
    grad.addColorStop(1, "#123f04");
    g.fillStyle = grad;
    g.fillRect(0, 0, w, h);
    g.textAlign = "center";
    g.textBaseline = "middle";
    const fit = (start: number, room: number) => {
      let size = start;
      g.font = `${DATA_FONT.weight} ${size}px "${DATA_FONT.family}", "Arial Narrow", sans-serif`;
      while (size > 8 && g.measureText(word).width > room) {
        size -= 2;
        g.font = `${DATA_FONT.weight} ${size}px "${DATA_FONT.family}", "Arial Narrow", sans-serif`;
      }
    };
    const pic = art ? artPicture(art) : null;
    if (glyph || art) {
      // The game's picture once it has loaded (nothing while it loads), else
      // the glyph.
      if (pic && pic !== "failed") drawPicture(g, pic, w / 2, h * 0.4, Math.min(w, h) * 0.66);
      else if (glyph && (!art || pic === "failed")) drawGlyph(g, glyph, w / 2, h * 0.4, Math.min(w, h) * 0.56);
      g.fillStyle = BADGE_INK;
      fit(h * 0.17, w * 0.62);
      g.fillText(word, w / 2, h * 0.74);
    } else {
      g.fillStyle = BADGE_INK;
      fit(h * 0.42, w * 0.84);
      g.fillText(word, w / 2, h / 2);
    }
    texture.needsUpdate = true;
  };
  badges.set(key, { texture, art: art ?? undefined, paint });
  paint();
  return texture;
}

/** The Games screen as a level: built once, its words, lists and pictures
 * updated by `setModel` and `picture`. */
export function createGamesScreen(model: GamesModel, firstOrder = 1000): GamesScreen {
  const alpha = { value: 0 };
  const group = new THREE.Group();
  group.name = "gamesLevel";
  const wall = createWall(FILES_LEVEL.shell);
  group.add(wall.group);
  for (const m of [...wall.group.children] as THREE.Mesh[]) m.renderOrder += firstOrder;
  const mats: FilesMaterials = createFilesMaterials();
  // The content sits in the level's Inline, the shell outside it: the first
  // time it shows it fades in over two seconds (CInline::Render,
  // `a = (now - timeOfLoad) * 0.5`), on top of the level's own fade.
  const content = { value: 0 };
  let loadedAt: number | null = null;
  let reach = 1;

  // Every content mesh draws at its own strength (a grid title's) times the
  // load fade, set as it draws.
  const track = (mesh: THREE.Mesh, strength = 1) => {
    mesh.userData.strength = strength;
    mesh.onBeforeRender = (_r, _s, _c, _g, material) => {
      const m = material as THREE.ShaderMaterial;
      if (!m.uniforms?.fade) return;
      m.uniforms.fade.value = (mesh.userData.strength as number) * content.value;
      m.uniformsNeedUpdate = true;
    };
  };

  const pictures = new Map<string, THREE.Texture | null>();
  const icons = new Map<string, ReturnType<FilesMaterials["icon"]>[]>();
  /** The badge for a picture's key (`picture`) without one: the disc's, a
   * list's pod's, or a thing's (`list/item`, a portrait icon). */
  const badgeFor = (key: string): THREE.Texture | null => {
    const cut = key.indexOf("/");
    const listKey = cut < 0 ? key : key.slice(0, cut);
    const list = listKey === DISC ? null : current.lists.find((l) => l.key === listKey);
    const things = listKey === DISC ? current.disc.items ?? [] : list?.items ?? [];
    const item = cut < 0 ? null : things.find((i) => i.key === key.slice(cut + 1));
    const badge = item ? item.badge ?? item.name : key === DISC ? current.disc.badge : list?.badge ?? key;
    return badgeTexture(badge, 128, cut < 0 ? 128 : 166, item ? item.glyph : list?.glyph, item?.art);
  };
  const iconFor = (key: string) => {
    const m = mats.icon(pictures.get(key) ?? badgeFor(key));
    const list = icons.get(key) ?? [];
    list.push(m);
    icons.set(key, list);
    return m;
  };

  // The scene's texts, filled from the model: by their node's name.
  const words = new Map<string, (s: string) => void>();
  const named = new Map<string, THREE.Object3D>();

  /** Build a node of the scene's (or a grid piece), its meshes in draw order.
   * `icon` is the key of the picture an icon shape shows. */
  const build = (g: Group, out: THREE.Mesh[], icon?: string, glow?: "A" | "B"): THREE.Object3D | null => {
    if (g.hidden) return null;
    const o = new THREE.Object3D();
    o.matrixAutoUpdate = false;
    o.matrix.copy(transformMatrix(g));
    if (g.name) { o.name = g.name; named.set(g.name, o); }
    const pod = g.name === "Group16" ? "B" : g.name === "Group17" ? "A" : glow;
    for (const k of g.kids ?? []) {
      if (!isShape(k)) {
        const child = build(k, out, icon, pod);
        if (child) o.add(child);
        continue;
      }
      if (k.geo.startsWith("text:")) {
        const [, font, key] = k.geo.split(":") as [string, string, string];
        if (key) {
          const mesh = textMesh(font.toLowerCase() === "body" ? "body" : "heading", key, k.mat, "middle");
          if (mesh) { track(mesh); out.push(mesh); o.add(mesh); }
          continue;
        }
        // An empty word the screen fills.
        const name = g.name ?? "";
        if (font.toLowerCase() === "heading") {
          let mesh: THREE.Mesh | null = null;
          words.set(name, (s) => {
            if (mesh) { o.remove(mesh); (mesh.material as THREE.ShaderMaterial).uniforms.map?.value?.dispose(); mesh.geometry.dispose(); }
            mesh = textMesh("heading", s.toUpperCase(), k.mat, "begin");
            if (!mesh) return;
            fit(mesh, TEXT_WIDTH.heading);
            mesh.renderOrder = order.heading;
            patch(mesh.material as THREE.Material, alpha);
            track(mesh);
            o.add(mesh);
          });
          continue;
        }
        const width = name === "MEM_L2_text_total/freememory" ? TEXT_WIDTH.line : TEXT_WIDTH.meta[Number(name.slice(-1)) - 1] ?? 9;
        const mesh = dataText("", k.mat, "begin", width / BODY_CAP) as Word;
        mesh.scale.setScalar(BODY_CAP);
        track(mesh);
        out.push(mesh);
        o.add(mesh);
        words.set(name, (s) => mesh.setText(s));
        continue;
      }
      const geo = partGeometry(k.geo);
      if (!geo) continue;
      const material = k.mat === "EggGlow" && pod ? mats.glow(pod)
        : (k.mat === "TitleIcon" || k.mat === "SavedGameIcon") && icon ? iconFor(icon)
        : mats.get(k.mat, geo, k.geo);
      if (!material) continue;
      const mesh = new THREE.Mesh(geo, material);
      mesh.matrixAutoUpdate = false;
      // The press glow keeps its own fade (the flash).
      if (k.mat !== "EggGlow") track(mesh);
      out.push(mesh);
      o.add(mesh);
    }
    return o;
  };

  /** Squeeze a heading word to `width` node units. */
  const fit = (mesh: THREE.Mesh, width: number) => {
    mesh.geometry.computeBoundingBox();
    const b = mesh.geometry.boundingBox!;
    const w = b.max.x - b.min.x;
    if (w > width) mesh.scale.x = width / w;
  };

  // The scene, in the file's order: what comes before the grid's node draws
  // before the grid, the rest after it.
  const order = { heading: 0 };
  const sceneMeshes: THREE.Mesh[] = [];
  const scene = build(FILES_SCENE, sceneMeshes)!;
  group.add(scene);
  const gridNode = named.get("theSavedGameGrid")!;
  const gridRoot = new THREE.Group();
  gridRoot.name = "grid";
  gridNode.add(gridRoot);
  // The meshes before the grid's node: those of the groups before Group03.
  const before = new Set<THREE.Mesh>();
  for (const name of ["Group16", "Group17", "MEM_L2_arm01", "MEM_L2_arm04", "MEM_L2_arm05", "MEM_L2_armhinge_00", "MEM_L2_armhinge_01", "MEM_L2_tube_00", "MEM_L2_podsocket", "ArmStructure2"]) {
    named.get(name)?.traverse((o) => { if ((o as THREE.Mesh).isMesh) before.add(o as THREE.Mesh); });
  }
  const GRID_ORDER = firstOrder + 100;
  const AFTER_ORDER = firstOrder + 9000;
  let k = 0;
  for (const m of sceneMeshes) m.renderOrder = before.has(m) ? firstOrder + 10 + k++ : AFTER_ORDER + k++;
  order.heading = AFTER_ORDER + k++;

  // ---- the grid ----

  /** A grid piece placed per frame: a holder whose matrix the drawing sets,
   * the piece's own transform inside it. */
  interface Piece { holder: THREE.Object3D; meshes: THREE.Mesh[] }
  let pieces: Piece[] = [];
  const piece = (name: keyof typeof FILES_GRID_PARTS, parent: THREE.Object3D, icon?: string): Piece => {
    const holder = new THREE.Object3D();
    holder.matrixAutoUpdate = false;
    holder.visible = false;
    const meshes: THREE.Mesh[] = [];
    const o = build(FILES_GRID_PARTS[name]!, meshes, icon);
    if (o) holder.add(o);
    parent.add(holder);
    const p = { holder, meshes };
    pieces.push(p);
    return p;
  };

  /** A title on the grid: its pod and picture, its headers, its name, its rows and its items' icons. */
  interface Title {
    root: THREE.Group;
    pod: Piece; panel: Piece; header: Piece; hilite: Piece; name: Word & { holder: THREE.Object3D };
    first: Piece; second: Piece; others: Piece[];
    items: ({ icon: Piece; panel: Piece } | null)[];
  }
  let titles: Title[] = [];
  const hiliteLit = mats.get("MemoryHeaderHilite")!;
  const hiliteRest = mats.get("MemoryHeader")!;
  patch(hiliteLit, alpha);
  patch(hiliteRest, alpha);
  const ring = piece("podRing", gridRoot);
  const iconHilite = piece("smallIconHilite", gridRoot);

  const makeTitle = (n: number): Title => {
    const root = new THREE.Group();
    gridRoot.add(root);
    const disc = n < 0;
    const list = disc ? null : current.lists[n]!;
    const key = disc ? DISC : list!.key;
    const things = slotsOf(n);
    const nameHolder = new THREE.Object3D();
    nameHolder.matrixAutoUpdate = false;
    nameHolder.visible = false;
    root.add(nameHolder);
    const name = dataText(disc ? current.disc.name : list!.name, "XBOXgreen", "begin", TEXT_WIDTH.name / BODY_CAP) as Word & { holder: THREE.Object3D };
    name.scale.setScalar(BODY_CAP);
    name.holder = nameHolder;
    track(name);
    nameHolder.add(name);
    return {
      root,
      pod: piece("pod", root),
      panel: piece("podSavePanel", root, key),
      header: piece(disc ? "MUheader" : "header", root),
      hilite: piece(disc ? "MUhiliteHeader" : "hiliteHeader", root),
      name,
      first: piece(disc ? "firstMURow" : "firstRow", root),
      second: piece("secondRow", root),
      others: [piece("otherRow", root)],
      items: things.map((it) => it && ({ icon: piece("smallIcon", root), panel: piece("SavedIconPanel", root, `${key}/${it.key}`) })),
    };
  };

  let current = model;
  /** Title n's slots (-1 the disc's), its things padded to their lines. */
  const slotsOf = (n: number) => lineSlots(n < 0 ? current.disc.items ?? [] : current.lists[n]?.items ?? []);
  const sel = new GridSelection(current.lists.length, (n) => slotsOf(n).length, (n, i) => slotsOf(n)[i] === null);

  const buildGrid = () => {
    for (const t of titles) {
      gridRoot.remove(t.root);
      t.root.traverse((o) => {
        const m = o as THREE.Mesh;
        if (!m.isMesh) return;
        const mat = m.material as THREE.ShaderMaterial;
        if (mat.uniforms?.map || mat.uniforms?.has) mat.dispose();
      });
    }
    icons.clear();
    pieces = [ring, iconHilite];
    titles = [-1, ...current.lists.map((_, i) => i)].map(makeTitle);
    fadeWithLevel(gridRoot, alpha);
  };

  const F = new THREE.Matrix4().makeScale(G.frame.scale, G.frame.scale, G.frame.scale)
    .multiply(new THREE.Matrix4().makeRotationAxis(new THREE.Vector3(...G.frame.axis), G.frame.angle));
  const T = new THREE.Matrix4();
  let drawOrder = 0;
  /** RenderNodeAt: the piece at (x, y, z) in the grid's space, turned and scaled by the frame. */
  const place = (p: Piece, x: number, y: number, z: number, strength: number) => {
    p.holder.visible = true;
    p.holder.matrix.copy(T.makeTranslation(x, y, z)).multiply(F);
    for (const m of p.meshes) { m.renderOrder = drawOrder++; m.userData.strength = strength; }
  };

  /** RenderIconRow: up to a row of icons from item `first`, `iconSpacing` apart. */
  const iconRow = (n: number, t: Title, y: number, first: number, strength: number) => {
    const end = Math.min(first + PER, t.items.length);
    for (let i = first, x = 0; i < end; i++, x += G.iconSpacing) {
      const it = t.items[i];
      if (!it) continue;
      place(it.icon, x, y, 0, strength);
      place(it.panel, x, y, 0, strength);
      if (n === sel.title && i === sel.item) place(iconHilite, x, y, 0, strength);
    }
  };

  /** RenderLoop(true): lay the grid out from the scroll, top down. */
  const layout = (now: number) => {
    for (const p of pieces) p.holder.visible = false;
    for (const t of titles) t.name.holder.visible = false;
    drawOrder = GRID_ORDER;
    let y = sel.scroll;
    const [podX, podZ] = G.pod;
    // RenderLoop's reach, y < top and y > bottom, stretched about its middle
    // with a taller view.
    const mid = (G.top + G.bottom) / 2, half = ((G.top - G.bottom) / 2) * reach;
    const top = mid + half, bottom = mid - half;
    for (let n = -1; n < titles.length - 1 && y > bottom; n++) {
      const t = titles[n + 1]!;
      const items = t.items.length, rows = Math.ceil(items / PER);
      let first = 0;
      if (n === sel.title) first = sel.iconRowScroll;
      else if (n < sel.title && rows > VISIBLE) first = rows - VISIBLE;
      const a = sel.strength(n, now);
      const shown = (at: number) => at < top;
      const on = n === sel.title;
      if (shown(y)) {
        // RenderTitlePodAt: the pod, its picture, and the ring once the list
        // has stopped, on the title itself.
        place(t.pod, podX, y, podZ, a);
        place(t.panel, podX, y, podZ, a);
        if (on && sel.scrollStart === null && sel.item === -1) place(ring, podX, y, podZ, a);
        // The script's OnSelChange: the selected title's bar is
        // MemoryHeaderHilite while the title itself is selected, and
        // MemoryHeader once one of its items is.
        if (on) for (const m of t.hilite.meshes) m.material = sel.item === -1 ? hiliteLit : hiliteRest;
        place(on ? t.hilite : t.header, podX, y, podZ, a);
        const s = G.frame.scale;
        t.name.holder.visible = true;
        t.name.holder.matrix.makeTranslation(podX - s, y + s, podZ + 0.6 * s).multiply(T.makeScale(G.name.scale, G.name.scale, G.name.scale));
        t.name.setColour(on ? "CellEgg/Partsz" : "XBOXgreen");
        t.name.renderOrder = drawOrder++;
        t.name.userData.strength = a;
      }
      y -= G.step.header;
      if (shown(y)) {
        place(t.first, G.rowX[0], y, G.rowZ, a);
        iconRow(n, t, y, first * PER, a);
      }
      y -= G.step.first;
      if (items > PER) {
        if (shown(y)) {
          place(t.second, G.rowX[1], y, G.rowZ, a);
          iconRow(n, t, y, (first + 1) * PER, a);
        }
        y -= G.step.next;
        if (items > PER * 2) {
          for (let row = 2; row < rows - first && row < VISIBLE && y > bottom; row++) {
            if (shown(y)) {
              while (t.others.length < row - 1) t.others.push(piece("otherRow", t.root));
              place(t.others[row - 2]!, G.rowX[2], y, G.rowZ, a);
              iconRow(n, t, y, (first + row) * PER, a);
            }
            y -= G.step.next;
          }
        }
      }
      y -= G.step.gap;
    }
  };

  /** The header and the meta panel's lines, for the selection. */
  const show = () => {
    const m = current;
    words.get("MEM_L2_text_stevesgames")?.(m.header.title);
    words.get("MEM_L2_text_total/freememory")?.(m.header.line);
    const list = sel.title >= 0 ? m.lists[sel.title] : undefined;
    const item = sel.item < 0 ? undefined : slotsOf(sel.title)[sel.item] ?? undefined;
    // As the script's OnSelChange fills them: with an item selected, the
    // title's name, then the item's name and its lines.
    const lines = item ? [list?.name ?? m.disc.name, item.name, ...item.lines] : list ? [list.name, ...list.lines] : [m.disc.name, ...m.disc.lines];
    for (let i = 0; i < 4; i++) words.get(`metaTextLine${i + 1}`)?.(lines[i] ?? "");
  };

  buildGrid();
  sel.selectTitle(-1, 0, true);
  fadeWithLevel(group, alpha);
  show();
  layout(0);

  // The pods to point at: the A and B pods' meshes.
  const podMeshes = (name: string) => { const out: THREE.Mesh[] = []; named.get(name)?.traverse((o) => { if ((o as THREE.Mesh).isMesh) out.push(o as THREE.Mesh); }); return out; };

  const level: Level = { name: "games", group, viewpoint: FILES_LEVEL.viewpoint, alpha };
  const screen: GamesScreen = {
    level,
    get tall() { return reach; },
    set tall(k) { reach = k; },
    get title() { return sel.title; },
    get item() { return sel.item; },
    setModel(m) {
      // The grid's pieces follow its slots: rebuilt when a title or a slot's kind changes.
      const shape = (g: GamesModel) => [g.disc.items ?? [], ...g.lists.map((l) => l.items)]
        .map((things, i) => `${i ? `${g.lists[i - 1]!.key}:${g.lists[i - 1]!.glyph}` : DISC}=${lineSlots(things).map((it) => (it ? it.glyph ?? "-" : "_")).join(",")}`).join("|");
      const rebuild = shape(m) !== shape(current);
      // The selection's title and item by key, to find again in the new model.
      const was = { title: sel.title < 0 ? DISC : current.lists[sel.title]?.key ?? DISC, item: sel.item >= 0 ? slotsOf(sel.title)[sel.item]?.key : undefined };
      current = m;
      sel.titles = m.lists.length;
      if (rebuild) buildGrid();
      const at = gridPlace(m, was.title, was.item);
      if (rebuild || at.title !== sel.title || at.item !== sel.item) {
        sel.prefColumn = -1;
        sel.item = -1;
        sel.selectTitle(at.title, 0, true);
        if (at.item >= 0) {
          sel.item = at.item;
          sel.prefColumn = at.item % PER;
          const row = Math.floor(at.item / PER);
          if (row >= VISIBLE) sel.iconRowScroll = row - (VISIBLE - 1);
        }
      }
      titles.forEach((t, i) => t.name.setText(i === 0 ? m.disc.name : m.lists[i - 1]!.name));
      // A badge whose word or picture changed (the game's art arriving) is
      // drawn again in place.
      if (!rebuild) for (const [key, list] of icons) if (!pictures.get(key)) for (const ic of list) ic.picture(badgeFor(key));
      show();
    },
    picture(key, t) {
      pictures.set(key, t);
      for (const m of icons.get(key) ?? []) m.picture(t ?? badgeFor(key));
    },
    act(input, now) {
      let moved = false;
      switch (input) {
        case "up": moved = sel.up(now); break;
        case "down": moved = sel.down(now); break;
        case "left": moved = sel.left(); break;
        case "right": moved = sel.right(); break;
        case "back": mats.flash("B", now); return { kind: "back" };
        case "select": {
          mats.flash("A", now);
          const it = sel.item >= 0 ? slotsOf(sel.title)[sel.item] ?? undefined : undefined;
          if (it?.inert) return { kind: "none" };
          return { kind: "pick", list: sel.title < 0 ? DISC : current.lists[sel.title]!.key, item: it?.key };
        }
      }
      if (!moved) return { kind: "none" };
      show();
      return { kind: "moved" };
    },
    point(target, now) {
      if (target.title !== sel.title) {
        sel.prefColumn = -1;
        sel.item = -1;
        sel.selectTitle(target.title, now);
      }
      if (target.item !== undefined && target.item < sel.count(sel.title) && !sel.gap(sel.title, target.item)) {
        sel.item = target.item;
        sel.prefColumn = target.item % PER;
        const row = Math.floor(target.item / PER);
        if (row < sel.iconRowScroll) sel.iconRowScroll = row;
        else if (row >= sel.iconRowScroll + VISIBLE) sel.iconRowScroll = row - (VISIBLE - 1);
      } else if (target.item === undefined) { sel.item = -1; sel.prefColumn = -1; sel.iconRowScroll = 0; }
      show();
    },
    targets() {
      const out: { key: string; meshes: THREE.Mesh[] }[] = [];
      titles.forEach((t, i) => {
        if (!t.header.holder.visible && !t.hilite.holder.visible) return;
        out.push({ key: `title:${i - 1}`, meshes: [...t.pod.meshes, ...(t.header.holder.visible ? t.header.meshes : t.hilite.meshes)] });
        t.items.forEach((it, j) => { if (it?.panel.holder.visible) out.push({ key: `item:${i - 1}:${j}`, meshes: it.icon.meshes }); });
      });
      // The pods' shells, not their arms and wires.
      out.push({ key: "B", meshes: podMeshes("MU_back_pod_outer") }, { key: "A", meshes: podMeshes("MU_select_pod_outer") });
      return out;
    },
    hover: (which) => mats.hover(which),
    enter(now) {
      sel.prefColumn = -1;
      sel.item = -1;
      sel.selectTitle(-1, now, true);
      show();
      loadedAt ??= now;
    },
    advance(now) {
      wall.advance(now);
      mats.advance(now);
      sel.advance(now);
      layout(now);
      const load = loadedAt === null ? 1 : Math.min(1, Math.max(0, (now - loadedAt) * INLINE_FADE));
      content.value = load;
    },
  };
  return screen;
}

/** A model for the dev page and the tests: Halo 2 and its lists. */
export function sampleGames(): GamesModel {
  const items = (list: string, names: [string, string][]): GamesItem[] =>
    names.map(([name, line], i) => ({ key: `${list}-${i}`, name, lines: [line] }));
  return {
    header: { title: "HALO 2", line: "41 HOURS PLAYED" },
    disc: { name: "Halo 2 disc", badge: "H2", lines: ["halo2.iso", "Set up in this browser", "A to change the disc"] },
    lists: [
      { key: "game-variants", name: "Game variants", badge: "GV", lines: ["6 variants", "A to pick one"], items: items("gv", [["Slayer", "Free for all"], ["Team Slayer", "4 v 4"], ["Capture the Flag", "Multi flag"], ["Oddball", "Ball"], ["King of the Hill", "Crazy king"], ["Juggernaut", "Free for all"]]) },
      { key: "map-variants", name: "Map variants", badge: "MV", lines: ["3 variants"], items: items("mv", [["Lockout Swords", "Lockout"], ["Midship Snipers", "Midship"], ["Zanzibar Rockets", "Zanzibar"]]) },
      { key: "cloud-saves", name: "Cloud saves", badge: "CS", lines: ["3 saves", "16 blocks"], items: items("cs", [["Campaign", "12 blocks"], ["Profile: Chief", "3 blocks"], ["Settings", "1 block"]]) },
      { key: "theater-films", name: "Theater films", badge: "TF", lines: ["2 films"], items: items("tf", [["Lockout 4:12", "Slayer"], ["Midship 9:40", "CTF"]]) },
      { key: "recent-matches", name: "Recent matches", badge: "RM", lines: ["5 matches"], items: items("rm", [["Lockout", "Slayer, won"], ["Midship", "CTF, lost"], ["Ascension", "Oddball, won"], ["Beaver Creek", "Slayer, won"], ["Coagulation", "CTF, lost"]]) },
    ],
  };
}
