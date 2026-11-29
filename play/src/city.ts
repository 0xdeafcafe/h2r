// The home screen's backdrop: Amsterdam at night, flown through on a track.
//
// Three layers, drawn in this order:
//   1. the water (./water.ts: BGT, CC0), which is in the bundle, so the
//      canal ring is on screen in the first frame, before any tile;
//   2. the quays: the water's outline, with a lamp every 26 m;
//   3. the buildings, streamed as OGC 3D Tiles from Kadaster's 3D
//      Basisvoorziening on PDOK (CC BY 4.0; credited on the screen,
//      Home.tsx), coarse first and fading in as they arrive.
//
// The camera follows ./track.ts. Loaded lazily, so three.js is never in the
// first paint (docs/runtime/web-play.md, "The backdrop").

import * as THREE from "three";
import { TilesRenderer } from "3d-tiles-renderer";
import { GLTFExtensionsPlugin, ReorientationPlugin, TilesFadePlugin } from "3d-tiles-renderer/plugins";
import { DRACOLoader } from "three/addons/loaders/DRACOLoader.js";
import { MeshoptDecoder } from "three/addons/libs/meshopt_decoder.module.js";
import { buildTrack, ORIGIN, type Point } from "./track";
import { WATER } from "./water";

export const TILESET = "https://api.pdok.nl/kadaster/3d-basisvoorziening/ogc/v1_0/collections/gebouwen/3dtiles/tileset.json";

const DEG = Math.PI / 180;
/** The ellipsoid height of street level at Dam Square (NAP is about 43 m above WGS 84 here). */
const STREET = 44;
/** The night sky, and the haze everything fades to. `.land` in styles.css paints the same colour under the canvas. */
const SKY = "#344d99";
/** Screen-space error, in pixels, for the first tiles and once they are in. */
const ERROR_FIRST = 40;
const ERROR = { strong: 20, weak: 30 };
/** Seconds the scout camera runs ahead of the real one, loading what comes next. */
const SCOUT = 7;

export interface City {
  /** Stops drawing and frees the GPU memory. */
  stop(): void;
  /** Something covers the backdrop (the disc report): crawl, and draw a third of the frames. */
  cover(on: boolean): void;
}

export interface CityEvents {
  /** The first frame is drawn: the water is on screen. */
  ready?: () => void;
  /** The camera is over a new place on the track, by name. */
  place?: (name: string) => void;
}

/** A track point in the scene: ReorientationPlugin puts +X west, +Y up and +Z north. */
function place(p: Point, out: THREE.Vector3): THREE.Vector3 {
  return out.set(-p.e, p.h, p.n);
}

/** Phones and small laptops get fewer pixels, coarser tiles and a smaller cache. */
function isWeak(): boolean {
  const memory = (navigator as Navigator & { deviceMemory?: number }).deviceMemory ?? 8;
  return matchMedia("(pointer: coarse)").matches || (navigator.hardwareConcurrency ?? 8) <= 4 || memory <= 4;
}

/** One ring of ./water.ts as scene points: x is west, so east is negated. */
function ring(text: string): THREE.Vector2[] {
  const out: THREE.Vector2[] = [];
  let e = 0, n = 0;
  for (const step of text.split(" ")) {
    const [de, dn] = step.split(",");
    e += Number(de);
    n += Number(dn);
    // A shape lies in XY; turned flat (rotateX below) its -Y becomes +Z, north.
    out.push(new THREE.Vector2(-e, -n));
  }
  return out;
}

/** Metres between two quay lamps. */
const LAMP_GAP = 26;

/** A bank's two ends in the scene: x and z of each. */
type Edge = readonly [number, number, number, number];

/**
 * The water as one flat mesh, its banks as line segments, and a lamp every
 * `LAMP_GAP` metres along them. BGT cuts a canal into pieces; an edge two
 * pieces share is a seam in open water, not a bank, so it gets no line.
 */
