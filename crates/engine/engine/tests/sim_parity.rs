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
//! lifted: the oracle runs the Rust entry the game's hook runs
//! (`sim_bridge::sim_sound::entries::run`) over the sound table the trace
//! records at the tick's entry ([`Sound`]), on the machine through a
//! `Cx` ([`drive`]). The entry's guest calls run lifted on the same
//! machine. After the tick the table is compared with the one the Rust
//! tick left, as owner `sound-table`.
//! The first difference is reported with the tick, the address, the region
//! that owns it and the lifted row that last wrote it.
//!
//! The lifted code is only the oracle: nothing here runs in the game.
//!
//! The oracle follows the two rules the tick driver states on purpose
//! (docs/engine/sim-bridge/sim-rewrite-tick.md, "Presentation phases"):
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
use std::sync::{Arc, Mutex};

use engine::parity_trace::{self, Mapping, PAGE, SoundSection, Tick, Trace};
use guest_layout::entry::{self as gentry, Cx, EntryFuture, GuestCall, Regs, Step};
use sim_bridge::sim_sound::entries as sound_entries;
use sim_sound::instances::Sounds;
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
/// and the single-value decode `0x1c73a0`): docs/engine/sim-anim/anim-sampling.md,
/// "Writes". `0x2798a0` writes every context field from `0x504450` to
/// `0x5044b0` before it reads one (its one branch before the writes,
/// `0x2798b9`, returns); the decoders write `0x5044b4..0x5044c4` on entry
/// and the codecs' output at `[0x5044c0]` (`0x504410..0x504450`) before
/// reading it; `0x1c73a0` writes `0x504464/68/6c/80` and `0x5044b8/c0`,
/// all its five codecs (`[0x47fb28 + 0x28k]`: `0x28c4e0`, `0x2c4da0`,
/// `0x28c750`, `0x28cf40`, `0x28d6f0`) read (`h2 graph touches`). The
/// decoders are reached only from `0x2798a0` and the codec table only from
/// `0x1c73a0`; no function outside the family reads the ranges.
///
/// The same family's other globals (anim-sampling.md, "Writes"): the node
/// masks `0x55e530..0x55e590`, zeroed in setup; the evaluator scratch
/// `0x55ebb8..0x55ebe8`, which each codec writes before it reads (`0x28c5d0`
/// writes `0x55ebd0..0x55ebe8` and reads each word after, and is the only
/// function that touches them, `h2 graph touches 0x55ebd0 --span 24`); and
/// the direct test's override records, 32 bytes each from `0x502430`
/// (`0x27a285`: `rep movsd` of 8 words to `0x502430 + node * 0x20`), written
/// only by `0x27a100`. The mode-4 evaluators `0x2885f0..0x28c430` read a
/// record only for a node whose bit `0x27a100` set in the masks at `0x55e530`
/// in the same call (`h2 graph touches` has no access at `0x502430..0x502480`;
/// a scan of the image's `.text` finds the immediates only in those evaluators
/// and `0x27a285`). The census there found no reader outside the family, and
/// the native body leaves them unwritten. The records span the node index's
/// range: 255 records (the masks at `0x55e530`, `0x55e550`, `0x55e570` are 256
/// bits each), `0x502430..0x504410`, which ends where the family's globals
/// start; `h2 graph touches` finds no absolute access anywhere in it.
const DEAD_SCRATCH: &[(Range<u32>, &str)] = &[
    (0x0050_2430..0x0050_4410, "anim direct-test override records 0x27a100 writes"),
    (0x0050_4410..0x0050_44c4, "anim stream context and codec output"),
    (0x0055_e530..0x0055_e590, "anim node masks"),
    (0x0055_ebb8..0x0055_ebe8, "anim codec evaluator scratch"),
];

/// Memory another thread writes while the tick runs, which retail does not
/// hold in guest memory at all: the emulated DirectSound's arena
/// (`dsound::register::ARENA`), its objects and buffers. The game's sound
/// streaming thread fills the buffers through `Lock` (and the xWMA decoder
/// writes its PCM there) between the tick's entry and exit; retail's
/// DirectSound keeps its state in the XDK library's own structures. Not
/// compared.
const OTHER_THREADS: &[(Range<u32>, &str)] = &[(0xa080_0000..0xa100_0000, "emulated DirectSound arena")];

/// The ranges not compared: [`DEAD_SCRATCH`] and [`OTHER_THREADS`].
fn dead_scratch() -> Vec<Range<u32>> {
    DEAD_SCRATCH.iter().chain(OTHER_THREADS).map(|(r, _)| r.clone()).collect()
}

/// An entry the game's plan replaces whose lifted body reads a Rust-owned
/// store. Where the game runs the Rust entry, the oracle must not run the
/// lifted body (it reads a guest pointer the Rust side leaves null): it
/// runs the Rust entry over the trace's table ([`run_rust_entry`]).
struct RustOwned {
    point: &'static Point,
    /// The store the entry reads.
    store: &'static str,
}

const fn owned(point: &'static Point, store: &'static str) -> RustOwned {
    RustOwned { point, store }
}

