import { expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { split } from "../../scripts/halo2/site-blobs";
import { HEAVY_BYTES, contentType, isSiteBlob, parseManifest, resolveIn, type Manifest } from "../../src/halo2/siteBlobs";

const sha = (b: Uint8Array | string) => new Bun.CryptoHasher("sha256").update(b).digest("hex");

test("a manifest's path is its blob; anything else is the plain path", () => {
  const h = "a".repeat(64);
  const m: Manifest = { "game/lift_web.wasm": { sha256: h, size: 9, type: "application/wasm" } };
  expect(resolveIn(m, "/halo2/", "game/lift_web.wasm")).toEqual({ url: `/halo2/blob/${h}`, sha256: h });
  expect(resolveIn(m, "/halo2/", "room/room.glb")).toEqual({ url: "/halo2/room/room.glb", sha256: null });
  expect(resolveIn(null, "/", "h2-web.wasm")).toEqual({ url: "/h2-web.wasm", sha256: null });
});

test("only a well-formed manifest is one", () => {
  const h = "b".repeat(64);
  expect(parseManifest(JSON.stringify({ "h2-web.wasm": { sha256: h, size: 1, type: "application/wasm" } }))).toEqual({
    "h2-web.wasm": { sha256: h, size: 1, type: "application/wasm" },
  });
  expect(parseManifest("{}")).toEqual({});
  // The assets' single-page fallback, an array, a bad hash.
  expect(parseManifest("<!doctype html><html></html>")).toBeNull();
  expect(parseManifest("[]")).toBeNull();
  expect(parseManifest(JSON.stringify({ x: { sha256: "B".repeat(64), size: 1, type: "t" } }))).toBeNull();
  expect(parseManifest(JSON.stringify({ x: { sha256: h, size: "1", type: "t" } }))).toBeNull();
});

test("the rule: data files and anything big but code go to R2", () => {
  for (const blob of ["h2-web.wasm", "game/lift_web.wasm", "scene/play-web_bg.wasm", "studio/studio-web_bg.wasm", "room/room.glb", "room/cover.webp", "room/env.webp", "room/seton/home.webp"]) {
    expect(isSiteBlob(blob, 10)).toBe(true);
  }
  expect(isSiteBlob("licenses/big.dat", HEAVY_BYTES + 1)).toBe(true);
  expect(isSiteBlob("licenses/small.dat", HEAVY_BYTES)).toBe(false);
  // Code and markup, Vite's hashed assets, the manifest, and the by-name loaders' files stay.
  for (const kept of ["index.html", "studio/studio-web.js", "scene/play-web.js", "editor/index.html", "favicon.svg", "licenses/menu-audio.txt", "blobs.json"]) {
    expect(isSiteBlob(kept, HEAVY_BYTES * 30)).toBe(false);
  }
  for (const kept of ["assets/still-disc-wide-abc123.webp", "assets/menu-score-abc.mp3", "basis/basis_transcoder.wasm", "studio/imgui-sys-v1.wasm"]) {
    expect(isSiteBlob(kept, HEAVY_BYTES * 30)).toBe(false);
  }
  expect(contentType("game/lift_web.wasm")).toBe("application/wasm");
  expect(contentType("room/room.glb")).toBe("model/gltf-binary");
  expect(contentType("room/cover.webp")).toBe("image/webp");
  expect(contentType("x.dat")).toBe("application/octet-stream");
});

test("the split moves each blob out once, by its hash, and lists it", async () => {
  const root = mkdtempSync(join(tmpdir(), "site-blobs-"));
  try {
    const dist = join(root, "dist");
    const out = join(root, "blobs");
    const put = (path: string, body: string) => {
      mkdirSync(dirname(join(dist, path)), { recursive: true });
      writeFileSync(join(dist, path), body);
    };
    put("index.html", "<!doctype html>");
    put("assets/index-abc.js", "console.log(1)");
    put("h2-web.wasm", "module one");
    put("game/lift_web.wasm", "lifter");
    put("room/room.glb", "module one"); // the same bytes as h2-web.wasm
    put("basis/basis_transcoder.wasm", "basis");
    mkdirSync(out, { recursive: true });
    writeFileSync(join(out, "stale"), "from the last run");

    const manifest = await split(dist, out);
    expect(Object.keys(manifest).sort()).toEqual(["game/lift_web.wasm", "h2-web.wasm", "room/room.glb"]);
    expect(manifest["h2-web.wasm"]).toEqual({ sha256: sha("module one"), size: 10, type: "application/wasm" });
    expect(manifest["room/room.glb"]!.sha256).toBe(sha("module one"));
    expect(JSON.parse(readFileSync(join(dist, "blobs.json"), "utf8"))).toEqual(manifest);
    // Out of the assets; the rest left where it was.
    for (const gone of ["h2-web.wasm", "game/lift_web.wasm", "room/room.glb"]) expect(existsSync(join(dist, gone))).toBe(false);
    for (const kept of ["index.html", "assets/index-abc.js", "basis/basis_transcoder.wasm"]) expect(existsSync(join(dist, kept))).toBe(true);
    // One file per content, and the upload's index.
    expect(existsSync(join(out, "stale"))).toBe(false);
    expect(readFileSync(join(out, sha("lifter")), "utf8")).toBe("lifter");
    const index = readFileSync(join(out, "index.tsv"), "utf8").trim().split("\n").sort();
    expect(index).toEqual(
      [`${sha("module one")}\t10\tapplication/wasm`, `${sha("lifter")}\t6\tapplication/wasm`].sort(),
    );
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
