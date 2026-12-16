// Re-measure reviewed, connected face selections in local geometry.read documents.
// Emit selection recipes and scalar measurements. No source triangles or bitmaps.
import { readFile, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'
const reviewed = {
  colossus: ['f2f4117f', 11, 12, 31, 33, 8, 32],
  coagulation: ['f2f51180', 7, 20],
  deltatap: ['f2f81173', 4, 8],
  dune: ['f38d1206', 11, 17],
  lockout: ['f2e0115b', 8],
  guardian: ['e23d00c9', 0, 8],
  gephyrophobia: ['e24300cf', 30, 91],
  dangercanyon: ['e24d00d9', 37, 49, 59],
}
const vec = [0, 1, 2],
  sub = (a, b) => a.map((v, i) => v - b[i]),
  cross = (a, b) => vec.map((i) => a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
const mean = (ar) => vec.map((i) => ar.reduce((s, p) => s + p[i], 0) / ar.length)
export function regions(doc, map) {
  const points = new Map(doc.verts.map((v) => [v.id, v.position]))
  const adj = new Map(),
    edges = []
  for (const [i, f] of doc.faces.entries()) {
    if (f.verts.length !== 3 || !f.verts.every((id) => points.has(id)))
      throw Error('Invalid triangle in ' + doc.target)
    const e = []
    for (const [j, a] of f.verts.entries()) {
      const b = f.verts[(j + 1) % 3],
        k = a < b ? a + ',' + b : b + ',' + a
      if (!adj.has(k)) adj.set(k, [])
      const d = adj.get(k)
      d.push(i)
      e.push([a, b, d])
    }
    edges.push(e)
  }
  const seen = new Set(),
    out = []
  for (const i of doc.faces.keys()) {
    if (seen.has(i)) continue
    const q = [i],
      ids = [],
      rim = [],
      vs = new Set(),
      slots = new Set()
    let invalid = false,
      floor = 0,
      wall = 0,
      area = 0
    while (q.length) {
      const j = q.pop()
      if (seen.has(j)) continue
      seen.add(j)
      const f = doc.faces[j],
        [a, b, c] = f.verts.map((id) => points.get(id))
      const n = cross(sub(b, a), sub(c, a)),
        l = Math.hypot(...n)
      area += l / 2
      if (n[2] > 0.85 * l) floor += l / 2
      if (Math.abs(n[2]) < l * 0.23) wall += l / 2
      ids.push(f.id)
      slots.add(f.material)
      for (const [a, b, d] of edges[j]) {
        vs.add(a)
        if (d.length === 1) rim.push([a, b])
        if (d.length > 2) invalid = true
        for (const k of d) if (!seen.has(k)) q.push(k)
      }
    }
    if (invalid || ids.length < 12 || floor < 0.3 || !rim.length) continue
    const ps = [...vs].map((v) => points.get(v)),
      lo = vec.map((i) => Math.min(...ps.map((p) => p[i]))),
      hi = vec.map((i) => Math.max(...ps.map((p) => p[i])))
    const dims = sub(hi, lo),
      center = mean([hi, lo])
    if (Math.max(...dims) > 36 || dims[2] > 16 || dims[2] < 0.56 || Math.min(...dims.slice(0, 2)) < 0.55)
      continue
    const next = new Map(rim),
      visited = new Set(),
      anchors = []
    let bad = 0
    for (const start of next.keys()) {
      if (visited.has(start)) continue
      let x = start
      const ring = []
      while (!visited.has(x) && next.has(x)) {
        visited.add(x)
        ring.push(sub(points.get(x), center))
        x = next.get(x)
      }
      if (start !== x || ring.length < 3) {
        bad++
        continue
      }
      const normal = mean(ring.map((p, j) => cross(ring[(j + 1) % ring.length], p)))
      const mag = Math.hypot(...normal)
      if (mag < 1e-6) {
        bad++
        continue
      }
      anchors.push({
        k: anchors.length,
        n: normal.map((v) => v / mag),
        p: mean(ring),
        edges: ring.length,
      })
    }
    if (!anchors.length || bad || rim.length !== next.size) continue
    const ranges = []
    for (const id of ids.sort((a, b) => a - b)) {
      const r = ranges.at(-1)
      if (r && id === r[1] + 1) r[1]++
      else ranges.push([id, id])
    }
    const key = map + '-' + doc.target.split(':').slice(1).join('-')
    out.push({
      key,
      map,
      target: doc.target,
      dims,
      center,
      faces: ids.length,
      slots: slots.size,
      anchors,
      floor,
      vertical: wall / area,
      ranges,
      survey: true,
    })
  }
  return out
}

async function collect(roots) {
  const result = []
  for (const [map, [bsp, ...targets]] of Object.entries(reviewed)) {
    for (const id of targets) {
      const target = 'cluster:' + bsp + ':' + id
      let doc
      for (const root of roots) {
        for (const dir of [join(root, map), root]) {
          const text = await readFile(join(dir, target + '.json'), 'utf8').catch((e) => {
            if (e.code !== 'ENOENT') throw e
          })
          if (text) {
            doc = JSON.parse(text)
            break
          }
        }
        if (doc) break
      }
      if (doc?.target !== target) throw Error('Missing document ' + target)
      const component = regions(doc, map).find((p) => p.ranges[0][0] === 0)
      if (!component) throw Error('No complete component at face 0 in ' + target)
      result.push(component)
    }
  }
  const encode = (p) =>
    JSON.stringify(p, (_, v) => (typeof v === 'number' ? Math.round(v * 1e6) / 1e6 : v))
  await writeFile(
    new URL('rooms.json', import.meta.url),
    '[\n' + result.map((p) => '  ' + encode(p)).join(',\n') + '\n]\n',
  )
  console.log(result.length + ' connected selections')
}
if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url)
  await collect(process.argv.slice(2))
