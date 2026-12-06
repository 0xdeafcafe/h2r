use super::*;
use guest_layout::Unit;

/// Every field `guest_layout::Unit` names is in the record at the same
/// place (its offset less the core's size), so the two views of one body
/// cannot drift.
#[test]
fn the_part_names_the_fields_the_guest_layout_names() {
    for g in Unit::FIELDS {
        let f = UnitPart::FIELDS
            .iter()
            .find(|f| f.name == g.name)
            .unwrap_or_else(|| panic!("UnitPart has no field {}", g.name));
        assert_eq!(f.offset + BODY_OFFSET as u32, g.offset, "{}", g.name);
        assert_eq!(f.size, g.size, "{}", g.name);
    }
    assert_eq!(BODY_OFFSET + UnitPart::SIZE, 0x348, "the biped's own part starts at the unit part's end");
}

#[test]
fn the_part_reads_and_writes_in_place_beside_the_core() {
    let mut rec = ObjectRecord { kind: 0, body: vec![0; 0x400], body_size: 0x400, ..Default::default() };
    rec.set_unit_field(UnitPart::TEAM, 3);
    rec.set_unit_field(UnitPart::WEAPONS, [Datum::NONE, Datum(0x8001_0007), Datum::NONE, Datum::NONE]);
    rec.set_unit_field(UnitPart::TIMED_TICKS, 9);
    assert_eq!(rec.body[0x138], 3, "team is body +0x138");
    assert_eq!(rec.body[0x21c..0x220], 0x8001_0007u32.to_le_bytes(), "weapon 1 is body +0x21c");
    assert_eq!(rec.body[0x2e8], 9, "timed ticks are body +0x2e8");
    assert_eq!(rec.unit_field(UnitPart::TEAM), 3);
    rec.body[0x2f0] = 0x5a;
    let mut part = rec.unit_part();
    assert_eq!(part.team(), 3);
    part.set_camo_level(0.5);
    rec.set_unit_part(&part);
    assert_eq!(f32::from_bits(u32::from_le_bytes(rec.body[0x2b0..0x2b4].try_into().unwrap())), 0.5);
    assert_eq!(rec.body[0x2e8], 9);
    assert_eq!(rec.body[0x2f0], 0x5a, "the bytes no field names are carried");
    assert!(rec.body[..0x12c].iter().all(|&b| b == 0), "the core is untouched");
    assert!(rec.body[0x348..].iter().all(|&b| b == 0), "the type's own part is untouched");
}

#[test]
#[should_panic(expected = "ObjectRecord::unit_field: a body of 300 bytes")]
fn a_body_shorter_than_the_part_is_a_named_panic() {
    let rec = ObjectRecord { body: vec![0; 0x12c], ..Default::default() };
    let _ = rec.unit_field(UnitPart::TEAM);
}
