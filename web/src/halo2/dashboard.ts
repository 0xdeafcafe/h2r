// The picture on the room's TV: the site's dashboard itself, the replica of
// the original Xbox dashboard (createXdashScene, docs/live/web/xdash.md),
// drawn into a 640 x 480 target that ./crt.ts puts on the tube. In the room
// it shows the main menu with the site's items; while Halo 2 installs it
// flies to the Audio CD player (docs/live/web/xdash/cd-player.md), the
// install as the disc's tracks (installState.ts) and Halo 2's box art in
// the orb, and as the game launches to the launcher's black. Its message
// overlay (TellUser, AskQuestion) draws over them.
// See docs/apps/h2-web/web-room-tv.md, "The picture".

import * as THREE from "three";
import { BOX_ART_CROP } from "../dash/boxArt";
import type { CdView } from "../xdash/cdPlayer";
import { LEVEL_MOVE } from "../xdash/level";
import { ASPECT, ASPECT_WIDE, MAIN_MENU, WIDE_FROM, createXdashScene, type XdashScene } from "../xdash/scene";
import type { RoomState } from "./roomState";
import { siteUrl } from "./siteBlobs";
import { fitTarget } from "./fitTarget";

export const SCREEN_W = 640, SCREEN_H = 480;

/** How bright the picture is in the `title` phase, the room left alone:
 * dimmed as a set left on [by-eye]. */
export const TITLE_BRIGHT = 0.62;

/** The replica's lens on the TV (Dashboard `lens`): at `share` 0 its own,
 * aspect 1.5 across the 4:3 picture; at 1 the site's page's lens for a
 * window `window` wide per unit high (`createXdash`'s `resize`), spread so
 * the part of a glass `glass` wide per unit high that fills that window,
 * once the camera has gone into it, shows exactly the site's frame. Between,
 * the tangents of the half fields go straight from one to the other. `fov`
 * is the level's own field (radians), the main menu's unless given.
 * docs/apps/h2-web/web-room-tv.md, "The aspect's morph". */
export function tvLens(share: number, window: number, glass: number, fov = MAIN_MENU.fov): { fov: number; aspect: number } {
  const tall = Math.tan(fov / 2);
  const site = window >= WIDE_FROM ? ASPECT_WIDE : ASPECT;
  // How much of the glass's width and height the window shows once the glass just covers it.
  const across = Math.min(1, window / glass), down = Math.min(1, glass / window);
  const v = tall + (tall / down - tall) * share;
  const h = tall * ASPECT + ((tall * site) / across - tall * ASPECT) * share;
  return { fov: THREE.MathUtils.radToDeg(2 * Math.atan(v)), aspect: h / v };
}

/** The stretch of the lens's morph (`lens`'s share) over which the TV's
 * words crossfade into the site's (PLAY MORE into LIFE'S SHORT, `menuWords`):
 * while the camera is still moving and the whole menu is reshaping, and done
 * before the glass covers the window, so the picture handed over (and the
 * first one back out) is the site's word for word. By eye: the crossfade
 * hidden in the morph. */
export const WORDS_SWAP = [0.1, 0.6] as const;

/** The level the TV's replica shows for a state: the launcher's black
 * while the game launches, the CD player while there is an install to show,
 * the main menu otherwise. */
export function tvScreen(state: RoomState): "menu" | "cd" | "launch" {
  return state.launching ? "launch" : state.cd ? "cd" : "menu";
}

/** The replica's message overlay and what places its buttons on the
 * picture (messageDialog.ts): its camera's aspect, how much taller than
 * its level's its view is now (`lens`), and its clock. */
export interface TvReplica {
  readonly message: XdashScene["message"];
  readonly camera: { readonly aspect: number };
  readonly tall: number;
  clock(): number;
}

