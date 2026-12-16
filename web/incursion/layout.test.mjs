import test from 'node:test'
import assert from 'node:assert/strict'
import {
  activeMaps,
  bounds,
  defaults,
  styleForSeed,
  generate,
  minus,
  parts,
  pickable,
  recipe,
  replay,
  restore,
  verified,
  world,
} from './layout.mjs'

test('all surveyed maps have usable selections with unique Studio targets', () => {
  assert.equal(activeMaps.length, 18)
  assert.equal(parts.length, 266)
  assert.equal(parts.filter(pickable).length, 196)
  assert.equal(new Set(parts.map((p) => p.target)).size, parts.length)
  for (const p of parts) {
    assert.ok(p.dims.every((x) => Number.isFinite(x) && x >= 0))
    if (p.dims.includes(0)) assert.equal(pickable(p), false)
    assert.ok(p.ranges.every(([a, b], i) => a <= b && (!i || a > p.ranges[i - 1][1])))
  }
})

test('surveyed landmarks retain their source and stay out of automatic layouts', () => {
  const landmarks = parts.filter((p) => p.source?.landmark)
  assert.ok(landmarks.some((p) => p.source.role === 'river bridge control house'))
  for (const p of landmarks) {
    assert.equal(p.source.from, p.target)
    assert.equal(p.source.map, p.map)
    assert.equal(pickable(p), false)
  }
})

test('cross-game example uses a measured cut at both ends of each proposed join', () => {
  const l = generate({
    ...defaults,
    rooms: false,
    fitted: false,
    autoStyle: false,
    seed: 3087,
    fitDoors: false,
    pool: activeMaps.filter((m) => m !== 'b40'),
    count: 7,
    gap: 1.6,
    exterior: 'riverworld',
    interior: 'b30',
  })
  assert.deepEqual(
    l.room.slice(0, 2).map((n) => n.part.map),
    ['riverworld', 'b30'],
  )
  for (const link of l.links) {
    for (const [index, cap, pt] of [
      [link.a, link.capA, link.start],
      [link.b, link.capB, link.end],
    ]) {
      const n = l.room[index]
      assert.ok(Math.hypot(...minus(pt, world(n, n.part.anchors[cap].p))) < 1e-6)
    }
  }
  assert.equal(l.checked, false)
})

test('routes stay connected, separated and reproducible across each source', () => {
  for (const id of activeMaps)
    for (const style of ['branch', 'spine', 'hub'])
      for (let seed = 0; seed < 30; seed++) {
        const cfg = {
          ...defaults,
          rooms: false,
          fitted: false,
          autoStyle: false,
          seed,
          style,
          exterior: id,
          interior: id,
          pool: [id],
          count: 12,
        }
        const l = generate(cfg)
        assert.equal(l.room.length, cfg.count)
        assert.equal(l.links.length, cfg.count - 1)
        for (const [i, e] of l.links.entries()) {
          assert.ok(e.a >= 0 && e.a < e.b && e.b === i + 1)
          assert.ok(Math.abs(Math.hypot(...minus(e.start, e.end)) - cfg.gap) < 1e-6)
        }
        const boxes = l.room.map(bounds)
        for (const [i, a] of boxes.entries())
          for (const b of boxes.slice(0, i)) {
            assert.ok([0, 1].some((k) => Math.abs(a.at[k] - b.at[k]) >= (a.size[k] + b.size[k]) / 2))
          }
        assert.equal(restore(recipe(cfg, l)).seed, seed)
      }
})

test('replays keep measured cap centers together and preserve verification status', () => {
  assert.equal(verified.length, 12)
  for (const example of verified.keys()) {
    const l = replay(example)
    for (const e of l.links) assert.ok(Math.hypot(...minus(e.start, e.end)) < 1e-6)
    const r = recipe({ ...defaults, example }, l)
    assert.equal(r.fit, 'studio-sampled')
    assert.equal(restore(r).example, example)
  }
})

test('section swap retains remaining picks and rejects edits to a saved proposal', () => {
  const picks = generate(defaults).room.map((n) => n.part.key)
  const cfg = { ...defaults, autoStyle: false, picks }
  assert.throws(
    () => generate({ ...cfg, picks: ['lockout-f2e0115b-3', ...picks.slice(1)] }),
    /break the fit/,
  )
  const r = recipe(cfg, generate(cfg))
  assert.deepEqual(
    r.pieces.map((p) => p.key),
    picks,
  )
  assert.deepEqual(restore(r).picks, picks)
  assert.throws(() => restore({ ...r, fit: 'studio-sampled' }))
  assert.throws(() => restore({ ...r, config: { ...cfg, count: 200 } }))
  r.links[0].start[0] += 1
  assert.throws(() => restore(r))
})

