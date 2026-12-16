import test from 'node:test'
import assert from 'node:assert/strict'
import { valleyPlan, canWalk } from './valley-plan.mjs'
import { localTask } from './network.mjs'
import { walker } from './walker.mjs'

test('survey selects distinct, connected service sites and independent discoveries', () => {
  const layouts = new Set()
  for (let seed = 0; seed < 64; seed++) {
    const p = valleyPlan({ seed, relief: seed % 2 ? 145 : 65 })
    const names = new Set(p.places.map((s) => s.id))
    assert.equal(names.size, 7)
    for (const loc of p.places) {
      assert.ok(loc.links.every((id) => names.has(id)))
      assert.equal(loc.optional, loc.links.length === 0)
      assert.ok(Math.abs(loc.y - p.floor(loc.x, loc.z)) < 0.04)
    }
    for (const b of p.branches) {
      layouts.add([b.id, b.layout.covered, b.layout.bays.length].join('.'))
      let h = p.floor(b.start.x, b.z)
      for (let i = 0; i <= b.length * 8; i++) {
        const x = b.start.x + (b.side * i) / 8
        assert.ok(p.reserved(x, b.z))
        assert.ok(canWalk(p, x, b.z, h), 'Blocked ' + b.id + ' seed ' + seed)
        h = p.floor(x, b.z)
      }
    }
  }
  assert.ok(layouts.size >= 12)
})
test('optional work is independent, a live reading needs a relay and transmission needs that reading', () => {
  const p = valleyPlan(),
    done = new Set()
  const visit = (id, progress = 0) => {
    const b = p.places.find((b) => b.id === id)
    return localTask(p, done, progress, b.x, b.z)?.action
  }
  assert.equal(visit('uplink'), null)
  assert.ok(visit('vault') && visit('ruin'))
  assert.equal(visit('reserve'), null)
  assert.ok(visit('reserve', 1))
  assert.equal(visit('gauge', 1), null)
  assert.ok(visit('gauge', 2))
  assert.equal(visit('uplink', 2), null)
  done.add('gauge')
  assert.ok(visit('uplink', 2))
  done.add('uplink')
  assert.equal(visit('uplink', 2), undefined)
})
test('jump lands, cannot double-jump, hits a ceiling, and stops at a trunk', () => {
  const p = valleyPlan(),
    { x, z } = p.site,
    h = p.floor(x, z)
  const pos = { x, y: h + 1.72, z }
  p.obstacles.push({ x: x + 2, z, r: 0.2, bottom: h, top: h + 5 })
  const w = walker(p)
  w.jump()
  let peak = 0
  for (let i = 0; i < 90; i++) {
    if (i === 18) w.jump()
    w.advance(pos, 0, 0, false, 1 / 60)
    peak = Math.max(peak, pos.y - h - 1.72)
  }
  assert.ok(peak > 0.9 && peak < 1.12)
  assert.ok(Math.abs(pos.y - h - 1.72) < 0.00001)
  for (let i = 0; i < 90; i++) w.advance(pos, 1, 0, true, 1 / 60)
  assert.ok(pos.x - x > 1.3 && pos.x - x < 1.49)
  assert.equal(w.valid(x + 2, z), false)
  p.obstacles.push({ x: pos.x, z, hx: 1, hz: 1, bottom: h + 2.22, top: h + 3 })
  const roof = walker(p)
  roof.jump()
  for (let i = 0; i < 90; i++) {
    roof.advance(pos, 0, 0, false, 1 / 60)
    assert.ok(pos.y <= h + 2.081)
  }
  assert.ok(Math.abs(pos.y - h - 1.72) < 0.00001)
})
test('walking physics can climb each planned spur to its interaction', () => {
  for (let seed = 0; seed < 12; seed++) {
    const p = valleyPlan({ seed, relief: seed % 2 ? 145 : 65 })
    for (const b of p.branches) {
      const w = walker(p)
      const pos = { x: b.start.x, y: p.floor(b.start.x, b.z) + 1.72, z: b.z }
      for (let i = 0; i < ((b.length + 3) * 60) / 7.4 && Math.abs(pos.x - b.x) > 1; i++)
        w.advance(pos, b.side, 0, true, 1 / 60)
      assert.ok(
        Math.abs(pos.x - b.x) < 1.1,
        'seed ' + seed + ' ' + b.id + ' remaining ' + Math.abs(pos.x - b.x),
      )
    }
  }
})

test('both bridge approaches work on foot in both directions and prompts follow the consoles', () => {
  for (const seed of [0, 1, 7, 17, 42, 65, 1234]) {
    const p = valleyPlan({ seed, relief: seed % 2 ? 145 : 65 })
    for (const [i, s] of p.stations.entries()) {
      const use = (z) => localTask(p, new Set(), i, s.x + s.side * 1.12, z)
      assert.equal(use(s.z + 0.39)?.action, s.action)
      assert.equal(use(s.z + 2.5), null)
    }
    for (const { x, z, span } of [p.site, p.gauge]) {
      for (const side of [-1, 1]) {
        const start = x - (span + 6) * side
        const w = walker(p)
        const pos = { x: start, y: p.floor(start, z) + 1.72, z }
        for (let i = 0; i < 720 && (pos.x - x) * side < span + 5; i++)
          w.advance(pos, side, 0, true, 1 / 60)
        assert.ok((pos.x - x) * side >= span + 5, 'blocked crossing on seed ' + seed)
      }
    }
  }
})
