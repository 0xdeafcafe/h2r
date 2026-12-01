// The original Xbox dashboard as a three.js scene (docs/live/web/xdash.md).
// Scene units, poses and colours are the retail scene's (THIRD_PARTIES.md);
// every mesh and shader is this project's own.

import * as THREE from "three";
import { type AccountsScreen, createAccountsScreen, sampleAccounts } from "./accounts";
import { type CdPlayerScreen, createCdPlayerScreen } from "./cdPlayer";
import { CD_PLAYER_LEVEL } from "./cdPlayerLayout";
import { type CodeScreen, createCodeScreen } from "./code";
import { createLiveScreen, LIVE_LEVEL, type LiveScreen } from "./live";
import { createGamesScreen, type GamesScreen, sampleGames } from "./games";
import { createLayers, type Layers } from "./layer";
import { createLevels, fadeWithLevel, type Level } from "./level";
import { createMainMenu } from "./menu";
import { dataText } from "./kit";
import { liveMessageDepth, matchScale, NOTICE_NODES, noticeAnchor, noticeDrop, noticeLines } from "./notice";
import { BODY_CAP } from "./text";
import { createKeyboard, type Keyboard } from "./keyboard";
import { createMessage, type Message } from "./message";
import { createSettingsScreen, type SettingsScreen } from "./settings";
import { createWaitLayer } from "./wait";
import { createWall } from "./wall";

/** The screens the scene has: the main menu and the menus behind it (the
 * Games screen; the account List, retail's account selection; the code
 * level, retail's passcode verify level, where CREATE ACCOUNT? asks; and the
 * ACCOUNT screen, retail's Live Today level; the Settings screen), the
 * Audio CD player, where a game's install shows, and the launcher, the
 * black a game starts out of. */
export type XdashScreen = "menu" | "games" | "accounts" | "code" | "account" | "settings" | "cd" | "launch";

/** The dashboard as a scene and camera, for a renderer of the caller's
 * (the room's TV draws it into its own target). */
export interface XdashScene {
  readonly camera: THREE.PerspectiveCamera;
  readonly scene: THREE.Scene;
  /** Run the scene to the clock (seconds): sway, pulses, moves, drift. */
  update(seconds: number): void;
  /** The main menu's words, top to bottom (4 or 5), and for each item the
   * word it can crossfade to (`blendWords`), if any; rebuilds the menu,
   * on item `selected` when given (the caller's pick by identity, taken even
   * while a layer owns the input), else on the old index, clamped. */
  setItems(words: readonly string[], others?: readonly string[], selected?: number): void;
  /** How far the main menu's other words (`setItems`) have crossfaded in
   * over its own, 0 to 1. */
  blendWords(k: number): void;
  /** The selected item, 0 at the top. */
  readonly selected: number;
  /** Up (-1) or down (+1) the main menu; false when it can't move. */
  move(by: -1 | 1): boolean;
  /** Select item `i`, 0 at the top. */
  select(i: number): void;
  /** Each item's bar on the picture, as boxes from 0 to 1 (y down). */
  bars(): Box[];
  /** The orb on the picture, as a box from 0 to 1 (y down). */
  orb(): Box;
  /** The server's line and the message of the day, drawn on the main menu
   * left of the A pod (notice.ts); empty strings draw nothing. */
  setNotice(server: string, motd: string): void;
  /** The A button on the main menu. */
  press(): void;
  /** The current screen's A and B pods on the picture (the main menu has
   * only A), for the page's buttons over them; none while moving. */
  pods(): { key: "A" | "B"; box: Box }[];
  /** The pointer on a pod of the current screen (null for none). */
  hoverPod(key: "A" | "B" | null): void;
  /** Fly the main menu in, as after boot. */
  attract(): void;
  /** The screen now current (the one shown, or being gone to). */
  readonly screen: XdashScreen;
  /** Whether a move between screens is under way (input waits for it). */
  readonly moving: boolean;
  /** Go to a screen: the retail level change (level.ts), a second long.
   * For the account List, `row` is the row the highlight starts on
   * (accounts.ts `firstRow`). */
  goTo(screen: XdashScreen, row?: string | null): void;
  /** Called once a move between screens ends, with the screen arrived at. */
  onArrive: ((screen: XdashScreen) => void) | null;
  /** The Games screen (made on first use). */
  games(): GamesScreen;
  /** The account List (made on first use). */
  accounts(): AccountsScreen;
  /** The code level (made on first use). */
  code(): CodeScreen;
  /** The Audio CD player (made on first use). */
  cd(): CdPlayerScreen;
  /** The ACCOUNT screen, the Live Today level (made on first use). */
  account(): LiveScreen;
  /** The Settings screen (made on first use, with no rows until `setItems`). */
  settings(): SettingsScreen;
  /** Where meshes land on the picture, as a box from 0 to 1 (y down). */
  boxOf(meshes: THREE.Mesh[]): Box;
  /** The overlay layers over the current level (layer.ts): Keyboard,
   * Message, then Wait. While one is shown it owns the input (moves, presses, pods, the
   * Games screen's input all do nothing) and the camera stays where it is. */
  readonly layers: Layers;
  /** The on-screen keyboard overlay (keyboard.ts): ShowKeyboard. */
  readonly keyboard: Keyboard;
  /** The message overlay (message.ts): TellUser, AskQuestion, BlockUser. */
  readonly message: Message;
  /** How much taller than the viewpoint's own the view is (1 or more): a
   * window taller than 4:3 sees more above and below, never less across
   * (`lens`). */
  tall: number;
}

