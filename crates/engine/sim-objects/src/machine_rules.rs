//! The machine rules seam (docs/dev/multi-game.md, "Seams";
//! docs/engine/sim-objects/devices.md, "Slice 6"): the rules a game other
//! than Halo 2 applies to a machine that Halo 2's own code never reads.
//! Halo 3's AI asks two questions of a machine that Halo 2's pathfinding
//! answers from baked data: whether a door is an obstacle, and whether a
//! machine counts as pathfinding-mobile. A game answers them through a
//! [`MachineRules`] it registers at startup, and only for a machine whose
//! definition is in that game's format (owner pick 3a): the machine word
//! holds the format code ([`crate::machine_slots::format_code`]), written at
//! machine new, and [`MachineRulesSet::for_code`] reads it. A Halo 2 machine
//! (code 0) has no rules here and keeps Halo 2's behaviour. The engine names
//! no game.
//!
//! The values cross as plain data, in the units and meanings of the rule's
//! own game: the host reads them from its bodies and tags ([`ObstacleDef`],
//! [`DoorFacts`], [`Crosser`]); a rule never sees guest memory. Nothing in
//! the engine calls these questions yet: the AI that asks them is not a
//! Rust system, so the first caller is the game's own port of it.

use std::sync::{Arc, Mutex};

use sim_tags::formats::TagFormat;

use crate::movement::MovementModel;

/// The machine definition's part of the door test: `mach +0x11e` (the flag
/// word, [`sim_tags::device::machine_flags`]) and `mach +0x11c` (the type:
/// door 0, platform 1, gear 2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ObstacleDef {
    pub flags: u16,
    pub machine_type: u16,
}

/// The door machine's own numbers, as the game's rule reads them. The
/// words keep the rule's game's meaning; the host fills each from its body.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DoorFacts {
    /// The position group's value: 0.0 is closed.
    pub position: f32,
    /// The power group's value.
    pub power: f32,
    /// The machine's placement bits as the rule's game keeps them.
    pub flags: u32,
    /// The door's world position and its radius.
    pub origin: [f32; 3],
    pub radius: f32,
    /// A mover is near the door (the AI's object, the test's `r23`): the
    /// rule asks the crossing question only when there is one.
    pub has_mover: bool,
}

/// One object the crossing question asks about, as numbers the rule reads.
/// Offsets are the rule's game's, named for what they hold when traced and
/// by offset when not.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Crosser {
    /// The object's type byte (body `+0x9a`).
    pub body_type: u8,
    /// The object's header type byte (header `+3`).
    pub header_type: u8,
    /// The definition's word at `+0x30c` (read for a vehicle).
    pub def_vehicle_flags: u32,
    /// The definition's word at `+0xf8`.
    pub def_flags: u32,
    /// The object's word at body `+0x114`.
    pub word_114: u32,
    /// The object's word at body `+0x17c`; all ones for none.
    pub word_17c: u32,
    /// The object's world position.
    pub position: [f32; 3],
}

/// A plane: the door's front marker, or the door's own basis when it has no
/// marker. `point` is on the plane; `normal` faces the front.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plane {
    pub point: [f32; 3],
    pub normal: [f32; 3],
}

/// What the door test decides about a machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorObstacle {
    /// The machine is not an obstacle at all (its obstacle flag is clear):
    /// the pass skips it.
    Skip,
    /// An obstacle the door test left no verdict on: the caller's own flag
    /// stands.
    Unset,
    /// An obstacle whose door test set the blocking flag to this value.
    Blocking(bool),
}

/// The kind of object the mobility question asks about, in the engine's own
/// terms (the host maps its object type).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobileObject {
    /// A machine, by its definition's type and flag word.
    Machine(ObstacleDef),
    /// A crate.
    Crate,
    /// Any other type.
    Other,
}

/// One game's machine rules.
pub trait MachineRules: Send + Sync {
    /// The movement key it serves: the game it is for.
    fn model(&self) -> MovementModel;

    /// Whether a machine definition in `format` has this game's rules.
    fn claims(&self, format: TagFormat) -> bool;

    /// The door test: whether the machine is an obstacle, and whether its
    /// door blocks. `reach` is the crossing question ([`Self::crossing`]),
    /// asked only when the rule needs it.
    fn door_obstacle(&self, def: &ObstacleDef, door: &DoorFacts, reach: &mut dyn FnMut() -> bool) -> DoorObstacle;

