//! The `plants` item (docs/tools/scenario-edit/plants-document.md): the
//! plants a plants document ([`content::plants_doc`]) lays, written into the
//! decorator cache of each of its map's structure BSPs
//! ([`tags::decorators`]).
//!
//! A decomposed map's BSPs stay where they are in its file, so a changed
//! cache goes in the ordinary metadata (`TagSet::bsp_arrays`); a BSP the
//! build lays out itself takes it as any array of its own. A plant is laid
//! in every BSP it stands inside of. A map takes one plants document.
use content::plants_doc::{PlantRow, PlantsDoc, SUFFIX, Stand};
use map::build::{Block, BspArray, FixupKind, TagPayload};
use map::{ResourceFile, TagId};
use tags::collision::Bsp;
use tags::decorators::{CACHE_BLOCK, Plant, PlantGrid, RAW_ALIGN, SetLook, read_look};
use tags::geometry::{RawSource, TagView};

use crate::build::{Cx, Failure};
use crate::builders::Job;
use crate::edits::parse_key;

/// `scnr`: the BSP descriptors, and the decorator sets the caches' groups
/// name by place.
const DESCRIPTORS: u32 = 0x210;
const DESCRIPTOR: usize = 0x44;
/// A descriptor's reference to its BSP.
const STRUCTURE: usize = 0x10;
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
    if !doc.plants.is_empty() {
        cx.touch(id)?;
        let mut scenario = cx.read_owned_block(id)?;
        cx.keep_base(id, &scenario);
        let sets = match sets(cx, &mut scenario, &doc.plants.0) {
            Ok(sets) => sets,
            Err(why) => return Err(cx.refuse(why).into()),
        };
        let levels = levels(cx, &scenario)?;
        let laid = lay(cx, &levels, &sets, &doc.plants.0)?;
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
    let set = cx.read_block(id)?;
    let mut unread = None;
    let look = read_look(&set, &mut |id| {
        let group = cx.set.tag(id).map(|t| t.group.0);
        if !matches!(group.as_ref(), Some(b"shad" | b"bitm")) {
            return Ok(None);
        }
        cx.read_block(id).map(Some).map_err(|e| {
            unread = Some(e);
            tags::Error::Invalid("a picture of the set does not read")
        })
    });
    look.map_err(|e| unread.unwrap_or_else(|| e.to_string()))
}

// ------------------------------------------------------------- the BSPs

/// Where a BSP is.
enum Home {
    /// In the file of a decomposed map, its root at this offset.
    File(u32),
    /// Laid out by this build.
    Built(Block),
}

