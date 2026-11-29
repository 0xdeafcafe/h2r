// The home screen's backdrop and its menu: a living room around 2002 by
// lamplight, a CRT on a walnut bench, an Xbox beside it, a beige PC humming
// on a desk in the corner. The room is modelled and
// its light baked in Blender (play/scripts/room.py); this file loads it,
// puts the dashboard on the tube, and moves the tray, the lights and the
// camera to follow what the page is doing. See docs/runtime/web-room.md.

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
import {
  ATTENTION, IDLE, TIERS, actFor, approach, bob, lower, pickTier, restOn, ringLight, trayOut, viewOf,
  type Act, type RoomState, type Target, type Tier, type View,
} from "./roomState";

export interface Room {
  /** Stops drawing and frees the GPU memory. */
  stop(): void;
  /** Something covers the room (the disc report): draw a third of the frames. */
  cover(on: boolean): void;
  /** What the page is doing. */
  set(state: RoomState): void;
  readonly sound: RoomSound;
  /** The dashboard's picture as it is now, as a PNG data URL (play/scripts/room-shots.mjs). */
  picture(): string;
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
function gameDisc(): THREE.Mesh {
  const disc = new THREE.Mesh(
    new THREE.RingGeometry(0.0075, 0.06, 64).rotateX(-Math.PI / 2),
    new THREE.MeshPhysicalMaterial({ color: 0xb9c2b4, metalness: 1, roughness: 0.22, iridescence: 1, iridescenceIOR: 1.8, transparent: true, opacity: 0 }),
  );
  disc.position.y = 0.0012;
  disc.visible = false;
  return disc;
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
  const targets: { object: THREE.Object3D; target: Target }[] = [];
  const centres: Partial<Record<Target, THREE.Vector3>> = {};
  const disposables: { dispose(): void }[] = [dashboard];

  // A warm key from the table lamp and the tube's own light, for the console's gloss.
  const lamp = new THREE.PointLight(0xff9448, 0.9, 0, 2);
  lamp.position.set(2.05, 1.03, 0.42);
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
        const part = o.name === "tray" || o.parent?.name === "tray" ? "tray" : o.name === "eject" || o.name === "ring" ? "eject" : "console";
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
    }
    scene.add(consoleRoot);
    centres.console = vec(layout.xbox.at).add(new THREE.Vector3(0, 0.05, 0.04));
    centres.tray = centres.eject = centres.console;

