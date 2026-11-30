// The tube's face: the dashboard's 640 x 480 picture (./dashboard.ts) as a
// consumer CRT shows it. The picture bows behind the curved glass and lights
// it out to a thin, even, dark border with rounded corners, its edge soft, its
// 480 lines and the aperture grille's stripes show up close and melt away
// with distance, bright parts bleed, the edges dim, and the glass carries a
// faint reflection of the room. `power` runs the switch-on: a line that
// opens into the picture. See docs/apps/h2-web/web-room.md, "The tube".

import * as THREE from "three";

export const CRT = {
  /** How far the picture bows behind the curved glass, the edges most: 0 is
   * flat. The room eases it to 0 as the camera goes into the glass
   * (room.ts, `flatten`), so the picture that fills the window is flat. */
  bow: 0.12,
  /** The dark border between the lit part and the glass's edge, as a share
   * of the glass's half size, the same on every side. */
  border: 0.035,
  /** How far the bow's scale reaches toward the corners: 0.8 is the least
   * at which the picture covers the lit part's rounded corners at full bow
   * (so the picture's own edge never shows), the rest lies under the border. */
  cover: 0.8,
  /** How much fuller the lit part's sides are in their middles than at the
   * corners, as a share of the half size: the curved face's gentle bulge. */
  fuller: 0.012,
  /** The lit part's corner radius, as a share of the glass's half size. */
  corner: 0.11,
  /** The width of the lit part's soft edge into the border, as a share of
   * the glass's half size. */
  rim: 0.03,
  /** The picture's contrast in a dark room, 0 to 1: the lit parts burn
   * brighter with a tight glow, and the darks sink. */
  punch: 0.6,
  /** How much the picture's left, bottom and right edges glow brighter and
   * greener, as the phosphor near a set's glass edge burns hotter. */
  edgeGlow: 0.35,
  /** Depth of the dark between scan lines, 0 to 1. */
  lines: 0.34,
  /** Depth of the grille's stripes, 0 to 1. */
  grille: 0.22,
  /** How much of the blurred picture is laid back over it. */
  bleed: 0.24,
  /** Brightness lost by the corners. */
  vignette: 0.42,
  /** Seconds for the picture to open after the switch. */
  warmUp: 1.25,
  /** The glass's mirror of the room. */
  reflection: 0.5,
} as const;

/** The tube's vertex shader: the glass's UVs, and where it is in the room. */
export const TUBE_VERT = /* glsl */ `
  varying vec2 vUv; varying vec3 vWorld; varying vec3 vNormalW;
  void main() {
    vUv = vec2(uv.x, 1.0 - uv.y); // a glTF mesh's V runs down; the picture's runs up
    vec4 world = modelMatrix * vec4(position, 1.0);
    vWorld = world.xyz;
    vNormalW = normalize(mat3(modelMatrix) * normal);
    gl_Position = projectionMatrix * viewMatrix * world;
  }`;

/** Where the glass shows the picture (uniforms `bow` and `corner`). Both
 * work on the glass's own place (its UVs as TUBE_VERT has them), and both
 * come to nothing as the room flattens the bow (`bow` 0: the whole picture,
 * edge to edge, on the whole glass, as the site's window shows it).
 * `bowed` is the picture's place under a point of the glass; `raster` is 1
 * inside the lit part of the glass and 0 outside. */
