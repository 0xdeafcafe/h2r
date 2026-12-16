import fits from './room-fits.json' with { type: 'json' }
import legacy from './fits.json' with { type: 'json' }

// The open ramps and spans have no door rims. Connect at their walking edges.
// Heights are relative to the selection center, well above the span's lower cap.
const decks = []
function landing(cluster, side, pt, width, role) {
  const key = 'infinity-e24f00db-' + cluster
  decks.push({
    key,
    id: key + '#' + side,
    angle: (side * Math.PI) / 2,
    pt,
    width,
    role,
    cap: null,
    mates: [],
  })
}
for (const [id, s] of [
  [2, 1],
  [11, -1],
]) {
  landing(id, 0, [5.7, -1.4 * s, -1.35], 1.6, 'Ramp')
  landing(id, 2, [-5.7, -1.4 * s, -1.35], 1.6, 'Ramp')
  landing(id, s === 1 ? 1 : 3, [0, 4.1 * s, -1.35], 2, 'Ramp')
}
for (const [id, x, start, end] of [
  [7, -0.002, -8.5229, 8.35],
  [9, 0, -10.3164, 9.97],
]) {
  landing(id, 3, [x, start, 0.3], 0.95, 'Bridge deck')
  landing(id, 1, [x, end, 0.8], 1.5, 'Bridge deck')
}
for (const a of decks) a.mates = decks.filter((b) => a.role !== b.role).map((b) => b.id)
const outlineKey = (p) =>
  p.dims
    .map((v) => v.toFixed(1))
    .sort()
    .join(',')
function index(entries) {
  const sockets = [...entries, ...decks]
  const byId = new Map(sockets.map((p) => [p.id, p]))
  const byPart = new Map()
  for (const p of sockets) {
    if (!byPart.has(p.key)) byPart.set(p.key, [])
    byPart.get(p.key).push(p)
  }
  return { byId, byPart }
}
const expanded = index(fits),
  original = index(legacy)