/// The sound manager's entries (`sim_bridge::sim_sound::entries::ENTRIES`,
/// installed on every run). The instance pool `[0x4e637c]` is 0 in guest
/// memory after `0x1253d0`'s Rust body: "a guest function that still reads
/// the pool faults at once with its address", and 47 functions read it
/// (docs/engine/sim-sound/sound-instances.md, "The table", "Design", and "E"). The
/// instance, loop and start pools and the chooser's history are the table's
/// `Sounds`, which is no part of the trace's RAM: the trace holds them as
/// the sound section of each tick's entry and exit.
///
/// A call into one of these runs the Rust function the game's hook runs,
/// over the machine and the table decoded from the entry's section
/// ([`run_rust_entry`]). `0x21d110` is the one the oracle met on
/// cyclotron-walk tick 1: `0x126000` (`SOUND_IMPULSE_ALLOCATE`, called from
/// `0x21d2af`, inside `0x21d110`) reads `[0x4e637c]`.
///
/// The sound entries that read guest state only (`0x125f10`, `0x125d60`,
/// `0x125360`, `0x125a90`, `0x1272c0`, `0x126660`, `0x127400`, `0x219430`,
/// `0x2194a0`) are not here: their lifted bodies run, and one that reads
/// the pool still faults with its address. `0x18c8c0` (the dialogue finish
/// callback) and the pool's other readers are reached only through the
/// entries above. A store that leaves guest memory later (the actor and
/// squad arrays, sim-rewrite.md section 5) joins this table with its entries.
static RUST_OWNED: &[RustOwned] = &[
    owned(&points::SOUND_START_RECORD, "instance pool, start pool, chooser"),
    owned(&points::SOUND_STARTS_UPDATE, "start pool"),
    owned(&points::SOUND_START_LAYER_NEW, "start pool"),
    owned(&points::SOUND_START_LAYER_PLAY, "start pool"),
    owned(&points::SOUND_START_LAYER_RUN, "start pool, instance pool"),
    owned(&points::SOUND_STOP_INSTANCE, "instance pool"),
    owned(&points::SOUND_STOP_ALL, "instance pool"),
    owned(&points::SOUND_STOP_FLAGS, "instance pool, start pool"),
    owned(&points::SOUND_MAP_DISPOSE, "instance, loop and start pools"),
    owned(&points::SOUND_BSP_LOADED, "instance pool"),
    owned(&points::SOUND_MANAGER_CREATE, "instance pool, channels"),
    owned(&points::SOUND_MANAGER_DISPOSE, "instance pool, channels"),
    owned(&points::SOUND_UPDATE, "instance and loop pools"),
    owned(&points::SOUND_LOOP_UPDATE, "loop pool"),
    owned(&points::SOUND_LOOP_SOURCE, "loop pool"),
    owned(&points::SOUND_CHOOSE, "chooser history"),
    owned(&points::SOUND_PICK, "chooser history"),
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
    /// Per physical byte: it holds a stale dead-stack byte (a frame's
    /// padding, which no code of the running row wrote), copied by a
    /// `rep movs`. Retail's dead frames hold what retail's earlier phases
    /// left, the Rust tick's what its own left; neither is a result of the
    /// tick, so a copy of it is not compared.
    junk: Vec<bool>,
    /// The dead stack, whose bytes the running row did not write are stale.
    dead: Range<u32>,
    /// The running step read a stale byte (at most 16 bytes at a time: a
    /// `rep movs` carries its bytes one by one, [`Machine::carry_junk`]).
    stale: bool,
    /// The registers holding a stale value: a store of their bytes is stale.
    gpr_taint: [bool; 8],
    xmm_taint: [bool; 8],
    taint: Vec<Vec<u8>>,
    /// Per byte of the dead stack: the call (its serial) whose frame held
    /// the byte when it was last written, `u32::MAX` when the tick has not
    /// written it.
    owner: Vec<u32>,
    /// The open calls, outermost first: (serial, the `esp` at its entry,
    /// where the return address is). A stack address belongs to the
    /// innermost call whose entry `esp` is at or above it.
    frames: Vec<(u32, u32)>,
    serial: u32,
}

impl<'a> Machine<'a> {
    fn new(ram: &[u8], maps: &'a [Mapping]) -> Self {
        Machine { ram: ram.to_vec(), maps, writer: vec![NONE; ram.len() / 4], row: BODY, junk: vec![false; ram.len()], dead: 0..0, stale: false, gpr_taint: [false; 8], xmm_taint: [false; 8], taint: Vec::new(), owner: Vec::new(), frames: Vec::new(), serial: 0 }
    }

    /// The dead stack is `dead`: its bytes are not yet written.
    fn set_dead(&mut self, dead: Range<u32>) {
        self.owner = vec![u32::MAX; (dead.end - dead.start) as usize];
        self.dead = dead;
    }

    /// `len` bytes at `addr` were written by the open call that holds them.
    fn note_owner(&mut self, addr: u32, len: usize) {
        let frame = self.frame_of(addr);
        for a in addr..addr.saturating_add(len as u32) {
            if self.dead.contains(&a) {
                self.owner[(a - self.dead.start) as usize] = frame;
            }
        }
    }

    /// A call is entered with `esp` at its return address.
    fn enter(&mut self, esp: u32) {
        self.serial += 1;
        self.frames.push((self.serial, esp));
    }

    fn leave(&mut self) {
        self.frames.pop();
    }

    /// The open call whose frame holds the stack address.
    fn frame_of(&self, addr: u32) -> u32 {
        self.frames.iter().rev().find(|&&(_, e)| addr <= e).map_or(0, |f| f.0)
    }

    /// The physical span of `addr..addr + len` when it lies in one mapping
    /// that allows `need` (bit 0 read, bit 1 write).
    fn span(&self, addr: u32, len: usize, need: u8) -> Option<usize> {
        let (p, m) = parity_trace::translate(self.maps, addr)?;
        let room = (m.virtual_start as u64 + m.len as u64) - addr as u64;
        (m.perms & need == need && len as u64 <= room && p as usize + len <= self.ram.len()).then_some(p as usize)
    }

    /// After a copy of `len` bytes from `src` to `dst`: the destination
    /// bytes are stale where the source's were, or where the source is dead
    /// stack that the running row did not write.
    fn carry_junk(&mut self, src: u32, dst: u32, len: u32) {
        for i in 0..len {
            let (Some(s), Some(d)) = (self.byte(src.wrapping_add(i), 1), self.byte(dst.wrapping_add(i), 2)) else { continue };
            self.junk[d] = self.stale_byte(src.wrapping_add(i)) && self.byte(src.wrapping_add(i), 1) == Some(s);
        }
    }

    /// A byte the tick did not produce: a copy of one, or dead stack the
    /// running row did not write.
    fn stale_byte(&self, addr: u32) -> bool {
        self.byte(addr, 1).is_some_and(|p| self.junk[p] || (self.dead.contains(&addr) && self.owner[(addr - self.dead.start) as usize] != self.frame_of(addr)))
    }

    /// After a step: the registers it changed hold a stale value if it read
    /// one, and a fresh one if it did not. The values of the stale ones, for
    /// the stores that carry them ([`Machine::stale_store`]).
    fn taint_registers(&mut self, gpr: &[u32; 8], xmm: &[u128; 8], before_gpr: &[u32; 8], before_xmm: &[u128; 8]) {
        for i in 0..8 {
            if gpr[i] != before_gpr[i] {
                self.gpr_taint[i] = self.stale;
            }
            if xmm[i] != before_xmm[i] {
                self.xmm_taint[i] = self.stale;
            }
        }
        self.stale = false;
        self.taint.clear();
        for i in 0..8 {
            if self.gpr_taint[i] {
                self.taint.push(gpr[i].to_le_bytes().to_vec());
            }
            if self.xmm_taint[i] {
                self.taint.push(xmm[i].to_le_bytes().to_vec());
            }
        }
    }

