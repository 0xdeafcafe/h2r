import * as T from 'three'
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js'

const kinds = { tree: 'Conifer', rock: 'Boulder' }

// Templates own their embedded textures. Batches created during regeneration
// own their geometry and materials, leaving the templates available next time.
function release(scenes) {
  const resources = new Set()
  for (const root of scenes)
    root.traverse((object) => {
      if (object.geometry) resources.add(object.geometry)
      for (const m of [object.material].flat()) {
        if (!m) continue
        resources.add(m)
        for (const v of Object.values(m)) if (v?.isTexture) resources.add(v)
      }
    })
  for (const r of resources) {
    if (r.isTexture) r.image?.close?.()
    r.dispose()
  }
}

async function readModel(file) {
  const bytes = await file.arrayBuffer()
  if (bytes.byteLength < 20 || new DataView(bytes).getUint32(0, true) !== 0x46546c67)
    throw Error('Choose a binary glTF (.glb) file.')
  // GLB can still reference external images. Block external resources even
  // when the loader could otherwise resolve them relative to this page.
  const manager = new T.LoadingManager()
  let missing = false
  manager.onError = () => {
    missing = true
  }
  manager.setURLModifier((uri) => {
    if (!uri.startsWith('blob:') && !uri.startsWith('data:')) {
      missing = true
      throw Error('Embed the textures and buffers in the GLB.')
    }
    return uri
  })
  const gltf = await new GLTFLoader(manager).parseAsync(bytes, '')
  try {
    if (missing) throw Error('Check the embedded textures and buffers.')
    const parts = [],
      bounds = new T.Box3(),
      vertex = new T.Vector3()
    let triangles = 0
    gltf.scene.updateMatrixWorld(true)
    gltf.scene.traverseVisible((mesh) => {
      if (!mesh.isMesh) return
      const { geometry, material } = mesh
      if (
        mesh.isSkinnedMesh ||
        mesh.isInstancedMesh ||
        mesh.morphTargetInfluences ||
        Array.isArray(material)
      )
        throw Error('Use static meshes without skinning, morphs or instancing.')
      const position = geometry.getAttribute('position')
      if (!position || position.count < 3) return
      // Transform the actual vertices. A rotated bounding box can extend
      // below a tilted mesh and leave its foot floating above the ground.
      for (let i = 0; i < position.count; i++)
        bounds.expandByPoint(vertex.fromBufferAttribute(position, i).applyMatrix4(mesh.matrixWorld))
      triangles += (geometry.index?.count ?? position.count) / 3
      parts.push(mesh)
    })
    const size = bounds.getSize(new T.Vector3())
    if (
      !parts.length ||
      !size.toArray().every(Number.isFinite) ||
      size.y <= 0 ||
      !Math.max(size.x, size.z)
    )
      throw Error('The model needs a visible mesh with a finite height and width.')
    const anchor = bounds.getCenter(new T.Vector3())
    anchor.y = bounds.min.y
    return { name: file.name, parts, size, anchor, triangles, dispose: () => release(gltf.scenes) }
  } catch (error) {
    release(gltf.scenes)
    throw error
  }
}

// Bake the complete authoring transform before scattering. Mirrored nodes
// require reversed triangle winding after baking into a positive-scale batch.
function bake(mesh, anchor) {
  const geometry = mesh.geometry.clone().applyMatrix4(mesh.matrixWorld)
  geometry.translate(-anchor.x, -anchor.y, -anchor.z)
  if (mesh.matrixWorld.determinant() < 0) {
    if (!geometry.index)
      geometry.setIndex(Array.from({ length: geometry.attributes.position.count }, (_, i) => i))
    const indices = geometry.index.array
    for (let i = 0; i < indices.length; i += 3) {
      const first = indices[i]
      indices[i] = indices[i + 2]
      indices[i + 2] = first
    }
  }
  if (!geometry.attributes.normal) geometry.computeVertexNormals()
  return geometry
}

