// The picture on the room's TV: this project's own drawing of the retail
// dashboard's look (no file of Microsoft's, and no one else's art): the Xbox
// orb on the left with its emblem, the menu a column of chamfered bars on a
// wire on the right, over a dark green ground with a faint cracked web.
// Three screens: home (no disc in), the list (a disc in, or the TV asking
// for one), and the wait (a read or the boot load), the last with the orb
// that holds the game case's cover over a progress bar. It renders to a
// 640 x 480 target that ./crt.ts puts on the tube. Its look is all in STYLE;
// its structure is this file.
// See docs/runtime/web-room.md, "The picture".

import * as THREE from "three";
import { approach, type Phase, type RoomState } from "./roomState";
import { siteUrl } from "./siteBlobs";

export const SCREEN_W = 640, SCREEN_H = 480;

/** Everything about the picture's look, after the retail dashboard: the Xbox
 * orb on the left, the menu a column of chamfered bars on the right, each
 * with a node on a wire, over a dark green ground with a faint cracked web.
 * Lengths are pixels of the 640 x 480 picture. */
export const STYLE = {
  font: '"Michroma", "Eurostile", "Arial Black", sans-serif',
  /** The ground: near-black green with a faint cracked web and a slow swirl, brighter about the orb. */
  ground: { centre: "#04180a", mid: "#021005", edge: "#010702", tendrils: 0.008, web: 0.026, swirl: 0.02 },
  /** The phosphor's highlight, the bars' green, and the chosen bar's yellow-green. */
  lime: "#7cff3a",
  green: "#1e5c10",
  pale: "#e6ff84",
  ink: "#dcffb4",
  inkSoft: "rgba(178,246,128,.74)",
  chosenInk: "#0a2603",
  /** The orb: the Xbox sphere, left of the menu, its centre and radius. */
  logo: { at: [150, 236] as const, radius: 88 },
  /** The menu's column of bars: its left edge, width, and each bar's height, gap, node and chamfer. */
  menu: { x: 348, width: 252, height: 30, gap: 12, node: 6, notch: 9, text: 13 },
  /** The wire the bars' nodes hang from, left of the column. */
  wire: { x: 332, top: 96, sag: 22 },
  rows: { height: 30, gap: 12, text: 13 },
  /** The glass orb with the cover in it, on the wait screen: its place, the case's turn, and how far toward the rim its corners reach. */
  picture: { centred: [320, 186] as const, centredRadius: 92, tilt: -0.1, fill: 0.86, pulse: 0.03, pulseTime: 3.4 },
  /** The details plate, bottom left, clear of the badges and under the orb. */
  plate: { box: [100, 352, 284, 66] as const, cut: 10, label: 8, title: 15, note: 9 },
  badges: { y: 440, radius: 15, back: 62, select: 508, text: 9 },
  /** The status line between the badges. */
  status: { y: 434, size: 12, noteSize: 8 },
  /** The wait's plate, and the bar in it. */
  wait: { box: [150, 318, 340, 96] as const, title: 16 },
  bar: { at: [198, 372] as const, size: [244, 12] as const },
  /** Seconds to fade a screen out, then the next one in (the dashboard's 0.75 s ramp). */
  fade: [0.25, 0.5] as const,
  /** How bright each phase's picture is as a light on the room (linear RGB per unit of gain). */
  light: { title: [0.04, 0.1, 0.012], nodisc: [0.06, 0.15, 0.016], reading: [0.08, 0.2, 0.02], disc: [0.105, 0.27, 0.028], boot: [0.12, 0.3, 0.032] } as Record<Phase, readonly [number, number, number]>,
};

const HEADINGS: Record<Phase, string> = { title: "NO DISC", nodisc: "NO DISC", reading: "READING DISC", disc: "GAMES", boot: "LOADING" };
/** The list's tab, and its plate's label and title, with no disc in: the panel that asks for one. */
const CHOOSE = { tab: "CHOOSE YOUR DISC", label: "NO DISC", title: "YOUR OWN DISC" };

/** The picture's three screens. */
export type Screen = "home" | "list" | "wait";

/** The screen for a phase. With no disc in, `choosing` (the pointer on the TV,
 * or the keys moving the selection) swaps home for the list that asks for a disc. */
export function screenOf(phase: Phase, choosing = false): Screen {
  if (phase === "disc" || (choosing && phase === "nodisc")) return "list";
  return phase === "reading" || phase === "boot" ? "wait" : "home";
}