import { families, familyOf } from './families.mjs'
import { openings, compare } from './openings.mjs'
test('each source belongs to one style and saved classic proposals retain measured ports', () => {
  assert.deepEqual(
    Object.values(families)
      .flatMap((f) => f[1])
      .sort(),
    [...activeMaps].sort(),
  )
  assert.equal(familyOf(['a30', 'b40', 'dangercanyon']), 'classic')
  assert.equal(familyOf(['a30', 'deltatap']), 'mixed')
  const l = generate({
    ...defaults,
    autoStyle: false,
    rooms: false,
    fitted: false,
    seed: 1493,
    pool: families.classic[1],
    exterior: 'a30',
    interior: 'dangercanyon',
    count: 5,
  })
  assert.equal(familyOf(l.room.map((n) => n.part.map)), 'classic')
  assert.ok(l.room.some((n) => n.part.map === 'b40'))
  for (const e of l.links) {
    for (const [id, index, pt] of [
      [e.a, e.i, e.start],
      [e.b, e.j, e.end],
    ]) {
      const n = l.room[id],
        port = n.ports[index]
      assert.ok(port.size)
      assert.ok(Math.hypot(...minus(pt, world(n, port.pt))) < 1e-6)
    }
    assert.equal(e.start[2], e.end[2])
  }
})
test('measure the true rim, ignore shared diagonals and report missing or offset openings', () => {
  const part = {
    key: 'test',
    center: [0, 0, 0],
    ranges: [[0, 1]],
    anchors: [{ edges: 4, n: [1, 0, 0], p: [0, 0, 0] }],
  }
  const verts = [
    [0, -1, -1],
    [0, 1, -1],
    [0, 1, 1],
    [0, -1, 1],
  ].map((position, id) => ({ position, id }))
  const doc = {
    verts,
    faces: [
      { id: 0, verts: [0, 1, 2] },
      { id: 1, verts: [0, 2, 3] },
    ],
  }
  const result = openings(doc, part)
  assert.equal(result[0].ring.length, 4)
  const layout = {
    room: [
      { part, at: [0, 0, 0], yaw: 0 },
      { part, at: [1, 0, 0], yaw: Math.PI },
    ],
  }
  const link = { a: 0, b: 1, i: 0, capA: 0, capB: 0, start: [0, 0, 0], end: [1, 0, 0] }
  const profiles = new Map([['test', result]])
  assert.equal(compare(layout, link, profiles).reason, 'Close outlines')
  layout.room[1].at[2] = 0.3
  assert.equal(compare(layout, link, profiles).reason, 'Different outlines')
  assert.equal(compare(layout, link, new Map()).reason, 'Missing outline')
})

