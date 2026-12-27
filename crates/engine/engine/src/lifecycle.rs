//! The game lifecycle drivers and their table (docs/engine/engine/world-teardown.md,
//! "The drivers" and "The table"): new map `0x137ca0`, dispose map
//! `0x137d00`, activate BSP `0x137d40` and deactivate BSP `0x137da0`, each a
//! walk over the 68-row table at `0x440dd8`.
//!
//! The table is [`TABLE`]: one [`Row`] per retail row, four [`Slot`]s each
//! (retail's columns 2 to 5). A slot a lane has not ported is
//! [`Slot::Guest`], a guest call the driver makes in retail's place and
//! order; [`Slot::Native`] is a Rust body over the driver's `Cx` that stands
//! for retail's callback at its `entry` (the objects row,
//! [`crate::lifecycle_objects`], the object placements' new-map slot, and the
//! physics constants and kill volume slots over `sim_game`);
//! [`Slot::None`] is a null word or the shared no-op `0x175f40`. The
//! walk is [`Walk`], a stage machine in the shape of
//! [`crate::havok_bracket::Bracket`]: `advance(m, eax)` does what retail does
//! between two calls and names the next call. [`new_map`], [`dispose_map`],
//! [`activate_bsp`] and [`deactivate_bsp`] are the async entries that run it.
//!
//! Retail's order, from `h2 disasm` at each entry (the page's "The drivers"
//! table):
//!
//! | Driver | Before the rows | Rows | After the rows |
//! |---|---|---|---|
//! | `0x137ca0` (`ret 4`) | `_controlfp(0x9001f, 0xfffff)`; globals byte `+0` = 1; `0x137dd0(options)` | first to last, column 2 | `+0` = 0, `+1` = 1 |
//! | `0x137d00` | globals byte `+0x1120` = 0 | last to first, column 3 | `+1` = 0 |
//! | `0x137d40` | the three `0x40`-byte tables at `+0x1138`, `+0x1178`, `+0x11b8` cleared; active BSP `+2` = `[0x4686c4]` | first to last, column 4 | none |
//! | `0x137da0` | none | last to first, column 5 | active BSP `+2` = -1 |
//!
//! The game globals pointer `[0x4e6948]` is read again after the rows, as
//! retail does, so a row that moves the block is followed.
//!
//! The differential is `tests/lifecycle_differential.rs`: the lifted drivers
//! beside [`Walk`] with every callback stubbed and logged, over the image's
//! own table.

use std::future::Future;
use std::pin::Pin;

use guest_layout::entry::{Cx, EntryFuture, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_game::kill_volumes::{self, KillVolumes};
use sim_game::physics_constants::{self, Constants};
use sim_objects::placement_state::PlacementState;
use sim_world::Access;

use crate::sim_tick::RowFuture;

/// The new-map driver's entry.
pub const NEW_MAP: u32 = 0x0013_7ca0;
/// The dispose-map driver's entry.
pub const DISPOSE_MAP: u32 = 0x0013_7d00;
/// The activate-BSP driver's entry.
pub const ACTIVATE_BSP: u32 = 0x0013_7d40;
/// The deactivate-BSP driver's entry.
pub const DEACTIVATE_BSP: u32 = 0x0013_7da0;
/// The options copy `new_map` calls (`ret 4`).
pub const COPY_OPTIONS: u32 = 0x0013_7dd0;
/// The CRT's `_controlfp`, which `new_map` calls first.
pub const CONTROLFP: u32 = 0x0032_12d6;
/// `_controlfp`'s arguments in `new_map`: the mask and the control word.
pub const CONTROLFP_ARGS: [u32; 2] = [0x0009_001f, 0x000f_ffff];
/// The shared no-op callback: a row that holds it is [`Slot::None`].
pub const NO_OP: u32 = 0x0017_5f40;

/// The game globals pointer.
pub const GLOBALS: u32 = 0x004e_6948;
/// The loaded BSP index (a word).
pub const LOADED_BSP: u32 = 0x0046_86c4;
/// The object placement globals' pointer; the block's first word is the
/// structure the placed objects were last matched to.
pub const PLACEMENT_GLOBALS: u32 = 0x004e_0324;
/// The table's first row.
pub const TABLE_BASE: u32 = 0x0044_0dd8;
/// A row's size in bytes (nine words).
pub const ROW_BYTES: u32 = 0x24;

/// The globals' running byte, set for the length of `new_map`'s rows.
const G_LOADING: u32 = 0;
/// The globals' map-loaded byte.
const G_LOADED: u32 = 1;
/// The globals' active BSP word, -1 for none.
const G_BSP: u32 = 2;
/// The byte `dispose_map` clears first.
const G_DISPOSING: u32 = 0x1120;
const AI_NEW_MAP: u32 = 0x001c_79e0;
const AI_ACTIVATE_BSP: u32 = 0x001c_7bb0;
const AI_DEACTIVATE_BSP: u32 = 0x001c_7f60;
/// The three `0x40`-byte tables `activate_bsp` clears.
const G_CLEARED: [u32; 3] = [0x1138, 0x1178, 0x11b8];
/// The dwords in each cleared table (`rep stosd` with `ecx` = 0x10).
const CLEARED_DWORDS: u32 = 0x10;

/// One of a row's four callbacks.
#[derive(Clone, Copy)]
pub enum Slot {
    /// A null word or the shared no-op: the driver makes no call.
    None,
    /// Retail's callback at this address, called by the driver.
    Guest(u32),
    /// A Rust body over the stores; the async entries have no `Access`, so a
    /// walk that reaches one names the gap ([`Next::Rust`]).
    Rust(for<'a> fn(&'a mut Access<'_>) -> RowFuture<'a>),
    /// A Rust body that runs over the driver's own [`Cx`]: the stores it
    /// owns are process statics (`sim_objects::store::OBJECT_TABLE`) and its
    /// callouts are `cx.call`. `entry` is retail's callback it replaces, so
    /// the differential against the lifted driver sees the same call.
    Native { entry: u32, run: fn(Cx) -> NativeFuture },
}

/// The future of a [`Slot::Native`] body. A fault in guest memory or a
/// callout is a named panic in the body, as in the kernels it runs.
pub type NativeFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

impl Slot {
    /// The guest address a [`Slot::Guest`] calls.
    pub fn guest(self) -> Option<u32> {
        match self {
            Slot::Guest(addr) => Some(addr),
            _ => None,
        }
    }

    /// Retail's callback address for a slot that has one: a guest call, or
    /// the callback a [`Slot::Native`] replaces.
    pub fn address(self) -> Option<u32> {
        match self {
            Slot::Guest(addr) | Slot::Native { entry: addr, .. } => Some(addr),
            _ => None,
        }
    }
}

/// One table row: retail's columns 2 to 5.
#[derive(Clone, Copy)]
pub struct Row {
    pub name: &'static str,
    pub new_map: Slot,
    pub dispose_map: Slot,
    pub activate_bsp: Slot,
    pub deactivate_bsp: Slot,
}

/// Which of the four columns a walk runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    NewMap,
    DisposeMap,
    ActivateBsp,
    DeactivateBsp,
}

