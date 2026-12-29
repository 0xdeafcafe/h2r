//! The weather of a sky document in a map (docs/apps/studio/weather.md), twice:
//! the document itself in a tag of our own (`level_weather::carried`), and
//! Halo 2's own weather, which Retail and an original Xbox draw. An export for
//! the original Xbox says from the first what stays behind, and leaves it out
//! (`crate::xbox`).
//!
//! ```text
//!  sky document ─► level_weather::carried ─► our `wthr`, whole
//!        │
//!        └───────► level_weather::falling ─► the disc's `weat`, scaled
//!                                                  ▲
//!  each BSP:  weather palette ── one entry more ───┘
//!             clusters under the open sky ── name it
//!             weather polyhedra ◄── level_weather::Level::dry
//! ```
//!
//! A level that has weather of its own keeps where it falls and where it is
//! dry; the document's dry places are added. A document with no weather leaves
//! the level as it is.

use std::io::{Read, Seek};

use level_weather::fall::{PARTICLES, PLATES};
use level_weather::outside::{Cluster, Face};
use level_weather::{Carried, Falling, Legacy, MOST, Place, carried, goes, now as falling};
use map::build::{Block, FixupKind, TagSet};
use map::{FourCC, Map, TagId};
use sky_edit::Sky;
use sky_edit::air::Volume;
use tag_repo_build::build::add_closure;
use tags::collision::Bsp;
use tags::geometry::TagView;
use tags::repo::{Body, LooseTag, Node, TagKey, TagSource, Value};
use tags::structure::{InstancedGeometryDefinition, InstancedGeometryInstance, instance_definitions};

use crate::assets::Assets;
use crate::build::Cx;
use crate::onto::BuiltMap;
use crate::structures::{self, Structure, structures};
use crate::take::{Added, Brought, Why};

/// The end of the name of a `skybox` item's document that gives a map its
/// weather and nothing else: a map made here has its sky already.
pub(crate) const ONLY: &str = ".weather.json";

const WEAT: FourCC = FourCC(*b"weat");
/// `sbsp`: its collision, and one of it.
const COLLISION: usize = 0x14;
/// `sbsp`: the weather palette, the weather polyhedra and the clusters.
const PALETTE: usize = structures::WEATHER[0];
const POLYHEDRA: usize = structures::WEATHER[1];
const ENTRY: usize = 0x88;
const POLYHEDRON: usize = 0x18;
const PLANES: u32 = 0x10;
const PLANE: usize = 0x10;
const CLUSTERS: usize = 0x9c;
const CLUSTER: usize = 0xb0;
/// A cluster's box, its sky and its weather.
const BOUNDS: usize = 0x54;
const SKY: usize = 0x6c;
const WEATHER: usize = 0x76;
/// Of a palette entry: its weather, and its wind, which none has.
const SYSTEM: u32 = 0x20;
const WIND: usize = 0x4c;
/// The weather systems the game draws at once.
const MOST_SYSTEMS: usize = 8;
/// A collision surface nothing is drawn of: the walls round a level and the
/// lid over it. Rain falls through.
const INVISIBLE: u8 = 0x02;
/// The material of the sky's surfaces.
const NO_MATERIAL: u16 = u16::MAX;

/// The disc's map and tag the weather of `sky` is made from.
pub fn weather_source(sky: &Sky) -> Option<(&'static str, TagKey)> {
    let tag = falling(sky).0?.tag;
    Some((tag.map, TagKey::new(WEAT, tag.path)))
}

/// What one structure was given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Laid {
    wet: usize,
    places: usize,
    found: usize,
}

