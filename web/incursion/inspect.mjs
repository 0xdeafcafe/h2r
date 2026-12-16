import { Raycaster, Vector2, Vector3 } from 'three'

const styles = `
#valley.inspecting #land canvas {cursor:crosshair}
#valley.inspecting #land canvas:active {cursor:grabbing}
#originPanel {
  position:absolute;right:21px;top:21px;width:min(290px,calc(100% - 42px));
  padding:13px 15px 15px;overflow-wrap:anywhere;z-index:2;
  max-height:calc(100% - 135px);overflow:auto;scrollbar-width:thin
}
#originPanel .originTop {display:flex;align-items:center;justify-content:space-between;gap:8px}
#originPanel .originTop span {font:700 11px Chakra,sans-serif;letter-spacing:1.55px;color:var(--mint)}
#originPanel button {background:transparent;color:var(--muted);font-size:20px;min-height:26px;
  width:26px;padding:0;border-color:transparent;margin:-4px -6px -4px 0}
#originPanel button:hover {color:white;background:#ffffff16}
#originPanel h2 {font:700 20px/1.2 Chakra,sans-serif;margin:7px 0 4px}
#originPanel p {color:#c3d4dc;font-size:13px;line-height:1.5;margin:6px 0 0}
#originPanel .originSource {color:var(--mint);font-size:12px;line-height:1.45}
#originPanel code {display:block;margin-top:8px;color:#cadcec;font:11px/1.5 ui-monospace,monospace;white-space:pre-wrap;user-select:all}
#originPanel .originMeta {border-top:1px solid #ffffff25;padding-top:9px;margin-top:11px;
  color:#b5c8d6;font:11px/1.55 ui-monospace,monospace}
#originPin {position:absolute;pointer-events:none;width:17px;height:17px;
  border-radius:50%;border:2px solid #fff;box-shadow:0 0 0 2px #0d2332bd,0 1px 9px #071422ad;
  transform:translate(-50%,-50%);background:var(--mint);background-clip:content-box;padding:4px}
@media(min-width:681px){
  #valley:has(#location:not([hidden])) #originPanel {top:auto;bottom:108px;max-height:calc(100% - 291px)}
}
@media(max-width:680px){
  #originPanel {right:10px;top:57px;width:min(265px,100% - 20px);padding:11px 13px;
    max-height:calc(100% - 280px)}
  #originPanel h2 {font-size:17px}
  #originPanel p {font-size:12px}
  #originPanel .originMeta {padding-top:6px;margin-top:7px}
}
@media(max-height:500px){
  #valley #originPanel {right:8px;top:8px;bottom:auto;max-height:calc(100% - 96px)}
  #valley.inspecting #location {display:none}
}
`

// A rendered triangle can belong to a larger generated assembly. Prefer the
// nearest label, so linked inserts retain their own attribution in that group.
function provenance(object) {
  for (let node = object; node; node = node.parent) {
    if (node.userData.origin) return node.userData.origin
  }
  return null
}

function solid(material) {
  return (
    material.visible &&
    material.colorWrite &&
    material.depthWrite &&
    !(material.transparent && material.opacity < 0.5)
  )
}

