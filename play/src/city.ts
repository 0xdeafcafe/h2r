// The home screen flies through Amsterdam in a local metre frame around
// Dam Square. The complete local model, aerial imagery and canal geometry
// are ready before Home fades the opening photograph into the live flight.
// See docs/runtime/web-play.md, "The backdrop".

import * as THREE from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { MeshoptDecoder } from "three/addons/libs/meshopt_decoder.module.js";
import { buildTrack, type Point } from "./track";
import { loadMenuCarrier } from "./menuCarrier";
import { magereBrug } from "./menuBridge";
import { loadCentraal, maskCentraalRoofs } from "./centraal";
import { createMenuEffects } from "./menuEffects";
import { CARRIER_CENTRE } from "./menuFlight";
import { WATER } from "./water";
import { overcast } from "./overcast";

const SKY = "#4f6285";

export interface City {
  /** Stops drawing and frees the GPU memory. */
  stop(): void;
  /** Something covers the backdrop (the disc report): crawl, and draw a third of the frames. */
  cover(on: boolean): void;
}

export interface CityEvents {
  /** The live scene can replace the bundled establishing frame. */
  ready?: () => void;
  /** The camera is over a new place on the track, by name. */
  place?: (name: string) => void;
}

/** A track point in the scene: +X is west, +Y up and +Z north. */
function place(p: Point, out: THREE.Vector3): THREE.Vector3 {
  return out.set(-p.e, p.h, p.n);
}

/** Phones and small laptops start at a lower rendering resolution. */
function isWeak(): boolean {
  const memory = (navigator as Navigator & { deviceMemory?: number }).deviceMemory ?? 8;
  return matchMedia("(pointer: coarse)").matches || (navigator.hardwareConcurrency ?? 8) <= 4 || memory <= 4;
}

/** One ring of ./water.ts as scene points: x is west, so east is negated. */
function ring(text: string): THREE.Vector2[] {
  const out: THREE.Vector2[] = [];
  let e = 0, n = 0;
  for (const step of text.split(" ")) {
    const [de, dn] = step.split(",");
    e += Number(de);
    n += Number(dn);
    // A shape lies in XY; turned flat (rotateX below) its -Y becomes +Z, north.
    out.push(new THREE.Vector2(-e, -n));
  }
  return out;
}

/** Metres between two quay lamps. */
const LAMP_GAP = 26;

/** A bank's two ends in the scene: x and z of each. */
type Edge = readonly [number, number, number, number];

/**
 * The water as one flat mesh, its banks as line segments, and a lamp every
 * `LAMP_GAP` metres along them. BGT cuts a canal into pieces; an edge two
 * pieces share is a seam in open water, not a bank, so it gets no line.
 */
function waterLayers(): { water: THREE.BufferGeometry; quays: THREE.BufferGeometry; lamps: THREE.BufferGeometry } {
  const shapes: THREE.Shape[] = [];
  const edges = new Map<string, Edge | null>();
  for (const rings of WATER) {
    const [outer, ...holes] = rings.map(ring);
    if (!outer) continue;
    const shape = new THREE.Shape(outer);
    for (const hole of holes) shape.holes.push(new THREE.Path(hole));
    shapes.push(shape);
    for (const r of [outer, ...holes]) {
      for (let i = 0; i < r.length; i++) {
        const a = r[i]!, b = r[(i + 1) % r.length]!;
        const forward = a.x < b.x || (a.x === b.x && a.y < b.y);
        const key = forward ? `${a.x},${a.y},${b.x},${b.y}` : `${b.x},${b.y},${a.x},${a.y}`;
        edges.set(key, edges.has(key) ? null : [a.x, -a.y, b.x, -b.y]);
      }
    }
  }
  const lines: number[] = [];
  const posts: number[] = [];
  let walked = 0;
  for (const edge of edges.values()) {
    if (!edge) continue;
    const [ax, az, bx, bz] = edge;
    lines.push(ax, 0, az, bx, 0, bz);
    const length = Math.hypot(bx - ax, bz - az);
    for (let d = LAMP_GAP - walked; d < length; d += LAMP_GAP) posts.push(ax + ((bx - ax) * d) / length, 4, az + ((bz - az) * d) / length);
    walked = (walked + length) % LAMP_GAP;
  }
  const points = (xyz: number[]) => new THREE.BufferGeometry().setAttribute("position", new THREE.Float32BufferAttribute(xyz, 3));
  return { water: new THREE.ShapeGeometry(shapes).rotateX(-Math.PI / 2), quays: points(lines), lamps: points(posts) };
}

