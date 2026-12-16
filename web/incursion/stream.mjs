// Batch membership comes from the seed. Only nearby batches need live
// instance buffers. Keep an outer band so a turn on a boundary cannot
// repeatedly allocate and release the same GPU buffers.
export function streamCells() {
  const cells = []
  function add(parent, x, z, radius, geometry, material, create) {
    cells.push({ parent, x, z, radius, geometry, material, create, batch: null })
  }
  function update(position) {
    let changed = false
    for (const cell of cells) {
      const d = Math.hypot(position.x - cell.x, position.z - cell.z)
      if (!cell.batch && d < cell.radius) {
        cell.batch = cell.create()
        cell.parent.add(cell.batch)
        changed = changed || cell.batch.castShadow
      } else if (cell.batch && d > cell.radius + 44) {
        cell.parent.remove(cell.batch)
        // The shared template geometry and materials belong to the valley.
        cell.batch.dispose()
        changed = changed || cell.batch.castShadow
        cell.batch = null
      }
    }
    return changed
  }
  function release() {
    // Make unused template resources discoverable to the normal world disposal.
    const resources = new Set()
    for (const cell of cells) {
      if (cell.batch) continue
      const { geometry, material } = cell
      resources.add(geometry)
      resources.add(material)
    }
    cells.length = 0
    return resources
  }
  return { add, update, release }
}
