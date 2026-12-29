//! The `plants` item (docs/tools/scenario-edit/plants-document.md): the
//! plants a plants document ([`content::plants_doc`]) lays, written into the
//! decorator cache of each of its map's structure BSPs
//! ([`tags::decorators`]).
//!
//! A decomposed map's BSPs stay where they are in its file, so a changed
//! cache goes in the ordinary metadata (`TagSet::bsp_arrays`); a BSP the
//! build lays out itself takes it as any array of its own. A plant is laid
//! in every BSP it stands inside of, unless one of its set stands there: a
//! map built with the document has its plants already. A document that is of
//! the whole of them (`PlantsDoc::whole`) takes off all the map has first. A
//! map takes one plants document.
use content::package::Kind;
use content::plants_doc::{PlantRow, PlantsDoc, SUFFIX, Stand, file};
use map::build::{Block, FixupKind};
use map::{ResourceFile, TagId};
use tags::collision::Bsp;
use tags::decorators::{CACHE_BLOCK, Places, Plant, PlantGrid, RAW_ALIGN, SetLook, read_look};
use tags::geometry::RawSource;

use crate::build::{Cx, Failure};
use crate::builders::Job;
use crate::edits::parse_key;
use crate::fog_item::lay_one;
use crate::onto::BuiltMap;
use crate::structures::{Structure, structures};

/// `scnr`: the decorator sets the caches' groups name by place.
const PALETTE: u32 = 0x378;
const ENTRY: usize = 8;
/// A group names its set in a signed byte.
const MOST_SETS: usize = i8::MAX as usize + 1;
/// `sbsp`: the cluster of each leaf of its collision.
const LEAVES: usize = 0x2c;
const LEAF: usize = 8;
/// How far off its surface a plant is looked for, a little further each
/// time: the surface itself is where two leaves meet.
const OFF: [f32; 4] = [0.02, 0.1, 0.4, -0.02];