function waterLayers(): { water: THREE.BufferGeometry; quays: THREE.BufferGeometry; lamps: THREE.BufferGeometry } {
  const shapes: THREE.Shape[] = [];
  const edges = new Map<string, Edge | null>();
  for (const rings of WATER) {
    const [outer, ...holes] = rings.map(ring);
    if (!outer) continue;
    const shape = new THREE.Shape(outer);
    for (const hole of holes) shape.holes.push(new THREE.Path(hole));
    shapes.push(shape);
    for (const r of [outer, ...holes]) {
      for (let i = 0; i < r.length; i++) {
        const a = r[i]!, b = r[(i + 1) % r.length]!;
        const forward = a.x < b.x || (a.x === b.x && a.y < b.y);
        const key = forward ? `${a.x},${a.y},${b.x},${b.y}` : `${b.x},${b.y},${a.x},${a.y}`;
        edges.set(key, edges.has(key) ? null : [a.x, -a.y, b.x, -b.y]);
      }
    }
  }
  const lines: number[] = [];
  const posts: number[] = [];
  let walked = 0;
  for (const edge of edges.values()) {
    if (!edge) continue;
    const [ax, az, bx, bz] = edge;
    lines.push(ax, 0, az, bx, 0, bz);
    const length = Math.hypot(bx - ax, bz - az);
    for (let d = LAMP_GAP - walked; d < length; d += LAMP_GAP) posts.push(ax + ((bx - ax) * d) / length, 4, az + ((bz - az) * d) / length);
    walked = (walked + length) % LAMP_GAP;
  }
  const points = (xyz: number[]) => new THREE.BufferGeometry().setAttribute("position", new THREE.Float32BufferAttribute(xyz, 3));
  return { water: new THREE.ShapeGeometry(shapes).rotateX(-Math.PI / 2), quays: points(lines), lamps: points(posts) };
}

/** Distance fog with denser, uneven mist over the canals and rooftops. */
function atmosphere(shader: { vertexShader: string; fragmentShader: string }): void {
  shader.vertexShader = shader.vertexShader
    .replace("#include <common>", "#include <common>\nvarying vec3 vWorld;")
    .replace("#include <begin_vertex>", "#include <begin_vertex>\nvWorld = (modelMatrix * vec4(transformed, 1.0)).xyz;");
  shader.fragmentShader = shader.fragmentShader
    .replace("#include <common>", "#include <common>\nvarying vec3 vWorld;")
    .replace("#include <fog_fragment>", `
      #ifdef USE_FOG
        float depth = length(cameraPosition - vWorld);
        vec3 bank = mix(vWorld, cameraPosition, 0.25);
        float ripples = sin(bank.x * 0.013 + bank.z * 0.004)
          * cos(bank.z * 0.009 - bank.x * 0.006);
        float cloud = 0.5 + 0.5 * sin(bank.z * 0.018 + ripples * 1.9);
        float groundMist = exp(-max(vWorld.y, 0.0) / 38.0);
        float damp = depth * fogDensity;
        float haze = 1.0 - exp(-damp * damp - damp * groundMist * (0.12 + 0.55 * cloud));
        vec3 air = mix(fogColor, vec3(0.33, 0.40, 0.76),
          0.46 * groundMist * cloud * (1.0 - smoothstep(250.0, 1500.0, depth)));
        gl_FragColor.rgb = mix(gl_FragColor.rgb, air, haze);
      #endif
    `);
}

/**
 * Adds lit windows to a building material. The tiles have no texture
 * coordinates, so the windows are a grid in world space on every wall,
 * with a few cells lit; far away, where a window is smaller than a pixel,
 * they blend into a faint glow instead of shimmering.
 */
function windows(shader: { vertexShader: string; fragmentShader: string }): void {
  atmosphere(shader);
  shader.fragmentShader = shader.fragmentShader
    .replace(
      "#include <emissivemap_fragment>",
      `#include <emissivemap_fragment>
      {
        // The flat-shaded normal is in view space; viewMatrix on the right turns it back to world space.
        vec3 face = normalize((vec4(normal, 0.0) * viewMatrix).xyz);
        float wall = 1.0 - smoothstep(0.2, 0.45, abs(face.y));
        vec2 run = normalize(vec2(-face.z, face.x) + 1e-5);
        vec2 uv = vec2(dot(vWorld.xz, run) / 3.1, vWorld.y / 3.4);
        vec2 cell = floor(uv);
        vec2 f = fract(uv);
        float pane = step(0.22, f.x) * step(f.x, 0.78) * step(0.28, f.y) * step(f.y, 0.8);
        float pick = fract(sin(dot(cell, vec2(127.1, 311.7))) * 43758.5453);
        float lit = step(0.84, pick) * (0.55 + 0.45 * fract(pick * 57.0));
        float near = 1.0 - smoothstep(0.35, 1.1, max(fwidth(uv.x), fwidth(uv.y)));
        float low = smoothstep(2.0, 5.0, vWorld.y);
        totalEmissiveRadiance += vec3(0.30, 0.39, 0.68) * wall * low * mix(0.018, pane * lit * 0.48, near);
        // Walls darken toward the street, so the roofs carry the skyline.
        diffuseColor.rgb *= mix(0.5, 1.0, smoothstep(0.0, 26.0, vWorld.y));
      }`,
    );
}

