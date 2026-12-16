import { walkGrid } from './walk-grid.mjs'
import { clamp, extent, mix } from './valley-plan.mjs'

const width = 2 * extent
const mint = '#85f7d8',
  amber = '#ffcb82',
  blue = '#99caff'
const number = (i) => String(i + 1).padStart(2, '0')
const metres = (value) => Math.round(value) + ' m'

// Sample the graded ground at metre intervals. Shading and contour spacing both
// come from the same neighbourhood. Bridges are drawn later, above the water.
function relief(plan) {
  const tile = document.createElement('canvas')
  tile.width = tile.height = width
  const ctx = tile.getContext('2d')
  const image = ctx.createImageData(width, width)
  const stride = width + 2
  const height = new Float32Array(stride ** 2)
  for (let j = 0; j < stride; j++)
    for (let i = 0; i < stride; i++) height[j * stride + i] = plan.ground(i - extent - 1, j - extent - 1)
  for (let j = 0; j < width; j++) {
    const z = j - extent
    const centre = plan.river(z)
    const reach = plan.width(z) + 6
    const water = plan.crest(z)
    for (let i = 0; i < width; i++) {
      const k = (j + 1) * stride + i + 1
      const h = height[k]
      const dx = (height[k + 1] - height[k - 1]) / 2
      const dz = (height[k + stride] - height[k - stride]) / 2
      const slope = Math.hypot(dx, dz)
      const pixel = (j * width + i) * 4
      let r, g, b
      if (Math.abs(i - extent - centre) < reach && h < water + 0.07) {
        const shallow = clamp(1 - (water - h) / 2.8)
        r = 28 + 66 * shallow
        g = 95 + 87 * shallow
        b = 128 + 70 * shallow
      } else {
        const light = (0.66 + dx * 0.51 + dz * 0.55) / Math.hypot(1, slope)
        const alpine = clamp((h - 12) / 105)
        const band = Math.round(h / 10)
        const contour = band > 0 ? clamp(1 - Math.abs(h - band * 10) / Math.max(0.05, slope)) : 0
        const shade = (0.72 + 0.47 * light) * (1 - contour * (band % 5 === 0 ? 0.54 : 0.31))
        const damp = alpine < 1 ? plan.moisture(i - extent, z) * (1 - alpine) : 0
        r = shade * (mix(56, 125, alpine) - damp * 25)
        g = shade * (mix(96, 140, alpine) - damp * 21)
        b = shade * (mix(78, 145, alpine) - damp * 9)
      }
      image.data.set([r, g, b, 255], pixel)
    }
  }
  ctx.putImageData(image, 0, 0)
  return tile
}

