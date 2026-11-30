// Pack the Xbox room for the page (docs/apps/h2-web/web-room.md, "Rebuilding the
// room"): meshopt-compressed geometry, KTX2 (Basis Universal) textures, one
// GLB each for the room and the console. Run from web/:
//
//   bun scripts/halo2/room-pack.mjs --room DIR [--xbox DIR/xbox.glb] [--duke DIR/duke.glb] [--out public/halo2/room]
//
// --duke packs the controller duke_import.mjs stood (its textures in ETC1S:
// small, flat colour that a controller across the room needs no more of).
//
// DIR holds what scripts/room.py --bake wrote. The room's materials are named
// <group>.<finish>; each gets its group's two baked images: <group>-a (the
// room's own light) as the emissive texture and <group>-b (the TV's light)
// as the base colour texture. src/halo2/room.ts reads them back under those roles.
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { decode } from "fast-png";
import { encodeToKTX2 } from "ktx2-encoder";

const here = dirname(fileURLToPath(import.meta.url));
const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i < 0 ? fallback : process.argv[i + 1];
};
const roomDir = arg("room");
const xboxPath = arg("xbox");
const dukePath = arg("duke");
const out = resolve(arg("out", join(here, "..", "..", "public", "halo2", "room")));
if (!roomDir && !xboxPath && !dukePath) throw new Error("usage: room-pack.mjs --room DIR [--xbox FILE.glb] [--duke FILE.glb] [--out DIR]");
mkdirSync(out, { recursive: true });
const work = mkdtempSync(join(tmpdir(), "h2r-room-"));

/** How rough each finish is on the page; the baked light is the surface's whole diffuse answer. */
const ROUGHNESS = { matte: 1, satin: 0.55, gloss: 0.28 };

const gltfpack = join(here, "..", "..", "node_modules", ".bin", "gltfpack");
const pack = (input, output, extra = []) =>
  execFileSync(gltfpack, ["-i", input, "-o", output, "-cc", "-kn", "-km", "-ke", "-kv", "-vpf", "-vtf", "-tr", ...extra], { stdio: ["ignore", "ignore", "inherit"] });

/** An RGBA decoder for the encoder: PNG in, 8-bit RGBA out. */
async function imageDecoder(bytes) {
  const png = decode(bytes);
  const n = png.width * png.height;
  if (png.palette) {
    // An indexed PNG: each byte picks a palette entry ([r, g, b] or [r, g, b, a]).
    const data = new Uint8Array(n * 4);
    for (let i = 0; i < n; i++) {
      const [r, g, b, a = 255] = png.palette[png.data[i]] ?? [0, 0, 0];
      data.set([r, g, b, a], i * 4);
    }
    return { data, width: png.width, height: png.height };
  }
  if (png.depth !== 8) throw new Error("expected an 8-bit PNG");
  if (png.channels === 4) return { data: new Uint8Array(png.data.buffer, png.data.byteOffset, n * 4), width: png.width, height: png.height };
  const data = new Uint8Array(n * 4).fill(255);
  for (let i = 0; i < n; i++) {
    for (let c = 0; c < 3; c++) data[i * 4 + c] = png.data[i * png.channels + Math.min(c, png.channels - 1)];
    if (png.channels === 2) data[i * 4 + 3] = png.data[i * 2 + 1];
  }
  return { data, width: png.width, height: png.height };
}

/** Light and colour: UASTC keeps a dark gradient smooth where ETC1S blocks it. */
const ktx2 = (bytes, { uastc, srgb = true }) =>
  encodeToKTX2(bytes, {
    imageDecoder,
    isUASTC: uastc,
    enableRDO: uastc,
    rdoQualityLevel: 1.5,
    uastcLDRQualityLevel: 2,
    needSupercompression: true,
    qualityLevel: 255,
    compressionLevel: 3,
    generateMipmap: true,
    isPerceptual: srgb,
    isSetKTX2SRGBTransferFunc: srgb,
  });

/** Bytes of a glTF image, wherever the file keeps them. */
function imageBytes(gltf, image, dir, bin) {
  if (image.bufferView !== undefined) {
    const view = gltf.bufferViews[image.bufferView];
    return bin.subarray(view.byteOffset ?? 0, (view.byteOffset ?? 0) + view.byteLength);
  }
  if (image.uri.startsWith("data:")) return Buffer.from(image.uri.slice(image.uri.indexOf(",") + 1), "base64");
  return readFileSync(join(dir, decodeURIComponent(image.uri)));
}