fn read(job: &Job<'_>) -> Result<PlantsDoc, Failure> {
    if job.item.tag.is_some() {
        return Err("a plants item adds no tag: drop `tag`".into());
    }
    if let Some(source) = job.item.source.as_deref()
        && !source.ends_with(SUFFIX)
    {
        return Err(Failure::from(format!(
            "a plants item's source is a `*{SUFFIX}` document, not {source:?}"
        )));
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    let doc = PlantsDoc::parse(text)?;
    parse_key(&doc.scenario)?;
    for s in &doc.plants.0 {
        parse_key(&s.set)?;
    }
    if !job.item.maps.takes(&doc.map) {
        return Err(Failure::from(format!(
            "the plants are for {}, which the item's maps do not take",
            doc.map
        )));
    }
    Ok(doc)
}

/// `base`, a map's file, with the plants of `doc` in it as this item lays them
/// in a package's build.
pub fn lay_plants(base: &[u8], doc: &PlantsDoc) -> Result<BuiltMap, String> {
    lay_one(base, &doc.map, (Kind::Plants, None), file(&doc.map), doc.to_toml()?, None)
}

/// Whether the document reads, with no map to build it on.
pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Write the document's plants into the map's BSPs.
pub fn apply(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    let doc = read(job)?;
    let key = parse_key(&doc.scenario)?;
    let Some(id) = cx.find(&key) else {
        return Err(cx
            .refuse(format!(
                "the plants are for {key}, which the map does not have"
            ))
            .into());
    };
    if let Some(by) = cx.state.plants.get(&key).cloned() {
        return Err(cx
            .refuse(format!(
                "package {by:?} already has plants for {key}: a map takes one plants document"
            ))
            .into());
    }
    if doc.whole || !doc.plants.is_empty() {
        cx.touch(id)?;
        let mut scenario = cx.read_owned_block(id)?;
        cx.keep_base(id, &scenario);
        let sets = match sets(cx, &mut scenario, &doc.plants.0) {
            Ok(sets) => sets,
            Err(why) => return Err(cx.refuse(why).into()),
        };
        let levels = structures(cx, &scenario)?
            .into_iter()
            .enumerate()
            .map(|(i, at)| level(at).map_err(|e| format!("structure {i}: {e}")))
            .collect::<Result<Vec<_>, _>>()?;
        let laid = lay(cx, levels, &sets, &doc)?;
        if laid.added {
            cx.write_block(id, &key, scenario)?;
        }
        if laid.outside > 0 {
            let why = format!(
                "package {:?}: {} of the plants stand in no part of {} and are left out",
                cx.package, laid.outside, doc.map
            );
            cx.note_skipped(why);
        }
    }
    let package = cx.package.to_owned();
    cx.state.plants.insert(key, package);
    Ok(())
}

// ------------------------------------------------------------- the sets

/// The document's sets as the map has them.
struct Sets {
    /// Each one's place in the scenario's list, and what it lays.
    of: Vec<(i8, SetLook)>,
    /// Whether the list grew.
    added: bool,
}

/// Find each set of `stands` in the scenario's list, adding the ones it
/// lacks.
fn sets(cx: &Cx<'_>, scenario: &mut Block, stands: &[Stand]) -> Result<Sets, String> {
    let at = scenario.fixups.iter().position(|f| f.offset == PALETTE);
    let mut list = match at.map(|i| &scenario.fixups[i].kind) {
        Some(FixupKind::Block { child, .. }) => Block {
            share: None,
            ..child.clone()
        },
        _ => Block::zeroed(0),
    };
    let mut listed: Vec<Option<TagId>> = (0..list.bytes.len() / ENTRY)
        .map(|i| list.tag_at((i * ENTRY) as u32))
        .collect();
    let was = listed.len();
    let mut of = Vec::with_capacity(stands.len());
    for s in stands {
        let key = parse_key(&s.set)?;
        let id = cx
            .find(&key)
            .ok_or_else(|| format!("the plants are of {key}, which the map does not have"))?;
        let place = listed.iter().position(|l| *l == Some(id)).unwrap_or_else(|| {
            list.bytes.extend([0; ENTRY]);
            list.tag_ref((listed.len() * ENTRY) as u32, id);
            listed.push(Some(id));
            listed.len() - 1
        });
        if place >= MOST_SETS {
            return Err(format!(
                "the level would have over {MOST_SETS} decorator sets, the most the game draws"
            ));
        }
        of.push((place as i8, look(cx, id).map_err(|e| format!("{key}: {e}"))?));
    }
    let added = listed.len() > was;
    if added {
        let kind = FixupKind::Block {
            count: listed.len() as u32,
            child: list,
        };
        match at {
            Some(i) => scenario.fixups[i].kind = kind,
            None => {
                scenario.fixup(PALETTE, kind);
            }
        }
    }
    Ok(Sets { of, added })
}

/// What the set `id` lays.
fn look(cx: &Cx<'_>, id: TagId) -> Result<SetLook, String> {
    let set = cx.read_owned_block(id)?;
    let mut unread = None;
    let look = read_look(&set, &mut |id| {
        let group = cx.set.tag(id).map(|t| t.group.0);
        if !matches!(group.as_ref(), Some(b"shad" | b"bitm")) {
            return Ok(None);
        }
        cx.read_owned_block(id).map(Some).map_err(|e| {
            unread = Some(e);
            tags::Error::Invalid("a picture of the set does not read")
        })
    });
    look.map_err(|e| unread.unwrap_or_else(|| e.to_string()))
}

// ------------------------------------------------------------- the BSPs

struct LevelBsp {
    at: Structure,
    grid: Option<PlantGrid>,
    collision: Bsp,
    clusters: Vec<i16>,
}

impl LevelBsp {
    /// The cluster a plant stands in; `None` outside this BSP.
    fn cluster(&self, p: &PlantRow) -> Option<i16> {
        OFF.iter().find_map(|off| {
            let at = std::array::from_fn(|i| p.at[i] + p.up[i] * off);
            let leaf = self.collision.leaf_at(at)?;
            let cluster = *self.clusters.get(leaf as usize)?;
            (cluster >= 0).then_some(cluster)
        })
    }
}

/// Read a BSP's plants, collision and clusters.
fn level(at: Structure) -> Result<LevelBsp, String> {
    let said = |e: tags::Error| e.to_string();
    let view = at.view();
    let root = view.at(0, CACHE_BLOCK + 8).map_err(said)?;
    let grid = PlantGrid::read(&view).map_err(said)?;
    if grid.is_some() && at.is_built() {
        return Err("it is built with plants of its own, which are not added to".into());
    }
    let field = tags::pathfinding::SBSP_COLLISION_FIELD;
    let collision = view.block(root, field, Bsp::STRUCTURE_SIZE).map_err(said)?;
    let collision = collision.first().ok_or("it has no collision")?;
    let from = collision.as_ptr() as usize - view.bytes().as_ptr() as usize;
    let collision = Bsp::decode_structure(view.bytes(), view.address(), from).map_err(said)?;
    let leaves = view.block(root, LEAVES, LEAF).map_err(said)?;
    let clusters = leaves.iter().map(|l| i16::from_le_bytes([l[0], l[1]])).collect();
    Ok(LevelBsp {
        at,
        grid,
        collision,
        clusters,
    })
}

/// The raw blocks a map's own caches name.
struct Shipped<'a, 'b> {
    cx: &'a Cx<'b>,
    unread: Option<String>,
}

impl RawSource for Shipped<'_, '_> {
    fn read_raw(&mut self, pointer: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        let read = match pointer.file {
            ResourceFile::Local => self.cx.read_prefix(u64::from(pointer.offset), size as usize),
            other => Err(format!("its plants are in another file ({other:?})")),
        };
        read.map_err(|e| {
            self.unread = Some(e);
            tags::Error::Invalid("the plants the map has do not read")
        })
    }
}

struct Laid {
    /// Plants inside no BSP.
    outside: usize,
    added: bool,
}

/// Lay every stand in the BSPs its plants stand in, and give the changed
/// caches to the set.
fn lay(cx: &mut Cx<'_>, levels: Vec<LevelBsp>, sets: &Sets, doc: &PlantsDoc) -> Result<Laid, Failure> {
    let stands = &doc.plants.0;
    let mut inside: Vec<Vec<bool>> = stands.iter().map(|s| vec![false; s.plants.len()]).collect();
    for mut level in levels {
        let had = level.grid.as_ref().map_or(0, PlantGrid::count);
        let mut grid = level.grid.clone().filter(|_| !doc.whole);
        let mut raw = Shipped {
            cx: &*cx,
            unread: None,
        };
        for ((stand, (place, look)), inside) in stands.iter().zip(&sets.of).zip(&mut inside) {
            let there = match grid.as_mut() {
                Some(grid) => grid.places(*place, stand.plants.iter().map(|p| p.at), &mut raw),
                None => Ok(Places::default()),
            };
            let there = match there {
                Ok(there) => there,
                Err(e) => {
                    let why = raw.unread.unwrap_or_else(|| e.to_string());
                    return Err(cx.refuse(format!("{}: {why}", stand.set)).into());
                }
            };
            let mut plants = Vec::new();
            for (p, inside) in stand.plants.iter().zip(inside) {
                let Some(cluster) = level.cluster(p) else { continue };
                *inside = true;
                if there.has(p.at) {
                    continue;
                }
                plants.push(Plant {
                    position: p.at,
                    up: p.up,
                    turn: p.turn,
                    size: p.size,
                    tint: p.tint,
                    class: None,
                    variant: None,
                    cluster,
                    lit: None,
                });
            }
            let Some(first) = plants.first() else { continue };
            let grid = grid.get_or_insert_with(|| PlantGrid::empty(first.position));
            if let Err(e) = grid.add(*place, look, &plants, &mut raw) {
                let why = raw.unread.unwrap_or_else(|| e.to_string());
                return Err(cx.refuse(format!("{}: {why}", stand.set)).into());
            }
        }
        let Some(grid) = grid else {
            if had > 0 {
                level.at.put_array(cx, CACHE_BLOCK, 0, Block::zeroed(0))?;
            }
            continue;
        };
        if !doc.whole && grid.count() == had {
            continue;
        }
        let made = grid.block(level.at.id, &mut |bytes| cx.set.add_raw(bytes, RAW_ALIGN));
        let array = made.map_err(|e| e.to_string())?;
        level.at.put_array(cx, CACHE_BLOCK, 1, array)?;
    }
    Ok(Laid {
        outside: inside.iter().flatten().filter(|i| !**i).count(),
        added: sets.added,
    })
}

#[cfg(test)]
#[path = "plants_item_tests.rs"]
mod tests;