    /// A store of up to 16 bytes is stale when its step read a stale byte or
    /// it stores a stale register's bytes.
    fn stale_store(&self, data: &[u8]) -> bool {
        data.len() <= 16 && (self.stale || (data.len() >= 4 && self.taint.iter().any(|t| t.starts_with(data))))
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
        read(self, addr, buf)?;
        if buf.len() <= 16 && !self.stale && (0..buf.len() as u32).any(|i| self.stale_byte(addr.wrapping_add(i))) {
            self.stale = true;
        }
        Ok(())
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        if data.is_empty() {
            return Ok(());
        }
        let stale = self.stale_store(data);
        if let Some(p) = self.span(addr, data.len(), 2) {
            self.ram[p..p + data.len()].copy_from_slice(data);
            self.junk[p..p + data.len()].fill(stale);
            self.note_owner(addr, data.len());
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
            self.junk[p] = stale;
            self.writer[p / 4] = self.row;
        }
        self.note_owner(addr, data.len());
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
    sound: &mut Sound,
    regs: [u32; 8],
    entry: u32,
    limit: u64,
) -> Result<u64, Stopped> {
    let mut cpu = Cpu { gpr: regs, eip: entry, eflags: 0x2, mxcsr: MXCSR, fs_base: setup.fs_base, ..Default::default() };
    cpu.x87.control = X87_CONTROL;
    run_cpu(code, m, rows, setup, sound, cpu, limit).map(|(steps, _)| steps)
}

/// Where a stop is: the open calls (callee, call site), the row and the
/// registers.
fn stopped(rows: &Rows, what: String, calls: &[(u32, u32)], row: u16, regs: [u32; 8]) -> Stopped {
    let chain: Vec<String> = calls.iter().rev().take(8).map(|(f, c)| format!("{f:#x} from {c:#x}")).collect();
    Stopped(format!(
        "{what}, in row {}; regs eax..edi {:x?}; calls (innermost first) [{}]",
        rows.name(row),
        regs,
        chain.join(", ")
    ))
}

/// [`run_lifted`] from a CPU: to the return of the function it enters, the
/// steps and the CPU as it returned.
fn run_cpu(
    code: &mut dyn Code,
    m: &mut Machine,
    rows: &mut Rows,
    setup: &Setup,
    sound: &mut Sound,
    cpu: Cpu,
    limit: u64,
) -> Result<(u64, Cpu), Stopped> {
    let open = m.frames.len();
    m.enter(cpu.gpr[4]);
    let out = run_cpu_in(code, m, rows, setup, sound, cpu, limit);
    m.frames.truncate(open);
    out
}

fn run_cpu_in(
    code: &mut dyn Code,
    m: &mut Machine,
    rows: &mut Rows,
    setup: &Setup,
    sound: &mut Sound,
    mut cpu: Cpu,
    limit: u64,
) -> Result<(u64, Cpu), Stopped> {
    let users = sim_tick::local_users(&View(m));
    // The seed words, and their writers, as a presentation phase found them.
    let seeds = guest_layout::global::RANDOM_SEEDS.base;
    let mut held: Option<[(u32, u32, u16); 2]> = None;
    let mut depth = 0u32;
    // The open calls (callee, call site), for naming where a fault is.
    let mut calls: Vec<(u32, u32)> = Vec::new();
    // `H2_SIM_PARITY_WATCH=<hex address>`: each lifted step that changes the word there, with its
    // step, registers and open calls, to find the code that wrote a differing byte.
    let watch: Option<u32> = std::env::var("H2_SIM_PARITY_WATCH").ok().and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok());
    if watch.is_some() {
        eprintln!("watch: run begins");
    }
    for steps in 0..limit {
        let at = cpu.eip;
        let regs_now = cpu.gpr;
        let before = watch.and_then(|w| m.word(w));
        let (gpr_before, xmm_before) = (cpu.gpr, cpu.xmm);
        // A forward `rep movsd`/`rep movsb`: its source, destination and length, to carry stale bytes over.
        let rep = match m.word(at).map(|w| w & 0xffff) {
            Some(0xa5f3) if cpu.eflags & 0x400 == 0 => Some((regs_now[6], regs_now[7], regs_now[1].saturating_mul(4))),
            Some(0xa4f3) if cpu.eflags & 0x400 == 0 => Some((regs_now[6], regs_now[7], regs_now[1])),
            _ => None,
        };
        let flow = lifted::code::step(code, &mut cpu, m).map_err(|e| {
            let what = match e {
                StepError::NoCode(pc) => match setup.imports.get(&pc) {
                    Some(n) => format!("kernel import ordinal {n} ({pc:#010x}), which the oracle does not run"),
                    None => format!("no lifted code at {pc:#010x}"),
                },
                e => format!("{e} at {at:#010x}"),
            };
            stopped(rows, what, &calls, m.row, regs_now)
        })?;
        if let Some((src, dst, len)) = rep.filter(|r| r.2 > 0 && r.2 <= 0x10_0000) {
            m.carry_junk(src, dst, len);
        }
        m.taint_registers(&cpu.gpr, &cpu.xmm, &gpr_before, &xmm_before);
        if let (Some(w), Some(b)) = (watch, before) {
            if m.word(w) != Some(b) {
                let chain: Vec<String> = calls.iter().rev().take(6).map(|(f, c)| format!("{f:#x}<{c:#x}")).collect();
                eprintln!("watch {w:#x}: step {steps} {b:#x} -> {:#x} at {at:#x} regs {:x?} calls [{}]", m.word(w).unwrap_or(0), regs_now, chain.join(" "));
            }
        }
        // A call into an entry over a Rust-owned store is not run lifted:
        // the Rust entry runs over the trace's table.
        if let Flow::Call { target, continuation } = flow {
            if let Some(r) = rust_owned(target) {
                if let Err(why) = run_rust_entry(code, m, rows, setup, sound, &mut cpu, target, continuation, limit) {
                    calls.push((target, continuation));
                    let what = format!("{} ({target:#010x}), run as the Rust entry over the trace's sound table ({}): {why}", r.point.name, r.store);
                    return Err(stopped(rows, what, &calls, m.row, regs_now));
                }
                continue;
            }
        }
        // The lightmap sampler is the Rust port in the game: not run lifted.
        if let Flow::Call { target: lightmap::SAMPLE, continuation } = flow {
            if let Err(why) = lightmap::run(m, rows, &mut cpu, continuation) {
                calls.push((lightmap::SAMPLE, continuation));
                let what = format!("the lightmap sampler (0x000d1e10), run as the Rust port over the map's lightmap store: {why}");
                return Err(stopped(rows, what, &calls, m.row, regs_now));
            }
            continue;
        }
        match flow {
            Flow::Call { target, continuation } => {
                calls.push((target, continuation));
                m.enter(cpu.gpr[4]);
            }
            Flow::Return { .. } => {
                calls.pop();
                m.leave();
            }
            _ => {}
        }
        match flow {
            Flow::Call { target, continuation } if depth == 0 && Rows::presentation(target) && users == 0 => {
                // Not called with no local user: back to the body.
                m.leave();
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
            Flow::Return { .. } if depth == 0 => return Ok((steps + 1, cpu)),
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

/// The lightmap sampler `0x000d1e10`, as the game runs it. The hook
/// (`sim_bridge::sim_lightmap`) answers every caller with the Rust port
/// over a store of the map's lightmap, read from the map file. The lifted
/// body reads the lightmap through the D3D device (`[0x407488]`, never
/// made: `0x000d30d0` -> `0x0001d2f0` -> `0x003fdb20` faults reading
/// `[device + 0x1a14]`) and the render's caches, which the game's tick
/// does not run. The oracle runs the same port over the trace's memory
/// and a store loaded from the disc's map of the trace.
mod lightmap {
    use super::*;
    use engine::sim_lightmap::{self as lm, Store, View, sample};
    use runtime::GuestFault;
    use runtime::guest::{Access, FaultReason};
    use std::io::{Read, Seek, SeekFrom};

    pub const SAMPLE: u32 = lm::SAMPLE;
    const MAP_NAME: u32 = guest_layout::global::CACHE_MAP_NAME.base;

    /// The structure the store was loaded for: bsp, lightmap, checksum, map.
    type Key = (u32, u32, u32, String);

    static STORE: Mutex<Option<(Key, Arc<Store>)>> = Mutex::new(None);

    fn fault(addr: u32, write: bool) -> GuestFault {
        GuestFault {
            addr,
            len: 1,
            access: if write { Access::Write } else { Access::Read },
            reason: FaultReason::Unmapped,
        }
    }

    /// The machine as the port's memory.
    impl sim_collision_bridge::glue::Memory for Machine<'_> {
        fn read_bytes(&self, addr: u32, dst: &mut [u8], _: u32) -> Result<(), GuestFault> {
            read(self, addr, dst).map_err(|f| fault(f.addr, false))
        }
        fn write_bytes(&mut self, addr: u32, src: &[u8], _: u32) -> Result<(), GuestFault> {
            <Machine<'_> as Memory>::write(self, addr, src).map_err(|f| fault(f.addr, true))
        }
        fn physical_read(&self, addr: u32, len: usize) -> Option<u32> {
            self.span(addr, len, 1).map(|p| p as u32)
        }
    }

    /// The disc's map files of one map, read at raw pointers.
    struct Disc {
        iso: std::path::PathBuf,
        /// Local, main menu, shared, single player shared: (offset, length).
        spans: [Option<(u64, u64)>; 4],
    }

    impl Disc {
        fn open(name: &str) -> Result<Disc, String> {
            let iso = std::env::var_os("H2_DISC")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"));
            let file = std::fs::File::open(&iso).map_err(|e| format!("{}: {e}", iso.display()))?;
            let mut x = xiso::Xiso::open(std::io::BufReader::new(file)).map_err(|e| e.to_string())?;
            let entries = x.entries().map_err(|e| e.to_string())?;
            let part = x.partition_offset();
            let span = |n: &str| {
                entries
                    .iter()
                    .find(|e| e.path.trim_start_matches('/').eq_ignore_ascii_case(n))
                    .map(|e| (part + u64::from(e.sector) * xiso::SECTOR, u64::from(e.size)))
            };
            Ok(Disc {
                spans: [
                    span(&format!("maps/{name}.map")),
                    span("maps/mainmenu.map"),
                    span("maps/shared.map"),
                    span("maps/single_player_shared.map"),
                ],
                iso,
            })
        }
    }

    impl lm::RawFiles for Disc {
        fn bind(&mut self, _: &runtime::Guest) {}

        fn read_raw(&mut self, pointer: u32, size: u32) -> Result<Vec<u8>, String> {
            let p = map::RawPointer::decode(pointer).ok_or("the raw pointer is 0xffffffff")?;
            let slot = match p.file {
                map::ResourceFile::Local => 0,
                map::ResourceFile::MainMenu => 1,
                map::ResourceFile::Shared => 2,
                map::ResourceFile::SinglePlayerShared => 3,
            };
            let (base, len) = self.spans[slot].ok_or("the disc has no such map file")?;
            if u64::from(p.offset) + u64::from(size) > len {
                return Err(format!("{size} bytes at {:#x} run past the file", p.offset));
            }
            let mut f = std::fs::File::open(&self.iso).map_err(|e| e.to_string())?;
            f.seek(SeekFrom::Start(base + u64::from(p.offset))).map_err(|e| e.to_string())?;
            let mut v = vec![0; size as usize];
            f.read_exact(&mut v).map_err(|e| e.to_string())?;
            Ok(v)
        }
    }

    fn word(m: &Machine, a: u32) -> Result<u32, String> {
        m.word(a).ok_or_else(|| format!("{a:#010x} does not read"))
    }

    /// The store for the structure the machine has active, loaded at the
    /// first sample of it.
    fn store(m: &Machine) -> Result<Arc<Store>, String> {
        let (bsp, ltmp) = (word(m, 0x004e_0348)?, word(m, 0x004e_0344)?);
        if bsp == 0 || ltmp == 0 {
            return Err("no structure and lightmap are active".into());
        }
        let mut name = [0u8; 32];
        read(m, MAP_NAME, &mut name).map_err(|f| format!("the map name at {:#x} does not read", f.addr))?;
        let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        let name = String::from_utf8_lossy(&name[..end]).into_owned();
        let key: Key = (bsp, ltmp, word(m, bsp + 8)?, name.clone());
        let mut held = STORE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((k, s)) = &*held {
            if *k == key {
                return Ok(Arc::clone(s));
            }
        }
        let mut disc = Disc::open(&name)?;
        let store = lm::load(&*m, bsp, ltmp, |pointer, size| lm::RawFiles::read_raw(&mut disc, pointer, size))?;
        // The blocks a sample asks for later (a model's) read through the
        // same files.
        lm::set_raw_files(Box::new(Disc::open(&name)?));
        let store = Arc::new(store);
        *held = Some((key, Arc::clone(&store)));
        Ok(store)
    }

    /// The sampler at its entry (the call made, `eip` at the target): the
    /// port over the store, its writes outside the store's window, `eax`
    /// and the return, as the hook's `answer` leaves them.
    pub fn run(m: &mut Machine, rows: &mut Rows, cpu: &mut Cpu, continuation: u32) -> Result<(), String> {
        let store = store(m)?;
        let esp = cpu.gpr[4];
        let mut args = [0u32; 4];
        for (i, a) in args.iter_mut().enumerate() {
            *a = word(m, esp.wrapping_add(4 + 4 * i as u32))?;
        }
        let sampled = sample::sample(&View::new(&*m, &store), args).map_err(|e| format!("{e}"))?;
        let kept = m.row;
        m.row = rows.of(SAMPLE);
        for (addr, bytes) in sampled.writes.iter().filter(|(a, _)| !lm::is_token(*a)) {
            if let Err(f) = <Machine<'_> as Memory>::write(m, *addr, bytes) {
                m.row = kept;
                return Err(format!("its write at {:#010x} does not land", f.addr));
            }
        }
        m.row = kept;
        cpu.eip = continuation;
        cpu.gpr[0] = sampled.eax;
        cpu.gpr[4] = esp.wrapping_add(4 + 0x10);
        Ok(())
    }
}

/// The machine as `GuestMemory`, for a Rust entry to run on: the same
/// translation and the same all-or-nothing writes as the lifted code gets,
/// with the writing row on the words it writes.
impl GuestMemory for Machine<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), guest_layout::memory::MemFault> {
        read(self, addr, buf).map_err(|f| guest_layout::memory::MemFault { addr: f.addr, len: buf.len() as u32, write: false })
    }
    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), guest_layout::memory::MemFault> {
        <Machine<'_> as Memory>::write(self, addr, data)
            .map_err(|f| guest_layout::memory::MemFault { addr: f.addr, len: data.len() as u32, write: true })
    }
}

