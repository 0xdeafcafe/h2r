//! J from its six stack arguments through the BSP, liquid and live-object
//! loops to its return. The lifted arm executes every callee on synthetic
//! memory. Record padding starts nonzero, and marks can wrap or repeat.
use super::*;
#[path = "query/batch.rs"]
mod batch;

const CLUSTER_RECORDS: u32 = TOPOLOGY;
const BOUNDARIES: u32 = TOPOLOGY + 0x400;
const MATERIALS: u32 = TOPOLOGY + 0x800;
const HANDLE: u32 = 0x1234_0005;
/// The wide level is process-wide: the tests that install one take turns.
static WIDE_LEVEL: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) fn fixture(image: &[u8], wall: bool, flags: u32, epoch: u32) -> Ram<'_> {
    let mut m = fresh(image);
    write_bsp(&mut m, &structure_bsp(wall));
    fill(&mut m, flags, epoch);
    m
}

/// The fixture's structure BSP: the plane `x = 0`, leaf 0 in front, solid
/// (`wall`) or leaf 1 behind, one square surface on the plane.
fn structure_bsp(wall: bool) -> Builder {
    let mut b = Builder::default();
    b.planes.push([1.0, 0.0, 0.0, 0.0]);
    b.nodes.push((
        0,
        synth::leaf(0),
        if wall { synth::SOLID } else { synth::leaf(1) },
    ));
    b.leaves.extend([(0, 1, 0), (0, 0, 0)]);
    b.refs.push((0, synth::surface(0)));
    let edge = b.ring(
        0,
        &[
            [0.0, -2.0, -2.0],
            [0.0, 2.0, -2.0],
            [0.0, 2.0, 2.0],
            [0.0, -2.0, 2.0],
        ],
        false,
    );
    b.surfaces.push((0, edge, 0, 2, 0));
    b
}

/// The fixture's globals, structure, cluster, references and arguments.
fn fill(m: &mut Ram<'_>, flags: u32, epoch: u32) {
    for (at, val) in [
        (layout::STRUCTURE_BSP, BSP),
        (0x004e_0340, BSP),
        (layout::ACTIVE_STRUCTURE, STRUCTURE),
        (0x004e_d280, MASK),
        (STRUCTURE + 0x10, MATERIALS),
        (STRUCTURE + 0x30, CLUSTERS),
        (STRUCTURE + 0x68, BOUNDARIES),
        (STRUCTURE + 0x9c, 1),
        (STRUCTURE + 0xa0, CLUSTER_RECORDS),
        (CLUSTER_RECORDS + 0xa8, 0),
        (layout::FLOOD_EPOCH, epoch),
        (0x004e_7c1c, epoch),
        (layout::VISIT_GENERATION, epoch),
        (layout::CLUSTER_MARKS, epoch),
        (layout::OBJECT_MARKS + 4 * 5, epoch),
        (STACK + 4, flags),
        (STACK + 8, START),
        (STACK + 12, DELTA),
        (STACK + 16, HANDLE),
        (STACK + 20, u32::MAX),
        (STACK + 24, OUT),
    ] {
        m.word(at, val);
    }
    m.store(layout::BSP_INDEX, &0i16.to_le_bytes());
    m.store(CLUSTERS, &0u16.to_le_bytes());
    m.store(CLUSTERS + 8, &0u16.to_le_bytes());
    m.store(MATERIALS + 8, &37u16.to_le_bytes());
    m.store(CLUSTER_RECORDS + 0x70, &[0x80]);
    m.store(BOUNDARIES + 2, &55u16.to_le_bytes());
    put_vector(m, BOUNDARIES + 4, [1.0, 0.0, 0.0]);
    m.float(BOUNDARIES + 16, -1.0);
    let (heads, array, refs) = REFERENCES[0];
    m.word(layout::COLLIDEABLE_HEADS, heads);
    m.word(layout::COLLIDEABLE_ARRAY, array);
    m.word(heads, 0);
    m.word(array + 0x24, 0x20);
    m.word(array + 0x44, refs);
    for i in 0..2 {
        let r = refs + 0x20 * i;
        m.word(r + 4, HANDLE);
        m.word(r + 8, if i == 0 { 1 } else { u32::MAX });
        m.word(r + 0xc, 0);
        put_vector(m, r + 0x10, [0.0, 0.0, 0.0]);
        m.float(r + 0x1c, 3.0);
    }
    put_vector(m, START, [-2.0, 0.0, 0.0]);
    put_vector(m, DELTA, [4.0, 0.0, 0.0]);
    m.store(OUT, &[0xa5; 0x5c]);
}

