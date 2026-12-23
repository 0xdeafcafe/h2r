//! The HaloScript runtime of the running game: the Rust VM
//! (`hs::vm`, docs/formats/hs/hs_vm.md) owns the threads, frames, scenario
//! globals and the scheduler, in place of the guest's `0x002090a0`
//! (new-map initialisation) and `0x00209310` (the update).
//!
//! ```text
//! map attach ──▶ initialize(cx) ──▶ read scenario, catalog, image from memory
//!                                    pool setup, Vm::initialize
//! tick phase 8 ─▶ update(cx)     ──▶ Vm::update
//!                       │ Pass::Pending: mirror, provision, guest evaluator, answer, resume
//!                       ▼
//!                  guest pools mirror the VM (threads, global cells)
//! ```
//!
//! The VM runs inside one `Cx::write` segment at a time, over a
//! [`GuestEngine`]: the world queries it makes synchronously are answered
//! from guest memory in Rust. An engine-facing builtin with a Rust body
//! answers there; a hooked or rebound evaluator parks the pass
//! ([`hs_guest`]) and runs in the guest between segments; any other is a
//! named panic.
//!
//! | Query | Guest | Here |
//! |---|---|---|
//! | tick, tick rate, sleep gate | `[[0x510c54]+8]`, `+2`, `[0x4e6948]+0x1120` | [`GuestEngine::game_time`] and the next two |
//! | random seed | `[[0x4e7408]]` | loaded at the segment's start, stored at its end |
//! | object type | object `+0xaa` through `[0x4e0300]` | [`GuestEngine::object_type`] |
//! | object name | `0x000bb760` | [`GuestEngine::object_from_name`] |
//! | new object list | `0x001ded60`, `0x001dedb0` | [`GuestEngine::object_list_new`] |
//! | list references | `+4` of the 12-byte list record | [`GuestEngine::object_list_reference`] |
//! | external globals | `0x0020a2e0`, `0x0020a490` | [`GuestEngine::external_global_read`], [`GuestEngine::external_global_write`] |
//! | object marking | `0x0020a490` tail | [`GuestEngine::global_stored`] |
//! | AI object list | `0x00272ea0` | [`ai::object_list_from_ai`] |
//! | engine text | none | [`set_text_region`]: one guest slot per host string |
//!
//! The VM value is the truth; the guest's thread pool and global cells are
//! a view of it ([`hs_guest::mirror`], [`sync_globals`]).

mod ai;
mod animation;
mod builtins;
/// Whether the guest evaluates a builtin's evaluator (hooked, or bound by a
/// feature outside the retail range); a converted level's checks use it.
pub use builtins::runs_in_guest;
pub mod calls;
mod delete;
mod device_steps;
mod host;
mod light_link;
pub mod render_calls;
mod sound;
mod walkthrough;

/// Configure the local editor game before booting a campaign walkthrough.
pub fn set_editor_walkthrough() {
    sim_ai::lifecycle::set_walkthrough();
}
pub(crate) use builtins::volume_marker;

pub use animation::Animation;
pub use host::try_set_object_function;
pub use device_steps::Pending as DeviceWalk;
pub use light_link::Relink;
#[cfg(feature = "runtime-glue")]
pub use host::{eye, in_cinematic, resync_cinematic};
pub use builtins::{Outcome, after_delete as resume_rust_builtin_after_delete, evaluators as rust_evaluators, request_bsp_switch, run as run_rust_builtin};

use crate::hs_guest;
use crate::hs_object_lists::{self, LISTS, NODES};
use crate::hs_pool::{self, EXTERNALS, GLOBALS, THREADS};
use crate::hs_syntax;
use guest_layout::datum::{DatumArray, layout};
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::handle::DatumHandle;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hs::vm::{
    Answer, Category, Cell, Engine, EngineCall, EngineError, GuestText, HsType, Pass, PendingCall, Started, Store, StringRef,
    TextRef, Vm, VmImage, VmLimits,
};
use sim_script::{ScriptRuntime, Shared};
use hs::{Catalog, Scenario};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

/// `u8` `+0x29` of the thread pool header: cleared by the new-map body.
const THREADS_FLAG: u32 = 0x29;
/// The scenario tag index (`-1` with no scenario).
const SCENARIO_INDEX: u32 = 0x0046_86c0;
/// The word beside the scripts-on byte, `-1` after a new map.
const CURSOR: u32 = 0x004f_938c;
/// The object name table (`0x000bb760`) and its bound.
const OBJECT_NAMES: u32 = 0x004d_e2d0;
const OBJECT_NAME_LIMIT: i16 = 0x280;
/// The object datum array; an object's address is the element's `+8`.
const OBJECTS: u32 = 0x004e_0300;
/// An object's type byte, and its flags word that globals mark.
const TYPE: u32 = 0xaa;
const FLAGS: u32 = 4;
const MARKED: u32 = 0x1000_0000;
/// The external globals' variable descriptors: `[table + index * 4]`, with
/// the type at `+0` and the address of the engine variable at `+4`.
const EXTERNAL_TABLE: u32 = 0x0047_3468;
/// The guest's game globals (`+0xc` is the mode, `+0x1120` the sleep gate).
const GAME_GLOBALS: u32 = 0x004e_6948;
const MODE: u32 = 0xc;
const MODE_NO_SCRIPTS: u8 = 4;
const SLEEP_GATE: u32 = 0x1120;
/// An object list record: `+4` references, `+6` objects, `+8` first node.
const LIST: u32 = 12;
const REFERENCES: u32 = 4;
const COUNT: u32 = 6;
const FIRST: u32 = 8;
/// A list node: `+4` the object, `+8` the next node.
const NODE_OBJECT: u32 = 4;
const NODE_NEXT: u32 = 8;
/// Addresses below this hold the program's code.
const CODE_END: u32 = 0x0040_0000;
/// The word holding the address of the empty string.
const EMPTY_STRING: u32 = 0x0047_0010;
/// The new-map entry: the console path goes back through the guest's entry
/// so every hook on the point runs.
pub const GUEST_CALLS: &[u32] = &[
    points::HS_NEW_MAP.base,
    // The object delete a body asks for (`delete`): its callees.
    sim_objects::object_delete::callee::EXEMPT,
    sim_objects::object_delete::callee::REPORTED,
    sim_objects::object_delete::callee::REPORT,
    sim_objects::object_delete::callee::MARK,
    sim_objects::object_delete::callee::TYPE6,
    sim_objects::object_delete::callee::BODY,
    sim_objects::object_delete::callee::LINK,
    sim_objects::object_delete::callee::UNLINK,
    sim_objects::object_delete::callee::WAKE,
    sim_objects::object_delete::callee::CELLS,
    sim_objects::object_delete::callee::TAIL,
    // The light link a body's unhide asks for (`light_link`): its callees.
    sim_objects::light_link::addr::NAME,
    sim_objects::light_link::addr::C0840,
    sim_objects::light_link::addr::MARKER_FRAME,
    sim_objects::light_link::addr::MARKER_TRANSFORMS,
    sim_objects::light_link::addr::TRANSFORM_POINT,
    sim_objects::light_link::addr::C28B0,
    sim_objects::light_link::addr::SPHERE_CONTACT,
    sim_objects::light_link::addr::LOCATION,
    sim_objects::light_link::addr::OBJECT_LOCATION,
    sim_objects::light_link::addr::LIST_ADD,
    // The custom animation's start and stop (`animation`).
    0x0010_f1e0, 0x0010_f260, 0x0010_f430, 0x0010_fd40, 0x0011_4330, 0x0014_2a60, 0x001c_63f0,
    0x001c_b0d0, 0x001c_b490, 0x001c_cae0, 0x001d_aea0, 0x001d_d0b0, 0x000b_7290, 0x000b_7360,
    0x000b_75a0, 0x000b_77d0, 0x000b_8600, 0x000b_8840, 0x000b_8890, 0x000b_8bd0, 0x000b_9a50,
    0x000b_9b90, 0x000b_a350, 0x000b_a3d0, 0x000b_d020, 0x000c_d660,
    // The device group walk's triggers (`device_steps`): the effect and the
    // sound `0x107980` starts.
    device_steps::EFFECT_AT, device_steps::SOUND_ON_OBJECT,
];
/// What the feature declares: [`GUEST_CALLS`] and every call and callback
/// the builtin bodies hand the driver ([`sound::run`];
/// `sim_script::natives::GUEST_CALLS`). The evaluators that made those calls
/// are replaced, so an undeclared callee is left out of the lift and the
/// call interprets the original (docs/recompiler/emit/lift-pruning.md,
/// "Reachability").
pub fn guest_calls() -> impl Iterator<Item = &'static [u32]> {
    std::iter::once(GUEST_CALLS).chain(BUILTIN_GUEST_CALLS.iter().map(|&(_, calls)| calls))
}
/// The builtin bodies' guest calls and callbacks, by module.
pub use sim_script::natives::GUEST_CALLS as BUILTIN_GUEST_CALLS;
/// The scenario header's string-data address.
const STRINGS: u32 = 0x1b4;

