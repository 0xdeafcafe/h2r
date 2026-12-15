//! The polygon sweep of docs/engine/wide-geometry.md ("Verification") on
//! the retail disc (`H2_DISC`): every structure's collidables built from
//! its collision block (`sim_collision_bridge::wide_install::structure_geo`,
//! the BSPs through `Bsp::wide`, `encode_collision` and `Bsp::from_wide`)
//! give, through `structure::build_live_bits`, the vertices the polygon
//! builder's port (`sim_havok::structure::build`, held to `0x001edd00` by
//! the Havok differential) writes from the structure's own guest bytes: a
//! structure surface as the type 1 child (no transform), a placement's
//! definition surface as the type 5 child (the placement's transform),
//! vertex for vertex, every `x, y, z` and feature word. No XBE: the matcher
//! constants are `synth::CONSTS`, which build the BSPs and do not touch the
//! rings.
//!
//! ```sh
//! H2_DISC=/abs/path/halo2.iso cargo xtask test -p engine --features differential \
//!     --test it every_disc_surface_polygon_matches_the_lifted_builder
//! ```
use super::{SBSP, bsp_headers, for_each_tag};
use sim_collision::bsp::wide::GeoLimits;
use sim_collision::bsp::{SURFACE_BREAKABLE, WideBsp, encode_collision};
use sim_collision::synth::{CONSTS, Image};
use sim_collision::wide_level::{WideLevel, physics};
use sim_collision::{Bsp, GuestRead};
use sim_collision_bridge::wide_install::{self, PLACEMENT_STRIDE, PLACEMENTS};
use sim_havok::mem::{Journal, Words};
use sim_havok::structure::{self, Args, POLYGON_RADIUS};
use tags::geometry::TagView;
use tags::structure::{InstancedGeometryDefinition, instance_definitions};

/// Where both builders write, outside any structure's address space.
const SHAPE: u32 = 0xf000_0000;
/// The polygon's radius word: the same for both, so any value.
const RADIUS: u32 = 0x3c23_d70a;

/// The structure's bytes, the radius word, the `1.0` the scale is
/// compared with, and a zeroed shape buffer.
struct Words32<'a>(&'a Image);

impl Words for Words32<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        if addr == POLYGON_RADIUS {
            return Some(RADIUS);
        }
        if addr == structure::ONE {
            return Some(1.0f32.to_bits());
        }
        if addr >= SHAPE {
            return Some(0);
        }
        self.0.u32(addr).ok()
    }
}

/// The guest address of `slice`, a part of `view`'s payload.
fn address(view: &TagView<'_>, slice: &[u8]) -> u32 {
    let offset = slice.as_ptr() as usize - view.bytes().as_ptr() as usize;
    view.address() + u32::try_from(offset).unwrap()
}

/// The vertex count and each vertex's four words of the polygon at
/// [`SHAPE`] in `j`.
fn vertices(j: &Journal<'_>) -> Vec<[u32; 4]> {
    let count = j.get(SHAPE + structure::field::COUNT).unwrap();
    (0..count)
        .map(|v| std::array::from_fn(|k| j.get(SHAPE + structure::field::VERTICES + 16 * v + 4 * k as u32).unwrap()))
        .collect()
}

#[test]
#[ignore = "reads the owner's Halo 2 ISO (H2_DISC)"]
fn every_disc_surface_polygon_matches_the_lifted_builder() {
    let (mut structures, mut skipped, mut compared, mut placed, mut unbuilt, mut lost) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
    for_each_tag(&[SBSP], |label, _, view, root| {
        let memory = Image {
            base: view.address(),
            bytes: view.bytes().to_vec(),
        };
        // The structure's BSP, then each definition's in index order: the
        // collision block's order.
        let Some(&first) = bsp_headers(view, SBSP, root).first() else {
            return;
        };
        let mut headers = vec![address(view, first)];
        let definitions =
            instance_definitions(view).unwrap_or_else(|e| panic!("{label}: instanced geometry definitions: {e}"));
        for d in &definitions {
            headers.push(address(view, d) + InstancedGeometryDefinition::COLLISION as u32);
        }
        let mut wides: Vec<WideBsp> = Vec::new();
        for &at in &headers {
            let decoded = Bsp::read_header(&memory, at).and_then(|h| Bsp::decode(&memory, at, h, &CONSTS));
            let Ok(bsp) = decoded else {
                eprintln!("{label}: BSP {at:#x}: the guest decode refuses it; structure skipped");
                skipped += 1;
                return;
            };
            let mut wide = bsp.wide(&memory).unwrap_or_else(|why| panic!("{label}: {why:?}"));
            // A wide BSP holds no breakable surface; the flag is no part of
            // a polygon's vertices.
            for s in &mut wide.surfaces {
                s.flags &= !SURFACE_BREAKABLE;
            }
            wides.push(wide);
        }
        let mut level = WideLevel::new();
        level
            .add_block(&encode_collision(&wides), &GeoLimits::RETAIL, &CONSTS, &[])
            .unwrap_or_else(|e| panic!("{label}: the collision block: {e}"));
        let geo = wide_install::structure_geo(&memory, root, &level, 0)
            .unwrap_or_else(|e| panic!("{label}: the collidables: {e}"));
        let records = memory.u32(root + PLACEMENTS).unwrap_or(0);
        let words = Words32(&memory);
        for index in 0..geo.len() as u32 {
            let c = *geo.collidable(index).unwrap();
            let transform = if c.placement.is_none() {
                0
            } else {
                records + PLACEMENT_STRIDE * c.placement.get()
            };
            let mut walked = Journal::new(&words);
            let a = Args {
                shape: SHAPE,
                transform,
                bsp: headers[c.bsp as usize],
                flag: 1,
                owner: u32::MAX,
                surface: c.surface.get(),
                tail: 0,
            };
            let retail = structure::build(&mut walked, &a, simd::MXCSR_DEFAULT);
            let key = physics::pack(index).unwrap();
            let Some((ring, material)) = geo.polygon(key) else {
                // No ring in the wide BSP: the guest decode could not read
                // one (past `bsp::MAX_RING` edges, or not closing). The
                // builder may still walk a long one: the block lost it.
                if retail.is_ok() {
                    eprintln!("{label}: collidable {index} {c:?}: the builder walks a ring the block does not hold");
                    lost += 1;
                }
                unbuilt += 1;
                continue;
            };
            assert!(retail.is_ok(), "{label}: collidable {index} {c:?}: {retail:?}");
            let mut live = Journal::new(&words);
            structure::build_live_bits(&mut live, SHAPE, key, ring.iter().copied(), material)
                .unwrap_or_else(|f| panic!("{label}: collidable {index}: {f:?}"));
            assert_eq!(vertices(&live), vertices(&walked), "{label}: collidable {index} {c:?}");
            compared += 1;
            placed += u64::from(!c.placement.is_none());
        }
        structures += 1;
    });
    eprintln!(
        "{structures} structures, {skipped} skipped, {compared} polygons equal ({placed} under a placement), \
         {unbuilt} surfaces with no ring ({lost} of them walked by the builder)"
    );
    assert!(compared > 0, "no polygon on the disc was compared");
}
