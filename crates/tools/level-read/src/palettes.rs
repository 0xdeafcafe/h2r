//! The palettes' catalogue, read off the disc
//! (docs/apps/studio/level-palettes.md). What the maps say of everything
//! they can place, as the sorting is handed it (`level_palettes::Evidence`):
//! each placeable tag's own fields, its model's materials and extents, and
//! the tags it names. And the loose rocks and plants in a level's own
//! geometry.
use std::collections::BTreeSet;
use std::io::{Read, Seek};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context as _, Result, anyhow, bail};
use content::store::write_atomic;
use editor_core::MapSource;
use level_palettes::loose::Stands;
use level_palettes::{Catalogue, Evidence, Kind, Loose, Need, Team, loose};
use map::{FourCC, Map, TagId};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use structure_pack::Recipes;
use structure_pack::recipe::LevelRow;
use tags::object::{Context, Metadata, ResolvedModel};
use tags::wire::TagReference;

use crate::building::{self, Placements};
use crate::side_by_side;

/// `scen +0xbe`: bit 0, the scenery is simulated.
const SCENERY_FLAGS: u32 = 0xbe;
/// `crea +0xbc`: bit 1, an infection form. `+0xc0`: its side.
const CREATURE_FLAGS: u32 = 0xbc;
const INFECTION: u32 = 1 << 1;
const CREATURE_TEAM: u32 = 0xc0;
const TEAM_FLOOD: u16 = 4;
const TEAM_SENTINEL: u16 = 5;
/// `mode +0x14`: the compression block, one of `0x38` bytes, which starts
/// with the least and most of x, y and z over the whole model.
const COMPRESSION: u32 = 0x14;
/// `DECR +0`: the shaders its variants draw with, a tag reference each.
const DECORATOR_SHADER: u32 = 8;

/// `deca +0x10`: its least and most radius. `+0x88`: its bitmap.
const DECAL_RADIUS: u32 = 0x10;
const DECAL_BITMAP: u32 = 0x88;

/// What to read.
pub struct Ask<'a> {
    /// The maps by name; none for every one the source has.
    pub maps: &'a [String],
    /// The levels' own rocks and plants as well, which takes most of the
    /// time.
    pub geometry: bool,
    /// Maps read together, each a whole level in memory.
    pub at_once: usize,
    /// Runs each read when its turn has come, on the thread that calls it.
    pub turn: Option<Turn<'a>>,
    /// Where each read is kept until all are done, so that one that was cut
    /// short goes on. The caller names it by the disc.
    pub parts: Option<&'a Path>,
}

/// Runs what it is handed, once.
pub type Turn<'a> = &'a (dyn Fn(&mut dyn FnMut()) + Sync);

/// Goes up when a map is read another way, so that kept parts are not used.
const PARTS: u32 = 1;

impl Ask<'_> {
    /// `read` as it was kept, or done when its turn comes and kept.
    fn part<T: Serialize + DeserializeOwned>(&self, name: &str, read: impl Fn() -> Result<T>) -> Result<T> {
        let file = self.parts.map(|dir| dir.join(format!("{name}.{PARTS}.json")));
        let had = file.as_ref().and_then(|file| serde_json::from_slice(&std::fs::read(file).ok()?).ok());
        if let Some(had) = had {
            return Ok(had);
        }
        let mut done = None;
        let mut go = || done = Some(read());
        match self.turn {
            Some(turn) => turn(&mut go),
            None => go(),
        }
        let found = done.context("it was not read")??;
        if let Some(file) = file {
            write_atomic(&file, &serde_json::to_vec(&found)?).with_context(|| file.display().to_string())?;
        }
        Ok(found)
    }
}

/// What was read.
pub struct Found {
    pub catalogue: Catalogue,
    /// How many maps it is from.
    pub maps: usize,
    /// Each map, level or thing that did not decode, and why.
    pub problems: Vec<String>,
}

