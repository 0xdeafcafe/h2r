//! `env.set {clusters}` (docs/apps/studio/cluster-light.md, "Socket
//! calls"): cluster light's edits as one socket call, the same functions the
//! section calls (`app::environment::clusters`). `env.get`'s `clusters`
//! is `Clusters::observe`. Edits go to the game at its next frame, so the
//! answer's `pending` lists what has not landed yet.
use agent_proto::RpcError;
use agent_proto_render::RenderClusterOverride;
use serde_json::{Value, json};
use studio_proto::code;

use super::super::{Reply, err};
use crate::App;
use crate::app::environment::clusters::Target;

/// `clusters`' fields, applied in this order: `at`, then `load`,
/// `reapply` or `clear: "all"`, then `set` or `clear` of one cluster, then
/// `save`.
#[derive(Debug, Default, PartialEq)]
struct Edit {
    at: Option<Target>,
    whole: Option<Whole>,
    /// One cluster's new override; `None` clears it.
    one: Option<(u32, Option<RenderClusterOverride>)>,
    save: bool,
}

/// A change of every override at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Whole {
    Load,
    Reapply,
    ClearAll,
}

const FIELDS: [&str; 6] = ["at", "set", "clear", "load", "reapply", "save"];

fn invalid(why: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, why)
}

fn refused(why: impl Into<String>) -> RpcError {
    err(code::REFUSED, why)
}

fn flag(o: &serde_json::Map<String, Value>, k: &str) -> Result<bool, RpcError> {
    match o.get(k) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(v) => Err(invalid(format!("clusters.{k} is true or false, not {v}"))),
    }
}

fn index(v: &Value, what: &str) -> Result<u32, RpcError> {
    v.as_u64()
        .and_then(|i| u32::try_from(i).ok())
        .ok_or_else(|| invalid(format!("{what} is a cluster index, not {v}")))
}

/// The edit `v` names, checked whole before anything changes.
fn parse(v: &Value) -> Result<Edit, RpcError> {
    let o = v.as_object().ok_or_else(|| invalid("clusters is an object"))?;
    if let Some(k) = o.keys().find(|k| !FIELDS.contains(&k.as_str())) {
        return Err(invalid(format!("clusters takes {}, not {k:?}", FIELDS.join(", "))));
    }
    let at = match o.get("at") {
        None | Some(Value::Null) => None,
        Some(Value::String(w)) if w == "camera" => Some(Target::Camera),
        Some(v) if v.is_u64() => Some(Target::Index(index(v, "clusters.at")?)),
        Some(v) => return Err(invalid(format!("clusters.at is \"camera\" or a cluster index, not {v}"))),
    };
    let mut wholes = Vec::new();
    if flag(o, "load")? {
        wholes.push(Whole::Load);
    }
    if flag(o, "reapply")? {
        wholes.push(Whole::Reapply);
    }
    let mut one = None;
    match o.get("clear") {
        None | Some(Value::Null) => {}
        Some(Value::String(w)) if w == "all" => wholes.push(Whole::ClearAll),
        Some(v) if v.is_u64() => one = Some((index(v, "clusters.clear")?, None)),
        Some(v) => return Err(invalid(format!("clusters.clear is a cluster index or \"all\", not {v}"))),
    }
    if let Some(s) = o.get("set").filter(|s| !s.is_null()) {
        if one.is_some() {
            return Err(invalid("clusters takes set or clear of one cluster, not both"));
        }
        let so = s.as_object().ok_or_else(|| invalid("clusters.set is {index, override}"))?;
        if so.len() != 2 || !so.contains_key("override") {
            return Err(invalid("clusters.set is {index, override}"));
        }
        let i = index(so.get("index").unwrap_or(&Value::Null), "clusters.set.index")?;
        let edit: RenderClusterOverride = serde_json::from_value(so["override"].clone())
            .map_err(|e| invalid(format!("clusters.set.override: {e}")))?;
        one = Some((i, Some(edit)));
    }
    if wholes.len() > 1 {
        return Err(invalid("clusters takes one of load, reapply and clear \"all\""));
    }
    if !wholes.is_empty() && one.is_some() {
        return Err(invalid("a whole-file change (load, reapply, clear \"all\") takes no one-cluster edit"));
    }
    let save = flag(o, "save")?;
    if save && !wholes.is_empty() {
        return Err(invalid("Wait for load, reapply or clear all to finish, then save the confirmed file"));
    }
    Ok(Edit { at, whole: wholes.first().copied(), one, save })
}

/// `env.set {clusters: {...}}`.
pub(super) fn set(app: &mut App, v: &Value) -> Reply {
    let e = parse(v)?;
    let root = app.data_root();
    let c = &mut app.pairing.environment.clusters;
    if let Some(t) = e.at {
        c.aim(t);
    }
    let said = match e.whole {
        Some(Whole::Load) => Some(format!("Loading {} saved cluster edits", c.load(&root).map_err(refused)?)),
        Some(Whole::Reapply) => Some(format!("Reapplying {} saved cluster edits", c.reapply().map_err(refused)?)),
        Some(Whole::ClearAll) => {
            c.clear_all().map_err(refused)?;
            Some("Clearing every cluster edit".to_owned())
        }
        None => None,
    };
    if let Some((i, edit)) = e.one {
        c.put(i, edit).map_err(refused)?;
    }
    let saved_to = if e.save { Some(c.save(&root).map_err(refused)?.display().to_string()) } else { None };
    if said.is_some() {
        c.said.clone_from(&said);
    }
    Ok(json!({"clusters": c.observe(), "said": said, "saved_to": saved_to}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edit_is_checked_whole() {
        let e = parse(&json!({"at": "camera", "set": {"index": 3, "override": {"bounce": 2.0}}, "save": true})).unwrap();
        let bounce = RenderClusterOverride { bounce: Some(2.0), ..Default::default() };
        assert_eq!(e, Edit { at: Some(Target::Camera), whole: None, one: Some((3, Some(bounce))), save: true });
        assert_eq!(parse(&json!({"at": 7})).unwrap().at, Some(Target::Index(7)));
        assert_eq!(parse(&json!({"clear": "all"})).unwrap().whole, Some(Whole::ClearAll));
        assert_eq!(parse(&json!({"clear": 4})).unwrap().one, Some((4, None)));
        for bad in [
            json!({"at": "here"}),
            json!({"clear":"all","save":true}),
            json!({"load":true,"save":true}),
            json!({"clear": "some"}),
            json!({"load": true, "reapply": true}),
            json!({"load": true, "set": {"index": 1, "override": {"bounce": 1.0}}}),
            json!({"clear": 1, "set": {"index": 1, "override": {"bounce": 1.0}}}),
            json!({"set": {"index": 1, "override": {"hemisphere": 1}}}),
            json!({"bogus": 1}),
            json!({"at": -1}),
            json!({"save": "yes"}),
            json!({"set": {"index": 1}}),
        ] {
            assert!(parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn with_no_game_an_edit_is_refused_and_nothing_changes() {
        let mut c = crate::app::environment::clusters::Clusters::default();
        assert!(c.put(1, Some(RenderClusterOverride { bounce: Some(1.0), ..Default::default() })).is_err());
        assert!(c.clear_all().is_err());
        assert!(c.reapply().is_err());
        assert!(c.pending.is_empty());
    }
}
