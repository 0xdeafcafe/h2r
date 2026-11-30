//! The Rust tick against the lifted `GAME_TICK`, tick by tick, from real
//! game states (docs/engine/sim-rewrite.md, "Verification ladder", rung 2b).
//!
//! A trace (`engine::parity_trace`, written by `sim.parity.capture` on a
//! running game) holds the machine's RAM at the entry and exit of each Rust
//! tick. For each tick the lifted original runs on the IR interpreter from
//! the entry state, every callee lifted, through the trace's mappings onto
//! a copy of physical RAM. What it leaves is compared with what the Rust
//! tick left, byte for byte, over every mapped page but the dead stack
//! and the declared dead scratch ([`DEAD_SCRATCH`]).
//! A call into an entry over a Rust-owned store ([`RUST_OWNED`]) is not run
//! lifted: it is answered as the Rust entry answers, or it stops the oracle
//! with the entry's name and the store.
//! The first difference is reported with the tick, the address, the region
//! that owns it and the lifted row that last wrote it.
//!
//! The lifted code is only the oracle: nothing here runs in the game.
//!
//! The oracle follows the two rules the tick driver states on purpose
//! (docs/engine/sim-rewrite-tick.md, "Presentation phases"):
//! - with no local user mapped, the presentation phases are not called;
//! - with one, each presentation phase's draws leave the sim's two seed
//!   words as they were (the driver swaps `PRESENT_SEEDS` in around it).
//!
//! `sim_parity_over_traces` is `#[ignore]`: it needs `H2_XBE` and
//! `H2_SIM_PARITY_DIR`. `scripts/sim-parity.sh` runs it and prints the
//! table. The machinery's own tests below run on assembled code.
#![cfg(feature = "differential")]

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use engine::parity_trace::{self, Mapping, PAGE, Tick, Trace};
use engine::sim_tick::{self, SYSTEMS};
use guest_layout::memory::GuestMemory;
use guest_layout::points::{self, Point};
use ir::interp::{Cpu, Flow, MemFault, Memory};
use lifted::code::{Code, StepError};

/// The KPCR's self pointer, its PRCB pointer and the current thread
/// (`kernel::layout::kpcr`): the interpreter's `fs` base, and the stack
/// the tick runs on.
const KPCR_SELF: u32 = 0x1c;
const KPCR_PRCB: u32 = 0x20;
const KPCR_THREAD: u32 = 0x28;
/// The current thread's stack limit (`kernel::layout::kthread`).
const KTHREAD_STACK_LIMIT: u32 = 0x20;
/// The game-state arena (`lockstep::SimRegion::HALO2`).
const ARENA_POINTER: u32 = 0x004e_6080;
const ARENA_LEN: u32 = 0x003f_e000;
/// The MXCSR the game thread runs at (docs/engine/sim-rewrite.md, "Float rules").
const MXCSR: u32 = 0x1f80;
/// The x87 control word the game thread holds (53-bit precision); the
/// tick sets its own through `_controlfp` first.
const X87_CONTROL: u16 = 0x027f;

/// Guest scratch the retail tick writes and nothing reads before its next
/// writer, which the Rust ports leave unwritten. Compared like the dead
/// stack: not at all. Each range names its evidence.
///
/// The animation stream family (`0x2798a0`, its decoders `0x279860` ->
/// `0x27a3c0`.. and codecs `0x28c090`..`0x28d840`, `0x2c4d60`..`0x2c4de0`,
/// and the single-value decode `0x1c73a0`): docs/engine/anim-sampling.md,
/// "Writes". `0x2798a0` writes every context field from `0x504450` to
/// `0x5044b0` before it reads one (its one branch before the writes,
/// `0x2798b9`, returns); the decoders write `0x5044b4..0x5044c4` on entry
/// and the codecs' output at `[0x5044c0]` (`0x504410..0x504450`) before
/// reading it; `0x1c73a0` writes `0x504464/68/6c/80` and `0x5044b8/c0`,
/// all its five codecs (`[0x47fb28 + 0x28k]`: `0x28c4e0`, `0x2c4da0`,
/// `0x28c750`, `0x28cf40`, `0x28d6f0`) read (`h2 graph touches`). The
/// decoders are reached only from `0x2798a0` and the codec table only from
/// `0x1c73a0`; no function outside the family reads the ranges.
const DEAD_SCRATCH: &[(Range<u32>, &str)] = &[(0x0050_4410..0x0050_44c4, "anim stream context and codec output")];

/// The [`DEAD_SCRATCH`] ranges.
fn dead_scratch() -> Vec<Range<u32>> {
    DEAD_SCRATCH.iter().map(|(r, _)| r.clone()).collect()
}

/// How the oracle answers a call into an entry over a Rust-owned store.
#[derive(Clone, Copy)]
enum Oracle {
    /// The Rust entry's whole effect is its answer: `eax` and `pop`
    /// argument bytes, no guest write. Nothing else is run or changed.
    Answer { eax: u32, pop: u32 },
    /// The Rust entry reads or writes a store the trace's RAM does not
    /// hold, so neither the lifted body nor a stand-in is right: the oracle
    /// stops with the entry's name and the store.
    Stop,
}

/// An entry the game's plan replaces whose lifted body reads a Rust-owned
/// store. Where the game runs the Rust entry, the oracle must not run the
/// lifted body (it reads a guest pointer the Rust side leaves null): see
/// [`Oracle`].
struct RustOwned {
    point: &'static Point,
    how: Oracle,
    /// The store the entry reads.
    store: &'static str,
}

const fn owned(point: &'static Point, how: Oracle, store: &'static str) -> RustOwned {
    RustOwned { point, how, store }
}