/// Everything `source` can place. `names` gives a list of tag paths their
/// names (`forge::palette::names`). `step` is told how many reads are done of
/// how many, from whichever thread finished one, and the map it was.
pub fn read(
    source: &MapSource,
    ask: &Ask,
    names: &dyn Fn(&[String]) -> Vec<String>,
    step: &(dyn Fn(usize, usize, &str) + Sync),
) -> Result<Found> {
    let recipes = Recipes::built_in().map_err(|e| anyhow!("the committed levels: {e}"))?;
    let maps = in_order(source.map_names(), &recipes, ask.maps)?;
    let rows: Vec<&LevelRow> = match ask.geometry {
        true => maps.iter().filter_map(|m| recipes.level(m)).collect(),
        false => Vec::new(),
    };
    let (of, done) = (maps.len() + rows.len(), AtomicUsize::new(0));
    step(0, of, "");
    let finished = |name: &str| step(done.fetch_add(1, Ordering::Relaxed) + 1, of, name);

    let (mut evidence, mut problems) = (Vec::new(), Vec::new());
    let found = side_by_side(ask.at_once, maps.len(), |i| {
        let found = ask.part(&format!("{}.tags", maps[i]), || tags(source, &maps[i]));
        finished(&maps[i]);
        found
    });
    for (name, found) in maps.iter().zip(found) {
        match found {
            Ok(found) => {
                evidence.extend(found.evidence);
                problems.extend(found.failed);
            }
            Err(e) => problems.push(format!("{name}: {e:#}")),
        }
    }

    let mut loose = Vec::new();
    let found = side_by_side(ask.at_once, rows.len(), |i| {
        let found = ask.part(&format!("{}.loose", rows[i].name), || level(source, rows[i]));
        finished(&rows[i].name);
        found
    });
    for (row, found) in rows.iter().zip(found) {
        match found {
            Ok((found, failed)) => {
                loose.extend(found);
                if failed > 0 {
                    problems.push(format!("{}: {failed} sections did not decode", row.name));
                }
            }
            Err(e) => problems.push(format!("{}: {e:#}", row.name)),
        }
    }
    if evidence.is_empty() && loose.is_empty() {
        bail!("nothing could be read: {}", problems.join("; "));
    }
    Ok(Found {
        catalogue: Catalogue::build(evidence, loose, &recipes.levels, names),
        maps: maps.len(),
        problems,
    })
}

/// What one map adds to the palettes, for a caller that reads a map at a time
/// and keeps each (Studio in the browser). [`join`] makes the catalogue of
/// them.
#[derive(Serialize, Deserialize)]
pub struct Part {
    map: String,
    evidence: Vec<Evidence>,
    loose: Vec<Loose>,
    /// Each thing, or section, that did not decode, and why.
    problems: Vec<String>,
}

impl Part {
    /// A part as it was kept. An error when another version kept it.
    pub fn from_bytes(bytes: &[u8]) -> Result<Part> {
        serde_json::from_slice(bytes).context("it was kept by another version")
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(self)?)
    }
}

/// What a part of `name` is kept under beside the map's own key: the reader
/// that made it.
pub fn part_key(key: &str) -> String {
    format!("{key}/palettes-{PARTS}")
}

/// Reads the map `name`: its placeable tags, and when it is a level, the loose
/// rocks and plants of its own geometry.
pub fn part(source: &MapSource, name: &str) -> Result<Part> {
    let recipes = Recipes::built_in().map_err(|e| anyhow!("the committed levels: {e}"))?;
    let found = tags(source, name)?;
    let (loose, failed) = match recipes.level(name) {
        Some(row) => level(source, row)?,
        None => (Vec::new(), 0),
    };
    let mut problems = found.failed;
    if failed > 0 {
        problems.push(format!("{name}: {failed} sections did not decode"));
    }
    Ok(Part { map: name.to_owned(), evidence: found.evidence, loose, problems })
}

