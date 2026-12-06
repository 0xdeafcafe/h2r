//! Placements, cutscenes and live objects as graph nodes
//! (docs/apps/studio/frame.md, "The test"): `place:<map>/<list>/<index>`
//! for one element of the open level's object lists, `cine:<map>/<name>`
//! for one of its cutscenes and `game:object/<handle>` for an object the
//! paired game has now.
//!
//! The placements and cutscenes are read from the open map (the scenario's
//! palettes and object names, the Cinematics tool's rows); the live objects
//! from the sample the paired game's stream shows (`pairing.shown`, the one
//! `mirror.objects` reads), never from game memory. What the stream does not
//! carry (an AI state) is named as missing, not guessed.
use std::collections::{BTreeMap, BTreeSet};

use agent_proto::live::Object;
use agent_proto::sim::objects::handle;
use guest_layout::ObjectType;
use live_mirror::Sample;
use scenario_edit::layout::BLOCKS;
use scenario_edit::{BlockKind, Scenario};
use serde_json::{Value, json};
use ::tags::repo::TagKey;

use super::App;
use super::cinematics::Row;
use super::graph::Address;

/// One element of an object list of the open level.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub map: String,
    /// The list as a word: `weapons`, `scenery`.
    pub list: String,
    pub kind: BlockKind,
    pub index: usize,
    /// The object type the list places (what a live object's `kind` is).
    pub object_type: i16,
    /// The tag its palette entry names, when the map's tag names say.
    pub tag: Option<TagKey>,
    /// The scenario object names that name it.
    pub names: Vec<String>,
}

impl Place {
    pub fn rest(&self) -> String {
        format!("{}/{}/{}", self.map, self.list, self.index)
    }

    pub fn address(&self) -> Address {
        Address::Other {
            kind: "place".into(),
            rest: self.rest(),
        }
    }
}

/// A list's label as the word in an address.
pub fn slug(label: &str) -> String {
    label.to_lowercase().replace(' ', "_")
}

/// The level shown as Here: the one the chain says, else the open map's.
pub fn here_map(app: &App) -> Option<String> {
    app.loaded_map()
        .or_else(|| app.session.map_name())
        .map(str::to_owned)
}

fn tag_key(s: &Scenario, kind: BlockKind, index: usize) -> Option<TagKey> {
    let r = s.object_tag(kind, index)?;
    if r.is_none() {
        return None;
    }
    let info = s.tags.get(&r.id)?;
    Some(TagKey::new(info.group, info.name.as_deref()?))
}

fn place_of(
    map: &str,
    s: &Scenario,
    kind: BlockKind,
    label: &str,
    object_type: i16,
    index: usize,
) -> Place {
    Place {
        map: map.to_owned(),
        list: slug(label),
        kind,
        index,
        object_type,
        tag: tag_key(s, kind, index),
        names: s
            .names_of(kind, index)
            .into_iter()
            .filter_map(|n| s.names.name(n).map(str::to_owned))
            .collect(),
    }
}

/// Every placement of the open level, list by list.
pub fn places(map: &str, s: &Scenario) -> Vec<Place> {
    let mut out = Vec::new();
    for def in BLOCKS.iter() {
        let Some(ty) = def.object_type else { continue };
        for index in 0..s.block(def.kind).len() {
            out.push(place_of(map, s, def.kind, def.label, ty, index));
        }
    }
    out
}

/// The three parts of the text after `place:`.
pub fn parse_rest(rest: &str) -> Result<(&str, &str, usize), String> {
    let mut it = rest.splitn(3, '/');
    let (Some(map), Some(list), Some(index)) = (it.next(), it.next(), it.next()) else {
        return Err(format!("place:{rest}: wants <map>/<list>/<index>"));
    };
    let index = index
        .parse()
        .map_err(|_| format!("place:{rest}: {index:?} is not an index"))?;
    Ok((map, list, index))
}

/// The placement `place:<rest>` names: `Ok(None)` when it is well formed and
/// the open level has no such element (another level, no map open, a list
/// that is not there, an index past its end).
pub fn find(app: &App, rest: &str) -> Result<Option<Place>, String> {
    let (map, list, index) = parse_rest(rest)?;
    let (Some(here), Some(s)) = (here_map(app), app.session.scenario()) else {
        return Ok(None);
    };
    if here != map {
        return Ok(None);
    }
    let Some((def, ty)) = BLOCKS
        .iter()
        .find_map(|b| b.object_type.map(|t| (b, t)).filter(|_| slug(b.label) == list))
    else {
        return Ok(None);
    };
    if index >= s.block(def.kind).len() {
        return Ok(None);
    }
    Ok(Some(place_of(map, s, def.kind, def.label, ty, index)))
}

/// A cutscene of the open level: `cine:<map>/<name>`.
pub fn find_cine(app: &mut App, rest: &str) -> Option<Row> {
    let (map, name) = rest.split_once('/')?;
    if here_map(app).as_deref() != Some(map) {
        return None;
    }
    app.sync_cinematics();
    let Some(Ok(rows)) = app.cinematics.rows.as_ref() else {
        return None;
    };
    rows.iter().find(|r| r.name.eq_ignore_ascii_case(name)).cloned()
}

pub fn cine_address(map: &str, name: &str) -> Address {
    Address::Other {
        kind: "cine".into(),
        rest: format!("{map}/{name}"),
    }
}

/// The handle text of an object, as `mirror.objects` writes it.
pub fn hid(id: u32) -> String {
    match json!(handle(id)) {
        Value::String(s) => s,
        v => v.to_string(),
    }
}

pub fn game_address(id: u32) -> Address {
    Address::Other {
        kind: "game".into(),
        rest: format!("object/{}", hid(id)),
    }
}

