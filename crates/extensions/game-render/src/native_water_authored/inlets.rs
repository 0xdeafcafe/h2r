//! Incursion's pier can face either bank in each of four destination slots.
//! Bind the eight candidates once with the BSP. Each frame selects only the
//! ones backed by a pier and its published ground. Depth shapes the shoreline.
use super::{Pack, Texture, authored, surfaces};
use agent::hot::{instances::Instance, patches::Patch};
use native_render::world::Aabb;
use sim_collision::patches::{CELL, CELLS, Grid};
use std::sync::atomic::{AtomicU8, Ordering};

fn bounds(i: u8) -> Aabb {
    let x = 224. + 256. * f32::from(i / 2);
    let (a, b) = if i % 2 == 0 { (-62., -15.) } else { (15., 62.) };
    Aabb {
        min: [x + 68., a, 0.],
        max: [x + 166., b, 0.],
    }
}

// Never take ownership of an identical surface placed by a package.
pub(crate) struct Inlets {
    placed: u8,
    pub(crate) only_inlets: bool,
    active: AtomicU8,
}

impl Inlets {
    pub(crate) fn bind(pack: &mut Pack, textures: &mut Vec<Texture>) -> Self {
        let only_inlets = pack.surfaces.is_empty();
        let mut doc = authored::Doc::default();
        let mut placed = 0;
        for i in 0..8 {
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
                height: 0.,
                look: authored::PLAIN.into(),
            });
        }
        let start = pack.looks.len();
        let (done, _, extra) = surfaces::apply(pack, &doc, &crate::native_water_h2::plain_look);
        for why in done.skipped {
            logging::warn!(target: "native_world", "Incursion inlet omitted: {why}");
        }
        // Keep the preset's sky cube. A planar mirror built from all eight
        // candidates would cover even the unpublished parts of the map.
        for look in &mut pack.looks[start..] {
            look.options.cube_reflection = true;
        }
        textures.extend(extra);
        Self {
            placed,
            only_inlets,
            active: AtomicU8::new(0),
        }
    }

    pub(crate) fn publish(&self, mask: u8) {
        self.active.store(mask, Ordering::Release);
    }

    pub(crate) fn snapshot(&self) -> u8 {
        self.placed | self.active.load(Ordering::Acquire)
    }
}

pub(crate) fn visible(mask: u8, b: &Aabb) -> bool {
    !(0..8).any(|i| mask & (1 << i) == 0 && *b == bounds(i))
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
            && samples(y).any(|r| grid.z(c as usize, r as usize) <= 0.)
        {
            return false;
        }
    }
    for r in y {
        if (0..=CELLS as i32).contains(&r)
            && samples(x).any(|c| grid.z(c as usize, r as usize) <= 0.)
        {
            return false;
        }
    }
    true
}

/// The pier slab lies over the inlet at local x=116..128, |y|=12..48.
/// Its slot and bank must agree with the grid, including after a replacement.
pub(crate) fn active(instances: &[Instance], patches: &[Patch]) -> u8 {
    let mut mask = 0;
    for instance in instances {
        let Some(slot) = instance
            .id
            .strip_prefix("live.")
            .and_then(|id| id.strip_suffix(".pier:0"))
        else {
            continue;
        };
        let [n @ b'1'..=b'4'] = *slot.as_bytes() else {
            continue;
        };
        let slot = n - b'0';
        let mut slab = Aabb::EMPTY;
        for &p in instance
            .hulls
            .iter()
            .flat_map(|h| &h.faces)
            .flat_map(|f| &f.ring)
        {
            slab.add(p);
        }
        let x = 224. + 256. * f32::from(slot - 1);
        let north = slab.min[1] > 0.;
        let sign = if north { 1. } else { -1. };
        if (slab.min[0] - x - 116.).abs() > 0.01
            || (slab.max[0] - x - 128.).abs() > 0.01
            || (slab.min[1] + slab.max[1] - sign * 60.).abs() > 0.01
        {
            continue;
        }
        // Four columns and two rows cover the entire rectangle. A missing
        // tile, a hole or a lowered preview must never expose a sheet in air.
        let i = 2 * (slot - 1) + u8::from(north);
        let mut cells = 0u8;
        for p in patches {
            let [cx, cy] = p.grid.at;
            let col = cx - (7 + 8 * i32::from(slot - 1) + 2);
            let row = if north { cy } else { -cy - 1 };
            if (0..4).contains(&col)
                && (0..2).contains(&row)
                && p.solid
                && p.reveal == 1.
                && p.grid.holes == [0; 64]
                && crate::instance_draw::incursion_ground(&p.id) == Some(slot)
                && buried(&p.grid, bounds(i))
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

    fn shore(slot: u8, north: bool) -> (Instance, Vec<Patch>) {
        let start = 7 + 8 * i32::from(slot - 1);
        let x = 32. * start as f32;
        let s = if north { 1. } else { -1. };
        let face = Face {
            material: "dev".into(),
            ring: vec![
                [x + 116., s * 12., 4.04],
                [x + 128., s * 12., 4.04],
                [x + 128., s * 48., 4.04],
                [x + 116., s * 48., 4.04],
            ],
        };
        let pier = Instance {
            id: format!("live.{slot}.pier:0"),
            light: "quick".into(),
            hulls: vec![Hull {
                faces: vec![face],
                planes: vec![],
            }],
        };
        let mut patches = vec![];
        for cx in start + 2..=start + 5 {
            for cy in if north { [0, 1] } else { [-1, -2] } {
                let grid =
                    Grid::new([cx, cy], -512, vec![1024; SAMPLES * SAMPLES], [0; 64]).unwrap();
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
    fn only_a_complete_bank_draws_and_removal_hides_it_again() {
        let mut pack = Pack::default();
        let mut textures = vec![];
        let water = Inlets::bind(&mut pack, &mut textures);
        assert!(water.only_inlets);
        assert_eq!(pack.surfaces.len(), 8);
        assert_eq!(pack.looks.len(), 1);
        assert_eq!(pack.looks[0].name, "halo2");
        assert!(pack.looks[0].options.cube_reflection);
        assert!(!textures.is_empty());
        for i in 0..8 {
            let (pier, mut patches) = shore(i / 2 + 1, i % 2 == 1);
            let instances = &[pier];
            assert_eq!(active(instances, &patches[1..]), 0);
            water.publish(active(instances, &patches));
            let snapshot = water.snapshot();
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
            // The western bank at local x=68 and |y|=16.
            grid.heights[32 * SAMPLES + 8] = 0;
            assert_eq!(active(instances, &patches), 0);
        }
    }

    #[test]
    fn package_surface_at_the_same_bounds_keeps_its_own_visibility() {
        let mut pack = Pack::default();
        let mut textures = Vec::new();
        let _ = Inlets::bind(&mut pack, &mut textures);
        pack.surfaces.truncate(1);
        let bank = Inlets::bind(&mut pack, &mut textures);
        assert!(!bank.only_inlets);
        assert_eq!(pack.surfaces.len(), 8);
        assert!(visible(bank.snapshot(), &bounds(0)));
        assert!(!visible(bank.snapshot(), &bounds(1)));
    }
}