/** Water lightens toward the horizon, where it mirrors the sky's glow, and carries a faint swell up close. */
function sheen(shader: { vertexShader: string; fragmentShader: string }): void {
  atmosphere(shader);
  shader.fragmentShader = shader.fragmentShader
    .replace(
      "#include <color_fragment>",
      `#include <color_fragment>
      {
        vec3 toEye = normalize(cameraPosition - vWorld);
        float graze = pow(1.0 - clamp(toEye.y, 0.0, 1.0), 4.0);
        float swell = sin(vWorld.x * 0.9 + sin(vWorld.z * 0.35) * 2.0) * sin(vWorld.z * 0.7 + sin(vWorld.x * 0.3) * 2.0);
        diffuseColor.rgb = mix(diffuseColor.rgb, vec3(0.23, 0.29, 0.66), graze * 0.85) * (1.0 + 0.07 * swell * (1.0 - graze));
      }`,
    );
}

/**
 * Each tile gets its own material: the fade plugin fades per material.
 * Both sides are drawn, because the tiles do not wind every wall the same
 * way, and a city with half its walls culled looks melted.
 */
function stone(): THREE.MeshLambertMaterial {
  const m = new THREE.MeshLambertMaterial({ color: "#414a91", flatShading: true, side: THREE.DoubleSide });
  m.onBeforeCompile = windows;
  return m;
}

