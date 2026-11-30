// The wait cursor (docs/live/web/xdash/overlays.md, "Overlays"): retail's
// theWaitCursorLayer (D.xap:2848-2884) over `waitcursor.xip`'s scene. Eight
// short segments of a ring, each the same mesh turned 45 degrees on from the
// last, spin at 25 rpm in a small ring low and right of the picture's centre,
// under the black wash. The segment is built here from its measured outline;
// no retail mesh ships (THIRD_PARTIES.md).

import * as THREE from "three";
import type { Rgba } from "./falloff";
import { createLayer, LAYER, type Layer } from "./layer";
import { transformMatrix } from "./menu";
import type { Viewpoint } from "./scene";

type V3 = readonly [number, number, number];
type V4 = readonly [number, number, number, number];

/** The wait layer's viewpoint [data] (D.xap:2853-2858; the message layer's too). */
export const WAIT_VIEWPOINT: Viewpoint = {
  position: [0.4247, 0, 6.052],
  orientation: [0, -1, 0, -0.003534],
  fov: 0.6024,
};

/** The segment mesh (Tube01-FACES.xm to Tube08-FACES.xm, all alike), in its
 * own xz plane and extruded along +y [data] (`tools/mesh.py waitcursor.xip
 * Tube02 --verts`): an eighth of a ring, the outer edge five points on a
 * circle of radius 21.85 from 225 to 270 degrees, the inner edge five points
 * near radius 3.72, the ends cut off-radial so the eight leave gaps. */
export const SEGMENT = {
  outer: [[-15.45, -15.45], [-12.14, -18.17], [-8.363, -20.19], [-4.263, -21.43], [0, -21.85]],
  inner: [[-3.068, -2.342], [-2.069, -3.097], [-1.425, -3.441], [-0.7266, -3.653], [0.5227, -3.874]],
  height: 19.08,
} as const;

/** The solid materials [data] (materials_retail.inl:82-85, MK_SOLID: one flat
 * colour, the effect alpha kept; materials.cpp CSolidMatInfo). */
export const SOLID_GREENS = {
  "solid green 1": [17, 255, 34, 255],
  "solid green2": [18, 193, 10, 255],
  "solid green 3": [10, 117, 28, 255],
  "solid green 4": [18, 55, 0, 255],
} as const satisfies Record<string, Rgba>;

/** The scene [data] (unpacked/waitcursor/default.xap): the root Transform,
 * the Spinner, Anim_wait, and each segment's transform and material in node
 * (draw) order. */
export const WAIT_SCENE = {
  root: { s: 0.0055, t: [0.4, -1.4, 0] as V3 }, // :3-4
  spinner: { rpm: 25, axis: [0, 0, -1] as V3 }, // :9-10
  anim: { s: [1, 1, 0.5952] as V3, t: [-0.01142, -0.08242, 0.02312] as V3 }, // :170-171
  segments: [
    { name: "Tube02", mat: "solid green 1", r: [-0.8629, -0.3574, -0.3574, -1.718] as V4, t: [-5.472, 1.821, -9.541] as V3 },
    { name: "Tube03", mat: "solid green2", r: [0.5774, 0.5774, 0.5774, -4.189] as V4, t: [-5.157, -2.582, -9.541] as V3 },
    { name: "Tube04", mat: "solid green 3", r: [0.2811, 0.6786, 0.6786, -3.69] as V4, t: [-1.821, -5.472, -9.541] as V3 },
    { name: "Tube05", mat: "solid green 4", r: [0, 0.7071, 0.7071, -3.142] as V4, t: [2.582, -5.157, -9.541] as V3 },
    { name: "Tube06", mat: "solid green 1", r: [-0.2811, 0.6786, 0.6786, -2.594] as V4, t: [5.472, -1.821, -9.541] as V3 },
    { name: "Tube07", mat: "solid green2", r: [-0.5774, 0.5774, 0.5774, -2.094] as V4, t: [5.157, 2.582, -9.541] as V3 },
    { name: "Tube08", mat: "solid green 3", r: [-0.8629, 0.3574, 0.3574, -1.718] as V4, t: [1.821, 5.472, -9.541] as V3 },
    { name: "Tube01", mat: "solid green 4", r: [-1, 0, 0, -1.571] as V4, t: [-2.582, 5.157, -9.541] as V3 },
  ] as const,
} as const;

