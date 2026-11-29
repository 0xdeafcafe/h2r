// The landing screen's backdrop: Amsterdam's real buildings, streamed as
// OGC 3D Tiles from Kadaster's 3D Basisvoorziening on PDOK (CC BY 4.0;
// the attribution is on the screen, Landing.tsx). The camera drifts in a
// slow, low circle over the canal belt at night. Loaded lazily, so three.js is
// never in the first paint.

import * as THREE from "three";
import { TilesRenderer } from "3d-tiles-renderer";
import { GLTFExtensionsPlugin, ReorientationPlugin } from "3d-tiles-renderer/plugins";
import { DRACOLoader } from "three/addons/loaders/DRACOLoader.js";
import { MeshoptDecoder } from "three/addons/libs/meshopt_decoder.module.js";

export const TILESET = "https://api.pdok.nl/kadaster/3d-basisvoorziening/ogc/v1_0/collections/gebouwen/3dtiles/tileset.json";

/** Dam Square, the centre of the drift. */
const CENTRE = { lat: 52.3731, lon: 4.8926 };
const DEG = Math.PI / 180;

/** Where the camera is at `t` seconds: a low, slow 900 m circle, 140 m up, one lap in 10 minutes. */
export function orbit(t: number): { x: number; y: number; z: number } {
  const a = (t / 600) * Math.PI * 2;
  return { x: Math.cos(a) * 900, y: 140 + Math.sin(a * 3) * 12, z: Math.sin(a) * 900 };
}

export function startCity(canvas: HTMLCanvasElement): () => void {
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: true, powerPreference: "high-performance" });
  renderer.setPixelRatio(Math.min(window.devicePixelRatio, 1.75));
  renderer.toneMapping = THREE.ACESFilmicToneMapping;
  renderer.outputColorSpace = THREE.SRGBColorSpace;

  const scene = new THREE.Scene();
  // Night navy: the city reads almost as a silhouette in heavy haze.
  const sky = new THREE.Color("#0e1b36");
  scene.background = sky;
  scene.fog = new THREE.FogExp2(sky, 0.0013);

  const camera = new THREE.PerspectiveCamera(42, 1, 5, 12000);
  scene.add(new THREE.HemisphereLight("#6f8fd0", "#050a18", 0.9));
  const moon = new THREE.DirectionalLight("#9db8ff", 0.8);
  moon.position.set(-900, 600, -400);
  scene.add(moon);

  // One material for every building: the tiles carry no colour worth
  // keeping, and a single cool tone reads as one city under the fog.
  const stone = new THREE.MeshStandardMaterial({ color: "#3a5283", roughness: 0.9, metalness: 0.05 });

  const tiles = new TilesRenderer(TILESET);
  const draco = new DRACOLoader().setDecoderPath("https://www.gstatic.com/draco/versioned/decoders/1.5.7/");
  tiles.registerPlugin(new GLTFExtensionsPlugin({ dracoLoader: draco, meshoptDecoder: MeshoptDecoder }));
  // Dam Square at the origin, up along +Y.
  tiles.registerPlugin(new ReorientationPlugin({ lat: CENTRE.lat * DEG, lon: CENTRE.lon * DEG, height: 0, recenter: true }));
  tiles.errorTarget = 10;
  // The event map's types differ between releases; the payload is { scene }.
  (tiles as unknown as { addEventListener(t: string, f: (e: { scene: THREE.Object3D }) => void): void }).addEventListener("load-model", (e) => {
    e.scene.traverse((o) => { if ((o as THREE.Mesh).isMesh) (o as THREE.Mesh).material = stone; });
  });
  tiles.setCamera(camera);
  scene.add(tiles.group);

  // Water: a dark plane just under street level, catching the sky.
  const water = new THREE.Mesh(
    new THREE.PlaneGeometry(30000, 30000),
    new THREE.MeshStandardMaterial({ color: "#0b1626", roughness: 0.25, metalness: 0.6 }),
  );
  water.rotation.x = -Math.PI / 2;
  water.position.y = -1;
  scene.add(water);

  const resize = () => {
    const w = canvas.clientWidth, h = canvas.clientHeight;
    renderer.setSize(w, h, false);
    camera.aspect = w / Math.max(1, h);
    camera.updateProjectionMatrix();
    tiles.setResolutionFromRenderer(camera, renderer);
  };
  const ro = new ResizeObserver(resize);
  ro.observe(canvas);
  resize();

  const start = performance.now();
  let raf = 0;
  const frame = () => {
    raf = requestAnimationFrame(frame);
    const p = orbit((performance.now() - start) / 1000);
    camera.position.set(p.x, p.y, p.z);
    camera.lookAt(0, 30, 0);
    camera.updateMatrixWorld();
    tiles.update();
    renderer.render(scene, camera);
  };
  raf = requestAnimationFrame(frame);

  return () => {
    cancelAnimationFrame(raf);
    ro.disconnect();
    tiles.dispose();
    draco.dispose();
    renderer.dispose();
  };
}