/// The sound manager's entries (`sim_bridge::sim_sound::entries::ENTRIES`,
/// installed on every run). The instance pool `[0x4e637c]` is 0 in guest
/// memory after `0x1253d0`'s Rust body: "a guest function that still reads
/// the pool faults at once with its address", and 47 functions read it
/// (docs/engine/sound-instances.md, "The table", "Design", and "E"). The
/// instance, loop and start pools and the chooser's history are the table's
/// `Sounds`, which is no part of the trace's RAM.
///
/// - `0x21d110`: the fault the oracle met on cyclotron-walk tick 1:
///   `0x126000` (`SOUND_IMPULSE_ALLOCATE`, called from `0x21d2af`, inside
///   `0x21d110`) reads `[0x4e637c]`.
/// - A start, a stop, the frame service, the loops and the chooser read
///   and write the table, and draw from the guest's seed words through it:
///   they stop the oracle.
/// - `0x219c30` (loop source) has the Rust body `Ret::new(0, 4)`; the loop's
///   source lives in the table, so the answer is the whole effect.
///
/// The sound entries that read guest state only (`0x125f10`, `0x125d60`,
/// `0x125360`, `0x125a90`, `0x1272c0`, `0x126660`, `0x127400`, `0x219430`,
/// `0x2194a0`) are not here: their lifted bodies run, and one that reads
/// the pool still faults with its address. `0x18c8c0` (the dialogue finish
/// callback) and the pool's other readers are reached only through the
/// entries above. A store that leaves guest memory later (the actor and
/// squad arrays, sim-rewrite.md section 5) joins this table with its entries.
static RUST_OWNED: &[RustOwned] = &[
    owned(&points::SOUND_START_RECORD, Oracle::Stop, "instance pool, start pool, chooser"),
    owned(&points::SOUND_STARTS_UPDATE, Oracle::Stop, "start pool"),
    owned(&points::SOUND_START_LAYER_NEW, Oracle::Stop, "start pool"),
    owned(&points::SOUND_START_LAYER_PLAY, Oracle::Stop, "start pool"),
    owned(&points::SOUND_START_LAYER_RUN, Oracle::Stop, "start pool, instance pool"),
    owned(&points::SOUND_STOP_INSTANCE, Oracle::Stop, "instance pool"),
    owned(&points::SOUND_STOP_ALL, Oracle::Stop, "instance pool"),
    owned(&points::SOUND_STOP_FLAGS, Oracle::Stop, "instance pool, start pool"),
    owned(&points::SOUND_MAP_DISPOSE, Oracle::Stop, "instance, loop and start pools"),
    owned(&points::SOUND_BSP_LOADED, Oracle::Stop, "instance pool"),
    owned(&points::SOUND_MANAGER_CREATE, Oracle::Stop, "instance pool, channels"),
    owned(&points::SOUND_MANAGER_DISPOSE, Oracle::Stop, "instance pool, channels"),
    owned(&points::SOUND_UPDATE, Oracle::Stop, "instance and loop pools"),
    owned(&points::SOUND_LOOP_UPDATE, Oracle::Stop, "loop pool"),
    owned(&points::SOUND_LOOP_SOURCE, Oracle::Answer { eax: 0, pop: 4 }, "loop pool"),
    owned(&points::SOUND_CHOOSE, Oracle::Stop, "chooser history"),
    owned(&points::SOUND_PICK, Oracle::Stop, "chooser history"),
];

/// The [`RUST_OWNED`] row for a call target.
fn rust_owned(target: u32) -> Option<&'static RustOwned> {
    RUST_OWNED.iter().find(|r| r.point.base == target)
}

/// The rows the lifted tick runs, by id: 0 is no writer, 1 the body.
struct Rows {
    names: Vec<String>,
    by_entry: HashMap<u32, u16>,
}

const NONE: u16 = 0;
const BODY: u16 = 1;

impl Rows {
    fn new() -> Self {
        let mut r = Rows { names: vec!["none".into(), "game_tick".into()], by_entry: HashMap::new() };
        for p in SYSTEMS {
            r.add(p.entry, p.name.to_owned());
        }
        for &(entry, name) in engine::frame_services::PHASES {
            r.add(entry, name.to_owned());
        }
        for (entry, name) in [
            (sim_tick::CONTROL_WORD_FN, "envelope: control word"),
            (sim_tick::RECORD_BUILD, "envelope: record build"),
            (sim_tick::RECORD_BEFORE, "envelope: record apply"),
            (sim_tick::RECORD_AFTER, "envelope: record close"),
        ] {
            r.add(entry, name.to_owned());
        }
        r
    }

    fn add(&mut self, entry: u32, name: String) -> u16 {
        let id = self.names.len() as u16;
        self.names.push(name);
        self.by_entry.insert(entry, id);
        id
    }

    fn of(&mut self, entry: u32) -> u16 {
        match self.by_entry.get(&entry) {
            Some(&id) => id,
            None => self.add(entry, format!("call {entry:#010x}")),
        }
    }

    fn name(&self, id: u16) -> &str {
        &self.names[id as usize]
    }

    /// The presentation phase at `entry`, if it is one.
    fn presentation(entry: u32) -> bool {
        SYSTEMS.iter().position(|p| p.entry == entry).is_some_and(sim_tick::is_presentation)
    }
}

/// The machine as a trace has it: virtual addresses through the mappings
/// onto physical RAM, with the row that last wrote each word.
struct Machine<'a> {
    ram: Vec<u8>,
    maps: &'a [Mapping],
    /// Per 4-byte physical word: the row that last wrote it.
    writer: Vec<u16>,
    row: u16,
}

impl<'a> Machine<'a> {
    fn new(ram: &[u8], maps: &'a [Mapping]) -> Self {
        Machine { ram: ram.to_vec(), maps, writer: vec![NONE; ram.len() / 4], row: BODY }
    }