struct LevelBsp {
    id: TagId,
    home: Home,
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

/// Every BSP the scenario lists.
fn levels(cx: &Cx<'_>, scenario: &Block) -> Result<Vec<LevelBsp>, String> {
    let list = scenario.fixups.iter().find(|f| f.offset == DESCRIPTORS);
    let Some(FixupKind::Block { count, child }) = list.map(|f| &f.kind) else {
        return Err("the map has no structure to lay plants on".into());
    };
    (0..*count as usize)
        .map(|i| {
            let from = i * DESCRIPTOR;
            let named = child.tag_at((from + STRUCTURE) as u32).or_else(|| {
                child.fixups.iter().find_map(|f| match f.kind {
                    FixupKind::TagId(id) if f.offset as usize == from + STRUCTURE + 4 => Some(id),
                    _ => None,
                })
            });
            let is_bsp = |id: &TagId| cx.set.tag(*id).is_some_and(|t| t.group.0 == *b"sbsp");
            let id = named.filter(is_bsp).ok_or("a structure of the map has no tag")?;
            let words = child.bytes.get(from..from + 12).ok_or("the map's list of structures is cut short")?;
            level(cx, id, words).map_err(|e| format!("structure {i}: {e}"))
        })
        .collect()
}

fn word(b: &[u8], at: usize) -> Result<u32, String> {
    let bytes = b.get(at..at + 4).ok_or("the structure is cut short")?;
    Ok(u32::from_le_bytes(bytes.try_into().expect("four bytes")))
}

/// Read a BSP's plants, collision and clusters.
fn level(cx: &Cx<'_>, id: TagId, descriptor: &[u8]) -> Result<LevelBsp, String> {
    let (home, bytes, base) = match cx.set.tag(id).map(|t| &t.payload) {
        Some(TagPayload::Built(block)) => {
            let mut bytes = Vec::new();
            flatten(block, &mut bytes);
            (Home::Built(block.clone()), bytes, FLAT)
        }
        _ => {
            let [offset, size, region] = [0, 4, 8].map(|at| word(descriptor, at));
            let (offset, size, region) = (offset?, size?, region?);
            let bytes = cx.read_prefix(u64::from(offset), size as usize)?;
            let base = word(&bytes, 4)?;
            let head = base.checked_sub(region).ok_or("the structure starts before its region")?;
            let own = bytes.get(head as usize..).ok_or("the structure starts past its region")?;
            let pair = offset + head + CACHE_BLOCK as u32;
            (Home::File(pair), with_metadata(cx, own, base)?, base)
        }
    };
    let said = |e: tags::Error| e.to_string();
    let view = TagView::new(&bytes, base);
    let root = view.at(0, CACHE_BLOCK + 8).map_err(said)?;
    let grid = PlantGrid::read(&view).map_err(said)?;
    if grid.is_some() && matches!(home, Home::Built(_)) {
        return Err("it is built with plants of its own, which are not added to".into());
    }
    let field = tags::pathfinding::SBSP_COLLISION_FIELD;
    let collision = view.block(root, field, Bsp::STRUCTURE_SIZE).map_err(said)?;
    let collision = collision.first().ok_or("it has no collision")?;
    let at = collision.as_ptr() as usize - bytes.as_ptr() as usize;
    let collision = Bsp::decode_structure(&bytes, base, at).map_err(said)?;
    let leaves = view.block(root, LEAVES, LEAF).map_err(said)?;
    let clusters = leaves.iter().map(|l| i16::from_le_bytes([l[0], l[1]])).collect();
    Ok(LevelBsp {
        id,
        home,
        grid,
        collision,
        clusters,
    })
}

/// Where a built BSP's bytes are read as if they were.
const FLAT: u32 = 0x8000_0000;

/// A tree's bytes, its arrays after it. What is no array is left as it is.
fn flatten(block: &Block, out: &mut Vec<u8>) -> u32 {
    out.resize(out.len().next_multiple_of(4), 0);
    let at = out.len();
    out.extend(&block.bytes);
    for f in &block.fixups {
        if let FixupKind::Block { count, child } = &f.kind {
            let child = flatten(child, out);
            let field = at + f.offset as usize;
            out[field..field + 4].copy_from_slice(&count.to_le_bytes());
            out[field + 4..field + 8].copy_from_slice(&child.to_le_bytes());
        }
    }
    FLAT + at as u32
}

/// `own`, a BSP's bytes from `base`, and after them what an earlier build
/// put in the ordinary metadata for it: only when one of the arrays read
/// here is there.
fn with_metadata(cx: &Cx<'_>, own: &[u8], base: u32) -> Result<Vec<u8>, String> {
    let mut out = own.to_vec();
    let end = u64::from(base) + own.len() as u64;
    let mut past = false;
    for field in [CACHE_BLOCK, tags::pathfinding::SBSP_COLLISION_FIELD, LEAVES] {
        past |= word(own, field)? > 0 && u64::from(word(own, field + 4)?) >= end;
    }
    let pin = cx.set.pinned.as_ref().filter(|_| past);
    for (at, bytes) in pin.iter().flat_map(|p| &p.unowned) {
        let Some(from) = at.checked_sub(base).map(|n| n as usize).filter(|n| *n >= own.len()) else {
            continue;
        };
        out.resize(out.len().max(from + bytes.len()), 0);
        out[from..from + bytes.len()].copy_from_slice(bytes);
    }
    Ok(out)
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
fn lay(cx: &mut Cx<'_>, levels: &[LevelBsp], sets: &Sets, stands: &[Stand]) -> Result<Laid, Failure> {
    let mut inside: Vec<Vec<bool>> = stands.iter().map(|s| vec![false; s.plants.len()]).collect();
    for level in levels {
        let mut grid = level.grid.clone();
        let mut raw = Shipped {
            cx: &*cx,
            unread: None,
        };
        for ((stand, (place, look)), inside) in stands.iter().zip(&sets.of).zip(&mut inside) {
            let mut plants = Vec::new();
            for (p, inside) in stand.plants.iter().zip(inside) {
                let Some(cluster) = level.cluster(p) else { continue };
                *inside = true;
                plants.push(Plant {
                    position: p.at,
                    up: p.up,
                    turn: p.turn,
                    size: p.size,
                    tint: p.tint,
                    class: None,
                    variant: None,
                    cluster,
                });
            }
            let Some(first) = plants.first() else { continue };
            let grid = grid.get_or_insert_with(|| PlantGrid::empty(first.position));
            if let Err(e) = grid.add(*place, look, &plants, &mut raw) {
                let why = raw.unread.unwrap_or_else(|| e.to_string());
                return Err(cx.refuse(format!("{}: {why}", stand.set)).into());
            }
        }
        let Some(grid) = grid.filter(|g| level.grid.as_ref().map_or(0, PlantGrid::count) != g.count()) else {
            continue;
        };
        let made = grid.block(level.id, &mut |bytes| cx.set.add_raw(bytes, RAW_ALIGN));
        let array = made.map_err(|e| e.to_string())?;
        match &level.home {
            Home::File(pair) => cx.set.bsp_arrays.push(BspArray {
                pair: *pair,
                count: 1,
                array,
            }),
            Home::Built(block) => {
                let mut block = block.clone();
                block.fixups.retain(|f| f.offset != CACHE_BLOCK as u32);
                block.block(CACHE_BLOCK as u32, 1, array);
                let entry = cx.set.tag_mut(level.id).ok_or("a structure left the map")?;
                entry.payload = TagPayload::Built(block);
            }
        }
    }
    Ok(Laid {
        outside: inside.iter().flatten().filter(|i| !**i).count(),
        added: sets.added,
    })
}

#[cfg(test)]
#[path = "plants_item_tests.rs"]
mod tests;
