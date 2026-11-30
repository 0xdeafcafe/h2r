// The menu's words (docs/live/web/xdash.md, "The type"): two faces drawn
// from this project's own glyph shapes, after the look of the retail ones.
// "heading" is blocky, built on a grid of square strokes; "body" is a thin
// condensed sans with cut corners. A word is painted into a canvas once and
// shown on a quad in the Text node's plane (x right, y up, from the
// baseline), coloured by its material.

import * as THREE from "three";

type Rect = readonly [x: number, y: number, w: number, h: number];
type Line = readonly [x0: number, y0: number, x1: number, y1: number];
/** A heading glyph on its grid: the stroke is 1, the cap height 6, y down. */
interface Block { w: number; rects?: Rect[]; lines?: Line[] }

const HEADING: Record<string, Block> = {
  A: { w: 4.5, rects: [[0, 0, 4.5, 1], [0, 0, 1, 6], [3.5, 0, 1, 6], [0, 2.8, 4.5, 1]] },
  B: { w: 4.5, rects: [[0, 0, 4.3, 1], [0, 0, 1, 6], [3.5, 0.3, 1, 5.4], [0, 2.5, 4.2, 1], [0, 5, 4.3, 1]] },
  C: { w: 4.2, rects: [[0, 0, 4.2, 1], [0, 0, 1, 6], [0, 5, 4.2, 1]] },
  D: { w: 4.5, rects: [[0, 0, 3.8, 1], [0, 0, 1, 6], [3.5, 0.6, 1, 4.8], [0, 5, 3.8, 1]] },
  E: { w: 4, rects: [[0, 0, 4, 1], [0, 0, 1, 6], [0, 2.5, 3.5, 1], [0, 5, 4, 1]] },
  F: { w: 4, rects: [[0, 0, 4, 1], [0, 0, 1, 6], [0, 2.5, 3.5, 1]] },
  H: { w: 4.5, rects: [[0, 0, 1, 6], [3.5, 0, 1, 6], [0, 2.5, 4.5, 1]] },
  K: { w: 4.6, rects: [[0, 0, 1, 6], [0, 2.5, 2.4, 1]], lines: [[1.8, 3, 4.2, -0.3], [1.8, 3, 4.2, 6.3]] },
  P: { w: 4.5, rects: [[0, 0, 4.5, 1], [0, 0, 1, 6], [3.5, 0, 1, 3.5], [0, 2.6, 4.5, 1]] },
  W: { w: 7, rects: [[0, 5, 7, 1], [0, 0, 1, 6], [3, 0, 1, 6], [6, 0, 1, 6]] },
  G: { w: 4.5, rects: [[0, 0, 4.5, 1], [0, 0, 1, 6], [0, 5, 4.5, 1], [3.5, 2.6, 1, 3.4], [2.2, 2.6, 2.3, 1]] },
  I: { w: 4, rects: [[0, 0, 4, 1], [1.5, 0, 1, 6], [0, 5, 4, 1]] },
  L: { w: 4, rects: [[0, 0, 1, 6], [0, 5, 4, 1]] },
  M: { w: 7, rects: [[0, 0, 7, 1], [0, 0, 1, 6], [3, 0, 1, 6], [6, 0, 1, 6]] },
  N: { w: 4.8, rects: [[0, 0, 1, 6], [3.8, 0, 1, 6]], lines: [[0.5, 0, 4.3, 6]] },
  O: { w: 4.5, rects: [[0, 0, 4.5, 1], [0, 5, 4.5, 1], [0, 0, 1, 6], [3.5, 0, 1, 6]] },
  R: { w: 4.7, rects: [[0, 0, 4.7, 1], [0, 0, 1, 6], [3.7, 0, 1, 3.5], [0, 2.6, 4.7, 1]], lines: [[2.4, 3.2, 4.4, 6.2]] },
  S: { w: 4.5, rects: [[0, 0, 4.5, 1], [0, 0, 1, 3.2], [0, 2.5, 4.5, 1], [3.5, 2.5, 1, 3.5], [0, 5, 4.5, 1]] },
  T: { w: 4.5, rects: [[0, 0, 4.5, 1], [1.75, 0, 1, 6]] },
  U: { w: 4.5, rects: [[0, 0, 1, 6], [3.5, 0, 1, 6], [0, 5, 4.5, 1]] },
  V: { w: 5, lines: [[0.55, -0.5, 2.5, 6.5], [4.45, -0.5, 2.5, 6.5]] },
  X: { w: 5, lines: [[0.3, -0.2, 4.7, 6.2], [4.7, -0.2, 0.3, 6.2]] },
  Y: { w: 6, rects: [[0, 0, 1, 3.5], [5, 0, 1, 6], [0, 2.6, 6, 1]] },
  "'": { w: 1, rects: [[0, 0, 1, 2.2]] },
  // The rest are for the sub-screens' headers (docs/live/web/xdash.md,
  // "The kit"): drawn on the same grid, after the look of the retail face.
  J: { w: 4.2, rects: [[3.2, 0, 1, 6], [0, 5, 4.2, 1], [0, 3.5, 1, 2.5]] },
  Q: { w: 5, rects: [[0, 0, 4.5, 1], [0, 0, 1, 6], [3.5, 0, 1, 6], [0, 5, 5, 1]], lines: [[2.4, 3.4, 4.6, 5.6]] },
  Z: { w: 4.5, rects: [[0, 0, 4.5, 1], [0, 5, 4.5, 1]], lines: [[4, 0.6, 0.5, 5.4]] },
  "0": { w: 4.5, rects: [[0, 0, 4.5, 1], [0, 5, 4.5, 1], [0, 0, 1, 6], [3.5, 0, 1, 6]], lines: [[3.4, 1, 1.1, 5]] },
  "1": { w: 2.5, rects: [[1.5, 0, 1, 6], [0, 0, 2.5, 1]] },
  "2": { w: 4.5, rects: [[0, 0, 4.5, 1], [3.5, 0, 1, 3.5], [0, 2.5, 4.5, 1], [0, 2.5, 1, 3.5], [0, 5, 4.5, 1]] },
  "3": { w: 4.5, rects: [[0, 0, 4.5, 1], [3.5, 0, 1, 6], [1, 2.5, 3.5, 1], [0, 5, 4.5, 1]] },
  "4": { w: 4.5, rects: [[0, 0, 1, 3.5], [0, 2.5, 4.5, 1], [3.5, 0, 1, 6]] },
  "5": { w: 4.5, rects: [[0, 0, 4.5, 1], [0, 0, 1, 3.5], [0, 2.5, 4.5, 1], [3.5, 2.5, 1, 3.5], [0, 5, 4.5, 1]] },
  "6": { w: 4.5, rects: [[0, 0, 4.5, 1], [0, 0, 1, 6], [0, 2.5, 4.5, 1], [3.5, 2.5, 1, 3.5], [0, 5, 4.5, 1]] },
  "7": { w: 4.5, rects: [[0, 0, 4.5, 1], [3.5, 0, 1, 6]] },
  "8": { w: 4.5, rects: [[0, 0, 4.5, 1], [0, 0, 1, 6], [3.5, 0, 1, 6], [0, 2.5, 4.5, 1], [0, 5, 4.5, 1]] },
  "9": { w: 4.5, rects: [[0, 0, 4.5, 1], [0, 0, 1, 3.5], [3.5, 0, 1, 6], [0, 2.5, 4.5, 1], [0, 5, 4.5, 1]] },
  ":": { w: 1, rects: [[0, 1.2, 1, 1], [0, 4.2, 1, 1]] },
  "-": { w: 3, rects: [[0, 2.5, 3, 1]] },
  ".": { w: 1, rects: [[0, 5, 1, 1]] },
};
/** The letters the heading face has. */
export const HEADING_LETTERS = Object.keys(HEADING).join("");
const HEADING_GAP = 0.9;
const HEADING_SPACE = 2.4;