    /// The physical span of `addr..addr + len` when it lies in one mapping
    /// that allows `need` (bit 0 read, bit 1 write).
    fn span(&self, addr: u32, len: usize, need: u8) -> Option<usize> {
        let (p, m) = parity_trace::translate(self.maps, addr)?;
        let room = (m.virtual_start as u64 + m.len as u64) - addr as u64;
        (m.perms & need == need && len as u64 <= room && p as usize + len <= self.ram.len()).then_some(p as usize)
    }

    fn byte(&self, addr: u32, need: u8) -> Option<usize> {
        self.span(addr, 1, need)
    }

    fn word(&self, addr: u32) -> Option<u32> {
        let mut b = [0; 4];
        Memory::read(&mut Probe(self), addr, &mut b).ok()?;
        Some(u32::from_le_bytes(b))
    }
}

/// A read-only view, for the lookups before and after the run.
struct Probe<'m, 'a>(&'m Machine<'a>);

impl Memory for Probe<'_, '_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        read(self.0, addr, buf)
    }
    fn write(&mut self, addr: u32, _: &[u8]) -> Result<(), MemFault> {
        Err(MemFault { addr, write: true })
    }
}

fn read(m: &Machine, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
    if let Some(p) = m.span(addr, buf.len(), 1) {
        buf.copy_from_slice(&m.ram[p..p + buf.len()]);
        return Ok(());
    }
    for (i, b) in buf.iter_mut().enumerate() {
        let a = addr.wrapping_add(i as u32);
        *b = m.ram[m.byte(a, 1).ok_or(MemFault { addr: a, write: false })?];
    }
    Ok(())
}

impl Memory for Machine<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        read(self, addr, buf)
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        if data.is_empty() {
            return Ok(());
        }
        if let Some(p) = self.span(addr, data.len(), 2) {
            self.ram[p..p + data.len()].copy_from_slice(data);
            for w in p / 4..=(p + data.len() - 1) / 4 {
                self.writer[w] = self.row;
            }
            return Ok(());
        }
        // Across mappings: all or nothing, as the runtime's guest is.
        let at = (0..data.len() as u32)
            .map(|i| self.byte(addr.wrapping_add(i), 2).ok_or(MemFault { addr: addr.wrapping_add(i), write: true }))
            .collect::<Result<Vec<_>, _>>()?;
        for (&p, &b) in at.iter().zip(data) {
            self.ram[p] = b;
            self.writer[p / 4] = self.row;
        }
        Ok(())
    }
}

/// The trace's memory as `GuestMemory`, for `sim_tick::local_users`.
struct View<'m, 'a>(&'m Machine<'a>);

impl GuestMemory for View<'_, '_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), guest_layout::memory::MemFault> {
        read(self.0, addr, buf).map_err(|f| guest_layout::memory::MemFault { addr: f.addr, len: buf.len() as u32, write: false })
    }
    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), guest_layout::memory::MemFault> {
        Err(guest_layout::memory::MemFault { addr, len: data.len() as u32, write: true })
    }
}

/// What the run needs to know about the machine beyond its RAM.
#[derive(Clone)]
struct Setup {
    /// The interpreter's `fs` base: the KPCR.
    fs_base: u32,
    /// Kernel import tokens the RAM's thunk slots hold, by token: the ordinal.
    imports: HashMap<u32, u32>,
}

/// The KPCR: the one address whose self pointer is itself and whose PRCB
/// pointer is its current-thread field.
fn find_kpcr(m: &Machine) -> Option<u32> {
    for map in m.maps {
        let mut a = map.virtual_start;
        let end = map.virtual_start.saturating_add(map.len.saturating_sub(KPCR_THREAD + 4));
        while a < end {
            if m.word(a + KPCR_SELF) == Some(a) && m.word(a + KPCR_PRCB) == Some(a + KPCR_THREAD) {
                return Some(a);
            }
            a += 4;
        }
    }
    None
}

/// The dead stack: from the current thread's stack limit to the entry's
/// return address. Neither side's frames below the entry outlive the tick.
fn dead_stack(m: &Machine, fs_base: u32, esp: u32) -> Result<Range<u32>, String> {
    let thread = m.word(fs_base + KPCR_THREAD).ok_or("the KPCR's current thread does not read")?;
    let limit = m.word(thread + KTHREAD_STACK_LIMIT).ok_or("the current thread's stack limit does not read")?;
    if limit > esp {
        return Err(format!("the current thread's stack limit {limit:#x} is above the entry esp {esp:#x}"));
    }
    Ok(limit..esp)
}

/// How the lifted run ended short.
#[derive(Debug)]
struct Stopped(String);