/// Guest memory for the text the engine makes: a region of `SLOT`-byte
/// slots, slot `i` holding host string `i` (so a text's address follows from
/// its index alone, and survives a snapshot load).
static TEXT: Mutex<(u32, u32)> = Mutex::new((0, 0));
/// Bytes of one text slot, with its terminator.
const SLOT: u32 = 0x200;

/// Give the engine's text a region of guest memory (`len` bytes at `base`),
/// once, when the feature is built.
pub fn set_text_region(base: u32, len: u32) {
    *TEXT.lock().unwrap_or_else(|e| e.into_inner()) = (base, len);
}

/// The guest address of host string `index`, its text written there. The
/// empty string is the engine's own.
pub(crate) fn put_text(m: &mut dyn GuestMemory, index: u32, text: &[u8]) -> Result<u32, MemFault> {
    if index == 0 {
        return m.u32(EMPTY_STRING);
    }
    let (base, len) = *TEXT.lock().unwrap_or_else(|e| e.into_inner());
    assert!(base != 0, "hs_runtime: text the engine made needs a guest region (set_text_region)");
    let at = index.checked_mul(SLOT).filter(|at| at + SLOT <= len).unwrap_or_else(|| {
        panic!("hs_runtime: host string {index} is past the {len:#x}-byte text region")
    });
    assert!(
        (text.len() as u32) < SLOT,
        "hs_runtime: host string {index} is {} bytes; a text slot holds {}",
        text.len(),
        SLOT - 1
    );
    let mut bytes = text.to_vec();
    bytes.push(0);
    m.write(base + at, &bytes)?;
    Ok(base + at)
}

/// What the VM held at a map's load: the tables are leaked for the life of
/// the process, one set per map load (a few hundred KB).
struct Runtime {
    vm: ScriptRuntime<'static>,
    /// The guest address of the scenario's string data.
    strings: u32,
}

struct Held(Option<Runtime>);
// SAFETY: the VM has no thread affinity (the only bindings are
// `render_calls`', which capture nothing); every use is inside the lock.
unsafe impl Send for Held {}

static RUNTIME: Mutex<Held> = Mutex::new(Held(None));

fn with<T>(f: impl FnOnce(&mut Runtime) -> T) -> Option<T> {
    RUNTIME.lock().unwrap_or_else(|e| e.into_inner()).0.as_mut().map(f)
}

/// The object a parked body asked the driver to delete (`u32::MAX` for
/// none): set by [`GuestEngine::call`] inside the segment, taken by
/// [`finish`] right after it.
static DELETING: AtomicU32 = AtomicU32::new(u32::MAX);

/// The custom animation a parked body asked the driver to run, set and
/// taken as [`DELETING`] is.
static ANIMATING: Mutex<Option<animation::Animation>> = Mutex::new(None);

/// The sound system call a parked body asked the driver to run
/// ([`sound`]), set and taken as [`ANIMATING`] is.
static SOUNDING: Mutex<Option<sim_script::natives::sound::SoundCall>> = Mutex::new(None);
/// The unhide's light links a body asked for ([`light_link`]), set and
/// taken as [`ANIMATING`] is.
static RELINKING: Mutex<Option<light_link::Relink>> = Mutex::new(None);
/// The rest of a device group walk a body asked for ([`device_steps`]), set
/// and taken as [`ANIMATING`] is.
static WALKING: Mutex<Option<device_steps::Pending>> = Mutex::new(None);

/// A hook run when a global is stored (`0x0020a490`'s entry): the guest
/// cell already holds the value. The word is `eax`.
pub type Stored = fn(&mut dyn GuestMemory, u16) -> Result<(), MemFault>;

static STORED: Mutex<Vec<Stored>> = Mutex::new(Vec::new());

/// Run `hook` at every global store, as a hook on `0x0020a490` did.
pub fn on_global_stored(hook: Stored) {
    let mut hooks = STORED.lock().unwrap_or_else(|e| e.into_inner());
    if !hooks.iter().any(|h| *h as usize == hook as usize) {
        hooks.push(hook);
    }
}

/// A watcher of the cutscene bytes: told `true` when `cinematic_start` ran
/// and `false` when `cinematic_stop` did.
pub type CinematicWatch = std::sync::Arc<dyn Fn(bool) + Send + Sync>;

static CINEMATIC_WATCHERS: Mutex<Vec<(&'static str, CinematicWatch)>> = Mutex::new(Vec::new());

/// Tell `watch` each time `cinematic_start` or `cinematic_stop` runs. Those
/// builtins have Rust bodies, so no hook on `0x002a9740`/`0x002a9760` sees
/// them (the guest's original is pruned). A second call with the same `name`
/// replaces the first.
pub fn on_cinematic(name: &'static str, watch: CinematicWatch) {
    let mut all = CINEMATIC_WATCHERS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(n, _)| *n != name);
    all.push((name, watch));
}

/// Run the watchers of [`on_cinematic`].
fn cinematic_changed(on: bool) {
    let all: Vec<CinematicWatch> =
        CINEMATIC_WATCHERS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(_, w)| w.clone()).collect();
    for watch in all {
        watch(on);
    }
}

/// Takes the VM's encoded state each time a script step changed it (empty
/// with no map's scripts): the owner of the world's extension records.
pub type Published = fn(&[u8]);

static PUBLISHED: Mutex<Option<Published>> = Mutex::new(None);

/// Send the VM's state to `hook` after every script step, so a checkpoint
/// save, a snapshot or a film keyframe has it ([`save`]'s bytes).
pub fn on_state(hook: Published) {
    *PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
}

fn publish() {
    let hook = *PUBLISHED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(hook) = hook {
        hook(&save());
    }
}

/// A read-only look at the VM (`None` with no map's scripts loaded).
pub fn inspect<T>(f: impl FnOnce(&Vm<'_>) -> T) -> Option<T> {
    with(|r| f(&r.vm))
}

/// The recent builtin calls with `seq` at or after `since`, named against
/// the loaded map, and the `seq` the next call will have (`None` with no
/// map's scripts loaded). See [`calls`].
pub fn recent_calls(since: u64) -> Option<(Vec<calls::Named>, u64)> {
    let (kept, next) = calls::since(since);
    with(|r| (kept.into_iter().map(|c| calls::name(&r.vm, c)).collect(), next))
}

/// Faults the VM reported since the last call: a thread the VM stopped.
pub fn take_faults() -> Vec<hs::vm::Fault> {
    with(|r| r.vm.take_faults()).unwrap_or_default()
}

/// The VM's thread executions so far (0 with no map).
pub fn executions() -> u64 {
    with(|r| r.vm.stats().thread_executions).unwrap_or(0)
}

/// Whether a map's scripts are loaded in the VM.
pub fn loaded() -> bool {
    with(|_| ()).is_some()
}

/// A script a tool started ([`play_script`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Played {
    /// The script's index in the scenario's table.
    pub script: u16,
    /// Its name as the map spells it.
    pub name: String,
    /// Its kind (0 startup, 1 dormant, 2 continuous, 3 static).
    pub kind: u16,
    /// The thread slot it runs on.
    pub slot: usize,
}

