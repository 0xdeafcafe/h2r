// Magere Brug (Amsterdam bridge 242), a twin timber drawbridge with nine
// passages. Its position, bank-to-bank span and bearing follow the crossing
// visible in the bundled PDOK orthophoto. Measurements are in metres.
import * as THREE from "three";
import { toLocal } from "./track";

export function magereBrug() {
  const frame = new THREE.Object3D();
  const up = new THREE.Vector3(0, 1, 0);
  const transforms: THREE.Matrix4[] = [];
  const colours: string[] = [];
  const paint = "#c3c7d2", pile = "#414558", iron = "#5d6376";
  function timber(a: [number, number, number], b: [number, number, number], width: number, depth: number, colour: string) {
    const start = new THREE.Vector3(...a), end = new THREE.Vector3(...b);
    const direction = end.clone().sub(start);
    frame.position.addVectors(start, end).multiplyScalar(0.5);
    frame.scale.set(width, direction.length(), depth);
    frame.quaternion.setFromUnitVectors(up, direction.normalize());
    frame.updateMatrix();
    transforms.push(frame.matrix.clone());
    colours.push(colour);
  }

  // Timber piled approaches rise to the central navigation opening.
  const height = (x: number) => 3.25 - 0.025 * Math.max(0, Math.abs(x) - 5);
  const spans = [-42, -33, -24, -15, -5, 5, 15, 24, 33, 42];
  for (let i = 1; i < spans.length; i++) {
    const a = spans[i - 1]!, b = spans[i]!;
    timber([a, height(a), 0], [b, height(b), 0], 0.42, 6.6, "#635e68");
    for (const side of [-3.15, 3.15]) {
      timber([a, height(a) + 1.15, side], [b, height(b) + 1.15, side], 0.12, 0.13, paint);
      timber([a, height(a) + 0.6, side], [b, height(b) + 0.6, side], 0.08, 0.1, paint);
      for (let x = a; x < b; x += (b - a) / 4) {
        timber([x, height(x), side], [x, height(x) + 1.2, side], 0.13, 0.13, paint);
      }
      if (i < spans.length - 1) {
        timber([b, -1, side], [b, height(b), side], 0.55, 0.52, pile);
        timber([b, 0.15, side], [b - 2.4, height(b) - 0.2, side], 0.22, 0.26, pile);
        timber([b, 0.15, side], [b + 2.4, height(b) - 0.2, side], 0.22, 0.26, pile);
      }
    }
  }
  // Each leaf hangs from two balance beams on opposite sides of the road.
  for (const bank of [-1, 1]) {
    const pivot = 5.6 * bank, heel = 10.9 * bank, tip = 0.65 * bank;
    for (const side of [-3.35, 3.35]) {
      timber([pivot, 3.15, side], [pivot, 9.4, side], 0.55, 0.48, paint);
      timber([9.5 * bank, 3.18, side], [pivot, 7.35, side], 0.28, 0.34, paint);
      timber([heel, 8.65, side], [tip, 10.15, side], 0.47, 0.40, paint);
      timber([tip, 10.1, side], [tip, 3.45, side], 0.095, 0.095, iron);
    }
    timber([pivot, 9.1, -3.6], [pivot, 9.1, 3.6], 0.56, 0.52, paint);
    timber([heel, 8.7, -3.6], [heel, 8.7, 3.6], 0.8, 0.63, paint);
  }

  const geometry = new THREE.BoxGeometry();
  const material = new THREE.MeshLambertMaterial();
  const mesh = new THREE.InstancedMesh(geometry, material, transforms.length);
  const colour = new THREE.Color();
  for (let i = 0; i < transforms.length; i++) {
    mesh.setMatrixAt(i, transforms[i]!);
    mesh.setColorAt(i, colour.set(colours[i]!));
  }
  const crossing = toLocal(52.36356, 4.90225);
  mesh.position.set(-crossing.e, 0, crossing.n);
  mesh.rotation.y = 0.31;
  mesh.name = "Magere Brug";
  mesh.computeBoundingSphere();
  return { mesh, dispose() {
    mesh.dispose();
    geometry.dispose();
    material.dispose();
  } };
}