    if (TIERS[tier].depthOfField) { post = createPost(renderer); disposables.push(post); }
    live = true;
    snap();
    resize();
    tube?.power(true);
    wake();
  });
  loaded.catch((error) => {
    console.warn("Could not load the room", error);
    if (!stopped) events.failed?.();
  });

  // ---- the camera -------------------------------------------------------
  const views = () => (camera.aspect < 0.8 ? layout.portrait : layout.views) as unknown as Record<View, Pose>;
  const eye = new THREE.Vector3(), aim = new THREE.Vector3(), lean = new THREE.Vector3();
  let fov = 38, focus = 2.5;
  const pointer = new THREE.Vector2(), drift = new THREE.Vector2();
  let hovered: Target | null = null, hoveredRow = -1;

  /** Put the camera, tray and picture where the state has them, without the journey. */
  function snap() {
    const v = views()[viewOf(state.phase)];
    eye.copy(vec(v.pos));
    aim.copy(vec(v.at));
    fov = v.fov;
    trayAt = trayGoal = trayOut(state.phase) ? 1 : 0;
    discAt = trayAt ? 0 : 1;
    focus = eye.distanceTo(centres[restOn(state.phase)] ?? aim);
  }

  function place(seconds: number, dt: number) {
    const v = views()[viewOf(state.phase)];
    const travel = still ? 0 : ATTENTION.travelTime / 3;
    for (const axis of ["x", "y", "z"] as const) {
      eye[axis] = approach(eye[axis], v.pos[axis === "x" ? 0 : axis === "y" ? 1 : 2], dt, travel);
    }
    // The aim leans toward what the pointer is on, and the lens focuses there.
    const rest = centres[restOn(state.phase)];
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

  function under(): { target: Target; row: number } | null {
    if (!live) return null;
    ray.setFromCamera(pointer, camera);
    const hits = ray.intersectObjects(targets.map((t) => t.object), false);
    const hit = hits[0];
    if (!hit) return null;
    const target = targets.find((t) => t.object === hit.object)!.target;
    const row = target === "screen" && hit.uv ? dashboard.rowAt(hit.uv.x, 1 - hit.uv.y) : -1;
    return { target, row };
  }

  function look() {
    pointerMoved = false;
    const found = under();
    const next = found?.target ?? null;
    const row = found?.row ?? -1;
    if (row !== hoveredRow) {
      hoveredRow = row;
      if (row >= 0 && !state.rows[row]?.off) events.hover?.(row);
    }
    hovered = next;
    const acts = found && (row >= 0 ? !state.rows[row]?.off : actFor(found.target, state.phase) !== null);
    surface.style.cursor = acts ? "pointer" : "";
  }

  const onMove = (e: PointerEvent) => {
    if (!within(e)) { if (hovered) { hovered = null; hoveredRow = -1; surface.style.cursor = ""; } return; }
    const box = canvas.getBoundingClientRect();
    pointer.set(((e.clientX - box.left) / box.width) * 2 - 1, -((e.clientY - box.top) / box.height) * 2 + 1);
    pointerMoved = true;
    wake();
  };
  const onLeave = () => { hovered = null; hoveredRow = -1; pointer.set(0, 0); wake(); };
  const onClick = (e: MouseEvent) => {
    if (!within(e) || covered) return;
    const box = canvas.getBoundingClientRect();
    pointer.set(((e.clientX - box.left) / box.width) * 2 - 1, -((e.clientY - box.top) / box.height) * 2 + 1);
    camera.updateMatrixWorld();
    const found = under();
    if (!found) return;
    if (found.row >= 0 && state.phase !== "title") {
      if (!state.rows[found.row]?.off) { sound.cue("select"); events.pick?.(found.row); }
      return;
    }
    const act = actFor(found.target, state.phase);
    if (act) events.act?.(act);
  };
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

    // The tray waits a beat for the disc to land, then runs; the disc leaves once the tray is out.
    const goal = trayOut(state.phase) ? 1 : 0;
    if (goal !== trayGoal && (goal === 1 || discAt > 0.9 || still)) {
      trayGoal = goal;
      sound.tray(goal === 1);
    }
    trayAt = approach(trayAt, trayGoal, dt, still ? 0 : 0.22);
    const wantDisc = goal === 0 ? 1 : trayAt > 0.97 ? 0 : discAt;
    discAt = approach(discAt, wantDisc, dt, still ? 0 : 0.09);
    const tray = consoleParts.tray;
    if (tray) tray.position.z = trayHome + layout.xbox.trayTravel * trayAt;
    if (disc) {
      disc.visible = discAt > 0.02;
      (disc.material as THREE.MeshPhysicalMaterial).opacity = discAt;
      disc.position.y = 0.0012 + (1 - discAt) * 0.03;
      disc.rotation.y = trayAt < 0.02 && !still ? seconds * 2.2 : 0;
    }
    const ring = consoleParts.ring?.material as THREE.MeshStandardMaterial | undefined;
    if (ring) { ring.emissive.setRGB(...ringLight(state.phase, seconds)); ring.emissiveIntensity = 3; }
    const jewel = consoleParts.jewel?.material as THREE.MeshStandardMaterial | undefined;
    if (jewel) jewel.emissiveIntensity = 0.3 + (still ? 0 : 0.06 * Math.sin(seconds * 1.3));

    // The picture, and its light on the room.
    const every = TIERS[tier].screenEvery;
    if (frames % every === 0) dashboard.update(seconds, dt * every);
    tube?.update(seconds, dt);
    const on = tube?.level ?? 0;
    if (on > 0 && !wasOn) sound.thump();
    wasOn = on > 0;
    sound.tv(on);
    const lit = on * on * layout.screen.gain;
    tvLight.value.copy(dashboard.glow).multiplyScalar((lit * layout.lightmap.tvBoost) / layout.lightmap.tvScale);
    tubeLamp.color.copy(dashboard.glow);
    tubeLamp.intensity = lit * 0.6;
    led?.color.setRGB(on > 0.5 ? 0.02 : 0.5, on > 0.5 ? 0.6 : 0, 0);

    place(seconds, dt);
    if (post) post.render(scene, camera, focus, still ? 0 : seconds);
    else renderer.render(scene, camera);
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

  // Rest while the tab is hidden or the GPU context is lost.
  const visible = () => {
    cancelAnimationFrame(raf);
    raf = 0;
    last = 0;
    slow = counted = 0;
    sound.pause(document.hidden);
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
    cover(on) {
      covered = on;
      slow = counted = 0;
      if (on) { hovered = null; surface.style.cursor = ""; }
      wake();
    },
    set(next) {
      if (next.sel !== state.sel && next.phase === state.phase && next.rows.length === state.rows.length) sound.cue("move");
      state = next;
      dashboard.set(next);
      wake();
    },
    stop() {
      stopped = true;
      cancelAnimationFrame(raf);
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
