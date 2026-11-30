// The beige PC's screen while it starts the editor: a power-on self-test in
// the manner of a late-1990s PC, our own words and layout (no vendor's
// screen), typed out over a few seconds on the monitor's glass, with the
// speaker's beep and the disk's clicks (crtAudio.ts, `pcBeep`, `pcSeek`).
// See docs/apps/h2-web/web-room.md, "The PC".

import * as THREE from "three";
import type { RoomSound } from "./crtAudio";

/** The screen's size in its own pixels, and its look. The canvas has
 * `SHARP` times as many each way, so the type stays crisp with the camera
 * close in on the monitor. */
const W = 640, H = 480, SHARP = 3;

/** Seconds the tube takes to warm to full brightness, and the disk to spin up. */
const WARM = 0.6, SPIN = 1.3;

/** When the drives are looked for: the floppy, the hard disk (it spins up
 * for SPIN seconds) and the CD drive, in seconds after the start. */
const FLOPPY = 2.15, DISK = 2.75, CD = DISK + SPIN + 0.15;
const LOOK = { ink: "#c8c8c8", bright: "#ffffff", accent: "#e8b040", font: '"IBM Plex Mono", "Courier New", monospace', size: 17, line: 22, margin: 28 } as const;

/** What the screen says, and the seconds after the start each line appears.
 * `count` lines count up to their number of kilobytes over `takes` seconds;
 * `then` is what a line adds once `takes` has passed (a drive found after
 * its disk has spun up). */
const POST: readonly { at: number; text: string; count?: number; takes?: number; then?: string; tone?: "bright" | "accent" }[] = [
  { at: 0.55, text: "H2R Workbench BIOS  v4.51", tone: "bright" },
  { at: 0.6, text: "(C) 1999 The H2R Project" },
  { at: 0.9, text: "Main Processor : 450MHz" },
  { at: 1.1, text: "Memory Testing : ", count: 131072, takes: 0.9 },
  { at: FLOPPY, text: "Detecting Floppy Drive A: ... ", takes: 0.5, then: "1.44M 3.5in" },
  { at: DISK, text: "Detecting Primary Master ... ", takes: SPIN, then: "MAP-ARCHIVE 20GB" },
  { at: CD, text: "Detecting Secondary Master ... ", takes: 0.5, then: "CD-ROM 32X" },
  { at: CD + 0.6, text: "Booting from Hard Disk ..." },
  { at: CD + 1.25, text: "Starting the tag editor", tone: "accent" },
];

/** Seconds from the start until the screen has said everything. */
export const BIOS_SECONDS = CD + 1.65;

export interface Bios {
  /** The glass's material: room.ts puts it on the `pc_screen` mesh. */
  readonly material: THREE.MeshBasicMaterial;
  /** Run the self-test from the top. */
  start(): void;
  /** Go dark. */
  stop(): void;
  /** The screen as it is, as a PNG data URL. */
  picture(): string;
  update(dt: number): void;
  dispose(): void;
}

export function createBios(still: boolean, sound: RoomSound): Bios {
  const canvas = document.createElement("canvas");
  canvas.width = W * SHARP;
  canvas.height = H * SHARP;
  const g = canvas.getContext("2d")!;
  g.scale(SHARP, SHARP);
  const texture = new THREE.CanvasTexture(canvas);
  texture.colorSpace = THREE.SRGBColorSpace;
  texture.anisotropy = 8;
  texture.flipY = false; // the glass's UVs are glTF's, v down
  const material = new THREE.MeshBasicMaterial({ map: texture, toneMapped: false });
  let running = false, t = 0, drawnAt = -1;
  const heard = new Set<number>();

  function draw() {
    g.globalAlpha = 1;
    g.fillStyle = "#000";
    g.fillRect(0, 0, W, H);
    if (!running) { texture.needsUpdate = true; return; }
    // The tube warms: dark, then a dim raster, then the picture at full.
    const warm = Math.min(1, t / WARM);
    g.fillStyle = "#0d1012";
    g.globalAlpha = warm;
    g.fillRect(0, 0, W, H);
    g.globalAlpha = warm * warm;
    g.font = `${LOOK.size}px ${LOOK.font}`;
    g.textBaseline = "top";
    let y = LOOK.margin;
    for (const line of POST) {
      if (t < line.at) break;
      g.fillStyle = line.tone === "bright" ? LOOK.bright : line.tone === "accent" ? LOOK.accent : LOOK.ink;
      let text = line.text;
      const share = Math.min(1, (t - line.at) / (line.takes ?? 1));
      if (line.count) text += `${Math.floor(share * line.count / 1024) * 1024}K${share >= 1 ? " OK" : ""}`;
      if (line.then && share >= 1) text += line.then;
      g.fillText(text, LOOK.margin, y);
      y += LOOK.line;
      if (line.tone === "bright") y += 4;
    }
    // The cursor, blinking under the last line.
    if (Math.floor(t * 2.5) % 2 === 0) { g.fillStyle = LOOK.ink; g.fillRect(LOOK.margin, y + 2, 11, 3); }
    g.fillStyle = "#888";
    g.fillText("Press DEL to enter SETUP", LOOK.margin, H - LOOK.margin - LOOK.size);
    texture.needsUpdate = true;
  }

  /** The power switch and the monitor warming, the beep as the self-test
   * starts, then each drive as it is looked for: the floppy's head
   * stepping, the hard disk spinning up and unparking, the CD drive's spin,
   * and the hard disk's seeks as it boots. */
  function listen() {
    const once = (at: number, play: () => void) => { if (t >= at && !heard.has(at)) { heard.add(at); play(); } };
    once(0, () => { sound.pcSwitch(); sound.pcWarm(); });
    once(0.6, () => sound.pcBeep());
    once(FLOPPY, () => sound.pcFloppy());
    once(DISK, () => sound.pcSpin(SPIN));
    once(CD, () => sound.pcDisc());
    for (const at of [DISK + SPIN + 0.05, CD + 0.65, CD + 0.85, CD + 1.1, CD + 1.3]) once(at, () => sound.pcSeek());
  }

  draw();
  return {
    material,
    start() {
      running = true;
      t = still ? BIOS_SECONDS : 0;
      drawnAt = -1;
      heard.clear();
      if (still) draw();
    },
    stop() {
      running = false;
      draw();
    },
    picture: () => canvas.toDataURL("image/png"),
    update(dt) {
      if (!running) return;
      t += dt;
      if (!still) listen();
      // Redrawn about 15 times a second: the cursor and the count are all that move.
      const tick = Math.floor(t * 15);
      if (tick !== drawnAt) { drawnAt = tick; draw(); }
    },
    dispose() {
      texture.dispose();
      material.dispose();
    },
  };
}
