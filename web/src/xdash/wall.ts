// The cell wall the dashboard sits inside (docs/live/web/xdash/engine.md, "The
// wall"). Two spheres around the camera, swaying together: a net sphere
// whose one square tile of lines repeats round it and from pole to pole
// (InnerWall_01, a textured falloff), and a plain sphere just outside it
// (InnerWall_02, a falloff). The sizes, the tiling, the sway and
// the colours are the retail scene's numbers (THIRD_PARTIES.md); the tile
// is drawn here as lines, from no texture.

import * as THREE from "three";
import { MATERIALS, falloff } from "./falloff";

export const WALL = {
  /** The shell's transform: the spheres' scale and centre (scene units). */
  scale: 150,
  centre: [0, -20, 80] as const,
  /** The net sphere's radius, inside the plain sphere's 1. */
  net: 0.92,
  /** Tiles around the sphere and from pole to pole [data: cellwall.xm, the
   * net's mesh (default.xap's shell), u 0..48 round, v 1..-23 over its 25
   * rings, one tile a quad]. */
  tiles: [48, 24] as const,
  /** The sway (a Waver): angle = sin(PI * t * rpm / 60) * field / 2 about +Y. */
  rpm: 0.75,
  field: Math.PI / 4,
  /** A line's width as a share of the tile [derived: cellwall.xbx's mean
   * alpha, 0.145, over the tile's 5.4 tile widths of line]. */
  line: 0.027,
};

/** The picture retail draws [data: scene_groups.cpp:1450, the binary's
 * 720 x 480 at aspect 1.5; default.xap, theMainMenuViewpoint's fieldOfView
 * 1.3, vertical as D3DXMatrixPerspectiveFovLH takes it]. */
export const RETAIL_PICTURE = { lines: 480, fov: 1.3 };

/** How many of our pixels, down a picture `height` pixels tall seen through
 * a vertical field of view of `fov` radians, one of retail's 480 lines
 * covers; at least 1. */
export function retailPixel(height: number, fov: number): number {
  const k = (height * Math.tan(RETAIL_PICTURE.fov / 2)) / (RETAIL_PICTURE.lines * Math.tan(fov / 2));
  return Math.max(1, k);
}

// The tile, in its own 0..1 square (v up): the edges it shares with its
// neighbours, one diagonal, and two forks meeting at the centre.
const TILE = /* glsl */ `
  float seg(vec2 p, vec2 a, vec2 b) {
    vec2 pa = p - a, ba = b - a;
    return length(pa - ba * clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0));
  }
  float tile(vec2 p) {
    vec2 q = fract(p);
    float d = min(min(q.x, 1.0 - q.x), min(q.y, 1.0 - q.y));
    d = min(d, seg(q, vec2(0.0, 0.0), vec2(1.0, 1.0)));
    vec2 a = vec2(0.34, 0.67), b = vec2(0.66, 0.34), c = vec2(0.5, 0.5);
    d = min(d, seg(q, a, vec2(0.5, 1.0)));
    d = min(d, seg(q, a, vec2(0.0, 0.5)));
    d = min(d, seg(q, a, c));
    d = min(d, seg(q, b, vec2(1.0, 0.5)));
    d = min(d, seg(q, b, vec2(0.5, 0.0)));
    d = min(d, seg(q, b, c));
    return d;
  }
`;

const NET_FRAG = /* glsl */ `
  uniform float fade;
  uniform float line;
  uniform float retail;
  varying vec4 vColour;
  varying vec2 vUv;
  ${TILE}
  void main() {
    float d = tile(vUv);
    // One of retail's 480 lines, in tile widths: retail samples the tile
    // once per pixel of its 720 x 480 picture, where the lines are under a
    // pixel over most of the wall, so they come out wider and fainter than
    // the texture draws them. The line is the box filter of that pixel over
    // it: the share of a retail pixel centred d from the line that it covers.
    float w = (fwidth(vUv.x) + fwidth(vUv.y)) * retail;
    float hl = line * 0.5, px = w * 0.5;
    float a = clamp(min(d + px, hl) - max(d - px, -hl), 0.0, line) / w;
    a = min(a, 1.0);
    // Once the tile's lines crowd within a few retail pixels of each other,
    // the share of the tile they cover (about 5.4 tile widths of line), as
    // the texture's mipmaps give, rather than speckle.
    a = mix(a, min(1.0, 5.4 * line), smoothstep(0.08, 0.2, w));
    gl_FragColor = vec4(vColour.rgb, vColour.a * a * fade);
  }
`;

const NET_VERT = /* glsl */ `
  uniform vec4 side;
  uniform vec4 front;
  uniform vec2 tiles;
  varying vec4 vColour;
  varying vec2 vUv;
  void main() {
    vec4 view = modelViewMatrix * vec4(position, 1.0);
    vec3 n = normalize(normalMatrix * normal);
    float facing = abs(dot(n, normalize(view.xyz)));
    vColour = clamp(side + (front - side) * facing, 0.0, 1.0);
    vUv = uv * tiles;
    gl_Position = projectionMatrix * view;
  }
`;

/** The net: a textured falloff (InnerWall_01) whose texture is the tile's
 * lines, `tiles` times across the surface's UVs, both faces drawn, its lines
 * filtered as retail's 480-line picture samples them (`retailPixel`). */
export function netMaterial(tiles: readonly [number, number], line: number): THREE.ShaderMaterial {
  const retail = { value: 1 };
  const m = falloff(MATERIALS.innerWall, NET_FRAG, {
    tiles: { value: new THREE.Vector2(...tiles) },
    line: { value: line },
    retail,
  });
  m.vertexShader = NET_VERT;
  m.side = THREE.DoubleSide;
  // Per draw, as the canvas and the room's TV targets differ in size and lens.
  const viewport = new THREE.Vector4();
  m.onBeforeRender = (renderer, _scene, camera) => {
    const fov = (camera as THREE.PerspectiveCamera).isPerspectiveCamera ? THREE.MathUtils.degToRad((camera as THREE.PerspectiveCamera).fov) : RETAIL_PICTURE.fov;
    const k = retailPixel(renderer.getCurrentViewport(viewport).w, fov);
    if (k !== retail.value) { retail.value = k; m.uniformsNeedUpdate = true; }
  };
  return m;
}

export interface Wall {
  readonly group: THREE.Group;
  /** Sway to the clock (seconds). */
  advance(seconds: number): void;
}

/** A level's shell: a wall's size, place and tiling. */
export type Shell = Pick<typeof WALL, "scale" | "net" | "rpm" | "field" | "line"> & { centre: readonly [number, number, number]; tiles: readonly [number, number] };

/** A cell wall: the main menu's (WALL) unless another level's shell is given. */
export function createWall(shell: Shell = WALL): Wall {
  const group = new THREE.Group();
  group.name = "wall";
  group.position.set(...shell.centre);
  group.scale.setScalar(shell.scale);

  // Drawn first, as in the scene: the net, then the plain sphere over it.
  const net = new THREE.Mesh(new THREE.SphereGeometry(shell.net, 96, 48), netMaterial(shell.tiles, shell.line));
  net.renderOrder = 0;

  const outer = new THREE.Mesh(new THREE.SphereGeometry(1, 96, 48), falloff(MATERIALS.innerWall2));
  outer.renderOrder = 1;

  group.add(net, outer);
  return {
    group,
    advance(seconds) {
      group.rotation.y = Math.sin((Math.PI * seconds * shell.rpm) / 60) * shell.field * 0.5;
    },
  };
}