/// The catalogue of `parts`, whatever order they were read in: the same as
/// [`read`] makes of those maps.
pub fn join(parts: Vec<Part>, names: &dyn Fn(&[String]) -> Vec<String>) -> Result<Found> {
    let recipes = Recipes::built_in().map_err(|e| anyhow!("the committed levels: {e}"))?;
    let order = in_order(parts.iter().map(|p| p.map.clone()).collect(), &recipes, &[])?;
    let mut parts = parts;
    parts.sort_by_key(|p| order.iter().position(|m| *m == p.map));
    let maps = parts.len();
    let (mut evidence, mut loose, mut problems) = (Vec::new(), Vec::new(), Vec::new());
    for part in parts {
        evidence.extend(part.evidence);
        loose.extend(part.loose);
        problems.extend(part.problems);
    }
    if evidence.is_empty() && loose.is_empty() {
        bail!("no map holds anything to place");
    }
    Ok(Found { catalogue: Catalogue::build(evidence, loose, &recipes.levels, names), maps, problems })
}

/// The maps to read: the levels first, in the recipe file's order, then the
/// menu and the shared ones, so that an entry is described by a real level.
fn in_order(on_disc: Vec<String>, recipes: &Recipes, wanted: &[String]) -> Result<Vec<String>> {
    if let Some(missing) = wanted
        .iter()
        .find(|w| !on_disc.iter().any(|m| m.eq_ignore_ascii_case(w)))
    {
        bail!("the disc has no map {missing}");
    }
    let mut maps: Vec<String> = on_disc
        .into_iter()
        .filter(|m| wanted.is_empty() || wanted.iter().any(|w| w.eq_ignore_ascii_case(m)))
        .collect();
    let place = |m: &String| {
        let at = recipes.levels.iter().position(|l| l.name == *m);
        at.unwrap_or(usize::MAX)
    };
    maps.sort_by_key(place);
    Ok(maps)
}

/// A map's placeable tags, and those that did not decode with why.
#[derive(Serialize, Deserialize)]
struct Tags {
    evidence: Vec<Evidence>,
    failed: Vec<String>,
}

fn tags(source: &MapSource, name: &str) -> Result<Tags> {
    let mut map = source.open_map(name)?;
    let ctx = Context::read(&mut map).with_context(|| format!("{name}: its tags"))?;
    let mut placeable: Vec<(TagId, Kind, String)> = ctx
        .catalog
        .tags
        .values()
        .filter_map(|t| Some((t.id, Kind::of_group(&code(t.group))?, t.name.clone()?)))
        .collect();
    placeable.sort_by_key(|(id, _, _)| id.0);
    let mut out = Tags {
        evidence: Vec::new(),
        failed: Vec::new(),
    };
    for (id, kind, path) in placeable {
        match one(&mut map, &ctx, name, id, kind, &path) {
            Ok(e) => out.evidence.push(e),
            Err(e) => out.failed.push(format!("{name}: {path}: {e:#}")),
        }
    }
    Ok(out)
}

/// The loose rocks and plants of a level's own geometry, and how many
/// sections of it did not decode.
fn level(source: &MapSource, row: &LevelRow) -> Result<(Vec<Loose>, usize)> {
    let read = building::level(source, &row.name, Placements::First)?;
    let words = row.words();
    let mut out = Vec::new();
    for (structure, objects) in read.structures.iter().zip(&read.objects) {
        let stands: Vec<Stands> = objects
            .iter()
            .map(|o| Stands {
                times: o.times,
                first: o.first,
                collision: o.collision,
            })
            .collect();
        out.extend(loose(structure, &stands, &words));
    }
    Ok((out, read.failed))
}

/// The shaders the decorator set `id` draws with.
pub fn decorator_shaders(ctx: &Context, id: TagId) -> Result<Vec<TagId>> {
    let (address, _) = ctx.catalog.root_tag(id)?.location.context("no data")?;
    let shaders = block(&ctx.meta, address, DECORATOR_SHADER)?;
    Ok(shaders.chunks_exact(8).map(|r| TagId(u32_at(r, 4))).collect())
}

