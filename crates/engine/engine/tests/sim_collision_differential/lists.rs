//! The reference list bodies and the volume plane walk
//! (`sim_collision_bridge::clusters::{lists, volume_walk}`) against the lifted
//! guest: each entry and every resume site, the guest running between the
//! port's segments (the pattern of `thunks`).
//!
//! The callees the bodies reach through the pool and array (`0x16b840`,
//! `0x16bc00`, `0x16ba40`, `0x16b5f0`, `0x296270`, `0x296370`, `0x296330`,
//! `0x2963b0`) and the list manager's vtable function are replaced in
//! both arms by one deterministic
//! stand-in each: they preserve ESI, EDI, EBX and EBP, clobber the rest, set
//! flags from their result and clean their own arguments, as retail's do.
//! What is compared is the bodies' own register, flag and stack effect; the
//! plane walk runs real surfaces, including its front-child recursions.
use super::*;
use sim_collision_bridge::clusters::{lists, volume_walk};

type Body<'b> = &'b dyn Fn(&mut CpuAbi, &mut Ram<'_>, u32) -> Result<TransferAbi, GuestFault>;

const HEADS: u32 = 0x0065_0000;
const HEADS_BITS: u32 = 0x0065_0100;
const HEADS_DATA: u32 = 0x0065_0200;
const POOL: u32 = 0x0065_1000;
const POOL_BITS: u32 = 0x0065_1100;
const POOL_DATA: u32 = 0x0065_1200;
const OBJECT_TABLE: u32 = 0x0065_2000;
const OBJECT_ARRAY: u32 = 0x0065_2100;
const OBJECTS: u32 = 0x0065_3000;
const MANAGER: u32 = 0x0065_6000;
const VTABLE: u32 = 0x0065_6100;
/// A non-code address the manager's vtable names; the stand-in answers it.
const VTABLE_FN: u32 = 0x0065_6200;
const NEW_HEADS: u32 = 0x0065_6400;
/// Scratch words the stand-ins read: the find result, the allocate result
/// of the first and later calls, the vtable function's result, the call
/// counter and the output word.
const FIND: u32 = 0x0065_6f00;
const ALLOCATE: u32 = 0x0065_6f04;
const ALLOCATE_LATER: u32 = 0x0065_6f08;
const VTABLE_RESULT: u32 = 0x0065_6f10;
const CALLS: u32 = 0x0065_6f20;
const OUT: u32 = 0x0065_6f40;
const CURSOR: u32 = 0x0065_6f50;

const PLANE_CONTEXT: u32 = 0x0066_0000;
const PLANE_BSP: u32 = 0x0066_1000;
const PLANE_ARRAY: u32 = 0x0066_2000;

fn word_at(m: &Ram<'_>, a: u32) -> u32 {
    u32::from_le_bytes([m.get(a), m.get(a + 1), m.get(a + 2), m.get(a + 3)])
}

/// Return from a stand-in: pop the address and the callee's cleanup.
fn leave(cpu: &mut Cpu, m: &Ram<'_>, cleanup: u32) -> u32 {
    let ra = word_at(m, cpu.gpr[4]);
    cpu.gpr[4] = cpu.gpr[4].wrapping_add(4 + cleanup);
    ra
}

/// Flags from a result, as a callee's last compare leaves them.
fn pattern(cpu: &mut Cpu, v: u32) {
    let value = if v & 1 == 0 { 0x44 } else { 0x81 };
    cpu.eflags = (cpu.eflags & !0x8d5) | value;
    cpu.flags_valid |= 0x8d5;
}

fn clobber(cpu: &mut Cpu, eax: u32, ecx: u32, edx: u32) {
    cpu.gpr[0] = eax;
    cpu.gpr[1] = ecx;
    cpu.gpr[2] = edx;
    pattern(cpu, eax);
}

/// The stand-in for the callee at `pc`, if there is one: the next PC.
fn stand_in(pc: u32, cpu: &mut Cpu, m: &mut Ram<'_>) -> Option<u32> {
    let cleanup = match pc {
        0x0016_b840 => {
            let calls = word_at(m, CALLS);
            m.word(CALLS, calls + 1);
            let eax = word_at(m, if calls == 0 { ALLOCATE } else { ALLOCATE_LATER });
            let edx = cpu.gpr[2];
            clobber(cpu, eax, 0x2468, edx);
            0
        }
        0x0016_bc00 => {
            let (ecx, first) = (cpu.gpr[1], word_at(m, cpu.gpr[1] + 0x30));
            clobber(cpu, first, ecx, 0x77);
            0
        }
        0x0016_ba40 => {
            clobber(cpu, 0x31, 0x32, 0x33);
            0
        }
        0x0016_b5f0 => {
            clobber(cpu, 0x41, 0x42, 0x43);
            0xc
        }
        0x0029_6270 => {
            clobber(cpu, POOL, 0x52, 0x53);
            4
        }
        0x0029_6370 => {
            let al = u32::from(m.get(FIND));
            let eax = (cpu.gpr[0] & !0xff) | al;
            clobber(cpu, eax, 0x51, 0x52);
            0
        }
        0x0029_6330 => {
            clobber(cpu, 0x61, 0x62, 0x63);
            0
        }
        0x0029_63b0 => {
            clobber(cpu, 0x71, 0x72, 0x73);
            0
        }
        VTABLE_FN => {
            clobber(cpu, word_at(m, VTABLE_RESULT), 0x81, 0x82);
            4
        }
        _ => return None,
    };
    Some(leave(cpu, m, cleanup))
}

fn run_guest<'m>(
    oracle: &mut Oracle<'_>,
    c: &CpuAbi,
    m: &Ram<'m>,
    case: &str,
    entry: u32,
) -> (Cpu, Ram<'m>) {
    let (mut cpu, mut mem) = (ir_cpu(c), m.clone());
    let mut pc = entry;
    for _ in 0..4_000_000 {
        cpu.eip = pc;
        if pc == HARNESS_EXIT {
            return (cpu, mem);
        }
        if let Some(next) = stand_in(pc, &mut cpu, &mut mem) {
            pc = next;
            continue;
        }
        oracle.prime(pc);
        pc = interp::step(&mut cpu, &mut mem, &oracle.cache[&pc])
            .unwrap_or_else(|e| panic!("{case}: guest at {pc:#x}: {e:?}"))
            .target();
    }
    panic!("{case}: guest step limit at {pc:#x}");
}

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
        if let Some(next) = stand_in(pc, &mut got, &mut mem) {
            transfer = TransferAbi::jump(next);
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
    let (gc, gm) = run_guest(oracle, c, m, case, entry);
    let (got, nm) = run_port(oracle, c, m, case, entry, sites, body);
    assert_eq!(unrecorded(got), unrecorded(gc), "{case}: CPU");
    for p in nm.touched(&gm, c.esp, (0, 0)) {
        assert_eq!(nm.get(p), gm.get(p), "{case}: byte at {p:#x}");
    }
}