/// The lifted tick from `entry`, run to its return on `m`: the steps.
fn run_lifted(
    code: &mut dyn Code,
    m: &mut Machine,
    rows: &mut Rows,
    setup: &Setup,
    regs: [u32; 8],
    entry: u32,
    limit: u64,
) -> Result<u64, Stopped> {
    let mut cpu = Cpu { gpr: regs, eip: entry, eflags: 0x2, mxcsr: MXCSR, fs_base: setup.fs_base, ..Default::default() };
    cpu.x87.control = X87_CONTROL;
    let users = sim_tick::local_users(&View(m));
    // The seed words, and their writers, as a presentation phase found them.
    let seeds = guest_layout::global::RANDOM_SEEDS.base;
    let mut held: Option<[(u32, u32, u16); 2]> = None;
    let mut depth = 0u32;
    // The open calls (callee, call site), for naming where a fault is.
    let mut calls: Vec<(u32, u32)> = Vec::new();
    for steps in 0..limit {
        let at = cpu.eip;
        let regs_now = cpu.gpr;
        let stop = |what: String, calls: &[(u32, u32)], row: u16| {
            let chain: Vec<String> = calls.iter().rev().take(8).map(|(f, c)| format!("{f:#x} from {c:#x}")).collect();
            Stopped(format!(
                "{what}, in row {}; regs eax..edi {:x?}; calls (innermost first) [{}]",
                rows.name(row),
                regs_now,
                chain.join(", ")
            ))
        };
        let flow = lifted::code::step(code, &mut cpu, m).map_err(|e| {
            let what = match e {
                StepError::NoCode(pc) => match setup.imports.get(&pc) {
                    Some(n) => format!("kernel import ordinal {n} ({pc:#010x}), which the oracle does not run"),
                    None => format!("no lifted code at {pc:#010x}"),
                },
                e => format!("{e} at {at:#010x}"),
            };
            stop(what, &calls, m.row)
        })?;
        // A call into an entry over a Rust-owned store is not run lifted.
        if let Flow::Call { target, continuation } = flow {
            if let Some(r) = rust_owned(target) {
                match r.how {
                    Oracle::Answer { eax, pop } => {
                        let sp = cpu.gpr[4];
                        cpu.eip = continuation;
                        cpu.gpr[0] = eax;
                        cpu.gpr[4] = sp.wrapping_add(4 + pop);
                        continue;
                    }
                    Oracle::Stop => {
                        calls.push((target, continuation));
                        let what = format!(
                            "{} ({target:#010x}) reads a Rust-owned store ({}) that the trace's RAM does not hold; the oracle runs neither its lifted body nor a stand-in",
                            r.point.name, r.store
                        );
                        return Err(stop(what, &calls, m.row));
                    }
                }
            }
        }
        match flow {
            Flow::Call { target, continuation } => calls.push((target, continuation)),
            Flow::Return { .. } => {
                calls.pop();
            }
            _ => {}
        }
        match flow {
            Flow::Call { target, continuation } if depth == 0 && Rows::presentation(target) && users == 0 => {
                // Not called with no local user: back to the body.
                let sp = cpu.gpr[4];
                cpu.eip = continuation;
                cpu.gpr[4] = sp + 4;
            }
            Flow::Call { target, .. } => {
                if depth == 0 {
                    m.row = rows.of(target);
                    if Rows::presentation(target) {
                        let base = m.word(seeds).ok_or(Stopped("the seed pointer does not read".into()))?;
                        let keep = |a: u32| -> Result<(u32, u32, u16), Stopped> {
                            let v = m.word(a).ok_or(Stopped(format!("seed word {a:#x} does not read")))?;
                            let p = m.span(a, 4, 1).expect("it read");
                            Ok((a, v, m.writer[p / 4]))
                        };
                        held = Some([keep(base)?, keep(base + 4)?]);
                    }
                }
                depth += 1;
            }
            Flow::Return { .. } if depth == 0 => return Ok(steps + 1),
            Flow::Return { .. } => {
                depth -= 1;
                if depth == 0 {
                    if let Some(words) = held.take() {
                        for (a, v, w) in words {
                            let p = m.span(a, 4, 2).ok_or(Stopped(format!("seed word {a:#x} does not write")))?;
                            m.ram[p..p + 4].copy_from_slice(&v.to_le_bytes());
                            m.writer[p / 4] = w;
                        }
                    }
                    m.row = BODY;
                }
            }
            Flow::Jump { target, tail: true } if depth == 0 => m.row = rows.of(target),
            _ => {}
        }
    }
    Err(Stopped(format!("past {limit} steps at {:#010x}, in row {}", cpu.eip, rows.name(m.row))))
}

/// A labelled range of guest memory.
#[derive(Debug, Clone)]
struct Region {
    start: u32,
    end: u32,
    label: String,
    /// A datum array's element size: the label names the slot.
    element: Option<u32>,
}

/// What owns what, read from the entry state: the named globals, the
/// datum arrays they point at, the game-state arena and the image's
/// sections.
fn regions(m: &Machine, xbe: Option<&xbe::Xbe<'_>>) -> Vec<Region> {
    let mut out = Vec::new();
    for g in guest_layout::global::GLOBALS {
        out.push(Region { start: g.base, end: g.base + 4, label: format!("global {}", g.name), element: None });
        let Some(p) = m.word(g.base).filter(|&p| p != 0) else { continue };
        let mut name = [0u8; 32];
        if Memory::read(&mut Probe(m), p, &mut name).is_err() {
            continue;
        }
        let len = name.iter().position(|&b| b == 0).unwrap_or(0);
        let (Some(max), Some(size), Some(data)) = (m.word(p + 0x20), m.word(p + 0x24), m.word(p + 0x44)) else { continue };
        let named = len > 0 && name[..len].iter().all(|b| b.is_ascii_graphic() || *b == b' ');
        if !named || !(1..=0x1_0000).contains(&max) || !(1..=0x10_0000).contains(&size) || data == 0 {
            continue;
        }
        let array = String::from_utf8_lossy(&name[..len]).into_owned();
        out.push(Region { start: p, end: p + 0x4c, label: format!("datum array '{array}' header ({})", g.name), element: None });
        out.push(Region {
            start: data,
            end: data.saturating_add(max.saturating_mul(size)),
            label: format!("datum array '{array}' ({})", g.name),
            element: Some(size),
        });
    }
    if let Some(a) = m.word(ARENA_POINTER).filter(|&a| a != 0) {
        out.push(Region { start: a, end: a.saturating_add(ARENA_LEN), label: "game-state arena".into(), element: None });
    }
    if let Some(x) = xbe {
        for s in &x.sections {
            out.push(Region { start: s.va, end: s.va + s.vsize, label: format!("image {}", s.name), element: None });
        }
    }
    out
}