/// J on a wide structure BSP (docs/engine/wide-geometry.md), installed
/// under a name no guest byte backs: the record holds the guest decode's
/// bytes but for the ids (`+0x4c`, `+0x50` none, `+0x54` 0, `+0x5a` none;
/// the surface's flags and breakable index stay), and the installed entry keeps the ids in a
/// `WideHit` under the record and the game tick (`[[0x510c54] + 8]`). A
/// miss J writes to the same record forgets it.
#[test]
fn a_wide_structure_bsp_answers_j_with_its_ids_beside_the_record() {
    use sim_collision::Bsp;
    use sim_collision::synth::{CONSTS, Image};
    use sim_collision::wide_level::{self, WideLevel};
    with_oracle("whole collision query on a wide BSP", |_, image| {
        let _one = WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
        static EPOCH: Epoch = Epoch::new();
        /// No other test names it, and nothing is written there.
        const WIDE: u32 = 0x0065_0000;
        const TIME: u32 = 0x0065_1000;
        const TICK: u32 = 77;
        let b = structure_bsp(true);
        let mut img = Image::new(BSP, b.size() as usize);
        b.write(BSP, |a, d| img.put(a, d));
        let header = Bsp::read_header(&img, BSP).unwrap();
        let decoded = Bsp::decode(&img, BSP, header, &CONSTS).unwrap();
        let mut level = WideLevel::new();
        level
            .add(Bsp::from_wide(&decoded.wide(&img).unwrap(), &CONSTS, Some(WIDE)).unwrap())
            .unwrap();
        let cpu = CpuAbi {
            esp: STACK,
            mxcsr: 0x1fa0,
            ..CpuAbi::xbox_thread()
        };
        let world = CollisionWorld::new(&EPOCH);
        let run = |mut m: Ram<'_>| {
            let mut c = cpu;
            let ret = adapter::query::query(&mut c, &mut m, &world).unwrap();
            assert!(ret.is_some(), "J declined: {:?}", sim_collision::take_bail());
            let mut r = [0u8; 0x5c];
            m.read(OUT, &mut r).unwrap();
            (r, c.eax & 0xff)
        };
        let mut m = fixture(image, true, 1, 0x6123_abcd);
        m.word(points::GAME_TIME.base, TIME);
        m.word(TIME + 8, TICK);
        let from_guest = run(m.clone());
        m.word(layout::STRUCTURE_BSP, WIDE);
        m.word(0x004e_0340, WIDE);
        let mut miss = m.clone();
        put_vector(&mut miss, START, [1.0, 0.0, 0.0]);
        put_vector(&mut miss, DELTA, [1.0, 0.0, 0.0]);
        // The level is process-wide: take it down before any assert.
        wide_level::install(level);
        let from_wide = run(m);
        let kept = (wide_level::surface_of(OUT, TICK), wide_level::plane_of(OUT, TICK));
        let missed = run(miss);
        let forgotten = wide_level::surface_of(OUT, TICK);
        wide_level::install(WideLevel::new());

        let mut want = from_guest;
        want.0[0x4c..0x54].copy_from_slice(&[0xff; 8]);
        want.0[0x54..0x58].fill(0);
        want.0[0x5a..0x5c].copy_from_slice(&[0xff; 2]);
        assert_eq!(from_guest.1, 1);
        assert_eq!(from_wide, want);
        assert_eq!(kept.0.map(|(bsp, s)| (bsp, s.get())), Some((0, 0)));
        assert_eq!(kept.1.map(|p| p.id.get()), Some(0));
        assert_eq!(missed.1, 0);
        assert_eq!(forgotten, None);
    });
}

