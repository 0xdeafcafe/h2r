//! `sim-net`'s kernels against the lifted bodies they replace
//! (docs/live/netcode-options.md, "The layer"). A pure kernel takes values and
//! returns one, so the lifted side runs on the IR interpreter over the
//! image's RAM with the case's memory written in, and its `xmm0`, `eax`
//! and the bytes it wrote are read back. A callee the case does not want
//! run is a [`Stub`]: a closure that answers it. Needs the base XBE
//! (`H2_XBE`); each test passes without it.

use ir::interp::{Cpu, FlatMemory, Memory};
use lifted::code::{Code, step};
use lifted::image::Image;
use runtime::exec::HARNESS_EXIT;
use sim_net::NetTuning;
use sim_net::budget::{Config, Link, Share, Stream as BudgetStream, split};
use sim_net::correction::{Facts, Pass, choose};
use sim_net::priority::{Sending, priority};
use sim_net::rate::{StreamRates, packet_rate, rate_bits};
use sim_net::relevance::{Place, Target, ViewerPlayer, relevance};
use sim_net::retail_block::RETAIL_BLOCK;
use sim_net::player::{self, PlayerFields};
use sim_net::stream::Stream;

const STACK: u32 = 0x0070_0800;
const STEPS: u32 = 2_000_000;

type Stub<'a> = (u32, &'a mut dyn FnMut(&mut Cpu, &mut FlatMemory));

fn word(ram: &mut FlatMemory, at: u32) -> u32 {
    let mut b = [0; 4];
    ram.read(at, &mut b).unwrap_or_else(|e| panic!("net_diff: read {at:#x}: {e:?}"));
    u32::from_le_bytes(b)
}

fn put(ram: &mut FlatMemory, at: u32, bytes: &[u8]) {
    assert!(ram.load(at, bytes), "net_diff: {at:#x} is outside the image's RAM");
}

fn put_u32(ram: &mut FlatMemory, at: u32, v: u32) {
    put(ram, at, &v.to_le_bytes());
}

/// Runs the lifted `point` with `regs` (esp is set), `stack` as its
/// arguments, and `stubs` answering their targets; returns the CPU and RAM
/// at its return.
fn run(point: u32, regs: [u32; 8], stack: &[u32], ram: &mut FlatMemory, stubs: &mut [Stub<'_>]) -> Cpu {
    let image = Image::get().expect("the caller checked for the image");
    let mut code = image.original();
    code.prime(point);
    put_u32(ram, STACK, HARNESS_EXIT);
    for (i, a) in stack.iter().enumerate() {
        put_u32(ram, STACK + 4 + 4 * i as u32, *a);
    }
    let mut cpu = Cpu { eip: point, ..Cpu::default() };
    cpu.x87.control = 0x027f;
    cpu.gpr = regs;
    cpu.gpr[4] = STACK;
    let mut steps = 0;
    while cpu.eip != HARNESS_EXIT {
        steps += 1;
        assert!(steps < STEPS, "net_diff: {point:#x} ran past {STEPS} steps at {:#x}", cpu.eip);
        if let Some((_, answer)) = stubs.iter_mut().find(|(at, _)| *at == cpu.eip) {
            answer(&mut cpu, ram);
            continue;
        }
        step(&mut code, &mut cpu, ram).unwrap_or_else(|e| panic!("net_diff: {point:#x}: {e}"));
    }
    cpu
}

/// Return from a stubbed call: pop the return address and `pop` bytes.
fn ret(cpu: &mut Cpu, ram: &mut FlatMemory, pop: u32) {
    let esp = cpu.gpr[4];
    cpu.eip = word(ram, esp);
    cpu.gpr[4] = esp + 4 + pop;
}

fn xmm0(cpu: &Cpu) -> f32 {
    f32::from_bits(cpu.xmm[0] as u32)
}

/// A copy of the image's RAM with the network configuration defaults
/// written in: the block is zero until `0x678d0` runs at start-up, and the
/// scheduler reads its rows and aim cone.
fn ram_with_defaults(base: &FlatMemory) -> FlatMemory {
    let mut ram = base.clone();
    for &(at, width, bits) in RETAIL_BLOCK {
        assert_eq!(width, 4);
        put_u32(&mut ram, at, bits);
    }
    ram
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }

    fn float(&mut self, span: f32) -> f32 {
        (self.next() % 20_001) as f32 / 10_000.0 * span - span
    }
}

#[test]
fn net_tuning_retail_is_what_the_lifted_defaults_write() {
    let Some(image) = Image::get() else { return };
    let mut ram = image.ram.clone();
    run(0x678d0, [0; 8], &[], &mut ram, &mut []);
    for &(at, width, bits) in RETAIL_BLOCK {
        assert_eq!(width, 4);
        assert_eq!(word(&mut ram, at), bits, "the network configuration word at {at:#x}");
    }
}

#[test]
fn the_packet_rate_and_its_bits_match_the_lifted_ones() {
    let Some(image) = Image::get() else { return };
    const STREAM: u32 = 0x0060_0000;
    const CONFIG: u32 = 0x0060_0100;
    const LADDER: [f32; 7] = [1.0, 2.0 / 3.0, 0.5, 1.0 / 3.0, 0.25, 0.2, 0.1];
    let tuning = NetTuning::RETAIL.rate;
    let mut rng = Rng(0x51ed_270b_1b2c_3d4e);
    for case in 0..400 {
        let count = 1 + rng.next() as usize % LADDER.len();
        let ladder = &LADDER[..count];
        let payload = [32 + (rng.next() % 96) as i32, 64 + (rng.next() % 128) as i32];
        let video: i16 = [0, 50, 60][rng.next() as usize % 3];
        let bps = (rng.next() % 600_000) as i32;
        let (large, capped) = (rng.next() & 1 != 0, rng.next() & 1 != 0);
        let mut ram = image.ram.clone();
        put_u32(&mut ram, STREAM + 0x10, CONFIG);
        put_u32(&mut ram, CONFIG + 0x9c, count as u32);
        for (i, s) in ladder.iter().enumerate() {
            put_u32(&mut ram, CONFIG + 0xa0 + 4 * i as u32, s.to_bits());
        }
        put_u32(&mut ram, CONFIG + 0x108, payload[0] as u32);
        put_u32(&mut ram, CONFIG + 0x10c, payload[1] as u32);
        put(&mut ram, 0x485ac0, &video.to_le_bytes());
        let s = StreamRates { ladder, payload };
        let mut regs = [0; 8];
        regs[1] = STREAM;
        let cpu = run(0x78090, regs, &[bps as u32, u32::from(large), u32::from(capped)], &mut ram, &mut []);
        let want = packet_rate(&tuning, &s, video, bps, large, capped);
        assert_eq!(xmm0(&cpu).to_bits(), want.to_bits(), "case {case}: rate");
        let rate = want;
        let mut regs = [0; 8];
        regs[0] = STREAM;
        regs[1] = u32::from(large);
        let cpu = run(0x78150, regs, &[rate.to_bits()], &mut ram, &mut []);
        assert_eq!(cpu.gpr[0] as i32, rate_bits(&tuning, &s, large, rate), "case {case}: bits");
    }
}

// The memory 0xaa4d0 and 0xabac0 read, laid out for one case.
const ENTITY_GLOBALS: u32 = 0x0060_1000; // [0x4cf77c]
const ENTITY_DATA: u32 = 0x0060_1100;
const TYPES: u32 = 0x0060_8000; // [0x4cf784]
const VTABLE: u32 = 0x0060_8100;
const OBJECT_GLOBALS: u32 = 0x0060_8200; // [0x4e0300]
const OBJECT_ROWS: u32 = 0x0060_8300;
const OBJECT_BODY: u32 = 0x0060_8800;
const VIEWER: u32 = 0x0060_9000;
const ROW: u32 = 0x0060_9800;
const OUT: u32 = 0x0060_9900;
const HAS_PLACE: u32 = 0x0070_1000;
const POSITION: u32 = 0x000b_9dd0;
const ENTITY: u32 = 0xe001_0005;
const OBJECT: u32 = 0xf002_0003;

struct Scene {
    kind: u16,
    has_place: bool,
    object: u32,
    object_type: u8,
    position: [f32; 3],
    driver: u32,
    viewer: Vec<ViewerPlayer>,
}

impl Scene {
    fn random(rng: &mut Rng) -> Self {
        let players = rng.next() as usize % 4;
        let viewer = (0..players)
            .map(|i| {
                let f = [rng.float(1.0), rng.float(1.0), rng.float(1.0)];
                let len = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt().max(1e-3);
                ViewerPlayer {
                    unit: if rng.next() % 10 == 0 { ENTITY } else { 0x1000 + i as u32 },
                    position: [rng.float(120.0), rng.float(120.0), rng.float(20.0)],
                    forward: [f[0] / len, f[1] / len, f[2] / len],
                    zoom: [0, 1, 2, 0xff][rng.next() as usize % 4],
                }
            })
            .collect();
        Scene {
            kind: (rng.next() % 17) as u16,
            has_place: rng.next() % 8 != 0,
            object: if rng.next() % 10 == 0 { u32::MAX } else { OBJECT },
            object_type: (rng.next() % 4) as u8,
            position: [rng.float(120.0), rng.float(120.0), rng.float(20.0)],
            driver: if rng.next() & 1 != 0 { u32::MAX } else { 7 },
            viewer,
        }
    }

    fn target(&self) -> Target {
        let place = (self.has_place && self.object != u32::MAX)
            .then_some(Place { position: self.position, aimable: self.object_type < 2 });
        Target { handle: ENTITY, place }
    }