impl Column {
    /// The column's word index in a retail row.
    pub const fn word(self) -> u32 {
        match self {
            Column::NewMap => 2,
            Column::DisposeMap => 3,
            Column::ActivateBsp => 4,
            Column::DeactivateBsp => 5,
        }
    }

    /// Whether the map epoch moves after this column's walk: a map is
    /// disposed or a BSP deactivated.
    pub const fn epoch_moves(self) -> bool {
        matches!(self, Column::DisposeMap | Column::DeactivateBsp)
    }

    /// Whether the rows run last to first.
    pub const fn backward(self) -> bool {
        matches!(self, Column::DisposeMap | Column::DeactivateBsp)
    }
}

impl Row {
    pub fn slot(&self, column: Column) -> Slot {
        match column {
            Column::NewMap => self.new_map,
            Column::DisposeMap => self.dispose_map,
            Column::ActivateBsp => self.activate_bsp,
            Column::DeactivateBsp => self.deactivate_bsp,
        }
    }
}

const N: Slot = Slot::None;

const fn g(addr: u32) -> Slot {
    Slot::Guest(addr)
}

const fn native(entry: u32, run: fn(Cx) -> NativeFuture) -> Slot {
    Slot::Native { entry, run }
}

/// `0xd4e20`: the object placements' new-map callback.
fn placement_new_map(cx: Cx) -> NativeFuture {
    Box::pin(async move {
        cx.write(reset_placements).unwrap_or_else(|e| panic!("object placements, new map: {e:?}"));
    })
}

fn reset_placements(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let globals = m.u32(PLACEMENT_GLOBALS)?;
    m.set_u16(globals, PlacementState::for_new_map().structure_word())
}

const fn row(name: &'static str, new_map: Slot, dispose_map: Slot, activate_bsp: Slot, deactivate_bsp: Slot) -> Row {
    Row { name, new_map, dispose_map, activate_bsp, deactivate_bsp }
}

/// The physics block's pointer.
pub(crate) const PHYSICS: u32 = 0x0051_e9c4;
/// The kill volume block's pointer.
const KILL_VOLUMES: u32 = 0x0051_e9c8;
/// Standard gravity and the two physics constants beside it, in the image.
pub(crate) const GRAVITY: u32 = 0x0044_55d8;
pub(crate) const SECOND_SCALAR: u32 = 0x0045_dbc0;
pub(crate) const THIRD_SCALAR: u32 = 0x0044_55e0;
/// The pointer to the default velocity frame.
pub(crate) const VELOCITY: u32 = 0x0046_87a4;

/// The physics block in guest memory.
struct PhysicsBlock<'a> {
    m: &'a mut dyn GuestMemory,
    at: u32,
    velocity: u32,
    /// Loaded ahead of the velocity pointer, as retail does.
    gravity: u32,
}