/// A hit on a surface past 65,535 (`past_caps::HIGH`, the wall of
/// `sim_collision::bsp::wide::past_caps`) through J, read back by the
/// readers that replace the lifted ones (`sim_bridge::sim_hit_readers`,
/// docs/engine/wide-geometry.md): the rest record's copy holds it for the
/// item, the next tick drops J's hit, and the item impulse `0x10cf80`
/// still snaps the item onto the wall's plane; the sector reader walks the
/// pathfinding 2D BSP from the surface's ref along that plane.
#[test]
fn a_wide_hit_past_65535_reads_back_after_the_tick() {
    use guest_layout::entry::{Cx, EntryFuture, GuestCall, Regs, testing};
    use guest_layout::testing::FakeGuest;
    use sim_bridge::sim_hit_readers::sector::{SurfaceRefs, wide_sector};
    use sim_bridge::sim_hit_readers::{impulse, sites};
    use sim_collision::bsp::wide::past_caps;
    use sim_collision::synth::CONSTS;
    use sim_collision::wide_level::{self, WideLevel};

    /// The test's block: every wide surface's ref is the 2D BSP's node 0.
    struct Node0;
    impl SurfaceRefs for Node0 {
        fn surface_ref(&self, _bsp: u32, _surface: u32) -> Option<u32> {
            Some(0x8000_0000)
        }
    }
    fn entry(cx: Cx) -> EntryFuture {
        Box::pin(impulse::impulse_entry(cx))
    }

    with_oracle("the readers of a wide hit", |_, image| {
        let _one = WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
        static EPOCH: Epoch = Epoch::new();
        /// No other test names it, and nothing is written there.
        const WIDE: u32 = 0x0065_8000;
        const TIME: u32 = 0x0065_9000;
        const TICK: u32 = 300;
        const OBJECT: u32 = 0xe203_0003;
        const OBJECTS: u32 = 0x0060_0000;
        const BODY: u32 = 0x0060_1000;
        const VECTOR: u32 = 0x0060_2000;
        const PATHFINDING: u32 = 0x0060_6000;
        const NODES: u32 = 0x0060_6200;
        const ARENA: u32 = 0x0070_0000;
        const ESP: u32 = OUT - 0x58;

        let block = sim_collision::bsp::encode_collision(&[past_caps::past_caps()]);
        let mut level = WideLevel::new();
        level.add_block(&block, &past_caps::LIMITS, &CONSTS, &[WIDE]).unwrap();
        let cpu = CpuAbi {
            esp: STACK,
            mxcsr: 0x1fa0,
            ..CpuAbi::xbox_thread()
        };
        let world = CollisionWorld::new(&EPOCH);
        let mut m = fixture(image, true, 1, 0x6123_abcd);
        m.word(points::GAME_TIME.base, TIME);
        m.word(TIME + 8, TICK);
        m.word(layout::STRUCTURE_BSP, WIDE);
        m.word(0x004e_0340, WIDE);
        // Into the wall's upper half: `past_caps::HIGH`.
        put_vector(&mut m, START, [-2.0, 1.0, 1.0]);
        put_vector(&mut m, DELTA, [4.0, 0.0, 0.0]);

        // The level is process-wide: take it down before any assert.
        wide_level::install(level);
        let hit = {
            let mut c = cpu;
            adapter::query::query(&mut c, &mut m, &world).unwrap().map(|_| c.eax & 0xff)
        };
        let mut record = [0u8; 0x5c];
        m.read(OUT, &mut record).unwrap();
        let kept = wide_level::hit_of(OUT, TICK);

        // The guest's view the readers take: the record where J wrote it,
        // the item's rest write over it (`0x10b850`'s frame), the
        // structure's pathfinding block, the item's body.
        let mut g = FakeGuest::new();
        g.map(ARENA, 0x0010_0000);
        g.put(OUT, &record);
        g.put_u32(0x004e_0340, WIDE);
        g.put_u32(points::GAME_TIME.base, TIME);
        g.put_u32(TIME + 8, TICK);
        g.put_u32(0x004e_0300, OBJECTS);
        g.put_u32(OBJECTS + 0x44, OBJECTS + 0x100);
        g.put_u32(OBJECTS + 0x100 + 3 * 12 + 8, BODY);
        g.put_u32(ESP + 0x140, OBJECT);
        g.put_u32(0x004e_0348, PATHFINDING - 0x100);
        g.put_u32(PATHFINDING - 0x100 + 0xc4, 1);
        g.put_u32(PATHFINDING - 0x100 + 0xc8, PATHFINDING);
        g.put_u32(PATHFINDING, 10);
        g.put_u32(PATHFINDING + 0x18, 1);
        g.put_u32(PATHFINDING + 0x1c, NODES);
        // Node 0: `p0 > 0` in front (sector 7), else behind (sector 8).
        for (k, w) in [1.0f32.to_bits(), 0, 0, 7, 8].into_iter().enumerate() {
            g.put_u32(NODES + 4 * k as u32, w);
        }
        let sector = kept.and_then(|h| {
            let plane = wide_level::plane_of_hit(&h)?;
            wide_sector(&g, &h, &plane, &Node0, OUT + 8).ok()
        });
        sites::rest_write(&g, ESP, BODY);
        let held = wide_level::held_surface_of(OBJECT);

        // The next tick: J's hit goes, the held one stays.
        g.put_u32(TIME + 8, TICK + 1);
        wide_level::clear_hits(TICK + 1);
        let dropped = wide_level::hit_of(OUT, TICK);
        g.put_u8(BODY + 0x12c, 0x20);
        g.put_u32(BODY + 0x14, u32::MAX);
        g.put_u16(BODY + 0x132, 0xffff);
        g.put_u16(BODY + 0x134, 0xffff);
        g.put_u32(BODY + 0x14c, 0);
        for (k, x) in [1.0f32, 0.0, 0.0].into_iter().enumerate() {
            g.put_u32(VECTOR + 4 * k as u32, x.to_bits());
        }
        // The marker's point, in the impulse's frame (`esp - 0xb0 + 0xa0`).
        let esp = ARENA + 0x8000;
        for (k, x) in [1.0f32, 2.0, 3.0].into_iter().enumerate() {
            g.put_u32(esp - 0x10 + 4 * k as u32, x.to_bits());
        }
        g.put_u32(esp + 4, OBJECT);
        g.put_u32(esp + 8, 0);
        g.put_u32(0x004e_7408, ARENA + 0x100);
        g.put_u32(0x0046_87b0, ARENA + 0x200);
        let mut placed = None;
        let run = testing::run(&entry, g, Regs { eax: VECTOR, esp, ..Regs::default() }, |c: &GuestCall, mem| {
            if c.target == 0x000b_75a0 {
                placed = Some([0, 4, 8].map(|o| mem.u32(c.eax.unwrap() + o).unwrap()));
            }
            Regs { eax: u32::from(c.target == 0x000b_8d30), xmm0: u128::from(1.0f32.to_bits()), ..Regs::default() }
        });
        let released = wide_level::release_held(OBJECT);
        wide_level::install(WideLevel::new());

        assert_eq!(hit, Some(1), "J hit the wall: {:?}", sim_collision::take_bail());
        assert_eq!(&record[0x4c..0x54], &[0xff; 8], "no leaf or surface word");
        let kept = kept.expect("J kept the wide hit");
        assert_eq!((kept.surface.get(), kept.plane.get(), kept.flip), (past_caps::HIGH, past_caps::WALL, true));
        assert!(kept.surface.get() > 65_535);
        // The wall's flipped plane is `-1, 0, 0`: the largest axis is x,
        // its sign negative, so the walk takes `(z, y)` of the hit point,
        // whose `z` is 1: in front of node 0.
        assert_eq!(sector, Some(7));
        assert_eq!(held.map(|(b, s)| (b, s.get())), Some((0, past_caps::HIGH)));
        assert_eq!(dropped, None);
        run.result.unwrap();
        let k = 0.05f32 - -1.0f32;
        assert_eq!(placed, Some([1.0f32 - k, 2.0, 3.0].map(f32::to_bits)));
        assert!(released);
    });
}

