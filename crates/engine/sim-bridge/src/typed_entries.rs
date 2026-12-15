//! The registry of typed object entries (docs/engine/sim-world/sim-world-design.md,
//! "How a kind's entries install").
//!
//! Each module of typed entries exports one [`TypedEntries`] row, `TYPED`:
//! the register-level bodies of `engine::sim_objects::BODIES` its entries
//! replace (each under its hook label), the guest call lists its entries
//! declare, and its installer. [`ALL`] lists the rows, one line per module.
//! `crate::sim_objects` iterates it: [`label`] filters the replaced bodies
//! out of the body table, and `install` declares each row's call lists
//! and then runs its installer, row by row in [`ALL`]'s order.
//!
//! A lane that ports bodies fills its own module's row:
//!
//! ```ignore
//! pub const TYPED: TypedEntries = TypedEntries {
//!     entries: &[(LABEL, &REPLACED)],
//!     calls: &[GUEST_CALLS],
//!     install,
//! };
//! ```
//!
//! It never edits [`ALL`], `crate::sim_objects` or `lib.rs`.
use guest_layout::points::Point;
use hooks::Builder;

/// One module's typed entries.
pub struct TypedEntries {
    /// The bodies the entries replace, each list under the label its
    /// entries install with. The body table leaves them out.
    pub entries: &'static [(&'static str, &'static [&'static Point])],
    /// The guest functions the entries call, declared before `install` runs.
    pub calls: &'static [&'static [u32]],
    /// Installs the entries.
    pub install: fn(&mut Builder),
}

impl TypedEntries {
    /// A row that registers nothing: a module whose lane has not filled it.
    pub const EMPTY: Self = Self { entries: &[], calls: &[], install: nothing };
}

fn nothing(_: &mut Builder) {}

/// Every module's row, in install order: the kinds already ported, then
/// the lanes' modules by their lowest entry address.
pub const ALL: &[&TypedEntries] = &[
    &crate::sim_projectile::TYPED,
    &crate::sim_units::TYPED,
    &crate::sim_biped_leaves::TYPED,
    &crate::sim_biped::TYPED,
    &crate::sim_creature::TYPED,
    &crate::sim_vehicle::TYPED,
    &crate::sim_item::TYPED,
    &crate::sim_hit_readers::TYPED,
    &crate::sim_weapon::TYPED,
    &crate::sim_scenery::TYPED,
    &crate::sim_device::TYPED,
    &crate::sim_machine::TYPED,
    &crate::sim_device_slots::TYPED,
    &crate::sim_device_use::TYPED,
    &crate::sim_grenade::TYPED,
    &crate::sim_equipment::TYPED,
    &crate::sim_ai_entries::TYPED,
    &crate::sim_mover_record::TYPED,
    &crate::sim_damage_update::TYPED,
    &crate::sim_weapon_leaves::TYPED,
    &crate::sim_weapon_writers::TYPED,
    &crate::sim_damage_leaves::TYPED,
    &crate::sim_placement_respawn::TYPED,
    &crate::sim_walks::TYPED,
    &crate::sim_damage_appliers::TYPED,
    &crate::sim_projectile_leaves::TYPED,
    &crate::sim_projectile_tree::TYPED,
    &crate::sim_weapon_fire::TYPED,
    &crate::sim_melee::TYPED,
    &crate::sim_object_callouts::TYPED,  // 0xa9570
    &crate::sim_wake_getters::TYPED,     // 0xb6780
    &crate::sim_transforms::TYPED,       // 0xb7430
    &crate::sim_object_new::TYPED,       // 0xb7b40
    &crate::sim_object_delete::TYPED,    // 0xb83b0
    &crate::sim_function_values::TYPED,  // 0xba8c0
    &crate::sim_object_update::TYPED,    // 0xbc470
    &crate::sim_post_pose::TYPED,        // 0xbc5e0
    &crate::sim_type_imports_a::TYPED,   // 0xbcc20
    &crate::sim_pool_setup::TYPED,       // 0xbffa0
    &crate::sim_poses_crate::TYPED,      // 0xf0f50
    &crate::sim_vehicle_import::TYPED,   // 0xf6d10
    &crate::sim_type_imports_b::TYPED,   // 0xfbe70
    &crate::sim_page_pool::TYPED,        // 0x13d170
    &crate::sim_havok_heap::TYPED,       // 0x146fd0
    &crate::sim_decal_build::TYPED,      // 0x17ee20
    &crate::sim_physics_components::TYPED, // 0x1cec30
    &crate::sim_vehicle_forces::TYPED,   // 0x206090
];

/// The label of the typed entry that replaces the body at `entry`, if one does.
pub fn label(entry: u32) -> Option<&'static str> {
    ALL.iter()
        .flat_map(|row| row.entries)
        .find(|(_, points)| points.iter().any(|p| p.base == entry))
        .map(|&(label, _)| label)
}

/// Every replaced body's point, with the label its entry installs with.
pub fn replaced() -> impl Iterator<Item = (&'static str, &'static Point)> {
    ALL.iter()
        .flat_map(|row| row.entries)
        .flat_map(|&(label, points)| points.iter().map(move |&p| (label, p)))
}

/// Each row's call lists, then its installer, row by row.
pub(crate) fn install(b: &mut Builder) {
    for row in ALL {
        for calls in row.calls {
            b.calls_guest_slice(calls);
        }
        (row.install)(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No body is replaced by two rows, so [`label`] has one answer.
    #[test]
    fn no_body_is_replaced_by_two_rows() {
        let mut seen = std::collections::BTreeMap::new();
        for (label, point) in replaced() {
            if let Some(other) = seen.insert(point.base, label) {
                panic!("{} is replaced by both {other} and {label}", point.name);
            }
        }
    }
}
