import { compare } from './openings.mjs'
import { title } from './layout.mjs'
const number = (i) => String(i + 1).padStart(2, '0')
const metres = (x) => (x * 3.048).toFixed(2)
export function doorDialog(layout, profiles, modal) {
  if (layout.links.every((e) => e.surface)) {
    modal(
      'Deck connections',
      '<p>Each ramp meets the top of a span. These are exposed walking edges. Collision and navigation have not been tested.</p>' +
        layout.links
          .map(
            (e) =>
              '<p>' +
              number(e.a) +
              ' ' +
              e.surface[0] +
              ' ↔ ' +
              number(e.b) +
              ' ' +
              e.surface[1] +
              ' · ' +
              metres(e.width) +
              ' m wide</p>',
          )
          .join(''),
    )
    return
  }
  const checks = layout.links.map((e) => compare(layout, e, profiles))
  const passed = checks.filter((c) => c.reason === 'Close outlines').length
  modal(
    'Door shapes',
    '<p>' +
      passed +
      ' of ' +
      checks.length +
      ' pairs have close outlines. These are source boundaries. An open edge can also be a shaft, a wall cut or a break in the floor.</p><div class="group" id="pairs">' +
      layout.links
        .map(
          (e, i) => '<button data-pair="' + i + '">' + number(e.a) + ' ↔ ' + number(e.b) + '</button>',
        )
        .join('') +
      '</div><div id="outline"></div>',
  )
  const pairs = document.querySelector('#pairs')
  function draw(i) {
    for (const btn of pairs.children) btn.setAttribute('aria-pressed', String(+btn.dataset.pair === i))
    const e = layout.links[i],
      { left, right, reason, error } = checks[i]
    const points = [left, right].flatMap((p) => p?.points ?? [])
    const xs = points.map((p) => p[0]),
      ys = points.map((p) => p[1])
    const min = Math.min(...xs, 0),
      max = Math.max(...xs, 0),
      low = Math.min(...ys, 0),
      high = Math.max(...ys, 0)
    const scale = Math.min(342 / (max - min || 1), 185 / (high - low || 1))
    const plot = (cut, color, dash) =>
      cut
        ? '<polygon points="' +
          cut.points
            .map(([x, y]) => [190 + scale * (x - (min + max) / 2), 210 - scale * (y - low)].join(','))
            .join(' ') +
          '" fill="' +
          color +
          '" fill-opacity=".08" stroke="' +
          color +
          '" stroke-width="2.4" stroke-dasharray="' +
          dash +
          '"/>'
        : ''
    const row = (n, cut, k, color) =>
      '<div class="row"><span style="color:' +
      color +
      '">' +
      number(n) +
      ' · ' +
      title(layout.room[n].part) +
      '</span><span class="mono">' +
      (cut
        ? metres(cut.width) + ' × ' + metres(cut.height) + ' m'
        : k == null
          ? 'No opening'
          : 'No linked rim') +
      '</span></div>'
    document.querySelector('#outline').innerHTML =
      '<svg viewBox="0 0 380 234" role="img" aria-label="Door outlines at the same scale"><path d="M12 210H368M190 10V222" stroke="#506779" stroke-dasharray="3 4"/>' +
      plot(left, '#72ead6', 'none') +
      plot(right, '#ffb870', '6 4') +
      '</svg>' +
      row(e.a, left, e.capA, '#72ead6') +
      row(e.b, right, e.capB, '#ffb870') +
      '<p><b>' +
      reason +
      '</b>' +
      (error == null
        ? ' · Link both source cuts to compare them.'
        : ' · Largest sampled edge difference ' +
          metres(error) +
          ' m. Close means within 0.15 m with flat, opposing rims. Collision and walking clearance are separate checks.') +
      '</p>'
  }
  pairs.onclick = (e) => {
    if (e.target.dataset.pair != null) draw(+e.target.dataset.pair)
  }
  draw(0)
}
