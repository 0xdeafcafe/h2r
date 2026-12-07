//! The object-function seam (docs/dev/multi-game.md, "Seams";
//! docs/engine/sim-objects/object-functions-native.md): an export a game other
//! than Halo 2 evaluates with its own formulas, because Halo 2's function
//! shapes (one curve of an import or of time, times the import, times another
//! export, `0x000ba8c0`) cannot express it.
//!
//! **The mark.** An `obje +0x64` element whose flags (`+0`) have bit 31
//! ([`NATIVE`]) set carries, in its function data (`+0x14`), a Halo 2 header
//! Halo 2 evaluates to 0 followed by a game's own programme. Halo 2 reads
//! bits 0 to 3 of the flags only (`0x000ba8c0`), so a path that does not know
//! the mark (the lifted body, a tool) answers 0 for the export.
//!
//! **Decoded once.** [`super::evaluator::Library`] hands a marked export's
//! data to the registered [`NativeFunctions`] when it decodes the definition
//! (once per map, `Library::exports`); the first that claims the bytes (by
//! their content, rule 5) returns the plain [`NativeFunction`] the export
//! keeps. Every other export keeps `None`: per call the evaluator tests one
//! `Option`.
//!
//! **Evaluated per call, kept per tick.** `bab40` asks for an export by name
//! when a consumer reads it (an attachment's scale, a light, a colour), so a
//! native export is evaluated then, through a [`Host`] that reads the object's
//! imports and its other exports by index and keeps one [`State`] per object
//! between calls. A game's function may evaluate its whole set once per tick
//! and answer later calls in the tick from the state.
//!
//! **Every tick, when asked.** A function whose state must step on ticks
//! nothing reads it (an accumulator, [`NativeFunction::every_tick`]) is
//! remembered by object once it has answered, and
//! [`super::evaluator::Library::tick`], called once a tick at the tick's
//! close, evaluates those objects alone.

use std::fmt;
use std::sync::{Arc, RwLock};

use super::evaluator::Decline;

/// `obje +0x64` element flags bit 31: the export is a registered game's
/// ([`NativeFunctions`]); its data carries the programme.
pub const NATIVE: u32 = 1 << 31;

/// Most bytes of a marked export's data the evaluator reads.
pub const MAX_DATA: u32 = 0x1000;

/// Outputs one object's [`State`] holds.
pub const STATE_OUTPUTS: usize = 8;

/// A native export's answer: `bab40`'s value and its `al`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Output {
    pub value: f32,
    pub active: bool,
}

/// What a game keeps of one object's functions between calls: the tick its
/// outputs were last evaluated in, the outputs, and one active bit each.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    pub tick: Option<i32>,
    pub outputs: [f32; STATE_OUTPUTS],
    pub active: u8,
}

/// What a native function reads of the object it is evaluated on.
pub trait Host {
    /// The object's handle.
    fn handle(&self) -> u32;
    /// The game tick (`game_time +8`).
    fn tick(&mut self) -> Result<i32, Decline>;
    /// The value of the import that export `index` of the object's
    /// definition names at `+4`, as `0x000ba8c0` reads an input
    /// (`0x00108d90`; 0 for a name no level answers).
    fn import(&mut self, index: u16) -> Result<f32, Decline>;
    /// Export `index` of the object's definition, evaluated.
    fn export(&mut self, index: u16) -> Result<Output, Decline>;
    /// The object's state (default for an object not seen yet).
    fn state(&mut self) -> State;
    fn set_state(&mut self, state: State);
}

/// One marked export, decoded.
pub trait NativeFunction: Send + Sync {
    fn value(&self, host: &mut dyn Host) -> Result<Output, Decline>;
    /// Whether the object's state must step every tick, read or not (an
    /// accumulator): once an object has answered through this export, the
    /// library evaluates it each tick ([`super::evaluator::Library::tick`]).
    /// Decided at decode; `false` costs nothing per tick.
    fn every_tick(&self) -> bool {
        false
    }
}

/// A game's decoder for marked exports.
pub trait NativeFunctions: Send + Sync {
    /// Names the game in logs.
    fn name(&self) -> &'static str;
    /// The export whose data is `data`, or `None` when the bytes are not
    /// this game's.
    fn decode(&self, data: &[u8]) -> Option<Arc<dyn NativeFunction>>;
}

/// A decoded native export as an export record keeps it: equal when it is
/// the same decoding.
#[derive(Clone)]
pub struct Native(pub Arc<dyn NativeFunction>);

impl PartialEq for Native {
    fn eq(&self, other: &Native) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Native {}

impl fmt::Debug for Native {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Native")
    }
}

/// The registered decoders, asked in order.
#[derive(Clone, Default)]
pub struct Natives(Vec<Arc<dyn NativeFunctions>>);

impl Natives {
    pub fn register(&mut self, natives: Arc<dyn NativeFunctions>) {
        if !self.0.iter().any(|n| n.name() == natives.name()) {
            self.0.push(natives);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The first registered decoder's claim on `data`.
    pub fn decode(&self, data: &[u8]) -> Option<Native> {
        self.0.iter().find_map(|n| n.decode(data)).map(Native)
    }
}

static REGISTRY: RwLock<Natives> = RwLock::new(Natives(Vec::new()));

/// Registers a game's decoder in the process's registry (the composition
/// root, once at startup; a second registration of the same name is
/// ignored).
pub fn register(natives: Arc<dyn NativeFunctions>) {
    REGISTRY.write().unwrap_or_else(|e| e.into_inner()).register(natives);
}

/// The process's registry, as a [`super::evaluator::Library`] built now
/// takes it.
pub fn registered() -> Natives {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner()).clone()
}
