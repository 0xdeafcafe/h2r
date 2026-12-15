//! The collision twin of docs/engine/wide-geometry.md ("Verification") on
//! the retail disc (`H2_DISC`): every structure's collision as `h2 maps
//! widen` writes it (`sim_collision_bridge::wide_twin::collision`, the
//! writer `level_geo::twin::write` takes):
//!
//! - its collision block reads back under the twin's limits to the guest
//!   decode of each of the structure's BSPs (the structure's, then each
//!   instanced definition's), array for array, the breakable flag cleared;
//! - its MOPP keys every collidable with a polygon exactly once, type 7 in
//!   `physics::order`, and nothing else (a box over the whole level);
//! - each structure surface's path ref (`level_geo::paths::retail_refs`)
//!   is the word `0x1fa3a0` reads for it from the `sbsp`'s pathfinding
//!   block, and survives the path refs block.
//! - each leaf run and entry the structure hit `0x14ac60` reads survives
//!   the lit block (`level_geo::lit::retail`): the guest's cluster, count,
//!   first, first index and triangle word, and each entry's plane the
//!   `i16` of its node as the walk compares it (none when negative). The
//!   blocks' sizes are printed.
//!
//! No XBE: the decode runs under `wide_twin::TWIN_CONSTS` on both sides.
//!
//! ```sh
//! H2_DISC=/abs/path/halo2.iso cargo xtask test -p engine --features differential \
//!     --test it every_disc_structure_twins_its_collision
//! ```
use super::{SBSP, for_each_tag};
use level_geo::{lit, paths, wide_bsp};
use sim_collision::bsp::wide::GeoLimits;
use sim_collision::bsp::{SURFACE_BREAKABLE, WideBsp, decode_collision};
use sim_collision::wide_level::{WideLevel, physics};
use sim_collision::{Bsp, GuestRead};
use sim_collision_bridge::wide_install;
use sim_collision_bridge::wide_twin::{self, Payload, TWIN_CONSTS};

/// The refs `0x1fa3a0`'s structure case reads for the first `surfaces`
/// surfaces, word by word from guest memory: none when the structure has no
/// pathfinding block.
fn guest_refs(g: &impl GuestRead, structure: u32, surfaces: u32) -> Option<Vec<u32>> {
    if (g.u32(structure + 0xc4).unwrap() as i32) <= 0 {
        return None;
    }
    let pf = g.u32(structure + 0xc8).unwrap();
    if pf == 0 {
        return None;
    }
    let count = g.u32(pf + 0x10).unwrap() as i32;
    let array = g.u32(pf + 0x14).unwrap();
    Some(
        (0..surfaces)
            .map(|s| {
                let at = array.wrapping_add(4 * s);
                if (s as i32) < count && at != 0 { g.u32(at).unwrap() } else { paths::NONE }
            })
            .collect(),
    )
}

/// Every leaf run and entry of `l` against the guest's words, read as the
/// structure hit `0x14ac60` reads them: owner 0 the structure (`+0x2c`,
/// `+0x4c`, nodes `[[+0x18] + 4]`), owner `1 + d` definition `d` (`+0xb8`,
/// `+0xc0`, nodes `[+0x74]`).
fn guest_runs(g: &impl GuestRead, root: u32, l: &lit::Lit, label: &str) {
    let w = |a: u32| g.u32(a).unwrap();
    let h = |a: u32| g.u16(a).unwrap();
    for (o, owner) in l.owners.iter().enumerate() {
        let (leaves, entries, nodes) = if o == 0 {
            (root + 0x2c, root + 0x4c, w(w(root + 0x18) + 4))
        } else {
            let d = w(root + 0x13c) + 0xc8 * (o as u32 - 1);
            (d + 0xb8, d + 0xc0, w(d + 0x74))
        };
        if (w(leaves) as i32) <= 0 {
            assert!(owner.runs.is_empty(), "{label}: owner {o} has no leaves");
            continue;
        }
        assert_eq!(owner.runs.len(), w(leaves) as usize, "{label}: owner {o}'s leaves");
        let (lt, et) = (w(leaves + 4), w(entries + 4));
        for (j, run) in owner.runs.iter().enumerate() {
            let at = lt + 8 * j as u32;
            let count = (h(at + 2) as i16).max(0) as u32;
            assert_eq!(
                (run.cluster.get(), run.count, run.first),
                (h(at) as i16 as i32 as u32, count, w(at + 4)),
                "{label}: owner {o} leaf {j}"
            );
        }
        for (k, e) in owner.entries.iter().enumerate() {
            let at = et + 8 * k as u32;
            let node = w(at + 4);
            let plane = if node == lit::NONE { lit::NONE } else { h(nodes.wrapping_add(8u32.wrapping_mul(node))) as i16 as i32 as u32 };
            let plane = if (plane as i32) < 0 { lit::NONE } else { plane };
            assert_eq!(
                (e.first_index, e.triangle, e.plane.get()),
                (u32::from(h(at)), u32::from(h(at + 2)), plane),
                "{label}: owner {o} entry {k}"
            );
        }
    }
}

