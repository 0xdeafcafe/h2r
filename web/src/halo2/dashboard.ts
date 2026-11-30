// The picture on the room's TV, in the Live dashboard's own design
// (live.forbes.red, web/src/dash and web/src/styles/dash*.css): the same
// glass orb, jelly pods, menu bars, plates and type, drawn here with a few
// shaders and one canvas layer at 640 x 480, so the TV looks like the site.
// No file of Microsoft's and no one else's art.
//
// Two screens: home (the site's main menu: the orb with four bars on its
// ring; the room's things are the real menu, so nothing on it is chosen),
// and the setup (a disc going in and the game coming up): a header plate
// with the game's title, the big glass pod holding the case's cover, a
// plate with the step under way and the progress bar, and a plate of round
// tiles, one per step. It renders to a target that ./crt.ts puts on the
// tube. Its look is all in STYLE; its structure is this file.
// See docs/apps/h2-web/web-room.md, "The picture".

import * as THREE from "three";
// The site's menu ring (where each item sits round the orb): shared, a pure module.
import { ringPlace } from "../../src/dash/shape";
import { approach, type Phase, type RoomState } from "./roomState";
// The site's own main menu, the replica of the original dashboard's (docs/live/web/xdash.md).
import { ASPECT, ASPECT_WIDE, MAIN_MENU, WIDE_FROM, createXdashScene } from "../xdash/scene";
import { siteUrl } from "./siteBlobs";

export const SCREEN_W = 640, SCREEN_H = 480;

type Box = readonly [number, number, number, number];

/** Everything about the picture's look. Colours and type are the site's
 * dashboard tokens (web/src/styles/dash.css `.dx`, web/src/shared/theme.css);
 * lengths are pixels of the 640 x 480 picture unless they say otherwise. */
export const STYLE = {
  /** The site's two faces: --f-tech (headings, bars) and --f-cond (labels, plate text). */
  font: {
    tech: '"Orbitron", "Michroma", "Eurostile", "Arial Black", sans-serif',
    cond: '"Barlow Condensed", "Arial Narrow", "Roboto Condensed", sans-serif',
  },
  /** The `.dx` palette (dash.css). */
  colour: {
    black: "#010a01", deep: "#06280a", dark: "#0c4406", mid: "#1f7a0e", lime: "#7fe230",
    bright: "#b9f66e", pale: "#e6ffc0", ink: "#c6f296", inkSoft: "#86cf52",
    y1: "#f8ff9a", y2: "#dcea38", y3: "#a9c61a", yInk: "#183a03",
    /** A plate's tab label, its dt and its dd (dash.css `.dx-plate`). */
    tab: "#f0ffc8", term: "#9fe25c", value: "#ffffff",
  },
  /** The ground (dash-shell.css `.dx-bg`): a dark well lit from the orb, wide soft bands, a vignette. */
  ground: {
    well: ["#163b18", "#092610", "#020e08", "#010704"] as const, glow: ["#53882a", "#234e1e"] as const,
    /** How bright the well's glow is off the menu (the site's `brightness(.42)` on other screens). */
    away: 0.42, web: 0.008,
  },
  /** The main menu, laid out as the site's 1280 x 720 stage scaled into the picture. */
  home: {
    /** Picture pixels per stage unit, and where the stage's origin lands. */
    scale: 0.72, origin: [-146, 8] as const,
    /** The orb's centre on the stage (Dashboard.tsx ORB_X, ORB_Y), its ball's radius (dash-shell.css `.dx-orb`, orb.webp), and the split retaining rings' radii. */
    orb: [444, 318] as const, ball: 125, rings: [177, 190] as const,
    /** The bar (dash-shell.css `.dx-arc`): left of the pod's centre, width, height; a pod's ring radius. Stage units. */
    bar: { x: 64, width: 335, height: 35, text: 17.5 }, pod: 35,
    /** The four items, and the one lit as the site lights its selected item. */
    items: ["memory", "xbox live", "music", "settings"], focus: 0,
    /** The line under the orb (the site's `.dx-orb-count`). */
    status: { y: 404, size: 10 },
  },
  /** The setup's plates (header, details, steps) and the pod holding the cover. */
  setup: {
    header: [14, 8, 612, 84] as Box,
    details: [14, 296, 284, 176] as Box,
    steps: [310, 104, 316, 368] as Box,
    pod: { at: [156, 196] as const, radius: 82 },
    /** A step's tile: radius, its label's height and gap under it. */
    tile: { radius: 38, label: 22, gap: 10 },
    /** The progress bar inside the details plate: inset from the plate's left, right and bottom; height. */
    bar: { left: 22, right: 64, bottom: 30, height: 10 },
  },
  /** A plate (dash.css `.dx-plate`): its tab's height, the frame's thickness and chamfer. */
  plate: { tab: 20, frame: 5, chamfer: 9 },
  /** The glass pod with the cover in it: the case's turn, how far toward the rim its corners reach, its breath. */
  picture: { tilt: -0.08, fill: 0.78, pulse: 0.03, pulseTime: 3.4 },
  /** Seconds to fade a screen out, then the next one in. */
  fade: [0.25, 0.5] as const,
  /** How bright each phase's picture is as a light on the room (linear RGB per unit of gain). */
  light: { title: [0.045, 0.1, 0.012], nodisc: [0.07, 0.15, 0.018], editor: [0.07, 0.15, 0.018], reading: [0.08, 0.2, 0.02], disc: [0.1, 0.25, 0.026], boot: [0.115, 0.28, 0.03] } as Record<Phase, readonly [number, number, number]>,
};

/** The picture's two screens. */
export type Screen = "home" | "setup";

/** The screen for a phase: the setup while a disc goes in and the game comes up, home otherwise. */
export function screenOf(phase: Phase): Screen {
  return phase === "reading" || phase === "disc" || phase === "boot" ? "setup" : "home";
}

/** The replica's lens on the TV (Dashboard `lens`): at `share` 0 its own,
 * aspect 1.5 across the 4:3 picture; at 1 the site's page's lens for a
 * window `window` wide per unit high (`createXdash`'s `resize`), spread so
 * the part of a glass `glass` wide per unit high that fills that window,
 * once the camera has gone into it, shows exactly the site's frame. Between,
 * the tangents of the half fields go straight from one to the other.
 * docs/apps/h2-web/web-room-tv.md, "The aspect's morph". */
export function tvLens(share: number, window: number, glass: number): { fov: number; aspect: number } {
  const tall = Math.tan(MAIN_MENU.fov / 2);
  const site = window >= WIDE_FROM ? ASPECT_WIDE : ASPECT;
  // How much of the glass's width and height the window shows once the glass just covers it.
  const across = Math.min(1, window / glass), down = Math.min(1, glass / window);
  const v = tall + (tall / down - tall) * share;
  const h = tall * ASPECT + ((tall * site) / across - tall * ASPECT) * share;
  return { fov: THREE.MathUtils.radToDeg(2 * Math.atan(v)), aspect: h / v };
}

/** The stretch of the lens's morph (`lens`'s share) over which the TV's
 * words crossfade into the site's (PLAY MORE into LIFE'S SHORT, `menuWords`):
 * while the camera is still moving and the whole menu is reshaping, and done
 * before the glass covers the window, so the picture handed over (and the
 * first one back out) is the site's word for word. By eye: the crossfade
 * hidden in the morph. */
export const WORDS_SWAP = [0.1, 0.6] as const;

export interface Dashboard {
  /** The picture, 640 x 480. */
  readonly texture: THREE.Texture;
  /** The picture's light on the room, linear RGB per unit of the tube's gain. */
  readonly glow: THREE.Color;
  set(state: RoomState): void;
  /** Draw a frame. `seconds` is the room's clock. */
  update(seconds: number, dt: number): void;
  /** The main menu's words, top to bottom, and the item selected (the site's,
   * `menuWords` and `keptMenu`), and the site's own words, which the TV's
   * crossfade into as the lens morphs to the site's (`WORDS_SWAP`, `lens`). */
  menu(words: readonly string[], selected: number, site?: readonly string[]): void;
  /** Up (-1) or down (+1) the main menu, stopping at the ends; the item now selected. */
  menuMove(by: -1 | 1): number;
  /** The main menu's lens as the camera goes into the glass (`tvLens`):
   * `share` 0 is the TV's own framing, 1 the site's in a window `window`
   * wide per unit high, for a glass `glass` wide per unit high. */
  lens(share: number, window: number, glass: number): void;
  /** The main menu's select pod lights, as the site's A press lights it. */
  press(): void;
  /** Turn the main menu to item `i`, as the site's pointer does. */
  select(i: number): void;
  /** The main menu's item whose bar is at (`u`, `v`) on the picture (0 to
   * 1, `v` down), or null: for the pointer on the tube while it is driven. */
  barAt(u: number, v: number): number | null;
  /** The main menu at the window's own sharpness, `width` x `height` device
   * pixels (0 for none), drawn as the site's page draws it, in display
   * colours, for the room's flat pass over the glass (room.ts). Kept but
   * not drawn unless `draw`. Null while not drawn, or while home is not all
   * the picture shows (the setup, a fade between them). */
  sharp(width: number, height: number, draw: boolean): { texture: THREE.Texture; bright: number } | null;
  /** The picture as a PNG data URL. */
  picture(): string;
  dispose(): void;
}

