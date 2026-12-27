//! The `fog` item (docs/tools/scenario-edit/fog-document.md): the air and the
//! mist a fog document ([`content::fog_doc`]) gives a whole level, as the
//! game's own fogs.
//!
//! ```text
//!  [air]  ─► the two fogs of the level's `sky ` tags
//!  [mist] ─► a `fog ` tag ◄── the scenario's list of planar fogs
//!                                  ▲
//!            each BSP: a fog plane ┘ ◄── every cluster in it or under it
//! ```
//!
//! The air goes in each sky that has a fog, and in every one when none has.
//! A cluster that has a planar fog of its own keeps it: a cluster takes one.
//! Built over a map that has the mist already, the new one takes its place.
//! A map takes one fog document.
use content::fog_doc::{AirFog, FogDoc, LevelAir, LevelMist, MIST_TAG, SUFFIX};
use map::build::{Block, Fixup, FixupKind};
use map::{FourCC, TagId};
use tags::repo::TagKey;

use crate::build::{Cx, Failure};
use crate::builders::Job;
use crate::edits::parse_key;
use crate::level_item::{elements, put_array};
use crate::structures::{FOG_PLANES, Structure, structures};

const FOG: FourCC = FourCC(*b"fog ");
const DRIFT: FourCC = FourCC(*b"fpch");
/// `scnr`: its skies.
const SKIES: (u32, u32) = (8, 8);
/// `sky `: its two fogs, and how long one is.
const SKY_FOGS: [u32; 2] = [0x48, 0x50];
const SKY_FOG: usize = 0x18;
/// `scnr`: the planar fogs its BSPs' planes name by place, and an entry's
/// tag in it.
const PALETTE: (u32, u32) = (0x348, 0x10);
const ENTRY_TAG: u32 = 4;
/// `sbsp`: a fog plane: which fog, and the plane it ends at.
const PLANE: usize = 0x18;
/// `sbsp`: the clusters, and in each its box's bottom and top, the planar
/// fog it lies in, and the one seen from it.
const CLUSTERS: usize = 0x9c;
const CLUSTER: usize = 0xb0;
const BOTTOM: usize = 0x64;
const TOP: usize = 0x68;
const LIES_IN: usize = 0x70;
/// A cluster in no planar fog, and one a fog's plane goes through.
const NONE: u8 = 0xff;
const THROUGH: u8 = 0x80;
/// A cluster names a plane in seven bits, one of whose values is [`NONE`].
const MOST_PLANES: usize = 0x7f;
/// `fpch`: the least and the greatest speed of its wind.
const WIND: usize = 0x2c;

