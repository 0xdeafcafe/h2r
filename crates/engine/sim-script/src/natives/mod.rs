//! Rust bodies for engine builtins (docs/formats/hs/hs_vm.md, "Builtins in
//! Rust"). A builtin with a body here runs in Rust; every other
//! engine-facing builtin still goes to the engine adapter's `call` (the
//! guest, for now).
//!
//! Two kinds of body live here:
//!
//! - [`Spec`]s, the ported builtins. One function per evaluator, in the
//!   module of its area ([`object`], [`unit`], [`ai`], [`camera`],
//!   [`cinematic`], [`sound`], [`game`], [`player`], [`volume`], [`cs`], [`cs_commands`],
//!   [`world`], [`campaign`], [`calls`], [`hand_calls`], and [`generated`] and [`guest_calls`], which `cargo xtask gen hs-gen` writes), bound by the evaluator's address
//!   (a builtin's name exists only in map tokens). A body unpacks its
//!   arguments, makes the one engine call and answers the cell the lifted
//!   evaluator hands to its return cast, at the descriptor's return type.
//!   It reaches the world only through the area's host trait, so the crate
//!   stays guest-free: `engine::hs_runtime::host` implements the traits over
//!   guest memory today and a store implements them when its typed API
//!   lands. The traits are the shape those APIs are asked for.
//! - [`Native`]s, closures bound by catalog name, for a test or a tool.
//!
//! Skipped on purpose: the console, debug-print and debug-draw builtins
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "HaloScript").
use hs::Catalog;
use hs::vm::{Cell, Engine, EngineCall, EngineError, Override, Vm};

