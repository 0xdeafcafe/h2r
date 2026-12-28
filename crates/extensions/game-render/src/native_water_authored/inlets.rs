//! Incursion's opening beach and two banks in each of four destination slots.
//! Bind all candidates once with the BSP. The published landmark and fully formed
//! ground select a sheet. Terrain depth shapes the shoreline.
//! Ick brief 80e7eae959ca, forerunner-terrain (article, no approved cards).
use super::{Pack, Texture, authored, surfaces};
use agent::hot::{instances::Instance, patches::Patch};
use agent_proto::hot::{COAST_BOUNDS, ISLAND_HALF, ISLAND_U, ISLAND_V, SEA_LEVEL};
use level_packs::water_pack::{Surface, param};
use native_render::water::reference;
use native_render::world::Aabb;
use sim_collision::patches::{CELL, CELLS, Grid};
use std::sync::atomic::{AtomicU32, Ordering};

// One byte per sheet family. Within each byte, each pair is south, north.
pub(crate) type Mask = u32;
const RIVER: u8 = 8;
pub(super) const COAST: u8 = 16;
const OPEN: u8 = COAST + 8;
pub(super) const BEACH: u8 = OPEN + 2;
const BACKDROP: u8 = BEACH + 1;
const COUNT: u8 = BACKDROP + 1;
const LOCAL: Mask = ((1 << OPEN) - 1) | (1 << BEACH);
const HORIZON: f32 = 4096.;

pub(crate) fn has_ocean(mask: Mask) -> bool {
    mask & (1 << BACKDROP) != 0
}

// Each bank shares one offshore mesh. Only the near strip belongs to a
// particular destination, so neighbouring seas cannot overlap at z=0.
fn with_ocean(mask: Mask) -> Mask {
    let south = Mask::from(mask & ((0x55 << COAST) | (1 << BEACH)) != 0);
    let north = Mask::from(mask & (0xaa << COAST) != 0);
    mask | (south << OPEN) | (north << (OPEN + 1)) | ((south | north) << BACKDROP)
}

pub(crate) fn without_slot(mask: Mask, slot: u8) -> Mask {
    let remove = if slot == 0 {
        1 << BEACH
    } else {
        let banks: Mask = 3 << (2 * (slot - 1));
        banks | (banks << RIVER) | (banks << COAST)
    };
    let remaining = mask & !remove;
    remaining & with_ocean(remaining & LOCAL)
}

/// Height for the sand on this particular bank, including the offshore
/// tiles. The ocean on an adjacent slot must not wet an inland valley.
pub(crate) fn waterline(mask: Mask, slot: u8, north: bool) -> Option<f32> {
    if slot == 0 {
        return (!north && mask & (1 << BEACH) != 0).then_some(SEA_LEVEL);
    }
    if !(1..=4).contains(&slot) {
        return None;
    }
    let bit = 2 * (slot - 1) + u8::from(north);
    [RIVER, COAST, 0].into_iter().map(|family| family + bit)
        .find(|i| mask & (1 << i) != 0)
        .map(|i| bounds(i).min[2])
}

pub(super) fn bounds(i: u8) -> Aabb {
    if i == BEACH {
        return Aabb {
            min: [-32., -COAST_BOUNDS[3], SEA_LEVEL],
            max: [224., -20., SEA_LEVEL],
        };
    }
    if i == BACKDROP {
        return Aabb {
            min: [-HORIZON, -HORIZON, SEA_LEVEL],
            max: [HORIZON, HORIZON, SEA_LEVEL],
        };
    }
    let x = 224. + 256. * f32::from((i % RIVER) / 2);
    let (start, end, near, far, height) = if i >= OPEN {
        (
            -HORIZON - x,
            HORIZON - x,
            COAST_BOUNDS[3],
            HORIZON,
            SEA_LEVEL,
        )
    } else if i >= COAST {
        let [west, south, east, north] = COAST_BOUNDS;
        (west, east, south, north, SEA_LEVEL)
    } else if i < RIVER {
        (68., 166., 15., 62., SEA_LEVEL)
    } else {
        (70., 172., 53., 75., -5.5)
    };
    let (a, b) = if i % 2 == 0 {
        (-far, -near)
    } else {
        (near, far)
    };
    Aabb {
        min: [x + start, a, height],
        max: [x + end, b, height],
    }
}

// Bend the wind rows on scales longer than the 16-unit mesh spacing.
// Evaluate in world space so the near sheet, the offshore sheet and a
// returning section agree exactly. Contact ripples still use world XY.
fn ocean_uv(x: f32, y: f32) -> [f32; 2] {
    let along = x + 1.65 * (0.039 * x + 0.077 * y).sin();
    let across = y + 0.15 * x + 1.9 * (0.082 * x - 0.033 * y).sin()
        + 1.55 * (0.022 * x + 0.044 * y).sin();
    [along * authored::UV_PER_UNIT, across * authored::UV_PER_UNIT]
}

