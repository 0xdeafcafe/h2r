//! Copy maps to their cache slots several steps a loading frame
//! (docs/runtime/cache-slots.md, "Copy speed on the loading screen").
//!
//! Before a map is used it is copied from the DVD into a cache slot
//! (`points::CACHE_COPY_STEP`, the copy machine). The loading-screen loop
//! `0x163890` steps that machine once per iteration and draws and presents
//! a loading frame in between:
//!
//! ```text
//! loop { if job_done { copy_step() }; SwitchToThread(); draw and present }
//! ```
//!
//! Each step submits one job of at most 1 MiB (a read, then a write) and
//! the next step can only run once the job worker has finished it, so a map
//! copies at 1 MiB every two loading frames. On the console the DVD set
//! that pace. Here a read is a synchronous host read, done by the worker's
//! next slice, so the copy waits on frames instead: a 03a_oldmombasa boot
//! on fresh data spent 1,744 presents copying 838 MiB, and every one of
//! those frames costs whatever the loading screen costs to draw and show.
//!
//! This feature batches copy steps between loading frames,
//! yielding (`SwitchToThread`, as the loop itself does) between steps so the
//! worker finishes each job. The machine sees the same calls in the same
//! order with the same results, only with fewer frames drawn between them:
//! the copied bytes, the checksum and the slot header are the same. The
//! game itself steps the machine back to back with nothing drawn in its
//! flush loop `0x213fa0`. The loading-screen loop's call is boosted (its
//! return address [`LOADING_LOOP_RETURN`]). On a light host (a sim or a
//! dedicated host) the main loop's background copy is boosted the same way
//! ([`MAIN_LOOP_RETURN`], the sub-feature [`LOBBY`]): it is what the System
//! Link lobby waits on while the match's map copies into its slot. Elsewhere
//! the main loop's call is boosted while the main menu is the active game
//! ([`MENU`], within [`MENU_FRAME_LIMIT`] a frame): that is the copy a
//! campaign start from the difficulty menu waits on, behind the menu's
//! loading widget. In a game the main loop keeps its pace: one step a
//! frame, with the host copying the payload's chunks before it
//! ([`GAME_FRAME_LIMIT`], `map-copy.direct`).
//! `H2_FEATURES=-map-copy` turns it all off.

use std::sync::Arc;

use guest_layout::entry::{Cx, EntryError, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::GuestMemory;
use hooks::{BuildError, Builder, Flow, Manifest};

use crate::map_copy_direct::PayloadFiles;

pub const GUEST_CALLS: &[u32] = &[
    guest_layout::points::CACHE_COPY_STEP.base,
    SWITCH_TO_THREAD,
];

pub const FEATURE: &str = "map-copy";

/// Where the loading-screen loop's call to the copy machine returns
/// (`0x1639bd` calls it).
pub const LOADING_LOOP_RETURN: u32 = 0x0016_39c2;
/// Where the main loop's call to the copy machine returns. The main loop
/// calls it at `0x12b56c` when the job-done byte is set (`0x12b564`) and
/// ignores what it returns.
pub const MAIN_LOOP_RETURN: u32 = 0x0012_b571;
/// The sub-feature boosting the main loop's call: on by default on a light
/// host (`profile_switches` in crates/extensions/game/src/registration.rs), off
/// elsewhere; `-map-copy.lobby` is its A/B arm.
pub const LOBBY: &str = "map-copy.lobby";
/// The sub-feature boosting the main loop's call while the main menu is the
/// active game, within [`MENU_FRAME_LIMIT`] a frame: on by default;
/// `-map-copy.menu` is its A/B arm.
pub const MENU: &str = "map-copy.menu";
/// The sub-feature holding the copy machine before it opens a source the
/// VFS has not resolved yet ([`source_waits`]): on by default;
/// `-map-copy.ready` opens it at once, the game thread waiting for the
/// resolve, as retail's open of a disc file would.
pub const READY: &str = "map-copy.ready";
/// The copy machine's state that opens the source: `0x214292` (state 1 of
/// the switch at `0x21421b` over the table at `0x214858`) pushes the path
/// [`SOURCE_PATH`], calls `0x1a0b40` to open it, stores the result at
/// `0x55bd00` and moves to state 2.
pub const OPEN_STATE: u32 = 1;
/// The path state 1 opens: state 0 (`0x214222`) takes the request at
/// `0x55bf28` and normalises it here (`0x214248`: `0x214db0` with EBX
/// `0x55bd21`), `d:\maps\<name>.map` for a disc map. The main loop's
/// predictive copy names it (`0x12b571` calls `0x163820`, which picks the
/// session's level through `0x163680` and `0x163610` and requests it with
/// `0x213d20`).
pub const SOURCE_PATH: u32 = 0x0055_bd21;
const SOURCE_PATH_LEN: usize = 0x100;
/// The sub-feature keeping N:'s slots across launches when their source is
/// unchanged (`vfs::Config::keep_cache_slots`, set by the boot): on by
/// default; `-map-copy.keep` formats N: as retail does.
pub const KEEP: &str = "map-copy.keep";
/// Wall time one boosted main-loop call may spend stepping the copy while
/// the main menu is up: about one 60 Hz frame, so the menu and its loading
/// widget keep drawing while the copy runs several steps a frame
/// (docs/runtime/notes/2026-12-05-load-cpu-waits.md).
pub const MENU_FRAME_LIMIT: std::time::Duration = std::time::Duration::from_millis(16);
/// The copy job's done byte: cleared when a job is submitted (`0x1a1286`),
/// set by the worker when it finishes. Callers step the machine only while
/// it is set.
pub const JOB_DONE: u32 = 0x0055_bd0c;
/// The XAPI `SwitchToThread` (NtYieldExecution) the loop calls after each
/// step.
pub const SWITCH_TO_THREAD: u32 = 0x002d_2084;
/// Copy machine steps per loading frame: two per MiB, so about 8 MiB.
pub const STEPS: u32 = 16;
/// Destination slot chosen by the guest in state 7.
const COPY_SLOT: u32 = 0x0055_bd10;
/// Give the menu and its shared resources up to 64 MiB per loading frame.
const BOOT_STEPS: u32 = 128;
/// The priority of the copy under way: 0 one the game makes ahead of time, 1
/// one that a screen waits for, 2 the loading screen's own
/// (`0x1638bf`, docs/runtime/cache-slots-host-copy.md).
const COPY_PRIORITY: u32 = 0x0055_bf24;
/// Yields to wait for one job before leaving the rest to the next frame.
pub const YIELDS: u32 = 8;
/// Wall time one boosted loading-frame call may spend stepping the copy
/// before it hands back for the frame to draw: a batch of 64 MiB on a slow
/// host took 11 s in one frame, with the bar at 0% and nothing presented.
pub const FRAME_LIMIT: std::time::Duration = std::time::Duration::from_millis(60);

fn step_budget(ret: u32, fast_boot: bool, state: Option<u32>, slot: Option<u32>) -> u32 {
    if ret == LOADING_LOOP_RETURN
        && fast_boot
        && matches!(state, Some(11 | 12))
        && matches!(slot, Some(0..=2))
    {
        BOOT_STEPS
    } else {
        STEPS
    }
}

/// How the main loop's call to the copy machine runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainLoop {
    /// As the game makes it, once a frame.
    Paced,
    /// [`STEPS`] a frame, step-counted: a light host's lobby ([`LOBBY`]).
    Lobby,
    /// [`STEPS`] a frame within [`MENU_FRAME_LIMIT`]: the main menu is the
    /// active game ([`MENU`]).
    Menu,
}