fn read(job: &Job<'_>) -> Result<FogDoc, Failure> {
    if job.item.tag.is_some() {
        return Err("a fog item names no tag: drop `tag`".into());
    }
    if let Some(source) = job.item.source.as_deref()
        && !source.ends_with(SUFFIX)
    {
        return Err(Failure::from(format!(
            "a fog item's source is a `*{SUFFIX}` document, not {source:?}"
        )));
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    let doc = FogDoc::parse(text)?;
    parse_key(&doc.scenario)?;
    if let Some(sheets) = doc.fog.mist.as_ref().and_then(|m| m.sheets.as_ref()) {
        parse_key(&sheets.like)?;
    }
    if !job.item.maps.takes(&doc.map) {
        return Err(Failure::from(format!(
            "the fog is for {}, which the item's maps do not take",
            doc.map
        )));
    }
    Ok(doc)
}

/// Whether the document reads, with no map to build it on.
pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Give the map the document's air and mist.
pub fn apply(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    let doc = read(job)?;
    let key = parse_key(&doc.scenario)?;
    let Some(id) = cx.find(&key) else {
        return Err(cx
            .refuse(format!("the fog is for {key}, which the map does not have"))
            .into());
    };
    if let Some(by) = cx.state.fogs.get(&key).cloned() {
        return Err(cx
            .refuse(format!(
                "package {by:?} already has fog for {key}: a map takes one fog document"
            ))
            .into());
    }
    if let Some(air) = &doc.fog.air {
        let scenario = cx.read_owned_block(id)?;
        fill(cx, &scenario, air)?;
    }
    if let Some(mist) = &doc.fog.mist {
        lay(cx, id, &key, mist, &doc.map)?;
    }
    let package = cx.package.to_owned();
    cx.state.fogs.insert(key, package);
    Ok(())
}

/// Whether a tag has an array at `at`.
fn has(tag: &Block, at: u32) -> bool {
    tag.fixups.iter().any(|f| f.offset == at)
        || tag
            .bytes
            .get(at as usize..at as usize + 4)
            .is_some_and(|n| n != [0; 4])
}

/// Make `air` the fogs of the scenario's skies.
fn fill(cx: &mut Cx<'_>, scenario: &Block, air: &LevelAir) -> Result<(), Failure> {
    let mut skies: Vec<(TagId, Block)> = Vec::new();
    for (bytes, fixups) in elements(scenario, SKIES.0, SKIES.1)? {
        let own = fixups.iter().find_map(|f| match f.kind {
            FixupKind::TagRef(id) if f.offset == 0 => Some(id),
            FixupKind::TagId(id) if f.offset == 4 => Some(id),
            _ => None,
        });
        let word = u32::from_le_bytes(bytes[4..8].try_into().expect("four bytes"));
        let id = own.unwrap_or(TagId(word));
        let is_sky = cx.set.tag(id).is_some_and(|t| t.group.0 == *b"sky ");
        if is_sky && skies.iter().all(|(s, _)| *s != id) {
            skies.push((id, cx.read_owned_block(id)?));
        }
    }
    if skies.is_empty() {
        return Err(cx.refuse("the map has no sky to give its air to").into());
    }
    if skies
        .iter()
        .any(|(_, sky)| SKY_FOGS.iter().any(|at| has(sky, *at)))
    {
        skies.retain(|(_, sky)| SKY_FOGS.iter().any(|at| has(sky, *at)));
    }
    for (id, mut sky) in skies {
        cx.touch(id)?;
        cx.keep_base(id, &sky);
        for (at, fog) in SKY_FOGS.into_iter().zip([&air.near, &air.beyond]) {
            let bytes = fog.as_ref().map(sky_fog).unwrap_or_default();
            put_array(&mut sky, at, bytes.len() / SKY_FOG, bytes, Vec::new());
        }
        let name = cx.set.slots[id.index()]
            .name
            .clone()
            .ok_or("a sky of the map has no name")?;
        let key = Cx::key(FourCC(*b"sky "), &name);
        cx.write_block(id, &key, sky)?;
    }
    Ok(())
}

fn sky_fog(fog: &AirFog) -> Vec<u8> {
    let [r, g, b] = fog.colour;
    let numbers = [r, g, b, fog.thickest, fog.starts, fog.full];
    numbers.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// Lay `mist` over the map.
fn lay(
    cx: &mut Cx<'_>,
    id: TagId,
    key: &TagKey,
    mist: &LevelMist,
    map: &str,
) -> Result<(), Failure> {
    let folder = key.path.rsplit_once('\\').map_or("", |(folder, _)| folder);
    let drift = match &mist.sheets {
        Some(sheets) => {
            let like = parse_key(&sheets.like)?;
            let Some(like_id) = cx.find(&like) else {
                return Err(cx
                    .refuse(format!(
                        "the mist's sheets are like {like}, which the map does not have"
                    ))
                    .into());
            };
            let mut tag = Block {
                share: None,
                ..cx.read_owned_block(like_id)?
            };
            if like.group != DRIFT || tag.bytes.len() < WIND + 8 {
                return Err(cx
                    .refuse(format!("the mist's sheets: {like} is no drifting fog"))
                    .into());
            }
            tag.put_f32(WIND, sheets.speed)
                .put_f32(WIND + 4, sheets.speed);
            Some(put_tag(cx, DRIFT, folder, tag)?)
        }
        None => None,
    };
    let fog = put_tag(cx, FOG, folder, fog(mist, drift))?;

    cx.touch(id)?;
    let mut scenario = cx.read_owned_block(id)?;
    cx.keep_base(id, &scenario);
    let (place, added) = listed(&mut scenario, fog)?;
    let mut covered = false;
    for (i, mut level) in structures(cx, &scenario)?.into_iter().enumerate() {
        let lain = lie(cx, &mut level, place, mist.height);
        covered |= lain.map_err(|e| format!("structure {i}: {e}"))?;
    }
    if added {
        cx.write_block(id, key, scenario)?;
    }
    if !covered {
        let why = format!(
            "package {:?}: the mist is lower than all of {map}, so none of it is seen",
            cx.package
        );
        cx.note_skipped(why);
    }
    Ok(())
}

/// `block` as the tag of `group` this item adds beside the scenario, in the
/// place of the one an earlier build added.
fn put_tag(cx: &mut Cx<'_>, group: FourCC, folder: &str, block: Block) -> Result<TagId, Failure> {
    let key = Cx::key(group, &format!("{folder}\\{MIST_TAG}"));
    match cx.find(&key) {
        Some(id) => {
            cx.touch(id)?;
            cx.write_block(id, &key, block)?;
            Ok(id)
        }
        None => Ok(cx.add_tag(&key, block)?),
    }
}

/// The game's tag for `mist`, with the sheets `drift` has the wind of.
fn fog(mist: &LevelMist, drift: Option<TagId>) -> Block {
    /// Only what is under the plane is drawn with it, as the game's own.
    const FLAGS: u16 = 1;
    let mut out = Block::zeroed(0x60);
    out.put_u16(0, FLAGS)
        // No material of its own.
        .put_u16(8, 0xffff)
        .put_f32(0xc, mist.thickest)
        .put_f32(0x10, mist.sight)
        .put_f32(0x14, mist.deep)
        .put_f32(0x48, 1.0)
        .put_f32(0x4c, 1.0);
    put_colour(&mut out, 0x24, mist.colour);
    for (at, group) in [
        (0x38, b"lsnd"),
        (0x40, b"snde"),
        (0x50, b"snd!"),
        (0x58, b"snd!"),
    ] {
        out.put_u32(at, u32::from_be_bytes(*group))
            .put_u32(at + 4, u32::MAX);
    }
    if let (Some(sheets), Some(drift)) = (&mist.sheets, drift) {
        let mut patchy = Block::zeroed(0x34);
        put_colour(&mut patchy, 0, mist.colour);
        patchy
            .put_f32(0x1c, sheets.amount)
            .put_f32(0x24, sheets.far)
            .tag_ref(0x2c, drift);
        out.block(0x30, 1, patchy);
    }
    out
}

fn put_colour(block: &mut Block, at: usize, colour: [f32; 3]) {
    for (i, v) in colour.into_iter().enumerate() {
        block.put_f32(at + 4 * i, v);
    }
}

/// Where `fog` is in the scenario's list, and whether it was put there.
fn listed(scenario: &mut Block, fog: TagId) -> Result<(u16, bool), String> {
    let (at, stride) = PALETTE;
    let list = elements(scenario, at, stride)?;
    let names = |(bytes, fixups): &(Vec<u8>, Vec<Fixup>)| {
        fixups
            .iter()
            .any(|f| f.offset == ENTRY_TAG && matches!(f.kind, FixupKind::TagRef(id) if id == fog))
            || bytes[ENTRY_TAG as usize + 4..][..4] == fog.0.to_le_bytes()
    };
    if let Some(i) = list.iter().position(names) {
        return Ok((i as u16, false));
    }
    let place = list.len();
    let mut entry = Block::zeroed(stride as usize);
    entry
        .string_id(0, MIST_TAG)
        .tag_ref(ENTRY_TAG, fog)
        .put_u16(0xc, 0xffff);
    let mut bytes = Vec::with_capacity((place + 1) * stride as usize);
    let mut fixups = Vec::new();
    for (i, (row, own)) in list
        .into_iter()
        .chain([(entry.bytes, entry.fixups)])
        .enumerate()
    {
        bytes.extend(row);
        fixups.extend(own.into_iter().map(|f| Fixup {
            offset: f.offset + i as u32 * stride,
            kind: f.kind,
        }));
    }
    put_array(scenario, at, place + 1, bytes, fixups);
    Ok((place as u16, true))
}

/// Lay the scenario's fog `place` in a BSP up to `height`. Whether any of it
/// is that low.
fn lie(cx: &mut Cx<'_>, level: &mut Structure, place: u16, height: f32) -> Result<bool, String> {
    let said = |e: tags::Error| e.to_string();
    let view = level.view();
    let root = view.at(0, CLUSTERS + 8).map_err(said)?;
    let planes: Vec<Vec<u8>> = view
        .block(root, FOG_PLANES, PLANE)
        .map_err(said)?
        .iter()
        .map(|p| p.to_vec())
        .collect();
    let float =
        |b: &[u8], at: usize| f32::from_le_bytes(b[at..at + 4].try_into().expect("four bytes"));
    let clusters: Vec<([f32; 2], [u8; 2])> = view
        .block(root, CLUSTERS, CLUSTER)
        .map_err(said)?
        .iter()
        .map(|c| {
            (
                [float(c, BOTTOM), float(c, TOP)],
                [c[LIES_IN], c[LIES_IN + 1]],
            )
        })
        .collect();
    let was = planes.iter().position(|p| p[..2] == place.to_le_bytes());
    let n = was.unwrap_or(planes.len());
    if n >= MOST_PLANES {
        return Err(format!("it has {n} planar fogs, the most the game takes"));
    }
    let ours = |named: u8| named == NONE || (was.is_some() && named & !THROUGH == n as u8);
    let covered = clusters
        .iter()
        .any(|(z, [own, _])| ours(*own) && z[0] <= height);
    if !covered && was.is_none() {
        return Ok(false);
    }
    for (i, ([bottom, top], [own, seen])) in clusters.into_iter().enumerate() {
        let lies_in = match own {
            own if !ours(own) => own,
            _ if bottom > height => NONE,
            _ if top < height => n as u8,
            _ => THROUGH | n as u8,
        };
        let seen = if seen == NONE { n as u8 } else { seen };
        level.patch(cx, CLUSTERS, i * CLUSTER + LIES_IN, &[lies_in, seen])?;
    }
    let mut plane = Block::zeroed(PLANE);
    plane
        .put_u16(0, place)
        .put_f32(0xc, 1.0)
        .put_f32(0x10, height);
    let mut planes = planes;
    match was {
        Some(i) => planes[i] = plane.bytes,
        None => planes.push(plane.bytes),
    }
    level.put_array(
        cx,
        FOG_PLANES,
        planes.len() as u32,
        Block::new(planes.concat()),
    )?;
    Ok(covered)
}

#[cfg(test)]
#[path = "fog_item_tests.rs"]
mod tests;
