import * as T from 'three'

// Extrude folded profiles in the longitudinal or transverse plane. One batch
// for the structure, separate circuits so each console lights its own run.
export function buildStation(scene, plan, linked = new Map()) {
  const { x, z, span: b, grade: y } = plan.site
  const batches = [[], [], []]
  const steel = 0x657785,
    face = 0xa7babf,
    dark = 0x263542,
    trim = 0x465964
  function form(profile, lo, hi, color, cross = false, circuit = 0) {
    const poly = profile.map(([u, v]) => new T.Vector2(u, v))
    const p = (i, t) => {
      const [u, v] = profile[i]
      return cross ? [t, v, u] : [u, v, t]
    }
    const c = new T.Color(color)
    function tri(a, b, d, k = 1) {
      const ar = batches[circuit]
      for (const pt of [a, b, d]) ar.push(...pt, c.r * k, c.g * k, c.b * k)
    }
    for (const [a, i, j] of T.ShapeUtils.triangulateShape(poly, [])) {
      tri(p(a, lo), p(j, lo), p(i, lo))
      tri(p(a, hi), p(i, hi), p(j, hi))
    }
    for (let i = 0; i < profile.length; i++) {
      const j = (i + 1) % profile.length,
        k = profile[i][1] === profile[j][1] ? 1.12 : 0.84
      tri(p(i, lo), p(j, lo), p(j, hi), k)
      tri(p(j, hi), p(i, hi), p(i, lo), k)
    }
  }
  function strip(l, r, h, H, z1, z2, c, n = 0) {
    form(
      [
        [l, h],
        [r, h],
        [r, H],
        [l, H],
      ],
      z1,
      z2,
      c,
      false,
      n,
    )
  }
  form(
    [
      [-4.1, 0],
      [4.1, 0],
      [4.1, -0.38],
      [2.5, -1.45],
      [-2.5, -1.45],
      [-4.1, -0.38],
    ],
    -b - 14,
    b + 14,
    steel,
    true,
  )
  strip(-b, b, -2, -1.4, -1.6, 1.6, dark)
  for (const d of [-1, 1]) {
    strip(-b, b, -2.13, -1.95, d * 1.18 - 0.13, d * 1.18 + 0.13, steel)
    strip(-b, b, -2.15, -2.13, d * 1.18 - 0.045, d * 1.18 + 0.045, 0x8be4fe, 1)
  }
  for (let i = -b; i < b; i += 4) strip(i, i + 0.28, -2.22, -1.94, -1.52, 1.52, trim)
  for (let i = -b - 14; i < b + 14; i += 2) {
    strip(i + 0.022, i + 1.978, 0, 0.045, -2.62, 2.62, trim)
    for (const s of [-1, 1]) strip(i + 0.02, i + 1.98, 0, 0.06, 1.98 * s - 0.048, 1.98 * s + 0.048, face)
  }
  for (const s of [-1, 1]) {
    const at = (d, h) => [s * (b + d), h]
    if (plan.site.truss) {
      // A pair of cantilevers carry longer spans over the channel.
      for (const d of [-1, 1]) {
        const near = d > 0 ? 3.96 : -4.68
        form(
          [at(1, -2.5), at(1, 6.6), at(-1.4, 6.6), at(-4.3, 1.15), at(-9, -0.85), at(-10, -2.2)],
          near,
          near + 0.72,
          steel,
        )
        form(
          [at(-2.2, 3.54), at(-1.6, 4.59), at(-b, -0.8), at(-b, -1.45)],
          near + 0.22,
          near + 0.5,
          trim,
        )
        form(
          [at(-0.68, 5.51), at(-0.4, 5.51), at(-0.4, -0.54), at(-0.68, -0.54)],
          near - 0.018,
          near + 0.738,
          0x5fe8ef,
          false,
          1,
        )
      }
    }
    form([at(-9, -1.3), at(-5, -1.3), at(3, -7), at(4, -11), at(0, -11), at(-1, -7)], -2.45, 2.45, trim)
    form([at(-1, 0.03), at(8, 0.03), at(9, -10), at(1, -10), at(-1, -4)], -4, 4, steel)
    const wall = (profile, start, end, c, n = 0) =>
      form(
        profile.map(([u, h]) => [s * u, h]),
        start,
        end,
        c,
        true,
        n,
      )
    wall(
      [
        [3.44, 0],
        [3.62, 0.75],
        [4.1, 0.75],
        [4.34, -0.38],
        [3.22, -0.94],
      ],
      -b,
      b,
      face,
    )
    wall(
      [
        [3.54, 0.752],
        [4.1, 0.752],
        [4.12, 0.84],
        [3.59, 0.84],
      ],
      -b,
      b,
      dark,
    )
    wall(
      [
        [4.206, 0.36],
        [4.254, 0.13],
        [4.274, 0.13],
        [4.226, 0.36],
      ],
      -b,
      b,
      0x68faff,
      1,
    )
    for (let i = -b; i < b; i += 4) {
      const j = Math.min(i + 3.89, b)
      wall(
        [
          [4.17, 0.23],
          [4.31, -0.42],
          [3.13, -1.18],
          [3.23, -0.76],
        ],
        i,
        j,
        steel,
      )
    }
  }
  plan.stations.forEach(({ x: wx, side: s, role }, idx) => {
    const u = wx - x,
      n = idx + 1
    const profile = (points, l, r, c, k = 0) =>
      form(
        points.map(([a, h]) => [u + s * a, h]),
        l,
        r,
        c,
        false,
        k,
      )
    const chamber = linked.has(idx ? 'relay' : 'intake')
    if (chamber) {
      // A low sill encloses the upstream arm of the source junction.
      strip(u - 3.7, u + 3.7, -2.2, 0.89, -7.48, -7.08, trim)
      strip(u - 3.72, u + 3.72, 0.89, 0.98, -7.49, -7.07, face)
      strip(u - 5.8, u + 5.8, 8.2, 8.53, -3.3, 1.9, steel)
    } else {
      // Open service galleries. The intake feeds three penstocks from upriver.
      for (const d of [-1, 1]) {
        const edge = (a, h) => [a * d, h]
        if (d === -1) {
          // A low sill and splayed jambs keep the upstream channel visible.
          strip(u - 7, u + 7, -2, 0.78, -5.05, -3.6, trim)
          strip(u - 7, u + 7, 0.78, 0.9, -5.05, -3.54, face)
          for (const dir of [-1, 1]) {
            const v = u + dir * 6.2
            strip(v - 0.8, v + 0.8, 0.78, 4.52, -5.1, -3.6, steel)
            profile(
              [
                [dir * 5.4, 4.52],
                [dir * 3.93, 4.52],
                [dir * 5.4, 2.4],
              ],
              -5.06,
              -3.59,
              dark,
            )
          }
          strip(u - 5.6, u + 5.6, 4.32, 4.49, -4.32, -3.72, dark)
          strip(u - 4.3, u + 4.3, 4.34, 4.4, -3.72, -3.7, 0xa0feff, n)
          continue
        }
        form(
          [
            edge(3.55, -4),
            edge(5.1, -4),
            edge(5.1, 3.8),
            edge(3.4, 5.4),
            edge(2.6, 4.7),
            edge(3.55, 3.25),
          ],
          u - 6.9,
          u + 6.9,
          steel,
          true,
        )
        const z0 = 5.1
        profile(
          [
            [-6.9, -1],
            [-6.9, 1.8],
            [-4, 3.8],
            [5.3, 3.8],
            [6.9, 2.3],
            [6.9, -1],
          ],
          z0,
          z0 + 0.18,
          trim,
        )
        profile(
          [
            [-5.7, 1.1],
            [-3.4, 3.45],
            [3.6, 3.45],
            [4.6, 2.45],
            [2.8, 0.72],
            [-5.7, 0.72],
          ],
          z0 - 0.02,
          z0 + 0.2,
          dark,
        )
        profile(
          [
            [-5.5, 0.87],
            [-3.2, 3.16],
            [3.45, 3.16],
            [3.26, 2.99],
            [-3.12, 2.99],
            [-5.32, 0.87],
          ],
          z0 - 0.04,
          z0 + 0.22,
          0x59e8ef,
          n,
        )
        for (const a of [-6.65, 5.45])
          profile(
            [
              [a, -2],
              [a + 1.25, -2],
              [a + 1.25, 4.1],
              [a + 0.26, 5],
              [a, 4.5],
            ],
            z0 - 0.44,
            z0 + 0.53,
            face,
          )
      }
      form(
        [
          [-5, 4.3],
          [-3.25, 5.95],
          [3.25, 5.95],
          [5, 4.3],
          [4, 4.05],
          [2.7, 4.8],
          [-2.7, 4.8],
          [-4, 4.05],
        ],
        u - 7.35,
        u + 7.35,
        face,
        true,
      )
      for (const a of [-5.8, -3.7, 3.7, 5.8]) {
        profile(
          [
            [a - 0.42, 0],
            [a - 0.32, 3.3],
            [a + 0.15, 3.6],
            [a + 0.36, 3.6],
            [a + 0.36, 0],
          ],
          3.27,
          3.8,
          trim,
        )
        strip(u + a - 0.14, u + a + 0.14, 0.7, 3.2, 3.25, 3.26, dark)
        strip(u + a - 0.068, u + a + 0.068, 1.05, 3, 3.24, 3.25, 0x68faff, n)
      }
      strip(u - 7.15, u + 7.15, 4.68, 4.83, -0.2, 0.2, 0xa0feff, n)
      strip(u - 7, u + 7, 5.95, 6.11, -2.9, 2.9, dark)
    }
    const high = role === 'Relay' ? Math.max(13, Math.round(plan.rise * 0.43)) : 7
    for (const d of [-1, 1]) {
      const h = high * (d === 1 ? 1 : 0.73)
      const v = d === 1 ? -2.8 : 0.95
      profile(
        [
          [-5, chamber ? 8.5 : 6.08],
          [2, chamber ? 8.5 : 6.08],
          [5, chamber ? 9.8 : 8],
          [5, h + 6],
          [3.82, h + 6],
          [1.3, h + 1.7],
          [0.3, 9],
        ],
        v,
        v + 1.85,
        steel,
      )
      profile(
        [
          [-4, chamber ? 8.6 : 6.16],
          [1.94, chamber ? 8.6 : 6.16],
          [4.7, 8.35],
          [4.7, h + 5.4],
          [2.78, h + 2.55],
          [2.78, 9.3],
        ],
        v - 0.07,
        v + 1.92,
        trim,
      )
      profile(
        [
          [3.15, 9.5],
          [3.4, 9.75],
          [3.4, h + 2.8],
          [3.15, h + 2.55],
        ],
        v - 0.1,
        v + 1.95,
        0x75edff,
        n,
      )
    }
    if (!idx) {
      for (const a of [-2, 0, 2]) {
        const endZ = z - 16 + a * 1.14
        const endX = plan.river(endZ) + s * (plan.width(endZ) - 2)
        const path = new T.CatmullRomCurve3([
          new T.Vector3(x + u + a, y - 0.48, z - 4),
          new T.Vector3(x + u + a, y - 0.55, z - 7),
          new T.Vector3(endX + s * 4, y * 0.63, endZ + 1.5),
          new T.Vector3(endX, -1.55, endZ),
        ])
        const pipe = new T.Mesh(
          new T.TubeGeometry(path, 24, 0.61, 10, false),
          new T.MeshStandardMaterial({ color: trim }),
        )
        pipe.castShadow = true
        scene.add(pipe)
      }
    }
    form(
      [
        [-2.7, 0],
        [-1.85, 0],
        [-1.65, 1.04],
        [-2.48, 1.38],
        [-2.7, 1.38],
      ],
      u - 0.68,
      u + 0.68,
      dark,
      true,
    )
    function screen(a, b, l, r, c, k = 0) {
      const h = (t) => 1.391 - (t + 2.48) * 0.41 + (c === trim ? 0 : c === 0x111f2a ? 0.012 : 0.026)
      form(
        [
          [a, h(a)],
          [b, h(b)],
          [b, h(b) + 0.01],
          [a, h(a) + 0.01],
        ],
        u + l,
        u + r,
        c,
        true,
        k,
      )
    }
    screen(-2.51, -1.69, -0.61, 0.61, trim)
    screen(-2.47, -1.73, -0.56, 0.56, 0x111f2a)
    for (let j = 0; j < 13; j++) {
      const l = -0.495 + j * 0.046
      screen(-1.85 - 0.44 * (0.5 + 0.45 * Math.sin(j * 0.72 + idx)), -1.84, l, l + 0.032, 0x75eeff, n)
    }
    for (let j = 0; j < 3; j++) screen(-2.38 + j * 0.115, -2.31 + j * 0.115, 0.19, 0.49, 0x70deec, n)
    screen(-1.97, -1.81, 0.18, 0.49, 0xffcd6b, n)
    strip(u - 0.47, u + 0.47, 0.22, 0.33, -1.88, -1.71, steel)
    for (const a of [-0.5, 0.5]) strip(u + a - 0.039, u + a + 0.039, 0.3, 0.92, -1.85, -1.7, trim)
  })
  const lights = []
  batches.forEach((data, i) => {
    const geo = new T.BufferGeometry(),
      buf = new T.InterleavedBuffer(new Float32Array(data), 6)
    for (const [key, offset] of [
      ['position', 0],
      ['color', 3],
    ])
      geo.setAttribute(key, new T.InterleavedBufferAttribute(buf, 3, offset))
    geo.computeVertexNormals()
    const opt = { side: T.DoubleSide, vertexColors: true }
    const mat = i
      ? new T.MeshBasicMaterial(opt)
      : new T.MeshStandardMaterial({ ...opt, roughness: 0.72 })
    if (i) lights.push(mat)
    const mesh = new T.Mesh(geo, mat)
    mesh.position.set(x, y + 0.075, z)
    mesh.receiveShadow = mesh.castShadow = !i
    scene.add(mesh)
  })
  return (completed) => lights.forEach((m, i) => m.color.set(i < completed ? 0xffffff : 0x769295))
}
