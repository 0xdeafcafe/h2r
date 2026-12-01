//! The sim parity capture (docs/rewrites/sim-rewrite.md, "Verification
//! ladder", rung 2b): the machine's RAM at the entry and exit of the next
//! N Rust ticks, written as an [`engine::parity_trace`] for
//! `tests/sim_parity.rs` (engine) to run the lifted tick against.
//!
//! The driver's body ([`crate::tick`]) calls [`entry`] before the sim's
//! rows and [`exit`] after the frame's services, so a tick in the trace is
//! the part of the Rust tick that retail's `GAME_TICK` does: the envelope,
//! the 27 phases and the two services. The tick rows at the start and the
//! end, the node matrices and the sound phase fall between ticks, with the
//! input and the frame, in the next entry's delta.
//!
//! Each entry and exit also carries the sound table's snapshot section
//! ([`sound_section`]): the Rust-owned pools are no part of RAM.
//!
//! `sim.parity.capture` arms it ([`arm`]), `sim.parity.status` reads it
//! ([`status`]) and `sim.parity.stop` ends it early ([`stop`]). It reads
//! RAM and the sound table only; it writes nothing the game reads.

use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use engine::parity_trace::{Header, Mapping, Recorder, SoundSection};
use guest_layout::entry::Cx;
use guest_layout::memory::GuestMemory;

/// What to capture.
#[derive(Debug, Clone)]
pub struct Spec {
    pub path: PathBuf,
    pub header: Header,
}

/// The capture's state, for `sim.parity.status`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// A capture is armed or running.
    pub active: bool,
    pub path: Option<PathBuf>,
    pub name: Option<String>,
    /// Whole ticks written.
    pub ticks: u32,
    pub ticks_wanted: u32,
    /// Page bytes written.
    pub bytes: u64,
    /// The game tick count of the first tick in the trace.
    pub first_tick: Option<u32>,
    /// Why the last capture stopped short.
    pub error: Option<String>,
}

struct Capture {
    spec: Spec,
    recorder: Option<Recorder<BufWriter<File>>>,
    first_tick: Option<u32>,
}

static ACTIVE: AtomicBool = AtomicBool::new(false);
static CAPTURE: Mutex<Option<Capture>> = Mutex::new(None);
static LAST: Mutex<Status> = Mutex::new(Status {
    active: false,
    path: None,
    name: None,
    ticks: 0,
    ticks_wanted: 0,
    bytes: 0,
    first_tick: None,
    error: None,
});

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Arms a capture of the next `spec.header.ticks_wanted` ticks. Refused
/// while one runs.
pub fn arm(spec: Spec) -> Result<(), String> {
    if spec.header.ticks_wanted == 0 {
        return Err("ticks must be at least 1".into());
    }
    let mut c = lock(&CAPTURE);
    if c.is_some() {
        return Err("a parity capture is already running; sim.parity.stop ends it".into());
    }
    if let Some(dir) = spec.path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    *lock(&LAST) = Status {
        active: true,
        path: Some(spec.path.clone()),
        name: Some(spec.header.name.clone()),
        ticks_wanted: spec.header.ticks_wanted,
        ..Status::default()
    };
    *c = Some(Capture { spec, recorder: None, first_tick: None });
    ACTIVE.store(true, Ordering::Release);
    Ok(())
}

/// The running capture, or the last one.
pub fn status() -> Status {
    lock(&LAST).clone()
}

/// Ends the running capture: the ticks written so far are kept.
pub fn stop() -> Status {
    let c = lock(&CAPTURE).take();
    ACTIVE.store(false, Ordering::Release);
    if let Some(c) = c {
        finish(c, None);
    }
    status()
}

fn finish(c: Capture, error: Option<String>) {
    let mut last = lock(&LAST);
    last.active = false;
    last.first_tick = c.first_tick;
    if let Some(r) = c.recorder {
        last.ticks = r.ticks();
        last.bytes = r.bytes();
        if let Err(e) = r.finish() {
            last.error.get_or_insert(format!("{}: {e}", c.spec.path.display()));
        }
    }
    if let Some(e) = error {
        eprintln!("sim parity capture {}: {e}", c.spec.header.name);
        last.error = Some(e);
    }
}

