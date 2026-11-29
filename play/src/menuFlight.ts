// Metres west, up and north of Dam Square, in the PDOK renderer's frame.
import { Vector3 } from "three";
import { toLocal } from "./track";

const amstel = toLocal(52.3696, 4.8995);
export const CARRIER_CENTRE = new Vector3(-amstel.e, 246, amstel.n);
export const CARRIER_LENGTH = 860;
export const CARRIER_SCALE = CARRIER_LENGTH / 285.25;

/** Convert Studio's exported Y-up model coordinates to the Amstel scene. */
export function carrierPoint(x: number, y: number, z: number) {
  return new Vector3(x + 44, y, z).multiplyScalar(CARRIER_SCALE).add(CARRIER_CENTRE);
}
