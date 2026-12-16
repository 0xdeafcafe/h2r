import test from 'node:test'
import assert from 'node:assert/strict'
import { sourceKeys, installations, scale } from './valley-bsp.mjs'
import { valleyPlan } from './valley-plan.mjs'
import { turn } from './layout.mjs'
import { surveyRequest } from './survey.mjs'
import { walkGrid } from './walk-grid.mjs'
import { collisionIndex } from './walker.mjs'
import { streamCells } from './stream.mjs'
import fits from './room-fits.json' with { type: 'json' }

test('linked service aisles share opposing thresholds at native scale across seeds', () => {
  const layouts = new Set()
  for (let seed = 0; seed < 32; seed++) {
    const p = valleyPlan({ seed })
    const documents = new Set(sourceKeys(p))
    const sites = installations(p, documents)
    assert.equal(sites.size, 4)
    for (const id of ['reserve', 'uplink']) {
      const site = p.places.find((b) => b.id === id)
      const pair = sites.get(id)
      layouts.add(pair.map((n) => n.key).join('/'))
      const ends = pair.map((n) => {
        const socket = fits.find((s) => s.id === n.port)
        const [u, v, h] = turn(socket.pt, n.yaw)
        assert.ok(socket.mates.includes(pair.find((q) => q !== n).port))
        assert.ok(
          Math.hypot(
            n.at[0] + u * scale - site.x,
            n.at[1] + h * scale - n.floor,
            n.at[2] - v * scale - site.z,
          ) < 0.0001,
        )
        return socket.angle + n.yaw
      })
      assert.ok(Math.cos(ends[1] - ends[0]) < -0.9999)
    }
  }
  assert.ok(layouts.size >= 6)
})

test('incomplete source sets never create half of an aisle', () => {
  const p = valleyPlan()
  assert.equal(installations(p, new Set()).size, 0)
  const keys = sourceKeys(p).filter((k) => k.startsWith('deathisland'))
  for (const k of keys) assert.equal(installations(p, new Set([k])).size, 0)
  const sites = installations(p, new Set(keys))
  assert.deepEqual([...sites.keys()], ['reserve'])
  assert.equal(sites.get('reserve').length, 2)
})

test('BSP collision follows the wall segment, including endpoints, not its bounding box', () => {
  const hit = collisionIndex([{ x: 0, z: 0, hx: 10, hz: 10, edge: [-10, -10, 20, 20] }])
  assert.equal(hit(-5, 5).length, 0)
  assert.equal(hit(-5, -5.1).length, 1)
  assert.equal(hit(10.21, 10.05).length, 1)
  assert.equal(hit(10.31, 10.31).length, 0)
})

test('the exported ground graph connects every site and the shared bank samples agree', () => {
  for (let seed = 0; seed < 64; seed++) {
    const p = valleyPlan({ seed, relief: seed % 2 ? 145 : 65 })
    const grid = walkGrid(p)
    assert.deepEqual(grid.missed, [], 'seed ' + seed)
    assert.ok(grid.walk_cells.length > 0 && grid.walk_cells.length <= 4000)
  }
  const request = surveyRequest(valleyPlan())
  const { routes, places, walk_cells } = request.survey
  assert.equal(request.action, 'survey')
  assert.equal(places.length, 7)
  assert.equal(routes.length, 6)
  const corners = new Map()
  for (const [x, z, a, b, c, d] of walk_cells) {
    for (const [i, j, h] of [
      [x, z, a],
      [x + 1, z, b],
      [x + 1, z + 1, c],
      [x, z + 1, d],
    ]) {
      const key = i + ',' + j
      if (corners.has(key)) assert.equal(corners.get(key), h)
      corners.set(key, h)
    }
  }
  for (const r of routes.slice(2)) {
    assert.ok(
      routes
        .slice(0, 2)
        .some((bank) => bank.points.some((pt) => pt.every((n, i) => n === r.points[0][i]))),
    )
  }
})

test('scenery loads by proximity, stays through short reversals and releases distant buffers', () => {
  const stream = streamCells(),
    visible = new Set()
  let count = 0,
    released = 0
  const parent = { add: (b) => visible.add(b), remove: (b) => visible.delete(b) }
  stream.add(parent, 100, 0, 50, {}, {}, () => ({
    id: ++count,
    castShadow: true,
    dispose: () => released++,
  }))
  const move = (x) => stream.update({ x, z: 0 })
  assert.equal(move(0), false)
  assert.equal(move(52), true)
  assert.equal(move(40), false)
  assert.equal(visible.size, 1)
  assert.equal(move(0), true)
  assert.equal(released, 1)
  assert.equal(visible.size, 0)
  move(100)
  assert.equal(count, 2)
})