// How much sand can be seen through the distant shoal. Keep the two
// beaches clear and let long, uneven tongues of sand run into deeper
// colour. The full width of the support still carries the wheels.
fn shoal_colour(x: f32, y: f32) -> [f32; 2] {
    let v = y.abs();
    let slot = ((x - 224. - ISLAND_U) / 256.).round().clamp(0., 3.);
    let u = x - (224. + 256. * slot + ISLAND_U);
    let smooth = |t: f32| {
        let t = t.clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let bend = 8. * (0.051 * y + slot).sin() + 4. * (0.093 * v - slot).cos();
    let width = 46. + 5. * (0.067 * v + slot).sin();
    let spine = 1. - smooth((u - bend).abs() / width);
    let sand = spine * (0.32 + 0.13 * (0.083 * v + 0.041 * u).sin());
    let beach = 1. - smooth((v - COAST_BOUNDS[3] + 32.) / 32.);
    let landing = 1. - smooth(((v - ISLAND_V).hypot(u) - ISLAND_HALF) / 24.);
    let inside = (COAST_BOUNDS[3] - v).max(ISLAND_HALF - (v - ISLAND_V).abs().max(u.abs()));
    [sand + (1. - sand) * beach.max(landing), inside]
}

// Water fog, shadows and ripple displacement are vertex inputs. A single
// quad spanning the horizon would fog out even the water under the wheels.
// Put identical vertices on both sides of the v=96 seam. Beyond the
// playable banks spread the grid out toward the horizon.
fn ocean_mesh(sheet: &mut Surface) {
    let (lo, hi) = sheet.bounds().unwrap();
    let mut xs = vec![lo[0]];
    // The opening cove joins the same southern sheet as the later coasts.
    // Subdivide both sides of that seam at identical world coordinates.
    if lo[1] < 0. {
        for i in -2..=14 {
            let x = 16. * i as f32;
            if x > lo[0] && x < hi[0] {
                xs.push(x);
            }
        }
    }
    for slot in 0..4 {
        let x = 224. + 256. * slot as f32;
        let mut u = COAST_BOUNDS[0];
        while u <= COAST_BOUNDS[2] {
            if x + u > lo[0] && x + u < hi[0] {
                xs.push(x + u);
            }
            u += 16.;
        }
    }
    xs.push(hi[0]);
    let mut ys = vec![lo[1]];
    let end = ISLAND_V + 4. * ISLAND_HALF;
    let mut y = -end;
    while y <= end {
        if y > lo[1] && y < hi[1] {
            ys.push(y);
        }
        y += 16.;
    }
    ys.push(hi[1]);
    mesh(sheet, &xs, &ys, ocean_uv);
    // The generated ocean has no painted shape or watercolour map.
    // Carry sand clarity and distance inside the terrain boundary.
    for v in &mut sheet.vertices {
        let [x, y, _] = v.position;
        v.water[6..8].copy_from_slice(&shoal_colour(x, y));
    }
}

// The river's four original corners are all far from a wader. Sample
// shadow, contact displacement and the distance fade along the channel.
// Shear both ripple layers with the current. Contact UVs stay in world XY.
fn river_mesh(sheet: &mut Surface) {
    let (lo, hi) = sheet.bounds().unwrap();
    let axis = |k: usize| {
        let n = ((hi[k] - lo[k]) / 2.).ceil() as usize;
        let mut points: Vec<_> = (0..n).map(|i| lo[k] + 2. * i as f32).collect();
        points.push(hi[k]);
        points
    };
    mesh(sheet, &axis(0), &axis(1), |x, y| {
        let along = x + 0.38 * (0.17 * x + 0.29 * y).sin();
        let across = y + 0.65 * (0.21 * x + 0.09 * y).sin() + 0.18 * (0.59 * x - 0.37 * y).sin();
        [along * authored::UV_PER_UNIT, across * authored::UV_PER_UNIT]
    });
}

fn mesh(sheet: &mut Surface, xs: &[f32], ys: &[f32], uv: impl Fn(f32, f32) -> [f32; 2]) {
    let mut vertex = sheet.vertices[0];
    sheet.vertices.clear();
    sheet.triangles.clear();
    let stride = xs.len() as u32;
    for (r, &y) in ys.iter().enumerate() {
        for (c, &x) in xs.iter().enumerate() {
            vertex.position[0] = x;
            vertex.position[1] = y;
            vertex.uv = uv(x, y);
            let i = sheet.vertices.len() as u32;
            sheet.vertices.push(vertex);
            if r > 0 && c > 0 {
                sheet
                    .triangles
                    .extend([[i - stride - 1, i - stride, i], [i - stride - 1, i, i - 1]]);
            }
        }
    }
}

// Never take ownership of an identical surface placed by a package.
pub(crate) struct Inlets {
    placed: Mask,
    pub(crate) only_inlets: bool,
    active: AtomicU32,
    pub(crate) effects: super::interaction::generated::Effects,
}

impl Inlets {
    pub(crate) fn bind(
        pack: &mut Pack,
        textures: &mut Vec<Texture>,
        mut slopes: Option<crate::native_water_h2::Bump>,
    ) -> Self {
        let only_inlets = pack.surfaces.is_empty();
        let mut doc = authored::Doc::default();
        let mut placed = 0;
        let mut backdrop = None;
        let first = pack.surfaces.len();
        let mut coast_start = first;
        for i in 0..COUNT {
            let b = bounds(i);
            if pack
                .surfaces
                .iter()
                .any(|s| s.bounds() == Some((b.min, b.max)))
            {
                placed |= 1 << i;
                continue;
            }
            let id = format!("incursion-inlet-{i}");
            if i < COAST {
                coast_start += 1;
            }
            let sheet = authored::Placed {
                id,
                rect: [b.min[0], b.min[1], b.max[0], b.max[1]],
                height: b.min[2],
                look: authored::PLAIN.into(),
            };
            if i == BACKDROP {
                backdrop = Some(sheet);
            } else {
                doc.styles
                    .insert(format!("placed:{}", sheet.id), "halo2".into());
                doc.surfaces.push(sheet);
            }
        }
        let start = pack.looks.len();
        let installed = slopes.is_some();
        let (done, _, extra) = surfaces::apply_with(
            pack, &doc, &crate::native_water_h2::plain_look, surfaces::Unchosen::AsMade, None,
            |style, first| (style == "halo2").then(|| super::styles::halo2(first, slopes.take())),
        );
        for why in done.skipped {
            logging::warn!(target: "native_world", "Incursion inlet omitted: {why}");
        }
        // The pool preset always shows the entire bed. Use the scene depth
        // to lose it gradually across the shingle and into the channel.
        // A vertex depth alone misses the shoreline between corners.
        for look in &mut pack.looks[start..] {
            *look = surfaces::freshwater(look);
            // Keep the preset's sky cube. A planar mirror built from all
            // candidates would cover even the unpublished parts of the map.
            look.options.cube_reflection = true;
            look.name = native_render::water::SCENE_REFLECTION_LOOK.into();
            // #3C6E6A in the brief is a screen target. Undo the water
            // pass's tone curve for the body under neutral daylight.
            let deep = [0x3c, 0x6e, 0x6a].map(|c: u8| {
                reference::from_screen(f32::from(c) / 255.) / crate::native_water_h2::EXPOSURE
            });
            let p = &mut look.params;
            p[param::WATER_COLOR_PURE..param::WATER_COLOR_PURE + 3].copy_from_slice(&deep);
            // Stretch the main ripple along the long axis of both cuts.
            // The crossing layer keeps its smaller, independent scale.
            p[param::SLOPE_XFORM..param::SLOPE_XFORM + 2].copy_from_slice(&[0.43, 0.79]);
        }
        // Leave authored surfaces alone, even at matching bounds.
        for sheet in pack.surfaces.iter_mut().take(coast_start).skip(first) {
            if sheet.vertices.first().is_some_and(|v| v.position[2] < SEA_LEVEL) {
                river_mesh(sheet);
            }
        }
        // The ocean shares the reflection and ripple maps with the gorge.
        // The small pool ripples disappear into the distance on the drive.
        // Cross the wind with a second swell at a different scale and speed.
        if let Some(first) = pack.surfaces.get(coast_start)
            && let Ok(index) = u16::try_from(pack.looks.len())
        {
            let mut ocean = pack.looks[usize::from(first.look)].clone();
            ocean.name = native_render::water::COAST_LOOK.into();
            let p = &mut ocean.params;
            // Both wind fields read the same installed normal map. At full
            // strength their combined slopes turn away from a low driver.
            if installed {
                p[param::SLOPE_RANGE..param::SLOPE_RANGE + 2].fill(0.48);
            }
            p[param::SLOPE_XFORM..param::SLOPE_XFORM + 2].copy_from_slice(&[0.24, 0.53]);
            p[param::SLOPE_SCROLL..param::SLOPE_SCROLL + 2].copy_from_slice(&[-0.012, 0.024]);
            p[param::LAYER..param::LAYER + param::LAYER_FLOATS]
                .copy_from_slice(&[0.71, 0.39, 0.31, 0.14, 0.027, -0.013, 0.46]);
            p[param::WATER_MURKINESS] = 0.86;
            p[param::WATER_COLOR_PURE] *= 0.74;
            p[param::WATER_COLOR_PURE + 2] *= 1.24;
            pack.looks.push(ocean);
            for sheet in &mut pack.surfaces[coast_start..] {
                sheet.look = index;
                ocean_mesh(sheet);
            }
            // Fill only clear depth past the end of the published ground
            // and the view's far clip. These two triangles share the
            // sea's light and maps, never its contacts.
            if let (Some(sheet), Some(next)) = (backdrop, index.checked_add(1)) {
                let mut horizon = pack.looks[usize::from(index)].clone();
                horizon.name = native_render::water::COAST_BACKDROP_LOOK.into();
                pack.looks.push(horizon);
                pack.surfaces.push(authored::surface_of(&sheet, next));
            }
        }
        // The ocean bitmap has stronger slopes than the pool preset. Reduce
        // the wind and sky on the sheltered cuts after cloning the open sea.
        // Keep contact ripples independent of the wind.
        if installed {
            for look in &mut pack.looks[start..] {
                if look.name == native_render::water::SCENE_REFLECTION_LOOK {
                    let p = &mut look.params;
                    p[param::SLOPE_RANGE..param::SLOPE_RANGE + 2].fill(0.18);
                    p[param::REFLECTION_COEFFICIENT] = 0.41;
                }
            }
        }
        textures.extend(extra);
        let add_wakes = pack.looks.len() > start && pack.ripples.is_none();
        if add_wakes {
            super::interaction::bind_pattern(pack, textures);
            // Only extend the texture we just created. A package can
            // supply a single layer with its own artwork.
            super::interaction::generated::add_wakes(textures.last_mut().unwrap());
        }
        Self {
            placed,
            only_inlets,
            active: AtomicU32::new(0),
            effects: super::interaction::generated::Effects::new(add_wakes),
        }
    }

    pub(crate) fn publish(&self, mask: Mask) {
        self.active.store(mask, Ordering::Release);
    }

    pub(crate) fn snapshot(&self) -> Mask {
        self.placed | with_ocean(self.active.load(Ordering::Acquire))
    }

    pub(crate) fn generated(&self, mask: Mask) -> Mask {
        // Effects keep a slot-local identity, including on the shared ocean.
        mask & !self.placed & LOCAL
    }
}

pub(crate) fn visible(mask: Mask, b: &Aabb) -> bool {
    !(0..COUNT).any(|i| mask & (1 << i) == 0 && *b == bounds(i))
}

// The sheet ends on grid lines. If an edit cuts through its rim, hide it
// instead of showing the straight end of the water above the new ground.
fn buried(grid: &Grid, b: Aabb, open: bool) -> bool {
    let (lo, _) = grid.bounds();
    let x = [b.min[0], b.max[0]].map(|x| ((x - lo[0]) / CELL) as i32);
    let y = [b.min[1], b.max[1]].map(|y| ((y - lo[1]) / CELL) as i32);
    let samples = |[a, z]: [i32; 2]| a.max(0)..=z.min(CELLS as i32);
    for c in x {
        if (0..=CELLS as i32).contains(&c)
            && samples(y).any(|r| grid.z(c as usize, r as usize) <= b.min[2])
        {
            return false;
        }
    }
    for (r, edge) in y.into_iter().zip([b.min[1], b.max[1]]) {
        if open && edge.abs() == COAST_BOUNDS[3] {
            continue;
        }
        if (0..=CELLS as i32).contains(&r)
            && samples(x).any(|c| grid.z(c as usize, r as usize) <= b.min[2])
        {
            return false;
        }
    }
    true
}

const TILE: f32 = CELLS as f32 * CELL;

// The mouth lies on the final sample of the last dry-land tile. Sample
// from inside the bank on both signs, never from a hypothetical next row.
fn submerged(patches: &[Patch], slot: u8, x: f32, y: f32) -> bool {
    let at = [
        (x / TILE).floor() as i32,
        ((y - y.signum() * CELL) / TILE).floor() as i32,
    ];
    patches.iter().any(|p| {
        if p.grid.at != at || crate::instance_draw::incursion_ground(&p.id) != Some(slot) {
            return false;
        }
        let c = ((x - at[0] as f32 * TILE) / CELL) as usize;
        let r = ((y - at[1] as f32 * TILE) / CELL) as usize;
        p.grid.z(c, r) < SEA_LEVEL
    })
}

// Legacy inlets and the gorge span 4 × 2 tiles. The coast spans 6 × 3.
// Track occupied cells, not the number of submitted patches, so a duplicate
// cannot hide a missing tile or expose a straight water edge.
fn covered(patches: &[Patch], slot: u8, sheet: Aabb, open: bool) -> bool {
    let [west, south, _] = sheet.min.map(|v| (v / TILE).floor() as i32);
    let [east, north, _] = sheet.max.map(|v| (v / TILE).ceil() as i32);
    let width = east - west;
    let mut cells = 0u32;
    for p in patches {
        let [cx, cy] = p.grid.at;
        if (west..east).contains(&cx)
            && (south..north).contains(&cy)
            && p.solid
            && p.reveal == 1.
            && p.grid.holes == [0; CELLS]
            && crate::instance_draw::incursion_ground(&p.id) == Some(slot)
            && buried(&p.grid, sheet, open)
        {
            cells |= 1 << ((cy - south) * width + (cx - west));
        }
    }
    cells == (1 << (width * (north - south))) - 1
}

/// The first hull carries the landmark footprint. Its slot and bank must
/// agree with the grid, including after a replacement.
pub(crate) fn active(instances: &[Instance], patches: &[Patch]) -> Mask {
    let mut mask = 0;
    // The opening has no pier. Require the beach palette, an open mouth
    // and all 24 solid tiles before exposing this bank to the ocean.
    if patches.iter().any(|p| p.id == "live.0.ground.1.-2"
        && p.materials.iter().any(|m| m == agent_proto::hot::BEACH_SAND))
        && submerged(patches, 0, 48., -COAST_BOUNDS[3])
        && covered(patches, 0, bounds(BEACH), true)
    {
        mask |= 1 << BEACH;
    }
    for instance in instances {
        let Some((slot, part)) = instance
            .id
            .strip_prefix("live.")
            .and_then(|id| id.split_once('.'))
        else {
            continue;
        };
        let [n @ b'1'..=b'4'] = *slot.as_bytes() else {
            continue;
        };
        let slot = n - b'0';
        let (offset, start, end, near, far) = match part {
            "pier:0" => (0, 116., 128., 12., 48.),
            // The gorge's lower stores slab is fixed at (148, ±48),
            // 19 by 11 WU. The roof's hull order varies with the design.
            "stores_floor:0" => (RIVER, 138.5, 157.5, 42.5, 53.5),
            _ => continue,
        };
        let mut slab = Aabb::EMPTY;
        for &p in instance
            .hulls
            .iter()
            .take(1)
            .flat_map(|h| &h.faces)
            .flat_map(|f| &f.ring)
        {
            slab.add(p);
        }
        let x = 224. + 256. * f32::from(slot - 1);
        let north = slab.min[1] > 0.;
        let (lo, hi) = if north { (near, far) } else { (-far, -near) };
        if (slab.min[0] - x - start).abs() > 0.01
            || (slab.max[0] - x - end).abs() > 0.01
            || (slab.min[1] - lo).abs() > 0.01
            || (slab.max[1] - hi).abs() > 0.01
        {
            continue;
        }
        let mut family = offset;
        if offset == 0 {
            let sign = if north { 1. } else { -1. };
            if submerged(patches, slot, x + ISLAND_U, sign * COAST_BOUNDS[3]) {
                family = COAST;
            } else if submerged(patches, slot, x + ISLAND_U - CELL, sign * COAST_BOUNDS[3])
                || submerged(patches, slot, x + 92., sign * 73.)
            {
                // The mouth straddles two columns. Losing its east tile
                // must not expose the legacy rectangle on a dry beach.
                continue;
            }
        }
        let i = family + 2 * (slot - 1) + u8::from(north);
        if covered(patches, slot, bounds(i), family == COAST) {
            mask |= 1 << i;
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent::hot::instances::{Face, Hull};
    use sim_collision::patches::SAMPLES;
    use std::sync::Arc;

    fn bank(slot: u8, north: bool, river: bool) -> (Instance, Vec<Patch>) {
        let start = 7 + 8 * i32::from(slot - 1);
        let x = 32. * start as f32;
        let s = if north { 1. } else { -1. };
        let (part, west, east, inner, outer, row, z0) = if river {
            ("stores_floor", 138.5, 157.5, 42.5, 53.5, 1, -3072)
        } else {
            ("pier", 116., 128., 12., 48., 0, -512)
        };
        let face = Face {
            material: "dev".into(),
            ring: vec![
                [x + west, s * inner, 4.04],
                [x + east, s * inner, 4.04],
                [x + east, s * outer, 4.04],
                [x + west, s * outer, 4.04],
            ],
        };
        let landmark = Instance {
            id: format!("live.{slot}.{part}:0"),
            light: "quick".into(),
            hulls: vec![Hull {
                faces: vec![face],
                planes: vec![],
            }],
        };
        let mut patches = vec![];
        for cx in start + 2..=start + 5 {
            for cy in if north {
                [row, row + 1]
            } else {
                [-1 - row, -2 - row]
            } {
                let grid = Grid::new([cx, cy], z0, vec![1024; SAMPLES * SAMPLES], [0; 64]).unwrap();
                patches.push(Patch {
                    id: format!("live.{slot}.ground.{cx}.{cy}"),
                    grid: Arc::new(grid),
                    solid: true,
                    reveal: 1.,
                    weights: None,
                    materials: vec!["dev".into()],
                });
            }
        }
        (landmark, patches)
    }

    fn coast(slot: u8, north: bool) -> (Instance, Vec<Patch>) {
        let (pier, _) = bank(slot, north, false);
        let start = 7 + 8 * i32::from(slot - 1);
        let mut patches = vec![];
        for cx in start + 1..=start + 6 {
            for cy in if north { 0..3 } else { -3..0 } {
                let mut heights = vec![1024; SAMPLES * SAMPLES];
                for (i, h) in heights.iter_mut().enumerate() {
                    let u = (cx - start) as f32 * TILE + (i % SAMPLES) as f32 * CELL;
                    let v = (cy as f32 * TILE + (i / SAMPLES) as f32 * CELL).abs();
                    if (u - ISLAND_U).abs() < 28. && v >= 80. {
                        *h = 0;
                    }
                }
                let grid = Grid::new([cx, cy], -512, heights, [0; CELLS]).unwrap();
                patches.push(Patch {
                    id: format!("live.{slot}.ground.{cx}.{cy}"),
                    grid: Arc::new(grid),
                    solid: true,
                    reveal: 1.,
                    weights: None,
                    materials: vec!["dev".into()],
                });
            }
        }
        (pier, patches)
    }

    #[test]
    fn ocean_probe_follows_the_last_visible_bank() {
        let both = with_ocean((1 << BEACH) | (1 << (COAST + 1)) | (1 << RIVER));
        assert!(has_ocean(both));
        assert!(has_ocean(without_slot(both, 0)));
        assert!(has_ocean(without_slot(both, 1)));
        assert!(!has_ocean(without_slot(without_slot(both, 0), 1)));
        assert!(!has_ocean(with_ocean((1 << RIVER) | 1)));
    }

    #[test]
    fn installed_slopes_feed_both_banks_and_the_ocean_once() {
        use crate::native_water_h2::{Bump, slope_texels};
        use level_packs::water_pack::map;
        let mut pack = Pack::default();
        let mut textures = vec![];
        let bump = Bump {
            side: 2,
            rgba: vec![0, 128, 0, 255, 255, 128, 0, 255, 128, 0, 0, 255, 128, 255, 0, 255],
        };
        let expected = slope_texels(&bump);
        Inlets::bind(&mut pack, &mut textures, Some(bump));
        let key = pack.looks[0].maps[map::SLOPE].key;
        assert!(pack.surfaces.iter().all(|s| pack.looks[usize::from(s.look)].maps[map::SLOPE].key == key));
        let sheet = |i: u8| &pack.looks[usize::from(pack.surfaces[usize::from(i)].look)].params;
        for param in [param::SLOPE_RANGE, param::REFLECTION_COEFFICIENT] {
            assert!(sheet(RIVER)[param] < sheet(COAST)[param]);
        }
        for i in 0..2 {
            let wind = sheet(COAST)[param::SLOPE_RANGE + i];
            assert!(wind > sheet(RIVER)[param::SLOPE_RANGE + i] && wind < 0.5);
        }
        let mut slopes = textures.iter().filter(|t| t.key == key);
        let levels = &slopes.next().unwrap().levels;
        assert_eq!(levels[0], expected);
        assert_eq!(levels[1].len(), 4);
        assert!(slopes.next().is_none());
    }

    #[test]
    fn coast_and_cuts_show_the_shingle_and_absorb_light_over_the_deep_bed() {
        use level_packs::water_pack::map;
        let mut pack = Pack::default();
        let mut textures = vec![];
        Inlets::bind(&mut pack, &mut textures, None);
        assert!(native_render::water::planes(&pack).is_empty());
        assert_eq!(
            textures.len(),
            3,
            "one shared slope, sky and ripple pattern"
        );
        let pattern = pack.ripples.as_ref().unwrap().pattern.key;
        assert!(textures.iter().any(|t| t.key == pattern));
        for (index, bed) in [(0, -2.7), (RIVER, -7.5), (COAST, -5.)] {
            let sheet = &pack.surfaces[usize::from(index)];
            let look = &pack.looks[usize::from(sheet.look)];
            assert_eq!(
                look.options.refraction, 1,
                "scene depth controls absorption"
            );
            assert_eq!(
                look.options.bank_alpha, 0,
                "corners do not describe the shore"
            );
            for slot in [map::SLOPE, map::ENVIRONMENT] {
                assert!(textures.iter().any(|t| t.key == look.maps[slot].key));
            }
            let p = &look.params;
            let visible = |depth: f32| {
                reference::transmittance(
                    p[param::WATER_MURKINESS],
                    depth * 2.,
                    depth,
                    p[param::REFRACTION_DEPTH_DOMINANT_RATIO],
                ) * reference::extinction_fade(30., p[param::REFRACTION_EXTINCT_DISTANCE])
            };
            let depth = sheet.bounds().unwrap().0[2] - bed;
            assert!(visible(0.1) > 0.8);
            assert!(visible(depth) < 0.12);
            let [r, g, b] = std::array::from_fn(|i| p[param::WATER_COLOR_PURE + i]);
            assert!(g.min(b) > r && r > 0. && p[param::WATERCOLOR_COEFFICIENT] > 0.);
            assert_eq!(b > g, index == COAST);
        }
    }

    #[test]
    fn only_a_complete_bank_draws_and_removal_hides_it_again() {
        let mut pack = Pack::default();
        let mut textures = vec![];
        let water = Inlets::bind(&mut pack, &mut textures, None);
        assert!(water.only_inlets);
        assert_eq!(pack.surfaces.len(), usize::from(COUNT));
        assert_eq!(pack.looks.len(), 3);
        assert_eq!(
            pack.looks[0].name,
            native_render::water::SCENE_REFLECTION_LOOK
        );
        assert!(pack.looks[0].options.cube_reflection);
        assert_eq!(pack.looks[1].name, native_render::water::COAST_LOOK);
        assert_eq!(pack.looks[2].name, native_render::water::COAST_BACKDROP_LOOK);
        for (i, sheet) in pack.surfaces.iter().enumerate() {
            let coast = (usize::from(COAST)..usize::from(BACKDROP)).contains(&i);
            assert_eq!(sheet.look == 1, coast);
        }
        assert!(!textures.is_empty());
        for i in 0..OPEN {
            let slot = (i % RIVER) / 2 + 1;
            let north = i % 2 == 1;
            let (landmark, mut patches) = if i >= COAST {
                coast(slot, north)
            } else {
                bank(slot, north, i >= RIVER)
            };
            let instances = &[landmark];
            assert_eq!(active(instances, &patches[1..]), 0);
            water.publish(active(instances, &patches));
            let snapshot = water.snapshot();
            assert_eq!(snapshot, with_ocean(1 << i));
            assert_eq!(water.generated(snapshot), 1 << i);
            assert_eq!(without_slot(snapshot, slot), 0);
            assert_eq!(without_slot(snapshot, slot % 4 + 1), snapshot);
            water.publish(active(&[], &patches));
            assert_eq!(water.snapshot(), 0);
            for (j, surface) in pack.surfaces.iter().enumerate() {
                let (min, max) = surface.bounds().unwrap();
                assert_eq!(
                    visible(snapshot, &Aabb { min, max }),
                    snapshot & (1 << j) != 0
                );
            }
            patches[0].solid = false;
            assert_eq!(active(instances, &patches), 0);
            patches[0].solid = true;
            let grid = Arc::make_mut(&mut patches[0].grid);
            // The western bank at x=68, |y|=16 or x=70, |y|=56.
            if i >= COAST {
                // First tile starts at u=32, v=0 or -96.
                grid.heights[32 * SAMPLES + 16] = 512;
            } else if i < RIVER {
                grid.heights[32 * SAMPLES + 8] = 0;
            } else {
                let row = if north { 48 } else { 16 };
                grid.heights[row * SAMPLES + 12] = 256; // exactly at -5.5
            }
            assert_eq!(active(instances, &patches), 0);
        }
    }

    #[test]
    fn river_samples_both_banks_at_wading_range_without_folding_the_texture() {
        let mut pack = Pack::default();
        Inlets::bind(&mut pack, &mut Vec::new(), None);
        for i in RIVER..COAST {
            let surface = &pack.surfaces[usize::from(i)];
            let b = bounds(i);
            assert_eq!(surface.bounds(), Some((b.min, b.max)));
            assert_eq!(surface.triangles.len(), 51 * 11 * 2);
            let mut min = f32::INFINITY;
            let mut max = f32::NEG_INFINITY;
            for &[a, b, c] in &surface.triangles {
                let [a, b, c] = [a, b, c].map(|i| surface.vertices[i as usize].uv);
                let det = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
                let area = det / (2. * authored::UV_PER_UNIT).powi(2);
                min = min.min(area);
                max = max.max(area);
            }
            assert!(min > 0.72 && max < 1.28 && max - min > 0.1, "{min}..{max}");
        }
    }

    #[test]
    fn ocean_wind_varies_across_the_drive_without_folded_or_stretched_tiles() {
        let mut min_shear = f32::INFINITY;
        let mut max_shear = f32::NEG_INFINITY;
        for x in (256..=1184).step_by(16) {
            for y in (-416..=416).step_by(16) {
                let (x, y) = (x as f32, y as f32);
                let [u, v] = ocean_uv(x, y);
                let [a, b] = ocean_uv(x + 16., y);
                let [c, d] = ocean_uv(x, y + 16.);
                let step = 16. * authored::UV_PER_UNIT;
                let area = ((a - u) * (d - v) - (b - v) * (c - u)) / (step * step);
                assert!((0.7..1.3).contains(&area), "ocean UV at {x},{y}: {area}");
                min_shear = min_shear.min((b - v) / step);
                max_shear = max_shear.max((b - v) / step);
            }
        }
        assert!(max_shear - min_shear > 0.2);
    }

    #[test]
    fn distant_shoal_blends_before_the_support_ends_and_preserves_both_beaches() {
        for slot in 0..4 {
            let x = 224. + ISLAND_U + 256. * slot as f32;
            for side in [-1., 1.] {
                assert_eq!(shoal_colour(x, side * 64.), [1., 32.]);
                assert_eq!(shoal_colour(x, side * (ISLAND_V - ISLAND_HALF)), [1., 0.]);
                assert!(shoal_colour(x, side * (ISLAND_V - 28.))[1] > 1.5);
                for v in (96..=416).step_by(8) {
                    let y = side * v as f32;
                    for dx in [-64., 64.] {
                        let [clarity, inside] = shoal_colour(x + dx, y);
                        assert_eq!(clarity, 0.);
                        assert!(inside <= 0.);
                    }
                    if v <= 320 {
                        let [clarity, inside] = shoal_colour(x, y);
                        assert!((0.1..0.5).contains(&clarity));
                        assert!(inside <= 0.);
                    }
                }
            }
        }
    }

    #[test]
    fn adjacent_coasts_share_one_continuous_ocean_until_the_last_retires() {
        let mut pack = Pack::default();
        let water = Inlets::bind(&mut pack, &mut vec![], None);
        assert_eq!(water.snapshot(), 0);
        for north in [false, true] {
            let (a, mut patches) = coast(1, north);
            let (b, next) = coast(2, north);
            patches.extend(next);
            let bank = u8::from(north);
            let mask = active(&[a, b], &patches);
            water.publish(mask);
            let live = water.snapshot();
            assert_eq!(live.count_ones(), 4);
            let offshore = OPEN + bank;
            assert!(visible(live, &bounds(offshore)));
            assert!(!visible(live, &bounds(offshore ^ 1)));
            let ocean = &pack.surfaces[usize::from(offshore)];
            let v = if north {
                COAST_BOUNDS[3]
            } else {
                -COAST_BOUNDS[3]
            };
            for i in [COAST + bank, COAST + bank + 2] {
                let beach = &pack.surfaces[usize::from(i)];
                assert_eq!(ocean.look, beach.look);
                let edge: Vec<_> = beach
                    .vertices
                    .iter()
                    .filter(|p| p.position[1] == v)
                    .collect();
                assert!(edge.len() > 2);
                assert!(edge.iter().all(|p| ocean.vertices.contains(p)));
            }
            assert!(
                ocean
                    .vertices
                    .iter()
                    .any(|p| p.position[1].abs() > ISLAND_V + ISLAND_HALF)
            );
            let remaining = without_slot(live, 1);
            assert!(visible(remaining, &bounds(offshore)));
            assert_eq!(without_slot(remaining, 2), 0);
        }
    }

    #[test]
    fn opening_beach_shares_only_the_south_ocean_and_requires_a_complete_bank() {
        let mut patches = vec![];
        for cx in -1..7 {
            for cy in -3..0 {
                let mut heights = vec![1024; SAMPLES * SAMPLES];
                if cx == 1 && cy == -3 {
                    heights[32] = 0;
                }
                patches.push(Patch {
                    id: format!("live.0.ground.{cx}.{cy}"),
                    grid: Arc::new(Grid::new([cx, cy], -512, heights, [0; CELLS]).unwrap()),
                    solid: true,
                    reveal: 1.,
                    weights: None,
                    materials: vec![agent_proto::hot::BEACH_SAND.into()],
                });
            }
        }
        let mut pack = Pack::default();
        let water = Inlets::bind(&mut pack, &mut vec![], None);
        let beach = active(&[], &patches);
        assert_eq!(beach, 1 << BEACH);
        assert_eq!(waterline(beach, 0, false), Some(SEA_LEVEL));
        assert_eq!(waterline(beach, 0, true), None);
        assert_eq!(waterline(beach, 1, false), None);
        water.publish(beach);
        let alone = water.snapshot();
        assert_eq!(alone, beach | (1 << OPEN) | (1 << BACKDROP));
        assert_eq!(water.generated(alone), beach);
        assert_eq!(without_slot(alone, 0), 0);
        let both = with_ocean(beach | (1 << COAST));
        assert_eq!(without_slot(both, 0), with_ocean(1 << COAST));
        assert_eq!(without_slot(both, 1), alone);
        let cove = &pack.surfaces[usize::from(BEACH)];
        let ocean = &pack.surfaces[usize::from(OPEN)];
        assert_eq!(cove.look, ocean.look);
        let mut edge = 0;
        for v in cove.vertices.iter().filter(|v| v.position[1] == -COAST_BOUNDS[3]) {
            assert!(ocean.vertices.contains(v));
            edge += 1;
        }
        assert_eq!(edge, 17);
        assert_eq!(active(&[], &patches[1..]), 0);
        patches[0].reveal = 0.9;
        assert_eq!(active(&[], &patches), 0);
        patches[0].reveal = 1.;
        Arc::make_mut(&mut patches[0].grid).holes[1] = 1;
        assert_eq!(active(&[], &patches), 0);
    }

    #[test]
    fn sea_backdrop_is_shared_and_never_opens_an_inland_or_contact_sheet() {
        let mut pack = Pack::default();
        let water = Inlets::bind(&mut pack, &mut vec![], None);
        let sky = &pack.surfaces[usize::from(BACKDROP)];
        assert_eq!(sky.triangles.len(), 2);
        assert_eq!(sky.look, 2);
        let b = bounds(BACKDROP);
        assert_eq!(sky.bounds(), Some((b.min, b.max)));
        // Pixel offsets below the vanishing line in the two 2496×1662
        // carrier views. The 1024-unit clip leaves a band up to 146 px
        // tall. Even the nearest edge of the backdrop reaches within 1 px.
        for height in [64.617_f32, 111.096] {
            let offset = |depth: f32| height * 1340. / depth;
            assert!(offset(1024.) > 80.);
            assert!(offset(b.max[0] * height) < 1.);
        }
        let gorge = 1 << (RIVER + 4);
        let pool = 1 << 7;
        water.publish(gorge | pool);
        assert!(!visible(water.snapshot(), &b));
        let shores = (1 << COAST) | (1 << (COAST + 3));
        water.publish(gorge | pool | shores);
        let live = water.snapshot();
        assert!(visible(live, &b));
        assert_eq!(water.generated(live), gorge | pool | shores);
        assert_eq!(waterline(live, 3, false), Some(-5.5));
        assert_eq!(waterline(live, 3, true), None);
        assert_eq!(waterline(live, 4, true), Some(SEA_LEVEL));
        for (first, last) in [(1, 2), (2, 1)] {
            let one_bank = without_slot(live, first);
            assert!(visible(one_bank, &b));
            assert_eq!(without_slot(one_bank, last), gorge | pool);
        }
    }

    #[test]
    fn a_closed_mouth_never_exposes_open_sea_on_either_bank() {
        for north in [false, true] {
            let (pier, mut patches) = coast(1, north);
            let row = if north { CELLS } else { 0 };
            let tile = patches
                .iter_mut()
                .find(|p| p.grid.at == [11, if north { 2 } else { -3 }])
                .unwrap();
            Arc::make_mut(&mut tile.grid).heights[row * SAMPLES] = 512;
            assert_eq!(active(std::slice::from_ref(&pier), &patches), 0);
            patches.retain(|p| p.grid.at != [11, if north { 2 } else { -3 }]);
            assert_eq!(active(&[pier], &patches), 0);
        }
    }

    #[test]
    fn full_coast_excludes_the_legacy_pier_and_does_not_hide_another_slot() {
        let (pier, mut coast) = coast(1, false);
        let (other, legacy) = bank(4, true, false);
        let instances = [pier, other];
        coast.extend(legacy);
        let both = active(&instances, &coast);
        assert_eq!(both, (1 << COAST) | (1 << 7));
        assert_eq!(bounds(COAST).min, [264., -96., SEA_LEVEL]);
        assert_eq!(bounds(COAST).max, [440., -14., SEA_LEVEL]);
        assert_eq!(without_slot(both, 1), 1 << 7);
        assert_eq!(without_slot(both, 4), 1 << COAST);
        // The small rectangle is complete even without this outer tile.
        // No fallback to a second, overlapping water plane during reveal.
        coast[0].reveal = 0.99;
        assert_eq!(active(&instances, &coast), 1 << 7);
        coast[0].reveal = 1.;
        Arc::make_mut(&mut coast[0].grid).holes[32] |= 1 << 48;
        assert_eq!(active(&instances, &coast), 1 << 7);
    }

    #[test]
    fn extensive_dry_terrain_does_not_turn_an_old_placement_into_an_ocean() {
        let (pier, mut patches) = coast(3, true);
        for p in &mut patches {
            Arc::make_mut(&mut p.grid).heights.fill(1024);
        }
        assert_eq!(active(&[pier], &patches), 1 << 5);
    }

    #[test]
    fn river_requires_the_stores_floor_and_the_complete_mirrored_bank() {
        let (mut floor, north) = bank(1, true, true);
        assert_eq!(active(std::slice::from_ref(&floor), &north), 1 << 9);
        floor.id = "live.1.vault:0".into();
        assert_eq!(active(&[floor], &north), 0);
        let (mut vault, mut patches) = bank(4, false, true);
        assert_eq!(bounds(14).min, [1062., -75., -5.5]);
        assert_eq!(bounds(14).max, [1164., -53., -5.5]);
        let (pier, shore) = bank(1, true, false);
        assert_eq!(active(std::slice::from_ref(&vault), &shore), 0);
        patches.extend(shore);
        assert_eq!(
            active(&[pier, vault.clone()], &patches),
            (1 << 14) | (1 << 1)
        );
        vault.hulls[0].faces[0].ring[0][0] -= 1.;
        assert_eq!(active(&[vault], &patches), 0);
    }

    #[test]
    fn package_surface_at_the_same_bounds_keeps_its_own_visibility() {
        let mut pack = Pack::default();
        let mut textures = Vec::new();
        let _ = Inlets::bind(&mut pack, &mut textures, None);
        pack.surfaces.truncate(1);
        pack.looks[0].options.refraction = crate::native_water_h2::REFRACTION_FIXED;
        let placed = pack.looks[0].clone();
        let bank = Inlets::bind(&mut pack, &mut textures, None);
        assert!(!bank.only_inlets);
        assert_eq!(pack.looks[0], placed);
        assert_eq!(pack.surfaces.len(), usize::from(COUNT));
        assert!(visible(bank.snapshot(), &bounds(0)));
        assert_eq!(bank.generated(bank.snapshot()), 0);
        assert!(!visible(bank.snapshot(), &bounds(1)));
    }
}