impl Constants for PhysicsBlock<'_> {
    type Error = MemFault;

    fn scalar_default(&mut self, index: usize) -> Result<u32, MemFault> {
        match index {
            0 => Ok(self.gravity),
            _ => self.m.u32([SECOND_SCALAR, THIRD_SCALAR][index - 1]),
        }
    }

    fn velocity_default(&mut self, axis: usize) -> Result<u32, MemFault> {
        self.m.u32(self.velocity.wrapping_add(4 * axis as u32))
    }

    fn set(&mut self, offset: u32, bits: u32) -> Result<(), MemFault> {
        self.m.set_u32(self.at.wrapping_add(offset), bits)
    }
}

/// Puts the loaded physics constants back to their defaults.
pub(crate) fn reset_physics_constants(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let at = m.u32(PHYSICS)?;
    let gravity = m.u32(GRAVITY)?;
    let velocity = m.u32(VELOCITY)?;
    physics_constants::reset(&mut PhysicsBlock { m, at, velocity, gravity })
}

/// The kill volume block in guest memory.
struct KillVolumeBlock<'a> {
    m: &'a mut dyn GuestMemory,
    at: u32,
}

impl KillVolumes for KillVolumeBlock<'_> {
    type Error = MemFault;

    fn set_disabled_word(&mut self, index: u32, bits: u32) -> Result<(), MemFault> {
        self.m.set_u32(self.at.wrapping_add(4 * index), bits)
    }

    fn set_live(&mut self, live: bool) -> Result<(), MemFault> {
        self.m.set_u8(self.at.wrapping_add(kill_volumes::LIVE), live.into())
    }
}

fn kill_volume_block(m: &mut dyn GuestMemory) -> Result<KillVolumeBlock<'_>, MemFault> {
    let at = m.u32(KILL_VOLUMES)?;
    Ok(KillVolumeBlock { m, at })
}

/// The physics row's first callback, `0x1eb5f0`.
fn new_map_physics_constants(cx: Cx) -> NativeFuture {
    Box::pin(async move {
        if let Err(fault) = cx.write(|m| reset_physics_constants(m)) {
            panic!("lifecycle physics constants: {fault:?}");
        }
    })
}

/// `0x1ec480`.
fn new_map_kill_volumes(cx: Cx) -> NativeFuture {
    Box::pin(async move {
        if let Err(fault) = cx.write(|m| -> Result<(), MemFault> { kill_volumes::start_map(&mut kill_volume_block(m)?) }) {
            panic!("lifecycle kill volumes, new map: {fault:?}");
        }
    })
}

/// `0x1ec4b0`.
fn dispose_map_kill_volumes(cx: Cx) -> NativeFuture {
    Box::pin(async move {
        if let Err(fault) = cx.write(|m| -> Result<(), MemFault> { kill_volumes::end_map(&mut kill_volume_block(m)?) }) {
            panic!("lifecycle kill volumes, dispose map: {fault:?}");
        }
    })
}

