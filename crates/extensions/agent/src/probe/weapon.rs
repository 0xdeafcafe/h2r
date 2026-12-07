//! `probe.weapon`'s rows beyond the barrel captures: the weapon's trigger
//! and barrel bytes, the unit's grenade slots, the commands and answers the
//! weapon and grenade steps gave in the tick, and the capture's `model`
//! and `gaps` (docs/extensions/agent/agent-api.md, "probe"). The H3 store's
//! fields come through the report seam ([`super::store_json`]); this file
//! names no game.

use super::{fault, model_json, store_json};
use agent_proto::RpcError;
use guest_layout::GuestMemory;
use serde_json::{Value, json};
use sim_objects::{movement::MovementModel, steps::Trace};

/// The weapon body's flag bytes the loop reads: the overheat bit (bit 1 of
/// `+0x16c`) and the alternate-barrel bit (bit 6 of `+0x16e`).
const FLAGS_16C: u32 = 0x16c;
const FLAGS_16E: u32 = 0x16e;
/// The first barrel's record in the weapon body, a record's size, and the
/// fields read: state (`+1`), flags (`+4`), burst counter (`+6`).
const BARREL_BASE: u32 = 0x1a4;
const BARREL_STRIDE: u32 = 0x34;
/// Barrel records read. A weapon has one or two; a weapon with one reports
/// the second record as the body holds it (zeros).
pub(super) const BARRELS: u32 = 2;

/// The unit body's grenade bytes: the selected slot, the wanted slot and
/// the counts of slots 0 and 1 (`BODY_OFFSET + UnitPart::GRENADE_INDEX`,
/// `GRENADE_WANT`, `GRENADE_COUNTS`).
const UNIT_GRENADE_SELECTED: u32 = 0x23c;
const UNIT_GRENADE_WANTED: u32 = 0x23d;
const UNIT_GRENADE_COUNTS: u32 = 0x23e;

/// Ends the step trace when the capture is dropped (finished, failed or
/// aborted), so a capture never leaves it running.
pub(super) struct TraceGuard;

impl TraceGuard {
    pub(super) fn begin() -> Self {
        sim_objects::steps::trace_begin();
        TraceGuard
    }
}

impl Drop for TraceGuard {
    fn drop(&mut self) {
        sim_objects::steps::trace_end();
    }
}

/// The weapon body's trigger-side bytes: `overheated`, `alt_barrel`, and
/// per barrel its `state`, request/latch `flags` byte and `burst` counter.
pub(super) fn barrel_state(m: &dyn GuestMemory, weapon_body: u32) -> Result<Value, RpcError> {
    let mut barrels = Vec::new();
    for i in 0..BARRELS {
        let at = weapon_body + BARREL_BASE + BARREL_STRIDE * i;
        barrels.push(json!({
            "state": m.u8(at + 1).map_err(fault)?,
            "flags": m.u8(at + 4).map_err(fault)?,
            "burst": m.u16(at + 6).map_err(fault)? as i16,
        }));
    }
    Ok(json!({
        "overheated": m.u8(weapon_body + FLAGS_16C).map_err(fault)? >> 1 & 1 != 0,
        "alt_barrel": m.u8(weapon_body + FLAGS_16E).map_err(fault)? >> 6 & 1 != 0,
        "barrels": barrels,
    }))
}

/// A unit's grenade slots: `selected` and `wanted` (`-1` none), every
/// slot's `counts` (four under Halo 3's model, two under the others) and
/// `throwing` (a store's throw in flight, `-1` none or no store). `high` is
/// the store's slots 2 and 3, `None` when it holds none for the unit.
pub(super) fn grenades_json(
    selected: i8,
    wanted: i8,
    low: [i8; 2],
    high: Option<[i64; 2]>,
    throwing: Option<i64>,
    four_slots: bool,
) -> Value {
    let mut counts = vec![i64::from(low[0]), i64::from(low[1])];
    if four_slots {
        let [a, b] = high.unwrap_or([0, 0]);
        counts.extend([a, b]);
    }
    json!({"selected": selected, "wanted": wanted, "counts": counts, "throwing": throwing.unwrap_or(-1)})
}