/** Something that paints the whole picture in place of this file's drawing. */
export interface Skin {
  /** Paint the 640 x 480 picture for a state. */
  draw(g: CanvasRenderingContext2D, state: RoomState, screen: Screen, seconds: number): void;
  /** The row under a point of the picture, in its pixels, or -1. */
  rowAt(x: number, y: number, state: RoomState, screen: Screen): number;
  /** The screen moves by itself, so it is painted every frame. */
  moves(state: RoomState, screen: Screen): boolean;
}

/** The most rows home hangs: the page's longest menu. */
export const HOME_ORBS = 5;

export interface Dashboard {
  /** The picture, 640 x 480. */
  readonly texture: THREE.Texture;
  /** The picture's light on the room, linear RGB per unit of the tube's gain. */
  readonly glow: THREE.Color;
  set(state: RoomState): void;
  /** With no disc in, show the list that asks for one in place of home. */
  choose(on: boolean): void;
  /** Draw a frame. `seconds` is the room's clock. */
  update(seconds: number, dt: number): void;
  /** The row under a point of the picture (u right, v up, 0 to 1), or -1. */
  rowAt(u: number, v: number): number;
  /** The picture as a PNG data URL. */
  picture(): string;
  dispose(): void;
}

/** The menu: where bar `i` of `n` sits: left, top, width, height. The column
 * sits right of the orb, centred on the picture's middle. */
export function rowBox(i: number, n: number): readonly [number, number, number, number] {
  const m = STYLE.menu;
  const top = SCREEN_H / 2 - (n * m.height + (n - 1) * m.gap) / 2 + i * (m.height + m.gap);
  return [m.x, top, m.width, m.height];
}

/** The bar's node, on the wire left of the column: its centre and radius. */
export function nodeSpot(i: number, n: number): readonly [number, number, number] {
  const [, top, , height] = rowBox(i, n);
  return [STYLE.wire.x, top + height / 2, STYLE.menu.node];
}

/** The row that holds a point of the picture on a screen, or -1. */
export function rowAtPoint(x: number, y: number, n: number, screen: Screen = "list"): number {
  if (screen === "wait") return -1;
  for (let i = 0; i < n; i++) {
    const [left, top, width, height] = rowBox(i, n);
    if (x >= left - 3 && x <= left + width + 3 && y >= top - 3 && y <= top + height + 3) return i;
  }
  return -1;
}

const PLAIN_VERT = /* glsl */ `
  varying vec2 vUv;
  void main() { vUv = uv; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`;

const GROUND_FRAG = /* glsl */ `
  uniform float time; uniform vec3 centre; uniform vec3 mid; uniform vec3 edge; uniform vec3 lime;
  uniform float tendrils; uniform float web; uniform float swirl;
  varying vec2 vUv;
  void main() {
    vec2 p = vUv * vec2(640.0, 480.0);
    vec2 o = p - vec2(320.0, 250.0);
    float d = length(o) / 460.0;
    vec3 c = mix(centre, mid, smoothstep(0.0, 0.5, d));
    c = mix(c, edge, smoothstep(0.4, 1.0, d));
    // Tendrils: soft upright bands that waver, each with a thin bright edge.
    float t = 0.0;
    for (int i = 0; i < 6; i++) {
      float fi = float(i);
      float x = 640.0 * (0.07 + fi * 0.17) + sin(p.y * 0.011 + fi * 1.7 + time * 0.17) * 26.0 + sin(p.y * 0.031 + fi * 0.6 - time * 0.11) * 7.0;
      float w = 11.0 + 6.0 * sin(fi * 2.3);
      t += smoothstep(w, 0.0, abs(p.x - x)) * (0.55 + 0.45 * sin(fi * 1.3 + 1.0));
      t += smoothstep(1.3, 0.0, abs(p.x - x - w * 0.85)) * 0.9;
    }
    // A web of thin lines, pulled a little out of square.
    vec2 g = p + vec2(sin(p.y * 0.021 + time * 0.1), cos(p.x * 0.019 - time * 0.08)) * 7.0;
    float lines = smoothstep(0.985, 1.0, max(cos(g.x * 0.1047), cos(g.y * 0.1047)));
    float turn = 0.5 + 0.5 * sin(atan(o.y, o.x) * 3.0 + d * 9.0 - time * 0.12);
    gl_FragColor = vec4(c + lime * (t * tendrils + lines * web + turn * swirl * (1.0 - d)), 1.0);
  }`;

