//! The four lifecycle drivers `0x137ca0`, `0x137d00`, `0x137d40` and
//! `0x137da0` (`engine::lifecycle`) against the lifted original
//! (docs/rewrites/engine/world-teardown.md, "Comparison strategy", lane L1).
//!
//! The lifted driver runs over the image's own table at `0x440dd8`; every
//! callback it reaches (the table's, `0x137dd0`, `_controlfp`) is a stub
//! that logs the call and the game globals' bytes at that moment and
//! answers. [`Walk`] runs beside it over a copy of the same memory, its
//! callbacks answered the same way. The logs must be equal (the callout
//! order, the arguments, the globals between calls), and memory must be
//! equal outside the dead stack after the return, with `esp` and the
//! callee-saved registers where retail leaves them.
//!
//! - `lifecycle_table_matches_the_image`: `TABLE`'s four slots per row are
//!   the image's words (null or the no-op is `Slot::None`).
//! - `lifecycle_drivers_match_lifted`: the four drivers, seeded globals.
//!
//! Needs the user's XBE (`H2_XBE`, or `disc/default.xbe`); skips without it.
//!
//! ```sh
//! H2_XBE=/abs/path/default.xbe cargo xtask test -p engine --features differential \
//!     --test it lifecycle_differential::
//! ```
#![cfg(feature = "differential")]

use engine::lifecycle::{self, Column, Slot, Walk, Next, TABLE};
use ir::interp::{Cpu, FlatMemory};
use lifted::Code;
use lifted::image::{Image, Rng};

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;
/// The game globals' block, past the image's data, and the bytes of it a
/// driver can touch (`+0x11b8` and its `0x40`, with room).
const BLOCK: u32 = 0x0070_0000;
const BLOCK_BYTES: u32 = 0x1300;

fn word(m: &mut FlatMemory, a: u32, v: u32) {
    assert!(m.load(a, &v.to_le_bytes()));
}

fn read(bytes: &[u8], a: u32) -> u32 {
    u32::from_le_bytes(bytes[a as usize..a as usize + 4].try_into().unwrap())
}

fn ram() -> Option<(&'static Image, FlatMemory)> {
    let image = Image::get()?;
    let mut ram = image.ram.clone();
    ram.bytes.truncate(RAM);
    ram.bytes.resize(RAM, 0);
    Some((image, ram))
}

/// What a stub saw: the target, its stack arguments and the globals' block
/// at that moment.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Logged {
    target: u32,
    args: Vec<u32>,
    globals: Vec<u8>,
}

fn logged(target: u32, args: &[u32], bytes: &[u8]) -> Logged {
    let at = BLOCK as usize;
    Logged { target, args: args.to_vec(), globals: bytes[at..at + BLOCK_BYTES as usize].to_vec() }
}

/// `(target, stack arguments, bytes the callee pops)` of everything a
/// driver calls.
fn stubs() -> Vec<(u32, usize, u32)> {
    let mut out: Vec<(u32, usize, u32)> = lifecycle::guest_calls().into_iter().map(|t| (t, 0, 0)).collect();
    for stub in &mut out {
        match stub.0 {
            lifecycle::COPY_OPTIONS => (stub.1, stub.2) = (1, 4),
            // cdecl: the caller pops.
            lifecycle::CONTROLFP => (stub.1, stub.2) = (2, 0),
            _ => {}
        }
    }
    out.push((lifecycle::NO_OP, 0, 0));
    out
}

/// Seeded globals: the block random, its pointer, and the loaded BSP word.
fn seed(r: &mut Rng, mem: &mut FlatMemory) {
    for i in 0..BLOCK_BYTES {
        assert!(mem.load(BLOCK + i, &[r.below(256) as u8]));
    }
    word(mem, lifecycle::GLOBALS, BLOCK);
    let bsp = r.below(0x1_0000);
    assert!(mem.load(lifecycle::LOADED_BSP, &(bsp as u16).to_le_bytes()));
}

fn entry(column: Column) -> u32 {
    match column {
        Column::NewMap => lifecycle::NEW_MAP,
        Column::DisposeMap => lifecycle::DISPOSE_MAP,
        Column::ActivateBsp => lifecycle::ACTIVATE_BSP,
        Column::DeactivateBsp => lifecycle::DEACTIVATE_BSP,
    }
}