export interface Dashboard {
  /** The picture, 640 x 480. */
  readonly texture: THREE.Texture;
  /** The replica's message overlay, for the page's buttons over it. */
  readonly replica: TvReplica;
  set(state: RoomState): void;
  /** Put the replica on a level at once, its flight there run through. */
  startOn(screen: "games"): void;
  /** Draw a frame. `seconds` is the room's clock. */
  update(seconds: number, dt: number): void;
  /** The main menu's words, top to bottom, and the item selected (the site's,
   * `menuWords` and `keptMenu`), and the site's own words, which the TV's
   * crossfade into as the lens morphs to the site's (`WORDS_SWAP`, `lens`). */
  menu(words: readonly string[], selected: number, site?: readonly string[]): void;
  /** Up (-1) or down (+1) the main menu, stopping at the ends; the item now selected. */
  menuMove(by: -1 | 1): number;
  /** The replica's lens as the camera goes into the glass (`tvLens`):
   * `share` 0 is the TV's own framing, 1 the site's in a window `window`
   * wide per unit high, for a glass `glass` wide per unit high. */
  lens(share: number, window: number, glass: number): void;
  /** The main menu's select pod lights, as the site's A press lights it. */
  press(): void;
  /** Turn the main menu to item `i`, as the site's pointer does. */
  select(i: number): void;
  /** The main menu's item whose bar is at (`u`, `v`) on the picture (0 to
   * 1, `v` down), or null: for the pointer on the tube while it is driven. */
  barAt(u: number, v: number): number | null;
  /** The replica at the window's own sharpness, `width` x `height` device
   * pixels (0 for none), drawn as the site's page draws it, in display
   * colours, for the room's flat pass over the glass (room.ts). Kept but
   * not drawn unless `draw`; null while not drawn. */
  sharp(width: number, height: number, draw: boolean): { texture: THREE.Texture; bright: number } | null;
  /** The picture as a PNG data URL. */
  picture(): string;
  dispose(): void;
}