/// The sound table over one tick: the Rust sound entries the oracle runs
/// share it, as the game's hooks share the process's table. It starts as
/// the table the trace records at the tick's entry
/// ([`parity_trace::SoundSection`]) and is compared with the one the Rust
/// tick left ([`compare_sound`]).
struct Sound {
    table: sound_entries::Shared,
    /// The tick's mappings, leaked once so a [`Machine`] can move into a
    /// `Cx` (which holds its memory for `'static`). A few hundred bytes a
    /// tick, in a test process.
    maps: Option<&'static [Mapping]>,
}

impl Sound {
    /// The table the section holds; no bytes is an empty table. The table
    /// reads its tags and levels from the machine at each call, as the
    /// game's does.
    fn new(section: &SoundSection) -> Result<Sound, String> {
        let mut table = sound_entries::Table::guest();
        if !section.bytes.is_empty() {
            let sounds = Sounds::decode(section.version, &section.bytes).map_err(|e| {
                format!("the trace's sound section (version {}, {} bytes) does not decode: {e}", section.version, section.bytes.len())
            })?;
            table.restore(sounds);
        }
        Ok(Sound { table: Arc::new(Mutex::new(table)), maps: None })
    }

    /// The table's snapshot section bytes now.
    fn encode(&self) -> Vec<u8> {
        sound_entries::lock(&self.table).sounds.encode()
    }

