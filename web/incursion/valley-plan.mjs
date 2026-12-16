import { network } from './network.mjs'
// Metres, Y up. The survey reads unmodified ground. Only the winning crossing
// can excavate the banks, so earthworks never influence site selection.
export const clamp = (v, a = 0, b = 1) => Math.max(a, Math.min(v, b))
export const mix = (a, b, t) => a + (b - a) * t
export function ramp(a, b, x) {
  const t = clamp((x - a) / (b - a))
  return t * t * (3 - 2 * t)
}
export function sequence(seed) {
  let x = seed | 0
  return () => {
    x = (x + 0x9e3779b9) | 0
    let h = Math.imul(x ^ (x >>> 16), 0x21f0aaad)
    h = Math.imul(h ^ (h >>> 15), 0x735a2d97)
    return ((h ^ (h >>> 15)) >>> 0) / 4294967296
  }
}
export function noiseField(seed) {
  const rng = sequence(seed),
    table = Float32Array.from({ length: 65536 }, () => rng() * 2 - 1)
  const at = (x, z) => table[(x & 255) + ((z & 255) << 8)]
  return (x, z) => {
    const i = Math.floor(x),
      j = Math.floor(z),
      u = ramp(0, 1, x - i),
      v = ramp(0, 1, z - j)
    return mix(mix(at(i, j), at(i + 1, j), u), mix(at(i, j + 1), at(i + 1, j + 1), u), v)
  }
}
// The central grid is metre-spaced. Its outer rows spread out towards the skyline.
export const extent = 250
export const gridAxis = (i) => Math.sign(i) * (Math.abs(i) + Math.max(0, Math.abs(i) - 170) ** 2 * 0.065)
function gridCell(v) {
  const d = Math.max(0, Math.abs(v) - 170)
  const i = Math.floor(d ? Math.sign(v) * (170 + (Math.sqrt(1 + 0.26 * d) - 1) / 0.13) : v)
  const a = gridAxis(i),
    b = gridAxis(i + 1)
  return [a, b, (v - a) / (b - a)]
}
// Follow the same diagonal used by landscape.grid so the eye stays above the
// visible mesh where its triangles are coarser than the underlying field.
export function meshHeight(ground, x, z) {
  const [x0, x1, u] = gridCell(x),
    [z0, z1, v] = gridCell(z)
  return (
    ground(x0, z0) * (1 - Math.max(u, v)) +
    ground(x1, z1) * Math.min(u, v) +
    (u > v ? ground(x1, z0) * (u - v) : ground(x0, z1) * (v - u))
  )
}
export function valleyPlan({ seed = 42, relief = 100, forest = 100 } = {}) {
  const rng = sequence(seed),
    noise = noiseField(seed),
    phase = rng() * 6.28,
    turn = rng() > 0.5 ? 1 : -1
  const fallZ = -72 - Math.floor(rng() * 27),
    rise = ((28 + 16 * rng()) * relief) / 100
  const river = (z) =>
    turn * (11 * Math.sin(z * 0.035 + phase) + 5 * Math.sin(z * 0.067 - phase)) + 6 * noise(z / 42, 8)
  const width = (z) => 10 + 4 * noise(z / 35, 3) + 4 * ramp(26, 3, Math.abs(z - fallZ))
  const crest = (z) => rise * ramp(fallZ + 1.6, fallZ - 1.6, z)
  const channel = (x, z) => Math.abs(x - river(z)) - width(z) + 1.55 * noise(x * 0.16, z * 0.16)
  function natural(x, z) {
    const d = channel(x, z),
      f = noise(x / 27, z / 27),
      g = noise(x / 9, z / 9),
      grain = noise(x / 3, z / 3)
    const bank =
      -2.4 +
      4.8 * ramp(-4, 7, d + grain * 1.6 + g * 1.5) +
      ramp(0, 15, d) * (1.7 * f + 1.4 * g + 0.4 * grain)
    const wall = d + 11 * f + 4 * g + 1.35 * grain
    const foothill = ramp(17, 78, wall) * (17 + 11 * noise(x / 43, z / 43) + 3 * g)
    const crag = ramp(55, 155, wall) * (50 + 34 * noise(x / 67, z / 67) + 7 * g + 2 * grain)
    const alpine =
      ramp(118, 285, d) * (83 + 55 * noise(x / 85, z / 85) - 48 * Math.abs(f) + 8 * g + 2 * grain)
    const shelf = crest(z + clamp(d / 12) * (12 * f + 4 * g)) * ramp(102, 22, d)
    return bank + shelf + ((foothill + crag + alpine) * relief) / 100
  }
  // A lee forest builds up downstream. Water and shade carry its undergrowth
  // onto the sheltered side of the main falls, above the brighter meadows.
  function moisture(x, z) {
    const d = Math.max(0, channel(x, z))
    const lower = ramp(12, 120, z + noise(x * 0.023, z * 0.019) * 18)
    const spray = ramp(48, 4, Math.hypot(x - river(fallZ), z - fallZ)) * 0.77
    return clamp((0.09 + 0.91 * lower + spray + 0.19 * noise(x / 21, z / 21)) * ramp(119, 24, d))
  }
  const sites = []
  for (let z = -24; z <= 22; z += 2) {
    const x = river(z),
      span = Math.ceil(width(z) + 6 + Math.abs(river(z + 4) - x))
    const heights = (side) => [0, 6, 12, 18].map((offset) => natural(x + side * (span + offset), z))
    const l = heights(-1),
      r = heights(1),
      grade = clamp(Math.max(l[0], r[0]) + 4, 6, 10)
    const cost =
      span +
      Math.abs(river(z + 5) - river(z - 5)) * 0.8 +
      Math.abs(l[0] - r[0]) +
      [...l, ...r].reduce((s, y) => s + Math.abs(y - grade) * 0.19, 0)
    sites.push({ x, z, span, grade, cost, truss: span >= 19, relaySide: l[3] > r[3] ? -1 : 1 })
  }
  const site = sites.sort((a, b) => a.cost - b.cost)[0]
  const { x: cx, z: cz, span, grade, relaySide } = site
  const stations = [-relaySide, relaySide].map((side, i) => ({
    side,
    x: cx + side * (span + 7),
    z: cz,
    role: i ? 'Relay' : 'Intake',
    action: i ? 'Link the relay' : 'Start the turbines',
    consoleZ: cz - 2.25,
  }))
  function gradeWeight(x, z) {
    const ax = Math.abs(x - cx) - span,
      az = Math.abs(z - cz)
    return ramp(-2.2, 0, ax) * ramp(30, 16, ax) * ramp(17, 5.7, az)
  }
  // The flow gauge needs a straight reach with dry foundations. Select a
  // measured deck first, then grade the approaches to its two thresholds.
  const reaches = []
  for (let z = 104; z <= 154; z += 2) {
    const x = river(z),
      bend = Math.abs(river(z + 8) - river(z - 8))
    const long = width(z) + bend * 0.35 > 10
    const length = (long ? 20.63287 : 17.04585) * 3.048
    const span = length / 2
    const left = natural(x - span, z),
      right = natural(x + span, z)
    const side = left > right ? -1 : 1
    const grade = clamp(Math.min(left, right) + 2, 4.8, 7.2)
    const cost =
      bend * 2 +
      Math.abs(left - right) +
      Math.abs(grade - left) +
      Math.abs(grade - right) +
      Math.abs(z - 133) * 0.05
    reaches.push({ x, z, span, grade, side, long, cost, key: 'infinity-e24f00db-' + (long ? 9 : 7) })
  }
  const gauge = reaches.sort((a, b) => a.cost - b.cost)[0]
  const threshold = (side) => gauge.grade + (side === gauge.side ? 1.524 : 0)
  function gaugeFloor(x) {
    const d = gauge.span - (x - gauge.x) * gauge.side
    const run = gauge.long ? 12.526 : 12.497
    return (
      gauge.grade +
      0.6096 * clamp((run - d) / 3.048) +
      0.9144 * clamp(((gauge.long ? 4.145 : 4.115) - d) / 2.134)
    )
  }
  // The two service paths form a continuous loop via the galleries. Follow
  // both banks and keep the first turn outside the station side walls.
  function traceBank(side, z) {
    const a = clamp((z - cz) / (gauge.z - cz))
    const blend = ramp(7, 38, z - cz) * ramp(6, 39, gauge.z - z)
    const direct = mix(cx + side * (span + 19), gauge.x + side * (gauge.span + 7), a)
    const line = river(z) + side * (width(z) + 15 + 3 * noise(z / 21, side * 14))
    const x = mix(direct, line, blend)
    const plain = clamp(natural(x, z), 2.1, 6.1)
    return { x, z, y: mix(mix(grade, threshold(side), a), plain, 0.82 * blend) }
  }
  // Survey once at metre intervals. Cap changes of grade in both directions
  // so a sharp bend in the noisy bank cannot disconnect the walking strip.
  const beds = new Map()
  for (const side of [-1, 1]) {
    const heights = Array.from({ length: gauge.z - cz + 1 }, (_, i) => traceBank(side, cz + i).y)
    for (let i = 1; i < heights.length; i++) heights[i] = Math.min(heights[i], heights[i - 1] + 0.32)
    for (let i = heights.length - 2; i >= 0; i--)
      heights[i] = Math.min(heights[i], heights[i + 1] + 0.32)
    beds.set(side, heights)
  }
  function path(side, z) {
    const p = traceBank(side, z)
    const heights = beds.get(side)
    const i = clamp(z - cz, 0, heights.length - 1)
    p.y = mix(heights[Math.floor(i)], heights[Math.ceil(i)], i - Math.floor(i))
    return p
  }
  const profiles = new Map()
  function paths(z) {
    if (!Number.isInteger(z)) return [path(-1, z), path(1, z)]
    if (!profiles.has(z)) profiles.set(z, [path(-1, z), path(1, z)])
    return profiles.get(z)
  }
  function trail(x, z) {
    if (z < cz - 5 || z > gauge.z + 5) return Infinity
    const [l, r] = paths(z)
    return Math.min(Math.abs(l.x - x), Math.abs(r.x - x))
  }
  function gaugeWeight(x, z) {
    const ax = Math.abs(x - gauge.x) - gauge.span
    return ramp(-3, 0, ax) * ramp(25, 18, ax) * ramp(10, 4.8, Math.abs(z - gauge.z))
  }
  function parentGround(x, z) {
    let h = natural(x, z)
    if (z >= cz - 7 && z <= gauge.z + 7) {
      for (const pt of paths(z)) {
        const weight =
          ramp(10, 2.6, Math.abs(x - pt.x)) * ramp(cz - 7, cz, z) * ramp(gauge.z + 7, gauge.z, z)
        h = mix(h, pt.y, weight)
      }
    }
    h = mix(h, grade, gradeWeight(x, z))
    return mix(h, threshold(Math.sign(x - gauge.x)), gaugeWeight(x, z))
  }
  const additions = network({ site, stations, gauge, path, ground: parentGround, noise, rise })
  function ground(x, z) {
    return additions.cut(x, z, parentGround(x, z))
  }
  function onGauge(x, z) {
    return Math.abs(x - gauge.x) <= gauge.span && Math.abs(z - gauge.z) <= 1.44
  }
  function floor(x, z) {
    if (Math.abs(z - cz) <= 4 && Math.abs(x - cx) <= span + 14) return grade + 0.12
    if (onGauge(x, z)) return gaugeFloor(x)
    return meshHeight(ground, x, z)
  }
  return {
    gauge,
    gaugeFloor,
    threshold,
    gaugeWeight,
    path,
    trail: (x, z) => Math.min(trail(x, z), additions.spur(x, z)),
    ...additions,
    obstacles: [],
    moisture,
    seed,
    forest,
    relief,
    river,
    width,
    channel,
    fallZ,
    rise,
    crest,
    noise,
    natural,
    ground,
    gradeWeight,
    site,
    stations,
    floor,
  }
}
export function actionAt(plan, progress, x, z) {
  const s = plan.stations[progress]
  if (s && Math.hypot(s.x - x, s.consoleZ - z) < 3) return s.action
  return null
}
export function canWalk(plan, x, z, oldHeight) {
  const { x: cx, z: cz, span } = plan.site
  if (Math.max(Math.abs(x), Math.abs(z)) > extent) return false
  if (
    Math.abs(x - plan.gauge.x) < plan.gauge.span &&
    Math.abs(z - plan.gauge.z) > 1.16 &&
    Math.abs(z - plan.gauge.z) < 1.76
  )
    return false
  const lateral = Math.abs(z - cz),
    along = Math.abs(x - cx)
  if (along < span + 0.2 && lateral > 3.2 && lateral < 4.4) return false
  if (along > span - 0.3 && along < span + 14.3 && lateral > 3.02 && lateral < 5.6) return false
  if (plan.stations.some((s) => Math.hypot(x - s.x, z - s.consoleZ) < 0.82)) return false
  const h = plan.floor(x, z)
  return (
    h > (z < plan.fallZ && Math.abs(x - plan.river(z)) < plan.width(z) + 6 ? plan.rise + 0.15 : 0.12) &&
    Math.abs(h - oldHeight) < 0.52
  )
}
