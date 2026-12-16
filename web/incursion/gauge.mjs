import { describe } from './valley-bsp.mjs'
import * as T from 'three'
import { linkedGeometry } from './architecture.mjs'
import { byKey } from './layout.mjs'

// A river instrument needs a stable span clear of the current. Its concrete
// shoes and survey pylons are procedural. The linked deck stays at native scale.
export function gaugeStation(scene, plan) {
  const { x, z, span, side, key, grade } = plan.gauge
  const group = new T.Group()
  group.userData.origin = {
    title: 'Flow gauge',
    source: 'Generated',
    detail: 'Landings, measuring frame and signal strips',
  }
  group.position.set(x, 0, z)
  scene.add(group)
  const steel = new T.MeshStandardMaterial({ color: 0x70858d, metalness: 0.18, roughness: 0.7 })
  const pale = new T.MeshStandardMaterial({ color: 0x9ca8a5 })
  const inset = new T.MeshStandardMaterial({ color: 0x2a3943 })
  const signal = new T.MeshBasicMaterial({ color: 0xe69643 })
  function member(a, b, w, d, mat, parent = group) {
    const v = new T.Vector3(...a),
      end = new T.Vector3(...b)
    const mesh = new T.Mesh(new T.BoxGeometry(w, v.distanceTo(end), d), mat)
    mesh.quaternion.setFromUnitVectors(new T.Vector3(0, 1, 0), end.clone().sub(v).normalize())
    mesh.position.lerpVectors(v, end, 0.5)
    mesh.castShadow = mesh.receiveShadow = mat !== signal
    parent.add(mesh)
  }
  for (const s of [-1, 1]) {
    const u = s * span,
      h = plan.threshold(s),
      tall = s === side
    member([u + s * 2, h - 10, 0], [u + s * 2, h - 0.05, 0], 5.65, tall ? 9.3 : 5.2, steel)
    for (const dz of [-1, 1]) {
      const v = dz * (tall ? 4.44 : 2.48)
      const point = (a, b) => [u + a * s, h + b, v]
      member(point(1, -6), point(-5, -1.7), 1.42, 0.84, steel)
      member(point(1, -3.3), point(1, tall ? 9.5 : 3.4), 1.75, 1.14, pale)
      member(point(0.05, -0.2), point(0.05, tall ? 8.2 : 2.6), 0.25, 0.84, inset)
      member(point(-0.1, 0.42), point(-0.1, tall ? 7.4 : 2.3), 0.08, 0.12, signal)
      if (tall) {
        member(point(1, 8.8), point(-4, 4.4), 1.04, 1.08, steel)
        member(point(-4, 4.4), point(-9, 4.4), 0.46, 0.75, inset)
        member(point(-8.9, 4.4), point(-8.9, -4.3), 0.22, 0.25, steel)
        for (let tick = 0; tick < 6; tick++)
          member(point(-9.04, tick * 0.65 - 3.85), point(-9.04, tick * 0.65 - 3.64), 0.1, 0.19, signal)
      }
    }
    if (tall) {
      member([u + s, h + 9.1, -4.95], [u + s, h + 9.1, 4.95], 2.08, 0.86, steel)
      member([u - s * 4, h + 4.4, -4.84], [u - s * 4, h + 4.4, 4.84], 0.88, 0.75, steel)
      member([u - s * 4, h + 3.99, -3.8], [u - s * 4, h + 3.99, 3.8], 0.32, 0.08, signal)
    }
  }
  // The independent narrow walkway is also usable in a standalone file.
  const fallback = new T.Group()
  fallback.userData.origin = {
    title: 'Gauge walkway',
    source: 'Generated',
    detail: 'No matching deck linked or links disabled',
  }
  group.add(fallback)
  const deckSteps = Math.ceil(2 * span)
  for (let i = 0; i < deckSteps; i++) {
    const a = -span + i * ((2 * span) / deckSteps),
      b = a + (2 * span) / deckSteps
    const lo = plan.gaugeFloor(x + a),
      hi = plan.gaugeFloor(x + b)
    member([a, lo - 0.3, 0], [b, hi - 0.3, 0], 0.6, 3.1, steel, fallback)
    for (const sign of [-1, 1])
      member([a, lo - 0.64, sign * 1.25], [b, hi - 0.64, sign * 1.25], 0.48, 0.36, inset, fallback)
  }
  // Guide strips follow the actual upper surface, including its stepped end.
  for (const s of [-1, 1]) {
    for (let i = 0; i < deckSteps; i += 3) {
      const a = -span + i * ((2 * span) / deckSteps),
        b = Math.min(span, a + 1.85)
      member(
        [a, plan.gaugeFloor(x + a) + 0.025, s * 1.22],
        [b, plan.gaugeFloor(x + b) + 0.025, s * 1.22],
        0.052,
        0.075,
        signal,
      )
    }
  }
  let source, linkedDoc
  return {
    power(online) {
      signal.color.setHex(online ? 0x79f6ed : 0xe69643)
    },
    attach(doc) {
      if (doc === linkedDoc) return false
      if (source) {
        group.remove(source)
        source.traverse((o) => {
          o.geometry?.dispose()
          o.material?.dispose()
        })
        source = null
      }
      linkedDoc = doc
      fallback.visible = !doc
      if (!doc) return true
      source = linkedGeometry(doc, byKey.get(key))
      source.userData.origin = describe(key)
      source.children[0].visible = false
      source.scale.setScalar(3.048)
      source.rotation.y = (-side * Math.PI) / 2
      source.position.y = grade - 0.3 * 3.048
      source.material.color.setHex(0xc3d0d5)
      fallback.visible = false
      group.add(source)
      return true
    },
  }
}
