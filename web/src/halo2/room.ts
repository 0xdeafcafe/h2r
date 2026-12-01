// The home screen's backdrop and its menu: a living room around 2002 by
// lamplight, a CRT on a walnut bench, an Xbox beside it, a beige PC humming
// on a desk in the corner. The room is modelled and
// its light baked in Blender (web/scripts/halo2/room.py); this file loads it,
// plays the console's boot animation on the tube as the page loads, puts the
// dashboard there after it, and moves the tray, the lights and the camera to
// follow what the page is doing. See docs/apps/h2-web/web-room.md.

import * as THREE from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { mergeGeometries } from "three/addons/utils/BufferGeometryUtils.js";
import { KTX2Loader } from "three/addons/loaders/KTX2Loader.js";
import { MeshoptDecoder } from "three/addons/libs/meshopt_decoder.module.js";
import layout from "./roomLayout.json";
import { createDashboard, type TvReplica } from "./dashboard";
import { CRT, TUBE_RASTER, TUBE_VERT, bowedAt, createTube } from "./crt";
import { RATIO } from "../xdash/scene";
import { createPost, type Post } from "./roomPost";
import { Cover } from "./viewSwap";
import { roomToneMapping } from "./roomGrade";
import { createRoomSound, type RoomSound } from "./crtAudio";
import { createBios } from "./bios";
import { createTubeLight } from "./tubeLight";
import { ownedPads } from "../lib/pads";
import { padPorts } from "./padPorts";
import { PAD_PORTS, bakedLead, createPads } from "./roomPads";
import { publicPath, siteUrl } from "./siteBlobs";
import { GLOW_LAYER, HIT_LAYER, HOVER, createGlow, createTip } from "./roomHover";
import {
  ANIM, ATTENTION, IDLE, LAMP, TIERS, actFor, lookOf, nearestIn, type Way, approach, bob, glide, glowSet, inRoom, invites, keyStops, lower, noDisc, onConsole, pickTier, restOn, ringLight, tipFor, trayPlan, viewOf,
  type Act, type RoomState, type Target, type Tier, type Tip, type View,
} from "./roomState";

export interface Room {
  /** Stops drawing and frees the GPU memory. */
  stop(): void;
  /** Something covers the room (the game filling the window, the disc
   * report): its frame loop stops outright, no updates, draws or submits.
   * Uncovered, it draws one fresh frame at once, in the caller's task, so
   * the page shows a current room the moment the cover goes
   * (viewSwap.ts, `Cover`). */
  cover(on: boolean): void;
  /** What the page is doing. */
  set(state: RoomState): void;
  /** The TV's replica's message overlay (dashboard.ts `TvReplica`): retail's
   * TellUser and AskQuestion on the tube, with the page's buttons over them. */
  readonly tv: TvReplica;
  /** Put the TV's replica on a level at once, without its flight: the
   * Games screen the site left when it sent the visitor in to play. */
  tvStartsOn(screen: "games"): void;
  /** The site's main menu on the TV: its words, top to bottom, the item
   * selected, and the site's own words, which the TV's crossfade into on the
   * way into the glass (dashboard.ts, `WORDS_SWAP`). */
  menu(words: readonly string[], selected: number, site?: readonly string[]): void;
  /** The table lamp, on or off. */
  lamp(on: boolean): void;
  readonly sound: RoomSound;
  /** The dashboard's picture as it is now, as a PNG data URL (web/scripts/halo2/room-shots.mjs). */
  picture(): string;
  /** Move the keys' highlight to the next thing in the room a click would
   * answer (`by` 1 rightward, -1 leftward, in the window's order), lit and
   * labelled as the pointer on it would be. */
  steer(by: 1 | -1): void;
  /** Light the room's thing nearest in `way` on the screen, from the lit one or the screen's middle. */
  aim(way: Way): void;
  /** Act on what the keys' highlight is on, as a click there; false when it is on nothing. */
  choose(): boolean;
  /** Where a thing is in the window, for pointing at it (web/scripts/halo2/room-shots.mjs). */
  where(target: Target): { x: number; y: number } | null;
  /** Where the TV's glass or the PC's is in the window, for laying a page's
   * canvas over it as the camera arrives (Home.tsx). */
  screenRect(which: "tv" | "pc"): ScreenRect | null;
  /** The PC's screen: its BIOS runs from the top (true), or the screen goes dark (false). */
  pc(on: boolean): void;
  /** The PC's screen as it is, as a PNG data URL. */
  pcPicture(): string;
  /** Glide the camera into a screen until its glass covers the window, or
   * (null) back out to the close-up: the page's picture grows with the glass. */
  into(which: "tv" | "pc" | null): void;
  /** The pad (or keys) driving the TV's dashboard (true): the camera goes to
   * the TV and the room's things stop answering; false hands them back. */
  drive(on: boolean): void;
  /** The TV's power button: off takes the console down with it (its light, its
   * sound, the picture); on brings both back. */
  power(on: boolean): void;
  /** Up (-1) or down (+1) the TV's main menu while driving; the item now selected. */
  menuMove(by: -1 | 1): number;
  /** Turn the TV's main menu to item `i` (the pointer on its bar). */
  menuSelect(i: number): void;
  /** The A button on the TV's main menu: its select pod lights, with the site's chime. */
  press(): void;
  /** Run `then` once the glass shows the site's own picture (the flat
   * pass in full, `flatten`), or after a moment anyway. */
  whenInside(then: () => void): void;
  /** A film on the tube in the dashboard's place (the intro movie,
   * intro.ts): the tube keeps what it shows until its first frame, then each frame the page hands
   * it, until `end` gives the dashboard the tube back. One at a time; a new
   * one ends the last. */
  film(): Film;
  /** The game's picture on the tube in the dashboard's place, a frame at a
   * time as the game's worker sends them (Home.tsx, the couch view); null
   * gives the tube back. Each frame is the room's to close. */
  feed(frame: ImageBitmap | null): void;
  /** The camera on the couch (true), the TV and the console in frame, while
   * the game plays on the tube; false gives the phase its own view. */
  couch(on: boolean): void;
}

/** A picture the page feeds the tube frame by frame (Room `film`). */
export interface Film {
  /** Show an RGBA8 picture, rows top first. */
  frame(rgba: Uint8Array, width: number, height: number): void;
  end(): void;
}

/** A rectangle of the window, in CSS pixels. */
export interface ScreenRect { left: number; top: number; width: number; height: number }

export interface RoomEvents {
  /** The room's files are in and its camera placed: its first frame is the
   * next one drawn (RoomDoor.tsx holds a view transition until then: while
   * it holds, the browser draws nothing, so the room cannot have drawn yet). */
  loaded?: () => void;
  /** The live room can replace the still. */
  ready?: () => void;
  /** The room could not be drawn; the still stays. */
  failed?: () => void;
  /** Something in the room was clicked. */
  act?: (act: Exclude<Act, null>) => void;
  /** A bar of the TV's main menu was clicked while it is driven: its item. */
  menuPick?: (i: number) => void;
}

