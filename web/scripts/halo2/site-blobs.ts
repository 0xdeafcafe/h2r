// `bun run scripts/halo2/site-blobs.ts <build dir> <blob dir>`: take the
// heavy files out of a built site (docs/apps/h2-web/web-play.md, "Heavy
// files"). crates/live/live-worker/deploy.sh runs it on web/dist/halo2 (the
// public files web/public/halo2/ becomes in the build), then uploads the
// blob dir to R2.
//
// Every file isSiteBlob (src/halo2/siteBlobs.ts) picks is hashed (SHA-256), moved
// to `<blob dir>/<sha256>` (one copy per content) and listed in
// `<build dir>/blobs.json`, logical path -> { sha256, size, type }. The blob
// dir is emptied first and gets `index.tsv` beside the blobs, one
// `sha256<TAB>size<TAB>type` line per blob, for the upload. A blob over
// MAX_BLOB_BYTES (what `wrangler r2 object put` takes) fails the run.
import { createHash } from "node:crypto";
import { copyFileSync, createReadStream, mkdirSync, readdirSync, rmSync, statSync, unlinkSync, writeFileSync } from "node:fs";
import { join, relative, sep } from "node:path";
import { MANIFEST, MAX_BLOB_BYTES, contentType, isSiteBlob, type Manifest } from "../../src/halo2/siteBlobs";

function walk(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const p = join(dir, e.name);
    return e.isDirectory() ? walk(p) : e.isFile() ? [p] : [];
  });
}

async function sha256(file: string): Promise<string> {
  const h = createHash("sha256");
  for await (const chunk of createReadStream(file)) h.update(chunk as Buffer);
  return h.digest("hex");
}

/** Split `dist`'s heavy files into `out`; the manifest it wrote. */
export async function split(dist: string, out: string): Promise<Manifest> {
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  const manifest: Manifest = {};
  const index = new Map<string, string>();
  for (const file of walk(dist).sort()) {
    const path = relative(dist, file).split(sep).join("/");
    const { size } = statSync(file);
    if (!isSiteBlob(path, size)) continue;
    if (size > MAX_BLOB_BYTES) {
      throw new Error(`${path} is ${size} bytes, over the ${MAX_BLOB_BYTES} wrangler r2 object put takes`);
    }
    const hash = await sha256(file);
    const type = contentType(path);
    manifest[path] = { sha256: hash, size, type };
    if (!index.has(hash)) {
      copyFileSync(file, join(out, hash));
      index.set(hash, `${hash}\t${size}\t${type}`);
    }
    unlinkSync(file);
  }
  writeFileSync(join(dist, MANIFEST), `${JSON.stringify(manifest, null, 2)}\n`);
  writeFileSync(join(out, "index.tsv"), [...index.values()].map((l) => `${l}\n`).join(""));
  return manifest;
}

if (import.meta.main) {
  const [dist, out] = process.argv.slice(2);
  if (!dist || !out) {
    console.error("usage: bun run scripts/halo2/site-blobs.ts <build dir> <blob dir>");
    process.exit(2);
  }
  const manifest = await split(dist, out);
  const entries = Object.entries(manifest);
  for (const [path, e] of entries) console.log(`site-blobs: ${path} -> blob/${e.sha256} (${(e.size / 1048576).toFixed(1)} MiB, ${e.type})`);
  const total = entries.reduce((n, [, e]) => n + e.size, 0);
  console.log(`site-blobs: ${entries.length} files, ${(total / 1048576).toFixed(1)} MiB, out of the assets into ${out}; manifest ${MANIFEST}`);
}
