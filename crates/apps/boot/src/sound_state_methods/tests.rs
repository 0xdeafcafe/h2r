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
const PAGES: [u32; 15] = [
    0x43_f000, 0x44_5000, 0x44_a000, 0x45_d000, 0x45_e000, 0x46_8000, 0x47_0000, 0x47_f000,
    0x4e_0000, 0x4e_2000, 0x4e_3000, 0x4e_6000, 0x4e_d000, 0x50_2000, 0x51_0000,
];
const HIGH_PAGE: u32 = 0x51_e000;
const ARENA_START: u32 = 0x60_0000;
const ARENA_END: u32 = 0x62_0000;
const OBJECT: u32 = 0x60_0100;
const VTABLE: u32 = 0x60_0140;
const TAG_ROWS: u32 = 0x60_0200;
const SOUNDS: u32 = 0x60_0300;
const GESTALT_DATA: u32 = 0x60_0500;
const PITCHES: u32 = 0x60_0600;
const G: u32 = 0x60_0700;
const TIMES: u32 = 0x60_0780;
const UNITS: u32 = 0x60_0800;
const UNIT_ROWS: u32 = 0x60_0880;
const UNIT: u32 = 0x60_0900;
const SESSION: u32 = 0x60_0c00;
const SCENARIO: u32 = 0x60_0e00;
const BSP: u32 = 0x60_0f00;
const MISC: u32 = 0x60_1000;
const NAMES: u32 = 0x60_1100;
const CACHE_DATA: u32 = 0x60_1200;
const BLOCKS: u32 = 0x60_1300;
const RECORDS: u32 = 0x60_1400;
const PAGE_DATA: u32 = 0x60_1500;
const PAGE_TABLE: u32 = 0x60_1580;
const PAGE_ROWS: u32 = 0x60_1600;
const BITMAP: u32 = 0x60_1700;
const LIST: u32 = 0x60_1800;
const ARGUMENT: u32 = 0x60_1900;
const MIX: u32 = 0x60_1a00;
const CLASS_DATA: u32 = 0x60_1c00;
const SCRIPT: u32 = 0x60_2400;
const MANAGER_DATA: u32 = 0x60_2c00;
const DRIVER_DATA: u32 = 0x60_3000;
const HEAP: u32 = 0x60_8000;
const PLAYED: u32 = 0x60_a000;
const SP: u32 = 0x61_f000;
/// Unmapped on both sides.
const WILD: u32 = 0xf000_0000;
/// The words the ports follow as pointers.
const POINTERS: [u32; 24] = [
    TAGS,
    MANAGER,
    DRIVER,
    CACHE,
    CACHE_PAGES,
    GAME_SOUND,
    SCRIPT_SOUND,
    TIME,
    CLASSES,
    0x46_8758,
    0x4e_0300,
    0x4e_034c,
    0x4e_6948,
    0x51_e9ec,
    0x51_ebd4,
    OBJECT,
    VTABLE,
    GESTALT_DATA + 0x24,
    CACHE_DATA + 0x30,
    CACHE_DATA + 0x44,
    CACHE_DATA + 0x48,
    PAGE_DATA + 0x64,
    PAGE_TABLE + 0x44,
    UNITS + 0x44,
];
const ROUNDS: u32 = 512;

/// The virtual methods, by their slot.
const ALLOCATE: u32 = 0x3_0010;
const RELEASE: u32 = 0x3_0020;
const STATUS_OF: u32 = 0x3_0030;
const STOP: u32 = 0x3_0040;
const FLUSH: u32 = 0x3_0050;
const INDIRECT: [u32; 5] = [ALLOCATE, RELEASE, STATUS_OF, STOP, FLUSH];

type Call = [u32; 16];

/// The bytes each callee pops.
fn popped(target: u32) -> u32 {
    match target {
        0x13_d170 => 0x24,
        0x21_3760 => 0x18,
        STATUS_OF => 8,
        0x2d_63fa | 0x21_8c60 | 0x21_9430 => 8,
        0x16_b5f0 | 0x13_d370 | 0x2d_15da | 0x12_aff0 | 0x21_8ca0 => 0xc,
        ALLOCATE | RELEASE | STOP | 0x2d_62c4 | 0x21_8a10 | 0x37_9f45 | 0x37_9f2a | 0x18_bb80
        | 0x0b_adc0 | 0x18_a2f0 | 0x16_3ba0 | 0x21_89a0 | 0x21_89e0 => 4,
        _ => 0,
    }
}