/// The smallest region holding `addr`, with the offset into it.
fn owner(regions: &[Region], maps: &[Mapping], addr: u32) -> String {
    match regions.iter().filter(|r| (r.start..r.end).contains(&addr)).min_by_key(|r| r.end - r.start) {
        Some(r) => {
            let off = addr - r.start;
            match r.element {
                Some(size) => format!("{} slot {} +{:#x}", r.label, off / size, off % size),
                None => format!("{} +{off:#x}", r.label),
            }
        }
        None => match parity_trace::translate(maps, addr) {
            Some((_, m)) => format!("mapping {:#010x} +{:#x}", m.virtual_start, addr - m.virtual_start),
            None => "unmapped".into(),
        },
    }
}

/// The first difference of one tick, and how much differs.
#[derive(Debug, Clone)]
struct Divergence {
    addr: u32,
    lifted: u8,
    rust: u8,
    /// The lifted row that last wrote the word, or `none`.
    row: String,
    /// The Rust tick changed the byte.
    rust_wrote: bool,
    owner: String,
    bytes: usize,
    /// The owners of the first differing bytes, in address order, distinct.
    owners: Vec<String>,
}

/// One tick's outcome.
#[derive(Debug, Clone)]
enum Outcome {
    Same,
    Differs(Divergence),
    Oracle(String),
}

/// Every mapped virtual address whose physical byte differs between the
/// lifted run and the Rust tick's exit, the dead stack and the dead
/// scratch (`scratch`, virtual ranges) left out.
fn compare(
    m: &Machine,
    entry: &[u8],
    tick: &Tick,
    dead: &Range<u32>,
    scratch: &[Range<u32>],
    rows: &Rows,
    regions: &[Region],
) -> Option<Divergence> {
    // Physical pages the dead stack covers.
    let mut dead_phys = BTreeSet::new();
    let mut a = dead.start & !(PAGE as u32 - 1);
    while a < dead.end {
        if let Some((p, _)) = parity_trace::translate(m.maps, a) {
            dead_phys.insert(p as usize / PAGE);
        }
        a += PAGE as u32;
    }
    let in_dead = |phys: usize| -> bool {
        if !dead_phys.contains(&(phys / PAGE)) {
            return false;
        }
        // The page is the stack's; the byte is dead if its virtual address is.
        virt_of(m.maps, phys as u32).is_some_and(|v| dead.contains(&v))
    };
    let mut diffs: Vec<(u32, usize)> = Vec::new();
    let mut bytes = 0;
    for page in 0..m.ram.len() / PAGE {
        let at = page * PAGE;
        let rust: &[u8] = match tick.exit_page(page as u32) {
            Some(p) => &p.bytes[..],
            None => &entry[at..at + PAGE],
        };
        let got = &m.ram[at..at + PAGE];
        if rust == got {
            continue;
        }
        for i in 0..PAGE {
            let phys = at + i;
            if rust[i] != got[i] && !in_dead(phys) {
                if let Some(v) = virt_of(m.maps, phys as u32).filter(|v| !scratch.iter().any(|r| r.contains(v))) {
                    bytes += 1;
                    diffs.push((v, phys));
                }
            }
        }
    }
    diffs.sort_unstable();
    let &(addr, phys) = diffs.first()?;
    let rust_byte = |p: usize| tick.exit_page((p / PAGE) as u32).map_or(entry[p], |pg| pg.bytes[p % PAGE]);
    // `H2_SIM_PARITY_DUMP=1`: every differing byte run, with its owner and both sides' bytes.
    if std::env::var_os("H2_SIM_PARITY_DUMP").is_some() {
        let mut i = 0;
        while i < diffs.len() {
            let mut j = i + 1;
            while j < diffs.len() && diffs[j].0 == diffs[j - 1].0 + 1 && j - i < 32 {
                j += 1;
            }
            let hex = |f: &dyn Fn(usize) -> u8| diffs[i..j].iter().map(|&(_, p)| format!("{:02x}", f(p))).collect::<String>();
            eprintln!(
                "sim-parity-diff\t{:#010x}\t{}\t{}\tlifted {}\trust {}",
                diffs[i].0,
                j - i,
                owner(regions, m.maps, diffs[i].0),
                hex(&|p| m.ram[p]),
                hex(&|p| rust_byte(p)),
            );
            i = j;
        }
    }
    let mut owners = Vec::new();
    for &(v, _) in diffs.iter().take(100_000) {
        let o = owner(regions, m.maps, v);
        let o = o.split(" slot ").next().unwrap_or(&o).split(" +").next().unwrap_or(&o).to_owned();
        if !owners.contains(&o) {
            owners.push(o);
            if owners.len() == 8 {
                break;
            }
        }
    }
    Some(Divergence {
        addr,
        lifted: m.ram[phys],
        rust: rust_byte(phys),
        row: rows.name(m.writer[phys / 4]).to_owned(),
        rust_wrote: rust_byte(phys) != entry[phys],
        owner: owner(regions, m.maps, addr),
        bytes,
        owners,
    })
}

/// The lowest virtual address mapping onto `phys`.
fn virt_of(maps: &[Mapping], phys: u32) -> Option<u32> {
    maps.iter()
        .filter(|m| phys.wrapping_sub(m.physical_start) < m.len)
        .map(|m| m.virtual_start + (phys - m.physical_start))
        .min()
}