    fn write(&self, ram: &mut FlatMemory) -> u32 {
        put_u32(ram, 0x4cf77c, ENTITY_GLOBALS);
        put_u32(ram, ENTITY_GLOBALS + 4, ENTITY_DATA);
        let record = ENTITY_DATA + 0x2098 + 0x14 + (ENTITY & 0x3ff) * 32;
        put_u32(ram, record, ENTITY);
        put(ram, record + 4, &self.kind.to_le_bytes());
        put_u32(ram, record + 8, self.object);
        put_u32(ram, 0x4cf784, TYPES);
        put_u32(ram, TYPES + 4 + 4 * u32::from(self.kind), VTABLE);
        // The entry is a definition object; its first word is its vtable.
        put_u32(ram, VTABLE, VTABLE + 0x40);
        put_u32(ram, VTABLE + 0x40 + 0x1c, HAS_PLACE);
        put_u32(ram, 0x4e0300, OBJECT_GLOBALS);
        put_u32(ram, OBJECT_GLOBALS + 0x44, OBJECT_ROWS);
        let row = OBJECT_ROWS + (OBJECT & 0xffff) * 12;
        put(ram, row + 3, &[self.object_type]);
        put_u32(ram, row + 8, OBJECT_BODY);
        put_u32(ram, OBJECT_BODY + 0x248, self.driver);
        put_u32(ram, VIEWER + 0xc, self.viewer.len() as u32);
        for (i, p) in self.viewer.iter().enumerate() {
            let at = VIEWER + 0x14 + 0x24 * i as u32;
            put_u32(ram, at, p.unit);
            for k in 0..3 {
                put_u32(ram, at + 4 + 4 * k, p.position[k as usize].to_bits());
                put_u32(ram, at + 0x10 + 4 * k, p.forward[k as usize].to_bits());
            }
            put(ram, at + 0x1c, &[p.zoom]);
        }
        record
    }

    fn stubs<R>(&self, f: impl FnOnce(&mut [Stub<'_>]) -> R) -> R {
        let has = self.has_place;
        let at = self.position;
        let mut has_place = move |cpu: &mut Cpu, ram: &mut FlatMemory| {
            cpu.gpr[0] = u32::from(has);
            ret(cpu, ram, 4);
        };
        let mut position = move |cpu: &mut Cpu, ram: &mut FlatMemory| {
            let out = cpu.gpr[6];
            for (k, v) in at.iter().enumerate() {
                put_u32(ram, out + 4 * k as u32, v.to_bits());
            }
            ret(cpu, ram, 0);
        };
        f(&mut [(HAS_PLACE, &mut has_place), (POSITION, &mut position)])
    }
}

#[test]
fn relevance_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let t = NetTuning::RETAIL;
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for case in 0..600 {
        let scene = Scene::random(&mut rng);
        let range = [100.0, 50.0, 0.0, -1.0][rng.next() as usize % 4];
        let mut ram = ram_with_defaults(&image.ram);
        let record = scene.write(&mut ram);
        put(&mut ram, OUT, &[0xcc]);
        let stack = [1, record, f32::to_bits(range), VIEWER, OUT];
        let cpu = scene.stubs(|stubs| run(0xaa4d0, [0; 8], &stack, &mut ram, stubs));
        let want = relevance(&t, &[scene.target()], range, &scene.viewer);
        assert_eq!(xmm0(&cpu).to_bits(), want.value.to_bits(), "case {case}: relevance");
        let mut own = [0];
        ram.read(OUT, &mut own).unwrap();
        assert_eq!(own[0], u8::from(want.own), "case {case}: own");
    }
}

#[test]
fn priority_and_period_match_the_lifted_ones() {
    let Some(image) = Image::get() else { return };
    let t = NetTuning::RETAIL;
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for case in 0..600 {
        let scene = Scene::random(&mut rng);
        let flags = rng.next() & 3;
        let now = (rng.next() % 5000) as i32;
        let last_sent = now - (rng.next() % 2000) as i32;
        let mut ram = ram_with_defaults(&image.ram);
        let record = scene.write(&mut ram);
        put_u32(&mut ram, ROW, flags);
        put_u32(&mut ram, ROW + 4, last_sent as u32);
        put_u32(&mut ram, ROW + 8, VIEWER);
        put(&mut ram, 0x510548, &[1]);
        put_u32(&mut ram, 0x51054c, now as u32);
        put_u32(&mut ram, OUT, 0xdead_beef);
        put_u32(&mut ram, OUT + 4, 0xdead_beef);
        let mut regs = [0; 8];
        regs[0] = OUT;
        let stack = [record, ROW, OUT + 4];
        let cpu = scene.stubs(|stubs| run(0xabac0, regs, &stack, &mut ram, stubs));
        let s = Sending {
            kind: scene.kind,
            target: scene.target(),
            flags,
            last_sent,
            viewer: &scene.viewer,
            driven: scene.driver != u32::MAX && scene.object != u32::MAX,
        };
        let want = priority(&t, &s, now);
        assert_eq!(xmm0(&cpu).to_bits(), want.value.to_bits(), "case {case}: priority");
        assert_eq!(word(&mut ram, OUT), want.relevance.to_bits(), "case {case}: relevance");
        assert_eq!(word(&mut ram, OUT + 4) as i32, want.period, "case {case}: period");
    }
}

#[test]
fn the_correction_decision_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    const LOCAL_TEST: u32 = 0x000a_a970;
    const HOST_POSITION: u32 = 0x0060_a000;
    const SESSION: u32 = 0x0060_a100;
    let mut rng = Rng(0x7a3c_91d5_0e4b_62f8);
    let mut counts = [0usize; 3];
    for case in 0..800 {
        let pass = [Pass::Remote, Pass::Local, Pass::Other][rng.next() as usize % 3];
        let arg = match pass {
            Pass::Remote => 0,
            Pass::Local => 1,
            Pass::Other => 2,
        };
        let kind = (rng.next() % 4) as u8;
        let flags = if rng.next() & 1 != 0 { 1 << 27 } else { 0 };
        let local = rng.next() & 1 != 0;
        let unattached = rng.next() % 4 != 0;
        let slot_kind = [0, 1, 5, 11, 12][rng.next() as usize % 5] as u8;
        let cur = [rng.float(50.0), rng.float(50.0), rng.float(10.0)];
        let span = [0.1, 0.5, 1.2, 3.5, 9.0][rng.next() as usize % 5];
        let host = [cur[0] + rng.float(span), cur[1] + rng.float(span), cur[2] + rng.float(span)];
        let has_position = rng.next() % 6 != 0;
        let mut ram = image.ram.clone();
        put_u32(&mut ram, 0x4e0300, OBJECT_GLOBALS);
        put_u32(&mut ram, OBJECT_GLOBALS + 0x44, OBJECT_ROWS);
        let row = OBJECT_ROWS + (OBJECT & 0xffff) * 12;
        put(&mut ram, row + 3, &[slot_kind]);
        put_u32(&mut ram, row + 8, OBJECT_BODY);
        put(&mut ram, OBJECT_BODY + 0xaa, &[kind]);
        put_u32(&mut ram, OBJECT_BODY + 0x134, flags);
        put_u32(&mut ram, OBJECT_BODY + 0x14, if unattached { u32::MAX } else { 7 });
        put_u32(&mut ram, 0x4e6948, SESSION);
        put(&mut ram, SESSION + 0xc, &[4]);
        for (k, v) in host.iter().enumerate() {
            put_u32(&mut ram, HOST_POSITION + 4 * k as u32, v.to_bits());
        }
        let mut position = move |cpu: &mut Cpu, ram: &mut FlatMemory| {
            let out = cpu.gpr[6];
            for (k, v) in cur.iter().enumerate() {
                put_u32(ram, out + 4 * k as u32, v.to_bits());
            }
            ret(cpu, ram, 0);
        };
        let mut is_local = move |cpu: &mut Cpu, ram: &mut FlatMemory| {
            cpu.gpr[0] = u32::from(local);
            ret(cpu, ram, 0);
        };
        let stack = [OBJECT, arg, if has_position { HOST_POSITION } else { 0 }];
        let cpu = run(0xa9f70, [0; 8], &stack, &mut ram, &mut [(POSITION, &mut position), (LOCAL_TEST, &mut is_local)]);
        let facts = Facts {
            pass,
            kind,
            flags,
            local,
            unattached,
            slot_kind,
            delta: has_position.then(|| [host[0] - cur[0], host[1] - cur[1], host[2] - cur[2]]),
            session_mode_4: true,
        };
        let want = choose(&facts, &mut || panic!("case {case}: the ray test ran in session mode 4"));
        assert_eq!(cpu.gpr[0], want as u32, "case {case}: mode");
        counts[want as usize] += 1;
    }
    assert!(counts.iter().all(|&n| n > 20), "the cases cover every mode: {counts:?}");
}

