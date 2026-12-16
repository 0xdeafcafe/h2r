import { streamCells } from './stream.mjs'
import * as T from 'three'
import { riverMirror, riverLight, fallingWater } from './river.mjs'
import { gridAxis as axis, meshHeight, clamp, mix, ramp, sequence } from './valley-plan.mjs'

const color = (hex) => new T.Color(hex)
const tau = Math.PI * 2
function geometry(points, colors, indices) {
  const g = new T.BufferGeometry()
  g.setAttribute('position', new T.Float32BufferAttribute(points, 3))
  if (colors) g.setAttribute('color', new T.Float32BufferAttribute(colors, 3))
  if (indices) g.setIndex(indices)
  g.computeVertexNormals()
  return g
}
function grid(rows, cols, vertex) {
  const points = [],
    colors = [],
    indices = []
  for (let j = 0; j <= rows; j++)
    for (let i = 0; i <= cols; i++) {
      const [x, y, z, c] = vertex(i / cols, j / rows, i, j)
      points.push(x, y, z)
      colors.push(c.r, c.g, c.b)
      if (i && j) {
        const d = i + j * (cols + 1),
          a = d - cols - 2
        indices.push(a, d - 1, d, a, d, a + 1)
      }
    }
  return geometry(points, colors, indices)
}
function mesh(scene, geo, mat, shadow = true) {
  const m = new T.Mesh(geo, mat)
  m.receiveShadow = true
  m.castShadow = shadow
  scene.add(m)
  return m
}
// Periodic grain is sampled in world space, including on vertical surfaces.
function grainTexture() {
  const rng = sequence(259),
    pixels = new Uint8Array(256 * 256)
  for (let i = 0; i < pixels.length; i++) pixels[i] = rng() * 255
  const tex = new T.DataTexture(pixels, 256, 256, T.RedFormat)
  tex.magFilter = T.LinearFilter
  tex.minFilter = T.LinearMipmapLinearFilter
  tex.generateMipmaps = true
  tex.wrapS = tex.wrapT = T.RepeatWrapping
  tex.needsUpdate = true
  return tex
}
function textured(mat, tex, fragment, uniforms = {}, river = false) {
  mat.onBeforeCompile = (s) => {
    s.uniforms.grain = { value: tex }
    Object.assign(s.uniforms, uniforms)
    s.vertexShader =
      'varying vec3 worldPos;\n' +
      s.vertexShader.replace(
        '#include <project_vertex>',
        `
 #include <project_vertex>
 vec4 wp=vec4(transformed,1.);
 #ifdef USE_INSTANCING
 wp=instanceMatrix*wp;
 #endif
 worldPos=(modelMatrix*wp).xyz;`,
      )
    if (uniforms.riverTime)
      s.fragmentShader = 'uniform float riverTime,crestHeight;\n' + s.fragmentShader
    if (river) {
      s.vertexShader =
        'attribute vec2 shore; varying vec2 shoreData;\n' +
        s.vertexShader.replace('#include <begin_vertex>', '#include <begin_vertex>\nshoreData=shore;')
      s.fragmentShader =
        'varying vec2 shoreData; uniform mat4 mirrorProjection; uniform sampler2D riverImage; uniform float mirrorLevel;\n' +
        s.fragmentShader
    }
    s.fragmentShader =
      'varying vec3 worldPos; uniform sampler2D grain; float noiseAt(vec2 uv){return texture2D(grain,uv/256.).r;}\n' +
      s.fragmentShader.replace('#include <color_fragment>', '#include <color_fragment>\n' + fragment)
  }
  mat.customProgramCacheKey = () => fragment
  return mat
}
function groundMesh(scene, p, stone) {
  const { noise, ground } = p
  const moss = color(0x456637),
    green = color(0x99ac52),
    stoneGrey = color(0x999492),
    dark = color(0x434d54),
    snow = color(0xe4ecf1)
  const g = grid(492, 492, (_, __, i, j) => {
    const x = axis(i - 246),
      z = axis(j - 246),
      y = ground(x, z)
    return [x, y, z, green]
  })
  const { normal, position, color: colors } = g.attributes
  const cover = new T.BufferAttribute(new Float32Array(position.count * 2), 2)
  g.setAttribute('cover', cover)
  for (let i = 0; i < position.count; i++) {
    const x = position.getX(i),
      z = position.getZ(i),
      h = position.getY(i),
      ny = normal.getY(i)
    const patch = noise(x * 0.065, z * 0.065),
      detail = noise(x * 0.38, z * 0.38),
      band = noise(x * 0.08 + z * 0.04, h * 0.33)
    const rock = ramp(0.88, 0.52, ny + 0.11 * patch + 0.045 * detail) + ramp(54, 85, h) * 0.8
    const c = moss
      .clone()
      .lerp(green, clamp(0.45 + patch * 0.65 + detail * 0.18))
      .lerp(dark.clone().lerp(stoneGrey, 0.64 + band * 0.32 + detail * 0.14), clamp(rock))
    const wet = p.moisture(x, z)
    const trail = ramp(2.6, 0.8, p.trail(x, z) + detail * 0.22)
    const rockMix = clamp(rock + trail * 0.27)
    const waterline = z < p.fallZ ? p.rise : 0
    const bank = ramp(2.4, 0.15, h - waterline) * ramp(16, 3, p.channel(x, z))
    c.lerp(color(0x235943), wet * 0.46 * (1 - clamp(rock) * 0.6))
    c.lerp(color(0x998e67), trail * 0.6)
    c.lerp(color(0x293d3b), bank * 0.76)
    cover.setXY(i, clamp(rockMix + bank), clamp(wet * (1 - trail) + bank * 0.25))
    c.lerp(snow, ramp(81, 115, h + patch * 18) * ramp(0.3, 0.72, ny))
    c.lerp(dark, ramp(1.38, 0.05, h) * 0.89)
    const hollow = (ground(x - 3, z) + ground(x + 3, z) + ground(x, z - 3) + ground(x, z + 3)) * 0.25 - h
    c.multiplyScalar(
      (0.76 + detail * 0.13 + noise(x / 4, z / 4) * 0.135 + 0.17 * ny) *
        clamp(1 - hollow * 0.12, 0.51, 1.1),
    )
    c.multiplyScalar(
      1 -
        0.35 *
          ramp(18, 6, Math.abs(z - p.site.z)) *
          ramp(p.site.span - 3, p.site.span + 2, Math.abs(x - p.site.x)) *
          ramp(p.site.span + 19, p.site.span + 13, Math.abs(x - p.site.x)),
    )
    colors.setXYZ(i, c.r, c.g, c.b)
  }
  mesh(scene, g, stone).userData.origin = {
    title: 'Valley terrain',
    source: 'Generated height field',
    detail: 'World-space grass, moss and stone layers',
  }
}
function rockShape(rng) {
  const rings = [],
    points = [],
    colors = [],
    inds = []
  // Broken brow, flared foot and a canted cap. Keep the bedding direction
  // consistent across a face, including the two buttresses beside the falls.
  const outline = [
    [-1, -0.46],
    [-0.58, -0.96],
    [0.32, -1],
    [0.97, -0.55],
    [1, 0.35],
    [0.7, 0.84],
    [-0.19, 1],
    [-0.91, 0.54],
  ]
  for (const [h, scale, shift] of [
    [-0.35, 1.16, 0],
    [0.26, 1, 0.05],
    [0.77, 0.84, 0.13],
    [1, 0.58, 0.22],
  ]) {
    const ring = []
    for (const [x, z] of outline) {
      ring.push(points.length / 3)
      points.push(
        x * scale + shift + 0.16 * rng(),
        h + 0.095 * x + 0.12 * rng(),
        z * scale + 0.12 * rng(),
      )
      const a = 0.52 + 0.35 * h + 0.13 * rng()
      colors.push(a, a, a)
    }
    const prev = rings.at(-1)
    if (prev)
      for (let i = 0; i < ring.length; i++) {
        const j = (i + 1) % ring.length
        inds.push(prev[i], ring[i], ring[j], prev[i], ring[j], prev[j])
      }
    rings.push(ring)
  }
  const last = rings.at(-1)
  for (let i = 2; i < last.length; i++) inds.push(last[0], last[i], last[i - 1])
  const g = geometry(points, colors, inds).toNonIndexed()
  g.computeVertexNormals()
  return g
}
function pineShape(rng, spread) {
  const points = [],
    colors = []
  function tri(a, b, c, shade) {
    points.push(...a, ...b, ...c)
    for (const p of [a, b, c])
      colors.push(
        ...shade
          .clone()
          .multiplyScalar(0.64 + 0.55 * p[1])
          .toArray(),
      )
  }
  const trunk = color(0x775745)
  for (let i = 0; i < 6; i++) {
    const q = (a) => [0.016 * Math.cos(a), -0.08, 0.016 * Math.sin(a)]
    tri(q((i * tau) / 6), [0, 1, 0], q(((i + 1) * tau) / 6), trunk)
  }
  for (let i = 0; i < 12; i++) {
    const h = 0.14 + i * 0.069,
      rad = (1 - h) ** 0.72 * spread * (0.75 + rng() * 0.43),
      n = 11
    const base = color(0x1b4037).lerp(color(0x6a8548), i / 22 + rng() * 0.13)
    const ring = Array.from({ length: n * 2 }, (_, j) => {
      const a = (tau * (j + 0.34 * rng())) / (n * 2) + i * 2,
        r = rad * (j % 2 ? 0.37 + rng() * 0.22 : 0.64 + rng() * 0.57)
      return [Math.sin(a) * r, h + (j % 2 ? 0.028 : -rng() * 0.086), Math.cos(a) * r]
    })
    for (let j = 0; j < ring.length; j++) {
      const a = ring[j],
        b = ring[(j + 1) % ring.length]
      tri(a, b, [0, Math.min(1.02, h + 0.18), 0], base.clone().multiplyScalar(0.72 + rng() * 0.48))
    }
  }
  return geometry(points, colors)
}
function instances(scene, geo, material, list, shadows = true, stream) {
  if (!list.length) {
    geo.dispose()
    return
  }
  // A single valley-wide bounding sphere keeps the entire forest in every
  // pass, even from the far side of the ridge. Share one mesh per 80 m cell.
  const chunks = new Map()
  for (const item of list) {
    const key = Math.floor(item[0] / 80) + 128 * Math.floor(item[2] / 80)
    if (!chunks.has(key)) chunks.set(key, [])
    chunks.get(key).push(item)
  }
  for (const chunk of chunks.values()) {
    const spawn = () => {
      const batch = new T.InstancedMesh(geo, material, chunk.length),
        t = new T.Object3D()
      chunk.forEach(([x, y, z, w, h, d, angle, c], i) => {
        t.position.set(x, y, z)
        t.rotation.y = angle
        t.scale.set(w, h, d)
        t.updateMatrix()
        batch.setMatrixAt(i, t.matrix)
        batch.setColorAt(i, c)
      })
      batch.castShadow = shadows
      batch.receiveShadow = true
      return batch
    }
    const center = (i) => 80 * Math.floor(chunk[0][i] / 80) + 40
    if (stream) stream.add(scene, center(0), center(2), shadows ? 385 : 185, geo, material, spawn)
    else scene.add(spawn())
  }
}
function scatter(scene, p, stone, scenery, stream) {
  const { site, noise, ground, fallZ, rise, river, width } = p
  const rocks = [],
    trees = [],
    herbs = []
  const rng = sequence(p.seed + 328),
    treesRng = sequence(p.seed + 329)
  for (const s of [-1, 1]) {
    // Buttresses descend into a broken fan of ledges and wet talus.
    for (const [offset, z, w, h, d] of [
      [10, -3, 13, 1.12, 12],
      [23, 1, 13, 0.83, 9],
      [3, 3, 7, 0.54, 6],
      [12, 7, 11, 0.36, 9],
      [24, 9, 16, 0.22, 10],
      [-2, 5, 4, 0.21, 5],
    ]) {
      const x = river(fallZ) + s * (width(fallZ) + offset)
      rocks.push([
        x,
        -1,
        fallZ + z,
        w,
        rise * h * (0.89 + rng() * 0.18),
        d,
        s * 0.55 + rng() * 0.78,
        color(0x888d89),
      ])
    }
    for (let i = 0; i < 40; i++) {
      const r = 0.5 + rng() * 4
      rocks.push([
        river(fallZ) + s * (width(fallZ) * 0.52 + rng() * 23),
        -0.47,
        fallZ + 5 + rng() * 10,
        r,
        r * (1 + rng()),
        r * 0.85,
        rng() * tau,
        color(0x717e7d),
      ])
    }
  }
  for (let i = 0; i < 13900; i++) {
    const z = rng() * 490 - 245,
      x = i < 650 ? river(z) + (width(z) + rng() * 7 - 3) * (rng() < 0.5 ? 1 : -1) : rng() * 264 - 132
    const h = ground(x, z),
      d = p.channel(x, z)
    if (
      p.reserved(x, z) ||
      h < -1.65 ||
      p.gaugeWeight(x, z) > 0.04 ||
      p.trail(x, z) < 3.1 ||
      (Math.abs(z - p.gauge.z) < 6 && Math.abs(x - p.gauge.x) < p.gauge.span + 21) ||
      p.gradeWeight(x, z) > 0.06 ||
      (Math.abs(x - site.x) < site.span + 16 && Math.abs(z - site.z) < 7)
    )
      continue
    const slope = Math.hypot(ground(x + 1, z) - h, ground(x, z + 1) - h)
    const patch = noise(x * 0.067, z * 0.067)
    if (i < 650 || slope > 1.17 || rng() < 0.12) {
      if (d < -2 || rng() < 0.24 || slope > 1.3 || h > 48) continue
      const r = i < 650 ? 0.12 + 1.82 * rng() ** 4 : 0.26 + rng() ** 3 * (slope > 1 ? 2.1 : 1.45)
      rocks.push([
        x,
        meshHeight(ground, x, z) - 0.34 * r - 0.12,
        z,
        r,
        r * (0.57 + 0.8 * rng()),
        r * (0.55 + 0.53 * rng()),
        rng() * tau,
        color(i < 650 ? 0x777e7b : 0xa6a59f).multiplyScalar(0.68 + rng() * 0.47),
      ])
    } else if (
      d > 2 &&
      h < 68 &&
      slope < 0.99 &&
      rng() < ((0.16 + patch * 0.72 + 0.57 * p.moisture(x, z)) * p.forest) / 100
    ) {
      const scale = 2.3 + (6.2 + 9 * p.moisture(x, z)) * treesRng() ** 1.35
      trees.push([
        x,
        meshHeight(ground, x, z) - 0.35,
        z,
        scale,
        scale,
        scale,
        treesRng() * tau,
        color(0xffffff).multiplyScalar(0.59 + treesRng() * 0.67 - 0.18 * p.moisture(x, z)),
      ])
    }
  }
  const placedRocks = rocks.filter(([x, , z]) => !p.reserved(x, z))
  for (const [x, y, z, w, h, d] of placedRocks) {
    if (h > 0.56 && Math.min(w, d) > 0.32)
      p.obstacles.push({ x, z, r: 0.78 * Math.min(w, d), bottom: y - 0.3 * h, top: y + h })
  }
  for (const [x, y, z, , h] of trees) p.obstacles.push({ x, z, r: 0.015 * h, bottom: y, top: y + h })
  const rocksLayer = new T.Group(),
    treesLayer = new T.Group()
  rocksLayer.userData.origin = {
    title: 'Rock outcrops',
    source: 'Generated',
    detail: 'Cliffs and scattered boulders',
  }
  treesLayer.userData.origin = {
    title: 'Alpine conifers',
    source: 'Generated',
    detail: 'Procedural forest · Link a tree in Scenery',
  }
  scene.add(rocksLayer, treesLayer)
  const shape = rockShape(rng)
  if (scenery?.place(rocksLayer, 'rock', placedRocks, true, stream)) shape.dispose()
  else instances(rocksLayer, shape, stone, placedRocks, true, stream)
  const leaf = new T.MeshLambertMaterial({ vertexColors: true, side: T.DoubleSide })
  // Three silhouettes keep tree groups readable from the deck and the banks.
  if (!scenery?.place(treesLayer, 'tree', trees, true, stream))
    for (const [i, spread] of [0.143, 0.177, 0.217].entries()) {
      instances(
        treesLayer,
        pineShape(sequence(p.seed + 510 + i), spread),
        leaf,
        trees.filter((_, k) => k % 3 === i),
        true,
        stream,
      )
    }
  const points = [],
    colors = []
  for (let i = 0; i < 17; i++) {
    const x = rng() - 0.5,
      z = rng() - 0.5,
      h = 0.26 + 0.74 * rng()
    points.push(x - 0.058, 0, z, x + 0.058, 0, z, x * 1.35, h, z * 1.25)
    colors.push(0.23, 0.32, 0.13, 0.22, 0.29, 0.12, 0.87, 0.96, 0.46)
  }
  for (let i = 0; i < 24500; i++) {
    const x = rng() * 164 - 82,
      z = rng() * 438 - 214,
      y = ground(x, z)
    if (
      p.reserved(x, z) ||
      y < (z < fallZ ? rise : 0) + 0.3 ||
      p.trail(x, z) < 1.9 ||
      p.gaugeWeight(x, z) > 0.12 ||
      y > 63 ||
      p.gradeWeight(x, z) > 0.4 ||
      noise(x / 6, z / 6) < -0.14 ||
      Math.abs(ground(x + 0.5, z) - y) > 0.29
    )
      continue
    const h = 0.23 + rng() * (0.42 + 0.4 * p.moisture(x, z))
    herbs.push([
      x,
      y - 0.13,
      z,
      h * 1.8,
      h,
      h * 1.8,
      rng() * tau,
      color(0xcece75).lerp(color(0x58ab59), p.moisture(x, z)),
    ])
  }
  instances(scene, geometry(points, colors), leaf, herbs, false, stream)
}
export function landscape(scene, p, materials, scenery) {
  const tex = grainTexture()
  const stone = textured(
    new T.MeshStandardMaterial({ vertexColors: true, roughness: 0.94 }),
    tex,
    `
 vec2 uv=worldPos.xz+worldPos.y*vec2(.31,1.3);
 float bands=noiseAt(vec2(uv.x*.8,uv.y*.8+worldPos.y*3.0));
 float m=noiseAt(uv*.38)*.28+noiseAt(uv*1.7)*.21+noiseAt(uv*7.7)*.18+noiseAt(uv*28.)*.15+bands*.18;
 diffuseColor.rgb*=.31+1.35*m;
 float seam=noiseAt(vec2(worldPos.x*.25+worldPos.z*.32,worldPos.y*1.5+m*.3));
 diffuseColor.rgb*=.75+.39*seam;
 vec3 slope=normalize(cross(dFdx(worldPos),dFdy(worldPos)));
 float crag=1.-smoothstep(.38,.93,abs(slope.y));
 vec2 bedding=vec2(worldPos.x*.28-worldPos.z*.32,worldPos.y*.92+worldPos.x*.065);
 float gash=abs(noiseAt(bedding+vec2(.21,m*.47))-.51);
 float edge=.63+.42*smoothstep(.002,.135,gash);
 diffuseColor.rgb*=mix(1.,edge,crag);
 diffuseColor.rgb+=vec3(.055,.042,.022)*smoothstep(.53,.71,m)*crag;
 `,
  )
  const cliffs = new T.MeshStandardMaterial({ vertexColors: true, roughness: 0.83 })
  const compile = stone.onBeforeCompile,
    key = stone.customProgramCacheKey
  tex.rock = (material) => {
    material.onBeforeCompile = compile
    material.customProgramCacheKey = key
    materials.apply(material, 'rock')
  }
  materials.apply(stone, 'terrain')
  tex.rock(cliffs)
  groundMesh(scene, p, stone)
  tex.stream = streamCells()
  scatter(scene, p, cliffs, scenery, tex.stream)
  const time = { value: 0 }
  tex.tick = (seconds) => {
    time.value = seconds
  }
  woodland(scene, p, time, tex.stream)
  const waters = new T.Group()
  waters.userData.origin = {
    title: 'River and falls',
    source: 'Generated',
    detail: 'Flowing water, reflections and shore foam',
  }
  scene.add(waters)
  water(waters, p, tex, time)
  return tex
}
function water(scene, p, tex, time) {
  const { rise, fallZ, river, width } = p
  const pools = new T.Group()
  scene.add(pools)
  const uniforms = {
    riverTime: time,
    crestHeight: { value: rise },
    riverImage: { value: null },
    mirrorProjection: { value: new T.Matrix4() },
    mirrorLevel: { value: -100 },
  }
  riverMirror(tex, p, pools, uniforms)
  const surface = textured(
    new T.MeshPhongMaterial({
      vertexColors: true,
      side: T.DoubleSide,
      specular: 0x9ac4ce,
      shininess: 27,
    }),
    tex,
    riverLight,
    uniforms,
    true,
  )
  for (const upper of [false, true]) {
    const shore = []
    const g = grid(560, 62, (u, v) => {
      const z = upper ? mix(-490, fallZ - 1.42, v) : mix(fallZ, 490, v)
      const d = (u * 2 - 1) * (width(z) + 6),
        x = river(z) + d
      const depth = (upper ? rise + 0.09 : 0.025) - meshHeight(p.ground, x, z)
      shore.push(d, depth)
      const shallow = ramp(2.2, 0.18, depth)
      const c = color(0x176266)
        .lerp(color(0x7cc4ae), shallow * 0.84)
        .lerp(color(0xe4f6fb), ramp(10, 4, z - fallZ) * (!upper ? 1 : 0))
      return [x, upper ? rise + 0.09 : 0.025, z, c]
    })
    g.setAttribute('shore', new T.Float32BufferAttribute(shore, 2))
    mesh(pools, g, surface, false)
  }
  const falls = textured(
    new T.MeshBasicMaterial({ vertexColors: true, side: T.DoubleSide }),
    tex,
    fallingWater,
    { riverTime: time, crestHeight: { value: rise } },
  )
  const waterfall = grid(48, 100, (u, v) => {
    const z = fallZ - 1.6 + 6.6 * v,
      off = (u * 2 - 1) * (width(fallZ) - 0.5) * (1 + 0.12 * v)
    const x = river(fallZ - 1.6) + off * (1 + v * 0.08) + v * 0.41 * p.noise(off * 0.4, v)
    const y = rise + 0.12 - (rise + 1.2) * v * v
    const trail = p.noise(off * 3, v * 4)
    return [
      x,
      y,
      z + v * trail * 0.99 + v * 2.7 * p.noise(off * 0.28, 42),
      color(0x92c1d0).lerp(color(0xffffff), 0.57 + 0.32 * trail),
    ]
  })
  mesh(scene, waterfall, falls, false)
  const rng = sequence(p.seed + 783)
  // Soft spray separates from the impact point and dissipates downriver.
  const spray = new T.ShaderMaterial({
    transparent: true,
    depthWrite: false,
    uniforms: { riverTime: time, grain: { value: tex } },
    vertexShader: `varying vec2 v; varying float age;uniform float riverTime;
    void main(){
      v=uv-.5;
      vec4 c=modelViewMatrix*instanceMatrix*vec4(0.,0.,0.,1.);
      age=fract(riverTime*.42+instanceMatrix[3].x*.751);
      c.xy+=v*vec2(1.6,.96)*instanceMatrix[0].x*(1.+age);
      c.y+=age*3.1;
      gl_Position=projectionMatrix*c;
    }`,
    fragmentShader: `varying vec2 v;varying float age;uniform sampler2D grain;
    void main(){
      float vapor=texture2D(grain,(v*5.+age)/256.).r;
      float opacity=max(0.,1.-4.*dot(v,v))*sin(age*3.14159)*(.1+vapor*.29);
      gl_FragColor=vec4(.76,.9,.98,opacity);
      #include <colorspace_fragment>
    }`,
  })
  const plumes = []
  for (let i = 0; i < 84; i++) {
    const r = 2 + rng() * 4
    plumes.push([
      river(fallZ) + (rng() * 2 - 1) * width(fallZ) * 0.86,
      rng() * 0.8,
      fallZ + 5 + rng() * 4,
      r,
      r,
      r,
      0,
      color(0xffffff),
    ])
  }
  instances(scene, new T.PlaneGeometry(1, 1), spray, plumes, false)
}

