//! `SIM_MOPP_RAY` `0x3009e0`, the float MOPP ray interpreter, against the
//! lifted guest: the whole body in Rust ([`walk_ray::run`]), entered at
//! its entry and at each resume site after one of its calls. The nested
//! interpreter is the port again; the filter, the collection's child
//! method and the child's two ray methods are invented callees the run
//! loop answers identically for the guest and the port, so each case
//! compares the whole architectural state (registers, EFLAGS, the x87
//! stack and its pointers, the SSE registers), every byte either side
//! wrote including the interpreter's dead frames, and the transcript of
//! callee entries (the registers and the arguments each saw).
//!
//! Programs are `sim_collision::synth::random_mopp` and hand ones for each
//! opcode family, with rays on and across their thresholds, under every
//! masked float environment the entry answers.
use super::*;
use mopp::Code;
use sim_collision::layout::mopp_ray as l;
use sim_collision_bridge::mopp::walk_ray;
use sim_collision::mopp::ray::{Constants, Precision, Ray};

const VM: u32 = 0x0063_6000;
const STATE: u32 = 0x0063_6100;
const SEGMENT: u32 = 0x0063_6120;
const COLLECTOR: u32 = 0x0063_6200;
const PARENT: u32 = 0x0063_6300;
const COLLECTION: u32 = 0x0063_6400;
const CHILD: u32 = 0x0063_6500;
const FILTER: u32 = 0x0063_6600;
const OUTPUT: u32 = 0x0063_6700;
/// The collection's, the child's and the filter's vtables, 0x100 apart.
const VTABLES: u32 = 0x0063_6800;
const CODE: u32 = 0x0066_0000;
/// Invented callees: the run loop answers them; nothing runs there.
const FAKE_COLLECTION_CHILD: u32 = 0x0063_7000;
const FAKE_SHAPE_RAY: u32 = 0x0063_7010;
const FAKE_FILTER: u32 = 0x0063_7020;
const FAKE_OUTPUT_RAY: u32 = 0x0063_7030;
/// The interpreter's unknown-opcode report: the guest calls Havok's error
/// object and then writes address 0.
const OPCODE_TRAP: u32 = 0x0030_0d86;

/// One query.
#[derive(Clone, Debug)]
struct Case {
    code: Code,
    from: [f32; 4],
    to: [f32; 4],
    filter: bool,
    /// The VM names an output record: the child's `+0x20` ray method runs.
    output: bool,
    fraction: f32,
    frame_key: u32,
    property: u32,
    control: u16,
    mxcsr: u32,
}

fn image_word(image: &[u8], at: u32) -> u32 {
    u32::from_le_bytes(image[at as usize..at as usize + 4].try_into().unwrap())
}

fn word(m: &Ram<'_>, at: u32) -> u32 {
    let mut b = [0; 4];
    m.read(at, &mut b).unwrap();
    u32::from_le_bytes(b)
}

/// A frame coordinate: whole cells (on thresholds), eighths, and a little
/// outside the root range.
fn frame_coordinate(rng: &mut Rng) -> f64 {
    match rng.below(5) {
        0 | 1 => f64::from(rng.below(256)),
        2 => f64::from(rng.below(2048)) / 8.0,
        3 => -f64::from(rng.below(16)),
        _ => 255.0 + f64::from(rng.below(16)),
    }
}

/// World-space endpoints for frame-space ones, through the code's origin
/// and scale and the guest's root factor.
fn world_point(image: &[u8], code: &Code, frame: [f64; 3], w: f32) -> [f32; 4] {
    let root = f64::from(f32::from_bits(image_word(image, l::ROOT_SCALE)));
    let s = f64::from(code.scale) * root;
    let p = |a: usize| (frame[a] / s + f64::from(code.offset[a])) as f32;
    [p(0), p(1), p(2), w]
}

