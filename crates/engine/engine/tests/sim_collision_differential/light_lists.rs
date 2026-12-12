//! The light cluster lists `0x1cac60` (add), `0x1cadf0` (walk) and
//! `0x1cae40` (remove) (`sim_collision_bridge::clusters::light_lists`) against
//! the lifted guest: each entry and every resume site, the callees (the
//! datum array's allocate and free, the cluster query, the visitor) running
//! as guest code between the port's segments. The CPU, flags and every
//! stored byte must match. The sphere flood `0x14a5b0` is not driven: its
//! case needs a decoded portal structure, so the sphere is covered up to
//! the radius test.
use super::*;
use sim_collision_bridge::clusters::light_lists as l;

pub(super) type Body<'b> = &'b dyn Fn(&mut CpuAbi, &mut Ram<'_>, u32) -> Result<TransferAbi, GuestFault>;

const LISTS: u32 = 0x0072_0000;
const HEADS: u32 = 0x0072_1000;
const CELLS: u32 = 0x0072_4000;
const REFS: u32 = 0x0072_8000;
const LIGHT_HEAD: u32 = 0x0072_f000;
const CLUSTER_SET: u32 = 0x0072_f100;
const SPHERE: u32 = 0x0072_f200;
const CENTRE: u32 = 0x0072_f300;
const DATA: u32 = 0x0072_f400;
const OVERFLOW: u32 = 0x0072_f500;
const CLUSTER_STRUCT: u32 = 0x0072_f600;
const STRUCT_POINTER: u32 = 0x004e_0348;
const FLOOD_CALLS: u32 = 0x004e_7414;
const IN_FLOOD: u32 = 0x004e_7411;
const NONE: u32 = u32::MAX;
const LIGHT: u32 = 0x1234_0005;
const OTHER: u32 = 0x5678_0009;

pub(super) fn run_port<'m>(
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

pub(super) fn compare(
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

fn read_word(m: &Ram<'_>, a: u32) -> u32 {
    u32::from_le_bytes(std::array::from_fn(|i| m.get(a + i as u32)))
}

/// An empty datum array at `base`: header, bitmap at `+0x100`, data at
/// `+0x200`.
fn array(m: &mut Ram<'_>, base: u32, max: u32, stride: u32) {
    m.word(base + 0x20, max);
    m.word(base + 0x24, stride);
    m.word(base + 0x34, 0);
    m.word(base + 0x38, 0);
    m.word(base + 0x3c, 0);
    m.store(base + 0x2a, &[0]);
    m.store(base + 0x40, &0x8000u16.to_le_bytes());
    m.word(base + 0x44, base + 0x200);
    m.word(base + 0x48, base + 0x100);
    for i in 0..(max + 31) / 32 {
        m.word(base + 0x100 + 4 * i, 0);
    }
}

/// The next element of the array, in use with `salt`; its handle.
fn alloc(m: &mut Ram<'_>, base: u32, salt: u16) -> u32 {
    let index = read_word(m, base + 0x3c);
    let bits = base + 0x100 + 4 * (index / 32);
    let word = read_word(m, bits) | 1 << (index % 32);
    m.word(bits, word);
    m.word(base + 0x34, index + 1);
    m.word(base + 0x38, index + 1);
    m.word(base + 0x3c, index + 1);
    let stride = read_word(m, base + 0x24);
    m.store(base + 0x200 + index * stride, &salt.to_le_bytes());
    (u32::from(salt) << 16) | index
}

fn element(m: &Ram<'_>, base: u32, handle: u32) -> u32 {
    base + 0x200 + (handle & 0xffff) * read_word(m, base + 0x24)
}

/// A cluster reference of the light's chain: the cluster and the next.
fn reference(m: &mut Ram<'_>, cluster: i16, next: u32) -> u32 {
    let h = alloc(m, REFS, 0x8001);
    let at = element(m, REFS, h);
    m.word(at + 4, i32::from(cluster) as u32);
    m.word(at + 8, next);
    h
}

/// A cell of a cluster's chain: the light it belongs to and the next.
fn cell(m: &mut Ram<'_>, light: u32, next: u32) -> u32 {
    let h = alloc(m, CELLS, 0x8001);
    let at = element(m, CELLS, h);
    m.word(at + 4, light);
    m.word(at + 8, next);
    h
}

/// The list record, the head table and the two arrays, all empty.
fn world(m: &mut Ram<'_>, refs_max: u32, cells_max: u32) {
    m.word(LISTS, HEADS);
    m.word(LISTS + 4, CELLS);
    m.word(LISTS + 8, REFS);
    for i in 0..0x130 {
        m.word(HEADS + 4 * i, NONE);
    }
    array(m, CELLS, cells_max, 0x30);
    array(m, REFS, refs_max, 0x10);
    m.word(LIGHT_HEAD, NONE);
    m.word(STRUCT_POINTER, CLUSTER_STRUCT);
    m.word(CLUSTER_STRUCT + 0x9c, 0);
    m.store(DATA, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]);
}

fn head(m: &mut Ram<'_>, cluster: u32, h: u32) {
    m.word(HEADS + 4 * cluster, h);
}

/// Chains for `remove` and `walk`: the scenario's name and its builder.
type Scenario = (&'static str, fn(&mut Ram<'_>));

