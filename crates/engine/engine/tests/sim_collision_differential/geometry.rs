//! The collision geometry helpers against the lifted guest: the plane fetch
//! `0x14a300`, the sphere root `0x11e6f0`, the triangle test `0x11e800`
//! (its dominant-axis callee `0x120850` runs as guest code between the
//! port's segments), the cone flood `0x14a6d0` and the model hit `0x14a8e0`
//! (the early exits; its callees need a loaded render model). The CPU,
//! flags, x87 state and every stored byte must match.
use super::*;
use sim_collision_bridge::clusters::{cone_flood, model_hit, plane};
use sim_collision_bridge::queries::{ray_triangle, sphere_root};

type Body<'b> = &'b dyn Fn(&mut CpuAbi, &mut Ram<'_>, u32) -> Result<TransferAbi, GuestFault>;

const BSP: u32 = 0x0065_0000;
const PLANES: u32 = 0x0065_1000;
const OUT: u32 = 0x0065_2000;
const VERTS: u32 = 0x0065_3000;
const STRUCTURE: u32 = 0x0065_4000;
const CLUSTER_ARRAY: u32 = 0x0065_5000;
const PORTAL_ARRAY: u32 = 0x0065_6000;
const PORTAL_LISTS: u32 = 0x0065_7000;
const LISTED: u32 = 0x0065_8000;
const COUNT: u32 = 0x0065_8800;

fn run_port<'m>(
    oracle: &mut Oracle<'_>,
    c: &CpuAbi,
    m: &Ram<'m>,
    case: &str,
    entry: u32,
    sites: &[u32],
    body: Body<'_>,
) -> (Cpu, Ram<'m>) {
    let mut abi = *c;
    let mut mem = m.clone();
    let mut pc = entry;
    let mut transfer = body(&mut abi, &mut mem, pc)
        .unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
    let mut got = ir_cpu(&abi);
    for _ in 0..4_000_000 {
        pc = transfer.target_pc;
        got.eip = pc;
        if pc == HARNESS_EXIT {
            return (got, mem);
        }
        if pc == entry || sites.contains(&pc) {
            let mut abi = lifted::cpu::from_interp(&got);
            transfer = body(&mut abi, &mut mem, pc)
                .unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
            got = lifted::cpu::to_interp(&abi);
            continue;
        }
        oracle.prime(pc);
        let step = interp::step(&mut got, &mut mem, &oracle.cache[&pc])
            .unwrap_or_else(|e| panic!("{case} at {pc:#x}: {e:?}"));
        transfer = TransferAbi::jump(step.target());
    }
    panic!("{case}: step limit at {pc:#x}");
}

fn compare(
    oracle: &mut Oracle<'_>,
    c: &CpuAbi,
    m: &Ram<'_>,
    case: &str,
    entry: u32,
    sites: &[u32],
    body: Body<'_>,
) {
    let (mut gc, mut gm) = (ir_cpu(c), m.clone());
    oracle.run(&mut gc, &mut gm, entry);
    let (got, nm) = run_port(oracle, c, m, case, entry, sites, body);
    assert_eq!(unrecorded(got), unrecorded(gc), "{case}: CPU");
    for p in nm.touched(&gm, c.esp, (0, 0)) {
        assert_eq!(nm.get(p), gm.get(p), "{case}: byte at {p:#x}");
    }
}

/// The float environments the ports answer: masked exceptions, nearest
/// rounding, any precision, an empty x87 stack.
fn float_env(c: &mut CpuAbi, rng: &mut Rng) {
    c.mxcsr = [0x1f80, 0x1fa0][rng.below(2) as usize];
    c.x87.control = [0x027f, 0x037f, 0x007f][rng.below(3) as usize];
    c.x87.tag = 0xffff;
    c.x87.status = (rng.below(8) as u16) << 11;
}

/// A coordinate: mostly the eighth grid, sometimes a special value.
fn value(rng: &mut Rng, r: u32) -> f32 {
    match rng.below(64) {
        0 => f32::NAN,
        1 => -0.0,
        2 => f32::from_bits(1),
        3 => f32::INFINITY,
        _ => rng.eighths(r),
    }
}

fn put3(m: &mut Ram<'_>, at: u32, v: [f32; 3]) {
    for (i, x) in v.into_iter().enumerate() {
        m.float(at + 4 * i as u32, x);
    }
}