    fn maps(&mut self, maps: &[Mapping]) -> &'static [Mapping] {
        *self.maps.get_or_insert_with(|| Box::leak(maps.to_vec().into_boxed_slice()))
    }
}

/// A call into the Rust-owned entry at `target`, as the game's hook runs
/// it: the same `entries::run` over the table, with the CPU's registers
/// as the hook's entry registers. The CPU then returns as the hook
/// returns: `eax`, `esp` past the return address and the argument bytes
/// the entry pops, and `esi` or `xmm0` where the entry sets them.
#[allow(clippy::too_many_arguments)]
fn run_rust_entry(
    code: &mut dyn Code,
    m: &mut Machine,
    rows: &mut Rows,
    setup: &Setup,
    sound: &mut Sound,
    cpu: &mut Cpu,
    target: u32,
    continuation: u32,
    limit: u64,
) -> Result<(), String> {
    let entry = sound_entries::ENTRIES
        .iter()
        .find(|e| e.point.base == target)
        .ok_or_else(|| format!("the sound table installs no entry at {target:#010x}"))?;
    let regs = Regs {
        eax: cpu.gpr[0],
        ecx: cpu.gpr[1],
        edx: cpu.gpr[2],
        ebx: cpu.gpr[3],
        esp: cpu.gpr[4],
        ebp: cpu.gpr[5],
        esi: cpu.gpr[6],
        edi: cpu.gpr[7],
        xmm0: cpu.xmm[0],
        xmm_hi: [cpu.xmm[3], cpu.xmm[4], cpu.xmm[5], cpu.xmm[6], cpu.xmm[7]],
        st0: None,
    };
    let table = Arc::clone(&sound.table);
    let make = move |cx: Cx| -> EntryFuture { Box::pin(sound_entries::run(cx, Arc::clone(&table), entry)) };
    let row = rows.of(target);
    let ret = drive(code, m, rows, setup, sound, regs, row, &make, limit)?;
    cpu.eip = continuation;
    cpu.gpr[0] = ret.eax;
    cpu.gpr[4] = cpu.gpr[4].wrapping_add(4 + u32::from(ret.pop));
    if let Some(esi) = ret.esi {
        cpu.gpr[6] = esi;
    }
    if let Some(x) = ret.xmm0 {
        cpu.xmm[0] = u128::from(x);
    }
    Ok(())
}

