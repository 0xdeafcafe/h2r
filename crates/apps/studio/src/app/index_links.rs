//! Fields that name an entry of a list by its number, where the
//! definition's note does not say so in the words
//! [`super::tag_structure::indexes`] reads (docs/apps/studio/tag-form-actions.md,
//! "Numbers that point at entries"). A move, delete, insert or copy in the
//! list renumbers them with it.
//!
//! A row is by the field's place in its group, not by its name alone: two
//! groups use one name for different things. Only a field whose list is
//! certain has a row: a wrong one would change a number that names
//! something else.
use map::FourCC;

/// A field that holds the number of an entry of a list of the same tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub group: [u8; 4],
    /// The field, by the lists it is under and its name
    /// (`triggers.primary_barrel_index`).
    pub field: &'static str,
    /// The list, the same way.
    pub list: &'static str,
    /// The field beside it that says which tag the number is of, when it
    /// can be another's: this tag's while it holds -1 (an animation
    /// graph's `graph_index`).
    pub other: Option<&'static str>,
}

const fn link(group: &[u8; 4], field: &'static str, list: &'static str) -> Link {
    Link { group: *group, field, list, other: None }
}

/// An animation's number, of this graph while `graph_index` is -1.
const fn clip(field: &'static str) -> Link {
    Link { group: *b"jmad", field, list: "animations", other: Some("graph_index") }
}

pub const LINKS: &[Link] = &[
    link(b"weap", "triggers.primary_barrel_index", "barrels"),
    link(b"weap", "triggers.secondary_barrel_index", "barrels"),
    link(b"weap", "barrels.magazine_index", "magazines"),
    link(b"vehi", "seats.boarding_target_seat", "seats"),
    link(b"bipd", "seats.boarding_target_seat", "seats"),
    link(b"hlmt", "variants.regions.model_region", "regions"),
    link(b"hlmt", "variants.regions.parent_variant_index", "variants"),
    link(b"hlmt", "materials.damage_section", "new_damage_info.damage_sections"),
    link(b"hlmt", "new_damage_info.indirect_damage_section_index", "new_damage_info.damage_sections"),
    link(b"hlmt", "targets.damage_section_index", "new_damage_info.damage_sections"),
    link(b"hlmt", "targets.variant_index", "variants"),
    link(b"hlmt", "nodes.parent_index", "nodes"),
    link(b"hlmt", "nodes.first_child_index", "nodes"),
    link(b"hlmt", "nodes.next_sibling_index", "nodes"),
    link(b"mode", "nodes.parent_index", "nodes"),
    link(b"mode", "nodes.first_child_index", "nodes"),
    link(b"mode", "nodes.next_sibling_index", "nodes"),
    link(b"coll", "nodes.region", "regions"),
    link(b"coll", "nodes.parent_node", "nodes"),
    link(b"coll", "nodes.next_sibling_node", "nodes"),
    link(b"coll", "nodes.first_child_node", "nodes"),
    link(b"coll", "pathfinding_spheres.node", "nodes"),
    link(b"effe", "location_index", "locations"),
    link(b"effe", "events.parts.location", "locations"),
    link(b"effe", "events.beams.location_index", "locations"),
    link(b"effe", "events.accelerations.location", "locations"),
    link(b"effe", "events.particle_systems.location", "locations"),
    link(b"effe", "loop_start_event", "events"),
    link(b"jmad", "nodes.next_sibling", "nodes"),
    link(b"jmad", "nodes.first_child", "nodes"),
    link(b"jmad", "nodes.parent", "nodes"),
    link(b"jmad", "animations.object_space_parent_nodes.parent_node", "nodes"),
    link(b"jmad", "animations.blend_screen_index", "blend_screens"),
    link(b"jmad", "animations.resource_index", "data_resources"),
    link(b"jmad", "animations.static_pose", "static_poses"),
    link(b"jmad", "animations.linked_animation_a", "animations"),
    link(b"jmad", "animations.linked_animation_b", "animations"),
    clip("modes.classes.types.actions.animation_index"),
    clip("modes.classes.types.overlays.animation_index"),
    clip("modes.classes.types.death_and_damage.directions.regions.animation_index"),
    clip("modes.classes.types.transitions.destinations.animation_index"),
    clip("vehicle_suspension.animation_index"),
    clip("object_overlays.animation_index"),
];