const styles = `
#atlas {width:min(97vw,1030px,96dvh + 183px);max-width:100vw;max-height:96dvh;padding:0;overscroll-behavior:contain}
#atlas .at-top,#atlas .at-key,#atlas .at-place,#atlas .at-tools,#atlas .at-switches {display:flex;align-items:center;gap:8px}
#atlas .at-top {padding:13px 18px;gap:15px;border-bottom:1px solid var(--line)}
#atlas .at-top h2 {font:700 21px Chakra,sans-serif}
#atlas .at-top output {font-size:12px;margin:0;color:#9eb4c2}
#atlas .at-close {margin-left:auto;font-size:19px;width:34px}
#atlas .at-layout {display:grid;grid-template-columns:minmax(0,1fr) 282px}
#atlas .at-frame {position:relative;background:#172b32;aspect-ratio:1;align-self:start;overflow:hidden}
#atlas canvas {width:100%;height:100%;position:absolute;inset:0;touch-action:none;cursor:crosshair}
#atlas .at-tools {position:absolute;left:11px;top:11px;gap:3px}
#atlas .at-tools button {background:#0b1723e6;min-height:31px;padding:0 10px;border-color:#94afbe50}
#atlas .at-tools button:disabled {opacity:.68}
#atlas .at-tools button:hover {color:var(--mint)}
#atlas .at-tools button[aria-pressed=true]{color:var(--mint);border-color:var(--mint)}
#atlas .at-floor{color:var(--mint);font-size:12px;line-height:1.6}
#atlas .at-key {padding:10px 14px;flex-wrap:wrap;font-size:11px;gap:13px;color:#c5d6e0}
#atlas .at-key span {display:flex;align-items:center;gap:6px}
#atlas .at-key i {width:17px;border-top:2px solid ${mint}}
#atlas .at-key span:nth-child(2) i {border-top:2px dashed ${amber}}
#atlas .at-key span:nth-child(3) i {border:0;width:10px;height:12px;background:${blue};clip-path:polygon(50% 0,100% 100%,50% 77%,0 100%)}
#atlas .at-info {border-left:1px solid var(--line);display:flex;flex-direction:column;min-height:0;position:relative}
#atlas .at-stack {position:absolute;inset:0;display:flex;flex-direction:column;padding:17px;gap:12px;overflow:auto;scrollbar-width:thin}
#atlas .at-list {display:grid;gap:4px}
#atlas .at-place {min-height:34px;justify-content:flex-start;background:none;padding:5px 8px;border-color:transparent;text-align:left}
#atlas .at-place[aria-pressed=true] {border-color:#427467;background:#203d40;color:var(--ink)}
#atlas .at-place:hover {background:#233443}
#atlas .at-place em,#atlas .at-place span:last-child,#atlas .at-stat {font:12px ui-monospace,monospace}
#atlas .at-place em {color:var(--at-color)}
#atlas .at-place span:last-child {color:#b2c7d2;margin-left:auto;white-space:nowrap;font-size:11px}
#atlas .at-readout {padding-top:16px;border-top:1px solid var(--line);display:grid;gap:9px}
#atlas .at-kicker {font:700 11px Chakra,sans-serif;letter-spacing:1.55px;color:#a8becd}
#atlas .at-readout h2 {font:700 23px Chakra,sans-serif}
#atlas .at-stat {color:#a7bac8;font-size:11px}
#atlas .at-readout p {font-size:13px;line-height:1.55;color:#c4d2df}
#atlas .at-switches {gap:5px;flex-wrap:wrap}
#atlas .at-switches button {padding:3px 9px;min-height:29px;font-size:12px}
#atlas [data-visit] {background:var(--mint);color:#082423;border-color:transparent;min-height:38px;margin-top:auto;flex-shrink:0;position:sticky;bottom:0}
#atlas [data-visit]:hover {background:#acf8ea}
@media (max-width:750px){
#atlas {width:min(97vw,510px)}
#atlas .at-top {padding:8px 11px;gap:9px}
#atlas .at-top h2 {font-size:17px}
#atlas .at-top output {font-size:10px}
#atlas .at-layout {display:block}
#atlas .at-info {border:0}
#atlas .at-key {gap:10px;font-size:10px;padding:9px 10px}
#atlas .at-stack {position:static;padding:0 12px 12px;gap:9px}
#atlas .at-list {display:flex;overflow:auto;scrollbar-width:thin}
#atlas [data-visit] {position:static}
#atlas .at-place {white-space:nowrap;flex-shrink:0}
#atlas .at-place span:last-child,#atlas .at-stack > .at-kicker {display:none}
#atlas .at-readout {gap:6px;padding-top:10px}
#atlas .at-readout h2 {font-size:20px}
}
`