const { byId, byPart } = expanded
export function unusedDoors(node) {
  return (byPart.get(node.part.key) ?? [])
    .filter((s) => s.cap !== null && !node.taken.includes(s.id))
    .map((s) => s.cap)
}
export const entrances = (part) => byPart.get(part.key)?.length ?? 0
export const isJunction = (part) => !role(part) && entrances(part) >= 3
export const role = (part) => byPart.get(part.key)?.[0].role
export function canFollow(pool, first, second) {
  const start = new Set(pool.filter((p) => !first || p.map === first).map((p) => p.key))
  return pool.some(
    (p) =>
      p.map === second &&
      byPart.get(p.key)?.some((a) => a.mates.some((id) => start.has(byId.get(id).key))),
  )
}
export function compatible(pool) {
  const keys = new Set(pool.map((p) => p.key))
  return pool.filter((p) =>
    byPart.get(p.key)?.some((a) => a.mates.some((id) => keys.has(byId.get(id).key))),
  )
}
const rotate = ([x, y, z], r) => [
  x * Math.cos(r) - y * Math.sin(r),
  x * Math.sin(r) + y * Math.cos(r),
  z,
]
function place(n, s) {
  return rotate(s.pt, n.yaw).map((v, i) => v + n.at[i])
}
// Neighboring cuts have already passed the separating-plane test. Require
// separation of the full oriented footprints for every other pair.
export function separate(a, b) {
  function radius(n, r) {
    return (
      (Math.abs(Math.cos(n.yaw - r)) * n.part.dims[0] + Math.abs(Math.sin(n.yaw - r)) * n.part.dims[1]) /
      2
    )
  }
  return [a.yaw, b.yaw, a.yaw + Math.PI / 2, b.yaw + Math.PI / 2].some(
    (r) =>
      Math.abs((a.at[0] - b.at[0]) * Math.cos(r) + (a.at[1] - b.at[1]) * Math.sin(r)) >=
      radius(a, r) + radius(b, r) - 0.001,
  )
}
// Score the actual path between thresholds. The saved style codes also occur
// in older recipes, where they controlled how proposed links were appended.
function routeScore(room, links, style) {
  const lengths = links.map((e) => {
    const a = room[e.a].at,
      b = room[e.b].at
    return Math.hypot(a[0] - b[0], a[1] - b[1])
  })
  const total = lengths.reduce((a, b) => a + b, 0)
  if (!total) return 0
  let span = 0,
    bends = 0
  for (const [i, n] of room.entries()) {
    for (const m of room.slice(0, i))
      span = Math.max(span, Math.hypot(n.at[0] - m.at[0], n.at[1] - m.at[1]))
    const angles = links
      .filter((e) => e.a === i || e.b === i)
      .map((e) => e.angle + (e.b === i ? Math.PI : 0))
    if (angles.length >= 2) bends += 1 + Math.cos(angles[0] - angles[1])
  }
  if (style === 'spine') return span / total
  if (style === 'hub') return 1 - span / total
  return bends / Math.max(1, room.length - 2)
}
export function assemble(opts, pool, rng) {
  const { byId, byPart } = opts.rooms ? expanded : original
  const allowed = new Map(pool.map((p) => [p.key, p]))
  const accepts = (p, k) =>
    p &&
    (!opts.picks?.[k] || opts.picks[k] === p.key) &&
    (k !== 0 || !opts.exterior || p.map === opts.exterior) &&
    (k !== 1 || !opts.interior || p.map === opts.interior)
  const links = [],
    room = []
  let best = { room: [], links: [], fitted: true, checked: false },
    steps = 0,
    score = -Infinity
  function search() {
    if (++steps > 1800) return
    const k = room.length
    const shape = routeScore(room, links, opts.style)
    const diversity = new Set(room.map((n) => outlineKey(n.part))).size
    const repeats = k - new Set(room.map((n) => n.part.key)).size
    const openSpan = room.some((n) => role(n.part) === 'Bridge deck' && n.taken.length < 2)
    // Two ramp ends make a crossing. Avoid leaving the far end of a bridge in midair.
    const unfinished = openSpan && k > 1 && opts.count > 2
    const branch = Math.max(...room.map((n) => n.taken.length))
    const quality =
      opts.rooms && opts.style !== 'spine'
        ? (branch >= 3 ? (opts.style === 'junction' ? 500 : 28) + (branch - 3) * 20 : 0) +
          Math.min(
            18,
            room.reduce((sum, n) => sum + Math.min(n.part.floor, 30) / 6, 0),
          )
        : 0
    const value =
      quality +
      k * 100 +
      shape * 20 +
      diversity * 3 +
      new Set(room.map((n) => n.part.map)).size -
      12 * repeats
    if (!unfinished && value > score && k >= (opts.picks?.length ?? 0)) {
      best = {
        room: room.map((n) => ({ ...n, taken: [...n.taken] })),
        links: [...links],
        fitted: true,
        checked: false,
      }
      score = value
    }
    if (k === opts.count) return
    const candidates = []
    for (const [a, n] of room.entries()) {
      if (k > 1 && openSpan && role(n.part) !== 'Bridge deck' && !opts.picks?.[k]) continue
      if (opts.style === 'spine' && n.taken.length >= 2) continue
      for (const s of byPart.get(n.part.key) ?? []) {
        if (n.taken.includes(s.id)) continue
        for (const id of s.mates) {
          const t = byId.get(id),
            part = allowed.get(t.key)
          if (!accepts(part, k)) continue
          // Allow a second instance of a through section or landing, never a repeated dead end.
          if (room.some((o) => o.part === part) && byPart.get(part.key).length < 2) continue
          const maxCopies = t.role === 'Ramp' ? 3 : opts.rooms && isJunction(part) ? 5 : 2
          if (room.filter((o) => outlineKey(o.part) === outlineKey(part)).length >= maxCopies) continue
          const angle = n.yaw + s.angle,
            yaw = angle + Math.PI - t.angle
          const start = place(n, s)
          const at = rotate(t.pt, yaw).map((v, i) => start[i] - v)
          const next = { part, at, yaw, taken: [t.id] }
          if (room.some((o) => o !== n && !separate(o, next))) continue
          const preference =
            opts.style === 'hub'
              ? Number(a === 0)
              : opts.style === 'branch'
                ? n.taken.length
                : Number(a === k - 1)
          const link = {
            a,
            b: k,
            angle,
            capA: s.cap,
            capB: t.cap,
            start,
            end: place(next, t),
            width: Math.min(s.width, t.width),
          }
          if (s.role) link.surface = [s.role, t.role]
          candidates.push({ n, s, next, link, order: rng() + preference })
        }
      }
    }
    for (const { n, s, next, link } of candidates.sort((a, b) => b.order - a.order)) {
      if (steps >= 1800) break
      room.push(next)
      links.push(link)
      n.taken.push(s.id)
      search()
      n.taken.pop()
      room.pop()
      links.pop()
    }
  }
  const starts = pool
    .filter((p) => accepts(p, 0))
    .map((part) => ({
      part,
      order: rng() + (opts.rooms && opts.style === 'junction' && isJunction(part) ? 1 : 0),
    }))
    .sort((a, b) => b.order - a.order)
  for (const { part } of starts) {
    if (steps >= 1800) break
    room.push({ part, at: [0, 0, 0], yaw: 0, taken: [] })
    search()
    room.pop()
    if (
      best.room.length === opts.count &&
      steps > 100 &&
      (opts.style !== 'junction' || best.room.some((n) => n.taken.length >= 3))
    )
      break
  }
  if (opts.picks?.length > best.room.length) throw Error('That replacement would break the fit.')
  if (!best.room.length) throw Error('No matching section in this source pool.')
  return best
}