#[test]
fn the_budget_split_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    const SESSION: u32 = 0x0061_0000;
    const CONFIG: u32 = 0x0060_c000;
    const RATE: u32 = 0x0007_8090;
    const PER_STREAM: u32 = 0x0007_9600;
    const TAIL: u32 = 0x0007_908a;
    let mut rng = Rng(0x3b1f_c4a2_88d7_0e65);
    let (mut scaled, mut whole) = (0, 0);
    for case in 0..600 {
        let cfg = Config {
            base: (rng.next() % 20_000) as i32,
            cap: 20_000 + (rng.next() % 150_000) as i32,
            cap_large: 100_000 + (rng.next() % 500_000) as i32,
            per_machine: (rng.next() % 8_000) as i32,
            grace_ms: (rng.next() % 6_000) as i32,
            floor: (rng.next() % 6_000) as i32,
            second_floor: (rng.next() % 4_000) as i32,
        };
        let link = Link {
            large: rng.next() & 1 != 0,
            upstream: (rng.next() % 600_000) as i32,
            since_reset: (rng.next() % 8_000) as i32,
        };
        let streams: Vec<BudgetStream> = (0..15)
            .map(|_| BudgetStream {
                active: rng.next() % 3 != 0,
                measured: [(rng.next() % 80_000) as i32, (rng.next() % 40_000) as i32],
            })
            .collect();
        let start = rng.next() % 100_000;
        let mut ram = image.ram.clone();
        put_u32(&mut ram, SESSION + 0x10, CONFIG);
        for (at, v) in [
            (0xe0, cfg.second_floor),
            (0x14c, cfg.floor),
            (0x154, cfg.grace_ms),
            (0x158, cfg.base),
            (0x15c, cfg.cap),
            (0x160, cfg.cap_large),
            (0x164, cfg.per_machine),
        ] {
            put_u32(&mut ram, CONFIG + at, v as u32);
        }
        put(&mut ram, SESSION + 0x4e01, &[u8::from(link.large)]);
        put_u32(&mut ram, SESSION + 0x4e04, link.upstream as u32);
        put_u32(&mut ram, SESSION + 0x4f2c, start);
        put(&mut ram, 0x510548, &[1]);
        put_u32(&mut ram, 0x51054c, start.wrapping_add(link.since_reset as u32));
        for (i, s) in streams.iter().enumerate() {
            let at = SESSION + 0x53c + 0x528 * i as u32;
            put_u32(&mut ram, at - 0x494, u32::from(s.active));
            put(&mut ram, at - 8, &[u8::from(s.active)]);
            put_u32(&mut ram, at, s.measured[0] as u32);
            put_u32(&mut ram, at + 4, s.measured[1] as u32);
        }
        let seen = std::cell::RefCell::new(Vec::new());
        let mut rate = move |cpu: &mut Cpu, ram: &mut FlatMemory| {
            cpu.xmm[0] = u128::from(1.0f32.to_bits());
            ret(cpu, ram, 12);
        };
        let mut per_stream = |cpu: &mut Cpu, ram: &mut FlatMemory| {
            let esp = cpu.gpr[4];
            let first = word(ram, esp + 4) as i32;
            let second = word(ram, esp + 8) as i32;
            seen.borrow_mut().push(Share { machine: cpu.gpr[0] as usize, first, second });
            ret(cpu, ram, 8);
        };
        let mut tail = |cpu: &mut Cpu, _: &mut FlatMemory| cpu.eip = HARNESS_EXIT;
        run(
            0x78e60,
            [0; 8],
            &[SESSION],
            &mut ram,
            &mut [(RATE, &mut rate), (PER_STREAM, &mut per_stream), (TAIL, &mut tail)],
        );
        let want = split(&cfg, &link, &streams);
        assert_eq!(*seen.borrow(), want, "case {case}");
        if want.is_empty() { whole += 1 } else { scaled += 1 }
    }
    assert!(scaled > 50 && whole > 20, "the cases cover both outcomes: {scaled} scaled, {whole} whole");
}

// The bit stream and the type-7 field codec (`0x9b710`, `0x9b240`).
const STREAM_AT: u32 = 0x0060_a000;
const BUF: u32 = 0x0060_b000;
const OBJ: u32 = 0x0060_c000;
const MASK_AT: u32 = 0x0060_c200;
const RANGE_LOG: u32 = 0xb66f0;

fn stream_in(ram: &mut FlatMemory, bytes: &[u8], mode: u32) {
    put(ram, BUF, &[0; 0x100]);
    put(ram, BUF, bytes);
    put(ram, STREAM_AT, &[0; 0x40]);
    put_u32(ram, STREAM_AT, BUF);
    put_u32(ram, STREAM_AT + 4, bytes.len() as u32);
    put_u32(ram, STREAM_AT + 0xc, mode);
}

fn bytes_of(ram: &mut FlatMemory, at: u32, n: usize) -> Vec<u8> {
    (0..n as u32).map(|i| word(ram, at + i) as u8).collect()
}

fn read_obj(ram: &mut FlatMemory) -> PlayerFields {
    let b = |ram: &mut FlatMemory, at: u32| word(ram, OBJ + at) as u8;
    let w = |ram: &mut FlatMemory, at: u32| word(ram, OBJ + at) as u16;
    let mut raw8 = [0; 12];
    raw8.copy_from_slice(&bytes_of(ram, OBJ + 8, 12));
    PlayerFields {
        b0: b(ram, 0),
        d4: word(ram, OBJ + 4),
        raw8,
        f14: f32::from_bits(word(ram, OBJ + 0x14)),
        b18: b(ram, 0x18) != 0,
        w1a: w(ram, 0x1a) as i16,
        d1c: word(ram, OBJ + 0x1c) as i32,
        w20: w(ram, 0x20),
        b22: b(ram, 0x22) != 0,
        b23: b(ram, 0x23) != 0,
        b24: b(ram, 0x24) != 0,
        b26: b(ram, 0x26) != 0,
        w28: w(ram, 0x28),
        w2a: w(ram, 0x2a),
        w2c: w(ram, 0x2c),
        w2e: w(ram, 0x2e),
        w30: w(ram, 0x30),
        w32: w(ram, 0x32),
        w34: w(ram, 0x34),
    }
}

fn write_obj(ram: &mut FlatMemory, s: &PlayerFields) {
    put(ram, OBJ, &[0; 0x40]);
    put(ram, OBJ, &[s.b0]);
    put_u32(ram, OBJ + 4, s.d4);
    put(ram, OBJ + 8, &s.raw8);
    put_u32(ram, OBJ + 0x14, s.f14.to_bits());
    put(ram, OBJ + 0x18, &[u8::from(s.b18)]);
    put(ram, OBJ + 0x1a, &s.w1a.to_le_bytes());
    put_u32(ram, OBJ + 0x1c, s.d1c as u32);
    put(ram, OBJ + 0x20, &s.w20.to_le_bytes());
    put(ram, OBJ + 0x22, &[u8::from(s.b22), u8::from(s.b23), u8::from(s.b24)]);
    put(ram, OBJ + 0x26, &[u8::from(s.b26)]);
    for (at, v) in [(0x28, s.w28), (0x2a, s.w2a), (0x2c, s.w2c), (0x2e, s.w2e), (0x30, s.w30), (0x32, s.w32), (0x34, s.w34)] {
        put(ram, OBJ + at, &v.to_le_bytes());
    }
}

fn random_player(rng: &mut Rng) -> PlayerFields {
    let mut raw8 = [0; 12];
    raw8.iter_mut().for_each(|b| *b = rng.next() as u8);
    PlayerFields {
        b0: (rng.next() % 8) as u8,
        d4: rng.next() % 0x10000,
        raw8,
        f14: (rng.next() % 20_001) as f32 / 10_000.0,
        b18: rng.next() & 1 != 0,
        w1a: (rng.next() % 0x80) as i16 - 1,
        d1c: (rng.next() % 0x20) as i32 - 1,
        w20: (rng.next() % 0x400) as u16,
        b22: rng.next() & 1 != 0,
        b23: rng.next() & 1 != 0,
        b24: rng.next() & 1 != 0,
        b26: rng.next() & 1 != 0,
        w28: rng.next() as u16,
        w2a: rng.next() as u16,
        w2c: rng.next() as u16,
        w2e: rng.next() as u16,
        w30: rng.next() as u16,
        w32: rng.next() as u16,
        w34: (rng.next() % 0x80) as u16,
    }
}

#[test]
fn the_bit_stream_matches_the_lifted_primitives() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for case in 0..300 {
        let size = 1 + rng.next() as usize % 12;
        let mut mine = Stream::writer(size);
        let mut ram = image.ram.clone();
        stream_in(&mut ram, &vec![0; size], 1);
        let theirs = |ram: &mut FlatMemory| (word(ram, STREAM_AT + 0x10) as i32, bytes_of(ram, BUF, size));
        for step in 0..8 {
            if rng.next() & 1 != 0 {
                let bit = rng.next() & 1 != 0;
                mine.write_bit(bit);
                let mut regs = [0; 8];
                regs[6] = STREAM_AT;
                run(0x194830, regs, &[u32::from(bit)], &mut ram, &mut []);
            } else {
                let n = 1 + rng.next() % 32;
                let v = rng.next();
                mine.write_bits(v, n);
                let mut regs = [0; 8];
                regs[0] = STREAM_AT;
                regs[2] = v;
                run(0x195720, regs, &[n], &mut ram, &mut []);
            }
            let (pos, bytes) = theirs(&mut ram);
            assert_eq!((mine.pos, mine.bytes().to_vec()), (pos, bytes), "case {case} write {step}");
        }
        // Read the same bytes back, in widths that run off the end.
        let data = mine.bytes().to_vec();
        let mut r = Stream::reader(&data);
        let mut ram = image.ram.clone();
        stream_in(&mut ram, &data, 3);
        for step in 0..8 {
            let mut regs = [0; 8];
            regs[7] = STREAM_AT;
            if rng.next() & 1 != 0 {
                let cpu = run(0x1957d0, regs, &[], &mut ram, &mut []);
                assert_eq!(cpu.gpr[0] as u8 != 0, r.read_bit(), "case {case} read {step}: bit");
            } else {
                let n = 1 + rng.next() % 32;
                let cpu = run(0x1959c0, regs, &[n], &mut ram, &mut []);
                assert_eq!(cpu.gpr[0], r.read_bits(n), "case {case} read {step}: {n} bits");
            }
            assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, r.pos, "case {case} read {step}: position");
        }
    }
}