#[test]
fn plane_fetch_matches_the_guest() {
    with_oracle("plane fetch differential test", |oracle, image| {
        let m0 = fresh(image);
        for n in 0..64u64 {
            let mut rng = Rng(0x5eed_0a30_0000_0001 ^ (n + 1));
            let mut m = m0.clone();
            m.word(BSP + 0xc, PLANES);
            for i in 0..16u32 {
                m.float(PLANES + 4 * i, value(&mut rng, 8));
            }
            m.word(STACK + 4, BSP);
            let mut c = entry_cpu(&mut rng, points::COLLISION_PLANE_FETCH.base);
            c.esp = STACK;
            float_env(&mut c, &mut rng);
            c.eax = OUT;
            // Bit 15 flips the plane; the bits above and between are kept.
            let index = rng.below(3);
            c.edx = (rng.next() & 0xffff_0000) | index | (u32::from(rng.chance(2)) << 15);
            compare(
                oracle,
                &c,
                &m,
                &format!("plane {n} edx {:#x}", c.edx),
                points::COLLISION_PLANE_FETCH.base,
                plane::SITES,
                &|c, g, pc| plane::run(c, g, pc),
            );
        }
    });
}

#[test]
fn sphere_root_matches_the_guest() {
    with_oracle("sphere root differential test", |oracle, image| {
        let m0 = fresh(image);
        for n in 0..160u64 {
            let mut rng = Rng(0x5eed_0a30_0000_1001 ^ (n + 1));
            let mut m = m0.clone();
            let (centre, start, direction) = (VERTS, VERTS + 0x20, VERTS + 0x40);
            let v = |rng: &mut Rng, r: u32| [value(rng, r), value(rng, r), value(rng, r)];
            put3(&mut m, centre, v(&mut rng, 2));
            // Start near, on and far from the sphere; direction toward it
            // or away.
            let s = if rng.chance(3) { v(&mut rng, 1) } else { v(&mut rng, 6) };
            put3(&mut m, start, s);
            let d = if rng.chance(4) { [-s[0], -s[1], -s[2]] } else { v(&mut rng, 4) };
            put3(&mut m, direction, d);
            m.float(STACK + 4, (rng.below(5) + 1) as f32 * 0.5);
            let mut c = entry_cpu(&mut rng, points::COLLISION_SPHERE_ROOT.base);
            c.esp = STACK;
            float_env(&mut c, &mut rng);
            (c.eax, c.ecx, c.edx) = (centre, start, direction);
            compare(
                oracle,
                &c,
                &m,
                &format!("sphere root {n}"),
                points::COLLISION_SPHERE_ROOT.base,
                sphere_root::SITES,
                &|c, g, pc| sphere_root::run(c, g, pc),
            );
        }
    });
}

#[test]
fn ray_triangle_matches_the_guest() {
    with_oracle("ray triangle differential test", |oracle, image| {
        let m0 = fresh(image);
        for n in 0..160u64 {
            let mut rng = Rng(0x5eed_0a30_0000_2001 ^ (n + 1));
            let mut m = m0.clone();
            let (v0, v1, v2, q) = (VERTS, VERTS + 0x10, VERTS + 0x20, VERTS + 0x30);
            let a = [rng.eighths(4), rng.eighths(4), rng.eighths(4)];
            let b = [rng.eighths(4), rng.eighths(4), rng.eighths(4)];
            let d = [rng.eighths(4), rng.eighths(4), rng.eighths(4)];
            let (s, t) = (rng.below(12) as f32 / 8.0 - 0.25, rng.below(12) as f32 / 8.0 - 0.25);
            let mut p: [f32; 3] =
                std::array::from_fn(|i| a[i] + (b[i] - a[i]) * s + (d[i] - a[i]) * t);
            // Off the plane, some of the time.
            if rng.chance(3) {
                p[rng.below(3) as usize] += rng.eighths(1);
            }
            if rng.chance(48) {
                p[0] = f32::NAN;
            }
            put3(&mut m, v0, a);
            put3(&mut m, v1, b);
            put3(&mut m, v2, d);
            put3(&mut m, q, p);
            m.word(STACK + 4, OUT);
            m.word(STACK + 8, OUT + 4);
            let mut c = entry_cpu(&mut rng, points::COLLISION_RAY_TRIANGLE.base);
            c.esp = STACK;
            float_env(&mut c, &mut rng);
            (c.esi, c.eax, c.ecx, c.edx) = (q, v0, v1, v2);
            compare(
                oracle,
                &c,
                &m,
                &format!("triangle {n}"),
                points::COLLISION_RAY_TRIANGLE.base,
                ray_triangle::SITES,
                &|c, g, pc| ray_triangle::run(c, g, pc),
            );
        }
    });
}

/// A small portal graph: `CLUSTERS` clusters each listing a few portals,
/// each portal joining two clusters at a point with a radius.
const CLUSTERS: u32 = 6;