/// A handle: a salt in the high half over an index below `limit`.
fn handle(rng: &mut Rng, limit: u32) -> u32 {
    (rng.next() & 0xffff_0000) | rng.below(limit)
}

/// The lists world: the heads array, the node pool (every node's successor
/// has a higher index, so a chain ends), the object table and the manager.
fn world(m: &mut Ram<'_>, rng: &mut Rng) {
    m.word(0x004f_55d8, HEADS);
    m.word(0x004f_55d4, POOL);
    m.word(0x004e_0300, OBJECT_TABLE);
    m.word(0x0051_0c2c, MANAGER);
    m.word(MANAGER, VTABLE);
    m.word(VTABLE, VTABLE_FN);
    m.word(VTABLE_RESULT, [0, NEW_HEADS][rng.below(2) as usize]);
    m.store(NEW_HEADS + 0x2a, &[rng.next() as u8]);
    m.word(FIND, rng.below(2));
    let pick = |rng: &mut Rng, limit: u32| if rng.chance(3) { u32::MAX } else { handle(rng, limit) };
    m.word(ALLOCATE, pick(rng, 16));
    m.word(ALLOCATE_LATER, pick(rng, 16));
    // The heads array.
    m.word(HEADS + 0x20, 6);
    m.word(HEADS + 0x24, 12);
    m.word(HEADS + 0x34, 0);
    m.word(HEADS + 0x38, 6);
    m.word(HEADS + 0x44, HEADS_DATA);
    m.word(HEADS + 0x48, HEADS_BITS);
    m.word(HEADS + 0x30, if rng.chance(4) { u32::MAX } else { rng.below(6) });
    m.word(HEADS_BITS, rng.next() & 0x3f);
    for i in 0..6u32 {
        let at = HEADS_DATA + 12 * i;
        m.word(at, rng.next());
        m.store(at + 4, &(rng.next() as u16).to_le_bytes());
        m.store(at + 6, &(rng.below(5) as u16).to_le_bytes());
        m.word(at + 8, if rng.chance(4) { u32::MAX } else { handle(rng, 16) });
    }
    // The pool.
    m.word(POOL + 0x20, 16);
    m.word(POOL + 0x24, 12);
    m.word(POOL + 0x34, 0);
    m.word(POOL + 0x38, 16);
    m.word(POOL + 0x44, POOL_DATA);
    m.word(POOL + 0x48, POOL_BITS);
    m.word(POOL_BITS, rng.next());
    for i in 0..16u32 {
        let at = POOL_DATA + 12 * i;
        m.word(at, rng.next());
        m.word(at + 4, handle(rng, 16));
        let next = if rng.chance(3) || i == 15 {
            u32::MAX
        } else {
            (rng.next() & 0xffff_0000) | (i + 1 + rng.below(15 - i))
        };
        m.word(at + 8, next);
    }
    // The objects the nodes' values name.
    m.word(OBJECT_TABLE + 0x44, OBJECT_ARRAY);
    for i in 0..16u32 {
        m.word(OBJECT_ARRAY + 12 * i + 8, OBJECTS + 0x200 * i);
        m.store(OBJECTS + 0x200 * i + 0x10a, &[rng.next() as u8]);
    }
}

