import { gaugeStation } from './gauge.mjs'
import { surfaces } from './surfaces.mjs'
import * as T from 'three'
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js'
import { extent, meshHeight, valleyPlan, canWalk, clamp, actionAt } from './valley-plan.mjs'
import { landscape, lighting } from './landscape.mjs'
import { buildStation } from './station.mjs'

const $ = (id) => document.getElementById(id)
const all = (q) => document.querySelectorAll(q)
const hints = {
  orbit: 'Drag to orbit · Scroll to zoom · Right-drag to pan',
  fly: 'Drag to look · WASD to fly · Q / E down and up · Shift for speed',
  walk: 'Drag to look · WASD to walk · Shift to run · E to interact',
}

export function mountValley(startLab, getDocument) {
  let started = false,
    world
  function show(lab) {
    for (const id of ['valley', 'worldNav']) $(id).hidden = lab
    for (const id of ['lab', 'labNav']) $(id).hidden = !lab
    $('toLab').classList.toggle('active', lab)
    $('toWorld').classList.toggle('active', !lab)
    document.title = lab ? 'Incursion · Facility lab' : 'Incursion · Alpine valley'
    if (lab && !started) {
      started = true
      startLab()
    }
    if (!lab && !world) world = explorer(getDocument)
    world?.display(!lab)
  }
  $('toLab').onclick = () => show(true)
  $('toWorld').onclick = () => show(false)
  show(location.hash === '#lab')
}