export const TUBE_RASTER = /* glsl */ `
  // How far the bow is from flat, 0 to 1.
  float bowShare() { return clamp(bow / ${CRT.bow.toFixed(4)}, 0.0, 1.0); }
  // The lit part's half size, as a share of the glass's: a thin dark border
  // all round, even on every side, that closes up as the bow flattens.
  float rasterHalf() { return 1.0 - ${CRT.border.toFixed(4)} * bowShare(); }
  // The glass bulges: each axis is pushed out by the other's square, so
  // straight lines bow toward the edges, most near the corners. Scaled so
  // that the picture just covers the lit part's corners: the picture's own
  // edge lies under the border all round (a set's overscan), and the eye
  // never sees where the picture ends.
  vec2 bowed(vec2 uv) {
    vec2 p = uv * 2.0 - 1.0;
    p *= (1.0 + bow * p.yx * p.yx) / (rasterHalf() * (1.0 + ${CRT.cover.toFixed(4)} * bow));
    return p * 0.5 + 0.5;
  }
  // The lit part: a rounded box on the glass, its sides a hair fuller in the
  // middle as a curved face's are, its corners round as the bezel's opening.
  // Its edge fades into the border over a soft rim on the bowed glass, and
  // is a pixel sharp once flat, where it meets the window's edge.
  float raster(vec2 uv) {
    float s = bowShare();
    vec2 a = abs(uv * 2.0 - 1.0);
    float full = ${CRT.fuller.toFixed(4)} * s;
    a /= 1.0 + full * (1.0 - a.yx * a.yx);
    float rad = corner * s + 0.004;
    vec2 q = a - (rasterHalf() - rad);
    float dist = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - rad;
    float soft = mix(1.5 * fwidth(dist), ${CRT.rim.toFixed(4)}, s);
    return 1.0 - smoothstep(-soft, 0.0, dist);
  }`;

/** `bowed` (TUBE_RASTER) in script: the picture's place (0 to 1, y up)
 * under a point of the glass (its mesh UVs with V flipped, as TUBE_VERT has them). */
export function bowedAt(u: number, v: number, bow: number): [number, number] {
  const px = u * 2 - 1, py = v * 2 - 1;
  const half = 1 - CRT.border * Math.min(1, Math.max(0, bow / CRT.bow));
  const k = 1 / (half * (1 + CRT.cover * bow));
  return [px * (1 + bow * py * py) * k * 0.5 + 0.5, py * (1 + bow * px * px) * k * 0.5 + 0.5];
}

