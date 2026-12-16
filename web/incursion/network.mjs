// Sites share the same route survey, but their needs differ. A reserve bank
// needs flat rock, an antenna needs elevation and a shelter needs a steep back.
const clamp = (t) => Math.max(0, Math.min(1, t))
function smooth(t) {
  const u = clamp(t)
  return u * u * (3 - 2 * u)
}
const mix = (a, b, t) => a + (b - a) * t
const descriptions = {
  intake: [
    'Intake',
    'Start the river turbines to feed the relay and reserve bank.',
    ['relay', 'reserve'],
  ],
  relay: [
    'Relay',
    'Connect the intake to the lower gauge and the ridge transmitter.',
    ['intake', 'gauge', 'uplink'],
  ],
  gauge: [
    'Flow gauge',
    'Read the current at the center of the span and send the reading from the uplink.',
    ['relay', 'uplink'],
  ],
  reserve: [
    'Reserve bank',
    'Charge the storage cells from the intake. The bay lights show the charge state.',
    ['intake'],
  ],
  uplink: [
    'Ridge uplink',
    'Transmit a reading from the downstream gauge through the relay.',
    ['relay', 'gauge'],
  ],
  vault: ['Echo cavern', 'Investigate the abandoned recorder under the rock shelf.', []],
  ruin: ['Broken dial', 'Realign the pointer on a ruined observatory above the river.', []],
}
const point = (x, z) => ({ x, z })
function place(id, x, y, z, extra = {}) {
  const [name, description, links] = descriptions[id]
  return { id, x, y, z, name, description, links, optional: !links.length, ...extra }
}
export function network({ site, stations, gauge, path, ground, noise, rise }) {
  const places = stations.map((s, i) =>
    place(i ? 'relay' : 'intake', s.x, site.grade + 0.12, s.z, { consoleZ: s.consoleZ }),
  )
  places.push(place('gauge', gauge.x, gauge.grade, gauge.z))
  const routes = []
  for (const s of [-1, 1]) {
    const points = [point(site.x, site.z)]
    for (let z = site.z; z <= gauge.z; z++) points.push(path(s, z))
    points.push(point(gauge.x, gauge.z))
    routes.push({ points, optional: false })
  }
  const side = site.relaySide
  const branches = []
  function locate(id, s, near) {
    let best
    const mid = Math.round(mix(site.z, gauge.z, near ? 0.28 : 0.72))
    for (let delta = -6; delta <= 6; delta += 3) {
      const z = mid + delta
      const start = path(s, z)
      for (let length = 36; length <= 70; length += 4) {
        const x = start.x + s * length
        const level = ground(x, z)
        const back = ground(x + s * 11, z) - level
        const uneven = Math.abs(ground(x, z - 8) - ground(x, z + 8))
        const elevation = Math.max(start.y - 1.6, Math.min(start.y + 0.32 * (length - 13), level))
        const earth = Math.abs(elevation - level)
        const score =
          earth * 1.6 +
          uneven * 0.6 +
          Math.abs(delta) * 0.09 +
          {
            reserve: Math.abs(back) * 0.45 + length * 0.055,
            uplink: -elevation * 0.94 + 0.12 * length,
            vault: -back * 0.85 + Math.abs(length - 55) * 0.13,
            ruin: -elevation * 0.37 + Math.abs(length - 58) * 0.1,
          }[id]
        if (best && score >= best.score) continue
        best = { score, x, z, length, s, start, y: elevation }
      }
    }
    const { x, y, z, start, length } = best
    const count =
      id === 'reserve'
        ? Math.max(2, Math.min(5, Math.round(rise / 11)))
        : id === 'uplink'
          ? Math.max(2, Math.min(5, Math.ceil((23 - y) / 5)))
          : 3 + Number(noise(x, z) > 0)
    // The central service aisle stays clear. Lateral bays and the roof branch
    // independently, allowing a sheltered gallery or a split open court.
    const bays = Array.from({ length: count }, (_, i) => ({
      offset: (i - (count - 1) * 0.5) * 3.25,
      side: noise(i + 0.4, z * 0.17) > 0 ? 1 : -1,
    }))
    const layout = {
      bays,
      covered: noise(x * 0.16, z * 0.14) > -0.14,
      mirror: noise(x * 0.1, z * 0.1) > 0 ? 1 : -1,
    }
    const obj = place(id, x, y, z, { side: s, start, length, layout })
    branches.push(obj)
    places.push(obj)
    routes.push({ points: [start, point(x, z)], optional: obj.optional })
  }
  locate('reserve', -side, true)
  locate('uplink', side, false)
  locate('vault', side, true)
  locate('ruin', -side, false)
  // Restrict grading to the local spur. The parent river and the crossing
  // approaches stay unchanged, even for narrow layouts.
  function cut(x, z, h) {
    for (const b of branches) {
      const lateral = Math.abs(z - b.z),
        a = (x - b.start.x) * b.side
      if (lateral > 19 || a <= 0 || a > b.length + 22) continue
      const t = smooth((a - 1) / (b.length - 13))
      const bed = mix(b.start.y, b.y, t)
      const edge = b.optional ? 2.3 : 3
      const apron = smooth((a - b.length + 21) / 10)
      const width = mix(edge, 11.4, apron)
      const influence =
        smooth((width + 7 - lateral) / 7) * smooth(a / 5) * smooth((b.length + 22 - a) / 10)
      h = mix(h, bed, influence)
    }
    return h
  }
  function reserved(x, z) {
    for (const b of branches) {
      const lateral = Math.abs(z - b.z),
        u = (x - b.x) * b.side
      if ((lateral < 15 && Math.abs(u) < 16) || (lateral < 3.6 && u >= -b.length - 1.5 && u <= 0))
        return true
    }
    return false
  }
  function spur(x, z) {
    let distance = Infinity
    for (const b of branches) {
      const u = (x - b.start.x) * b.side
      if (!b.optional && u > 0 && u < b.length) distance = Math.min(distance, Math.abs(z - b.z))
    }
    return distance
  }
  return { places, routes, branches, cut, reserved, spur }
}

export function localTask(plan, completed, progress, x, z) {
  const p = plan.places.find((p) => Math.hypot(p.x - x, (p.consoleZ ?? p.z) - z) < 3.15)
  if (!p || completed.has(p.id)) return null
  const tasks = {
    intake: progress === 0 ? ['Start the turbines', 'The turbines are running.'] : null,
    relay:
      progress === 0
        ? [null, 'Start the intake turbines first.']
        : progress === 1
          ? ['Link the relay', 'Relay online. The gauge now has power.']
          : null,
    reserve:
      progress < 1
        ? [null, 'The reserve cells need intake power.']
        : ['Charge reserve', 'Reserve full. The service lights are on.'],
    gauge:
      progress < 2
        ? [null, 'The gauge needs power from the relay.']
        : ['Read flow gauge', 'Flow recorded. Take the reading to the ridge uplink.'],
    uplink: !completed.has('gauge')
      ? [null, 'Collect the reading from the center of the gauge bridge.']
      : ['Send reading', 'Transmission received. Gauge calibration complete.'],
    vault: ['Recover recording', 'The recording identifies a broken observatory on the opposite bank.'],
    ruin: ['Align the dial', 'The dial points upstream toward the falls.'],
  }
  const task = tasks[p.id]
  return task ? { id: p.id, action: task[0], message: task[1] } : null
}