/// The lifecycle table, rows 0 to 67 of `0x440dd8`, every callback retail's.
/// Names come from the globals a row's callbacks touch
/// (docs/engine/engine/world-teardown.md, "The table"); a row with no known system
/// is `row N`.
pub const TABLE: &[Row] = &[
    row("row 0", N, N, N, N),
    row("row 1", N, N, N, N),
    row("cache state", g(0x0011_cc10), N, N, N),
    row("row 3", N, N, N, N),
    row("row 4", N, N, N, N),
    row("row 5", N, N, N, N),
    row("row 6", N, N, N, N),
    row("row 7", N, N, N, N),
    row("row 8", N, N, N, N),
    row("row 9", N, g(0x0021_5720), N, N),
    row("row 10", N, N, N, N),
    row("row 11", N, N, N, N),
    row("row 12", N, N, N, N),
    row("campaign state", g(0x0019_c190), g(0x0019_c1d0), N, N),
    row("row 14", N, N, N, N),
    row("row 15", N, N, N, N),
    row("game state arena", g(0x0012_3c20), N, g(0x0012_3d20), N),
    row("game time", g(0x0014_65b0), g(0x0014_6610), N, N),
    row("timers", g(0x001d_f4b0), N, N, N),
    row("players", g(0x0014_b580), g(0x0014_b600), N, N),
    row("row 20", g(0x0018_5b00), N, N, N),
    row("row 21", g(0x001e_6a80), g(0x001e_6ae0), N, N),
    row("game engine", g(0x0015_74c0), g(0x0015_7bb0), N, N),
    row("simulation, network", g(0x0006_7ee0), g(0x0006_7f60), N, N),
    row("row 24", g(0x0011_be20), g(0x0011_be40), N, N),
    row("row 25", native(0x001e_b5f0, new_map_physics_constants), N, N, N),
    row("row 26", N, N, N, N),
    row(
        "objects",
        native(0x000b_69d0, crate::lifecycle_objects::new_map),
        native(0x000b_6ab0, crate::lifecycle_objects::dispose_map),
        native(0x000b_6bb0, crate::lifecycle_objects::activate_bsp),
        native(0x000b_6c50, crate::lifecycle_objects::deactivate_bsp),
    ),
    row("object globals 0", g(0x0010_9360), g(0x0010_9380), N, N),
    row("object globals 1", g(0x0010_a9e0), g(0x0010_aab0), N, N),
    row(
        "kill volumes",
        native(0x001e_c480, new_map_kill_volumes),
        native(0x001e_c4b0, dispose_map_kill_volumes),
        N,
        N,
    ),
    row("rasteriser", g(0x0002_2590), g(0x0002_26c0), g(0x0002_26a0), g(0x0002_26b0)),
    row("object render cache", g(0x0002_b540), g(0x0002_b5a0), N, N),
    row("row 33", N, N, N, N),
    row("row 34", g(0x0018_3ec0), N, g(0x0018_3ee0), g(0x0018_3f00)),
    row("cluster visibility", g(0x0015_5380), g(0x0015_5490), N, N),
    row("camera", g(0x0016_f0e0), N, g(0x0016_f120), N),
    row("decals", g(0x0017_d2e0), g(0x0017_d330), g(0x0017_d350), g(0x0017_d440)),
    row("row 38", N, N, N, N),
    row("contrails", g(0x0017_b870), g(0x0017_b8a0), g(0x0017_b940), N),
    row("effects, particles", g(0x0017_5c10), g(0x0017_5c70), g(0x0017_5d70), N),
    row("decorators", N, N, g(0x0003_f2b0), N),
    row("row 42", g(0x0021_1030), N, N, N),
    row("row 43", g(0x0022_18a0), g(0x0022_18e0), N, N),
    row("sound", g(0x0012_5690), g(0x0012_57b0), g(0x0012_5920), N),
    row("sound history", g(0x0020_af90), N, N, N),
    row("dialogue", g(0x0018_8870), g(0x0018_8940), g(0x0018_8980), N),
    row("row 47", g(0x0022_5a80), N, N, N),
    row("controller feedback", g(0x0022_2a10), g(0x0022_2a60), N, N),
    row("screen records", g(0x0015_38b0), N, N, N),
    row("UI", g(0x0014_784e), g(0x0014_7920), N, N),
    row("row 51", g(0x0013_e5d6), g(0x0013_e610), N, N),
    row("row 52", N, N, N, N),
    row("timed block", g(0x0013_bf60), g(0x0013_bfc0), N, N),
    row("script nodes", g(0x0020_a750), g(0x0020_a7d0), N, N),
    row("AI row 4", g(0x001f_b330), g(0x001f_b350), N, N),
    row("row 56", N, N, N, N),
    row("object placements", native(0x000d_4e20, placement_new_map), N, g(0x000d_4e30), N),
    row("AI", g(AI_NEW_MAP), g(0x001c_7b20), g(AI_ACTIVATE_BSP), g(AI_DEACTIVATE_BSP)),
    row("physics", g(0x001c_2670), N, g(0x001c_2690), g(0x001c_27a0)),
    row("players' BSP pass", N, N, g(0x0014_b6a0), N),
    row("row 61", N, N, N, N),
    row("row 62", N, N, N, N),
    row("visibility", N, N, g(0x0021_0df0), g(0x0021_0e10)),
    row("screen effects", native(0x0013_4de0, reset_screen_interpolators), N, N, N),
    row("row 65", N, N, N, N),
    row("save policy", g(0x0022_5fc0), N, N, N),
    row("row 67", N, N, N, N),
];

/// The screen effects row's new-map callback: no interpolator keeps a value
/// from the last map.
fn reset_screen_interpolators(cx: Cx) -> NativeFuture {
    Box::pin(async move {
        cx.write(|m| {
            let states = m.u32(crate::screen_effects::FUNCTION_STATE)?;
            sim_effects::screen_interpolators::reset(states != 0, |word| {
                m.set_u32(states.wrapping_add(4 * word), 0)
            })
        })
        .unwrap_or_else(|e| panic!("screen interpolators: reset: {e:?}"));
    })
}

/// One guest call the walk asks for: the target and its stack arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub target: u32,
    /// Stack arguments, first first.
    pub args: Vec<u32>,
}

impl Call {
    fn to(target: u32) -> Self {
        Call { target, args: Vec::new() }
    }

    /// The call as the entry makes it.
    pub fn guest_call(&self) -> GuestCall {
        GuestCall::new(self.target).args(self.args.iter().copied())
    }
}

/// What the walk does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// A guest call; its `eax` is the next `advance`'s (no driver reads it).
    Call(Call),
    /// A [`Slot::Rust`] at this row.
    Rust { row: usize },
    /// A [`Slot::Native`] at this row; `entry` is retail's callback.
    Native { row: usize, entry: u32 },
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Start,
    /// `new_map`: `_controlfp` returned.
    Controlled,
    /// `new_map`: the options copy returned; the rows are next.
    Options,
    /// The next row to look at, counted in walk order.
    Rows(usize),
    Finished,
}

