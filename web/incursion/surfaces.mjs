import * as T from 'three'

const slots = ['Grass', 'Moss', 'Rock', 'Metal']
const $ = (id) => document.getElementById(id)
const metres = (value) => Number.isFinite(value) && value >= 0.05 && value <= 64
const vector = (...values) => ({ value: new T.Vector4(...values) })

// Save only on request. The browser stores named sets under this origin.
// Keep the File objects, rather than a copy of every decoded texture.
async function library(operation, ...args) {
  const db = await new Promise((resolve, reject) => {
    const req = indexedDB.open('incursion-materials', 1)
    req.onupgradeneeded = () => req.result.createObjectStore('sets')
    req.onerror = () => reject(req.error)
    req.onsuccess = () => resolve(req.result)
  })
  try {
    return await new Promise((resolve, reject) => {
      const tx = db.transaction(
        'sets',
        operation === 'get' || operation === 'getAllKeys' ? 'readonly' : 'readwrite',
      )
      const req = tx.objectStore('sets')[operation](...args)
      tx.oncomplete = () => resolve(req.result)
      tx.onabort = () => reject(tx.error)
    })
  } finally {
    db.close()
  }
}

async function decode(file, base) {
  if (!file) return null
  const src = URL.createObjectURL(file)
  try {
    const img = new Image()
    img.src = src
    await img.decode()
    if (Math.max(img.width, img.height) > 8192) throw Error('Size')
    const texture = new T.Texture(img)
    // Mid-grey is neutral on a detail map. Keep that value in linear space.
    texture.colorSpace = base ? T.SRGBColorSpace : T.NoColorSpace
    texture.wrapS = texture.wrapT = T.RepeatWrapping
    texture.anisotropy = 4
    texture.needsUpdate = true
    return texture
  } catch {
    throw Error('Could not link ' + file.name + '. Use a PNG, JPEG or WebP up to 8192 px.')
  } finally {
    URL.revokeObjectURL(src)
  }
}

function panel() {
  const style = document.createElement('style')
  style.textContent = `
#surfaceDialog {width:min(750px,94vw);max-height:92dvh}
#surfaceDialog p, #surfaceLibrary {font-size:13px}
#surfaceDialog p:empty {display:none}
#surfaceRows {display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,302px),1fr));gap:10px}
#surfaceRows .surfaceRow {display:grid;gap:8px;min-width:0;background:#0e1922;border:1px solid var(--line);border-radius:10px;padding:12px}
#surfaceRows .surfaceRow .tileLine {display:grid;grid-template-columns:34px minmax(0,1fr) auto auto;gap:7px;align-items:center}
#surfaceRows .swatch {width:34px;height:34px}
#surfaceRows small {font-size:11px;margin:1px 0 0}
#surfaceRows button {min-height:32px;font-size:12px;padding:0 8px}
#surfaceRows .tileName {font-size:12px}
#surfaceRows .scale {margin:0;display:flex;align-items:center;gap:3px;font-size:12px}
#surfaceRows .scale input,#surfaceSetName {min-width:0;border:1px solid #354450;background:#0c141b;padding:6px;border-radius:5px}
#surfaceRows .scale input {width:59px;font:12px ui-monospace,monospace}
#surfaceRows .scale input:disabled {opacity:.55}
#surfaceRows .strength {margin:2px 0 0;font-size:12px;gap:9px}
#surfaceRows .strength input {flex:1}
#surfaceRows output {width:35px;text-align:right;font-size:12px;margin:0}
#surfaceLibrary .row {gap:8px;margin:6px 0}
#surfaceLibrary span {flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
#surfaceSetName {flex:1;padding:8px}
#savedSurfaces {max-height:128px;overflow:auto}
#saveSurfaceSet {color:var(--mint)}
#surfaceStatus {color:var(--mint);margin-top:5px}
@media (max-width:480px) {#surfaceDialog {padding:13px} #surfaceRows .surfaceRow {padding:9px}}
`
  document.head.append(style)
  $('surfaceRows').insertAdjacentHTML(
    'afterend',
    `
    <section id="surfaceLibrary">
      <h3>Saved on this browser</h3>
      <div class="row"><input id="surfaceSetName" placeholder="Material set name" aria-label="Material set name" maxlength="60" autocomplete="off"><button id="saveSurfaceSet">Save set</button></div>
      <div id="surfaceStatus" role="status"></div><div id="savedSurfaces"></div>
    </section>`,
  )
}