#[test]
fn the_player_decode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x7f4a_7c15_9e37_79b9);
    let mut seen = 0u32;
    for case in 0..500 {
        // Mostly an encoded update, sometimes noise, sometimes cut short.
        let data: Vec<u8> = if rng.next() % 3 == 0 {
            (0..1 + rng.next() % 40).map(|_| rng.next() as u8).collect()
        } else {
            let mut w = Stream::writer(48);
            player::encode(&random_player(&mut rng), rng.next() & 0x7ff, 0, &mut w).unwrap();
            let keep = 1 + rng.next() as usize % 48;
            w.bytes()[..keep].to_vec()
        };
        let mut ram = image.ram.clone();
        stream_in(&mut ram, &data, 3);
        let before = random_player(&mut rng);
        write_obj(&mut ram, &before);
        run(0x9b710, [0, 0, 0, 0, 0, 0, 0, STREAM_AT], &[0, MASK_AT, 0, OBJ, STREAM_AT], &mut ram, &mut []);
        let mut want = before;
        let mut r = Stream::reader(&data);
        let mask = player::decode(&mut want, &mut r);
        seen |= mask;
        assert_eq!(word(&mut ram, MASK_AT), mask, "case {case}: mask");
        let mut got = read_obj(&mut ram);
        if r.overrun() {
            // A run cut short inside the raw bytes: what retail leaves in the bytes
            // past the cut is not part of the contract.
            got.raw8 = want.raw8;
        }
        assert_eq!(got, want, "case {case}: fields");
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, r.pos, "case {case}: position");
    }
    assert_eq!(seen, 0x7ff, "every field was present in some case");
}

#[test]
fn the_player_encode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x1b87_3593_c2b2_ae35);
    let (mut dropped, mut refused) = (0, 0);
    for case in 0..800 {
        let s = random_player(&mut rng);
        let requested = rng.next() & 0x7ff;
        let size = 2 + rng.next() as usize % 48;
        let extra = (rng.next() % 12) as i32;
        let mut ram = image.ram.clone();
        stream_in(&mut ram, &vec![0; size], 1);
        write_obj(&mut ram, &s);
        put_u32(&mut ram, MASK_AT, 0);
        let mut range = |_: &mut Cpu, _: &mut FlatMemory| panic!("case {case}: retail logged a range error");
        let cpu = run(
            0x9b240,
            [0; 8],
            &[0, requested, MASK_AT, 0, OBJ, 0, STREAM_AT, extra as u32],
            &mut ram,
            &mut [(RANGE_LOG, &mut range)],
        );
        let mut w = Stream::writer(size);
        let want = player::encode(&s, requested, extra, &mut w).unwrap();
        assert_eq!(cpu.gpr[0] as u8 != 0, want.is_some(), "case {case}: result");
        match want {
            None => refused += 1,
            Some(done) => {
                assert_eq!(word(&mut ram, MASK_AT), done.written, "case {case}: written");
                dropped += u32::from(done.dropped != 0);
            }
        }
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, w.pos, "case {case}: position");
        assert_eq!(bytes_of(&mut ram, BUF, size), w.bytes(), "case {case}: bytes");
        assert_eq!(word(&mut ram, STREAM_AT + 0x18), 0, "case {case}: spans left open");
    }
    assert!(dropped > 20 && refused > 0, "the cases cover a drop and a refusal: {dropped}, {refused}");
}

// The unit-vector quantizer (`0x24f590`, `0x24f6b0`, `0x194bc0`).
const VEC_AT: u32 = 0x0060_d000;

fn random_direction(rng: &mut Rng) -> [f32; 3] {
    match rng.next() % 8 {
        // A zero component: the octant's ties.
        0 => [0.0, rng.float(1.0), 0.0],
        1 => [rng.float(1.0), 0.0, rng.float(1.0)],
        // Short and long vectors (the encode does not need unit length).
        2 => [rng.float(0.01), rng.float(0.01), rng.float(0.01)],
        3 => [rng.float(50.0), rng.float(50.0), rng.float(50.0)],
        _ => sim_net::quantize::normalize([rng.float(1.0), rng.float(1.0), rng.float(1.0)]),
    }
}

fn put_vec(ram: &mut FlatMemory, v: [f32; 3]) {
    for (i, f) in v.iter().enumerate() {
        put_u32(ram, VEC_AT + 4 * i as u32, f.to_bits());
    }
}

#[test]
fn the_direction_code_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for case in 0..3000 {
        let v = random_direction(&mut rng);
        let mut ram = image.ram.clone();
        put_vec(&mut ram, v);
        let cpu = run(0x24f590, [0, VEC_AT, 0, 0, 0, 0, 0, 0], &[], &mut ram, &mut []);
        let want = sim_net::quantize::encode(v).expect("no NaN in the cases");
        assert_eq!(cpu.gpr[0], want, "case {case}: the code of {v:?}");
        // The write: the same code in 17 bits.
        stream_in(&mut ram, &[0; 8], 1);
        run(0x194bc0, [0, VEC_AT, 0, 0, 0, 0, 0, 0], &[STREAM_AT], &mut ram, &mut []);
        let mut w = Stream::writer(8);
        sim_net::quantize::write(&mut w, v);
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, w.pos, "case {case}: position");
        assert_eq!(bytes_of(&mut ram, BUF, 8), w.bytes(), "case {case}: bytes");
    }
}

#[test]
fn the_direction_decode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    // Every code of every face: 20 * 4096.
    let mut ram = image.ram.clone();
    for code in 0..20u32 << 12 {
        put_vec(&mut ram, [f32::NAN; 3]);
        run(0x24f6b0, [0, code, VEC_AT, 0, 0, 0, 0, 0], &[], &mut ram, &mut []);
        let got = [0, 4, 8].map(|o| word(&mut ram, VEC_AT + o));
        let want = sim_net::quantize::decode(code).unwrap().map(f32::to_bits);
        assert_eq!(got, want, "code {code:#x}");
    }
}

// The shared object codec (`0xa69a0`, `0xa6d50`) and the world it reads
// (`[0x4e0348] + 0x34` bounds, `[0x4e033c]` the BSP).
use sim_net::object::{self, Object};
use sim_net::space::{Bsp, Space};

const WORLD: u32 = 0x0061_0000;
const BSP_AT: u32 = 0x0061_0100;
const NODES_AT: u32 = 0x0061_0200;
const PLANES_AT: u32 = 0x0061_0300;
const BOUNDS: [[f32; 2]; 3] = [[-200.0, 300.0], [-150.0, 250.0], [-40.0, 60.0]];
/// One plane, x = -0.001: in front is leaf 5, behind is outside the map.
const NODES: [[u8; 8]; 1] = [[0, 0, 0xff, 0xff, 0xff, 5, 0, 0x80]];
const PLANES: [[f32; 4]; 1] = [[1.0, 0.0, 0.0, -0.001]];

fn space() -> Space<'static> {
    Space { bounds: BOUNDS, bsp: Bsp { nodes: &NODES, planes: &PLANES } }
}

fn put_world(ram: &mut FlatMemory) {
    put_u32(ram, 0x4e0348, WORLD);
    for (i, b) in BOUNDS.iter().flatten().enumerate() {
        put_u32(ram, WORLD + 0x34 + 4 * i as u32, b.to_bits());
    }
    put_u32(ram, 0x4e033c, BSP_AT);
    put_u32(ram, BSP_AT + 4, NODES_AT);
    put_u32(ram, BSP_AT + 0xc, PLANES_AT);
    put(ram, NODES_AT, &NODES[0]);
    for (i, f) in PLANES[0].iter().enumerate() {
        put_u32(ram, PLANES_AT + 4 * i as u32, f.to_bits());
    }
}

fn unit(rng: &mut Rng) -> [f32; 3] {
    sim_net::quantize::normalize([rng.float(1.0), rng.float(1.0), rng.float(1.0)])
}

fn random_length(rng: &mut Rng, max: f32) -> f32 {
    match rng.next() % 6 {
        0 => 0.001,
        1 => max * 1.5,
        _ => 10f32.powf((rng.next() % 1000) as f32 / 1000.0 * (max / 0.03).log10()) * 0.03,
    }
}

fn random_object(rng: &mut Rng) -> Object {
    let near_plane = rng.next() % 3 == 0;
    let position = std::array::from_fn(|i| {
        let [lo, hi] = BOUNDS[i];
        if i == 0 && near_plane { rng.float(0.02) } else { lo + (hi - lo) * (rng.next() % 10_001) as f32 / 10_000.0 }
    });
    let up = match rng.next() % 4 {
        0 => [0.0, 0.0, 1.0],
        1 => [5e-5, -5e-5, 1.0],
        _ => unit(rng),
    };
    let (vd, ad) = (unit(rng), unit(rng));
    let (vl, al) = (random_length(rng, 350.0), random_length(rng, 30.0));
    let b61 = (rng.next() % 32) as u8;
    let bits = |rng: &mut Rng| (rng.next() & ((1u32 << b61) - 1) & 0xffff) as u16;
    Object {
        position,
        forward: unit(rng),
        up,
        f24: (rng.next() % 1001) as f32 / 100.0,
        velocity: vd.map(|c| c * vl),
        angular: ad.map(|c| c * al),
        f40: rng.float(1.0),
        b44: rng.next() & 1 != 0,
        f48: (rng.next() % 301) as f32 / 100.0,
        b4c: rng.next() & 1 != 0,
        b4d: rng.next() & 1 != 0,
        b50: (rng.next() % 16) as u8,
        w51: std::array::from_fn(|_| (rng.next() % 8) as u8),
        b61,
        w62: bits(rng),
        w64: bits(rng),
    }
}

fn f3(ram: &mut FlatMemory, at: u32) -> [f32; 3] {
    [0, 4, 8].map(|o| f32::from_bits(word(ram, at + o)))
}

fn put_f3(ram: &mut FlatMemory, at: u32, v: [f32; 3]) {
    for (i, c) in v.iter().enumerate() {
        put_u32(ram, at + 4 * i as u32, c.to_bits());
    }
}

fn read_object(ram: &mut FlatMemory) -> Object {
    let b = |ram: &mut FlatMemory, at: u32| word(ram, OBJ + at) as u8;
    let w = |ram: &mut FlatMemory, at: u32| word(ram, OBJ + at) as u16;
    let mut w51 = [0; 16];
    w51.copy_from_slice(&bytes_of(ram, OBJ + 0x51, 16));
    Object {
        position: f3(ram, OBJ),
        forward: f3(ram, OBJ + 0xc),
        up: f3(ram, OBJ + 0x18),
        f24: f32::from_bits(word(ram, OBJ + 0x24)),
        velocity: f3(ram, OBJ + 0x28),
        angular: f3(ram, OBJ + 0x34),
        f40: f32::from_bits(word(ram, OBJ + 0x40)),
        b44: b(ram, 0x44) != 0,
        f48: f32::from_bits(word(ram, OBJ + 0x48)),
        b4c: b(ram, 0x4c) != 0,
        b4d: b(ram, 0x4d) != 0,
        b50: b(ram, 0x50),
        w51,
        b61: b(ram, 0x61),
        w62: w(ram, 0x62),
        w64: w(ram, 0x64),
    }
}