fn one<R: Read + Seek>(
    map: &mut Map<R>,
    ctx: &Context,
    name: &str,
    id: TagId,
    kind: Kind,
    path: &str,
) -> Result<Evidence> {
    let tag = ctx.catalog.root_tag(id)?;
    let (address, _) = tag.location.context("no data")?;
    let mut e = Evidence::new(kind, &code(tag.group), path, name);
    let mut needs = BTreeSet::new();

    if kind == Kind::Decorator {
        let ids = decorator_shaders(ctx, id)?;
        e.materials = names(ctx, &ids);
        needs.extend(ids.iter().filter_map(|id| need(ctx, *id)));
        e.needs = needs.into_iter().collect();
        return Ok(e);
    }

    if kind == Kind::Decal {
        let radius = ctx.meta.slice(address + DECAL_RADIUS, 8)?;
        e.radius = widest([0, 4].map(|o| f32::from_bits(u32_at(radius, o))));
        let bitmap = TagId(u32_at(ctx.meta.slice(address + DECAL_BITMAP, 8)?, 4));
        e.materials = names(ctx, &[bitmap]);
        e.needs = need(ctx, bitmap).into_iter().collect();
        return Ok(e);
    }

    let object = ctx.resolve_object(id)?;
    let header = &object.header;
    e.radius = header.bounding_radius;
    for a in &header.attachments {
        if a.kind.id != TagId::NULL {
            e.attachments.push(code(a.kind.group));
        }
    }
    let named = header.attachments.iter().map(|a| a.kind);
    let named = named.chain(header.widgets.iter().copied());
    let named = named.chain([header.creation_effect, header.model]);
    needs.extend(named.filter_map(|r: TagReference| need(ctx, r.id)));

    if let Some(model) = &object.model {
        e.collision = model.collision_model.is_some();
        e.physics = model.physics_model.is_some();
        e.animation = model.animation.is_some();
        let parts = [
            &model.render_model,
            &model.collision_model,
            &model.physics_model,
            &model.animation,
        ];
        needs.extend(parts.into_iter().flatten().filter_map(|l| need(ctx, l.id)));
        for child in carried(model) {
            if let Some(child) = need(ctx, child) {
                e.carries.push(child.path.clone());
                needs.insert(child);
            }
        }
        if let Some(render) = &model.render_model {
            e.model = true;
            let shaders = tags::model::material_shaders(map, render.id, Some(&ctx.meta))?;
            e.materials = names(ctx, &shaders);
            e.extents = extents(ctx, render.id)?;
        }
    }

    match kind {
        Kind::Scenery => {
            let flags = u16_at(ctx.meta.slice(address + SCENERY_FLAGS, 2)?, 0);
            e.simulated = flags & 1 != 0;
        }
        Kind::Creature => {
            let flags = u32_at(ctx.meta.slice(address + CREATURE_FLAGS, 4)?, 0);
            let side = u16_at(ctx.meta.slice(address + CREATURE_TEAM, 2)?, 0);
            e.team = Some(team(flags, side));
        }
        _ => {}
    }
    e.needs = needs.into_iter().collect();
    Ok(e)
}

fn team(flags: u32, side: u16) -> Team {
    match side {
        _ if flags & INFECTION != 0 => Team::Flood,
        TEAM_FLOOD => Team::Flood,
        TEAM_SENTINEL => Team::Sentinel,
        _ => Team::Other,
    }
}

/// The objects any of a model's variants carry.
fn carried(model: &ResolvedModel) -> BTreeSet<TagId> {
    let variants = model.tag.layers.iter().flat_map(|l| l.elements("variants"));
    variants
        .flat_map(|v| v.elements("objects"))
        .filter_map(|o| o.tag_ref("object"))
        .map(|r| r.id)
        .filter(|id| *id != TagId::NULL)
        .collect()
}

/// A render model's extents. `None` when it has no compression record or
/// nothing in it.
fn extents(ctx: &Context, id: TagId) -> Result<Option<[f32; 3]>> {
    let Some((address, _)) = ctx.catalog.root_tag(id)?.location else {
        return Ok(None);
    };
    Ok(spans(block(&ctx.meta, address + COMPRESSION, 0x38)?))
}