export function lighting(scene) {
  scene.background = color(0xc9dcea)
  scene.fog = new T.FogExp2(0xb7c9d6, 0.0052)
  const sky = new T.Mesh(
    new T.SphereGeometry(1100, 36, 22),
    new T.ShaderMaterial({
      side: T.BackSide,
      depthWrite: false,
      vertexShader: `varying vec3 dir;void main(){dir=position;gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);}`,
      fragmentShader: `varying vec3 dir;
 float hashCloud(vec2 p){return fract(sin(dot(mod(p,1024.),vec2(23.17,89.41)))*7342.82);}
 float cloud(vec2 p){
 vec2 a=floor(p);vec2 f=fract(p); f=f*f*(3.-2.*f);
 return mix(mix(hashCloud(a),hashCloud(a+vec2(1,0)),f.x),mix(hashCloud(a+vec2(0,1)),hashCloud(a+vec2(1,1)),f.x),f.y);
 }
 void main(){
 vec3 d=normalize(dir);float h=max(0.,d.y);
 vec3 s=mix(vec3(.57,.72,.81),vec3(.085,.29,.54),smoothstep(.03,.78,h));
 s+=pow(max(dot(d,normalize(vec3(-.75,.65,.14))),0.),14.)*vec3(.4,.33,.23);
 vec2 q=d.xz/max(.06,h)*1.8;
 float clouds=.56*cloud(q)+.26*cloud(q*2.7)+.13*cloud(q*6.4)+.05*cloud(q*18.);
 s=mix(s,vec3(.91,.93,.95),smoothstep(.48,.79,clouds)*smoothstep(.04,.25,h)*.82);
 gl_FragColor=vec4(s,1.);
 #include <colorspace_fragment>
 }`,
    }),
  )
  scene.add(sky)
  scene.add(new T.HemisphereLight(0xdcecff, 0x838794, 1.27))
  const sun = new T.DirectionalLight(0xfff0d7, 2.68)
  sun.position.set(-172, 176, 88)
  sun.castShadow = true
  sun.shadow.mapSize.set(2048, 2048)
  Object.assign(sun.shadow.camera, {
    left: -205,
    right: 205,
    bottom: -239,
    top: 239,
    near: 0.1,
    far: 545,
  })
  sun.shadow.normalBias = 0.116
  sun.shadow.radius = 1.65
  sun.shadow.bias = -0.00015
  sun.shadow.camera.updateProjectionMatrix()
  scene.add(sun)
}