/** The spinner's angle at `seconds`: CSpinner::Advance adds
 * `rpm / 60 * dt * 2pi` each frame [data] (SceneGroups.md), so at 25 rpm a
 * turn takes 2.4 s. Wrapped to one turn. */
export function spinAngle(seconds: number, rpm: number = WAIT_SCENE.spinner.rpm): number {
  const turns = (rpm / 60) * seconds;
  return (turns - Math.floor(turns)) * Math.PI * 2;
}

/** One segment as a closed prism: the outline's caps at y 0 and `height`,
 * its outer, inner and end walls. */
export function segmentGeometry(): THREE.BufferGeometry {
  const { outer, inner, height: h } = SEGMENT;
  const pos: number[] = [];
  const at = (p: readonly [number, number], y: number) => [p[0], y, p[1]];
  const quad = (a: number[], b: number[], c: number[], d: number[]) => pos.push(...a, ...b, ...c, ...a, ...c, ...d);
  for (let i = 0; i + 1 < outer.length; i++) {
    for (const y of [0, h]) quad(at(outer[i]!, y), at(outer[i + 1]!, y), at(inner[i + 1]!, y), at(inner[i]!, y));
    quad(at(outer[i]!, 0), at(outer[i + 1]!, 0), at(outer[i + 1]!, h), at(outer[i]!, h));
    quad(at(inner[i]!, 0), at(inner[i + 1]!, 0), at(inner[i + 1]!, h), at(inner[i]!, h));
  }
  const last = outer.length - 1;
  quad(at(outer[0]!, 0), at(inner[0]!, 0), at(inner[0]!, h), at(outer[0]!, h));
  quad(at(outer[last]!, 0), at(inner[last]!, 0), at(inner[last]!, h), at(outer[last]!, h));
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.Float32BufferAttribute(pos, 3));
  return g;
}

const SOLID_VERT = /* glsl */ `
  void main() { gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }
`;
const SOLID_FRAG = /* glsl */ `
  uniform vec4 colour;
  void main() { gl_FragColor = colour; }
`;

/** A solid material: the colour as it is, no light. Both faces: the colour is
 * flat, so which faces draw changes nothing on the picture. */
function solid(c: Rgba): THREE.ShaderMaterial {
  return new THREE.ShaderMaterial({
    uniforms: { colour: { value: new THREE.Vector4(c[0] / 255, c[1] / 255, c[2] / 255, c[3] / 255) } },
    vertexShader: SOLID_VERT,
    fragmentShader: SOLID_FRAG,
    transparent: true,
    depthTest: false,
    depthWrite: false,
    side: THREE.DoubleSide,
  });
}

/** The wait cursor's scene: root, spinner, Anim_wait and the eight segments. */
export function createWaitCursor(): { root: THREE.Object3D; spinner: THREE.Object3D; advance(seconds: number): void } {
  const root = new THREE.Group();
  root.name = "waitCursor";
  root.matrixAutoUpdate = false;
  root.matrix.copy(transformMatrix(WAIT_SCENE.root));
  const spinner = new THREE.Group();
  spinner.name = "Spinner";
  root.add(spinner);
  const anim = new THREE.Group();
  anim.name = "Anim_wait";
  anim.matrixAutoUpdate = false;
  anim.matrix.copy(transformMatrix(WAIT_SCENE.anim));
  spinner.add(anim);
  const geo = segmentGeometry();
  const mats = new Map<string, THREE.ShaderMaterial>();
  WAIT_SCENE.segments.forEach((s, i) => {
    let m = mats.get(s.mat);
    if (!m) { m = solid(SOLID_GREENS[s.mat]); mats.set(s.mat, m); }
    const mesh = new THREE.Mesh(geo, m);
    mesh.name = s.name;
    mesh.matrixAutoUpdate = false;
    mesh.matrix.copy(transformMatrix(s));
    mesh.renderOrder = i;
    anim.add(mesh);
  });
  const axis = new THREE.Vector3(...WAIT_SCENE.spinner.axis).normalize();
  return {
    root,
    spinner,
    advance(seconds) { spinner.quaternion.setFromAxisAngle(axis, spinAngle(seconds)); },
  };
}

/** The wait cursor as a layer: fade 0.1 s, its own viewpoint. */
export function createWaitLayer(): Layer {
  const cursor = createWaitCursor();
  return createLayer({ name: "wait", fade: LAYER.waitFade, viewpoint: WAIT_VIEWPOINT, content: cursor.root, tick: cursor.advance });
}
