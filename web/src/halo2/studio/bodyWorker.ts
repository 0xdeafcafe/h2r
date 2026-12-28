// Finds one person in the pictures of a camera or a video, on this computer
// (docs/apps/studio-web/web-editor.md, "A person in front of the camera").
// A picture comes in, and where its 33 points are goes out with a small copy
// of it. Neither is kept, and `onlyHere` lets nothing here speak to another
// site.

import type { PoseLandmarker } from "@mediapipe/tasks-vision";
import { onlyHere } from "./onlyHere";

const scope = self as unknown as DedicatedWorkerGlobalScope;
onlyHere(scope, scope.location.href);

/** How wide and how high the copy a page shows is, at the most. */
const SHOWN = 640;
/** The library's own files and the model, which this site serves
 * (vite.config.ts, `bodyFinder`). */
const FILES = "/halo2/body/";

let finder: Promise<PoseLandmarker> | null = null;
let canvas: OffscreenCanvas | null = null;
/** The finder wants times that only go up; a new recording begins at 0. */
let last = { time: 0, stamp: 0 };

function stamp(time: number): number {
  const next = last.stamp + Math.max(1, time > last.time ? Math.round((time - last.time) * 1000) : 1000);
  last = { time, stamp: next };
  return next;
}

async function open(): Promise<PoseLandmarker> {
  const { PoseLandmarker } = await import("@mediapipe/tasks-vision");
  const files = { wasmLoaderPath: `${FILES}vision_wasm_module_internal.js`, wasmBinaryPath: `${FILES}vision_wasm_module_internal.wasm`, crossOriginStorage: false as const };
  const got = await fetch(`${FILES}pose_landmarker_full.task`);
  if (!got.ok) throw new Error(`The model that finds a person did not load (${got.status}). Reload the page`);
  const model = new Uint8Array(await got.arrayBuffer());
  // A site that was built without its large files has a note in place of it.
  if (model.length < 1 << 20) throw new Error("This site has no model that finds a person: it was built without its large files");
  const make = (delegate: "GPU" | "CPU") =>
    PoseLandmarker.createFromOptions(files, { baseOptions: { modelAssetBuffer: model.slice(), delegate }, runningMode: "VIDEO", numPoses: 1 });
  // The graphics card is faster. A browser that gives a worker none still finds him.
  return make("GPU").catch(() => make("CPU"));
}

function small(picture: ImageBitmap): ImageData {
  const by = Math.min(1, SHOWN / Math.max(picture.width, picture.height));
  const [wide, high] = [Math.max(1, Math.round(picture.width * by)), Math.max(1, Math.round(picture.height * by))];
  if (canvas?.width !== wide || canvas.height !== high) canvas = new OffscreenCanvas(wide, high);
  const on = canvas.getContext("2d", { willReadFrequently: true });
  if (!on) throw new Error("The browser gave no canvas to copy a picture with");
  on.drawImage(picture, 0, 0, wide, high);
  return on.getImageData(0, 0, wide, high);
}

/** Six numbers a point: metres from the hips, and how well it is seen and
 * where it is in the picture. */
function points(found: { landmarks: { x: number; y: number }[][]; worldLandmarks: { x: number; y: number; z: number; visibility?: number }[][] }): Float32Array<ArrayBuffer> | null {
  const [flat, world] = [found.landmarks[0], found.worldLandmarks[0]];
  if (!flat || !world || flat.length !== world.length) return null;
  const out = new Float32Array(world.length * 6);
  world.forEach((p, n) => out.set([p.x, p.y, p.z, p.visibility ?? 0, flat[n]!.x, flat[n]!.y], n * 6));
  return out;
}

scope.onmessage = async ({ data }: MessageEvent<{ n: number } & ({ picture: ImageBitmap; time: number } | { open: true })>) => {
  try {
    finder ??= open().catch((e) => {
      finder = null;
      throw e;
    });
    const find = await finder;
    if ("open" in data) return scope.postMessage({ n: data.n, kind: "ready" });
    const found = points(find.detectForVideo(data.picture, stamp(data.time)));
    const { width, height, data: rgba } = small(data.picture);
    const pixels = new Uint8Array(rgba.buffer);
    scope.postMessage({ n: data.n, kind: "seen", time: data.time, width, height, pixels, points: found }, found ? [pixels.buffer, found.buffer] : [pixels.buffer]);
  } catch (e) {
    scope.postMessage({ n: data.n, kind: "failed", why: (e as Error | null)?.message ?? String(e) });
  } finally {
    if ("picture" in data) data.picture.close();
  }
};