/// Runs an entry body to its return on the machine: the machine's RAM
/// moves into the body's `Cx` for the run and comes back after it, whatever
/// the body returned. A guest call the body makes runs lifted on the same
/// machine ([`guest_call`]), as the runtime's driver makes it. Writes the
/// body makes carry `row`.
#[allow(clippy::too_many_arguments)]
fn drive(
    code: &mut dyn Code,
    m: &mut Machine,
    rows: &mut Rows,
    setup: &Setup,
    sound: &mut Sound,
    regs: Regs,
    row: u16,
    make: &dyn Fn(Cx) -> EntryFuture,
    limit: u64,
) -> Result<gentry::Ret, String> {
    let kept = m.row;
    let owned = Machine { ram: std::mem::take(&mut m.ram), maps: sound.maps(m.maps), writer: std::mem::take(&mut m.writer), row, junk: std::mem::take(&mut m.junk), dead: m.dead.clone(), stale: false, gpr_taint: [false; 8], xmm_taint: [false; 8], taint: Vec::new(), owner: std::mem::take(&mut m.owner), frames: m.frames.clone(), serial: m.serial };
    let shared = Arc::new(Mutex::new(owned));
    let cx = Cx::new(Arc::clone(&shared), regs);
    let mut fut = make(cx.clone());
    let result = loop {
        match gentry::poll(&mut fut, &cx) {
            Step::Done(Ok(ret)) => break Ok(ret),
            Step::Done(Err(e)) => break Err(format!("the entry failed: {e}")),
            Step::Call(call) => {
                let mut g = shared.lock().unwrap_or_else(|e| e.into_inner());
                g.row = row;
                match guest_call(code, &mut g, rows, setup, sound, &regs, &call, limit) {
                    Ok(out) => gentry::resume(&cx, out),
                    Err(e) => break Err(e),
                }
            }
        }
    };
    drop(fut);
    drop(cx);
    let owned = match Arc::try_unwrap(shared) {
        Ok(mutex) => mutex.into_inner().unwrap_or_else(|e| e.into_inner()),
        Err(_) => panic!("the entry kept a handle on the machine's memory"),
    };
    m.ram = owned.ram;
    m.writer = owned.writer;
    m.junk = owned.junk;
    m.owner = owned.owner;
    m.serial = owned.serial;
    m.row = kept;
    result
}

/// One guest call of an entry body, run lifted: the registers the call
/// sets over the entry's, its arguments and a return address at the stack
/// the body reserved ([`GuestCall::esp`]), and the callee's registers
/// back. A call that loads the x87 stack or sets the MXCSR is not made.
#[allow(clippy::too_many_arguments)]
fn guest_call(
    code: &mut dyn Code,
    m: &mut Machine,
    rows: &mut Rows,
    setup: &Setup,
    sound: &mut Sound,
    entry: &Regs,
    call: &GuestCall,
    limit: u64,
) -> Result<Regs, String> {
    let target = call.target;
    if !call.x87.is_empty() || call.mxcsr.is_some() {
        return Err(format!("its guest call to {target:#010x} loads the x87 stack or sets the MXCSR, which the oracle does not do"));
    }
    let esp = call.esp(entry.esp);
    for (i, v) in std::iter::once(&GUEST_CALL_RETURN).chain(&call.args).enumerate() {
        let at = esp.wrapping_add(4 * i as u32);
        Memory::write(m, at, &v.to_le_bytes())
            .map_err(|f| format!("its guest call to {target:#010x}: the stack at {:#010x} does not write", f.addr))?;
    }
    let mut cpu = Cpu { eip: target, eflags: 0x2, mxcsr: MXCSR, fs_base: setup.fs_base, ..Default::default() };
    cpu.x87.control = X87_CONTROL;
    cpu.gpr = [
        call.eax.unwrap_or(entry.eax),
        call.ecx.unwrap_or(entry.ecx),
        call.edx.unwrap_or(entry.edx),
        call.ebx.unwrap_or(entry.ebx),
        esp,
        entry.ebp,
        call.esi.unwrap_or(entry.esi),
        call.edi.unwrap_or(entry.edi),
    ];
    cpu.xmm[0] = call.xmm0.unwrap_or(entry.xmm0);
    cpu.xmm[1] = call.xmm1.unwrap_or(0);
    cpu.xmm[2] = call.xmm2.unwrap_or(0);
    for n in 0..5 {
        cpu.xmm[3 + n] = call.xmm_hi[n].unwrap_or(entry.xmm_hi[n]);
    }
    let kept = m.row;
    m.row = rows.of(target);
    let out = run_cpu(code, m, rows, setup, sound, cpu, limit);
    m.row = kept;
    let (_, cpu) = out.map_err(|Stopped(why)| format!("its guest call to {target:#010x}: {why}"))?;
    Ok(Regs {
        eax: cpu.gpr[0],
        ecx: cpu.gpr[1],
        edx: cpu.gpr[2],
        ebx: cpu.gpr[3],
        esp: cpu.gpr[4],
        ebp: cpu.gpr[5],
        esi: cpu.gpr[6],
        edi: cpu.gpr[7],
        xmm0: cpu.xmm[0],
        xmm_hi: [cpu.xmm[3], cpu.xmm[4], cpu.xmm[5], cpu.xmm[6], cpu.xmm[7]],
        st0: None,
    })
}