// One glass orb on a square: the orb fills ORB_FILL of it, the rest is its halo.
const ORB_FILL = 0.62;
const ORB_FRAG = /* glsl */ `
  uniform float time; uniform float bright; uniform float lit; uniform float seed; uniform float iris; uniform float cross;
  uniform vec3 lime; uniform vec3 green; uniform vec3 pale;
  uniform sampler2D picture; uniform float pictured; uniform vec3 fit;
  varying vec2 vUv;
  mat2 rot(float t) { float s = sin(t), c = cos(t); return mat2(c, -s, s, c); }
  void main() {
    vec2 p = (vUv - 0.5) * 2.0 / ${ORB_FILL.toFixed(2)};
    float d = length(p);
    float inside = smoothstep(1.0, 0.975, d);
    float rim = pow(min(d, 1.0), 3.0);
    // Glass: dark through the middle, bright toward the edge.
    vec3 c = mix(green * 0.3, lime * 0.8, rim);
    float streak = 0.5 + 0.5 * sin(atan(p.y, p.x) * 9.0 + sin(d * 6.0 - time * 0.6 + seed) * 1.6 + seed * 3.0);
    float core = smoothstep(0.66, 0.2, d) * iris;
    c = mix(c, green * 0.1, core * 0.9);
    c += lime * streak * 0.16 * smoothstep(0.1, 0.7, d) * (1.0 - rim) * iris;
    c += lime * 0.3 * smoothstep(0.035, 0.0, abs(d - 0.68)) * iris;
    c = mix(c, mix(c, pale, 0.25 + 0.75 * rim), lit * 0.8) * (0.72 + 0.5 * lit);
    // What the orb holds: a game case, a little turned.
    float cs = cos(fit.z), sn = sin(fit.z);
    vec2 r = vec2(p.x * cs - p.y * sn, p.x * sn + p.y * cs);
    vec2 q = abs(r) / fit.xy;
    float sheet = smoothstep(1.0, 0.985, max(q.x, q.y)) * pictured;
    float shadow = smoothstep(1.22, 0.9, max(q.x, q.y)) * pictured;
    c *= 1.0 - 0.6 * shadow * (1.0 - sheet);
    vec3 art = texture2D(picture, r / fit.xy * 0.5 + 0.5).rgb;
    c = mix(c, art * (0.92 - 0.25 * smoothstep(0.4, 1.0, d)) + lime * 0.03, sheet);
    // The orb's own emblem, the Xbox X, its arms fading toward the rim.
    vec2 xa = rot(0.8) * p, xb = rot(-0.8) * p;
    float arm = max(smoothstep(0.17, 0.10, abs(xa.x)) * smoothstep(1.05, 0.55, length(xa)),
                    smoothstep(0.17, 0.10, abs(xb.x)) * smoothstep(1.05, 0.55, length(xb)));
    c = mix(c, pale * (1.05 - 0.35 * d) + lime * 0.12, arm * cross * inside);
    // The glass over it: a soft light high on one side, a thin bright edge.
    vec2 k = p - vec2(-0.4, 0.46);
    c += vec3(0.8, 1.0, 0.66) * exp(-dot(k, k) / 0.07) * (0.42 - 0.22 * cross);
    c += lime * smoothstep(0.07, 0.0, abs(d - 0.955)) * 0.55;
    // Outside: the glow, and a faint oval about the orb.
    float halo = exp(-max(d - 1.0, 0.0) * 5.5) * (0.3 + 0.5 * lit) * smoothstep(1.6, 1.2, d);
    float oval = smoothstep(0.014, 0.0, abs(length(p / vec2(1.28, 1.52)) - 1.0)) * 0.22;
    vec3 outside = mix(lime, pale, lit * 0.5) * (halo + oval) * (1.0 - inside);
    gl_FragColor = vec4((c * inside + outside) * bright, inside);
  }`;

const GLOW_FRAG = /* glsl */ `
  uniform float time; uniform vec3 pale; varying vec2 vUv;
  void main() {
    vec2 q = abs(vUv - 0.5) * 2.0;
    float a = smoothstep(1.0, 0.35, q.x) * smoothstep(1.0, 0.1, q.y);
    gl_FragColor = vec4(pale * a * (0.16 + 0.07 * sin(time * 3.1)), 1.0);
  }`;