/** A body glyph: polylines on a cell 1 high (y down), stroke 0.13. */
const BODY: Record<string, { w: number; paths: [number, number][][] }> = {
  S: { w: 0.55, paths: [[[0.55, 0.12], [0.45, 0], [0.1, 0], [0, 0.12], [0, 0.38], [0.1, 0.48], [0.45, 0.52], [0.55, 0.62], [0.55, 0.88], [0.45, 1], [0.1, 1], [0, 0.88]]] },
  E: { w: 0.45, paths: [[[0.45, 0], [0, 0], [0, 1], [0.45, 1]], [[0, 0.5], [0.4, 0.5]]] },
  L: { w: 0.42, paths: [[[0, 0], [0, 1], [0.42, 1]]] },
  C: { w: 0.5, paths: [[[0.5, 0.12], [0.4, 0], [0.12, 0], [0, 0.12], [0, 0.88], [0.12, 1], [0.4, 1], [0.5, 0.88]]] },
  T: { w: 0.5, paths: [[[0, 0], [0.5, 0]], [[0.25, 0], [0.25, 1]]] },
};
const BODY_GAP = 0.14;
const BODY_STROKE = 0.13;

/** The words the Text nodes' `translate` looks up, by their key. */
const TRANSLATE: Record<string, string> = { XONLINE: "XBOX LIVE" };