// ---- layout ----------------------------------------------------------------

const H = STYLE.home;
/** A stage point (the site's units) in the picture. */
const stage = (x: number, y: number): [number, number] => [H.origin[0] + x * H.scale, H.origin[1] + y * H.scale];

/** Home's item `i`, where the site's ring puts it: its pod's centre, its scale (picture pixels per stage unit), opacity, how lit, and how far its bar hangs (stage units). */
export function homeItem(i: number) {
  const at = ringPlace(i - H.focus, H.orb[0], H.orb[1]);
  const [x, y] = stage(at.x, at.y);
  return { x, y, s: at.scale * H.scale, opacity: at.opacity, lit: at.lit, drop: at.drop };
}

/** Home's bar `i`: left, top, width, height. */
export function homeBar(i: number): Box {
  const it = homeItem(i), b = H.bar;
  return [it.x + b.x * it.s, it.y + (it.drop - b.height / 2) * it.s, b.width * it.s, b.height * it.s];
}

/** The orb on home: centre and ball radius. */
export function homeOrb(): readonly [number, number, number] {
  const [x, y] = stage(H.orb[0], H.orb[1]);
  return [x, y, H.ball * H.scale];
}

/** The steps plate's grid: columns for `n` tiles. */
const columns = (n: number) => (n <= 2 ? n : n <= 4 ? 2 : 3);

/** Step tile `i` of `n` in the steps plate: centre and radius. Its label sits under it. */
export function tileSpot(i: number, n: number): readonly [number, number, number] {
  const [x, y, w, h] = STYLE.setup.steps, T = STYLE.setup.tile;
  const cols = Math.max(1, columns(n)), rows = Math.max(1, Math.ceil(n / cols));
  const top = y + STYLE.plate.tab + 14, bottom = y + h - 16;
  const cellH = (bottom - top) / rows;
  const col = i % cols, row = Math.floor(i / cols);
  // The last row centred when it is short.
  const inRow = row === rows - 1 ? n - row * cols : cols;
  const cellW = (w - 24) / cols;
  const cx = x + 12 + cellW * (col + 0.5) + (cols - inRow) * cellW * 0.5;
  const cy = top + cellH * row + (cellH - (T.radius * 2 + T.gap + T.label)) / 2 + T.radius;
  return [cx, cy, T.radius];
}

/** A step tile's label: left, top, width, height. */
export function tileLabel(i: number, n: number): Box {
  const [cx, cy, r] = tileSpot(i, n), T = STYLE.setup.tile;
  const w = Math.min(132, (STYLE.setup.steps[2] - 24) / Math.max(1, columns(n)) - 12);
  return [cx - w / 2, cy + r + T.gap, w, T.label];
}

// ---- the steps' words and glyphs ----------------------------------------------

/** A step's glyph: the site's line glyphs (web/src/dash/parts.tsx GLYPHS, 24-unit box), and a play triangle of our own. */
const GLYPHS = {
  disc: "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM14 12a2 2 0 1 1-4 0 2 2 0 0 1 4 0ZM6 12a6 6 0 0 1 6-6",
  download: "M12 3V15M7 10.5L12 15.5L17 10.5M4 20H20",
  gear: "M12 8.5A3.5 3.5 0 1 1 11.9 8.5M12 2.5V5.5M12 18.5V21.5M2.5 12H5.5M18.5 12H21.5M5.3 5.3L7.4 7.4M16.6 16.6L18.7 18.7M5.3 18.7L7.4 16.6M16.6 7.4L18.7 5.3",
  play: "M8.5 5.5L18.5 12L8.5 18.5Z",
} as const;
type Glyph = keyof typeof GLYPHS;

/** What a step's label is about: its glyph, a short name for its tile, and what the screen says while it is under way. */
export function stepWords(label: string, i: number): { glyph: Glyph; short: string; doing: string } {
  const l = label.toLowerCase();
  if (/disc|read/.test(l)) return { glyph: "disc", short: "disc", doing: "reading the disc" };
  if (/runtime|fetch|download/.test(l)) return { glyph: "download", short: "runtime", doing: "fetching the runtime" };
  if (/lift|xbe|build/.test(l)) return { glyph: "gear", short: "lift", doing: `lifting ${l.match(/\S+\.xbe/)?.[0] ?? "the game"}` };
  if (/start|play|boot/.test(l)) return { glyph: "play", short: "start", doing: l.replace(/^start\b/, "starting") };
  const order: Glyph[] = ["disc", "download", "gear", "play"];
  return { glyph: order[Math.min(i, order.length - 1)]!, short: l.split(/\s+/).pop() ?? l, doing: l };
}

// ---- shaders -----------------------------------------------------------------

const PLAIN_VERT = /* glsl */ `
  varying vec2 vUv;
  void main() { vUv = uv; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`;

// The site's ground (dash-shell.css .dx-bg): two elliptical gradients round
// the orb, soft bands, a faint mesh and a vignette.
const GROUND_FRAG = /* glsl */ `
  uniform float time; uniform vec2 at; uniform float away; uniform float web;
  uniform vec3 w0; uniform vec3 w1; uniform vec3 w2; uniform vec3 w3; uniform vec3 g0; uniform vec3 g1; uniform vec3 lime;
  varying vec2 vUv;
  void main() {
    vec2 p = vec2(vUv.x * 640.0, (1.0 - vUv.y) * 480.0);
    vec2 stageSize = vec2(1280.0, 720.0) * ${H.scale.toFixed(3)};
    vec2 o = p - at;
    float e2 = length(o / (stageSize * vec2(0.92, 1.15)));
    vec3 c = e2 < 0.4 ? mix(w0, w1, e2 / 0.4) : e2 < 0.78 ? mix(w1, w2, (e2 - 0.4) / 0.38) : mix(w2, w3, clamp((e2 - 0.78) / 0.22, 0.0, 1.0));
    float e1 = length(o / (stageSize * vec2(0.47, 0.65)));
    vec4 glow = e1 < 0.54 ? mix(vec4(g0, 0.5), vec4(g1, 0.3), e1 / 0.54) : mix(vec4(g1, 0.3), vec4(g1, 0.0), clamp((e1 - 0.54) / 0.46, 0.0, 1.0));
    c = mix(c, glow.rgb, glow.a);
    // Wide soft arcs, as if the tube's wall caught the light in bands.
    float b1 = length((p - at - stageSize * vec2(0.16, 0.04)) / (stageSize * vec2(0.58, 0.84)));
    float b2 = length((p - at - stageSize * vec2(0.26, 0.08)) / (stageSize * vec2(0.92, 1.28)));
    float bands = smoothstep(0.71, 0.75, b1) * smoothstep(0.84, 0.75, b1) * 0.1 + smoothstep(0.8, 0.84, b2) * smoothstep(0.9, 0.84, b2) * 0.09;
    c += vec3(0.235, 0.627, 0.133) * bands * mix(away, 1.0, 0.5);
    // A faint mesh, pulled a little out of square, strongest beside the orb.
    vec2 g = p + vec2(sin(p.y * 0.021 + time * 0.1), cos(p.x * 0.019 - time * 0.08)) * 6.0;
    float lines = smoothstep(0.985, 1.0, max(cos(g.x * 0.1047), cos(g.y * 0.1047)));
    float turn = 0.5 + 0.5 * sin(atan(o.y, o.x) * 2.0 - time * 0.05);
    c += lime * lines * web * (0.4 + 0.6 * turn) * smoothstep(1.0, 0.2, e2);
    c *= away;
    // The vignette.
    float v = length(o / (stageSize * vec2(0.82, 0.85)));
    c = mix(c, vec3(0.0, 0.03, 0.025), smoothstep(0.32, 1.0, v) * 0.85);
    gl_FragColor = linearToOutputTexel(vec4(c, 1.0));
  }`;