/// A body that sets (or, inverted, clears) one bit of a long in an object
/// body when its boolean argument is true: `$access` reaches the body, `$at`
/// is the word's offset. A none object is skipped. Answers void.
macro_rules! bit_setter {
    ($(#[$doc:meta])* $name:ident, $access:expr, $at:expr, $mask:expr, $inverted:expr) => {
        bit_setter!($(#[$doc])* $name, $access, $at, $mask, $inverted, $crate::natives::object::Width::Long);
    };
    ($(#[$doc:meta])* $name:ident, $access:expr, $at:expr, $mask:expr, $inverted:expr, $width:expr) => {
        $(#[$doc])*
        fn $name(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
            let object = handle(args, 0);
            if object != NONE {
                $crate::natives::object::set_bits(
                    h, object, $access, $at, $mask, args[1].boolean() != $inverted, $width,
                )?;
            }
            Ok(VOID)
        }
    };
}

pub mod ai;
pub mod calls;
pub mod camera;
pub mod campaign;
pub mod cinematic;
pub mod cinematic_calls;
pub mod cs;
pub mod cs_commands;
pub mod game;
pub mod generated;
pub mod guest_call_leaves;
pub mod guest_calls;
pub mod hand_calls;
pub mod hud_timer;
pub mod object;
pub mod player;
pub mod sound;
pub mod unit;
pub mod volume;
pub mod world;

#[cfg(test)]
mod tests;

/// The handle that names no object, list or reference.
pub const NONE: u32 = u32::MAX;

/// A host access that failed: the address, and whether it was a store.
/// The engine adapter turns it back into its memory fault, so a body
/// never answers a default for a read the original would have faulted on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fault {
    pub at: u32,
    pub write: bool,
}

/// What a host call answers.
pub type HostResult<T> = Result<T, Fault>;

/// Every area's host trait. A world (or the engine's guest adapter)
/// implements the area traits and gets this for free.
pub trait Host:
    game::GameHost
    + hud_timer::HudTimerHost
    + object::ObjectHost
    + unit::UnitHost
    + ai::AiHost
    + camera::CameraHost
    + cinematic::CinematicHost
    + sound::SoundHost
    + player::PlayerHost
    + volume::VolumeHost
    + cs::CommandScriptHost
    + world::WorldHost
    + generated::GeneratedHost
    + campaign::CampaignHost
{
}
impl<T> Host for T where
    T: game::GameHost
        + hud_timer::HudTimerHost
        + object::ObjectHost
        + unit::UnitHost
        + ai::AiHost
        + camera::CameraHost
        + cinematic::CinematicHost
        + sound::SoundHost
        + player::PlayerHost
        + volume::VolumeHost
        + cs::CommandScriptHost
        + world::WorldHost
        + generated::GeneratedHost
        + campaign::CampaignHost
{
}

/// A ported builtin's body: the evaluated arguments in, the evaluator's
/// raw value out (a narrow return is zero-extended; the VM casts it to the
/// node's type as the guest does).
pub type Body = fn(&mut dyn Host, &[Cell]) -> HostResult<Cell>;

/// One ported evaluator.
#[derive(Clone, Copy)]
pub struct Spec {
    /// The evaluator's guest address, the key.
    pub evaluate: u32,
    /// The first builtin that evaluates there; builtins that share an
    /// evaluator (`object_get_health` and `unit_get_health`) share a body.
    pub name: &'static str,
    pub body: Body,
}

impl Spec {
    pub const fn new(evaluate: u32, name: &'static str, body: Body) -> Self {
        Self { evaluate, name, body }
    }
}

/// Every ported evaluator, by area.
pub fn specs() -> impl Iterator<Item = &'static Spec> {
    [
        object::SPECS,
        unit::SPECS,
        ai::SPECS,
        camera::SPECS,
        cinematic::SPECS,
        sound::SPECS,
        game::SPECS,
        hud_timer::SPECS,
        player::SPECS,
        volume::SPECS,
        cs::SPECS,
        cs_commands::SPECS,
        world::SPECS,
        generated::SPECS,
        campaign::SPECS,
        calls::SPECS,
        cinematic_calls::SPECS,
        guest_calls::SPECS,
        hand_calls::SPECS,
    ]
    .into_iter()
    .flatten()
}

/// Every guest function a body hands the host to run (a
/// [`sound::SoundCall`]'s entry, a `ThenIfZero` entry) and every callback a
/// body pushes for the guest to call, by area. The evaluators that held these
/// calls are replaced, so the lift keeps the callees only when a feature
/// declares them (`engine::hs_runtime::GUEST_CALLS`; docs/recompiler/emit/lift-pruning.md,
/// "Reachability"). `tests::every_guest_call_a_body_makes_is_declared` holds
/// the lists to the bodies.
pub const GUEST_CALLS: &[(&str, &[u32])] = &[
    ("sim_script::natives::calls", calls::GUEST_CALLS),
    ("sim_script::natives::cinematic_calls", cinematic_calls::GUEST_CALLS),
    ("sim_script::natives::sound", sound::GUEST_CALLS),
    ("sim_script::natives::guest_calls", guest_call_leaves::GUEST_CALLS),
    ("sim_script::natives::hand_calls", hand_calls::GUEST_CALLS),
    ("sim_script::natives::cs_commands", cs_commands::GUEST_CALLS),
];

/// The ported body of the evaluator at `evaluate`.
pub fn lookup(evaluate: u32) -> Option<&'static Spec> {
    specs().find(|s| s.evaluate == evaluate)
}

/// An argument as a datum handle (object, list, reference).
fn handle(args: &[Cell], i: usize) -> u32 {
    args[i].0
}

/// The answer of a call that returns nothing.
const VOID: Cell = Cell(0);

/// A boolean answer.
fn answer(b: bool) -> Cell {
    Cell(u32::from(b))
}

/// One Rust body.
pub struct Native {
    pub name: &'static str,
    pub body: Override,
}

impl Native {
    pub fn new(
        name: &'static str,
        body: impl FnMut(&mut dyn Engine, EngineCall<'_>) -> Result<Cell, EngineError> + 'static,
    ) -> Self {
        Self { name, body: Box::new(body) }
    }
}

/// The set of Rust bodies.
#[derive(Default)]
pub struct Natives {
    list: Vec<Native>,
}

impl Natives {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with(mut self, native: Native) -> Self {
        self.list.push(native);
        self
    }
    pub fn len(&self) -> usize {
        self.list.len()
    }
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Bind every body whose name the catalog has, consuming the set.
    /// Returns the names the catalog lacks. VM natives (control flow,
    /// threads, arithmetic) are not overridable and keep their VM body.
    pub fn bind(self, vm: &mut Vm<'_>, catalog: &Catalog) -> Vec<&'static str> {
        let names = catalog.named_functions();
        let mut missing = Vec::new();
        for n in self.list {
            match names.iter().find(|(_, name)| **name == n.name) {
                Some((&index, _)) => vm.bindings.bind(index, n.body),
                None => missing.push(n.name),
            }
        }
        missing
    }
}