/** The dashboard drawn here is the one the tube shows. */
export function createDashboard(renderer: THREE.WebGLRenderer, still: boolean): Dashboard {
  const target = new THREE.WebGLRenderTarget(SCREEN_W, SCREEN_H, { samples: 4, depthBuffer: false, generateMipmaps: true, minFilter: THREE.LinearMipmapLinearFilter, magFilter: THREE.LinearFilter });
  target.texture.colorSpace = THREE.SRGBColorSpace;
  // One unit is one pixel: a quad lays the replica's own target on the picture.
  const camera = new THREE.OrthographicCamera(0, SCREEN_W, SCREEN_H, 0, -400, 400);
  const scene = new THREE.Scene();
  const bright = { value: 1 };

  const xdash = createXdashScene();
  let menuWords: string[] = [];
  let siteWords: string[] = [];
  /** The lens's share and shapes (Dashboard `lens`). */
  let lensAt = { share: 0, window: 4 / 3, glass: 4 / 3 };
  /** How much taller than its level's the replica's view is (TvReplica `tall`). */
  let tall = 1;
  const menuTarget = new THREE.WebGLRenderTarget(SCREEN_W, SCREEN_H, { samples: 4, depthBuffer: false });
  // The flat pass's picture (Dashboard `sharp`): the replica again, at the
  // window's size, drawn only while the room asks for it.
  let sharpTarget: THREE.WebGLRenderTarget | null = null, sharpDrawn = false;
  /** The size last asked of the sharp target (it may hold less: fitTarget). */
  let sharpWanted: [number, number] = [0, 0];
  const quad = new THREE.Mesh(new THREE.PlaneGeometry(SCREEN_W, SCREEN_H), new THREE.ShaderMaterial({
    uniforms: { picture: { value: menuTarget.texture }, bright },
    vertexShader: /* glsl */ `
      varying vec2 vUv;
      void main() { vUv = uv; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`,
    // The replica writes display colours; the picture holds linear light.
    fragmentShader: /* glsl */ `
      uniform sampler2D picture; uniform float bright; varying vec2 vUv;
      void main() { vec3 c = texture2D(picture, vUv).rgb; gl_FragColor = vec4(sRGBTransferEOTF(vec4(c, 1.0)).rgb * bright, 1.0); }`,
    depthTest: false,
    depthWrite: false,
  }));
  quad.position.set(SCREEN_W / 2, SCREEN_H / 2, 0);
  scene.add(quad);

  // The replica's clock: the page's, as the site's menu keeps it
  // (XdashMenu.tsx), so it sways and drifts alike on both sides of the
  // glass. Reduced motion holds it, but for a level change, which it jumps
  // past whole (`settle`).
  let held = 0;
  const clock = () => (still ? held : performance.now() / 1000);
  let gone = false;

  /** The level wanted (Dashboard `set`); the replica goes to it once no
   * message holds its input. */
  let wanted: "menu" | "cd" | "launch" = "menu";
  let cdKey = "";
  function settle() {
    if (xdash.screen === wanted || xdash.layers.owner) return;
    if (wanted === "cd") coverArt();
    xdash.goTo(wanted);
    if (still) held += LEVEL_MOVE.seconds + 0.1;
  }

  // Halo 2's box art in the CD player's orb (the owner's answer 2 on
  // boot-design-2 sheet 1): the room's cover (web-room-cover.md), its
  // square under the Xbox banner (`BOX_ART_CROP`), as the Games screen's pod shows it.
  let cover: THREE.Texture | null = null, covering = false;
  function coverArt() {
    if (covering) return;
    covering = true;
    void siteUrl("room/cover.webp").then((url) => {
      const img = new Image();
      img.crossOrigin = "anonymous";
      img.onload = () => {
        if (gone) return;
        const [cx, cy, cw, ch] = BOX_ART_CROP, side = 512;
        const cv = document.createElement("canvas");
        cv.width = cv.height = side;
        cv.getContext("2d")?.drawImage(img, cx * img.width, cy * img.height, cw * img.width, ch * img.height, 0, 0, side, side);
        cover = new THREE.CanvasTexture(cv);
        cover.colorSpace = THREE.SRGBColorSpace;
        xdash.cd().cover(cover);
      };
      img.src = url;
    }, () => {});
  }

  // The CD player made and its shaders compiled in idle time, so the first
  // flight to it does not stall the room.
  const idle = (f: () => void) => ("requestIdleCallback" in globalThis ? requestIdleCallback(f, { timeout: 3000 }) : setTimeout(f, 500));
  idle(() => {
    if (gone) return;
    const group = xdash.cd().level.group, was = group.visible;
    group.visible = true;
    const done = renderer.compileAsync(xdash.scene, xdash.camera);
    group.visible = was;
    void done.catch(() => {});
  });

  /** Draw the replica, and its layers over it, into `to`. */
  function drawReplica(to: THREE.WebGLRenderTarget) {
    renderer.setRenderTarget(to);
    renderer.render(xdash.scene, xdash.camera);
    xdash.layers.draw(renderer, xdash.camera.aspect, tall);
  }

  return {
    texture: target.texture,
    replica: {
      get message() { return xdash.message; },
      get camera() { return xdash.camera; },
      get tall() { return tall; },
      clock,
    },
    menuMove(by) {
      xdash.move(by);
      return xdash.selected;
    },
    menu(next, selected, site) {
      const others = site ?? [];
      if (next.join("\n") !== menuWords.join("\n") || others.join("\n") !== siteWords.join("\n")) {
        menuWords = [...next];
        siteWords = [...others];
        xdash.setItems(next, others);
      }
      xdash.select(selected);
    },
    startOn(screen) {
      xdash.goTo(screen);
      // The flight run to its end at once; the next frames carry on from the clock.
      xdash.update(clock() + LEVEL_MOVE.seconds + 0.1);
    },
    set(state) {
      bright.value = state.phase === "title" ? TITLE_BRIGHT : 1;
      wanted = tvScreen(state);
      if (state.cd) {
        const key = JSON.stringify(state.cd);
        if (key !== cdKey) { cdKey = key; xdash.cd().set(state.cd as CdView); }
      }
      settle();
    },
    update() {
      settle();
      xdash.update(clock());
      // The level's own field, as the update leaves it, morphed to the site's lens.
      const fov = THREE.MathUtils.degToRad(xdash.camera.fov);
      const lens = tvLens(lensAt.share, lensAt.window, lensAt.glass, fov);
      tall = Math.tan(THREE.MathUtils.degToRad(lens.fov) / 2) / Math.tan(fov / 2);
      if (xdash.camera.fov !== lens.fov || xdash.camera.aspect !== lens.aspect) {
        xdash.camera.fov = lens.fov;
        xdash.camera.aspect = lens.aspect;
        xdash.camera.updateProjectionMatrix();
      }
      const before = renderer.getRenderTarget();
      drawReplica(menuTarget);
      if (sharpTarget && sharpDrawn) drawReplica(sharpTarget);
      renderer.setRenderTarget(target);
      renderer.render(scene, camera);
      renderer.setRenderTarget(before);
    },
    press() { xdash.press(); },
    select(i) { xdash.select(i); },
    barAt(u, v) {
      if (xdash.screen !== "menu" || xdash.moving) return null;
      const i = xdash.bars().findIndex((b) => u >= b.x0 && u <= b.x1 && v >= b.y0 && v <= b.y1);
      return i < 0 ? null : i;
    },
    sharp(width, height, draw) {
      const w = Math.round(width), h = Math.round(height);
      if (w < 1 || h < 1) {
        sharpTarget?.dispose();
        sharpTarget = null;
        sharpWanted = [0, 0];
        sharpDrawn = false;
        return null;
      }
      // As the site's canvas: antialiased, no depth (nothing writes it).
      // Sized once per change of size, to what the browser will hold (fitTarget).
      if (!sharpTarget) { sharpTarget = new THREE.WebGLRenderTarget(w, h, { samples: 4, depthBuffer: false }); fitTarget(renderer, sharpTarget, w, h); sharpWanted = [w, h]; }
      else if (sharpWanted[0] !== w || sharpWanted[1] !== h) { fitTarget(renderer, sharpTarget, w, h); sharpWanted = [w, h]; }
      sharpDrawn = draw;
      return sharpDrawn ? { texture: sharpTarget.texture, bright: bright.value } : null;
    },
    lens(share, window, glass) {
      lensAt = { share: Math.min(1, Math.max(0, share)), window, glass };
      xdash.blendWords(THREE.MathUtils.smoothstep(lensAt.share, WORDS_SWAP[0], WORDS_SWAP[1]));
    },
    picture() {
      const bytes = new Uint8Array(SCREEN_W * SCREEN_H * 4);
      renderer.readRenderTargetPixels(target, 0, 0, SCREEN_W, SCREEN_H, bytes);
      const out = document.createElement("canvas");
      out.width = SCREEN_W;
      out.height = SCREEN_H;
      const image = new ImageData(SCREEN_W, SCREEN_H);
      // The target's first row is the picture's bottom.
      for (let y = 0; y < SCREEN_H; y++) image.data.set(bytes.subarray((SCREEN_H - 1 - y) * SCREEN_W * 4, (SCREEN_H - y) * SCREEN_W * 4), y * SCREEN_W * 4);
      out.getContext("2d")!.putImageData(image, 0, 0);
      return out.toDataURL("image/png");
    },
    dispose() {
      gone = true;
      target.dispose();
      menuTarget.dispose();
      sharpTarget?.dispose();
      cover?.dispose();
      xdash.scene.traverse((o) => {
        const m = o as THREE.Mesh;
        if (!m.isMesh) return;
        const mat = m.material as THREE.ShaderMaterial;
        (mat.uniforms?.map?.value as THREE.Texture | undefined)?.dispose();
        mat.dispose();
        if (m.geometry instanceof THREE.PlaneGeometry) m.geometry.dispose();
      });
      quad.geometry.dispose();
      (quad.material as THREE.Material).dispose();
    },
  };
}
