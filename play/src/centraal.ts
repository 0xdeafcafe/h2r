// Centraal's four surveyed canopies (play/scripts/centraal.py), facing the IJ.
import { Matrix4, Mesh, MeshStandardMaterial } from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { MeshoptDecoder } from "three/addons/libs/meshopt_decoder.module.js";

type Shader = Parameters<MeshStandardMaterial["onBeforeCompile"]>[0];

// RD (121741, 488205) and the local shed axes in the Dam Square scene frame.
const west = -417.588, north = 845.827;
const alongX = -.865614, alongZ = -.501217, acrossX = .501304, acrossZ = -.865465;

/** Remove the simplified city roofs above platform level within the four
 * surveyed shed footprints. The original structure remains under the canopy. */
export function maskCentraalRoofs(shader: Shader) {
  shader.fragmentShader = shader.fragmentShader.replace("#include <alphatest_fragment>", `
    #include <alphatest_fragment>
    if (vWorld.y > 6.0 && abs(vWorld.z - 705.0) < 220.0 && abs(vWorld.x + 530.0) < 225.0) {
      vec2 station = vWorld.xz - vec2(${west}, ${north});
      float s = dot(station, vec2(${alongX}, ${alongZ}));
      float t = dot(station, vec2(${acrossX}, ${acrossZ}));
      bool bus = s > -1.0 && s < 361.0 && t > -1.0 && t <= 54.0;
      bool northSheds = s > -3.0 && s < 356.0 && t > 54.0 && t <= 109.0;
      bool southShed = s > 54.0 && s < 356.0 && t > 109.0 && t < 157.0;
      if (bus || northSheds || southShed) discard;
    }
  `);
}

export async function loadCentraal(atmosphere?: (shader: Shader) => void) {
  const loader = new GLTFLoader().setMeshoptDecoder(MeshoptDecoder);
  const { scene } = await loader.loadAsync("/centraal-roofs.glb");
  scene.applyMatrix4(new Matrix4().set(
    alongX, 0, acrossX, west,
    0, 1, 0, 0,
    alongZ, 0, acrossZ, north,
    0, 0, 0, 1,
  ));
  // The same night light as the surrounding city, with the IJ-side glass
  // and the long platform skylights retaining some reflected sky.
  const materials = new Set<MeshStandardMaterial>();
  scene.traverse(object => {
    if (!(object instanceof Mesh)) return;
    if (!object.geometry.attributes.normal) object.geometry.computeVertexNormals();
    const material = object.material as MeshStandardMaterial;
    material.color.set("#e3ebff");
    material.roughness = 0.35;
    material.metalness = 0.10;
    material.emissive.set("#718ebc");
    material.emissiveMap = material.map;
    if (atmosphere) material.onBeforeCompile = atmosphere;
    materials.add(material);
  });
  return {
    scene,
    dispose() {
      scene.removeFromParent();
      scene.traverse(object => { if (object instanceof Mesh) object.geometry.dispose(); });
      for (const material of materials) {
        const texture = material.map;
        texture?.dispose();
        if (typeof ImageBitmap !== "undefined" && texture?.image instanceof ImageBitmap) texture.image.close();
        material.dispose();
      }
    },
  };
}
