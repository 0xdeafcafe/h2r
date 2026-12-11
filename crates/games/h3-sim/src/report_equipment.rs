//! What the agent API reads of Halo 3 equipment
//! (docs/extensions/agent/agent-api.md, "probe"), through the engine's
//! report seam ([`sim_objects::steps::register_report`]), beside the
//! biped's ([`crate::report`]) and the grenades' ([`crate::report_weapon`]).
//! A handle that is a unit reads its slot and the items it deployed; a
//! handle that is a deployed item reads the step's state. A new field is
//! added at the end of its list and named in the agent API's doc.

use std::any::Any;

use sim_objects::steps::Field;

use crate::H3Store;

/// The report's name in `probe.weapon`'s `store` object.
pub const NAME: &str = "h3_equipment";

/// `handle`'s equipment state in the store `any`: `None` when `any` is not
/// the `H3` store or `handle` holds no slot, owns no deployed item and is
/// no deployed item.
pub fn read(any: &dyn Any, handle: u32) -> Option<Vec<(&'static str, Field)>> {
    let h3 = any.downcast_ref::<H3Store>()?;
    let mut out = Vec::new();
    if let Some(slot) = h3.slot(handle) {
        out.push(("held_definition", Field::Int(i64::from(slot.definition))));
        out.push(("charges", Field::Int(i64::from(slot.charges))));
    }
    let owned: Vec<_> = h3.equipment_items().filter(|i| i.owner == handle).collect();
    if !owned.is_empty() {
        out.push(("deployed", Field::Int(owned.len() as i64)));
        out.push(("last_item", Field::Int(i64::from(owned[owned.len() - 1].handle))));
    }
    if let Some(item) = h3.equipment(handle) {
        out.push(("item_kind", Field::Text(item.kind.word())));
        out.push(("item_owner", Field::Int(i64::from(item.owner))));
        out.push(("item_age", Field::Int(i64::from(item.age))));
        out.push(("item_trigger", Field::Int(i64::from(item.trigger))));
        out.push(("item_fired", Field::Bool(item.fired)));
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::equipment::{ItemState, Kind};
    use sim_objects::equipment_steps::Held;

    fn field(f: &[(&'static str, Field)], name: &str) -> Field {
        f.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("no field {name}")).1.clone()
    }

    #[test]
    fn a_unit_reads_its_slot_and_its_deployed_items() {
        let mut s = H3Store::new();
        s.set_slot(5, Held { definition: 0x77, charges: 2 });
        s.start_equipment(ItemState::new(9, Kind::TripMine, 5));
        let f = read(&s, 5).expect("a unit with a slot");
        assert_eq!(field(&f, "held_definition"), Field::Int(0x77));
        assert_eq!(field(&f, "charges"), Field::Int(2));
        assert_eq!(field(&f, "deployed"), Field::Int(1));
        assert_eq!(field(&f, "last_item"), Field::Int(9));
    }

    #[test]
    fn a_deployed_item_reads_its_state_and_anything_else_reads_none() {
        let mut s = H3Store::new();
        s.start_equipment(ItemState { age: 12, ..ItemState::new(9, Kind::Flare, 5) });
        let f = read(&s, 9).expect("an item");
        assert_eq!(field(&f, "item_kind"), Field::Text("flare"));
        assert_eq!(field(&f, "item_age"), Field::Int(12));
        assert_eq!(field(&f, "item_fired"), Field::Bool(false));
        assert!(read(&s, 1).is_none());
        assert!(read(&3u32, 9).is_none());
    }
}