/// Lays the weather of `sky` in the map: the document for our own look, and
/// Halo 2's own for the others.
pub(crate) fn lay(cx: &mut Cx<'_>, sky: &Sky) -> Result<(), String> {
    let legacy = lay_legacy(cx, sky)?;
    let key = TagKey::new(FourCC(carried::GROUP), carried::PATH);
    let had = cx.find(&key);
    if had.is_none() && !goes(sky) {
        return Ok(());
    }
    let mut root = Block::zeroed(carried::ROOT);
    root.data(0, Block::new(Carried::of(sky, legacy).write()?));
    match had {
        // The sky the level was built with had weather of its own.
        Some(id) => {
            cx.touch(id)?;
            cx.write_block(id, &key, root)
        }
        None => cx.add_tag(&key, root).map(drop),
    }
}

/// How many dry places a build gives `map` when something falls in it, with
/// `also` the document's own: those under its roofs, or the ones it came with
/// where it has weather of its own. No structure has more than the game takes.
pub fn dry_places<R: Read + Seek>(map: &mut Map<R>, also: &[Volume]) -> Result<usize, String> {
    let said = |e: tags::Error| e.to_string();
    let of = |map: &Map<R>, group: FourCC| -> Vec<TagId> { map.tags().iter().filter(|t| t.group == group).map(|t| t.id).collect() };
    // Its last row of weather is the document's, from an earlier build.
    let ours = usize::from(!of(map, FourCC(carried::GROUP)).is_empty());
    let mut all = 0;
    for id in of(map, FourCC(*b"sbsp")) {
        let at = map.tag(id).map_err(|e| e.to_string())?.location.ok_or("a structure of the level is not in its file")?.address;
        let bytes = tags::decorators::read_bsp(map, id).map_err(said)?;
        let view = TagView::new(&bytes, at);
        let root = view.at(0, CLUSTERS + 8).map_err(said)?;
        // Counts alone: a build may have put the lists elsewhere.
        let count = |field: usize| u32::from_le_bytes(root[field..field + 4].try_into().expect("four bytes")) as usize;
        let clusters = view.block(root, CLUSTERS, CLUSTER).map_err(said)?;
        let named = |c: &[u8]| usize::try_from(i16::from_le_bytes([c[WEATHER], c[WEATHER + 1]])).is_ok_and(|n| n < count(PALETTE));
        let rains = count(PALETTE) > ours && clusters.iter().any(|c| named(c));
        if rains && ours > 0 {
            all += count(POLYHEDRA);
            continue;
        }
        let faces = if rains { Vec::new() } else { faces(&view).map_err(said)? };
        let rooms: Vec<Cluster> = clusters.iter().map(|c| room(c)).collect();
        let level = level_weather::outside::Level::new(&faces, &rooms);
        if rains {
            all += (count(POLYHEDRA) + level.dry(also).places.len()).min(MOST);
        } else if level.outside().contains(&true) {
            all += level.dry(also).places.len();
        }
    }
    Ok(all)
}

/// Lays it as Halo 2's own weather, and answers what the map has of it.
fn lay_legacy(cx: &mut Cx<'_>, sky: &Sky) -> Result<Legacy, String> {
    let (falling, note) = falling(sky);
    let Some(falling) = falling else { return Ok(Legacy::default()) };
    let lighter = level_weather::fall::amounts(sky, sky.day.hour(0.0)).into_iter().skip(1);
    let left_out = lighter.map(|(kind, _)| kind.word().to_owned()).collect();
    if let Some(note) = note {
        let note = format!("package {:?}: {note}", cx.package);
        cx.note_skipped(note);
    }
    let word = falling.tag.kind.word();
    let tag = match bring(cx, &falling) {
        Ok(tag) => tag,
        // The sky is worth having without its rain.
        Err(why) => return Ok(none_falls(cx, word, left_out, why)),
    };
    let scenario = cx.read_owned_block(cx.set.scenario)?;
    let mut all = Laid::default();
    for mut level in structures(cx, &scenario)? {
        let one = fall_on(cx, &mut level, tag, word, sky)?;
        all = Laid { wet: all.wet + one.wet, places: all.places + one.places, found: all.found + one.found };
    }
    if all.wet == 0 {
        return Ok(none_falls(cx, word, left_out, "no part of the level is under an open sky".into()));
    }
    cx.note(format!("the {word} is {}, over {} parts of the level and out of {} dry places", falling.tag.path, all.wet, all.places));
    if all.found > all.places {
        cx.note(format!(
            "{} dry places were joined into {}, as many as the game takes: some open ground beside them is dry too",
            all.found, all.places
        ));
    }
    Ok(Legacy { falls: Some(word.to_owned()), why: None, left_out, dry: [all.found, all.places] })
}