/// Values that reach every side of the float compares.
const FLOATS: [f32; 12] = [
    0.0,
    -0.0,
    1.0,
    -1.0,
    0.5,
    30.0,
    0.001,
    -64.0,
    2.5,
    1.0e20,
    f32::INFINITY,
    f32::NAN,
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

/// `fld1` or `fldz`, for the callee that returns in ST0.
fn push_x87(cpu: &mut CpuAbi, one: bool) {
    let bytes = [0xd9, if one { 0xe8 } else { 0xee }];
    let ins = Decoder::with_ip(32, &bytes, 0, DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(cpu);
    assert!(recomp::x87::exec(&mut interp, &mut NoMemory, &ins).is_ok());
    cpu.x87 = lifted::cpu::from_interp(&interp).x87;
}

/// What a callee leaves: its answer, garbage in the volatile registers and
/// flags, and the bytes it writes. The bit base and the block reader keep
/// `EDX`, as their callers read it afterwards.
fn answer(target: u32, seed: u32, index: usize, cpu: &mut CpuAbi) -> Vec<(u32, u8)> {
    let mut rng = Rng(u64::from(seed) << 32 | (index as u64) << 24 | u64::from(target));
    let noise = rng.u32();
    let some = rng.below(4) != 0;
    let esi = cpu.esi;
    let ecx = cpu.ecx;
    let mut writes = Vec::new();
    let handle = rng.below(4) << 16 | rng.below(8);
    cpu.eax = match target {
        // The first of the cache's two allocations may fail.
        ALLOCATE => {
            if index == 0 && !some {
                0
            } else {
                HEAP + 0x800 * (index as u32 % 2)
            }
        }
        0x0b_adc0 => u32::from(some) * MISC,
        0x32_17c0 => u32::from(some),
        0x21_9430 => {
            if some {
                rng.below(0x40)
            } else {
                u32::MAX
            }
        }
        0x13_e3c0 => rng.below(40),
        0x13_d370 => {
            if some {
                handle
            } else {
                u32::MAX
            }
        }
        0x33_14b0 => {
            if rng.below(2) == 0 {
                rng.below(2000)
            } else {
                noise
            }
        }
        _ => noise,
    };
    match target {
        0x12_aff0 | 0x21_8c60 | 0x20_b3c0 => {
            cpu.xmm[0][..4].copy_from_slice(&float(&mut rng).to_le_bytes())
        }
        0x21_8ca0 => push_x87(cpu, some),
        // The sleep ends with the block loaded, sometimes.
        0x2d_2084 => writes.push((esi.wrapping_add(2), rng.below(2) as u8)),
        // Stopping a channel may leave it looking like it still plays.
        0x2a_e8e0 => writes.push((ecx.wrapping_add(1), rng.below(2) as u8)),
        _ => {}
    }
    cpu.ecx = noise.rotate_left(7);
    if !matches!(target, 0x13_e3c0 | 0x16_b910) {
        cpu.edx = noise.rotate_left(19);
    }
    cpu.eflags = (cpu.eflags & !0x8d5) | (noise & 0x8d5);
    cpu.eflags_defined |= 0x8d5;
    writes
}

fn record(target: u32, cpu: &CpuAbi, stack: [u32; 5]) -> Call {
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
        stack[4],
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

fn or_none(rng: &mut Rng, value: u32) -> u32 {
    if one_in(rng, 4) { u32::MAX } else { value }
}

fn pick(rng: &mut Rng, values: &[u32]) -> u32 {
    values[rng.below(values.len() as u32) as usize]
}

/// Globals, constants and the structures the families share.
fn world(ram: &mut FlatMemory, rng: &mut Rng) {
    for page in PAGES.into_iter().chain([HIGH_PAGE]) {
        assert!(ram.load(page, &[0; PAGE as usize]));
    }
    for at in (ARENA_START..ARENA_END).step_by(4) {
        put(ram, at, rng.below(4));
    }
    for at in [
        ONE,
        TICKS_PER_SECOND,
        MILLISECONDS,
        0x43_f17c,
        0x44_5890,
        0x44_a0b4,
        0x44_ae90,
        0x45_dbcc,
        0x45_dbdc,
        0x45_dc6c,
        0x45_ddf0,
        0x45_de28,
        0x45_de2c,
        0x45_df30,
        0x45_e008,
    ] {
        let value = float(rng);
        put(ram, at, value);
    }
    for (at, value) in [
        (TAGS, TAG_ROWS),
        (0x51_ebd4, GESTALT_DATA),
        (GESTALT_DATA + 0x24, PITCHES),
        (GAME_SOUND, G),
        (SCRIPT_SOUND, SCRIPT),
        (TIME, TIMES),
        (0x4e_0300, UNITS),
        (UNITS + 0x44, UNIT_ROWS),
        (0x4e_034c, SCENARIO),
        (0x4e_035c, rng.u32()),
        (0x4e_28ec, if one_in(rng, 2) { 0 } else { LIST }),
        (LIST + 0x3c, if one_in(rng, 2) { 0 } else { LIST + 0x80 }),
        (LIST + 0x80 + 0x3c, 0),
        (0x4e_6948, SESSION),
        (SESSION + 8, rng.below(4)),
        (MANAGER, MANAGER_DATA),
        (DRIVER, DRIVER_DATA),
        (CACHE, CACHE_DATA),
        (CACHE_MEMORY, rng.u32()),
        (CACHE_PAGES, PAGE_DATA),
        (0x46_8758, OBJECT),
        (OBJECT, VTABLE),
        (VTABLE, ALLOCATE),
        (VTABLE + 4, RELEASE),
        (VTABLE + 0xc, STATUS_OF),
        (VTABLE + 0x18, STOP),
        (VTABLE + 0x1c, FLUSH),
        (CACHE_DATA + 0x24, 0x10),
        (CACHE_DATA + 0x30, if one_in(rng, 3) { 0 } else { OBJECT }),
        (CACHE_DATA + 0x38, rng.below(8)),
        (CACHE_DATA + 0x44, BLOCKS),
        (CACHE_DATA + 0x48, BITMAP),
        (PAGE_DATA + 0x34, rng.below(12)),
        (PAGE_DATA + 0x38, rng.u32()),
        (PAGE_DATA + 0x64, PAGE_TABLE),
        (PAGE_DATA + 0x6c, OBJECT),
        (PAGE_TABLE + 0x44, PAGE_ROWS),
        (BITMAP, rng.u32() & 0xff),
        (CLASSES, CLASS_DATA),
        (0x51_e9ec, PLAYED),
        (ARENA, HEAP),
        (ARENA_SIZE, 4 * rng.below(0x80)),
        (ARENA_CHECKSUM, rng.u32()),
    ] {
        put(ram, at, value);
    }
    byte(ram, G + 0x29, u8::from(!one_in(rng, 4)));
    byte(ram, SESSION + 0x134, rng.below(2) as u8);
    for i in 0..4 {
        let data = SOUNDS + 0x40 * i;
        put(ram, TAG_ROWS + 16 * i + 8, data);
        half(ram, data + 8, rng.below(4) as u16);
        byte(ram, data + 0xa, if one_in(rng, 4) { 2 } else { 1 });
        put(ram, data + 0x10, rng.u32() >> rng.below(31));
        put(ram, UNIT_ROWS + 12 * i + 8, UNIT + 0x10 * i);
        let aperture = float(rng);
        put(ram, UNIT + 0x10 * i + 0x208, aperture);
        half(
            ram,
            PITCHES + 12 * i + 0xa,
            pick(rng, &[0xffff, 0, 1, 5, 17, 40]) as u16,
        );
    }
    half(ram, TIMES + 2, pick(rng, &[0, 30, 60, 0xffff]) as u16);
    let seconds = float(rng);
    put(ram, TIMES + 4, seconds);
    put(ram, TIMES + 8, rng.below(2000));
    for i in 0..16 {
        let row = SCRIPT + 0x128 + 16 * i;
        put(ram, row, rng.below(20));
        put(ram, row + 4, rng.below(2000));
        put(ram, row + 0xc, rng.u32());
    }
    for i in 0..8 {
        let (block, record) = (BLOCKS + 16 * i, RECORDS + 16 * i);
        for offset in [2, 4, 5] {
            byte(ram, block + offset, u8::from(one_in(rng, 3)));
        }
        byte(ram, block + 3, rng.below(2) as u8);
        byte(
            ram,
            block + 5,
            pick(rng, &[0, 0, 0, 1, 0x7f, 0xfe, 0xff]) as u8,
        );
        put(ram, block + 0xc, record);
        put(ram, record + 4, rng.u32() >> rng.below(31));
        let index = rng.below(8);
        put(ram, record + 8, or_none(rng, index));
        put(ram, PAGE_ROWS + 24 * i + 8, rng.u32() >> 12);
    }
    for i in 0..54 {
        let name = NAMES + 4 * i;
        byte(ram, name, if one_in(rng, 3) { 0 } else { b'a' });
        put(ram, CLASS_NAMES + 4 * i, name);
    }
}

/// The driver's voices and streams; `disposing` lets their interfaces be absent.
fn driver(ram: &mut FlatMemory, rng: &mut Rng, disposing: bool) {
    half(
        ram,
        DRIVER_DATA + 4,
        pick(rng, &[0xffff, 0, 1, 2, 3]) as u16,
    );
    half(
        ram,
        DRIVER_DATA + 6,
        pick(rng, &[0xffff, 0, 1, 2, 3]) as u16,
    );
    put(
        ram,
        DRIVER_DATA + 0x2ab0,
        if one_in(rng, 3) { 0 } else { OBJECT },
    );
    for i in 0..4 {
        let voice = DRIVER_DATA + 0xc + 0x34 * i;
        for offset in [1, 2, 3] {
            byte(ram, voice + offset, rng.u32() as u8);
        }
        put(
            ram,
            voice + 0x24,
            if disposing && one_in(rng, 3) {
                0
            } else {
                OBJECT
            },
        );
        put(ram, voice + 0x30, OBJECT);
        let stream = DRIVER_DATA + 0x1a18 + 0x3c * i;
        for offset in [0x34, 0x38] {
            put(
                ram,
                stream + offset,
                if one_in(rng, 3) { 0 } else { OBJECT },
            );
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
        4 => cpu.mxcsr |= 0x40, // DAZ
        5 => cpu.mxcsr = rounding << 13,
        6 => {
            cpu.x87.control &= !0x3f;
            cpu.x87.tag = 0;
        }
        7 => {
            let registers = [&mut cpu.eax, &mut cpu.ebx, &mut cpu.edx, &mut cpu.esi];
            let mut moved = false;
            for register in registers {
                if matches!(*register, ARGUMENT | MIX) {
                    *register = WILD;
                    moved = true;
                }
            }
            if !moved || rng.below(2) == 0 {
                put(ram, pick(rng, &POINTERS), WILD + 4 * rng.below(0x100));
            }
        }
        _ => {}
    }
}

/// Registers and stack arguments for one port.
fn inputs(entry: u32, rng: &mut Rng, ram: &mut FlatMemory) -> (CpuAbi, [u32; 3]) {
    let strings = matches!(
        entry,
        0x18_8870 | 0x18_8980 | 0x21_86b0 | 0x21_f6d0 | 0x22_1850
    );
    let backward = strings && one_in(rng, 2);
    let mut cpu = CpuAbi::xbox_thread();
    cpu.eip = entry;
    cpu.esp = SP;
    [
        cpu.eax, cpu.ecx, cpu.edx, cpu.ebx, cpu.esi, cpu.edi, cpu.ebp,
    ] = [0; 7].map(|_| rng.below(4));
    cpu.eflags = 2 | rng.u32() & 0x8d5 | u32::from(backward) << 10;
    cpu.eflags_defined = 0x8d5;
    for register in 0..3 {
        cpu.xmm[register][..4].copy_from_slice(&float(rng).to_le_bytes());
        cpu.xmm[register][9] = 0x5a;
    }
    let mut args = [rng.below(4), rng.below(4), rng.below(4)];
    let tag = rng.below(4);
    let tag = or_none(rng, tag);
    let handle = rng.below(4) << 16 | rng.below(8);
    match entry {
        0x12_5690 => {
            put(ram, SCENARIO + 0xc0, 1);
            put(ram, SCENARIO + 0xc4, BSP);
            put(ram, BSP + 0x20, rng.below(4));
        }
        0x12_aff0 => args = [float(rng), float(rng), float(rng)],
        0x18_8870 => {
            if one_in(rng, 4) {
                put(ram, GAME_SOUND, 0);
            }
        }
        0x18_8980 => {
            if one_in(rng, 4) {
                put(ram, SCRIPT_SOUND, 0);
            }
        }
        0x18_8dd0 => {
            cpu.eax = ARGUMENT;
            for i in 0..3 {
                let value = float(rng);
                put(ram, ARGUMENT + 4 * i, value);
            }
        }
        0x18_a1c0 => cpu.eax = rng.below(4),
        0x18_a240 => {
            let key = rng.below(24);
            cpu.eax = or_none(rng, key);
        }
        0x18_a2f0 => {
            let key = rng.below(24);
            cpu.edi = or_none(rng, key);
            args[0] = rng.u32() >> rng.below(31);
        }
        0x20_b3c0 => {
            cpu.eax = tag;
            cpu.edx = ARGUMENT;
            for i in 0..2 {
                byte(ram, ARGUMENT + i, pick(rng, &[0, 1, 0x80, 0xff]) as u8);
            }
            put(ram, SESSION + 8, rng.below(2) + 1);
        }
        0x20_b450 => cpu.eax = tag,
        0x21_85d0 => {
            let slot = rng.below(4);
            put(ram, 0x4e_6420, slot);
            let limit = pick(rng, &[0x30_0000, 0x50_0000, 0x10_0000, 0x8000_0000]);
            put(ram, 0x4e_6440 + 4 * slot, limit);
            let floor = pick(rng, &[0, 0x40_0000, 0x8000_0000]);
            put(ram, 0x4e_642c + 4 * slot, floor);
        }
        0x21_8850 => {
            let block = or_none(rng, handle);
            put(ram, ARGUMENT + 8, block);
            let sound = rng.below(8);
            args = [or_none(rng, sound), ARGUMENT, rng.below(8)];
        }
        0x21_8950 => {
            cpu.edx = ARGUMENT;
            put(ram, ARGUMENT + 8, handle);
        }
        0x21_89a0 | 0x21_89e0 => args[0] = handle,
        0x21_8a10 => {
            cpu.ebx = ARGUMENT;
            put(
                ram,
                ARGUMENT + 4,
                pick(rng, &[0, 0x200, 0x201, 0xc000_0001, 0x1234_5678]),
            );
        }
        0x21_e230 => {
            cpu.esi = MIX;
            put(ram, MIX + 0x40, rng.below(6));
        }
        0x21_eae0 => driver(ram, rng, true),
        0x21_f290 => driver(ram, rng, false),
        0x21_f6d0 => {
            (cpu.edx, cpu.ecx) = (ARGUMENT, ARGUMENT + 8);
            args[0] = ARGUMENT + 0x10;
            for i in 0..16 {
                put(ram, ARGUMENT + 4 * i, rng.u32());
            }
        }
        0x22_1980 => args = [NAMES, float(rng), float(rng)],
        0x22_1a20 => args[0] = NAMES,
        _ => {}
    }
    (cpu, args)
}

#[test]
fn pending_x87_error_precedes_an_unmapped_operand() {
    let mut c = CpuAbi::default();
    c.x87.control = 0x037e;
    c.x87.status = 0x8081;
    let before = c;
    assert!(matches!(
        linear_between(&mut c, &mut Guest::new(), 0x12_aff0),
        Err(Trap::Event {
            pc: 0x12_aff0,
            code: ShimEvent::FP_ERROR,
            arg: 0x8081
        })
    ));
    assert_eq!(c, before);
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
fn every_sound_state_method_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut ram = image.fixture_ram(ARENA_START..ARENA_END);
    let pristine = ram.bytes.clone();
    let regions: Vec<_> = PAGES
        .into_iter()
        .chain([HIGH_PAGE])
        .map(|page| (page, PAGE))
        .chain([(ARENA_START, ARENA_END - ARENA_START)])
        .collect();
    let mut rng = Rng(0x12_5690);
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
        let stubbed: BTreeSet<u32> = port.calls.iter().copied().chain(INDIRECT).collect();
        let seed = Arc::new(AtomicU32::new(0));
        let calls = Arc::new(Mutex::new(Vec::<Call>::new()));
        for &target in &stubbed {
            let (seed, calls) = (seed.clone(), calls.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                let mut mem = ctx.memory();
                let mut stack = [0; 5];
                for (i, value) in (0..).zip(&mut stack) {
                    *value = mem.u32(cpu.esp + 4 * i)?;
                }
                let mut calls = calls.lock().unwrap();
                let index = calls.len();
                calls.push(record(target, cpu, stack));
                for (at, value) in answer(target, seed.load(Ordering::Relaxed), index, cpu) {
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
                let stack = [0, 1, 2, 3, 4].map(|i| ram.read_u32(at.esp + 4 * i).unwrap());
                let index = expected_calls.len();
                expected_calls.push(record(target, &at, stack));
                for (address, value) in answer(target, round, index, &mut at) {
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
                    matches!(&event, Some(Event::MemoryFault { fault: got, .. })
                        if got.addr == fault.addr && (got.access == runtime::guest::Access::Write) == fault.write)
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
