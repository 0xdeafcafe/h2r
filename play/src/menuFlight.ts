// Metres west, up and north of Dam Square, in the PDOK renderer's frame.
import { PerspectiveCamera, Vector3 } from "three";
import { toLocal } from "./track";

const amstel = toLocal(52.3696, 4.8995);
export const CARRIER_CENTRE = new Vector3(-amstel.e, 246, amstel.n);
export const CARRIER_LENGTH = 860;
export const CARRIER_SCALE = CARRIER_LENGTH / 285.25;

/** Convert Studio's exported Y-up model coordinates to the Amstel scene. */
export function carrierPoint(x: number, y: number, z: number) {
  return new Vector3(x + 44, y, z).multiplyScalar(CARRIER_SCALE).add(CARRIER_CENTRE);
}

export const CLOSE_TARGET = carrierPoint(-154, -9, 8);
export const CLOSE_EYE = carrierPoint(-111.28, 57.47, 58.92);
const closeLook = new Vector3();
const cameraRight = new Vector3().subVectors(CLOSE_TARGET, CLOSE_EYE).cross(new Vector3(0, 1, 0)).normalize();

/** The establishing shot looks up the Amstel from Magere Brug. The close
 * shot uses the camera fitted to the retail main-menu model in Studio. */
export function carrierCamera(camera: PerspectiveCamera, seconds: number, close: boolean) {
  // Traverse each shot at a steady speed, even while the title is waiting.
  const drift = Math.sin(seconds * 0.052);
  const { x, z } = CARRIER_CENTRE;
  if (close) {
    camera.position.copy(CLOSE_EYE);
    camera.position.addScaledVector(cameraRight, 64 * drift);
    camera.position.y -= 19 * drift;
    closeLook.copy(CLOSE_TARGET).addScaledVector(cameraRight, 28 * drift);
    // A portrait crop keeps the bow in frame.
    const shift = -150 * Math.max(0, 1 - camera.aspect);
    camera.position.addScaledVector(cameraRight, shift);
    closeLook.addScaledVector(cameraRight, shift);
    camera.lookAt(closeLook);
  } else {
    camera.position.set(x - 215 + 45 * drift, 15 + 18 * drift, z - 750 + 168 * drift);
    camera.lookAt(x - 112 + 365 * Math.max(0, 1 - camera.aspect), 46 + 17 * drift, z);
  }
  camera.updateMatrixWorld();
}