// One glass orb on a square: the orb fills ORB_FILL of it, the rest its halo.
// pod 0: the site's orb (orb.webp): a yellow-green ball lit from inside with
// drifting skins. pod 1: the site's big glass pod (.dx-bigpod): dark green
// glass in a bright rim, the cover, or a turning wire sphere, inside.
const ORB_FILL = 0.5;
const ORB_FRAG = /* glsl */ `
  uniform float time; uniform float bright; uniform float lit; uniform float seed; uniform float pod; uniform float wire;
  uniform sampler2D picture; uniform float pictured; uniform vec3 fit;
  varying vec2 vUv;
  vec3 hex(float r, float g, float b) { return pow(vec3(r, g, b) / 255.0, vec3(2.2)); }
  float line(float v, float w) { return smoothstep(w, 0.0, abs(v)); }
  void main() {
    vec2 p = (vUv - 0.5) * 2.0 / ${ORB_FILL.toFixed(2)};
    float d = length(p), a = atan(p.y, p.x);
    float inside = smoothstep(1.0, 0.98, d);
    vec3 c;
    vec3 outside;
    if (pod < 0.5) {
      // The orb: a pale yellow-green heart, green body, a darker band, a bright rim.
      c = mix(hex(232.0, 250.0, 120.0), hex(150.0, 205.0, 40.0), smoothstep(0.0, 0.55, length(p - vec2(-0.05, -0.08))));
      c = mix(c, hex(70.0, 128.0, 18.0), smoothstep(0.5, 0.93, d));
      c = mix(c, hex(190.0, 240.0, 90.0), smoothstep(0.9, 1.0, d) * 0.7);
      // Skins: soft sheets swirling round the heart, each with a bright edge.
      float skins = 0.0;
      for (int i = 0; i < 4; i++) {
        float fi = float(i);
        float r = 0.3 + fi * 0.2 + 0.1 * sin(a * 2.0 + fi * 1.9 + seed + time * (0.07 + 0.03 * fi)) + 0.12 * sin(a - fi + time * 0.04);
        float sheet = smoothstep(0.02, -0.14, d - r) * smoothstep(-0.4, 0.0, d - r);
        skins += line(d - r, 0.02) * (0.5 + 0.5 * sin(a * 1.0 + fi * 2.3 + time * 0.05)) + sheet * 0.12;
      }
      c += hex(225.0, 255.0, 150.0) * skins * 0.26 * (0.6 + 0.4 * lit);
      // A faint grid on the glass.
      float gl = max(line(sin(p.x / sqrt(max(0.02, 1.0 - p.y * p.y)) * 5.0), 0.06), line(sin(p.y * 7.0), 0.05));
      c += hex(200.0, 240.0, 120.0) * gl * 0.06 * (1.0 - d * 0.5);
      // The glass over it: a highlight high on the left, a thin bright edge.
      vec2 k = (p - vec2(-0.45, 0.52)) * vec2(1.0, 1.7);
      c += vec3(1.0, 1.0, 0.9) * exp(-dot(k, k) / 0.035) * 0.6;
      c += hex(220.0, 255.0, 160.0) * line(d - 0.975, 0.03) * 0.5;
      // Outside: the halo (.dx-orb-halo) and the drifting skins round the ball.
      float h = d / 2.0;
      float halo = h < 0.38 ? mix(0.32, 0.16, h / 0.38) : h < 0.58 ? mix(0.16, 0.06, (h - 0.38) / 0.2) : mix(0.06, 0.0, clamp((h - 0.58) / 0.12, 0.0, 1.0));
      float outer = 0.0;
      for (int i = 0; i < 3; i++) {
        float fi = float(i);
        float r = 1.03 + 0.04 * fi + 0.05 * sin(a * (3.0 + fi * 2.0) + seed * 1.3 + fi + time * (0.05 + 0.02 * fi));
        outer += line(d - r, 0.012) * (0.5 - 0.12 * fi);
      }
      outside = hex(170.0, 245.0, 60.0) * halo * (0.8 + 0.4 * lit) + hex(196.0, 255.0, 150.0) * outer * 0.5;
    } else {
      // The big pod: dark green glass that brightens to a pale rim.
      c = d < 0.62 ? hex(40.0, 130.0, 14.0) : d < 0.8 ? mix(hex(44.0, 140.0, 14.0), hex(84.0, 190.0, 32.0), (d - 0.62) / 0.18)
        : d < 0.91 ? mix(hex(84.0, 190.0, 32.0), hex(140.0, 235.0, 62.0), (d - 0.8) / 0.11) : mix(hex(140.0, 235.0, 62.0), hex(226.0, 255.0, 176.0), clamp((d - 0.91) / 0.055, 0.0, 1.0));
      float hole = length((p / 0.95) - vec2(0.0, 0.16)) ;
      vec3 deep = mix(hex(28.0, 108.0, 11.0), mix(hex(11.0, 61.0, 5.0), hex(6.0, 42.0, 3.0), smoothstep(0.62, 1.0, hole)), smoothstep(0.0, 0.62, hole));
      c = mix(c, deep, smoothstep(0.95, 0.8, d));
      // A wire sphere turning while the disc is read (parts.tsx WireSphere).
      float w = 0.0;
      for (int i = 0; i < 4; i++) {
        float rx = 0.94 * abs(sin(float(i) * 0.785 + time * 0.35));
        w += line(length(p / vec2(max(rx, 0.02), 0.94)) - 1.0, 0.012 / max(rx, 0.15));
      }
      for (int i = -3; i <= 3; i++) {
        float y = float(i) * 0.24, rx = sqrt(max(0.0, 0.94 * 0.94 - y * y));
        w += line(length((p - vec2(0.0, y)) / vec2(max(rx, 0.02), max(rx * 0.16, 0.01))) - 1.0, 0.05);
      }
      c += hex(190.0, 255.0, 110.0) * min(w, 1.0) * 0.4 * wire * smoothstep(0.95, 0.85, d);
      // The cover: a case, a little turned, in a pale edge.
      float cs = cos(fit.z), sn = sin(fit.z);
      vec2 r = vec2(p.x * cs - p.y * sn, p.x * sn + p.y * cs);
      vec2 q = abs(r) / fit.xy;
      float m = max(q.x, q.y);
      float sheet = smoothstep(1.0, 0.985, m) * pictured;
      c = mix(c, hex(150.0, 255.0, 70.0) * 0.6, smoothstep(1.14, 1.0, m) * (1.0 - sheet) * pictured * 0.55);
      vec3 art = texture2D(picture, r / fit.xy * 0.5 + 0.5).rgb;
      c = mix(c, art, sheet);
      c = mix(c, hex(200.0, 255.0, 140.0), line(m - 1.0, 0.02) * pictured * 0.8);
      // The glass (.dx-bigpod-glass): a highlight high up, a pale light low down, a bright inner ring.
      vec2 k = (p - vec2(-0.3, 0.78)) / vec2(0.56, 0.3);
      c += vec3(1.0) * smoothstep(1.0, 0.0, length(k)) * 0.32;
      vec2 l = (p - vec2(0.2, -0.98)) / vec2(0.78, 0.3);
      c += hex(225.0, 255.0, 150.0) * smoothstep(1.0, 0.0, length(l)) * 0.4;
      c += hex(230.0, 255.0, 170.0) * smoothstep(0.84, 0.96, d) * smoothstep(1.0, 0.96, d) * 0.35;
      float halo = exp(-max(d - 1.0, 0.0) * 9.0) * 0.45 + exp(-max(d - 1.0, 0.0) * 3.0) * 0.18;
      outside = hex(150.0, 255.0, 60.0) * halo * (0.8 + 0.4 * lit);
    }
    outside *= 1.0 - inside;
    gl_FragColor = linearToOutputTexel(vec4((c * inside + outside) * bright, inside));
  }`;

// The step under way: a bright ring round its tile that breathes (dash.css `.dx-sat.on`).
const RING_FRAG = /* glsl */ `
  uniform float time; uniform vec3 y1; varying vec2 vUv;
  void main() {
    float d = length(vUv - 0.5) * 2.0;
    float pulse = 0.62 + 0.38 * sin(time * 3.5);
    float ring = smoothstep(0.035, 0.0, abs(d - 0.74)) + exp(-abs(d - 0.74) * 14.0) * 0.5;
    gl_FragColor = linearToOutputTexel(vec4(y1 * ring * pulse * smoothstep(1.0, 0.9, d), 1.0));
  }`;

// The progress bar's fill: the selected yellow, top to bottom (dash.css `.dx-go`).
const FILL_FRAG = /* glsl */ `
  uniform vec3 y1; uniform vec3 y2; uniform vec3 y3; varying vec2 vUv;
  void main() {
    float t = 1.0 - vUv.y;
    vec3 c = t < 0.5 ? mix(y1, y2, t * 2.0) : mix(y2, y3, t * 2.0 - 1.0);
    gl_FragColor = linearToOutputTexel(vec4(c, 1.0));
  }`;

const linear = (hex: string) => new THREE.Color(hex);