impl MainLoop {
    /// The mode for the switches. `menu_active` (the main menu is the
    /// active game) is read only when it decides.
    pub fn choose(lobby: bool, menu: bool, menu_active: impl FnOnce() -> bool) -> Self {
        if lobby {
            Self::Lobby
        } else if menu && menu_active() {
            Self::Menu
        } else {
            Self::Paced
        }
    }
}

/// Whether a call to the copy machine returning to `ret` is boosted: the
/// loading screen's always, the main loop's unless it keeps its pace.
pub fn boosted(ret: u32, main_loop: MainLoop) -> bool {
    ret == LOADING_LOOP_RETURN || (main_loop != MainLoop::Paced && ret == MAIN_LOOP_RETURN)
}

/// The source the machine opens at this step: its path when it is in
/// [`OPEN_STATE`], else `None`.
pub fn opening_source(m: &dyn GuestMemory) -> Option<String> {
    if m.u32(crate::map_slots::STATE).ok()? != OPEN_STATE {
        return None;
    }
    let mut b = [0u8; SOURCE_PATH_LEN];
    m.read(SOURCE_PATH, &mut b).ok()?;
    let end = b.iter().position(|&c| c == 0)?;
    std::str::from_utf8(&b[..end]).ok().map(str::to_owned)
}

/// Whether a call returning to `ret` may hold the machine a frame: the
/// main loop's and the loading screen's draw a frame and call again. The
/// flush loop `0x213fa0` (returning to `0x213fc5`) steps back to back with
/// nothing drawn, so it opens at once, as retail.
pub fn may_hold(ret: u32) -> bool {
    ret == MAIN_LOOP_RETURN || ret == LOADING_LOOP_RETURN
}

/// Whether the player waits on a held open from a call returning to
/// `ret`: the loading screen's (`0x1639c2`), whose level resolves at a
/// load's priority (`vfs::level_map::as_urgent`). The main loop's
/// (`0x12b571`, the menu's predictive copy) resolves at background priority.
pub fn player_waits(ret: u32) -> bool {
    ret == LOADING_LOOP_RETURN
}

/// The source the machine holds for, and since when: one line as the hold
/// starts and one as it ends.
static HELD: std::sync::Mutex<Option<(String, timeline::host_clock::Instant)>> = std::sync::Mutex::new(None);

/// Whether the machine's open of `path` (a guest path, [`SOURCE_PATH`])
/// should wait a frame: its VFS file is a store level not resolved yet,
/// now asked for (`native_map::level_waits` over `vfs`), so the level
/// backend's worker resolves it while the game draws, and the step runs
/// once it is ready. With `player` (the player waits, [`player_waits`]) the
/// level resolves at a load's priority. A path with no VFS file of ours,
/// or one that cannot be made ready off the VFS lock, never waits here.
pub fn source_waits(vfs: &std::sync::Mutex<vfs::Vfs>, path: &str, player: bool) -> bool {
    let Some(file) = crate::map_slots::slot_file(path) else {
        return false;
    };
    #[cfg(feature = "gpu")]
    let waits = crate::native_map::level_waits_for(vfs, &file, player);
    // Without the native renderer there is no level reader to ask
    // (`native_map`): the copy opens at once, as retail does.
    #[cfg(not(feature = "gpu"))]
    let waits = {
        let _ = (vfs, &file, player);
        false
    };
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    match (&*held, waits) {
        (Some((p, _)), true) if p == path => {}
        (_, true) => {
            logging::info!(target: "map_copy", "{path}: the copy opens it once its level is resolved, off the game thread");
            *held = Some((path.to_owned(), timeline::host_clock::Instant::now()));
        }
        (Some((p, since)), false) if p == path => {
            logging::info!(target: "map_copy", "{path}: resolved after {} ms; the copy opens it", since.elapsed().as_millis());
            *held = None;
        }
        _ => {}
    }
    waits
}