/** Distance fog with denser, uneven mist over the canals and rooftops. */
function atmosphere(shader: { vertexShader: string; fragmentShader: string }): void {
  shader.vertexShader = shader.vertexShader
    .replace("#include <common>", "#include <common>\nvarying vec3 vWorld;")
    .replace("#include <begin_vertex>", "#include <begin_vertex>\nvWorld = (modelMatrix * vec4(transformed, 1.0)).xyz;");
  shader.fragmentShader = shader.fragmentShader
    .replace("#include <common>", "#include <common>\nvarying vec3 vWorld;")
    .replace("#include <fog_fragment>", `
      #ifdef USE_FOG
        float depth = length(cameraPosition - vWorld);
        vec3 bank = mix(vWorld, cameraPosition, 0.25);
        float ripples = sin(bank.x * 0.013 + bank.z * 0.004)
          * cos(bank.z * 0.009 - bank.x * 0.006);
        float cloud = 0.5 + 0.5 * sin(bank.z * 0.018 + ripples * 1.9);
        float groundMist = exp(-max(vWorld.y, 0.0) / 38.0);
        // The airborne ship is in thinner air than the damp waterfront.
        float damp = max(depth - 120.0, 0.0) * fogDensity * 2.1;
        float haze = 1.0 - exp(-damp * damp - damp * groundMist * (0.035 + 0.24 * cloud));
        haze = mix(0.83 * haze, 1.0, smoothstep(1740.0, 2080.0, depth));
        vec3 air = mix(fogColor, vec3(0.36, 0.43, 0.59),
          0.24 * groundMist * cloud * (1.0 - smoothstep(250.0, 1500.0, depth)));
        gl_FragColor.rgb = mix(gl_FragColor.rgb, air, haze);
      #endif
    `);
}

type CityShader = Parameters<THREE.Material["onBeforeCompile"]>[0];

/** Project the same 4.2 km orthophoto seen on the ground up onto the
 * roofs and water. The texture's origin is the south-west corner. */
function aerialDetail(shader: CityShader, aerial: THREE.Texture): void {
  atmosphere(shader);
  shader.uniforms.cityPhoto = { value: aerial };
  shader.fragmentShader = shader.fragmentShader.replace("varying vec3 vWorld;", `
    varying vec3 vWorld;
    uniform sampler2D cityPhoto;
    vec3 photoColor() {
      vec2 uv = 0.5 + vec2(-vWorld.x, vWorld.z) / 4200.0;
      float border = max(abs(uv.x - 0.5), abs(uv.y - 0.5));
      vec3 sampleColor = texture2D(cityPhoto, uv).rgb;
      return mix(sampleColor, vec3(0.06), smoothstep(0.48, 0.5, border));
    }
  `);
}

/** Vary masonry and window bays by facade plane. Roof colours follow the orthophoto. */
function windows(shader: CityShader, aerial: THREE.Texture): void {
  aerialDetail(shader, aerial);
  shader.fragmentShader = shader.fragmentShader
    .replace(
      "#include <emissivemap_fragment>",
      `#include <emissivemap_fragment>
      {
        // The flat-shaded normal is in view space; viewMatrix on the right turns it back to world space.
        vec3 face = normalize((vec4(normal, 0.0) * viewMatrix).xyz);
        float wall = 1.0 - smoothstep(0.2, 0.45, abs(face.y));
        vec2 run = normalize(vec2(-face.z, face.x) + 1e-5);
        // Quantize the plane offset so both triangles of a frontage share a layout.
        float frontage = floor(abs(dot(vWorld.xz, face.xz)) * 0.5 + 0.31);
        float house = fract(frontage * 0.618034);
        vec2 uv = vec2(dot(vWorld.xz, run) / mix(2.5, 3.7, house) + house,
          vWorld.y / mix(3.1, 3.9, fract(house * 13.0)));
        vec2 cell = floor(uv);
        vec2 f = fract(uv);
        vec2 pixel = max(fwidth(uv), vec2(0.015));
        vec2 edge = smoothstep(vec2(0.0), pixel, min(f - vec2(0.33, 0.22), vec2(0.66, 0.79) - f));
        float pane = edge.x * edge.y;
        float pick = fract(sin(dot(cell + house, vec2(127.1, 311.7))) * 43758.5453);
        float resolve = 1.0 - smoothstep(0.16, 0.55, max(pixel.x, pixel.y));
        float lit = smoothstep(0.90, 0.98, pick) * pane * resolve * wall * smoothstep(1.5, 4.0, vWorld.y);
        totalEmissiveRadiance += mix(vec3(0.064, 0.075, 0.084), vec3(0.19, 0.12, 0.066), house) * lit;
        vec3 photo = sqrt(photoColor());
        float value = dot(photo, vec3(0.21, 0.72, 0.07));
        vec3 roofing = vec3(0.08, 0.105, 0.14) + value * vec3(0.85, 0.94, 1.12) + 0.68 * photo;
        vec3 brick = mix(vec3(0.19, 0.20, 0.23), vec3(0.53, 0.41, 0.36), house);
        brick *= mix(0.48, 1.0, smoothstep(0.0, 17.0, vWorld.y)) * (1.0 - 0.52 * pane * resolve);
        diffuseColor.rgb *= mix(roofing, brick, wall);
      }`,
    );
}