fn ray(image: &[u8], case: &Case) -> Option<Ray> {
    let o = case.code.offset.map(f32::to_bits);
    Some(Ray {
        origin: [o[0], o[1], o[2], case.code.scale.to_bits()],
        from: case.from.map(f32::to_bits),
        to: case.to.map(f32::to_bits),
        // The root frame is the setup's; the interpreter under test runs
        // under the case's own environment.
        precision: Precision::from_control(case.control & !0x0c00).ok()?,
        mxcsr: 0x1fa0,
        constants: Constants {
            zero: image_word(image, layout::ZERO),
            one: image_word(image, layout::ONE),
            unit: std::array::from_fn(|k| image_word(image, l::UNIT + 4 * k as u32)),
            root_scale: image_word(image, l::ROOT_SCALE),
        },
    })
}

/// The child shape's collector answer: some keys hit, at a fraction below
/// the current one.
fn hit(key: u32, fraction: u32) -> Option<u32> {
    if !key.is_multiple_of(3) {
        return None;
    }
    let f = [0.875f32, 0.625, 0.375, 0.125][(key as usize >> 2) & 3];
    (f < f32::from_bits(fraction)).then_some(f.to_bits())
}

/// The filter's answer.
fn accepted(key: u32) -> bool {
    key % 5 != 1
}

/// The VM, the state, the segment and the stack for a case, with the
/// callees' objects in place. `None` when the root is off the exact path.
fn setup<'a>(image: &'a [u8], rng: &mut Rng, case: &Case) -> Option<(CpuAbi, Ram<'a>)> {
    let ray = ray(image, case)?;
    let root = ray.root().ok()?;
    let mut m = fresh(image);
    m.store(CODE, &case.code.to_block());
    m.store(VM, &[0xab; 0x70]);
    m.word(VM + l::CODE, CODE);
    m.word(VM + l::INVERSE_SCALE, root.inverse_scale);
    for k in 0..4u32 {
        m.float(VM + 0x20 + 4 * k, case.from[k as usize]);
        m.float(VM + 0x30 + 4 * k, case.to[k as usize]);
    }
    m.word(VM + 0x44, if case.filter { FILTER } else { 0 });
    m.word(VM + 0x50, 0);
    m.float(VM + l::FRACTION, case.fraction);
    m.word(VM + 0x58, if case.output { OUTPUT } else { 0 });
    m.word(VM + l::COLLECTOR, COLLECTOR);
    m.word(VM + 0x60, PARENT);
    m.word(VM + l::COLLECTION, COLLECTION);
    m.word(COLLECTOR, 0x1111_2222);
    m.float(COLLECTOR + l::COLLECTOR_FRACTION, case.fraction);
    m.word(PARENT + 8, 0x7777_0008);
    m.store(OUTPUT, &[0x5c; 0x20]);
    m.word(COLLECTION, VTABLES);
    m.word(VTABLES + l::COLLECTION_CHILD, FAKE_COLLECTION_CHILD);
    m.word(CHILD, VTABLES + 0x100);
    m.word(VTABLES + 0x100 + 0x20, FAKE_OUTPUT_RAY);
    m.word(VTABLES + 0x100 + 0x24, FAKE_SHAPE_RAY);
    m.word(FILTER, VTABLES + 0x200);
    m.word(VTABLES + 0x200, FAKE_FILTER);
    let mut frame = root.frame;
    frame.key = case.frame_key;
    frame.property = case.property;
    for (k, w) in frame.words().into_iter().enumerate() {
        m.word(STATE + 4 * k as u32, w);
    }
    for (k, w) in root.segment.words().into_iter().enumerate() {
        m.word(SEGMENT + 4 * k as u32, w);
    }
    for (k, arg) in [STATE, CODE + 0x30, SEGMENT].into_iter().enumerate() {
        m.word(STACK + 4 + 4 * k as u32, arg);
    }
    let mut c = entry_cpu(rng, points::SIM_MOPP_RAY.base);
    c.ecx = VM;
    c.mxcsr = case.mxcsr;
    c.x87.control = case.control;
    c.x87.status = c.x87.status & 0x3800;
    c.x87.tag = 0xffff;
    Some((c, m))
}