/// Whether the machine is about to open a level that is still to come to this
/// device.
fn level_waits_for_the_computer(m: &dyn GuestMemory) -> bool {
    if !crate::maps_coming::on() {
        return false;
    }
    let priority = m.u32(COPY_PRIORITY).unwrap_or(0);
    opening_source(m).is_some_and(|path| crate::maps_coming::holds(&path, priority))
}

/// Tells whoever sends maps whether the game is played, and whether this step
/// waits for one ([`crate::maps_coming`]). A loading screen that waits is no
/// play: the map it waits for has to come.
fn waits_for_the_computer(m: &mut dyn GuestMemory, ret: u32) -> bool {
    use crate::layout_glue::ReadGm;
    use crate::level_boot::{MODE_MAINMENU, active_mode};
    use crate::maps_coming;
    maps_coming::arrived(m);
    let holds = level_waits_for_the_computer(&*m);
    if ret == MAIN_LOOP_RETURN {
        maps_coming::plays(active_mode(&ReadGm(&*m)).is_some_and(|mode| mode != MODE_MAINMENU));
    } else if holds {
        maps_coming::plays(false);
    }
    holds
}

/// A boosted call: up to `steps` steps, handing back once `limit` of wall
/// time has passed (the first step always runs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub steps: u32,
    pub limit: Option<std::time::Duration>,
}

/// How a call to the copy machine returning to `ret` runs: `None` as the
/// game makes it, else the boosted body. The main loop calls the machine
/// every frame, idle too (the job-done byte stays set), so an idle machine
/// gets the original call there and no body: a copy that call starts is
/// boosted from the next frame. The loading screen's call must present, so
/// it hands back within [`FRAME_LIMIT`]; the menu's within
/// [`MENU_FRAME_LIMIT`]; a light host's lobby batches stay step-counted.
fn plan_call(
    ret: u32,
    main_loop: MainLoop,
    fast_boot: bool,
    state: Option<u32>,
    slot: Option<u32>,
) -> Option<Plan> {
    if !boosted(ret, main_loop) || (ret == MAIN_LOOP_RETURN && state == Some(0)) {
        return None;
    }
    let limit = match (ret, main_loop) {
        (LOADING_LOOP_RETURN, _) => Some(FRAME_LIMIT),
        (_, MainLoop::Menu) => Some(MENU_FRAME_LIMIT),
        _ => None,
    };
    Some(Plan { steps: step_budget(ret, fast_boot, state, slot), limit })
}

/// Wall time a game's main-loop call may give the host copy
/// ([`crate::map_copy_direct::advance`], at least one chunk) before the
/// game's own step: the next level's background copy (05b behind 05a)
/// moves a few MiB a frame at disk speed instead of a MiB every two
/// frames through the job worker.
pub const GAME_FRAME_LIMIT: std::time::Duration = std::time::Duration::from_millis(2);

/// A main-loop call that keeps its pace (a game) while a payload copies
/// (state 11) with `map-copy.direct` on: the game's own one step, the host
/// copying chunks before it within [`GAME_FRAME_LIMIT`]. The step count
/// and order are the game's; only the chunks the host takes no longer
/// wait for the job worker.
fn paced_direct(ret: u32, main_loop: MainLoop, direct: bool, state: Option<u32>) -> Option<Plan> {
    (direct
        && ret == MAIN_LOOP_RETURN
        && main_loop == MainLoop::Paced
        && state == Some(crate::map_copy_direct::PAYLOAD))
        .then_some(Plan { steps: 1, limit: Some(GAME_FRAME_LIMIT) })
}

/// The boosted call: the step the loop asked for, then up to `steps - 1`
/// more, each once the job before it is done, yielding as the loop does.
/// Stops when the machine is idle or a job is still running after `yields`
/// yields. Returns the last step's AL.
pub async fn steps(cx: Cx, steps: u32, yields: u32) -> EntryResult {
    steps_within(cx, steps, yields, None, None).await
}

/// [`steps`] that also stops once `limit` of wall time has passed since the
/// first step, so a slow host still presents a loading frame (and advances
/// the bar) every [`FRAME_LIMIT`] rather than once per whole batch. The
/// first step always runs, so the copy always moves.
///
/// With `direct`, the host copies the payload's chunks before each step
/// ([`crate::map_copy_direct::advance`]) within the same limit, and the
/// machine's own steps take the last chunk and the states around the
/// payload.
pub async fn steps_within(
    cx: Cx,
    steps: u32,
    yields: u32,
    limit: Option<std::time::Duration>,
    direct: Option<Arc<dyn PayloadFiles>>,
) -> EntryResult {
    let copy = GuestCall::new(guest_layout::points::CACHE_COPY_STEP.base);
    let began = timeline::host_clock::Instant::now();
    let until = limit.map(|l| began + l);
    let host_chunks = |cx: &Cx| -> Result<(), EntryError> {
        if let Some(files) = &direct {
            crate::map_copy_direct::advance(cx, files.as_ref(), until)?;
        }
        Ok(())
    };
    host_chunks(&cx)?;
    let mut eax = cx.call(copy.clone()).await?.eax;
    for _ in 1..steps {
        if limit.is_some_and(|l| began.elapsed() >= l) {
            break;
        }
        if cx.read(|m| m.u32(crate::map_slots::STATE))? == 0 {
            break;
        }
        let mut done = false;
        for _ in 0..yields {
            cx.call(GuestCall::new(SWITCH_TO_THREAD)).await?;
            if cx.read(|m| m.u8(JOB_DONE))? != 0 {
                done = true;
                break;
            }
        }
        if !done {
            break;
        }
        // The hook looked at the first step only.
        if cx.read(level_waits_for_the_computer) {
            break;
        }
        host_chunks(&cx)?;
        eax = cx.call(copy.clone()).await?.eax;
    }
    Ok(Ret::new(eax & 0xff, 0))
}