/** The cap height of each glyph face in its Text node's units. `body` is
 * the stroked face's, on the main menu's SELECT: by eye, and the retail
 * capture there measures 0.62 (docs/live/web/xdash.md, "The type"). */
export const CAP = { heading: 0.54, body: 0.74 } as const;

/** The Body face's cap height in a Text node's units, drawn in the data
 * face (kit.ts `bodyText`): 0.58 of a line, measured against the retail
 * captures of a message (video frame 34.0 s) and of the Games screen's meta
 * lines (35.0 s). */
export const BODY_CAP = 0.58;

/** How far a Body Text node's next line drops, in the node's units: one
 * line, for a wrap and for a newline alike (the 34.0 s message, where TX's
 * 1.5 for a paragraph does not match). */
export const LINE_DROP = 1.0;

/** One line of a Body Text node: its words and its baseline's y. */
export interface BodyLine { text: string; y: number }

/** Lay a Body Text node's words out in lines, as the node draws them: each
 * newline starts a line, and with a positive `width` (node units) a line
 * wraps at the last space before it would pass it; a word wider than the
 * width keeps a line to itself. Each line's baseline is `LINE_DROP` under
 * the one before, the first at y 0. `measure` is a string's width in cap
 * heights. */
export function layoutBody(text: string, width: number | undefined, measure: (s: string) => number): BodyLine[] {
  const lines: BodyLine[] = [];
  const max = width && width > 0 ? width / BODY_CAP : Infinity;
  let y = 0;
  const push = (s: string) => { lines.push({ text: s, y }); y -= LINE_DROP; };
  for (const para of text.replace(/\r\n?/g, "\n").split("\n")) {
    let line = "";
    for (const word of para.split(" ")) {
      const next = line ? `${line} ${word}` : word;
      if (line && measure(next) > max) { push(line); line = word; } else line = next;
    }
    push(line);
  }
  return lines;
}

/** How far below its Text node's origin each face's baseline sits, in the
 * node's units: matched to the retail capture's spacing above the words. */
const DROP = { heading: 0.02, body: 0 } as const;

export type Face = keyof typeof CAP;

/** How wide a word is, in cap heights. */
function measure(face: Face, word: string): number {
  let w = 0;
  for (const ch of word) {
    if (face === "heading") w += ch === " " ? HEADING_SPACE : (HEADING[ch]?.w ?? 4) + HEADING_GAP;
    else w += ch === " " ? 0.3 : (BODY[ch]?.w ?? 0.5) + BODY_GAP;
  }
  return (face === "heading" ? (w - HEADING_GAP) / 6 : w - BODY_GAP);
}

const PX = 96; // canvas pixels per cap height
const PAD = 0.2; // cap heights of margin round the word

