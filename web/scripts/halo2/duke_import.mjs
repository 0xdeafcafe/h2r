// Turn a downloaded Duke controller into the room's controller
// (docs/apps/h2-web/web-room-pads.md): stands it in the page's
// frame and writes its credit. Run from web/:
//
//   bun scripts/halo2/duke_import.mjs --src DOWNLOAD.glb --out DIR \
//       [--up +z] [--top +y] [--width 0.255] \
//       [--title T --author A --licence L --href URL --licence-href URL]
//
// The download is data: the script reads its JSON and copies its binary
// chunk, and runs nothing from it. It puts the model under one new root that
// lays it face up (--up, the model's axis out of its face, to +Y), its top
// edge, where the cable leaves, away from the player (--top to -Z), scales it
// to --width metres across, and stands it on y = 0, centred on x and z. The
// axes are the model's after its own node transforms. It writes DIR/duke.glb
// and, given --title, the credit in web/src/halo2/roomCredits.json. Then pack
// it: room-pack.mjs --duke DIR/duke.glb.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i < 0 ? fallback : process.argv[i + 1];
};
const src = arg("src");
const out = arg("out");
if (!src || !out) throw new Error("usage: duke_import.mjs --src DOWNLOAD.glb --out DIR [--up +z] [--top +y] [--width 0.255]");

/** 4x4 matrices, column-major as glTF keeps them. */
const IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
const mul = (a, b) => {
  const o = new Array(16).fill(0);
  for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) for (let k = 0; k < 4; k++) o[c * 4 + r] += a[k * 4 + r] * b[c * 4 + k];
  return o;
};
const apply = (m, [x, y, z]) => [0, 1, 2].map((r) => m[r] * x + m[4 + r] * y + m[8 + r] * z + m[12 + r]);
function local(node) {
  if (node.matrix) return node.matrix;
  const [x, y, z, w] = node.rotation ?? [0, 0, 0, 1];
  const [sx, sy, sz] = node.scale ?? [1, 1, 1];
  const [tx, ty, tz] = node.translation ?? [0, 0, 0];
  return [
    (1 - 2 * (y * y + z * z)) * sx, 2 * (x * y + z * w) * sx, 2 * (x * z - y * w) * sx, 0,
    2 * (x * y - z * w) * sy, (1 - 2 * (x * x + z * z)) * sy, 2 * (y * z + x * w) * sy, 0,
    2 * (x * z + y * w) * sz, 2 * (y * z - x * w) * sz, (1 - 2 * (x * x + y * y)) * sz, 0,
    tx, ty, tz, 1,
  ];
}
const axis = (s) => {
  const m = /^([+-])([xyz])$/.exec(s);
  if (!m) throw new Error(`an axis is +x, -x, +y, -y, +z or -z, not ${s}`);
  const v = [0, 0, 0];
  v["xyz".indexOf(m[2])] = m[1] === "-" ? -1 : 1;
  return v;
};
const cross = ([a, b, c], [d, e, f]) => [b * f - c * e, c * d - a * f, a * e - b * d];

// The GLB's two chunks.
const bytes = readFileSync(resolve(src));
if (bytes.readUInt32LE(0) !== 0x46546c67 || bytes.readUInt32LE(4) !== 2) throw new Error(`${src} is not a glTF 2 binary`);
const jsonLength = bytes.readUInt32LE(12);
const gltf = JSON.parse(bytes.subarray(20, 20 + jsonLength).toString("utf8"));
const binAt = 20 + jsonLength;
const bin = binAt < bytes.length ? bytes.subarray(binAt + 8, binAt + 8 + bytes.readUInt32LE(binAt)) : Buffer.alloc(0);
if ((gltf.buffers ?? []).some((b) => b.uri)) throw new Error("the model keeps a buffer outside the file");
if ((gltf.images ?? []).some((i) => i.uri)) throw new Error("the model keeps an image outside the file");

