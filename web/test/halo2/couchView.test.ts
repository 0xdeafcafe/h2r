// The game from the couch and the handover through the TV's glass
// (docs/apps/h2-web/web-room-tv.md, "In the game and watching it" and "The aspect's
// morph"): the view control's keys and buttons, and where the main menu's
// orb and bars land in the window on either side of the handover.

import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { WORDS_SWAP, tvLens } from "../../src/halo2/dashboard";
import { glide } from "../../src/halo2/roomState";
import { VIEW_KEYS, playStation, portReports, viewButtons, type PadLike } from "../../src/halo2/pageInput";
import { ASPECT, ASPECT_WIDE, MAIN_MENU, WIDE_FROM, createXdashScene, type Box } from "../../src/xdash/scene";
import layout from "../../src/halo2/roomLayout.json";

// The replica's words are painted on canvases: a stand-in, as only where they land matters here.
const ctx = new Proxy({}, { get: (_t, k) => (k === "measureText" ? () => ({ width: 10, actualBoundingBoxAscent: 5, actualBoundingBoxDescent: 1 }) : () => {}), set: () => true });
(globalThis as { document?: unknown }).document ??= { createElement: () => ({ width: 1, height: 1, getContext: () => ctx, style: {} }) };

const pad = (id: string, pressed: number[] = []): PadLike => ({
  id,
  buttons: Array.from({ length: 18 }, (_, i) => ({ value: pressed.includes(i) ? 1 : 0, pressed: pressed.includes(i) })),
  axes: [0, 0, 0, 0],
});
const DUALSENSE = "DualSense Wireless Controller (STANDARD GAMEPAD Vendor: 054c Product: 0ce6)";
const XBOX = "Xbox Wireless Controller (STANDARD GAMEPAD Vendor: 045e Product: 0b13)";
const BACK = 0x20;

describe("the view control", () => {
  test("the key left of 1; Tab stays the game's", () => {
    expect(VIEW_KEYS).toEqual(["Backquote"]);
  });

  test("the home button on every pad, and a PlayStation pad's touchpad click", () => {
    expect(playStation(DUALSENSE)).toBe(true);
    expect(playStation("054c-09cc-Wireless Controller")).toBe(true);
    expect(playStation(XBOX)).toBe(false);
    expect(playStation("Steam Controller (Vendor: 28de)")).toBe(false);
    expect(viewButtons(pad(DUALSENSE))).toEqual([17, 16]);
    expect(viewButtons(pad(XBOX))).toEqual([16]);
  });

  test("an Xbox pad's Back and a PlayStation pad's Share reach the game", () => {
    expect(portReports([pad(XBOX, [8])], true)[0]![0] & BACK).toBe(BACK);
    expect(portReports([pad(DUALSENSE, [8])], true)[0]![0] & BACK).toBe(BACK);
  });
});

// ---- the handover ---------------------------------------------------------

/** The TV's glass, wide per unit high (roomLayout.json, `screen.size`). */
const GLASS = layout.screen.size[0]! / layout.screen.size[1]!;
/** room.ts's close-up (CLOSE) and the glide's aim past covering (INTO.past). */
const CLOSE = { fov: 30, tv: [1.42, 1.5] } as const, PAST = 0.97, GLIDE = 1.3;

/** The orb's and the bars' boxes on a frame of the replica through `camera` (0 to 1, y down). */
function boxes(fov: number, aspect: number): Box[] {
  const x = createXdashScene(["GAMES", "STATS", "PROFILE", "SETTINGS"]);
  x.update(0);
  x.camera.fov = fov;
  x.camera.aspect = aspect;
  x.camera.updateProjectionMatrix();
  return [x.orb(), ...x.bars()];
}

/** The camera's distances from the glass: square on and framing the set, and just covering the window. */
function distances(window: number) {
  const half = Math.tan((CLOSE.fov * Math.PI) / 360);
  const [w, h] = layout.screen.size as [number, number];
  const fits = (wide: number, tall: number) => [(h * tall) / 2 / half, (w * wide) / 2 / (half * window)];
  return { near: Math.max(...fits(CLOSE.tv[0], CLOSE.tv[1])), cover: Math.min(...fits(1, 1)) };
}

/** The glide into the glass at 60 frames a second, from the close-up toward
 * `aim`: the camera's distance after `seconds`, or at the first frame it is within `cover`. */
function glideTo(window: number, aim: number, seconds: number): number {
  const { near, cover } = distances(window);
  let at = near, speed = 0;
  for (let t = 0; t < seconds; t += 1 / 60) {
    [at, speed] = glide(at, speed, aim, 1 / 60, GLIDE);
    if (at <= cover) break;
  }
  return at;
}

/** The share of the morph at a distance (room.ts, `flatten`: 1 - its bow's share). */
function share(window: number, at: number): number {
  const { near, cover } = distances(window);
  return 1 - THREE.MathUtils.smoothstep(at, cover, cover + 0.7 * (near - cover));
}

