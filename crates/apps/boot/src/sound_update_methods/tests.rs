//! Every port against the lifted retail body, each callee replaced by the
//! same recording stub on both sides. Rounds run clean, with unmasked SSE or
//! x87 exceptions and through wild pointers.

use super::*;
use ir::interp::{Exit as Left, FlatMemory, MemFault, Memory};
use lifted::code::StepError;
use lifted::image::Rng;
use runtime::{
    Runner, Runtime,
    events::{GuestException, StopReason},
    guest::Permissions,
    runner::HARNESS_EXIT,
};
use std::collections::BTreeSet;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

const PAGE: u32 = 0x1000;
/// Code is mapped up to the first data page.
const CODE_END: u32 = 0x43_f000;
const PAGES: [u32; 11] = [
    0x44_a000, 0x45_d000, 0x46_8000, 0x47_0000, 0x4e_0000, 0x4e_3000, 0x4e_6000, 0x4e_8000,
    0x4e_d000, 0x51_0000, 0x51_e000,
];
const ARENA_START: u32 = 0x60_0000;
const ARENA_END: u32 = 0x62_0000;
const ARGUMENT: u32 = 0x60_0100;
const OUT: u32 = 0x60_0300;
const VEC: u32 = 0x60_0500;
const VEC2: u32 = 0x60_0540;
const SOURCE: u32 = 0x60_0600;
const MARKER: u32 = 0x60_0700;
const PAIR: u32 = 0x60_0780;
const PARAMS: u32 = 0x60_0800;
const ENV_LIST: u32 = 0x60_0880;
const ENVIRONMENT: u32 = 0x60_0900;
const TAG_ROWS: u32 = 0x60_0a00;
const SOUNDS: u32 = 0x60_0b00;
const GESTALT_DATA: u32 = 0x60_0d00;
const PLAYBACK: u32 = 0x60_0e00;
const PERMUTATIONS: u32 = 0x60_0f00;
const SUBTITLES: u32 = 0x60_1000;
const LINES: u32 = 0x60_1400;
const PLAYERS: u32 = 0x60_1500;
const OBJECT_DATA: u32 = 0x60_1600;
const OBJECT_ROWS: u32 = 0x60_1700;
const UNIT: u32 = 0x60_1800;
const SCENARIO: u32 = 0x60_1c00;
const BSP: u32 = 0x60_1d00;
const STRUCTURE: u32 = 0x60_1e00;
const WORDS: u32 = 0x60_2100;
const TIMES: u32 = 0x60_2200;
const CLASS_INFO: u32 = 0x60_2280;
const NODE: u32 = 0x60_2300;
const MATRIX: u32 = 0x60_2380;
const SCRIPT: u32 = 0x60_2400;
const GLOBAL_DATA: u32 = 0x60_2800;
const DRIVER_DATA: u32 = 0x60_8000;
const SP: u32 = 0x61_f000;
const ROUNDS: u32 = 512;
/// Unmapped on both sides.
const WILD: u32 = 0xf000_0000;
/// The words the ports follow as pointers.
const POINTERS: [u32; 17] = [
    0x4e_3b44,
    0x4e_6380,
    0x51_ebe4,
    0x4e_d288,
    0x51_0c54,
    0x51_ebd4,
    0x4e_8c20,
    0x4e_0300,
    0x4e_034c,
    0x4e_0348,
    0x46_87a4,
    0x46_87a8,
    0x46_87b0,
    GESTALT_DATA + 4,
    GESTALT_DATA + 0x24,
    OBJECT_DATA + 0x44,
    PARAMS + 0x34,
];

type Call = [u32; 15];