/// One tick: the lifted run from `entry` against the Rust tick's exit.
#[allow(clippy::too_many_arguments)]
fn check_tick(
    code: &mut dyn Code,
    rows: &mut Rows,
    setup: &Setup,
    xbe: Option<&xbe::Xbe<'_>>,
    tick: &Tick,
    entry: &[u8],
    start: u32,
    dead: Option<Range<u32>>,
    scratch: &[Range<u32>],
    limit: u64,
) -> Outcome {
    let mut m = Machine::new(entry, &tick.mappings);
    let dead = match dead {
        Some(d) => d,
        None => match dead_stack(&m, setup.fs_base, tick.regs[4]) {
            Ok(d) => d,
            Err(e) => return Outcome::Oracle(e),
        },
    };
    let regions = regions(&m, xbe);
    if let Err(Stopped(why)) = run_lifted(code, &mut m, rows, setup, tick.regs, start, limit) {
        return Outcome::Oracle(why);
    }
    match compare(&m, entry, tick, &dead, scratch, rows, &regions) {
        None => Outcome::Same,
        Some(d) => Outcome::Differs(d),
    }
}

/// A whole trace's outcome.
struct Report {
    ticks: usize,
    run: usize,
    first: Option<(u32, usize, Outcome)>,
    differing: usize,
}

fn check_trace(
    code: &mut dyn Code,
    rows: &mut Rows,
    xbe: Option<&xbe::Xbe<'_>>,
    trace: &Trace,
    start: u32,
    k: Option<usize>,
    limit: u64,
) -> Report {
    let ticks = k.map_or(trace.ticks.len(), |k| k.min(trace.ticks.len()));
    let mut report = Report { ticks, run: 0, first: None, differing: 0 };
    let mut setup: Option<Setup> = None;
    let scratch = dead_scratch();
    trace.replay(|n, tick, entry| {
        if n >= ticks {
            return false;
        }
        let setup = setup.get_or_insert_with(|| {
            let m = Machine::new(entry, &tick.mappings);
            let mut imports = HashMap::new();
            if let Some(x) = xbe {
                for i in x.kernel_imports().unwrap_or_default() {
                    if let Some(token) = m.word(i.slot_va) {
                        imports.insert(token, i.ordinal);
                    }
                }
            }
            Setup { fs_base: find_kpcr(&m).unwrap_or(0), imports }
        });
        let out = if setup.fs_base == 0 {
            Outcome::Oracle("no KPCR in the trace's memory".into())
        } else {
            check_tick(&mut *code, &mut *rows, setup, xbe, tick, entry, start, None, &scratch, limit)
        };
        report.run += 1;
        let stop = matches!(out, Outcome::Oracle(_));
        if !matches!(out, Outcome::Same) {
            report.differing += 1;
            if report.first.is_none() {
                report.first = Some((tick.tick, n, out));
            }
        }
        !stop
    });
    report
}

/// The table's row for one trace: status and detail.
fn describe(r: &Report) -> (&'static str, String) {
    match &r.first {
        None if r.run == r.ticks => ("clean", format!("{} ticks match", r.run)),
        None => ("short", format!("{} of {} ticks ran", r.run, r.ticks)),
        Some((tick, n, Outcome::Differs(d))) => (
            "diverged",
            format!(
                "tick {tick} (+{n}) {:#010x} {} [lifted {:#04x}, rust {:#04x}], lifted row {}, rust {}; {} bytes; {} of {} ticks differ; owners: {}",
                d.addr,
                d.owner,
                d.lifted,
                d.rust,
                d.row,
                if d.rust_wrote { "wrote it" } else { "left it" },
                d.bytes,
                r.differing,
                r.run,
                d.owners.join(", ")
            ),
        ),
        Some((tick, n, Outcome::Oracle(why))) => ("oracle", format!("tick {tick} (+{n}): {why}")),
        Some((_, _, Outcome::Same)) => unreachable!("a same tick is not a first difference"),
    }
}

fn env<T: std::str::FromStr>(name: &str) -> Option<T> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

#[test]
#[ignore = "needs H2_XBE and H2_SIM_PARITY_DIR; run scripts/sim-parity.sh"]
fn sim_parity_over_traces() {
    let Some(dir) = std::env::var_os("H2_SIM_PARITY_DIR") else {
        eprintln!("SKIPPED: set H2_SIM_PARITY_DIR to a directory of .h2pt traces");
        return;
    };
    let image = lifted::image::Image::require();
    let k: Option<usize> = env("H2_SIM_PARITY_TICKS");
    let limit: u64 = env("H2_SIM_PARITY_STEPS").unwrap_or(400_000_000);
    let only = std::env::var("H2_SIM_PARITY_ONLY").ok();
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", std::path::Path::new(&dir).display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "h2pt"))
        .filter(|p| only.as_deref().is_none_or(|o| p.file_stem().is_some_and(|s| s.to_string_lossy().contains(o))))
        .collect();
    files.sort();
    let mut code = image.original();
    code.prime(guest_layout::points::GAME_TICK.base);
    let mut rows = Rows::new();
    let mut bad = Vec::new();
    for path in &files {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let trace = match std::fs::File::open(path).map_err(parity_trace::TraceError::Io).and_then(|f| parity_trace::read(std::io::BufReader::new(f))) {
            Ok(t) => t,
            Err(e) => {
                println!("sim-parity\t?\t?\t{stem}\tbad-trace\t0\t{e}");
                bad.push(stem);
                continue;
            }
        };
        let r = check_trace(&mut code, &mut rows, Some(image.xbe), &trace, guest_layout::points::GAME_TICK.base, k, limit);
        let (status, detail) = describe(&r);
        let h = &trace.header;
        let detail = if trace.complete { detail } else { format!("{detail} (trace cut short)") };
        println!("sim-parity\t{}\t{}\t{stem}\t{status}\t{}\t{detail}", h.map, h.scenario, r.run);
        if status != "clean" {
            bad.push(stem);
        }
    }
    assert!(bad.is_empty(), "traces not clean: {bad:?}");
}

