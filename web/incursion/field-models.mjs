import * as T from 'three'
import { byKey } from './layout.mjs'
import { linkedGeometry } from './architecture.mjs'
import { scale, describe, installations } from './valley-bsp.mjs'

// A horizontal section of the actual room triangles, in metres. The three
// slices cover legs, shoulders and jumping headroom. Thin door jambs survive
// even when their projected floor area is zero.
function section(points, y) {
  const hits = []
  for (let i = 0; i < 3; i++) {
    const a = points[i],
      b = points[(i + 1) % 3]
    if (a.y > y === b.y > y) continue
    hits.push(a.clone().lerp(b, (y - a.y) / (b.y - a.y)))
  }
  return hits
}
function walls(mesh, floor) {
  mesh.updateMatrixWorld()
  const pos = mesh.geometry.attributes.position
  const barriers = []
  for (let i = 0; i < pos.count; i += 3) {
    const points = [0, 1, 2].map((n) =>
      new T.Vector3().fromBufferAttribute(pos, i + n).applyMatrix4(mesh.matrixWorld),
    )
    for (const [sample, low, high] of [
      [0.33, 0, 0.81],
      [1.44, 0.81, 2.1],
      [2.5, 2.1, 2.97],
    ]) {
      const [a, b] = section(points, floor + sample)
      if (!a || a.distanceToSquared(b) < 1e-10) continue
      const dx = b.x - a.x,
        dz = b.z - a.z
      barriers.push({
        x: (a.x + b.x) / 2,
        z: (a.z + b.z) / 2,
        hx: Math.abs(dx) / 2,
        hz: Math.abs(dz) / 2,
        bottom: floor + low,
        top: floor + high,
        edge: [a.x, a.z, dx, dz],
      })
    }
  }
  return barriers
}
export function disposeWorld(group, resources = new Set()) {
  group.traverse((o) => {
    if (o.geometry) resources.add(o.geometry)
    for (const mat of Array.isArray(o.material) ? o.material : [o.material]) if (mat) resources.add(mat)
    if (o.isInstancedMesh) o.dispose()
  })
  for (const r of resources) r.dispose()
}
export function buildLinked(scene, plan, docs) {
  const sites = installations(plan, docs)
  for (const [id, nodes] of sites) {
    const group = new T.Group()
    const barriers = []
    for (const n of nodes) {
      const mesh = linkedGeometry(docs.get(n.key), byKey.get(n.key))
      mesh.children[0].visible = false
      mesh.position.set(...n.at)
      mesh.scale.setScalar(scale)
      mesh.rotation.y = n.yaw
      mesh.material.color.setHex(0xc0caca)
      mesh.userData.origin = describe(n.key)
      group.add(mesh)
      barriers.push(...walls(mesh, n.floor))
    }
    const site = plan.places.find((p) => p.id === id)
    // A through route needs a continuous 1.2 m wide lane from door to door.
    // Reject an entire pair if a wall crosses this lane, never just one half.
    if (barriers.some((o) => o.bottom < nodes[0].floor + 1.86 && Math.abs(o.z - site.z) < o.hz + 0.6)) {
      disposeWorld(group)
      sites.delete(id)
      continue
    }
    scene.add(group)
    plan.obstacles.push(...barriers)
    const light = new T.PointLight(0xbde9ff, 36, 11)
    light.position.set(site.x, site.y + 3.1, site.z)
    group.add(light)
  }
  return sites
}
