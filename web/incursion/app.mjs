import { mountValley } from './valley.mjs'
import {
  defaults,
  styleForSeed,
  activeMaps,
  parts,
  maps,
  game,
  title,
  code,
  pickable,
  verified,
  generate,
  replay,
  recipe,
  restore,
} from './layout.mjs'
import { compatible, role, canFollow, isJunction, entrances } from './assembly.mjs'
import { families, familyOf } from './families.mjs'
import { openings, compare } from './openings.mjs'
import { doorDialog } from './doors.mjs'
import { makeViewer } from './viewer.mjs'
import { tones, linkedGeometry } from './architecture.mjs'

const $ = (id) => document.getElementById(id)
const html = (id, s) => ($(id).innerHTML = s)
const button = (id, fn) => ($(id).onclick = fn)
const icons = {
  dice: 'M3 5h3c5 0 7 14 12 14h3m-4-4 4 4-4 4M3 19h3c2 0 3-2 4-4m4-6c1-2 2-4 4-4h3m-4-4 4 4-4 4',
  save: 'M12 3v12m-5-5 5 5 5-5M4 15v5h16v-5',
  load: 'M2 19V5h7l3 3h10v11zM3 18l3-7h16l-3 8H3',
  samples: 'M12 2 3 6v6q0 6 9 10 9-4 9-10V6zM8 12l3 3 5-6',
  frame: 'M4 9V4h5m6 0h5v5m0 6v5h-5m-6 0H4v-5M9 9h6v6H9z',
  tags: 'M3 4h10l9 9-9 9-10-10zM7 8h1v1H7z',
  png: 'M3 7h4l2-3h6l2 3h4v13H3zM16 13a4 4 0 1 1-8 0 4 4 0 1 1 8 0',
  back: 'M20 12H4m7-7-7 7 7 7',
  next: 'M4 12h16m-7-7 7 7-7 7',
  more: 'm9 6 6 6-6 6',
  generate: 'M4 6h12l-3-3m3 3-3 3M20 18H8l3 3m-3-3 3-3M4 6v8M20 18v-8',
  check: 'M5 12l4 4L19 6',
  info: 'M12 22a10 10 0 1 0 0-20 10 10 0 1 0 0 20M12 11v5m0-9v.5',
}
function svg(key) {
  return (
    '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="' +
    icons[key] +
    '"/></svg>'
  )
}
for (const k of Object.keys(icons)) if ($(k)) $(k).insertAdjacentHTML('afterbegin', svg(k))
const glyphs = {
  junction: [
    [4, 10],
    [18, 10],
    [18, 3],
    [18, 17],
    [32, 10],
  ],
  spine: [
    [3, 10],
    [13, 10],
    [23, 10],
    [33, 10],
  ],
  branch: [
    [3, 15],
    [15, 15],
    [15, 4],
    [32, 4],
  ],
  hub: [
    [7, 15],
    [7, 4],
    [29, 4],
    [29, 15],
    [17, 15],
  ],
}
for (const b of $('styles').children) {
  const what = b.dataset.style,
    points = glyphs[what]
  b.insertAdjacentHTML(
    'afterbegin',
    '<svg viewBox="0 0 36 20" fill="currentColor"><path stroke="currentColor" stroke-width="1.5" fill="none" d="' +
      {
        junction: 'M4 10H32M18 3V17',
        spine: 'M3 10H33',
        branch: 'M3 15H15V4H32',
        hub: 'M7 15V4H29V15H17',
      }[what] +
      '"/>' +
      points
        .map(([x, y]) => '<rect x="' + (x - 2) + '" y="' + (y - 2) + '" width="4" height="4" rx=".7"/>')
        .join('') +
      '</svg>',
  )
}
const eligible = parts.filter(pickable)
const roomLabel = (p) =>
  isJunction(p) ? entrances(p) + '-way junction' : (role(p) ?? (p.floor >= 12 ? 'Room' : 'Passage'))