const NOT_LOADED: &str = "no map's scripts are loaded";

fn script_index(vm: &Vm<'_>, name: &str) -> Result<u16, String> {
    vm.scenario()
        .scripts()
        .iter()
        .position(|s| s.name().is_ok_and(|n| n.eq_ignore_ascii_case(name)))
        .map(|i| i as u16)
        .ok_or_else(|| format!("no script {name:?} in the loaded map"))
}

/// Run the script `name` (without case) from its top at the next update,
/// on a thread of its own (`hs::vm::Vm::play_script`): how the agent API
/// plays one cutscene (`cinematic.play`). The guest's thread pool shows it
/// after that update.
pub fn play_script(name: &str) -> Result<Played, String> {
    let played = with(|r| {
        let script = script_index(&r.vm, name)?;
        let slot = r.vm.play_script(script).map_err(|e| e.to_string())?;
        let s = &r.vm.scenario().scripts()[usize::from(script)];
        Ok::<_, String>(Played {
            script,
            name: s.name().map_err(|e| e.to_string())?.to_owned(),
            kind: s.kind(),
            slot,
        })
    })
    .ok_or_else(|| NOT_LOADED.to_owned())??;
    publish();
    Ok(played)
}

/// End the thread of the script `name` (without case) where it stands, or
/// with no name every played static script's
/// (`hs::vm::Vm::stop_script`). Returns the names stopped. What the
/// script had done stays done: a cutscene stopped before its own
/// `cinematic_stop` leaves the camera and the letterbox as they were.
pub fn stop_scripts(name: Option<&str>) -> Result<Vec<String>, String> {
    let stopped = with(|r| {
        let scripts: Vec<u16> = match name {
            Some(n) => vec![script_index(&r.vm, n)?],
            None => r.vm.played_scripts().into_iter().map(|(_, s)| s).collect(),
        };
        let mut out = Vec::new();
        for s in scripts {
            if r.vm.stop_script(s) {
                let name = r.vm.scenario().scripts()[usize::from(s)]
                    .name()
                    .map_err(|e| e.to_string())?
                    .to_owned();
                out.push(name);
            }
        }
        Ok::<_, String>(out)
    })
    .ok_or_else(|| NOT_LOADED.to_owned())??;
    publish();
    Ok(stopped)
}

fn reader(m: &dyn GuestMemory) -> impl Fn(u32, usize) -> hs::Result<Vec<u8>> + '_ {
    move |at, len| {
        let mut bytes = vec![0; len];
        m.read(at, &mut bytes)
            .map_err(|e| hs::Error::Invalid(format!("unreadable at {:#010x}", e.addr)))?;
        Ok(bytes)
    }
}

/// The scenario, builtin catalog and VM image of the loaded map, read from
/// memory. A map whose scripts do not read is a named failure.
fn read_tables(m: &dyn GuestMemory) -> Result<(Scenario, Catalog, VmImage), String> {
    let base = m.u32(points::SCENARIO.base).map_err(|e| format!("scenario pointer: {e:?}"))?;
    let read = reader(m);
    let scenario = Scenario::read_memory(base, &read).map_err(|e| format!("scenario: {e}"))?;
    let mut catalog = Catalog::from_memory(&read, &|at| (0x1000..CODE_END).contains(&at))
        .map_err(|e| format!("builtin table: {e}"))?
        .with_host_builtins();
    catalog.observe(&scenario).map_err(|e| format!("scripts: {e}"))?;
    let image = VmImage::from_memory(&read, &catalog).map_err(|e| format!("VM image: {e}"))?;
    Ok((scenario, catalog, image))
}

/// The state `0x002090a0` sets before it creates anything: threads
/// cleared, scripts on, cursor -1. Returns whether a scenario with
/// scripts is loaded (the body's own early outs).
fn begin(m: &mut dyn GuestMemory) -> Result<bool, MemFault> {
    let threads = DatumArray::at(m.u32(THREADS)?);
    m.set_u8(threads.addr.wrapping_add(THREADS_FLAG), 1)?;
    threads.delete_all(m)?;
    m.set_u8(crate::hs_update::ENABLED, 1)?;
    m.set_u32(CURSOR, u32::MAX)?;
    if m.u32(SCENARIO_INDEX)? == u32::MAX {
        return Ok(false);
    }
    let game = m.u32(GAME_GLOBALS)?;
    Ok(game == 0 || m.u8(game.wrapping_add(MODE))? != MODE_NO_SCRIPTS)
}

/// `0x00209290`, the map's script disposal: the thread pool's flag cleared,
/// every global cell past the external prefix deleted, scripts off. The VM
/// is left as it is: the next map initialisation replaces it, and with
/// scripts off nothing runs it.
pub fn dispose(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let threads = DatumArray::at(m.u32(THREADS)?);
    let cells = DatumArray::at(m.u32(GLOBALS)?);
    m.set_u8(threads.addr.wrapping_add(THREADS_FLAG), 0)?;
    let mut at = cells.next_index(m, 0)?;
    while let Some(index) = at {
        if index as u32 >= EXTERNALS {
            let salt = cells.salt_at(m, index)?;
            cells.delete(m, DatumHandle::new(salt, index as u32))?;
        }
        at = cells.next_index(m, index + 1)?;
    }
    m.set_u8(crate::hs_update::ENABLED, 0)
}

/// Scripts off for a map whose tables do not read: the thread pool's flag
/// cleared and the update gate closed, as [`dispose`] leaves them, with no
/// VM held.
fn scripts_off(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let threads = DatumArray::at(m.u32(THREADS)?);
    m.set_u8(threads.addr.wrapping_add(THREADS_FLAG), 0)?;
    m.set_u8(crate::hs_update::ENABLED, 0)
}

/// The scenario header's five script table pairs, for the log line of a map
/// whose scripts do not read: where the loaded tag is and what it says about
/// its tables (`(count, address)` at +0x238 nodes, +0x1b0 strings, +0x1b8
/// scripts, +0x1c0 globals, +0x1c8 references).
fn header_summary(m: &dyn GuestMemory) -> String {
    let Ok(base) = m.u32(points::SCENARIO.base) else { return "scenario pointer unreadable".into() };
    let pair = |name: &str, at: u32| match (m.u32(base.wrapping_add(at)), m.u32(base.wrapping_add(at + 4))) {
        (Ok(count), Ok(address)) => format!("{name} {count} at {address:#010x}"),
        _ => format!("{name} unreadable"),
    };
    format!(
        "scenario at {base:#010x}: {}, {}, {}, {}, {}; {}",
        pair("nodes", 0x238),
        pair("strings", 0x1b0),
        pair("scripts", 0x1b8),
        pair("globals", 0x1c0),
        pair("references", 0x1c8),
        loader_summary(m)
    )
}

