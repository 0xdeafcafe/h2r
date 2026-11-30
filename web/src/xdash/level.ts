// Levels and the move between them (docs/live/web/xdash/engine.md, "Levels"): the
// retail engine's CLevel, as Theseus documents it (SceneGroups.md, "CLevel";
// camera.cpp, CCamera::Set and Advance). Every level sits in one world at its
// own place, with its own viewpoint and shell. Going to a level binds its
// viewpoint, which flies the camera there over a second, straight (a lerp of
// the position, a slerp of the turn), easing out where the retail keeps a
// constant rate (`settle`); the field of view is the new viewpoint's at once.
// Over the same second the level being left fades out and the new one fades
// in, each by `(end - now) / 0.75` clamped to 0..1, so the old one holds for
// the first quarter second and the new one shows from then. Input waits for the arrival.

import * as THREE from "three";
import { pose, type Viewpoint } from "./scene";

/** The retail numbers of a level change. */
export const LEVEL_MOVE = {
  /** CLevel::Activate sets the end time to now + 1.0. */
  seconds: 1,
  /** CLevel::Render: t = (end - now) * 1.3333334, that is / 0.75. */
  fade: 0.75,
  /** A viewpoint bound with jump false moves the camera over 1.0 s (Viewpoint::Bind). */
  camera: 1,
} as const;

/** The camera's flight from 0 to 1 over its second: not the retail
 * straight rate but an ease out, `1 - (1 - t)^3`. A level's shell is a few
 * units across at the end of a flight hundreds long, so at the retail rate it
 * grows from a dot to the whole picture in the last few frames; easing out,
 * the camera crosses the empty space between the two fast and slows as it
 * nears, and the shell opens over the last quarter second. */
export function settle(t: number): number {
  const u = 1 - Math.min(1, Math.max(0, t));
  return 1 - u * u * u;
}

/** A level: its group (shell and children), its viewpoint, and the effect
 * alpha every one of its materials is multiplied by. */
export interface Level {
  readonly name: string;
  readonly group: THREE.Object3D;
  readonly viewpoint: Viewpoint;
  /** The level's effect alpha, shared by its materials (`levelAlpha`). */
  readonly alpha: THREE.IUniform<number>;
}

/** Give every shader material under `root` the level's effect alpha: a
 * `levelAlpha` uniform multiplied into the fragment's alpha. Safe to call
 * again on a group that grew; each material is patched once. */
export function fadeWithLevel(root: THREE.Object3D, alpha: THREE.IUniform<number>): void {
  root.traverse((o) => {
    const mesh = o as THREE.Mesh;
    if (!mesh.isMesh) return;
    const list = Array.isArray(mesh.material) ? mesh.material : [mesh.material];
    for (const m of list) patch(m, alpha);
  });
}

/** Patch one material for the level's alpha (see fadeWithLevel). */
export function patch(m: THREE.Material, alpha: THREE.IUniform<number>): void {
  const s = m as THREE.ShaderMaterial;
  if (!s.isShaderMaterial) return;
  if (s.uniforms.levelAlpha) { s.uniforms.levelAlpha = alpha; return; }
  s.uniforms.levelAlpha = alpha;
  const src = s.fragmentShader;
  const end = src.lastIndexOf("}");
  s.fragmentShader = `uniform float levelAlpha;\n${src.slice(0, end)}  gl_FragColor.a *= levelAlpha;\n${src.slice(end)}`;
  s.needsUpdate = true;
}

/** The camera's flight: from where it was to the bound viewpoint. */
interface Flight { from: THREE.Vector3; fromQ: THREE.Quaternion; to: THREE.Vector3; toQ: THREE.Quaternion; start: number }

export interface Levels {
  /** The level now current (the one arrived at, or being gone to). */
  readonly current: Level;
  /** Whether a change is under way (input waits until it ends). */
  readonly moving: boolean;
  /** The camera's resting pose (before the drift): position and turn. */
  readonly eye: { position: THREE.Vector3; quaternion: THREE.Quaternion };
  /** Another level, hidden until gone to. */
  add(level: Level): void;
  /** CLevel::GoTo: fade to `level` and fly to its viewpoint. */
  goTo(level: Level, now: number): void;
  /** CLevel::GoBackTo: the same move, back. With a Viewpoint path (all of
   * ours) it is GoTo's move: the camera flies to this level's viewpoint. */
  goBackTo(level: Level, now: number): void;
  /** Run the fades and the camera to the clock; calls `onArrive` once a move ends. */
  advance(now: number): void;
  /** Called with the level once a move ends (CLevel's OnArrival). */
  onArrive: ((level: Level) => void) | null;
}

/** The levels of one scene, `first` current and shown, the rest hidden.
 * Sets the camera's field of view; the caller turns it (with the drift). */
export function createLevels(camera: THREE.PerspectiveCamera, first: Level, others: Level[] = []): Levels {
  const all = [first, ...others];
  let current = first;
  let leaving: Level | null = null;
  let end = 0;
  let flight: Flight | null = null;
  const eye = { position: new THREE.Vector3(), quaternion: new THREE.Quaternion() };
  pose(camera, first.viewpoint, eye.quaternion);
  eye.position.copy(camera.position);
  for (const l of all) {
    l.alpha.value = l === first ? 1 : 0;
    l.group.visible = l === first;
  }
  const api: Levels = {
    get current() { return current; },
    get moving() { return end > 0; },
    eye,
    onArrive: null,
    add(level) {
      all.push(level);
      level.alpha.value = 0;
      level.group.visible = false;
    },
    goTo(level, now) {
      if (level === current) return;
      // Activate: a move still under way is cut short.
      if (leaving) { leaving.group.visible = false; leaving.alpha.value = 0; }
      leaving = current;
      current = level;
      end = now + LEVEL_MOVE.seconds;
      level.group.visible = true;
      // Bind the viewpoint: the camera's Set over a second, from where it is.
      const to = new THREE.Vector3(...level.viewpoint.position);
      const [x, y, z, angle] = level.viewpoint.orientation;
      const toQ = new THREE.Quaternion().setFromAxisAngle(new THREE.Vector3(x, y, z).normalize(), angle);
      flight = { from: eye.position.clone(), fromQ: eye.quaternion.clone(), to, toQ, start: now };
      camera.fov = THREE.MathUtils.radToDeg(level.viewpoint.fov);
      camera.updateProjectionMatrix();
    },
    goBackTo(level, now) { api.goTo(level, now); },
    advance(now) {
      if (flight) {
        const t = Math.min(1, Math.max(0, (now - flight.start) / LEVEL_MOVE.camera));
        const f = settle(t);
        eye.position.lerpVectors(flight.from, flight.to, f);
        eye.quaternion.slerpQuaternions(flight.fromQ, flight.toQ, f);
        if (t >= 1) flight = null;
      }
      if (end > 0) {
        const t = Math.min(1, Math.max(0, (end - now) / LEVEL_MOVE.fade));
        current.alpha.value = 1 - t;
        if (leaving) leaving.alpha.value = t;
        if (now >= end) {
          end = 0;
          current.alpha.value = 1;
          if (leaving) { leaving.group.visible = false; leaving.alpha.value = 0; }
          leaving = null;
          api.onArrive?.(current);
        }
      }
    },
  };
  return api;
}