/// The bytes each callee pops.
fn popped(target: u32) -> u32 {
    match target {
        0x22_1810 | 0x21_8e50 | 0x18_9ee0 | 0x18_9fe0 | 0x18_95f0 | 0x21_d110 | 0x0b_8bd0
        | 0x14_2570 | 0x0b_a1d0 | 0x24_9e60 | 0x0b_adc0 => 4,
        0x18_92a0 | 0x10_9220 | 0x20_b140 | 0x18_d4b0 | 0x37_c5e4 => 8,
        0x0b_8d30 | 0x18_d4f0 | 0x37_c620 | 0x37_c644 | 0x37_c6c1 | 0x37_c69d | 0x37_c600 => 0xc,
        0x18_ca20 | 0x37_d4be => 0x10,
        0x37_d598 => 0x14,
        0x18_9340 => 0x18,
        0x37_d54e => 0x20,
        _ => 0,
    }
}

/// Values that reach every side of the float compares and level clamps.
const FLOATS: [f32; 14] = [
    0.0,
    -0.0,
    1.0,
    -1.0,
    0.5,
    30.0,
    0.001,
    -64.0,
    2.5,
    1.0e-20,
    1.0e20,
    f32::INFINITY,
    f32::NAN,
    2000.0,
];

fn float(rng: &mut Rng) -> u32 {
    FLOATS[rng.below(FLOATS.len() as u32) as usize].to_bits()
}

struct NoMemory;

impl recomp::x87::Mem for NoMemory {
    fn read(&mut self, addr: u32, _: &mut [u8]) -> Result<(), u32> {
        Err(addr)
    }

    fn write(&mut self, addr: u32, _: &[u8]) -> Result<(), u32> {
        Err(addr)
    }
}