/// The return address of an entry's guest call: the lifted callee's `ret`
/// at depth 0 ends the run, so nothing runs there.
const GUEST_CALL_RETURN: u32 = 0xffff_fff0;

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
    // The Havok heap (`sim_havok::heap`): `[0x479888]` is its base, its
    // usable size the word 8 below (retail's `0x105470` or a raised limit's).
    if let Some(h) = m.word(0x0047_9888).filter(|&h| h != 0) {
        let size = m.word(h.wrapping_sub(8)).unwrap_or(0x0010_5470);
        out.push(Region { start: h, end: h.saturating_add(size), label: "havok heap".into(), element: None });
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
            if rust[i] != got[i] && !in_dead(phys) && !m.junk[phys] {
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
                "sim-parity-diff\t{:#010x}\t{}\t{}\tlifted {}\trust {}\tentry {}",
                diffs[i].0,
                j - i,
                owner(regions, m.maps, diffs[i].0),
                hex(&|p| m.ram[p]),
                hex(&|p| rust_byte(p)),
                hex(&|p| entry[p]),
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
    m.set_dead(dead.clone());
    let regions = regions(&m, xbe);
    sim_bridge::sim_sound::frame_clock::set_offset(tick.frame_offset);
    let mut sound = match Sound::new(&tick.sound_entry) {
        Ok(s) => s,
        Err(e) => return Outcome::Oracle(e),
    };
    if let Err(Stopped(why)) = run_lifted(code, &mut m, rows, setup, &mut sound, tick.regs, start, limit) {
        return Outcome::Oracle(why);
    }
    let table = compare_sound(&sound, tick);
    match (compare(&m, entry, tick, &dead, scratch, rows, &regions), table) {
        (None, None) => Outcome::Same,
        (None, Some(t)) => Outcome::Differs(t),
        (Some(mut d), t) => {
            if t.is_some() && !d.owners.iter().any(|o| o == SOUND_OWNER) {
                d.owners.push(SOUND_OWNER.to_owned());
            }
            Outcome::Differs(d)
        }
    }
}

/// The owner a difference in the sound table is reported under.
const SOUND_OWNER: &str = "sound-table";

/// The oracle's table after the tick against the section the Rust tick
/// left: the first differing byte of the encode, as the address.
/// A trace with no section on either side has no table to compare.
fn compare_sound(sound: &Sound, tick: &Tick) -> Option<Divergence> {
    if tick.sound_entry.bytes.is_empty() && tick.sound_exit.bytes.is_empty() {
        return None;
    }
    let (oracle, rust) = (sound.encode(), &tick.sound_exit.bytes);
    if oracle == *rust {
        return None;
    }
    let at = oracle.iter().zip(rust).position(|(a, b)| a != b).unwrap_or(oracle.len().min(rust.len()));
    let bytes = oracle.iter().zip(rust).filter(|(a, b)| a != b).count() + oracle.len().abs_diff(rust.len());
    // `H2_SIM_PARITY_DUMP=1`: both tables' live instances, decoded.
    if std::env::var_os("H2_SIM_PARITY_DUMP").is_some() {
        for (name, b) in [("lifted", &oracle), ("rust", rust)] {
            match Sounds::decode(Sounds::VERSION, b) {
                Ok(s) => {
                    for (h, i) in s.instances().iter() {
                        eprintln!("sim-parity-sound\t{name}\t{h:?}\t{i:?}");
                    }
                }
                Err(e) => eprintln!("sim-parity-sound\t{name}\tundecodable {e}"),
            }
        }
    }
    Some(Divergence {
        addr: at as u32,
        lifted: oracle.get(at).copied().unwrap_or(0),
        rust: rust.get(at).copied().unwrap_or(0),
        row: "rust sound entries".into(),
        rust_wrote: *rust != tick.sound_entry.bytes,
        owner: format!("{SOUND_OWNER} +{at:#x}"),
        bytes,
        owners: vec![SOUND_OWNER.to_owned()],
    })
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
#[ignore = "needs H2_XBE and captured traces (H2_SIM_PARITY_DIR, else the cache's sim-parity)"]
fn sim_parity_over_traces() {
    // No silent pass: with no traces to check the test fails.
    let dir = std::env::var_os("H2_SIM_PARITY_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| host_dirs::cache().map(|c| c.join("sim-parity")))
        .expect("no H2_SIM_PARITY_DIR and no cache directory");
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
    assert!(
        !files.is_empty(),
        "no .h2pt traces in {} (H2_SIM_PARITY_ONLY {only:?}): capture them with scripts/sim-parity-capture.sh",
        dir.display()
    );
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
    one_tick_sound(rust, &SoundSection::default(), &SoundSection::default())
}

/// [`one_tick`] with the sound table's sections at the entry and exit.
fn one_tick_sound(rust: u32, sound_entry: &SoundSection, sound_exit: &SoundSection) -> Trace {
    let maps = vec![Mapping { virtual_start: 0, len: RAM as u32, physical_start: 0, perms: 7 }];
    let header = parity_trace::Header { map: "test".into(), scenario: "store".into(), name: "t".into(), ticks_wanted: 1 };
    let mut r = parity_trace::Recorder::new(Vec::new(), &header, RAM).unwrap();
    let mut ram = vec![0u8; RAM];
    ram[ESP as usize..ESP as usize + 4].copy_from_slice(&0xdead_0000u32.to_le_bytes());
    r.entry(&ram, &maps, 7, 0, [0, 0, 0, 0, ESP, 0, 0, 0], sound_entry).unwrap();
    ram[STORE as usize..STORE as usize + 4].copy_from_slice(&rust.to_le_bytes());
    r.exit(&ram, 8, sound_exit).unwrap();
    parity_trace::read(&r.finish().unwrap()[..]).unwrap()
}

fn run_one(rust: u32) -> Outcome {
    run_one_with(rust, &[])
}

/// [`run_one`] with `scratch` declared dead.
fn run_one_with(rust: u32, scratch: &[Range<u32>]) -> Outcome {
    run_trace(&one_tick(rust), scratch)
}

/// The one tick of `trace` against the assembled body.
fn run_trace(trace: &Trace, scratch: &[Range<u32>]) -> Outcome {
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
    let all: Vec<_> = DEAD_SCRATCH.iter().chain(OTHER_THREADS).collect();
    for (i, (a, _)) in all.iter().enumerate() {
        for (b, _) in &all[i + 1..] {
            assert!(a.end <= b.start || b.end <= a.start, "{a:?} overlaps {b:?}");
        }
    }
    for (r, why) in all {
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
    let mut sound = Sound::new(&SoundSection::default()).expect("an empty table");
    let r = run_lifted(&mut asm, &mut m, &mut Rows::new(), &setup, &mut sound, [0, 0, 0, 0, ESP, 0, 0, 0], BASE, 1000);
    (r, m.ram)
}

fn word_at(ram: &[u8], addr: u32) -> u32 {
    u32::from_le_bytes(ram[addr as usize..addr as usize + 4].try_into().unwrap())
}

/// A call into a Rust-owned entry runs the Rust entry: there is no code at
/// `0x219c30` or `0x126400`, so what comes back is the Rust body's answer
/// and the argument bytes it pops.
#[test]
fn a_call_into_a_rust_owned_entry_runs_the_rust_entry() {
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
    r.expect("the Rust entry ran");
    assert_eq!(word_at(&ram, STORE), 0, "the Rust body's eax");
    assert_eq!(word_at(&ram, STORE + 4), ESP, "its four argument bytes and the return address are popped");

    // mov eax, 7; call SOUND_STOP_ALL; mov [STORE], eax; ret. The Rust
    // body reads the sound globals, which this machine does not map: it
    // does nothing, returns 0 and pops no arguments.
    let mut code = vec![0x90u8; 0x20];
    code[0..5].copy_from_slice(&[0xb8, 7, 0, 0, 0]);
    call(&mut code, 5, points::SOUND_STOP_ALL.base);
    code[10] = 0xa3;
    code[11..15].copy_from_slice(&STORE.to_le_bytes());
    code[15] = 0xc3;
    let (r, ram) = run_body(&code);
    r.expect("the Rust entry ran");
    assert_eq!(word_at(&ram, STORE), 0, "the Rust body's eax, not the 7 the body set");
}

/// An entry body runs on the machine: its writes land in the RAM with the
/// row it was given, its guest calls run lifted on the same machine with
/// their arguments and return their registers, and the machine comes
/// back whole. A body that fails, or a call the oracle cannot make, is
/// named.
#[test]
fn an_entry_body_runs_on_the_machine_and_its_guest_calls_run_lifted() {
    let maps = vec![Mapping { virtual_start: 0, len: RAM as u32, physical_start: 0, perms: 7 }];
    let mut ram = vec![0u8; RAM];
    ram[ESP as usize..ESP as usize + 4].copy_from_slice(&0xdead_0000u32.to_le_bytes());
    // 0x1100: mov eax, [esp + 4]; add eax, 5; ret
    let mut bytes = vec![0x90u8; 0x110];
    bytes[0x100..0x108].copy_from_slice(&[0x8b, 0x44, 0x24, 0x04, 0x83, 0xc0, 0x05, 0xc3]);
    let mut asm = lifted::code::Assembled::new(BASE, &bytes);
    let setup = Setup { fs_base: 0, imports: HashMap::new() };
    let regs = Regs { esp: ESP, ..Regs::default() };
    let row = 5;

    let make = |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            let r = cx.call(GuestCall::new(0x1100).args([37])).await?;
            cx.write(|m| m.set_u32(STORE, r.eax))?;
            Ok(gentry::Ret::new(r.eax, 4))
        })
    };
    let mut m = Machine::new(&ram, &maps);
    m.row = 9;
    let mut sound = Sound::new(&SoundSection::default()).unwrap();
    let ret = drive(&mut asm, &mut m, &mut Rows::new(), &setup, &mut sound, regs, row, &make, 1000).expect("the body returns");
    assert_eq!((ret.eax, ret.pop), (42, 4), "the lifted callee's answer comes back through the call");
    assert_eq!(word_at(&m.ram, STORE), 42, "the body's write is in the machine's RAM");
    assert_eq!(m.writer[STORE as usize / 4], row, "and carries the row the body ran under");
    assert_eq!((m.ram.len(), m.writer.len(), m.row), (RAM, RAM / 4, 9), "the machine comes back whole");
    assert_eq!(word_at(&m.ram, ESP - 8 + 4), 37, "the call's argument was pushed where the body reserved");

    let fails = |_: Cx| -> EntryFuture { Box::pin(async { Err::<gentry::Ret, _>(gentry::EntryError::Stalled) }) };
    let why = drive(&mut asm, &mut m, &mut Rows::new(), &setup, &mut sound, regs, row, &fails, 1000).expect_err("a failing body");
    assert!(why.contains("the entry failed"), "{why}");
    assert_eq!(m.ram.len(), RAM, "the RAM is back after a failure");

    let mxcsr = |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            cx.call(GuestCall::new(0x1100).mxcsr(0, 0)).await?;
            Ok(gentry::Ret::new(0, 0))
        })
    };
    let why = drive(&mut asm, &mut m, &mut Rows::new(), &setup, &mut sound, regs, row, &mxcsr, 1000).expect_err("an MXCSR call");
    assert!(why.contains("MXCSR"), "{why}");
    assert_eq!(m.ram.len(), RAM);

    let nowhere = |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            cx.call(GuestCall::new(0x9000)).await?;
            Ok(gentry::Ret::new(0, 0))
        })
    };
    let why = drive(&mut asm, &mut m, &mut Rows::new(), &setup, &mut sound, regs, row, &nowhere, 1000).expect_err("a call into nothing");
    assert!(why.contains("its guest call to 0x00009000") && why.contains("no lifted code"), "{why}");
}