/// The rows of `group` whose list is `list` (its place without the entry
/// numbers, [`place`]).
pub fn into_list(group: FourCC, list: &str) -> Vec<&'static Link> {
    LINKS.iter().filter(|l| l.group == group.0 && l.list == list).collect()
}

/// A path without its entry numbers: `variants[2].regions` is
/// `variants.regions`.
pub fn place(path: &str) -> String {
    path.split('.').map(step_name).collect::<Vec<_>>().join(".")
}

fn step_name(step: &str) -> &str {
    step.split('[').next().unwrap_or(step)
}

/// Whether a field under `prefix` names an entry of the list under
/// `owner`, not of the same list of another entry above them: where both
/// paths go through one list, it is the same entry of it
/// (`variants[1].` and `variants[2].` are apart, `triggers[0].` and the
/// root are not).
pub fn same_branch(owner: &str, prefix: &str) -> bool {
    for (a, b) in owner.split('.').zip(prefix.split('.')) {
        if a.is_empty() || b.is_empty() || step_name(a) != step_name(b) {
            return true;
        }
        if a != b {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::registry::{Field, Kind, Layout, Registry};

    /// The field of `root` at a place, and the layout it is in.
    fn at(root: &Layout, path: &str) -> Option<(Field, Layout)> {
        let mut layout = root.clone();
        let mut steps = path.split('.').peekable();
        while let Some(step) = steps.next() {
            let f = layout.fields.iter().find(|f| f.name == step)?.clone();
            if steps.peek().is_none() {
                return Some((f, layout));
            }
            let Kind::Block(child) = &f.kind else { return None };
            layout = child.as_ref().clone();
        }
        None
    }

    /// Every row names a whole-number field and a list the definitions
    /// have, and the field beside it when it has one.
    #[test]
    fn every_link_is_a_number_and_a_list_of_its_group() {
        for l in LINKS {
            let what = format!("{} {}", String::from_utf8_lossy(&l.group), l.field);
            let root = Registry::builtin().group(FourCC(l.group)).unwrap_or_else(|| panic!("{what}: no group"));
            let (f, element) = at(root, l.field).unwrap_or_else(|| panic!("{what}: no such field"));
            assert!(matches!(f.kind, Kind::Int { count: 1, .. }), "{what} is not one whole number");
            assert_eq!(element.fields.iter().filter(|o| o.name == f.name).count(), 1, "{what} names two fields");
            let (list, _) = at(root, l.list).unwrap_or_else(|| panic!("{what}: no list {}", l.list));
            assert!(matches!(list.kind, Kind::Block(_)), "{what}: {} is not a list", l.list);
            if let Some(other) = l.other {
                let beside = element.fields.iter().find(|f| f.name == other);
                assert!(beside.is_some_and(|f| matches!(f.kind, Kind::Int { signed: true, count: 1, .. })), "{what}: {other}");
            }
        }
    }

    #[test]
    fn a_place_drops_the_numbers_and_a_branch_keeps_them() {
        assert_eq!(place("variants[2].regions[0].model_region"), "variants.regions.model_region");
        assert_eq!(place("speed"), "speed");
        assert!(same_branch("", "triggers[1]."), "a list of the root is every entry's");
        assert!(same_branch("variants[1].", "variants[1]."));
        assert!(!same_branch("variants[1].", "variants[2]."), "another variant's own list");
        assert!(same_branch("new_damage_info[0].", "materials[3]."));
    }
}