/// What the run loop answers a callee with: its argument count and, on
/// return, its `eax`.
fn argc(pc: u32) -> Option<u32> {
    match pc {
        FAKE_COLLECTION_CHILD => Some(2),
        FAKE_SHAPE_RAY | FAKE_OUTPUT_RAY => Some(3),
        FAKE_FILTER => Some(4),
        _ => None,
    }
}

/// One callee entry as the callee saw it.
#[derive(Debug, PartialEq)]
struct Callee {
    pc: u32,
    cpu: Cpu,
    args: Vec<u32>,
    body: Option<[u32; 4]>,
}

/// Answer one callee: write what it writes and give back `eax`.
fn answer(m: &mut Ram<'_>, cpu: &Cpu, pc: u32, args: &[u32]) -> u32 {
    let this = cpu.gpr[1];
    match pc {
        FAKE_COLLECTION_CHILD => {
            assert_eq!(this, COLLECTION);
            // The key into the buffer it was given.
            m.word(args[1], args[0]);
            CHILD
        }
        FAKE_SHAPE_RAY => {
            assert_eq!(this, CHILD);
            let key = word(m, args[1] + 4);
            let found = hit(key, word(m, args[2] + l::COLLECTOR_FRACTION));
            if let Some(f) = found {
                m.word(args[2] + l::COLLECTOR_FRACTION, f);
            }
            u32::from(found.is_some())
        }
        FAKE_OUTPUT_RAY => {
            assert_eq!(this, CHILD);
            // The key is the interpreter's `edi` across the call.
            m.store(args[0], &[u8::from(cpu.gpr[7] % 3 != 0)]);
            args[0]
        }
        FAKE_FILTER => {
            assert_eq!(this, FILTER);
            m.store(args[0], &[u8::from(accepted(args[3]))]);
            args[0]
        }
        _ => unreachable!("{pc:#x}"),
    }
}

/// How often each resume site ran in the port.
#[derive(Default)]
struct Visits {
    sites: BTreeMap<u32, u32>,
    enters: u32,
}

struct Run<'a> {
    cpu: Cpu,
    mem: Ram<'a>,
    callees: Vec<Callee>,
    /// The guest reached [`OPCODE_TRAP`].
    trapped: bool,
}

/// Run the case to the harness exit: the guest on the lifted body, or the
/// port from the entry and each resume site, the callees answered by the
/// same code either way.
fn drive<'a>(
    oracle: &mut Oracle<'_>,
    c: &CpuAbi,
    m: &Ram<'a>,
    port: Option<&mut Visits>,
    label: &str,
) -> Run<'a> {
    let mut cpu = ir_cpu(c);
    let mut mem = m.clone();
    let mut pc = c.eip;
    let mut callees = Vec::new();
    let mut port = port;
    for _ in 0..4_000_000 {
        cpu.eip = pc;
        if pc == HARNESS_EXIT {
            return Run { cpu, mem, callees, trapped: false };
        }
        if pc == OPCODE_TRAP && port.is_none() {
            return Run { cpu, mem, callees, trapped: true };
        }
        if let Some(visits) = port.as_deref_mut()
            && (pc == points::SIM_MOPP_RAY.base || walk_ray::SITES.contains(&pc))
        {
            if pc == points::SIM_MOPP_RAY.base {
                visits.enters += 1;
            } else {
                *visits.sites.entry(pc).or_default() += 1;
            }
            let mut abi = lifted::cpu::from_interp(&cpu);
            let transfer = walk_ray::run(&mut abi, &mut mem, pc)
                .unwrap_or_else(|f| panic!("{label}: port at {pc:#x}: {f:?}"));
            cpu = lifted::cpu::to_interp(&abi);
            pc = transfer.target_pc;
            continue;
        }
        if let Some(n) = argc(pc) {
            let sp = cpu.gpr[4];
            let args: Vec<u32> = (0..n).map(|i| word(&mem, sp + 4 + 4 * i)).collect();
            let body = (pc == FAKE_SHAPE_RAY)
                .then(|| std::array::from_fn(|i| word(&mem, args[1] + 4 * i as u32)));
            callees.push(Callee { pc, cpu: cpu.clone(), args: args.clone(), body });
            cpu.gpr[0] = answer(&mut mem, &cpu, pc, &args);
            cpu.gpr[4] = sp + 4 + 4 * n;
            pc = word(&mem, sp);
            continue;
        }
        oracle.prime(pc);
        pc = interp::step(&mut cpu, &mut mem, &oracle.cache[&pc])
            .unwrap_or_else(|e| panic!("{label}: at {pc:#x}: {e:?}"))
            .target();
    }
    panic!("{label}: step limit at {pc:#x}");
}

