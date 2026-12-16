import * as T from 'three'
import { game, minus } from './layout.mjs'
export const tones = ['#77d1c1', '#82b5ed', '#edb376']
export const xyz = ([x, y, z]) => new T.Vector3(x, z, -y)

// Only source triangles are solid. Ghost volumes indicate a missing document.
export function outline(p) {
  const [x, y, z] = p.dims
  const box = new T.BoxGeometry(x, z, y)
  const mesh = new T.Mesh(
    box,
    new T.MeshStandardMaterial({
      color: tones[game(p) - 1],
      opacity: 0.075,
      transparent: true,
      depthWrite: false,
    }),
  )
  mesh.add(
    new T.LineSegments(
      new T.EdgesGeometry(box),
      new T.LineBasicMaterial({ color: tones[game(p) - 1], transparent: true, opacity: 0.65 }),
    ),
  )
  return mesh
}

// A guide between surfaces is a proposed connection, never fabricated architecture.
export function connector(link) {
  const { start, end, width: w } = link
  const length = Math.hypot(...minus(end, start))
  const geom = new T.PlaneGeometry(length, w)
  geom.rotateX(-Math.PI / 2)
  const m = new T.Mesh(
    geom,
    new T.MeshBasicMaterial({
      color: 0xf8b362,
      side: T.DoubleSide,
      transparent: true,
      opacity: 0.21,
      depthWrite: false,
    }),
  )
  const border = new T.LineSegments(
    new T.EdgesGeometry(geom),
    new T.LineDashedMaterial({ color: 0xffbc62, dashSize: 0.14, gapSize: 0.1 }),
  )
  border.computeLineDistances()
  m.add(border)
  m.position.copy(xyz(start).lerp(xyz(end), 0.5))
  m.rotation.y = Math.atan2(end[1] - start[1], end[0] - start[0])
  return m
}

// Validate each user's Studio geometry.read document against the selection and bounds.
// The document contains material indices but no UVs, bitmaps or baked lighting.
export function linkedGeometry(doc, p, seals = []) {
  if (doc.target !== p.target) throw Error('Wrong cluster')
  const positions = new Map(doc.verts.map((v) => [v.id, v.position]))
  const vertices = [],
    colors = [],
    faceIds = [],
    materialIds = [],
    ids = new Set()
  const tone = new T.Color(tones[game(p) - 1])
  for (const face of doc.faces) {
    if (!p.ranges.some(([a, z]) => a <= face.id && face.id <= z)) continue
    if (ids.has(face.id)) throw Error('Repeated face ID')
    ids.add(face.id)
    const points = face.verts.map((i) => minus(positions.get(i), p.center))
    if (
      points.length < 3 ||
      points.some(
        (v) =>
          v.length !== 3 || v.some((x, i) => !Number.isFinite(x) || Math.abs(x) > p.dims[i] / 2 + 0.002),
      )
    )
      throw Error('Incompatible geometry')
    const color = new T.Color(0xc3cdd5)
      .lerp(tone, 0.43)
      .multiplyScalar([0.85, 0.54, 0.73, 1, 0.41, 0.69][face.material % 6] ?? 0.75)
    for (let i = 2; i < points.length; i++) {
      faceIds.push(face.id)
      materialIds.push(face.material)
      for (const [x, y, z] of [points[0], points[i - 1], points[i]]) {
        vertices.push(x, z, -y)
        colors.push(color.r, color.g, color.b)
      }
    }
  }
  if (ids.size !== p.ranges.reduce((s, [a, z]) => s + z - a + 1, 0)) throw Error('Selection incomplete')
  // Covers are preview-only. A cap uses a verified boundary of the linked
  // document and never modifies a face, a selection or an exported recipe.
  for (const cut of seals) {
    if (!cut || cut.depth > 0.02) continue
    const contour = cut.line.map(([x, y]) => new T.Vector2(x, y))
    const triangles = T.ShapeUtils.triangulateShape(contour, [])
    if (triangles.length !== contour.length - 2) continue
    for (const tri of triangles)
      for (const i of tri) {
        const [x, y, z] = cut.ring[i]
        vertices.push(x, z, -y)
        colors.push(0.085, 0.136, 0.173)
      }
  }
  const g = new T.BufferGeometry()
  g.setAttribute('position', new T.Float32BufferAttribute(vertices, 3))
  g.setAttribute('color', new T.Float32BufferAttribute(colors, 3))
  g.computeVertexNormals()
  const mesh = new T.Mesh(
    g,
    new T.MeshStandardMaterial({
      vertexColors: true,
      side: T.DoubleSide,
      roughness: 0.83,
      metalness: 0.1,
      flatShading: true,
      polygonOffset: true,
      polygonOffsetFactor: 1,
      polygonOffsetUnits: 1,
    }),
  )
  mesh.userData.sourceFaces = faceIds
  mesh.userData.materialSlots = materialIds
  mesh.castShadow = true
  mesh.receiveShadow = true
  mesh.add(
    new T.LineSegments(
      new T.EdgesGeometry(g, 28),
      new T.LineBasicMaterial({ color: 0x172b3b, transparent: true, opacity: 0.36 }),
    ),
  )
  return mesh
}