#[test]
#[ignore = "reads the owner's Halo 2 ISO (H2_DISC)"]
fn every_disc_structure_twins_its_collision() {
    let limits = GeoLimits {
        section_parts: 256,
        ..GeoLimits::RETAIL
    };
    let (mut structures, mut refused, mut bsps, mut keyed, mut breakable, mut ringless, mut refs, mut no_pathfinding) =
        (0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
    let (mut mopp_bytes, mut block_bytes) = (0usize, 0usize);
    let (mut lit_bytes, mut lit_largest, mut lit_entries) = (0usize, 0usize, 0u64);
    for_each_tag(&[SBSP], |label, _, view, root| {
        assert_eq!(root, view.address(), "{label}: the structure's payload starts at its root");
        let bytes = view.bytes();
        let g = Payload { address: root, bytes };
        let c = match wide_twin::collision(bytes, root, &limits) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("{label}: the twin refuses the structure's collision: {e}");
                refused += 1;
                return;
            }
        };

        // The block: the guest decode of every BSP, in order.
        let headers = wide_twin::headers(&g, root).unwrap();
        let back = decode_collision(&c.block, &limits).unwrap_or_else(|e| panic!("{label}: the block reads back: {e}"));
        assert_eq!(back.len(), headers.len(), "{label}: BSPs in the block");
        for (i, (&at, got)) in headers.iter().zip(&back).enumerate() {
            let bsp = Bsp::read_header(&g, at)
                .and_then(|h| Bsp::decode(&g, at, h, &TWIN_CONSTS))
                .unwrap_or_else(|b| panic!("{label}: BSP {i}: {b:?}"));
            let mut want: WideBsp = bsp.wide(&g).unwrap_or_else(|b| panic!("{label}: BSP {i}: {b:?}"));
            for s in &mut want.surfaces {
                s.flags &= !SURFACE_BREAKABLE;
            }
            assert!(*got == want, "{label}: BSP {i}: the block's record differs from the guest decode's");
        }
        assert_eq!(c.surfaces as usize, back[0].surfaces.len(), "{label}: structure surfaces");

        // The program: each collidable with a polygon, once.
        let mut level = WideLevel::new();
        let first = level.add_block(&c.block, &limits, &TWIN_CONSTS, &[]).unwrap();
        let geo = wide_install::structure_geo(&g, root, &level, first).unwrap();
        let mut want: Vec<u32> = geo.keyed_polygons().map(|(k, _)| k).collect();
        want.sort_unstable();
        assert_eq!((c.collidables as usize, c.keyed as usize), (geo.len(), want.len()), "{label}: collidables");
        let code = mopp::Code::parse(&c.mopp).unwrap_or_else(|e| panic!("{label}: the program: {e}"));
        let mut all = mopp::Aabb { min: [f32::INFINITY; 3], max: [f32::NEG_INFINITY; 3] };
        for (_, ring) in geo.keyed_polygons() {
            for p in ring {
                for a in 0..3 {
                    let x = f32::from_bits(p[a]);
                    all.min[a] = all.min[a].min(x - 1.0);
                    all.max[a] = all.max[a].max(x + 1.0);
                }
            }
        }
        let mut got = if want.is_empty() { Vec::new() } else { mopp::query_box(&code, &all).unwrap() };
        got.sort_unstable();
        assert!(got.windows(2).all(|w| w[0] != w[1]), "{label}: a key comes back twice");
        assert!(got.iter().all(|&k| physics::unpack(k).is_some()), "{label}: a key of another type");
        assert_eq!(got, want, "{label}: the program's keys");

        // The path refs: the guest's words, through the block.
        let ours = paths::retail_refs(bytes, root, c.surfaces).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_eq!(ours, guest_refs(&g, root, c.surfaces), "{label}: path refs");
        match &ours {
            Some(r) => {
                assert_eq!(paths::decode(&paths::encode(r), &limits).as_ref(), Ok(r), "{label}: the path refs block");
                refs += r.len() as u64;
            }
            None => no_pathfinding += 1,
        }

        // The lit block: what the structure hit reads, through the block.
        let source = wide_bsp::read_sbsp(bytes, root).unwrap_or_else(|e| panic!("{label}: {e}"));
        let node_plane = |o: usize, n: u32| Some(source.bsps.get(o)?.nodes.get(n as usize)?.plane);
        let l = lit::retail(bytes, root, &node_plane).unwrap_or_else(|e| panic!("{label}: the lit block: {e}"));
        assert_eq!(l.owners.len(), back.len(), "{label}: one lit owner per BSP");
        guest_runs(&g, root, &l, &label);
        let block = lit::encode(&l);
        assert_eq!(lit::decode(&block, &limits).as_ref(), Ok(&l), "{label}: the lit block");
        lit_bytes += block.len();
        lit_largest = lit_largest.max(block.len());
        lit_entries += l.owners.iter().map(|o| o.entries.len() as u64).sum::<u64>();

        structures += 1;
        bsps += back.len() as u64;
        keyed += u64::from(c.keyed);
        breakable += u64::from(c.breakable);
        ringless += u64::from(c.ringless);
        mopp_bytes = mopp_bytes.max(c.mopp.len());
        block_bytes = block_bytes.max(c.block.len());
    });
    eprintln!(
        "{structures} structures twinned ({refused} refused), {bsps} BSPs equal to the guest decode, {keyed} collidables keyed once, \
         {breakable} breakable surfaces made solid, {ringless} surfaces with no ring, {refs} path refs equal \
         ({no_pathfinding} structures with no pathfinding block); largest block {block_bytes} bytes, largest program {mopp_bytes}; \
         lit blocks {lit_bytes} bytes in all ({lit_entries} entries), largest {lit_largest}"
    );
    assert!(structures > 0, "no structure on the disc was twinned");
}
