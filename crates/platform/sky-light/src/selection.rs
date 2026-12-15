//! What a map's 3D sky is *chosen* to be, apart from what that resolves to
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "One resolved
//! sky"): the pick (a preset's name) and the owner's edits of single bodies,
//! each edit keyed by the body's stable identity (its role and the sky part
//! it wears), never by its place in a list.
//!
//! The choice is saved as the pick plus the edits, and the sky it means is
//! made again, from the preset and the loaded sky, by one function
//! ([`SkyPreset::resolve_all`](crate::preset::SkyPreset::resolve_all)) and
//! then [`apply_edits`]: Studio's first toggle, a pick, Reset, the live
//! preview, a save and a reload, the pair's message and the agent's
//! `render.environment` all end in it, so one file is one sky through every
//! entry point.
//!
//! Persistence of an older file ([`BodyEdit::from_body`]): a snapshot of
//! full bodies saved beside a pick is a list of edits of every field.

use serde_json::{Map, Value, json};

use crate::sky3d::{self, Body, BodyKind};

/// The fields of a body an edit may carry.
pub const FIELDS: [&str; 7] = ["yaw", "pitch", "size", "radius_km", "distance_km", "tilt", "colour"];

/// The fields [`edits_between`] compares and an old snapshot's edit holds
/// (`distance_km` follows from `radius_km` and `size`).
const DIFFED: [&str; 6] = ["yaw", "pitch", "size", "radius_km", "tilt", "colour"];

/// A part's tag name in one spelling: lower case, `\` for the slash.
pub fn normal(path: &str) -> String {
    path.replace('/', "\\").to_ascii_lowercase()
}

/// A body's identity across resolutions: its role (what it is, so the
/// renderer's ring, planet and moon) and the sky part it wears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyKey {
    pub kind: BodyKind,
    /// The source part's tag name, [`normal`]ised; `None` for a body that
    /// wears no part.
    pub source: Option<String>,
}

impl BodyKey {
    pub fn of(b: &Body) -> Self {
        Self { kind: b.kind, source: b.source.as_deref().map(normal) }
    }

    /// A word for the status line and what was said.
    pub fn label(&self) -> String {
        match &self.source {
            Some(s) => format!("{} {}", self.kind.name(), s.rsplit('\\').next().unwrap_or(s)),
            None => self.kind.name().to_owned(),
        }
    }
}

/// One edit of one body: the fields the owner changed, over what the preset
/// resolves to.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyEdit {
    pub key: BodyKey,
    pub fields: Map<String, Value>,
}

impl BodyEdit {
    /// An edit of `key` holding `fields` (names of [`FIELDS`]).
    pub fn new(key: BodyKey, fields: Map<String, Value>) -> Self {
        Self { key, fields }
    }

    /// Every field of `b`, as an old snapshot saved beside a pick means it.
    pub fn from_body(b: &Body) -> Self {
        let mut fields = Map::new();
        fields.insert("yaw".into(), json!(b.yaw));
        fields.insert("pitch".into(), json!(b.pitch));
        fields.insert("size".into(), json!(b.size));
        fields.insert("radius_km".into(), json!(b.radius_km));
        fields.insert("tilt".into(), json!(b.tilt));
        fields.insert("colour".into(), json!(b.colour));
        Self { key: BodyKey::of(b), fields }
    }

    /// As saved: `kind`, `source` (when it wears one) and the fields.
    pub fn json(&self) -> Value {
        let mut m = self.fields.clone();
        m.insert("kind".into(), json!(self.key.kind.name()));
        if let Some(s) = &self.key.source {
            m.insert("source".into(), json!(s));
        }
        Value::Object(m)
    }