type Triple = [number, number, number];
interface Pose { fov: number; pos: Triple; at: Triple }
const vec = (t: number[]) => new THREE.Vector3(t[0], t[1], t[2]);

/** A film frame's light on the room: the mean of a sparse grid of its pixels, into `glow`. */
function filmGlow(glow: THREE.Color, rgba: Uint8Array) {
  const pixels = rgba.length >> 2, every = Math.max(1, Math.floor(pixels / 256));
  let r = 0, g = 0, b = 0, n = 0;
  for (let p = 0; p < pixels; p += every, n++) { r += rgba[p * 4]!; g += rgba[p * 4 + 1]!; b += rgba[p * 4 + 2]!; }
  if (n) glow.setRGB(r / n / 255, g / n / 255, b / n / 255, THREE.SRGBColorSpace);
}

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

/** A dev server's `?pads=N`: the bench shows N controllers whatever pads are plugged in, for the stills. */
const FAKE_PADS = import.meta.env.DEV ? new URLSearchParams(location.search).get("pads") : null;

/** Which of the console's ports have a pad: the page's port map (padPorts.ts), or `?pads=N`. */
function padsOnPorts(): boolean[] {
  if (FAKE_PADS != null) return Array.from({ length: PAD_PORTS }, (_, i) => i < Number(FAKE_PADS));
  return padPorts.assign(ownedPads()).map((p) => p != null);
}

/** The PC across the room (room.py's `pc` group), for where its sound comes from. */
const PC_AT = new THREE.Vector3(-1.4, 0.9, 0.36);

/** The close-up views into a screen (`viewOf`'s `tv` and `pc`): the lens's
 * vertical field, and how much of the set around the glass is in frame, as
 * multiples of the glass's width and height (the TV's bezel; the monitor's). */
const CLOSE = { fov: 30, tv: [1.42, 1.5], pc: [1.5, 1.55] } as const;

/** The camera's way into a screen (Room's `into`): the seconds its glide
 * takes until the glass covers the window, the seconds the boot
 * animation fades out in when a disc goes in before it has finished, and
 * how near the glide aims as a share of the distance at which the glass
 * just covers the window (a little nearer, so the spring crosses that
 * point in about `glide` rather than creeping up on it). */
const INTO = { glide: 1.3, animCut: 0.35, past: 0.97 } as const;

/** The camera's way out of the TV, coming from the dashboard (`from: "tv"`,
 * RoomDoor.tsx): the seconds it stays inside while the dashboard crossfades
 * into the room's picture, then its glide's time out to the room. */
const OUT = { hold: 0.5, glide: 1.9 } as const;
/** The frame governor: over a quarter of `window` frames longer than
 * `longFrame` seconds steps the pixels, then the tier, down. */
const SLOW = { window: 60, longFrame: 0.018 } as const;

/** The PC's screen in roomLayout.json (`pc`), where the room has one. */
const PC_LAYOUT = (layout as { pc?: { centre: number[]; size: number[]; turn: number } }).pc;

/** The cosines between the camera's line and the console's at which its
 * sound starts to rise (`wide`, about 25 degrees off) and is at its fullest (`on`). */
const SPEAKERS = { wide: Math.cos((25 * Math.PI) / 180), on: Math.cos((4 * Math.PI) / 180) } as const;

/** The disc's flight from its case to the tray: its height on the tray, how
 * high the path arcs, and its bob while it hangs. */
const DISC = { rest: 0.0012, arc: 0.075, bob: 0.004, drop: 0.16 } as const;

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

/** Starts the room on `canvas`, taking pointer input from `surface` (the
 * page's main element). `from: "tv"`: the visitor came from live.forbes.red's
 * dashboard, so the room opens with the camera inside the TV, the set on and
 * showing the dashboard, and pulls out to its view. `from: "on"`: the
 * dashboard has shown this session, so the set is already on and showing it,
 * with no boot animation. Throws without WebGL 2. */