const FRAG = /* glsl */ `
  uniform sampler2D picture; uniform sampler2D room;
  uniform float time; uniform float power; uniform float gain; uniform float flicker;
  uniform float bow; uniform float corner; uniform float punch; uniform float edgeGlow; uniform float lineDepth; uniform float grilleDepth; uniform float bleed; uniform float vignette; uniform float reflection; uniform float roomRange;
  varying vec2 vUv; varying vec3 vWorld; varying vec3 vNormalW;
  ${TUBE_RASTER}

  void main() {
    // The switch-on: the vertical sweep grows from nothing, so the lit part
    // opens from a line across the middle as the whole raster squeezed, its
    // own soft edge and rounded corners and all, to its full height.
    float open = smoothstep(0.0, 0.55, power);
    float tall = mix(0.004, 1.0, open * open);
    vec2 g = vec2(vUv.x, (vUv.y - 0.5) / tall + 0.5);
    vec2 uv = bowed(g);
    float inside = raster(g);
    float warm = smoothstep(0.1, 1.0, power);

    vec3 sharp = texture2D(picture, uv).rgb;
    vec3 soft = texture2D(picture, uv, 3.5).rgb;
    vec3 c = sharp + soft * bleed;
    // A tube in a dark room is contrasty: the lit parts burn brighter with
    // a tight glow of only themselves (a near blur, weighted by how bright
    // it is), and the darks sink. punch sets both.
    vec3 near = texture2D(picture, uv, 2.0).rgb;
    float hot = smoothstep(0.25, 0.8, dot(near, vec3(0.3, 0.6, 0.1)));
    c += near * (punch * 0.9 * hot);
    float luma = dot(c, vec3(0.3, 0.6, 0.1));
    c *= mix(1.0, smoothstep(0.0, 0.35, luma) * 0.55 + 0.45, punch);

    // Scan lines and the grille, each fading out as a texel of it shrinks below a pixel.
    float rows = uv.y * 480.0;
    float seenRows = 1.0 - smoothstep(0.35, 0.8, fwidth(rows));
    float bright = dot(sharp, vec3(0.3, 0.6, 0.1));
    c *= 1.0 - lineDepth * seenRows * (1.0 - 0.55 * bright) * (0.5 + 0.5 * cos(rows * 6.2831853));
    float stripes = uv.x * 640.0;
    float seenStripes = 1.0 - smoothstep(0.25, 0.6, fwidth(stripes));
    vec3 mask = 0.5 + 0.5 * cos((stripes + vec3(0.0, 0.3333, 0.6667)) * 6.2831853);
    c *= mix(vec3(1.0), 0.55 + 0.9 * mask, grilleDepth * seenStripes);

    // Both go by the lit part's own edge, so they are even all round it.
    vec2 p = (g * 2.0 - 1.0) / rasterHalf();
    c *= 1.0 - vignette * pow(dot(p, p) * 0.5, 1.6);
    // The left, bottom and right edges burn brighter and greener (not the
    // top): only where the picture is lit, so its darks stay dark there.
    float rim = max(smoothstep(0.72, 1.0, abs(p.x)), smoothstep(0.7, 1.0, -p.y));
    c += (c * 0.8 + c.g * vec3(0.05, 0.25, 0.05)) * edgeGlow * rim;
    c *= 1.0 + flicker * (0.012 * sin(time * 376.99) + 0.02 * sin(uv.y * 9.0 - time * 7.3));
    // Before the picture: the line itself, hot and white-green, its heat
    // spread thinner as it opens.
    vec3 line = vec3(0.75, 1.0, 0.7) * (1.0 - open) * (1.0 - open) * smoothstep(0.0, 0.08, power) * 2.5;
    c = (c * warm + line) * inside * gain;

    // The glass over it mirrors the room, more at a glancing angle; an eye
    // right up at the glass (going into it, or out of it) sees the picture
    // and not the room behind it.
    vec3 toGlass = vWorld - cameraPosition;
    vec3 view = normalize(toGlass);
    vec3 n = normalize(vNormalW);
    vec3 r = reflect(view, n);
    vec2 ruv = vec2(atan(r.z, r.x) * 0.15915494 + 0.5, asin(clamp(r.y, -1.0, 1.0)) * 0.31830989 + 0.5);
    float fresnel = 0.04 + 0.96 * pow(1.0 - max(dot(-view, n), 0.0), 5.0);
    float away = smoothstep(0.5, 1.2, length(toGlass));
    c += texture2D(room, ruv).rgb * roomRange * fresnel * reflection * away;
    c += vec3(0.004, 0.0045, 0.0042); // the phosphor is never quite black

    gl_FragColor = vec4(c, 1.0);
    #include <tonemapping_fragment>
    #include <colorspace_fragment>
  }`;

export interface Tube {
  readonly material: THREE.ShaderMaterial;
  /** Advance the picture's shimmer and the switch-on. */
  update(seconds: number, dt: number): void;
  /** Switch the set on or off. `at once` skips the warm-up. */
  power(on: boolean, atOnce?: boolean): void;
  /** 0 off to 1 warm. */
  readonly level: number;
}

export function createTube(picture: THREE.Texture, room: THREE.Texture, gain: number, roomRange: number, still: boolean): Tube {
  const material = new THREE.ShaderMaterial({
    uniforms: {
      picture: { value: picture }, room: { value: room }, time: { value: 0 }, power: { value: 0 }, gain: { value: gain }, flicker: { value: still ? 0 : 1 },
      bow: { value: CRT.bow }, corner: { value: CRT.corner }, punch: { value: CRT.punch }, edgeGlow: { value: CRT.edgeGlow }, lineDepth: { value: CRT.lines }, grilleDepth: { value: CRT.grille }, bleed: { value: CRT.bleed },
      vignette: { value: CRT.vignette }, reflection: { value: CRT.reflection }, roomRange: { value: roomRange },
    },
    vertexShader: TUBE_VERT,
    fragmentShader: FRAG,
  });
  let on = false, level = 0;
  return {
    material,
    get level() { return level; },
    power(next, atOnce = false) {
      on = next;
      if (atOnce || still) level = on ? 1 : 0;
    },
    update(seconds, dt) {
      level = Math.min(1, Math.max(0, level + (on ? dt / CRT.warmUp : -dt / 0.25)));
      material.uniforms.power!.value = level;
      material.uniforms.time!.value = still ? 0 : seconds;
    },
  };
}