/// Nothing of Halo 2's own falls, and why.
fn none_falls(cx: &mut Cx<'_>, word: &str, left_out: Vec<String>, why: String) -> Legacy {
    let said = format!("package {:?}: no {word} falls in Retail or on an original Xbox: {why}", cx.package);
    cx.note_skipped(said);
    Legacy { falls: Some(word.to_owned()), why: Some(why), left_out, dry: [0; 2] }
}

/// The disc's tag in the map with the document's numbers.
fn bring(cx: &mut Cx<'_>, falling: &Falling) -> Result<TagId, String> {
    let key = TagKey::new(WEAT, falling.tag.path);
    let disc = cx.another(falling.tag.map)?.read(&key).map_err(|e| e.to_string())?;
    let disc = disc.ok_or_else(|| format!("{} has no {key}", falling.tag.map))?;
    cx.take(&key, falling.tag.map)?;
    let id = cx.find(&key).ok_or_else(|| format!("{key} did not go into the map"))?;
    cx.touch(id)?;
    let mut tag = cx.read_owned_block(id)?;
    if !write(falling, &disc, &mut tag) {
        return Err(format!("{key} is not as the disc has it"));
    }
    cx.write_block(id, &key, tag)?;
    Ok(id)
}

/// Writes the numbers of `falling` in `tag`, from those `disc` has. `false`
/// when the two are not the same tag.
fn write(falling: &Falling, disc: &LooseTag, tag: &mut Block) -> bool {
    let Body::Tree(tree) = &disc.body else { return false };
    let Some(root) = tree.nodes.first() else { return false };
    let of = |at: u32| -> Option<&Node> {
        root.fields.iter().find_map(|(o, v)| match v {
            Value::Block(n) if *o == at => tree.nodes.get(*n as usize),
            _ => None,
        })
    };
    let mut same = falling.blow(&root.bytes, &mut tag.bytes);
    for f in &mut tag.fixups {
        let FixupKind::Block { child, .. } = &mut f.kind else { continue };
        let Some(disc) = of(f.offset) else { continue };
        same &= match f.offset {
            PARTICLES => falling.drops(&disc.bytes, &mut child.bytes),
            PLATES => falling.plates(&disc.bytes, &mut child.bytes),
            _ => continue,
        };
        // Written over, it is no longer the bytes another shares.
        child.share = None;
    }
    same
}

