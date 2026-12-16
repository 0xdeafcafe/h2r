import * as T from 'three'

// Cache one planar reflection for the pool the camera is closest to. Project
// with the matrix that produced the image so it tracks the river between updates.
export function riverMirror(tex, p, pools, uniforms) {
  const target = new T.WebGLRenderTarget(480, 288)
  const eye = new T.PerspectiveCamera()
  const origin = new T.Vector3(),
    direction = new T.Vector3()
  const clip = new T.Plane(),
    corner = new T.Vector4()
  const previous = new T.Matrix4(),
    projection = new T.Matrix4()
  let lastTime = -Infinity
  uniforms.riverImage.value = target.texture
  tex.addEventListener('dispose', () => target.dispose())
  tex.reflect = (renderer, scene, camera) => {
    camera.updateMatrixWorld()
    const level = camera.position.z < p.fallZ ? p.rise + 0.09 : 0.025
    if (camera.position.y < level + 0.06) {
      uniforms.mirrorLevel.value = -100
      return
    }
    const now = performance.now()
    const shadows = renderer.shadowMap
    if (
      uniforms.mirrorLevel.value === level &&
      !shadows.needsUpdate &&
      projection.equals(camera.projectionMatrix) &&
      (previous.equals(camera.matrixWorld) || now - lastTime < 80)
    )
      return
    lastTime = now
    previous.copy(camera.matrixWorld)
    projection.copy(camera.projectionMatrix)
    origin.copy(camera.position)
    origin.y = 2 * level - origin.y
    camera.getWorldDirection(direction)
    direction.y *= -1
    eye.position.copy(origin)
    eye.up.set(0, 1, 0).applyQuaternion(camera.quaternion)
    eye.up.y *= -1
    eye.lookAt(direction.add(origin))
    eye.updateMatrixWorld()
    eye.projectionMatrix.copy(projection)
    // Move the mirror's near plane onto the water. Geometry under the surface
    // must not obscure the reflected mountains and trees.
    clip.setComponents(0, 1, 0, -level).applyMatrix4(eye.matrixWorldInverse)
    const n = clip.normal
    corner.set(Math.sign(n.x), Math.sign(n.y), 1, 1).applyMatrix4(camera.projectionMatrixInverse)
    const den = n.x * corner.x + n.y * corner.y + n.z * corner.z + clip.constant * corner.w
    if (den <= 0.001) {
      uniforms.mirrorLevel.value = -100
      return
    }
    const m = eye.projectionMatrix.elements
    m[2] = (n.x * 2) / den
    m[6] = (n.y * 2) / den
    m[10] = (n.z * 2) / den + 1
    m[14] = (clip.constant * 2) / den
    eye.projectionMatrixInverse.copy(eye.projectionMatrix).invert()
    uniforms.mirrorProjection.value.multiplyMatrices(eye.projectionMatrix, eye.matrixWorldInverse)
    uniforms.mirrorLevel.value = level
    const saved = renderer.getRenderTarget()
    pools.visible = false
    try {
      renderer.setRenderTarget(target)
      renderer.render(scene, eye)
    } finally {
      pools.visible = true
      renderer.setRenderTarget(saved)
    }
  }
}

export const riverLight = `
 vec2 flow=vec2(shoreData.x,worldPos.z);
 vec2 a=flow-vec2(0.,riverTime*1.35);
 vec2 b=flow-vec2(.23,1.)*riverTime*.65;
 float swell=noiseAt(a*vec2(.54,1.1));
 float wake=noiseAt(b*vec2(1.3,4.)+swell*.78);
 float wave=noiseAt(a*vec2(4.,12.)+wake*.9);
 float chop=(swell*.42+wake*.4+wave*.18)-.5;
 vec3 toEye=normalize(cameraPosition-worldPos);
 float horizon=pow(1.-abs(toEye.y),3.);
 float distanceFade=1.-smoothstep(54.,200.,length(cameraPosition-worldPos));
 float rim=1.-smoothstep(.0,.68,shoreData.y);
 vec3 light=vec3(.39,.64,.76);
 if(abs(worldPos.y-mirrorLevel)<.1){
   vec4 reflected=mirrorProjection*vec4(worldPos,1.);
   vec2 lookup=.5+.5*reflected.xy/max(.001,reflected.w);
   lookup+=vec2(wave-.5,chop*4.)*(.018+.016*distanceFade);
   vec2 edge=min(lookup,1.-lookup);
   float weight=smoothstep(.001,.05,min(edge.x,edge.y))*step(.001,reflected.w);
   light=mix(light,texture2D(riverImage,clamp(lookup,.001,.999)).rgb,weight);
 }
 float gloss=(.2+.67*horizon)*(1.-.7*rim);
 diffuseColor.rgb=mix(diffuseColor.rgb,light,gloss);
 diffuseColor.rgb*=1.+chop*(.62+distanceFade*.39);
 float fine=noiseAt(a*vec2(9.,14.)+swell);
 float bubbles=smoothstep(.34,.7,.54*wake+.28*fine+.18*wave);
 float foam=rim*bubbles+smoothstep(.47,.95,rim)*.56;
 float curl=sin(shoreData.y*17.+swell*6.-riverTime*2.7);
 foam+=rim*max(0.,curl)*.36;
 diffuseColor.rgb=mix(diffuseColor.rgb,vec3(.83,.95,.94),min(foam,.91));
 diffuseColor.rgb+=vec3(.75,.89,.95)*smoothstep(.2,.44,chop)*(.27+horizon);
`

export const fallingWater = `
 // Distance grows quadratically with time from the crest. Carry noise along
 // each streamline in its time coordinate, keeping the lip fixed.
 float t=sqrt(max(0.,(crestHeight-worldPos.y)*.20387));
 float lane=worldPos.x+noiseAt(vec2(worldPos.x*.35,t))*t*.22;
 vec2 stream=vec2(lane,t-riverTime);
 float veil=noiseAt(stream*vec2(.52,1.45))*.35+noiseAt(stream*vec2(3.2,5.))*.45+
   noiseAt(stream*vec2(12.,17.))*.2;
 float froth=noiseAt(stream*vec2(4.7,20.));
 float billow=smoothstep(.7,3.8,t);
 diffuseColor.rgb=mix(vec3(.18,.42,.52),vec3(.96,.99,1.),smoothstep(.06,.85,veil+billow*froth*.38));
 diffuseColor.rgb+=.2*smoothstep(.6,.9,froth)*billow;
`