fn write_object(ram: &mut FlatMemory, o: &Object) {
    put(ram, OBJ, &[0; 0x70]);
    put_f3(ram, OBJ, o.position);
    put_f3(ram, OBJ + 0xc, o.forward);
    put_f3(ram, OBJ + 0x18, o.up);
    put_u32(ram, OBJ + 0x24, o.f24.to_bits());
    put_f3(ram, OBJ + 0x28, o.velocity);
    put_f3(ram, OBJ + 0x34, o.angular);
    put_u32(ram, OBJ + 0x40, o.f40.to_bits());
    put(ram, OBJ + 0x44, &[u8::from(o.b44)]);
    put_u32(ram, OBJ + 0x48, o.f48.to_bits());
    put(ram, OBJ + 0x4c, &[u8::from(o.b4c), u8::from(o.b4d)]);
    put(ram, OBJ + 0x50, &[o.b50]);
    put(ram, OBJ + 0x51, &o.w51);
    put(ram, OBJ + 0x61, &[o.b61]);
    put(ram, OBJ + 0x62, &o.w62.to_le_bytes());
    put(ram, OBJ + 0x64, &o.w64.to_le_bytes());
}

/// Within `n` units in the last place (the transcendental parts are the
/// host's; the FPU's last bit can differ).
fn near(a: f32, b: f32, n: u32) -> bool {
    a.to_bits() == b.to_bits() || (a.is_finite() && b.is_finite() && (a.to_bits() as i64 - b.to_bits() as i64).unsigned_abs() <= u64::from(n))
}

fn near3(a: [f32; 3], b: [f32; 3], n: u32) -> bool {
    (0..3).all(|i| near(a[i], b[i], n))
}

#[test]
fn the_object_encode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x6c07_8965_d1a5_2f13);
    let (mut dropped, mut refused, mut nudged) = (0, 0, 0);
    for case in 0..600 {
        let o = random_object(&mut rng);
        let requested = rng.next() & 0x3ff;
        let size = if rng.next() % 8 == 0 { 1 + rng.next() as usize % 3 } else { 2 + rng.next() as usize % 100 };
        let extra = (rng.next() % 12) as i32;
        let (a, b) = (rng.next() & 1, rng.next() & 1);
        let mut ram = image.ram.clone();
        put_world(&mut ram);
        stream_in(&mut ram, &vec![0; size], 1);
        write_object(&mut ram, &o);
        put_u32(&mut ram, MASK_AT, 0);
        let mut range = |_: &mut Cpu, _: &mut FlatMemory| panic!("case {case}: retail logged a range error");
        let cpu = run(
            0xa69a0,
            [0, extra as u32, 0, 0, 0, 0, 0, 0],
            &[a, requested, MASK_AT, OBJ, STREAM_AT, b],
            &mut ram,
            &mut [(RANGE_LOG, &mut range)],
        );
        let mut w = Stream::writer(size);
        let want = object::encode(&o, requested, extra, a | b != 0, &space(), &mut w).unwrap();
        assert_eq!(cpu.gpr[0] as u8 != 0, want.is_some(), "case {case}: result");
        match want {
            None => refused += 1,
            Some(done) => {
                assert_eq!(word(&mut ram, MASK_AT), done.written, "case {case}: written");
                dropped += u32::from(done.dropped != 0);
            }
        }
        if a | b != 0 && requested & 2 != 0 {
            nudged += 1;
        }
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, w.pos, "case {case}: position");
        assert_eq!(bytes_of(&mut ram, BUF, size), w.bytes(), "case {case}: bytes of {o:?}");
        assert_eq!(word(&mut ram, STREAM_AT + 0x18), 0, "case {case}: spans left open");
    }
    assert!(dropped > 20 && refused > 5 && nudged > 50, "the cases cover a drop, a refusal and the snap: {dropped}, {refused}, {nudged}");
}

#[test]
fn the_object_decode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x3c6e_f372_fe94_f82b);
    let mut seen = 0u32;
    let (mut good, mut bad) = (0, 0);
    for case in 0..600 {
        let data: Vec<u8> = if rng.next() % 4 == 0 {
            (0..1 + rng.next() % 60).map(|_| rng.next() as u8).collect()
        } else {
            let mut w = Stream::writer(128);
            object::encode(&random_object(&mut rng), rng.next() & 0x3ff, 0, true, &space(), &mut w).unwrap();
            let keep = if rng.next() % 5 == 0 { 1 + rng.next() as usize % 128 } else { 128 };
            w.bytes()[..keep].to_vec()
        };
        let mut ram = image.ram.clone();
        put_world(&mut ram);
        stream_in(&mut ram, &data, 3);
        let before = random_object(&mut rng);
        write_object(&mut ram, &before);
        put_u32(&mut ram, MASK_AT, 0);
        let cpu = run(0xa6d50, [0; 8], &[MASK_AT, OBJ, STREAM_AT], &mut ram, &mut []);
        let mut want = before;
        let mut r = Stream::reader(&data);
        let d = object::decode(&mut want, &space(), &mut r);
        seen |= d.mask;
        if r.bad_face {
            continue; // retail reads past its face table: not reproducible
        }
        assert_eq!(cpu.gpr[0] as u8 != 0, d.good, "case {case}: good");
        assert_eq!(word(&mut ram, MASK_AT), d.mask, "case {case}: mask");
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, r.pos, "case {case}: position");
        if d.good {
            good += 1;
            let got = read_object(&mut ram);
            assert_eq!(got.position.map(f32::to_bits), want.position.map(f32::to_bits), "case {case}: position");
            assert!(near3(got.up, want.up, 0), "case {case}: up {:?} {:?}", got.up, want.up);
            assert!(near3(got.forward, want.forward, 4), "case {case}: forward {:?} {:?}", got.forward, want.forward);
            assert!(near3(got.velocity, want.velocity, 4), "case {case}: velocity");
            assert!(near3(got.angular, want.angular, 4), "case {case}: angular");
            assert_eq!(Object { forward: want.forward, velocity: want.velocity, angular: want.angular, ..got }, want, "case {case}: fields");
        } else {
            bad += 1;
        }
    }
    assert_eq!(seen, 0x3ff, "every field was present in some case");
    assert!(good > 100 && bad > 20, "the cases cover both verdicts: {good}, {bad}");
}

// The unit codec (`0x9dfc0`, `0x9e520`): the object's, then fourteen fields.
use sim_net::unit::{self, IdList, Slot, Unit, row_allows};

const THIS: u32 = 0x0061_1000; // a cell holding the unit vtable's address
const ID_TABLE: u32 = 0x0061_1100; // [0x4e0350]: +0x3d8 count, +0x3dc the ids
const ID_ARRAY: u32 = 0x0061_1800;
const MANAGER: u32 = 0x0061_2000; // [m] -> [+4] -> [+8] = TABLE; the rows follow
const MANAGER_1: u32 = 0x0061_2100;
const MANAGER_2: u32 = 0x0061_2200;
const TABLE: u32 = 0x0061_2300; // the entity table starts at TABLE + 0x30
const ROWS: u32 = 0x0061_3000;
const UNIT_IDS: [u32; 6] = [3, 10, 77, 300, 900, 0x1000_0377];
/// Entities the manager knows: (id, row flags, row state); the row is the id's low 10 bits.
const ENTITIES: [(u32, u8, u16); 4] = [(0x1000_0005, 0, 0), (0x2000_0006, 4, 3), (0x3000_0007, 4, 1), (0x4000_0008, 6, 3)];

fn put_unit_world(ram: &mut FlatMemory) {
    put_world(ram);
    put_u32(ram, THIS, 0x451b18);
    put_u32(ram, 0x4e0350, ID_TABLE);
    put_u32(ram, ID_TABLE + 0x3d8, UNIT_IDS.len() as u32);
    put_u32(ram, ID_TABLE + 0x3dc, ID_ARRAY);
    for (i, id) in UNIT_IDS.iter().enumerate() {
        put_u32(ram, ID_ARRAY + 4 * i as u32, *id);
    }
    put_u32(ram, MANAGER, MANAGER_1);
    put_u32(ram, MANAGER_1 + 4, MANAGER_2);
    put_u32(ram, MANAGER_2 + 8, TABLE);
    let base = TABLE + 0x30;
    put_u32(ram, base + 0x14, ROWS);
    for (id, flags, state) in ENTITIES {
        let idx = id & 0x3ff;
        put_u32(ram, base + idx * 20 + 0x24, id);
        put(ram, base + idx * 20 + 0x2c, &state.to_le_bytes());
        put(ram, ROWS + idx * 8 + 0x44, &[flags]);
    }
}

fn manager_gate(id: u32) -> bool {
    let (row_id, flags, state) =
        ENTITIES.iter().find(|e| e.0 & 0x3ff == id & 0x3ff).map_or((0, 0, 0), |e| (e.0, e.1, e.2));
    row_allows(id, row_id, flags, state)
}