export function createInspector({ canvas, camera, scene, active }) {
  const toggle = document.getElementById('inspect')
  const host = document.getElementById('valley')
  const panel = document.createElement('section')
  panel.id = 'originPanel'
  panel.className = 'glass'
  panel.setAttribute('aria-label', 'Surface inspector')
  panel.innerHTML = `<style>${styles}</style>
    <div class="originTop"><span>SURFACE INSPECTOR</span><button aria-label="Close inspector">×</button></div>
    <div aria-live="polite">
      <h2></h2><div class="originSource"></div><p></p><code></code><div class="originMeta"></div>
    </div>`
  const pin = document.createElement('div')
  pin.id = 'originPin'
  pin.setAttribute('aria-hidden', 'true')
  host.append(pin, panel)
  toggle.setAttribute('aria-controls', panel.id)

  const ray = new Raycaster()
  const screen = new Vector3()
  let start, point, frame
  function line(selector, value) {
    const field = panel.querySelector(selector)
    field.textContent = value || ''
    field.hidden = !value
  }
  function show(hit) {
    cancelAnimationFrame(frame)
    pin.hidden = true
    point = hit?.point
    const origin = hit && provenance(hit.object)
    line('h2', hit ? origin?.title || 'Unlabelled surface' : 'Pick a surface')
    line('.originSource', origin?.source)
    line(
      'p',
      hit
        ? origin?.detail
        : 'Click the landscape or a structure to see its source. Drag to look around.',
    )
    line('code', [origin?.map, origin?.key, origin?.target].filter(Boolean).join(' · '))
    line(
      '.originMeta',
      hit
        ? [
            Number.isInteger(hit.instanceId) ? 'Instance ' + hit.instanceId : null,
            hit.object.userData.sourceFaces?.[hit.faceIndex] != null
              ? 'BSP face ' + hit.object.userData.sourceFaces[hit.faceIndex]
              : Number.isInteger(hit.faceIndex)
                ? 'Render triangle ' + hit.faceIndex
                : null,
            hit.object.userData.materialSlots?.[hit.faceIndex] != null
              ? 'Material ' + hit.object.userData.materialSlots[hit.faceIndex]
              : null,
            'Elevation ' + point.y.toFixed(1) + ' m',
          ]
            .filter(Boolean)
            .join(' · ')
        : '',
    )
    if (hit) track()
  }
  // Project only the selected point as the camera moves. Picking the whole
  // terrain is reserved for explicit clicks. No materials or meshes change.
  function track() {
    if (!point || panel.hidden || !active()) return
    screen.copy(point).project(camera)
    pin.hidden = Math.max(Math.abs(screen.x), Math.abs(screen.y), Math.abs(screen.z)) > 1
    if (!pin.hidden) {
      pin.style.left = (screen.x + 1) * 50 + '%'
      pin.style.top = (1 - screen.y) * 50 + '%'
    }
    frame = requestAnimationFrame(track)
  }
  function enable(on) {
    start = null
    panel.hidden = !on
    toggle.setAttribute('aria-pressed', String(on))
    host.classList.toggle('inspecting', on)
    if (on && document.pointerLockElement === canvas) document.exitPointerLock()
    show(null)
  }
  function pick(e) {
    const bounds = canvas.getBoundingClientRect()
    const pos = new Vector2(
      ((e.clientX - bounds.left) / bounds.width) * 2 - 1,
      1 - ((e.clientY - bounds.top) / bounds.height) * 2,
    )
    if (Math.abs(pos.x) > 1 || Math.abs(pos.y) > 1) return
    camera.updateMatrixWorld()
    scene.updateMatrixWorld()
    ray.setFromCamera(pos, camera)
    ray.near = camera.near
    ray.far = camera.far
    const targets = []
    // traverseVisible excludes inactive decks and hidden source groups. The
    // sky, drifting mist and waterfall spray do not write depth.
    scene.traverseVisible((node) => {
      if (!node.isMesh) return
      const m = node.material
      if (Array.isArray(m) ? m.some(solid) : solid(m)) targets.push(node)
    })
    const hit = ray.intersectObjects(targets, false).find(({ object, face }) => {
      const m = object.material
      return !Array.isArray(m) || solid(m[face.materialIndex])
    })
    show(hit)
    if (!hit) line('p', 'No solid surface here. Try a structure, rock or tree.')
  }
  const enabled = () => !panel.hidden && active() && !document.querySelector('dialog[open]')
  function reset() {
    enable(false)
  }
  toggle.onclick = () => enable(panel.hidden)
  panel.querySelector('button').onclick = reset
  window.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && enabled()) reset()
  })
  canvas.addEventListener(
    'dblclick',
    (e) => {
      if (enabled()) e.stopImmediatePropagation()
    },
    true,
  )
  canvas.addEventListener(
    'pointerdown',
    (e) => {
      start = enabled() && e.isPrimary && e.button === 0 ? e : null
    },
    true,
  )
  // Cancel as soon as the gesture leaves the dead zone, even when the pointer
  // ends up back at its starting point. Also cancel pinch and wheel gestures.
  const cancel = () => {
    start = null
  }
  for (const name of ['pointercancel', 'lostpointercapture', 'wheel'])
    canvas.addEventListener(name, cancel, true)
  const moved = (e) =>
    Math.hypot(e.clientX - start.clientX, e.clientY - start.clientY) >
    (e.pointerType === 'touch' ? 7 : 4)
  canvas.addEventListener(
    'pointermove',
    (e) => {
      if (start && (start.pointerId !== e.pointerId || moved(e))) cancel()
    },
    true,
  )
  canvas.addEventListener(
    'pointerup',
    (e) => {
      const tap = start && e.pointerId === start.pointerId && !moved(e)
      cancel()
      if (tap && enabled()) pick(e)
    },
    true,
  )
  reset()
  return reset
}