// The machinery on assembled code: a body at 0x1000 that calls one phase
// at 0x1100, which stores a word.

const BASE: u32 = 0x1000;
const RAM: usize = 16 * PAGE;
const ESP: u32 = 0x8000;
const STORE: u32 = 0x2000;

fn assembled() -> lifted::code::Assembled {
    let mut code = vec![0x90u8; 0x110];
    // call 0x1100; ret
    code[0] = 0xe8;
    code[1..5].copy_from_slice(&(0x1100u32 - (BASE + 5)).to_le_bytes());
    code[5] = 0xc3;
    // mov dword [0x2000], 1; ret
    code[0x100..0x10a].copy_from_slice(&[0xc7, 0x05, 0x00, 0x20, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00]);
    code[0x10a] = 0xc3;
    lifted::code::Assembled::new(BASE, &code)
}

/// A one-tick trace: the entry RAM with a return address at `ESP`, and the
/// Rust tick's exit storing `rust` at `STORE`.
fn one_tick(rust: u32) -> Trace {
    let maps = vec![Mapping { virtual_start: 0, len: RAM as u32, physical_start: 0, perms: 7 }];
    let header = parity_trace::Header { map: "test".into(), scenario: "store".into(), name: "t".into(), ticks_wanted: 1 };
    let mut r = parity_trace::Recorder::new(Vec::new(), &header, RAM).unwrap();
    let mut ram = vec![0u8; RAM];
    ram[ESP as usize..ESP as usize + 4].copy_from_slice(&0xdead_0000u32.to_le_bytes());
    r.entry(&ram, &maps, 7, [0, 0, 0, 0, ESP, 0, 0, 0]).unwrap();
    ram[STORE as usize..STORE as usize + 4].copy_from_slice(&rust.to_le_bytes());
    r.exit(&ram, 8).unwrap();
    parity_trace::read(&r.finish().unwrap()[..]).unwrap()
}

fn run_one(rust: u32) -> Outcome {
    run_one_with(rust, &[])
}

/// [`run_one`] with `scratch` declared dead.
fn run_one_with(rust: u32, scratch: &[Range<u32>]) -> Outcome {
    let trace = one_tick(rust);
    let mut code = assembled();
    let mut rows = Rows::new();
    let setup = Setup { fs_base: 0, imports: HashMap::new() };
    let mut out = None;
    trace.replay(|_, tick, entry| {
        out = Some(check_tick(&mut code, &mut rows, &setup, None, tick, entry, BASE, Some(ESP - 0x1000..ESP), scratch, 1000));
        false
    });
    out.expect("one tick")
}

#[test]
fn a_tick_that_writes_what_the_lifted_one_does_is_the_same() {
    assert!(matches!(run_one(1), Outcome::Same), "{:?}", run_one(1));
}

#[test]
fn a_difference_names_its_tick_address_and_lifted_row() {
    let Outcome::Differs(d) = run_one(2) else { panic!("{:?}", run_one(2)) };
    assert_eq!((d.addr, d.lifted, d.rust, d.bytes), (STORE, 1, 2, 1));
    assert_eq!(d.row, "call 0x00001100");
    assert!(d.rust_wrote);
    assert_eq!(d.owner, "mapping 0x00000000 +0x2000");
    let r = Report { ticks: 1, run: 1, first: Some((7, 0, Outcome::Differs(d))), differing: 1 };
    let (status, detail) = describe(&r);
    assert_eq!(status, "diverged");
    assert!(detail.starts_with("tick 7 (+0) 0x00002000"), "{detail}");
}

#[test]
fn the_dead_stack_is_not_compared_and_a_missing_callee_stops_the_oracle() {
    // The call pushes its return address below ESP, in the dead stack: a
    // Rust tick that left the stack alone is still the same.
    assert!(matches!(run_one(1), Outcome::Same));
    // A body that calls nowhere the lifter knows.
    let mut code = vec![0x90u8; 0x10];
    code[0] = 0xe8;
    code[1..5].copy_from_slice(&(0x9000u32.wrapping_sub(BASE + 5)).to_le_bytes());
    let mut asm = lifted::code::Assembled::new(BASE, &code);
    let trace = one_tick(0);
    let mut rows = Rows::new();
    let mut imports = HashMap::new();
    imports.insert(0x9000, 49);
    let setup = Setup { fs_base: 0, imports };
    trace.replay(|_, tick, entry| {
        let out = check_tick(&mut asm, &mut rows, &setup, None, tick, entry, BASE, Some(ESP - 0x1000..ESP), &[], 1000);
        let Outcome::Oracle(why) = out else { panic!("{out:?}") };
        assert!(why.contains("kernel import ordinal 49"), "{why}");
        assert!(why.contains("call 0x00009000"), "{why}");
        false
    });
}

/// A word the lifted tick writes in declared scratch is not compared; a
/// byte outside it still is.
#[test]
fn dead_scratch_is_not_compared() {
    // The lifted phase stores 1; the Rust tick 0x02020202: four bytes differ.
    let rust = 0x0202_0202;
    let Outcome::Differs(d) = run_one_with(rust, &[]) else { panic!("no scratch: the word differs") };
    assert_eq!(d.bytes, 4);
    let out = run_one_with(rust, &[STORE..STORE + 4]);
    assert!(matches!(out, Outcome::Same), "{out:?}");
    let Outcome::Differs(d) = run_one_with(rust, &[STORE + 1..STORE + 4]) else { panic!("the first byte is still compared") };
    assert_eq!((d.addr, d.bytes), (STORE, 1));
}