/// Gives one structure the weather `tag`.
fn fall_on(cx: &mut Cx<'_>, level: &mut Structure, tag: TagId, word: &str, sky: &Sky) -> Result<Laid, String> {
    let said = |e: tags::Error| e.to_string();
    let view = level.view();
    let root = view.at(0, CLUSTERS + 8).map_err(said)?;
    let clusters: Vec<Vec<u8>> =
        view.block(root, CLUSTERS, CLUSTER).map_err(said)?.iter().map(|c| c.to_vec()).collect();
    // A structure laid out by this build has none but what is laid here.
    let had: Vec<Vec<u8>> = if level.is_built() {
        Vec::new()
    } else {
        view.block(root, PALETTE, ENTRY).map_err(said)?.iter().map(|e| e.to_vec()).collect()
    };
    let named = |c: &Vec<u8>| usize::try_from(i16::from_le_bytes([c[WEATHER], c[WEATHER + 1]])).ok();
    let own: Vec<bool> = clusters.iter().map(|c| named(c).is_some_and(|n| n < had.len())).collect();
    let rains = own.contains(&true);
    let looked = |also: &[sky_edit::air::Volume]| -> Result<_, String> {
        let faces = if rains { Vec::new() } else { faces(&view).map_err(said)? };
        let rooms: Vec<Cluster> = clusters.iter().map(|c| room(c)).collect();
        let level = level_weather::outside::Level::new(&faces, &rooms);
        Ok((level.outside(), level.dry(also)))
    };
    let (outside, dry) = looked(&sky.weather.dry)?;
    let wet = if rains { own } else { outside };
    let laid = Laid { wet: wet.iter().filter(|w| **w).count(), places: dry.places.len(), found: dry.found };
    if laid.wet == 0 {
        return Ok(Laid::default());
    }
    let mut dry: Vec<Block> = dry.places.iter().map(polyhedron).collect();
    if rains {
        // The level's own come first, so they are the last to go.
        let own = kept(&view).map_err(said)?;
        let left = MOST.saturating_sub(own.len());
        if dry.len() > left {
            cx.note(format!("{} of the document's dry places are left out: the level has {} of its own and the game takes {MOST}", dry.len() - left, own.len()));
            dry.truncate(left);
        }
        dry.splice(0..0, own);
    }
    // One more in the list; a full one gives up the first.
    let place = if had.len() < MOST_SYSTEMS { had.len() } else { 0 };
    let mut rows: Vec<Block> = had.into_iter().map(Block::new).collect();
    let one = entry(tag, word);
    if place < rows.len() { rows[place] = one } else { rows.push(one) }
    level.put_array(cx, PALETTE, rows.len() as u32, array(rows))?;
    level.put_array(cx, POLYHEDRA, dry.len() as u32, array(dry))?;
    for (i, falls) in wet.into_iter().enumerate() {
        let named: i16 = if falls { place as i16 } else { -1 };
        level.patch(cx, CLUSTERS, i * CLUSTER + WEATHER, &named.to_le_bytes())?;
    }
    Ok(laid)
}

/// Elements one after another, with what each points at.
fn array(rows: Vec<Block>) -> Block {
    let mut out = Block::new(Vec::new());
    for row in rows {
        let at = out.bytes.len() as u32;
        out.bytes.extend(row.bytes);
        out.fixups.extend(row.fixups.into_iter().map(|mut f| {
            f.offset += at;
            f
        }));
    }
    out
}

fn entry(tag: TagId, word: &str) -> Block {
    let mut out = Block::zeroed(ENTRY);
    out.bytes[..word.len()].copy_from_slice(word.as_bytes());
    out.put_u32(WIND, FourCC(*b"wind").as_u32()).put_u32(WIND + 4, TagId::NULL.0);
    out.tag_ref(SYSTEM, tag);
    out
}

fn polyhedron(place: &Place) -> Block {
    let mut planes = Block::zeroed(PLANE * place.planes.len());
    for (i, v) in place.planes.iter().flatten().enumerate() {
        planes.put_f32(4 * i, *v);
    }
    let mut out = Block::zeroed(POLYHEDRON);
    for (i, v) in place.centre.into_iter().chain([place.radius]).enumerate() {
        out.put_f32(4 * i, v);
    }
    out.block(PLANES, place.planes.len() as u32, planes);
    out
}

/// The weather polyhedra a structure has.
fn kept(view: &TagView<'_>) -> Result<Vec<Block>, tags::Error> {
    let root = view.at(0, CLUSTERS + 8)?;
    let mut out = Vec::new();
    for one in view.block(root, POLYHEDRA, POLYHEDRON)? {
        let planes = view.block(one, PLANES as usize, PLANE)?;
        let mut block = Block::zeroed(POLYHEDRON);
        block.bytes[..PLANES as usize].copy_from_slice(&one[..PLANES as usize]);
        block.block(PLANES, planes.len() as u32, Block::new(planes.concat()));
        out.push(block);
    }
    Ok(out)
}

