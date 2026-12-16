// Match single-use edge cycles in a linked selection to Studio's sealing caps.
// Vertex IDs, not nearest positions, determine which faces share a boundary.
export function openings(doc, part) {
  const points = new Map(doc.verts.map((v) => [v.id, v.position.map((x, i) => x - part.center[i])]))
  const edges = new Map()
  for (const f of doc.faces) {
    if (!part.ranges.some(([a, b]) => f.id >= a && f.id <= b)) continue
    let a = f.verts.at(-1)
    for (const b of f.verts) {
      const key = a < b ? a + ',' + b : b + ',' + a
      if (edges.has(key)) edges.set(key, null)
      else edges.set(key, [a, b])
      a = b
    }
  }
  const neighbors = new Map()
  function add(a, b) {
    if (!neighbors.has(a)) neighbors.set(a, [])
    neighbors.get(a).push(b)
  }
  for (const edge of edges.values())
    if (edge) {
      add(...edge)
      add(edge[1], edge[0])
    }
  const seen = new Set(),
    rings = []
  for (const start of neighbors.keys()) {
    if (seen.has(start)) continue
    const ring = []
    let prev,
      here = start
    while (!seen.has(here)) {
      seen.add(here)
      const pair = neighbors.get(here)
      if (pair.length !== 2) break
      ring.push(points.get(here))
      ;[prev, here] = [here, pair[0] === prev ? pair[1] : pair[0]]
    }
    if (here !== start || ring.length < 3) continue
    const center = [0, 1, 2].map((i) => ring.reduce((s, p) => s + p[i], 0) / ring.length)
    rings.push({ center, ring })
  }
  return part.anchors.map((a) => {
    const match = rings.filter(
      (r) => r.ring.length === a.edges && Math.hypot(...a.p.map((x, i) => x - r.center[i])) < 0.001,
    )
    if (match.length !== 1) return null
    const ring = match[0].ring
    const [x, y, z] = a.n,
      len = Math.hypot(x, y)
    if (len < 0.001 || Math.abs(z) > 0.2) return null
    const line = ring.map(([u, v, h]) => [((u - a.p[0]) * y - (v - a.p[1]) * x) / len, h - a.p[2]])
    const us = line.map((p) => p[0]),
      hs = line.map((p) => p[1])
    const width = Math.max(...us) - Math.min(...us),
      height = Math.max(...hs) - Math.min(...hs)
    const depth = Math.max(
      ...ring.map((p) => Math.abs(p.reduce((s, q, i) => s + (q - a.p[i]) * a.n[i], 0))),
    )
    return { ring, line, width, height, depth, bottom: Math.min(...hs) }
  })
}

// Store only measurements. Full outlines stay in the local viewer.
export function measure({ line, width, height, depth, bottom }) {
  const horizontal = line.map((v) => v[0])
  const offset = (Math.max(...horizontal) + Math.min(...horizontal)) / 2
  const twiceArea = line.reduce((s, [x, y], i) => {
    const [u, v] = line[(i + 1) % line.length]
    return s + x * v - y * u
  }, 0)
  return { width, height, bottom, offset, depth, fill: Math.abs(twiceArea) / (2 * width * height) }
}

// Compare both rims in a shared plane perpendicular to the passage. Correct
// alignment includes height and offset. Never independently rescale the rims.
export function compare(layout, link, profiles) {
  if (link.surface) return { reason: 'Deck connection', surface: link.surface }
  const a = layout.room[link.a],
    b = layout.room[link.b]
  const angle = layout.checked
    ? a.yaw + Math.atan2(-a.part.anchors[link.capA].n[1], -a.part.anchors[link.capA].n[0])
    : (link.angle ?? a.yaw + (link.i * Math.PI) / 2)
  function project(node, k, origin) {
    const cut = profiles.get(node.part.key)?.[k]
    if (!cut) return null
    const turn = node.yaw - angle
    const u = (node.at[1] - origin[1]) * Math.cos(angle) - (node.at[0] - origin[0]) * Math.sin(angle)
    const points = cut.ring.map(([x, y, z]) => [
      u + x * Math.sin(turn) + y * Math.cos(turn),
      z + node.at[2] - origin[2],
    ])
    const [nx, ny] = node.part.anchors[k].n
    const facing = nx * Math.cos(turn) - ny * Math.sin(turn)
    return { ...cut, points, facing }
  }
  const left = project(a, link.capA, link.start),
    right = project(b, link.capB, link.end)
  if (!left || !right) return { left, right, reason: 'Missing outline' }
  const error = Math.max(distance(left.points, right.points), distance(right.points, left.points))
  const skew =
    left.facing * right.facing > 0 || Math.min(Math.abs(left.facing), Math.abs(right.facing)) < 0.995
  const reason = skew
    ? 'Angled cuts'
    : Math.max(left.depth, right.depth) > 0.02
      ? 'Uneven cut'
      : error > 0.05
        ? 'Different outlines'
        : 'Close outlines'
  return { left, right, error, reason }
}
export function distance(from, to) {
  let max = 0
  for (const [x, y] of from) {
    let min = Infinity,
      prev = to.at(-1)
    for (const p of to) {
      const dx = p[0] - prev[0],
        dy = p[1] - prev[1]
      const u = x - prev[0],
        v = y - prev[1]
      const t = Math.max(0, Math.min(1, (u * dx + v * dy) / (dx * dx + dy * dy || 1)))
      min = Math.min(min, (u - t * dx) ** 2 + (v - t * dy) ** 2)
      prev = p
    }
    max = Math.max(min, max)
  }
  return Math.sqrt(max)
}
