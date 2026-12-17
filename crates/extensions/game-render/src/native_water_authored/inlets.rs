//! Incursion's pier and vault each have two banks in four destination slots.
//! Bind both sets once with the BSP. The published landmark and fully formed
//! ground select a sheet. Terrain depth shapes the shoreline.
//! Ick brief 80e7eae959ca, forerunner-terrain (article, no approved cards).
use super::{Pack, Texture, authored, surfaces};
use agent::hot::{instances::Instance, patches::Patch};
use level_packs::water_pack::param;
use native_render::water::reference;
use native_render::world::Aabb;
use sim_collision::patches::{CELL, CELLS, Grid};
use std::sync::atomic::{AtomicU16, Ordering};

// Low byte for the pier, high byte for the vault. Each pair is south, north.
pub(crate) type Mask = u16;
const RIVER: u8 = 8;
const COUNT: u8 = 2 * RIVER;

pub(crate) fn without_slot(mask: Mask, slot: u8) -> Mask {
    let banks: Mask = 3 << (2 * (slot - 1));
    mask & !(banks | (banks << RIVER))
}

pub(super) fn bounds(i: u8) -> Aabb {
    let x = 224. + 256. * f32::from((i % RIVER) / 2);
    let (start, end, near, far, height) = if i < RIVER {
        (68., 166., 15., 62., 0.)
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

// Never take ownership of an identical surface placed by a package.
pub(crate) struct Inlets {
    placed: Mask,
    pub(crate) only_inlets: bool,
    active: AtomicU16,
    pub(crate) effects: super::interaction::generated::Effects,
}

impl Inlets {
    pub(crate) fn bind(pack: &mut Pack, textures: &mut Vec<Texture>) -> Self {
        let only_inlets = pack.surfaces.is_empty();
        let mut doc = authored::Doc::default();
        let mut placed = 0;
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
            doc.styles.insert(format!("placed:{id}"), "halo2".into());
            doc.surfaces.push(authored::Placed {
                id,
                rect: [b.min[0], b.min[1], b.max[0], b.max[1]],
                height: b.min[2],
                look: authored::PLAIN.into(),
            });
        }
        let start = pack.looks.len();
        let (done, _, extra) = surfaces::apply(pack, &doc, &crate::native_water_h2::plain_look);
        for why in done.skipped {
            logging::warn!(target: "native_world", "Incursion inlet omitted: {why}");
        }
        // The pool preset always shows the entire bed. Use the scene depth
        // to lose it gradually across the shingle and into the channel.
        // All four corners are on dry land, so a vertex depth would be zero.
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
        textures.extend(extra);
        if pack.looks.len() > start {
            super::interaction::bind_pattern(pack, textures);
        }
        Self {
            placed,
            only_inlets,
            active: AtomicU16::new(0),
            effects: Default::default(),
        }
    }

    pub(crate) fn publish(&self, mask: Mask) {
        self.active.store(mask, Ordering::Release);
    }

    pub(crate) fn snapshot(&self) -> Mask {
        self.placed | self.active.load(Ordering::Acquire)
    }

    pub(crate) fn generated(&self, mask: Mask) -> Mask {
        mask & !self.placed
    }
}

pub(crate) fn visible(mask: Mask, b: &Aabb) -> bool {
    !(0..COUNT).any(|i| mask & (1 << i) == 0 && *b == bounds(i))
}

// The sheet ends on grid lines. If an edit cuts through its rim, hide it
// instead of showing the straight end of the water above the new ground.
fn buried(grid: &Grid, b: Aabb) -> bool {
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
    for r in y {
        if (0..=CELLS as i32).contains(&r)
            && samples(x).any(|c| grid.z(c as usize, r as usize) <= b.min[2])
        {
            return false;
        }
    }
    true
}

/// The first hull carries the landmark footprint. Its slot and bank must
/// agree with the grid, including after a replacement.
pub(crate) fn active(instances: &[Instance], patches: &[Patch]) -> Mask {
    let mut mask = 0;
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
        // Four columns and two rows cover the entire rectangle. A missing
        // tile, a hole or a lowered preview must never expose a sheet in air.
        let i = offset + 2 * (slot - 1) + u8::from(north);
        let sheet = bounds(i);
        let [west, south, _] = sheet
            .min
            .map(|v| (v / (CELLS as f32 * CELL)).floor() as i32);
        let mut cells = 0u8;
        for p in patches {
            let [cx, cy] = p.grid.at;
            let col = cx - west;
            let row = cy - south;
            if (0..4).contains(&col)
                && (0..2).contains(&row)
                && p.solid
                && p.reveal == 1.
                && p.grid.holes == [0; 64]
                && crate::instance_draw::incursion_ground(&p.id) == Some(slot)
                && buried(&p.grid, sheet)
            {
                cells |= 1 << (row * 4 + col);
            }
        }
        if cells == u8::MAX {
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

    #[test]
    fn both_cuts_show_the_shingle_and_absorb_light_over_the_deep_bed() {
        use level_packs::water_pack::map;
        let mut pack = Pack::default();
        let mut textures = vec![];
        Inlets::bind(&mut pack, &mut textures);
        assert!(native_render::water::planes(&pack).is_empty());
        assert_eq!(
            textures.len(),
            3,
            "one shared slope, sky and ripple pattern"
        );
        let pattern = pack.ripples.as_ref().unwrap().pattern.key;
        assert!(textures.iter().any(|t| t.key == pattern));
        for (index, bed) in [(0, -2.7), (RIVER, -7.5)] {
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
            assert!(g > b && b > r && r > 0. && p[param::WATERCOLOR_COEFFICIENT] > 0.);
        }
    }

    #[test]
    fn only_a_complete_bank_draws_and_removal_hides_it_again() {
        let mut pack = Pack::default();
        let mut textures = vec![];
        let water = Inlets::bind(&mut pack, &mut textures);
        assert!(water.only_inlets);
        assert_eq!(pack.surfaces.len(), 16);
        assert_eq!(pack.looks.len(), 1);
        assert_eq!(
            pack.looks[0].name,
            native_render::water::SCENE_REFLECTION_LOOK
        );
        assert!(pack.looks[0].options.cube_reflection);
        assert!(!textures.is_empty());
        for i in 0..COUNT {
            let slot = (i % RIVER) / 2 + 1;
            let north = i % 2 == 1;
            let (landmark, mut patches) = bank(slot, north, i >= RIVER);
            let instances = &[landmark];
            assert_eq!(active(instances, &patches[1..]), 0);
            water.publish(active(instances, &patches));
            let snapshot = water.snapshot();
            assert_eq!(snapshot, 1 << i);
            assert_eq!(without_slot(snapshot, slot), 0);
            assert_eq!(without_slot(snapshot, slot % 4 + 1), snapshot);
            water.publish(active(&[], &patches));
            assert_eq!(water.snapshot(), 0);
            for (j, surface) in pack.surfaces.iter().enumerate() {
                let (min, max) = surface.bounds().unwrap();
                assert_eq!(visible(snapshot, &Aabb { min, max }), j == usize::from(i));
            }
            patches[0].solid = false;
            assert_eq!(active(instances, &patches), 0);
            patches[0].solid = true;
            let grid = Arc::make_mut(&mut patches[0].grid);
            // The western bank at x=68, |y|=16 or x=70, |y|=56.
            if i < RIVER {
                grid.heights[32 * SAMPLES + 8] = 0;
            } else {
                let row = if north { 48 } else { 16 };
                grid.heights[row * SAMPLES + 12] = 256; // exactly at -5.5
            }
            assert_eq!(active(instances, &patches), 0);
        }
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
        let _ = Inlets::bind(&mut pack, &mut textures);
        pack.surfaces.truncate(1);
        pack.looks[0].options.refraction = crate::native_water_h2::REFRACTION_FIXED;
        let placed = pack.looks[0].clone();
        let bank = Inlets::bind(&mut pack, &mut textures);
        assert!(!bank.only_inlets);
        assert_eq!(pack.looks[0], placed);
        assert_eq!(pack.surfaces.len(), 16);
        assert!(visible(bank.snapshot(), &bounds(0)));
        assert_eq!(bank.generated(bank.snapshot()), 0);
        assert!(!visible(bank.snapshot(), &bounds(1)));
    }
}
