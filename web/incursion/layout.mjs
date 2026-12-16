import { assemble, compatible } from './assembly.mjs'
import additions from './rooms.json' with { type: 'json' }
import catalogue from './catalogue.json' with { type: 'json' }
import measurements from './door-measures.json' with { type: 'json' }
import { families } from './families.mjs'

export const { maps, verified } = catalogue
export const parts = [...catalogue.parts, ...additions]
export const byKey = new Map(parts.map((p) => [p.key, p]))
export const game = (p) => maps[p.map][0]
export const title = (p) => maps[p.map][1]
export const code = (p) => p.target.split(':')[2].padStart(2, '0')
export const clamp = (n, lo, hi) => Math.max(lo, Math.min(hi, n))
export const pickable = (p) =>
  !p.source?.landmark &&
  Math.min(...p.dims.slice(0, 2)) >= (p.survey ? 0.9 : 1.45) &&
  p.dims[2] >= 0.56 &&
  Math.max(...p.dims) <= 25 &&
  p.dims[2] < 14 &&
  p.faces >= 16
export const activeMaps = Object.keys(maps).filter((m) => parts.some((p) => p.map === m && pickable(p)))
const stylePools = Object.values(families)
  .map(([, pool]) => pool)
  .filter((pool) => compatible(parts.filter((p) => pickable(p) && pool.includes(p.map))).length)
export function styleForSeed(seed) {
  return stylePools[Math.floor(random(seed)() * stylePools.length)]
}
export const defaults = {
  seed: 24,
  rooms: true,
  autoStyle: true,
  fitted: true,
  count: 5,
  style: 'junction',
  exterior: '',
  interior: '',
  pool: styleForSeed(24),
  gap: 0.7,
  fitDoors: true,
}
export function random(seed) {
  let a = seed >>> 0
  return () => {
    a = (a + 0x6d2b79f5) | 0
    let t = Math.imul(a ^ (a >>> 15), 1 | a)
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296
  }
}
export const turn = ([x, y, z = 0], r) => [
  x * Math.cos(r) - y * Math.sin(r),
  x * Math.sin(r) + y * Math.cos(r),
  z,
]
export const plus = (a, b) => a.map((v, i) => v + b[i])
export const minus = (a, b) => a.map((v, i) => v - b[i])
export const world = (node, p) => plus(node.at, turn(p, node.yaw))
const axis = (i) => [Math.round(Math.cos((i * Math.PI) / 2)), Math.round(Math.sin((i * Math.PI) / 2)), 0]
export const heading = ([x, y]) => (Math.round((Math.atan2(y, x) * 2) / Math.PI) + 4) % 4
const overlaps = (a, b) =>
  [0, 1].every((i) => Math.abs(a.at[i] - b.at[i]) < (a.size[i] + b.size[i]) / 2 + 0.035)