/// Compare the port with the guest on one case. `false` when the guest
/// asserts on the program (the port names the opcode instead).
fn check(
    oracle: &mut Oracle<'_>,
    image: &[u8],
    rng: &mut Rng,
    case: &Case,
    visits: &mut Visits,
    label: &str,
) -> bool {
    let Some((c, m)) = setup(image, rng, case) else {
        return false;
    };
    let guest = drive(oracle, &c, &m, None, label);
    if guest.trapped {
        return false;
    }
    let port = drive(oracle, &c, &m, Some(visits), label);
    assert_eq!(port.callees, guest.callees, "{label}: callees");
    assert_eq!(port.cpu, guest.cpu, "{label}: CPU");
    for p in port.mem.touched(&guest.mem, c.esp, (0, 0)) {
        assert_eq!(port.mem.get(p), guest.mem.get(p), "{label}: byte at {p:#x}");
    }
    true
}

fn random_case(image: &[u8], rng: &mut Rng, n: u32) -> Case {
    let (offset, scale) = match rng.below(4) {
        0 => ([0.0; 3], 1.0),
        1 => ([-512.0, 64.0, 0.25], 4096.0),
        2 => ([1.5, -2.25, 8.0], 0.75),
        _ => ([0.0; 3], 0.5),
    };
    let code = Code {
        offset,
        scale,
        info: mopp::code::RETAIL_INFO,
        bytecode: synth::random_mopp(rng, 1 + n % 7),
    };
    let a = [(); 3].map(|_| frame_coordinate(rng));
    let b = if rng.chance(16) {
        a
    } else {
        [(); 3].map(|_| frame_coordinate(rng))
    };
    let w = if rng.chance(4) { 1.0 } else { 0.0 };
    Case {
        from: world_point(image, &code, a, w),
        to: world_point(image, &code, b, w),
        code,
        filter: rng.chance(3),
        output: rng.chance(3),
        fraction: [1.0, 1.0, 1.0, 0.5, 0.0][rng.below(5) as usize],
        frame_key: if rng.chance(2) { rng.below(1 << 12) } else { 0 },
        property: if rng.chance(2) { rng.next() } else { 0 },
        control: CONTROLS[rng.below(CONTROLS.len() as u32) as usize],
        mxcsr: MXCSRS[rng.below(MXCSRS.len() as u32) as usize],
    }
}

/// Masked x87 controls the entry answers: single, double and extended
/// precision under nearest and directed rounding.
const CONTROLS: [u16; 8] = [
    0x027f, 0x027f, 0x037f, 0x007f, 0x0a7f, 0x0b7f, 0x067f, 0x0e7f,
];
/// Masked SSE environments: PE clear or sticky, directed rounding, FTZ.
const MXCSRS: [u32; 6] = [0x1fa0, 0x1fa0, 0x1f80, 0x3fa0, 0x5f80, 0x9fe0];

