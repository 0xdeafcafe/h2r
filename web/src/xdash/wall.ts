// The cell wall the dashboard sits inside (docs/live/web/xdash.md, "The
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
  /** Tiles around the sphere and from pole to pole: measured against the
   * reference captures (the cell size on screen), not the scene file's mesh. */
  tiles: [32, 16] as const,
  /** The sway (a Waver): angle = sin(PI * t * rpm / 60) * field / 2 about +Y. */
  rpm: 0.75,
  field: Math.PI / 4,
  /** A line's width as a share of the tile. */
  line: 0.024,
};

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
  varying vec4 vColour;
  varying vec2 vUv;
  ${TILE}
  void main() {
    float d = tile(vUv);
    float w = fwidth(vUv.x) + fwidth(vUv.y);
    float a = 1.0 - smoothstep(line * 0.5 - w * 0.5, line * 0.5 + w * 0.5, d);
    // Where a line is thinner than a pixel, the share of the tile its lines
    // cover (about 5.4 tile widths of line), as the texture's mipmaps give.
    a = mix(a, min(1.0, 5.4 * line), smoothstep(0.5, 1.5, w / line));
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
 * lines, `tiles` times across the surface's UVs, both faces drawn. The orb's
 * cells use it too. */
export function netMaterial(tiles: readonly [number, number], line: number): THREE.ShaderMaterial {
  const m = falloff(MATERIALS.innerWall, NET_FRAG, {
    tiles: { value: new THREE.Vector2(...tiles) },
    line: { value: line },
  });
  m.vertexShader = NET_VERT;
  m.side = THREE.DoubleSide;
  return m;
}

export interface Wall {
  readonly group: THREE.Group;
  /** Sway to the clock (seconds). */
  advance(seconds: number): void;
}

export function createWall(): Wall {
  const group = new THREE.Group();
  group.name = "wall";
  group.position.set(...WALL.centre);
  group.scale.setScalar(WALL.scale);

  // Drawn first, as in the scene: the net, then the plain sphere over it.
  const net = new THREE.Mesh(new THREE.SphereGeometry(WALL.net, 96, 48), netMaterial(WALL.tiles, WALL.line));
  net.renderOrder = 0;

  const shell = new THREE.Mesh(new THREE.SphereGeometry(1, 96, 48), falloff(MATERIALS.innerWall2));
  shell.renderOrder = 1;

  group.add(net, shell);
  return {
    group,
    advance(seconds) {
      group.rotation.y = Math.sin((Math.PI * seconds * WALL.rpm) / 60) * WALL.field * 0.5;
    },
  };
}
