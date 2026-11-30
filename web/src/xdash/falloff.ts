// The original dashboard's "falloff" material (docs/live/web/xdash/engine.md): a
// surface is `front` where it faces the eye and `side` where it turns away,
// colour = side + (front - side) * |n . v| per vertex, alpha blended
// (SRCALPHA, INVSRCALPHA) without depth writes. The colours are the retail
// table's, as Theseus documents them (THIRD_PARTIES.md).

import * as THREE from "three";

/** An RGBA colour, 0 to 255 each, as the retail table writes it. */
export type Rgba = readonly [number, number, number, number];

export interface Falloff {
  side: Rgba;
  front: Rgba;
  /** Draw both faces (the table's cull none). */
  twoSided?: boolean;
}

const v4 = (c: Rgba) => new THREE.Vector4(c[0] / 255, c[1] / 255, c[2] / 255, c[3] / 255);

/** The retail materials this scene draws. */
export const MATERIALS = {
  tubes: { side: [242, 250, 153, 215], front: [7, 104, 0, 37], twoSided: true },
  /** MenuCell: the pod shells. */
  menuCell: { side: [243, 255, 107, 192], front: [20, 192, 0, 0] },
  /** FlatSrfc/PodParts: the sphere behind the orb. */
  podParts: { side: [191, 255, 107, 51], front: [0, 255, 18, 0] },
  flat: { side: [243, 255, 107, 192], front: [20, 192, 0, 0] },
  flatSelected: { side: [243, 255, 107, 192], front: [30, 255, 0, 128] },
  egg: { side: [243, 255, 107, 178], front: [30, 255, 0, 0] },
  cellWall: { side: [191, 255, 107, 51], front: [0, 255, 18, 0] },
  innerWall: { side: [243, 255, 107, 255], front: [40, 212, 20, 20] },
  innerWall2: { side: [243, 255, 107, 255], front: [20, 192, 0, 20], twoSided: true },
  eggGlow: { side: [254, 255, 188, 0], front: [254, 255, 188, 228] },
  darkPanels: { side: [0, 0, 0, 0], front: [5, 35, 5, 255] },
  /** The Memory screen's title bars: MemoryHeader, and MemoryHeaderHilite on the selected one. */
  memoryHeader: { side: [60, 198, 67, 122], front: [7, 104, 0, 37], twoSided: true },
  memoryHeaderHilite: { side: [199, 232, 0, 240], front: [97, 114, 0, 130], twoSided: true },
  /** DarkSurfaces: a fainter glass. */
  darkSurfaces: { side: [203, 205, 85, 90], front: [20, 192, 0, 0] },
} as const satisfies Record<string, Falloff>;

export const FALLOFF_VERT = /* glsl */ `
  uniform vec4 side;
  uniform vec4 front;
  varying vec4 vColour;
  varying vec3 vWorld;
  varying vec3 vNormal;
  varying vec3 vLocal;
  void main() {
    vLocal = position;
    vec4 view = modelViewMatrix * vec4(position, 1.0);
    vec3 n = normalize(normalMatrix * normal);
    float facing = abs(dot(n, normalize(view.xyz)));
    vColour = clamp(side + (front - side) * facing, 0.0, 1.0);
    vWorld = (modelMatrix * vec4(position, 1.0)).xyz;
    vNormal = normalize(mat3(modelMatrix) * normal);
    gl_Position = projectionMatrix * view;
  }
`;

const FALLOFF_FRAG = /* glsl */ `
  uniform float fade;
  varying vec4 vColour;
  void main() { gl_FragColor = vec4(vColour.rgb, vColour.a * fade); }
`;

/** A falloff material: `fade` (0 to 1) is the scene's fade, which scales alpha. */
export function falloff(m: Falloff, frag = FALLOFF_FRAG, uniforms: Record<string, THREE.IUniform> = {}): THREE.ShaderMaterial {
  return new THREE.ShaderMaterial({
    uniforms: { side: { value: v4(m.side) }, front: { value: v4(m.front) }, fade: { value: 1 }, ...uniforms },
    vertexShader: FALLOFF_VERT,
    fragmentShader: frag,
    transparent: true,
    depthWrite: false,
    side: m.twoSided ? THREE.DoubleSide : THREE.FrontSide,
  });
}