// Geometry documents lack UVs. Sample in metres so slopes and vertical walls
// share the same scale. Only the user's chosen images enter the texture slots.
export function surfaces(render) {
  panel()
  const dialog = $('surfaceDialog'),
    rows = $('surfaceRows')
  const uniforms = {
    baseScale: vector(3.5, 2.2, 6.4, 3),
    detailScale: vector(0.45, 0.32, 0.85, 0.55),
    baseOn: vector(0, 0, 0, 0),
    detailAmount: vector(0, 0, 0, 0),
  }
  const layers = []
  let pending = 0
  function status() {
    const count = slots.filter((_, i) => layers.some((l) => l.i === i && l.file)).length
    $('surfaceSummary').textContent = count ? count + ' of 4 linked' : 'Procedural'
    $('saveSurfaceSet').disabled = !count || pending > 0 || !$('surfaceSetName').value.trim()
  }
  function message(text = '', error = '') {
    $('surfaceStatus').textContent = text
    $('surfaceError').textContent = error
  }
  slots.forEach((name, i) => {
    const row = document.createElement('section')
    row.className = 'surfaceRow'
    row.innerHTML = '<b>' + name + '</b>'
    rows.append(row)
    for (const kind of ['base', 'detail']) {
      const base = kind === 'base'
      const title = name + ' ' + kind
      const scale = uniforms[kind + 'Scale'].value
      const initial = scale.getComponent(i)
      const map = { value: null }
      uniforms[kind + name] = map
      const line = document.createElement('div')
      line.className = 'tileLine'
      line.innerHTML = `
        <span class="swatch"></span>
        <div class="tileName">${base ? 'Base' : 'Detail'}<small></small></div>
        <div class="row">
          <button aria-label="Link ${title}">Link</button>
          <button class="bare" hidden aria-label="Clear ${title}" data-clear="${kind}">×</button>
        </div>
        <label class="scale"><input data-scale="${kind}" type="number" min=".05" max="64" step="any" aria-label="${title} tile width in metres" title="Metres per repeat">m</label>
        <input hidden data-layer="${kind}" type="file" accept="image/png,image/jpeg,image/webp">
      `
      row.append(line)
      const [link, clear] = line.querySelectorAll('button')
      const input = line.querySelector('[data-layer]'),
        size = line.querySelector('[data-scale]')
      const label = line.querySelector('small'),
        swatch = line.querySelector('.swatch')
      let strength,
        version = 0,
        url
      if (!base) {
        row.insertAdjacentHTML(
          'beforeend',
          `<label class="row strength">Detail strength<input aria-label="${name} detail strength" type="range" min="0" max="100" value="55"><output></output></label>`,
        )
        strength = row.querySelector('input[type=range]')
        strength.oninput = () => {
          layer.amount = strength.valueAsNumber
          reflect()
          render()
        }
      }
      const layer = { i, file: null, metres: initial, amount: 55, base, install }
      layers.push(layer)
      function reflect() {
        scale.setComponent(i, layer.metres)
        if (base) uniforms.baseOn.value.setComponent(i, layer.file ? 1 : 0)
        else {
          uniforms.detailAmount.value.setComponent(i, layer.file ? layer.amount / 100 : 0)
          strength.value = layer.amount
          strength.style.setProperty('--pct', layer.amount + '%')
          row.querySelector('output').value = layer.amount + '%'
          strength.parentElement.hidden = !layer.file
        }
      }
      function install(saved, texture) {
        ++version
        map.value?.dispose()
        map.value = texture
        Object.assign(layer, {
          file: saved?.file ?? null,
          metres: saved?.metres ?? initial,
          amount: saved?.amount ?? 55,
        })
        if (url) URL.revokeObjectURL(url)
        url = layer.file ? URL.createObjectURL(layer.file) : null
        swatch.style.backgroundImage = url ? 'url(' + url + ')' : ''
        swatch.style.backgroundColor = !base && !url ? '#24313b' : ''
        label.textContent = layer.file?.name ?? (base ? 'Procedural' : 'None')
        label.title = label.textContent
        link.textContent = texture ? 'Change' : 'Link'
        clear.hidden = !texture
        size.disabled = !texture
        size.value = layer.metres
        reflect()
      }
      install(null, null)
      size.onchange = () => {
        if (metres(size.valueAsNumber)) {
          layer.metres = size.valueAsNumber
          reflect()
          render()
        } else size.value = layer.metres
      }
      link.onclick = () => input.click()
      clear.onclick = () => {
        install(null, null)
        status()
        render()
        message()
      }
      input.onchange = async () => {
        const file = input.files[0]
        input.value = ''
        if (!file) return
        const current = ++version
        pending++
        status()
        message()
        try {
          const texture = await decode(file, base)
          if (current !== version) return texture.dispose()
          install({ ...layer, file }, texture)
          render()
        } catch (e) {
          if (version === current) message('', e.message)
        } finally {
          pending--
          status()
        }
      }
    }
  })
  $('surfaceSetName').oninput = status
  async function restore(key) {
    const files = await library('get', key)
    if (
      !Array.isArray(files) ||
      files.length !== layers.length ||
      !files.every(
        (f) =>
          metres(f.metres) && f.amount >= 0 && f.amount <= 100 && (!f.file || f.file instanceof Blob),
      )
    )
      throw Error('Invalid set')
    // Keep the current materials intact if any file in the set cannot decode.
    const decoded = []
    try {
      for (const [i, saved] of files.entries()) decoded.push(await decode(saved.file, layers[i].base))
    } catch (error) {
      for (const texture of decoded) texture?.dispose()
      throw error
    }
    layers.forEach((layer, i) => layer.install(files[i], decoded[i]))
    $('surfaceSetName').value = key
    status()
    render()
  }
  async function useLibrary(op, key) {
    const saved = $('savedSurfaces'),
      box = $('surfaceLibrary')
    if (box.inert) return
    box.inert = true
    rows.inert = op === 'get'
    message()
    try {
      if (op === 'add') {
        const snapshot = layers.map(({ file, metres, amount }) => ({ file, metres, amount }))
        await library('add', snapshot, key)
        $('surfaceSetName').value = ''
        status()
        message('Saved ' + key)
      } else if (op === 'get') {
        await restore(key)
        message('Loaded ' + key)
      } else if (op === 'delete') {
        await library('delete', key)
        message('Removed ' + key + ' from this browser.')
      }
      const names = await library('getAllKeys')
      saved.replaceChildren()
      for (const name of names) {
        const row = document.createElement('div')
        row.className = 'row'
        row.innerHTML = '<span></span><button data-load>Load</button><button data-delete>Remove</button>'
        row.firstChild.textContent = name
        const [load, remove] = row.querySelectorAll('button')
        load.onclick = () => useLibrary('get', name)
        remove.onclick = () => {
          if (confirm('Remove “' + name + '” from this browser?')) useLibrary('delete', name)
        }
        saved.append(row)
      }
    } catch (e) {
      if (e.name === 'ConstraintError') message('', 'That name is already in use. Choose another.')
      else if (op === 'get')
        message('', 'Could not load this set. Your current materials are unchanged.')
      else message('', 'Browser storage unavailable. Linked images still work in this tab.')
    } finally {
      rows.inert = false
      box.inert = false
    }
  }
  $('saveSurfaceSet').onclick = () => useLibrary('add', $('surfaceSetName').value.trim())
  $('materials').onclick = () => {
    dialog.showModal()
    useLibrary('list')
  }
  $('finishSurfaces').onclick = () => dialog.close()
  status()
  const declarations = `
 varying vec3 surfacePoint;
 uniform sampler2D baseGrass, baseMoss, baseRock, baseMetal;
 uniform sampler2D detailGrass, detailMoss, detailRock, detailMetal;
 uniform vec4 baseOn, baseScale, detailScale, detailAmount;
 vec3 projected(sampler2D tile,vec3 p,vec3 w){
   return texture2D(tile,p.zy).rgb*w.x+texture2D(tile,p.xz).rgb*w.y+texture2D(tile,p.xy).rgb*w.z;
 }
 vec3 coated(vec3 fallback,sampler2D baseMap,sampler2D detailMap,vec3 w,float useBase,float amount,float baseSize,float detailSize){
    vec3 surface=fallback;
    if(useBase>.5) surface=projected(baseMap,surfacePoint/baseSize,w);
    if(amount>.0){
      float distanceFade=1.-smoothstep(18.,68.,distance(cameraPosition,surfacePoint)/sqrt(detailSize));
      vec3 detail=projected(detailMap,surfacePoint/detailSize,w);
      surface*=1.+(detail*2.-1.)*(amount*distanceFade);
    }
    return surface;
 }
 `
  const sample = (i, base, weights = 'w') => {
    const name = slots[i],
      c = 'xyzw'[i]
    return `coated(${base},base${name},detail${name},${weights},
      baseOn.${c},detailAmount.${c},baseScale.${c},detailScale.${c})`
  }
  function apply(material, kind) {
    if (material.userData.surface) return
    material.userData.surface = true
    const compile = material.onBeforeCompile,
      prior = material.customProgramCacheKey()
    material.customProgramCacheKey = () => prior + '-valley-' + kind
    material.onBeforeCompile = (shader, renderer) => {
      compile.call(material, shader, renderer)
      Object.assign(shader.uniforms, uniforms)
      const terrain = kind === 'terrain'
      shader.vertexShader =
        'varying vec3 surfacePoint;\n' +
        (terrain ? 'attribute vec2 cover; varying vec2 blendCover;\n' : '') +
        shader.vertexShader.replace(
          '#include <project_vertex>',
          `
 #include <project_vertex>
 vec4 surfaceLocal=vec4(transformed,1.);
 #ifdef USE_INSTANCING
 surfaceLocal=instanceMatrix*surfaceLocal;
 #endif
 surfacePoint=(modelMatrix*surfaceLocal).xyz;
 ${terrain ? 'blendCover=cover;' : ''}
 `,
        )
      shader.fragmentShader =
        declarations +
        (terrain ? 'varying vec2 blendCover;\n' : '') +
        shader.fragmentShader.replace(
          '#include <alphamap_fragment>',
          `
 vec3 n=abs(normalize(cross(dFdx(surfacePoint),dFdy(surfacePoint))));
 vec3 w=pow(n,vec3(5.)); w/=max(.001,w.x+w.y+w.z);
 vec3 p=surfacePoint;
 ${
   kind === 'metal'
     ? `
 vec3 coating=${sample(3, 'diffuseColor.rgb')};
 if(baseOn.w>.5) coating*=.62+diffuseColor.rgb;
 else {
 float grain=fract(sin(dot(floor((p.xz+p.y)*84.),vec2(12.9898,78.233)))*43758.54);
 coating*=1.+(grain-.5)*.11*(1.-smoothstep(8.,34.,distance(cameraPosition,p)));
 }
 diffuseColor.rgb=coating;`
     : `
 vec2 masks=${terrain ? 'blendCover' : 'vec2(1.,0.)'};
 float shale=smoothstep(.04,.96,masks.x);
 float damp=smoothstep(.12,.95,masks.y)*(1.-.72*shale);
 vec3 soil=${sample(0, 'diffuseColor.rgb', 'vec3(0.,1.,0.)')};
 vec3 rock=${sample(2, 'diffuseColor.rgb')};
 vec3 ground=mix(soil,rock,shale);
 diffuseColor.rgb=mix(ground,${sample(1, 'ground')},damp);
 `
}
 #include <alphamap_fragment>
 `,
        )
    }
    material.needsUpdate = true
  }
  return {
    apply,
    metal(group) {
      group.traverse((o) => {
        if (o.isMesh && o.material.isMeshStandardMaterial && !o.material.userData.surface)
          apply(o.material, 'metal')
      })
    },
  }
}