/** Water lightens toward the horizon, where it mirrors the sky's glow, and carries a faint swell up close. */
function sheen(shader: CityShader, aerial: THREE.Texture): void {
  aerialDetail(shader, aerial);
  shader.fragmentShader = shader.fragmentShader
    .replace(
      "#include <color_fragment>",
      `#include <color_fragment>
      {
        vec3 toEye = normalize(cameraPosition - vWorld);
        float graze = pow(1.0 - clamp(toEye.y, 0.0, 1.0), 4.0);
        // A break in the cloud bank reflects in the IJ. The highlight
        // follows the view across the water and breaks into short waves.
        float along = dot(normalize(toEye.xz + vec2(1e-5)), vec2(-0.30, 0.954));
        float path = pow(max(along, 0.0), 14.0);
        vec2 w = vWorld.xz;
        float chop = 0.38 * sin(w.y * 1.65 + w.x * 0.22 + 2.3 * sin(w.x * 0.61))
          + 0.30 * sin(w.y * 1.31 - w.x * 0.53 + 1.4 * sin(w.y * 0.34))
          + 0.22 * sin(w.y * 2.09 + w.x * 0.89) + 0.1 * sin(w.y * 2.68 - w.x * 0.74);
        float ripple = smoothstep(0.23, 0.83, chop);
        float resolve = 1.0 - smoothstep(0.35, 1.9, fwidth(w.y) + 0.4 * fwidth(w.x));
        ripple = mix(0.13, ripple, resolve);
        float wind = 0.56 + 0.44 * sin(w.y * 0.038 + 1.7 * sin(w.x * 0.037));
        float detail = sqrt(dot(photoColor(), vec3(0.21, 0.72, 0.07)));
        vec3 reflection = mix(diffuseColor.rgb, vec3(0.018, 0.031, 0.057), graze);
        diffuseColor.rgb = reflection * (0.36 + 2.15 * detail)
          + vec3(0.21, 0.31, 0.45) * path * (0.025 + ripple * wind * 1.2) * (0.3 + graze);
      }`,
    );
}

/** Both sides of the surveyed walls are visible; PDOK includes mixed winding. */
async function loadBuildings(aerial: THREE.Texture) {
  const loader = new GLTFLoader().setMeshoptDecoder(MeshoptDecoder);
  const { scene } = await loader.loadAsync("/amsterdam-buildings.glb");
  const stone = new THREE.MeshLambertMaterial({ color: "#718090", flatShading: true, side: THREE.DoubleSide });
  stone.onBeforeCompile = shader => {
    windows(shader, aerial);
    maskCentraalRoofs(shader);
  };
  const replaced = new Set<THREE.Material>();
  scene.traverse(object => {
    if (!(object instanceof THREE.Mesh)) return;
    for (const material of Array.isArray(object.material) ? object.material : [object.material]) replaced.add(material);
    object.material = stone;
  });
  for (const material of replaced) material.dispose();
  return {
    scene,
    dispose() {
      scene.traverse(object => { if (object instanceof THREE.Mesh) object.geometry.dispose(); });
      stone.dispose();
    },
  };
}

