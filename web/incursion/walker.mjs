import { canWalk } from './valley-plan.mjs'

const radius = 0.32,
  height = 1.86,
  eye = 1.72
// The same footprints serve the gallery, the cave roof and scattered trees.
// Query nearby cells only, even when the forest density slider is at maximum.
export function collisionIndex(shapes) {
  const cells = new Map()
  const cell = (x) => Math.floor(x / 6)
  for (const o of shapes) {
    const w = (o.r ?? o.hx) + radius,
      d = (o.r ?? o.hz) + radius
    for (let i = cell(o.x - w); i <= cell(o.x + w); i++)
      for (let j = cell(o.z - d); j <= cell(o.z + d); j++) {
        const key = i + 1024 * j
        if (!cells.has(key)) cells.set(key, [])
        cells.get(key).push(o)
      }
  }
  return (x, z) => {
    const list = cells.get(cell(x) + 1024 * cell(z))
    return (
      list?.filter((o) => {
        if (o.edge) {
          const [a, b, dx, dz] = o.edge
          const t = Math.max(0, Math.min(1, ((x - a) * dx + (z - b) * dz) / (dx * dx + dz * dz)))
          return (x - a - t * dx) ** 2 + (z - b - t * dz) ** 2 < radius ** 2
        }
        return o.r !== undefined
          ? (x - o.x) ** 2 + (z - o.z) ** 2 < (o.r + radius) ** 2
          : Math.abs(x - o.x) < o.hx + radius && Math.abs(z - o.z) < o.hz + radius
      }) ?? []
    )
  }
}
export function walker(plan) {
  const nearby = collisionIndex(plan.obstacles)
  let vx = 0,
    vz = 0,
    vy = 0,
    grounded = true
  function reset() {
    vx = vy = vz = 0
    grounded = true
  }
  function jump() {
    if (grounded) {
      vy = 5.65
      grounded = false
    }
  }
  function advance(pos, dx, dz, fast, dt) {
    const speed = fast ? 7.4 : 4.15
    let feet = pos.y - eye
    const steps = Math.max(1, Math.ceil(dt * 120)),
      t = dt / steps
    for (let i = 0; i < steps; i++) {
      const response = 1 - Math.exp(-t * (grounded ? 18 : 4))
      vx += (dx * speed - vx) * response
      vz += (dz * speed - vz) * response
      for (const axis of ['x', 'z']) {
        const x = pos.x + (axis === 'x' ? vx * t : 0),
          z = pos.z + (axis === 'z' ? vz * t : 0)
        const base = plan.floor(pos.x, pos.z)
        const next = plan.floor(x, z)
        const wall =
          !canWalk(plan, x, z, base) ||
          next > feet + 0.31 ||
          next - base > 0.16 ||
          nearby(x, z).some((o) => o.bottom < feet + height && o.top > feet + 0.025)
        if (wall) {
          if (axis === 'x') vx = 0
          else vz = 0
          continue
        }
        pos[axis] = axis === 'x' ? x : z
      }
      let low = plan.floor(pos.x, pos.z),
        high = Infinity
      for (const obstacle of nearby(pos.x, pos.z)) {
        if (obstacle.bottom > feet) high = Math.min(high, obstacle.bottom - height)
        else if (obstacle.top <= feet + 0.025) low = Math.max(low, obstacle.top)
      }
      if (grounded && feet - low < 0.15) {
        feet = low
        vy = 0
      } else {
        vy -= 14.6 * t
        feet += vy * t
        if (feet >= high) {
          feet = high
          vy = Math.min(0, vy)
        }
        grounded = feet <= low
        if (grounded) {
          feet = low
          vy = 0
        }
      }
    }
    pos.y = feet + eye
    return !grounded || Math.hypot(vx, vz) > 0.025
  }
  function valid(x, z) {
    const h = plan.floor(x, z)
    return canWalk(plan, x, z, h) && !nearby(x, z).some((o) => o.top > h && o.bottom < h + height)
  }
  return { reset, jump, advance, valid }
}