pub struct MapCopy;

impl hooks::Feature for MapCopy {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            FEATURE,
            "Copy maps to their cache slots several steps a loading frame",
        )
        .doc("docs/runtime/cache-slots.md")
    }
    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.calls_guest_slice(GUEST_CALLS);
        crate::maps_coming::rehearse();
        let fast_boot = b.switches().feature("map-copy.boot", true);
        let lobby = b.switches().feature(LOBBY, false);
        let menu = b.switches().feature(MENU, true);
        let direct = b.switches().feature(crate::map_copy_direct::DIRECT, true);
        // The slot bound as a view of its source, where the host copies.
        let alias = b.switches().feature(crate::map_copy_direct::ALIAS, true);
        crate::map_copy_direct::set_alias(direct && alias);
        // Read by the boot for the VFS; named here so the switch is known.
        let _ = b.switches().feature(KEEP, true);
        let ready = b.switches().feature(READY, true);
        b.raw().before(
            &guest_layout::points::CACHE_COPY_STEP,
            "several copy steps a loading frame",
            move |c| {
                let mut mem = c.ctx.runtime().memory();
                // The slots the boot kept, logged once; an idle machine
                // ends the last copy's log line.
                crate::map_copy_direct::census(&*mem);
                if mem.u32(crate::map_slots::STATE).ok() == Some(0) {
                    crate::map_copy_direct::idle();
                }
                // A payload's log line ends when the machine leaves it.
                if let Ok(state) = mem.u32(crate::map_slots::STATE) {
                    crate::map_copy_direct::observe(state);
                }
                // Every payload's source is recorded, whoever steps the
                // machine (N: kept across launches).
                if let Some(start) = crate::map_copy_direct::payload_start(&*mem) {
                    drop(mem);
                    if let Some(files) = crate::map_copy_direct::installed() {
                        crate::map_copy_direct::note_start(start, files.as_ref());
                    }
                    mem = c.ctx.runtime().memory();
                }
                let ret = mem.u32(c.cpu.esp)?;
                if ret != LOADING_LOOP_RETURN && ret != MAIN_LOOP_RETURN {
                    return Ok(Flow::Continue);
                }
                // A computer still sends maps to this device: a level that
                // is not here waits, and the ones that came are tried again.
                if crate::maps_coming::linked() && waits_for_the_computer(&mut *mem, ret) {
                    drop(mem);
                    c.cpu.eax &= !0xff;
                    return c.ret(0).map(Flow::Return);
                }
                // About to open a store level the VFS has not resolved
                // (the menu's predictive copy): ask for it and skip this
                // step, so the game draws while the level backend's worker
                // resolves it; the loop calls again next frame. Guest
                // memory and the VFS are never held together.
                if ready && may_hold(ret)
                    && let Some(path) = opening_source(&*mem)
                {
                    drop(mem);
                    if let Some(vfs) = mounted_vfs()
                        && source_waits(&vfs, &path, player_waits(ret))
                    {
                        // Both callers drop AL (the main loop at
                        // `0x12b571`, the loading loop's `SwitchToThread`
                        // at `0x1639c2`).
                        c.cpu.eax &= !0xff;
                        return c.ret(0).map(Flow::Return);
                    }
                    mem = c.ctx.runtime().memory();
                }
                let state = mem.u32(crate::map_slots::STATE).ok();
                // The main loop calls every frame; the mode is read only
                // while it copies.
                let main_loop = if ret == MAIN_LOOP_RETURN && state != Some(0) {
                    MainLoop::choose(lobby, menu, || {
                        crate::level_boot::active_mode(&*mem) == Some(crate::level_boot::MODE_MAINMENU)
                    })
                } else {
                    MainLoop::Paced
                };
                let plan = plan_call(ret, main_loop, fast_boot, state, mem.u32(COPY_SLOT).ok())
                    .or_else(|| paced_direct(ret, main_loop, direct, state));
                let Some(plan) = plan else {
                    return Ok(Flow::Continue);
                };
                drop(mem);
                let files = if direct { crate::map_copy_direct::installed() } else { None };
                // The steps it calls return to the body, not to the loop,
                // so they run the machine itself.
                c.answer_async(move |cx| -> EntryFuture {
                    Box::pin(steps_within(cx, plan.steps, YIELDS, plan.limit, files.clone()))
                })
            },
        );
        // No state of its own: the copy is the game's, in guest memory.
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

/// The VFS the levels are mounted on, when a level reader is
/// (`native_map::mounted_vfs`); none without the native renderer.
#[cfg(feature = "gpu")]
fn mounted_vfs() -> Option<std::sync::Arc<std::sync::Mutex<vfs::Vfs>>> {
    crate::native_map::mounted_vfs()
}

