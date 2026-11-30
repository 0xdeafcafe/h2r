// The site's heavy files (docs/apps/h2-web/web-play.md, "Heavy files"). On
// live.forbes.red the deploy moves every heavy file out of the static
// assets into R2, content-addressed (web/scripts/halo2/site-blobs.ts), and
// lists it in `/halo2/blobs.json`: logical path -> { sha256, size, type }.
// The Worker serves each at `/halo2/blob/<sha256>`
// (crates/live/live-worker/src/siteblob.rs), same-origin and kept a year.
// Every loader of a public file asks here for its URL: with the manifest it
// gets the blob's, without one (the dev server, a build that wasn't split)
// the plain path.
//
// The public files are web/public/halo2/, served under the route's own path
// (PLAY_ROOT, src/routes.ts); BASE and publicPath are the one place that
// says so.
//
// Which files are heavy is decided here too (isSiteBlob), so the build
// script and the tests agree on it.

import { PLAY_ROOT } from "../routes";

/** Where the public files are served from: `/halo2/`. */
export const BASE = PLAY_ROOT;

/** A public file's plain path, for the files that are never blobs
 *  (`publicPath("editor/index.html")` is `/halo2/editor/index.html`). */
export const publicPath = (path: string): string => `${BASE}${path}`;

/** The manifest's name, under BASE. */
export const MANIFEST = "blobs.json";

/** One heavy file: its content's SHA-256 (lowercase hex), bytes, and content type. */
export interface SiteBlob {
  sha256: string;
  size: number;
  type: string;
}

/** Logical path (relative to the base, no leading slash) -> its blob. */
export type Manifest = Record<string, SiteBlob>;

/** Where a public file is fetched from, and its hash when it is a blob. */
export interface Resolved {
  url: string;
  sha256: string | null;
}

const SHA256 = /^[0-9a-f]{64}$/;

/** `text` as a manifest, or null when it is not one (an HTML fallback page, say). */
export function parseManifest(text: string): Manifest | null {
  let doc: unknown;
  try {
    doc = JSON.parse(text);
  } catch {
    return null;
  }
  if (!doc || typeof doc !== "object" || Array.isArray(doc)) return null;
  const out: Manifest = {};
  for (const [path, v] of Object.entries(doc as Record<string, unknown>)) {
    const e = v as Partial<SiteBlob> | null;
    if (!e || typeof e.sha256 !== "string" || !SHA256.test(e.sha256) || typeof e.size !== "number" || typeof e.type !== "string") return null;
    out[path] = { sha256: e.sha256, size: e.size, type: e.type };
  }
  return out;
}

/** `path`'s URL under `base` given `manifest`. */
export function resolveIn(manifest: Manifest | null, base: string, path: string): Resolved {
  const e = manifest?.[path];
  return e ? { url: `${base}blob/${e.sha256}`, sha256: e.sha256 } : { url: `${base}${path}`, sha256: null };
}

let loading: Promise<Manifest | null> | null = null;

/** The deploy's manifest, fetched once; null where there is none. */
export function manifest(base: string = BASE): Promise<Manifest | null> {
  loading ??= fetch(`${base}${MANIFEST}`)
    .then(async (r) => (r.ok ? parseManifest(await r.text()) : null))
    .catch(() => null);
  return loading;
}

/** A public file (`room/room.glb`, `game/lift_web.wasm`): where to fetch it, and its hash if it is a blob. */
export async function siteFile(path: string): Promise<Resolved> {
  return resolveIn(await manifest(BASE), BASE, path);
}

/** A public file's URL. */
export async function siteUrl(path: string): Promise<string> {
  return (await siteFile(path)).url;
}

// ---- which files are heavy (the build's side, web/scripts/halo2/site-blobs.ts) ----

/** Over this, any file that isn't code or markup goes to R2. */
export const HEAVY_BYTES = 1024 * 1024;

/** What `wrangler r2 object put` takes in one upload. */
export const MAX_BLOB_BYTES = 300 * 1024 * 1024;

/** Binary data the page fetches: always a blob, whatever its size. */
const DATA = new Set(["wasm", "glb", "ktx2", "webp", "png", "jpg", "jpeg", "bin", "mp3", "ogg", "mp4"]);

/** Code and markup are loaded by URL from code or HTML, so they stay assets. */
const CODE = new Set(["html", "js", "mjs", "css", "json", "map", "svg", "txt", "woff2"]);

/**
 * Kept as static assets: Vite's `assets/` (named by hash and linked from the
 * bundles; the app's build writes them to its own `assets/`, outside the
 * folder the split reads, so this entry is only a guard), the manifest itself, and the files whose loaders fetch them by
 * name and take no URL: three.js's Basis transcoder (KTX2Loader fetches
 * `basis/` + name) and the Dear ImGui provider's wasm (its Emscripten
 * wrapper finds it beside itself).
 */
const KEEP = ["assets/", "basis/", "studio/imgui-sys-v1.wasm", MANIFEST];

const extension = (path: string) => /\.([^./]+)$/.exec(path)?.[1]?.toLowerCase() ?? "";

/** Whether the built file at `path` (relative to the build, `/`-separated) of `size` bytes goes to R2. */
export function isSiteBlob(path: string, size: number): boolean {
  if (KEEP.some((k) => (k.endsWith("/") ? path.startsWith(k) : path === k))) return false;
  const ext = extension(path);
  if (CODE.has(ext)) return false;
  return DATA.has(ext) || size > HEAVY_BYTES;
}

const TYPES: Record<string, string> = {
  wasm: "application/wasm",
  glb: "model/gltf-binary",
  ktx2: "image/ktx2",
  webp: "image/webp",
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  mp3: "audio/mpeg",
  ogg: "audio/ogg",
  mp4: "video/mp4",
};

/** The content type a blob is stored and served with. */
export function contentType(path: string): string {
  return TYPES[extension(path)] ?? "application/octet-stream";
}