export function startRoom(canvas: HTMLCanvasElement, surface: HTMLElement, events: RoomEvents = {}, from?: "tv" | "on"): Room {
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
  /** The tube's picture as a light: its mean colour, read back and eased (tubeLight.ts). */
  const tubeLight = createTubeLight(renderer, () => { if (still) wake(); });

  let stopped = false, live = false;
  /** The room's cover (viewSwap.ts): the frame loop stops under it. */
  const shade = new Cover({
    stop() { cancelAnimationFrame(raf); raf = 0; },
    drawNow() {
      cancelAnimationFrame(raf);
      raf = 0;
      last = 0;
      slow = counted = 0;
      if (!live || stopped || document.hidden || renderer.getContext().isContextLost()) return;
      owed = 3;
      frame(performance.now());
    },
  });
  let state: RoomState = IDLE;
  let post: Post | undefined;
  let tube: ReturnType<typeof createTube> | undefined;
  let consoleParts: Partial<Record<"tray" | "ring" | "jewel", THREE.Mesh>> = {};
  let trayHome = 0, trayAt = 1, trayGoal = 1;
  let disc: THREE.Mesh | undefined, discAt = 0;
  let led: THREE.MeshBasicMaterial | undefined;
  /** The game case: it stands by the console only while the page remembers a disc. */
  let caseNode: THREE.Object3D | null = null;
  /** The PC's screen, where the room has one, and its BIOS. */
  let pcScreen: THREE.Mesh | undefined;
  /** The TV's glass. */
  let screenMesh: THREE.Mesh | undefined;
  const bios = createBios(still, sound);
  // The console's boot animation, played once on the tube as the page loads
  // (ANIM in roomState.ts holds its lead and its patience). The console has
  // booted — and its recorded sound starts — when it ends.
  const anim = { video: undefined as HTMLVideoElement | undefined, texture: undefined as THREE.VideoTexture | undefined, started: false, done: false, cut: 0 };
  /** The film on the tube (Room's `film`): its texture and its light on the room. */
  let film: { texture: THREE.DataTexture; glow: THREE.Color } | null = null;
  /** The latest film handed out (Room's `film`): an older one never takes the tube. */
  let filmTurn = 0;
  /** The controllers on the bench (roomPads.ts), once their model is in. */
  let pads: ReturnType<typeof createPads> | undefined;
  /** The screen the camera has gone into (Room's `into`), if any. */
  let into: "tv" | "pc" | null = null;
  /** The TV's dashboard is being driven (Room's `drive`): the camera is at the TV. */
  let driving = false;
  /** The TV is on (its power button, Room's `power`). */
  let powered = true;
  /** The console is on: it goes off POWER_DOWN seconds after the TV does,
   * and boots again (its animation) when the TV next comes on. */
  let consoleOn = true;
  let powerTimer: ReturnType<typeof setTimeout> | undefined;
  /** The game's picture on the tube (Room's `feed`), if any. */
  let fed: THREE.Texture | null = null;
  /** The camera stays on the couch while the game plays on the tube (Room's `couch`). */
  let onCouch = false;
  /** The view the camera takes: the phase's, the TV's while it is driven, or the couch's. */
  const viewNow = () => (driving ? "tv" : onCouch ? "menu" : viewOf(state.phase));
  let animTimer: ReturnType<typeof setTimeout> | undefined;
  const targets: { object: THREE.Object3D; target: Target }[] = [];
  const centres: Partial<Record<Target, THREE.Vector3>> = {};
  const disposables: { dispose(): void }[] = [dashboard, bios, tubeLight];
  const glow = createGlow(renderer);
  // The flat pass: the TV's glass drawn again over the finished frame, with
  // the dashboard's own picture at the window's sharpness and in its display
  // colours, as the site's page draws it (no tube, light, tone mapping, grain
  // or blur). It fades in over the tube's picture as the camera goes into
  // the glass (`flatten`), so the picture that fills the window is the
  // site's frame for frame; coming out of the TV it fades the other way.
  const flatMaterial = new THREE.ShaderMaterial({
    uniforms: { picture: { value: null as THREE.Texture | null }, bow: { value: CRT.bow }, corner: { value: CRT.corner }, share: { value: 0 }, bright: { value: 1 } },
    vertexShader: TUBE_VERT,
    fragmentShader: /* glsl */ `
      uniform sampler2D picture; uniform float bow; uniform float corner; uniform float share; uniform float bright;
      varying vec2 vUv; varying vec3 vWorld; varying vec3 vNormalW;
      ${TUBE_RASTER}
      void main() {
        vec2 uv = bowed(vUv);
        gl_FragColor = vec4(texture2D(picture, uv).rgb * bright, share * raster(vUv));
      }`,
    transparent: true,
    depthTest: false,
    depthWrite: false,
    toneMapped: false,
  });
  const flatGlass = new THREE.Mesh(new THREE.BufferGeometry(), flatMaterial);
  flatGlass.matrixAutoUpdate = false;
  flatGlass.frustumCulled = false;
  const flatScene = new THREE.Scene();
  flatScene.add(flatGlass);
  disposables.push(flatMaterial);
  /** How much of the glass the flat pass covers now, 0 to 1 (`flatten`). */
  let flatShare = 0;
  /** The flat pass's shader is compiled. */
  let flatWarm = false;
  /** Waiting on the flat pass in full (Room `whenInside`). */
  let insideWaits: (() => void)[] = [];
  const tip = createTip(surface);
  disposables.push(glow, tip);
  /** The meshes that light for each target. */
  const shapes = new Map<Target, THREE.Object3D[]>();
  let dimRoom: ((level: number) => void) | undefined;

  /** A click target baked into the room (web/scripts/halo2/room_art.py): never drawn, read by the pointer's ray and lit as its thing's shape. */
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

  const ktx2 = new KTX2Loader().setTranscoderPath(publicPath("basis/")).detectSupport(renderer);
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
    const found = new Set<string>();
    room.scene.traverse((o) => {
      if (!(o instanceof THREE.Mesh)) return;
      disposables.push(o.geometry);
      if (o.name.startsWith("hit_")) { found.add(o.name); adoptHit(o); return; }
      const from = o.material as THREE.MeshStandardMaterial;
      if (o.name === "screen" || from.name === "screen") {
        tube = createTube(dashboard.texture, around, layout.screen.gain, layout.lightmap.range, still);
        o.material = tube.material;
        screenMesh = o;
        flatGlass.geometry = o.geometry;
        targets.push({ object: o, target: "screen" });
        centres.screen = new THREE.Box3().setFromObject(o).getCenter(new THREE.Vector3());
        disposables.push(tube.material, from);
        return;
      }
      if (o.name === "pc_screen" || from.name === "pc_screen") {
        o.material = bios.material;
        pcScreen = o;
        disposables.push(from);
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
    caseNode = room.scene.getObjectByName("case") ?? null;
    centres.pc ??= PC_LAYOUT ? vec(PC_LAYOUT.centre) : PC_AT.clone();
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
    // The TV's power button and its first key (mute), as click targets on the
    // set's front, in the set's own frame (room.py, `television`): just proud
    // of the set's own target, whose block reaches 0.275 forward.
    {
      const set = new THREE.Group();
      set.position.set(layout.tv.at[0]!, layout.tv.at[1]!, layout.tv.at[2]!);
      set.rotation.y = layout.tv.turn;
      scene.add(set);
      const buttons: [string, [number, number, number], [number, number, number]][] = [["hit_tvpower", [0.285, 0.06, 0.282], [0.034, 0.034, 0.012]], ["hit_mute", [0.07, 0.06, 0.282], [0.03, 0.022, 0.012]]];
      for (const [name, at, size] of buttons) {
        const hull = new THREE.Mesh(new THREE.BoxGeometry(...size), new THREE.MeshBasicMaterial());
        hull.name = name;
        hull.position.set(...at);
        set.add(hull);
        disposables.push(hull.geometry);
      }
      set.updateMatrixWorld(true);
      for (const hull of [...set.children] as THREE.Mesh[]) adoptHit(hull);
    }
    // The corner armchair, a target that lights and does nothing ("be
    // patient"): a hull of its seat, back and arms (room.py, `armchair`),
    // unless the room has its own.
    if (!found.has("hit_chair") && layout.chair) {
      const parts: [[number, number, number], [number, number, number]][] = [
        [[0.78, 0.4, 0.74], [0, 0.2, -0.02]], [[0.78, 0.62, 0.2], [0, 0.55, -0.32]],
        [[0.16, 0.36, 0.74], [0.39, 0.42, -0.02]], [[0.16, 0.36, 0.74], [-0.39, 0.42, -0.02]],
      ];
      const geometry = mergeGeometries(parts.map(([size, at]) => new THREE.BoxGeometry(...size).translate(...at)))!;
      const hull = new THREE.Mesh(geometry, new THREE.MeshBasicMaterial());
      hull.name = "hit_chair";
      hull.position.set(layout.chair.at[0]!, layout.chair.at[1]!, layout.chair.at[2]!);
      hull.rotation.y = layout.chair.turn;
      scene.add(hull);
      hull.updateMatrixWorld(true);
      disposables.push(geometry);
      adoptHit(hull);
    }
    // A room baked before the poster was a link has no hull for it: one from the layout.
    if (!found.has("hit_poster")) {
      const { at: [x, y], size: [w, h] } = layout.art.poster;
      const hull = new THREE.Mesh(new THREE.BoxGeometry(w, h, 0.024), new THREE.MeshBasicMaterial());
      hull.name = "hit_poster";
      hull.position.set(x!, y!, 0.012);
      hull.updateMatrixWorld();
      scene.add(hull);
      disposables.push(hull.geometry);
      adoptHit(hull);
    }
    gatherShapes();
    dimRoom = roomDimmer(scene, scene, lamp);

    if (TIERS[tier].depthOfField) { post = createPost(renderer); disposables.push(post); }
    live = true;
    snap();
    resize();
    // The set and the console come on as the room opens. The boot animation
    // plays muted until the visitor's first key or click lets the page make
    // sound, and its sound joins it there, where it has got to (crtAudio,
    // `play`). Reduced motion has the console on at once, with no animation.
    if (still) { tube?.power(true); animOver(); }
    else if (from === "tv") outOfTheTv();
    else if (from === "on") { switched = true; tube?.power(true, true); animOver(); }
    else switchOn();
    wake();
    events.loaded?.();
    // The controllers come after the room: the room never waits on them.
    model("room/duke.glb").then((duke) => {
      if (stopped) return;
      duke.scene.traverse((o) => {
        if (!(o instanceof THREE.Mesh)) return;
        disposables.push(o.geometry, o.material as THREE.Material);
        const map = (o.material as THREE.MeshStandardMaterial).map;
        if (map) disposables.push(map);
      });
      // Port 1's cable is the room's baked lead, bent onto the bench while a pad is on port 1.
      pads = createPads(duke.scene, still, bakedLead(room.scene));
      disposables.push(pads);
      scene.add(pads.root);
      wake();
    }).catch((error) => console.warn("Could not load the controllers", error));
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
    if (anim.started && tube) tube.material.uniforms.picture!.value = fed ?? film?.texture ?? dashboard.texture;
    anim.texture?.dispose();
    anim.video?.remove();
    anim.video = undefined;
    anim.texture = undefined;
    sound.xbox(true);
    wake();
  }

  /** The film is over: the dashboard has the tube back. */
  function endFilm() {
    if (!film) return;
    film.texture.dispose();
    film = null;
    if (tube) tube.material.uniforms.picture!.value = fed ?? dashboard.texture;
    wake();
  }

  /** End the animation early: fade it out quickly, then hand the tube back. */
  function cutAnim() {
    if (!anim.started || still) { animOver(); return; }
    if (!anim.cut) anim.cut = INTO.animCut;
  }

  /** The glass's bow eases to flat over the last of the glide into it, so
   * the picture that fills the window (and hands over to the site's flat
   * one) has no curve; from the close-up out it bows in full (CRT.bow).
   * Over the same stretch the main menu's lens morphs from the TV's 4:3
   * framing to the site's page's (dashboard.ts, `tvLens`). The eye's place
   * is the glide's own, so the first frame out of the TV is right too.
   * Returns how far out: 1 bowed in full, 0 flat and framed as the site. */
  function flatten(): number {
    if (!tube) return 1;
    const glass = glassOf("tv"), inside = closeUp("tv", true), near = closeUp("tv", false);
    if (!glass || !inside || !near) return 1;
    const dIn = vec(inside.pos).distanceTo(glass.centre), dNear = vec(near.pos).distanceTo(glass.centre);
    const t = THREE.MathUtils.smoothstep(eye.distanceTo(glass.centre), dIn, dIn + 0.7 * (dNear - dIn));
    tube.material.uniforms.bow!.value = CRT.bow * t;
    dashboard.lens(1 - t, camera.aspect, glass.size[0]! / glass.size[1]!);
    // The flat pass comes in over the last of the stretch, while the camera
    // is near enough that the two pictures stand alike, and is all there
    // once the glass just covers the window.
    const share = 1 - THREE.MathUtils.smoothstep(t, 0, 0.7);
    const showing = share > 0 && anim.done && !film && !fed && (tube.level ?? 0) >= 1;
    // Its picture is kept from the TV's close-up on, so the glide in has no
    // stall making it, and drawn only while it shows. Not while the game's
    // picture is the tube's: the flat pass never shows it, and making the
    // target as the glide starts stalls the room on the browser's check
    // that it took it (fitTarget.ts), hundreds of milliseconds on a busy GPU.
    const [sw, sh] = showing || ((driving || into === "tv") && !fed) ? sharpSize(glass.size[0]! / glass.size[1]!) : [0, 0];
    const sharp = dashboard.sharp(sw, sh, showing);
    if (!flatWarm && sw > 0) { flatWarm = true; renderer.compile(flatScene, camera); }
    flatShare = sharp ? share : 0;
    flatMaterial.uniforms.picture!.value = sharp?.texture ?? null;
    flatMaterial.uniforms.bright!.value = sharp?.bright ?? 1;
    flatMaterial.uniforms.share!.value = flatShare;
    flatMaterial.uniforms.bow!.value = CRT.bow * t;
    // The page's shade over the room goes with it (styles.css, `--tv-flat`).
    surface.style.setProperty("--tv-flat", flatShare.toFixed(3));
    if (flatShare >= 0.999 && insideWaits.length) { const waits = insideWaits; insideWaits = []; for (const w of waits) w(); }
    return t;
  }

  /** The flat pass's picture in device pixels: the glass's size on the
   * screen once it just covers the window, at the site's pixel ratio. */
  function sharpSize(glassShape: number): [number, number] {
    const w = canvas.clientWidth || innerWidth, h = canvas.clientHeight || innerHeight;
    const r = Math.min(devicePixelRatio, RATIO.max), most = renderer.capabilities.maxTextureSize;
    const [cw, ch] = w / h >= glassShape ? [w, w / glassShape] : [h * glassShape, h];
    const k = Math.min(r, most / cw, most / ch);
    return [cw * k, ch * k];
  }

  /** The animation's fade out, a step of it, and the tube's gain back after. */
  function cutting(dt: number) {
    if (!anim.cut || !tube) return;
    anim.cut = Math.max(0, anim.cut - dt);
    const share = anim.cut / INTO.animCut;
    tube.material.uniforms.gain!.value = layout.screen.gain * share;
    if (anim.video) anim.video.volume = share;
    if (anim.cut > 0) return;
    animOver();
    tube.material.uniforms.gain!.value = layout.screen.gain;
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
        // A film has the tube: the console's animation is over before it played.
        if (film) { animOver(); return; }
        anim.started = true;
        anim.video = video;
        anim.texture = new THREE.VideoTexture(video);
        anim.texture.colorSpace = THREE.SRGBColorSpace;
        tube.material.uniforms.picture!.value = anim.texture;
        // Playing, it ends when the video does: the patience is for a video that never starts.
        clearTimeout(animTimer);
        animTimer = setTimeout(animOver, ((Number.isFinite(video.duration) ? video.duration : ANIM.patience) + 2) * 1000);
        // Its sound joins the room's before it plays, never part way through.
        sound.play(video);
        void video.play().catch(animOver);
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
  const eye = new THREE.Vector3(), aim = new THREE.Vector3(), lean = new THREE.Vector3();
  let fov = 38, focus = 2.5, fovSpeed = 0;
  const eyeSpeed = [0, 0, 0], aimSpeed = [0, 0, 0];
  const pointer = new THREE.Vector2(), drift = new THREE.Vector2();
  let hovered: Target | null = null;

  /** Where a screen's glass is and which way it faces: the TV's from the
   * room, the PC's from roomLayout.json. */
  function glassOf(which: "tv" | "pc"): { centre: THREE.Vector3; facing: THREE.Vector3; size: readonly number[] } | null {
    const turn = which === "tv" ? layout.tv.turn : PC_LAYOUT?.turn;
    const centre = which === "tv" ? centres.screen : PC_LAYOUT ? vec(PC_LAYOUT.centre) : undefined;
    const size = which === "tv" ? layout.screen.size : PC_LAYOUT?.size;
    if (turn === undefined || !centre || !size) return null;
    return { centre, facing: new THREE.Vector3(Math.sin(turn), 0, Math.cos(turn)), size };
  }

  /** A view square on to a screen, as near as frames the glass and its set
   * (`CLOSE`), or, gone into it, as near as the glass covers the window. */
  function closeUp(which: "tv" | "pc", inside: boolean, past = 1): Pose | null {
    const glass = glassOf(which);
    if (!glass) return null;
    const [wide, tall] = inside ? [1, 1] : CLOSE[which];
    const half = Math.tan((CLOSE.fov * Math.PI) / 360);
    const fits = [(glass.size[1]! * tall) / 2 / half, (glass.size[0]! * wide) / 2 / (half * camera.aspect)] as const;
    const far = inside ? Math.min(...fits) * past : Math.max(...fits);
    const pos = glass.centre.clone().addScaledVector(glass.facing, far);
    return { fov: CLOSE.fov, pos: [pos.x, pos.y, pos.z], at: [glass.centre.x, glass.centre.y, glass.centre.z] };
  }

  function poseOf(view: View): Pose {
    const shaped = (camera.aspect < 0.8 ? layout.portrait : layout.views) as unknown as Record<string, Pose>;
    if (view === "tv" || view === "pc") return closeUp(view, into === view, INTO.past) ?? shaped.menu!;
    return shaped[view]!;
  }
  /** The camera is square on to a screen: it holds still, so a page's canvas can lie over the glass. */
  const close = () => { const v = viewNow(); return v === "tv" || v === "pc"; };

  /** Put the camera, tray and picture where the state has them, without the journey. */
  function snap() {
    const v = poseOf(viewNow());
    eye.copy(vec(v.pos));
    aim.copy(vec(v.at));
    fov = v.fov;
    trayAt = trayGoal = noDisc(state.phase) ? 1 : 0;
    discAt = noDisc(state.phase) ? 0 : 1;
    focus = eye.distanceTo(centres[restOn(state.phase)] ?? aim);
  }

  function place(seconds: number, dt: number) {
    const v = poseOf(viewNow());
    const near = close(), held = still || near;
    // Coming out of the TV: still inside it a moment, then slower out.
    if (seconds < outOf.at) dt = 0;
    // The camera glides between views on a spring: it eases away and eases
    // in, slower on the way to a screen, and the aim glides with it there.
    const travel = still ? 0 : into ? INTO.glide : seconds < outOf.end ? OUT.glide : near ? ATTENTION.glideTime : ATTENTION.travelTime;
    (["x", "y", "z"] as const).forEach((axis, i) => {
      [eye[axis], eyeSpeed[i]] = glide(eye[axis], eyeSpeed[i]!, v.pos[i]!, dt, travel);
    });
    // The aim leans toward what the pointer is on, and the lens focuses there.
    const rest = centres[restOn(state.phase)];
    const looking = (inRoom(state.phase) && hovered && centres[hovered]) || null;
    const want = lean.copy(vec(v.at));
    if (looking) want.lerp(looking, ATTENTION.lean);
    if (near || still) {
      (["x", "y", "z"] as const).forEach((axis, i) => {
        [aim[axis], aimSpeed[i]] = glide(aim[axis], aimSpeed[i]!, want.getComponent(i), dt, travel);
      });
    } else {
      const aimTime = ATTENTION.aimTime / 3;
      aim.set(approach(aim.x, want.x, dt, aimTime), approach(aim.y, want.y, dt, aimTime), approach(aim.z, want.z, dt, aimTime));
      aimSpeed.fill(0);
    }
    [fov, fovSpeed] = glide(fov, fovSpeed, v.fov, dt, travel);
    // Square on to a screen, the lens focuses on its glass.
    const sharp = near ? aim : seconds < outOf.end ? (glassOf("tv")?.centre ?? aim) : looking ?? rest ?? aim;
    // Coming out of the TV the lens holds the glass sharp as the camera moves.
    focus = seconds < outOf.end ? eye.distanceTo(sharp) : approach(focus, eye.distanceTo(sharp), dt, still ? 0 : ATTENTION.focusTime / 3);

    // The pointer turns the view: a little in the middle, more toward the edges (`lookOf`).
    drift.set(approach(drift.x, held ? 0 : lookOf(pointer.x, 0), dt, ATTENTION.lookTime), approach(drift.y, held ? 0 : lookOf(pointer.y, 1), dt, ATTENTION.lookTime));
    // A held camera sways; resting on a screen, it sways less.
    const swing = bob(seconds, still), share = into ? 0 : near ? ATTENTION.closeSway : 1;
    const sway = { x: swing.x * share, y: swing.y * share, roll: swing.roll * share };
    camera.position.copy(eye);
    camera.fov = fov;
    camera.updateProjectionMatrix();
    camera.lookAt(aim);
    camera.rotateY(-drift.x);
    camera.rotateX(drift.y);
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
  let glowLevel = 0;

  /** The thing under the pointer. */
  function under(): Target | null {
    if (!live) return null;
    ray.setFromCamera(pointer, camera);
    const hit = ray.intersectObjects(targets.map((t) => t.object), false)[0];
    return hit ? targets.find((t) => t.object === hit.object)!.target : null;
  }

  function look() {
    pointerMoved = false;
    keyed = null;
    hovered = shade.covered || asked() ? null : under();
  }
  /** A message is on the TV (TellUser, AskQuestion): it owns the input, and
   * the room's things neither light nor take a click until it closes. */
  const asked = () => dashboard.replica.message.kind !== null;

  /** The thing the keys have lit (Room `steer`), until the pointer moves. */
  let keyed: Target | null = null;

  /** The label for where the pointer is: what a click there will do. */
  function label(): { tip: Tip; x: number; y: number } | null {
    if (shade.covered || driving || !inRoom(state.phase) || !hovered || (pointerPx.touch && !keyed)) return null;
    const tip = tipFor(hovered, state.phase, state.remembered);
    const at = keyed ? placeOf(keyed) : pointerPx;
    return tip && at && { tip, x: at.x + 18, y: at.y + 22 };
  }

  /** Light what the pointer is on, label it, and let the picture ask for a disc. */
  function attend(dt: number) {
    if (asked() && !keyed) hovered = null;
    const lit = hovered && !shade.covered && !driving ? glowSet(hovered, state.phase, !!state.remembered) : [];
    // What was lit stays lit while its glow dies away.
    if (lit.length || glowLevel < 0.02) {
      for (const [target, objects] of shapes) {
        for (const o of objects) if (lit.includes(target)) o.layers.enable(GLOW_LAYER); else o.layers.disable(GLOW_LAYER);
      }
    }
    glowLevel = approach(glowLevel, lit.length ? 1 : 0, dt, still ? 0 : HOVER.fade[lit.length ? 0 : 1]);
    const shown = label();
    tip.show(shown?.tip ?? null, shown?.x, shown?.y);
    surface.style.cursor = shown && hovered ? (shown.tip.off ? "not-allowed" : "pointer") : driving && !pointerPx.touch && barUnder() !== null ? "pointer" : "";
    hear();
  }

  /** Each source heard from its place in the room by an ear at the camera
   * (crtAudio.ts, `listen`), and the console's sound rising as the eye turns
   * to it or the pointer is on it. */
  const toward = new THREE.Vector3(), ahead = new THREE.Vector3(), up = new THREE.Vector3();
  const triple = (v: THREE.Vector3): Triple => [v.x, v.y, v.z];
  function hear() {
    const xbox = centres.console, tv = centres.screen;
    if (!xbox || !tv) return;
    let near = !shade.covered && onConsole(hovered) ? 1 : 0;
    camera.getWorldDirection(ahead);
    const cos = ahead.dot(toward.copy(xbox).sub(camera.position).normalize());
    const t = Math.max(0, Math.min(1, (cos - SPEAKERS.wide) / (SPEAKERS.on - SPEAKERS.wide)));
    near = Math.max(near, t * t * (3 - 2 * t));
    up.set(0, 1, 0).applyQuaternion(camera.quaternion);
    sound.listen({ ear: triple(camera.position), forward: triple(ahead), up: triple(up), tv: triple(tv), xbox: triple(xbox), pc: triple(centres.pc ?? PC_AT) }, near);
  }

  const point = (e: MouseEvent) => {
    const box = canvas.getBoundingClientRect();
    pointer.set(((e.clientX - box.left) / box.width) * 2 - 1, -((e.clientY - box.top) / box.height) * 2 + 1);
    pointerPx.x = e.clientX;
    pointerPx.y = e.clientY;
  };
  const onMove = (e: PointerEvent) => {
    pointerPx.touch = e.pointerType === "touch";
    if (!within(e)) { if (hovered) { hovered = null; wake(); } return; }
    point(e);
    pointerMoved = true;
    wake();
  };
  const onLeave = () => { hovered = null; pointer.set(0, 0); wake(); };
  /** The TV's main menu item whose bar is under the pointer, while it is driven. */
  function barUnder(): number | null {
    if (!live || !driving || into || !screenMesh || !tube) return null;
    ray.setFromCamera(pointer, camera);
    const hit = ray.intersectObject(screenMesh, false)[0];
    if (!hit?.uv) return null;
    const [u, v] = bowedAt(hit.uv.x, 1 - hit.uv.y, tube.material.uniforms.bow!.value as number);
    return dashboard.barAt(u, 1 - v);
  }
  const onClick = (e: MouseEvent) => {
    if (!within(e) || shade.covered || asked()) return;
    point(e);
    camera.updateMatrixWorld();
    const bar = barUnder();
    if (bar !== null) { events.menuPick?.(bar); return; }
    const found = under();
    const act = found && actFor(found, state.phase, !!state.remembered);
    if (!act || act === "wait") return;
    if (anim.done) sound.cue("select");
    events.act?.(act);
  };

  // ---- the tray, the disc and the lamp ----------------------------------
  const caseAt = new THREE.Vector3();
  const homeWorld = new THREE.Vector3(), homeTurn = new THREE.Quaternion(), homeQ = new THREE.Quaternion(), scratchQ = new THREE.Quaternion(), flatQ = new THREE.Quaternion();
  const AXIS_X = new THREE.Vector3(1, 0, 0), AXIS_Y = new THREE.Vector3(0, 1, 0);
  let lampOn = true, lampLevel = 1;

  /** The tray comes out for a disc and shuts on it; the disc flies between its case and the tray (`trayPlan`). */
  function stepTray(seconds: number, dt: number) {
    const seated = !noDisc(state.phase), inviting = invites(shade.covered ? null : hovered, state.phase, !!state.remembered);
    if (still) {
      // Nothing travels: each rests where its journey would end.
      discAt = seated ? 1 : 0;
      trayAt = trayGoal = seated ? 0 : 1;
    } else {
      const plan = trayPlan(trayAt, discAt, seated, inviting);
      if (plan.tray !== trayGoal) { trayGoal = plan.tray; sound.tray(plan.tray === 1); }
      trayAt = approach(trayAt, trayGoal, dt, 0.22);
      discAt = approach(discAt, plan.disc, dt, 0.16);
    }
    const tray = consoleParts.tray;
    if (tray) tray.position.z = trayHome + layout.xbox.trayTravel * trayAt;
    if (caseNode) caseNode.visible = !!state.remembered;
    if (!disc?.parent) return;
    // With no case in the room, a disc comes from above the open tray, and fades in on its way.
    const fromCase = !!state.remembered;
    const material = disc.material as THREE.MeshPhysicalMaterial;
    disc.visible = fromCase || discAt > 0.01;
    material.opacity = fromCase ? 1 : Math.min(1, discAt * 3);
    const t = discAt * discAt * (3 - 2 * discAt);
    // From the case (stood on its tray, in the case's own lean), in the
    // tray's frame (the tray moves under it), over an arc, to its seat.
    disc.parent.updateWorldMatrix(true, false);
    if (fromCase) caseAt.copy(disc.parent.worldToLocal(homeWorld.clone()));
    else caseAt.set(0, DISC.drop, 0);
    const hang = discAt > 0.05 && discAt < 0.95 ? DISC.bob * Math.sin(seconds * 2.1) : 0;
    disc.position.set(caseAt.x * (1 - t), caseAt.y * (1 - t) + DISC.rest * t + DISC.arc * Math.sin(Math.PI * t) + hang, caseAt.z * (1 - t));
    const spin = trayAt < 0.02 && discAt > 0.98 ? seconds * 2.2 : 0;
    disc.quaternion.slerpQuaternions(fromCase ? homeQ : flatQ, scratchQ.setFromAxisAngle(AXIS_Y, spin), t);
  }

  /** The lamp's switch turns the room's baked light down and back up. */
  function stepLamp(dt: number) {
    const want = lampOn ? 1 : LAMP.off;
    if (lampLevel === want) return;
    lampLevel = Math.abs(lampLevel - want) < 0.002 ? want : approach(lampLevel, want, dt, still ? 0 : LAMP.time);
    dimRoom?.(lampLevel);
  }
  /** Arrived from the live site's dashboard: the camera starts inside the
   * TV, which is already on and showing the dashboard (no boot animation),
   * and the glide to the room's view pulls it out. */
  function outOfTheTv() {
    switched = true;
    tube?.power(true, true);
    animOver();
    // The canvas's own shape, which the close-up is fitted to, before its first resize.
    resize();
    const inside = closeUp("tv", true);
    if (!inside) return;
    eye.copy(vec(inside.pos));
    aim.copy(vec(inside.at));
    fov = inside.fov;
    eyeSpeed.fill(0);
    aimSpeed.fill(0);
    fovSpeed = 0;
    focus = eye.distanceTo(glassOf("tv")?.centre ?? aim);
    outOf.at = seconds + OUT.hold;
    outOf.end = outOf.at + OUT.glide * 2;
    wake();
  }
  /** When the camera leaves the TV (`outOfTheTv`), and when its slow glide out is over. */
  const outOf = { at: -1, end: -1 };

  /** The set comes on once, and the console boots on it. */
  let switched = false;
  /** How long after the TV goes off the console follows it. */
  const POWER_DOWN = 3;
  function switchOn() {
    if (switched || stopped) return;
    switched = true;
    tube?.power(true);
    startAnim();
    wake();
  }
  /** The first key or click lets the room make sound. */
  const onGesture = () => sound.wake();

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
    if (still && live && !raf && !stopped && !shade.covered && !document.hidden) raf = requestAnimationFrame(frame);
  }

  const frame = (now: number) => {
    raf = 0;
    // Covered, the room does nothing at all until `cover(false)` draws it again.
    if (shade.covered) return;
    if (!still || --owed > 0) raf = requestAnimationFrame(frame);
    const dt = last ? Math.min(0.1, (now - last) / 1000) : 0;
    last = still ? 0 : now;
    seconds += dt;
    frames++;
    if (pointerMoved) look();
    attend(dt);
    stepTray(seconds, dt);
    stepLamp(dt);
    if (pads) { pads.set(padsOnPorts()); pads.step(dt); }
    const ring = consoleParts.ring?.material as THREE.MeshStandardMaterial | undefined;
    if (ring) { ring.emissive.setRGB(...ringLight(state.phase, seconds)); ring.emissiveIntensity = consoleOn ? 3 : 0; }
    const jewel = consoleParts.jewel?.material as THREE.MeshStandardMaterial | undefined;
    if (jewel) jewel.emissiveIntensity = 0.3 + (still ? 0 : 0.06 * Math.sin(seconds * 1.3));

    // The picture, and its light on the room: the boot animation's while it plays.
    const every = TIERS[tier].screenEvery;
    // Into or out of the glass the picture is redrawn every frame, for the menu's lens morphs.
    const morphing = flatten() < 1;
    if (anim.done && !film && !fed && (morphing || frames % every === 0)) dashboard.update(seconds, morphing ? dt : dt * every);
    tube?.update(seconds, dt);
    cutting(dt);
    if (pcScreen) bios.update(dt);
    const on = tube?.level ?? 0;
    if (on > 0 && !wasOn) sound.thump();
    wasOn = on > 0;
    sound.tv(on);
    // The picture's light on the room: the mean of what the tube shows
    // (tubeLight.ts), or a film's own mean of its frames, through the
    // tube's gain (which the animation's cut fades) and its warm-up.
    const lit = on * on * (tube?.material.uniforms.gain!.value as number ?? layout.screen.gain);
    tubeLight.step(on > 0 && !film ? (tube?.material.uniforms.picture!.value as THREE.Texture | null) ?? null : null, seconds, dt, still);
    const shines = film ? film.glow : tubeLight.glow;
    tvLight.value.copy(shines).multiplyScalar((lit * layout.lightmap.tvBoost) / layout.lightmap.tvScale);
    tubeLamp.color.copy(shines);
    tubeLamp.intensity = lit * 0.6;
    led?.color.setRGB(on > 0.5 ? 0.02 : 0.5, on > 0.5 ? 0.6 : 0, 0);

    place(seconds, dt);
    if (post) post.render(scene, camera, focus, still ? 0 : seconds);
    else renderer.render(scene, camera);
    glow.render(scene, camera, glowLevel, still ? 0 : seconds);
    if (flatShare > 0 && screenMesh) {
      flatGlass.matrix.copy(screenMesh.matrixWorld);
      flatGlass.matrixWorldNeedsUpdate = true;
      const auto = renderer.autoClear;
      renderer.autoClear = false;
      renderer.setRenderTarget(null);
      renderer.render(flatScene, camera);
      renderer.autoClear = auto;
    }
    if (!shown) { shown = true; events.ready?.(); }

    // Over a quarter of the last second's frames longer than a 60 Hz frame
    // (`SLOW`): first fewer pixels, then a lower tier.
    if (!shade.covered && !still && dt > 0) {
      counted++;
      if (dt > SLOW.longFrame) slow++;
      if (counted >= SLOW.window) {
        if (slow > SLOW.window / 4) {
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
    if (live && !stopped && !shade.covered && !document.hidden && !renderer.getContext().isContextLost()) { owed = 3; raf = requestAnimationFrame(frame); }
  };
  document.addEventListener("visibilitychange", visible);
  // With reduced motion the room rests between changes: a pad coming or going is one.
  addEventListener("gamepadconnected", wake);
  addEventListener("gamepaddisconnected", wake);
  const contextLost = (e: Event) => { e.preventDefault(); canvas.style.visibility = "hidden"; cancelAnimationFrame(raf); raf = 0; };
  const contextRestored = () => { canvas.style.visibility = ""; visible(); };
  canvas.addEventListener("webglcontextlost", contextLost);
  canvas.addEventListener("webglcontextrestored", contextRestored);
  void loaded.then(() => { if (live) visible(); });

  /** Where a thing in the room is in the window, in CSS pixels. */
  function placeOf(target: Target): { x: number; y: number } | null {
    const centre = centres[target];
    if (!live || !centre) return null;
    const at = centre.clone().project(camera);
    const box = canvas.getBoundingClientRect();
    return { x: box.left + ((at.x + 1) / 2) * box.width, y: box.top + ((1 - at.y) / 2) * box.height };
  }

  return {
    sound,
    picture: () => dashboard.picture(),
    get tv() { return dashboard.replica; },
    tvStartsOn: (screen) => { dashboard.startOn(screen); wake(); },
    menu: (words, selected, site) => dashboard.menu(words, selected, site),
    steer(by) {
      if (shade.covered || !inRoom(state.phase)) return;
      const stops = keyStops(state.phase, !!state.remembered)
        .map((target) => ({ target, at: placeOf(target) }))
        .filter((s): s is { target: Target; at: { x: number; y: number } } => !!s.at)
        .sort((a, b) => a.at.x - b.at.x);
      if (!stops.length) return;
      const from = stops.findIndex((s) => s.target === keyed);
      const next = from < 0 ? (by > 0 ? 0 : stops.length - 1) : (from + by + stops.length) % stops.length;
      keyed = hovered = stops[next]!.target;
      if (anim.done) sound.cue("move");
      wake();
    },
    aim(way) {
      if (shade.covered || !inRoom(state.phase)) return;
      // Only what is on the screen: the pointer could not reach anything else either.
      const box = canvas.getBoundingClientRect();
      const stops = keyStops(state.phase, !!state.remembered)
        .map((target) => ({ target, at: placeOf(target) }))
        .filter((s): s is { target: Target; at: { x: number; y: number } } => !!s.at && s.at.x >= box.left && s.at.x <= box.right && s.at.y >= box.top && s.at.y <= box.bottom);
      const from = (keyed && placeOf(keyed)) || { x: box.left + box.width / 2, y: box.top + box.height / 2 };
      const next = nearestIn(from, way, stops, keyed ?? undefined, keyed ? 8 : box.width * 0.1);
      if (!next) return;
      keyed = hovered = next;
      if (anim.done) sound.cue("move");
      wake();
    },
    choose() {
      const act = keyed && !shade.covered && actFor(keyed, state.phase, !!state.remembered);
      if (!act) return false;
      if (act === "wait") return true;
      if (anim.done) sound.cue("select");
      events.act?.(act);
      return true;
    },
    where: placeOf,
    screenRect(which) {
      const glass = glassOf(which);
      if (!live || !glass) return null;
      const across = new THREE.Vector3().crossVectors(new THREE.Vector3(0, 1, 0), glass.facing).normalize();
      const box = canvas.getBoundingClientRect();
      let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
      for (const [sx, sy] of [[-1, -1], [1, -1], [1, 1], [-1, 1]] as const) {
        const at = glass.centre.clone().addScaledVector(across, (sx * glass.size[0]!) / 2).add(new THREE.Vector3(0, (sy * glass.size[1]!) / 2, 0)).project(camera);
        const x = box.left + ((at.x + 1) / 2) * box.width, y = box.top + ((1 - at.y) / 2) * box.height;
        left = Math.min(left, x); right = Math.max(right, x); top = Math.min(top, y); bottom = Math.max(bottom, y);
      }
      return { left, top, width: right - left, height: bottom - top };
    },
    pcPicture: () => bios.picture(),
    into(which) {
      into = which;
      wake();
    },
    drive(on) {
      driving = on;
      if (on) keyed = hovered = null;
      wake();
    },
    menuMove: (by) => dashboard.menuMove(by),
    menuSelect: (i) => { dashboard.select(i); wake(); },
    press() {
      dashboard.press();
      if (anim.done) sound.cue("select");
      wake();
    },
    whenInside(then) {
      let done = false;
      const once = () => { if (!done) { done = true; then(); } };
      if (flatShare >= 0.999 || still) { once(); return; }
      insideWaits.push(once);
      setTimeout(once, 600);
    },
    power(on) {
      if (powered === on) return;
      powered = on;
      clearTimeout(powerTimer);
      if (!on) {
        tube?.power(false);
        powerTimer = setTimeout(() => {
          consoleOn = false;
          sound.xbox(false);
          wake();
        }, POWER_DOWN * 1000);
      } else if (consoleOn) {
        tube?.power(true);
      } else {
        // The console was off: it boots again, animation and all.
        consoleOn = true;
        clearTimeout(animTimer);
        Object.assign(anim, { started: false, done: false, cut: 0 });
        tube?.power(true);
        startAnim();
      }
      wake();
    },
    film() {
      endFilm();
      // The tube keeps what it shows (the setup screen) until the first
      // frame; a later film, or `end`, before then means it never takes it.
      const turn = ++filmTurn;
      let mine: { texture: THREE.DataTexture; glow: THREE.Color } | null = null;
      return {
        frame(rgba, width, height) {
          if (turn !== filmTurn || (mine && film !== mine)) return;
          if (!mine) {
            mine = { texture: new THREE.DataTexture(new Uint8Array(4), 1, 1), glow: new THREE.Color(0, 0, 0) };
            film = mine;
            if (!anim.done) animOver();
          }
          const img = mine.texture.image as { data: Uint8Array; width: number; height: number };
          if (img.width !== width || img.height !== height) {
            mine.texture.dispose();
            mine.texture = new THREE.DataTexture(rgba, width, height);
            mine.texture.colorSpace = THREE.SRGBColorSpace;
            mine.texture.flipY = true;
            mine.texture.minFilter = mine.texture.magFilter = THREE.LinearFilter;
            if (tube) tube.material.uniforms.picture!.value = mine.texture;
          } else {
            img.data = rgba;
          }
          mine.texture.needsUpdate = true;
          filmGlow(mine.glow, rgba);
          wake();
        },
        end() {
          if (turn === filmTurn) filmTurn++;
          if (mine && film === mine) endFilm();
        },
      };
    },
    feed(frame) {
      const last = fed?.image as ImageBitmap | undefined;
      if (!frame) {
        if (!fed) return;
        fed.dispose();
        last?.close();
        fed = null;
        if (tube) tube.material.uniforms.picture!.value = film?.texture ?? dashboard.texture;
        wake();
        return;
      }
      if (!fed || last?.width !== frame.width || last.height !== frame.height) {
        // A new size: a new texture (its storage is sized once). The worker
        // flips the frame (gameWorker.ts, `picture`), so rows come bottom first as the tube reads them.
        fed?.dispose();
        fed = new THREE.Texture(frame);
        fed.colorSpace = THREE.SRGBColorSpace;
        fed.minFilter = fed.magFilter = THREE.LinearFilter;
        fed.generateMipmaps = false;
        fed.flipY = false;
        if (tube) tube.material.uniforms.picture!.value = fed;
      } else {
        fed.image = frame;
      }
      if (last !== frame) last?.close();
      fed.needsUpdate = true;
      wake();
    },
    couch(on) {
      onCouch = on;
      wake();
    },
    pc(on) {
      if (on) bios.start(); else bios.stop();
      sound.pcPower(on);
      wake();
    },
    cover(on) {
      if (on) { hovered = null; surface.style.cursor = ""; tip.show(null); }
      shade.set(on);
    },
    lamp(on) {
      lampOn = on;
      wake();
    },
    set(next) {
      state = next;
      // A disc going in while the boot animation plays cuts it short.
      if (!anim.done && !noDisc(next.phase)) cutAnim();
      dashboard.set(next);
      wake();
    },
    stop() {
      stopped = true;
      cancelAnimationFrame(raf);
      clearTimeout(animTimer);
      clearTimeout(powerTimer);
      film?.texture.dispose();
      film = null;
      (fed?.image as ImageBitmap | undefined)?.close();
      fed?.dispose();
      fed = null;
      anim.texture?.dispose();
      anim.video?.remove();
      surface.removeEventListener("pointermove", onMove);
      surface.removeEventListener("pointerleave", onLeave);
      surface.removeEventListener("click", onClick);
      surface.style.cursor = "";
      window.removeEventListener("pointerdown", onGesture);
      window.removeEventListener("keydown", onGesture);
      document.removeEventListener("visibilitychange", visible);
      removeEventListener("gamepadconnected", wake);
      removeEventListener("gamepaddisconnected", wake);
      canvas.removeEventListener("webglcontextlost", contextLost);
      canvas.removeEventListener("webglcontextrestored", contextRestored);
      sizes.disconnect();
      sound.dispose();
      for (const d of disposables) d.dispose();
      renderer.dispose();
    },
  };
}
