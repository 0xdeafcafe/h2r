import { walkGrid } from './walk-grid.mjs'
import { describe } from './valley-bsp.mjs'
const $ = (id) => document.getElementById(id)
export function surveyRequest(plan) {
  const { walk_cells } = walkGrid(plan)
  const survey = {
    walk_cells,
    format: 'incursion.valley/1',
    seed: plan.seed,
    places: plan.places.map(({ id, x, y, z }) => ({ id, at: [x, y, z] })),
    routes: plan.routes.map(({ points }, i) => {
      const spur = plan.branches[i - 2]
      const samples = spur
        ? Array.from({ length: spur.length + 1 }, (_, k) => ({
            x: spur.start.x + spur.side * k,
            z: spur.z,
          }))
        : points
      return { to: spur?.id ?? 'gauge', points: samples.map(({ x, z }) => [x, plan.floor(x, z), z]) }
    }),
  }
  return { action: 'survey', index: 1, survey }
}
export function structureList(visit, reload) {
  const dialog = $('structureDialog')
  $('structures').onclick = () => dialog.showModal()
  $('finishStructures').onclick = () => dialog.close()
  $('useLinked').onchange = reload
  return (plan, sites) => {
    const count = Array.from(sites.values()).reduce((sum, list) => sum + list.length, 0)
    $('deckSource').textContent = count ? count + ' BSP · ' + sites.size + ' sites' : 'Generated'
    $('buildSummary').textContent = count
      ? count + ' linked sections at native scale. Supports, consoles and lighting are generated.'
      : 'Showing generated structures. No linked sections in use.'
    const rows = $('installations')
    rows.replaceChildren()
    for (const p of plan.places) {
      const nodes = sites.get(p.id)
      const row = document.createElement('div')
      row.className = 'row' + (nodes ? ' linked' : '')
      const text = document.createElement('div'),
        detail = document.createElement('small')
      text.textContent = p.name
      detail.textContent = nodes ? nodes.map((n) => describe(n.key).title).join(' + ') : 'Generated'
      text.append(detail)
      const b = document.createElement('button')
      b.textContent = 'Visit'
      b.dataset.structure = p.id
      b.onclick = () => {
        dialog.close()
        visit(p.id)
      }
      row.append(text, b)
      rows.append(row)
    }
    $('exportSurvey').onclick = () => {
      const blob = new Blob([JSON.stringify(surveyRequest(plan))], { type: 'application/json' })
      const link = document.createElement('a')
      link.download = 'valley-' + plan.seed + '-survey.json'
      link.href = URL.createObjectURL(blob)
      link.click()
      setTimeout(() => URL.revokeObjectURL(link.href), 1000)
    }
  }
}