fn spans(compression: &[u8]) -> Option<[f32; 3]> {
    let at = |i: usize| {
        let b = compression.get(i * 4..i * 4 + 4)?;
        Some(f32::from_le_bytes(b.try_into().ok()?))
    };
    let mut out = [0.0; 3];
    for (axis, out) in out.iter_mut().enumerate() {
        *out = at(axis * 2 + 1)? - at(axis * 2)?;
    }
    let sound = out.iter().all(|s| s.is_finite() && *s >= 0.0);
    (sound && out.iter().any(|s| *s > 0.0)).then_some(out)
}

/// The larger of a decal's two radii; 0 for one that has none.
fn widest(radii: [f32; 2]) -> f32 {
    radii
        .into_iter()
        .filter(|r| r.is_finite())
        .fold(0.0, f32::max)
}

/// The elements of the block whose count and address are at `at`.
fn block(meta: &Metadata, at: u32, size: u32) -> tags::Result<&[u8]> {
    let head = meta.slice(at, 8)?;
    let (count, address) = (u32_at(head, 0), u32_at(head, 4));
    if count == 0 {
        return Ok(&[]);
    }
    meta.slice(address, u64::from(count) * u64::from(size))
}

/// The shaders' tag paths, each once, in order.
fn names(ctx: &Context, shaders: &[TagId]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in shaders {
        if let Some(name) = ctx.catalog.get(*id).and_then(|t| t.name.clone())
            && !out.contains(&name)
        {
            out.push(name);
        }
    }
    out
}

fn need(ctx: &Context, id: TagId) -> Option<Need> {
    let tag = ctx.catalog.get(id)?;
    Some(Need {
        group: code(tag.group),
        path: tag.name.clone()?,
    })
}