/// `fstp st(0)`: `_ftol2` consumes its operand.
fn pop_x87(cpu: &mut CpuAbi) {
    let ins =
        iced_x86::Decoder::with_ip(32, &[0xdd, 0xd8], 0, iced_x86::DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(cpu);
    if recomp::x87::exec(&mut interp, &mut NoMemory, &ins).is_ok() {
        cpu.x87 = lifted::cpu::from_interp(&interp).x87;
    }
}

/// What a callee leaves: its answer, garbage in the volatile registers and
/// flags, and the out-parameters its caller branches on.
fn answer(
    target: u32,
    seed: u32,
    index: usize,
    stack: [u32; 4],
    cpu: &mut CpuAbi,
) -> Vec<(u32, u8)> {
    let mut rng = Rng(u64::from(seed) << 32 | (index as u64) << 24 | u64::from(target));
    let noise = rng.u32();
    let some = rng.below(4) != 0;
    let small = if some { rng.below(4) } else { u32::MAX };
    let out = cpu.eax;
    let mut writes = Vec::new();
    cpu.eax = match target {
        0x22_1810 => CLASS_INFO,
        0x0b_adc0 => u32::from(some) * UNIT,
        0x0b_8bd0 => MATRIX,
        0x12_5360 => u32::from(some) * NODE,
        0x18_9ee0 => {
            if some {
                rng.below(16)
            } else {
                u32::MAX
            }
        }
        0x18_9fe0 | 0x18_9340 | 0x21_d110 | 0x24_9e20 | 0x24_9e60 => small,
        0x15_5760 => rng.below(4),
        0x32_2b0c => [
            0,
            1,
            500,
            u32::MAX,
            0xffff_f000,
            0xffff_e700,
            0xffff_d8f0,
            0xffff_c000,
        ][rng.below(8) as usize],
        _ => noise,
    };
    match target {
        0x20_b3c0 | 0x21_8d30 => cpu.xmm[0][..4].copy_from_slice(&float(&mut rng).to_le_bytes()),
        0x32_2b0c => pop_x87(cpu),
        0x0b_a300 => {
            let cluster: u16 = if some { 3 } else { 0xffff };
            writes.extend(
                (4..)
                    .zip(cluster.to_le_bytes())
                    .map(|(i, byte)| (out.wrapping_add(i), byte)),
            );
        }
        0x18_d4f0 => {
            writes.push((stack[1], rng.below(3) as u8));
            writes.extend(
                (0..)
                    .zip(small.to_le_bytes())
                    .map(|(i, byte)| (stack[2].wrapping_add(i), byte)),
            );
        }
        _ => {}
    }
    cpu.ecx = noise.rotate_left(7);
    cpu.edx = noise.rotate_left(19);
    cpu.eflags = (cpu.eflags & !0x8d5) | (noise & 0x8d5);
    cpu.eflags_defined |= 0x8d5;
    writes
}

fn record(target: u32, cpu: &CpuAbi, stack: [u32; 4]) -> Call {
    [
        target,
        cpu.eax,
        cpu.ecx,
        cpu.edx,
        cpu.ebx,
        cpu.esi,
        cpu.edi,
        cpu.ebp,
        cpu.esp,
        stack[0],
        stack[1],
        stack[2],
        stack[3],
        cpu.eflags_defined,
        cpu.eflags & cpu.eflags_defined,
    ]
}

fn put(ram: &mut FlatMemory, at: u32, value: u32) {
    assert!(ram.load(at, &value.to_le_bytes()));
}

fn byte(ram: &mut FlatMemory, at: u32, value: u8) {
    assert!(ram.load(at, &[value]));
}

fn half(ram: &mut FlatMemory, at: u32, value: u16) {
    assert!(ram.load(at, &value.to_le_bytes()));
}

fn one_in(rng: &mut Rng, n: u32) -> bool {
    rng.below(n) == 0
}

fn or_none(rng: &mut Rng, n: u32) -> u32 {
    let value = rng.below(n);
    if one_in(rng, 4) { u32::MAX } else { value }
}

fn pick(rng: &mut Rng, values: &[u32]) -> u32 {
    values[rng.below(values.len() as u32) as usize]
}

fn floats(ram: &mut FlatMemory, rng: &mut Rng, at: u32, count: u32) {
    for i in 0..count {
        let value = float(rng);
        put(ram, at + 4 * i, value);
    }
}

/// Globals, constants and the structures the ports share.
fn world(ram: &mut FlatMemory, rng: &mut Rng) {
    for page in PAGES {
        assert!(ram.load(page, &[0; PAGE as usize]));
    }
    for at in (ARENA_START..ARENA_END).step_by(4) {
        put(ram, at, rng.below(4));
    }
    for at in [
        0x45_dbc0, 0x45_dbd8, 0x45_dbdc, 0x45_dc1c, 0x45_dc20, 0x45_dc54, 0x45_dc70, 0x45_dc7c,
        0x45_dcfc, 0x45_dde8,
    ] {
        floats(ram, rng, at, 1);
    }
    for (at, value) in [
        (0x4e_3b44, TAG_ROWS),
        (0x4e_6380, GLOBAL_DATA),
        (0x51_ebe4, DRIVER_DATA),
        (0x4e_d288, SCRIPT),
        (0x51_0c54, TIMES),
        (0x51_ebd4, GESTALT_DATA),
        (0x4e_8c20, PLAYERS),
        (0x4e_0300, OBJECT_DATA),
        (0x4e_034c, SCENARIO),
        (0x4e_0348, STRUCTURE),
        (0x46_87a4, VEC),
        (0x46_87a8, VEC),
        (0x46_87b0, VEC2),
        (0x46_8788, rng.u32()),
        (GESTALT_DATA + 4, PLAYBACK),
        (GESTALT_DATA + 0x24, PERMUTATIONS),
        (GESTALT_DATA + 0x2c, SUBTITLES),
        (GESTALT_DATA + 0x54, if one_in(rng, 4) { 0 } else { LINES }),
        (OBJECT_DATA + 0x44, OBJECT_ROWS),
        (SCENARIO + 0xc0, 1),
        (SCENARIO + 0xc4, BSP),
        (BSP + 0x14, or_none(rng, 8)),
        (STRUCTURE + 0x60, WORDS),
        (STRUCTURE + 0x220, STRUCTURE + 0x240),
        (STRUCTURE + 0x24c, WORDS),
        (PARAMS + 0x34, ENV_LIST),
        (DRIVER_DATA + 0x2ab0, rng.u32()),
    ] {
        put(ram, at, value);
    }
    floats(ram, rng, VEC, 4);
    floats(ram, rng, VEC2, 4);
    floats(ram, rng, MATRIX, 12);
    floats(ram, rng, CLASS_INFO + 0x18, 1);
    put(ram, CLASS_INFO + 8, rng.u32());
    put(ram, UNIT + 0x108, rng.u32());
    for i in 0..8 {
        let data = SOUNDS + 0x40 * i;
        put(ram, TAG_ROWS + 16 * i + 8, data);
        put(ram, data, rng.u32());
        half(ram, data + 6, rng.below(4) as u16);
        half(ram, data + 8, rng.below(4) as u16);
        half(ram, data + 0xe, pick(rng, &[0xffff, 0, 1, 3]) as u16);
        put(ram, data + 0x10, rng.u32() >> rng.below(31));
    }
    for i in 0..4 {
        let playback = PLAYBACK + 0x38 * i;
        floats(ram, rng, playback, 1);
        byte(ram, playback + 0x28, pick(rng, &[0, 1, 2, 3, 8, 9]) as u8);
        floats(ram, rng, playback + 0x2c, 1);
        put(ram, LINES + 0x2c * i, pick(rng, &[0, 1, u32::MAX]));
        put(ram, OBJECT_ROWS + 12 * i + 8, UNIT + 0x300);
        byte(
            ram,
            OBJECT_ROWS + 12 * i + 3,
            pick(rng, &[0, 1, 2, 7, 7, 7]) as u8,
        );
        put(ram, PLAYERS + 0xc + 4 * i, or_none(rng, 4));
    }
    half(
        ram,
        UNIT + 0x300 + 0x1da,
        pick(rng, &[0xffff, 0, 1, 3]) as u16,
    );
    half(ram, NODE + 4, pick(rng, &[0xffff, 0, 1, 3]) as u16);
    byte(ram, NODE + 6, rng.below(3) as u8);
    // Listener records, `GLOBAL_DATA + 0x88 + 72 * i` for players -1 to 3.
    for i in 0..5 {
        let record = GLOBAL_DATA + 0x40 + 0x48 * i;
        floats(ram, rng, record + 8, 14);
        byte(ram, record + 6, u8::from(!one_in(rng, 4)));
    }
    half(ram, TIMES + 2, pick(rng, &[0, 30, 60, 0xffff]) as u16);
    put(ram, TIMES + 8, rng.below(2000));
    for i in 0..16 {
        let row = SCRIPT + 0x128 + 16 * i;
        put(ram, row, or_none(rng, 20));
        put(ram, row + 4, rng.below(2000));
        put(ram, row + 8, rng.u32());
        byte(ram, row + 0xe, u8::from(one_in(rng, 3)));
    }
    put(ram, SCRIPT + 0x20, rng.below(4000));
    put(ram, SCRIPT + 0x24, rng.below(4000));
}

/// The driver's caches, the listener parameters and the default environment,
/// often equal so that both sides of each comparison run.
fn listener(ram: &mut FlatMemory, rng: &mut Rng) {
    byte(ram, DRIVER_DATA, u8::from(!one_in(rng, 4)));
    let same = one_in(rng, 2);
    for at in (DRIVER_DATA + 0x2918..DRIVER_DATA + 0x2a10).step_by(4) {
        put(ram, at, 0);
    }
    for at in (PARAMS..PARAMS + 0x24)
        .step_by(4)
        .chain((ENVIRONMENT..ENVIRONMENT + 0xa0).step_by(4))
    {
        let value = if same { 0 } else { float(rng) };
        put(ram, at, value);
    }
    put(ram, PARAMS + 0x30, pick(rng, &[u32::MAX, 0, 1, 2, 3]));
    for i in 0..2 {
        let entry = ENV_LIST + 0x18 * i;
        put(ram, entry, ENVIRONMENT + 0x50 * i);
        for offset in [4, 8, 0xc, 0x10, 0x14] {
            let value = if same { 0 } else { float(rng) };
            put(ram, entry + offset, value);
        }
    }
}

/// Every eighth round each: unmask SSE exceptions, unmask x87 ones on a full
/// register stack, or send a pointer somewhere unmapped.
fn disturb(round: u32, cpu: &mut CpuAbi, rng: &mut Rng, ram: &mut FlatMemory) {
    let rounding = rng.below(4);
    cpu.mxcsr = 0x1f80 | rounding << 13;
    cpu.x87.control = 0x037f | (rounding as u16) << 10;
    cpu.x87.tag = 0xffff;
    match round % 8 {
        5 => cpu.mxcsr = rounding << 13,
        6 => {
            cpu.x87.control &= !0x3f;
            cpu.x87.tag = 0;
        }
        7 => {
            let mut moved = false;
            for register in [&mut cpu.eax, &mut cpu.ebx, &mut cpu.edi] {
                if matches!(*register, ARGUMENT | SOURCE | VEC | VEC2) && one_in(rng, 2) {
                    *register = WILD;
                    moved = true;
                }
            }
            if !moved {
                put(ram, pick(rng, &POINTERS), WILD + 4 * rng.below(0x100));
            }
        }
        _ => {}
    }
}

/// Registers and stack arguments for one port.
fn inputs(entry: u32, rng: &mut Rng, ram: &mut FlatMemory) -> (CpuAbi, [u32; 7]) {
    let mut cpu = CpuAbi::xbox_thread();
    cpu.eip = entry;
    cpu.esp = SP;
    [
        cpu.eax, cpu.ecx, cpu.edx, cpu.ebx, cpu.esi, cpu.edi, cpu.ebp,
    ] = [0; 7].map(|_| rng.below(4));
    let backward =
        matches!(entry, 0x22_0790) && one_in(rng, 4) || entry == 0x18_9fe0 && one_in(rng, 4);
    cpu.eflags = 2 | rng.u32() & 0x8d5 | u32::from(backward) << 10;
    cpu.eflags_defined = 0x8d5;
    for register in 0..8 {
        cpu.xmm[register][..4].copy_from_slice(&float(rng).to_le_bytes());
        cpu.xmm[register][9] = 0x5a;
    }
    let mut args = [0; 7].map(|_| rng.below(4));
    match entry {
        0x18_9400 => {
            cpu.ebx = VEC;
            args = [or_none(rng, 4), rng.below(8), float(rng), 0, 0, 0, 0];
        }
        0x18_97c0 => {
            (cpu.edi, cpu.ebx) = (VEC, VEC2);
            floats(ram, rng, ARGUMENT, 2);
            args = [
                or_none(rng, 4),
                or_none(rng, 4),
                rng.below(8),
                ARGUMENT,
                0,
                0,
                0,
            ];
        }
        0x18_9b20 => {
            cpu.edi = rng.below(8);
            args = [float(rng), float(rng), 0, 0, 0, 0, 0];
        }
        0x18_9cd0 => {
            let out = if one_in(rng, 2) { 0 } else { OUT };
            let seconds = if one_in(rng, 2) { 0 } else { OUT + 4 };
            args = [
                or_none(rng, 8),
                or_none(rng, 4),
                float(rng),
                rng.below(4),
                rng.below(4),
                rng.below(4),
                out,
            ];
            if args[6] == 0 {
                args[6] = seconds;
            }
        }
        0x18_9ee0 => args[0] = or_none(rng, 24),
        0x18_9fe0 => {
            cpu.eax = SOURCE;
            args[0] = or_none(rng, 8);
            // A backward copy lands the dword 20 bytes below the source on
            // the local holding the sound's pointer.
            if backward && !one_in(rng, 4) {
                put(ram, SOURCE - 20, SOUNDS + 0x40 * rng.below(8));
            }
            byte(ram, SOURCE + 3, rng.u32() as u8);
            for (offset, value) in [
                (0x20, rng.u32()),
                (0x44, or_none(rng, 4)),
                (0x48, or_none(rng, 4)),
                (0x4c, rng.below(3)),
                (0x50, if one_in(rng, 2) { 0 } else { MARKER }),
                (0x54, if one_in(rng, 3) { 0 } else { PAIR }),
            ] {
                put(ram, SOURCE + offset, value);
            }
            byte(ram, PAIR, pick(rng, &[0, 1, 0xff]) as u8);
            byte(ram, PAIR + 1, pick(rng, &[0, 1, 0xff]) as u8);
        }
        0x18_c250 => args = [or_none(rng, 4), rng.below(8), rng.below(4), OUT, 0, 0, 0],
        0x18_c3b0 => {
            byte(ram, ARGUMENT, pick(rng, &[0, 1, 0xfe, 0xff]) as u8);
            floats(ram, rng, ARGUMENT + 4, 6);
            args = [rng.below(4), rng.below(8), ARGUMENT, OUT, 0, 0, 0];
        }
        0x18_c720 => {
            cpu.edi = rng.below(8);
            args[3] = float(rng);
        }
        0x22_0790 => {
            listener(ram, rng);
            args[0] = PARAMS;
        }
        0x22_0fd0 => {
            cpu.eax = ARGUMENT;
            floats(ram, rng, ARGUMENT, 6);
            half(ram, DRIVER_DATA + 6, pick(rng, &[0xffff, 0, 1, 3]) as u16);
        }
        _ => {}
    }
    (cpu, args)
}

/// The oracle's RAM with the guest's mapping: the flat image would answer
/// the stray low addresses and code writes that fault natively.
struct Mapped<'a> {
    ram: &'a mut FlatMemory,
    regions: &'a [(u32, u32)],
}