fn section(bytes: &[u8]) -> SoundSection {
    SoundSection { version: Sounds::VERSION, bytes: bytes.to_vec() }
}

/// The table the trace holds at the entry is the one the oracle starts
/// with, and the one it ends with is compared with the Rust tick's, as owner
/// `sound-table`: the first differing byte of the encode, whatever memory
/// says.
#[test]
fn the_sound_table_is_decoded_at_the_entry_and_compared_at_the_exit() {
    let empty = Sounds::new().encode();
    assert_eq!(Sound::new(&section(&empty)).unwrap().encode(), empty, "a table decodes and encodes to the same bytes");

    // The same table on both sides, and the lifted body's write matching.
    let out = run_trace(&one_tick_sound(1, &section(&empty), &section(&empty)), &[]);
    assert!(matches!(out, Outcome::Same), "{out:?}");

    // The Rust tick left a different table; memory agrees.
    let mut other = empty.clone();
    other[0] ^= 1;
    let Outcome::Differs(d) = run_trace(&one_tick_sound(1, &section(&empty), &section(&other)), &[]) else { panic!("the tables differ") };
    assert_eq!((d.addr, d.bytes, d.owner.as_str()), (0, 1, "sound-table +0x0"));
    assert_eq!((d.lifted, d.rust), (empty[0], other[0]));
    assert_eq!(d.owners, ["sound-table"]);
    assert!(d.rust_wrote);

    // Both differ: the memory difference is the first, the table an owner.
    let Outcome::Differs(d) = run_trace(&one_tick_sound(2, &section(&empty), &section(&other)), &[]) else { panic!("both differ") };
    assert_eq!(d.addr, STORE);
    assert!(d.owners.iter().any(|o| o == "sound-table"), "{:?}", d.owners);

    // A section that does not decode stops the oracle by name.
    let Outcome::Oracle(why) = run_trace(&one_tick_sound(1, &section(&[1, 2, 3]), &section(&empty)), &[]) else { panic!("an undecodable table") };
    assert!(why.contains("sound section") && why.contains("does not decode"), "{why}");

    // A trace with no section on either side has no table to compare.
    assert!(matches!(run_one(1), Outcome::Same));
}

/// Every row names an entry the sound table installs, once, and its store.
#[test]
fn the_rust_owned_table_holds_together() {
    for (i, a) in RUST_OWNED.iter().enumerate() {
        assert!(!a.store.is_empty(), "{}", a.point.name);
        assert!(RUST_OWNED[i + 1..].iter().all(|b| b.point.base != a.point.base), "{} twice", a.point.name);
        assert!(a.point.name.starts_with("SOUND_"), "{}", a.point.name);
    }
    for a in RUST_OWNED {
        assert!(sound_entries::ENTRIES.iter().any(|e| e.point.base == a.point.base), "{} is not an entry the sound table installs", a.point.name);
    }
    assert!(rust_owned(0x0021_d110).is_some() && rust_owned(0x0012_6000).is_none());
}