fn random_unit(rng: &mut Rng) -> Unit {
    let pick = |rng: &mut Rng, lo: i32, n: u32| lo + (rng.next() % n) as i32;
    let id94 = match rng.next() % 4 {
        0 => unit::NONE,
        1 => 0x1000_0005,
        2 => 0x2000_0006,
        _ => 0x3000_0007 + rng.next() % 3,
    };
    let slot = |rng: &mut Rng| {
        let id = match rng.next() % 4 {
            0 => unit::NONE,
            1 => 12345,
            _ => UNIT_IDS[rng.next() as usize % UNIT_IDS.len()],
        };
        Slot {
            id,
            w4: pick(rng, -1, 16) as i16,
            w6: pick(rng, 0, 256) as i16,
            w8: pick(rng, 0, 2048) as i16,
            f0c: (rng.next() % 127) as f32 / 126.0,
        }
    };
    let (w90, w92) = match rng.next() % 3 {
        0 => (pick(rng, -1, 17) as i16, -1),
        1 => (-1, pick(rng, -1, 17) as i16),
        _ => (pick(rng, -1, 17) as i16, pick(rng, -1, 17) as i16),
    };
    Unit {
        object: random_object(rng),
        w90: w90.min(15),
        w92: w92.min(15),
        id94,
        w98: if id94 == unit::NONE { -1 } else { pick(rng, 0, 32) as i16 },
        v9c: unit(rng),
        wa8: pick(rng, -1, 32) as i16,
        ba_a: pick(rng, -1, 8) as i8,
        ba_b: pick(rng, -1, 8) as i8,
        slots: [slot(rng), slot(rng), slot(rng), slot(rng)],
        raw_ec: [rng.next() as u8, rng.next() as u8],
        b_ee: rng.next() & 1 != 0,
        f_f0: (rng.next() % 63) as f32 / 62.0,
        f_f4: (rng.next() % 63) as f32 / 62.0,
    }
}

fn read_unit(ram: &mut FlatMemory) -> Unit {
    let w = |ram: &mut FlatMemory, at: u32| word(ram, OBJ + at) as u16 as i16;
    let b = |ram: &mut FlatMemory, at: u32| word(ram, OBJ + at) as u8;
    let slot = |ram: &mut FlatMemory, i: u32| {
        let at = 0xac + 0x10 * i;
        Slot {
            id: word(ram, OBJ + at),
            w4: w(ram, at + 4),
            w6: w(ram, at + 6),
            w8: w(ram, at + 8),
            f0c: f32::from_bits(word(ram, OBJ + at + 0xc)),
        }
    };
    Unit {
        object: read_object(ram),
        w90: w(ram, 0x90),
        w92: w(ram, 0x92),
        id94: word(ram, OBJ + 0x94),
        w98: w(ram, 0x98),
        v9c: f3(ram, OBJ + 0x9c),
        wa8: w(ram, 0xa8),
        ba_a: b(ram, 0xaa) as i8,
        ba_b: b(ram, 0xab) as i8,
        slots: [slot(ram, 0), slot(ram, 1), slot(ram, 2), slot(ram, 3)],
        raw_ec: [b(ram, 0xec), b(ram, 0xed)],
        b_ee: b(ram, 0xee) != 0,
        f_f0: f32::from_bits(word(ram, OBJ + 0xf0)),
        f_f4: f32::from_bits(word(ram, OBJ + 0xf4)),
    }
}

fn write_unit(ram: &mut FlatMemory, u: &Unit) {
    write_object(ram, &u.object);
    put(ram, OBJ + 0x70, &[0; 0x90]);
    put(ram, OBJ + 0x90, &u.w90.to_le_bytes());
    put(ram, OBJ + 0x92, &u.w92.to_le_bytes());
    put_u32(ram, OBJ + 0x94, u.id94);
    put(ram, OBJ + 0x98, &u.w98.to_le_bytes());
    put_f3(ram, OBJ + 0x9c, u.v9c);
    put(ram, OBJ + 0xa8, &u.wa8.to_le_bytes());
    put(ram, OBJ + 0xaa, &[u.ba_a as u8, u.ba_b as u8]);
    for (i, s) in u.slots.iter().enumerate() {
        let at = OBJ + 0xac + 0x10 * i as u32;
        put_u32(ram, at, s.id);
        put(ram, at + 4, &s.w4.to_le_bytes());
        put(ram, at + 6, &s.w6.to_le_bytes());
        put(ram, at + 8, &s.w8.to_le_bytes());
        put_u32(ram, at + 0xc, s.f0c.to_bits());
    }
    put(ram, OBJ + 0xec, &u.raw_ec);
    put(ram, OBJ + 0xee, &[u8::from(u.b_ee)]);
    put_u32(ram, OBJ + 0xf0, u.f_f0.to_bits());
    put_u32(ram, OBJ + 0xf4, u.f_f4.to_bits());
}

#[test]
fn the_unit_encode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x1d87_2b41_9e37_79b1);
    let (mut dropped, mut refused, mut skipped) = (0, 0, 0);
    for case in 0..600 {
        let u = random_unit(&mut rng);
        let requested = rng.next() & 0x00ff_ffff;
        let size = if rng.next() % 8 == 0 { 2 + rng.next() as usize % 6 } else { 8 + rng.next() as usize % 200 };
        let extra = (rng.next() % 12) as i32;
        let flag = rng.next() & 1;
        let manager = rng.next() % 2 == 0;
        let mut ram = image.ram.clone();
        put_unit_world(&mut ram);
        stream_in(&mut ram, &vec![0; size], 1);
        write_unit(&mut ram, &u);
        put_u32(&mut ram, MASK_AT, 0);
        let mut range = |_: &mut Cpu, _: &mut FlatMemory| panic!("case {case}: retail logged a range error");
        let cpu = run(
            0x9dfc0,
            [0, THIS, 0, 0, 0, 0, 0, 0],
            &[flag, requested, MASK_AT, 0, OBJ, if manager { MANAGER } else { 0 }, STREAM_AT, extra as u32],
            &mut ram,
            &mut [(RANGE_LOG, &mut range)],
        );
        let mut w = Stream::writer(size);
        let gate: &dyn Fn(u32) -> bool = &manager_gate;
        let want = unit::encode(&u, requested, extra, flag != 0, manager.then_some(gate), IdList(&UNIT_IDS), &space(), &mut w)
            .unwrap();
        assert_eq!(cpu.gpr[0] as u8 != 0, want.is_some(), "case {case}: result");
        match want {
            None => refused += 1,
            Some(done) => {
                assert_eq!(word(&mut ram, MASK_AT), done.written, "case {case}: written");
                dropped += u32::from(done.dropped != 0);
                skipped += u32::from(manager && requested & 0x800 != 0 && done.written & 0x800 == 0 && u.id94 != unit::NONE);
            }
        }
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, w.pos, "case {case}: position");
        assert_eq!(bytes_of(&mut ram, BUF, size), w.bytes(), "case {case}: bytes");
    }
    assert!(dropped > 20 && refused > 5 && skipped > 5, "the cases cover a drop, a refusal and the gate: {dropped}, {refused}, {skipped}");
}

#[test]
fn the_unit_decode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x7a3f_5d1b_c0de_f00d);
    let mut seen = 0u32;
    let (mut good, mut bad) = (0, 0);
    for case in 0..632 {
        let data: Vec<u8> = if case >= 600 {
            // Valid sparse updates, independent of the random invalid slot
            // combinations and arbitrary packet truncations above the wire.
            let mut w = Stream::writer(256);
            let mut u = random_unit(&mut rng);
            u.w90 = (case % 16) as i16;
            u.w92 = -1;
            let mask = 0x400 | (case & 1);
            let done = unit::encode(&u, mask, 0, true, None, IdList(&UNIT_IDS), &space(), &mut w)
                .unwrap().expect("sparse update fits");
            assert_eq!(done.written, mask);
            w.bytes().to_vec()
        } else if rng.next() % 4 == 0 {
            (0..1 + rng.next() % 80).map(|_| rng.next() as u8).collect()
        } else {
            let mut w = Stream::writer(256);
            unit::encode(&random_unit(&mut rng), rng.next() & 0x00ff_ffff, 0, true, None, IdList(&UNIT_IDS), &space(), &mut w)
                .unwrap();
            let keep = if rng.next() % 5 == 0 { 1 + rng.next() as usize % 256 } else { 256 };
            w.bytes()[..keep].to_vec()
        };
        let mut ram = image.ram.clone();
        put_unit_world(&mut ram);
        stream_in(&mut ram, &data, 3);
        let before = random_unit(&mut rng);
        write_unit(&mut ram, &before);
        put_u32(&mut ram, MASK_AT, 0);
        let cpu = run(0x9e520, [0, THIS, 0, 0, 0, 0, 0, 0], &[0, MASK_AT, 0, OBJ, STREAM_AT], &mut ram, &mut []);
        let mut want = before;
        let mut r = Stream::reader(&data);
        let d = unit::decode(&mut want, IdList(&UNIT_IDS), &space(), &mut r);
        seen |= d.mask;
        if r.bad_face {
            continue; // retail reads past its face table: not reproducible
        }
        assert_eq!(cpu.gpr[0] as u8 != 0, d.good, "case {case}: good");
        assert_eq!(word(&mut ram, MASK_AT), d.mask, "case {case}: mask");
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, r.pos, "case {case}: position");
        if d.good {
            good += 1;
            let got = read_unit(&mut ram);
            let (go, wo) = (got.object, want.object);
            assert!(near3(go.forward, wo.forward, 4) && near3(go.velocity, wo.velocity, 4) && near3(go.angular, wo.angular, 4), "case {case}: object");
            let strip = |u: Unit| Unit { object: Object { forward: [0.0; 3], velocity: [0.0; 3], angular: [0.0; 3], ..u.object }, ..u };
            assert_eq!(strip(got), strip(want), "case {case}: fields");
        } else {
            bad += 1;
        }
    }
    assert_eq!(seen, 0x00ff_ffff, "every field was present in some case");
    assert!(good > 100 && bad > 20, "the cases cover both verdicts: {good}, {bad}");
}

// The generic family, item, projectile and weapon codecs (`0xa3cd0`, `0xa0960`,
// `0xa04f0`, `0xa0520`, `0xa1250`, `0xa1350`, `0xa2470`, `0xa26d0`), and the
// aim code (`0xab5e0`, `0xab700`).
use sim_net::aim::{self, Aim};
use sim_net::kinds::{self, Item, Weapon};