export function startCity(canvas: HTMLCanvasElement, events: CityEvents = {}): City {
  const weak = isWeak();
  const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: !weak, powerPreference: "high-performance" });
  renderer.outputColorSpace = THREE.SRGBColorSpace;
  let ratio = Math.min(window.devicePixelRatio, weak ? 1.25 : 1.75);

  const scene = new THREE.Scene();
  const sky = new THREE.Color(SKY);
  scene.background = sky;
  scene.fog = new THREE.FogExp2(sky, 0.0011);

  const camera = new THREE.PerspectiveCamera(50, 1, 4, weak ? 2600 : 3600);
  const scout = camera.clone();
  scene.add(new THREE.HemisphereLight("#7b8ff1", "#101334", 1.1));
  const moon = new THREE.DirectionalLight("#a8b1ff", 1.7);
  moon.position.set(500, 700, -600);
  scene.add(moon);

  // The ground is painted, not depth-tested: land, then water, then the
  // buildings over both. Nothing lies under the ground, so there is no
  // z-fighting to resolve at any distance.
  const flat = { depthWrite: false, depthTest: false };
  const ground = new THREE.MeshBasicMaterial({ color: "#141c46", ...flat });
  ground.onBeforeCompile = atmosphere;
  const land = new THREE.Mesh(new THREE.PlaneGeometry(40000, 40000).rotateX(-Math.PI / 2), ground);
  land.renderOrder = -3;
  const layers = waterLayers();
  const wet = new THREE.MeshBasicMaterial({ color: "#354aa0", ...flat });
  wet.onBeforeCompile = sheen;
  const water = new THREE.Mesh(layers.water, wet);
  water.renderOrder = -2;
  // The quays and their lamps are see-through, so three.js draws them after
  // the buildings; they test depth, and a building in front hides them.
  // The lamps keep their size in pixels: far off they run together into
  // the lit line of a canal.
  const quays = new THREE.LineSegments(layers.quays, new THREE.LineBasicMaterial({ color: "#8299e6", transparent: true, opacity: 0.23, depthWrite: false }));
  const lampLight = new THREE.PointsMaterial({ color: "#b5c5fa", size: 1.8, sizeAttenuation: false, transparent: true, opacity: 0.62, depthWrite: false });
  const lamps = new THREE.Points(layers.lamps, lampLight);
  scene.add(land, water, quays, lamps);

  const tiles = new TilesRenderer(TILESET);
  const draco = new DRACOLoader().setDecoderPath("https://www.gstatic.com/draco/versioned/decoders/1.5.7/");
  tiles.registerPlugin(new GLTFExtensionsPlugin({ dracoLoader: draco, meshoptDecoder: MeshoptDecoder }));
  // Dam Square's street at the origin, up along +Y.
  tiles.registerPlugin(new ReorientationPlugin({ lat: ORIGIN.lat * DEG, lon: ORIGIN.lon * DEG, height: STREET, recenter: true }));
  // The event map's types differ between releases; the payload is { scene }.
  const listen = tiles as unknown as { addEventListener(type: string, listener: (e: { scene: THREE.Object3D }) => void): void };
  // Before the fade plugin, which listens for the same event and wraps the
  // materials it finds: it has to find ours.
  let models = 0;
  listen.addEventListener("load-model", (e) => {
    models++;
    e.scene.traverse((o) => {
      const mesh = o as THREE.Mesh;
      if (!mesh.isMesh) return;
      const old = mesh.material;
      for (const m of Array.isArray(old) ? old : [old]) m.dispose();
      mesh.material = stone();
    });
  });
  tiles.registerPlugin(new TilesFadePlugin({ fadeDuration: 700, fadeRootTiles: true, maximumFadeOutTiles: 30 }));
  tiles.errorTarget = ERROR_FIRST;
  // A phone holds a third of what a laptop does.
  tiles.lruCache.minBytesSize = (weak ? 80 : 220) * 2 ** 20;
  tiles.lruCache.maxBytesSize = (weak ? 120 : 320) * 2 ** 20;
  tiles.lruCache.minSize = weak ? 200 : 600;
  tiles.lruCache.maxSize = weak ? 320 : 900;
  tiles.setCamera(camera);
  scene.add(tiles.group);

  // Coarse to fine: once the first, coarse tiles are all in (or have taken
  // too long), ask for the real detail and send the scout ahead.
  let fine = false;
  const refine = () => {
    if (fine) return;
    fine = true;
    tiles.errorTarget = weak ? ERROR.weak : ERROR.strong;
    if (!calm) tiles.setCamera(scout);
    resize();
  };
  // The event also fires when only the tileset's own JSON has loaded.
  listen.addEventListener("tiles-load-end", () => { if (models > 0) refine(); });
  const refineTimer = window.setTimeout(refine, 6000);

  const resize = () => {
    const w = canvas.clientWidth, h = canvas.clientHeight;
    renderer.setPixelRatio(ratio);
    renderer.setSize(w, h, false);
    camera.aspect = w / Math.max(1, h);
    camera.updateProjectionMatrix();
    scout.aspect = camera.aspect;
    scout.updateProjectionMatrix();
    tiles.setResolutionFromRenderer(camera, renderer);
    // The scout asks for half the detail: what it loads is still far away.
    if (fine && !calm) tiles.setResolution(scout, (w * ratio) / 2, (h * ratio) / 2);
  };
  const ro = new ResizeObserver(resize);
  ro.observe(canvas);
  resize();

  const track = buildTrack();
  const eye = new THREE.Vector3(), target = new THREE.Vector3();
  const aim = (cam: THREE.PerspectiveCamera, t: number, bank: boolean): string => {
    const p = track.pose(t);
    cam.position.copy(place(p, eye));
    cam.lookAt(place(p.look, target));
    // rotateZ turns the camera anticlockwise as seen from behind it, which
    // is a bank to the left.
    if (bank) cam.rotateZ(-p.roll);
    cam.updateMatrixWorld();
    return p.at;
  };

  // The track runs on its own clock, so a hidden tab or a covered screen
  // slows or stops the flight instead of skipping it ahead.
  const cruise = calm ? 0 : 1;
  let pace = cruise, wanted = cruise, covered = false;
  let t = 0, last = 0, frames = 0, raf = 0, shown = false, over = "";
  // Frame times since the last check, to drop resolution on a slow GPU.
  let slow = 0, counted = 0;

  const frame = (now: number) => {
    raf = requestAnimationFrame(frame);
    const dt = last ? Math.min(0.1, (now - last) / 1000) : 0;
    last = now;
    pace += (wanted - pace) * Math.min(1, dt * 2.5);
    t += dt * pace;
    if (covered && frames++ % 3) return;

    const at = aim(camera, t, true);
    if (fine && !calm) aim(scout, t + SCOUT * Math.max(pace, 0.2), false);
    tiles.update();
    renderer.render(scene, camera);

    if (!shown) { shown = true; events.ready?.(); }
    if (at !== over) { over = at; events.place?.(at); }

    // Half the frames of the last two seconds over 24 ms: fewer pixels,
    // then coarser tiles. It only ever steps down.
    if (!covered && dt > 0) {
      counted++;
      if (dt > 0.024) slow++;
      if (counted >= 120) {
        if (slow > 60) {
          if (ratio > 0.8) { ratio = Math.max(0.75, ratio * 0.8); resize(); }
          else if (fine && tiles.errorTarget < 26) tiles.errorTarget += 4;
        }
        slow = counted = 0;
      }
    }
  };

  // A hidden tab draws nothing and loads nothing.
  const visible = () => {
    cancelAnimationFrame(raf);
    last = 0;
    slow = counted = 0;
    if (!document.hidden) raf = requestAnimationFrame(frame);
  };
  document.addEventListener("visibilitychange", visible);
  visible();

  return {
    cover(on) {
      covered = on;
      wanted = on ? 0.1 * cruise : cruise;
      slow = counted = 0;
    },
    stop() {
      cancelAnimationFrame(raf);
      window.clearTimeout(refineTimer);
      document.removeEventListener("visibilitychange", visible);
      ro.disconnect();
      tiles.dispose();
      draco.dispose();
      layers.water.dispose();
      layers.quays.dispose();
      layers.lamps.dispose();
      land.geometry.dispose();
      land.material.dispose();
      wet.dispose();
      quays.material.dispose();
      lampLight.dispose();
      renderer.dispose();
    },
  };
}