/** The binary with only the bytes a view still uses (buffer 0's views,
 * and the meshopt ranges a view's extension points into), the `dead` views
 * gone, every index and offset moved to match; 4-byte aligned. */
function compact(gltf, bin, dead) {
  const ranges = [];
  const views = gltf.bufferViews.map((view, i) => ({ view, keep: !dead.has(i) }));
  for (const { view, keep } of views) {
    if (!keep) continue;
    const ext = view.extensions?.EXT_meshopt_compression;
    if (ext && (ext.buffer ?? 0) === 0) ranges.push({ at: ext.byteOffset ?? 0, length: ext.byteLength, set: (o) => (ext.byteOffset = o) });
    if ((view.buffer ?? 0) === 0) ranges.push({ at: view.byteOffset ?? 0, length: view.byteLength, set: (o) => (view.byteOffset = o) });
  }
  // Copy each distinct range once, in order; ranges that overlap share bytes.
  ranges.sort((a, b) => a.at - b.at);
  const parts = [];
  let length = 0, runStart = -1, runEnd = -1, runTo = 0;
  for (const r of ranges) {
    if (r.at >= runEnd) {
      if (runEnd > runStart) { parts.push(bin.subarray(runStart, runEnd)); length += runEnd - runStart; }
      const pad = (4 - (length % 4)) % 4;
      if (pad) { parts.push(Buffer.alloc(pad)); length += pad; }
      runStart = r.at; runEnd = r.at + r.length; runTo = length;
    } else runEnd = Math.max(runEnd, r.at + r.length);
    r.set(runTo + (r.at - runStart));
  }
  if (runEnd > runStart) { parts.push(bin.subarray(runStart, runEnd)); length += runEnd - runStart; }
  parts.push(Buffer.alloc((4 - (length % 4)) % 4));
  // Drop the dead views and renumber what points at views.
  const index = new Map();
  gltf.bufferViews = views.filter((v, i) => v.keep && index.set(i, index.size)).map((v) => v.view);
  for (const a of gltf.accessors ?? []) {
    if (a.bufferView !== undefined) a.bufferView = index.get(a.bufferView);
    if (a.sparse) { a.sparse.indices.bufferView = index.get(a.sparse.indices.bufferView); a.sparse.values.bufferView = index.get(a.sparse.values.bufferView); }
  }
  for (const image of gltf.images ?? []) if (image.bufferView !== undefined) image.bufferView = index.get(image.bufferView);
  return Buffer.concat(parts);
}

/** Write a .gltf + .bin pair as one GLB with every image turned to KTX2. */
async function toGlb(gltfPath, glbPath, isLinear = () => false, isUastc = () => true) {
  const dir = dirname(gltfPath);
  const gltf = JSON.parse(readFileSync(gltfPath, "utf8"));
  const bin = gltf.buffers?.[0]?.uri ? readFileSync(join(dir, gltf.buffers[0].uri)) : Buffer.alloc(0);
  const chunks = [bin];
  let length = bin.length;
  const append = (bytes) => {
    const pad = (4 - (length % 4)) % 4;
    if (pad) { chunks.push(Buffer.alloc(pad)); length += pad; }
    gltf.bufferViews.push({ buffer: 0, byteOffset: length, byteLength: bytes.length });
    chunks.push(bytes);
    length += bytes.length;
    return gltf.bufferViews.length - 1;
  };
  // The views of images the file embeds: once in KTX2 their bytes are dropped (`compact`).
  const dead = new Set((gltf.images ?? []).map((image) => image.bufferView).filter((v) => v !== undefined));
  for (const [i, image] of (gltf.images ?? []).entries()) {
    const name = image.name ?? image.uri ?? `image ${i}`;
    const encoded = await ktx2(imageBytes(gltf, image, dir, bin), { uastc: isUastc(name), srgb: !isLinear(i) });
    console.log(`  ${name}: ${(encoded.length / 1024).toFixed(0)} KB KTX2`);
    gltf.images[i] = { name: image.name, bufferView: append(Buffer.from(encoded)), mimeType: "image/ktx2" };
  }
  if (gltf.images?.length) {
    for (const texture of gltf.textures) {
      const source = texture.source ?? texture.extensions?.KHR_texture_basisu?.source;
      delete texture.source;
      texture.extensions = { KHR_texture_basisu: { source } };
    }
    for (const list of ["extensionsUsed", "extensionsRequired"]) gltf[list] = [...new Set([...(gltf[list] ?? []), "KHR_texture_basisu"])];
  }
  const body = compact(gltf, Buffer.concat(chunks), dead);
  gltf.buffers = [{ byteLength: body.length }];
  let json = Buffer.from(JSON.stringify(gltf));
  json = Buffer.concat([json, Buffer.alloc((4 - (json.length % 4)) % 4, 0x20)]);
  const head = Buffer.alloc(12);
  head.writeUInt32LE(0x46546c67, 0);
  head.writeUInt32LE(2, 4);
  head.writeUInt32LE(12 + 8 + json.length + 8 + body.length, 8);
  const chunk = (type, data) => {
    const h = Buffer.alloc(8);
    h.writeUInt32LE(data.length, 0);
    h.writeUInt32LE(type, 4);
    return [h, data];
  };
  writeFileSync(glbPath, Buffer.concat([head, ...chunk(0x4e4f534a, json), ...chunk(0x004e4942, body)]));
  console.log(`${glbPath}: ${(statSync(glbPath).size / 1024).toFixed(0)} KB`);
}