const GENERIC_VTABLES: [u32; 3] = [0x452030, 0x4520f0, 0x452788];
const ITEM_VTABLE: u32 = 0x451f68;
const PROJECTILE_VTABLE: u32 = 0x452210;
const WEAPON_VTABLE: u32 = 0x452568;
const AIM_AT: u32 = 0x0060_c400;

fn put_kind_world(ram: &mut FlatMemory, vtable: u32) {
    put_world(ram);
    put_u32(ram, THIS, vtable);
}

fn random_item(rng: &mut Rng) -> Item {
    Item { object: random_object(rng), b90: (rng.next() % 3) as u8 }
}

fn random_weapon(rng: &mut Rng) -> Weapon {
    Weapon {
        item: random_item(rng),
        b94: (rng.next() % 16) as u8,
        w96: (rng.next() % 32) as i16 - 1,
        w98: (rng.next() % 256) as i16,
        w9a: (rng.next() % 2048) as i16,
        f9c: (rng.next() % 1001) as f32 / 1000.0,
    }
}

fn write_item(ram: &mut FlatMemory, it: &Item) {
    write_object(ram, &it.object);
    put(ram, OBJ + 0x70, &[0; 0x90]);
    put(ram, OBJ + 0x90, &[it.b90]);
}

fn read_item(ram: &mut FlatMemory) -> Item {
    Item { object: read_object(ram), b90: word(ram, OBJ + 0x90) as u8 }
}

fn write_weapon(ram: &mut FlatMemory, wp: &Weapon) {
    write_item(ram, &wp.item);
    put(ram, OBJ + 0x94, &[wp.b94]);
    put(ram, OBJ + 0x96, &wp.w96.to_le_bytes());
    put(ram, OBJ + 0x98, &wp.w98.to_le_bytes());
    put(ram, OBJ + 0x9a, &wp.w9a.to_le_bytes());
    put_u32(ram, OBJ + 0x9c, wp.f9c.to_bits());
}

fn read_weapon(ram: &mut FlatMemory) -> Weapon {
    let w = |ram: &mut FlatMemory, at: u32| word(ram, OBJ + at) as u16 as i16;
    Weapon {
        item: read_item(ram),
        b94: word(ram, OBJ + 0x94) as u8,
        w96: w(ram, 0x96),
        w98: w(ram, 0x98),
        w9a: w(ram, 0x9a),
        f9c: f32::from_bits(word(ram, OBJ + 0x9c)),
    }
}

/// The object part of a decode: what is not host-transcendental is exact.
fn assert_object_near(case: usize, got: &Object, want: &Object) {
    assert_eq!(got.position.map(f32::to_bits), want.position.map(f32::to_bits), "case {case}: position");
    assert!(near3(got.up, want.up, 0), "case {case}: up {:?} {:?}", got.up, want.up);
    assert!(near3(got.forward, want.forward, 4), "case {case}: forward");
    assert!(near3(got.velocity, want.velocity, 4), "case {case}: velocity");
    assert!(near3(got.angular, want.angular, 4), "case {case}: angular");
    assert_eq!(
        Object { forward: want.forward, velocity: want.velocity, angular: want.angular, ..*got },
        *want,
        "case {case}: fields"
    );
}

fn random_size(rng: &mut Rng) -> usize {
    if rng.next() % 8 == 0 { 2 + rng.next() as usize % 6 } else { 8 + rng.next() as usize % 200 }
}

/// The incoming bytes of a decode case: noise, or an encode of `make`, cut short now and then.
fn incoming(rng: &mut Rng, make: &mut dyn FnMut(&mut Rng, &mut Stream)) -> Vec<u8> {
    if rng.next() % 4 == 0 {
        (0..1 + rng.next() % 80).map(|_| rng.next() as u8).collect()
    } else {
        let mut w = Stream::writer(256);
        make(rng, &mut w);
        let keep = if rng.next() % 5 == 0 { 1 + rng.next() as usize % 256 } else { 256 };
        w.bytes()[..keep].to_vec()
    }
}

#[test]
fn the_generic_encode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x2a5d_91c3_07e4_b8f1);
    let (mut dropped, mut refused) = (0, 0);
    for case in 0..612 {
        let o = random_object(&mut rng);
        let requested = rng.next() & 0xf_ffff;
        // A two-byte buffer straddles the ten presence bits plus reserve.
        let (size, extra) = if case < 600 {
            (random_size(&mut rng), (rng.next() % 12) as i32)
        } else {
            (2, case - 600)
        };
        let flag = rng.next() & 1;
        let vtable = GENERIC_VTABLES[rng.next() as usize % 3];
        let mut ram = image.ram.clone();
        put_kind_world(&mut ram, vtable);
        stream_in(&mut ram, &vec![0; size], 1);
        write_object(&mut ram, &o);
        put_u32(&mut ram, MASK_AT, 0);
        let mut range = |_: &mut Cpu, _: &mut FlatMemory| panic!("case {case}: retail logged a range error");
        let cpu = run(
            0xa3cd0,
            [0, THIS, 0, 0, 0, 0, 0, 0],
            &[flag, requested, MASK_AT, 0, OBJ, 0, STREAM_AT, extra as u32],
            &mut ram,
            &mut [(RANGE_LOG, &mut range)],
        );
        let mut w = Stream::writer(size);
        let want = kinds::encode_generic(&o, requested, extra, flag != 0, &space(), &mut w).unwrap();
        assert_eq!(cpu.gpr[0] as u8 != 0, want.is_some(), "case {case}: result");
        match want {
            None => refused += 1,
            Some(done) => {
                assert_eq!(word(&mut ram, MASK_AT), done.written, "case {case}: written");
                dropped += u32::from(done.dropped != 0);
            }
        }
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, w.pos, "case {case}: position");
        assert_eq!(bytes_of(&mut ram, BUF, size), w.bytes(), "case {case}: bytes");
    }
    assert!(dropped > 20 && refused > 5, "the cases cover a drop and a refusal: {dropped}, {refused}");
}

#[test]
fn the_generic_decode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x51e8_0c9d_a3f7_2b64);
    let (mut good, mut bad, mut seen) = (0, 0, 0u32);
    for case in 0..600 {
        let data = incoming(&mut rng, &mut |rng, w| {
            kinds::encode_generic(&random_object(rng), rng.next() & 0x3ff, 0, true, &space(), w).unwrap();
        });
        let mut ram = image.ram.clone();
        put_kind_world(&mut ram, GENERIC_VTABLES[case % 3]);
        stream_in(&mut ram, &data, 3);
        let before = random_object(&mut rng);
        write_object(&mut ram, &before);
        put_u32(&mut ram, MASK_AT, 0);
        let cpu = run(0xa0960, [0, THIS, 0, 0, 0, 0, 0, 0], &[0, MASK_AT, 0, OBJ, STREAM_AT], &mut ram, &mut []);
        let mut want = before;
        let mut r = Stream::reader(&data);
        let d = kinds::decode_generic(&mut want, &space(), &mut r);
        seen |= d.mask;
        if r.bad_face {
            continue; // retail reads past its face table: not reproducible
        }
        assert_eq!(cpu.gpr[0] as u8 != 0, d.good, "case {case}: good");
        assert_eq!(word(&mut ram, MASK_AT), d.mask, "case {case}: mask");
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, r.pos, "case {case}: position");
        if d.good {
            good += 1;
            assert_object_near(case, &read_object(&mut ram), &want);
        } else {
            bad += 1;
        }
    }
    assert_eq!(seen, 0x3ff);
    assert!(good > 100 && bad > 20, "{good}, {bad}");
}

/// The item's encode through `entry` (`0xa04f0` for the item, `0xa1250` for the projectile).
fn item_encode_cases(entry: u32, vtable: u32, seed: u64) {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(seed);
    let (mut dropped, mut refused, mut flagged) = (0, 0, 0);
    for case in 0..600 {
        let it = random_item(&mut rng);
        let requested = rng.next() & 0x1fff;
        let size = random_size(&mut rng);
        let extra = (rng.next() % 12) as i32;
        let flag = rng.next() & 1;
        let mut ram = image.ram.clone();
        put_kind_world(&mut ram, vtable);
        stream_in(&mut ram, &vec![0; size], 1);
        write_item(&mut ram, &it);
        put_u32(&mut ram, MASK_AT, 0);
        let mut range = |_: &mut Cpu, _: &mut FlatMemory| panic!("case {case}: retail logged a range error");
        let cpu = run(
            entry,
            [0, THIS, 0, 0, 0, 0, 0, 0],
            &[flag, requested, MASK_AT, 0, OBJ, 0, STREAM_AT, extra as u32],
            &mut ram,
            &mut [(RANGE_LOG, &mut range)],
        );
        let mut w = Stream::writer(size);
        let want = kinds::encode_item(&it, requested, extra, &space(), &mut w).unwrap();
        assert_eq!(cpu.gpr[0] as u8 != 0, want.is_some(), "case {case}: result");
        match want {
            None => refused += 1,
            Some(done) => {
                assert_eq!(word(&mut ram, MASK_AT), done.written, "case {case}: written");
                dropped += u32::from(done.dropped != 0);
                flagged += u32::from(done.written & 0x400 != 0);
            }
        }
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, w.pos, "case {case}: position");
        assert_eq!(bytes_of(&mut ram, BUF, size), w.bytes(), "case {case}: bytes");
    }
    assert!(dropped > 20 && refused > 5 && flagged > 100, "{dropped}, {refused}, {flagged}");
}