fn start(rng: &mut Rng, entry: u32) -> CpuAbi {
    let mut c = entry_cpu(rng, entry);
    c.esp = STACK;
    c
}

macro_rules! case {
    ($oracle:expr, $c:expr, $m:expr, $case:expr, $module:path) => {{
        use $module as t;
        compare($oracle, $c, $m, $case, t::ENTRY, t::SITES, &|c, g, pc| t::run(c, g, pc));
    }};
}

#[test]
fn reference_lists_match_the_guest() {
    with_oracle("reference lists differential test", |oracle, image| {
        let m0 = fresh(image);
        for n in 0..48u64 {
            let mut rng = Rng(0x7f4a_7c15_9e37_79b9 ^ (n + 1));
            let mut m = m0.clone();
            world(&mut m, &mut rng);
            m.word(STACK, HARNESS_EXIT);
            m.word(STACK + 4, 0x1357_9bdf);
            let head = handle(&mut rng, 6);
            let case = |name: &str| format!("{name} #{n}");

            let c = start(&mut rng, lists::init::ENTRY);
            case!(oracle, &c, &m, &case("init"), lists::init);
            let c = start(&mut rng, lists::reset::ENTRY);
            case!(oracle, &c, &m, &case("reset"), lists::reset);
            let mut c = start(&mut rng, lists::push_front::ENTRY);
            c.eax = head;
            case!(oracle, &c, &m, &case("push"), lists::push_front);
            let mut c = start(&mut rng, lists::remove::ENTRY);
            c.eax = head;
            c.ecx = rng.next();
            case!(oracle, &c, &m, &case("remove"), lists::remove);

            let mut m2 = m.clone();
            m2.word(CURSOR, if rng.chance(4) { u32::MAX } else { handle(&mut rng, 16) });
            let mut c = start(&mut rng, lists::first::ENTRY);
            c.eax = OUT;
            c.ecx = if rng.chance(4) { u32::MAX } else { handle(&mut rng, 6) };
            case!(oracle, &c, &m2, &case("first"), lists::first);
            let mut c = start(&mut rng, lists::next::ENTRY);
            c.ebx = CURSOR;
            case!(oracle, &c, &m2, &case("next"), lists::next);
            let c = start(&mut rng, lists::prune::ENTRY);
            case!(oracle, &c, &m, &case("prune"), lists::prune);
            let mut c = start(&mut rng, lists::count::ENTRY);
            c.eax = if rng.chance(8) { u32::MAX } else { head };
            case!(oracle, &c, &m, &case("count"), lists::count);
        }
    });
}