/** Images a material uses for data, not colour (their bytes are not sRGB). */
function linearImages(gltfPath) {
  const gltf = JSON.parse(readFileSync(gltfPath, "utf8"));
  const linear = new Set();
  const mark = (info) => { if (info) linear.add(gltf.textures[info.index].source ?? gltf.textures[info.index].extensions?.KHR_texture_basisu?.source); };
  for (const m of gltf.materials ?? []) {
    mark(m.normalTexture);
    mark(m.occlusionTexture);
    mark(m.pbrMetallicRoughness?.metallicRoughnessTexture);
  }
  return (i) => linear.has(i);
}

if (roomDir) {
  const gltf = JSON.parse(readFileSync(join(roomDir, "room.gltf"), "utf8"));
  gltf.images = [];
  gltf.textures = [];
  gltf.samplers = [{ magFilter: 9729, minFilter: 9987, wrapS: 33071, wrapT: 33071 }];
  const textureOf = new Map();
  const texture = (file) => {
    if (!textureOf.has(file)) {
      if (!existsSync(join(roomDir, file))) throw new Error(`${file} is missing from ${roomDir}`);
      gltf.images.push({ uri: file, name: file.replace(".png", "") });
      gltf.textures.push({ source: gltf.images.length - 1, sampler: 0 });
      textureOf.set(file, gltf.textures.length - 1);
    }
    return { index: textureOf.get(file) };
  };
  for (const material of gltf.materials) {
    const [group, finish] = material.name.split(".");
    if (!(finish in ROUGHNESS)) continue; // the screen, the TV's lamp and pc_screen are drawn by the page
    material.emissiveFactor = [1, 1, 1];
    material.emissiveTexture = texture(`${group}-a.png`);
    material.pbrMetallicRoughness = { baseColorFactor: [0, 0, 0, 1], baseColorTexture: texture(`${group}-b.png`), metallicFactor: 0, roughnessFactor: ROUGHNESS[finish] };
    material.doubleSided = false;
  }
  const source = join(roomDir, "room.src.gltf");
  writeFileSync(source, JSON.stringify(gltf));
  pack(source, join(work, "room.gltf"));
  for (const image of gltf.images) copyFileSync(join(roomDir, image.uri), join(work, image.uri));
  // The TV's light is soft and scaled up in the file, so ETC1S serves it; the room's own light is UASTC.
  await toGlb(join(work, "room.gltf"), join(out, "room.glb"), () => false, (name) => !name.endsWith("-b") && !name.endsWith("-b.png"));
  copyFileSync(join(roomDir, "env.webp"), join(out, "env.webp"));
  copyFileSync(join(roomDir, "cover.webp"), join(out, "cover.webp"));
  rmSync(source);
}

if (xboxPath) {
  pack(resolve(xboxPath), join(work, "xbox.gltf"));
  await toGlb(join(work, "xbox.gltf"), join(out, "xbox.glb"), linearImages(join(work, "xbox.gltf")));
}
if (dukePath) {
  pack(resolve(dukePath), join(work, "duke.gltf"));
  await toGlb(join(work, "duke.gltf"), join(out, "duke.glb"), linearImages(join(work, "duke.gltf")), () => false);
}
rmSync(work, { recursive: true });