    /// An edit from its JSON, checked: a known kind, only the fields of
    /// [`FIELDS`] besides `kind` and `source`, each in the body's range.
    pub fn from_json(v: &Value) -> Result<Self, String> {
        let m = v.as_object().ok_or("an edit is an object")?;
        let kind = m.get("kind").and_then(Value::as_str).ok_or("an edit names its body's kind (ring, planet or moon)")?;
        let kind = BodyKind::parse(kind).ok_or_else(|| format!("an edit's kind is ring, planet or moon, not {kind:?}"))?;
        let source = match m.get("source") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(normal(s)),
            Some(_) => return Err("an edit's source is a sky part's tag name".into()),
        };
        let mut fields = Map::new();
        for (k, x) in m {
            match k.as_str() {
                "kind" | "source" | "index" => {}
                k if FIELDS.contains(&k) => {
                    fields.insert(k.to_owned(), x.clone());
                }
                other => return Err(format!("an edit has no field {other:?} ({})", FIELDS.join(", "))),
            }
        }
        if fields.is_empty() {
            return Err(format!("an edit of {} changes nothing", BodyKey { kind, source }.label()));
        }
        // The fields in range, on the kind's usual body.
        Body::of(kind).edit(&Value::Object(fields.clone()))?;
        Ok(Self { key: BodyKey { kind, source }, fields })
    }
}

/// The edits as saved, a JSON array.
pub fn edits_json(edits: &[BodyEdit]) -> Value {
    Value::Array(edits.iter().map(BodyEdit::json).collect())
}

/// The edits from their JSON array: a repeated body is refused.
pub fn edits_from_json(v: &Value) -> Result<Vec<BodyEdit>, String> {
    let list = v.as_array().ok_or("edits is a list of body edits")?;
    let mut out: Vec<BodyEdit> = Vec::new();
    for item in list {
        let e = BodyEdit::from_json(item)?;
        if out.iter().any(|o| o.key == e.key) {
            return Err(format!("edits holds {} twice", e.key.label()));
        }
        out.push(e);
    }
    Ok(out)
}

/// `bodies` with `edits` applied, each to the body of its identity, and what
/// was said. An edit whose body the sky does not hold is left, said (a pick
/// changed or the sky's art differs: the edit is kept in the file, not
/// applied to another body). The edited sky must still hold as a whole
/// ([`sky3d::check`]); if it does not, no edit is applied and why is said.
pub fn apply_edits(bodies: Vec<Body>, edits: &[BodyEdit]) -> (Vec<Body>, Vec<String>) {
    let mut said = Vec::new();
    let mut edited = bodies.clone();
    for e in edits {
        let Some(b) = edited.iter_mut().find(|b| BodyKey::of(b) == e.key) else {
            said.push(format!("edit of {} left: the sky holds no such body", e.key.label()));
            continue;
        };
        if let Err(why) = b.edit(&Value::Object(e.fields.clone())) {
            said.push(format!("edit of {} refused: {why}", e.key.label()));
        }
    }
    match sky3d::check(&edited) {
        Ok(()) => (edited, said),
        Err(why) => {
            said.push(format!("edits not applied: {why}"));
            (bodies, said)
        }
    }
}

/// The edits that turn `base` into `now`: for each body of `now` the fields
/// that differ from the body of the same identity in `base`. A body `base`
/// does not hold has no edit (it is not an edit of the pick).
pub fn edits_between(base: &[Body], now: &[Body]) -> Vec<BodyEdit> {
    let mut out = Vec::new();
    for n in now {
        let key = BodyKey::of(n);
        let Some(b) = base.iter().find(|b| BodyKey::of(b) == key) else { continue };
        let (was, is) = (BodyEdit::from_body(b).fields, BodyEdit::from_body(n).fields);
        let mut fields = Map::new();
        for name in DIFFED {
            if was.get(name) != is.get(name) {
                fields.insert(name.to_owned(), is[name].clone());
            }
        }
        if !fields.is_empty() {
            out.push(BodyEdit { key, fields });
        }
    }
    out
}