/// The plane tree: plane `i`'s children are a leaf or a plane above it.
fn planes(m: &mut Ram<'_>, rng: &mut Rng) {
    const NICE: [f32; 8] = [0.0, 0.5, -0.5, 1.0, -1.0, 2.0, 0.25, -3.0];
    // Every 15-bit surface index has first edge zero. All share a
    // triangle, so revisiting a surface also exercises deduplication.
    const SURFACES: u32 = 0x0068_0000;
    const EDGES: u32 = 0x006c_0000;
    const VERTICES: u32 = EDGES + 0x100;
    m.word(PLANE_CONTEXT, PLANE_BSP);
    m.word(PLANE_CONTEXT + 0xc, PLANE_CONTEXT + 0x220);
    m.word(PLANE_CONTEXT + 0x14, 0x006d_0000);
    m.word(PLANE_CONTEXT + 0x21c, 2);
    m.word(sim_collision::layout::PROJECTION + 6 * 4, 1 << 16);
    m.word(PLANE_BSP + 0x2c, SURFACES);
    m.word(PLANE_BSP + 0x34, EDGES);
    m.word(PLANE_BSP + 0x3c, VERTICES);
    for i in 0..3 {
        let next = (i + 1) % 3;
        m.word(EDGES + 12 * i, i | (next << 16));
        m.word(EDGES + 12 * i + 4, next);
        m.word(EDGES + 12 * i + 8, 0xffff_0000);
    }
    m.float(VERTICES + 16, 1.25);
    m.float(VERTICES + 36, 1.1);
    m.word(PLANE_BSP + 0x24, PLANE_ARRAY);
    m.float(PLANE_CONTEXT + 0x10, NICE[rng.below(8) as usize].abs());
    m.float(PLANE_CONTEXT + 0x220, NICE[rng.below(8) as usize]);
    m.float(PLANE_CONTEXT + 0x224, NICE[rng.below(8) as usize]);
    for i in 0..7u32 {
        let at = PLANE_ARRAY + 16 * i;
        for k in 0..3 {
            m.float(at + 4 * k, NICE[rng.below(8) as usize]);
        }
        for side in 0..2u32 {
            let child = if i == 6 || rng.chance(3) {
                0x8000 | rng.below(0x7fff)
            } else {
                i + 1 + rng.below(6 - i)
            };
            m.store(at + 0xc + 2 * side, &(child as u16).to_le_bytes());
        }
    }
}

#[test]
fn volume_walk_matches_the_guest() {
    with_oracle("volume walk differential test", |oracle, image| {
        let m0 = fresh(image);
        for n in 0..96u64 {
            let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ (n + 1));
            let mut m = m0.clone();
            planes(&mut m, &mut rng);
            let node = if rng.chance(6) { 0x8000 | rng.below(0x7fff) } else { rng.below(7) };
            m.word(STACK, HARNESS_EXIT);
            m.word(STACK + 4, PLANE_CONTEXT);
            m.word(STACK + 8, (rng.next() & 0xffff_0000) | node);
            let mut c = start(&mut rng, volume_walk::ENTRY);
            c.mxcsr = [0x1f80, 0x1fa0, 0x3f80, 0x5f80, 0x7f80][rng.below(5) as usize];
            let name = format!("volume walk #{n} node {node:#x}");
            compare(oracle, &c, &m, &name, volume_walk::ENTRY, volume_walk::SITES, &|c, m, pc| {
                let t = volume_walk::advance(c, m, pc)?;
                if t.kind == runtime::abi::CALL {
                    assert_eq!(t.target_pc, volume_walk::ENTRY, "{name}: only front recursion can escape");
                }
                Ok(t)
            });
        }
    });
}