/// The lifted driver, every callback stubbed; the log and the stack's pop.
fn lifted_run(code: &mut lifted::Original, mem: &mut FlatMemory, column: Column, options: u32) -> (Vec<Logged>, Cpu) {
    let stubs = stubs();
    word(mem, STACK, EXIT);
    word(mem, STACK + 4, options);
    let mut cpu = Cpu { gpr: [0, 0, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: entry(column), ..Cpu::default() };
    let mut log = Vec::new();
    loop {
        let stop = |c: &Cpu| c.eip == EXIT || stubs.iter().any(|s| s.0 == c.eip);
        lifted::code::run_until(code, &mut cpu, mem, 1_000_000, stop).unwrap_or_else(|e| panic!("the lifted driver: {e}"));
        if cpu.eip == EXIT {
            return (log, cpu);
        }
        let sp = cpu.gpr[4];
        let &(target, count, pop) = stubs.iter().find(|s| s.0 == cpu.eip).unwrap();
        let args: Vec<u32> = (0..count as u32).map(|i| read(&mem.bytes, sp + 4 + 4 * i)).collect();
        // The no-op is the one callback the model never calls; retail's call
        // of it changes nothing, so it is not logged.
        if target != lifecycle::NO_OP {
            log.push(logged(target, &args, &mem.bytes));
        }
        cpu.gpr[0] = 0xdead_beef;
        cpu.eip = read(&mem.bytes, sp);
        cpu.gpr[4] = sp + 4 + pop;
    }
}

/// The model over the same bytes.
fn model_run(bytes: Vec<u8>, column: Column, options: u32) -> (Vec<Logged>, Vec<u8>) {
    let mut port = guest_layout::FlatMemory { base: 0, bytes };
    let mut walk = match column {
        Column::NewMap => Walk::new_map(options),
        Column::DisposeMap => Walk::dispose_map(),
        Column::ActivateBsp => Walk::activate_bsp(),
        Column::DeactivateBsp => Walk::deactivate_bsp(),
    };
    let (mut eax, mut log) = (0, Vec::new());
    loop {
        match walk.advance(&mut port, eax).unwrap_or_else(|f| panic!("the model's driver: {f:?}")) {
            Next::Done => return (log, port.bytes),
            Next::Call(call) => {
                log.push(logged(call.target, &call.args, &port.bytes));
                eax = 0xdead_beef;
            }
            // A native slot stands for retail's callback: the same call, in
            // the same place (its own differential is the slot's).
            Next::Native { entry, .. } => {
                log.push(logged(entry, &[], &port.bytes));
                eax = 0xdead_beef;
            }
            Next::Rust { row } => panic!("row {row} is a Rust slot over an Access, which no row holds"),
        }
    }
}

#[test]
fn lifecycle_table_matches_the_image() {
    let Some((_, ram)) = ram() else { return };
    assert_eq!(TABLE.len() as u32 * lifecycle::ROW_BYTES, 0x990, "the loop's bound");
    for (i, row) in TABLE.iter().enumerate() {
        for column in [Column::NewMap, Column::DisposeMap, Column::ActivateBsp, Column::DeactivateBsp] {
            let at = lifecycle::TABLE_BASE + i as u32 * lifecycle::ROW_BYTES + 4 * column.word();
            let image = read(&ram.bytes, at);
            let want = match row.slot(column) {
                Slot::None => image == 0 || image == lifecycle::NO_OP,
                Slot::Guest(target) => image == target,
                Slot::Native { entry, .. } => image == entry,
                Slot::Rust(_) => true,
            };
            assert!(want, "row {i} ({}) {column:?}: the image holds {image:#x}", row.name);
        }
    }
}

#[test]
fn lifecycle_drivers_match_lifted() {
    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    for column in [Column::NewMap, Column::DisposeMap, Column::ActivateBsp, Column::DeactivateBsp] {
        code.prime(entry(column));
    }
    let (mut calls, mut cleared) = (0, 0);
    for seed_no in 0..64u64 {
        for column in [Column::NewMap, Column::DisposeMap, Column::ActivateBsp, Column::DeactivateBsp] {
            let mut r = Rng(0x0013_7ca0_0000 + seed_no * 4 + column.word() as u64);
            let mut mem = base.clone();
            seed(&mut r, &mut mem);
            let options = r.u32();
            let why = format!("{column:?}, seed {seed_no}");

            let (model_log, mut model_bytes) = model_run(mem.bytes.clone(), column, options);
            let (lifted_log, cpu) = lifted_run(&mut code, &mut mem, column, options);
            assert_eq!(model_log, lifted_log, "{why}: the calls, in order, with the globals between them");
            let pop = if column == Column::NewMap { 4 } else { 0 };
            assert_eq!(cpu.gpr[4], STACK + 4 + pop, "{why}: ESP at the return");
            assert_eq!([cpu.gpr[3], cpu.gpr[5], cpu.gpr[6], cpu.gpr[7]], [0x1111, 0x2222, 0x3333, 0x4444], "{why}: EBX, EBP, ESI, EDI kept");
            let dead = (STACK - 0x1000) as usize..(STACK + 0x10) as usize;
            model_bytes[dead.clone()].fill(0);
            mem.bytes[dead].fill(0);
            let at = mem.bytes.iter().zip(&model_bytes).position(|(a, b)| a != b);
            assert_eq!(at, None, "{why}: first different byte outside the dead stack");

            calls += lifted_log.len();
            cleared += usize::from(read(&mem.bytes, BLOCK + 0x1138) == 0 && column == Column::ActivateBsp);
        }
    }
    // Every callback of a column is called once per case, plus new map's two.
    let per_case: usize = [Column::NewMap, Column::DisposeMap, Column::ActivateBsp, Column::DeactivateBsp]
        .iter()
        .map(|&c| TABLE.iter().filter(|r| r.slot(c).address().is_some()).count())
        .sum::<usize>()
        + 2;
    assert_eq!(calls, per_case * 64, "callbacks called");
    assert_eq!(cleared, 64, "the activate driver clears its tables");
}