/// The tag loader `0x1228f0`'s state after the load: the header copy it
/// read (`0x547700`), the base it allocated the map's `+0x1c` at
/// (`[0x5476fc]`, the arena's low cursor at the time) and the tag table it
/// keeps (`[0x4e3b44]`, the index's `+8` as the file holds it). The loader
/// does not relocate: a map whose base is not `TAG_BASE` has its tags away
/// from the addresses they name, and the scenario pointer comes from
/// whatever the table address holds (docs/formats/hs/hs_vm.md).
const LOADER_HEADER: u32 = 0x0054_7700;
const LOADER_BASE: u32 = 0x0054_76fc;
const LOADER_TABLE: u32 = 0x004e_3b44;
const TAG_BASE: u32 = 0x8006_1000;

fn loader_summary(m: &dyn GuestMemory) -> String {
    let word = |at: u32| m.u32(at).map_or_else(|_| "unreadable".to_owned(), |v| format!("{v:#x}"));
    let name = {
        let mut b = [0u8; 32];
        let ok = b.iter_mut().enumerate().all(|(i, c)| {
            m.u8(LOADER_HEADER + 0x198 + i as u32).map(|v| *c = v).is_ok()
        });
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        if ok { String::from_utf8_lossy(&b[..end]).into_owned() } else { "unreadable".into() }
    };
    let base = m.u32(LOADER_BASE).ok();
    let placed = match base {
        Some(TAG_BASE) => "at the tag base",
        Some(0) => "none loaded",
        Some(_) => "OFF the tag base: the tags are not where they name",
        None => "unreadable",
    };
    format!(
        "loader: header {name} (index {} +{}, metadata +{}, total +{}), loaded at {} ({placed}), tag table {}, slot {}",
        word(LOADER_HEADER + 0x10),
        word(LOADER_HEADER + 0x14),
        word(LOADER_HEADER + 0x18),
        word(LOADER_HEADER + 0x1c),
        word(LOADER_BASE),
        word(LOADER_TABLE),
        word(0x0055_aca8),
    )
}

/// The limits the running game gives the loaded map's scripts: the guest's
/// arrays as the load left them ([`hs_pool::prepare`], `hs_syntax::prepare`
/// before the attach), with retail's stack and step bound. A retail map
/// gets [`VmLimits::RETAIL`]. Each array is read at its fixed size by a
/// reader outside the VM, so a scenario past one is refused by name:
///
/// | Limit | Guest array | What reads it there |
/// |---|---|---|
/// | thread slots | thread records `[0x4f9384]` | a guest evaluator's frame on its thread's record (`hs_guest::provision`, `hs_guest::answer`); the command-script code's delete of its thread (`hs_guest::adopt_deletions`) |
/// | global cells | cells `[0x4f9380]` | [`sync_globals`], [`pull_globals`] and the store hooks ([`on_global_stored`]); the Halo 1 runtime's AI, command-list and conversation hooks by address |
/// | syntax nodes | syntax array `[0x4f9394]` | the guest evaluators: `0x00209ae0` casts a call's value to its node's type |
fn guest_limits(m: &dyn GuestMemory, scenario: &Scenario) -> Result<VmLimits, String> {
    let capacity = |pointer: u32| -> Result<usize, MemFault> {
        let count = DatumArray::at(m.u32(pointer)?).header_field(m, layout::MAXIMUM_COUNT)?;
        Ok(count.max(0) as usize)
    };
    let unread = |e: MemFault| format!("script storage unreadable at {:#010x}", e.addr);
    let limits = VmLimits {
        thread_slots: capacity(THREADS).map_err(unread)?,
        global_cells: capacity(GLOBALS).map_err(unread)?,
        syntax_nodes: hs_syntax::covered(m).map_err(unread)? as usize,
        ..VmLimits::RETAIL
    };
    limits.admit(scenario).map_err(|e| {
        let held = match e.store() {
            Store::Threads => "the guest's thread records [0x4f9384], where a guest evaluator's frame is laid",
            Store::GlobalCells => "the guest's global cells [0x4f9380], which the store hooks read",
            Store::SyntaxNodes => "the guest's syntax array [0x4f9394], which the guest evaluators read",
        };
        format!("{e} ({held})")
    })?;
    Ok(limits)
}

/// A VM over the loaded map's tables, read from memory, under the guest's
/// limits ([`guest_limits`]). The tables are leaked, one set per map load.
fn build(m: &dyn GuestMemory) -> Result<(ScriptRuntime<'static>, u32), String> {
    let (scenario, catalog, image) = read_tables(m)?;
    let limits = guest_limits(m, &scenario)?;
    let (scenario, catalog, image) =
        (&*Box::leak(Box::new(scenario)), &*Box::leak(Box::new(catalog)), &*Box::leak(Box::new(image)));
    let base = m.u32(points::SCENARIO.base).map_err(|e| format!("scenario pointer: {e:?}"))?;
    let strings = m.u32(base + STRINGS).map_err(|e| format!("string data: {e:?}"))?;
    let mut vm = ScriptRuntime::with_limits(scenario, catalog, image, Shared::default(), limits)
        .map_err(|e| format!("script runtime: {e}"))?;
    render_calls::natives().bind(&mut vm.vm, catalog);
    Ok((vm, strings))
}

/// The VM's state for a machine snapshot (empty with no map's scripts).
pub fn save() -> Vec<u8> {
    with(|r| r.vm.export_state().encode()).unwrap_or_default()
}

/// Put a saved state back, on the tables of the map the restored memory
/// holds.
pub fn restore(m: &dyn GuestMemory, bytes: &[u8]) -> Result<(), String> {
    let mut held = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    held.0 = None;
    if bytes.is_empty() {
        return Ok(());
    }
    let state = hs::vm::VmState::decode(bytes).map_err(|e| format!("script state: {e:?}"))?;
    let (mut vm, strings) = build(m)?;
    vm.vm.import_state(state).map_err(|e| format!("script state: {e:?}"))?;
    held.0 = Some(Runtime { vm, strings });
    Ok(())
}

/// Replace `0x002090a0`: load the map's scripts into the VM and run its
/// initialisation (global initialisers, then one thread per scheduled
/// script).
pub async fn initialize(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
    let pass = start(cx)?;
    finish(cx, reserve, pass).await
}

/// The synchronous part of [`initialize`]: the VM never lives in a future.
fn start(cx: &Cx) -> Result<Pass, EntryError> {
    *RUNTIME.lock().unwrap_or_else(|e| e.into_inner()) = Held(None);
    calls::clear();
    // The guest's thread records and cells sized for the map, before the
    // threads are cleared; a global table no layout holds is refused.
    let sized = cx.write(|m| -> Result<Result<(), String>, MemFault> {
        let scenario = m.u32(points::SCENARIO.base)?;
        if scenario != 0 {
            let definitions = m.u32(scenario + 0x1c0)?;
            if hs_pool::capacities(definitions).is_none() {
                return Ok(Err(format!(
                    "{definitions} scenario globals leave no thread record in the guest's script storage (engine::hs_pool)"
                )));
            }
        }
        hs_pool::prepare(m)?;
        Ok(Ok(()))
    })?;
    if !cx.write(|m| begin(m))? {
        return Ok(Pass::Done);
    }
    let built = sized
        .and_then(|()| cx.read(|m| build(m)))
        .map_err(|e| cx.read(|m| format!("{e} ({})", header_summary(m))));
    let (mut vm, strings) = match built {
        Ok(vm) => vm,
        Err(why) => {
            // A named gap (tables that do not read, or scripts past the
            // guest's storage): the map loads with its scripts off.
            logging::log_once!(
                error,
                target: "hs",
                key: "map-scripts-unread",
                "hs_runtime: the loaded map's scripts do not load, so the map runs with scripts off: {why}"
            );
            cx.write(|m| scripts_off(m))?;
            return Ok(Pass::Done);
        }
    };
    let globals = vm.scenario().globals().len();
    // Scenario globals have cells in the guest pool for the life of the map
    // (a cell already live is kept); the limits checked that the pool holds
    // them all.
    cx.write(|m| -> Result<(), MemFault> {
        let cells = DatumArray::at(m.u32(GLOBALS)?);
        for i in 0..globals as i32 {
            cells.new_datum_at_absolute(m, EXTERNALS as i32 + i)?;
        }
        Ok(())
    })?;
    let pass = cx.write(|m| {
        let mut e = GuestEngine::new(m)?;
        let pass = vm.initialize(&mut e).unwrap_or_else(|er| panic!("hs_runtime: map initialisation: {er}"));
        e.finish(pass)
    })?;
    RUNTIME.lock().unwrap_or_else(|e| e.into_inner()).0 = Some(Runtime { vm, strings });
    Ok(pass)
}

