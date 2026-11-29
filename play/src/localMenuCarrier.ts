import { AdditiveBlending, Group, Mesh, MeshStandardMaterial, RepeatWrapping, Texture, TextureLoader, Vector3 } from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { attenuateLight } from "./menuEffects";
import { CARRIER_SCALE, carrierPoint } from "./menuFlight";

/** Developer preview of an owner's mainmenu.map export (play/scripts/carrier.py). */
export async function loadLocalMenuCarrier() {
  const models = import.meta.glob<string>("../local/capital-ship.glb", { query: "?url", import: "default" });
  const url = await models["../local/capital-ship.glb"]?.();
  if (!url) return null;

  const { scene: model } = await new GLTFLoader().loadAsync(url);
  const group = new Group();
  group.position.copy(carrierPoint(0, 0, 0));
  group.scale.setScalar(CARRIER_SCALE);
  group.add(model);
  group.updateMatrixWorld(true);

  const beamOrigin = model.getObjectByName("beam")!.getWorldPosition(new Vector3());
  const textures = new Set<Texture>();
  const materials = new Set<MeshStandardMaterial>();
  let particles: Texture | null = null;
  model.traverse(object => {
    if (!(object instanceof Mesh)) return;
    for (const material of Array.isArray(object.material) ? object.material : [object.material]) {
      if (!(material instanceof MeshStandardMaterial)) continue;
      materials.add(material);
      for (const value of Object.values(material)) {
        if (value instanceof Texture) textures.add(value);
      }
      if (!material.name.startsWith("antigrav")) {
        // The menu grades the original hull to cobalt. Keep texture and light
        // contrast so the nearly black spine stays distinct from the shell.
        material.onBeforeCompile = shader => {
          shader.fragmentShader = shader.fragmentShader.replace("#include <opaque_fragment>", `
            float hullValue = dot(outgoingLight, vec3(.2126, .7152, .0722));
            outgoingLight = vec3(.75, 1.30, 5.60) * pow(max(hullValue, 0.), .64);
            #include <opaque_fragment>
          `);
        };
        continue;
      }
      material.onBeforeCompile = shader => {
        shader.fragmentShader = shader.fragmentShader.replace("#include <fog_fragment>", attenuateLight);
      };
      material.transparent = true;
      material.blending = AdditiveBlending;
      material.depthWrite = false;
      material.color.set("#8397ec");
      material.emissive.set("#708de8");
      material.opacity = 0.54;
      // Keep the top at its attachment. The bottom meets the Amstel's surface.
      object.geometry.computeBoundingBox();
      const bounds = object.geometry.boundingBox!;
      const top = bounds.max.y;
      object.scale.y = (top + group.position.y / group.scale.y) / (top - bounds.min.y);
      object.position.y = top * (1 - object.scale.y);
      if (material.name === "antigrav_effects2" && material.map) {
        particles = material.map;
        particles.wrapS = particles.wrapT = RepeatWrapping;
        particles.repeat.set(2, 6);
      }
    }
  });
  const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const flareFiles = import.meta.glob<string>("../local/cov-flak-*.png", { query: "?url", import: "default" });
  const loader = new TextureLoader();
  const flareMasks: Texture[] = [];
  if (!reduced) {
    for (const load of Object.values(flareFiles)) {
      try {
        const texture = await loader.loadAsync(await load());
        flareMasks.push(texture);
        textures.add(texture);
      } catch (error) {
        console.warn("Could not load local Covenant flare mask", error);
      }
    }
  }
  return {
    group, beamOrigin, hasLiftMesh: true, flareMasks,
    update() {
      if (particles && !reduced) particles.offset.y = -(performance.now() / 6250) % 1;
    },
    dispose() {
      group.removeFromParent();
      model.traverse(object => { if (object instanceof Mesh) object.geometry.dispose(); });
      for (const material of materials) material.dispose();
      for (const texture of textures) {
        texture.dispose();
        if (typeof ImageBitmap !== "undefined" && texture.image instanceof ImageBitmap) texture.image.close();
      }
    },
  };
}
