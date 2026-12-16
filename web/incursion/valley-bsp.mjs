import { byKey, title, code, game, turn, random } from './layout.mjs'
import { assemble } from './assembly.mjs'
import fits from './room-fits.json' with { type: 'json' }

const scale = 3.048
const sockets = new Map(fits.map((f) => [f.id, f]))
const gallery = 'b30-e2e90175-8'
const banks = ['9', '11', '44', '45'].map((i) => 'deathisland-e25200de-' + i)
const transmitters = ['22', '23', '37', '38'].map((i) => 'dangercanyon-e24d00d9-' + i)
export function sourceKeys(plan) {
  return [plan.gauge.key, gallery, ...banks, ...transmitters]
}

// Put a pair of opposed through passages on a service aisle. Align the
// welded threshold to its centre and leave both outside mouths open.
function aisle(plan, site, pool, docs) {
  const parts = pool.filter((key) => docs.has(key)).map((key) => byKey.get(key))
  if (parts.length < 2) return []
  const layout = assemble(
    { rooms: true, count: 2, style: 'spine' },
    parts,
    random(plan.seed + Math.round(site.z)),
  )
  if (layout.room.length !== 2) return []
  const joint = layout.links[0]
  const angle = (site.side < 0 ? Math.PI : 0) - joint.angle
  return layout.room.map((n) => {
    const offset = turn(
      n.at.map((v, i) => v - joint.start[i]),
      angle,
    )
    return {
      id: site.id,
      key: n.part.key,
      yaw: n.yaw + angle,
      at: [site.x + offset[0] * scale, site.y + 0.135 + offset[2] * scale, site.z - offset[1] * scale],
      floor: site.y + 0.135,
      port: n.taken[0],
    }
  })
}
export function installations(plan, docs) {
  const sites = new Map()
  if (docs.has(gallery)) {
    // The T junction faces upstream. Place its two inline doors on the deck
    // centreline and let the third opening overlook the intake conduits.
    const socket = sockets.get(gallery + '@0')
    for (const [i, s] of plan.stations.entries()) {
      const id = i ? 'relay' : 'intake',
        floor = plan.site.grade + 0.16
      sites.set(id, [
        {
          id,
          key: gallery,
          yaw: -Math.PI / 2,
          at: [s.x, floor - socket.pt[2] * scale, s.z - socket.pt[0] * scale],
          floor,
        },
      ])
    }
  }
  for (const b of plan.branches) {
    const pool = b.id === 'reserve' ? banks : b.id === 'uplink' ? transmitters : null
    if (!pool) continue
    const result = aisle(plan, b, pool, docs)
    if (result.length) sites.set(b.id, result)
  }
  return sites
}
export function describe(key) {
  const p = byKey.get(key)
  return {
    title: title(p) + ' · ' + code(p),
    source: 'Halo ' + game(p) + ' · Linked BSP',
    key,
    target: p.target,
    map: p.map,
    detail: p.faces + ' source faces · Native scale · World-projected material',
  }
}
export { scale }