// Its bounds in its own scene's frame, from the accessors' corners.
const scene = gltf.scenes[gltf.scene ?? 0];
const lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
const walk = (i, parent) => {
  const node = gltf.nodes[i];
  const world = mul(parent, local(node));
  for (const p of node.mesh !== undefined ? gltf.meshes[node.mesh].primitives : []) {
    const { min, max } = gltf.accessors[p.attributes.POSITION];
    for (const x of [min[0], max[0]]) for (const y of [min[1], max[1]]) for (const z of [min[2], max[2]]) {
      const q = apply(world, [x, y, z]);
      for (let k = 0; k < 3; k++) { lo[k] = Math.min(lo[k], q[k]); hi[k] = Math.max(hi[k], q[k]); }
    }
  }
  for (const c of node.children ?? []) walk(c, world);
};
for (const i of scene.nodes) walk(i, IDENTITY);

// Face up, top edge away, at its width, on the floor.
const up = axis(arg("up", "+z")), top = axis(arg("top", "+y"));
const away = top.map((v) => -v); // the page's +Z is toward the player: the top edge goes to -Z
const right = cross(up, away);
// Rows of the turn: the page's x, y and z in the model's axes.
const turn = [...right, 0, ...up, 0, ...away, 0, 0, 0, 0, 1];
const rotate = [turn[0], turn[4], turn[8], 0, turn[1], turn[5], turn[9], 0, turn[2], turn[6], turn[10], 0, 0, 0, 0, 1];
const corners = [];
for (const x of [lo[0], hi[0]]) for (const y of [lo[1], hi[1]]) for (const z of [lo[2], hi[2]]) corners.push(apply(rotate, [x, y, z]));
const rlo = [0, 1, 2].map((k) => Math.min(...corners.map((c) => c[k])));
const rhi = [0, 1, 2].map((k) => Math.max(...corners.map((c) => c[k])));
const s = Number(arg("width", "0.255")) / (rhi[0] - rlo[0]);
const place = [s, 0, 0, 0, 0, s, 0, 0, 0, 0, s, 0, -s * (rlo[0] + rhi[0]) / 2, -s * rlo[1], -s * (rlo[2] + rhi[2]) / 2, 1];
const root = { name: "duke", matrix: mul(place, rotate), children: [...scene.nodes] };
gltf.nodes.push(root);
scene.nodes = [gltf.nodes.length - 1];
const size = [0, 1, 2].map((k) => ((rhi[k] - rlo[k]) * s * 1000).toFixed(0));
console.log(`stood: ${size[0]} x ${size[1]} x ${size[2]} mm (width, height, depth)`);

// Out as a GLB again.
mkdirSync(out, { recursive: true });
let json = Buffer.from(JSON.stringify(gltf));
json = Buffer.concat([json, Buffer.alloc((4 - (json.length % 4)) % 4, 0x20)]);
const body = Buffer.concat([bin, Buffer.alloc((4 - (bin.length % 4)) % 4)]);
const chunk = (type, data) => {
  const h = Buffer.alloc(8);
  h.writeUInt32LE(data.length, 0);
  h.writeUInt32LE(type, 4);
  return [h, data];
};
const head = Buffer.alloc(12);
head.writeUInt32LE(0x46546c67, 0);
head.writeUInt32LE(2, 4);
head.writeUInt32LE(12 + 8 + json.length + 8 + body.length, 8);
writeFileSync(join(out, "duke.glb"), Buffer.concat([head, ...chunk(0x4e4f534a, json), ...chunk(0x004e4942, body)]));
console.log(`${join(out, "duke.glb")}`);

const title = arg("title");
if (title) {
  const path = join(here, "..", "..", "src", "halo2", "roomCredits.json");
  const rows = JSON.parse(readFileSync(path, "utf8")).filter((r) => r.for !== "controller");
  const at = rows.findIndex((r) => r.for === "console") + 1;
  rows.splice(at, 0, { for: "controller", what: title, by: arg("author", ""), licence: arg("licence", "CC BY 4.0"), href: arg("href", ""), licenceHref: arg("licence-href", "https://creativecommons.org/licenses/by/4.0/") });
  // One row a line, spaced as xbox_import.py's json.dumps writes them.
  const row = (r) => "{" + Object.entries(r).map(([k, v]) => `${JSON.stringify(k)}: ${JSON.stringify(v)}`).join(", ") + "}";
  writeFileSync(path, "[\n" + rows.map((r) => "  " + row(r)).join(",\n") + "\n]\n");
}
