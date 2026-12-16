import { walker } from './walker.mjs'

// A narrow strip follows each surveyed path. Test the same collision shapes
// as Walk, including the actual linked walls and vegetation. Integer origins
// let neighbouring squares share identical height samples in Studio.
export function walkGrid(plan) {
  const player = walker(plan)
  const key = (x, z) => x + z * 1024
  const candidates = new Map(),
    samples = new Map()
  for (const { points } of plan.routes) {
    for (let i = 1; i < points.length; i++) {
      const a = points[i - 1],
        b = points[i]
      const steps = Math.ceil(2 * Math.hypot(b.x - a.x, b.z - a.z))
      for (let j = 0; j <= steps; j++) {
        const t = j / steps,
          x = Math.round(a.x + t * (b.x - a.x)),
          z = Math.round(a.z + t * (b.z - a.z))
        for (let dz = -2; dz < 2; dz++)
          for (let dx = -2; dx < 2; dx++) {
            const id = key(x + dx, z + dz)
            if (!candidates.has(id)) candidates.set(id, [x + dx, z + dz])
          }
      }
    }
  }
  function probe(x, z) {
    const id = key(x, z)
    if (!samples.has(id)) samples.set(id, player.valid(x, z) ? plan.floor(x, z) : NaN)
    return samples.get(id)
  }
  const cells = new Map()
  for (const [id, [x, z]] of candidates) {
    const hs = [probe(x, z), probe(x + 1, z), probe(x + 1, z + 1), probe(x, z + 1)]
    if (!hs.every(Number.isFinite)) continue
    // Bound the gradient of both source triangles, using the same diagonal
    // as meshHeight. A steep diagonal can pass four edge-only checks.
    if ([1, 3].some((i) => Math.hypot(hs[i] - hs[0], hs[i] - hs[2]) > 0.63)) continue
    // Include the centre and half edges to avoid bridging narrow barriers.
    if (
      ![
        [0.5, 0.5],
        [0.5, 0],
        [1, 0.5],
        [0.5, 1],
        [0, 0.5],
      ].every(([u, v]) => Number.isFinite(probe(x + u, z + v)))
    )
      continue
    cells.set(id, [x, z, ...hs])
  }
  const start = key(Math.floor(plan.site.x), plan.site.z)
  const reachable = new Set()
  if (cells.has(start)) reachable.add(start)
  for (const id of reachable) {
    for (const delta of [-1, 1, -1024, 1024]) {
      const next = id + delta
      if (cells.has(next)) reachable.add(next)
    }
  }
  const walk_cells = [...reachable].map((id) => cells.get(id))
  // Match Studio's six sector centres per cell. Each corner quad has two
  // edge midpoints and the triangle centroid as its other three vertices.
  function reaches(p, [x, z, a, b, c, d]) {
    if (Math.abs(x + 0.5 - p.x) > 1.1 || Math.abs(z + 0.5 - p.z) > 1.1) return false
    const corners = [
      [x, a, z],
      [x + 1, b, z],
      [x + 1, c, z + 1],
      [x, d, z + 1],
    ]
    for (const triangle of [
      [0, 2, 1],
      [0, 3, 2],
    ]) {
      for (const i of triangle) {
        const mid = (axis) =>
          triangle.reduce((sum, j) => sum + corners[j][axis] * (i === j ? 14 : 5), 0) / 24
        if (Math.hypot(mid(0) - p.x, mid(1) - p.y, mid(2) - p.z) <= 0.6) return true
      }
    }
    return false
  }
  const missed = plan.places.filter((p) => !walk_cells.some((cell) => reaches(p, cell)))
  return { walk_cells, missed: missed.map((p) => p.id) }
}
