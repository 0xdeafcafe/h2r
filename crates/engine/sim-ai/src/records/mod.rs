//! The AI's records, one file per row of "The store" (docs/engine/sim-ai/ai-port-plan.md),
//! in retail layout (`storage = bytes`).
//!
//! A lane adds a field to its record the first time it reads one, at the
//! retail offset; no offset appears anywhere else.

mod actor;
mod ai_globals;
mod clump;
mod command_script;
mod cs_context;
mod cs_record;
mod dialogue_globals;
mod firing_set;
mod flock;
mod flock_globals;
mod joint;
mod path_refs;
mod player_slots;
mod prop;
mod prop_ref;
mod recorded_animation;
mod script_globals;
mod sight_cache;
mod squad;
mod squad_group;
mod swarm;
mod swarm_globals;
mod swarm_spawner;
mod track;
mod unit_control;
mod vocalisation;

pub use actor::{Actor, SpawnInit};
pub use ai_globals::AiGlobals;
pub use clump::Clump;
pub use command_script::CommandScript;
pub use cs_context::CsContext;
pub use cs_record::CsRecord;
pub use dialogue_globals::DialogueGlobals;
pub use firing_set::FiringSet;
pub use flock::Flock;
pub use flock_globals::FlockGlobals;
pub use joint::Joint;
pub use path_refs::PathRefs;
pub use player_slots::{PlayerSlot, PlayerSlots, SLOTS as GUEST_PLAYER_SLOTS};
pub use prop::Prop;
pub use prop_ref::PropRef;
pub use recorded_animation::RecordedAnimation;
pub use script_globals::ScriptGlobals;
pub use sight_cache::SightCache;
pub use squad::Squad;
pub use squad_group::SquadGroup;
pub use swarm::Swarm;
pub use swarm_globals::SwarmGlobals;
pub use swarm_spawner::SwarmSpawner;
pub use track::Track;
pub use unit_control::UnitControl;
pub use vocalisation::Vocalisation;