impl Mapped<'_> {
    fn within(&self, addr: u32, len: usize) -> bool {
        self.regions.iter().any(|&(start, size)| {
            addr >= start && u64::from(addr) + len as u64 <= u64::from(start) + u64::from(size)
        })
    }
}

impl Memory for Mapped<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        let code = addr >= 0x1_0000 && u64::from(addr) + buf.len() as u64 <= u64::from(CODE_END);
        if code || self.within(addr, buf.len()) {
            self.ram.read(addr, buf)
        } else {
            Err(MemFault { addr, write: false })
        }
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        if self.within(addr, data.len()) {
            self.ram.write(addr, data)
        } else {
            Err(MemFault { addr, write: true })
        }
    }
}

#[test]
fn the_ports_are_ordered_apart_and_name_their_resumes() {
    for pair in PORTS.windows(2) {
        assert!(
            pair[0].entry + pair[0].len as u32 <= pair[1].entry,
            "{:#x}",
            pair[1].entry
        );
    }
    for port in PORTS {
        let body = port.entry..port.entry + port.len as u32;
        assert!(
            port.resumes.iter().all(|pc| body.contains(pc)),
            "{:#x}",
            port.entry
        );
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_sound_update_method_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut ram = image.fixture_ram(ARENA_START..ARENA_END);
    let pristine = ram.bytes.clone();
    let regions: Vec<_> = PAGES
        .into_iter()
        .map(|page| (page, PAGE))
        .chain([(ARENA_START, ARENA_END - ARENA_START)])
        .collect();
    let mut rng = Rng(0x18_9400);
    let (mut memory_faults, mut x87_faults, mut simd_faults) = (0, 0, 0);
    for port in PORTS {
        let entry = port.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        assert_eq!(
            fnv32(image.xbe.bytes_at(entry, port.len).unwrap()),
            port.hash,
            "{entry:#x}"
        );

        let mut mem = Guest::new();
        mem.map_zeroed(0x1_0000, CODE_END - 0x1_0000, Permissions::RW)
            .unwrap();
        mem.write_bytes(0x1_0000, &pristine[0x1_0000..CODE_END as usize], 1)
            .unwrap();
        mem.protect_range(0x1_0000, CODE_END - 0x1_0000, Permissions::RX)
            .unwrap();
        for &(start, len) in &regions {
            mem.map_zeroed(start, len, Permissions::RW).unwrap();
        }
        let root = Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        };
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &[root]).unwrap();
        let stubbed: BTreeSet<u32> = port.calls.iter().copied().collect();
        let seed = Arc::new(AtomicU32::new(0));
        let calls = Arc::new(Mutex::new(Vec::<Call>::new()));
        for &target in &stubbed {
            let (seed, calls) = (seed.clone(), calls.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                let mut mem = ctx.memory();
                let mut stack = [0; 4];
                for (i, value) in (1..).zip(&mut stack) {
                    *value = mem.u32(cpu.esp + 4 * i)?;
                }
                let mut calls = calls.lock().unwrap();
                let index = calls.len();
                calls.push(record(target, cpu, stack));
                for (at, value) in answer(target, seed.load(Ordering::Relaxed), index, stack, cpu) {
                    mem.set_u8(at, value)?;
                }
                mem.ret(cpu, popped(target))
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut resumed = BTreeSet::new();

        for round in 0..ROUNDS * 16 {
            if round >= ROUNDS && port.resumes.iter().all(|pc| resumed.contains(pc)) {
                break;
            }
            let tag = format!("{entry:#x} round {round}");
            ram.bytes.copy_from_slice(&pristine);
            world(&mut ram, &mut rng);
            let (mut cpu, args) = inputs(entry, &mut rng, &mut ram);
            disturb(round, &mut cpu, &mut rng, &mut ram);
            put(&mut ram, SP, HARNESS_EXIT);
            for (i, &value) in (1..).zip(&args) {
                put(&mut ram, SP + 4 * i, value);
            }
            for &(start, len) in &regions {
                let bytes = &ram.bytes[start as usize..(start + len) as usize];
                rt.memory().write_bytes(start, bytes, 1).unwrap();
            }
            seed.store(round, Ordering::Relaxed);
            calls.lock().unwrap().clear();

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_calls = Vec::new();
            let mut left = None;
            // Where the body sent control outside the image's code.
            let mut wild = None;
            let mut steps = 0;
            let mut state = loop {
                steps += 1;
                assert!(steps < 200_000, "{tag}: the body does not finish");
                let mut mapped = Mapped {
                    ram: &mut ram,
                    regions: &regions,
                };
                let step = lifted::code::step(&mut code, &mut oracle, &mut mapped);
                let mut at = lifted::cpu::from_interp(&oracle);
                let target = match step {
                    Ok(flow) => flow.target(),
                    Err(StepError::Exit(exit)) => {
                        left = Some(exit);
                        break at;
                    }
                    Err(StepError::NoCode(target)) => {
                        wild = Some(target);
                        break at;
                    }
                    Err(error) => panic!("{tag}: {error:?}"),
                };
                if target == HARNESS_EXIT {
                    break at;
                }
                if !stubbed.contains(&target) {
                    continue;
                }
                let stack = [1, 2, 3, 4].map(|i| ram.read_u32(at.esp + 4 * i).unwrap());
                let index = expected_calls.len();
                expected_calls.push(record(target, &at, stack));
                for (address, value) in answer(target, round, index, stack, &mut at) {
                    byte(&mut ram, address, value);
                }
                at.eip = ram.read_u32(at.esp).unwrap();
                at.esp += 4 + popped(target);
                if at.eip == HARNESS_EXIT {
                    break at;
                }
                resumed.insert(at.eip);
                oracle = lifted::cpu::to_interp(&at);
            };

            let result = Runner {
                max_transfers: 10_000,
            }
            .run(&mut cpu, &mut ctx, entry);
            let event = ctx.event(result.event_id);
            let same = match &left {
                None if wild.is_some() => matches!(
                    &event,
                    Some(Event::UnsupportedTarget { target, .. }) if Some(*target) == wild
                ),
                None => matches!(event, Some(Event::HarnessExit)),
                Some(Left::Memory { fault, .. }) => {
                    memory_faults += 1;
                    // A memory fault does not publish EIP.
                    state.eip = cpu.eip;
                    matches!(&event, Some(Event::MemoryFault { fault: got, .. }) if got.addr == fault.addr)
                }
                Some(Left::Fault {
                    pc,
                    fault: ir::Fault::FpError,
                    ..
                }) => {
                    x87_faults += 1;
                    matches!(&event, Some(Event::GuestException {
                        pc: at,
                        exception: GuestException::FpError { status },
                        ..
                    }) if at == pc && *status == state.x87.status)
                }
                Some(Left::Fault {
                    pc,
                    fault: ir::Fault::SimdException,
                    ..
                }) => {
                    simd_faults += 1;
                    matches!(&event, Some(Event::GuestException {
                        pc: at,
                        exception: GuestException::SimdException,
                        ..
                    }) if at == pc)
                }
                Some(Left::Stop { pc, .. }) => matches!(
                    &event,
                    Some(Event::GeneratedStop { pc: at, reason: StopReason::Unmodelled, .. }) if at == pc
                ),
                Some(_) => false,
            };
            assert!(same, "{tag}: {left:?}, {event:?}");
            assert_eq!(*calls.lock().unwrap(), expected_calls, "{tag}");
            assert_eq!(
                [
                    cpu.eax, cpu.ecx, cpu.edx, cpu.ebx, cpu.esp, cpu.ebp, cpu.esi, cpu.edi
                ],
                [
                    state.eax, state.ecx, state.edx, state.ebx, state.esp, state.ebp, state.esi,
                    state.edi
                ],
                "{tag}"
            );
            assert_eq!(cpu.eflags & 0x400, state.eflags & 0x400, "{tag}");
            assert_eq!(cpu.eflags_defined, state.eflags_defined, "{tag}");
            let defined = cpu.eflags_defined;
            assert_eq!(cpu.eflags & defined, state.eflags & defined, "{tag}");
            assert_eq!(cpu.xmm, state.xmm, "{tag}");
            assert_eq!(cpu.x87, state.x87, "{tag}");
            assert_eq!(cpu.mxcsr, state.mxcsr, "{tag}");
            for &(start, len) in &regions {
                let want = &ram.bytes[start as usize..(start + len) as usize];
                crate::callback_abi::assert_memory(&rt.memory(), start, want, &tag);
            }
        }
        // A body whose only calls are tail jumps resumes nowhere.
        let want: BTreeSet<_> = port.resumes.iter().copied().collect();
        assert_eq!(resumed, want, "{entry:#x} resume coverage");
    }
    assert!(
        memory_faults > 0 && x87_faults > 0 && simd_faults > 0,
        "{memory_faults} {x87_faults} {simd_faults}"
    );
}

#[test]
fn sound_pending_x87_precedes_unmapped_operand() {
    let pc = 0x18_9572;
    let mut m = Guest::new();
    m.map_zeroed(pc & !0xfff, PAGE, Permissions::RW).unwrap();
    // FLD dword [esp+16] in the unattached impulse path.
    m.write(pc, [0xd9, 0x44, 0x24, 0x10]).unwrap();
    let mut c = CpuAbi {
        esp: WILD,
        ..CpuAbi::default()
    };
    c.x87.control = 0x037e;
    c.x87.status = 0x8081;
    c.x87.instruction_pointer = 0x1234;
    c.x87.data_pointer = 0x5678;
    let before = c;
    let result = fx::fpu(&mut c, &mut m, pc);
    assert!(matches!(
        result,
        Err(Trap::Event {
            pc: 0x18_9572,
            code: ShimEvent::FP_ERROR,
            arg: 0x8081,
        })
    ));
    assert_eq!(c, before);
    c.x87.status = 0;
    assert!(matches!(
        fx::fpu(&mut c, &mut m, pc),
        Err(Trap::Memory(fault)) if fault.addr == WILD + 16
    ));
}
