// Connected components of upward-facing triangles, with ramps included.
// Reuse the same vertex objects for triangles that share a Studio vertex.
// Touching at a single point never connects two floors.
export function floorRegions(tris) {
  const parent = new Map()
  const edges = new Map()
  const root = (t) => {
    while (parent.get(t) !== t) t = parent.get(t)
    return t
  }
  for (const tri of tris) {
    const [a, b, c] = tri
    const u = b.map((x, i) => x - a[i]),
      v = c.map((x, i) => x - a[i])
    const [x, y, z] = u.map((_, i) => u[(i + 1) % 3] * v[(i + 2) % 3] - v[(i + 1) % 3] * u[(i + 2) % 3])
    if (z <= 0.65 * Math.hypot(x, y, z)) continue
    parent.set(tri, tri)
    for (const [i, p] of tri.entries()) {
      const q = tri[(i + 1) % 3],
        other = edges.get(q)?.get(p)
      if (other) parent.set(root(tri), root(other))
      if (!edges.has(p)) edges.set(p, new Map())
      edges.get(p).set(q, tri)
    }
  }
  const ids = new Map()
  return new Map(
    [...parent.keys()].map((tri) => {
      const region = root(tri)
      if (!ids.has(region)) ids.set(region, ids.size)
      return [tri, ids.get(region)]
    }),
  )
}
