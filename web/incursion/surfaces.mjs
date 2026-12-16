import * as T from 'three'

const slots = ['Grass', 'Moss', 'Rock', 'Metal']
const $ = (id) => document.getElementById(id)

// Geometry documents lack UVs. Sample in metres so slopes and vertical walls
// share the same scale. Only the user's chosen images enter the texture slots.
export function surfaces(render) {
  const maps = slots.map(() => ({ value: null })),
    enabled = { value: new T.Vector4(0, 0, 0, 0) }
  const dialog = $('surfaceDialog')
  $('materials').onclick = () => dialog.showModal()
  $('finishSurfaces').onclick = () => dialog.close()
  function status() {
    const count = maps.filter((m) => m.value).length
    $('surfaceSummary').textContent = count ? count + ' of 4 linked' : 'Procedural'
  }
  slots.forEach((name, i) => {
    const row = document.createElement('div')
    row.className = 'surfaceRow'
    row.innerHTML =
      '<span class="swatch"></span><div><b>' +
      name +
      '</b><small>Procedural</small></div><button>Link</button><button hidden>Clear</button><input hidden type="file" accept="image/png,image/jpeg,image/webp">'
    $('surfaceRows').append(row)
    const [load, clear] = row.querySelectorAll('button'),
      input = row.querySelector('input'),
      label = row.querySelector('small'),
      swatch = row.firstChild
    let version = 0,
      url
    function replace(texture, file) {
      const old = maps[i].value
      maps[i].value = texture
      enabled.value.setComponent(i, texture ? 1 : 0)
      old?.dispose()
      if (url) URL.revokeObjectURL(url)
      url = file ? URL.createObjectURL(file) : null
      swatch.style.backgroundImage = url ? 'url(' + url + ')' : ''
      label.textContent = file?.name ?? 'Procedural'
      label.title = label.textContent
      clear.hidden = !texture
      load.textContent = texture ? 'Change' : 'Link'
      status()
      render()
    }
    load.onclick = () => input.click()
    clear.onclick = () => {
      version++
      replace(null, null)
    }
    input.onchange = async () => {
      const file = input.files[0]
      input.value = ''
      if (!file) return
      const token = ++version
      const src = URL.createObjectURL(file)
      $('surfaceError').textContent = ''
      try {
        const img = new Image()
        img.src = src
        await img.decode()
        if (token !== version) return
        if (Math.max(img.width, img.height) > 8192) throw Error('Use an image up to 8192 px.')
        const tex = new T.Texture(img)
        tex.colorSpace = T.SRGBColorSpace
        tex.wrapS = tex.wrapT = T.RepeatWrapping
        tex.anisotropy = 4
        tex.needsUpdate = true
        replace(tex, file)
      } catch {
        if (token === version)
          $('surfaceError').textContent =
            'Could not link ' + file.name + '. Use a PNG, JPEG or WebP up to 8192 px.'
      } finally {
        URL.revokeObjectURL(src)
      }
    }
  })
  status()
  const declarations = `
 varying vec3 surfacePoint;
 uniform sampler2D grassTile, mossTile, rockTile, metalTile;
 uniform vec4 linkedTiles;
 vec3 projected(sampler2D tile,vec3 p,vec3 w){
   return texture2D(tile,p.zy).rgb*w.x+texture2D(tile,p.xz).rgb*w.y+texture2D(tile,p.xy).rgb*w.z;
 }
 `
  function apply(material, kind) {
    if (material.userData.surface) return
    material.userData.surface = true
    const compile = material.onBeforeCompile,
      prior = material.customProgramCacheKey()
    material.customProgramCacheKey = () => prior + '-valley-' + kind
    material.onBeforeCompile = (shader, renderer) => {
      compile.call(material, shader, renderer)
      Object.assign(shader.uniforms, {
        grassTile: maps[0],
        mossTile: maps[1],
        rockTile: maps[2],
        metalTile: maps[3],
        linkedTiles: enabled,
      })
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
 if(linkedTiles.w>.5) diffuseColor.rgb=projected(metalTile,p/3.,w)*(.62+diffuseColor.rgb);
 else {
 float grain=fract(sin(dot(floor((p.xz+p.y)*84.),vec2(12.9898,78.233)))*43758.54);
 diffuseColor.rgb*=1.+(grain-.5)*.11*(1.-smoothstep(8.,34.,distance(cameraPosition,p)));
 }`
     : `
 vec2 masks=${terrain ? 'blendCover' : 'vec2(1.,0.)'};
 float shale=smoothstep(.04,.96,masks.x);
 float damp=smoothstep(.12,.95,masks.y);

 if(linkedTiles.x>.5)diffuseColor.rgb=mix(diffuseColor.rgb,texture2D(grassTile,p.xz/3.5).rgb,1.-shale);
 if(linkedTiles.z>.5)diffuseColor.rgb=mix(diffuseColor.rgb,projected(rockTile,p/6.4,w),shale);
 if(linkedTiles.y>.5)diffuseColor.rgb=mix(diffuseColor.rgb,projected(mossTile,p/2.2,w),damp*(1.-.72*shale));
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
