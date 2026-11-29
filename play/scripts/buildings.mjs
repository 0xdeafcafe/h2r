// Rebuild the local Amsterdam roof and wall geometry from PDOK's 3D Tiles
// Gebouwen (Kadaster, CC BY 4.0). Run from play/ with node scripts/buildings.mjs.
// Cached source tiles and the uncompressed intermediate stay in TMPDIR.
import { closeSync, mkdirSync, openSync, readFileSync, writeFileSync, writeSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { MeshoptDecoder } from "three/addons/libs/meshopt_decoder.module.js";
import { MeshoptSimplifier } from "three/addons/libs/meshopt_simplifier.module.js";
import { Matrix4, Vector3 } from "three";

const root = "https://api.pdok.nl/kadaster/3d-basisvoorziening/ogc/v1_0/collections/gebouwen/3dtiles/";
const bounds = [4.8617, 52.3542, 4.9235, 52.3920].map(n => n * Math.PI / 180);
const cache = join(tmpdir(), "h2r-pdok-buildings");
mkdirSync(cache, { recursive: true });
async function get(uri) {
  const file = join(cache, uri.replaceAll("/", "_"));
  try { return readFileSync(file); } catch (error) { if (error.code !== "ENOENT") throw error; }
  const response = await fetch(new URL(uri, root));
  if (!response.ok) throw Error(uri + ": " + response.status);
  const data = Buffer.from(await response.arrayBuffer());
  writeFileSync(file, data);
  return data;
}

const tiles = [];
async function visit(node, transform) {
  const [w, s, e, n] = node.boundingVolume.region;
  if (w > bounds[2] || e < bounds[0] || s > bounds[3] || n < bounds[1]) return;
  if (node.transform) transform = transform.clone().multiply(new Matrix4().fromArray(node.transform));
  const uri = node.content?.uri;
  if (uri?.endsWith(".json")) await visit(JSON.parse(await get(uri)).root, transform);
  else if (node.children?.length) await Promise.all(node.children.map(child => visit(child, transform)));
  else if (uri?.endsWith(".glb")) tiles.push({ uri, transform });
}
await visit(JSON.parse(await get("tileset.json")).root, new Matrix4());
tiles.sort((a, b) => a.uri.localeCompare(b.uri));
console.log("Downloading", tiles.length, "finest PDOK tiles");
let next = 0;
await Promise.all(Array.from({ length: 6 }, async () => {
  while (next < tiles.length) await get(tiles[next++].uri);
}));

// ECEF to west/up/north in metres at Dam Square, at street level.
const lat = 52.3731 * Math.PI / 180, lon = 4.8926 * Math.PI / 180;
const cl = Math.cos(lat), sl = Math.sin(lat), co = Math.cos(lon), so = Math.sin(lon);
const e2 = 0.00669437999014, h = 44, r = 6378137 / Math.sqrt(1 - e2 * sl * sl);
const origin = new Vector3((r + h) * cl * co, (r + h) * cl * so, (r * (1 - e2) + h) * sl);
const local = new Matrix4().set(
  so, -co, 0, 0, cl * co, cl * so, sl, 0, -sl * co, -sl * so, cl, 0, 0, 0, 0, 1
).multiply(new Matrix4().makeTranslation(-origin.x, -origin.y, -origin.z));
const yUpToTile = new Matrix4().makeRotationX(Math.PI / 2);
await Promise.all([MeshoptDecoder.ready, MeshoptSimplifier.ready]);
// A tile-relative error tolerance can delete the thin houses of the canal
// belt. Compare the actual projected roofs before and after decimation at
// roughly metre resolution in both the narrow streets and the station.
function roofCheck(name, west, north, span) {
  const size = 192, step = span / size;
  const original = new Float32Array(size * size), baked = original.slice();
  function raster(xyz, indices, field) {
    for (let i = 0; i < indices.length; i += 3) {
      const a = indices[i] * 3, b = indices[i + 1] * 3, c = indices[i + 2] * 3;
      const ax = xyz[a], az = xyz[a + 2], bx = xyz[b], bz = xyz[b + 2], cx = xyz[c], cz = xyz[c + 2];
      const left = Math.max(0, Math.ceil((Math.min(ax, bx, cx) - west) / step));
      const right = Math.min(size - 1, Math.floor((Math.max(ax, bx, cx) - west) / step));
      const top = Math.max(0, Math.ceil((Math.min(az, bz, cz) - north) / step));
      const bottom = Math.min(size - 1, Math.floor((Math.max(az, bz, cz) - north) / step));
      const det = (bz - cz) * (ax - cx) + (cx - bx) * (az - cz);
      if (Math.abs(det) < 0.00001) continue;
      for (let iz = top; iz <= bottom; iz++) {
        const z = north + iz * step - cz;
        for (let ix = left; ix <= right; ix++) {
          const x = west + ix * step - cx;
          const u = ((bz - cz) * x + (cx - bx) * z) / det;
          const v = ((cz - az) * x + (ax - cx) * z) / det;
          if (u >= 0 && v >= 0 && u + v <= 1) {
            const h = u * xyz[a + 1] + v * xyz[b + 1] + (1 - u - v) * xyz[c + 1];
            const k = iz * size + ix;
            field[k] = Math.max(field[k], h);
          }
        }
      }
    }
  }
  return {
    sample(xyz, before, after) {
      raster(xyz, before, original);
      raster(xyz, after, baked);
    },
    verify() {
      let union = 0, both = 0, heightError = 0;
      for (let i = 0; i < original.length; i++) {
        if (original[i] > 2 || baked[i] > 2) union++;
        if (original[i] > 2 && baked[i] > 2) {
          both++;
          heightError += Math.abs(original[i] - baked[i]);
        }
      }
      console.log(name, "roof overlap", (both / union).toFixed(3), "mean height error (m)", (heightError / both).toFixed(2));
      if (!both || both / union < 0.95 || heightError / both > 1.2) throw Error(name + " lost significant roof geometry");
    },
  };
}
const checks = [roofCheck("Hartenstraat", 315, -228, 320), roofCheck("Centraal", -936, 254, 850)];

const document = {
  asset: { version: "2.0", copyright: "Kadaster, 3D Basisvoorziening – Gebouwen, CC BY 4.0" },
  scene: 0, scenes: [{ nodes: [] }], nodes: [], meshes: [], accessors: [], bufferViews: [],
  buffers: [{ uri: "source.bin", byteLength: 0 }],
};
const source = openSync(join(cache, "source.bin"), "w");
function accessor(array, spec, target) {
  const bytes = Buffer.from(array.buffer, array.byteOffset, array.byteLength);
  const bufferView = document.bufferViews.length;
  document.bufferViews.push({ buffer: 0, byteOffset: document.buffers[0].byteLength, byteLength: bytes.length, target });
  writeSync(source, bytes);
  document.buffers[0].byteLength += bytes.length;
  return document.accessors.push({ ...spec, bufferView }) - 1;
}
for (const { uri, transform } of tiles) {
  const tile = await get(uri);
  const end = 20 + tile.readUInt32LE(12);
  const data = JSON.parse(tile.toString("utf8", 20, end));
  const binary = tile.subarray(end + 8);
  function read(index) {
    const a = data.accessors[index], view = data.bufferViews[a.bufferView];
    const ext = view.extensions.EXT_meshopt_compression;
    const bytes = new Uint8Array(ext.count * ext.byteStride);
    MeshoptDecoder.decodeGltfBuffer(bytes, ext.count, ext.byteStride,
      binary.subarray(ext.byteOffset, ext.byteOffset + ext.byteLength), ext.mode, ext.filter);
    return { bytes: new DataView(bytes.buffer), stride: ext.byteStride, a };
  }
  // Preserve tile partitions for frustum culling. Discard the national
  // dataset's administrative metadata and weld the flat-shaded seams.
  const points = [], triangles = [], min = [Infinity, Infinity, Infinity], max = min.map(x => -x);
  const vector = new Vector3();
  for (const node of data.nodes) {
    if (node.mesh === undefined) continue;
    const matrix = local.clone().multiply(transform).multiply(yUpToTile).multiply(new Matrix4().fromArray(node.matrix));
    for (const prim of data.meshes[node.mesh].primitives) {
      const pos = read(prim.attributes.POSITION), ind = read(prim.indices), ids = read(prim.attributes._FEATURE_ID_0);
      if (pos.a.componentType !== 5122 || !pos.a.normalized) throw Error("Unknown PDOK positions in " + uri);
      const readUint = a => ({ 5121: "getUint8", 5123: "getUint16", 5125: "getUint32" })[a.a.componentType];
      const feature = readUint(ids), index = readUint(ind);
      const buildings = new Map();
      for (let i = 0; i < ind.a.count; i++) {
        const vi = ind.bytes[index](i * ind.stride + (ind.a.byteOffset ?? 0), true);
        const id = ids.bytes[feature](vi * ids.stride + (ids.a.byteOffset ?? 0), true);
        let building = buildings.get(id);
        if (!building) {
          building = { unique: new Map(), coords: [], indices: [] };
          buildings.set(id, building);
        }
        const offset = vi * pos.stride + (pos.a.byteOffset ?? 0);
        const x = pos.bytes.getInt16(offset, true), y = pos.bytes.getInt16(offset + 2, true), z = pos.bytes.getInt16(offset + 4, true);
        const key = (x + 32768) * 4294967296 + (y + 32768) * 65536 + z + 32768;
        let k = building.unique.get(key);
        if (k === undefined) {
          vector.set(x / 32767, y / 32767, z / 32767).applyMatrix4(matrix);
          k = building.coords.length / 3;
          building.unique.set(key, k);
          building.coords.push(vector.x, vector.y, vector.z);
        }
        building.indices.push(k);
      }
      // Decimate each BAG building independently: a tile-wide triangle
      // budget can erase entire rows of narrow canal houses. Omit ground
      // faces already painted by the orthophoto.
      for (const { coords, indices } of buildings.values()) {
        if (indices.length % 3) throw Error("Triangle crosses PDOK features in " + uri);
        let roof = -Infinity;
        for (let i = 1; i < coords.length; i += 3) roof = Math.max(roof, coords[i]);
        if (roof < 1.8) continue;
        const xyz = Float32Array.from(coords);
        const target = Math.min(indices.length, Math.max(36, 3 * Math.floor(indices.length * 0.18 / 3)));
        const input = Uint32Array.from(indices);
        const [simplified] = MeshoptSimplifier.simplifySloppy(input, xyz, 3, null, target, 0.095);
        const kept = simplified.length >= 12 ? simplified : input;
        for (const check of checks) check.sample(xyz, input, kept);
        const base = points.length / 3;
        for (const k of kept) triangles.push(base + k);
        for (let i = 0; i < xyz.length; i++) {
          const axis = i % 3, v = xyz[i];
          min[axis] = Math.min(min[axis], v);
          max[axis] = Math.max(max[axis], v);
          points.push(v);
        }
      }
    }
  }
  const position = accessor(Float32Array.from(points), { count: points.length / 3, componentType: 5126, type: "VEC3", min, max }, 34962);
  const indices = accessor(Uint32Array.from(triangles), { count: triangles.length, componentType: 5125, type: "SCALAR" }, 34963);
  const mesh = document.meshes.push({ primitives: [{ attributes: { POSITION: position }, indices }] }) - 1;
  document.scenes[0].nodes.push(document.nodes.push({ mesh, name: uri.slice(2, -4).replaceAll("/", "-") }) - 1);
}
closeSync(source);
for (const check of checks) check.verify();
const input = join(cache, "source.gltf");
writeFileSync(input, JSON.stringify(document));
const output = fileURLToPath(new URL("../public/amsterdam-buildings.glb", import.meta.url));
execFileSync("npx", ["--yes", "gltfpack@1.3.0", "-i", input, "-o", output, "-cc", "-ce", "ext", "-kn", "-vp", "15"], { stdio: "inherit" });

// gltfpack rewrites the asset header. Retain the attribution with the model
// as well as on the page, including when the file is downloaded on its own.
const glb = readFileSync(output);
const end = 20 + glb.readUInt32LE(12);
const header = JSON.parse(glb.toString("utf8", 20, end));
header.asset.copyright = document.asset.copyright;
header.asset.extras = { source: root + "tileset.json", license: "https://creativecommons.org/licenses/by/4.0/" };
const json = Buffer.from(JSON.stringify(header));
const prefix = Buffer.alloc(20 + Math.ceil(json.length / 4) * 4, 0x20);
glb.copy(prefix, 0, 0, 20);
json.copy(prefix, 20);
prefix.writeUInt32LE(prefix.length + glb.length - end, 8);
prefix.writeUInt32LE(prefix.length - 20, 12);
writeFileSync(output, Buffer.concat([prefix, glb.subarray(end)]));