const linear = (hex: string) => new THREE.Color(hex);

/** `skin`, once it arrives, paints the picture; until then the screen stays dark. If it fails, the drawing here shows. */
export function createDashboard(renderer: THREE.WebGLRenderer, still: boolean, skin?: Promise<Skin>): Dashboard {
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
  const shared = { time: { value: 0 }, bright: { value: 1 }, lime: { value: linear(STYLE.lime) }, green: { value: linear(STYLE.green) }, pale: { value: linear(STYLE.pale) } };
  const G = STYLE.ground;

  const ground = add(new THREE.Mesh(new THREE.PlaneGeometry(SCREEN_W, SCREEN_H), new THREE.ShaderMaterial({
    uniforms: { time: shared.time, lime: shared.lime, centre: { value: linear(G.centre) }, mid: { value: linear(G.mid) }, edge: { value: linear(G.edge) }, tendrils: { value: G.tendrils }, web: { value: G.web }, swirl: { value: G.swirl } },
    vertexShader: PLAIN_VERT, fragmentShader: GROUND_FRAG, ...flat,
  })), 0);
  ground.position.set(SCREEN_W / 2, SCREEN_H / 2, -300);

  const blank = new THREE.DataTexture(new Uint8Array([0, 0, 0, 255]), 1, 1);
  blank.needsUpdate = true;
  const orbGeometry = new THREE.PlaneGeometry(2 / ORB_FILL, 2 / ORB_FILL);
  /** A glass orb of radius 1 at the origin; scale it to its size. */
  function makeOrb(seed: number, iris: number) {
    const uniforms = { ...shared, lit: { value: 0 }, seed: { value: seed }, iris: { value: iris }, cross: { value: 0 }, picture: { value: blank as THREE.Texture }, pictured: { value: 0 }, fit: { value: new THREE.Vector3(1, 1, 0) } };
    const mesh = add(new THREE.Mesh(orbGeometry, new THREE.ShaderMaterial({ uniforms, vertexShader: PLAIN_VERT, fragmentShader: ORB_FRAG, ...glass })), 2);
    mesh.visible = false;
    return { mesh, uniforms };
  }
  // One orb is the Xbox sphere the menu sits beside; the rest are spare.
  const homeOrbs = Array.from({ length: HOME_ORBS }, (_, i) => makeOrb(i * 1.9 + 0.4, 1));
  homeOrbs[0]!.uniforms.cross.value = 1;
  const holder = makeOrb(7.3, 0.35);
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

  // Words, the menu's bars and wire, the plates and the badges: one 2D layer, redrawn when the state changes.
  const canvas = document.createElement("canvas");
  canvas.width = SCREEN_W;
  canvas.height = SCREEN_H;
  const g = canvas.getContext("2d")!;
  const layer = new THREE.CanvasTexture(canvas);
  layer.colorSpace = THREE.SRGBColorSpace;
  const words = add(new THREE.Mesh(new THREE.PlaneGeometry(SCREEN_W, SCREEN_H), new THREE.MeshBasicMaterial({ map: layer, transparent: true, ...flat })), 5);
  words.position.set(SCREEN_W / 2, SCREEN_H / 2, 200);

  const chosen = add(new THREE.Mesh(new THREE.PlaneGeometry(1, 1), new THREE.ShaderMaterial({ uniforms: shared, vertexShader: PLAIN_VERT, fragmentShader: GLOW_FRAG, ...additive })), 6);
  chosen.position.z = 210;
  const fill = add(new THREE.Mesh(new THREE.PlaneGeometry(1, 1).translate(0.5, 0, 0), new THREE.MeshBasicMaterial({ color: linear(STYLE.pale), transparent: true, ...flat })), 6);
  fill.position.set(STYLE.bar.at[0] + 3, SCREEN_H - STYLE.bar.at[1] - STYLE.bar.size[1] / 2, 210);
  const shade = add(new THREE.Mesh(new THREE.PlaneGeometry(SCREEN_W, SCREEN_H), new THREE.MeshBasicMaterial({ color: 0x000000, transparent: true, opacity: 0, ...flat })), 9);
  shade.position.set(SCREEN_W / 2, SCREEN_H / 2, 300);

  let shown: RoomState = { phase: "title", rows: [], sel: 0, title: "", note: "", progress: null };
  let wanted = shown;
  let choosing = false, wantChoosing = false;
  const showing = () => screenOf(shown.phase, choosing);
  let veil = 0; // 0 clear, 1 black
  let leaving = false;
  let skinned: Skin | undefined;
  let pending = !!skin;
  const glow = new THREE.Color();

  const type = (size: number) => { g.font = `${size}px ${STYLE.font}`; };
  /** Words that fit `room`, shrunk if they must be. */
  function fitted(text: string, size: number, room: number) {
    type(size);
    const wide = g.measureText(text).width;
    if (wide > room) type(Math.max(7, (size * room) / wide));
  }

  /** A box with its corners cut: `cuts` is top-left, top-right, bottom-right, bottom-left. */
  function chamfer(x: number, y: number, w: number, h: number, cuts: readonly [number, number, number, number]) {
    const [a, b, c, d] = cuts;
    g.beginPath();
    g.moveTo(x + a, y);
    g.lineTo(x + w - b, y);
    g.lineTo(x + w, y + b);
    g.lineTo(x + w, y + h - c);
    g.lineTo(x + w - c, y + h);
    g.lineTo(x + d, y + h);
    g.lineTo(x, y + h - d);
    g.lineTo(x, y + a);
    g.closePath();
  }

  /** A bevelled plate of dark green metal: a lit edge, a face, and a darker line set in from the edge. */
  function plate(x: number, y: number, w: number, h: number, cuts: readonly [number, number, number, number], inset = 5) {
    chamfer(x, y, w, h, cuts);
    const face = g.createLinearGradient(0, y, 0, y + h);
    face.addColorStop(0, "#3a8a1c");
    face.addColorStop(0.12, STYLE.green);
    face.addColorStop(1, "#0e3206");
    g.shadowColor = STYLE.lime;
    g.shadowBlur = 12;
    g.fillStyle = face;
    g.fill();
    g.shadowBlur = 0;
    g.lineWidth = 1.6;
    g.strokeStyle = "rgba(150,255,90,.9)";
    g.stroke();
    const shrink = (v: number) => Math.max(0, v - inset * 0.4);
    chamfer(x + inset, y + inset, w - inset * 2, h - inset * 2, [shrink(cuts[0]), shrink(cuts[1]), shrink(cuts[2]), shrink(cuts[3])]);
    g.lineWidth = 1;
    g.strokeStyle = "rgba(4,26,0,.75)";
    g.stroke();
    g.fillStyle = "rgba(2,16,0,.34)";
    g.fill();
  }

  /** One of the menu's bars, after the retail dashboard: a chamfered bar with
   * its node on the wire, translucent green until it is chosen, then filled
   * bright and carrying the words in the dark green of the fill. */
  function bar(x: number, y: number, w: number, h: number, label: string, on: boolean, off: boolean) {
    const m = STYLE.menu;
    g.globalAlpha = off ? 0.4 : 1;
    g.beginPath();
    g.moveTo(x + m.notch, y);
    g.lineTo(x + w, y);
    g.lineTo(x + w, y + h);
    g.lineTo(x, y + h);
    g.lineTo(x, y + m.notch);
    g.closePath();
    const body = g.createLinearGradient(0, y, 0, y + h);
    if (on) {
      body.addColorStop(0, "#fbffc8"); body.addColorStop(0.45, STYLE.pale); body.addColorStop(1, "#b4e23a");
      g.shadowColor = STYLE.pale; g.shadowBlur = h * 0.5;
    } else {
      body.addColorStop(0, "rgba(46,128,22,.5)"); body.addColorStop(1, "rgba(18,64,8,.55)");
    }
    g.fillStyle = body;
    g.fill();
    g.shadowBlur = 0;
    g.lineWidth = 1;
    g.strokeStyle = on ? "rgba(255,255,220,.9)" : "rgba(160,255,96,.55)";
    g.stroke();
    g.fillStyle = on ? STYLE.chosenInk : STYLE.ink;
    g.textAlign = "left";
    g.textBaseline = "middle";
    fitted(label, m.text, w - m.notch - 14);
    g.fillText(label, x + m.notch + 6, y + h / 2 + 1);
    g.globalAlpha = 1;
  }

  /** The wire the menu's nodes hang from, from above the first bar to below
   * the last, bowing a little to the side. */
  function wire(n: number) {
    const w = STYLE.wire;
    const first = nodeSpot(0, n), last = nodeSpot(n - 1, n);
    g.strokeStyle = "rgba(124,255,58,.55)";
    g.lineWidth = 1.4;
    g.beginPath();
    g.moveTo(w.x, first[1]! - 46);
    g.bezierCurveTo(w.x - w.sag, first[1]! - 12, w.x - w.sag, last[1]! + 12, w.x, last[1]! + 46);
    g.stroke();
    g.fillStyle = "#0a2a04";
    g.strokeStyle = "rgba(124,255,58,.8)";
    g.lineWidth = 1.2;
    for (let i = 0; i < n; i++) {
      const [cx, cy, r] = nodeSpot(i, n);
      g.beginPath(); g.arc(cx, cy, r, 0, Math.PI * 2); g.fill(); g.stroke();
    }
  }

  /** A round badge with its button's letter, its name beside it, and the thread it hangs on. */
  function badge(x: number, letter: string, label: string, side: "left" | "right") {
    const { y, radius, text } = STYLE.badges;
    const out = side === "left" ? -1 : 1;
    g.strokeStyle = "rgba(124,255,58,.55)";
    g.lineWidth = 1;
    g.beginPath();
    // The thread leaves to the picture's nearer edge, under the badge's name.
    g.moveTo(x + out * radius * 0.7, y + radius * 0.7);
    g.bezierCurveTo(x + out * 30, y + 36, x + out * 70, y + 12, side === "left" ? 0 : SCREEN_W, y + 24);
    g.stroke();
    g.beginPath();
    g.ellipse(x, y, radius * 1.5, radius * 1.18, -0.2, 0, Math.PI * 2);
    g.strokeStyle = "rgba(124,255,58,.3)";
    g.stroke();
    const face = g.createRadialGradient(x - radius * 0.3, y - radius * 0.3, 1, x, y, radius);
    face.addColorStop(0, "#2f7a16");
    face.addColorStop(1, "#082a03");
    g.beginPath();
    g.arc(x, y, radius, 0, Math.PI * 2);
    g.fillStyle = face;
    g.shadowColor = STYLE.lime;
    g.shadowBlur = radius * 0.8;
    g.fill();
    g.shadowBlur = 0;
    g.lineWidth = 2.2;
    g.strokeStyle = STYLE.lime;
    g.stroke();
    g.fillStyle = STYLE.pale;
    g.textAlign = "center";
    g.textBaseline = "middle";
    type(radius * 1.05);
    g.fillText(letter, x, y);
    g.fillStyle = STYLE.inkSoft;
    type(text);
    g.textAlign = "left";
    g.fillText(label, x + radius * 1.75, y + 1);
  }


  function drawHome(s: RoomState) {
    const n = Math.min(s.rows.length, HOME_ORBS);
    if (n > 0) wire(n);
    for (let i = 0; i < n; i++) {
      const [x, y, w, h] = rowBox(i, n);
      const row = s.rows[i]!;
      bar(x, y, w, h, row.label, i === s.sel && !row.off, !!row.off);
    }
    // The heading and the note, small in the top corner the menu leaves free.
    g.textAlign = "left";
    g.textBaseline = "alphabetic";
    g.fillStyle = STYLE.inkSoft;
    g.shadowColor = STYLE.green;
    g.shadowBlur = 6;
    type(STYLE.status.size);
    g.fillText(HEADINGS[s.phase], 36, 44);
    g.shadowBlur = 0;
    fitted(s.note.toUpperCase(), STYLE.status.noteSize, 260);
    g.fillStyle = STYLE.inkSoft;
    g.fillText(s.note.toUpperCase(), 36, 62);
    if (n > 0) badge(STYLE.badges.select, "a", "SELECT", "right");
    if (s.phase !== "title") badge(STYLE.badges.back, "b", "BACK", "left");
  }

  function drawList(s: RoomState) {
    const n = s.rows.length;
    if (n > 0) wire(n);
    for (let i = 0; i < n; i++) {
      const [x, y, w, h] = rowBox(i, n);
      const row = s.rows[i]!;
      bar(x, y, w, h, row.label, i === s.sel && !row.off, !!row.off);
    }
    // The details plate, bottom left where the orb leaves room.
    const asking = s.phase !== "disc";
    const d = STYLE.plate, [dx, dy, dw, dh] = d.box;
    plate(dx, dy, dw, dh, [d.cut, d.cut, d.cut * 1.6, d.cut], 4);
    g.textAlign = "left";
    g.textBaseline = "alphabetic";
    g.fillStyle = STYLE.inkSoft;
    type(d.label);
    g.fillText(asking ? CHOOSE.label : "GAME DISC", dx + 16, dy + 18);
    g.fillStyle = STYLE.ink;
    const title = asking ? CHOOSE.title : s.title.toUpperCase();
    fitted(title, d.title, dw - 32);
    g.fillText(title, dx + 16, dy + 38);
    g.fillStyle = STYLE.inkSoft;
    const note = ((asking && s.rows[s.sel]?.hint) || s.note).toUpperCase();
    fitted(note, d.note, dw - 32);
    g.fillText(note, dx + 16, dy + 54);
    badge(STYLE.badges.back, "b", "BACK", "left");
    badge(STYLE.badges.select, "a", "SELECT", "right");
  }

  function drawWait(s: RoomState) {
    const [wx, wy, ww, wh] = STYLE.wait.box;
    plate(wx, wy, ww, wh, [14, 14, 14, 14], 5);
    g.textAlign = "center";
    g.textBaseline = "alphabetic";
    g.fillStyle = STYLE.pale;
    g.shadowColor = STYLE.lime;
    g.shadowBlur = 8;
    const title = (s.title || HEADINGS[s.phase]).toUpperCase();
    fitted(title, STYLE.wait.title, ww - 40);
    g.fillText(title, SCREEN_W / 2, wy + 34);
    g.shadowBlur = 0;
    const [bx, by] = STYLE.bar.at, [bw, bh] = STYLE.bar.size;
    g.beginPath();
    g.roundRect(bx, by, bw, bh, bh / 2);
    g.fillStyle = "rgba(2,18,0,.8)";
    g.fill();
    g.lineWidth = 1;
    g.strokeStyle = "rgba(150,255,90,.75)";
    g.stroke();
    g.fillStyle = STYLE.inkSoft;
    const note = (s.title ? HEADINGS[s.phase] : s.note).toUpperCase();
    fitted(note, STYLE.plate.note, ww - 40);
    g.fillText(note, SCREEN_W / 2, by + bh + 20);
  }

  /** Put `shown` on the 2D layer and lay out the pieces that follow it. */
  function draw() {
    const s = shown, screen = showing();
    if (skinned) {
      skinned.draw(g, s, screen, shared.time.value);
      layer.needsUpdate = true;
      for (const mesh of [ground, holder.mesh, chosen, fill, ...homeOrbs.map((orb) => orb.mesh)]) mesh.visible = false;
      return;
    }
    g.clearRect(0, 0, SCREEN_W, SCREEN_H);
    if (screen === "home") drawHome(s);
    else if (screen === "list") drawList(s);
    else drawWait(s);
    layer.needsUpdate = true;

    // The Xbox orb beside the menu on every screen but the wait, which has
    // the orb that holds the cover in its place instead.
    homeOrbs.forEach((orb, i) => { orb.mesh.visible = i === 0 && screen !== "wait"; });
    holder.mesh.visible = screen === "wait";
    const bars = screen === "wait" ? 0 : screen === "home" ? Math.min(s.rows.length, HOME_ORBS) : s.rows.length;
    const pick = bars > 0 && !s.rows[s.sel]?.off ? rowBox(Math.min(s.sel, bars - 1), bars) : null;
    chosen.visible = !!pick;
    if (pick) {
      chosen.scale.set(pick[2] * 1.25, pick[3] * 3.0, 1);
      chosen.position.set(pick[0] + pick[2] / 2, SCREEN_H - (pick[1] + pick[3] / 2), 210);
    }
    fill.visible = screen === "wait";
  }

  const same = (a: RoomState, b: RoomState) =>
    a.phase === b.phase && a.sel === b.sel && a.title === b.title && a.note === b.note && a.rows.length === b.rows.length
    && a.rows.every((r, i) => r.label === b.rows[i]!.label && !!r.off === !!b.rows[i]!.off && r.plain === b.rows[i]!.plain && r.hint === b.rows[i]!.hint);

  /** Show what is wanted: at once, or after a fade when the screen itself changes. */
  function change(screenChange: boolean) {
    if (screenChange && !still) { leaving = true; return; }
    if (!leaving) { shown = wanted; choosing = wantChoosing; draw(); }
  }

  draw();
  void document.fonts?.load(`16px ${STYLE.font}`).then(() => { if (!gone) draw(); });
  void skin?.then(
    (loaded) => { if (gone) return; skinned = loaded; pending = false; draw(); },
    (error) => { console.warn("Could not load the dashboard's skin", error); pending = false; },
  );

  return {
    texture: target.texture,
    glow,
    set(state) {
      if (same(state, wanted) && state.progress === wanted.progress) return;
      const screenChange = state.phase !== wanted.phase && (screenOf(state.phase, wantChoosing) !== screenOf(wanted.phase, wantChoosing) || state.rows.length !== wanted.rows.length);
      wanted = state;
      change(screenChange);
    },
    choose(on) {
      if (on === wantChoosing) return;
      const screenChange = screenOf(wanted.phase, on) !== screenOf(wanted.phase, wantChoosing);
      wantChoosing = on;
      change(screenChange);
    },
    update(seconds, dt) {
      // A change of screen fades to black, swaps, and fades back.
      if (leaving) {
        veil = Math.min(1, veil + dt / STYLE.fade[0]);
        if (veil >= 1) { leaving = false; shown = wanted; choosing = wantChoosing; draw(); }
      } else if (veil > 0) veil = Math.max(0, veil - dt / STYLE.fade[1]);
      (shade.material as THREE.MeshBasicMaterial).opacity = pending ? 1 : veil;

      const screen = showing();
      const t = still ? 0 : seconds;
      const settle = still ? 0 : 0.12;
      const pulse = 1 + P.pulse * Math.sin((Math.PI * 2 * t) / P.pulseTime);
      shared.time.value = t;
      shared.bright.value = shown.phase === "title" ? 0.62 : 1;
      if (skinned && !still && skinned.moves(shown, screen)) draw();

      // The Xbox orb beside the menu: in place, breathing, a little brighter
      // while a row that can be chosen is.
      const logo = homeOrbs[0]!;
      logo.mesh.scale.setScalar(STYLE.logo.radius * (1 + (still ? 0 : 0.01 * Math.sin(t * 0.9))));
      logo.mesh.position.set(STYLE.logo.at[0], SCREEN_H - STYLE.logo.at[1], 0);
      const anyLit = screen !== "wait" && shown.rows.length > 0 && !shown.rows[shown.sel]?.off;
      logo.uniforms.lit.value = approach(logo.uniforms.lit.value, anyLit ? 0.55 : 0.3, dt, settle);

      // The picture orb, in the middle of the wait.
      holder.mesh.position.set(P.centred[0], SCREEN_H - P.centred[1], 0);
      holder.mesh.scale.setScalar(P.centredRadius * pulse);
      holder.uniforms.lit.value = 0.25;
      // No case to show while the disc is still being read.
      holder.uniforms.pictured.value = holder.uniforms.picture.value === blank || shown.phase === "reading" ? 0 : 1;
      holder.uniforms.iris.value = shown.phase === "reading" ? 1 : 0.35;

      // The bar: as far as the read has got, or a sweep while it cannot say.
      if (fill.visible) {
        const [bw, bh] = STYLE.bar.size, p = shown.progress;
        const sweep = 0.3, at = p === null ? ((t * 0.8) % 1) * (1 + sweep) - sweep : 0;
        const from = Math.max(0, at), to = p === null ? Math.min(1, at + sweep) : Math.min(1, Math.max(0, p));
        fill.position.x = STYLE.bar.at[0] + 3 + from * (bw - 6);
        fill.scale.set(Math.max(0.001, (to - from) * (bw - 6)), bh - 6, 1);
      }

      const light = STYLE.light[shown.phase];
      const lit = (1 - veil) * pulse;
      glow.setRGB(light[0] * lit, light[1] * lit, light[2] * lit);

      const before = renderer.getRenderTarget();
      renderer.setRenderTarget(target);
      renderer.render(scene, camera);
      renderer.setRenderTarget(before);
    },
    rowAt(u, v) {
      if (leaving || pending) return -1;
      const x = u * SCREEN_W, y = (1 - v) * SCREEN_H;
      return skinned ? skinned.rowAt(x, y, shown, showing()) : rowAtPoint(x, y, shown.rows.length, showing());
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