/// A driver as a sequence of guest calls over guest memory. [`advance`]
/// takes the `eax` of the call it last asked for (the first is asked for
/// with 0) and returns the next; every memory access is retail's.
///
/// [`advance`]: Walk::advance
#[derive(Clone, Debug)]
pub struct Walk {
    column: Column,
    /// `new_map`'s stack argument.
    options: u32,
    stage: Stage,
}

impl Walk {
    /// The new-map driver over `options`, its stack argument.
    pub fn new_map(options: u32) -> Self {
        Walk { column: Column::NewMap, options, stage: Stage::Start }
    }

    pub fn dispose_map() -> Self {
        Walk { column: Column::DisposeMap, options: 0, stage: Stage::Start }
    }

    pub fn activate_bsp() -> Self {
        Walk { column: Column::ActivateBsp, options: 0, stage: Stage::Start }
    }

    pub fn deactivate_bsp() -> Self {
        Walk { column: Column::DeactivateBsp, options: 0, stage: Stage::Start }
    }

    /// The column this walk runs.
    pub fn column(&self) -> Column {
        self.column
    }

    /// The next call, or [`Next::Done`]. A fault is the guest's own.
    pub fn advance(&mut self, m: &mut dyn GuestMemory, _eax: u32) -> Result<Next, MemFault> {
        loop {
            match self.stage {
                Stage::Start => match self.column {
                    Column::NewMap => {
                        self.stage = Stage::Controlled;
                        let mut call = Call::to(CONTROLFP);
                        call.args = CONTROLFP_ARGS.to_vec();
                        return Ok(Next::Call(call));
                    }
                    Column::DisposeMap => {
                        let globals = m.u32(GLOBALS)?;
                        m.set_u8(globals.wrapping_add(G_DISPOSING), 0)?;
                        self.stage = Stage::Rows(0);
                    }
                    Column::ActivateBsp => {
                        let globals = m.u32(GLOBALS)?;
                        for table in G_CLEARED {
                            for i in 0..CLEARED_DWORDS {
                                m.set_u32(globals.wrapping_add(table).wrapping_add(4 * i), 0)?;
                            }
                        }
                        let bsp = m.u16(LOADED_BSP)?;
                        m.set_u16(globals.wrapping_add(G_BSP), bsp)?;
                        self.stage = Stage::Rows(0);
                    }
                    Column::DeactivateBsp => self.stage = Stage::Rows(0),
                },
                Stage::Controlled => {
                    let globals = m.u32(GLOBALS)?;
                    m.set_u8(globals.wrapping_add(G_LOADING), 1)?;
                    self.stage = Stage::Options;
                    let mut call = Call::to(COPY_OPTIONS);
                    call.args = vec![self.options];
                    return Ok(Next::Call(call));
                }
                Stage::Options => self.stage = Stage::Rows(0),
                Stage::Rows(n) => {
                    if n >= TABLE.len() {
                        self.finish(m)?;
                        self.stage = Stage::Finished;
                        continue;
                    }
                    self.stage = Stage::Rows(n + 1);
                    let index = if self.column.backward() { TABLE.len() - 1 - n } else { n };
                    match TABLE[index].slot(self.column) {
                        Slot::None => {}
                        Slot::Guest(target) => return Ok(Next::Call(Call::to(target))),
                        Slot::Rust(_) => return Ok(Next::Rust { row: index }),
                        Slot::Native { entry, .. } => return Ok(Next::Native { row: index, entry }),
                    }
                }
                Stage::Finished => return Ok(Next::Done),
            }
        }
    }

    /// What follows the last row: the globals pointer is read again.
    fn finish(&self, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        match self.column {
            Column::NewMap => {
                let globals = m.u32(GLOBALS)?;
                m.set_u8(globals.wrapping_add(G_LOADING), 0)?;
                m.set_u8(globals.wrapping_add(G_LOADED), 1)?;
            }
            Column::DisposeMap => {
                let globals = m.u32(GLOBALS)?;
                m.set_u8(globals.wrapping_add(G_LOADED), 0)?;
            }
            Column::ActivateBsp => {}
            Column::DeactivateBsp => {
                let globals = m.u32(GLOBALS)?;
                m.set_u16(globals.wrapping_add(G_BSP), 0xffff)?;
            }
        }
        Ok(())
    }
}

fn callback_slots() -> impl Iterator<Item = Slot> {
    TABLE.iter().flat_map(|r| [r.new_map, r.dispose_map, r.activate_bsp, r.deactivate_bsp])
}