/** A box from the TV's picture to the window, the glass `scale` times as wide as just covering it, centred. */
function onWindow(b: Box, W: number, H: number, scale: number): Box {
  const gw = Math.max(W, H * GLASS) * scale, gh = gw / GLASS;
  const x = (u: number) => W / 2 + (u - 0.5) * gw, y = (v: number) => H / 2 + (v - 0.5) * gh;
  return { x0: x(b.x0), y0: y(b.y0), x1: x(b.x1), y1: y(b.y1) };
}
const px = (b: Box, W: number, H: number): Box => ({ x0: b.x0 * W, y0: b.y0 * H, x1: b.x1 * W, y1: b.y1 * H });
const worst = (a: Box[], b: Box[]) => Math.max(...a.flatMap((p, i) => [p.x0 - b[i]!.x0, p.y0 - b[i]!.y0, p.x1 - b[i]!.x1, p.y1 - b[i]!.y1].map(Math.abs)));

describe("the aspect's morph", () => {
  const base = THREE.MathUtils.radToDeg(MAIN_MENU.fov);

  test("at the start of the stretch the TV's own lens", () => {
    for (const w of [16 / 9, 4 / 3, 0.6]) {
      const l = tvLens(0, w, GLASS);
      expect(l.fov).toBeCloseTo(base, 9);
      expect(l.aspect).toBeCloseTo(ASPECT, 9);
    }
  });

  for (const [W, H] of [[1280, 720], [1920, 1080], [1440, 1080], [900, 1200]] as const) {
    test(`${W} x ${H}: the window shows the site's frame at the handover, both ways`, () => {
      const window = W / H;
      const site = boxes(base, window >= WIDE_FROM ? ASPECT_WIDE : ASPECT).map((b) => px(b, W, H));
      const { cover } = distances(window);

      // Before: the TV's 4:3 lens, handing over at a fixed 1.3 s of a glide aimed at just covering.
      const oldAt = glideTo(window, cover, GLIDE);
      const old = boxes(base, ASPECT).map((b) => onWindow(b, W, H, cover / oldAt));
      // In: the first frame the glide aimed a little past covering has the glass covering the window.
      const inAt = glideTo(window, cover * PAST, 3);
      const lensIn = tvLens(share(window, inAt), window, GLASS);
      const into = boxes(lensIn.fov, lensIn.aspect).map((b) => onWindow(b, W, H, cover / inAt));
      // Out: the room's first frame, the camera just covering (room.ts, `outOfTheTv`).
      const lensOut = tvLens(share(window, cover), window, GLASS);
      const out = boxes(lensOut.fov, lensOut.aspect).map((b) => onWindow(b, W, H, 1));

      // Before, out: the TV's 4:3 lens on the room's first frame.
      const oldOut = boxes(base, ASPECT).map((b) => onWindow(b, W, H, 1));
      const before = worst(old, site), beforeOut = worst(oldOut, site), afterIn = worst(into, site), afterOut = worst(out, site);
      console.log(`${W}x${H}: before in ${before.toFixed(1)} px (glass at ${((cover / oldAt) * 100).toFixed(1)}% of covering), out ${beforeOut.toFixed(1)} px; after in ${afterIn.toFixed(2)} px (glass at ${((cover / inAt) * 100).toFixed(2)}%), out ${afterOut.toFixed(2)} px`);
      expect(inAt).toBeLessThanOrEqual(cover);
      expect(afterOut).toBeLessThan(0.01);
      // The crossing frame overshoots covering by under 0.3%.
      expect(cover / inAt).toBeLessThan(1.003);
      expect(afterIn).toBeLessThan(0.003 * Math.max(W, H));
      if (Math.abs(window - GLASS) > 0.01) expect(before).toBeGreaterThan(10);
    });
  }
});

describe("the escape item's words through the glass", () => {
  const room = ["SIGN IN", "CREATE ACCOUNT", "GAMES", "PLAY MORE"], site = ["SIGN IN", "CREATE ACCOUNT", "GAMES", "LIFE'S SHORT"];
  /** Each text mesh's alpha in the menu, highest first. */
  const alphas = (x: ReturnType<typeof createXdashScene>) => {
    const out: number[] = [];
    x.scene.traverse((o) => {
      const c = ((o as THREE.Mesh).material as THREE.ShaderMaterial | undefined)?.uniforms?.colour?.value;
      if (c instanceof THREE.Vector4) out.push(c.w);
    });
    return out;
  };
  const blendAt = (s: number) => THREE.MathUtils.smoothstep(s, WORDS_SWAP[0], WORDS_SWAP[1]);

  test("the TV's word on the set and the site's at either handover", () => {
    expect(blendAt(0)).toBe(0);
    for (const [W, H] of [[1280, 720], [1440, 1080], [900, 1200]] as const) {
      const window = W / H, { cover } = distances(window);
      expect(blendAt(share(window, glideTo(window, cover * PAST, 3)))).toBe(1);
      expect(blendAt(share(window, cover))).toBe(1);
    }
  });

  test("the two words crossfade, one mesh more than the menu's own", () => {
    const own = createXdashScene();
    own.setItems(site);
    const x = createXdashScene();
    x.setItems(room, site);
    const base = alphas(own).filter((a) => a > 0).length;
    expect(alphas(x).length).toBe(alphas(own).length + 1);
    expect(alphas(x).filter((a) => a > 0).length).toBe(base);
    x.blendWords(1);
    expect(alphas(x).filter((a) => a > 0).length).toBe(base);
    x.blendWords(0.5);
    expect(alphas(x).filter((a) => a > 0).length).toBe(base + 1);
    // Rebuilt (signing in, say), the menu keeps how far the words have gone.
    x.blendWords(1);
    x.setItems(room, site);
    const lit = alphas(x).filter((a) => a > 0).length;
    expect(lit).toBe(base);
  });
});
