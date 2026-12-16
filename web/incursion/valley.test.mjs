import test from 'node:test'
import assert from 'node:assert/strict'
import { meshHeight, valleyPlan, actionAt, canWalk } from './valley-plan.mjs'
import { defaults, generate } from './layout.mjs'
import { unusedDoors } from './assembly.mjs'

test('forest changes leave the channel, crossing and terrain unchanged', () => {
  const p = valleyPlan({ seed: 218 }),
    q = valleyPlan({ seed: 218, forest: 0 })
  assert.deepEqual(p.site, q.site)
  for (let z = -140; z <= 140; z += 3) {
    assert.equal(p.river(z), q.river(z))
    assert.equal(p.ground(24, z), q.ground(24, z))
  }
  assert.notDeepEqual(p.site, valleyPlan({ seed: 219 }).site)
})

test('crossings grade both thresholds without grading the channel or distant slopes', () => {
  const banks = new Set(),
    spans = new Set(),
    structures = new Set()
  for (let seed = 0; seed < 256; seed++) {
    const p = valleyPlan({ seed, relief: seed % 2 ? 145 : 65 })
    const { x, z, span, grade, relaySide, truss } = p.site
    banks.add(relaySide)
    spans.add(span)
    structures.add(truss)
    assert.equal(x, p.river(z))
    assert.ok(p.ground(x, z) < 0)
    assert.equal(p.ground(112, z), p.natural(112, z))
    assert.ok(p.rise > 0 && p.fallZ < z)
    assert.equal(p.gradeWeight(x, z), 0)
    for (const s of [-1, 1]) {
      for (const offset of [0, 7, 14, 16])
        for (const lateral of [-4, 0, 4]) {
          const u = x + s * (span + offset),
            v = z + lateral
          assert.ok(Math.abs(p.ground(u, v) - grade) < 1e-8)
        }
    }
  }
  assert.equal(banks.size, 2)
  assert.equal(structures.size, 2)
  assert.ok(spans.size >= 5)
})

test('both galleries and the entire deck are walkable before either console is used', () => {
  for (let seed = 0; seed < 100; seed++) {
    const p = valleyPlan({ seed })
    const { x, z, span, grade } = p.site
    let h = grade
    for (let i = -span - 16; i <= span + 16; i += 0.125) {
      assert.ok(canWalk(p, x + i, z, h))
      h = p.floor(x + i, z)
    }
    assert.equal(canWalk(p, x, z + 3.45, h), false)
    const [intake, relay] = p.stations
    assert.equal(actionAt(p, 0, relay.x, z), null)
    for (const [i, s] of p.stations.entries()) {
      assert.equal(actionAt(p, i, s.x, z), s.action)
      assert.equal(actionAt(p, i + 1, s.x, z), null)
      assert.equal(actionAt(p, i, x, z), null)
      assert.equal(canWalk(p, s.x, s.consoleZ, h), false)
    }
    assert.equal(intake.side, -relay.side)
  }
})
test('preview covers never use a joined doorway or deck landing', () => {
  const layout = generate(defaults)
  assert.ok(layout.room.some((n) => unusedDoors(n).length))
  for (const n of layout.room)
    for (const cap of unusedDoors(n)) {
      assert.ok(!n.taken.includes(n.part.key + '@' + cap))
      assert.ok(Number.isInteger(cap))
    }
})

test('walk height follows both rendered triangles and rejects the upper river bed', () => {
  const field = (x, z) => x * z
  assert.equal(meshHeight(field, 0.3, 0.8), 0.3)
  assert.equal(meshHeight(field, 0.9, 0.4), 0.4)
  for (const x of [-145, -115.3, 103, 143]) {
    assert.ok(Math.abs(meshHeight((a, b) => a - b, x, 117.4) - (x - 117.4)) < 1e-8)
  }
  const p = valleyPlan(),
    z = p.fallZ - 12,
    x = p.river(z)
  assert.equal(canWalk(p, x, z, p.floor(x, z)), false)
})

test('both gauge spans meet graded landings and complete a walkable circuit', () => {
  const keys = new Set()
  for (let seed = 0; seed < 64; seed++) {
    const p = valleyPlan({ seed, relief: seed % 2 ? 145 : 65 })
    const g = p.gauge
    keys.add(g.key)
    for (const s of [-1, 1]) {
      const check = (x, z) => {
        const v = p.floor(x, z)
        assert.ok(canWalk(p, x, z, h), 'seed ' + seed + ' near ' + [x, z, h, v])
        h = v
      }
      let h = p.site.grade
      for (let d = 0; d <= p.site.span + 19; d += 0.125) check(p.site.x + s * d, p.site.z)
      for (let z = p.site.z; z <= g.z; z += 0.125) check(p.path(s, z).x, z)
      for (let d = g.span + 7; d >= -g.span - 7; d -= 0.125) check(g.x + s * d, g.z)
      assert.ok(Math.abs(h - p.threshold(-s)) < 0.001)
      assert.ok(Math.abs(p.gaugeFloor(g.x + s * g.span) - p.threshold(s)) < 0.001)
    }
  }
  assert.equal(keys.size, 2)
})

test('the 500 m area includes a sheltered river and a drier upper meadow', () => {
  for (let seed = 0; seed < 32; seed++) {
    const p = valleyPlan({ seed })
    const upper = p.fallZ - 60
    assert.ok(p.moisture(p.river(168) + 22, 168) > p.moisture(p.river(upper) + 22, upper) + 0.4)
    assert.equal(canWalk(p, 250.1, 0, p.floor(250.1, 0)), false)
    assert.equal(canWalk(p, -240, -220, p.floor(-240, -220)), true)
  }
})