fn structure(m: &mut Ram<'_>, rng: &mut Rng) {
    m.word(0x004e_0348, STRUCTURE);
    m.word(STRUCTURE + 0x60, PORTAL_ARRAY);
    m.word(STRUCTURE + 0xa0, CLUSTER_ARRAY);
    let portals = 10u32;
    for p in 0..portals {
        let at = PORTAL_ARRAY + 0x24 * p;
        let a = rng.below(CLUSTERS) as u16;
        let b = (a + 1 + rng.below(CLUSTERS - 1) as u16) % CLUSTERS as u16;
        m.store(at, &a.to_le_bytes());
        m.store(at + 2, &b.to_le_bytes());
        put3(m, at + 8, [rng.eighths(8), rng.eighths(8), rng.eighths(8)]);
        m.float(at + 0x14, rng.below(6) as f32 * 0.5);
    }
    for k in 0..CLUSTERS {
        let at = CLUSTER_ARRAY + 0xb0 * k;
        let list = PORTAL_LISTS + 0x40 * k;
        let count = rng.below(5);
        m.word(at + 0x8c, count);
        m.word(at + 0x90, list);
        for i in 0..count {
            m.store(list + 2 * i, &(rng.below(portals) as u16).to_le_bytes());
        }
    }
    // The counter and the marks, some already at the counter's next value.
    m.word(0x004e_7414, 100);
    for k in 0..CLUSTERS {
        m.word(0x004e_7418 + 4 * k, if rng.chance(4) { 101 } else { rng.below(100) });
    }
}

#[test]
fn cone_flood_matches_the_guest() {
    with_oracle("cone flood differential test", |oracle, image| {
        let m0 = fresh(image);
        for n in 0..120u64 {
            let mut rng = Rng(0x5eed_0a30_0000_3001 ^ (n + 1));
            let mut m = m0.clone();
            structure(&mut m, &mut rng);
            let (point, direction) = (VERTS, VERTS + 0x20);
            put3(&mut m, point, [rng.eighths(4), rng.eighths(4), rng.eighths(4)]);
            put3(&mut m, direction, [rng.eighths(2), rng.eighths(2), rng.eighths(2)]);
            let (range, width) = (rng.below(40) as f32 * 0.5, rng.below(8) as f32 * 0.25);
            let capacity = [0, 1, 2, 3, 8][rng.below(5) as usize];
            for (k, w) in [point, direction, range.to_bits(), width.to_bits(), capacity, LISTED, if rng.chance(2) { COUNT } else { 0 }]
                .into_iter()
                .enumerate()
            {
                m.word(STACK + 4 + 4 * k as u32, w);
            }
            for k in 0..16 {
                m.word(LISTED + 4 * k, 0xa5a5_a5a5);
            }
            let mut c = entry_cpu(&mut rng, points::COLLISION_CONE_FLOOD.base);
            c.esp = STACK;
            float_env(&mut c, &mut rng);
            c.edx = (rng.next() & 0xffff_0000) | rng.below(CLUSTERS);
            let scale = (rng.below(8) as f32 + 1.0) * 0.5;
            c.xmm[5] = u128::from(scale.to_bits()).to_le_bytes();
            compare(
                oracle,
                &c,
                &m,
                &format!("cone flood {n}"),
                points::COLLISION_CONE_FLOOD.base,
                cone_flood::SITES,
                &|c, g, pc| cone_flood::run(c, g, pc),
            );
        }
    });
}

/// The model hit's early exits: the object's region has no section
/// (`0xff`), or the section's lighting index is `0xff`. The callees need a
/// loaded render model, so the deeper paths are not driven here.
#[test]
fn model_hit_early_exits_match_the_guest() {
    with_oracle("model hit differential test", |oracle, image| {
        let m0 = fresh(image);
        let (tags, block, objects, array, model, record, hit) =
            (0x0065_0000, 0x0065_0100, 0x0065_0200, 0x0065_0300, 0x0065_0800, 0x0065_0400, 0x0065_0500);
        for n in 0..16u64 {
            let mut rng = Rng(0x5eed_0a30_0000_4001 ^ (n + 1));
            let mut m = m0.clone();
            m.word(0x004e_3b44, tags);
            // The render model's tag data, by handle.
            m.word(tags + 0x10 * 3 + 8, block);
            m.word(block + 0x20, 0x0065_0600);
            m.word(0x0065_0600 + 0x10 * 2 + 0xc, 0x0065_0700);
            // The lighting index the section holds: `0xff`, so the hit exits
            // before its first callee.
            m.store(0x0065_0700 + 0x20 + 0xc, &0xffu16.to_le_bytes());
            m.word(0x004e_0300, objects);
            m.word(objects + 0x44, array);
            m.word(array + 12 * 2 + 8, model);
            // The record: object handle 2, the region table at `model +
            // 0x11a`, its byte `0xff` or an index to `0xff`.
            m.word(record + 0x40, 2 | (rng.next() & 0xffff_0000));
            m.store(model + 0x11a, &0x40u16.to_le_bytes());
            m.store(record + 0x44, &2u16.to_le_bytes());
            m.store(model + 0x40 + 2, &(if n % 2 == 0 { 0xffu8 } else { 2 }).to_le_bytes());
            m.word(STACK + 4, record);
            m.word(STACK + 8, 3 | (rng.next() & 0xffff_0000));
            m.word(STACK + 12, hit);
            let mut c = entry_cpu(&mut rng, points::COLLISION_MODEL_HIT.base);
            c.esp = STACK;
            compare(
                oracle,
                &c,
                &m,
                &format!("model hit {n}"),
                points::COLLISION_MODEL_HIT.base,
                model_hit::SITES,
                &|c, g, pc| model_hit::run(c, g, pc),
            );
        }
    });
}

