import {
  Group, Mesh, MeshBasicMaterial, PerspectiveCamera, PlaneGeometry,
  SRGBColorSpace, Texture, TextureLoader, Vector3,
} from "three";
import closeUrl from "../../docs/images/web-menu/carrier-close.webp?url";
import wideUrl from "../../docs/images/web-menu/carrier-wide.webp?url";
import { CARRIER_SCALE, CLOSE_EYE, CLOSE_TARGET, carrierPoint } from "./menuFlight";

const HALF_FOV = Math.tan(20 * Math.PI / 180);
const ASPECT = 1920 / 1080;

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

/** Public shots use transparent Studio renders. Both are placed at the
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
  const [wideMap, closeMap] = await Promise.all([loader.loadAsync(wideUrl), loader.loadAsync(closeUrl)]);
  const group = new Group();
  const beamOrigin = carrierPoint(-13.23318, -8.22952, 0);
  const closeDistance = CLOSE_EYE.distanceTo(CLOSE_TARGET);
  // Studio captures 40 degrees vertically; the city's lens is 50 degrees.
  const closeHeight = 2 * closeDistance * Math.tan(25 * Math.PI / 180) * 1.035;
  const close = plate(closeMap, closeHeight * ASPECT, closeHeight);
  close.position.copy(CLOSE_TARGET);
  close.lookAt(CLOSE_EYE);

  const wideHeight = 2 * 323.10 * CARRIER_SCALE * HALF_FOV;
  // The frame's transparent margins are trimmed to this native pixel rectangle.
  const box = { left: 273, top: 404, width: 1209, height: 247 };
  const wide = plate(wideMap, box.width * wideHeight / 1080, box.height * wideHeight / 1080);
  group.add(wide, close);
  // The transformed beam marker projects to (830,560) at this capture angle.
  // Align the photographed hull to the world-space emitter on every aspect ratio.
  const offset = new Vector3((box.left + box.width / 2 - 830) * wideHeight / 1080,
    (560 - box.top - box.height / 2) * wideHeight / 1080, 0);
  return {
    group, beamOrigin, hasLiftMesh: false,
    update(camera: PerspectiveCamera, closeShot: boolean) {
      wide.visible = !closeShot;
      close.visible = closeShot;
      if (closeShot) {
        // Overscan keeps the edges of the cropped hull offscreen as the eye trucks.
        close.scale.setScalar(1.30 * Math.max(1, camera.aspect / ASPECT));
      } else {
        const scale = Math.min(1, camera.aspect / 1.15);
        wide.scale.setScalar(scale);
        wide.quaternion.copy(camera.quaternion);
        wide.position.copy(offset).multiplyScalar(scale).applyQuaternion(wide.quaternion).add(beamOrigin);
      }
    },
    dispose() {
      for (const mesh of [wide, close]) {
        mesh.geometry.dispose();
        mesh.material.map?.dispose();
        mesh.material.dispose();
      }
    },
  };
}
