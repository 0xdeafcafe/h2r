import {
  Group, Mesh, MeshBasicMaterial, PerspectiveCamera, PlaneGeometry,
  SRGBColorSpace, Texture, TextureLoader, Vector3,
} from "three";
import wideUrl from "../../docs/images/web-menu/carrier-wide.webp?url";
import { CARRIER_SCALE, carrierPoint } from "./menuFlight";

const HALF_FOV = Math.tan(20 * Math.PI / 180);

function plate(texture: Texture, width: number, height: number) {
  texture.colorSpace = SRGBColorSpace;
  const material = new MeshBasicMaterial({
    map: texture, transparent: true, depthWrite: false, fog: false, toneMapped: false,
  });
  // Bring the brightly lit Studio plate into the same moonlight as the rooftops.
  material.onBeforeCompile = shader => {
    shader.fragmentShader = shader.fragmentShader.replace("#include <map_fragment>", `
      #include <map_fragment>
      float hullLight = dot(diffuseColor.rgb, vec3(0.2126, 0.7152, 0.0722));
      diffuseColor.rgb = mix(diffuseColor.rgb, vec3(0.72, 0.88, 1.25) * hullLight, 0.58) * 0.78;
    `);
  };
  return new Mesh(new PlaneGeometry(width, height), material);
}

/** Public shots use transparent Studio renders. The hull is placed at the
 * photographed depth, so Amsterdam can pass in front of the distant hull. */
export async function loadMenuCarrier() {
  if (import.meta.env.DEV && new URLSearchParams(location.search).get("carrier") === "local") {
    try {
      const { loadLocalMenuCarrier } = await import("./localMenuCarrier");
      const local = await loadLocalMenuCarrier();
      if (local) return local;
    } catch (error) {
      console.warn("Could not preview the local carrier export", error);
    }
  }
  const loader = new TextureLoader();
  const wideMap = await loader.loadAsync(wideUrl);
  const group = new Group();
  const beamOrigin = carrierPoint(-13.23318, -8.22952, 0);
  const wideHeight = 2 * 323.10 * CARRIER_SCALE * HALF_FOV;
  // The frame's transparent margins are trimmed to this native pixel rectangle.
  const box = { left: 273, top: 404, width: 1209, height: 247 };
  const wide = plate(wideMap, box.width * wideHeight / 1080, box.height * wideHeight / 1080);
  group.add(wide);
  // The transformed beam marker projects to (830,560) at this capture angle.
  // Align the photographed hull to the world-space emitter on every aspect ratio.
  const offset = new Vector3((box.left + box.width / 2 - 830) * wideHeight / 1080,
    (560 - box.top - box.height / 2) * wideHeight / 1080, 0);
  return {
    group, beamOrigin, hasLiftMesh: false,
    update(camera: PerspectiveCamera) {
      // Keep the projected hull upright over its emitter as the flight circles it.
      const yaw = Math.atan2(camera.position.x - beamOrigin.x, camera.position.z - beamOrigin.z);
      wide.rotation.y = yaw;
      wide.position.copy(offset).applyQuaternion(wide.quaternion).add(beamOrigin);
    },
    dispose() {
      wide.geometry.dispose();
      wideMap.dispose();
      wide.material.dispose();
    },
  };
}