#[test]
fn collision_model_bsp_lookup_matches_the_original() {
    with_oracle("collision model BSP", |oracle, image| {
        let entry = 0x001e_fd80;
        let model = BSP + 0x100;
        let regions = BSP + 0x200;
        let permutations = BSP + 0x1000;
        for key in [0x0000_001a_u32, 0x0102_0304, 0xfffe_fd2b, 0x8010_7f00] {
            let [_, _, permutation, region] = key.to_le_bytes();
            let mut mem = fresh(image);
            mem.word(STACK + 4, BSP);
            mem.word(STACK + 8, key);
            mem.word(BSP + 8, model);
            mem.word(model + 0x20, regions);
            mem.word(regions + u32::from(region) * 12 + 8, permutations);
            mem.word(permutations + u32::from(permutation) * 20 + 8, VERTS);
            let mut cpu = Cpu::default();
            cpu.gpr[4] = STACK;
            let actual = model_hit::collision_bsp(|at| sim::Memory::u32(&mem, at), BSP, key).unwrap();
            oracle.run(&mut cpu, &mut mem, entry);
            assert_eq!(actual, cpu.gpr[0], "model key {key:#010x}");
        }
    });
}

#[test]
fn geometry_vertex_positions_and_nodes_match_the_original() {
    with_oracle("geometry section vertex", |oracle, image| {
        let entry = 0x0023_ac30;
        let block = BSP + 0x100;
        let compression = BSP + 0x200;
        let index = 3;
        for (kind, stride) in [(0, 0), (1, 12), (2, 6), (3, 16), (4, 8), (255, 0)] {
            let mut mem = fresh(image);
            mem.word(STACK + 4, index);
            mem.word(BSP + 0x3c, block);
            mem.store(block, &[kind]);
            mem.word(block + 8, VERTS);
            mem.word(block + 0xc, 0x80);
            mem.word(0x0046_8788, PLANES);
            put3(&mut mem, PLANES, [9.5, 1.0, -0.5]);
            put3(&mut mem, compression, [-3.0, 8.0, -99.0]);
            put3(&mut mem, compression + 12, [119.0, 10.0, 11.0]);
            let record = VERTS + 0x80 + index * stride;
            match kind {
                1 | 3 => put3(&mut mem, record, [-8.0, 32.25, 0.5]),
                2 | 4 => {
                    for (offset, component) in [0, 2, 4].into_iter().zip([i16::MIN, 137, i16::MAX]) {
                        mem.store(record + offset, &component.to_le_bytes());
                    }
                }
                _ => {}
            }
            if kind == 3 || kind == 4 {
                mem.store(record + if kind == 3 { 12 } else { 6 }, &[197]);
            }
            let mut cpu = Cpu::default();
            cpu.gpr[0] = compression;
            cpu.gpr[1] = OUT;
            cpu.gpr[2] = BSP;
            cpu.gpr[4] = STACK;
            cpu.gpr[7] = OUT + 12;
            cpu.mxcsr = 0x1f80;
            let mut mxcsr = cpu.mxcsr;
            let (position, node) = model_hit::geometry_section_vertex(&mem, &mut mxcsr, BSP, compression, index).unwrap();
            oracle.run(&mut cpu, &mut mem, entry);
            let expected = [OUT, OUT + 4, OUT + 8].map(|at| sim::Memory::u32(&mem, at).unwrap());
            assert_eq!(position, expected, "vertex kind {kind} position");
            assert_eq!(node, sim::Memory::u32(&mem, OUT + 12).unwrap(), "vertex kind {kind} node");
        }
    });
}