/// An integer field of a report by name.
fn int_field(fields: &[(&'static str, sim_objects::steps::Field)], name: &str) -> Option<i64> {
    fields.iter().find(|(n, _)| *n == name).and_then(|(_, f)| match f {
        sim_objects::steps::Field::Int(i) => Some(*i),
        _ => None,
    })
}

/// The unit's grenade slots at a tick boundary: the body's bytes and the
/// game store's reading of the unit (the `h3_grenade` report: `slot2`,
/// `slot3`, `throwing`).
pub(super) fn grenade_state(m: &dyn GuestMemory, unit_body: u32, handle: u32) -> Result<Value, RpcError> {
    let byte = |at: u32| m.u8(unit_body + at).map(|b| b as i8).map_err(fault);
    let (selected, wanted) = (byte(UNIT_GRENADE_SELECTED)?, byte(UNIT_GRENADE_WANTED)?);
    let low = [byte(UNIT_GRENADE_COUNTS)?, byte(UNIT_GRENADE_COUNTS + 1)?];
    let reports = sim_objects::steps::store_reports(handle);
    let fields = reports.iter().find(|(n, _)| n.ends_with("grenade")).map(|(_, f)| f.as_slice());
    let high = fields.and_then(|f| Some([int_field(f, "slot2")?, int_field(f, "slot3")?]));
    let throwing = fields.and_then(|f| int_field(f, "throwing"));
    Ok(grenades_json(selected, wanted, low, high, throwing, sim_objects::movement::model() == MovementModel::Halo3))
}

/// The weapon's store reading and the unit's, as `store` objects: the
/// weapon's under `weapon`, the unit's (its biped and grenade reports)
/// under `unit`; either is absent when no store holds the object.
pub(super) fn stores_json(weapon: u32, unit: u32) -> Value {
    let mut out = serde_json::Map::new();
    if let Some(s) = store_json(weapon) {
        out.insert("weapon".into(), s);
    }
    if let Some(s) = store_json(unit) {
        out.insert("unit".into(), s);
    }
    Value::Object(out)
}

/// The steps' commands and answers of one tick as rows, for the measured
/// weapon and its holder (other weapons' and units' rows are dropped).
pub(super) fn commands_json(rows: Vec<Trace>, weapon: u32, unit: Option<u32>) -> Value {
    Value::Array(
        rows.into_iter()
            .filter(|t| t.object == weapon || Some(t.object) == unit)
            .map(|t| json!({"source": t.source, "object": format!("{:08x}", t.object), "what": t.what}))
            .collect(),
    )
}

/// `probe.weapon`'s result: the model and gaps (read at the end), `initial`
/// and one row per tick.
pub(super) fn result(initial: Value, rows: Vec<Value>) -> Value {
    let mut out = model_json();
    out["initial"] = initial;
    out["ticks"] = Value::Array(rows);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guest(at: u32) -> guest_layout::testing::FakeGuest {
        let mut m = guest_layout::testing::FakeGuest::new();
        m.map(at, 0x400);
        m
    }

    #[test]
    fn the_offsets_are_the_unit_part_s() {
        use sim_objects::unit_part::{BODY_OFFSET, UnitPart};
        let at = |f: i64| BODY_OFFSET as i64 + f;
        assert_eq!(at(i64::from(UnitPart::GRENADE_INDEX.offset)), i64::from(UNIT_GRENADE_SELECTED));
        assert_eq!(at(i64::from(UnitPart::GRENADE_WANT.offset)), i64::from(UNIT_GRENADE_WANTED));
        assert_eq!(at(i64::from(UnitPart::GRENADE_COUNTS.offset)), i64::from(UNIT_GRENADE_COUNTS));
    }

    #[test]
    fn barrel_state_reads_the_bytes_the_trigger_loop_does() {
        let at = 0x4000;
        let mut m = guest(at);
        m.put_u8(at + FLAGS_16C, 0x02)
            .put_u8(at + FLAGS_16E, 0x40)
            .put_u8(at + BARREL_BASE + 1, 3)
            .put_u8(at + BARREL_BASE + 4, 0x41)
            .put_u16(at + BARREL_BASE + 6, 5)
            .put_u8(at + BARREL_BASE + BARREL_STRIDE + 1, 1)
            .put_u16(at + BARREL_BASE + BARREL_STRIDE + 6, 0xffff);
        let v = barrel_state(&m, at).unwrap();
        assert_eq!(v["overheated"], json!(true));
        assert_eq!(v["alt_barrel"], json!(true));
        assert_eq!(v["barrels"][0], json!({"state": 3, "flags": 0x41, "burst": 5}));
        assert_eq!(v["barrels"][1], json!({"state": 1, "flags": 0, "burst": -1}));
    }

    #[test]
    fn barrel_state_of_an_unmapped_body_is_a_refusal_not_a_panic() {
        assert!(barrel_state(&guest(0x4000), 0x9000).is_err());
    }

    #[test]
    fn four_slots_join_the_body_s_two_counts_to_the_store_s_two() {
        let v = grenades_json(2, -1, [3, 4], Some([5, 6]), Some(3), true);
        assert_eq!(v, json!({"selected": 2, "wanted": -1, "counts": [3, 4, 5, 6], "throwing": 3}));
    }

    #[test]
    fn a_unit_the_store_holds_nothing_for_has_no_spike_or_firebomb() {
        let v = grenades_json(0, 0, [1, 0], None, None, true);
        assert_eq!(v, json!({"selected": 0, "wanted": 0, "counts": [1, 0, 0, 0], "throwing": -1}));
    }

    #[test]
    fn another_model_has_two_slots() {
        let v = grenades_json(1, 1, [2, 1], Some([9, 9]), None, false);
        assert_eq!(v["counts"], json!([2, 1]));
    }

    #[test]
    fn grenade_state_reads_the_unit_body_s_bytes() {
        let at = 0x4000;
        let mut m = guest(at);
        m.put_u8(at + UNIT_GRENADE_SELECTED, 1)
            .put_u8(at + UNIT_GRENADE_WANTED, 0xff)
            .put_u8(at + UNIT_GRENADE_COUNTS, 2)
            .put_u8(at + UNIT_GRENADE_COUNTS + 1, 1);
        // A handle no store holds: the body's two slots, the match's model decides the width.
        let v = grenade_state(&m, at, 0xdead_0002).unwrap();
        assert_eq!((v["selected"].clone(), v["wanted"].clone()), (json!(1), json!(-1)));
        assert_eq!(&v["counts"][0], &json!(2));
        assert_eq!(&v["counts"][1], &json!(1));
        assert_eq!(v["throwing"], json!(-1));
        assert!(grenade_state(&m, 0x9000, 0xdead_0002).is_err());
    }

    #[test]
    fn commands_become_rows_with_the_object_in_hex() {
        let rows = vec![
            Trace { source: "weapon", object: 0xe123_0042, what: "Exploded".into() },
            Trace { source: "grenade", object: 0xe123_0043, what: "pick 0x1 (want 0, third 0)".into() },
            Trace { source: "weapon", object: 0xe123_0099, what: "someone else's".into() },
        ];
        let v = commands_json(rows.clone(), 0xe123_0042, Some(0xe123_0043));
        assert_eq!(v.as_array().unwrap().len(), 2);
        assert_eq!(v[0], json!({"source": "weapon", "object": "e1230042", "what": "Exploded"}));
        assert_eq!(v[1]["source"], json!("grenade"));
        // No unit: only the weapon's own.
        assert_eq!(commands_json(rows, 0xe123_0042, None).as_array().unwrap().len(), 1);
        assert_eq!(commands_json(Vec::new(), 1, None), json!([]));
    }

    #[test]
    fn the_result_carries_the_model_the_gaps_and_the_rows() {
        let r = result(json!({"heat": 0.0}), vec![json!({"tick": 1})]);
        assert_eq!(r["initial"], json!({"heat": 0.0}));
        assert_eq!(r["ticks"], json!([{"tick": 1}]));
        assert!(r["model"].is_string());
        assert!(r["gaps"]["definition"].is_array());
        assert!(r["gaps"]["unported"].is_array());
    }

    #[test]
    fn dropping_the_guard_stops_the_trace() {
        const WHO: u32 = 0x7e57_0002;
        {
            let _g = TraceGuard::begin();
            sim_objects::steps::trace("weapon", WHO, || "inside".into());
        }
        sim_objects::steps::trace("weapon", WHO, || "after".into());
        assert!(sim_objects::steps::trace_take().iter().all(|t| t.object != WHO));
    }
}