/// Every guest callback entry the retail reference reaches, including the
/// slots the typed entries answer directly in Rust.
pub fn guest_calls() -> Vec<u32> {
    let mut out: Vec<u32> = callback_slots()
        .filter_map(Slot::address)
        .chain([CONTROLFP, COPY_OPTIONS])
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The native drivers' guest calls. Native slots declare their own calls.
pub fn guest_call_slice() -> &'static [u32] {
    static LIST: std::sync::OnceLock<Vec<u32>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| callback_slots().filter_map(Slot::guest).chain([CONTROLFP, COPY_OPTIONS]).collect())
}

/// The map epoch the derived caches were last dropped at.
static DROPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Drops every projection of the loaded map's data, once per map `epoch`
/// (`sim_world::map_epoch`): the clip store, the collision world, the
/// lightmap store and the AI's tag views. A second call at the same epoch
/// does nothing. The other derived caches the page lists (`light_frusta`,
/// `shadow_arm`, `sim_bridge::tag_store`) are reset by their own hooks until
/// a lane moves them here.
pub fn drop_derived(epoch: u64) {
    use std::sync::atomic::Ordering;
    if DROPPED.swap(epoch, Ordering::AcqRel) == epoch {
        return;
    }
    #[cfg(feature = "runtime-glue")]
    {
        crate::sim_anim::invalidate();
        crate::sim_lightmap::invalidate();
    }
    sim_collision::invalidate();
    sim_ai::guest::forget_tags();
}

/// Runs a walk as an async entry: each call is a guest call, a Rust slot is
/// a named gap. A walk over the dispose or deactivate column moves the map
/// epoch and drops the derived caches when it is done.
fn run(cx: Cx, mut walk: Walk, pop: u16) -> EntryFuture {
    Box::pin(async move {
        let mut eax = 0;
        loop {
            let next = cx.write(|m| walk.advance(m, eax));
            // The teardown it may run inline records on the Havok timer stream.
            crate::havok_timer::stamp(&cx)?;
            match next? {
                Next::Done => {
                    if walk.column().epoch_moves() {
                        drop_derived(sim_world::bump_map_epoch());
                    }
                    return Ok(Ret::new(0, pop));
                }
                Next::Call(call) => {
                    if sim_ai::lifecycle::walkthrough()
                        && matches!(call.target, AI_NEW_MAP | AI_ACTIVATE_BSP | AI_DEACTIVATE_BSP)
                    {
                        // Same enabled byte the retail multiplayer branch
                        // clears. Leave the guest's Firefight gate intact.
                        if call.target == AI_NEW_MAP {
                            cx.write(|m| {
                                let globals = m.u32(crate::ai_update::GLOBALS)?;
                                m.set_u8(globals + 1, 0)
                            })?;
                        }
                    } else {
                        eax = cx.call(call.guest_call()).await?.eax;
                    }
                }
                Next::Native { row, .. } => {
                    let Slot::Native { run, .. } = TABLE[row].slot(walk.column()) else {
                        unreachable!("Walk names a native row only for a native slot")
                    };
                    run(cx.clone()).await;
                }
                Next::Rust { row } => {
                    logging::gap!((), "lifecycle: row {row} ({}) has a Rust slot and the driver entry has no store access: skipped", TABLE[row].name);
                }
            }
        }
    })
}

/// `0x137ca0`: `void new_map(options)`, `ret 4`.
pub fn new_map(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let options = cx.arg(0)?;
        run(cx, Walk::new_map(options), 4).await
    })
}

/// `0x137d00`: `void dispose_map()`.
pub fn dispose_map(cx: Cx) -> EntryFuture {
    run(cx, Walk::dispose_map(), 0)
}

/// `0x137d40`: `void activate_bsp()`.
pub fn activate_bsp(cx: Cx) -> EntryFuture {
    run(cx, Walk::activate_bsp(), 0)
}