/** The site's fonts, from the Live app's folder (web/src/dash/fonts, as dash.css loads them). */
function loadFonts(): Promise<unknown> {
  if (typeof FontFace === "undefined" || typeof document === "undefined" || !document.fonts) return Promise.resolve();
  const faces = [
    new FontFace("Orbitron", `url(${new URL("../../src/dash/fonts/Orbitron-wght.ttf", import.meta.url).href})`, { weight: "400 900" }),
    new FontFace("Barlow Condensed", `url(${new URL("../../src/dash/fonts/BarlowCondensed-Medium.ttf", import.meta.url).href})`, { weight: "500" }),
    new FontFace("Barlow Condensed", `url(${new URL("../../src/dash/fonts/BarlowCondensed-SemiBold.ttf", import.meta.url).href})`, { weight: "600" }),
  ];
  return Promise.all(faces.map((f) => f.load().then((l) => { document.fonts.add(l); }, () => undefined)));
}

/** The dashboard drawn here is the one the tube shows. */
export function createDashboard(renderer: THREE.WebGLRenderer, still: boolean): Dashboard {
  const target = new THREE.WebGLRenderTarget(SCREEN_W, SCREEN_H, { samples: 4, depthBuffer: true, generateMipmaps: true, minFilter: THREE.LinearMipmapLinearFilter, magFilter: THREE.LinearFilter });
  target.texture.colorSpace = THREE.SRGBColorSpace;
  // One unit is one pixel; +Y is up, so a picture row y sits at SCREEN_H - y.
  const camera = new THREE.OrthographicCamera(0, SCREEN_W, SCREEN_H, 0, -400, 400);
  const scene = new THREE.Scene();
  const add = <T extends THREE.Object3D>(o: T, order: number) => { o.renderOrder = order; scene.add(o); return o; };
  const flat = { depthTest: false, depthWrite: false } as const;
  const additive = { transparent: true, blending: THREE.AdditiveBlending, ...flat } as const;
  // The orbs hide what is behind them and add their glow around: colour already times alpha.
  const glass = { transparent: true, blending: THREE.CustomBlending, blendSrc: THREE.OneFactor, blendDst: THREE.OneMinusSrcAlphaFactor, ...flat } as const;
  const C = STYLE.colour, S = STYLE.setup;
  const shared = { time: { value: 0 }, bright: { value: 1 } };
  const G = STYLE.ground;

  const groundAt = { value: new THREE.Vector2() }, away = { value: 1 };
  const ground = add(new THREE.Mesh(new THREE.PlaneGeometry(SCREEN_W, SCREEN_H), new THREE.ShaderMaterial({
    uniforms: {
      time: shared.time, at: groundAt, away, web: { value: G.web }, lime: { value: linear(C.lime) },
      w0: { value: linear(G.well[0]) }, w1: { value: linear(G.well[1]) }, w2: { value: linear(G.well[2]) }, w3: { value: linear(G.well[3]) },
      g0: { value: linear(G.glow[0]) }, g1: { value: linear(G.glow[1]) },
    },
    vertexShader: PLAIN_VERT, fragmentShader: GROUND_FRAG, ...flat,
  })), 0);
  ground.position.set(SCREEN_W / 2, SCREEN_H / 2, -300);

  const blank = new THREE.DataTexture(new Uint8Array([0, 0, 0, 255]), 1, 1);
  blank.needsUpdate = true;
  const orbGeometry = new THREE.PlaneGeometry(2 / ORB_FILL, 2 / ORB_FILL);
  /** A glass orb of radius 1 at the origin; scale it to its size. */
  function makeOrb(seed: number, pod: number) {
    const uniforms = { ...shared, lit: { value: 0 }, seed: { value: seed }, pod: { value: pod }, wire: { value: 0 }, picture: { value: blank as THREE.Texture }, pictured: { value: 0 }, fit: { value: new THREE.Vector3(1, 1, 0) } };
    const mesh = add(new THREE.Mesh(orbGeometry, new THREE.ShaderMaterial({ uniforms, vertexShader: PLAIN_VERT, fragmentShader: ORB_FRAG, ...glass })), 2);
    mesh.visible = false;
    return { mesh, uniforms };
  }
  // The site's orb on home; the big pod that holds the cover on the setup.
  const orb = makeOrb(0.4, 0);
  const holder = makeOrb(7.3, 1);
  const P = STYLE.picture;
  // The cover on the room's game case (web/halo2/scripts/room_cover.py), 540 x 760.
  // A blob on live.forbes.red (siteBlobs.ts).
  let gone = false;
  let cover: THREE.Texture | null = null;
  void siteUrl("room/cover.webp").then((url) => {
    if (gone) return;
    cover = new THREE.TextureLoader().load(url, (loaded) => {
      if (gone) return;
      loaded.colorSpace = THREE.SRGBColorSpace;
      const { width, height } = loaded.image as { width: number; height: number };
      const half = Math.hypot(width, height) / 2;
      holder.uniforms.picture.value = loaded;
      holder.uniforms.fit.value.set((width / 2 / half) * P.fill, (height / 2 / half) * P.fill, P.tilt);
    });
  });

  // The words, bars, pods, plates and tiles: one 2D layer, redrawn when the state changes.
  const canvas = document.createElement("canvas");
  canvas.width = SCREEN_W;
  canvas.height = SCREEN_H;
  const g = canvas.getContext("2d")!;
  const layer = new THREE.CanvasTexture(canvas);
  layer.colorSpace = THREE.SRGBColorSpace;
  const wordsMaterial = new THREE.MeshBasicMaterial({ map: layer, transparent: true, ...flat });
  const words = add(new THREE.Mesh(new THREE.PlaneGeometry(SCREEN_W, SCREEN_H), wordsMaterial), 5);
  words.position.set(SCREEN_W / 2, SCREEN_H / 2, 200);

  const ring = add(new THREE.Mesh(new THREE.PlaneGeometry(1, 1), new THREE.ShaderMaterial({ uniforms: { time: shared.time, y1: { value: linear(C.y1) } }, vertexShader: PLAIN_VERT, fragmentShader: RING_FRAG, ...additive })), 6);
  ring.position.z = 210;
  const fill = add(new THREE.Mesh(new THREE.PlaneGeometry(1, 1).translate(0.5, 0, 0), new THREE.ShaderMaterial({
    uniforms: { y1: { value: linear(C.y1) }, y2: { value: linear(C.y2) }, y3: { value: linear(C.y3) } },
    vertexShader: PLAIN_VERT, fragmentShader: FILL_FRAG, transparent: true, ...flat,
  })), 6);
  fill.position.z = 210;
  const shade = add(new THREE.Mesh(new THREE.PlaneGeometry(SCREEN_W, SCREEN_H), new THREE.MeshBasicMaterial({ color: 0x000000, transparent: true, opacity: 0, ...flat })), 9);
  shade.position.set(SCREEN_W / 2, SCREEN_H / 2, 300);

  // Home is the site's main menu itself: the replica draws into a target of
  // its own, and a quad lays it on the picture under the shade.
  const xdash = createXdashScene();
  let menuWords: string[] = [];
  let siteWords: string[] = [];
  /** The lens's share and shapes (Dashboard `lens`). */
  let lensAt = { share: 0, window: 4 / 3, glass: 4 / 3 };
  const menuTarget = new THREE.WebGLRenderTarget(SCREEN_W, SCREEN_H, { samples: 4, depthBuffer: false });
  // The flat pass's picture (Dashboard `sharp`): the replica again, at the
  // window's size, drawn only while the room asks for it.
  let sharpTarget: THREE.WebGLRenderTarget | null = null, sharpDrawn = false;
  const menuQuad = add(new THREE.Mesh(new THREE.PlaneGeometry(SCREEN_W, SCREEN_H), new THREE.ShaderMaterial({
    uniforms: { picture: { value: menuTarget.texture }, bright: shared.bright },
    vertexShader: PLAIN_VERT,
    // The replica writes display colours; the picture holds linear light.
    fragmentShader: /* glsl */ `
      uniform sampler2D picture; uniform float bright; varying vec2 vUv;
      void main() { vec3 c = texture2D(picture, vUv).rgb; gl_FragColor = vec4(sRGBTransferEOTF(vec4(c, 1.0)).rgb * bright, 1.0); }`,
    ...flat,
  })), 8);
  menuQuad.position.set(SCREEN_W / 2, SCREEN_H / 2, 250);

  let shown: RoomState = { phase: "nodisc", rows: [], sel: 0, title: "", note: "", progress: null, remembered: null };
  let wanted = shown;
  const showing = () => screenOf(shown.phase);
  let veil = 0; // 0 clear, 1 black
  let leaving = false;
  const glow = new THREE.Color();

  // ---- drawing helpers ----

  const glyphs = new Map<Glyph, Path2D>();
  const glyphPath = (name: Glyph) => { let p = glyphs.get(name); if (!p) { p = new Path2D(GLYPHS[name]); glyphs.set(name, p); } return p; };

  function type(face: "tech" | "cond", weight: number, size: number, spacing = 0) {
    g.font = `${weight} ${size}px ${STYLE.font[face]}`;
    g.letterSpacing = `${(spacing * size).toFixed(2)}px`;
  }
  /** Set `text`'s type, shrunk to fit `room` if it must be. */
  function fitted(text: string, face: "tech" | "cond", weight: number, size: number, room: number, spacing = 0) {
    type(face, weight, size, spacing);
    const wide = g.measureText(text).width;
    if (wide > room) type(face, weight, Math.max(7, (size * room) / wide), spacing);
  }
  function text(s: string, x: number, y: number, colour: string, align: CanvasTextAlign = "left", base: CanvasTextBaseline = "alphabetic") {
    g.textAlign = align;
    g.textBaseline = base;
    g.fillStyle = colour;
    g.fillText(s, x, y);
  }
  /** A rectangle with its corners cut off at 45 degrees. */
  function chamfered(x: number, y: number, w: number, h: number, c: number) {
    g.beginPath();
    g.moveTo(x + c, y); g.lineTo(x + w - c, y); g.lineTo(x + w, y + c); g.lineTo(x + w, y + h - c);
    g.lineTo(x + w - c, y + h); g.lineTo(x + c, y + h); g.lineTo(x, y + h - c); g.lineTo(x, y + c);
    g.closePath();
  }
  const vertical = (y0: number, y1: number, stops: [number, string][]) => {
    const grad = g.createLinearGradient(0, y0, 0, y1);
    for (const [at, colour] of stops) grad.addColorStop(Math.min(1, Math.max(0, at)), colour);
    return grad;
  };

  /** A plate (dash.css `.dx-plate`, parts.tsx Plate): green glass in a bevelled
   * frame with its corners cut, a tab at its top left carrying a small label.
   * Returns the inside's box. */
  function plate(box: Box, tab: string): Box {
    const [x, y, w, h] = box, T = STYLE.plate;
    const top = y + T.tab / 2, c = T.chamfer, f = T.frame;
    // The frame's glow and body.
    g.save();
    g.shadowColor = "rgba(120,255,40,.35)";
    g.shadowBlur = 8;
    chamfered(x, top, w, h - (top - y), c);
    g.fillStyle = vertical(top, y + h, [[0, "#6fae2c"], [0.08, "#3b6a16"], [0.6, "#2b5410"], [1, "#1f420b"]]);
    g.fill();
    g.restore();
    g.lineWidth = 1;
    g.strokeStyle = "rgba(205,255,130,.7)";
    g.stroke();
    // The glass inside it.
    const ix = x + f, iy = top + f + 6, iw = w - f * 2, ih = h - (iy - y) - f;
    chamfered(ix, iy, iw, ih, c - 2);
    const sheen = 44 * 0.6;
    g.fillStyle = vertical(iy, iy + ih, [[0, "#25790d"], [0.45, "#145607"], [1, "#0a3804"]]);
    g.fill();
    g.fillStyle = vertical(iy, iy + sheen, [[0, "rgba(200,255,140,.3)"], [1, "rgba(200,255,140,0)"]]);
    g.fill();
    g.strokeStyle = "rgba(10,40,4,.9)";
    g.stroke();
    // The tab, over the frame's top left.
    type("cond", 600, 12.5, 0.12);
    const label = tab.toUpperCase();
    const tw = Math.max(78, g.measureText(label).width + 30), th = T.tab;
    const tx = x + 6;
    g.beginPath();
    g.moveTo(tx, y + 5); g.lineTo(tx + 5, y); g.lineTo(tx + tw - th * 0.55, y); g.lineTo(tx + tw, y + th * 0.55);
    g.lineTo(tx + tw - th * 0.45, y + th); g.lineTo(tx + 5, y + th); g.lineTo(tx, y + th - 5); g.closePath();
    g.fillStyle = vertical(y, y + th, [[0, "#8fe04a"], [0.45, "#4fae1c"], [0.5, "#3a9412"], [1, "#2a7a0c"]]);
    g.fill();
    g.strokeStyle = "rgba(230,255,170,.85)";
    g.stroke();
    g.save();
    g.shadowColor = "rgba(0,40,0,.9)";
    g.shadowOffsetY = 1;
    g.shadowBlur = 2;
    text(label, tx + (tw - th * 0.3) / 2, y + th / 2 + 1, C.tab, "center", "middle");
    g.restore();
    return [ix, iy, iw, ih];
  }

  /** A plate's heading (dash.css `.dx-plate > h2`): pale Orbitron in lower
   * case, lit; a game's title (`caps`) in capitals, as its case prints it. */
  function heading(raw: string, x: number, y: number, size: number, room: number, caps = false) {
    const s = caps ? raw.toUpperCase() : raw.toLowerCase();
    fitted(s, "tech", 700, size, room, 0.08);
    g.save();
    g.shadowColor = "rgba(0,40,0,.7)";
    g.shadowOffsetY = 2;
    text(s, x, y, C.pale);
    g.shadowOffsetY = 0;
    g.shadowColor = "rgba(180,255,100,.5)";
    g.shadowBlur = 10;
    text(s, x, y, C.pale);
    g.restore();
  }

  // ---- home: the site's main menu ----

  /** A menu pod (parts.tsx Pod): a soft ring of green jelly round a dark hole,
   * filled with pale light when its item is lit. */
  function pod(cx: number, cy: number, s: number, lit: number, seed: number) {
    const u = (v: number) => v * s;
    g.save();
    g.translate(cx, cy);
    g.globalAlpha *= 1;
    g.shadowColor = "rgba(74,168,36,.6)";
    g.shadowBlur = u(14);
    g.beginPath(); g.arc(0, 0, u(30), 0, Math.PI * 2);
    g.strokeStyle = "rgba(74,168,36,.3)"; g.lineWidth = u(9); g.stroke();
    g.shadowBlur = 0;
    const hole = g.createRadialGradient(0, 0, 0, 0, 0, u(26));
    hole.addColorStop(0, "#010801"); hole.addColorStop(0.62, "#051f06"); hole.addColorStop(1, "#14480d");
    g.beginPath(); g.arc(0, 0, u(26), 0, Math.PI * 2); g.fillStyle = hole; g.fill();
    // The jelly ring, a little lumpy.
    const rim = g.createRadialGradient(u(-3), u(-4), 0, u(-3), u(-4), u(38));
    rim.addColorStop(0.58, "rgba(31,95,18,.85)"); rim.addColorStop(0.68, "rgba(95,164,52,.82)"); rim.addColorStop(0.8, "rgba(156,204,100,.8)");
    rim.addColorStop(0.9, "rgba(122,182,70,.76)"); rim.addColorStop(1, "rgba(63,138,34,.55)");
    g.beginPath();
    for (let k = 0; k <= 48; k++) {
      const a = (k / 48) * Math.PI * 2, r = u(29.5 + 1.2 * Math.sin(a * 3 + seed * 1.7) + 0.8 * Math.sin(a * 5 + seed));
      if (k === 0) g.moveTo(r * Math.cos(a), r * Math.sin(a)); else g.lineTo(r * Math.cos(a), r * Math.sin(a));
    }
    g.closePath();
    g.strokeStyle = rim; g.lineWidth = u(11.5); g.stroke();
    // A fold and the shine.
    g.lineCap = "round";
    g.beginPath(); g.arc(0, 0, u(27.5), seed * 1.97 + 0.2, seed * 1.97 + 1.2); g.strokeStyle = "rgba(23,77,14,.5)"; g.lineWidth = u(2.2); g.stroke();
    g.beginPath(); g.arc(0, 0, u(30.5), Math.PI * 1.1, Math.PI * 1.45); g.strokeStyle = `rgba(224,244,188,${0.5 + 0.35 * lit})`; g.lineWidth = u(3); g.stroke();
    if (lit > 0) {
      const light = g.createRadialGradient(0, 0, 0, 0, 0, u(25.5));
      light.addColorStop(0, "#f4ffab"); light.addColorStop(0.5, "#d3ee71"); light.addColorStop(0.8, "rgba(163,208,78,.85)"); light.addColorStop(1, "rgba(134,168,90,0)");
      g.globalAlpha *= lit;
      g.shadowColor = "rgba(228,255,120,.9)"; g.shadowBlur = u(16);
      g.beginPath(); g.arc(0, 0, u(25.5), 0, Math.PI * 2); g.fillStyle = light; g.fill();
    }
    g.restore();
  }

  /** The tendril from a pod to its bar, and the bracket behind the bar's top
   * left corner (parts.tsx Vine and Bracket), in the item's own units. */
  function vineAndBracket(s: number, drop: number, on: boolean) {
    g.save();
    g.scale(s, s);
    g.lineWidth = 1 / Math.max(s, 0.5);
    g.lineJoin = "round";
    g.strokeStyle = on ? "#d2eb99" : "rgba(143,208,96,.62)";
    if (on) { g.shadowColor = "#ceff65"; g.shadowBlur = 4; }
    // The vine's box sits at (22, -38) in the pod's units, 36 x 26.
    g.save();
    g.translate(22, -38);
    g.stroke(new Path2D("M2 23L6 17L5 11L10 7L16 8L18 4L24 5L28 9V14"));
    g.globalAlpha *= 0.7;
    g.stroke(new Path2D("M10 7L9 2H13M18 4L21 1M24 5L31 4L33 7M5 11L1 10"));
    g.restore();
    // Its drop to the bar, with a foot onto the bracket.
    g.beginPath();
    g.moveTo(50, -24); g.lineTo(50, drop - 28.5); g.quadraticCurveTo(50, drop - 25.5, 53, drop - 25.5); g.lineTo(58, drop - 25.5);
    g.stroke();
    g.shadowBlur = 0;
    // The bracket: its box (-12 -13, 124 x 56) sits at (-36, -14) of the bar's top left.
    const bx = H.bar.x - 36 + 12, by = drop - H.bar.height / 2 - 14 + 13;
    g.translate(bx, by);
    g.strokeStyle = `rgba(150,214,100,${on ? 0.33 : 0.5})`;
    g.stroke(new Path2D("M-7 24V-5L-3 -9H86L95 0"));
    g.stroke(new Path2D("M-7 28V33L-2 38H26"));
    g.globalAlpha *= 0.55;
    g.stroke(new Path2D("M-2 -4.5H80"));
    g.restore();
  }

  /** A menu bar (dash-shell.css `.dx-bar`): long dark green glass with its
   * right end cut to a point; lit, a yellow-green plate over it. */
  function menuBar(x: number, y: number, w: number, h: number, label: string, on: boolean, size: number) {
    const shape = () => {
      const r = h * 0.16;
      g.beginPath();
      g.moveTo(x + r, y); g.lineTo(x + w - h * 0.62, y); g.lineTo(x + w, y + h * 0.5); g.lineTo(x + w - h * 0.5, y + h);
      g.lineTo(x + r, y + h); g.quadraticCurveTo(x, y + h, x, y + h - r); g.lineTo(x, y + r); g.quadraticCurveTo(x, y, x + r, y);
      g.closePath();
    };
    g.save();
    shape();
    g.shadowColor = "#001003"; g.shadowOffsetY = h * 0.08; g.shadowBlur = h * 0.06;
    g.fillStyle = on
      // The lit bar's yellow-green (menu-bar-selected.webp), a step under the badges' yellow so it holds its words on the tube.
      ? vertical(y, y + h, [[0, "#e4f66a"], [0.5, "#c2e02c"], [1, "#94bc14"]])
      : vertical(y, y + h, [[0, "#1d6a12"], [0.12, "#0f4a0a"], [0.55, "#083306"], [1, "#0c4208"]]);
    if (on) { g.shadowColor = "rgba(230,255,90,.7)"; g.shadowOffsetY = 0; g.shadowBlur = h * 0.5; }
    g.fill();
    g.restore();
    // The glass's sheen and its pale hairline.
    g.save();
    shape();
    g.clip();
    g.fillStyle = vertical(y, y + h * 0.5, [[0, on ? "rgba(255,255,230,.6)" : "rgba(190,255,140,.22)"], [1, "rgba(255,255,255,0)"]]);
    g.fillRect(x, y, w, h * 0.5);
    g.restore();
    shape();
    g.lineWidth = 1;
    g.strokeStyle = on ? "rgba(251,255,184,.95)" : "rgba(150,230,100,.6)";
    g.stroke();
    if (on) {
      // The small mark off the lit bar's point.
      g.beginPath(); g.moveTo(x + w + 2, y + h / 2 - h * 0.11); g.lineTo(x + w + 2 + h * 0.14, y + h / 2); g.lineTo(x + w + 2, y + h / 2 + h * 0.11); g.closePath();
      g.fillStyle = "#395025"; g.fill();
    }
    fitted(label.toUpperCase(), "tech", on ? 750 : 650, size, w - h * 1.2, 0.055);
    text(label.toUpperCase(), x + h * 0.45, y + h / 2 + 1, on ? "#1a350a" : "#d7eda9", "left", "middle");
  }

  /** The orb's split retaining rings (dash-shell.css `.dx-orb::before/::after`). */
  function retainingRings(cx: number, cy: number) {
    const seat = (r: number, turn: number, alpha: number) => {
      const grad = g.createConicGradient(((-40 - 90 + turn) * Math.PI) / 180, cx, cy);
      const deg = (v: number) => v / 360;
      grad.addColorStop(0, "#9dc970"); grad.addColorStop(deg(56), "#203b22"); grad.addColorStop(deg(56.5), "rgba(0,0,0,0)");
      grad.addColorStop(deg(66.5), "rgba(0,0,0,0)"); grad.addColorStop(deg(67), "#729953"); grad.addColorStop(deg(135), "#1b421b");
      grad.addColorStop(deg(135.5), "rgba(0,0,0,0)"); grad.addColorStop(deg(175.5), "rgba(0,0,0,0)"); grad.addColorStop(deg(176), "#74964b");
      grad.addColorStop(deg(270), "#264522"); grad.addColorStop(1, "#9dc970");
      g.save();
      g.globalAlpha *= alpha;
      g.beginPath(); g.arc(cx, cy, r, 0, Math.PI * 2);
      g.strokeStyle = grad; g.lineWidth = Math.max(1.5, r * 0.018); g.stroke();
      g.restore();
    };
    seat(H.rings[0] * H.scale, 0, 1);
    seat(H.rings[1] * H.scale, 16, 0.45);
  }

  const STATUS: Record<Phase, [string, string]> = {
    title: ["no disc", "insert a game disc"], nodisc: ["no disc", "insert a game disc"], editor: ["editor", "editing maps"],
    reading: ["", ""], disc: ["", ""], boot: ["", ""],
  };

  /** Home: the orb (its shader) and its rings, the four items on the ring, a line under the orb. */
  function drawHome(s: RoomState) {
    const [ox, oy] = homeOrb();
    retainingRings(ox, oy);
    H.items.forEach((label, i) => {
      const it = homeItem(i);
      if (it.opacity < 0.05) return;
      const on = i === H.focus;
      g.save();
      g.globalAlpha = it.opacity;
      g.save();
      g.translate(it.x, it.y);
      vineAndBracket(it.s, it.drop, on);
      g.restore();
      pod(it.x, it.y, it.s, it.lit, i);
      const [bx, by, bw, bh] = homeBar(i);
      menuBar(bx, by, bw, bh, label, on, H.bar.text * it.s);
      g.restore();
    });
    // The line under the orb: what is in the tray, as the site's orb-count gives the server's.
    const [bold, rest] = STATUS[s.phase];
    type("tech", 700, H.status.size, 0.18);
    const a = g.measureText(bold.toUpperCase()).width;
    type("tech", 500, H.status.size, 0.18);
    const b = g.measureText(rest.toUpperCase()).width;
    const gap = 16, left = ox - (a + gap + b) / 2, y = H.status.y;
    g.save();
    g.shadowColor = "#000"; g.shadowOffsetY = 1; g.shadowBlur = 2;
    type("tech", 700, H.status.size, 0.18);
    text(bold.toUpperCase(), left, y, C.pale, "left", "middle");
    g.beginPath(); g.arc(left + a + gap / 2, y, 2, 0, Math.PI * 2); g.fillStyle = C.lime; g.fill();
    type("tech", 500, H.status.size, 0.18);
    text(rest.toUpperCase(), left + a + gap, y, C.inkSoft, "left", "middle");
    g.restore();
  }

  // ---- setup: the disc going in ----

  /** A step's tile (dash.css `.dx-sat`): a glossy round pod with the step's
   * glyph, its label in a cut-cornered plate under it. */
  function tile(i: number, n: number, glyph: Glyph, short: string, state: "done" | "on" | "later" | "next") {
    const [cx, cy, r0] = tileSpot(i, n);
    const on = state === "on", later = state === "later";
    const r = on ? r0 * 1.1 : r0;
    g.save();
    if (later) g.globalAlpha = 0.5;
    // The pod: glass, dark green or, lit, yellow-green, with a band of light round its middle.
    g.save();
    g.shadowColor = on ? "rgba(220,255,100,.95)" : "rgba(120,255,40,.4)";
    g.shadowBlur = on ? 16 : 8;
    const body = g.createRadialGradient(cx, cy + r * 0.35, r * 0.05, cx, cy, r);
    if (on) { body.addColorStop(0, "#e4f66a"); body.addColorStop(0.45, "#b8e030"); body.addColorStop(0.85, "#7fb01a"); body.addColorStop(1, "#4d7a0c"); }
    else { body.addColorStop(0, later ? "#3a7a18" : "#4c9c1e"); body.addColorStop(0.5, "#1f640e"); body.addColorStop(0.88, "#0d3a06"); body.addColorStop(1, "#2a6a12"); }
    g.beginPath(); g.arc(cx, cy, r, 0, Math.PI * 2); g.fillStyle = body; g.fill();
    g.restore();
    g.beginPath(); g.arc(cx, cy, r - 0.5, 0, Math.PI * 2);
    g.strokeStyle = on ? "rgba(250,255,200,.9)" : "rgba(160,240,100,.6)"; g.lineWidth = 1; g.stroke();
    g.beginPath(); g.ellipse(cx, cy + r * 0.12, r * 0.94, r * 0.2, 0, 0, Math.PI);
    g.strokeStyle = on ? "rgba(255,255,220,.55)" : "rgba(170,240,110,.3)"; g.lineWidth = 1; g.stroke();
    g.beginPath(); g.ellipse(cx - r * 0.18, cy - r * 0.55, r * 0.55, r * 0.26, -0.25, 0, Math.PI * 2);
    g.fillStyle = vertical(cy - r * 0.8, cy - r * 0.3, [[0, "rgba(255,255,255,.5)"], [1, "rgba(255,255,255,0)"]]); g.fill();
    // The glyph.
    const size = r * 0.95;
    g.save();
    g.translate(cx - size / 2, cy - size / 2);
    g.scale(size / 24, size / 24);
    g.lineWidth = on ? 2.3 : 1.8; g.lineCap = "round"; g.lineJoin = "round";
    g.strokeStyle = on ? "#1f4a04" : "#e9ffc4";
    if (!on) { g.shadowColor = "rgba(0,40,0,.9)"; g.shadowOffsetY = 1; g.shadowBlur = 1; }
    if (glyph === "play") { g.fillStyle = g.strokeStyle; g.fill(glyphPath(glyph)); }
    g.stroke(glyphPath(glyph));
    g.restore();
    // A finished step's tick, on a small badge at its upper right.
    if (state === "done") {
      const tx = cx + r * 0.72, ty = cy - r * 0.72, tr = r * 0.3;
      g.beginPath(); g.arc(tx, ty, tr, 0, Math.PI * 2);
      g.fillStyle = vertical(ty - tr, ty + tr, [[0, C.y1], [1, C.y3]]); g.fill();
      g.strokeStyle = "#fbffb8"; g.lineWidth = 1; g.stroke();
      g.beginPath(); g.moveTo(tx - tr * 0.5, ty); g.lineTo(tx - tr * 0.12, ty + tr * 0.4); g.lineTo(tx + tr * 0.52, ty - tr * 0.42);
      g.strokeStyle = C.yInk; g.lineWidth = 2; g.lineCap = "round"; g.stroke();
    }
    // Its label (dash.css `.dx-sat-label`): corners rounded 4 / 12 in turn.
    const [lx, ly, lw, lh] = tileLabel(i, n);
    g.beginPath();
    g.roundRect(lx, ly, lw, lh, [3, 9, 3, 9]);
    g.save();
    if (on) { g.shadowColor = "rgba(230,255,90,.7)"; g.shadowBlur = 10; }
    g.fillStyle = on ? vertical(ly, ly + lh, [[0, "#e4f66a"], [0.5, "#c2e02c"], [1, "#94bc14"]]) : vertical(ly, ly + lh, [[0, "rgba(50,130,18,.85)"], [1, "rgba(12,60,5,.9)"]]);
    g.fill();
    g.restore();
    g.strokeStyle = on ? "#fbffb8" : "rgba(150,240,80,.7)"; g.lineWidth = 1.2; g.stroke();
    fitted(short.toLowerCase(), "tech", on ? 800 : 600, 11, lw - 12, 0.12);
    text(short.toLowerCase(), lx + lw / 2, ly + lh / 2 + 1, on ? C.yInk : C.bright, "center", "middle");
    g.restore();
  }

  /** The setup: a header plate with the title, the pod with the cover, the
   * step under way with its progress, and a tile per step. */
  function drawSetup(s: RoomState) {
    const n = s.rows.length;
    const row = s.rows[s.sel];
    const stuck = s.phase === "disc" && !!row?.done;
    // The header.
    const [hx, hy, hw, hh] = plate(S.header, "game disc");
    const title = s.title || (s.phase === "reading" ? "reading disc" : "game disc");
    const state = s.phase === "reading" ? "reading" : s.phase === "disc" ? (stuck ? "stopped" : "ready") : "loading";
    const line = n > 0 ? `${state}  ·  step ${Math.min(s.sel + 1, n)} of ${n}` : state;
    type("cond", 600, 15, 0.12);
    const lineW = g.measureText(line.toUpperCase()).width;
    heading(title, hx + 18, hy + hh / 2 + 9, 24, hw - lineW - 60, !!s.title);
    type("cond", 600, 15, 0.12);
    text(line.toUpperCase(), hx + hw - 18, hy + hh / 2 + 1, C.term, "right", "middle");

    // The step under way.
    const [dx, dy, dw] = plate(S.details, "now");
    const doing = s.phase === "disc" ? (stuck ? "can't start yet" : "ready to start") : row ? stepWords(row.label, s.sel).doing : "";
    heading(doing, dx + 16, dy + 30, 17, dw - 32);
    // The note, in the plate's condensed capitals; two lines at most.
    const note = s.note.toUpperCase();
    type("cond", 500, 14, 0.07);
    const lines: string[] = [];
    let cur = "";
    for (const word of note.split(/\s+/).filter(Boolean)) {
      const next = cur ? `${cur} ${word}` : word;
      if (g.measureText(next).width > dw - 32 && cur) { lines.push(cur); cur = word; } else cur = next;
    }
    if (cur) lines.push(cur);
    lines.slice(0, 2).forEach((l, k) => text(l, dx + 16, dy + 58 + k * 18, C.value));
    // The progress bar's track (its fill is a mesh, moved each frame).
    const [bx, by, bw, bh] = progressBox();
    g.beginPath();
    g.roundRect(bx - 2, by - 2, bw + 4, bh + 4, [2, 6, 6, 2]);
    g.fillStyle = "rgba(0,20,0,.65)"; g.fill();
    g.strokeStyle = "rgba(140,232,70,.6)"; g.lineWidth = 1.2; g.stroke();
    if (s.progress !== null) {
      type("tech", 600, 11, 0.06);
      text(`${Math.round(Math.min(1, Math.max(0, s.progress)) * 100)}%`, bx + bw + 12, by + bh / 2 + 1, C.pale, "left", "middle");
    }

    // A tile per step.
    plate(S.steps, "steps");
    s.rows.forEach((r, i) => {
      const words = stepWords(r.label, i);
      const st = r.done ? "done" : i === s.sel && s.phase !== "disc" ? "on" : i === s.sel ? "next" : r.off ? "later" : "next";
      tile(i, n, words.glyph, words.short, st);
    });
  }

  /** The progress bar's box, inside the details plate. */
  function progressBox(): Box {
    const [x, y, w, h] = S.details, b = S.bar;
    return [x + b.left, y + h - b.bottom - b.height, w - b.left - b.right, b.height];
  }

  /** Put `shown` on the 2D layer and lay out the pieces that follow it. */
  function draw() {
    const s = shown, screen = showing();
    g.clearRect(0, 0, SCREEN_W, SCREEN_H);
    g.globalAlpha = 1;
    if (screen === "home") drawHome(s);
    else drawSetup(s);
    layer.needsUpdate = true;

    // Home is the replica (menuQuad); the setup is drawn here.
    menuQuad.visible = screen === "home";
    ground.visible = screen !== "home";
    orb.mesh.visible = false;
    words.visible = screen !== "home";
    holder.mesh.visible = screen === "setup";
    if (screen === "home") { const [x, y] = homeOrb(); groundAt.value.set(x, y); }
    else groundAt.value.set(S.pod.at[0], S.pod.at[1]);
    away.value = screen === "home" ? 1 : G.away;
    const current = screen === "setup" && s.phase !== "disc" && s.rows[s.sel] && !s.rows[s.sel]!.done ? tileSpot(s.sel, s.rows.length) : null;
    ring.visible = !!current;
    if (current) {
      ring.scale.setScalar(current[2] * 1.1 * 2 / 0.74 * 1.12);
      ring.position.set(current[0], SCREEN_H - current[1], 210);
    }
    fill.visible = screen === "setup";
  }

  const same = (a: RoomState, b: RoomState) =>
    a.phase === b.phase && a.sel === b.sel && a.title === b.title && a.note === b.note && a.rows.length === b.rows.length
    && a.rows.every((r, i) => r.label === b.rows[i]!.label && !!r.off === !!b.rows[i]!.off && !!r.done === !!b.rows[i]!.done);

  /** Show what is wanted: at once, or after a fade when the screen itself changes. */
  function change(screenChange: boolean) {
    if (screenChange && !still) { leaving = true; return; }
    if (!leaving) { shown = wanted; draw(); }
  }

  draw();
  void Promise.all([loadFonts(), document.fonts?.load(`16px ${STYLE.font.tech}`)]).then(() => { if (!gone) draw(); });

  return {
    texture: target.texture,
    glow,
    menuMove(by) {
      xdash.move(by);
      return xdash.selected;
    },
    menu(next, selected, site) {
      const others = site ?? [];
      if (next.join("\n") !== menuWords.join("\n") || others.join("\n") !== siteWords.join("\n")) {
        menuWords = [...next];
        siteWords = [...others];
        xdash.setItems(next, others);
      }
      xdash.select(selected);
    },
    set(state) {
      if (same(state, wanted) && state.progress === wanted.progress) return;
      const screenChange = screenOf(state.phase) !== screenOf(wanted.phase);
      const progressOnly = same(state, wanted);
      wanted = state;
      // The progress bar moves without a redraw; only its figure needs one.
      if (progressOnly && !leaving && !screenChange) {
        const was = shown.progress === null ? -1 : Math.round(shown.progress * 100);
        shown = state;
        if ((state.progress === null ? -1 : Math.round(state.progress * 100)) !== was) draw();
        return;
      }
      change(screenChange);
    },
    update(seconds, dt) {
      // A change of screen fades to black, swaps, and fades back.
      if (leaving) {
        veil = Math.min(1, veil + dt / STYLE.fade[0]);
        if (veil >= 1) { leaving = false; shown = wanted; draw(); }
      } else if (veil > 0) veil = Math.max(0, veil - dt / STYLE.fade[1]);
      (shade.material as THREE.MeshBasicMaterial).opacity = veil;

      const t = still ? 0 : seconds;
      const settle = still ? 0 : 0.12;
      const pulse = 1 + P.pulse * Math.sin((Math.PI * 2 * t) / P.pulseTime);
      shared.time.value = t;
      const bright = shown.phase === "title" ? 0.62 : 1;
      shared.bright.value = bright;
      wordsMaterial.color.setScalar(bright);
      (ground.material as THREE.ShaderMaterial).uniforms.away!.value = (showing() === "home" ? 1 : G.away) * (0.55 + 0.45 * bright);

      // The site's orb, in place, breathing (.dx-orb-halo's slow pulse).
      const [ox, oy, or] = homeOrb();
      orb.mesh.scale.setScalar(or * (1 + (still ? 0 : 0.008 * Math.sin(t * 0.9))));
      orb.mesh.position.set(ox, SCREEN_H - oy, 0);
      orb.uniforms.lit.value = approach(orb.uniforms.lit.value, 0.5 + (still ? 0 : 0.25 * Math.sin((t * Math.PI * 2) / 6)), dt, settle);

      // The pod with the cover; a wire sphere turns in it while the disc is read.
      holder.mesh.position.set(S.pod.at[0], SCREEN_H - S.pod.at[1], 0);
      holder.mesh.scale.setScalar(S.pod.radius * pulse);
      holder.uniforms.lit.value = 0.4;
      const reading = shown.phase === "reading";
      holder.uniforms.pictured.value = holder.uniforms.picture.value === blank || reading ? 0 : 1;
      holder.uniforms.wire.value = reading || holder.uniforms.picture.value === blank ? 1 : 0;

      // The bar: as far as the read has got, the steps done while it waits, or a sweep while it cannot say.
      if (fill.visible) {
        const [bx, by, bw, bh] = progressBox();
        const n = shown.rows.length;
        const p = shown.progress ?? (shown.phase === "disc" ? (n > 0 ? shown.rows.filter((r) => r.done).length / n : 0) : null);
        const sweep = 0.3, at = p === null ? ((t * 0.8) % 1) * (1 + sweep) - sweep : 0;
        const from = Math.max(0, at), to = p === null ? Math.min(1, at + sweep) : Math.min(1, Math.max(0, p));
        fill.position.set(bx + from * bw, SCREEN_H - by - bh / 2, 210);
        fill.scale.set(Math.max(0.001, (to - from) * bw), bh, 1);
      }

      const light = STYLE.light[shown.phase];
      const lit = (1 - veil) * pulse;
      glow.setRGB(light[0] * lit, light[1] * lit, light[2] * lit);

      const before = renderer.getRenderTarget();
      if (menuQuad.visible) {
        // The page's clock, as the site's menu keeps it (XdashMenu.tsx), so
        // the replica sways and drifts alike on both sides of the glass.
        xdash.update(still ? 0 : performance.now() / 1000);
        const lens = tvLens(lensAt.share, lensAt.window, lensAt.glass);
        if (xdash.camera.fov !== lens.fov || xdash.camera.aspect !== lens.aspect) {
          xdash.camera.fov = lens.fov;
          xdash.camera.aspect = lens.aspect;
          xdash.camera.updateProjectionMatrix();
        }
        renderer.setRenderTarget(menuTarget);
        renderer.render(xdash.scene, xdash.camera);
        if (sharpTarget && sharpDrawn) {
          renderer.setRenderTarget(sharpTarget);
          renderer.render(xdash.scene, xdash.camera);
        }
      }
      renderer.setRenderTarget(target);
      renderer.render(scene, camera);
      renderer.setRenderTarget(before);
    },
    press() { xdash.press(); },
    select(i) { xdash.select(i); },
    barAt(u, v) {
      if (!menuQuad.visible) return null;
      const i = xdash.bars().findIndex((b) => u >= b.x0 && u <= b.x1 && v >= b.y0 && v <= b.y1);
      return i < 0 ? null : i;
    },
    sharp(width, height, draw) {
      const w = Math.round(width), h = Math.round(height);
      if (w < 1 || h < 1) {
        sharpTarget?.dispose();
        sharpTarget = null;
        sharpDrawn = false;
        return null;
      }
      // As the site's canvas: antialiased, no depth (nothing writes it).
      if (!sharpTarget) sharpTarget = new THREE.WebGLRenderTarget(w, h, { samples: 4, depthBuffer: false });
      else if (sharpTarget.width !== w || sharpTarget.height !== h) sharpTarget.setSize(w, h);
      sharpDrawn = draw && menuQuad.visible && !leaving && veil === 0;
      return sharpDrawn ? { texture: sharpTarget.texture, bright: shared.bright.value } : null;
    },
    lens(share, window, glass) {
      lensAt = { share: Math.min(1, Math.max(0, share)), window, glass };
      xdash.blendWords(THREE.MathUtils.smoothstep(lensAt.share, WORDS_SWAP[0], WORDS_SWAP[1]));
    },
    picture() {
      const bytes = new Uint8Array(SCREEN_W * SCREEN_H * 4);
      renderer.readRenderTargetPixels(target, 0, 0, SCREEN_W, SCREEN_H, bytes);
      const out = document.createElement("canvas");
      out.width = SCREEN_W;
      out.height = SCREEN_H;
      const image = new ImageData(SCREEN_W, SCREEN_H);
      // The target's first row is the picture's bottom.
      for (let y = 0; y < SCREEN_H; y++) image.data.set(bytes.subarray((SCREEN_H - 1 - y) * SCREEN_W * 4, (SCREEN_H - y) * SCREEN_W * 4), y * SCREEN_W * 4);
      out.getContext("2d")!.putImageData(image, 0, 0);
      return out.toDataURL("image/png");
    },
    dispose() {
      gone = true;
      target.dispose();
      menuTarget.dispose();
      sharpTarget?.dispose();
      xdash.scene.traverse((o) => {
        const m = o as THREE.Mesh;
        if (!m.isMesh) return;
        const mat = m.material as THREE.ShaderMaterial;
        (mat.uniforms?.map?.value as THREE.Texture | undefined)?.dispose();
        mat.dispose();
        if (m.geometry instanceof THREE.PlaneGeometry) m.geometry.dispose();
      });
      layer.dispose();
      blank.dispose();
      cover?.dispose();
      scene.traverse((o) => {
        const m = o as THREE.Mesh;
        m.geometry?.dispose();
        const mat = m.material as THREE.Material | THREE.Material[] | undefined;
        for (const one of Array.isArray(mat) ? mat : mat ? [mat] : []) one.dispose();
      });
    },
  };
}
