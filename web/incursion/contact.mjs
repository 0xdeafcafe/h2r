import * as T from 'three'

// Orthographic view only. Sample the visible surfaces in world units so
// zooming does not change the apparent radius of a corner shadow.
export function contactShading(renderer, camera) {
  const target = new T.WebGLRenderTarget(1, 1, { depthTexture: new T.DepthTexture(1, 1) })
  const depth = new T.MeshDepthMaterial({ colorWrite: false })
  const size = new T.Vector2()
  const uniforms = {
    visibleDepth: { value: target.depthTexture },
    pixelStep: { value: new T.Vector2() },
    viewScale: { value: new T.Vector2() },
  }
  function shade(material) {
    material.onBeforeCompile = (shader) => {
      Object.assign(shader.uniforms, uniforms)
      shader.fragmentShader =
        `
        uniform sampler2D visibleDepth;
        uniform vec2 pixelStep, viewScale;
      ` +
        shader.fragmentShader.replace(
          '#include <opaque_fragment>',
          `
        vec2 uvHere = gl_FragCoord.xy * pixelStep;
        float zHere = texture2D(visibleDepth, uvHere).r;
        vec2 dir = vec2(1.,0.);
        float shade = 0.;
        for(int i=0; i<32; ++i) {
          dir = mat2(-0.73737,0.67549,-0.67549,-0.73737)*dir;
          float r = (float(i)+1.)/32.;
          vec2 offset = dir * max(1.5, 0.85*r*r/viewScale.x);
          float z = texture2D(visibleDepth, uvHere + offset*pixelStep).r;
          vec3 delta = vec3(offset*viewScale.x,(zHere-z)*viewScale.y);
          float d = length(delta);
          shade += max(0., dot(normal,delta)/d - 0.065) * (1.-smoothstep(0.1,1.05,d));
        }
        outgoingLight *= max(0.33,1.0-shade*0.095);
        #include <opaque_fragment>
      `,
        )
    }
  }
  function capture(world, side, clippingPlanes) {
    renderer.getDrawingBufferSize(size)
    target.setSize(size.x, size.y)
    uniforms.pixelStep.value.set(1 / size.x, 1 / size.y)
    uniforms.viewScale.value.set(
      (camera.right - camera.left) / camera.zoom / size.x,
      camera.far - camera.near,
    )
    if (depth.side !== side) {
      depth.side = side
      depth.needsUpdate = true
    }
    depth.clippingPlanes = clippingPlanes
    const saved = []
    world.traverseVisible((obj) => {
      if (!obj.material) return
      saved.push([obj, obj.material])
      if (obj.userData.source) obj.material = depth
      else obj.visible = false
    })
    renderer.setRenderTarget(target)
    renderer.render(world, camera)
    renderer.setRenderTarget(null)
    for (const [obj, material] of saved) {
      obj.material = material
      obj.visible = true
    }
  }
  return { shade, capture }
}