/// Start of every segment that runs the VM: threads the guest deleted are
/// gone from the VM, and a global the guest changed is the VM's.
fn refresh(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let refreshed = with(|r| -> Result<(), MemFault> {
        hs_guest::adopt_deletions(m, &mut r.vm)?;
        pull_globals(m, &mut r.vm, r.strings)
    });
    refreshed.unwrap_or(Ok(()))
}

/// A VM entry a guest evaluator can make while its own call is parked:
/// builtins create command-script threads (`0x00209520`, from the
/// `cs_`/`ai_` evaluators through `0x00257d80` and `0x00257e70`) and
/// evaluate expressions (`0x00209490`, through `0x00290f60`) inside their
/// body. The parked pass is set aside for the entry's own pass, and its
/// thread's record keeps the evaluator's frames ([`hs_guest::mirror`]);
/// dropping the guard puts the pass back.
struct Reentry;

impl Reentry {
    fn enter() -> Self {
        with(|r| r.vm.set_aside());
        Reentry
    }
}

impl Drop for Reentry {
    fn drop(&mut self) {
        with(|r| r.vm.take_back());
    }
}

/// `0x00209520`: the guest handle of a new command-script thread (`script`
/// is the word in `ax`), or -1.
pub fn command_thread_new(cx: &Cx, script: u32) -> Result<u32, EntryError> {
    let _reentry = Reentry::enter();
    let handle = cx.write(|m| -> Result<u32, MemFault> {
        refresh(m)?;
        let mut e = GuestEngine::new(m)?;
        let made = with(|r| r.vm.create_command_thread(&mut e, script as u16))
            .and_then(|made| made.unwrap_or_else(|er| panic!("hs_runtime: command thread: {er}")));
        e.finish(made)?;
        let Some(slot) = made else { return Ok(u32::MAX) };
        with(|r| -> Result<u32, MemFault> {
            hs_guest::mirror(m, &r.vm)?;
            let salt = r.vm.thread(slot).map_or(0, |t| u32::from(t.salt()));
            Ok((salt << 16) | slot as u32)
        })
        .unwrap_or(Ok(u32::MAX))
    })?;
    publish();
    Ok(handle)
}

/// `0x00209580`: run the command thread `handle` if it is due. Answers 0
/// when it finished, 1 when held by a release, 2 otherwise.
pub async fn command_thread_run(cx: &Cx, reserve: u32, handle: u32) -> Result<u32, EntryError> {
    let _reentry = Reentry::enter();
    let (slot, salt) = ((handle & 0xffff) as usize, (handle >> 16) as u16);
    let pass = cx.write(|m| -> Result<Option<Pass>, MemFault> {
        refresh(m)?;
        let mut e = GuestEngine::new(m)?;
        let pass = with(|r| {
            if r.vm.thread(slot).is_none_or(|t| t.salt() != salt) {
                return None;
            }
            r.vm.run_command_thread(&mut e, slot)
        })
        .flatten();
        e.finish(pass)
    })?;
    let Some(pass) = pass else { return Ok(2) };
    finish(cx, reserve, pass).await?;
    Ok(with(|r| r.vm.command_status(slot)).unwrap_or(0))
}

/// An expression evaluated on a new thread of `category`: its value when it
/// is an atom, else the thread the call runs on.
async fn evaluate_on(
    cx: &Cx,
    reserve: u32,
    expr: u32,
    category: Category,
    inspect: bool,
) -> Result<Started, EntryError> {
    let started = cx.write(|m| -> Result<Option<Started>, MemFault> {
        refresh(m)?;
        let mut e = GuestEngine::new(m)?;
        let started = with(|r| r.vm.start_evaluation(&mut e, hs::Datum(expr), category, inspect))
            .map(|s| s.unwrap_or_else(|er| panic!("hs_runtime: evaluation: {er}")));
        e.finish(started)
    })?;
    let Some(started) = started else { return Ok(Started::Value(Cell::NONE)) };
    if let Started::Running { pass, .. } = started {
        finish(cx, reserve, pass).await?;
    } else {
        cx.write(|m| show(m))?;
    }
    Ok(started)
}

/// Show the guest the VM's state.
fn show(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    if let Some(view) = with(|r| (hs_guest::mirror(m, &r.vm), sync_globals(m, &r.vm, r.strings))) {
        view.0?;
        view.1?;
    }
    Ok(())
}

/// `0x002093d0`: evaluate an expression the way the console does. Answers
/// the value of an atom and -1 for a call. With scripts off it loads the
/// map's scripts first and disposes of them after, as the guest does.
pub async fn evaluate_console(cx: &Cx, reserve: u32, expr: u32, inspect: bool) -> Result<u32, EntryError> {
    if expr == u32::MAX {
        return Ok(u32::MAX);
    }
    let loaded = cx.read(|m| m.u8(crate::hs_update::ENABLED))? == 0;
    if loaded {
        // Through the guest's entry, so every hook on the new-map point runs.
        cx.call(GuestCall::new(points::HS_NEW_MAP.base).reserve(reserve)).await?;
    }
    let mut result = u32::MAX;
    if cx.read(|m| m.u8(crate::hs_update::ENABLED))? != 0 {
        let _reentry = Reentry::enter();
        if let Started::Value(value) = evaluate_on(cx, reserve, expr, Category::Transient, inspect).await? {
            result = value.0;
        }
    }
    if loaded {
        cx.write(|m| dispose(m))?;
    }
    Ok(result)
}

/// `0x00209490`: evaluate an expression for its value, with scripts on.
pub async fn evaluate_immediate(cx: &Cx, reserve: u32, expr: u32) -> Result<u32, EntryError> {
    if expr == u32::MAX || cx.read(|m| m.u8(crate::hs_update::ENABLED))? == 0 {
        return Ok(u32::MAX);
    }
    let _reentry = Reentry::enter();
    Ok(match evaluate_on(cx, reserve, expr, Category::Immediate, false).await? {
        Started::Value(value) => value.0,
        Started::Running { slot, .. } => {
            let value = with(|r| r.vm.finish_immediate(slot)).unwrap_or(Cell::ZERO);
            cx.write(|m| show(m))?;
            publish();
            value.0
        }
    })
}

/// One scheduler pass (`0x00209310` without its tail sweep).
pub async fn update(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
    let pass = cx.write(|m| {
        refresh(m)?;
        let mut e = GuestEngine::new(m)?;
        let Some(pass) = with(|r| r.vm.update(&mut e)) else { return Ok(Pass::Done) };
        let pass = pass.unwrap_or_else(|er| panic!("hs_runtime: update: {er:?}"));
        e.finish(pass)
    })?;
    finish(cx, reserve, pass).await
}

