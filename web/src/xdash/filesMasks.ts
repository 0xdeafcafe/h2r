// The backing masks as numbers, the Games screen's and the Settings home's
// (docs/live/web/xdash/games.md, "The Games screen", and
// docs/live/web/xdash/settings.md; the measurements in
// docs/live/web/notes/2026-11-30-games-backing-masks.md and
// 2026-11-30-xdash-settings.md). Retail shapes a
// backing (MK_BACKING) by a DXT3 mask texture's alpha on the mesh's UVs
// (materials.cpp CBackingMatInfo::Setup: alpha = the material's × the
// texture's). No texture ships (THIRD_PARTIES.md): each mask is its 50%
// contour as a polygon in the backing mesh's own x and z, a feather per edge
// (the width over which the alpha runs from 90% to 10% of the peak, across
// that edge) and the peak. The contour is maskshape.py's (50% of the peak,
// simplified to 2 texels); each edge's feather is measured along its normal
// at a quarter, a half and three quarters of its length (the median); both
// are carried into x and z through the mesh's UVs, triangle by triangle.
//
// [data] memory_files2.xip: NamePanel_Backing.xbx on MEM_L2_header_backing
// (default.xap:1266-1284), MemMetaBacking2.xbx on MEM_L2_meta_backinga
// (default.xap:1392-1410).

/** A mask: the polygon (x, z), one feather per edge (edge i runs from point
 * i to point i + 1, the last back to the first), and the peak alpha (0..1). */
export interface Mask {
  polygon: readonly (readonly [number, number])[];
  feather: readonly number[];
  peak: number;
}

/** The masks by the mesh they lie on. */
export const MASKS: Record<string, Mask> = {
  // NamePanel_Backing, 512 × 128 DXT3, peak 255. Its 50% contour is 25
  // points; the feather is 22-35 texels round most of it (1.0-1.8 units) and
  // 101-141 texels (4.2-5.6 units) down the long side at u 0.58-0.83, the
  // header's open end.
  MEM_L2_header_backing: {
    peak: 1,
    polygon: [[11.522, -0.783], [10.185, -2.37], [9.65, -2.774], [9.063, -2.921], [-5.085, -2.952], [-6.666, -2.287], [-8.238, -2.202], [-8.786, -2.006], [-8.901, -1.805], [-8.877, -1.482], [-9.134, -0.859], [-9.52, 0.167], [-9.428, 0.394], [-8.983, 0.62], [-7.591, 0.802], [-6.387, 0.679], [-5.002, 0.299], [1.688, 0.324], [2.714, 0.411], [4.301, 1.182], [4.887, 1.287], [10.608, 1.295], [11.25, 1.214], [11.571, 0.929], [11.681, -0.172]],
    feather: [1.099, 1.239, 1.244, 1.195, 1.667, 1.321, 4.76, 4.816, 4.743, 4.664, 5.616, 5.344, 4.318, 4.162, 4.576, 1.762, 1.374, 1.073, 1.116, 1.213, 1.019, 1.316, 1.695, 1.281, 1.22],
  },
  // MemMetaBacking2, 512 × 512 DXT3, peak 238. Flat at 238 over the whole
  // texture but its bottom right: the 50% contour is the texture's edge less
  // a notch there, which fades over 31-111 texels (0.5-1.7 units). The
  // border edges (feather 1-2 texels) lie outside the mesh's UVs.
  MEM_L2_meta_backinga: {
    peak: 238 / 255,
    polygon: [[14.916, -0.272], [14.857, -3.5], [5.688, -3.564], [5.35, -0.487], [5.35, 1.677], [5.406, 1.677], [5.707, 1.986], [5.359, 2.244], [5.367, 2.552], [5.61, 2.535], [6.071, 2.31], [6.395, 2.516], [7.086, 2.554], [7.401, 2.516], [14.86, 2.533]],
    feather: [0.016, 0.024, 0.019, 0.019, 0.765, 0.534, 1.446, 1.712, 1.351, 1.316, 0.918, 0.559, 0.553, 0.546, 0.019],
  },
  // settings_home_bgpanel, 512 × 512 DXT3, peak 238 (settings3.xip; the
  // Settings home's S_Home_panel_backing, default.xap:2160). Its 50% contour
  // is 32 points; the feather is 11-23 texels (0.3-1.7 units) round most of
  // it, 77 texels (4.8 units) on the lower-left lobe's long side, under the
  // meta tab.
  S_Home_panel_backing: {
    peak: 238 / 255,
    polygon: [[3.874, 13.794], [7.056, 14.027], [8.535, 15.495], [9.686, 16.638], [9.857, 16.561], [10.169, 16.286], [11.028, 15.47], [11.282, 15.131], [11.225, 6.331], [10.479, 5.14], [10.769, 1.282], [10.133, 0.633], [7.842, -1.487], [5.118, -1.501], [4.044, -0.495], [3.071, 0.287], [0.241, 0.322], [-0.953, 1.646], [-1.55, 1.987], [-1.878, 2.348], [-1.966, 2.7], [-1.945, 7.527], [-3.012, 8.938], [-3.123, 11.261], [-3.405, 11.844], [-3.847, 12.381], [-3.931, 12.718], [-3.93, 20.657], [-3.616, 21.168], [-2.569, 22.276], [-2.154, 22.135], [1.845, 13.728]],
    feather: [1.232, 0.902, 0.593, 0.515, 0.333, 0.292, 0.332, 0.36, 0.538, 0.549, 0.574, 0.698, 0.648, 0.319, 1.665, 0.487, 0.455, 0.426, 0.455, 0.524, 0.461, 0.428, 0.485, 0.471, 0.441, 0.481, 0.443, 0.582, 0.562, 0.609, 4.813, 1.41],
  },
};

/** The most points a mask's polygon has (the shader's array size). */
export const MASK_POINTS = 32;

/** The feather's half-width in smoothstep units: a smoothstep runs from 10%
 * to 90% over 0.6084 of its span, so a span of feather / 0.6084 centred on
 * the contour makes the 10%-90% run the measured feather. */
export const FEATHER_HALF = 0.5 / 0.6084;

const smoothstep = (a: number, b: number, x: number) => {
  const t = Math.min(1, Math.max(0, (x - a) / (b - a)));
  return t * t * (3 - 2 * t);
};

/** The mask's alpha at (x, z), as the backing shader computes it: the least
 * distance to an edge in units of that edge's feather, signed by whether the
 * point is inside, through a smoothstep, times the peak. */
export function maskAlpha(mask: Mask, x: number, z: number): number {
  const p = mask.polygon;
  let s = Infinity;
  let inside = false;
  for (let i = 0, j = p.length - 1; i < p.length; j = i++) {
    const [ax, az] = p[j]!, [bx, bz] = p[i]!;
    const ex = bx - ax, ez = bz - az;
    const t = Math.min(1, Math.max(0, ((x - ax) * ex + (z - az) * ez) / (ex * ex + ez * ez)));
    const d = Math.hypot(x - ax - ex * t, z - az - ez * t);
    s = Math.min(s, d / Math.max(mask.feather[j]!, 1e-3));
    if ((az > z) !== (bz > z) && x < ax + ((z - az) / (bz - az)) * ex) inside = !inside;
  }
  return mask.peak * smoothstep(-FEATHER_HALF, FEATHER_HALF, inside ? s : -s);
}