/// A tag group's four letters.
fn code(group: FourCC) -> String {
    String::from_utf8_lossy(&group.0).trim_end().to_string()
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floats(values: &[f32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn a_models_extents_are_its_compression_bounds() {
        let bytes = floats(&[-1.0, 2.0, 0.0, 0.5, -0.25, 0.75, 9.0, 9.0]);
        assert_eq!(spans(&bytes), Some([3.0, 0.5, 1.0]));
        // No record, no size, and bounds the wrong way round.
        assert_eq!(spans(&[]), None);
        assert_eq!(spans(&floats(&[1.0; 6])), None);
        assert_eq!(spans(&floats(&[2.0, 1.0, 0.0, 1.0, 0.0, 1.0])), None);
    }

    #[test]
    fn a_decal_is_as_wide_as_its_larger_radius() {
        assert_eq!(widest([0.5, 2.0]), 2.0);
        assert_eq!(widest([3.0, 0.0]), 3.0);
        assert_eq!(widest([f32::NAN, -1.0]), 0.0);
    }

    #[test]
    fn a_block_is_read_from_its_count_and_address() {
        let mut bytes = Vec::new();
        for word in [2u32, 0x1010, 0, 0, 7, 8] {
            bytes.extend(word.to_le_bytes());
        }
        let meta = Metadata::new(0x1000, bytes);
        let found = block(&meta, 0x1000, 4).expect("in bounds");
        assert_eq!((u32_at(found, 0), u32_at(found, 4)), (7, 8));
        assert!(block(&meta, 0x1008, 4).expect("empty").is_empty());
        assert!(block(&meta, 0x1000, 8).is_err());
    }

    #[test]
    fn an_infection_form_is_the_floods_whatever_its_side() {
        assert_eq!(team(INFECTION, 0), Team::Flood);
        assert_eq!(team(0, TEAM_FLOOD), Team::Flood);
        assert_eq!(team(0, TEAM_SENTINEL), Team::Sentinel);
        assert_eq!(team(0, 3), Team::Other);
    }

    #[test]
    fn levels_are_read_before_the_shared_maps() {
        let recipes = Recipes::built_in().expect("the committed file");
        let disc = ["shared", "zanzibar", "lockout", "mainmenu"];
        let all = || disc.iter().map(|m| m.to_string()).collect::<Vec<_>>();
        let read = in_order(all(), &recipes, &[]).expect("all of them");
        assert_eq!(read, ["lockout", "zanzibar", "shared", "mainmenu"]);
        assert_eq!(
            in_order(all(), &recipes, &["zanzibar".into()]).expect("one"),
            ["zanzibar"]
        );
        assert!(in_order(all(), &recipes, &["nowhere".into()]).is_err());
    }

    #[test]
    fn a_disc_that_does_not_read_says_so_and_counts_every_map() {
        let dir = std::env::temp_dir().join(format!("level-read-palettes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        for name in ["one", "two"] {
            std::fs::write(dir.join(format!("{name}.map")), b"no map").expect("written");
        }
        let source = MapSource::open(&dir).expect("a folder of maps");
        let steps = std::sync::Mutex::new(Vec::new());
        let ask = Ask {
            maps: &[],
            geometry: true,
            at_once: 1,
            turn: None,
            parts: None,
        };
        let found = read(&source, &ask, &|paths| paths.to_vec(), &|done, of, name| {
            steps
                .lock()
                .expect("one thread")
                .push((done, of, name.to_owned()));
        });
        let _ = std::fs::remove_dir_all(&dir);
        let why = found.err().expect("neither is a map").to_string();
        assert!(why.contains("one: ") && why.contains("two: "), "{why}");
        let steps = steps.into_inner().expect("done");
        let of: Vec<_> = steps
            .iter()
            .map(|(done, of, name)| (*done, *of, name.as_str()))
            .collect();
        assert_eq!(of, [(0, 2, ""), (1, 2, "one"), (2, 2, "two")]);
    }
}

#[cfg(test)]
mod part_tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_read_that_was_kept_is_not_done_again() {
        let dir = tempfile::tempdir().unwrap();
        let turns = AtomicUsize::new(0);
        let turn = |go: &mut dyn FnMut()| {
            turns.fetch_add(1, Ordering::Relaxed);
            go();
        };
        let ask = Ask { maps: &[], geometry: false, at_once: 1, turn: Some(&turn), parts: Some(dir.path()) };
        let read = Cell::new(0);
        let one = || {
            read.set(read.get() + 1);
            Ok(vec![1.5f32, 2.25])
        };
        for _ in 0..3 {
            assert_eq!(ask.part("lockout.tags", one).unwrap(), [1.5, 2.25]);
        }
        assert_eq!((read.get(), turns.load(Ordering::Relaxed)), (1, 1), "what is kept waits for no turn");
        assert!(ask.part::<u32>("broken", || bail!("it does not read")).is_err());
        assert_eq!(ask.part("broken", || Ok(3)).unwrap(), 3, "a failure is not kept");
    }
}

#[cfg(test)]
mod join_tests {
    use super::*;

    fn part(map: &str, path: &str) -> Part {
        let evidence = vec![Evidence::new(Kind::Scenery, "scen", path, map)];
        Part { map: map.into(), evidence, loose: Vec::new(), problems: vec![format!("{map}: a thing")] }
    }

    #[test]
    fn the_catalogue_is_the_same_whatever_order_the_maps_were_read_in() {
        let made = |parts: Vec<Part>| {
            let found = join(parts, &|paths| paths.to_vec()).expect("both have something");
            (found.maps, found.problems, serde_json::to_string(&found.catalogue).expect("it writes"))
        };
        let (a, b) = (("lockout", r"objects\crate"), ("shared", r"objects\barrel"));
        let one = made(vec![part(a.0, a.1), part(b.0, b.1)]);
        assert_eq!(one, made(vec![part(b.0, b.1), part(a.0, a.1)]));
        assert_eq!((one.0, one.1.len()), (2, 2));
        assert!(join(Vec::new(), &|paths| paths.to_vec()).is_err());
    }

    #[test]
    fn a_part_reads_as_it_was_kept() {
        let kept = part("lockout", r"objects\crate").to_bytes().expect("it writes");
        assert_eq!(Part::from_bytes(&kept).expect("the same version").to_bytes().expect("it writes"), kept);
        assert!(Part::from_bytes(b"[]").is_err());
        assert_ne!(part_key("a"), part_key("b"));
    }
}
