// The original Xbox dashboard as a three.js scene (docs/live/web/xdash.md).
// Scene units, poses and colours are the retail scene's (THIRD_PARTIES.md);
// every mesh and shader is this project's own.

import * as THREE from "three";
import { createPost } from "./post";
import { createMainMenu } from "./menu";
import { createWall } from "./wall";

export interface Xdash {
  render(seconds: number): void;
  /** Up (-1) or down (+1) the main menu; false when it can't move. */
  move(by: -1 | 1): boolean;
  /** The A button on the main menu. */
  press(): void;
  /** Fly the main menu in, as after boot. */
  attract(): void;
  resize(width: number, height: number): void;
  readonly camera: THREE.PerspectiveCamera;
  readonly scene: THREE.Scene;
  dispose(): void;
}

/** A viewpoint: position, orientation as axis and angle (radians), and the
 * vertical field of view (radians). */
export interface Viewpoint {
  position: readonly [number, number, number];
  orientation: readonly [number, number, number, number];
  fov: number;
}

/** The main menu's viewpoint. */
export const MAIN_MENU: Viewpoint = {
  position: [11.18, -32.3, 174.3],
  orientation: [-0.1774, -0.9835, -0.03625, -0.04544],
  fov: 1.3,
};

/** The camera's drift (Theseus, Camera.md): yaw sin(t/4 * PI/2) and pitch
 * sin(t/4 * PI), each at most this many degrees. */
export const WOBBLE = 1;

/** The projection's aspect: the dashboard fixes it at 1.5 whatever the
 * screen's shape (Theseus, SceneGroups.md). */
export const ASPECT = 1.5;

export function pose(camera: THREE.PerspectiveCamera, at: Viewpoint, into: THREE.Quaternion): void {
  camera.position.set(...at.position);
  const [x, y, z, angle] = at.orientation;
  into.setFromAxisAngle(new THREE.Vector3(x, y, z).normalize(), angle);
  camera.fov = THREE.MathUtils.radToDeg(at.fov);
  camera.updateProjectionMatrix();
}

export function createXdash(canvas: HTMLCanvasElement): Xdash {
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: true });
  renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
  renderer.setClearColor(0x000000);
  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(60, ASPECT, 0.1, 1000);
  const rest = new THREE.Quaternion();
  pose(camera, MAIN_MENU, rest);
  const drift = new THREE.Euler();
  const wobble = new THREE.Quaternion();
  const wall = createWall();
  scene.add(wall.group);
  const menu = createMainMenu(2);
  scene.add(menu.group);
  const post = createPost();
  let now = 0;
  return {
    camera,
    scene,
    move: (by) => menu.move(now, by),
    press: () => menu.press(now),
    attract: () => menu.attract(now),
    render(seconds) {
      now = seconds;
      wall.advance(seconds);
      menu.advance(seconds);
      const t = seconds * 0.25;
      const deg = THREE.MathUtils.degToRad(WOBBLE);
      drift.set(Math.sin(t * Math.PI) * deg, Math.sin((t * Math.PI) / 2) * deg, 0, "YXZ");
      camera.quaternion.copy(rest).multiply(wobble.setFromEuler(drift));
      renderer.setRenderTarget(post.target);
      renderer.clear();
      renderer.render(scene, camera);
      post.present(renderer);
    },
    resize(w, h) {
      renderer.setSize(w, h, false);
      const size = renderer.getDrawingBufferSize(new THREE.Vector2());
      post.resize(size.x, size.y);
    },
    dispose() { post.dispose(); renderer.dispose(); },
  };
}
