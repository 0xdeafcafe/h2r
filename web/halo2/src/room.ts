// The home screen's backdrop and its menu: a living room around 2002 by
// lamplight, a CRT on a walnut bench, an Xbox beside it, a beige PC humming
// on a desk in the corner. The room is modelled and
// its light baked in Blender (web/halo2/scripts/room.py); this file loads it,
// plays the console's boot animation on the tube as the page loads, puts the
// dashboard there after it, and moves the tray, the lights and the camera to
// follow what the page is doing. See docs/runtime/web-room.md.

import * as THREE from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { KTX2Loader } from "three/addons/loaders/KTX2Loader.js";
import { MeshoptDecoder } from "three/addons/libs/meshopt_decoder.module.js";
import layout from "./roomLayout.json";
import { createDashboard } from "./dashboard";
import { createTube } from "./crt";
import { createPost, type Post } from "./roomPost";
import { roomToneMapping } from "./roomGrade";
import { createRoomSound, type RoomSound } from "./crtAudio";
import { siteUrl } from "./siteBlobs";
import { GLOW_LAYER, HIT_LAYER, HOVER, createGlow, createTip } from "./roomHover";
import {
  ANIM, ATTENTION, IDLE, LAMP, TIERS, actFor, approach, bob, glowSet, invites, leanFor, lower, noDisc, onConsole, pickTier, restOn, ringLight, rowFor, tipFor, trayPlan, viewOf,
  type Act, type RoomState, type Target, type Tier, type Tip, type View,
} from "./roomState";

export interface Room {
  /** Stops drawing and frees the GPU memory. */
  stop(): void;
  /** Something covers the room (the disc report): draw a third of the frames. */
  cover(on: boolean): void;
  /** What the page is doing. */
  set(state: RoomState): void;
  /** The table lamp, on or off. */
  lamp(on: boolean): void;
  readonly sound: RoomSound;
  /** The dashboard's picture as it is now, as a PNG data URL (web/halo2/scripts/room-shots.mjs). */
  picture(): string;
  /** Where a thing is in the window, for pointing at it (web/halo2/scripts/room-shots.mjs). */
  where(target: Target): { x: number; y: number } | null;
}

export interface RoomEvents {
  /** The live room can replace the still. */
  ready?: () => void;
  /** The room could not be drawn; the still stays. */
  failed?: () => void;
  /** A row of the dashboard was clicked. */
  pick?: (row: number) => void;
  /** The pointer is over a row of the dashboard. */
  hover?: (row: number) => void;
  /** Something in the room was clicked. */
  act?: (act: Exclude<Act, null>) => void;
}

type Triple = [number, number, number];
interface Pose { fov: number; pos: Triple; at: Triple }
const vec = (t: number[]) => new THREE.Vector3(t[0], t[1], t[2]);

/** The room at the console's place, turned as it is. */
function consolePlace(): THREE.Matrix4 {
  const { at, turn } = layout.xbox;
  return new THREE.Matrix4().makeRotationY(turn).setPosition(at[0]!, at[1]!, at[2]!);
}

/** A baked surface with no shine: the room's own light plus the TV's. */
function flatBaked(own: THREE.Texture, tv: THREE.Texture | null, tvLight: { value: THREE.Color }): THREE.ShaderMaterial {
  return new THREE.ShaderMaterial({
    uniforms: { own: { value: own }, tv: { value: tv }, tvLight, range: { value: layout.lightmap.range } },
    defines: tv ? { TV: 1 } : {},
    vertexShader: /* glsl */ `varying vec2 vUv; void main() { vUv = uv; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`,
    fragmentShader: /* glsl */ `
      uniform sampler2D own; uniform sampler2D tv; uniform vec3 tvLight; uniform float range; varying vec2 vUv;
      void main() {
        vec3 c = texture2D(own, vUv).rgb * range;
        #ifdef TV
          c += texture2D(tv, vUv).rgb * tvLight;
        #endif
        gl_FragColor = vec4(c, 1.0);
        #include <tonemapping_fragment>
        #include <colorspace_fragment>
      }`,
  });
}

/** A baked surface that also mirrors the room a little: the same light as its
 * emission, black beneath it, so only its gloss answers the lights and the environment. */
function glossBaked(from: THREE.MeshStandardMaterial, tvLight: { value: THREE.Color }): THREE.MeshStandardMaterial {
  from.color.set(0x000000);
  from.emissive.set(0xffffff);
  from.emissiveIntensity = layout.lightmap.range;
  from.envMapIntensity = layout.lightmap.range;
  from.onBeforeCompile = (shader) => {
    shader.uniforms.tvLight = tvLight;
    shader.fragmentShader = shader.fragmentShader
      .replace("#include <common>", "#include <common>\nuniform vec3 tvLight;")
      .replace("#include <emissivemap_fragment>", `#include <emissivemap_fragment>
        #ifdef USE_MAP
          totalEmissiveRadiance += sampledDiffuseColor.rgb * tvLight;
        #endif`);
  };
  return from;
}

/** A game disc: a thin ring with a rainbow in its silver. */
/** The disc's printed face while the cover loads: a green print with
 * "HALO 2" across it and a thin ring, so it reads as the game's disc from the
 * sofa. RingGeometry's UVs are planar, so the circle drawn here lands on the
 * disc as it is. */