export function bounds(node) {
  const [x, y, z] = node.part.dims
  return { at: node.at, size: heading(turn([1, 0], node.yaw)) % 2 ? [y, x, z] : [x, y, z] }
}
const sides = [0, 1, 2, 3]
export const openingSize = (part, cap) => measurements[part.key]?.[cap]
export function discrepancy(a, b) {
  if (!a || !b) return Infinity
  return Math.max(
    Math.abs(Math.log(a.width / b.width)),
    Math.abs(Math.log(a.height / b.height)),
    Math.abs(a.fill - b.fill),
    a.depth / a.width,
    b.depth / b.width,
  )
}
function dock(p, d, fit) {
  const n = axis(d),
    extent = p.dims[d % 2] / 2
  // Prefer an outer cut. Plan-only bays remain explicit in the exported recipe.
  const candidates = p.anchors.filter(
    (a) =>
      Math.abs(a.n[2]) < (fit ? 0.2 : 0.12) &&
      heading(a.p) === d &&
      Math.abs(a.n[d % 2]) > 0.61 &&
      Math.abs(a.p[d % 2]) > extent * 0.5,
  )
  const a = candidates.sort((a, b) => b.edges - a.edges)[0]
  const size = fit && a ? openingSize(p, a.k) : null
  if (size) {
    // The Studio center is a vertex average. Uneven bevels can put it far
    // from the middle of the opening. Use the center of the threshold.
    const [x, y] = a.n,
      scale = size.offset / Math.hypot(x, y)
    return { d, pt: plus(a.p, [scale * y, -scale * x, size.bottom]), cap: a.k, size }
  }
  const pt = n.map((v) => v * extent)
  pt[2] = -0.5 * p.dims[2] + 0.5
  return { d, pt: a?.p ?? pt, cap: a?.k ?? null }
}
function node(part, at, yaw, fit) {
  return { part, at, yaw, ports: sides.map((i) => dock(part, i, fit)), taken: [] }
}
function order(rng, list) {
  return list
    .map((x) => [rng(), x])
    .sort((a, b) => a[0] - b[0])
    .map((x) => x[1])
}
function join(a, i, b, j, room, links, boxes, gap) {
  const pa = a.ports[i],
    pb = b.ports[j],
    start = world(a, pa.pt)
  const dir = turn(axis(i), a.yaw)
  const end = plus(
    start,
    dir.map((v) => v * gap),
  )
  b.yaw = a.yaw + ((i - j + 2) * Math.PI) / 2
  b.at = minus(end, turn(pb.pt, b.yaw))
  const width =
    pa.size && pb.size
      ? Math.min(pa.size.width, pb.size.width)
      : Math.min(1.38, a.part.dims[1 - (i % 2)] * 0.47, b.part.dims[1 - (j % 2)] * 0.47)
  const size = heading(dir) % 2 ? [width, gap] : [gap, width]
  const path = { at: plus(start, end).map((v) => v / 2), size }
  if (boxes.some((o) => overlaps(o, bounds(b)) || (o.node !== a && overlaps(o, path)))) return false
  a.taken.push(i)
  b.taken.push(j)
  links.push({ a: room.indexOf(a), b: room.length, i, j, start, end, width, capA: pa.cap, capB: pb.cap })
  room.push(b)
  boxes.push({ ...bounds(b), node: b }, path)
  return true
}
export function generate(opts) {
  const rng = random(opts.seed),
    candidates = (opts.rooms ? parts : catalogue.parts).filter(
      (p) => opts.pool.includes(p.map) && pickable(p),
    )
  if (opts.fitted) return assemble(opts, candidates, rng)
  if (!candidates.length) throw Error('Choose a source with usable dimensions.')
  const room = [],
    links = [],
    boxes = []
  for (let k = 0; k < opts.count; k++) {
    const force = k === 0 ? opts.exterior : k === 1 ? opts.interior : ''
    const choice = opts.picks?.[k]
    const pool = candidates.filter((p) => (!force || p.map === force) && (!choice || p.key === choice))
    if (!pool.length) throw Error('The requested source is outside the active pool.')
    const ranked = pool
      .map((p) => {
        const span = Math.max(p.dims[0], p.dims[1])
        const score =
          rng() * 3 -
          Math.abs(Math.log(span / (k === 1 ? 8 : 5.5))) -
          (room.some((n) => n.part === p) ? 5 : 0) -
          (room.some((n) => n.part.map === p.map) ? 1.05 : 0) +
          Math.min(p.anchors.length, 3) * 0.2 +
          (p.floor > 0.8 ? 0.25 : 0)
        return { p, score }
      })
      .sort((a, b) => b.score - a.score)
    if (!k) {
      const p = ranked[0].p,
        first = node(p, [0, 0, p.dims[2] / 2], 0, opts.fitDoors)
      room.push(first)
      boxes.push({ ...bounds(first), node: first })
      continue
    }
    const parents = order(rng, room)
    if (opts.style === 'spine') parents.sort((a, b) => room.indexOf(b) - room.indexOf(a))
    else if (opts.style === 'hub') parents.sort((a, b) => room.indexOf(a) - room.indexOf(b))
    else if (k > 2 && rng() < 0.62) parents.sort((a, b) => b.taken.length - a.taken.length)
    let placed = false
    // Only suggest a new opening when no pair of existing cuts can be placed.
    outer: for (const requireCaps of [true, false])
      for (const parent of parents) {
        const free = order(
          rng,
          sides.filter((i) => !parent.taken.includes(i)),
        )
        if (opts.style === 'spine' && parent.taken.length)
          free.sort(
            (a, b) => Number((b + 2) % 4 === parent.taken[0]) - Number((a + 2) % 4 === parent.taken[0]),
          )
        else
          free.sort((a, b) => Number(parent.ports[b].cap != null) - Number(parent.ports[a].cap != null))
        const options = []
        for (const { p, score } of ranked.slice(0, 20)) {
          const b = node(p, [0, 0, 0], 0, opts.fitDoors),
            ports = order(rng, sides).sort(
              (a, c) => Number(b.ports[c].cap != null) - Number(b.ports[a].cap != null),
            )
          for (const i of free)
            for (const j of ports) {
              if (requireCaps && (parent.ports[i].cap == null || b.ports[j].cap == null)) continue
              if (opts.fitDoors && requireCaps) {
                const delta = discrepancy(parent.ports[i].size, b.ports[j].size)
                const straight = opts.style === 'spine' && (i + 2) % 4 === parent.taken[0]
                options.push({ i, b, j, priority: score - 7 * delta + (straight ? 1 : 0) })
              } else if (join(parent, i, b, j, room, links, boxes, opts.gap)) {
                placed = true
                break outer
              }
            }
        }
        for (const { i, b, j } of options.sort((x, y) => y.priority - x.priority)) {
          if (join(parent, i, b, j, room, links, boxes, opts.gap)) {
            placed = true
            break outer
          }
        }
      }
    if (!placed) throw Error('No clear connection. Try another seed or more source maps.')
  }
  return { room, links, checked: false }
}

