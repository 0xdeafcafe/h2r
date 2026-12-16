import * as T from 'three'
import { mergeGeometries } from 'three/examples/jsm/utils/BufferGeometryUtils.js'
import { sequence } from './valley-plan.mjs'

// Local X runs up the service aisle, away from the river. Build each
// footprint once for both the geometry and the walking collision index.
export function buildSites(scene, plan, rock, linked = new Map()) {
  const devices = new Map()
  const standard = (color, roughness = 0.74) => new T.MeshStandardMaterial({ color, roughness })
  const hull = standard(0x758790),
    edge = standard(0xb4c1c0),
    frame = standard(0x273b49)
  const stone = standard(0x888a81, 1),
    slate = standard(0x545e5d, 1)
  rock(stone)
  rock(slate)
  for (const b of plan.branches) {
    const { x, y, z, side, layout, id } = b
    let needle
    const rng = sequence(plan.seed + Math.round(x * 157))
    const root = new T.Group()
    root.userData.origin = { title: b.name, source: 'Generated', detail: b.description }
    root.position.set(x, y, z)
    root.rotation.y = side < 0 ? Math.PI : 0
    scene.add(root)
    const lit = new T.MeshBasicMaterial({ color: id === 'vault' ? 0xef9f58 : 0xfbb655 })
    const batches = new Map()
    function add(geo, mat) {
      if (!batches.has(mat)) batches.set(mat, [])
      const g = geo.index ? geo.toNonIndexed() : geo
      g.deleteAttribute('uv')
      g.computeVertexNormals()
      batches.get(mat).push(g)
    }
    function block(u, v, w, d, h, bottom = 0) {
      plan.obstacles.push({
        x: x + side * u,
        z: z + side * v,
        hx: w * 0.5,
        hz: d * 0.5,
        bottom: y + bottom,
        top: y + h,
      })
    }
    function box(u, h, v, w, t, d, mat) {
      add(new T.BoxGeometry(w, t, d).translate(u, h, v), mat)
    }
    function folded(profile, v, d, mat) {
      const shape = new T.Shape(profile.map(([u, h]) => new T.Vector2(u, h)))
      const g = new T.ExtrudeGeometry(shape, {
        depth: d,
        bevelEnabled: true,
        bevelThickness: 0.045,
        bevelSize: 0.045,
        bevelSegments: 1,
      })
      add(g.translate(0, 0, v - d * 0.5), mat)
    }
    function upright(u, v, r, h, mat, sides = 8) {
      add(new T.CylinderGeometry(r * 0.78, r, h, sides).translate(u, h * 0.5, v), mat)
      block(u, v, r * 1.72, r * 1.72, h)
    }
    function arc(u, r, w, start, length, mat) {
      const g = new T.TorusGeometry(r, w, 6, 36, length).rotateZ(start).rotateY(Math.PI / 2)
      add(g.translate(u, r + 0.35, 0), mat)
    }
    // Split rock shelter. Two irregular walls carry a thick, continuous roof.
    if (id === 'vault') {
      const rings = [],
        faces = []
      for (let i = 0; i < 9; i++) {
        const u = -9 + i * 2.7,
          a = 4.4 + 1.25 * rng(),
          h = 5.1 + rng() * 1.7
        const contour = [
          [-a - 0.5, -1],
          [-a, 1.3],
          [-a + 0.6, h * 0.64],
          [-a + 2, h - 0.4],
          [0.4, h],
          [a - 1.6, h - 0.6],
          [a, h * 0.55],
          [a + 0.15, -1],
          [13 + rng() * 3, -3],
          [11, 4 + rng() * 4],
          [7, 10 + rng() * 3],
          [0, 11 + rng() * 3],
          [-6, 10 + rng() * 3],
          [-13, 5 + rng() * 3],
          [-16, -3],
        ]
        const pts = contour.map(([v, t], j) => [
          u + (rng() - 0.5) * (i === 0 ? 2.45 : 0.95) + (j > 7 && i === 0 ? 1 : 0),
          t,
          v,
        ])
        const prev = rings.at(-1)
        if (prev)
          for (let k = 0; k < pts.length; k++) {
            const next = (k + 1) % pts.length
            faces.push(...prev[k], ...pts[k], ...prev[next], ...prev[next], ...pts[k], ...pts[next])
          }
        if (i === 0 || i === 8)
          for (const tri of T.ShapeUtils.triangulateShape(
            contour.map(([v, t]) => new T.Vector2(v, t)),
            [],
          )) {
            for (const j of i === 0 ? tri : tri.reverse()) faces.push(...pts[j])
          }
        rings.push(pts)
        for (const s of [-1, 1]) block(u, s * (a + 5.25), 2.85, 11, 10, -3)
        block(u, 0, 2.85, 8, h + 4, h - 1.25)
      }
      const shell = new T.BufferGeometry()
      shell.setAttribute('position', new T.Float32BufferAttribute(faces, 3))
      stone.side = T.DoubleSide
      add(shell, stone)
      for (let i = 0; i < 17; i++) {
        const r = 0.9 + rng() * 2.2,
          u = -9 + rng() * 22,
          v = (rng() < 0.5 ? 1 : -1) * (6.1 + rng() * 4)
        add(
          new T.DodecahedronGeometry(r, 0)
            .scale(1, 1.45, 0.84)
            .rotateY(rng() * 6)
            .translate(u, 0.6, v),
          slate,
        )
      }
      for (let i = 0; i < 7; i++) {
        const v = (i - 3) * 1.78
        upright(10.3, v, 1.86, 5 + rng() * 4, slate, 6)
      }
    } else if (id === 'ruin') {
      const sign = layout.mirror
      for (const s of [-1, 1])
        for (let i = 0; i < layout.bays.length; i++) {
          const u = -7 + 5 * i,
            v = s * (5.2 + rng() * 1.8)
          const h = (s === sign ? 6 : 3) + rng() * 4
          upright(u, v, 0.84, h, stone, 5)
          box(u, h * 0.65, v, 1.3, 0.28, 1.3, slate)
        }
      arc(3.2, 5.3, 0.81, 0.1, 3.8, stone)
      arc(3.2, 5.3, 0.65, 4.24, 1.88, slate)
      arc(3.2, 5.24, 0.13, 4.02, 0.21, lit)
      // Seen from the river, the needle swings towards the upstream bank.
      for (const v of [-1, 1]) {
        const strut = new T.BoxGeometry(0.37, 0.45, 4.9).rotateX(v * 0.5).translate(3.2, 4.5, 2.1 * v)
        add(strut, slate)
      }
      needle = new T.Group()
      needle.position.set(2.56, 5.65, 0)
      const arm = new T.Mesh(new T.ConeGeometry(0.38, 4.34, 5).translate(0, 2.17, 0), lit)
      const hub = new T.Mesh(new T.CylinderGeometry(0.63, 0.63, 1.55, 12).rotateZ(Math.PI / 2), frame)
      needle.add(arm, hub)
      needle.rotation.x = side * 1.04
      root.add(needle)
      block(3.2, 0, 1.45, 7, 1.72)
      for (let i = 0; i < 4; i++) {
        const u = -6 + 4 * i
        box(u, 0.04, 0, 3.8, 0.18, 6.6, slate)
      }
    } else {
      // All powered sites share a chamfered plinth, spine, and two open ends.
      folded(
        [
          [-11, -2],
          [-11, 0],
          [-8, 0.07],
          [9, 0.07],
          [11, -0.5],
          [11, -2],
        ],
        0,
        15,
        hull,
      )
      for (const s of [-1, 1]) box(0, linked.has(id) ? 0.17 : 0.1, s * 1.32, 18, 0.045, 0.085, lit)
      if (id === 'reserve') {
        if (!linked.has(id)) {
          for (const s of [-1, 1]) {
            for (const u of [-8, 8]) {
              folded(
                [
                  [u - 1, -1],
                  [u + 1, -1],
                  [u + 0.7, 5],
                  [u - 0.2, 6],
                  [u - 1, 5.6],
                ],
                s * 5.8,
                1.7,
                hull,
              )
              block(u, s * 5.8, 2, 1.9, 6)
              box(u - 0.99, 2.7, s * 5.8, 0.08, 4.7, 0.32, lit)
            }
            box(0, 5.55, s * 5.8, 16, 0.7, 1.66, frame)
          }
          for (const u of [-8, 8]) {
            box(u, 5.84, 0, 1.98, 0.61, 12.9, edge)
            box(u, 5.47, 0, 1.25, 0.1, 7, lit)
          }
          if (layout.covered) {
            for (const s of [-1, 1]) box(0, 6.21, s * 3.93, 17.42, 0.4, 5.3, hull)
            for (let i = -6; i <= 6; i += 3) box(i, 6.08, 0, 0.7, 0.25, 3, frame)
          }
        }
        if (linked.has(id))
          for (const s of [-1, 1]) {
            box(0, 0.35, s * 6.02, 16, 0.55, 2.95, frame)
            box(0, 0.6, s * 6.02, 15.85, 0.12, 3, edge)
          }
        for (const { offset, side: s } of layout.bays) {
          for (const sign of [-1, 1]) {
            const v = sign * (linked.has(id) ? 6.08 : 4.85)
            const h = sign === s ? 4.7 : 3.26
            upright(offset, v, 1.35, h, frame)
            for (let i = 0; i < 4; i++) {
              const t = (h * (i + 0.48)) / 4
              add(new T.CylinderGeometry(1.34, 1.41, 0.63, 8).translate(offset, t, v), hull)
              add(new T.CylinderGeometry(1.27, 1.27, 0.1, 8).translate(offset, t + 0.36, v), lit)
            }
          }
        }
      } else {
        for (const s of [-1, 1]) {
          // The receiver needs a clear sky. Its two buttresses run down
          // to the corners and leave the sightline between the masts open.
          folded(
            [
              [-10, 0],
              [-8, 1.3],
              [-1, 1.5],
              [5, 6.8],
              [7, 6.8],
              [7, 0],
            ],
            s * 5.7,
            1.65,
            frame,
          )
          folded(
            [
              [-9, 0],
              [-8, 0.8],
              [-1, 0.9],
              [5, 5.3],
              [5, 0],
            ],
            s * 5.7,
            1.8,
            hull,
          )
          block(-5, s * 5.7, 9, 1.8, 1.5)
          block(3, s * 5.7, 7, 1.8, 6)
          box(-7, 1.02, s * 5.7, 4, 0.09, 1.86, lit)
          const lateral = s * (linked.has(id) ? 6.05 : 4.5)
          const h = (linked.has(id) ? 13 : 9) + layout.bays.length * (s === layout.mirror ? 3 : 1.75)
          folded(
            [
              [4.3, 0],
              [8.65, 0],
              [8.65, h],
              [7, h + 1.35],
              [5, h - 3],
              [5.3, 7],
            ],
            lateral,
            2.2,
            hull,
          )
          block(6.45, lateral, 4.2, 2.3, h)
          folded(
            [
              [5, 7],
              [6.85, h - 0.3],
              [7.28, h],
              [6, 7],
            ],
            lateral,
            2.35,
            frame,
          )
          for (const bay of layout.bays) {
            const t = h * 0.62 + bay.offset * 0.74
            box(6.7, t, lateral, 2.5, 0.19, 2.43, lit)
          }
        }
        if (linked.has(id)) {
          for (const s of [-1, 1]) {
            folded(
              [
                [-9.55, 0.1],
                [-9.55, 3.8],
                [-8.75, 4.7],
                [-7.95, 2],
                [-7.95, 0.1],
              ],
              s * 3.89,
              1.08,
              edge,
            )
            block(-8.75, s * 3.89, 1.6, 1.08, 4.7)
            box(-9.62, 1.98, s * 3.89, 0.08, 3.4, 0.15, lit)
          }
          arc(6.1, 6.05, 0.42, 0, Math.PI, edge)
          arc(6.1, 5.58, 0.12, 0, Math.PI, lit)
        } else {
          arc(6.1, 5.1, 0.42, 0.0, Math.PI, edge)
          arc(6.1, 4.54, 0.12, 0, Math.PI, lit)
        }
      }
    }
    // The interaction face looks down the aisle. Keep the centreline clear.
    const u = id === 'vault' ? 1.5 : 1.75,
      v = 0
    block(u, v, 0.96, 1.75, 1.32)
    if (id === 'vault') {
      add(new T.DodecahedronGeometry(1, 0).scale(0.94, 0.8, 1.1).translate(u, 0.05, 0), slate)
      box(u, 0.91, 0, 0.62, 0.56, 1.22, frame)
      for (const v of [-0.4, 0.4]) {
        add(
          new T.CylinderGeometry(0.13, 0.13, 0.04, 12).rotateZ(Math.PI / 2).translate(u - 0.32, 0.94, v),
          lit,
        )
        box(u, 0.92, v * 1.35, 0.67, 0.67, 0.09, edge)
      }
      for (let i = 0; i < 5; i++)
        box(u - 0.32, 0.85, 0.1 * i - 0.2, 0.04, 0.08 + rng() * 0.23, 0.045, lit)
      box(u, 1.57, 0.45, 0.05, 0.97, 0.05, frame)
      box(u, 2.07, 0.45, 0.07, 0.07, 0.07, lit)
    } else {
      folded(
        [
          [u - 0.52, 0],
          [u + 0.42, 0],
          [u + 0.42, 1.48],
          [u - 0.5, 1.11],
        ],
        v,
        1.7,
        frame,
      )
      for (let i = -3; i <= 3; i++)
        box(u - 0.536, 0.77, i * 0.19, 0.035, 0.15 + 0.46 * rng(), 0.108, lit)
      box(u - 0.55, 1.09, v, 0.04, 0.055, 1.57, edge)
    }
    if (id === 'vault' || id === 'ruin') {
      const lamp = new T.PointLight(0xffbc73, 18, 8)
      lamp.position.set(0.5, 2.15, 0)
      root.add(lamp)
      devices.set(id, () => {
        lamp.color.setHex(0x8ddcef)
        lamp.intensity = 39
        if (needle) needle.rotation.x = (-side * Math.PI) / 2
      })
    }
    for (const [mat, items] of batches) {
      const merged = mergeGeometries(items)
      const mesh = new T.Mesh(merged, mat)
      mesh.castShadow = mesh.receiveShadow = mat !== lit
      root.add(mesh)
    }
    const effect = devices.get(id)
    devices.set(id, () => {
      lit.color.setHex(0x76ffff)
      effect?.()
    })
  }
  return (id) => devices.get(id)?.()
}