// Broad leaves and low pockets of mist collect in the downstream shelter.
function woodland(scene, p, time, stream) {
  const rng = sequence(p.seed + 617),
    points = [],
    colors = [],
    plants = []
  for (let i = 0; i < 17; i++) {
    const a = (tau * i) / 17,
      h = 0.44 + rng() * 0.56,
      r = 0.28 + rng() * 0.57
    const tip = (t, w) => [
      r * t * Math.cos(a) - w * Math.sin(a),
      h * Math.sin(t * 2.35),
      r * t * Math.sin(a) + w * Math.cos(a),
    ]
    for (let j = 0; j < 4; j++) {
      const t = j / 4,
        v = t + 0.25
      const w = 0.083 * Math.sin(t * Math.PI),
        u = 0.083 * Math.sin(v * Math.PI)
      points.push(...tip(t, -w), ...tip(t, w), ...tip(v, -u), ...tip(t, w), ...tip(v, u), ...tip(v, -u))
      for (let k = 0; k < 6; k++) colors.push(0.085 + 0.17 * t, 0.23 + 0.24 * t, 0.045 + 0.09 * t)
    }
  }
  for (let i = 0; i < 5100; i++) {
    const z = 24 + rng() * 217,
      x = p.river(z) + (rng() < 0.5 ? -1 : 1) * (p.width(z) + rng() ** 1.8 * 55)
    const h = p.ground(x, z)
    if (
      p.reserved(x, z) ||
      h < 0.24 ||
      h > 29 ||
      p.trail(x, z) < 2.35 ||
      p.gaugeWeight(x, z) > 0.05 ||
      p.gradeWeight(x, z) > 0.04 ||
      Math.abs(p.ground(x + 1, z) - h) > 0.65 ||
      p.noise(x / 7, z / 7) < -0.19 ||
      rng() > p.moisture(x, z)
    )
      continue
    const scale = 0.43 + rng() ** 2 * 0.96
    plants.push([
      x,
      h - 0.15,
      z,
      scale,
      scale,
      scale,
      tau * rng(),
      color(0xffffff).multiplyScalar(0.47 + 0.57 * rng()),
    ])
  }
  instances(
    scene,
    geometry(points, colors),
    new T.MeshLambertMaterial({ vertexColors: true, side: T.DoubleSide }),
    plants,
    false,
    stream,
  )
  const haze = new T.ShaderMaterial({
    uniforms: { riverTime: time },
    transparent: true,
    depthWrite: false,
    side: T.DoubleSide,
    vertexShader: `varying vec2 v; varying float dist; uniform float riverTime;void main(){
 v=uv-.5; vec4 c=modelViewMatrix*vec4(0.,0.,0.,1.); dist=-c.z;
 c.xy+=v*vec2(65.,10.);c.x+=sin(modelMatrix[3].z*.18+riverTime*.22)*3.5;
 gl_Position=projectionMatrix*c;}`,
    fragmentShader: `varying vec2 v;varying float dist;
 void main(){float a=max(0.,1.-4.*dot(v,v));gl_FragColor=vec4(.71,.81,.81,.2*a*a*smoothstep(12.,40.,dist));}`,
  })
  const plane = new T.PlaneGeometry(65, 10)
  for (let i = 0; i < 20; i++) {
    const z = 78 + i * 8
    const m = new T.Mesh(plane, haze)
    m.position.set(p.river(z) + rng() * 28 - 14, 2 + rng() * 4, z)
    scene.add(m)
  }
}