function discLabel(): THREE.CanvasTexture {
  const n = 512, c = document.createElement("canvas");
  c.width = c.height = n;
  const g = c.getContext("2d")!;
  const mid = n / 2;
  const print = g.createRadialGradient(mid, mid, n * 0.08, mid, mid, n / 2);
  print.addColorStop(0, "#d7e8c2");
  print.addColorStop(0.35, "#6fae2c");
  print.addColorStop(1, "#2b5a12");
  g.fillStyle = print;
  g.beginPath(); g.arc(mid, mid, n / 2, 0, Math.PI * 2); g.fill();
  g.strokeStyle = "#f2f6e8"; g.lineWidth = n * 0.012;
  g.beginPath(); g.ellipse(mid, mid * 0.98, n * 0.36, n * 0.12, -0.35, Math.PI * 1.05, Math.PI * 1.95); g.stroke();
  g.fillStyle = "#ffffff";
  g.font = `700 ${Math.round(n * 0.13)}px Michroma, "Arial Black", sans-serif`;
  g.textAlign = "center"; g.textBaseline = "middle";
  g.shadowColor = "#0a1a04"; g.shadowBlur = n * 0.01;
  g.fillText("HALO 2", mid, mid * 1.42);
  g.font = `600 ${Math.round(n * 0.035)}px Michroma, sans-serif`;
  g.fillText("GAME DISC", mid, mid * 1.62);
  const t = new THREE.CanvasTexture(c);
  t.colorSpace = THREE.SRGBColorSpace;
  t.anisotropy = 4;
  return t;
}

function gameDisc(): THREE.Mesh {
  const disc = new THREE.Mesh(
    new THREE.RingGeometry(0.0075, 0.06, 64).rotateX(-Math.PI / 2),
    new THREE.MeshPhysicalMaterial({ map: discLabel(), metalness: 0.35, roughness: 0.38, iridescence: 0.4, iridescenceIOR: 1.6, emissive: 0x1d2a14, transparent: true, opacity: 1, side: THREE.DoubleSide }),
  );
  disc.position.y = DISC.rest;
  disc.visible = true;
  return disc;
}

/** The console's boot animation: the 16:9 original letterboxed to the tube's
 * 4:3 (640 x 480) when it was imported, with its own sound. */
const BOOT_ANIM = "room/xbox-boot.mp4";

/** The PC across the room (room.py's `pc` group), for where its sound comes from. */
const PC_AT = new THREE.Vector3(-1.4, 0.9, 0.36);

/** The speakers: how far across them the picture's width spans, and the
 * cosines between the camera's line and the console's at which its sound
 * starts to rise (`wide`, about 25 degrees off) and is at its fullest (`on`). */
const SPEAKERS = { width: 0.8, wide: Math.cos((25 * Math.PI) / 180), on: Math.cos((4 * Math.PI) / 180) } as const;

/** The disc's flight from its case to the tray: its height on the tray, how
 * high the path arcs, and its bob while it hangs. */
const DISC = { rest: 0.0012, arc: 0.075, bob: 0.004 } as const;

/** Every baked surface's own light, as one dial: 1 is the bake, less is the lamp switched off. */
function roomDimmer(root: THREE.Object3D, scene: THREE.Scene, key: THREE.Light): (level: number) => void {
  const dials: ((level: number) => void)[] = [];
  const seen = new Set<THREE.Material>();
  root.traverse((o) => {
    const material = (o as THREE.Mesh).material as THREE.Material | undefined;
    if (!material || seen.has(material)) return;
    seen.add(material);
    if (material instanceof THREE.ShaderMaterial && material.uniforms.range) {
      const range = material.uniforms.range, full = range.value as number;
      dials.push((level) => { range.value = full * level; });
    } else if (material instanceof THREE.MeshStandardMaterial && material.emissiveMap) {
      const glow = material.emissiveIntensity, mirror = material.envMapIntensity;
      dials.push((level) => { material.emissiveIntensity = glow * level; material.envMapIntensity = mirror * level; });
    }
  });
  const around = scene.environmentIntensity, lit = key.intensity;
  dials.push((level) => { scene.environmentIntensity = around * level; key.intensity = lit * level; });
  return (level) => { for (const dial of dials) dial(level); };
}

function machine(renderer: THREE.WebGLRenderer) {
  const nav = navigator as Navigator & { deviceMemory?: number };
  return {
    coarse: matchMedia("(pointer: coarse)").matches,
    cores: nav.hardwareConcurrency ?? 8,
    memory: nav.deviceMemory ?? 8,
    floatTargets: renderer.extensions.has("EXT_color_buffer_float") || renderer.extensions.has("EXT_color_buffer_half_float"),
  };
}