function explorer(getDocument) {
  const renderer = new T.WebGLRenderer({ antialias: true, preserveDrawingBuffer: true })
  renderer.setPixelRatio(Math.min(1.6, devicePixelRatio))
  renderer.shadowMap.enabled = true
  renderer.shadowMap.autoUpdate = false
  renderer.shadowMap.type = T.PCFShadowMap
  const canvas = renderer.domElement,
    host = $('land')
  canvas.tabIndex = 0
  canvas.setAttribute('aria-label', 'Explore the generated valley')
  host.append(canvas)
  const scene = new T.Scene(),
    camera = new T.PerspectiveCamera(54, 1, 0.08, 1700)
  camera.rotation.order = 'YXZ'
  lighting(scene)
  const orbit = new OrbitControls(camera, canvas)
  orbit.maxPolarAngle = Math.PI * 0.495
  orbit.minDistance = 5
  orbit.maxDistance = 245
  const keys = new Set()
  let plan,
    terrain,
    tex,
    mode,
    drag,
    progress,
    updatePower,
    last,
    frame,
    active = false
  const render = () => {
    if (active) renderer.render(scene, camera)
  }
  const materials = surfaces(render)
  let attachDeck
  async function refreshSource() {
    const current = plan
    const doc = await getDocument(current.gauge.key)
    if (current !== plan || !attachDeck.attach(doc)) return
    materials.metal(terrain)
    $('deckSource').textContent = doc
      ? 'Gauge · Infinity ' + (plan.gauge.long ? '09' : '07') + ' linked'
      : 'Gauge · Generated walkway'
    renderer.shadowMap.needsUpdate = true
    render()
  }
  orbit.addEventListener('change', render)
  function resize() {
    if (!active || !host.clientHeight) return
    camera.aspect = host.clientWidth / host.clientHeight
    camera.updateProjectionMatrix()
    renderer.setSize(host.clientWidth, host.clientHeight, false)
    render()
  }
  new ResizeObserver(resize).observe(host)
  function controls() {
    const prompt = mode === 'walk' && actionAt(plan, progress, camera.position.x, camera.position.z)
    $('activate').hidden = !prompt
    $('activate').textContent = prompt ? 'E · ' + prompt : ''
    $('objective').textContent = [
      'Start the turbines at the intake, then link the opposite bank.',
      'Power is on. Cross the deck and link the relay.',
      'Relay online. Both banks have power. The flow gauge downstream is lit.',
    ][progress]
  }
  function activate() {
    if (mode !== 'walk' || !actionAt(plan, progress, camera.position.x, camera.position.z)) return
    updatePower(++progress)
    attachDeck.power(progress === 2)
    controls()
    render()
  }
  $('activate').onclick = activate
  function choose(next, sight) {
    const old = mode
    mode = next
    keys.clear()
    drag = null
    orbit.enabled = mode === 'orbit'
    const { x, z, grade: y } = plan.site
    const pos = camera.position
    if (mode === 'orbit') {
      orbit.target.set(x - 4, y + 6, z)
      pos.set(x - 32, y + 21, z + 76)
      if (host.clientWidth / host.clientHeight < 1.25)
        pos.z += Math.min(126, (71 * host.clientHeight) / host.clientWidth - 50)
      orbit.update()
    } else if (sight === 'gauge') {
      const g = plan.gauge
      pos.set(g.x - g.side * (g.span - 3), g.grade + 1.72, g.z)
      camera.lookAt(g.x + g.side * g.span, g.grade + 2.25, g.z)
    } else if (sight === 'grove') {
      const g = plan.gauge
      pos.set(plan.river(g.z + 57) - g.side * 10, 13, g.z + 57)
      camera.lookAt(g.x + g.side * 10, g.grade + 1, g.z)
    } else if (sight === 'basin') {
      const z = plan.fallZ - 49
      pos.set(plan.river(z) - 16, plan.rise + 13, z)
      camera.lookAt(plan.river(z - 58), plan.rise + 6, z - 58)
    } else if (sight === 'deck') {
      pos.set(x + plan.site.relaySide * 5, y + 1.84, z + 1.92)
      camera.lookAt(x - plan.site.relaySide * 9, y + 3, z - 8)
    } else if (sight === 'below') {
      pos.set(plan.river(z + 16), 1.45, z + 16)
      camera.lookAt(x + 5, y - 2, z)
    } else if (sight === 'falls') {
      const dz = Math.min(z - plan.fallZ - 9, Math.max(28, plan.rise * 1.25))
      pos.set(plan.river(plan.fallZ + dz) - 3, plan.rise * 0.43, plan.fallZ + dz)
      camera.lookAt(plan.river(plan.fallZ), plan.rise * 0.51, plan.fallZ)
    } else if (mode === 'walk') {
      const station = plan.stations[sight === 'relay' ? 1 : 0]
      if (
        !sight &&
        old === 'fly' &&
        Math.max(Math.abs(pos.x), Math.abs(pos.z)) <= extent &&
        plan.floor(pos.x, pos.z) > 0.15 &&
        canWalk(plan, pos.x, pos.z, plan.floor(pos.x, pos.z))
      ) {
        pos.y = plan.floor(pos.x, pos.z) + 1.72
      } else {
        pos.set(station.x + station.side * 1.12, y + 1.84, z + 0.39)
        camera.lookAt(station.x, y + 1.48, station.consoleZ)
      }
    } else if (old === 'orbit') {
      camera.lookAt(x, y, z)
    }
    for (const b of all('[data-camera]')) b.classList.toggle('active', mode === b.dataset.camera)
    for (const b of all('[data-sight]')) b.classList.toggle('active', sight === b.dataset.sight)
    $('cameraHint').textContent = hints[mode]
    $('touchPad').hidden = mode === 'orbit'
    controls()
    render()
    canvas.focus({ preventScroll: true })
  }
  function regenerate() {
    const seed = $('terrainSeed').valueAsNumber
    if (!$('terrainForm').reportValidity()) return
    if (terrain) {
      scene.remove(terrain)
      terrain.traverse((o) => {
        o.geometry?.dispose()
        o.material?.dispose()
        if (o.isInstancedMesh) o.dispose()
      })
      tex.dispose()
    }
    plan = valleyPlan({ seed, relief: +$('relief').value, forest: +$('forest').value })
    terrain = new T.Group()
    scene.add(terrain)
    tex = landscape(terrain, plan, materials)
    updatePower = buildStation(terrain, plan)
    attachDeck = gaugeStation(terrain, plan)
    materials.metal(terrain)
    $('deckSource').textContent = 'Gauge · Generated walkway'
    if (active) refreshSource()
    progress = 0
    updatePower(0)
    renderer.shadowMap.needsUpdate = true
    $('crossing').textContent =
      plan.site.span * 2 +
      (plan.site.truss ? ' m truss' : ' m span') +
      ' · ' +
      Math.round(plan.rise) +
      ' m falls'
    choose('orbit', 'overview')
  }
  for (const b of all('[data-camera]')) b.onclick = () => choose(b.dataset.camera)
  for (const b of all('[data-sight]'))
    b.onclick = () => {
      const s = b.dataset.sight
      choose(
        s === 'overview'
          ? 'orbit'
          : s === 'intake' || s === 'relay' || s === 'deck' || s === 'gauge'
            ? 'walk'
            : 'fly',
        s,
      )
    }
  function move(time) {
    frame = null
    if (!active || mode === 'orbit' || !keys.size) return
    const dt = clamp((time - last) / 1000, 0, 0.09)
    last = time
    const fly = mode === 'fly',
      distance = (fly ? 16 : 4.7) * (keys.has('ShiftLeft') ? 2.45 : 1) * dt
    const axis = (a, b) => Number(keys.has(a)) - Number(keys.has(b))
    const dir = new T.Vector3(axis('KeyD', 'KeyA'), 0, axis('KeyS', 'KeyW'))
    if (fly) {
      dir.applyQuaternion(camera.quaternion)
      dir.y += axis('KeyE', 'KeyQ')
    } else dir.applyAxisAngle(new T.Vector3(0, 1, 0), camera.rotation.y)
    dir.normalize().multiplyScalar(distance)
    const v = camera.position
    if (fly) {
      v.add(dir)
      v.x = clamp(v.x, -extent, extent)
      v.z = clamp(v.z, -extent, extent)
      v.y = clamp(v.y, Math.max(0.35, meshHeight(plan.ground, v.x, v.z) + 0.45), 320)
    } else {
      const steps = Math.max(1, Math.ceil(distance / 0.16))
      for (let i = 0; i < steps; i++) {
        for (const ax of ['x', 'z']) {
          const next = v.clone()
          next[ax] += dir[ax] / steps
          if (
            Math.max(Math.abs(next.x), Math.abs(next.z)) <= extent &&
            canWalk(plan, next.x, next.z, v.y - 1.72)
          ) {
            v[ax] = next[ax]
            v.y = plan.floor(v.x, v.z) + 1.72
          }
        }
      }
      controls()
    }
    render()
    frame = requestAnimationFrame(move)
  }
  function press(k) {
    keys.add(k)
    if (!frame) {
      last = performance.now()
      frame = requestAnimationFrame(move)
    }
  }
  window.addEventListener('keydown', (e) => {
    if (
      $('surfaceDialog').open ||
      !active ||
      mode === 'orbit' ||
      e.target.tagName === 'INPUT' ||
      e.metaKey ||
      e.altKey ||
      e.ctrlKey
    )
      return
    if (e.code === 'KeyE' && mode === 'walk') {
      if (!e.repeat) activate()
      return
    }
    if (['KeyW', 'KeyS', 'KeyA', 'KeyD', 'KeyQ', 'KeyE', 'ShiftLeft'].includes(e.code)) press(e.code)
  })
  window.addEventListener('keyup', (e) => keys.delete(e.code))
  window.addEventListener('blur', () => keys.clear())
  for (const b of all('[data-key]')) {
    b.onpointerdown = (e) => {
      b.setPointerCapture(e.pointerId)
      press(b.dataset.key)
    }
    b.onlostpointercapture = () => keys.delete(b.dataset.key)
  }
  canvas.addEventListener('pointerdown', (e) => {
    if (mode === 'orbit') return
    canvas.setPointerCapture(e.pointerId)
    drag = e
  })
  canvas.addEventListener('lostpointercapture', () => (drag = null))
  canvas.addEventListener('pointermove', (e) => {
    if (!drag || mode === 'orbit') return
    camera.rotation.y -= (e.clientX - drag.clientX) * 0.004
    camera.rotation.x = clamp(camera.rotation.x - (e.clientY - drag.clientY) * 0.004, -1.52, 1.52)
    drag = e
    render()
  })
  $('terrainForm').onsubmit = (e) => {
    e.preventDefault()
    regenerate()
  }
  $('newValley').onclick = () => {
    $('terrainSeed').value = crypto.getRandomValues(new Uint32Array(1))[0]
    regenerate()
  }
  for (const id of ['forest', 'relief']) {
    const el = $(id)
    el.oninput = () => {
      $(id + 'Value').value = el.value + '%'
      el.style.setProperty('--pct', ((el.value - el.min) / (el.max - el.min)) * 100 + '%')
    }
    el.oninput()
    el.onchange = regenerate
  }
  $('foldWorld').onclick = () => {
    const hide = ($('surveyBody').hidden = !$('surveyBody').hidden)
    $('foldWorld').setAttribute('aria-expanded', String(!hide))
    $('foldWorld').textContent = hide ? 'Show' : 'Hide'
  }
  const narrow = matchMedia('(max-width: 740px)')
  function adapt() {
    if (narrow.matches !== $('surveyBody').hidden) $('foldWorld').click()
    if (active && mode === 'orbit') choose('orbit', 'overview')
  }
  narrow.addEventListener('change', adapt)
  adapt()
  $('worldShot').onclick = () => {
    render()
    const a = document.createElement('a')
    a.download = 'valley-' + plan.seed + '.png'
    a.href = canvas.toDataURL()
    a.click()
  }
  resize()
  regenerate()
  return {
    display(on) {
      active = on
      keys.clear()
      if (on) {
        resize()
        refreshSource()
      }
    },
  }
}
