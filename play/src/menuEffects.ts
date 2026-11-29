import * as THREE from "three";

/** Airbursts and the volume beneath the carrier, in Amsterdam's metre frame. */
export function createMenuEffects(scene: THREE.Scene, reducedMotion: boolean) {
  const effects = new THREE.Group();
  effects.visible = false;
  scene.add(effects);

  const liftMaterial = new THREE.ShaderMaterial({
    uniforms: { time: { value: 0 } },
    vertexShader: `
      varying vec2 st;
      varying vec3 towardEye;
      varying vec3 surfaceNormal;
      void main() {
        st = uv;
        vec4 positionVS = modelViewMatrix * vec4(position, 1.);
        towardEye = -positionVS.xyz;
        surfaceNormal = normalMatrix * normal;
        gl_Position = projectionMatrix * positionVS;
      }`,
    fragmentShader: `
      uniform float time;
      varying vec2 st;
      varying vec3 towardEye;
      varying vec3 surfaceNormal;
      void main() {
        float chord = max(0., dot(normalize(towardEye), normalize(surfaceNormal)));
        // antigrav_effects2 maps its scrolling particles twice around and six times down.
        vec2 flow = st * vec2(2., 6.) - vec2(0., time * .16);
        float grain = sin(flow.x * 151. + sin(flow.y * 4.)) * sin(flow.y * 7.);
        float base = smoothstep(0., .48, st.y);
        float density = mix(.02, .19, base) * pow(chord, .7) * (.88 + .12 * grain);
        gl_FragColor = vec4(.49, .57, .95, density);
        #include <colorspace_fragment>
      }`,
    transparent: true,
    depthWrite: false,
    blending: THREE.AdditiveBlending,
  });
  const lift = new THREE.Mesh(new THREE.CylinderGeometry(1, 1.5, 1, 40, 1, true), liftMaterial);
  effects.add(lift);

  // A camera-facing flare with the bright centre and concentric halo of
  // flares_generic2, the bitmap named by the retail cov_flak particle.
  let flareMasks: readonly THREE.Texture[] = [];
  const sparkMaterial = new THREE.ShaderMaterial({
    uniforms: { strength: { value: 0 }, flareMask: { value: null as THREE.Texture | null } },
    vertexShader: `
      varying vec2 point;
      void main() {
        point = uv * 2. - 1.;
        vec4 center = modelViewMatrix * vec4(0., 0., 0., 1.);
        center.xy += position.xy * length(modelMatrix[0].xyz);
        gl_Position = projectionMatrix * center;
      }`,
    fragmentShader: `
      uniform float strength;
      uniform sampler2D flareMask;
      varying vec2 point;
      void main() {
        float r = length(point);
        float light = exp(-7. * r) + .07 * exp(-400. * pow(r - .35, 2.));
        #ifdef RETAIL_FLARE
          light = texture2D(flareMask, point * .5 + .5).r;
        #endif
        gl_FragColor = vec4(.72, .82, 1., light * strength);
        #include <colorspace_fragment>
      }`,
    transparent: true, blending: THREE.AdditiveBlending, depthWrite: false,
  });
  const flash = new THREE.Mesh(new THREE.PlaneGeometry(1, 1), sparkMaterial);
  effects.add(flash);

  // Hand-place the bursts in open sky, around the ship and clear of the menus.
  const offsets = [[-160, 40, 90], [225, 10, 68], [-85, 65, -125], [146, -12, -170]];
  return {
    setFlareMasks(textures: readonly THREE.Texture[]) {
      flareMasks = textures;
      sparkMaterial.defines = textures.length ? { RETAIL_FLARE: 1 } : {};
      sparkMaterial.needsUpdate = true;
    },
    /** The emitter hangs over water at y=0. Pass null until its model is ready. */
    update(seconds: number, origin: THREE.Vector3 | null, hasLiftMesh = false) {
      effects.visible = origin !== null;
      if (!origin) return;
      lift.visible = !hasLiftMesh;
      const height = Math.max(1, origin.y);
      const radius = Math.max(2, height * .041);
      lift.scale.set(radius, height, radius);
      lift.position.set(origin.x, height / 2, origin.z);
      liftMaterial.uniforms.time!.value = reducedMotion ? 0 : seconds;

      const cycle = Math.floor(seconds / 7.25);
      const age = seconds % 7.25 - 2.25;
      flash.visible = !reducedMotion && age >= 0 && age < .72;
      if (!flash.visible) return;
      if (flareMasks.length) sparkMaterial.uniforms.flareMask!.value = flareMasks[cycle % flareMasks.length]!;
      const [x, y, z] = offsets[cycle % offsets.length]!;
      flash.position.set(origin.x + x!, origin.y + y!, origin.z + z!);
      const life = age / .72;
      flash.scale.setScalar(3 + 18 * Math.sqrt(life));
      // Retail cov_flak_death_explosion emits for one 30 Hz tick.
      sparkMaterial.uniforms.strength!.value = .86 * Math.min(1, age * 30) * (1 - life) ** 2;
    },
    dispose() {
      effects.removeFromParent();
      lift.geometry.dispose();
      liftMaterial.dispose();
      flash.geometry.dispose();
      sparkMaterial.dispose();
    },
  };
}