import { canFollow, compatible, separate, role } from './assembly.mjs'
import fits from './room-fits.json' with { type: 'json' }
test('the opening index is reciprocal and only contains known, supported cuts', () => {
  const ids = new Map(fits.map((p) => [p.id, p]))
  assert.equal(ids.size, fits.length)
  for (const a of fits) {
    const piece = parts.find((p) => p.key === a.key)
    assert.ok(piece.anchors[a.cap])
    assert.ok(piece.anchors.every((c) => c.n[2] <= 0.6))
    assert.ok(a.mates.length)
    for (const id of a.mates) {
      const b = ids.get(id)
      if (a.key === b.key) assert.ok(fits.filter((port) => port.key === a.key).length >= 3)
      assert.ok(b.mates.includes(a.id))
    }
  }
})
test('every fitted layout joins compatible entrances and separates non-neighbors', () => {
  for (const pool of [
    ...activeMaps.map((m) => [m]),
    ...Object.values(families).map((f) => f[1]),
    activeMaps,
  ]) {
    const choices = compatible(parts.filter((p) => pickable(p) && pool.includes(p.map)))
    for (const style of ['branch', 'spine', 'hub'])
      for (const seed of [0, 14, 92]) {
        const cfg = { ...defaults, autoStyle: false, pool, style, seed, count: seed === 92 ? 12 : 4 }
        const l = generate(cfg)
        assert.equal(l.fitted, true)
        assert.equal(l.checked, false)
        assert.equal(l.links.length, l.room.length - 1)
        assert.equal(l.room.length === 1, !choices.length)
        assert.ok(l.room.length <= cfg.count)
        for (const [i, n] of l.room.entries()) {
          assert.equal(n.taken.length, new Set(n.taken).size)
          for (const [j, m] of l.room.slice(0, i).entries()) {
            if (!l.links.some((e) => e.a === j && e.b === i)) assert.ok(separate(n, m))
          }
        }
        for (const [i, e] of l.links.entries()) {
          assert.ok(e.a >= 0 && e.a < e.b && e.b === i + 1)
          assert.ok(Math.hypot(...minus(e.start, e.end)) < 1e-6)
          if (e.surface) continue
          const a = l.room[e.a],
            b = l.room[e.b]
          const cut = fits.find((f) => f.key === a.part.key && f.cap === e.capA)
          assert.ok(cut.mates.includes(b.part.key + '@' + e.capB))
          assert.ok(Math.hypot(...minus(world(a, cut.pt), e.start)) < 1e-6)
        }
        const r = recipe(cfg, l)
        assert.equal(restore(r).fitted, true)
      }
  }
})
test('Auto varies the family without mixing styles or selecting inspection-only sources', () => {
  const seen = new Set()
  for (let seed = 0; seed < 48; seed++) {
    const pool = styleForSeed(seed)
    const l = generate({ ...defaults, pool, seed })
    assert.ok(l.links.length)
    assert.equal(familyOf(l.room.map((n) => n.part.map)), familyOf(pool))
    seen.add(familyOf(pool))
  }
  assert.equal(seen.size, 8)
  assert.equal(generate(defaults).room.length, 5)
  assert.equal(canFollow(parts.filter(pickable), 'infinity', 'a30'), false)
  assert.equal(canFollow(parts.filter(pickable), 'infinity', 'infinity'), true)
})
test('Infinity joins ramps to the top of each span and stops at complete crossings', () => {
  for (const count of [3, 4, 5, 7, 12])
    for (let seed = 0; seed < 6; seed++) {
      const l = generate({
        ...defaults,
        autoStyle: false,
        pool: ['infinity'],
        exterior: 'infinity',
        count,
        seed,
      })
      assert.equal(l.room.length, count < 5 ? 3 : 5)
      for (const e of l.links) {
        assert.deepEqual([...e.surface].sort(), ['Bridge deck', 'Ramp'])
        for (const i of [e.a, e.b]) {
          const n = l.room[i]
          if (role(n.part) === 'Bridge deck') {
            assert.equal(n.taken.length, 2)
            assert.ok(e.start[2] - n.at[2] > 0.29)
          }
        }
      }
    }
})

import { floorRegions } from './floors.mjs'
import { regions } from './room-survey.mjs'
test('a junction requires a connected floor, not a corner or a stacked storey', () => {
  const a = [0, 0, 0],
    b = [1, 0, 0],
    c = [1, 1, 0],
    d = [0, 1, 0.25]
  const tris = [
    [a, b, c],
    [a, c, d],
    [c, [2, 1, 0], [1, 2, 0]],
    [
      [0, 0, 2],
      [1, 0, 2],
      [1, 1, 2],
    ],
    [a, b, [0, 0, 1]],
  ]
  const floor = floorRegions(tris)
  assert.equal(floor.get(tris[0]), floor.get(tris[1]))
  assert.notEqual(floor.get(tris[0]), floor.get(tris[2]))
  assert.notEqual(floor.get(tris[0]), floor.get(tris[3]))
  assert.ok(!floor.has(tris[4]))
})
test('room survey measures a connected floor and wall shell without its roof', () => {
  const verts = [
    [0, 0, 0],
    [2, 0, 0],
    [2, 2, 0],
    [0, 2, 0],
    [0, 0, 1],
    [2, 0, 1],
    [2, 2, 1],
    [0, 2, 1],
    [1, 1, 0],
  ].map((position, id) => ({ position, id }))
  const faces = []
  for (let i = 0; i < 4; i++) {
    const j = (i + 1) % 4
    for (const indices of [
      [i, j, 8],
      [j, i, i + 4],
      [j, i + 4, j + 4],
    ])
      faces.push({ id: faces.length, material: 0, verts: indices })
  }
  const doc = { target: 'cluster:abcd:0', verts, faces }
  const [part] = regions(doc, 'test')
  assert.deepEqual(part.dims, [2, 2, 1])
  assert.equal(part.floor, 4)
  assert.equal(part.anchors.length, 1)
  assert.equal(part.anchors[0].edges, 4)
  assert.deepEqual(regions({ ...doc, faces: [...faces, { ...faces[0], id: 12 }] }, 'test'), [])
})
test('each junction in the picker supports a real three-branch arrangement', () => {
  const starters = parts.filter((p) => fits.filter((f) => f.key === p.key).length >= 3)
  assert.equal(starters.length, 5)
  for (const p of starters) {
    const l = generate({ ...defaults, pool: [p.map], autoStyle: false, picks: [p.key] })
    assert.equal(l.room[0].part.key, p.key)
    assert.ok(
      l.room.some((n) => n.taken.length >= 3),
      p.key,
    )
  }
})
