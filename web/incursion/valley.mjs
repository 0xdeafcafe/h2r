import { createInspector } from './inspect.mjs'
import { createScenery } from './scenery.mjs'
import { buildLinked, disposeWorld } from './field-models.mjs'
import { sourceKeys } from './valley-bsp.mjs'
import { structureList } from './survey.mjs'
import { createAtlas } from './atlas.mjs'
import { buildSites } from './sites.mjs'
import { localTask } from './network.mjs'
import { walker } from './walker.mjs'
import { gaugeStation } from './gauge.mjs'
import { surfaces } from './surfaces.mjs'
import * as T from 'three'
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js'
import { extent, meshHeight, valleyPlan, clamp } from './valley-plan.mjs'
import { landscape, lighting } from './landscape.mjs'
import { buildStation } from './station.mjs'

const $ = (id) => document.getElementById(id)
const all = (q) => document.querySelectorAll(q)
const hints = {
  orbit: 'Drag to orbit · Scroll to zoom · Right-drag to pan',
  fly: 'Drag to look · WASD to fly · Q / E down and up · Shift for speed',
  walk: 'Drag to look · WASD · Shift to run · Space to jump · E to interact · M for map',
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
  const completed = new Set()
  let player,
    changeSite,
    notice = '',
    noticeSite = '',
    motion = !matchMedia('(prefers-reduced-motion: reduce)').matches,
    elapsed = 0,
    previous = 0
  const modal = () => document.querySelector('dialog[open]')
  const render = () => {
    if (!active || !tex) return
    dirty = false
    if (tex.stream.update(camera.position)) renderer.shadowMap.needsUpdate = true
    tex.tick(elapsed)
    tex.reflect(renderer, scene, camera)
    renderer.render(scene, camera)
  }
  let dirty = false
  function invalidate() {
    dirty = true
  }
  function animate(now) {
    if (active && motion && !document.hidden && !modal() && now - previous >= 48) {
      elapsed += Math.min(0.1, (now - previous) * 0.001)
      previous = now
      dirty = true
    }
    if (dirty && !frame && active && !document.hidden) {
      dirty = false
      render()
    }
    requestAnimationFrame(animate)
  }
  function motionLabel() {
    $('motion').textContent = motion ? 'Pause water' : 'Animate water'
    $('motion').setAttribute('aria-pressed', String(motion))
  }
  motionLabel()
  $('motion').onclick = () => {
    motion = !motion
    motionLabel()
  }
  requestAnimationFrame(animate)
  const atlas = createAtlas((id) => choose('walk', id))
  function map() {
    if (!active || modal()) return
    keys.clear()
    drag = null
    if (document.pointerLockElement === canvas) document.exitPointerLock()
    atlas.open(plan, camera, progress, completed)
  }
  $('map').onclick = map
  const materials = surfaces(invalidate)
  const resetInspector = createInspector({ canvas, camera, scene, active: () => active })
  const scenery = createScenery(() => buildWorld(false))
  const listSites = structureList((id) => choose('walk', id), refreshSource)
  let attachDeck,
    structures,
    baseObstacles,
    docs = new Map(),
    request = 0
  async function refreshSource() {
    const token = ++request,
      current = plan
    const pairs = $('useLinked').checked
      ? await Promise.all(sourceKeys(current).map(async (key) => [key, await getDocument(key)]))
      : []
    if (token !== request || plan !== current) return
    const loaded = new Map(pairs.filter(([, doc]) => doc))
    if (loaded.size === docs.size && [...loaded].every(([key, doc]) => docs.get(key) === doc)) return
    docs = loaded
    buildStructures()
  }
  function buildStructures() {
    resetInspector()
    if (structures) {
      terrain.remove(structures)
      disposeWorld(structures)
    }
    structures = new T.Group()
    structures.userData.origin = {
      title: 'Spillway',
      source: 'Generated',
      detail: 'Deck, galleries, supports, machinery and circuits',
    }
    terrain.add(structures)
    plan.obstacles = baseObstacles.slice()
    const linked = buildLinked(structures, plan, docs)
    updatePower = buildStation(structures, plan, linked)
    attachDeck = gaugeStation(structures, plan)
    if (docs.has(plan.gauge.key)) {
      attachDeck.attach(docs.get(plan.gauge.key))
      linked.set('gauge', [{ key: plan.gauge.key }])
    }
    changeSite = buildSites(structures, plan, tex.rock, linked)
    materials.metal(structures)
    updatePower(progress)
    attachDeck.power(progress === 2)
    for (const id of completed) changeSite(id)
    player = walker(plan)
    if (mode === 'walk' && !player.valid(camera.position.x, camera.position.z)) {
      const near = plan.places.find(
        (p) => Math.hypot(camera.position.x - p.x, camera.position.z - p.z) < 22,
      )
      choose('walk', near?.id ?? 'intake')
    }
    listSites(plan, linked)
    renderer.shadowMap.needsUpdate = true
    invalidate()
  }
  orbit.addEventListener('change', invalidate)
  let width, height
  function resize() {
    if (!active || !host.clientHeight) return
    if (width === host.clientWidth && height === host.clientHeight) return
    width = host.clientWidth
    height = host.clientHeight
    camera.aspect = width / height
    camera.updateProjectionMatrix()
    renderer.setSize(width, height, false)
    invalidate()
  }
  new ResizeObserver(resize).observe(host)
  function controls() {
    const { x, z } = camera.position
    const here = mode === 'walk' && plan.places.find((p) => Math.hypot(p.x - x, p.z - z) < 22)
    const task = here && localTask(plan, completed, progress, x, z)
    $('location').hidden = !here
    if (here) {
      $('location').firstElementChild.textContent =
        here.name + (completed.has(here.id) ? ' · Complete' : '')
      $('location').querySelector('span').textContent =
        noticeSite === here.id ? notice : task && !task.action ? task.message : here.description
    }
    $('activate').hidden = !task?.action
    $('activate').textContent = task?.action ? 'E · ' + task.action : ''
    $('mission').textContent =
      progress < 2
        ? 'Restore power'
        : completed.has('uplink')
          ? 'Network online'
          : completed.has('gauge')
            ? 'Send the reading'
            : 'Calibrate the gauge'
    $('objective').textContent =
      progress === 0
        ? 'Start the turbines at the intake, then link the opposite bank.'
        : progress === 1
          ? 'Cross the deck and link the relay. The reserve cells can now charge.'
          : !completed.has('gauge')
            ? 'Take a reading at the center of the downstream gauge bridge.'
            : !completed.has('uplink')
              ? 'Send the reading from the ridge uplink. Use the map to find it.'
              : 'Flow confirmed. ' + completed.size + ' of ' + plan.places.length + ' sites complete.'
  }
  function activate() {
    if (mode !== 'walk' || modal()) return
    const task = localTask(plan, completed, progress, camera.position.x, camera.position.z)
    if (!task?.action) return
    if (task.id === 'intake' || task.id === 'relay') updatePower(++progress)
    completed.add(task.id)
    changeSite(task.id)
    attachDeck.power(progress === 2)
    notice = task.message
    noticeSite = task.id
    renderer.shadowMap.needsUpdate = true
    controls()
    render()
  }
  $('activate').onclick = activate
  function choose(next, sight) {
    cancelAnimationFrame(frame)
    frame = null
    const old = mode
    player.reset()
    if (document.pointerLockElement === canvas) document.exitPointerLock()
    const place = plan.branches.find((b) => b.id === sight)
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
    } else if (place) {
      const u = place.x - place.side * (place.id === 'uplink' ? 18 : 19)
      pos.set(u, plan.floor(u, place.z) + 1.72, place.z)
      camera.lookAt(
        place.x + place.side * 2,
        place.y + (place.id === 'vault' ? 3.5 : place.id === 'uplink' ? 5.2 : 4.7),
        place.z,
      )
    } else if (sight === 'gauge') {
      const g = plan.gauge
      pos.set(g.x - g.side * 2.45, g.grade + 1.72, g.z)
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
        player.valid(pos.x, pos.z)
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
    $('hop').hidden = mode !== 'walk'
    controls()
    invalidate()
    canvas.focus({ preventScroll: true })
  }
  function regenerate() {
    const seed = $('terrainSeed').valueAsNumber
    if (!$('terrainForm').reportValidity()) return
    plan = valleyPlan({ seed, relief: +$('relief').value, forest: +$('forest').value })
    noticeSite = ''
    completed.clear()
    progress = 0
    buildWorld(true)
    if (active) refreshSource()
    $('crossing').textContent =
      plan.site.span * 2 +
      (plan.site.truss ? ' m truss' : ' m span') +
      ' · ' +
      Math.round(plan.rise) +
      ' m falls'
    choose('orbit', 'overview')
  }
  function buildWorld(reset) {
    if (terrain) {
      scene.remove(terrain)
      disposeWorld(terrain, tex.stream.release())
      tex.dispose()
    }
    structures = null
    plan.obstacles = []
    terrain = new T.Group()
    terrain.userData.origin = {
      title: 'Ground cover',
      source: 'Generated',
      detail: 'Vegetation and atmospheric detail',
    }
    scene.add(terrain)
    tex = landscape(terrain, plan, materials, scenery)
    baseObstacles = plan.obstacles
    if (reset) mode = undefined
    buildStructures()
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
    if (!active || mode === 'orbit' || modal()) return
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
    dir.normalize()
    let moving = false
    const v = camera.position
    if (fly) {
      v.addScaledVector(dir, distance)
      v.x = clamp(v.x, -extent, extent)
      v.z = clamp(v.z, -extent, extent)
      v.y = clamp(v.y, Math.max(0.35, meshHeight(plan.ground, v.x, v.z) + 0.45), 320)
    } else {
      moving = player.advance(v, dir.x, dir.z, keys.has('ShiftLeft'), dt)
      controls()
    }
    render()
    if (keys.size || moving) frame = requestAnimationFrame(move)
  }
  function wake() {
    if (!frame) {
      last = performance.now()
      frame = requestAnimationFrame(move)
    }
  }
  for (const dialog of document.querySelectorAll('dialog')) {
    dialog.addEventListener('close', () => {
      if (active && mode === 'walk') wake()
    })
  }
  function press(k) {
    keys.add(k)
    wake()
  }
  function jump() {
    if (mode === 'walk') {
      player.jump()
      wake()
    }
  }
  $('hop').onclick = jump
  window.addEventListener('keydown', (e) => {
    if (
      e.code === 'KeyM' &&
      active &&
      !e.metaKey &&
      !e.ctrlKey &&
      !e.repeat &&
      e.target.tagName !== 'INPUT'
    ) {
      if ($('atlas')?.open) atlas.close()
      else map()
      return
    }
    if (
      modal() ||
      !active ||
      mode === 'orbit' ||
      e.target.tagName === 'INPUT' ||
      e.metaKey ||
      e.altKey ||
      e.ctrlKey
    )
      return
    if (e.code === 'Space' && mode === 'walk' && e.target.tagName !== 'BUTTON') {
      e.preventDefault()
      if (!e.repeat) jump()
      return
    }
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
  canvas.ondblclick = () => {
    if (mode !== 'orbit' && canvas.requestPointerLock) canvas.requestPointerLock()?.catch(() => {})
  }
  document.addEventListener('mousemove', (e) => {
    if (document.pointerLockElement !== canvas || mode === 'orbit') return
    camera.rotation.y -= e.movementX * 0.0025
    camera.rotation.x = clamp(camera.rotation.x - e.movementY * 0.0025, -1.52, 1.52)
    invalidate()
  })
  canvas.addEventListener('pointerdown', (e) => {
    if (mode === 'orbit') return
    canvas.setPointerCapture(e.pointerId)
    drag = e
  })
  canvas.addEventListener('lostpointercapture', () => (drag = null))
  canvas.addEventListener('pointermove', (e) => {
    if (document.pointerLockElement === canvas || !drag || mode === 'orbit') return
    camera.rotation.y -= (e.clientX - drag.clientX) * 0.004
    camera.rotation.x = clamp(camera.rotation.x - (e.clientY - drag.clientY) * 0.004, -1.52, 1.52)
    drag = e
    invalidate()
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
      if (!on) resetInspector()
      keys.clear()
      if (on) {
        resize()
        invalidate()
        refreshSource()
      }
    },
  }
}
