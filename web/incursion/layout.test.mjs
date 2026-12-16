import test from 'node:test'
import assert from 'node:assert/strict'
import {
  activeMaps,
  bounds,
  defaults,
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
  assert.equal(parts.length, 246)
  assert.equal(parts.filter(pickable).length, 180)
  assert.equal(new Set(parts.map((p) => p.target)).size, parts.length)
  for (const p of parts) {
    assert.ok(p.dims.every((x) => Number.isFinite(x) && x >= 0))
    if (p.dims.includes(0)) assert.equal(pickable(p), false)
    assert.ok(p.ranges.every(([a, b], i) => a <= b && (!i || a > p.ranges[i - 1][1])))
  }
})

test('cross-game example uses a measured cut at both ends of each proposed join', () => {
  const l = generate({
    ...defaults,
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
        const cfg = { ...defaults, seed, style, exterior: id, interior: id, pool: [id], count: 12 }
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
  picks[0] = 'lockout-f2e0115b-3'
  const cfg = { ...defaults, pool: activeMaps, exterior: 'lockout', picks }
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
test('each source belongs to one style and default uses only classic metal', () => {
  assert.deepEqual(
    Object.values(families)
      .flatMap((f) => f[1])
      .sort(),
    [...activeMaps].sort(),
  )
  assert.equal(familyOf(['a30', 'b40', 'dangercanyon']), 'classic')
  assert.equal(familyOf(['a30', 'deltatap']), 'mixed')
  const l = generate(defaults)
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