fn room(cluster: &[u8]) -> Cluster {
    let float = |at: usize| f32::from_le_bytes(cluster[at..at + 4].try_into().expect("four bytes"));
    Cluster { bounds: std::array::from_fn(|i| float(BOUNDS + 4 * i)), sky: cluster[SKY] as i8 >= 0 }
}

/// Everything in a structure rain would land on: its own collision and that
/// of what stands in it.
fn faces(view: &TagView<'_>) -> Result<Vec<Face>, tags::Error> {
    let mut out = Vec::new();
    for tree in view.block(view.bytes(), COLLISION, Bsp::STRUCTURE_SIZE)? {
        let at = tree.as_ptr() as usize - view.bytes().as_ptr() as usize;
        out.extend(faces_of(&Bsp::decode_structure(view.bytes(), view.address(), at)?));
    }
    let definitions = instance_definitions(view)?;
    let mut shapes: Vec<Option<Vec<Face>>> = vec![None; definitions.len()];
    for p in InstancedGeometryInstance::placements(view, definitions.len())? {
        let n = p.definition as usize;
        if shapes[n].is_none() {
            shapes[n] = Some(faces_of(&InstancedGeometryDefinition::collision(view, definitions[n])?));
        }
        for face in shapes[n].iter().flatten() {
            // The height of the normal, turned with it.
            out.push(face.placed(|at| p.transform(at)));
        }
    }
    Ok(out)
}

/// The surfaces rain stops at. A level is closed by its sky, whose surfaces
/// have no material: that is no roof.
fn faces_of(bsp: &Bsp) -> Vec<Face> {
    let seen = bsp.surfaces.iter().enumerate().filter(|(_, s)| s.flags & INVISIBLE == 0 && s.material != NO_MATERIAL);
    seen.filter_map(|(i, s)| {
        let tags::collision::Plane(plane) = *bsp.planes.get(usize::from(s.plane & 0x7fff))?;
        let turned = if s.plane & 0x8000 != 0 { -1.0 } else { 1.0 };
        let ring = bsp.surface_ring(i).into_iter().filter_map(|v| bsp.vertices.get(v).map(|v| v.point)).collect();
        Some(Face::new(ring, [plane[0] * turned, plane[1] * turned, plane[2] * turned]))
    })
    .collect()
}

/// The disc's tags a map made here takes its weather from.
struct Held<'a>(&'a skybox::carried::Carried);

impl Assets for Held<'_> {
    fn hash(&mut self, _: &TagKey) -> Result<Option<content_hash::Sha256>, String> {
        Ok(None)
    }

    fn hash_of(&mut self, tag: &LooseTag) -> Result<content_hash::Sha256, String> {
        Err(format!("{} is not looked at here", tag.key))
    }

    fn take(&mut self, set: &mut TagSet, key: &TagKey, _: &str, _: &str, _: &mut Brought) -> Result<Added, Why> {
        let added = add_closure(set, &mut self.0.source(), std::slice::from_ref(key), None);
        let added = added.map_err(|e| Why::Broke(format!("{key}: {e}")))?;
        Ok(Added { keys: added.keys, sounds: 0 })
    }

    fn another(&mut self, _: &str) -> Result<Box<dyn TagSource>, String> {
        Ok(Box::new(self.0.clone().into_source()))
    }
}

/// `base`, the file of the map `map` made here, with the weather of `sky` in
/// it; `None` when it has none. `disc` holds the tag [`weather_source`]
/// names, if it names one.
pub fn lay_weather(base: &[u8], map: &str, sky: &Sky, disc: &skybox::carried::Carried) -> Result<Option<BuiltMap>, String> {
    if !goes(sky) {
        return Ok(None);
    }
    let text = serde_json::to_string(sky).map_err(|e| e.to_string())?;
    let kind = (content::package::Kind::Skybox, None);
    crate::fog_item::lay_one(base, map, kind, format!("{map}{ONLY}"), text, Some(&mut Held(disc))).map(Some)
}

#[cfg(test)]
#[path = "weather_tests.rs"]
mod tests;