/// The sample the viewport shows: the paired game's objects as of now.
pub fn shown(app: &App) -> Option<&Sample> {
    app.pairing.shown.as_ref()
}

/// The live object `game:<rest>` names.
pub fn find_object<'a>(app: &'a App, rest: &str) -> Option<&'a Object> {
    let h = rest.strip_prefix("object/")?;
    shown(app)?.objects.iter().find(|o| hid(o.id) == h)
}

/// Whether the node of an address of a kind the Index does not hold is
/// there: `None` for a kind that is held nowhere yet.
pub fn exists(app: &mut App, a: &Address) -> Option<bool> {
    match a {
        Address::Other { kind, rest } => match kind.as_str() {
            "place" => Some(matches!(find(app, rest), Ok(Some(_)))),
            "cine" => Some(find_cine(app, rest).is_some()),
            "game" => Some(match super::inspect::place_of(rest) {
                super::inspect::Place::Other => find_object(app, rest).is_some(),
                // A face is of the level and a pixel of the game's last frame.
                _ => true,
            }),
            "brush" => Some(super::blockout_bench::parse(rest).is_some_and(|(m, id)| app.blockout.has(m, id))),
            "plan" => Some(app.blockout.map() == Some(rest)),
            _ => None,
        },
        _ => None,
    }
}

/// The game's tag handles of a tag, by the open map's tag names.
fn tag_handles(s: &Scenario, key: &TagKey) -> BTreeSet<u32> {
    s.tags
        .iter()
        .filter(|(_, i)| i.group == key.group && i.name.as_deref() == Some(key.path.as_str()))
        .map(|(id, _)| id.0)
        .collect()
}

/// The tags of the open map by game handle.
fn tag_names(s: &Scenario) -> BTreeMap<u32, TagKey> {
    s.tags
        .iter()
        .filter_map(|(id, i)| Some((id.0, TagKey::new(i.group, i.name.as_deref()?))))
        .collect()
}

/// The live objects of a placement.
pub fn objects_of_place<'a>(sample: &'a Sample, p: &Place) -> Vec<&'a Object> {
    let slot = u16::try_from(p.index).ok();
    sample
        .objects
        .iter()
        .filter(|o| o.placement.is_some() && o.placement == slot && i16::from(o.kind) == p.object_type)
        .collect()
}

/// The live objects made from a tag.
pub fn objects_of_tag<'a>(app: &App, sample: &'a Sample, key: &TagKey) -> Vec<&'a Object> {
    let Some(s) = app.session.scenario() else {
        return Vec::new();
    };
    let ids = tag_handles(s, key);
    sample
        .objects
        .iter()
        .filter(|o| o.tag.is_some_and(|t| ids.contains(&t)))
        .collect()
}

/// A live object as the Live lens shows it: where it is and how it moves,
/// its health, who holds it and the tag and placement it came from. The
/// stream carries no AI state: `ai` is null and `missing` says so.
pub fn object_json(app: &App, sample: &Sample, o: &Object) -> Value {
    let names = app.session.scenario().map(tag_names).unwrap_or_default();
    let speed = o.velocity.iter().map(|v| v * v).sum::<f32>().sqrt();
    let held_by: Vec<Value> = sample
        .players
        .iter()
        .filter(|p| p.held == Some(o.id))
        .map(|p| json!({"player": p.index, "name": p.name}))
        .collect();
    json!({
        "address": game_address(o.id).to_string(),
        "id": hid(o.id),
        "kind": ObjectType::from_u8(o.kind).map(ObjectType::group),
        "tag": o.tag.and_then(|t| names.get(&t)).map(|k| Address::tag(k).to_string()),
        "tag_handle": o.tag.map(hid),
        "placement": o.placement,
        "position": o.position,
        "forward": o.forward,
        "up": o.up,
        "velocity": o.velocity,
        "speed": speed,
        "health": {"body": o.body, "shield": o.shield},
        "parent": o.parent.map(hid),
        "held_by": held_by,
        "flags": o.flags,
        "ai": Value::Null,
        "missing": ["ai"],
    })
}

/// The cutscenes whose calls name one of `names` (an object name of the
/// level): their name and the indices of the calls.
pub fn naming(app: &mut App, names: &[String]) -> Vec<(String, Vec<usize>)> {
    if names.is_empty() || app.session.scenario().is_none() {
        return Vec::new();
    }
    app.sync_cinematics();
    let Some(Ok(rows)) = app.cinematics.rows.as_ref() else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|r| {
            let hit = lit(r, names);
            (!hit.is_empty()).then(|| (r.name.clone(), hit))
        })
        .collect()
}

/// The calls of a cutscene that name one of `names`, by index.
pub fn lit(row: &Row, names: &[String]) -> Vec<usize> {
    row.timeline
        .events
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            e.args.iter().any(|a| {
                let a = a.trim_matches('"');
                names.iter().any(|n| n.eq_ignore_ascii_case(a))
            })
        })
        .map(|(i, _)| i)
        .collect()
}

/// The placements of the open level that a cutscene's calls name.
pub fn placements_named(app: &App, row: &Row) -> Vec<Place> {
    let (Some(map), Some(s)) = (here_map(app), app.session.scenario()) else {
        return Vec::new();
    };
    places(&map, s)
        .into_iter()
        .filter(|p| !p.names.is_empty() && !lit(row, &p.names).is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_is_a_word_and_an_address_has_three_parts() {
        assert_eq!(slug("Weapons"), "weapons");
        assert_eq!(slug("Light Volumes"), "light_volumes");
        assert_eq!(parse_rest("lockout/crates/7"), Ok(("lockout", "crates", 7)));
        assert!(parse_rest("lockout/crates").is_err());
        assert!(parse_rest("lockout/crates/x").is_err());
    }
}