/// The edits an old snapshot of full bodies means beside a pick: every
/// field of each body, keyed by identity.
pub fn edits_of_snapshot(bodies: &[Body]) -> Vec<BodyEdit> {
    bodies.iter().map(BodyEdit::from_body).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moon(source: &str) -> Body {
        Body { source: Some(source.to_owned()), ..Body::of(BodyKind::Moon) }
    }

    #[test]
    fn an_edit_is_keyed_by_the_part_not_the_place() {
        let mut ring = Body::of(BodyKind::Ring);
        ring.source = Some(r"X\Shaders\Coag_Ring".into());
        let bodies = [ring.clone(), moon(r"x\shaders\coag_moon2")];
        let edit = BodyEdit::new(BodyKey::of(&bodies[1]), serde_json::from_value(json!({"yaw": 70.0})).unwrap());
        // The same body at another place in the list and in another spelling.
        let shuffled = vec![moon("x/shaders/COAG_MOON2"), ring];
        let (out, said) = apply_edits(shuffled, std::slice::from_ref(&edit));
        assert_eq!(out[0].yaw, 70.0, "{said:?}");
        // Another part of the same role is not this body.
        let (out, said) = apply_edits(vec![moon(r"x\shaders\other")], &[edit]);
        assert_eq!(out[0].yaw, 0.0);
        assert!(said[0].contains("left"), "{said:?}");
    }

    #[test]
    fn edits_between_and_apply_edits_are_inverse() {
        let base = vec![Body::of(BodyKind::Ring), moon("m")];
        let mut now = base.clone();
        now[1].yaw = 33.0;
        now[1].colour = [0.1, 0.2, 0.3];
        let edits = edits_between(&base, &now);
        assert_eq!(edits.len(), 1);
        let mut names: Vec<String> = edits[0].fields.keys().cloned().collect();
        names.sort();
        assert_eq!(names, ["colour", "yaw"]);
        assert_eq!(apply_edits(base.clone(), &edits).0, now);
        assert!(edits_between(&base, &base).is_empty(), "no change, no edit");
        assert_eq!(apply_edits(base.clone(), &edits_of_snapshot(&now)).0, now, "an old snapshot is edits of every field");
    }

    #[test]
    fn edits_round_trip_and_bad_ones_are_refused() {
        let e = BodyEdit::new(BodyKey { kind: BodyKind::Planet, source: Some(r"a\b".into()) }, serde_json::from_value(json!({"size": 6.0})).unwrap());
        assert_eq!(BodyEdit::from_json(&e.json()), Ok(e.clone()));
        assert_eq!(edits_from_json(&edits_json(std::slice::from_ref(&e))), Ok(vec![e.clone()]));
        for bad in [
            json!({"kind": "comet", "yaw": 1}),
            json!({"kind": "moon"}),
            json!({"kind": "moon", "glow": 1}),
            json!({"kind": "moon", "size": 99}),
            json!({"kind": "moon", "source": 3, "yaw": 1}),
            json!(3),
        ] {
            assert!(BodyEdit::from_json(&bad).is_err(), "{bad}");
        }
        assert!(edits_from_json(&json!([e.json(), e.json()])).is_err(), "a body twice");
    }

    #[test]
    fn edits_that_break_the_sky_are_not_applied_at_all() {
        let planet = Body::of(BodyKind::Planet);
        let m = moon("m");
        let big = BodyEdit::new(BodyKey::of(&m), serde_json::from_value(json!({"radius_km": 900_000.0})).unwrap());
        let yaw = BodyEdit::new(BodyKey::of(&planet), serde_json::from_value(json!({"yaw": 10.0})).unwrap());
        let (out, said) = apply_edits(vec![planet.clone(), m.clone()], &[yaw, big]);
        assert_eq!(out, vec![planet, m], "the moon over the planet swaps their roles: nothing is applied");
        assert!(said.last().unwrap().contains("not applied"), "{said:?}");
    }
}
