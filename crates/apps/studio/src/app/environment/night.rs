//! The Environment tool's night dials: `sky_light::night::DIALS` kept in
//! the draft ([`EnvDoc::night`](super::EnvDoc), only the dials the map sets
//! over the preset) and put on the renderer's `render.param`s of the same
//! names. An edit is a step of the draft's history, a save keeps it with the
//! environment, and a dial the map does not set is back at its preset when
//! the map is opened, reverted or undone.
use std::collections::BTreeSet;

use serde_json::{Value, json};
use sky_light::night::{self, DIALS, Dial, Set};

use super::{CycleKind, Sent};
use crate::app::App;
use crate::play::engine::Engine;

/// A parsed `night` change of `env.set`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    /// Every dial back to the preset (`night: null`).
    pub clear: bool,
    /// Each named dial's value; `None`: back to its preset.
    pub dials: Vec<(&'static str, Option<f32>)>,
}

impl Edit {
    pub fn apply_to(&self, set: &mut Set) {
        if self.clear {
            set.clear();
        }
        for &(name, value) in &self.dials {
            match value {
                Some(v) => set.insert(name.to_owned(), v),
                None => set.remove(name),
            };
        }
    }
}

fn dial(name: &str) -> Result<&'static Dial, String> {
    night::dial(name).ok_or_else(|| format!("{name} is no night dial"))
}

/// Refuses a value that is not a number in the dial's range.
fn check(d: &Dial, v: f32) -> Result<f32, String> {
    if v.is_finite() && (d.min..=d.max).contains(&v) { Ok(v) } else { Err(format!("{} is {} to {}", d.name, d.min, d.max)) }
}

/// `env.set`'s `night`: `{dial: number|null}` (null: that dial's preset), or
/// null for the whole preset. Checked whole: one bad entry changes nothing.
pub fn parse(v: &Value) -> Result<Edit, String> {
    let entries = match v {
        Value::Null => return Ok(Edit { clear: true, dials: Vec::new() }),
        Value::Object(m) => m,
        _ => return Err("night is {dial: number|null}, or null for the preset".into()),
    };
    let mut dials = Vec::new();
    for (name, x) in entries {
        let d = dial(name)?;
        let value = match x {
            Value::Null => None,
            _ => {
                let n = x.as_f64().ok_or_else(|| format!("{name} is a number or null"))?;
                Some(check(d, n as f32)?)
            }
        };
        dials.push((d.name, value));
    }
    Ok(Edit { clear: false, dials })
}

/// The night of `env.get`'s answer: the dials `set` holds, and every dial in
/// the table's order with its value now. A preset that is the world's own
/// (`moon.strength`) reads as null.
pub fn json(set: &Set) -> Value {
    let dials: Vec<Value> = DIALS
        .iter()
        .map(|d| {
            json!({
                "name": d.name,
                "value": night::value(set, d.name),
                "default": d.default,
                "min": d.min,
                "max": d.max,
                "set": set.contains_key(d.name),
                "doc": d.doc,
            })
        })
        .collect();
    json!({"set": set, "dials": dials})
}

/// The params that move the draft from `old` to `new` (`None`: the preset).
fn changes(old: &Set, new: &Set) -> Vec<(&'static str, Option<f32>)> {
    DIALS.iter().filter(|d| old.get(d.name) != new.get(d.name)).map(|d| (d.name, new.get(d.name).copied())).collect()
}

/// The params that leave the renderer holding exactly `set`: each dial it
/// holds, and the preset for each other one in `held` (set on the renderer
/// now, by the last map or an edit since undone).
fn wanted(set: &Set, held: &BTreeSet<String>) -> Vec<(&'static str, Option<f32>)> {
    DIALS.iter().filter(|d| set.contains_key(d.name) || held.contains(d.name)).map(|d| (d.name, set.get(d.name).copied())).collect()
}

fn send(e: &mut Engine, sent: &mut Sent, params: &[(&str, Option<f32>)]) {
    for &(name, v) in params {
        sent.param(e, name, v.map(f64::from));
    }
}

/// Puts a draft's whole night on the renderer: the map's open, Revert, Undo
/// and `env.set` (through `super::put`).
pub(super) fn put(e: &mut Engine, sent: &mut Sent, set: &Set) {
    let held: BTreeSet<String> = crate::play::local::hub().params().iter().filter(|p| p.set).map(|p| p.name.clone()).collect();
    send(e, sent, &wanted(set, &held));
}