/** Starts the room on `canvas`, taking pointer input from `surface` (the page's main element). Throws without WebGL 2. */
export function startRoom(canvas: HTMLCanvasElement, surface: HTMLElement, events: RoomEvents = {}): Room {
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: true, powerPreference: "high-performance" });
  if (!renderer.capabilities.isWebGL2) { renderer.dispose(); throw new Error("WebGL 2 is not available"); }
  renderer.outputColorSpace = THREE.SRGBColorSpace;
  renderer.toneMapping = roomToneMapping();
  renderer.toneMappingExposure = 2 ** layout.exposure;
  let tier: Tier = pickTier(machine(renderer));
  const forced = new URLSearchParams(location.search).get("tier");
  if (forced === "high" || forced === "medium" || forced === "low") tier = forced;

  const scene = new THREE.Scene();
  scene.background = new THREE.Color(0x000000);
  const camera = new THREE.PerspectiveCamera(38, 1, 0.1, 30);
  const sound = createRoomSound();
  const dashboard = createDashboard(renderer, still);
  const tvLight = { value: new THREE.Color(0, 0, 0) };

  let stopped = false, live = false, covered = false;
  let state: RoomState = IDLE;
  let post: Post | undefined;
  let tube: ReturnType<typeof createTube> | undefined;
  let consoleParts: Partial<Record<"tray" | "ring" | "jewel", THREE.Mesh>> = {};
  let trayHome = 0, trayAt = 1, trayGoal = 1;
  let disc: THREE.Mesh | undefined, discAt = 0;
  let led: THREE.MeshBasicMaterial | undefined;
  // The console's boot animation, played once on the tube as the page loads
  // (ANIM in roomState.ts holds its light and its patience). The console has
  // booted — and its recorded sound starts — when it ends.
  const anim = { video: undefined as HTMLVideoElement | undefined, texture: undefined as THREE.VideoTexture | undefined, started: false, done: false };
  const animLight = new THREE.Color(...ANIM.light);
  let animTimer: ReturnType<typeof setTimeout> | undefined;
  const targets: { object: THREE.Object3D; target: Target }[] = [];
  const centres: Partial<Record<Target, THREE.Vector3>> = {};
  const disposables: { dispose(): void }[] = [dashboard];
  const glow = createGlow(renderer);
  const tip = createTip(surface);
  disposables.push(glow, tip);
  /** The meshes that light for each target. */
  const shapes = new Map<Target, THREE.Object3D[]>();
  let dimRoom: ((level: number) => void) | undefined;

  /** A click target baked into the room (web/halo2/scripts/room_art.py): never drawn, read by the pointer's ray and lit as its thing's shape. */
  function adoptHit(o: THREE.Mesh) {
    const name = o.name.slice(4);
    const target: Target = name === "tv" ? "screen" : (name as Target);
    o.layers.set(HIT_LAYER);
    targets.push({ object: o, target });
    shapes.set(target, [o]);
    if (target !== "screen") centres[target] = new THREE.Box3().setFromObject(o).getCenter(new THREE.Vector3());
    disposables.push(o.material as THREE.Material);
  }

  /** The console's parts and the case light as themselves. */
  function gatherShapes() {
    for (const { object, target } of targets) {
      if (object.name.startsWith("hit_")) continue;
      if (target === "screen" && shapes.has("screen")) continue;
      shapes.set(target, [...(shapes.get(target) ?? []), object]);
    }
  }

  // A warm key from the table lamp and the tube's own light, for the console's gloss.
  const lamp = new THREE.PointLight(0xff9448, 0.9, 0, 2);
  lamp.position.set(layout.lamp.at[0]!, layout.lamp.bulb, layout.lamp.at[2]!);
  const tubeLamp = new THREE.PointLight(0x9cff40, 0, 0, 2);
  scene.add(lamp, tubeLamp);

  const ktx2 = new KTX2Loader().setTranscoderPath(`${import.meta.env.BASE_URL}basis/`).detectSupport(renderer);
  const loader = new GLTFLoader().setMeshoptDecoder(MeshoptDecoder).setKTX2Loader(ktx2);
  disposables.push(ktx2);
  // The room's files are blobs on live.forbes.red (siteBlobs.ts).
  const env = siteUrl("room/env.webp").then((url) => new THREE.TextureLoader().loadAsync(url));
  const model = (path: string) => siteUrl(path).then((url) => loader.loadAsync(url));

  const loaded = Promise.all([model("room/room.glb"), model("room/xbox.glb"), env]).then(([room, xbox, around]) => {
    if (stopped) return;
    around.colorSpace = THREE.SRGBColorSpace;
    around.mapping = THREE.EquirectangularReflectionMapping;
    around.wrapS = THREE.RepeatWrapping;
    const pmrem = new THREE.PMREMGenerator(renderer);
    const reflections = pmrem.fromEquirectangular(around);
    pmrem.dispose();
    scene.environment = reflections.texture;
    scene.environmentIntensity = layout.lightmap.range;
    disposables.push(around, reflections);

    // The room: each baked material by its finish; the tube and the TV's lamp are ours.
    const made = new Map<THREE.Material, THREE.Material>();
    room.scene.traverse((o) => {
      if (!(o instanceof THREE.Mesh)) return;
      disposables.push(o.geometry);
      if (o.name.startsWith("hit_")) { adoptHit(o); return; }
      const from = o.material as THREE.MeshStandardMaterial;
      if (o.name === "screen" || from.name === "screen") {
        tube = createTube(dashboard.texture, around, layout.screen.gain, layout.lightmap.range, still);
        o.material = tube.material;
        targets.push({ object: o, target: "screen" });
        centres.screen = new THREE.Box3().setFromObject(o).getCenter(new THREE.Vector3());
        disposables.push(tube.material, from);
        return;
      }
      if (o.name === "tv_led" || from.name === "tv_led") {
        led = new THREE.MeshBasicMaterial({ color: 0x400000 });
        o.material = led;
        disposables.push(led, from);
        return;
      }
      if (!made.has(from)) {
        const [group, finish] = from.name.split(".");
        const gloss = finish !== "matte" && tier !== "low" && from.emissiveMap;
        const next = gloss ? glossBaked(from, tvLight) : flatBaked(from.emissiveMap!, from.map, tvLight);
        if (!gloss) disposables.push(from);
        for (const t of [from.emissiveMap, from.map]) if (t) { t.anisotropy = 4; disposables.push(t); }
        made.set(from, next);
        disposables.push(next);
        if (group === "case") targets.push({ object: o, target: "case" });
      }
      o.material = made.get(from)!;
      if (from.name.startsWith("case.")) centres.case ??= new THREE.Box3().setFromObject(o).getCenter(new THREE.Vector3());
    });
    scene.add(room.scene);
    room.scene.updateMatrixWorld(true);
    if (centres.screen) {
      const forward = new THREE.Vector3(Math.sin(layout.tv.turn), 0, Math.cos(layout.tv.turn));
      tubeLamp.position.copy(centres.screen).addScaledVector(forward, 0.3);
    }

    // The console, on the bench where the room's light was baked around it.
    const consoleRoot = xbox.scene;
    consoleRoot.applyMatrix4(consolePlace());
    consoleRoot.traverse((o) => {
      if (o instanceof THREE.Mesh) {
        disposables.push(o.geometry, o.material as THREE.Material);
        const part = o.name === "tray" || o.parent?.name === "tray" ? "tray"
          : o.name === "eject" || o.name === "ring" ? "eject"
          : o.name === "power" ? "power"
          : o.name === "jewel" ? "jewel"
          : "console";
        targets.push({ object: o, target: part });
        const map = (o.material as THREE.MeshStandardMaterial).map;
        if (map) disposables.push(map);
      }
      if (o.name === "tray" || o.name === "ring" || o.name === "jewel") consoleParts[o.name] = o as THREE.Mesh;
    });
    const tray = consoleParts.tray;
    if (tray) {
      trayHome = tray.position.z;
      disc = gameDisc();
      (consoleRoot.getObjectByName("disc_seat") ?? tray).add(disc);
      disposables.push(disc.geometry, disc.material as THREE.Material);
      coverTheDisc(disc);
      // The disc's home in the open case: on its tray, stood in the case's
      // plane as it leans on the wall (its world place and turn, kept in the
      // tray's frame so the tray can slide under the resting disc).
      homeWorld.copy(vec(layout.case.disc ?? [0, 0.1, 0.01])).applyAxisAngle(AXIS_X, -layout.case.lean).add(vec(layout.case.at));
      homeTurn.setFromAxisAngle(AXIS_X, Math.PI / 2 - layout.case.lean);
      disc.parent!.updateWorldMatrix(true, false);
      homeQ.copy(disc.parent!.getWorldQuaternion(scratchQ).invert().multiply(homeTurn));
    }
    scene.add(consoleRoot);
    centres.console = vec(layout.xbox.at).add(new THREE.Vector3(0, 0.05, 0.04));
    centres.tray = centres.eject = centres.console;
    centres.power = centres.jewel = centres.console;
    gatherShapes();
    dimRoom = roomDimmer(scene, scene, lamp);

    if (TIERS[tier].depthOfField) { post = createPost(renderer); disposables.push(post); }
    live = true;
    snap();
    resize();
    tube?.power(true);
    startAnim();
    wake();
  });
  loaded.catch((error) => {
    console.warn("Could not load the room", error);
    if (!stopped) events.failed?.();
  });

  // ---- the console's boot animation --------------------------------------
  /** The animation is over — it played, failed, or was given up on — so the
   * dashboard has the tube back and the console is on. */
  function animOver() {
    if (anim.done) return;
    anim.done = true;
    clearTimeout(animTimer);
    anim.video?.pause(); // its sound stops with its picture
    if (anim.started && tube) tube.material.uniforms.picture!.value = dashboard.texture;
    anim.texture?.dispose();
    anim.video?.remove();
    anim.video = undefined;
    anim.texture = undefined;
    sound.xbox(true);
    wake();
  }

  /** Play the animation on the tube once the room is live. Reduced motion
   * skips it: nothing moves by itself, and the console comes on at once. The
   * set's switch-on leads by ANIM.after: the warming line opens, and the
   * thump lands, before the animation plays. */
  function startAnim() {
    if (still || stopped) { animOver(); return; }
    animTimer = setTimeout(() => {
      void fetchAnim();
      animTimer = setTimeout(animOver, (ANIM.patience - ANIM.after) * 1000);
    }, ANIM.after * 1000);
  }

  function fetchAnim() {
    return siteUrl(BOOT_ANIM).then((url) => {
      if (stopped || anim.done) return;
      const video = document.createElement("video");
      video.muted = true; // until the room's sound can carry it (crtAudio, `play`)
      video.playsInline = true;
      // A texture on the TV, never a window of its own.
      video.disablePictureInPicture = true;
      video.disableRemotePlayback = true;
      video.preload = "auto";
      video.src = url;
      const go = () => {
        if (stopped || anim.done || anim.started || !tube) return;
        anim.started = true;
        anim.video = video;
        anim.texture = new THREE.VideoTexture(video);
        anim.texture.colorSpace = THREE.SRGBColorSpace;
        tube.material.uniforms.picture!.value = anim.texture;
        // Playing, it ends when the video does: the patience is for a video that never starts.
        clearTimeout(animTimer);
        animTimer = setTimeout(animOver, ((Number.isFinite(video.duration) ? video.duration : ANIM.patience) + 2) * 1000);
        void video.play().then(() => sound.play(video)).catch(animOver);
      };
      video.addEventListener("canplay", go, { once: true });
      video.addEventListener("ended", animOver, { once: true });
      video.addEventListener("error", animOver, { once: true });
      video.load();
    }).catch(animOver);
  }

  /** The disc's printed face is the game case's cover (`room/cover.webp`,
   * whatever the owner last built it as): the square of its middle, cropped
   * to the disc's circle. The drawn print shows until it loads. The cover is
   * laid over the disc's own glow as an emissive map too, so it reads in the
   * dim room and leaned in close. */
  function coverTheDisc(disc: THREE.Mesh) {
    void siteUrl("room/cover.webp")
      .then((url) => new THREE.TextureLoader().loadAsync(url))
      .then((art) => {
        if (stopped) return;
        const n = 512, c = document.createElement("canvas");
        c.width = c.height = n;
        const { width: w, height: h } = art.image as { width: number; height: number };
        const s = Math.min(w, h);
        c.getContext("2d")!.drawImage(art.image as CanvasImageSource, (w - s) / 2, (h - s) / 2, s, s, 0, 0, n, n);
        const print = new THREE.CanvasTexture(c);
        print.colorSpace = THREE.SRGBColorSpace;
        print.anisotropy = 8;
        disposables.push(print);
        const material = disc.material as THREE.MeshPhysicalMaterial;
        material.map?.dispose();
        material.map = print;
        material.emissiveMap = print;
        material.emissive.setScalar(0.42);
        material.needsUpdate = true;
      })
      .catch(() => {});
  }

  // ---- the camera -------------------------------------------------------
  const views = () => (camera.aspect < 0.8 ? layout.portrait : layout.views) as unknown as Record<View, Pose>;
  const eye = new THREE.Vector3(), aim = new THREE.Vector3(), lean = new THREE.Vector3();
  let fov = 38, focus = 2.5;
  const pointer = new THREE.Vector2(), drift = new THREE.Vector2();
  let hovered: Target | null = null, hoveredRow = -1;
  /** A click on the console has the camera leaned in on it (`viewOf`). */
  let leanedIn = false;

  /** Put the camera, tray and picture where the state has them, without the journey. */
  function snap() {
    const v = views()[viewOf(state.phase, leanedIn)];
    eye.copy(vec(v.pos));
    aim.copy(vec(v.at));
    fov = v.fov;
    trayAt = trayGoal = 0;
    discAt = noDisc(state.phase) ? 0 : 1;
    focus = eye.distanceTo(centres[restOn(state.phase, leanedIn)] ?? aim);
  }

  function place(seconds: number, dt: number) {
    const v = views()[viewOf(state.phase, leanedIn)];
    const travel = still ? 0 : ATTENTION.travelTime / 3;
    for (const axis of ["x", "y", "z"] as const) {
      eye[axis] = approach(eye[axis], v.pos[axis === "x" ? 0 : axis === "y" ? 1 : 2], dt, travel);
    }
    // The aim leans toward what the pointer is on, and the lens focuses there.
    const rest = centres[restOn(state.phase, leanedIn)];
    const looking = (hovered && centres[hovered]) || null;
    const want = lean.copy(vec(v.at));
    if (looking && state.phase !== "boot") want.lerp(looking, ATTENTION.lean);
    const aimTime = still ? 0 : ATTENTION.aimTime / 3;
    aim.set(approach(aim.x, want.x, dt, aimTime), approach(aim.y, want.y, dt, aimTime), approach(aim.z, want.z, dt, aimTime));
    fov = approach(fov, v.fov, dt, travel);
    const sharp = looking ?? rest ?? aim;
    focus = approach(focus, eye.distanceTo(sharp), dt, still ? 0 : ATTENTION.focusTime / 3);

    drift.set(approach(drift.x, still ? 0 : pointer.x, dt, 0.5), approach(drift.y, still ? 0 : pointer.y, dt, 0.5));
    const sway = bob(seconds, still);
    camera.position.copy(eye);
    camera.fov = fov;
    camera.updateProjectionMatrix();
    camera.lookAt(aim);
    camera.rotateY(-drift.x * ATTENTION.drift[0]);
    camera.rotateX(drift.y * ATTENTION.drift[1]);
    camera.rotateZ(sway.roll);
    camera.translateX(sway.x);
    camera.translateY(sway.y);
    camera.updateMatrixWorld();
  }

  // ---- the pointer ------------------------------------------------------
  const ray = new THREE.Raycaster();
  const within = (e: Event) => !(e.target instanceof Element) || !e.target.closest("button, a, input, summary, details, .land-report, .scene, footer");
  let pointerMoved = false;

  ray.layers.enable(HIT_LAYER);
  /** Where the pointer is in the window, and whether a finger put it there. */
  const pointerPx = { x: 0, y: 0, touch: false };
  /** The selection was last moved by the keys or a pad, not the pointer. */
  let byKeys = false;
  let glowLevel = 0;

  /** The thing under the pointer, and the row of the picture if it is on the glass. */
  function under(): { target: Target; row: number } | null {
    if (!live) return null;
    ray.setFromCamera(pointer, camera);
    const hits = ray.intersectObjects(targets.map((t) => t.object), false);
    const targetOf = (o: THREE.Object3D) => targets.find((t) => t.object === o)!.target;
    const hit = hits[0];
    if (!hit) return null;
    const target = targetOf(hit.object);
    if (target !== "screen") return { target, row: -1 };
    // The set's hull stands in front of its glass: look through it for the picture.
    const glass = hits.find((h) => !h.object.name.startsWith("hit_"));
    const row = glass && targetOf(glass.object) === "screen" && glass.uv ? dashboard.rowAt(glass.uv.x, 1 - glass.uv.y) : -1;
    return { target, row };
  }

  /** The row the pointer stands for, if it can be chosen. */
  const liveRow = () => (hovered && hoveredRow >= 0 && !state.rows[hoveredRow]?.off ? hoveredRow : -1);

  function look() {
    pointerMoved = false;
    const found = covered ? null : under();
    const row = found ? rowFor(found.target, state.phase, found.row) : -1;
    hovered = found?.target ?? null;
    if (row !== hoveredRow) {
      hoveredRow = row;
      if (row >= 0 && !state.rows[row]?.off) events.hover?.(row);
    }
  }

  /** The label for where the pointer is, or for the chosen row while the keys drive. */
  function label(): { tip: Tip; x: number; y: number } | null {
    if (covered || state.phase === "reading" || state.phase === "boot") return null;
    if (hovered && !pointerPx.touch) {
      const row = liveRow();
      const tip = tipFor(hovered, state.phase, row >= 0 ? state.rows[row] : hoveredRow >= 0 ? { label: "", off: true } : undefined, leanedIn);
      return tip && { tip, x: pointerPx.x + 18, y: pointerPx.y + 22 };
    }
    const chosen = state.rows[state.sel];
    if (!byKeys || !chosen || !centres.screen) return null;
    const tip = tipFor("screen", state.phase, chosen, leanedIn);
    if (!tip) return null;
    // Under the TV, where the chosen row is.
    const at = lean.copy(centres.screen).setY(centres.screen.y - layout.screen.size[1]! * 0.72).project(camera);
    const box = canvas.getBoundingClientRect();
    return { tip, x: box.left + ((at.x + 1) / 2) * box.width - 60, y: box.top + ((1 - at.y) / 2) * box.height };
  }

  /** Light what the pointer is on, label it, and let the picture ask for a disc. */
  function attend(dt: number) {
    const lit = hovered && !covered ? glowSet(hovered, state.phase, liveRow(), leanedIn) : [];
    // What was lit stays lit while its glow dies away.
    if (lit.length || glowLevel < 0.02) {
      for (const [target, objects] of shapes) {
        for (const o of objects) if (lit.includes(target)) o.layers.enable(GLOW_LAYER); else o.layers.disable(GLOW_LAYER);
      }
    }
    glowLevel = approach(glowLevel, lit.length ? 1 : 0, dt, still ? 0 : HOVER.fade[lit.length ? 0 : 1]);
    const shown = label();
    tip.show(shown?.tip ?? null, shown?.x, shown?.y);
    surface.style.cursor = shown && hovered ? "pointer" : "";
    hear();
    dashboard.choose(state.phase === "nodisc" && !covered && (hovered === "screen" || byKeys));
  }

  /** Each source between the speakers where the camera sees it, and the
   * console's sound rising as the eye turns to it or the pointer is on it. */
  const heard = new THREE.Vector3(), toward = new THREE.Vector3(), ahead = new THREE.Vector3();
  function panOf(at: THREE.Vector3 | undefined): number {
    if (!at) return 0;
    heard.copy(at).project(camera);
    // Behind the camera the projection flips: put it hard to its side.
    const x = heard.z > 1 ? -Math.sign(heard.x) : heard.x;
    return Math.max(-1, Math.min(1, x * SPEAKERS.width));
  }
  function hear() {
    const xbox = centres.console;
    let near = !covered && onConsole(hovered) ? 1 : 0;
    if (xbox) {
      camera.getWorldDirection(ahead);
      const cos = ahead.dot(toward.copy(xbox).sub(camera.position).normalize());
      const t = Math.max(0, Math.min(1, (cos - SPEAKERS.wide) / (SPEAKERS.on - SPEAKERS.wide)));
      near = Math.max(near, t * t * (3 - 2 * t));
    }
    sound.listen({ tv: panOf(centres.screen), xbox: panOf(xbox), pc: panOf(PC_AT) }, near);
  }

  const point = (e: MouseEvent) => {
    const box = canvas.getBoundingClientRect();
    pointer.set(((e.clientX - box.left) / box.width) * 2 - 1, -((e.clientY - box.top) / box.height) * 2 + 1);
    pointerPx.x = e.clientX;
    pointerPx.y = e.clientY;
  };
  const onMove = (e: PointerEvent) => {
    pointerPx.touch = e.pointerType === "touch";
    if (!within(e)) { if (hovered) { hovered = null; hoveredRow = -1; wake(); } return; }
    point(e);
    byKeys = false;
    pointerMoved = true;
    wake();
  };
  const onLeave = () => { hovered = null; hoveredRow = -1; pointer.set(0, 0); wake(); };
  const onClick = (e: MouseEvent) => {
    if (!within(e) || covered) return;
    point(e);
    camera.updateMatrixWorld();
    const found = under();
    if (!found) { if (leanedIn) { leanedIn = false; wake(); } return; }
    // The console's parts are its buttons. The box and the power button carry
    // the camera: leaned in, they sit you back (their act already ran on the
    // click that leaned you in). The tray, the eject button and the jewel do
    // their one thing and leave the camera alone. Anything else stands it back.
    const lean = leanFor(found.target, state.phase, leanedIn);
    if (lean === "back") { leanedIn = false; wake(); return; }
    if (lean === "in") leanedIn = true;
    else if (state.phase !== "reading" && state.phase !== "boot" && !onConsole(found.target)) leanedIn = false;
    const row = rowFor(found.target, state.phase, found.row);
    if (row >= 0) {
      if (!state.rows[row]?.off) { if (anim.done) sound.cue("select"); events.pick?.(row); }
      return;
    }
    const act = actFor(found.target, state.phase);
    if (act) events.act?.(act);
  };

  // ---- the tray, the disc and the lamp ----------------------------------
  const caseAt = new THREE.Vector3();
  const homeWorld = new THREE.Vector3(), homeTurn = new THREE.Quaternion(), homeQ = new THREE.Quaternion(), scratchQ = new THREE.Quaternion();
  const AXIS_X = new THREE.Vector3(1, 0, 0), AXIS_Y = new THREE.Vector3(0, 1, 0);
  let lampOn = true, lampLevel = 1;

  /** The tray comes out for a disc and shuts on it; the disc flies between its case and the tray (`trayPlan`). */
  function stepTray(seconds: number, dt: number) {
    const seated = !noDisc(state.phase), inviting = invites(covered ? null : hovered, state.phase);
    if (still) {
      // Nothing travels: each rests where its journey would end.
      discAt = seated ? 1 : 0;
      trayAt = trayGoal = 0;
    } else {
      const plan = trayPlan(trayAt, discAt, seated, inviting);
      if (plan.tray !== trayGoal) { trayGoal = plan.tray; sound.tray(plan.tray === 1); }
      trayAt = approach(trayAt, trayGoal, dt, 0.22);
      discAt = approach(discAt, plan.disc, dt, 0.16);
    }
    const tray = consoleParts.tray;
    if (tray) tray.position.z = trayHome + layout.xbox.trayTravel * trayAt;
    if (!disc?.parent) return;
    const t = discAt * discAt * (3 - 2 * discAt);
    // From the case (stood on its tray, in the case's own lean), in the
    // tray's frame (the tray moves under it), over an arc, to its seat.
    disc.parent.updateWorldMatrix(true, false);
    caseAt.copy(disc.parent.worldToLocal(homeWorld.clone()));
    const hang = discAt > 0.05 && discAt < 0.95 ? DISC.bob * Math.sin(seconds * 2.1) : 0;
    disc.position.set(caseAt.x * (1 - t), caseAt.y * (1 - t) + DISC.rest * t + DISC.arc * Math.sin(Math.PI * t) + hang, caseAt.z * (1 - t));
    const spin = trayAt < 0.02 && discAt > 0.98 ? seconds * 2.2 : 0;
    disc.quaternion.slerpQuaternions(homeQ, scratchQ.setFromAxisAngle(AXIS_Y, spin), t);
  }

  /** The lamp's switch turns the room's baked light down and back up. */
  function stepLamp(dt: number) {
    const want = lampOn ? 1 : LAMP.off;
    if (lampLevel === want) return;
    lampLevel = Math.abs(lampLevel - want) < 0.002 ? want : approach(lampLevel, want, dt, still ? 0 : LAMP.time);
    dimRoom?.(lampLevel);
  }
  const onGesture = () => {
    sound.wake();
    // A first key or click while the set is still coming on gets its switch-on
    // sound too (nothing plays before one): the thump, then the animation.
    if (!anim.started && !anim.done) setTimeout(() => sound.thump(), 60);
  };
  surface.addEventListener("pointermove", onMove);
  surface.addEventListener("pointerleave", onLeave);
  surface.addEventListener("click", onClick);
  window.addEventListener("pointerdown", onGesture);
  window.addEventListener("keydown", onGesture);

  // ---- drawing ----------------------------------------------------------
  let ratio = Math.min(window.devicePixelRatio, TIERS[tier].pixelRatio);
  const resize = () => {
    const w = canvas.clientWidth, h = canvas.clientHeight;
    if (!w || !h) return;
    const portrait = camera.aspect < 0.8;
    renderer.setPixelRatio(ratio);
    renderer.setSize(w, h, false);
    camera.aspect = w / h;
    camera.updateProjectionMatrix();
    post?.setSize(Math.round(w * ratio), Math.round(h * ratio));
    glow.setSize(Math.round(w * ratio), Math.round(h * ratio));
    if (live && portrait !== camera.aspect < 0.8) snap();
    wake();
  };
  const sizes = new ResizeObserver(resize);
  sizes.observe(canvas);

  let seconds = 0, last = 0, raf = 0, frames = 0, shown = false, wasOn = false;
  let slow = 0, counted = 0;
  // With reduced motion nothing moves by itself: draw a few frames after each change, then rest.
  let owed = 3;
  function wake() {
    owed = 3;
    if (still && live && !raf && !stopped && !document.hidden) raf = requestAnimationFrame(frame);
  }

  const frame = (now: number) => {
    raf = 0;
    if (!still || --owed > 0) raf = requestAnimationFrame(frame);
    const dt = last ? Math.min(0.1, (now - last) / 1000) : 0;
    last = still ? 0 : now;
    seconds += dt;
    frames++;
    if (covered && frames % 3) return;
    if (pointerMoved) look();
    attend(dt);
    stepTray(seconds, dt);
    stepLamp(dt);
    const ring = consoleParts.ring?.material as THREE.MeshStandardMaterial | undefined;
    if (ring) { ring.emissive.setRGB(...ringLight(state.phase, seconds)); ring.emissiveIntensity = 3; }
    const jewel = consoleParts.jewel?.material as THREE.MeshStandardMaterial | undefined;
    if (jewel) jewel.emissiveIntensity = 0.3 + (still ? 0 : 0.06 * Math.sin(seconds * 1.3));

    // The picture, and its light on the room: the boot animation's while it plays.
    const every = TIERS[tier].screenEvery;
    if (anim.done && frames % every === 0) dashboard.update(seconds, dt * every);
    tube?.update(seconds, dt);
    const on = tube?.level ?? 0;
    if (on > 0 && !wasOn) sound.thump();
    wasOn = on > 0;
    sound.tv(on);
    const lit = on * on * layout.screen.gain;
    tvLight.value.copy(anim.started && !anim.done ? animLight : dashboard.glow).multiplyScalar((lit * layout.lightmap.tvBoost) / layout.lightmap.tvScale);
    tubeLamp.color.copy(dashboard.glow);
    tubeLamp.intensity = lit * 0.6;
    led?.color.setRGB(on > 0.5 ? 0.02 : 0.5, on > 0.5 ? 0.6 : 0, 0);

    place(seconds, dt);
    if (post) post.render(scene, camera, focus, still ? 0 : seconds);
    else renderer.render(scene, camera);
    glow.render(scene, camera, glowLevel, still ? 0 : seconds);
    if (!shown) { shown = true; events.ready?.(); }

    // Half the frames of the last two seconds over 24 ms: first fewer pixels, then a lower tier.
    if (!covered && !still && dt > 0) {
      counted++;
      if (dt > 0.024) slow++;
      if (counted >= 120) {
        if (slow > 60) {
          if (ratio > 1) ratio = Math.max(1, ratio * 0.75);
          else if (tier !== "low") {
            tier = lower(tier);
            if (!TIERS[tier].depthOfField && post) { post.dispose(); post = undefined; }
          }
          resize();
        }
        slow = counted = 0;
      }
    }
  };

  // Rest while the tab is hidden or the GPU context is lost. The sound plays on.
  const visible = () => {
    cancelAnimationFrame(raf);
    raf = 0;
    last = 0;
    slow = counted = 0;
    if (live && !stopped && !document.hidden && !renderer.getContext().isContextLost()) { owed = 3; raf = requestAnimationFrame(frame); }
  };
  document.addEventListener("visibilitychange", visible);
  const contextLost = (e: Event) => { e.preventDefault(); canvas.style.visibility = "hidden"; cancelAnimationFrame(raf); raf = 0; };
  const contextRestored = () => { canvas.style.visibility = ""; visible(); };
  canvas.addEventListener("webglcontextlost", contextLost);
  canvas.addEventListener("webglcontextrestored", contextRestored);
  void loaded.then(() => { if (live) visible(); });

  return {
    sound,
    picture: () => dashboard.picture(),
    where(target) {
      const centre = centres[target];
      if (!live || !centre) return null;
      const at = centre.clone().project(camera);
      const box = canvas.getBoundingClientRect();
      return { x: box.left + ((at.x + 1) / 2) * box.width, y: box.top + ((1 - at.y) / 2) * box.height };
    },
    cover(on) {
      covered = on;
      slow = counted = 0;
      if (on) { hovered = null; hoveredRow = -1; surface.style.cursor = ""; tip.show(null); }
      wake();
    },
    lamp(on) {
      lampOn = on;
      wake();
    },
    set(next) {
      if (next.phase === "reading" || next.phase === "boot") leanedIn = false;
      if (next.sel !== state.sel && next.phase === state.phase && next.rows.length === state.rows.length) {
        // The dashboard's sounds wait for the console to finish booting.
        if (anim.done) sound.cue("move");
        // A move the pointer did not make came from the keys or a pad.
        if (next.sel !== hoveredRow) byKeys = true;
      }
      state = next;
      dashboard.set(next);
      wake();
    },
    stop() {
      stopped = true;
      cancelAnimationFrame(raf);
      clearTimeout(animTimer);
      anim.texture?.dispose();
      anim.video?.remove();
      surface.removeEventListener("pointermove", onMove);
      surface.removeEventListener("pointerleave", onLeave);
      surface.removeEventListener("click", onClick);
      surface.style.cursor = "";
      window.removeEventListener("pointerdown", onGesture);
      window.removeEventListener("keydown", onGesture);
      document.removeEventListener("visibilitychange", visible);
      canvas.removeEventListener("webglcontextlost", contextLost);
      canvas.removeEventListener("webglcontextrestored", contextRestored);
      sizes.disconnect();
      sound.dispose();
      for (const d of disposables) d.dispose();
      renderer.dispose();
    },
  };
}