fn scenarios() -> [Scenario; 5] {
    [
        ("no clusters", |m| world(m, 0x20, 0x20)),
        ("one cluster", |m| {
            world(m, 0x20, 0x20);
            let c = cell(m, LIGHT, NONE);
            head(m, 2, c);
            let r = reference(m, 2, NONE);
            m.word(LIGHT_HEAD, r);
        }),
        ("two clusters, the light mid-chain", |m| {
            world(m, 0x20, 0x20);
            let a = cell(m, OTHER, NONE);
            let b = cell(m, LIGHT, a);
            let c = cell(m, OTHER, b);
            head(m, 3, c);
            let d = cell(m, LIGHT, NONE);
            head(m, 7, d);
            let r1 = reference(m, 3, NONE);
            let r2 = reference(m, 7, r1);
            m.word(LIGHT_HEAD, r2);
        }),
        ("the light is not in its cluster", |m| {
            world(m, 0x20, 0x20);
            let e = cell(m, OTHER, NONE);
            head(m, 4, e);
            let r = reference(m, 4, NONE);
            m.word(LIGHT_HEAD, r);
        }),
        ("an empty cluster", |m| {
            world(m, 0x20, 0x20);
            let r = reference(m, 4, NONE);
            m.word(LIGHT_HEAD, r);
        }),
    ]
}

fn args(m: &mut Ram<'_>, c: &CpuAbi, args: &[u32]) {
    for (i, &a) in args.iter().enumerate() {
        m.word(c.esp + 4 + 4 * i as u32, a);
    }
}

#[test]
fn remove_matches_the_guest() {
    with_oracle("light list remove differential test", |oracle, image| {
        let m0 = fresh(image);
        for (n, (name, build)) in scenarios().into_iter().enumerate() {
            for (k, light) in [LIGHT, OTHER, 0x1234_0006].into_iter().enumerate() {
                let mut rng = Rng(0x4a7c_159e_3779_b97f ^ ((n * 8 + k) as u64 + 1));
                let mut c = entry_cpu(&mut rng, l::remove::ENTRY);
                c.esp = STACK;
                c.edi = LISTS;
                let mut m = m0.clone();
                build(&mut m);
                args(&mut m, &c, &[light, LIGHT_HEAD]);
                compare(
                    oracle,
                    &c,
                    &m,
                    &format!("remove {name} light {light:#x}"),
                    l::remove::ENTRY,
                    l::remove::SITES,
                    &|c, g, pc| l::remove::run(c, g, pc),
                );
            }
        }
    });
}

#[test]
fn walk_matches_the_guest() {
    with_oracle("light list walk differential test", |oracle, image| {
        let m0 = fresh(image);
        for (n, (name, build)) in scenarios().into_iter().enumerate() {
            for (k, (light, len)) in [(LIGHT, 0u32), (LIGHT, 6), (LIGHT, 16), (OTHER, 5)].into_iter().enumerate() {
                let mut rng = Rng(0x159e_3779_b97f_4a7c ^ ((n * 8 + k) as u64 + 1));
                let mut c = entry_cpu(&mut rng, l::walk::ENTRY);
                c.esp = STACK;
                c.edi = LISTS;
                c.ebx = DATA;
                let mut m = m0.clone();
                build(&mut m);
                c.eax = read_word(&m, LIGHT_HEAD);
                args(&mut m, &c, &[light, len]);
                compare(
                    oracle,
                    &c,
                    &m,
                    &format!("walk {name} light {light:#x} len {len}"),
                    l::walk::ENTRY,
                    l::walk::SITES,
                    &|c, g, pc| l::walk::run(c, g, pc),
                );
            }
        }
    });
}

