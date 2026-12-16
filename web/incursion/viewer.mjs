import { unusedDoors } from './assembly.mjs'
import * as T from 'three'
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js'
import { outline, connector, linkedGeometry, xyz, tones } from './architecture.mjs'
import { contactShading } from './contact.mjs'
import { game } from './layout.mjs'
const $ = (id) => document.getElementById(id)
const dispose = (object) =>
  object.traverse((o) => {
    o.geometry?.dispose()
    o.material?.dispose()
  })
const point = (x, y) => new T.Vector2(x, y)
export function makeViewer(inspect) {
  const host = $('viewport'),
    scene = new T.Scene(),
    camera = new T.OrthographicCamera(-1, 1, 1, -1, 0.01, 1500)
  const renderer = new T.WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: true })
  renderer.setPixelRatio(Math.min(2, window.devicePixelRatio))
  renderer.localClippingEnabled = true
  const contact = contactShading(renderer, camera)
  renderer.shadowMap.enabled = true
  renderer.shadowMap.type = T.PCFShadowMap
  host.append(renderer.domElement)
  const control = new OrbitControls(camera, renderer.domElement)
  control.maxPolarAngle = Math.PI * 0.49
  control.minZoom = 0.35
  control.maxZoom = 12
  const world = new T.Group()
  scene.add(world)
  const sky = new T.HemisphereLight(0xe4f3ff, 0x8996a9, 1.58)
  const sun = new T.DirectionalLight(0xfff1de, 2.38)
  sun.castShadow = true
  sun.shadow.mapSize.set(2048, 2048)
  sun.shadow.bias = -0.0012
  sun.shadow.normalBias = 0.015
  const fill = new T.DirectionalLight(0xaccdff, 0.78)
  fill.position.set(-11, 7, -17)
  scene.add(sky, sun, sun.target, fill)
  const plane = new T.Mesh(new T.PlaneGeometry(800, 800), new T.ShadowMaterial({ opacity: 0.39 }))
  plane.rotation.x = -Math.PI / 2
  plane.receiveShadow = true
  scene.add(plane)
  const grid = new T.GridHelper(400, 200, 0x88bbc6, 0x7d9bac)
  grid.material.opacity = 0.13
  grid.material.transparent = true
  grid.material.depthWrite = false
  scene.add(grid)
  let meshes = [],
    layout,
    view = 'orbit',
    selection = -1,
    solo = false,
    labels = false,
    pins = [],
    active = [],
    box = new T.Box3()
  let W = 1,
    H = 1,
    ready = false,
    scheduled = false,
    orbitDir = new T.Vector3(0.8, 1.48, 1.3).normalize()
  function render() {
    scheduled = false
    if (!ready) return
    contact.capture(world, side, planes)
    renderer.render(scene, camera)
    const occupied = []
    for (const [i, pin] of pins.entries()) {
      const mesh = meshes[i]
      if (!mesh.visible || !labels) {
        pin.hidden = true
        continue
      }
      const anchor = mesh.userData.pin.clone().project(camera)
      const x = ((1 + anchor.x) * W) / 2,
        y = ((1 - anchor.y) * H) / 2 - 12
      const blocked = occupied.some(([u, v]) => Math.abs(x - u) < 32 && Math.abs(y - v) < 26)
      pin.hidden = x < 15 || x > W - 15 || y < 28 || y > H - 30 || (blocked && selection !== i)
      pin.style.left = x + 'px'
      pin.style.top = y + 'px'
      if (!pin.hidden) occupied.push([x, y])
    }
  }
  function request() {
    if (!scheduled) {
      scheduled = true
      requestAnimationFrame(render)
    }
  }
  control.addEventListener('change', request)
  function frame() {
    if (!meshes.length) return
    box.makeEmpty()
    for (const m of meshes) if (m.visible) box.expandByObject(m)
    const center = box.getCenter(new T.Vector3()),
      radius = Math.max(2, box.getSize(new T.Vector3()).length())
    camera.zoom = 1
    control.target.copy(center)
    camera.position
      .copy(center)
      .addScaledVector(
        view === 'plan' ? new T.Vector3(0, 1, 0.0001) : orbitDir,
        Math.max(100, radius * 1.6),
      )
    camera.lookAt(center)
    camera.updateMatrixWorld()
    control.enableRotate = view === 'orbit'
    const screen = new T.Box3()
    for (const mesh of meshes)
      if (mesh.visible) {
        const verts = mesh.geometry.attributes.position
        const matrix = new T.Matrix4().multiplyMatrices(camera.matrixWorldInverse, mesh.matrixWorld)
        const p = new T.Vector3()
        for (let i = 0; i < verts.count; i++)
          screen.expandByPoint(p.fromBufferAttribute(verts, i).applyMatrix4(matrix))
      }
    const span = screen.getSize(new T.Vector3()),
      mid = screen.getCenter(new T.Vector3())
    const sidebar = solo && W >= 650 ? 250 : 0
    const scale = Math.max(
      span.x / ((W - sidebar) * 0.83),
      span.y / Math.max(75, H - (W < 650 ? 131 : 158)),
    )
    mid.x += (sidebar * scale) / 2
    const w = (W * scale) / 2,
      h = (H * scale) / 2
    camera.left = -w + mid.x
    camera.right = w + mid.x
    camera.top = h + mid.y + scale * 12
    camera.bottom = -h + mid.y + scale * 12
    camera.far = Math.max(1500, radius * 4)
    camera.updateProjectionMatrix()
    plane.position.set(center.x, box.min.y - 0.05, center.z)
    grid.position.set(center.x, box.min.y - 0.04, center.z)
    sun.target.position.copy(center)
    sun.position.copy(center).addScaledVector(new T.Vector3(-0.6, 1, 0.45), radius * 1.8)
    const cam = sun.shadow.camera
    Object.assign(cam, {
      left: -radius * 0.7,
      right: radius * 0.7,
      top: radius * 0.7,
      bottom: -radius * 0.7,
      near: 0.01,
      far: radius * 5,
    })
    cam.updateProjectionMatrix()
    control.update()
    request()
  }
  function resize() {
    W = Math.max(1, host.clientWidth)
    H = Math.max(1, host.clientHeight)
    renderer.setSize(W, H, false)
    frame()
  }
  new ResizeObserver(resize).observe(host)
  resize()
  function select(i, isolated = false) {
    const changed = solo !== isolated
    selection = i
    solo = isolated
    meshes.forEach((m, k) => {
      m.visible = !solo || k === i
      m.material.emissive.set(i === k && !solo ? 0x113335 : 0)
      pins[k].classList.toggle('chosen', k === i)
    })
    for (const bridge of active) bridge.visible = !solo
    if (changed || solo) frame()
    request()
  }
  let cutaway = true,
    planes = null,
    side = T.FrontSide
  function setCutaway(on) {
    cutaway = on
    // Slice level rooms above their thresholds. Keep the full walking
    // surface of outdoor spans and multi-level arrangements visible.
    const floors = layout.links.filter((e) => !e.surface).map((e) => e.start[2])
    const level =
      on &&
      layout.fitted &&
      floors.length &&
      Math.max(...floors) - Math.min(...floors) < 0.85 &&
      layout.room.every((n) => n.at[2] - n.part.dims[2] / 2 > Math.min(...floors) - 0.5)
    planes = level ? [new T.Plane(new T.Vector3(0, -1, 0), Math.max(...floors) + 0.69)] : null
    side = on && !level ? T.FrontSide : T.DoubleSide
    for (const m of meshes) {
      if (!m.userData.source) continue
      m.material.side = side
      m.material.clippingPlanes = planes
      m.material.clipShadows = true
      m.material.needsUpdate = true
      m.receiveShadow = false
      m.children[0].visible = !on
    }
    request()
  }
  function show(data, links, profiles) {
    dispose(world)
    world.clear()
    meshes = []
    active = []
    pins = []
    layout = data
    $('markers').replaceChildren()
    layout.room.forEach((node, i) => {
      const m = links.has(node.part.key)
        ? linkedGeometry(
            links.get(node.part.key),
            node.part,
            profiles && data.fitted
              ? unusedDoors(node).map((i) => profiles.get(node.part.key)?.[i])
              : [],
          )
        : outline(node.part)
      m.userData.source = links.has(node.part.key)
      if (m.userData.source) contact.shade(m.material)
      m.position.copy(xyz(node.at))
      m.rotation.y = node.yaw
      m.userData.id = i
      world.add(m)
      meshes.push(m)
      const bounds = new T.Box3().setFromObject(m),
        top = bounds.getCenter(new T.Vector3())
      top.y = bounds.max.y
      m.userData.pin = top
      const pin = document.createElement('button')
      pin.className = 'pin'
      pin.textContent = String(i + 1).padStart(2, '0')
      pin.setAttribute('aria-label', 'Inspect section ' + (i + 1))
      pin.style.setProperty('--tone', tones[game(node.part) - 1])
      pin.onclick = () => inspect(i)
      $('markers').append(pin)
      pins.push(pin)
    })
    if (!layout.checked && !layout.fitted)
      for (const e of layout.links) {
        const m = connector(e)
        world.add(m)
        active.push(m)
      }
    ready = true
    setCutaway(cutaway)
    select(-1)
    frame()
  }
  // Render the actual displayed meshes into the assembly rail. Reuse this WebGL
  // context and copy the small viewport before the next full-scene render.
  const preview = new T.Scene(),
    eye = new T.OrthographicCamera(-1, 1, 1, -1, 0.01, 200)
  const key = sun.clone()
  key.castShadow = false
  key.position.set(-4, 8, 2)
  preview.add(sky.clone(), key, fill.clone())
  function roomThumbnail(part, doc) {
    const source = doc ? linkedGeometry(doc, part) : outline(part)
    source.userData.source = !!doc
    if (doc) source.children[0].visible = false
    try {
      return thumbnail(null, source)
    } finally {
      dispose(source)
      request()
    }
  }
  function thumbnail(index, sourceMesh = meshes[index]) {
    const obj = sourceMesh.clone()
    obj.material = obj.material.clone()
    obj.material.clippingPlanes = null
    if (cutaway && obj.userData.source) obj.material.side = T.FrontSide
    obj.position.set(0, 0, 0)
    obj.rotation.set(0, 0, 0)
    obj.visible = true
    preview.add(obj)
    const center = new T.Box3().setFromObject(obj).getCenter(new T.Vector3())
    eye.position.copy(center).add(new T.Vector3(36, 38, 47))
    eye.lookAt(center)
    eye.updateMatrixWorld()
    const extent = new T.Box3(),
      point = new T.Vector3(),
      v = obj.geometry.attributes.position
    for (let i = 0; i < v.count; i++)
      extent.expandByPoint(point.fromBufferAttribute(v, i).applyMatrix4(eye.matrixWorldInverse))
    const mid = extent.getCenter(point),
      dim = extent.getSize(new T.Vector3())
    const h = Math.max(dim.x / 4, dim.y / 2) * 1.06
    Object.assign(eye, { left: mid.x - 2 * h, right: mid.x + 2 * h, top: mid.y + h, bottom: mid.y - h })
    eye.updateProjectionMatrix()
    const canvas = document.createElement('canvas'),
      source = renderer.domElement
    canvas.width = 192
    canvas.height = 96
    const unit = Math.min(96, W / 2, H),
      size = Math.round(unit * renderer.getPixelRatio())
    renderer.setViewport(0, 0, unit * 2, unit)
    renderer.setScissor(0, 0, unit * 2, unit)
    renderer.setScissorTest(true)
    renderer.render(preview, eye)
    canvas.getContext('2d').drawImage(source, 0, source.height - size, 2 * size, size, 0, 0, 192, 96)
    renderer.setScissorTest(false)
    renderer.setViewport(0, 0, W, H)
    preview.remove(obj)
    obj.material.dispose()
    return canvas
  }
  let down
  const ray = new T.Raycaster()
  renderer.domElement.addEventListener('pointerdown', (e) => (down = point(e.clientX, e.clientY)))
  renderer.domElement.addEventListener('pointerup', (e) => {
    if (!down || e.button !== 0 || down.distanceTo(point(e.clientX, e.clientY)) > 5) return
    const r = host.getBoundingClientRect()
    ray.setFromCamera(
      point(((e.clientX - r.left) / W) * 2 - 1, 1 - ((e.clientY - r.top) / H) * 2),
      camera,
    )
    if (host.inert) return
    const hit = ray
      .intersectObjects(
        meshes.filter((m) => m.visible),
        false,
      )
      .find((h) => !planes || !h.object.userData.source || planes[0].distanceToPoint(h.point) >= 0)
    inspect(hit?.object.userData.id ?? -1)
  })
  return {
    show,
    select,
    frame,
    setCutaway,
    thumbnail,
    roomThumbnail,
    labels(on) {
      labels = on
      request()
    },
    setView(v) {
      if (view === 'orbit') orbitDir = camera.position.clone().sub(control.target).normalize()
      view = v
      frame()
    },
    snapshot() {
      render()
      const canvas = document.createElement('canvas'),
        source = renderer.domElement
      canvas.width = source.width
      canvas.height = source.height
      const ctx = canvas.getContext('2d')
      ctx.fillStyle = '#182835'
      ctx.fillRect(0, 0, canvas.width, canvas.height)
      ctx.drawImage(source, 0, 0)
      return canvas.toDataURL('image/png')
    },
  }
}
