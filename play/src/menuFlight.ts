// Metres west, up and north of Dam Square, in the PDOK renderer's frame.
import { MathUtils, Vector3 } from "three";
import { toLocal } from "./track";

const amstel = toLocal(52.3696, 4.8995);
export const CARRIER_CENTRE = new Vector3(-amstel.e, 246, amstel.n);
export const CARRIER_LENGTH = 860;
export const CARRIER_SCALE = CARRIER_LENGTH / 285.25;

/** Convert Studio's exported Y-up model coordinates to the Amstel scene. */
export function carrierPoint(x: number, y: number, z: number) {
  return new Vector3(x + 44, y, z).multiplyScalar(CARRIER_SCALE).add(CARRIER_CENTRE);
}

/** Stage the IJ and upriver approaches when the hull lies ahead. Return to the
 * canal early enough to clear the enormous underside on the Amstel crossing. */
export function frameCarrier(eye: Vector3, target: Vector3) {
  const x = CARRIER_CENTRE.x - eye.x, z = CARRIER_CENTRE.z - eye.z;
  const forwardX = target.x - eye.x, forwardZ = target.z - eye.z;
  const distance = Math.hypot(x, z), reach = Math.hypot(forwardX, forwardZ);
  const alignment = (x * forwardX + z * forwardZ) / (distance * reach || 1);
  const weight = MathUtils.smoothstep(alignment, 0.55, 0.91)
    * MathUtils.smoothstep(distance, 430, 820)
    * (1 - MathUtils.smoothstep(distance, 1860, 2090));
  // Blend equal-length sightlines so the distant hull cannot snap the gaze
  // away from the water. Its centre sits above the horizon's upper third.
  const scale = reach / Math.max(1, distance);
  target.x = MathUtils.lerp(target.x, eye.x + x * scale, weight);
  target.z = MathUtils.lerp(target.z, eye.z + z * scale, weight);
  target.y = MathUtils.lerp(target.y, eye.y + (CARRIER_CENTRE.y - eye.y) * scale - 0.13 * reach, weight);
}
