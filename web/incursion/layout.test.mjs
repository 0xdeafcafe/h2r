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
  assert.equal(activeMaps.length, 17)
  assert.equal(parts.length, 229)
  assert.equal(parts.filter(pickable).length, 163)
  assert.equal(new Set(parts.map((p) => p.target)).size, parts.length)
  for (const p of parts) {
    assert.ok(p.dims.every((x) => Number.isFinite(x) && x >= 0))
    if (p.dims.includes(0)) assert.equal(pickable(p), false)
    assert.ok(p.ranges.every(([a, b], i) => a <= b && (!i || a > p.ranges[i - 1][1])))
  }
})

test('cross-game example uses a measured cut at both ends of each proposed join', () => {
  const l = generate(defaults)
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
  assert.equal(recipe(defaults, l).fit, 'proposed')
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
  const cfg = { ...defaults, exterior: 'lockout', picks }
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
