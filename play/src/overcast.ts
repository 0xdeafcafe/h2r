// A low cloud ceiling over Amsterdam. Bake the sky once so a covered sky
// costs just a texture sample on a phone. Fog and sky meet at the horizon.
import * as THREE from "three";

export function overcast(horizon: THREE.Color): THREE.DataTexture {
  const width = 512, height = 256;
  const pixels = new Uint8Array(width * height * 4);
  const horizonSrgb = horizon.clone().convertLinearToSRGB().multiplyScalar(255);
  // A repeating noise field wraps at the panorama seam. The seed keeps the
  // same cloud formations in successive shots.
  const lattice = new Float32Array(64 * 64);
  let seed = 419;
  for (let i = 0; i < lattice.length; i++) {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    lattice[i] = seed / 4294967296;
  }
  const noise = (x: number, y: number) => {
    const ix = Math.floor(x), iy = Math.floor(y);
    const fx = x - ix, fy = y - iy;
    const u = fx * fx * (3 - 2 * fx), v = fy * fy * (3 - 2 * fy);
    const a = lattice[(iy & 63) * 64 + (ix & 63)]!;
    const b = lattice[(iy & 63) * 64 + ((ix + 1) & 63)]!;
    const c = lattice[((iy + 1) & 63) * 64 + (ix & 63)]!;
    const d = lattice[((iy + 1) & 63) * 64 + ((ix + 1) & 63)]!;
    return (a + u * (b - a)) * (1 - v) + (c + u * (d - c)) * v;
  };
  for (let y = 0; y < height; y++) {
    const elevation = Math.max(0, Math.sin(Math.PI * (y / (height - 1) - 0.5)));
    const sky = THREE.MathUtils.smoothstep(elevation, 0.005, 0.20);
    // Rays which graze the cloud deck see more distant, compressed layers.
    const reach = Math.sqrt(1 - elevation * elevation) / (0.16 + elevation);
    for (let x = 0; x < width; x++) {
      const azimuth = 2 * Math.PI * x / width;
      const east = Math.cos(azimuth) * reach, north = Math.sin(azimuth) * reach;
      const warp = 1.7 * noise(east * 0.9 + 7, north * 0.7);
      const cloud = 0.50 * noise(east * 1.1 + warp, north * 3.2)
        + 0.27 * noise(east * 3.5, north * 6.8 + warp)
        + 0.16 * noise(east * 9 + warp, north * 15)
        + 0.07 * noise(east * 21, north * 31);
      const value = THREE.MathUtils.smoothstep(cloud, 0.26, 0.76);
      // Cool light slips under the deck from the south-west. The far
      // roofs are silhouetted against it before the sky turns indigo.
      const breakInCloud = Math.exp(-((elevation - 0.074) ** 2) / 0.004)
        * (0.2 + 0.8 * Math.max(0, Math.cos(azimuth - 1.68)) ** 3);
      const silver = sky * breakInCloud * (0.36 + 0.64 * value);
      const i = 4 * (y * width + x);
      pixels[i] = (1 - sky) * horizonSrgb.r + sky * (29 + 47 * value) + 31 * silver;
      pixels[i + 1] = (1 - sky) * horizonSrgb.g + sky * (37 + 56 * value) + 34 * silver;
      pixels[i + 2] = (1 - sky) * horizonSrgb.b + sky * (69 + 70 * value) + 29 * silver;
      pixels[i + 3] = 255;
    }
  }
  const texture = new THREE.DataTexture(pixels, width, height);
  texture.mapping = THREE.EquirectangularReflectionMapping;
  texture.colorSpace = THREE.SRGBColorSpace;
  texture.minFilter = texture.magFilter = THREE.LinearFilter;
  texture.needsUpdate = true;
  return texture;
}
