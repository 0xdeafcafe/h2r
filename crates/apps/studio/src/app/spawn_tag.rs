//! Which object the game makes for a tag that is no object itself: a model, or
//! a model's collision. Both builds make one, to try it in the game.

use agent_proto::Kind;
use map::TagId;

use super::tag_doc::TagDoc;
use super::{kinds, tag_api};

/// The groups `sim.spawn` makes objects of that the game lists, with the
/// kind they are listed as.
pub(super) fn object_kind(group: &str) -> Option<Kind> {
    Some(match group {
        "weap" => Kind::Weapon,
        "eqip" => Kind::Equipment,
        "scen" => Kind::Scenery,
        "vehi" => Kind::Vehicle,
        "mach" => Kind::Machine,
        "ctrl" => Kind::Control,
        "bloc" => Kind::Crate,
        "crea" => Kind::Creature,
        _ => return None,
    })
}

/// The groups whose objects stand for a model: an object tag that uses
/// it is spawned, the first of these groups by tag.
const BY_MODEL: [&str; 4] = ["scen", "weap", "vehi", "eqip"];

/// The object tag the game makes for `subject`, and the kind its object
/// is listed as: the tag itself when it is an object tag the game lists,
/// else, for a model or a model's collision and physics, an object tag
/// that uses it. The reason is a sentence when none does.
pub fn spawn_tag(doc: &TagDoc, subject: TagId) -> Result<(TagId, Kind), String> {
    let group = |id: TagId| doc.tag(id).map(|t| kinds::group_id(t.group)).unwrap_or_default();
    let own = group(subject);
    if let Some(kind) = object_kind(&own) {
        return Ok((subject, kind));
    }
    if !["hlmt", "mode", "coll", "phmo"].contains(&own.as_str()) {
        return Err(format!("{own}: the game makes no object of this tag"));
    }
    let uses = tag_api::uses(doc, None, subject);
    let mut found: Vec<(usize, TagId, Kind)> = uses
        .tags
        .iter()
        .filter_map(|u| {
            let g = group(u.tag);
            let rank = BY_MODEL.iter().position(|b| *b == g)?;
            Some((rank, u.tag, object_kind(&g)?))
        })
        .collect();
    found.sort_by_key(|(rank, tag, _)| (*rank, tag.0));
    found
        .first()
        .map(|&(_, tag, kind)| (tag, kind))
        .ok_or_else(|| format!("{own}: no scenery, weapon, vehicle or equipment tag uses it"))
}