// Keep the original cap indices. Studio renumbers the remaining caps after each weld.
export function replay(index) {
  const v = verified[index],
    room = v.ids.map((id) => node(byKey.get(id), [0, 0, 0], 0)),
    links = []
  for (const [a, i, b, j] of v.steps) {
    const left = room[a],
      right = room[b],
      pa = left.part.anchors[i],
      pb = right.part.anchors[j]
    const dir = turn(pa.n, left.yaw)
    right.yaw = Math.atan2(-dir[1], -dir[0]) - Math.atan2(pb.n[1], pb.n[0])
    const start = world(left, pa.p)
    right.at = minus(start, turn(pb.p, right.yaw))
    const sideA = heading(pa.p),
      sideB = heading(pb.p)
    left.taken.push(sideA)
    right.taken.push(sideB)
    links.push({ a, b, i: sideA, j: sideB, start, end: world(right, pb.p), width: 1, capA: i, capB: j })
  }
  return { room, links, checked: true }
}

export function recipe(config, layout) {
  const { room, links, checked } = layout
  const record = {
    format: 'incursion.facility/1',
    config,
    fit: checked ? 'studio-sampled' : 'proposed',
    pieces: room.map(({ part: p, at, yaw }) => ({
      key: p.key,
      game: game(p),
      map: p.map,
      target: p.target,
      faces: p.ranges,
      position: at,
      yaw,
      sourceCenter: p.center,
    })),
    links,
  }
  // Trig implementations differ slightly between browsers.
  return JSON.parse(
    JSON.stringify(record, (_, v) => (typeof v === 'number' ? Math.round(v * 1e6) / 1e6 : v)),
  )
}
export function restore(record) {
  if (record?.format !== 'incursion.facility/1') throw Error('Choose an Incursion facility JSON file.')
  const {
    seed,
    count,
    style,
    exterior,
    interior,
    pool,
    gap,
    example,
    picks,
    fitDoors,
    fitted,
    autoStyle,
    rooms,
  } = record.config || {}
  if (
    !Number.isInteger(seed) ||
    seed < 0 ||
    seed > 4294967295 ||
    !Number.isInteger(count) ||
    count < 2 ||
    count > 12 ||
    !['hub', 'branch', 'spine', 'junction'].includes(style) ||
    (rooms != null && typeof rooms !== 'boolean') ||
    !Array.isArray(pool) ||
    !pool.length ||
    !pool.every((m) => activeMaps.includes(m)) ||
    ![exterior, interior].every((m) => m === '' || pool.includes(m)) ||
    !Number.isFinite(gap) ||
    gap < 0.1 ||
    (autoStyle != null && typeof autoStyle !== 'boolean') ||
    (fitted != null && typeof fitted !== 'boolean') ||
    (fitDoors != null && typeof fitDoors !== 'boolean') ||
    gap > 6 ||
    (example != null && (!Number.isInteger(example) || !verified[example]))
  )
    throw Error('Invalid settings or unavailable sources.')
  const config = {
    seed,
    count,
    style,
    exterior,
    interior,
    pool: [...new Set(pool)],
    gap,
    fitDoors: fitDoors === true,
    fitted: fitted === true,
    rooms: rooms === true,
    autoStyle: autoStyle === true,
    example: example ?? null,
  }
  if (picks != null) {
    if (!Array.isArray(picks) || picks.length > count || picks.some((k) => k !== null && !byKey.has(k)))
      throw Error('Invalid section choice.')
    config.picks = picks
  }
  const check = recipe(config, example == null ? generate(config) : replay(example))
  if (
    record.fit !== check.fit ||
    JSON.stringify(record.pieces) !== JSON.stringify(check.pieces) ||
    JSON.stringify(record.links) !== JSON.stringify(check.links)
  )
    throw Error('This recipe no longer matches the catalogue.')
  return config
}