#[test]
fn mopp_ray_walk_matches_the_guest() {
    with_oracle("mopp ray walk differential test", |oracle, image| {
        const CASES: u32 = 600;
        let (mut compared, mut trapped) = (0u32, 0u32);
        let mut visits = Visits::default();
        for n in 0..CASES {
            let mut rng =
                Rng(0x6a09_e667_f3bc_c908 ^ u64::from(n).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
            let case = random_case(image, &mut rng, n);
            if check(oracle, image, &mut rng, &case, &mut visits, &format!("case {n}")) {
                compared += 1;
            } else {
                trapped += 1;
            }
        }
        eprintln!(
            "MOPP ray walk: {compared} compared, {trapped} declined, {} enters, sites {:x?}",
            visits.enters, visits.sites
        );
        assert!(compared * 3 > CASES, "only {compared} of {CASES} compared");
    });
}

/// Every opcode family, with rays starting, ending and running along their
/// thresholds, with and without the filter and the output record: every
/// resume site must run and every case must match.
#[test]
fn mopp_ray_walk_edges_match_the_guest() {
    with_oracle("mopp ray walk edges", |oracle, image| {
        let programs: [&[u8]; 12] = [
            &[0x10, 10, 20, 1, 0x31, 0x32],
            &[0x11, 10, 20, 1, 0x31, 0x32],
            &[0x23, 10, 20, 0, 0, 0, 1, 0x31, 0x32],
            &[0x20, 10, 1, 0x31, 0x32],
            &[0x26, 10, 20, 0x31],
            &[0x29, 0, 0x0a, 0, 0x14, 0, 0, 0x31],
            &[0x04, 1, 0, 0, 0x26, 2, 5, 0x31],
            &[0x17, 10, 12, 1, 0x31, 0x32],
            &[0x01, 3, 5, 7, 0x1c, 140, 150, 1, 0x31, 0x32],
            &[
                0x0b, 0, 0, 1, 0, 0x60, 9, 0x10, 255, 0, 2, 0x05, 1, 0x33, 0x51, 1, 2,
            ],
            &[0x12, 8, 9, 3, 0x09, 3, 0x30, 0x10, 8, 30, 1, 0x34, 0x35],
            &[0x10, 8, 30, 5, 0x53, 1, 2, 3, 4, 0x61, 5, 0x65, 1, 2, 0x52, 1, 2, 3],
        ];
        let mut visits = Visits::default();
        let mut n = 0u32;
        for (p, bytecode) in programs.iter().enumerate() {
            let code = Code {
                offset: [0.0; 3],
                scale: 1.0,
                info: mopp::code::RETAIL_INFO,
                bytecode: bytecode.to_vec(),
            };
            for axis in 0..3 {
                for (a, b) in [
                    (0.0, 30.0),
                    (30.0, 0.0),
                    (10.0, 20.0),
                    (20.0, 10.0),
                    (10.0, 10.0),
                    (5.0, 10.0),
                    (20.0, 25.0),
                ] {
                    for (filter, output) in [(false, false), (true, false), (false, true), (true, true)] {
                        let (mut from, mut to) = ([5.0; 3], [5.0; 3]);
                        from[axis] = a;
                        to[axis] = b;
                        let case = Case {
                            from: world_point(image, &code, from, 0.0),
                            to: world_point(image, &code, to, 0.0),
                            code: code.clone(),
                            filter,
                            output,
                            fraction: if n % 3 == 0 { 0.5 } else { 1.0 },
                            frame_key: 0,
                            property: 0,
                            control: [0x027f, 0x007f, 0x037f][n as usize % 3],
                            mxcsr: 0x1fa0,
                        };
                        let mut rng = Rng(u64::from(n) | 1);
                        let label = format!("program {p} axis {axis} {a}..{b} filter {filter} output {output}");
                        // The hand programs are valid: the guest must not trap.
                        assert!(
                            check(oracle, image, &mut rng, &case, &mut visits, &label),
                            "{label}: declined"
                        );
                        n += 1;
                    }
                }
            }
        }
        eprintln!("MOPP ray walk edges: sites {:x?}, {} enters", visits.sites, visits.enters);
        for site in walk_ray::SITES {
            assert!(visits.sites.get(site).copied().unwrap_or(0) > 0, "site {site:#x} never ran");
        }
        assert!(visits.enters > n, "no nested interpreter call ran");
    });
}
