//! What a trial needs of the level's tags, in both builds: the seats of a
//! vehicle, the weapon that shows a shot, and the object the game makes.

use agent_proto::Kind as Made;
use map::TagId;

use crate::app::tag_api;
use crate::app::tag_doc::TagDoc;

/// The labels of a vehicle's seats, the driver's first as the tag has them.
pub fn seats(doc: &TagDoc, tag: TagId) -> Vec<String> {
    let Ok(read) = tag_api::read_tag(doc, tag) else { return Vec::new() };
    let fields = &read["fields"];
    let rows = fields["seats"].as_array().or_else(|| fields["unit"]["seats"].as_array());
    rows.into_iter().flatten().filter_map(|s| s["label"].as_str()).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// The tags `tag` names, of the groups in `of`.
pub(super) fn names(doc: &TagDoc, tag: TagId, of: &[&[u8; 4]]) -> Vec<TagId> {
    let links = doc.tag_refs(tag, None).links;
    links.iter().map(|l| l.tag).filter(|id| doc.tag(*id).is_some_and(|t| of.contains(&&t.group.0))).collect()
}

/// The weapon that shows `tag` when it is fired: itself, the first that
/// fires the projectile, or the first the effect comes from.
pub fn fired_by(doc: &TagDoc, tag: TagId) -> Result<TagId, String> {
    let entry = doc.tag(tag).ok_or("The open level does not have it")?;
    if &entry.group.0 == b"weap" {
        return Ok(tag);
    }
    let group = entry.group.0;
    let weapons: Vec<TagId> = doc.tags().iter().filter(|t| &t.group.0 == b"weap").map(|t| t.id).collect();
    if let Some(w) = weapons.iter().find(|w| names(doc, **w, &[&group]).contains(&tag)) {
        return Ok(*w);
    }
    let by_shot = |w: &&TagId| names(doc, **w, &[b"proj"]).into_iter().any(|p| names(doc, p, &[&group]).contains(&tag));
    if &group == b"effe"
        && let Some(w) = weapons.iter().find(by_shot)
    {
        return Ok(*w);
    }
    Err("No weapon of this level fires it".into())
}

/// The object tag that is made, and the kind the game lists it as.
pub(super) fn made_of(doc: &TagDoc, tag: TagId) -> Result<(TagId, Made), String> {
    if doc.tag(tag).is_some_and(|t| &t.group.0 == b"bipd") {
        return Ok((tag, Made::Actor));
    }
    crate::app::spawn_tag::spawn_tag(doc, tag)
}