fn item_decode_cases(entry: u32, vtable: u32, seed: u64) {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(seed);
    let (mut good, mut bad, mut seen) = (0, 0, 0u32);
    for case in 0..600 {
        let data = incoming(&mut rng, &mut |rng, w| {
            kinds::encode_item(&random_item(rng), rng.next() & 0x7ff, 0, &space(), w).unwrap();
        });
        let mut ram = image.ram.clone();
        put_kind_world(&mut ram, vtable);
        stream_in(&mut ram, &data, 3);
        let before = random_item(&mut rng);
        write_item(&mut ram, &before);
        put_u32(&mut ram, MASK_AT, 0);
        let cpu = run(entry, [0, THIS, 0, 0, 0, 0, 0, 0], &[0, MASK_AT, 0, OBJ, STREAM_AT], &mut ram, &mut []);
        let mut want = before;
        let mut r = Stream::reader(&data);
        let d = kinds::decode_item(&mut want, &space(), &mut r);
        seen |= d.mask;
        if r.bad_face {
            continue; // retail reads past its face table: not reproducible
        }
        assert_eq!(cpu.gpr[0] as u8 != 0, d.good, "case {case}: good");
        assert_eq!(word(&mut ram, MASK_AT), d.mask, "case {case}: mask");
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, r.pos, "case {case}: position");
        if d.good {
            good += 1;
            let got = read_item(&mut ram);
            assert_eq!(got.b90, want.b90, "case {case}: flag");
            assert_object_near(case, &got.object, &want.object);
        } else {
            bad += 1;
        }
    }
    assert_eq!(seen, 0x7ff);
    assert!(good > 100 && bad > 20, "{good}, {bad}");
}

#[test]
fn the_item_encode_matches_the_lifted_one() {
    item_encode_cases(0xa04f0, ITEM_VTABLE, 0x7b3e_19a4_c5d2_086f);
}

#[test]
fn the_item_decode_matches_the_lifted_one() {
    item_decode_cases(0xa0520, ITEM_VTABLE, 0x0f4c_a8e1_3d69_b257);
}

#[test]
fn the_projectile_encode_matches_the_lifted_one() {
    item_encode_cases(0xa1250, PROJECTILE_VTABLE, 0x9d16_e4b7_28a0_c35f);
}

#[test]
fn the_projectile_decode_matches_the_lifted_one() {
    item_decode_cases(0xa1350, PROJECTILE_VTABLE, 0x63a9_0d5e_f1b8_742c);
}

#[test]
fn the_weapon_encode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0xc4f2_7a19_6e30_d8b5);
    let (mut dropped, mut refused, mut full, mut over) = (0, 0, 0, 0);
    for case in 0..600 {
        let mut wp = random_weapon(&mut rng);
        if case % 3 == 0 {
            // Values past their field widths: retail logs them and writes the low bits.
            wp.b94 = rng.next() as u8;
            wp.w96 = rng.next() as i16;
            wp.w98 = rng.next() as i16;
            wp.w9a = rng.next() as i16;
        }
        let requested = rng.next() & 0x7fff;
        let size = random_size(&mut rng);
        let extra = (rng.next() % 12) as i32;
        let mut ram = image.ram.clone();
        put_kind_world(&mut ram, WEAPON_VTABLE);
        stream_in(&mut ram, &vec![0; size], 1);
        write_weapon(&mut ram, &wp);
        put_u32(&mut ram, MASK_AT, 0);
        let mut logged = 0;
        let mut range = |cpu: &mut Cpu, ram: &mut FlatMemory| {
            logged += 1;
            ret(cpu, ram, 0);
        };
        let cpu = run(
            0xa2470,
            [0, THIS, 0, 0, 0, 0, 0, 0],
            &[0, requested, MASK_AT, 0, OBJ, 0, STREAM_AT, extra as u32],
            &mut ram,
            &mut [(RANGE_LOG, &mut range)],
        );
        let mut w = Stream::writer(size);
        let want = kinds::encode_weapon(&wp, requested, extra, &space(), &mut w).unwrap();
        assert_eq!(cpu.gpr[0] as u8 != 0, want.is_some(), "case {case}: result");
        match want {
            None => refused += 1,
            Some(done) => {
                assert_eq!(word(&mut ram, MASK_AT), done.written, "case {case}: written");
                dropped += u32::from(done.dropped != 0);
                full += u32::from(done.written & 0x3800 == 0x3800);
                over += u32::from(logged > 0);
            }
        }
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, w.pos, "case {case}: position");
        assert_eq!(bytes_of(&mut ram, BUF, size), w.bytes(), "case {case}: bytes");
    }
    assert!(dropped > 20 && refused > 5 && full > 20 && over > 20, "{dropped}, {refused}, {full}, {over}");
}

#[test]
fn the_weapon_decode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x18d3_b6f0_4a97_e52c);
    let (mut good, mut bad, mut seen) = (0, 0, 0u32);
    for case in 0..600 {
        let data = incoming(&mut rng, &mut |rng, w| {
            let mut wp = random_weapon(rng);
            if rng.next() % 4 == 0 {
                wp.w96 = 9 + (rng.next() % 22) as i16;
            }
            kinds::encode_weapon(&wp, rng.next() & 0x3fff, 0, &space(), w).unwrap();
        });
        let mut ram = image.ram.clone();
        put_kind_world(&mut ram, WEAPON_VTABLE);
        stream_in(&mut ram, &data, 3);
        let before = random_weapon(&mut rng);
        write_weapon(&mut ram, &before);
        put_u32(&mut ram, MASK_AT, 0);
        let cpu = run(0xa26d0, [0, THIS, 0, 0, 0, 0, 0, 0], &[0, MASK_AT, 0, OBJ, STREAM_AT], &mut ram, &mut []);
        let mut want = before;
        let mut r = Stream::reader(&data);
        let d = kinds::decode_weapon(&mut want, &space(), &mut r);
        seen |= d.mask;
        if r.bad_face {
            continue; // retail reads past its face table: not reproducible
        }
        assert_eq!(cpu.gpr[0] as u8 != 0, d.good, "case {case}: good");
        assert_eq!(word(&mut ram, MASK_AT), d.mask, "case {case}: mask");
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, r.pos, "case {case}: position");
        if d.good {
            good += 1;
            let got = read_weapon(&mut ram);
            assert_object_near(case, &got.item.object, &want.item.object);
            assert_eq!(Weapon { item: want.item, ..got }, want, "case {case}: fields");
        } else {
            bad += 1;
        }
    }
    assert_eq!(seen, 0x3fff, "every field was present in some case");
    assert!(good > 100 && bad > 20, "{good}, {bad}");
}

fn random_aim(rng: &mut Rng) -> Aim {
    let strength = |rng: &mut Rng| match rng.next() % 4 {
        0 => 0.0,
        1 => -0.3,
        2 => 1.4,
        _ => (rng.next() % 1001) as f32 / 1000.0,
    };
    let id = if rng.next() % 4 == 0 { aim::NONE } else { (rng.next() & 0x3ff) | (rng.next() % 16) << 28 };
    Aim {
        x: strength(rng),
        y: strength(rng),
        id,
        value: if rng.next() % 3 == 0 { aim::NONE } else { rng.next() % 32 },
    }
}

fn write_aim(ram: &mut FlatMemory, a: &Aim) {
    put_u32(ram, AIM_AT, a.x.to_bits());
    put_u32(ram, AIM_AT + 4, a.y.to_bits());
    put_u32(ram, AIM_AT + 8, a.id);
    put_u32(ram, AIM_AT + 12, a.value);
}

fn read_aim(ram: &mut FlatMemory) -> Aim {
    Aim {
        x: f32::from_bits(word(ram, AIM_AT)),
        y: f32::from_bits(word(ram, AIM_AT + 4)),
        id: word(ram, AIM_AT + 8),
        value: word(ram, AIM_AT + 12),
    }
}

#[test]
fn the_aim_encode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x4b27_f9c1_8d05_e63a);
    let mut present = 0;
    for case in 0..600 {
        let a = random_aim(&mut rng);
        let size = if rng.next() % 6 == 0 { 1 + rng.next() as usize % 3 } else { 2 + rng.next() as usize % 20 };
        let mut ram = image.ram.clone();
        stream_in(&mut ram, &vec![0; size], 1);
        write_aim(&mut ram, &a);
        let mut range = |_: &mut Cpu, _: &mut FlatMemory| panic!("case {case}: retail logged a range error");
        run(0xab5e0, [AIM_AT, 0, 0, 0, 0, 0, 0, STREAM_AT], &[], &mut ram, &mut [(RANGE_LOG, &mut range)]);
        let mut w = Stream::writer(size);
        aim::write(&mut w, &a);
        present += u32::from(w.pos > 1);
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, w.pos, "case {case}: position");
        assert_eq!(bytes_of(&mut ram, BUF, size), w.bytes(), "case {case}: bytes of {a:?}");
    }
    assert!(present > 100, "{present}");
}

#[test]
fn the_aim_decode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0xe1a8_3c5f_72d9_0b46);
    let (mut full, mut empty) = (0, 0);
    for case in 0..600 {
        let data: Vec<u8> = if rng.next() % 4 == 0 {
            (0..1 + rng.next() % 6).map(|_| rng.next() as u8).collect()
        } else {
            let mut w = Stream::writer(8);
            aim::write(&mut w, &random_aim(&mut rng));
            w.bytes().to_vec()
        };
        let mut ram = image.ram.clone();
        stream_in(&mut ram, &data, 3);
        write_aim(&mut ram, &random_aim(&mut rng));
        let cpu = run(0xab700, [STREAM_AT, 0, 0, 0, 0, 0, AIM_AT, 0], &[], &mut ram, &mut []);
        let mut r = Stream::reader(&data);
        let (want, ok) = aim::read(&mut r);
        assert_eq!(cpu.gpr[0] as u8 != 0, ok, "case {case}: good");
        assert_eq!(read_aim(&mut ram), want, "case {case}: fields");
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, r.pos, "case {case}: position");
        if want.id == aim::NONE { empty += 1 } else { full += 1 }
    }
    assert!(full > 100 && empty > 50, "{full}, {empty}");
}

mod control;
mod device;
mod events;
mod fill;
mod producer;