/// Carry a pass on through its parked engine calls, then show the guest
/// the VM's state.
async fn finish(cx: &Cx, reserve: u32, mut pass: Pass) -> Result<(), EntryError> {
    while pass == Pass::Pending {
        let call = with(|r| r.vm.pending().cloned()).flatten().expect("a parked pass has a call");
        let deleting = DELETING.swap(u32::MAX, Ordering::Relaxed);
        if deleting != u32::MAX {
            pass = delete_and_resume(cx, reserve, &call, deleting).await?;
            continue;
        }
        let animating = ANIMATING.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(animation) = animating {
            pass = animate_and_resume(cx, reserve, animation).await?;
            continue;
        }
        let sounding = SOUNDING.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(call) = sounding {
            pass = sound_and_resume(cx, reserve, call).await?;
            continue;
        }
        let relinking = RELINKING.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(relink) = relinking {
            pass = relink_and_resume(cx, reserve, relink).await?;
            continue;
        }
        let walking = WALKING.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(pending) = walking {
            pass = walk_and_resume(cx, reserve, pending).await?;
            continue;
        }
        let guest = cx.write(|m| {
            if let Some(view) = with(|r| (hs_guest::mirror(m, &r.vm), sync_globals(m, &r.vm, r.strings))) {
                view.0?;
                view.1?;
            }
            let strings = with(|r| r.strings).unwrap_or(0);
            let host = with(|r| r.vm.host_strings().to_vec()).unwrap_or_default();
            hs_guest::provision(m, &call, reserve, strings, &host)
        })?;
        cx.call(guest).await?;
        pass = cx.write(|m| {
            let mut answer = hs_guest::answer(m, &call)?;
            if call.node_type == HsType::STRING {
                if let Answer::AtNodeType(cell) = answer {
                    let empty = m.u32(EMPTY_STRING)?;
                    let converted = with(|r| hs_guest::string_result(m, &mut r.vm, cell.0, r.strings, empty));
                    if let Some(converted) = converted {
                        answer = Answer::AtNodeType(converted?);
                    }
                }
            }
            if let Some(pulled) = with(|r| pull_globals(m, &mut r.vm, r.strings)) {
                pulled?;
            }
            let mut e = GuestEngine::new(m)?;
            let Some(pass) = with(|r| r.vm.resume(&mut e, answer)) else { return Ok(Pass::Done) };
            let pass = pass.unwrap_or_else(|er| panic!("hs_runtime: resume: {er}"));
            e.finish(pass)
        })?;
    }
    cx.write(|m| show(m))?;
    publish();
    Ok(())
}

/// A parked body asked for the delete of `object` ([`builtins::Outcome`]):
/// run it, then run the body again until it ends, deleting what it asks for
/// each time, and resume the pass with its value.
async fn delete_and_resume(
    cx: &Cx,
    reserve: u32,
    call: &PendingCall,
    mut object: u32,
) -> Result<Pass, EntryError> {
    let value = loop {
        delete::object(cx, reserve, object).await;
        let outcome = cx.write(|m| {
            let call = EngineCall {
                index: call.index,
                name: None,
                evaluate: call.evaluate,
                return_type: call.return_type,
                parameters: &call.parameters,
                arguments: &call.arguments,
                thread: call.thread,
            };
            Ok::<_, MemFault>(builtins::after_delete(m, &call, object).expect("a parked delete came from a Rust body"))
        })?;
        match outcome {
            builtins::Outcome::Delete(next) => object = next,
            builtins::Outcome::Done(value) => break value?,
            builtins::Outcome::Animate(a) => panic!("hs builtin: a delete re-run asks for {a:?}"),
            builtins::Outcome::Sound(c) => panic!("hs builtin: a delete re-run asks for {c:?}"),
            builtins::Outcome::Relink(r) => panic!("hs builtin: a delete re-run asks for {r:?}"),
            builtins::Outcome::Device(d) => panic!("hs builtin: a delete re-run asks for {d:?}"),
        }
    };
    Ok(cx.write(|m| {
        let mut e = GuestEngine::new(m)?;
        let Some(pass) = with(|r| r.vm.resume(&mut e, Answer::Returned(value))) else { return Ok(Pass::Done) };
        let pass = pass.unwrap_or_else(|er| panic!("hs_runtime: resume: {er}"));
        e.finish(pass)
    })?)
}

/// A parked body asked for a custom animation start or stop: run it, and
/// resume the pass with its value (none for the stop).
async fn animate_and_resume(cx: &Cx, reserve: u32, animation: animation::Animation) -> Result<Pass, EntryError> {
    let value = Cell(animation::run(cx, reserve, animation).await);
    Ok(cx.write(|m| {
        let mut e = GuestEngine::new(m)?;
        let Some(pass) = with(|r| r.vm.resume(&mut e, Answer::Returned(value))) else { return Ok(Pass::Done) };
        let pass = pass.unwrap_or_else(|er| panic!("hs_runtime: resume: {er}"));
        e.finish(pass)
    })?)
}

/// A parked body unhid a unit whose refresh links lights ([`light_link`]):
/// link them, record the prediction, and resume the pass with no value.
async fn relink_and_resume(cx: &Cx, reserve: u32, relink: light_link::Relink) -> Result<Pass, EntryError> {
    light_link::run(cx, reserve, relink).await;
    Ok(cx.write(|m| {
        let mut e = GuestEngine::new(m)?;
        let Some(pass) = with(|r| r.vm.resume(&mut e, Answer::Returned(Cell::ZERO))) else { return Ok(Pass::Done) };
        let pass = pass.unwrap_or_else(|er| panic!("hs_runtime: resume: {er}"));
        e.finish(pass)
    })?)
}

/// A parked body's device group walk reached a trigger that starts an effect
/// or a sound ([`device_steps`]): run the rest of the walk, and resume the
/// pass with the builtin's answer.
async fn walk_and_resume(cx: &Cx, reserve: u32, pending: device_steps::Pending) -> Result<Pass, EntryError> {
    let value = Cell(device_steps::run(cx, reserve, pending).await);
    Ok(cx.write(|m| {
        let mut e = GuestEngine::new(m)?;
        let Some(pass) = with(|r| r.vm.resume(&mut e, Answer::Returned(value))) else { return Ok(Pass::Done) };
        let pass = pass.unwrap_or_else(|er| panic!("hs_runtime: resume: {er}"));
        e.finish(pass)
    })?)
}

/// A parked body asked for a sound system call ([`builtins::Outcome`]): run
/// it and resume the pass with the value its answer names.
async fn sound_and_resume(
    cx: &Cx,
    reserve: u32,
    call: sim_script::natives::sound::SoundCall,
) -> Result<Pass, EntryError> {
    let value = Cell(sound::run(cx, reserve, call).await);
    Ok(cx.write(|m| {
        let mut e = GuestEngine::new(m)?;
        let Some(pass) = with(|r| r.vm.resume(&mut e, Answer::Returned(value))) else { return Ok(Pass::Done) };
        let pass = pass.unwrap_or_else(|er| panic!("hs_runtime: resume: {er}"));
        e.finish(pass)
    })?)
}

/// The guest's cell of global `word` (`+4` is the value): a scenario
/// global's index, or an external's with bit 15.
fn cell_address(m: &dyn GuestMemory, word: u16) -> Result<Option<u32>, MemFault> {
    let index = i32::from(word & 0x7fff) + if word & 0x8000 != 0 { 0 } else { EXTERNALS as i32 };
    let cells = DatumArray::at(m.u32(GLOBALS)?);
    cells.get_absolute(m, index)
}

fn store_cell(m: &mut dyn GuestMemory, at: u32, ty: HsType, value: Cell) -> Result<(), MemFault> {
    match ty.size() {
        1 => m.set_u8(at, value.0 as u8),
        2 => m.set_u16(at, value.0 as u16),
        _ => m.set_u32(at, value.0),
    }
}

/// A store hook can answer a script request by writing other scalar
/// globals. The VM reads them in the same expression and mirrors its
/// cells at the end of the segment, before the next pull from the guest.
/// Track just the writes, without rescanning every global on every set.
struct StoreMemory<'a> {
    guest: &'a mut dyn GuestMemory,
    first_value: u32,
    scenario: &'a mut [Cell],
}