fn mappings(g: &runtime::Guest) -> Vec<Mapping> {
    g.mappings()
        .iter()
        .map(|m| Mapping {
            virtual_start: m.virtual_start,
            len: m.len,
            physical_start: m.physical_start,
            perms: m.permissions.bits(),
        })
        .collect()
}

/// The sound table's snapshot section now: what the world's sound store
/// encodes (`crate::world::SoundStore`), for the oracle's sound entries.
fn sound_section(table: &crate::sim_sound::entries::Shared) -> SoundSection {
    SoundSection { version: sim_sound::instances::Sounds::VERSION, bytes: crate::sim_sound::entries::lock(table).sounds.encode() }
}

fn game_tick(m: &dyn GuestMemory) -> u32 {
    m.u32(guest_layout::points::GAME_TIME.base)
        .and_then(|t| m.u32(t.wrapping_add(engine::sim_tick::TIME_TICK)))
        .unwrap_or(0)
}

/// Runs `f` on the capture and the machine; a failure ends the capture.
fn with(cx: &Cx, f: impl FnOnce(&mut Capture, &runtime::Guest, u32) -> Result<bool, String>) {
    if !ACTIVE.load(Ordering::Acquire) {
        return;
    }
    let mut slot = lock(&CAPTURE);
    let Some(c) = slot.as_mut() else { return };
    let done = cx.read(|m| match m.machine() {
        Some(g) => f(c, g, game_tick(m)),
        None => Err("the tick's memory is not the machine's".into()),
    });
    match done {
        Ok(false) => {}
        Ok(true) => {
            let c = slot.take().expect("the capture");
            ACTIVE.store(false, Ordering::Release);
            finish(c, None);
        }
        Err(e) => {
            let c = slot.take().expect("the capture");
            ACTIVE.store(false, Ordering::Release);
            finish(c, Some(e));
        }
    }
}

/// The effects table to the arena, so the exit holds what the Rust tick did
/// to it. The effect walk (row 15) changes the Rust table only; the arena's
/// copy is written when a later guest row reads the store, and none after
/// the walk does, so the exit would show every effect the walk deleted still
/// live (melee on Lockout: slot 6, which retail deletes, in the arena at the
/// exit). A guest reader would have the table scattered by its seam; this is
/// that scatter, at the tick's end.
fn flush_effects(cx: &Cx) {
    let world = crate::world::lock(&crate::world::WORLD);
    let effects = sim_world::StoreSet::of(&[sim_world::StoreId::Effects]);
    if let Err(e) = cx.write(|m| crate::world::scatter_dirty(effects, &world, m)) {
        eprintln!("sim parity capture: the effects table did not scatter at the exit: {e:?}");
    }
}

/// The tick's entry, before the sim's rows.
pub fn entry(cx: &Cx, sound: &crate::sim_sound::entries::Shared) {
    let r = cx.entry();
    let regs = [r.eax, r.ecx, r.edx, r.ebx, r.esp, r.ebp, r.esi, r.edi];
    with(cx, |c, g, tick| {
        let ram = g.physical_ram();
        if c.recorder.is_none() {
            let file = File::create(&c.spec.path).map_err(|e| format!("{}: {e}", c.spec.path.display()))?;
            let r = Recorder::new(BufWriter::new(file), &c.spec.header, ram.len()).map_err(|e| e.to_string())?;
            c.recorder = Some(r);
            c.first_tick = Some(tick);
        }
        let rec = c.recorder.as_mut().expect("the recorder");
        rec.entry(ram, &mappings(g), tick, crate::sim_sound::frame_clock::offset(), regs, &sound_section(sound)).map_err(|e| e.to_string())?;
        Ok(false)
    });
}

/// The tick's exit, after the frame's services. Ends the capture at its
/// last tick.
pub fn exit(cx: &Cx, sound: &crate::sim_sound::entries::Shared) {
    if ACTIVE.load(Ordering::Acquire) {
        flush_effects(cx);
    }
    with(cx, |c, g, tick| {
        let Some(rec) = c.recorder.as_mut() else { return Ok(false) };
        rec.exit(g.physical_ram(), tick, &sound_section(sound)).map_err(|e| e.to_string())?;
        let mut last = lock(&LAST);
        last.ticks = rec.ticks();
        last.bytes = rec.bytes();
        last.first_tick = c.first_tick;
        Ok(rec.ticks() >= c.spec.header.ticks_wanted)
    });
}