function scatter(scene, kind, model, list, shadows, stream) {
  const cells = new Map(),
    transform = new T.Object3D()
  for (const [x, y, z, w, h, d, yaw] of list) {
    const cell = Math.floor(x / 80) + 128 * Math.floor(z / 80)
    if (!cells.has(cell)) cells.set(cell, [])
    transform.position.set(x, y, z)
    transform.rotation.y = yaw
    if (kind === 'tree') transform.scale.setScalar(h / model.size.y)
    else {
      // The boulder field uses two horizontal radii and a buried foot.
      const width = model.size.x || model.size.z
      transform.scale.set((2 * w) / width, (1.35 * h) / model.size.y, (2 * d) / (model.size.z || width))
      transform.position.y -= 0.35 * h
    }
    transform.updateMatrix()
    cells.get(cell).push(transform.matrix.clone())
  }
  for (const part of model.parts) {
    const geometry = bake(part, model.anchor),
      material = part.material.clone()
    // Preserve the supplied PBR material through the valley's metal pass.
    material.userData.surface = true
    for (const matrices of cells.values()) {
      const spawn = () => {
        const batch = new T.InstancedMesh(geometry, material, matrices.length)
        matrices.forEach((matrix, i) => batch.setMatrixAt(i, matrix))
        batch.castShadow = shadows
        batch.receiveShadow = true
        batch.userData.origin = {
          title: model.name,
          source: 'Local GLB',
          detail:
            kinds[kind] +
            ' · ' +
            (part.name || part.material.name || 'Embedded material') +
            ' · ' +
            model.size.y.toFixed(2) +
            ' m source height',
        }
        return batch
      }
      const center = (i) => 80 * Math.floor(matrices[0].elements[i] / 80) + 40
      if (stream) stream.add(scene, center(12), center(14), 385, geometry, material, spawn)
      else scene.add(spawn())
    }
  }
}

export function createScenery(onChange) {
  const dialog = document.getElementById('sceneryDialog')
  const models = new Map(),
    versions = new Map()
  dialog.setAttribute('aria-labelledby', 'sceneryTitle')
  dialog.innerHTML = `
    <style>
      #sceneryDialog {width:min(490px,94vw)}
      #sceneryDialog p {line-height:1.55;font-size:13px;color:var(--muted);margin:12px 0}
      #sceneryDialog section {display:flex;align-items:center;gap:8px;border-top:1px solid var(--line);padding:15px 0}
      #sceneryDialog section div {flex:1;min-width:0}
      #sceneryDialog output {display:block;margin:4px 0 0;overflow-wrap:anywhere;line-height:1.4;font-size:12px}
      #sceneryDialog small {display:block;color:#ffcb98;overflow-wrap:anywhere;margin-top:3px}
      #sceneryDialog button {padding:0 10px}
    </style>
    <div class="heading"><h2 id="sceneryTitle">Valley scenery</h2><button id="finishScenery" aria-label="Close scenery">×</button></div>
    <p>Link static GLB models with embedded materials. Models stay in this tab across seeds. Use lightweight meshes for repeated scenery.</p>
    <section data-kind="tree"></section><section data-kind="rock"></section>
    <p>Tree height follows the forest. Boulders fit the terrain footprint. Both use the model’s Y-up orientation and materials.</p>`
  const trigger = document.getElementById('scenery')
  trigger.onclick = () => dialog.showModal()
  dialog.querySelector('#finishScenery').onclick = () => dialog.close()
  for (const section of dialog.querySelectorAll('section[data-kind]')) {
    const kind = section.dataset.kind
    section.innerHTML = `
      <div><b>${kinds[kind]}s</b><output data-status="${kind}">Procedural</output><small role="alert"></small></div>
      <button aria-label="Link ${kind} model">Link</button><button data-clear="${kind}" hidden>Clear</button>
      <input hidden type="file" data-model="${kind}" accept=".glb,model/gltf-binary">`
    const [link, clear] = section.querySelectorAll('button')
    const picker = section.querySelector('input'),
      status = section.querySelector('output'),
      error = section.querySelector('small')
    function replace(model) {
      const prior = models.get(kind)
      if (model) models.set(kind, model)
      else models.delete(kind)
      status.textContent = model
        ? model.name +
          ' · ' +
          model.triangles.toLocaleString() +
          (model.triangles === 1 ? ' triangle' : ' triangles')
        : 'Procedural'
      link.textContent = model ? 'Change' : 'Link'
      clear.hidden = !model
      error.textContent = ''
      trigger.dataset.linked = String(models.size)
      onChange()
      prior?.dispose()
    }
    link.onclick = () => picker.click()
    clear.onclick = () => {
      versions.delete(kind)
      replace(null)
    }
    picker.onchange = async () => {
      const file = picker.files[0]
      picker.value = ''
      if (!file) return
      const token = Symbol()
      versions.set(kind, token)
      error.textContent = ''
      link.textContent = 'Reading…'
      let model
      try {
        model = await readModel(file)
      } catch (e) {
        if (versions.get(kind) === token) {
          link.textContent = models.has(kind) ? 'Change' : 'Link'
          error.textContent = e.message || 'Could not read the GLB.'
        }
        return
      }
      if (versions.get(kind) !== token) return model.dispose()
      replace(model)
    }
  }
  return {
    place(scene, kind, list, shadows = true, stream) {
      const model = models.get(kind)
      if (!model) return false
      if (list.length) scatter(scene, kind, model, list, shadows, stream)
      return true
    },
    dispose() {
      versions.clear()
      for (const model of models.values()) model.dispose()
      models.clear()
    },
  }
}