impl GuestMemory for StoreMemory<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        self.guest.read(addr, buf)
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        self.guest.write(addr, data)?;
        // Datum records are eight bytes with four value bytes at +4.
        // A short or byte store must preserve the VM cell's high bits.
        let offset = addr.wrapping_sub(self.first_value) as usize;
        if offset % 8 == 0 && matches!(data.len(), 1 | 2 | 4)
            && let Some(cell) = self.scenario.get_mut(offset / 8)
        {
            let mut bytes = cell.0.to_le_bytes();
            bytes[..data.len()].copy_from_slice(data);
            cell.0 = u32::from_le_bytes(bytes);
        }
        Ok(())
    }
}

/// Write the VM's scenario globals into the guest's cells.
pub fn sync_globals(m: &mut dyn GuestMemory, vm: &Vm<'_>, strings: u32) -> Result<(), MemFault> {
    for (i, g) in vm.scenario().globals().iter().enumerate() {
        let Some(mut value) = vm.global(i) else { continue };
        let ty = HsType(g.value_type());
        if ty == HsType::STRING {
            // The guest holds the address of the text.
            value = Cell(match StringRef::from_cell(value) {
                StringRef::Script(offset) => strings.wrapping_add(offset),
                StringRef::Host(index) => {
                    let text = vm.host_strings().get(index as usize).map_or(&[][..], Vec::as_slice);
                    put_text(m, index, text)?
                }
            });
        }
        if let Some(at) = cell_address(m, i as u16)? {
            store_cell(m, at + 4, ty, value)?;
        }
    }
    Ok(())
}

/// Take the scenario globals back from the guest's cells. A store hook
/// ([`on_global_stored`]) or other guest code may have changed a cell since
/// the VM wrote it; the cell is what both sides share.
pub fn pull_globals(m: &dyn GuestMemory, vm: &mut Vm<'_>, strings: u32) -> Result<(), MemFault> {
    let types: Vec<u16> = vm.scenario().globals().iter().map(|g| g.value_type()).collect();
    for (i, ty) in types.into_iter().enumerate() {
        let Some(at) = cell_address(m, i as u16)? else { continue };
        let value = match HsType(ty).size() {
            1 => u32::from(m.u8(at + 4)?),
            2 => u32::from(m.u16(at + 4)?),
            _ => m.u32(at + 4)?,
        };
        let held = vm.global(i).unwrap_or(Cell::ZERO);
        let value = if HsType(ty) == HsType::STRING {
            hs_guest::string_result(m, vm, value, strings, m.u32(EMPTY_STRING)?)?
        } else {
            Cell(value)
        };
        vm.set_global(i, held.store(HsType(ty), value));
    }
    Ok(())
}

/// The VM's view of the game, over guest memory.
pub struct GuestEngine<'m> {
    m: &'m mut dyn GuestMemory,
    seed: u32,
    time: i32,
    rate: i16,
    gate: bool,
    fault: Option<MemFault>,
}

impl<'m> GuestEngine<'m> {
    pub fn new(m: &'m mut dyn GuestMemory) -> Result<Self, MemFault> {
        let time = m.u32(points::GAME_TIME.base)?;
        let seeds = m.u32(points::RANDOM_SEEDS.base)?;
        let game = m.u32(GAME_GLOBALS)?;
        Ok(Self {
            seed: m.u32(seeds)?,
            time: m.i32(time.wrapping_add(8))?,
            rate: m.u16(time.wrapping_add(2))? as i16,
            gate: game != 0 && m.u8(game.wrapping_add(SLEEP_GATE))? != 0,
            fault: None,
            m,
        })
    }

    /// End the segment: the seed back to the game, a memory fault the
    /// queries hit reported.
    pub fn finish<T>(self, value: T) -> Result<T, MemFault> {
        if let Some(f) = self.fault {
            return Err(f);
        }
        let seeds = self.m.u32(points::RANDOM_SEEDS.base)?;
        self.m.set_u32(seeds, self.seed)?;
        Ok(value)
    }

    fn at<T: Default>(&mut self, f: impl FnOnce(&mut dyn GuestMemory) -> Result<T, MemFault>) -> T {
        match f(&mut *self.m) {
            Ok(v) => v,
            Err(e) => {
                self.fault.get_or_insert(e);
                T::default()
            }
        }
    }

    /// The object datum's address for `handle`.
    fn object(m: &dyn GuestMemory, handle: u32) -> Result<Option<u32>, MemFault> {
        let objects = DatumArray::at(m.u32(OBJECTS)?);
        match objects.try_get(m, DatumHandle(handle))? {
            Some(elem) => Ok(Some(m.u32(elem.wrapping_add(8))?)),
            None => Ok(None),
        }
    }

    /// The list record of `list` (the guest's stride, not the pool's).
    fn list(m: &dyn GuestMemory, list: u32) -> Result<u32, MemFault> {
        let lists = DatumArray::at(m.u32(LISTS)?);
        let data = m.u32(lists.addr.wrapping_add(layout::DATA))?;
        Ok(data.wrapping_add((list & 0xffff).wrapping_mul(LIST)))
    }

    /// `0x001ded60`: a new empty list; a full pool is swept once.
    fn new_list(m: &mut dyn GuestMemory) -> Result<u32, MemFault> {
        let lists = DatumArray::at(m.u32(LISTS)?);
        let handle = match lists.new_datum(m)? {
            Some(h) => h,
            None => {
                hs_object_lists::sweep(m)?;
                match lists.new_datum(m)? {
                    Some(h) => h,
                    None => return Ok(u32::MAX),
                }
            }
        };
        let record = Self::list(m, handle.raw())?;
        m.set_u16(record + COUNT, 0)?;
        m.set_u32(record + FIRST, u32::MAX)?;
        Ok(handle.raw())
    }

    /// `0x001dedb0`: put `object` at the head of `list`.
    fn append(m: &mut dyn GuestMemory, list: u32, object: u32) -> Result<(), MemFault> {
        let record = Self::list(m, list)?;
        let nodes = DatumArray::at(m.u32(NODES)?);
        if let Some(node) = nodes.new_datum(m)? {
            let at = nodes.element_addr(m, (node.raw() & 0xffff) as i32)?;
            m.set_u32(at + NODE_OBJECT, object)?;
            let first = m.u32(record + FIRST)?;
            m.set_u32(at + NODE_NEXT, first)?;
            m.set_u32(record + FIRST, node.raw())?;
        }
        let n = m.u16(record + COUNT)?;
        m.set_u16(record + COUNT, n.wrapping_add(1))
    }

    /// The engine variable an external global reads and writes.
    fn variable(m: &dyn GuestMemory, index: u16) -> Result<u32, MemFault> {
        let descriptor = m.u32(EXTERNAL_TABLE + u32::from(index & 0x7fff) * 4)?;
        m.u32(descriptor.wrapping_add(4))
    }

    /// Flag the object a handle names, as a stored global does.
    fn mark(m: &mut dyn GuestMemory, handle: u32) -> Result<(), MemFault> {
        if handle == u32::MAX {
            return Ok(());
        }
        let objects = DatumArray::at(m.u32(OBJECTS)?);
        let data = m.u32(objects.addr.wrapping_add(layout::DATA))?;
        let object = m.u32(data.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8))?;
        let flags = m.u32(object.wrapping_add(FLAGS))?;
        m.set_u32(object.wrapping_add(FLAGS), flags | MARKED)
    }
}