/// Arguments of one `add`.
struct Add {
    name: &'static str,
    /// The cluster bitmap (the first `set` clusters, all of `count`), or
    /// `None` for a sphere.
    set: Option<(u32, u32)>,
    /// The sphere's cluster word and radius.
    sphere: (u16, f32),
    len: u32,
    data: u32,
    refs_max: u32,
    cells_max: u32,
    flags: u32,
}

#[test]
fn add_matches_the_guest() {
    let cases = [
        Add { name: "sphere with no cluster", set: None, sphere: (0xffff, 1.0), len: 6, data: DATA, refs_max: 8, cells_max: 8, flags: 0 },
        Add { name: "sphere, small radius", set: None, sphere: (3, 0.0), len: 6, data: DATA, refs_max: 8, cells_max: 8, flags: 0 },
        Add { name: "sphere, NaN radius", set: None, sphere: (3, f32::NAN), len: 0, data: DATA, refs_max: 8, cells_max: 8, flags: 0 },
        Add { name: "sphere, no data", set: None, sphere: (9, -1.0), len: 12, data: 0, refs_max: 8, cells_max: 8, flags: 0 },
        Add { name: "sphere, full ref array", set: None, sphere: (5, 0.0), len: 4, data: DATA, refs_max: 0, cells_max: 8, flags: 0 },
        Add { name: "sphere, full cell array", set: None, sphere: (5, 0.0), len: 4, data: DATA, refs_max: 8, cells_max: 0, flags: 0 },
        Add { name: "sphere, copy backwards", set: None, sphere: (6, 0.0), len: 11, data: DATA, refs_max: 8, cells_max: 8, flags: 0x400 },
        Add { name: "no clusters in the set", set: Some((0, 0)), sphere: (0, 0.0), len: 6, data: DATA, refs_max: 8, cells_max: 8, flags: 0 },
        Add { name: "three clusters", set: Some((0b10110, 5)), sphere: (0, 0.0), len: 7, data: DATA, refs_max: 8, cells_max: 8, flags: 0 },
        Add { name: "a cluster set that fills the arrays", set: Some((0xffff, 12)), sphere: (0, 0.0), len: 16, data: DATA, refs_max: 4, cells_max: 5, flags: 0 },
        Add { name: "more clusters than the cap", set: Some((u32::MAX, 0x120)), sphere: (0, 0.0), len: 3, data: DATA, refs_max: 0x110, cells_max: 0x110, flags: 0 },
    ];
    with_oracle("light list add differential test", |oracle, image| {
        let m0 = fresh(image);
        for (n, case) in cases.iter().enumerate() {
            let mut rng = Rng(0x3779_b97f_4a7c_159e ^ (n as u64 + 1));
            let mut c = entry_cpu(&mut rng, l::add::ENTRY);
            c.esp = STACK;
            c.eflags |= case.flags;
            let mut m = m0.clone();
            world(&mut m, case.refs_max, case.cells_max);
            // The first existing element of the light, so the head moves.
            let first = cell(&mut m, OTHER, NONE);
            head(&mut m, 1, first);
            m.word(SPHERE + 4, u32::from(case.sphere.0));
            m.float(CENTRE, 1.0);
            m.word(OVERFLOW, 0xa5a5_a5a5);
            m.word(FLOOD_CALLS, 7);
            m.store(IN_FLOOD, &[0]);
            c.eax = 0;
            if let Some((bits, count)) = case.set {
                m.word(CLUSTER_STRUCT + 0x9c, count);
                for i in 0..count.div_ceil(32) {
                    m.word(CLUSTER_SET + 4 * i, if count > 32 { bits } else { bits & ((1u64 << count) - 1) as u32 });
                }
                c.eax = CLUSTER_SET;
            }
            args(&mut m, &c, &[
                LISTS,
                LIGHT,
                LIGHT_HEAD,
                CENTRE,
                case.sphere.1.to_bits(),
                SPHERE,
                case.len,
                case.data,
                OVERFLOW,
            ]);
            compare(
                oracle,
                &c,
                &m,
                &format!("add {n}: {}", case.name),
                l::add::ENTRY,
                l::add::SITES,
                &|c, g, pc| l::add::run(c, g, pc),
            );
        }
    });
}