const counts = Object.fromEntries(
  activeMaps.map((id) => [id, eligible.filter((p) => p.map === id).length]),
)
const badge = (g) => '<span class="caps" style="--tone:' + tones[g - 1] + '">H' + g + '</span>'
const pad = (n) => String(n).padStart(2, '0')
const fresh = () => crypto.getRandomValues(new Uint32Array(1))[0] % 1000000
let afterPaint,
  selected = -1,
  solo = false,
  current,
  layout,
  draft = { ...defaults },
  timer,
  index = -1
const history = [],
  linked = new Map()
const viewer = makeViewer(inspect)
const profiles = new Map()
const pending = new Map(),
  unavailable = new Set()
let available = new Set()
function linkDocument(doc, p) {
  const mesh = linkedGeometry(doc, p)
  mesh.traverse((obj) => {
    obj.geometry?.dispose()
    obj.material?.dispose()
  })
  profiles.set(p.key, openings(doc, p))
  roomThumbs.delete(p.key)
  linked.set(p.key, doc)
}
async function loadSection(p) {
  if (linked.has(p.key) || !available.has(p.key) || unavailable.has(p.key)) return
  if (!pending.has(p.key)) {
    const read = fetch('./' + p.key)
      .then((res) => res.json())
      .then((doc) => linkDocument(doc, p))
      .catch(() => unavailable.add(p.key))
      .finally(() => pending.delete(p.key))
    pending.set(p.key, read)
  }
  return pending.get(p.key)
}
async function discover() {
  if (location.protocol === 'http:' && location.hostname === '127.0.0.1') {
    try {
      available = new Set(await (await fetch('./available')).json())
    } catch {
      notice('Local Studio documents unavailable. Showing outlines.')
    }
  }
}
async function start() {
  await sources
  show({ ...defaults })
}
function notice(s) {
  $('toast').hidden = false
  $('toast').textContent = s
  clearTimeout(timer)
  timer = setTimeout(() => ($('toast').hidden = true), 4100)
}
function update() {
  $('seed').value = draft.seed
  html(
    'family',
    (draft.autoStyle
      ? 'Auto · ' + (families[familyOf(draft.pool)]?.[0] ?? 'Choose style')
      : (families[familyOf(draft.pool)]?.[0] ?? 'Mixed styles')) + svg('more'),
  )
  const el = $('count')
  el.value = draft.count
  el.style.setProperty('--pct', ((el.value - el.min) / (el.max - el.min)) * 100 + '%')
  $('num').textContent = pad(draft.count)
  for (const b of $('styles').children) {
    const on = draft.style === b.dataset.style
    b.classList.toggle('active', on)
    b.setAttribute('aria-pressed', String(on))
  }
  for (const id of ['exterior', 'interior']) {
    const m = maps[draft[id]]
    const first = id === 'exterior' && draft.picks?.[0] && eligible.find((p) => p.key === draft.picks[0])
    html(
      id,
      (m ? badge(m[0]) + m[1] + (first ? ' · ' + code(first) : '') : 'Any enabled map') + svg('more'),
    )
  }
  const n = draft.fitted
    ? compatible(eligible.filter((p) => draft.pool.includes(p.map))).length
    : draft.pool.reduce((n, k) => n + counts[k], 0)
  $('coverage').textContent =
    draft.pool.length +
    ' map' +
    (draft.pool.length === 1 ? '' : 's') +
    ' enabled · ' +
    (draft.fitted ? (n ? n + ' matched' : 'Inspection only') : n + ' sections')
}
async function draw() {
  const target = layout
  $('details').hidden = true
  for (const id of ['viewport', 'markers', 'cards']) $(id).inert = true
  const missing = layout.room.filter(
    (n) => !linked.has(n.part.key) && available.has(n.part.key) && !unavailable.has(n.part.key),
  )
  if (missing.length) {
    $('warning').textContent = 'Reading Studio faces…'
    await Promise.all(missing.map((n) => loadSection(n.part)))
    if (layout !== target) return
  }
  paint()
  for (const id of ['viewport', 'markers', 'cards']) $(id).inert = false
}
function paint() {
  selected = -1
  solo = false
  $('details').hidden = true
  $('caps').hidden = !layout.fitted || !layout.links.length || layout.links.some((e) => e.surface)
  viewer.show(
    layout,
    linked,
    !$('caps').hidden && $('caps').getAttribute('aria-pressed') === 'true' ? profiles : null,
  )
  const close = layout.links.filter(
    (e) => compare(layout, e, profiles).reason === 'Close outlines',
  ).length
  const decks = layout.links.filter((e) => e.surface).length
  $('doors').hidden = !layout.links.length
  $('doors').textContent = decks
    ? 'Deck joins · ' + decks
    : 'Door shapes · ' + close + '/' + layout.links.length
  $('doors').title = decks
    ? 'Inspect the walking edges'
    : 'Compare rim outlines in the current placements'
  const n = layout.room.length,
    games = new Set(layout.room.map((n) => game(n.part)))
  document.querySelector('#lab h1').textContent = layout.checked ? 'Next layout' : 'Layout'
  const degree = Math.max(...layout.room.map((n) => n.taken.length))
  $('mode').textContent = layout.checked
    ? 'Studio replay'
    : layout.fitted
      ? n === 1
        ? 'Single section'
        : n < current.count
          ? n + ' of ' + current.count + ' sections fit'
          : decks
            ? n === 2
              ? 'Partial deck'
              : 'Deck crossing'
            : degree >= 3
              ? degree + '-way junction'
              : 'Fitted layout'
      : 'Saved proposal'
  $('legend').textContent = layout.fitted
    ? n === 1
      ? 'No matching pair for these sources'
      : Array.from(new Set(layout.room.map((n) => title(n.part)))).join('  ·  ')
    : ''
  $('name').textContent = layout.checked ? verified[current.example].title : 'Seed ' + current.seed
  const bound = layout.room.filter((n) => linked.has(n.part.key)).length
  $('summary').textContent =
    n +
    (n === 1 ? ' section · ' : ' sections · ') +
    layout.links.length +
    (layout.links.length === 1 ? ' join' : ' joins') +
    (innerWidth > 970 ? ' · ' + games.size + ' game' + (games.size === 1 ? '' : 's') : '')
  if (!bound && !decks) $('doors').textContent = 'Door shapes'
  $('cut').disabled = bound === 0
  $('link').textContent = bound === n ? 'Mesh sources' : 'Link meshes'
  $('warning').className = layout.checked ? 'ok' : ''
  html(
    'warning',
    svg(layout.checked ? 'check' : 'info') +
      (layout.checked
        ? 'Seams sampled'
        : layout.fitted
          ? n === 1
            ? 'Inspection only'
            : decks
              ? 'Deck preview'
              : 'Fitted rims · Untested'
          : 'Proposed joins') +
      ' · ' +
      (bound === n
        ? 'Studio faces · Untextured'
        : bound
          ? bound + '/' + n + ' linked · Outlines for missing faces'
          : 'Bounds only · Link meshes'),
  )
  $('cards').replaceChildren()
  layout.room.forEach(({ part: p }, i) => {
    const tile = document.createElement('button')
    tile.className = 'tile'
    tile.style.setProperty('--tone', tones[game(p) - 1])
    tile.innerHTML =
      '<span class="num">' +
      pad(i + 1) +
      '</span><strong>' +
      title(p) +
      '</strong><small>H' +
      game(p) +
      ' · ' +
      (layout.fitted ? roomLabel(p) + ' · ' + code(p) : 'Cluster ' + code(p)) +
      '</small>'
    tile.prepend(viewer.thumbnail(i))
    tile.title = 'Inspect ' + title(p) + ' · ' + p.target
    tile.onclick = () => inspect(i)
    $('cards').append(tile)
  })
  $('back').disabled = index < 1
  $('next').disabled = index === history.length - 1
}
function show(config, push = true) {
  try {
    const result = config.example != null ? replay(config.example) : generate(config)
    layout = result
    current = { ...config }
    draft = { ...current }
    if (push) {
      history.splice(index + 1)
      history.push(current)
      if (history.length > 60) history.shift()
      index = history.length - 1
    }
    update()
    afterPaint = draw()
  } catch (e) {
    notice(e.message)
    return false
  }
  return true
}
function nextSeed() {
  let seed = fresh()
  if (draft.autoStyle)
    for (let i = 0; i < 16 && familyOf(styleForSeed(seed)) === familyOf(current.pool); i++)
      seed = fresh()
  return seed
}
function run(force = false) {
  if (!/^\d{1,10}$/.test($('seed').value) || Number($('seed').value) > 4294967295) {
    notice('Enter a seed between 0 and 4294967295.')
    return
  }
  const changed =
    draft.seed !== current.seed ||
    ['count', 'style', 'gap', 'exterior', 'interior', 'pool'].some((k) => draft[k] !== current[k])
  const rolling = !force && !changed && current.example == null
  const seed = rolling ? nextSeed() : draft.seed
  if (draft.autoStyle) draft.pool = styleForSeed(seed)
  const picks =
    current.fitted &&
    (seed === current.seed || draft.picks?.length === 1) &&
    draft.pool === current.pool &&
    draft.exterior === current.exterior &&
    draft.interior === current.interior
      ? draft.picks?.slice(0, draft.count)
      : undefined
  show({ ...draft, rooms: true, fitted: true, example: null, seed, picks })
}
function inspect(i) {
  selected = i
  solo = false
  for (const [k, b] of [...$('cards').children].entries()) b.classList.toggle('chosen', k === i)
  viewer.select(i)
  $('details').hidden = i < 0
  if (i < 0) return
  $('cards').children[i].scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'smooth' })
  const p = layout.room[i].part,
    n = layout.links.filter((e) => e.a === i || e.b === i).length
  const caps = layout.links.filter((e) =>
    e.a === i ? e.capA != null : e.b === i && e.capB != null,
  ).length
  const entries = [
    ['Cluster', code(p)],
    ['Source faces', p.ranges.reduce((count, [lo, hi]) => count + hi - lo + 1, 0)],
    ['Material slots', p.slots],
    role(p) ? ['Crossing', role(p)] : ['Joins at measured cuts', caps + ' / ' + n],
  ]
  html(
    'details',
    '<div class="heading"><span class="mono">SECTION ' +
      pad(i + 1) +
      '</span><button id="dismiss" class="bare" aria-label="Close details">×</button></div><h2>' +
      title(p) +
      '</h2><p>' +
      p.dims.map((v) => (v * 3.048).toFixed(1)).join(' × ') +
      ' m</p>' +
      entries
        .map(
          ([a, b]) => '<div class="row"><span>' + a + '</span><span class="mono">' + b + '</span></div>',
        )
        .join('') +
      '<p>' +
      (linked.has(p.key)
        ? role(p)
          ? 'The route runs over the top. The solid below it is not a doorway.'
          : 'Linked Studio faces, shaded by material slot.'
        : 'Bounds only. Link your Studio geometry file to see the selected faces.') +
      '</p><button id="isolate">Isolate section</button>' +
      (layout.checked ? '' : '<button id="swap">Swap section</button>') +
      '<button id="useMap">Start with this map</button>',
  )
  if (!layout.checked) button('swap', () => swap(i))
  button('dismiss', () => inspect(-1))
  button('isolate', () => {
    solo = !solo
    viewer.select(i, solo)
    $('isolate').textContent = solo ? 'Show assembly' : 'Isolate section'
  })
  button('useMap', () => {
    draft.autoStyle = false
    draft.picks = undefined
    draft.exterior = p.map
    draft.interior = ''
    if (!draft.pool.includes(p.map)) {
      draft.pool = families[familyOf([p.map])][1]
      draft.interior = ''
    }
    update()
    run(true)
  })
}
function modal(title, body) {
  $('dialogTitle').textContent = title
  html('content', body)
  $('dialog').showModal()
}
function hide() {
  $('dialog').close()
}
button('close', hide)
function swap(index) {
  const options = eligible.filter(
    (p) =>
      p !== layout.room[index].part &&
      current.pool.includes(p.map) &&
      (!layout.fitted || layout.room.length === 1 || canSwap(p)),
  )
  function canSwap(p) {
    const picks = layout.room.map((n) => n.part.key)
    picks[index] = p.key
    const cfg = { ...current, count: picks.length, exterior: '', interior: '', picks }
    try {
      return generate(cfg).room.length === picks.length
    } catch {
      return false
    }
  }
  if (!options.length) {
    modal(
      'Swap section ' + pad(index + 1),
      '<p>No other section fits here while keeping the other pieces. Try a different source or a shorter layout.</p>',
    )
    return
  }
  modal(
    'Swap section ' + pad(index + 1),
    '<p>Keep the other sections and recalculate their joins. A new seed resets section choices.</p><input type="search" id="search" placeholder="Search by map or cluster" aria-label="Search by map or cluster"><div id="choices"></div>',
  )
  function list() {
    const filter = $('search').value.toLowerCase().trim()
    html(
      'choices',
      options
        .filter((p) => (title(p) + ' ' + p.target + ' ' + code(p)).toLowerCase().includes(filter))
        .map((p) => {
          const on = layout.room[index].part === p
          return (
            '<button class="option ' +
            (on ? 'on' : '') +
            '" data-key="' +
            p.key +
            '" title="' +
            p.target +
            '" aria-pressed="' +
            on +
            '">' +
            badge(game(p)) +
            title(p) +
            ' · ' +
            code(p) +
            '<small>' +
            p.dims.map((v) => (v * 3.048).toFixed(1)).join(' × ') +
            ' m</small></button>'
          )
        })
        .join('') || '<p>No matching sections.</p>',
    )
    $('choices').scrollTop = 0
  }
  $('search').oninput = list
  $('choices').onclick = (e) => {
    const key = e.target.closest('button')?.dataset.key
    if (!key) return
    const picks = layout.room.map((n) => n.part.key)
    picks[index] = key
    const config = { ...current, picks, autoStyle: false }
    if (index < 2) config[index ? 'interior' : 'exterior'] = options.find((p) => p.key === key).map
    hide()
    if (show(config))
      afterPaint.then(() => {
        if (current.picks === picks) inspect(index)
      })
  }
  list()
}
button('doors', () => doorDialog(layout, profiles, modal))
const roomThumbs = new Map()
button('library', async () => {
  const pool = compatible(eligible)
  const rooms = pool.filter((p) => isJunction(p) || (!role(p) && p.floor >= 12 && p.vertical >= 0.22))
  rooms.sort(
    (a, b) =>
      Number(isJunction(b)) - Number(isJunction(a)) ||
      entrances(b) - entrances(a) ||
      title(a).localeCompare(title(b)),
  )
  modal(
    'Rooms and junctions',
    '<p>Choose the first section. Generate keeps it in place and fits the rest within its building style.</p><input type="search" id="search" placeholder="Search rooms by map or type" aria-label="Search rooms"><div id="roomGrid"></div>',
  )
  const grid = $('roomGrid')
  const buttons = rooms.map((p) => {
    const b = document.createElement('button')
    b.dataset.room = p.key
    b.innerHTML =
      '<div class="thumb"></div><strong>' +
      title(p) +
      '</strong><small>' +
      roomLabel(p) +
      ' · ' +
      code(p) +
      '</small>'
    b.onclick = () => {
      hide()
      show({
        ...draft,
        example: null,
        rooms: true,
        autoStyle: false,
        fitted: true,
        picks: [p.key],
        pool: families[familyOf([p.map])][1],
        exterior: p.map,
        interior: '',
        style: isJunction(p) ? 'junction' : 'branch',
        count: Math.max(draft.count, Math.min(5, entrances(p) + 1)),
      })
    }
    grid.append(b)
    return b
  })
  $('search').oninput = (e) => {
    for (const b of buttons)
      b.hidden = !b.textContent.toLowerCase().includes(e.target.value.toLowerCase().trim())
  }
  for (const [i, p] of rooms.entries()) {
    await loadSection(p)
    if (!grid.isConnected || !$('dialog').open) return
    if (!roomThumbs.has(p.key)) roomThumbs.set(p.key, viewer.roomThumbnail(p, linked.get(p.key)))
    buttons[i].firstChild.append(roomThumbs.get(p.key))
  }
})
button('family', () => {
  const which = draft.autoStyle ? 'auto' : familyOf(draft.pool)
  const opts = [
    ['auto', ['Auto', activeMaps]],
    ...Object.entries(families),
    ['mixed', ['Mixed styles', activeMaps]],
  ]
  modal(
    'Building style',
    '<p>Auto chooses one building style per seed. Pick a style to keep it between layouts.</p><div id="choices">' +
      opts
        .map(
          ([key, [name, pool]]) =>
            '<button class="option familyOption ' +
            (which === key ? 'on' : '') +
            '" data-family="' +
            key +
            '"><strong>' +
            name +
            (compatible(eligible.filter((p) => pool.includes(p.map))).length ? '' : ' · Inspect only') +
            '</strong><small>' +
            (key === 'auto'
              ? 'Shuffle styles with matching sections'
              : key === 'mixed'
                ? 'All games and materials'
                : pool.map((m) => maps[m][1]).join(' · ')) +
            '</small></button>',
        )
        .join('') +
      '</div>',
  )
  $('choices').onclick = (e) => {
    const key = e.target.closest('button')?.dataset.family
    if (!key) return
    const pool = key === 'auto' ? styleForSeed(draft.seed) : (families[key]?.[1] ?? activeMaps)
    hide()
    show({
      ...draft,
      rooms: true,
      autoStyle: key === 'auto',
      fitted: true,
      fitDoors: true,
      example: null,
      pool,
      exterior: '',
      interior: '',
      picks: undefined,
    })
  }
})
function picker(id) {
  const availableMaps = draft.autoStyle
    ? activeMaps
    : (families[familyOf(draft.pool)]?.[1] ?? activeMaps)
  const many = id === 'pool',
    enabled = new Set(draft.pool)
  modal(
    many ? 'Enabled sources' : id === 'exterior' ? 'First section' : 'Second section',
    '<input type="search" id="search" placeholder="Search maps" aria-label="Search maps">' +
      (many
        ? '<div class="group"><button data-set="all">All</button>' +
          (availableMaps === activeMaps
            ? '<button data-set="1">Halo 1</button><button data-set="2">Halo 2</button><button data-set="3">Halo 3</button>'
            : '') +
          '<button data-set="none">Clear</button></div>'
        : '<button class="option" id="any">Any enabled map</button>') +
      '<div id="choices"></div>' +
      (many ? '<button class="generate" id="apply"></button>' : ''),
  )
  function redraw() {
    let out = ''
    for (const g of [1, 2, 3]) {
      const ids = availableMaps.filter(
        (m) => maps[m][0] === g && maps[m][1].toLowerCase().includes($('search').value.toLowerCase()),
      )
      if (!ids.length) continue
      out += '<h3>Halo ' + g + '</h3>'
      for (const m of ids) {
        const on = many ? enabled.has(m) : draft[id] === m
        const pool = eligible.filter((p) =>
          draft.autoStyle && !many
            ? families[familyOf([m])][1].includes(p.map)
            : enabled.has(p.map) || p.map === m,
        )
        const matches = canFollow(pool, id === 'interior' ? draft.exterior : '', m)
        const disabled = id === 'interior' && !matches
        out +=
          '<button class="option ' +
          (on ? 'on' : '') +
          '" data-map="' +
          m +
          (disabled ? '" disabled aria-pressed="' : '" aria-pressed="') +
          on +
          '">' +
          badge(g) +
          maps[m][1] +
          '<small>' +
          (matches
            ? compatible(pool).filter((p) => p.map === m).length + ' matched'
            : disabled
              ? 'No matching opening'
              : 'Inspect only') +
          '</small>' +
          (on ? svg('check') : '') +
          '</button>'
      }
    }
    $('choices').innerHTML = out || '<p>No matching maps.</p>'
    if (many) {
      $('apply').disabled = !enabled.size
      $('apply').textContent = 'Use ' + enabled.size + ' maps'
    }
  }
  $('search').oninput = redraw
  $('choices').onclick = (e) => {
    const m = e.target.closest('button')?.dataset.map
    if (!m) return
    if (many) {
      if (enabled.has(m)) enabled.delete(m)
      else enabled.add(m)
      redraw()
      return
    }
    if (draft.autoStyle) {
      draft.autoStyle = false
      draft.pool = families[familyOf([m])][1]
    }
    if (id === 'exterior') draft.picks = undefined
    draft[id] = m
    if (id === 'exterior') draft.interior = ''
    if (!draft.pool.includes(m)) draft.pool = [...draft.pool, m]
    hide()
    update()
    run(true)
  }
  if (many) {
    for (const b of document.querySelectorAll('[data-set]'))
      b.onclick = () => {
        enabled.clear()
        for (const id of availableMaps)
          if (b.dataset.set === 'all' || maps[id][0] === Number(b.dataset.set)) enabled.add(id)
        redraw()
      }
    button('apply', () => {
      draft.autoStyle = false
      draft.pool = availableMaps.filter((m) => enabled.has(m))
      for (const k of ['exterior', 'interior']) if (!enabled.has(draft[k])) draft[k] = ''
      hide()
      update()
      run(true)
    })
  } else
    button('any', () => {
      if (id === 'exterior') draft.picks = undefined
      draft[id] = ''
      hide()
      update()
      run(true)
    })
  redraw()
}
for (const id of ['exterior', 'interior', 'pool']) button(id, () => picker(id))
button('samples', () => {
  modal(
    'Studio checks',
    '<p>Replay the placement measurements from ' +
      verified.length +
      ' assemblies that passed Studio’s collision samples. The viewer uses the source faces when linked. Custom layouts have proposed joins.</p><div id="choices">' +
      verified
        .map((v, i) => {
          const r = replay(i)
          return (
            '<button class="option" data-example="' +
            i +
            '">' +
            badge(game(r.room[0].part)) +
            v.title +
            '<small>' +
            (v.ids.length === 5 ? '5 sections' : r.room.map((n) => code(n.part)).join(' + ')) +
            '</small></button>'
          )
        })
        .join('') +
      '</div>',
  )
  $('choices').onclick = (e) => {
    const b = e.target.closest('button')
    if (!b) return
    hide()
    show({ ...draft, example: Number(b.dataset.example) })
  }
})
button('generate', () => run())
button('dice', () => {
  draft.seed = nextSeed()
  update()
  run(true)
})
button('reset', () => show({ ...defaults }))
button('back', () => show(history[--index], false))
button('next', () => show(history[++index], false))
$('seed').oninput = (e) => {
  if (/^\d{1,10}$/.test(e.target.value) && Number(e.target.value) <= 4294967295)
    draft.seed = Number(e.target.value)
}
$('seed').onkeydown = (e) => {
  if (e.key === 'Enter') run(true)
}
$('count').oninput = (e) => {
  draft.count = Number(e.target.value)
  update()
}
$('count').onchange = () => run(true)
for (const b of $('styles').children)
  b.onclick = () => {
    draft.style = b.dataset.style
    run(true)
  }
