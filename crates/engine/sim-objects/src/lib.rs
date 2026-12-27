//! The object update for the simulation rewrite, phase 3
//! (docs/engine/sim-objects/sim-rewrite-objects.md; the guest contract is
//! docs/engine/sim-objects/object-update.md).
//!
//! The object table is a Rust pool ([`table::ObjectTable`], held by the
//! `World`); guest memory is a scatter of it for the guest readers that
//! remain. This crate reads and writes
//! it through typed views over `guest_layout`'s layouts and any
//! [`guest_layout::Mem`], so the same code runs on the runtime's guest
//! memory (through `engine::sim_objects`, which owns the guest boundary:
//! bodies, the dispatcher, frames) and on synthetic memory in tests. It
//! has no `runtime` dependency and keeps no per-object state across a
//! guest call or a tick.
#![deny(clippy::disallowed_methods)]

pub mod character_physics;
pub mod hud_fade;
pub mod liquid_state_queries;
pub mod placement_state;
pub mod scenery_lightmapping;
pub mod aim_assist;
pub mod base_import;
pub mod biped_import;
pub mod anim_channels;
pub mod biped;
pub mod bridge;
pub mod biped_leaves;
pub mod body_access;
pub mod buoyancy;
pub mod callout;
pub mod creature;
pub mod object_callouts;
pub mod object_core;
pub mod object_floats;
pub mod object_new;
pub mod phmo_floats;
pub mod object_delete;
pub mod object_walks;
pub mod object_update;
pub mod damage;
pub mod damage_steps;
pub mod damage_update;
pub mod defs;
pub mod detach_rules;
pub mod device;
pub mod device_slots;
pub mod device_use;
pub mod events;
pub mod recent_hits;
pub mod functions;
pub mod player_traits;
pub mod steps;
pub mod vehicle_behaviour;
pub mod melee_hook;
pub mod weapon_steps;
pub mod grenade_steps;
pub mod equipment_steps;
pub mod equipment_use;
pub mod gravity;
pub mod hud_aux;
pub mod projectile_steps;
pub mod heap;
pub mod item;
pub mod kind_part;
pub mod kind_state;
pub mod kinds;
pub mod light;
pub mod limits;
pub mod machine;
pub mod mark_walks;
pub mod marks;
pub mod object_storage;
pub mod machine_rules;
pub mod machine_slots;
pub mod light_link;
pub mod lights;
pub mod mover_record;
pub mod native;
pub mod movement;
pub mod phase;
pub mod physics_components;
pub mod placement_respawn;
pub mod poses_crate;
pub mod projectile;
pub mod projectile_collide;
pub mod projectile_detonate;
pub mod projectile_hit;
pub mod projectile_target;
pub mod projectile_leaves;
pub mod projectile_part;
pub mod projectile_step;
pub mod projectile_sync;
pub mod scenery;
pub mod seat_ext;
pub mod pool;
pub mod pool_setup;
pub mod sse;
pub mod store;
pub mod table;
pub mod trail_spawn;
pub mod transforms;
pub mod unit;
pub mod unit_part;
pub mod unit_slots;
pub mod unit_update;
pub mod unit_import;
pub mod object_position;
pub mod vehicle;
pub mod vehicle_body;
pub mod vehicle_contact_sound;
pub mod vehicle_effects;
pub mod vehicle_follow;
pub mod vehicle_gather;
pub mod vehicle_leaves;
pub mod vehicle_physics;
pub mod vehicle_pose;
pub mod vehicle_steer;
pub mod weapon;
pub mod weapon_fire;
pub mod x80;
pub mod x86;
pub mod fields;
pub mod xmm;
pub mod view;
pub mod object_getters;
pub mod wake;
pub mod wake_table;
pub mod walk;
pub mod world_position;
pub mod writers;
pub mod unwritten;
// Slice 4: the bounds arithmetic.
pub mod bounds;
// Slice 4: the post-update shell and the node matrices (`bc5e0`, `bd090`, `be1d0`, `bef30`).
pub mod post_pose;

#[cfg(any(test, feature = "synth"))]
pub mod synth;

pub use object_core::ObjectCore;
pub use projectile_part::ProjectilePart;
pub use unit_part::UnitPart;
pub use vehicle::VehiclePart;
pub use defs::Def;
pub use kinds::biped::BipedPart;
pub use kind_state::{Kind, KindState, Level};
pub use events::{Damage, Kill, SimEvent};
pub use heap::BlockPool;
pub use table::{ImportError, ObjectRecord, ObjectTable, PoolMem, PoolMemMut};
pub use unwritten::{AnyWritten, ListedPages, Unwritten, WrittenPages};
pub use lights::{LightLimits, LightRecord, LightTable};
pub use view::{ObjRef, Objects};