export function createAtlas(visit) {
  const dialog = document.createElement('dialog')
  dialog.id = 'atlas'
  dialog.setAttribute('aria-labelledby', 'atlasTitle')
  dialog.innerHTML = `<style>${styles}</style>
    <div class="at-top"><h2 id="atlasTitle">Valley map</h2><output></output>
      <button class="at-close" aria-label="Close map" autofocus>×</button></div>
    <div class="at-layout"><div>
      <div class="at-frame"><canvas aria-label="North is up. Choose a site on the map or in the sites list."></canvas>
      <div class="at-tools"><button aria-label="Zoom out">−</button><button aria-label="Zoom in">+</button><button>Fit</button><button aria-pressed="false" id="walkLayer">Walk grid</button></div></div>
      <div class="at-key"><span><i></i>Network</span><span><i></i>Optional</span><span><i></i>Camera</span><span>10 m contours</span></div>
    </div>
    <div class="at-info"><div class="at-stack">
      <div class="at-kicker">SITES</div><div class="at-list"></div>
      <div class="at-readout" aria-live="polite">
        <span class="at-kicker"></span><h2></h2><span class="at-stat"></span><p></p><div class="at-floor" hidden></div>
        <div class="at-kicker at-linked">CONNECTED TO</div><div class="at-switches"></div>
      </div>
      <button data-visit></button>
    </div></div></div>`
  document.body.append(dialog)
  const find = (sel) => dialog.querySelector(sel)
  const canvas = find('canvas'),
    ctx = canvas.getContext('2d')
  const [out, into, fit] = dialog.querySelectorAll('.at-tools button')
  const action = find('[data-visit]')
  let plan, camera, progress, completed, selected, tile, drag, cursor
  let grid
  const gridToggle = find('#walkLayer')
  const floorInfo = find('.at-floor')
  function gridDetails() {
    floorInfo.hidden = !grid
    if (grid)
      floorInfo.textContent =
        grid.walk_cells.length +
        ' m² from the bridge · ' +
        (grid.missed.includes(selected.id)
          ? 'No connected floor at this site'
          : 'Connected to this site')
  }
  gridToggle.onclick = () => {
    grid = grid ? null : walkGrid(plan)
    gridToggle.setAttribute('aria-pressed', String(!!grid))
    gridDetails()
    draw()
  }
  let zoom = 1,
    cx = 0,
    cz = 0,
    boxes = []

  const color = (p) => (p.optional ? amber : mint)
  function state(p) {
    if (completed.has(p.id)) return 'Complete'
    if (p.id === 'intake') return progress >= 1 ? 'Generating' : 'Offline'
    if (p.id === 'relay' || p.id === 'gauge') return progress >= 2 ? 'Online' : 'Offline'
    if (p.id === 'reserve') return progress ? 'Ready to charge' : 'Offline'
    if (p.id === 'uplink') return completed.has('gauge') ? 'Ready to transmit' : 'Awaiting reading'
    return p.optional ? 'Optional' : 'Network'
  }

  function select(p, center = true) {
    selected = p
    if (center && zoom > 1) {
      cx = p.x
      cz = p.z
    }
    const list = find('.at-list')
    for (const b of list.children) {
      b.setAttribute('aria-pressed', String(b.dataset.site === p.id))
      if (b.dataset.site === p.id && list.scrollWidth > list.clientWidth)
        list.scrollLeft = b.offsetLeft + (b.offsetWidth - list.clientWidth) / 2
    }
    const status = find('.at-readout .at-kicker')
    status.style.color = color(p)
    status.textContent = state(p).toUpperCase()
    find('.at-readout h2').textContent = p.name
    find('.at-stat').textContent =
      metres(p.y) +
      ' elevation · ' +
      metres(Math.hypot(camera.position.x - p.x, camera.position.z - p.z)) +
      ' away'
    find('.at-readout p').textContent = p.description
    const links = find('.at-switches')
    links.replaceChildren()
    for (const other of plan.places) {
      if (!p.links.includes(other.id) && !other.links.includes(p.id)) continue
      const b = document.createElement('button')
      b.textContent = other.name
      b.onclick = () => select(other)
      links.append(b)
    }
    find('.at-linked').hidden = !links.childElementCount
    action.textContent = 'Visit ' + p.name
    action.dataset.visit = p.id
    gridDetails()
    draw()
  }

  function draw() {
    const size = canvas.clientWidth
    if (!size || !dialog.open) return
    const pixels = Math.round(size * Math.min(2, devicePixelRatio))
    if (canvas.width !== pixels) canvas.width = canvas.height = pixels
    ctx.setTransform(pixels / size, 0, 0, pixels / size, 0, 0)
    const bound = extent * (1 - 1 / zoom)
    cx = clamp(cx, -bound, bound)
    cz = clamp(cz, -bound, bound)
    out.disabled = fit.disabled = zoom <= 1
    into.disabled = zoom >= 4
    const scale = (size * zoom) / width
    const X = (x) => (x - cx) * scale + size / 2,
      Z = (z) => (z - cz) * scale + size / 2
    ctx.drawImage(tile, X(-extent), Z(-extent), size * zoom, size * zoom)
    ctx.lineWidth = 0.85
    ctx.beginPath()
    for (let d = -extent; d <= extent; d += 50) {
      ctx.moveTo(X(d), 0)
      ctx.lineTo(X(d), size)
      ctx.moveTo(0, Z(d))
      ctx.lineTo(size, Z(d))
    }
    ctx.strokeStyle = '#d2f3f623'
    ctx.stroke()
    ctx.lineJoin = 'round'
    ctx.lineCap = 'round'
    if (grid) {
      ctx.fillStyle = '#06172570'
      ctx.fillRect(0, 0, size, size)
      ctx.fillStyle = mint
      for (const [x, z] of grid.walk_cells)
        ctx.fillRect(X(x), Z(z), scale * (scale >= 3 ? 0.88 : 1), scale * (scale >= 3 ? 0.88 : 1))
    } else
      for (const route of plan.routes) {
        ctx.beginPath()
        for (const pt of route.points) ctx.lineTo(X(pt.x), Z(pt.z))
        ctx.setLineDash(route.optional ? [5, 5] : [])
        ctx.strokeStyle = '#061725c4'
        ctx.lineWidth = 4.5
        ctx.stroke()
        ctx.strokeStyle = color(route)
        ctx.lineWidth = 2
        ctx.stroke()
      }
    ctx.setLineDash([])
    const { position, rotation } = camera
    const px = clamp(X(position.x), 10, size - 10),
      pz = clamp(Z(position.z), 10, size - 10)
    // At a console the camera is inside a site marker. Show the heading
    // outside that marker so that both the site number and arrow stay visible.
    const atSite = plan.places.some((p) => Math.hypot(X(p.x) - px, Z(p.z) - pz) < 15)
    const outside = px !== X(position.x) || pz !== Z(position.z)
    ctx.save()
    ctx.translate(px, pz)
    ctx.rotate(outside ? Math.atan2(X(position.x) - px, pz - Z(position.z)) : -rotation.y)
    if (atSite) ctx.translate(0, -24)
    ctx.beginPath()
    ctx.moveTo(0, 0)
    ctx.arc(0, 0, 37, -2.16, -0.98)
    ctx.closePath()
    ctx.fillStyle = '#98ccff5e'
    ctx.fill()
    ctx.beginPath()
    ctx.moveTo(0, -12)
    ctx.lineTo(8, 9)
    ctx.lineTo(0, 6)
    ctx.lineTo(-8, 9)
    ctx.closePath()
    ctx.lineWidth = 3
    ctx.strokeStyle = '#123756'
    ctx.stroke()
    ctx.fillStyle = blue
    ctx.fill()
    ctx.restore()
    ctx.font = 'bold 11px ui-monospace,monospace'
    ctx.textBaseline = 'middle'
    ctx.fillStyle = '#102330df'
    ctx.fillRect(size - 40, 11, 29, 44)
    ctx.fillStyle = '#ecfcff'
    ctx.textAlign = 'center'
    ctx.fillText('N', size - 25, 22)
    ctx.beginPath()
    ctx.moveTo(size - 25, 30)
    ctx.lineTo(size - 19, 48)
    ctx.lineTo(size - 25, 44)
    ctx.lineTo(size - 31, 48)
    ctx.fill()
    const step = zoom >= 3 ? 20 : 50,
      bar = step * scale
    ctx.fillStyle = '#102330df'
    ctx.fillRect(11, size - 41, bar + 18, 31)
    ctx.fillStyle = '#ecfcff'
    ctx.fillText(metres(step), 20 + bar / 2, size - 31)
    ctx.fillRect(20, size - 21, bar, 2)
    if (cursor) {
      const x = cx + (cursor.x - size / 2) / scale,
        z = cz + (cursor.y - size / 2) / scale
      ctx.fillStyle = '#102330df'
      ctx.fillRect(size - 118, size - 38, 107, 27)
      ctx.fillStyle = '#ecfcff'
      ctx.fillText('Ground ' + metres(plan.ground(x, z)), size - 64, size - 24)
    }
    boxes = []
    const dots = plan.places
      .map((p, i) => ({ x: X(p.x), y: Z(p.z), p, i }))
      .filter(({ x, y }) => x >= 0 && y >= 0 && x < size && y < size)
    const used = [
      { x: 0, y: 0, w: 152, h: 49 },
      { x: size - 48, y: 0, w: 48, h: 63 },
      { x: 0, y: size - 44, w: size, h: 44 },
      { x: px - 13, y: pz - 13, w: 26, h: 26 },
      ...dots.map(({ x, y }) => ({ x: x - 13, y: y - 13, w: 26, h: 26 })),
    ]
    ctx.font = '600 12px system-ui,sans-serif'
    for (const { x, y, p } of dots.sort((a, b) => Number(b.p === selected) - Number(a.p === selected))) {
      const w = ctx.measureText(p.name).width + 16,
        h = 23
      const side = x > size / 2 ? 1 : -1
      for (const [sx, sy] of [
        [side, 0],
        [-side, 0],
        [side, -1],
        [side, 1],
        [-side, -1],
        [-side, 1],
        [0, -1],
        [0, 1],
      ]) {
        const left = x + (sx > 0 ? 16 : sx < 0 ? -w - 16 : -w / 2),
          top = y - h / 2 + sy * 29
        if (left < 3 || left + w > size - 3 || top < 3 || top + h > size - 3) continue
        if (
          used.some(
            (r) =>
              left < r.x + r.w + 1 && left + w + 1 > r.x && top < r.y + r.h + 1 && top + h + 1 > r.y,
          )
        )
          continue
        const box = { x: left, y: top, w, h, p }
        used.push(box)
        boxes.push(box)
        ctx.beginPath()
        ctx.moveTo(x, y)
        ctx.lineTo(clamp(x, left, left + w), top + h / 2)
        ctx.strokeStyle = color(p)
        ctx.lineWidth = 1
        ctx.stroke()
        ctx.fillStyle = p === selected ? color(p) : '#0a1a23ee'
        ctx.beginPath()
        ctx.roundRect(left, top, w, h, 4)
        ctx.fill()
        ctx.fillStyle = p === selected ? '#0c2529' : '#f3fcff'
        ctx.fillText(p.name, left + w / 2, top + h / 2)
        break
      }
    }
    for (const { x, y, p, i } of dots.reverse()) {
      ctx.beginPath()
      ctx.arc(x, y, 10, 0, Math.PI * 2)
      ctx.strokeStyle = color(p)
      ctx.lineWidth = 1.6
      ctx.stroke()
      ctx.fillStyle = p === selected ? color(p) : '#0c1a21'
      ctx.fill()
      if (p === selected) {
        ctx.beginPath()
        ctx.arc(x, y, 13, 0, Math.PI * 2)
        ctx.stroke()
      }
      ctx.fillStyle = p === selected ? '#0c2529' : color(p)
      ctx.font = 'bold 10px ui-monospace,monospace'
      ctx.fillText(number(i), x, y + 0.5)
      boxes.push({ x: x - 13, y: y - 13, w: 26, h: 26, p })
    }
  }
  const hit = ({ x, y }) =>
    boxes.findLast((b) => x >= b.x && x <= b.x + b.w && y >= b.y && y <= b.y + b.h)?.p
  function point(e) {
    const rect = canvas.getBoundingClientRect()
    return { x: e.clientX - rect.left, y: e.clientY - rect.top }
  }
  function changeZoom(factor, pt) {
    const next = clamp(zoom * factor, 1, 4)
    if (pt) {
      const distance = (width * (1 / zoom - 1 / next)) / canvas.clientWidth
      cx += (pt.x - canvas.clientWidth / 2) * distance
      cz += (pt.y - canvas.clientHeight / 2) * distance
    } else if (zoom === 1) {
      cx = selected.x
      cz = selected.z
    }
    zoom = next
    draw()
  }
  canvas.onwheel = (e) => {
    e.preventDefault()
    changeZoom(e.deltaY < 0 ? 1.2 : 1 / 1.2, point(e))
  }
  canvas.onpointerdown = (e) => {
    canvas.setPointerCapture(e.pointerId)
    drag = { ...point(e), cx, cz }
  }
  canvas.onpointermove = (e) => {
    cursor = point(e)
    canvas.style.cursor = drag ? 'grabbing' : hit(cursor) ? 'pointer' : zoom > 1 ? 'grab' : 'crosshair'
    if (drag) {
      const scale = width / (canvas.clientWidth * zoom)
      cx = drag.cx + (drag.x - cursor.x) * scale
      cz = drag.cz + (drag.y - cursor.y) * scale
    }
    draw()
  }
  canvas.onpointerup = (e) => {
    if (!drag) return
    const pt = point(e),
      p = hit(pt)
    if (p && Math.hypot(pt.x - drag.x, pt.y - drag.y) < 6) select(p, false)
    drag = null
  }
  canvas.onlostpointercapture = () => (drag = null)
  canvas.onpointerleave = () => {
    cursor = null
    draw()
  }
  fit.onclick = () => changeZoom(0)
  out.onclick = () => changeZoom(1 / 1.5)
  into.onclick = () => changeZoom(1.5)
  const close = () => dialog.close()
  find('.at-close').onclick = close
  action.onclick = () => {
    close()
    visit(selected.id)
  }
  new ResizeObserver(draw).observe(canvas)
  return {
    close,
    open(next, view, phase, done) {
      if (plan !== next) tile = relief(next)
      plan = next
      if (grid) grid = walkGrid(plan)
      camera = view
      progress = phase
      completed = done
      zoom = 1
      cx = cz = 0
      cursor = drag = null
      const list = find('.at-list')
      list.replaceChildren()
      plan.places.forEach((p, i) => {
        const b = document.createElement('button')
        b.className = 'at-place'
        b.dataset.site = p.id
        b.style.setProperty('--at-color', color(p))
        b.innerHTML = '<em></em><span></span><span></span>'
        b.firstChild.textContent = number(i)
        b.children[1].textContent = p.name
        b.lastChild.textContent = metres(p.y)
        b.onclick = () => select(p)
        list.append(b)
      })
      find('output').textContent = width + ' m · Seed ' + plan.seed
      dialog.showModal()
      dialog.scrollTop = 0
      find('.at-stack').scrollTop = 0
      select(
        plan.places.find((p) => Math.hypot(p.x - view.position.x, p.z - view.position.z) < 22) ??
          plan.places[0],
      )
    },
  }
}