/// The declared scratch ranges are disjoint, each with its reason, and
/// clear of the arena pointer and the seed pointer the oracle reads.
#[test]
fn the_dead_scratch_table_holds_together() {
    for (i, (a, _)) in DEAD_SCRATCH.iter().enumerate() {
        for (b, _) in &DEAD_SCRATCH[i + 1..] {
            assert!(a.end <= b.start || b.end <= a.start, "{a:?} overlaps {b:?}");
        }
    }
    for (r, why) in DEAD_SCRATCH {
        assert!(r.start < r.end && !why.is_empty(), "{r:?}");
        assert!(!r.contains(&ARENA_POINTER) && !r.contains(&guest_layout::global::RANDOM_SEEDS.base), "{why}");
    }
}

#[test]
fn the_kpcr_is_found_by_its_self_pointers() {
    let maps = vec![Mapping { virtual_start: 0x1_0000, len: RAM as u32, physical_start: 0, perms: 3 }];
    let mut ram = vec![0u8; RAM];
    let kpcr = 0x1_3000u32;
    let at = (kpcr - 0x1_0000) as usize;
    ram[at + KPCR_SELF as usize..][..4].copy_from_slice(&kpcr.to_le_bytes());
    ram[at + KPCR_PRCB as usize..][..4].copy_from_slice(&(kpcr + KPCR_THREAD).to_le_bytes());
    let thread = 0x1_4000u32;
    ram[at + KPCR_THREAD as usize..][..4].copy_from_slice(&thread.to_le_bytes());
    let t = (thread - 0x1_0000) as usize;
    ram[t + KTHREAD_STACK_LIMIT as usize..][..4].copy_from_slice(&0x1_8000u32.to_le_bytes());
    let m = Machine::new(&ram, &maps);
    assert_eq!(find_kpcr(&m), Some(kpcr));
    assert_eq!(dead_stack(&m, kpcr, 0x1_9000), Ok(0x1_8000..0x1_9000));
    assert!(dead_stack(&m, kpcr, 0x1_7000).is_err());
}

/// `call target` at `at` in a body assembled at [`BASE`].
fn call(code: &mut [u8], at: usize, target: u32) {
    code[at] = 0xe8;
    let rel = target.wrapping_sub(BASE + at as u32 + 5);
    code[at + 1..at + 5].copy_from_slice(&rel.to_le_bytes());
}

/// [`run_lifted`] on `code` from [`BASE`] over a zeroed RAM, the entry's
/// return address at [`ESP`]. The machine comes back with its RAM.
fn run_body(code: &[u8]) -> (Result<u64, Stopped>, Vec<u8>) {
    let maps = vec![Mapping { virtual_start: 0, len: RAM as u32, physical_start: 0, perms: 7 }];
    let mut ram = vec![0u8; RAM];
    ram[ESP as usize..ESP as usize + 4].copy_from_slice(&0xdead_0000u32.to_le_bytes());
    let mut m = Machine::new(&ram, &maps);
    let mut asm = lifted::code::Assembled::new(BASE, code);
    let setup = Setup { fs_base: 0, imports: HashMap::new() };
    let r = run_lifted(&mut asm, &mut m, &mut Rows::new(), &setup, [0, 0, 0, 0, ESP, 0, 0, 0], BASE, 1000);
    (r, m.ram)
}

fn word_at(ram: &[u8], addr: u32) -> u32 {
    u32::from_le_bytes(ram[addr as usize..addr as usize + 4].try_into().unwrap())
}

/// An entry the table answers returns what the Rust entry does and pops
/// its argument bytes, without running a body (there is no code at
/// `0x219c30`); one the table stops names itself and its store.
#[test]
fn a_call_into_a_rust_owned_entry_is_answered_or_stops_the_oracle() {
    let loop_source = points::SOUND_LOOP_SOURCE.base;
    // mov eax, 7; push 0; call SOUND_LOOP_SOURCE; mov [STORE], eax;
    // mov eax, esp; mov [STORE + 4], eax; ret
    let mut code = vec![0x90u8; 0x40];
    code[0..5].copy_from_slice(&[0xb8, 7, 0, 0, 0]);
    code[5..7].copy_from_slice(&[0x6a, 0]);
    call(&mut code, 7, loop_source);
    code[12] = 0xa3;
    code[13..17].copy_from_slice(&STORE.to_le_bytes());
    code[17..19].copy_from_slice(&[0x89, 0xe0]);
    code[19] = 0xa3;
    code[20..24].copy_from_slice(&(STORE + 4).to_le_bytes());
    code[24] = 0xc3;
    let (r, ram) = run_body(&code);
    r.expect("the answer is not a stop");
    assert_eq!(word_at(&ram, STORE), 0, "the Rust body's eax");
    assert_eq!(word_at(&ram, STORE + 4), ESP, "its four argument bytes and the return address are popped");

    // The fault the oracle met: a start record reads the instance pool.
    let mut code = vec![0x90u8; 0x20];
    call(&mut code, 0, points::SOUND_START_RECORD.base);
    let (r, _) = run_body(&code);
    let Stopped(why) = r.expect_err("a start reads the Rust-owned pool");
    assert!(why.contains("SOUND_START_RECORD (0x0021d110)"), "{why}");
    assert!(why.contains("instance pool"), "{why}");
    assert!(why.contains("0x21d110 from 0x1005"), "{why}");
}

/// Every row names an entry the sound table installs, once, and its store.
#[test]
fn the_rust_owned_table_holds_together() {
    for (i, a) in RUST_OWNED.iter().enumerate() {
        assert!(!a.store.is_empty(), "{}", a.point.name);
        assert!(RUST_OWNED[i + 1..].iter().all(|b| b.point.base != a.point.base), "{} twice", a.point.name);
        assert!(a.point.name.starts_with("SOUND_"), "{}", a.point.name);
    }
    assert!(rust_owned(0x0021_d110).is_some() && rust_owned(0x0012_6000).is_none());
}
