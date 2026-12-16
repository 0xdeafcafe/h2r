// Recompute the connection index from local Studio documents. Store identifiers,
// endpoint measurements and compatible pair IDs only, never source triangles.
import { readFile, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { openings, measure, distance } from './openings.mjs'
import catalogue from './catalogue.json' with { type: 'json' }
const sub = (a, b) => a.map((v, i) => v - b[i])
const dot = (a, b) => a.reduce((s, v, i) => s + v * b[i], 0)
const shift = (p, d, a) => p.map((x, i) => x + d[i] * a)
const roots = process.argv.slice(2)
const ports = [],
  profiles = []
function floor(tris, [x, y, z]) {
  for (const [a, b, c] of tris) {
    const u = sub(b, a),
      v = sub(c, a),
      d = u[0] * v[1] - u[1] * v[0]
    if (d < 1e-8) continue
    const s = ((x - a[0]) * v[1] - (y - a[1]) * v[0]) / d
    const t = ((y - a[1]) * u[0] - (x - a[0]) * u[1]) / d
    if (
      s >= -0.00001 &&
      t >= -0.00001 &&
      s + t < 1.00001 &&
      Math.abs(z - a[2] - s * u[2] - t * v[2]) < 0.17
    )
      return true
  }
  return false
}
for (const part of catalogue.parts) {
  let doc
  for (const root of roots) {
    for (const base of [join(root, part.map), root]) {
      const f = await readFile(join(base, part.target + '.json'), 'utf8').catch(() => null)
      if (f) {
        doc = JSON.parse(f)
        break
      }
    }
    if (doc) break
  }
  if (doc?.target !== part.target) throw Error('Missing ' + part.key)
  // An upward-facing break can cut a ramp or a floor (often an
  // elevator shaft). A matching doorway alone cannot complete such a room.
  if (part.anchors.some((a) => a.n[2] > 0.6)) continue
  const points = new Map(doc.verts.map((v) => [v.id, sub(v.position, part.center)]))
  const tris = doc.faces
    .filter((f) => part.ranges.some(([a, b]) => f.id >= a && f.id <= b))
    .map((f) => f.verts.map((i) => points.get(i)))
  if (
    tris.length !== part.ranges.reduce((s, [a, b]) => s + b - a + 1, 0) ||
    tris.some((t) => t.length !== 3 || t.some((p) => !p?.every(Number.isFinite)))
  )
    throw Error('Incomplete triangles: ' + part.key)
  const verts = tris.flat()
  const cuts = openings(doc, part)
  for (const [k, cut] of cuts.entries()) {
    if (
      Math.abs(part.anchors[k].n[2]) > 0.09 ||
      !cut ||
      cut.depth > 0.02 ||
      cut.height < 0.8 ||
      cut.width < 0.56 ||
      cut.width > 8 ||
      cut.height > 7
    )
      continue
    const { p, n } = part.anchors[k]
    const { offset, bottom } = measure(cut)
    const length = Math.hypot(n[0], n[1])
    let dir = [n[0] / length, n[1] / length, 0]
    const pt = shift(p, [dir[1], -dir[0], 0], offset)
    pt[2] += bottom
    const extent = verts.map((v) => dot(sub(v, pt), dir))
    if (Math.max(...extent) > 0.04) {
      if (Math.min(...extent) < -0.04) continue
      dir = dir.map((x) => -x)
    }
    const along = [-dir[1], dir[0], 0]
    const line = cut.ring.map((v) => [dot(sub(v, pt), along), v[2] - pt[2]])
    // Require clearance through the center, then sample the actual approach floor.
    const inside = (x, y) =>
      line.reduce((count, [u, v], i) => {
        const [s, t] = line[(i + 1) % line.length]
        return count + Number(v > y !== t > y && x < u + ((y - v) * (s - u)) / (t - v))
      }, 0) % 2
    if (
      ![-0.19, 0, 0.19].every(
        (x) =>
          [0.06, 0.35, 0.72].every((y) => inside(x, y)) &&
          [0.055, 0.23].every((d) => floor(tris, shift(shift(pt, dir, -d), along, x))),
      )
    )
      continue
    const id = part.key + '@' + k
    ports.push({
      id,
      key: part.key,
      cap: k,
      pt,
      angle: Math.atan2(dir[1], dir[0]),
      width: cut.width,
      mates: [],
    })
    profiles.push(line)
  }
}
for (const [i, p] of ports.entries())
  for (let j = i + 1; j < ports.length; j++) {
    const q = ports[j]
    if (Math.abs(p.width - q.width) > 0.05 || p.key === q.key) continue
    const a = profiles[i],
      b = profiles[j].map(([u, v]) => [-u, v])
    if (Math.max(distance(a, b), distance(b, a)) > 0.02) continue
    p.mates.push(q.id)
    q.mates.push(p.id)
  }
const candidates = ports.filter((p) => p.mates.length)
console.log('floor', ports.length, 'matched', candidates.length)
for (const map of Object.keys(catalogue.maps)) {
  const ids = ports.filter((p) => p.key.startsWith(map + '-'))
  console.log(
    map,
    ids.map((p) => p.key.split('-').at(-1) + ':' + p.cap + '=' + p.mates.length).join(' '),
  )
}
await writeFile(
  new URL('fits.json', import.meta.url),
  '[\n' +
    candidates
      .map(
        (p) =>
          '  ' + JSON.stringify(p, (_, v) => (typeof v === 'number' ? Math.round(v * 1e6) / 1e6 : v)),
      )
      .join(',\n') +
    '\n]\n',
)