/** A box on the picture, from 0 to 1 across and down. */
export interface Box { x0: number; y0: number; x1: number; y1: number }

/** The dashboard on a canvas of its own. */
export interface Xdash extends XdashScene {
  /** The canvas it draws to. */
  readonly canvas: HTMLCanvasElement;
  render(seconds: number): void;
  resize(width: number, height: number): void;
  /** Compile every shader the main menu, the Games screen, the account List
   * and the CD player use, off the main thread where the GPU allows, so
   * neither their first frame nor the flights between them wait on it; off
   * the page, draw a frame of them too. */
  warm(): Promise<void>;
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
/** The canvas's pixel ratio: at most `max`, stepping down by `step` to no
 * lower than `min` when more than a quarter of `window` frames take longer
 * than `longFrame` ms. */
export const RATIO = { max: 2, min: 1, step: 0.25, window: 60, longFrame: 18 };

/** The aspect in the dashboard's widescreen mode, for a wide picture. */
export const ASPECT_WIDE = 1.875;
/** The picture's shape (width / height) from which the widescreen aspect is used. */
export const WIDE_FROM = 1.6;
/** The retail picture's shape, 4:3. A window narrower than it keeps the
 * retail view across and sees more above and below (`lens`). */
export const RETAIL_SHAPE = 4 / 3;

/** The projection for a picture of `shape` (width / height): its aspect,
 * and how much taller the view is than the viewpoint's (`tall`, the factor
 * on tan(fov / 2)). From 4:3 to WIDE_FROM it is the retail 1.5, stretched
 * as the retail picture is; wider, the widescreen 1.875; narrower, the 4:3
 * view across with the same stretch, and taller to fill the window. */
export function lens(shape: number): { aspect: number; tall: number } {
  if (shape >= WIDE_FROM) return { aspect: ASPECT_WIDE, tall: 1 };
  if (shape >= RETAIL_SHAPE) return { aspect: ASPECT, tall: 1 };
  return { aspect: (ASPECT / RETAIL_SHAPE) * shape, tall: RETAIL_SHAPE / shape };
}

export function pose(camera: THREE.PerspectiveCamera, at: Viewpoint, into: THREE.Quaternion): void {
  camera.position.set(...at.position);
  const [x, y, z, angle] = at.orientation;
  into.setFromAxisAngle(new THREE.Vector3(x, y, z).normalize(), angle);
  camera.fov = THREE.MathUtils.radToDeg(at.fov);
  camera.updateProjectionMatrix();
}

export function createXdashScene(words?: readonly string[]): XdashScene {
  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(60, ASPECT, 0.1, 1000);
  const drift = new THREE.Euler();
  const wobble = new THREE.Quaternion();
  // The main menu's level: its shell (the wall) and the menu.
  const mainGroup = new THREE.Group();
  mainGroup.name = "mainMenuLevel";
  scene.add(mainGroup);
  const main: Level = { name: "menu", group: mainGroup, viewpoint: MAIN_MENU, alpha: { value: 1 } };
  const wall = createWall();
  mainGroup.add(wall.group);
  let menu = createMainMenu(2, words);
  /** The main menu's other words' share (`blendWords`), kept across `setItems`. */
  let blend = 0;
  mainGroup.add(menu.group);
  fadeWithLevel(mainGroup, main.alpha);
  const levels = createLevels(camera, main);
  const layers = createLayers();
  // In the retail file's order (x_default.xap): the keyboard, the message,
  // then the wait cursor, so a message shows over the keyboard.
  const keyboard = createKeyboard();
  layers.add(keyboard.layer);
  const message = createMessage();
  layers.add(message.layer);
  layers.add(createWaitLayer());
  const owned = () => layers.owner !== null;
  let games: GamesScreen | null = null;
  const gamesScreen = () => {
    if (!games) {
      games = createGamesScreen(sampleGames());
      scene.add(games.level.group);
      levels.add(games.level);
      // A shown layer owns the input (layer.ts).
      const g = games, act = g.act.bind(g), point = g.point.bind(g);
      g.act = (input, at) => (owned() ? { kind: "none" } : act(input, at));
      g.point = (target, at) => { if (!owned()) point(target, at); };
    }
    return games;
  };
  let accounts: AccountsScreen | null = null;
  const accountsScreen = () => {
    if (!accounts) {
      accounts = createAccountsScreen(sampleAccounts());
      scene.add(accounts.level.group);
      levels.add(accounts.level);
      // A shown layer owns the input (layer.ts).
      const a = accounts, act = a.act.bind(a), point = a.point.bind(a), scroll = a.scroll.bind(a);
      a.act = (input, at) => (owned() ? { kind: "none" } : act(input, at));
      a.point = (b) => (owned() ? false : point(b));
      a.scroll = (by) => (owned() ? false : scroll(by));
    }
    return accounts;
  };
  let code: CodeScreen | null = null;
  const codeScreen = () => {
    if (!code) {
      code = createCodeScreen();
      scene.add(code.level.group);
      levels.add(code.level);
      // A shown layer owns the input (layer.ts).
      const c = code, act = c.act.bind(c), point = c.point.bind(c);
      c.act = (input, at) => (owned() ? { kind: "none" } : act(input, at));
      c.point = (i) => (owned() ? false : point(i));
    }
    return code;
  };
  let cd: CdPlayerScreen | null = null;
  const cdScreen = () => {
    if (!cd) {
      cd = createCdPlayerScreen();
      scene.add(cd.level.group);
      levels.add(cd.level);
      // A shown layer owns the input (layer.ts).
      const c = cd, act = c.act.bind(c);
      c.act = (input, at) => (owned() ? { kind: "none" } : act(input, at));
    }
    return cd;
  };
  // The launcher, theLauncherLevel (default.xap:3311-3359) [data]: the
  // level a disc's title launches from. Retail binds the Xbox logo's
  // background there (not in our set) and sleeps 1.1 s before LaunchDisc;
  // ours draws nothing, so the picture is the clear colour, black, until the
  // game's intro or its picture takes the screen. Seen from the CD player's
  // viewpoint, so the change to it is the crossfade to black alone.
  const launchGroup = new THREE.Group();
  launchGroup.name = "launcherLevel";
  scene.add(launchGroup);
  const launch: Level = { name: "launch", group: launchGroup, viewpoint: CD_PLAYER_LEVEL.viewpoint, alpha: { value: 0 } };
  levels.add(launch);
  let account: LiveScreen | null = null;
  const accountScreen = () => {
    if (!account) {
      account = createLiveScreen();
      scene.add(account.level.group);
      levels.add(account.level);
    }
    return account;
  };
  let settings: SettingsScreen | null = null;
  const settingsScreen = () => {
    if (!settings) {
      settings = createSettingsScreen([]);
      scene.add(settings.level.group);
      levels.add(settings.level);
      // A shown layer owns the input (layer.ts).
      const act = settings.act.bind(settings);
      settings.act = (input, at) => (owned() ? { kind: "none" } : act(input, at));
    }
    return settings;
  };
  const levelOf = (s: XdashScreen) => (s === "games" ? gamesScreen().level : s === "accounts" ? accountsScreen().level : s === "code" ? codeScreen().level : s === "account" ? accountScreen().level : s === "settings" ? settingsScreen().level : s === "cd" ? cdScreen().level : s === "launch" ? launch : main);
  const nameOf = (l: Level): XdashScreen => (l === main ? "menu" : l === launch ? "launch" : l === accounts?.level ? "accounts" : l === code?.level ? "code" : l === account?.level ? "account" : l === settings?.level ? "settings" : l === cd?.level ? "cd" : "games");
  let now = 0;
  const box = new THREE.Box3(), p = new THREE.Vector3();
  /** Where meshes land on the picture: their bounding boxes' corners, projected. */
  const boxOf = (meshes: THREE.Mesh[], seen: THREE.Camera = camera): Box => {
    const out = { x0: 1, y0: 1, x1: 0, y1: 0 };
    for (const m of meshes) {
      if (!m.geometry.boundingBox) m.geometry.computeBoundingBox();
      box.copy(m.geometry.boundingBox!).applyMatrix4(m.matrixWorld);
      for (let c = 0; c < 8; c++) {
        p.set(c & 1 ? box.max.x : box.min.x, c & 2 ? box.max.y : box.min.y, c & 4 ? box.max.z : box.min.z).project(seen);
        const x = (p.x + 1) / 2, y = (1 - p.y) / 2;
        out.x0 = Math.min(out.x0, x); out.x1 = Math.max(out.x1, x);
        out.y0 = Math.min(out.y0, y); out.y1 = Math.max(out.y1, y);
      }
    }
    return out;
  };
  // The server's line and the message of the day (notice.ts): placed once
  // the menu is at rest, from the menu's viewpoint without its drift, in
  // the plane through the A pod facing that viewpoint. The lens (aspect and
  // `tall`) scales the picture across and up alike for every point, so the
  // place holds at every window shape; the words scale with the menu.
  const notice = new THREE.Group();
  notice.name = "notice";
  mainGroup.add(notice);
  let noticeText = { server: "", motd: "" };
  let noticeDirty = false;
  const still = new THREE.PerspectiveCamera(60, ASPECT, 0.1, 1000);
  const buildNotice = () => {
    noticeDirty = false;
    for (const c of [...notice.children]) {
      notice.remove(c);
      const m = c as THREE.Mesh;
      m.geometry?.dispose();
      const mat = m.material as THREE.ShaderMaterial | undefined;
      (mat?.uniforms?.map?.value as THREE.Texture | undefined)?.dispose();
      mat?.dispose();
    }
    const { server, motd } = noticeText;
    const pod = menu.named.get("Main_select_pod_outer");
    if ((!server && !motd) || !pod) return;
    pose(still, MAIN_MENU, still.quaternion);
    still.updateMatrixWorld();
    scene.updateMatrixWorld();
    const podMeshes: THREE.Mesh[] = [];
    pod.traverse((o) => { if (o instanceof THREE.Mesh) podMeshes.push(o); });
    const a = noticeAnchor(boxOf(menu.orb(), still), boxOf(podMeshes, still));
    const ahead = new THREE.Vector3(0, 0, -1).applyQuaternion(still.quaternion);
    const across = new THREE.Vector3(1, 0, 0).applyQuaternion(still.quaternion);
    const centre = new THREE.Box3();
    for (const m of podMeshes) {
      if (!m.geometry.boundingBox) m.geometry.computeBoundingBox();
      centre.union(box.copy(m.geometry.boundingBox!).applyMatrix4(m.matrixWorld));
    }
    const depth = centre.getCenter(new THREE.Vector3()).sub(still.position).dot(ahead);
    const onPlane = (x: number, y: number) => {
      const ray = new THREE.Vector3(x * 2 - 1, 1 - y * 2, 0.5).unproject(still).sub(still.position).normalize();
      return ray.multiplyScalar(depth / ray.dot(ahead)).add(still.position);
    };
    const left = onPlane(a.x0, a.y), right = onPlane(a.x1, a.y);
    const k = matchScale(LIVE_LEVEL.viewpoint, liveMessageDepth(), MAIN_MENU, depth);
    const up = new THREE.Vector3(0, 1, 0).applyQuaternion(still.quaternion);
    const lowest = Math.max(...menu.bars().map((b) => boxOf(b, still).y1));
    const limit = onPlane(a.x0, lowest).sub(left).dot(up);
    notice.position.copy(left);
    notice.quaternion.copy(still.quaternion);
    const lines = noticeLines(server, motd, k, right.sub(left).dot(across));
    const drop = lines.length ? noticeDrop(lines[0]!.y + BODY_CAP * lines[0]!.scale, limit) : 0;
    for (const l of lines) {
      const m = dataText(l.text, NOTICE_NODES.material);
      m.scale.setScalar(BODY_CAP * l.scale);
      m.position.y = l.y + drop;
      m.renderOrder = 1000;
      notice.add(m);
    }
    fadeWithLevel(notice, main.alpha);
  };
  // The data face's widths change once it has loaded: wrap again.
  void (typeof document !== "undefined" ? document.fonts?.ready : undefined)?.then(() => { noticeDirty = true; });
  const api: XdashScene = {
    camera,
    scene,
    get selected() { return menu.selected; },
    get screen() { return nameOf(levels.current); },
    get moving() { return levels.moving; },
    onArrive: null,
    goTo(s, row) {
      const level = levelOf(s);
      if (level === levels.current || owned()) return;
      if (s === "games") gamesScreen().enter(now);
      if (s === "accounts") accountsScreen().enter(now, row);
      if (s === "settings") settingsScreen().enter(now);
      if (s === "menu") levels.goBackTo(level, now); else levels.goTo(level, now);
    },
    games: gamesScreen,
    accounts: accountsScreen,
    code: codeScreen,
    cd: cdScreen,
    account: accountScreen,
    settings: settingsScreen,
    boxOf(meshes) {
      scene.updateMatrixWorld();
      camera.updateMatrixWorld();
      return boxOf(meshes);
    },
    setItems(next, others, selected) {
      const keep = Math.max(0, Math.min(selected ?? menu.selected, next.length - 1));
      const blended = blend;
      mainGroup.remove(menu.group);
      // The menu's own materials and its words' quads and textures; the
      // parts' geometry is shared and cached (parts.ts).
      menu.group.traverse((o) => {
        if (!(o instanceof THREE.Mesh)) return;
        const m = o.material as THREE.ShaderMaterial;
        (m.uniforms?.map?.value as THREE.Texture | undefined)?.dispose();
        m.dispose();
        if (o.geometry instanceof THREE.PlaneGeometry) o.geometry.dispose();
      });
      menu = createMainMenu(2, next, keep, others);
      menu.blend(blended);
      mainGroup.add(menu.group);
      fadeWithLevel(menu.group, main.alpha);
    },
    blendWords(k) { blend = k; menu.blend(k); },
    move: (by) => (levels.moving || owned() || levels.current !== main ? false : menu.move(now, by)),
    select: (i) => { if (!owned()) menu.select(now, i); },
    bars() {
      scene.updateMatrixWorld();
      camera.updateMatrixWorld();
      return menu.bars().map((m) => boxOf(m));
    },
    orb() {
      scene.updateMatrixWorld();
      camera.updateMatrixWorld();
      return boxOf(menu.orb());
    },
    press: () => { if (!owned()) menu.press(now); },
    pods() {
      if (levels.moving || owned()) return [];
      scene.updateMatrixWorld();
      camera.updateMatrixWorld();
      if (levels.current === main) return [{ key: "A", box: boxOf(menu.pod()) }];
      if (levels.current === launch) return [];
      if (account && levels.current === account.level) {
        const p = account.pods();
        return [{ key: "B" as const, box: boxOf(p.B) }, { key: "A" as const, box: boxOf(p.A) }];
      }
      const on = levels.current === accounts?.level ? accountsScreen() : levels.current === code?.level ? codeScreen() : levels.current === cd?.level ? cdScreen() : levels.current === settings?.level ? settingsScreen() : gamesScreen();
      return on.targets().filter((t) => t.key === "A" || t.key === "B").map((t) => ({ key: t.key as "A" | "B", box: boxOf(t.meshes) }));
    },
    hoverPod(key) {
      if (owned()) key = null;
      menu.hover(key === "A" && levels.current === main);
      if (games) games.hover(levels.current === games.level ? key : null);
      if (accounts) accounts.hover(levels.current === accounts.level ? key : null);
      if (code) code.hover(levels.current === code.level ? key : null);
      if (cd) cd.hover(levels.current === cd.level ? key : null);
      if (settings) settings.hover(levels.current === settings.level ? key : null);
      if (account) account.hover(levels.current === account.level ? key : null);
    },
    setNotice(server, motd) {
      if (server === noticeText.server && motd === noticeText.motd) return;
      noticeText = { server, motd };
      noticeDirty = true;
    },
    attract: () => menu.attract(now),
    tall: 1,
    layers,
    keyboard,
    message,
    update(seconds) {
      now = seconds;
      levels.advance(seconds);
      layers.advance(seconds);
      if (mainGroup.visible) {
        wall.advance(seconds);
        menu.advance(seconds);
        notice.visible = menu.ready;
        if (noticeDirty && menu.ready) buildNotice();
      }
      if (games?.level.group.visible) { games.tall = api.tall; games.advance(seconds); }
      if (accounts?.level.group.visible) accounts.advance(seconds);
      if (code?.level.group.visible) code.advance(seconds);
      if (cd?.level.group.visible) cd.advance(seconds);
      if (account?.level.group.visible) account.advance(seconds);
      if (settings?.level.group.visible) settings.advance(seconds);
      const fov = THREE.MathUtils.radToDeg(2 * Math.atan(Math.tan(levels.current.viewpoint.fov / 2) * api.tall));
      if (camera.fov !== fov) { camera.fov = fov; camera.updateProjectionMatrix(); }
      const t = seconds * 0.25;
      const deg = THREE.MathUtils.degToRad(WOBBLE);
      drift.set(Math.sin(t * Math.PI) * deg, Math.sin((t * Math.PI) / 2) * deg, 0, "YXZ");
      camera.position.copy(levels.eye.position);
      camera.quaternion.copy(levels.eye.quaternion).multiply(wobble.setFromEuler(drift));
    },
  };
  levels.onArrive = (l) => api.onArrive?.(nameOf(l));
  return api;
}

export function createXdash(canvas: HTMLCanvasElement, words?: readonly string[]): Xdash {
  // Straight to the canvas (docs/live/web/xdash.md, "The frame"): nothing
  // writes depth, so the context has none.
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: true, depth: false, stencil: false, powerPreference: "high-performance" });
  renderer.setClearColor(0x000000);
  const x = createXdashScene(words);
  // The pixel ratio steps down while frames run long (a big screen, a slow
  // GPU), and no lower than RATIO.min; it never steps back up in a session.
  let ratio = Math.min(devicePixelRatio, RATIO.max);
  renderer.setPixelRatio(ratio);
  let size: [number, number] = [1, 1];
  let lastFrame = 0, slow = 0, frames = 0;
  const governor = () => {
    const t = performance.now();
    const dt = t - lastFrame;
    lastFrame = t;
    if (dt > 100) return; // a hidden tab or a stall, not the GPU
    frames++;
    if (dt > RATIO.longFrame) slow++;
    if (frames < RATIO.window) return;
    if (slow > RATIO.window / 4 && ratio > RATIO.min) {
      ratio = Math.max(RATIO.min, ratio - RATIO.step);
      renderer.setPixelRatio(ratio);
      renderer.setSize(size[0], size[1], false);
    }
    frames = slow = 0;
  };
  return {
    get camera() { return x.camera; },
    get scene() { return x.scene; },
    get selected() { return x.selected; },
    get keyboard() { return x.keyboard; },
    get message() { return x.message; },
    get screen() { return x.screen; },
    get moving() { return x.moving; },
    get onArrive() { return x.onArrive; },
    set onArrive(f) { x.onArrive = f; },
    goTo: (s, row) => x.goTo(s, row),
    games: () => x.games(),
    accounts: () => x.accounts(),
    code: () => x.code(),
    cd: () => x.cd(),
    account: () => x.account(),
    settings: () => x.settings(),
    boxOf: (m) => x.boxOf(m),
    setItems: (w, o, s) => x.setItems(w, o, s),
    blendWords: (k) => x.blendWords(k),
    move: (by) => x.move(by),
    select: (i) => x.select(i),
    bars: () => x.bars(),
    orb: () => x.orb(),
    setNotice: (server, motd) => x.setNotice(server, motd),
    press: () => x.press(),
    pods: () => x.pods(),
    hoverPod: (k) => x.hoverPod(k),
    attract: () => x.attract(),
    update: (s) => x.update(s),
    get tall() { return x.tall; },
    set tall(k) { x.tall = k; },
    get layers() { return x.layers; },
    canvas,
    async warm() {
      // The Games screen, the List and the CD player are drawn only once flown to: shown for the compile.
      const others = [x.games().level.group, x.accounts().level.group, x.cd().level.group], was = others.map((g) => g.visible);
      const show = (on: boolean) => others.forEach((g, i) => { g.visible = on || was[i]!; });
      show(true);
      const done = renderer.compileAsync(x.scene, x.camera);
      show(false);
      await done;
      // A frame drawn finishes each program's first use and uploads the
      // textures, so the first frame shown has nothing left to wait on;
      // only off the page, where no one sees the screens at once.
      if (canvas.isConnected) return;
      show(true);
      renderer.render(x.scene, x.camera);
      show(false);
    },
    render(seconds) {
      governor();
      x.update(seconds);
      renderer.render(x.scene, x.camera);
      x.layers.draw(renderer, x.camera.aspect, x.tall);
    },
    resize(w, h) {
      size = [w, h];
      renderer.setSize(w, h, false);
      const l = lens(w / h);
      x.camera.aspect = l.aspect;
      x.tall = l.tall;
      x.camera.updateProjectionMatrix();
    },
    dispose() { renderer.dispose(); },
  };
}