button('cut', () => {
  const on = $('cut').getAttribute('aria-pressed') !== 'true'
  $('cut').setAttribute('aria-pressed', String(on))
  roomThumbs.clear()
  viewer.setCutaway(on)
  for (const [i, tile] of [...$('cards').children].entries())
    tile.querySelector('canvas').replaceWith(viewer.thumbnail(i))
})
button('frame', () => viewer.frame())
button('tags', () => {
  const on = $('tags').getAttribute('aria-pressed') !== 'true'
  $('tags').setAttribute('aria-pressed', String(on))
  viewer.labels(on)
})
for (const b of $('views').children)
  b.onclick = () => {
    for (const a of $('views').children) a.classList.toggle('active', a === b)
    viewer.setView(b.dataset.view)
    $('hint').textContent =
      b.dataset.view === 'plan'
        ? 'Scroll to zoom · Right-drag to pan'
        : 'Drag to orbit · Scroll to zoom · Click to inspect'
  }
function download(url, ext) {
  const a = document.createElement('a')
  a.href = url
  a.download =
    'incursion-' + (current.example == null ? current.seed : 'studio-' + current.example) + '.' + ext
  a.click()
}
button('save', () => {
  const url = URL.createObjectURL(
    new Blob([JSON.stringify(recipe(current, layout), null, 2)], { type: 'application/json' }),
  )
  download(url, 'json')
  setTimeout(() => URL.revokeObjectURL(url), 2000)
})
button('png', () => download(viewer.snapshot(), 'png'))
button('load', () => $('openFile').click())
$('openFile').onchange = async (e) => {
  const file = e.target.files[0]
  if (!file) return
  try {
    if (file.size > 2e6) throw Error('Choose a smaller recipe.')
    show(restore(JSON.parse(await file.text())))
  } catch (err) {
    notice(err.message)
  }
  e.target.value = ''
}
button('link', () => {
  modal(
    'Link Studio geometry',
    '<p>Open your Studio geometry.read JSON files to replace the outlines with the selected faces. Files stay in this tab. The viewer shades material slots and leaves seams open.</p><div id="choices">' +
      [...new Set(layout.room.map((n) => n.part))]
        .map(
          (p) =>
            '<div class="option">' +
            badge(game(p)) +
            title(p) +
            '<small>' +
            p.target +
            (linked.has(p.key) ? ' ✓' : '') +
            '</small></div>',
        )
        .join('') +
      '</div><button id="browse" class="generate">Choose geometry files</button>' +
      (linked.size ? '<button class="bare" id="unlink">Clear linked files</button>' : ''),
  )
  button('browse', () => $('meshFile').click())
  if (linked.size)
    button('unlink', () => {
      roomThumbs.clear()
      linked.clear()
      profiles.clear()
      available.clear()
      hide()
      draw()
      $('toast').hidden = true
    })
})
$('meshFile').onchange = async (e) => {
  let n = 0,
    skipped = 0
  for (const f of e.target.files) {
    try {
      if (f.size > 64e6) throw Error()
      const doc = JSON.parse(await f.text()),
        p = parts.find((p) => p.target === doc.target)
      if (!p) throw Error()
      linkDocument(doc, p)
      n++
    } catch {
      skipped++
    }
  }
  hide()
  draw()
  notice(n + ' linked · ' + skipped + ' incompatible')
  e.target.value = ''
}
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && !$('dialog').open && selected >= 0) inspect(-1)
})
button('caps', () => {
  $('caps').setAttribute('aria-pressed', String($('caps').getAttribute('aria-pressed') !== 'true'))
  draw()
})
const sources = discover()
mountValley(start, async (key) => {
  await sources
  await loadSection(parts.find((p) => p.key === key))
  return linked.get(key)
})
