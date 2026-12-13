//! Marked builtin calls: a game's converted script calls that reuse a retail
//! builtin's slot, told apart by a function-name atom and a data word
//! (docs/dev/multi-game.md, "Seams").
//!
//! A game crate implements [`MarkedCalls`] and registers it once at startup
//! ([`register`]); [`crate::Scenario::builtin_names`] and
//! [`crate::Scenario::validate`] consult the registry, so `hs` names no game.

use std::sync::RwLock;

/// What a marker data word selects: the builtin slot the call occupies and
/// the argument types the converted call carries in place of the retail
/// descriptor's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarkedOperation {
    pub slot: u16,
    pub parameters: &'static [u16],
}

/// A game's marked calls.
pub trait MarkedCalls: Send + Sync {
    /// The function-name atom that opts a call in.
    fn token(&self) -> &'static str;
    /// Whether builtin slot `slot` can hold a call marked with [`Self::token`].
    fn claims_slot(&self, slot: u16) -> bool;
    /// The operation the marker data word `marker` selects; `None` when it
    /// selects none.
    fn operation(&self, marker: u32) -> Option<MarkedOperation>;
}

static REGISTRY: RwLock<Vec<&'static dyn MarkedCalls>> = RwLock::new(Vec::new());

/// Adds `calls` to the registry; one already registered under the same
/// token is kept.
pub fn register(calls: &'static dyn MarkedCalls) {
    let mut all = REGISTRY.write().unwrap_or_else(|e| e.into_inner());
    if !all.iter().any(|c| c.token() == calls.token()) {
        all.push(calls);
    }
}

/// Slots to inspect at dispatch. Registrations precede map load, so ordinary
/// builtins need neither the registry lock nor a script string lookup.
pub(crate) fn claimed_slots(count: usize) -> Vec<bool> {
    let all = REGISTRY.read().unwrap_or_else(|e| e.into_inner());
    (0..count).map(|i| all.iter().any(|c| c.claims_slot(i as u16))).collect()
}

/// The registered marked calls whose token is `name`.
pub fn find(name: &str) -> Option<&'static dyn MarkedCalls> {
    let all = REGISTRY.read().unwrap_or_else(|e| e.into_inner());
    all.iter().copied().find(|c| c.token() == name)
}