#[test]
fn structure_liquid_and_reference_order_match_the_lifted_query() {
    with_oracle("whole collision query", |oracle, image| {
        static EPOCH: Epoch = Epoch::new();
        for (wall, flags, kind) in [
            (false, 0, 0),
            (true, 1, 1),
            (true, 1 | (1 << 29), 1),
            (false, 2, 2),
            (true, 3, 2),
            (true, 3 | (1 << 28), 1),
            (false, 8, 0),
            (false, 14, 2),
            (false, 14 | (1 << 28), 2),
            (false, 14 | (1 << 29), 2),
        ] {
            for generation in [0x6123_abcd, u32::MAX] {
                let m = fixture(image, wall, flags, generation);
                let before = m.overlay.clone();
                // PE already sticky, then clear: J's flags are the guest's.
                let cpu = CpuAbi {
                    esp: STACK,
                    mxcsr: if generation == u32::MAX { 0x1f80 } else { 0x1fa0 },
                    ..CpuAbi::xbox_thread()
                };
                let world = CollisionWorld::new(&EPOCH);
                let mut guest = m.clone();
                let mut c = ir_cpu(&cpu);
                oracle.run(&mut c, &mut guest, points::SIM_COLLISION_QUERY.base);
                assert_eq!(
                    sim::Memory::u32(&guest, OUT).unwrap(),
                    kind,
                    "wall={wall} flags={flags:#x}"
                );
                for _ in 0..2 {
                    let mut native = m.clone();
                    let predicted =
                        adapter::query::Prediction::gather(&cpu, &mut native, &world).unwrap();
                    assert_eq!(native.overlay, before);
                    assert_eq!(
                        predicted.compare(c.gpr[0] as u8, &guest).unwrap(),
                        None,
                        "wall={wall} flags={flags:#x} epoch={generation:#x}"
                    );
                    let mut corrupt = guest.clone();
                    corrupt.store(OUT + 0x26, &[3]);
                    assert!(
                        predicted
                            .compare(c.gpr[0] as u8, &corrupt)
                            .unwrap()
                            .is_some()
                    );
                    if flags == 8 {
                        corrupt = guest.clone();
                        corrupt.word(layout::OBJECT_MARKS + 4 * 5, generation);
                        assert!(
                            predicted
                                .compare(c.gpr[0] as u8, &corrupt)
                                .unwrap()
                                .is_some()
                        );
                    }
                }
                // The installed body: every byte the guest left outside
                // its dead stack (its frames below the entry and the
                // arguments it pops, but not the flags argument it
                // rewrites), AL and the callee-saved registers.
                let (mut nc, mut nm) = (cpu, m.clone());
                let t = adapter::query::query(&mut nc, &mut nm, &world)
                    .unwrap()
                    .unwrap_or_else(|| panic!("flags={flags:#x}: declined {:?}", sim_collision::take_bail()));
                let label = format!("native wall={wall} flags={flags:#x} epoch={generation:#x}");
                assert_eq!(t.target_pc, HARNESS_EXIT, "{label}");
                let returned = lifted::cpu::from_interp(&c);
                assert_eq!(nc.eax & 0xff, returned.eax & 0xff, "{label}: AL");
                assert_eq!(
                    (nc.esp, nc.ebx, nc.ebp, nc.esi, nc.edi),
                    (returned.esp, returned.ebx, returned.ebp, returned.esi, returned.edi),
                    "{label}: callee-saved"
                );
                assert_eq!(nc.mxcsr, returned.mxcsr, "{label}: MXCSR");
                assert_eq!(nc.x87.status & 0x20, returned.x87.status & 0x20, "{label}: x87 PE");
                let dead = (STACK - 0x10000, STACK + 4 + 0x18);
                for at in nm.touched(&guest, STACK, dead).into_iter().chain(STACK + 4..STACK + 8) {
                    assert_eq!(nm.get(at), guest.get(at), "{label}: byte {at:#x}");
                }
            }
        }
    });
}