    /// The crossing question over `crossers` against the door's `plane`.
    fn crossing(&self, door: &DoorFacts, plane: &Plane, crossers: &[Crosser]) -> bool;

    /// Whether the object is pathfinding-mobile; `None` when the rule has
    /// no answer and the caller's own stands.
    fn pathfinding_mobile(&self, object: MobileObject) -> Option<bool>;
}

/// The registered rules, one per model key.
#[derive(Clone, Default)]
pub struct MachineRulesSet(Vec<Arc<dyn MachineRules>>);

impl MachineRulesSet {
    /// Registers `rules`, replacing earlier rules for the same model.
    pub fn register(&mut self, rules: Arc<dyn MachineRules>) {
        self.0.retain(|r| r.model() != rules.model());
        self.0.push(rules);
    }

    /// The rules a machine definition in `format` runs under. Halo 2's own
    /// definitions, and any format no rules claim, have none.
    pub fn for_format(&self, format: TagFormat) -> Option<&dyn MachineRules> {
        self.0.iter().find(|r| r.claims(format)).map(|r| &**r)
    }

    /// The rules for a machine whose word holds format `code`
    /// ([`crate::machine_slots::format_code`]); `None` for Halo 2's code,
    /// for a code no format has, and for a format no rules claim.
    pub fn for_code(&self, code: u8) -> Option<&dyn MachineRules> {
        match TagFormat::from_code(code)? {
            TagFormat::Halo2 => None,
            format => self.for_format(format),
        }
    }

    /// The rules for a machine word.
    pub fn for_word(&self, word: u32) -> Option<&dyn MachineRules> {
        self.for_code(crate::machine_slots::format_code(word))
    }
}

static REGISTERED: Mutex<Option<Arc<MachineRulesSet>>> = Mutex::new(None);

/// The process's registry, which the composition root fills at startup
/// ([`register`]).
pub fn registered() -> Arc<MachineRulesSet> {
    REGISTERED.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// Registers `rules` in the process's registry.
pub fn register(rules: Arc<dyn MachineRules>) {
    let mut g = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
    let mut set = g.as_deref().cloned().unwrap_or_default();
    set.register(rules);
    *g = Some(Arc::new(set));
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(TagFormat);

    impl MachineRules for Fake {
        fn model(&self) -> MovementModel {
            MovementModel::Halo3
        }
        fn claims(&self, format: TagFormat) -> bool {
            format == self.0
        }
        fn door_obstacle(&self, _: &ObstacleDef, _: &DoorFacts, _: &mut dyn FnMut() -> bool) -> DoorObstacle {
            DoorObstacle::Skip
        }
        fn crossing(&self, _: &DoorFacts, _: &Plane, _: &[Crosser]) -> bool {
            false
        }
        fn pathfinding_mobile(&self, _: MobileObject) -> Option<bool> {
            Some(true)
        }
    }

    #[test]
    fn a_halo_2_machine_has_no_rules() {
        let mut set = MachineRulesSet::default();
        set.register(Arc::new(Fake(TagFormat::Halo3)));
        assert!(set.for_code(0).is_none(), "code 0 is Halo 2's: its behaviour is Halo 2's");
        assert!(set.for_word(0x40).is_none(), "an awake Halo 2 machine word");
    }

    #[test]
    fn a_marked_machine_has_its_formats_rules() {
        let mut set = MachineRulesSet::default();
        set.register(Arc::new(Fake(TagFormat::Halo3)));
        let code = u32::from(TagFormat::Halo3.code());
        assert!(set.for_word((code << crate::machine_slots::FORMAT_SHIFT) | 0x40).is_some());
        assert!(set.for_code(TagFormat::Halo1.code()).is_none(), "no rules claim Halo 1's format here");
        assert!(set.for_code(3).is_none(), "a code no format has");
    }

    #[test]
    fn an_empty_registry_has_no_rules() {
        let set = MachineRulesSet::default();
        for c in 0..4 {
            assert!(set.for_code(c).is_none());
        }
    }

    #[test]
    fn registering_again_replaces_the_models_rules() {
        let mut set = MachineRulesSet::default();
        set.register(Arc::new(Fake(TagFormat::Halo1)));
        set.register(Arc::new(Fake(TagFormat::Halo3)));
        assert!(set.for_format(TagFormat::Halo1).is_none());
        assert!(set.for_format(TagFormat::Halo3).is_some());
    }
}