/// `0x137da0`: `void deactivate_bsp()`.
pub fn deactivate_bsp(cx: Cx) -> EntryFuture {
    run(cx, Walk::deactivate_bsp(), 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const BLOCK: u32 = 0x0060_0000;

    #[test]
    fn the_physics_reset_reads_gravity_before_the_velocity_pointer() {
        let mut g = FakeGuest::new();
        g.put_u32(PHYSICS, BLOCK);
        let fault = |g: &mut FakeGuest| format!("{:?}", reset_physics_constants(g).unwrap_err());
        let at = |g: &FakeGuest, addr| format!("{:?}", g.u32(addr).unwrap_err());
        // Neither is mapped: gravity faults first.
        assert_eq!(fault(&mut g), at(&g, GRAVITY));
        g.put_u32(GRAVITY, 1);
        assert_eq!(fault(&mut g), at(&g, VELOCITY));
    }

    #[test]
    fn the_kill_volume_slots_write_the_loaded_block() {
        let mut g = FakeGuest::new();
        g.put_u32(KILL_VOLUMES, BLOCK).put(BLOCK, &[0xaa; 0x24]);
        kill_volumes::start_map(&mut kill_volume_block(&mut g).unwrap()).unwrap();
        for i in 0..kill_volumes::DISABLED_WORDS {
            assert_eq!(g.u32(BLOCK + 4 * i).unwrap(), 0);
        }
        assert_eq!(g.u32(BLOCK + kill_volumes::LIVE).unwrap(), 0xaaaa_aa01);
        g.put_u32(BLOCK, 5);
        kill_volumes::end_map(&mut kill_volume_block(&mut g).unwrap()).unwrap();
        assert_eq!(g.u32(BLOCK + kill_volumes::LIVE).unwrap(), 0xaaaa_aa00);
        assert_eq!(g.u32(BLOCK).unwrap(), 5, "the bitmap is left alone");
    }

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        for page in [0x0060_0000, 0x0060_1000, 0x004e_6000, 0x0046_8000] {
            g.map(page, 0x1000);
        }
        g.put_u32(GLOBALS, BLOCK).put_u16(LOADED_BSP, 3);
        g
    }

    fn walk(mut w: Walk, g: &mut FakeGuest) -> Vec<Call> {
        let mut calls = Vec::new();
        loop {
            match w.advance(g, 0).unwrap() {
                Next::Call(c) => calls.push(c),
                Next::Rust { .. } => unreachable!("no slot is a Rust slot over an Access"),
                Next::Native { entry, .. } => calls.push(Call::to(entry)),
                Next::Done => return calls,
            }
        }
    }

    fn targets(calls: &[Call]) -> Vec<u32> {
        calls.iter().map(|c| c.target).collect()
    }

    #[test]
    fn the_table_has_retails_rows() {
        // The loop bound `cmp esi, 0x990` over rows of 0x24 bytes.
        assert_eq!(TABLE.len() as u32 * ROW_BYTES, 0x990);
    }

    #[test]
    fn the_physics_row_is_row_59() {
        let physics = &TABLE[59];
        assert_eq!(physics.new_map.guest(), Some(0x1c_2670));
        assert!(matches!(physics.dispose_map, Slot::None));
        assert_eq!(physics.activate_bsp.guest(), Some(0x1c_2690));
        assert_eq!(physics.deactivate_bsp.guest(), Some(0x1c_27a0));
    }

    #[test]
    fn deactivate_runs_the_rows_last_to_first_and_sets_the_bsp() {
        let mut g = guest();
        g.put_u16(BLOCK + G_BSP, 3);
        let calls = walk(Walk::deactivate_bsp(), &mut g);
        let rows: Vec<u32> = TABLE.iter().rev().filter_map(|r| r.deactivate_bsp.address()).collect();
        assert_eq!(targets(&calls), rows);
        assert_eq!(rows.first(), Some(&0x21_0e10), "visibility first");
        assert_eq!(rows.last(), Some(&0xb_6c50), "objects last");
        assert_eq!(g.u16(BLOCK + G_BSP).unwrap(), 0xffff);
    }

    #[test]
    fn a_new_map_forgets_the_placed_structure() {
        const PLACEMENTS: u32 = 0x0061_0000;
        let slot = TABLE[57].new_map;
        assert!(matches!(slot, Slot::Native { entry: 0xd_4e20, .. }));
        let mut g = guest();
        g.put_u32(PLACEMENT_GLOBALS, PLACEMENTS).put_u32(PLACEMENTS, 0x1234_0003);
        reset_placements(&mut g).unwrap();
        assert_eq!(g.u32(PLACEMENTS).unwrap(), 0x1234_ffff);
    }

    #[test]
    fn activate_clears_three_tables_and_loads_the_bsp() {
        let mut g = guest();
        for table in G_CLEARED {
            for i in 0..CLEARED_DWORDS {
                g.put_u32(BLOCK + table + 4 * i, 0xaaaa_aaaa);
            }
        }
        // The tables are 0x40 apart, so the first word past the last one is the guard.
        let guard = BLOCK + G_CLEARED[2] + 4 * CLEARED_DWORDS;
        g.put_u32(guard, 0xbbbb_bbbb);
        let calls = walk(Walk::activate_bsp(), &mut g);
        let rows: Vec<u32> = TABLE.iter().filter_map(|r| r.activate_bsp.address()).collect();
        assert_eq!(targets(&calls), rows);
        assert_eq!(g.u16(BLOCK + G_BSP).unwrap(), 3);
        for table in G_CLEARED {
            for i in 0..CLEARED_DWORDS {
                assert_eq!(g.u32(BLOCK + table + 4 * i).unwrap(), 0);
            }
        }
        assert_eq!(g.u32(guard).unwrap(), 0xbbbb_bbbb, "the clear stops at 0x40 bytes");
    }

    #[test]
    fn new_map_is_bracketed_by_the_running_bytes() {
        let mut g = guest();
        let mut w = Walk::new_map(0x1234);
        let first = w.advance(&mut g, 0).unwrap();
        assert_eq!(first, Next::Call(Call { target: CONTROLFP, args: CONTROLFP_ARGS.to_vec() }));
        let second = w.advance(&mut g, 0).unwrap();
        assert_eq!(second, Next::Call(Call { target: COPY_OPTIONS, args: vec![0x1234] }));
        assert_eq!((g.u8(BLOCK).unwrap(), g.u8(BLOCK + 1).unwrap()), (1, 0));
        let mut rows = Vec::new();
        loop {
            match w.advance(&mut g, 0).unwrap() {
                Next::Call(c) => rows.push(c.target),
                Next::Native { entry, .. } => rows.push(entry),
                Next::Rust { .. } | Next::Done => break,
            }
        }
        let want: Vec<u32> = TABLE.iter().filter_map(|r| r.new_map.address()).collect();
        assert_eq!(rows, want);
        assert_eq!((g.u8(BLOCK).unwrap(), g.u8(BLOCK + 1).unwrap()), (0, 1));
    }

    #[test]
    fn dispose_clears_its_byte_first_and_the_loaded_byte_last() {
        let mut g = guest();
        g.put_u8(BLOCK + G_DISPOSING, 7).put_u8(BLOCK + G_LOADED, 1);
        let mut w = Walk::dispose_map();
        let first = w.advance(&mut g, 0).unwrap();
        assert_eq!(g.u8(BLOCK + G_DISPOSING).unwrap(), 0, "cleared before the first row");
        assert_eq!(g.u8(BLOCK + G_LOADED).unwrap(), 1);
        let Next::Call(first) = first else { panic!("a call") };
        let rows: Vec<u32> = TABLE.iter().rev().filter_map(|r| r.dispose_map.address()).collect();
        assert_eq!(first.target, rows[0]);
        while w.advance(&mut g, 0).unwrap() != Next::Done {}
        assert_eq!(g.u8(BLOCK + G_LOADED).unwrap(), 0);
    }

    #[test]
    fn the_call_list_names_every_callback_once() {
        let list = guest_calls();
        assert!(list.windows(2).all(|w| w[0] < w[1]));
        assert!(list.contains(&CONTROLFP) && list.contains(&COPY_OPTIONS));
        assert!(!list.contains(&NO_OP));
    }

    /// `Pool::reset` leaves a pool where retail's `data_delete_all`
    /// (`0x16b7a0`) leaves its array: the same counts, scan start and next
    /// salt, and the same handle for the next allocation.
    #[test]
    fn pool_reset_matches_delete_all() {
        use guest_layout::datum::DatumArray;
        use sim_world::{Pool, Probe};

        const ARRAY: u32 = 0x0060_0000;
        const NAME: u32 = 0x0060_0800;
        let mut g = guest();
        g.put(NAME, b"ab\0");
        let array = DatumArray::at(ARRAY);
        array.initialize_contiguous(&mut g, NAME, 8, 8, 2, 0).unwrap();
        // Retail's callers follow it with `data_make_valid`, which seeds the salt.
        array.make_valid(&mut g).unwrap();
        let mut pool = Pool::<Probe>::new(8, u16::from_le_bytes(*b"ab"));

        let mut handles = Vec::new();
        for i in 0..3 {
            let h = array.new_datum(&mut g).unwrap().unwrap();
            let p = pool.alloc(Probe { value: i, name: 0, scratch: 0 }).unwrap();
            assert_eq!(h.raw(), p.raw());
            handles.push((h, p));
        }
        array.delete(&mut g, handles[1].0).unwrap();
        pool.free(handles[1].1).unwrap();

        let same = |g: &FakeGuest, pool: &Pool<Probe>| {
            let h = array.header(g).unwrap();
            assert_eq!(h.high_water as u32, pool.high_water());
            assert_eq!(h.active_count as u32, pool.len());
            assert_eq!(h.free_scan_start as u32, pool.free_scan_start());
            assert_eq!(h.next_salt, pool.next_salt());
        };
        same(&g, &pool);
        array.delete_all(&mut g).unwrap();
        pool.reset(u16::from_le_bytes(*b"ab"));
        same(&g, &pool);
        // The next allocation takes the same handle on both sides.
        let h = array.new_datum(&mut g).unwrap().unwrap();
        let p = pool.alloc(Probe::default()).unwrap();
        assert_eq!(h.raw(), p.raw());
        assert_eq!(h.raw(), handles[0].0.raw(), "the salts repeat across a clear");
        same(&g, &pool);
    }

    #[test]
    fn drop_derived_runs_once_per_epoch() {
        let epoch = sim_world::bump_map_epoch();
        drop_derived(epoch);
        assert_eq!(DROPPED.load(std::sync::atomic::Ordering::Acquire), epoch);
        // Called again at the same epoch it does nothing and does not panic.
        drop_derived(epoch);
    }

    #[test]
    fn the_dispose_and_deactivate_columns_move_the_epoch() {
        assert!(Column::DisposeMap.epoch_moves());
        assert!(Column::DeactivateBsp.epoch_moves());
        assert!(!Column::NewMap.epoch_moves());
        assert!(!Column::ActivateBsp.epoch_moves());
        assert_eq!(Walk::dispose_map().column(), Column::DisposeMap);
    }
}