#[cfg(not(feature = "gpu"))]
fn mounted_vfs() -> Option<std::sync::Arc<std::sync::Mutex<vfs::Vfs>>> {
    None
}

#[cfg(all(test, feature = "gpu"))]
mod ready_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_slots::STATE;
    use guest_layout::entry::{EntryError, Regs, testing};
    use guest_layout::memory::GuestMemory;
    use guest_layout::testing::FakeGuest;

    const MIB: usize = 1 << 20;

    /// A copy machine with the shape the loop sees: per chunk, a step that
    /// submits the read, then one that takes it and submits the write;
    /// a job completes on the worker's next slice (a yield). Synthetic
    /// bytes, no game data.
    #[derive(Clone, Debug, PartialEq)]
    struct Machine {
        source: Vec<u8>,
        at: usize,
        chunk: usize,
        buffer: Vec<u8>,
        slot: Vec<u8>,
        checksum: u32,
        /// 0 idle, 1 read submitted, 2 write submitted.
        state: u32,
        /// The submitted job, until a yield runs it.
        pending: bool,
        /// Every step's state on entry, in order.
        trace: Vec<u32>,
        /// Yields before a job completes (the worker's slices).
        slices: u32,
        waited: u32,
    }

    impl Machine {
        fn new(len: usize, chunk: usize) -> Self {
            Machine {
                source: (0..len).map(|i| (i * 31 + 7) as u8).collect(),
                at: 0,
                chunk,
                buffer: Vec::new(),
                slot: Vec::new(),
                checksum: 0,
                state: 1,
                pending: false,
                trace: Vec::new(),
                slices: 1,
                waited: 0,
            }
        }
        fn guest(&self) -> FakeGuest {
            let mut g = FakeGuest::new();
            g.put_u32(STATE, 0).put_u8(JOB_DONE, 1);
            g
        }
        fn submit(&mut self, m: &mut dyn GuestMemory) {
            self.pending = true;
            self.waited = 0;
            m.set_u8(JOB_DONE, 0).unwrap();
        }
        /// The copy machine. Steps only while the job-done byte is set.
        fn step(&mut self, m: &mut dyn GuestMemory) -> u32 {
            assert_eq!(m.u8(JOB_DONE).unwrap(), 1, "stepped with a job running");
            self.trace.push(self.state);
            match self.state {
                1 => {
                    let end = (self.at + self.chunk).min(self.source.len());
                    self.buffer = self.source[self.at..end].to_vec();
                    self.state = 2;
                    self.submit(m);
                }
                2 => {
                    for q in self.buffer.chunks(4) {
                        let mut w = [0u8; 4];
                        w[..q.len()].copy_from_slice(q);
                        self.checksum ^= u32::from_le_bytes(w);
                    }
                    self.slot.extend_from_slice(&self.buffer);
                    self.at += self.buffer.len();
                    self.state = if self.at < self.source.len() { 1 } else { 0 };
                    if self.state != 0 {
                        // Write submitted, next read after it.
                        self.submit(m);
                    }
                }
                s => panic!("stepped in state {s}"),
            }
            m.set_u32(STATE, self.state).unwrap();
            1
        }
        /// SwitchToThread: the worker's slice.
        fn yield_(&mut self, m: &mut dyn GuestMemory) {
            if self.pending {
                self.waited += 1;
                if self.waited >= self.slices {
                    self.pending = false;
                    m.set_u8(JOB_DONE, 1).unwrap();
                }
            }
        }
        fn callee(&mut self, c: &GuestCall, m: &mut dyn GuestMemory) -> Regs {
            let eax = match c.target {
                t if t == guest_layout::points::CACHE_COPY_STEP.base => self.step(m),
                SWITCH_TO_THREAD => {
                    self.yield_(m);
                    1
                }
                t => panic!("unexpected call to {t:#x}"),
            };
            Regs {
                eax,
                ..Default::default()
            }
        }
    }

    fn boxed(n: u32, y: u32) -> impl Fn(Cx) -> EntryFuture + Send + Sync {
        move |cx| Box::pin(steps(cx, n, y))
    }

    /// Runs the loading loop until the copy is idle: each frame steps the
    /// machine (once, or through the boosted body) if its job is done,
    /// then yields. Returns the machine and the frames drawn.
    fn load(mut m: Machine, boost: Option<(u32, u32)>) -> (Machine, u32) {
        let mut g = m.guest();
        g.put_u32(STATE, m.state);
        let mut frames = 0;
        while g.u32(STATE).unwrap() != 0 {
            frames += 1;
            assert!(frames < 100_000, "the copy never finished");
            if g.u8(JOB_DONE).unwrap() != 0 {
                match boost {
                    None => {
                        m.step(&mut g);
                    }
                    Some((n, y)) => {
                        let run = testing::run(&boxed(n, y), g, Regs::default(), |c, mem| {
                            m.callee(c, mem)
                        });
                        assert_eq!(run.result, Ok(Ret::new(1, 0)));
                        g = run.guest;
                    }
                }
            }
            m.yield_(&mut g);
        }
        (m, frames)
    }

    #[test]
    fn a_boosted_copy_makes_the_same_steps_and_bytes_in_fewer_frames() {
        let len = 20 * MIB + 12_345;
        let (plain, plain_frames) = load(Machine::new(len, MIB), None);
        let (boosted, boosted_frames) = load(Machine::new(len, MIB), Some((STEPS, YIELDS)));
        // Same results: every byte, the checksum, the machine's whole
        // sequence of steps.
        assert_eq!(boosted.slot, boosted.source);
        assert_eq!(boosted.slot, plain.slot);
        assert_eq!(boosted.checksum, plain.checksum);
        assert_eq!(boosted.trace, plain.trace);
        // Less waiting: 21 chunks, two steps each, one frame a step before;
        // STEPS a frame now.
        assert_eq!(plain_frames, 42);
        assert_eq!(boosted_frames, 42u32.div_ceil(STEPS));
    }

    #[test]
    fn menu_and_shared_payloads_need_fewer_presents_for_the_same_jobs() {
        for state in [11, 12] {
            for slot in 0..=2 {
                assert_eq!(
                    step_budget(LOADING_LOOP_RETURN, true, Some(state), Some(slot)),
                    BOOT_STEPS
                );
                // The main loop's call keeps the 16-step budget.
                assert_eq!(
                    step_budget(MAIN_LOOP_RETURN, true, Some(state), Some(slot)),
                    STEPS
                );
            }
        }
        for (enabled, state, slot) in [
            (false, Some(11), Some(0)),
            (true, Some(11), Some(3)),
            (true, Some(7), Some(2)),
            (true, None, None),
        ] {
            assert_eq!(
                step_budget(LOADING_LOOP_RETURN, enabled, state, slot),
                STEPS
            );
        }
        let source = Machine::new(128 * 1024 + 7, 1024);
        let (previous, old_frames) = load(source.clone(), Some((STEPS, YIELDS)));
        let budget = step_budget(LOADING_LOOP_RETURN, true, Some(12), Some(2));
        let (fast, frames) = load(source, Some((budget, YIELDS)));
        assert_eq!(fast, previous);
        assert_eq!((old_frames, frames), (17, 3));
    }

    #[test]
    fn a_slow_worker_still_copies_everything_the_same() {
        let len = 5 * MIB;
        let mut slow = Machine::new(len, MIB);
        slow.slices = 3;
        let (plain, plain_frames) = load(slow.clone(), None);
        let (boosted, boosted_frames) = load(slow, Some((STEPS, YIELDS)));
        assert_eq!(
            (boosted.slot.clone(), boosted.trace.clone()),
            (plain.slot, plain.trace)
        );
        assert!(
            boosted_frames < plain_frames,
            "{boosted_frames} vs {plain_frames}"
        );
    }

    #[test]
    fn a_spent_time_limit_hands_back_after_the_first_step() {
        let mut m = Machine::new(4 * MIB, MIB);
        let mut g = m.guest();
        g.put_u32(STATE, 1);
        let f = |cx| -> EntryFuture {
            Box::pin(steps_within(cx, STEPS, YIELDS, Some(std::time::Duration::ZERO), None))
        };
        let run = testing::run(&f, g, Regs::default(), |c, mem| m.callee(c, mem));
        assert_eq!(run.result, Ok(Ret::new(1, 0)));
        assert_eq!(m.trace, vec![1], "one step, the rest left to the next frame");
    }

    #[test]
    fn a_job_that_outlasts_the_yields_leaves_the_rest_to_the_next_frame() {
        let mut m = Machine::new(4 * MIB, MIB);
        m.slices = YIELDS + 1;
        let mut g = m.guest();
        g.put_u32(STATE, 1);
        let run = testing::run(&boxed(STEPS, YIELDS), g, Regs::default(), |c, mem| {
            m.callee(c, mem)
        });
        assert_eq!(run.result, Ok(Ret::new(1, 0)));
        let copy = GuestCall::new(guest_layout::points::CACHE_COPY_STEP.base);
        let mut want = vec![copy];
        want.extend((0..YIELDS).map(|_| GuestCall::new(SWITCH_TO_THREAD)));
        assert_eq!(run.calls, want);
        assert_eq!(m.trace, [1]);
    }

    #[test]
    fn nothing_more_runs_once_the_machine_is_idle() {
        // Half a chunk: read, then write and idle.
        let mut m = Machine::new(MIB / 2, MIB);
        let mut g = m.guest();
        g.put_u32(STATE, 1);
        let run = testing::run(&boxed(STEPS, YIELDS), g, Regs::default(), |c, mem| {
            m.callee(c, mem)
        });
        assert_eq!(run.result, Ok(Ret::new(1, 0)));
        assert_eq!(m.trace, [1, 2]);
        assert_eq!(run.guest.u32(STATE), Ok(0));
        assert_eq!(
            run.calls.last(),
            Some(&GuestCall::new(guest_layout::points::CACHE_COPY_STEP.base))
        );
        assert_eq!(m.slot, m.source);
    }

    #[test]
    fn a_level_that_is_still_to_come_waits_and_the_sending_goes_on() {
        use crate::maps_coming::{tell, tests, wants};
        let _alone = tests::alone();
        let mut g = FakeGuest::new();
        let mut path = b"d:\\maps\\zanzibar.map".to_vec();
        path.resize(SOURCE_PATH_LEN, 0);
        g.put_u32(STATE, OPEN_STATE)
            .put(SOURCE_PATH, &path)
            .put_u32(COPY_PRIORITY, 2)
            .put(0x0055_acac, &[0; 0x840]);
        assert!(
            !waits_for_the_computer(&mut g, LOADING_LOOP_RETURN),
            "nobody sends"
        );
        tell(tests::coming(&["zanzibar"]));
        crate::maps_coming::plays(true);
        assert!(waits_for_the_computer(&mut g, LOADING_LOOP_RETURN));
        assert!(!wants().plays, "a loading screen that waits is no play");
        assert_eq!(wants().picked, ["zanzibar"]);
        g.put_u32(STATE, OPEN_STATE + 1);
        assert!(
            !waits_for_the_computer(&mut g, LOADING_LOOP_RETURN),
            "it is open"
        );
        g.put_u32(STATE, OPEN_STATE);
        tell(tests::coming(&[]));
        assert!(
            !waits_for_the_computer(&mut g, LOADING_LOOP_RETURN),
            "it came"
        );
    }

    #[test]
    fn one_step_is_the_original_call() {
        let mut m = Machine::new(4 * MIB, MIB);
        let mut g = m.guest();
        g.put_u32(STATE, 1);
        let run = testing::run(&boxed(1, YIELDS), g, Regs::default(), |c, mem| {
            m.callee(c, mem)
        });
        assert_eq!(
            run.calls,
            [GuestCall::new(guest_layout::points::CACHE_COPY_STEP.base)]
        );
        assert_eq!(run.result, Ok(Ret::new(1, 0)));
    }

    #[test]
    fn a_fault_reading_the_machine_ends_the_call() {
        // Nothing mapped: the first step runs, the state read faults.
        let run = testing::run(
            &boxed(STEPS, YIELDS),
            FakeGuest::new(),
            Regs::default(),
            |_, _| Regs::default(),
        );
        assert!(matches!(run.result, Err(EntryError::Fault(_))));
        assert_eq!(run.calls.len(), 1);
    }

    #[test]
    fn the_feature_plans_one_before_hook_on_the_copy_machine() {
        let mut r = hooks::Registry::new(hooks::Switches::defaults());
        r.add(&MapCopy).unwrap();
        let plan = r.build(&hooks::Base).unwrap_or_else(|e| panic!("{e:?}"));
        let text = plan.text();
        assert!(text.contains("CACHE_COPY_STEP"), "{text}");
        assert!(
            text.contains("several copy steps a loading frame"),
            "{text}"
        );
        // Switched off, nothing is hooked.
        let mut r = hooks::Registry::new(hooks::Switches::parse("-map-copy").unwrap());
        r.add(&MapCopy).unwrap();
        let plan = r.build(&hooks::Base).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(!plan.text().contains("CACHE_COPY_STEP"), "{}", plan.text());
    }

    #[test]
    fn the_main_loop_is_boosted_in_a_light_lobby_or_the_menu_only() {
        use MainLoop::*;
        for main_loop in [Paced, Lobby, Menu] {
            assert!(boosted(LOADING_LOOP_RETURN, main_loop));
            // The flush loop's (0x213fc0) never.
            assert!(!boosted(0x0021_3fc5, main_loop));
        }
        // The main loop's call (0x12b56c) on a light host or in the menu.
        assert_eq!(MAIN_LOOP_RETURN, 0x0012_b571);
        assert!(!boosted(MAIN_LOOP_RETURN, Paced));
        assert!(boosted(MAIN_LOOP_RETURN, Lobby));
        assert!(boosted(MAIN_LOOP_RETURN, Menu));
    }

    #[test]
    fn the_menu_boost_needs_its_switch_and_the_main_menu() {
        use MainLoop::*;
        assert_eq!(MainLoop::choose(false, true, || true), Menu);
        // A campaign or multiplayer game, or none active: the game's pace.
        assert_eq!(MainLoop::choose(false, true, || false), Paced);
        // `-map-copy.menu`: the game's pace, and the mode is not read.
        assert_eq!(MainLoop::choose(false, false, || panic!("read the mode")), Paced);
        // A light host's lobby boost stays step-counted, menu or not.
        assert_eq!(MainLoop::choose(true, true, || panic!("read the mode")), Lobby);
        assert_eq!(MainLoop::choose(true, false, || true), Lobby);
    }

    #[test]
    fn an_idle_machine_gets_the_main_loop_call_as_it_is() {
        use MainLoop::*;
        // Idle: the original call, every frame of a match or the menu.
        for main_loop in [Lobby, Menu] {
            assert_eq!(plan_call(MAIN_LOOP_RETURN, main_loop, true, Some(0), Some(3)), None);
        }
        // Copying: the 16-step budget, whatever the slot: step-counted in a
        // light host's lobby, within MENU_FRAME_LIMIT in the menu.
        for slot in 0..=5 {
            assert_eq!(
                plan_call(MAIN_LOOP_RETURN, Lobby, true, Some(12), Some(slot)),
                Some(Plan { steps: STEPS, limit: None })
            );
            assert_eq!(
                plan_call(MAIN_LOOP_RETURN, Menu, true, Some(12), Some(slot)),
                Some(Plan { steps: STEPS, limit: Some(MENU_FRAME_LIMIT) })
            );
        }
        assert_eq!(plan_call(MAIN_LOOP_RETURN, Paced, true, Some(12), Some(3)), None);
        // The loading screen's call is boosted as before, idle or not, and
        // hands back within FRAME_LIMIT.
        assert_eq!(
            plan_call(LOADING_LOOP_RETURN, Paced, true, Some(0), None),
            Some(Plan { steps: STEPS, limit: Some(FRAME_LIMIT) })
        );
        assert_eq!(
            plan_call(LOADING_LOOP_RETURN, Paced, true, Some(12), Some(2)),
            Some(Plan { steps: BOOT_STEPS, limit: Some(FRAME_LIMIT) })
        );
        for main_loop in [Lobby, Menu] {
            assert_eq!(plan_call(0x0021_3fc5, main_loop, true, Some(12), Some(3)), None);
        }
    }

    /// In a game the main loop keeps its one step a frame; with
    /// `map-copy.direct` the host copies chunks before it while the payload
    /// copies (state 11), within GAME_FRAME_LIMIT, and nowhere else.
    #[test]
    fn a_games_call_at_the_payload_gets_the_host_copy_and_its_one_step() {
        use MainLoop::*;
        let one = Some(Plan { steps: 1, limit: Some(GAME_FRAME_LIMIT) });
        assert_eq!(paced_direct(MAIN_LOOP_RETURN, Paced, true, Some(11)), one);
        // Not between chunks, not idle, not with the switch off.
        for state in [None, Some(0), Some(8), Some(12), Some(13)] {
            assert_eq!(paced_direct(MAIN_LOOP_RETURN, Paced, true, state), None);
        }
        assert_eq!(paced_direct(MAIN_LOOP_RETURN, Paced, false, Some(11)), None);
        // The boosted modes and the other callers keep their own plans.
        for main_loop in [Lobby, Menu] {
            assert_eq!(paced_direct(MAIN_LOOP_RETURN, main_loop, true, Some(11)), None);
        }
        assert_eq!(paced_direct(LOADING_LOOP_RETURN, Paced, true, Some(11)), None);
        assert_eq!(paced_direct(0x0021_3fc5, Paced, true, Some(11)), None);
    }

    /// A campaign start from the difficulty menu: the menu's loading widget
    /// is up while the main loop steps the copy once a frame (05a on
    /// lab-mac: 814 MB at 1 MiB every two frames, 1,890 frames, 31.5 s).
    /// Boosted in the menu, the level's copy into a campaign slot makes the
    /// same steps in the same order with the same bytes and checksum, in a
    /// sixteenth of the frames while the host keeps within the limit.
    #[test]
    fn a_boosted_menu_copy_makes_the_same_steps_and_bytes_in_fewer_frames() {
        let plan = plan_call(MAIN_LOOP_RETURN, MainLoop::Menu, true, Some(12), Some(4)).unwrap();
        assert_eq!(plan.limit, Some(MENU_FRAME_LIMIT));
        let len = 30 * MIB + 4_321;
        let (plain, plain_frames) = load(Machine::new(len, MIB), None);
        let (boosted, boosted_frames) = load(Machine::new(len, MIB), Some((plan.steps, YIELDS)));
        assert_eq!(boosted.slot, boosted.source);
        assert_eq!(
            (&boosted.slot, &boosted.trace, boosted.checksum),
            (&plain.slot, &plain.trace, plain.checksum)
        );
        // 31 chunks, two steps each: a frame a step before, 16 a frame now.
        assert_eq!(plain_frames, 62);
        assert_eq!(boosted_frames, 62u32.div_ceil(STEPS));
    }

    /// The System Link lobby's wait: the main loop steps the machine once a
    /// frame while the job-done byte is set (`0x12b564`), the worker
    /// finishing a job between frames. Boosted from the main loop's return
    /// address, the slot 3 copy makes the same steps in the same order with
    /// the same bytes and checksum, in fewer frames.
    #[test]
    fn a_boosted_lobby_copy_makes_the_same_steps_and_bytes_in_fewer_frames() {
        // Lockout-sized payload in the multiplayer slot, a copy in state 12.
        let budget = step_budget(MAIN_LOOP_RETURN, true, Some(12), Some(3));
        assert_eq!(budget, STEPS);
        let len = 40 * MIB + 777;
        let (plain, plain_frames) = load(Machine::new(len, MIB), None);
        let (boosted, boosted_frames) = load(Machine::new(len, MIB), Some((budget, YIELDS)));
        assert_eq!(boosted.slot, boosted.source);
        assert_eq!(boosted.slot, plain.slot);
        assert_eq!(boosted.checksum, plain.checksum);
        assert_eq!(boosted.trace, plain.trace);
        // 41 chunks, two steps each: a frame a step before, 16 a frame now.
        assert_eq!(plain_frames, 82);
        assert_eq!(boosted_frames, 82u32.div_ceil(STEPS));
        // A worker slower than a frame still copies the same.
        let mut slow = Machine::new(3 * MIB, MIB);
        slow.slices = 2;
        let (plain, plain_frames) = load(slow.clone(), None);
        let (boosted, boosted_frames) = load(slow, Some((budget, YIELDS)));
        assert_eq!(
            (&boosted.slot, &boosted.trace, boosted.checksum),
            (&plain.slot, &plain.trace, plain.checksum)
        );
        assert!(
            boosted_frames < plain_frames,
            "{boosted_frames} vs {plain_frames}"
        );
    }

    #[test]
    fn the_lobby_and_menu_switches_keep_the_hook_on_the_copy_machine() {
        for spec in ["map-copy.lobby", "-map-copy.lobby", "map-copy.menu", "-map-copy.menu"] {
            let mut r = hooks::Registry::new(hooks::Switches::parse(spec).unwrap());
            r.add(&MapCopy).unwrap();
            let plan = r.build(&hooks::Base).unwrap_or_else(|e| panic!("{e:?}"));
            let text = plan.text();
            assert!(
                text.contains("several copy steps a loading frame"),
                "{spec}: {text}"
            );
        }
    }
}