impl Engine for GuestEngine<'_> {
    fn game_time(&self) -> i32 {
        self.time
    }
    fn tick_rate(&self) -> i16 {
        self.rate
    }
    fn sleeps_yield(&self) -> bool {
        self.gate
    }
    fn random_seed(&mut self) -> &mut u32 {
        &mut self.seed
    }
    /// A builtin with a Rust body ([`builtins`]) answers here, inside the
    /// segment. A hooked or rebound evaluator runs in the guest between
    /// segments ([`hs_guest`]); any other builtin is a named gap
    /// ([`builtins::gap`]): logged once, answered as none or zero.
    fn call(&mut self, call: EngineCall<'_>) -> Result<Cell, EngineError> {
        if let Some(answer) = walkthrough::answer(&call) {
            return Ok(answer);
        }
        let Some(outcome) = builtins::run(&mut *self.m, &call) else {
            if !builtins::runs_in_guest(call.evaluate) {
                return Ok(builtins::gap(&call));
            }
            return Err(EngineError::Pending);
        };
        let answer = match outcome {
            builtins::Outcome::Done(answer) => answer,
            // The delete makes guest calls: park the pass, and the driver
            // deletes the object and runs the body again ([`finish`]).
            builtins::Outcome::Delete(object) => {
                DELETING.store(object, Ordering::Relaxed);
                return Err(EngineError::Pending);
            }
            // The custom animation makes guest calls too: park the pass, and
            // the driver runs it and resumes with its value ([`finish`]).
            builtins::Outcome::Animate(animation) => {
                *ANIMATING.lock().unwrap_or_else(|e| e.into_inner()) = Some(animation);
                return Err(EngineError::Pending);
            }
            // A sound system call makes guest calls: park the pass and the
            // driver runs it ([`finish`]).
            builtins::Outcome::Sound(call) => {
                *SOUNDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(call);
                return Err(EngineError::Pending);
            }
            // The unhide's light links make guest calls: park the pass and
            // the driver links the lights ([`finish`]).
            builtins::Outcome::Relink(relink) => {
                *RELINKING.lock().unwrap_or_else(|e| e.into_inner()) = Some(relink);
                return Err(EngineError::Pending);
            }
            // A device group walk's trigger makes guest calls: park the pass
            // and the driver runs the rest of the walk ([`finish`]).
            builtins::Outcome::Device(pending) => {
                *WALKING.lock().unwrap_or_else(|e| e.into_inner()) = Some(pending);
                return Err(EngineError::Pending);
            }
        };
        Ok(match answer {
            Ok(value) => value,
            Err(fault) => {
                self.fault.get_or_insert(fault);
                Cell::ZERO
            }
        })
    }
    /// Every call goes in the ring of recent calls ([`calls`]).
    fn traced(&mut self, call: hs::vm::Traced<'_>) {
        calls::record(self.time, &call);
    }
    /// The value the call just reported came back with ([`calls::Ring::returned`]).
    fn traced_result(&mut self, thread: u16, index: u16, value: Cell) {
        calls::returned(thread, index, value.0);
    }
    /// A body that parked its thread ([`builtins::take_park`]): -3, which
    /// stops the thread until its command script's advance releases it.
    fn thread_wake(&mut self, thread: u16) -> Option<i32> {
        builtins::take_park(thread).then_some(-3)
    }
    fn object_type(&mut self, object: u32) -> Option<u8> {
        self.at(|m| match Self::object(m, object)? {
            Some(at) => Ok(Some(m.u8(at.wrapping_add(TYPE))?)),
            None => Ok(None),
        })
    }
    fn object_from_name(&mut self, name: i16) -> u32 {
        if !(0..OBJECT_NAME_LIMIT).contains(&name) {
            return u32::MAX;
        }
        self.at(|m| m.u32(m.u32(OBJECT_NAMES)?.wrapping_add(name as u32 * 4)))
    }
    fn object_list_new(&mut self, objects: &[u32]) -> u32 {
        self.at(|m| {
            let list = Self::new_list(m)?;
            if list != u32::MAX {
                for &o in objects {
                    Self::append(m, list, o)?;
                }
            }
            Ok(list)
        })
    }
    fn object_list_from_ai(&mut self, ai: u32) -> u32 {
        self.at(|m| {
            let objects = ai::object_list_from_ai(m, ai)?;
            let list = Self::new_list(m)?;
            if list != u32::MAX {
                for o in objects {
                    Self::append(m, list, o)?;
                }
            }
            Ok(list)
        })
    }
    fn object_list_reference(&mut self, list: u32, delta: i16) {
        self.at(|m| {
            let record = Self::list(m, list)?;
            let n = m.u16(record + REFERENCES)?;
            m.set_u16(record + REFERENCES, n.wrapping_add(delta as u16))
        })
    }
    fn global_stored(&mut self, ty: HsType, value: Cell) {
        self.at(|m| {
            if ty.is_object() {
                return Self::mark(m, value.0);
            }
            let mut node = m.u32(Self::list(m, value.0)?.wrapping_add(FIRST))?;
            while node != u32::MAX {
                let nodes = DatumArray::at(m.u32(NODES)?);
                let at = nodes.element_addr(m, (node & 0xffff) as i32)?;
                let object = m.u32(at + NODE_OBJECT)?;
                Self::mark(m, object)?;
                node = m.u32(at + NODE_NEXT)?;
            }
            Ok(())
        })
    }
    fn global_written(&mut self, word: u16, ty: HsType, value: Cell, scenario: &mut [Cell]) {
        self.at(|m| {
            if let Some(at) = cell_address(m, word)? {
                store_cell(m, at + 4, ty, value)?;
            }
            let hooks = STORED.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if !hooks.is_empty() {
                let pool = m.u32(GLOBALS)?;
                let first_value = m.u32(pool + layout::DATA)? + EXTERNALS * 8 + 4;
                let mut memory = StoreMemory { guest: m, first_value, scenario };
                for hook in hooks {
                    hook(&mut memory, word)?;
                }
            }
            Ok(())
        })
    }
    fn external_global_read(&mut self, index: u16, ty: HsType) -> Option<Cell> {
        self.at(|m| {
            let at = Self::variable(m, index)?;
            if at == 0 {
                return Ok(None);
            }
            Ok(match ty.external_storage_width() {
                1 => Some(Cell(u32::from(m.u8(at)?))),
                2 => Some(Cell(u32::from(m.u16(at)?))),
                4 => Some(Cell(m.u32(at)?)),
                _ => None,
            })
        })
    }
    /// The text at a guest pointer: empty, inside the scenario's string
    /// data (an offset), or read out.
    fn external_text(&mut self, address: u32, script_len: u32) -> GuestText {
        self.at(|m| {
            let base = m.u32(points::SCENARIO.base)?;
            let strings = m.u32(base.wrapping_add(STRINGS))?;
            if address >= strings && address - strings < script_len {
                return Ok(GuestText::Script(address - strings));
            }
            if address == 0 || address == m.u32(EMPTY_STRING)? {
                return Ok(GuestText::Empty);
            }
            let mut text = Vec::new();
            loop {
                let byte = m.u8(address.wrapping_add(text.len() as u32))?;
                if byte == 0 {
                    return Ok(GuestText::Text(text));
                }
                text.push(byte);
            }
        })
    }
    fn text_address(&mut self, text: TextRef<'_>) -> u32 {
        self.at(|m| match text {
            TextRef::Script(offset) => {
                let base = m.u32(points::SCENARIO.base)?;
                Ok(m.u32(base.wrapping_add(STRINGS))?.wrapping_add(offset))
            }
            TextRef::Host { index, text } => put_text(m, index, text),
        })
    }
    fn external_global_write(&mut self, index: u16, ty: HsType, value: Cell) {
        self.at(|m| {
            let at = Self::variable(m, index)?;
            if at == 0 {
                return Ok(());
            }
            match ty.external_storage_width() {
                1 => m.set_u8(at, value.0 as u8),
                2 => m.set_u16(at, value.0 as u16),
                4 => m.set_u32(at, value.0),
                _ => Ok(()),
            }
        })
    }
}

#[cfg(test)]
mod tests;