export function startCity(canvas: HTMLCanvasElement, events: CityEvents = {}): City {
  const weak = isWeak();
  const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: !weak, powerPreference: "high-performance" });
  renderer.outputColorSpace = THREE.SRGBColorSpace;
  let ratio = Math.min(window.devicePixelRatio, weak ? 1.25 : 1.75);

  const scene = new THREE.Scene();
  const bridge = magereBrug();
  scene.add(bridge.mesh);
  const effects = createMenuEffects(scene, calm);
  let stopped = false;
  let carrier: Awaited<ReturnType<typeof loadMenuCarrier>> | undefined;
  const carrierReady = loadMenuCarrier().then(loaded => {
    if (stopped) { loaded.dispose(); return; }
    carrier = loaded;
    if ("flareMasks" in loaded) effects.setFlareMasks(loaded.flareMasks);
    scene.add(loaded.group);
  });
  const sky = new THREE.Color(SKY);
  const skyTexture = overcast(sky);
  scene.background = skyTexture;
  scene.fog = new THREE.FogExp2(sky, 0.00047);

  // The city surface shader reaches full horizon haze just before the far plane.
  const camera = new THREE.PerspectiveCamera(50, 1, 4, 2100);
  scene.add(new THREE.HemisphereLight("#859ff0", "#090c23", 0.62));
  const moon = new THREE.DirectionalLight("#d9e6ff", 3.25);
  moon.position.set(-780, 490, 215);
  scene.add(moon);

  // The ground is painted, not depth-tested: land, then water, then the
  // buildings over both. Nothing lies under the ground, so there is no
  // z-fighting to resolve at any distance.
  const flat = { depthWrite: false, depthTest: false };
  const ground = new THREE.MeshBasicMaterial({ color: "#121a27", ...flat });
  ground.onBeforeCompile = atmosphere;
  const land = new THREE.Mesh(new THREE.PlaneGeometry(40000, 40000).rotateX(-Math.PI / 2), ground);
  land.renderOrder = -3;
  // A georeferenced 4.2 km square around Dam Square. In this frame
  // north is +Z and west is +X, so the image faces south after flattening.
  const aerialLoader = new THREE.TextureLoader();
  let aerialTexture!: THREE.Texture;
  const aerialReady = new Promise<void>((resolve, reject) => {
    aerialTexture = aerialLoader.load("/amsterdam-ortho.webp", () => resolve(), undefined, reject);
  });
  aerialTexture.colorSpace = THREE.SRGBColorSpace;
  aerialTexture.anisotropy = Math.min(8, renderer.capabilities.getMaxAnisotropy());
  const aerialMaterial = new THREE.MeshBasicMaterial({ map: aerialTexture, ...flat });
  aerialMaterial.onBeforeCompile = (shader) => {
    atmosphere(shader);
    shader.fragmentShader = shader.fragmentShader.replace("#include <map_fragment>", `
      #include <map_fragment>
      float detail = sqrt(dot(diffuseColor.rgb, vec3(0.21, 0.72, 0.07)));
      diffuseColor.rgb = mix(vec3(0.001, 0.002, 0.009), vec3(0.15, 0.21, 0.31), pow(detail, 1.55));
    `);
  };
  const aerial = new THREE.Mesh(
    new THREE.PlaneGeometry(4200, 4200).rotateX(-Math.PI / 2).rotateY(Math.PI),
    aerialMaterial,
  );
  land.renderOrder = -4;
  aerial.renderOrder = -3;
  scene.add(aerial);
  const layers = waterLayers();
  const wet = new THREE.MeshBasicMaterial({ color: "#10182e", ...flat });
  wet.onBeforeCompile = (shader) => sheen(shader, aerialTexture);
  const water = new THREE.Mesh(layers.water, wet);
  water.renderOrder = -2;
  // The quays and their lamps are see-through, so three.js draws them after
  // the buildings; they test depth, and a building in front hides them.
  // The lamps keep their size in pixels: far off they run together into
  // the lit line of a canal.
  const quays = new THREE.LineSegments(layers.quays, new THREE.LineBasicMaterial({ color: "#8392bf", transparent: true, opacity: 0.10, depthWrite: false }));
  const lampLight = new THREE.PointsMaterial({ color: "#d5c1a7", size: 1.2, sizeAttenuation: false, transparent: true, opacity: 0.27, depthWrite: false });
  const lamps = new THREE.Points(layers.lamps, lampLight);
  scene.add(land, water, quays, lamps);

  let centraal: Awaited<ReturnType<typeof loadCentraal>> | undefined;
  const centraalReady = loadCentraal(atmosphere).then(loaded => {
    if (stopped) { loaded.dispose(); return; }
    centraal = loaded;
    scene.add(loaded.scene);
  });
  let buildings: Awaited<ReturnType<typeof loadBuildings>> | undefined;
  const buildingsReady = loadBuildings(aerialTexture).then(loaded => {
    if (stopped) { loaded.dispose(); return; }
    buildings = loaded;
    scene.add(loaded.scene);
  });

  const resize = () => {
    const w = canvas.clientWidth, h = canvas.clientHeight;
    renderer.setPixelRatio(ratio);
    renderer.setSize(w, h, false);
    camera.aspect = w / Math.max(1, h);
    camera.updateProjectionMatrix();
    if (assetsReady && calm) visible();
  };
  const ro = new ResizeObserver(resize);
  ro.observe(canvas);
  let assetsReady = false;
  resize();

  const track = buildTrack();
  const eye = new THREE.Vector3(), target = new THREE.Vector3();
  const aim = (t: number): string => {
    const p = track.pose(t);
    camera.position.copy(place(p, eye));
    place(p.look, target);
    // Lift the gaze on the northbound approach to Magere Brug. Ease it
    // back toward the route before the camera passes under the carrier.
    const distance = CARRIER_CENTRE.z - eye.z;
    const river = 1 - THREE.MathUtils.smoothstep(Math.abs(eye.x - CARRIER_CENTRE.x), 180, 420);
    const approach = THREE.MathUtils.smoothstep(distance, 180, 430)
      * (1 - THREE.MathUtils.smoothstep(distance, 690, 930)) * river;
    target.lerp(CARRIER_CENTRE, approach * 0.65);
    camera.lookAt(target);
    // rotateZ turns the camera anticlockwise as seen from behind it, which
    // is a bank to the left.
    camera.rotateZ(-p.roll);
    camera.updateMatrixWorld();
    return p.at;
  };

  // The track runs on its own clock, so a hidden tab or a covered screen
  // slows or stops the flight instead of skipping it ahead.
  const cruise = calm ? 0 : 1;
  let pace = cruise, wanted = cruise, covered = false;
  let t = 0, last = 0, frames = 0, raf = 0, shown = false, over = "";
  // Frame times since the last check, to drop resolution on a slow GPU.
  let slow = 0, counted = 0;

  const frame = (now: number) => {
    if (!calm) raf = requestAnimationFrame(frame);
    const dt = last ? Math.min(0.1, (now - last) / 1000) : 0;
    last = now;
    pace += (wanted - pace) * Math.min(1, dt * 2.5);
    t += dt * pace;
    if (!calm && covered && frames++ % 3) return;

    const at = aim(t);
    carrier?.update(camera);
    effects.update(t, carrier?.beamOrigin ?? null, carrier?.hasLiftMesh);
    renderer.render(scene, camera);

    if (!shown) {
      shown = true;
      events.ready?.();
    }
    if (at !== over) { over = at; events.place?.(at); }

    // Half the frames of the last two seconds over 24 ms: fewer pixels,
    // leaving the city geometry and silhouette unchanged.
    if (!covered && dt > 0) {
      counted++;
      if (dt > 0.024) slow++;
      if (counted >= 120) {
        if (slow > 60 && ratio > 0.8) {
          ratio = Math.max(0.75, ratio * 0.8);
          resize();
        }
        slow = counted = 0;
      }
    }
  };

  // Pause the flight while the tab is hidden or the GPU context is lost.
  const visible = () => {
    cancelAnimationFrame(raf);
    last = 0;
    slow = counted = 0;
    if (assetsReady && !stopped && !document.hidden && !renderer.getContext().isContextLost()) raf = requestAnimationFrame(frame);
  };
  document.addEventListener("visibilitychange", visible);
  const contextLost = () => {
    canvas.style.visibility = "hidden";
    cancelAnimationFrame(raf);
  };
  const contextRestored = () => {
    canvas.style.visibility = "";
    visible();
  };
  canvas.addEventListener("webglcontextlost", contextLost);
  canvas.addEventListener("webglcontextrestored", contextRestored);
  // Keep the matching poster in place if any local asset fails. Start t at
  // zero only after every roof and texture is available for the first draw.
  void Promise.all([aerialReady, buildingsReady, centraalReady, carrierReady]).then(() => {
    assetsReady = true;
    visible();
  }).catch(error => console.warn("Could not load the Amsterdam scene", error));

  return {
    cover(on) {
      covered = on;
      wanted = on ? 0.1 * cruise : cruise;
      slow = counted = 0;
    },
    stop() {
      stopped = true;
      carrier?.dispose();
      bridge.dispose();
      effects.dispose();
      cancelAnimationFrame(raf);
      canvas.removeEventListener("webglcontextlost", contextLost);
      canvas.removeEventListener("webglcontextrestored", contextRestored);
      document.removeEventListener("visibilitychange", visible);
      ro.disconnect();
      buildings?.dispose();
      centraal?.dispose();
      layers.water.dispose();
      layers.quays.dispose();
      layers.lamps.dispose();
      skyTexture.dispose();
      aerialTexture.dispose();
      aerialMaterial.dispose();
      aerial.geometry.dispose();
      land.geometry.dispose();
      land.material.dispose();
      wet.dispose();
      quays.material.dispose();
      lampLight.dispose();
      renderer.dispose();
    },
  };
}