/// Takes `next` as the draft's night, sending only what differs, so a
/// running day cycle carries on. Lighting Dynamic, which draws the night, is
/// chosen as for the sun.
fn take(app: &mut App, next: Set) -> Result<Sent, String> {
    let mut sent = Sent::default();
    let params = changes(&app.pairing.environment.draft.night, &next);
    if params.is_empty() {
        return Ok(sent);
    }
    crate::app::environment_undo::note_draft(app);
    app.pairing.environment.draft.night = next;
    let scripted = app.pairing.environment.draft.kind == CycleKind::Scripted;
    let e = &mut app.pairing.engine;
    send(e, &mut sent, &params);
    if !scripted {
        sent.dynamic(e);
    }
    Ok(sent)
}

/// Sets the night dial `name` (`None`: back to its preset) in the draft and
/// on the renderer at once.
pub fn set(app: &mut App, name: &str, value: Option<f32>) -> Result<Sent, String> {
    super::ensure(app)?;
    let d = dial(name)?;
    let value = value.map(|v| check(d, v)).transpose()?;
    let mut next = app.pairing.environment.draft.night.clone();
    Edit { clear: false, dials: vec![(d.name, value)] }.apply_to(&mut next);
    take(app, next)
}

/// Every night dial back to the preset, as one step.
pub fn reset(app: &mut App) -> Result<Sent, String> {
    super::ensure(app)?;
    take(app, Set::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn an_edit_sets_resets_and_clears() {
        let mut set = Set::from([("night.floor".to_owned(), 0.05), ("moon.on".to_owned(), 0.0)]);
        parse(&json!({"night.floor": null, "moon.strength": 0.5})).unwrap().apply_to(&mut set);
        assert_eq!(set, Set::from([("moon.on".to_owned(), 0.0), ("moon.strength".to_owned(), 0.5)]));
        parse(&Value::Null).unwrap().apply_to(&mut set);
        assert!(set.is_empty());
    }

    #[test]
    fn every_dial_takes_its_ends_and_refuses_past_them() {
        for d in DIALS {
            for v in [d.min, d.max] {
                assert!(parse(&json!({(d.name): v})).is_ok(), "{} {v}", d.name);
            }
            for v in [d.min - 0.01, d.max + 0.01] {
                assert!(parse(&json!({(d.name): v})).is_err(), "{} {v}", d.name);
            }
        }
    }

    #[test]
    fn one_bad_entry_refuses_the_whole_edit() {
        for bad in [
            json!(1),
            json!([]),
            json!({"night.glow": 0.1}),
            json!({"night.floor": "dim"}),
            json!({"night.floor": 0.05, "moon.on": 2}),
            json!({"moon.offset": 1e300}),
        ] {
            assert!(parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_answer_lists_every_dial_in_order_with_its_preset() {
        let v = json(&Set::from([("night.floor".to_owned(), 0.05)]));
        let rows = v["dials"].as_array().unwrap();
        assert_eq!(rows.len(), DIALS.len());
        for (row, d) in rows.iter().zip(DIALS) {
            assert_eq!(row["name"], d.name);
            assert_eq!(row["set"], d.name == "night.floor", "{}", d.name);
            let shown = if d.name == "night.floor" { 0.05 } else { d.default };
            match row["value"].as_f64() {
                Some(x) => assert!((x as f32 - shown).abs() < 1e-6, "{}", d.name),
                None => assert!(shown.is_nan() && row["default"].is_null(), "{}", d.name),
            }
        }
    }

    #[test]
    fn a_change_sends_only_what_differs() {
        let old = Set::from([("night.floor".to_owned(), 0.05), ("moon.on".to_owned(), 0.0)]);
        let new = Set::from([("moon.on".to_owned(), 0.0), ("night.fog.b".to_owned(), 0.3)]);
        assert_eq!(changes(&old, &new), [("night.floor", None), ("night.fog.b", Some(0.3))]);
        assert!(changes(&new, &new).is_empty());
    }

    #[test]
    fn opening_a_map_puts_its_dials_and_gives_back_the_last_maps() {
        let set = Set::from([("night.floor".to_owned(), 0.05)]);
        assert_eq!(wanted(&set, &held(&["night.fog.r", "sun.time"])), [("night.floor", Some(0.05)), ("night.fog.r", None)]);
        assert!(wanted(&Set::new(), &held(&[])).is_empty(), "the preset over the preset sends nothing");
    }
}