function paint(face: Face, word: string): { canvas: HTMLCanvasElement; width: number } {
  const width = measure(face, word);
  const canvas = document.createElement("canvas");
  canvas.width = Math.ceil((width + PAD * 2) * PX);
  canvas.height = Math.ceil((1 + PAD * 2) * PX);
  const g = canvas.getContext("2d")!;
  g.fillStyle = g.strokeStyle = "#fff";
  g.translate(PAD * PX, PAD * PX);
  if (face === "heading") {
    const u = PX / 6;
    let x = 0;
    for (const ch of word) {
      if (ch === " ") { x += HEADING_SPACE; continue; }
      const b = HEADING[ch];
      if (!b) { x += 4 + HEADING_GAP; continue; }
      g.save();
      g.beginPath();
      g.rect(x * u, 0, b.w * u, 6 * u);
      g.clip();
      for (const [rx, ry, rw, rh] of b.rects ?? []) g.fillRect((x + rx) * u, ry * u, rw * u, rh * u);
      g.lineWidth = 1.15 * u;
      for (const [x0, y0, x1, y1] of b.lines ?? []) {
        g.beginPath();
        g.moveTo((x + x0) * u, y0 * u);
        g.lineTo((x + x1) * u, y1 * u);
        g.stroke();
      }
      g.restore();
      x += b.w + HEADING_GAP;
    }
  } else {
    g.lineWidth = BODY_STROKE * PX;
    g.lineJoin = "miter";
    g.lineCap = "square";
    let x = 0;
    const inset = BODY_STROKE / 2;
    for (const ch of word) {
      const b = BODY[ch];
      if (!b) { x += ch === " " ? 0.3 : 0.5 + BODY_GAP; continue; }
      for (const path of b.paths) {
        g.beginPath();
        path.forEach(([px, py], i) => {
          const sx = (x + inset + px * (b.w - BODY_STROKE) / b.w) * PX;
          const sy = (inset + py * (1 - BODY_STROKE)) * PX;
          if (i === 0) g.moveTo(sx, sy); else g.lineTo(sx, sy);
        });
        g.stroke();
      }
      x += b.w + BODY_GAP;
    }
  }
  return { canvas, width };
}

const TEXT_VERT = /* glsl */ `
  varying vec2 vUv;
  void main() {
    vUv = uv;
    gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
  }
`;
const TEXT_FRAG = /* glsl */ `
  uniform sampler2D map;
  uniform vec4 colour;
  uniform float fade;
  varying vec2 vUv;
  void main() {
    float a = texture2D(map, vUv).a;
    gl_FragColor = vec4(colour.rgb, colour.a * a * fade);
  }
`;

/** The type colours by their retail material names (RGBA, 0 to 255). */
export const TYPE_COLOURS: Record<string, readonly [number, number, number, number]> = {
  NavType: [190, 250, 94, 178],
  HilightedType: [3, 44, 0, 255],
  XBoxGreen: [139, 200, 24, 255],
  // The Memory screen's: the selected file button's words, and the item words.
  "Material #133": [0, 0, 0, 192],
  ItemsType: [182, 245, 96, 255],
  // The files screen's: the header's word and the selection's first line,
  // and the grid's names (gray on the selected title, green on the rest).
  "CellEgg/Partsz": [170, 170, 170, 255],
  XBOXgreen: [140, 201, 25, 255],
};

export type Justify = "begin" | "middle" | "end";

/** A word on a quad in its Text node's plane: x from its justification,
 * y from the baseline up one cap height. */
export function textMesh(face: Face, key: string, material: string, justify: Justify = "begin"): THREE.Mesh | null {
  const rgba = TYPE_COLOURS[material];
  if (!rgba) return null;
  const word = TRANSLATE[key] ?? key;
  const { canvas, width } = paint(face, word);
  const map = new THREE.CanvasTexture(canvas);
  map.colorSpace = THREE.NoColorSpace;
  map.anisotropy = 4;
  const cap = CAP[face];
  const w = (width + PAD * 2) * cap;
  const h = (1 + PAD * 2) * cap;
  const left = justify === "begin" ? 0 : justify === "middle" ? -width * cap / 2 : -width * cap;
  const geo = new THREE.PlaneGeometry(w, h).translate(left - PAD * cap + w / 2, -PAD * cap + h / 2 - DROP[face], 0);
  const mat = new THREE.ShaderMaterial({
    uniforms: { map: { value: map }, colour: { value: new THREE.Vector4(...rgba.map((v) => v / 255)) }, fade: { value: 1 } },
    vertexShader: TEXT_VERT,
    fragmentShader: TEXT_FRAG,
    transparent: true,
    depthWrite: false,
    side: THREE.DoubleSide,
  });
  return new THREE.Mesh(geo, mat);
}