#[test]
fn query_reaches_model_and_instance_walks_and_compares_their_marks() {
    with_oracle(
        "whole collision query with model and instance hits",
        |oracle, image| {
            for object in [false, true] {
                for first in [0, 1 << 28] {
                    let flags = first | if object { 8 } else { 4 };
                    let mut m = fixture(image, false, flags, 23);
                    // Keep the structure's BSP apart from the model's own part.
                    let mut scene = Builder::default();
                    scene.planes.push([0., 0., 1., -1.]);
                    scene.nodes.push((0, synth::leaf(0), synth::leaf(0)));
                    scene.leaves.push((0, 0, 0));
                    scene.write(OTHER_BSP, |at, b| m.store(at, b));
                    m.word(0x004e_0340, OTHER_BSP);
                    m.word(layout::STRUCTURE_BSP, OTHER_BSP);
                    let (expected, mark) = if object {
                        super::model::fixture(&mut m);
                        let object = super::model::ROOT;
                        let data = REFERENCES[0].2;
                        for row in [data, data + 0x20] {
                            m.word(row + 4, object);
                            m.float(row + 0x1c, 100.);
                        }
                        put_vector(&mut m, START, [0., -4., 0.]);
                        put_vector(&mut m, DELTA, [0., 12., 0.]);
                        (4, layout::OBJECT_MARKS + 4 * (object & 0xffff))
                    } else {
                        super::instance::populate_instance_cluster(&mut m, 2.);
                        put_vector(&mut m, START, [3., 3., 2.]);
                        put_vector(&mut m, DELTA, [0., 4., 0.]);
                        (3, adapter::instance::MARK_BASE)
                    };
                    let cpu = CpuAbi {
                        esp: STACK,
                        mxcsr: 0x1fa0,
                        ..CpuAbi::xbox_thread()
                    };
                    let mut guest = m.clone();
                    let mut c = ir_cpu(&cpu);
                    oracle.run(&mut c, &mut guest, points::SIM_COLLISION_QUERY.base);
                    assert_eq!(sim::Memory::u32(&guest, OUT).unwrap(), expected);
                    static EPOCH: Epoch = Epoch::new();
                    let world = CollisionWorld::new(&EPOCH);
                    let p = adapter::query::Prediction::gather(&cpu, &mut m, &world).unwrap();
                    assert_eq!(p.compare(c.gpr[0] as u8, &guest).unwrap(), None);
                    let extra = mark + 0x40;
                    let untouched = sim::Memory::u32(&guest, extra).unwrap();
                    guest.word(extra, !untouched);
                    assert!(p.compare(c.gpr[0] as u8, &guest).unwrap().is_some());
                }
            }
        },
    );
}

#[test]
fn query_declines_when_live_sources_alias_the_recursive_frame_or_result() {
    with_oracle("whole query preflight", |_, image| {
        let cpu = CpuAbi {
            esp: STACK,
            mxcsr: 0x1fa0,
            ..CpuAbi::xbox_thread()
        };
        static EPOCH: Epoch = Epoch::new();
        let world = CollisionWorld::new(&EPOCH);
        for (at, alias) in [
            (STACK + 24, layout::ACTIVE_STRUCTURE),
            (STACK + 24, BSP),
            (STACK + 8, STACK - 0x800),
        ] {
            let mut m = fixture(image, false, 8, 23);
            m.word(at, alias);
            let before = m.overlay.clone();
            assert!(matches!(
                adapter::query::Prediction::gather(&cpu, &mut m, &world),
                Err(sim_collision::Bail::Alias)
            ));
            assert_eq!(m.overlay, before);
        }
        let mut m = fixture(image, false, 8, 23);
        let dirty = CpuAbi {
            eflags: cpu.eflags | 1 << 10,
            ..cpu
        };
        assert!(matches!(
            adapter::query::Prediction::gather(&dirty, &mut m, &world),
            Err(sim_collision::Bail::Env)
        ));
    });
}
