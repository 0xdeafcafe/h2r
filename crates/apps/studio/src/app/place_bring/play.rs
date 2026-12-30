//! What the level has from other maps, in a play copy
//! (docs/apps/studio/editor-scenario.md, "From another map"). The copy is
//! written without those placements: a map cannot name a tag it lacks. A
//! build over it then lays the tags in from the tag tree, as the package's
//! own build does, and puts the placements back where they were
//! (`Scenario::left_out_doc`). The document's own copies of the map's tags
//! (`TagDoc::copy_tag`) come the same way, each whole as it stands, and a
//! model brought in is made of its file again with its edits after it. A
//! structure that names a copy is told so then too. The level's own fog goes
//! in after them, as its package's item has it. A map saved as a file or a map
//! package of its own, or exported, gets all of it by the same build
//! ([`App::with_copies`]), and so are the tags of its new lights and the plants
//! of a map made here laid in it.
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ::content::fog_doc::{FogDoc, LevelFog};
use ::content::plants_doc::{self, Plants, PlantsDoc};
use ::content::{creatures_doc, creatures_doc::CreaturesDoc, level_doc};
use ::content::package::{Header, Item, Kind, Lock, Manifest, Maps, PACKAGE_FORMAT, Package};
use ::content::store::write_atomic;
use ::tags::defs::fourcc_text;
use ::tags::repo::TagKey;
use ::workspace::assets::Takes;
use ::workspace::edits::key_text;
use ::workspace::{Loaded, Report, SetLine, TagEdit, Target, edits_text};
use content_hash::Sha256;
use map::{Map, TagId};
use scenario_edit::marker_view::game_markers::record::tail_len;
use scenario_edit::{SaveJob, Scenario};
use serde_json::json;

use super::super::tag_doc::Brought;
use super::super::environment::level_docs::is_made_here;
use super::super::{App, creatures, edit_lines, plants};
use super::Coming;

/// A tag the build over a play copy adds.
struct Add {
    group: String,
    path: String,
    what: What,
}

enum What {
    /// As the map `from` has it.
    Taken { from: String },
    /// All of it, in lines.
    Whole(TagEdit),
    /// The source of a tag a package would have added: a new light's.
    Source(String),
    /// The model of a mesh file, and what is changed in its tags.
    Mesh(Arc<[u8]>, Vec<TagEdit>),
}

/// The package the build over the copy is of. It is written nowhere.
const PACKAGE: &str = "brought";

/// The bytes of a map's file: the map, and the flag areas kept after it.
fn split(mut map: Vec<u8>) -> (Vec<u8>, Vec<u8>) {
    let tail = tail_len(&mut Cursor::new(&map), map.len() as u64) as usize;
    let areas = map.split_off(map.len() - tail);
    (map, areas)
}

/// The play copy `file`, as [`split`].
fn read_copy(file: &Path) -> Result<(Vec<u8>, Vec<u8>), String> {
    std::fs::read(file).map(split).map_err(|e| format!("{}: {e}", file.display()))
}

/// The map `built` as the play copy `file`, with its flag areas after it.
fn write_copy(file: &Path, mut built: Vec<u8>, areas: &[u8]) -> Result<(), String> {
    built.extend_from_slice(areas);
    write_atomic(file, &built).map_err(|e| format!("{}: {e}", file.display()))
}

/// `packages` built over the play copy `file` of `map`, other maps' tags
/// read from `tree`. `strict` are the ones that stop it when they are
/// refused; the copy is then as it was, and so it is when nothing was added,
/// but for a build with a `level` of its own to put in. The flag areas a copy
/// keeps after its map stay.
pub(in crate::app) fn build_over(
    file: &Path,
    map: &str,
    packages: &[Loaded],
    strict: &BTreeSet<String>,
    tree: &Path,
) -> Result<Report, String> {
    let (base, areas) = read_copy(file)?;
    let (built, report) = build_onto(&base, map, packages, strict, tree).map_err(|e| format!("{}: {e}", file.display()))?;
    if let Some(built) = built {
        write_copy(file, built, &areas)?;
    }
    Ok(report)
}

/// [`build_over`] on the bytes `base` of a map: what it built, when that is
/// another map.
fn build_onto(
    base: &[u8],
    map: &str,
    packages: &[Loaded],
    strict: &BTreeSet<String>,
    tree: &Path,
) -> Result<(Option<Vec<u8>>, Report), String> {
    let level = packages.iter().flat_map(|p| &p.package.manifest.items).any(|i| matches!(i.kind, Kind::Creatures | Kind::Plants));
    let scope = ::workspace::scope_of_bytes(base).ok_or("the header does not read")?;
    let target = Target { name: map, scope };
    let built = ::workspace::build_map_settled(base, packages, &target, strict, Some(&mut Takes(tree.to_owned())))?;
    // Plants are in a structure, which is not among the changed tags.
    let other = !built.report.added.is_empty() || (level && (!built.report.changed.is_empty() || built.bytes != base));
    Ok((other.then_some(built.bytes), built.report))
}

/// The package that adds `adds`, changes `lines` of tags the map has and has
/// `docs` of the level. Every tag comes before the first edit: one copy may
/// name another made after it.
fn package(map: &str, adds: &[Add], lines: &[TagEdit], docs: Vec<(Kind, String)>) -> Result<Loaded, String> {
    let mut items: Vec<Held> = Vec::new();
    let mut edits: Vec<Held> = Vec::new();
    for (n, add) in adds.iter().enumerate() {
        let source = format!("{n}/added.{}.yaml", add.group);
        let path = Some(add.path.clone());
        match &add.what {
            What::Taken { from } => items.push((Kind::Tag, source, path, format!("take: '{from}'\n").into_bytes())),
            What::Mesh(glb, own) => {
                items.push((Kind::Model, format!("{n}/added.glb"), path, glb.to_vec()));
                for (k, edit) in own.iter().enumerate() {
                    edits.push(lines_item(format!("{n}/lines-{k}.yaml"), edit)?);
                }
            }
            What::Source(text) => items.push((Kind::Tag, source, path, text.clone().into_bytes())),
            What::Whole(edit) => {
                items.push((Kind::Tag, source, path, b"fields: {}\n".to_vec()));
                edits.push(lines_item(format!("{n}/lines.yaml"), edit)?);
            }
        }
    }
    items.append(&mut edits);
    for (n, edit) in lines.iter().enumerate() {
        items.push(lines_item(format!("map/lines-{n}.yaml"), edit)?);
    }
    for (kind, text) in docs {
        let source = match kind {
            Kind::Creatures => creatures_doc::file(map),
            Kind::Plants => plants_doc::file(map),
            _ => level_doc::file(map),
        };
        items.push((kind, source, None, text.into_bytes()));
    }
    of_items(map, items)
}

/// An item: its kind, the file it is of, the tag it names, and the file.
type Held = (Kind, String, Option<String>, Vec<u8>);

fn lines_item(source: String, edit: &TagEdit) -> Result<Held, String> {
    let lines = edits_text(std::slice::from_ref(edit))?.into_bytes();
    Ok((Kind::Edits, source, Some(edit.tag.clone()), lines))
}

/// What a build adds to the bytes of a map that was written without it.
struct Bring {
    map: String,
    /// The level as it is open.
    level: Scenario,
    /// The tags the build adds for its placements.
    placed: BTreeSet<TagId>,
    adds: Vec<Add>,
    /// What the level's structures name of them.
    lines: Vec<TagEdit>,
    flocks: Option<CreaturesDoc>,
    /// The plants of a map made here, when it has others.
    plants: Option<PlantsDoc>,
    tree: PathBuf,
}

impl Bring {
    /// Put it in the file `base` of the map: the file with it, and how many
    /// tags came. `None` when there is nothing to put.
    fn into_map(&self, base: Vec<u8>) -> Result<Option<(Vec<u8>, usize)>, String> {
        let (base, areas) = split(base);
        let mut copy = {
            let mut held = Map::from_reader(Cursor::new(base.as_slice())).map_err(|e| e.to_string())?;
            Scenario::read(&mut held).map_err(|e| e.to_string())?
        };
        let doc = self.level.left_out_doc(&mut copy, &self.map, &|id| self.placed.contains(&id)).map_err(|e| e.to_string())?;
        let mut docs = Vec::new();
        if let Some(doc) = doc {
            docs.push((Kind::Level, doc.to_toml()?));
        }
        if let Some(doc) = &self.flocks {
            docs.push((Kind::Creatures, doc.to_toml()?));
        }
        if let Some(doc) = &self.plants {
            docs.push((Kind::Plants, doc.to_toml()?));
        }
        if docs.is_empty() && self.lines.is_empty() {
            return Ok(None);
        }
        let package = package(&self.map, &self.adds, &self.lines, docs)?;
        let (built, report) = build_onto(&base, &self.map, &[package], &BTreeSet::from([PACKAGE.to_owned()]), &self.tree)?;
        let mut out = built.unwrap_or(base);
        out.extend_from_slice(&areas);
        Ok(Some((out, report.added.len())))
    }

    /// The numbers the tags of its placements have in the map `built`, by
    /// those they have in the open level: a build gives a tag the next free one.
    fn numbers_in(&self, built: &[u8]) -> Result<BTreeMap<u32, u32>, String> {
        let held = Map::from_reader(Cursor::new(built)).map_err(|e| e.to_string())?;
        let there: BTreeMap<_, _> = held.tags().iter().filter_map(|t| Some(((t.group.0, t.name.as_ref()?.to_ascii_lowercase()), t.id.0))).collect();
        let number = |id: &TagId| {
            let tag = self.level.tags.get(id)?;
            let key = (tag.group.0, tag.name.as_ref()?.to_ascii_lowercase());
            Some((id.0, *there.get(&key)?))
        };
        Ok(self.placed.iter().filter_map(number).collect())
    }
}

/// What the World's picture gets of what the level places and its map lacks
/// ([`App::brought_to_draw`]), to be put in a copy of the level on any thread.
pub(crate) struct ToDraw(Bring);

impl ToDraw {
    /// Put it in the copy `file`, which no one has read yet. The numbers its
    /// tags have there, by those the open level places them by. The copy is as
    /// it was when this fails.
    pub(crate) fn into_copy(&self, file: &Path) -> Result<BTreeMap<u32, u32>, String> {
        let said = |e: String| format!("what the map does not hold is not drawn: {e}");
        let copy = std::fs::read(file).map_err(|e| said(format!("{}: {e}", file.display())))?;
        let Some((built, _)) = self.0.into_map(copy).map_err(said)? else { return Ok(BTreeMap::new()) };
        let there = self.0.numbers_in(&built).map_err(said)?;
        std::fs::write(file, &built).map_err(|e| said(format!("{}: {e}", file.display())))?;
        Ok(there)
    }
}

fn of_items(map: &str, held: Vec<Held>) -> Result<Loaded, String> {
    let mut files = BTreeMap::new();
    let mut items = Vec::new();
    for (kind, source, tag, held) in held {
        items.push(Item {
            kind,
            source: Some(source.clone()),
            inputs: Vec::new(),
            tag,
            maps: Maps::Names(vec![map.to_owned()]),
            replaces: None,
            was: None,
            like: None,
            preset: None,
        });
        files.insert(source, held);
    }
    let info = Header {
        format: PACKAGE_FORMAT,
        id: PACKAGE.into(),
        name: "What the level has beside its placements".into(),
        description: None,
        image: None,
        requires: Vec::new(),
        after: Vec::new(),
        features: Vec::new(),
        built_from_disc: false,
        space: None,
        holds: Vec::new(),
    };
    let lock = Lock::new(files.iter().map(|(n, b)| (n.clone(), Sha256::of(b))).collect());
    let package = Package::new(Manifest { package: info, credit: Default::default(), items }, lock).map_err(|e| e.to_string())?;
    Ok(Loaded { package, files })
}

impl App {
    /// The tags of other maps, and the document's own copies, that the
    /// level places or has flocks of, which a
    /// play copy is written without ([`Self::brought_into`] puts them in).
    pub(crate) fn brought_placed(&self) -> BTreeSet<TagId> {
        let Some(s) = self.session.scenario() else { return BTreeSet::new() };
        let rows = s.left_out_of_play();
        let tags = rows.into_iter().flat_map(|(kind, i)| s.placed_tags(kind, i)).map(|t| t.id);
        let mut out: BTreeSet<TagId> = tags.filter(|id| self.place_bring.coming.contains_key(id) || self.tags.copied(*id).is_some()).collect();
        let flocks = self.session.flocks();
        out.extend(self.place_bring.coming.iter().filter(|(_, c)| creatures::file::uses(flocks, &c.key)).map(|(id, _)| *id));
        let copy = |id: &TagId| {
            let tag = self.tags.tag(*id)?;
            Some(TagKey { group: tag.group, path: tag.name.clone() })
        };
        let copies = self.tags.copies().into_iter().map(|(id, _)| id);
        out.extend(copies.filter(|id| copy(id).is_some_and(|key| creatures::file::uses(flocks, &key))));
        out
    }

    /// [`Self::brought_placed`], and the sets of the plants laid: what the
    /// World's picture needs that the level's map lacks.
    pub(crate) fn brought_to_see(&self) -> BTreeSet<TagId> {
        let mut out = self.brought_placed();
        out.extend(self.sets_to_come(self.session.plants()));
        out
    }

    /// What is changed in the tags `mesh` was made into: what the packages
    /// have for `map`, then what is not saved yet.
    fn edits_of_mesh(&self, mesh: &Brought, map: &str) -> Vec<TagEdit> {
        let own: Vec<String> = mesh.tags.iter().filter_map(|(_, _, id)| edit_lines::tag_ref(&self.tags, *id)).collect();
        let saved = self.stack_packages().into_iter().filter_map(|pkg| self.patches_read(&pkg).ok()).flatten();
        let saved = saved.filter(|p| p.on && p.reaches(map, None) && !(p.set.is_empty() && p.block.is_empty()) && own.iter().any(|t| t.eq_ignore_ascii_case(&p.tag)));
        let mut out: Vec<TagEdit> = saved.map(|p| TagEdit { tag: p.tag, was: None, block: p.block, set: p.set }).collect();
        out.extend(mesh.tags.iter().filter_map(|(_, _, id)| edit_lines::of_tag(&self.tags, *id)));
        out
    }

    /// [`Self::brought_into`], said: a copy that could not have them plays
    /// without.
    pub(crate) fn brought_to_play(&mut self, file: &Path, map: &str) {
        match self.brought_into(file, map) {
            Ok(Some(said)) => self.info(said),
            Ok(None) => {}
            Err(why) => self.notice(why),
        }
    }

    /// The level's own fog in the play copy `file` of `map`, as its package's
    /// build writes it, saved or not. A copy that could not have it plays with
    /// the fog the level came with.
    pub(crate) fn fog_to_play(&mut self, file: &Path, map: &str) {
        let done = self.fog_into(file, map);
        self.fog.in_play = self.session.fog().cloned();
        match done {
            Ok(skipped) => skipped.into_iter().for_each(|why| self.notice(why)),
            Err(why) => self.notice(format!("the level's fog is not in this play copy: {why}")),
        }
    }

    /// Answers what of it the build left out, and why. A map made here has its
    /// last build's mist in it, and takes the mist it has now as its next
    /// build would.
    pub(crate) fn fog_into(&self, file: &Path, map: &str) -> Result<Vec<String>, String> {
        let level = self.session.scenario().ok_or("no map is open")?;
        let own = &self.pairing.environment.own;
        let (fog, mut left) = if own.made_here() {
            let (mist, left) = starter_map::fog::at_hour(level.fog(), self.tag_hour());
            (LevelFog { mist, ..LevelFog::default() }, left)
        } else {
            (level.fog().clone(), Vec::new())
        };
        if fog.is_empty() && own.built_mist().is_none() {
            return Ok(left);
        }
        let doc = FogDoc { map: map.to_owned(), scenario: level.level_tag().map_err(|e| e.to_string())?, fog };
        let (base, areas) = read_copy(file)?;
        if let Some(built) = ::workspace::lay_fog(&base, &doc)? {
            left.extend(built.report.skipped);
            write_copy(file, built.bytes, &areas)?;
        }
        Ok(left)
    }

    /// Put what the level has from other maps, and its flocks, into the play
    /// copy `file` of `map`, which was written without. `None` when it has
    /// nothing; the copy is as it was when this fails.
    pub fn brought_into(&mut self, file: &Path, map: &str) -> Result<Option<String>, String> {
        let mut placed = self.brought_placed();
        let flocks = self.session.creatures_doc().map_err(|e| format!("the flocks are not in this play copy: {e}"))?;
        let lines = self.structure_lines();
        let plants = match self.session.scenario() {
            Some(level) => self.plants_to_lay(level).map_err(|e| format!("the plants are not in this play copy: {e}"))?,
            None => None,
        };
        placed.extend(self.sets_to_come(plants.as_ref().map(|d| &d.plants)));
        if placed.is_empty() && lines.is_empty() && flocks.is_none() && plants.is_none() {
            return Ok(None);
        }
        let none = placed.is_empty() && lines.is_empty();
        let count = flocks.as_ref().map(|d| d.flocks.len());
        let what = |e: String| match (none, count.is_some()) {
            (true, false) => format!("the plants are not in this play copy: {e}"),
            (true, true) => format!("the flocks are not in this play copy: {e}"),
            (false, false) => format!("the tags the map does not hold are not in this play copy: {e}"),
            (false, true) => format!("the tags the map does not hold, and the flocks, are not in this play copy: {e}"),
        };
        let (tags, left) = self.bring_of(map, placed, lines).map_err(what)?;
        let bring = Bring { flocks, plants, ..tags };
        let laid = bring.plants.as_ref().map(|d| d.plants.count());
        let copy = std::fs::read(file).map_err(|e| what(format!("{}: {e}", file.display())))?;
        let Some((built, added)) = bring.into_map(copy).map_err(what)? else { return Ok(None) };
        write_atomic(file, &built).map_err(|e| what(format!("{}: {e}", file.display())))?;
        let mut said = Vec::new();
        if !bring.adds.is_empty() {
            said.push(format!("{added} tags the map does not hold"));
        }
        if let Some(n) = count {
            said.push(format!("{n} flock{}", if n == 1 { "" } else { "s" }));
        }
        if let Some(n) = laid {
            said.push(plants::words(n));
        }
        let mut said = format!("{} {} in the play copy", said.join(" and "), if said.len() == 1 && (count == Some(1) || laid == Some(1)) { "is" } else { "are" });
        if let Some(first) = left.first() {
            said.push_str(&format!(", {} of the tags' fields are not ({first})", left.len()));
        }
        Ok(Some(said))
    }

    /// What a build over a copy of the level adds for the tags `placed` that
    /// it was written without, and for `lines` of its structures, with what of
    /// the document's copies no line says.
    fn bring_of(&self, map: &str, placed: BTreeSet<TagId>, lines: Vec<TagEdit>) -> Result<(Bring, Vec<String>), String> {
        let mut adds = self.takes_to_add(&placed);
        let mut left = Vec::new();
        if !lines.is_empty() || placed.iter().any(|id| self.tags.copied(*id).is_some()) {
            let (copies, not) = self.copies_to_add(map)?;
            adds.extend(copies);
            left = not;
        }
        let level = self.session.scenario().ok_or("no level is open")?.clone();
        let bring = Bring { map: map.to_owned(), level, placed, adds, lines, flocks: None, plants: None, tree: self.tags_root() };
        Ok((bring, left))
    }

    /// What the level places that its map lacks, for the World's picture:
    /// `None` when that is nothing. The flocks are not in it, nor where the
    /// plants stand: the picture is told of those itself.
    pub(crate) fn brought_to_draw(&mut self) -> Result<Option<ToDraw>, String> {
        let (placed, lines) = (self.brought_to_see(), self.structure_lines());
        if placed.is_empty() && lines.is_empty() {
            return Ok(None);
        }
        let map = self.session.map_name().ok_or("no level is open")?.to_owned();
        let (bring, left) = self.bring_of(&map, placed, lines)?;
        if let Some(first) = left.first() {
            self.log_only(format!("{} fields of the tags the map does not hold are not in the level's picture ({first})", left.len()));
        }
        Ok(Some(ToDraw(bring)))
    }

    /// The takes of the tags to come among `placed`, for a build to add.
    fn takes_to_add(&self, placed: &BTreeSet<TagId>) -> Vec<Add> {
        let coming = self.place_bring.coming.iter().filter(|(id, _)| placed.contains(id));
        coming
            .map(|(_, c)| Add {
                group: fourcc_text(c.key.group),
                path: c.key.path.clone(),
                what: What::Taken { from: c.from.clone() },
            })
            .collect()
    }

    /// The tags to come that `plants` are of.
    fn sets_to_come(&self, plants: Option<&Plants>) -> BTreeSet<TagId> {
        let sets: Vec<&str> = plants.into_iter().flat_map(|p| &p.0).map(|s| s.set.as_str()).collect();
        let is_laid = |c: &Coming| {
            let set = key_text(&c.key);
            sets.iter().any(|s| s.eq_ignore_ascii_case(&set))
        };
        self.place_bring.coming.iter().filter(|(_, c)| is_laid(c)).map(|(id, _)| *id).collect()
    }

    /// Every copy of the document, for a build to add, with what of them no
    /// line says. All of them go in where one does: a copy may name the
    /// others.
    fn copies_to_add(&self, map: &str) -> Result<(Vec<Add>, Vec<String>), String> {
        let copies = self.tags.copies();
        let (mut adds, mut left) = (Vec::new(), Vec::new());
        // A model of a file comes first: the copies name it.
        for mesh in copies.iter().filter_map(|(id, _)| self.tags.brought_as(*id).filter(|m| m.model() == Some(*id))) {
            let edits = self.edits_of_mesh(mesh, map);
            adds.push(Add { group: "hlmt".into(), path: mesh.path.clone(), what: What::Mesh(mesh.glb.clone(), edits) });
        }
        for (id, _) in copies {
            if self.tags.brought_as(id).is_some() {
                continue;
            }
            let Some(tag) = self.tags.tag(id) else { continue };
            let (edit, skipped) = edit_lines::whole(&self.tags, id).ok_or_else(|| format!("{} does not read", tag.name))?;
            left.extend(skipped);
            adds.push(Add { group: fourcc_text(tag.group), path: tag.name.clone(), what: What::Whole(edit) });
        }
        Ok((adds, left))
    }

    /// The fields of the level's structures that name a copy
    /// (`app/own_tags.rs`): the map's own writer leaves them as they were,
    /// and the build that adds the copies names them.
    fn structure_lines(&self) -> Vec<TagEdit> {
        let copies = self.tags.copies();
        if copies.is_empty() {
            return Vec::new();
        }
        let index = self.tags.reverse_index(self.session.scenario().map(|s| s.tag));
        let mut out: BTreeMap<String, Vec<SetLine>> = BTreeMap::new();
        for (id, _) in copies {
            let Some(name) = edit_lines::tag_ref(&self.tags, id) else { continue };
            for (from, path) in index.names(id) {
                let structure = self.tags.tag(*from).filter(|t| t.group.0 == *b"sbsp");
                let Some(structure) = structure.and_then(|t| edit_lines::tag_ref(&self.tags, t.id)) else { continue };
                if let Ok(line) = SetLine::from_json(path, &json!(name)) {
                    out.entry(structure).or_default().push(line);
                }
            }
        }
        out.into_iter().map(|(tag, set)| TagEdit { tag, was: None, block: Vec::new(), set }).collect()
    }

    /// `job`, a save of the open map as a file or a map package of its own,
    /// with the document's copies, the tags of its new lights, what it places
    /// of other maps and, on a map made here, its plants: a map's writer adds
    /// no tag, so a build over what it wrote puts them in, with the placements
    /// and the structures that name them. The job as it is when the level has none, and when it places
    /// something else the map lacks: that is refused by its name.
    pub(in crate::app) fn with_copies(&self, job: SaveJob) -> Result<SaveJob, String> {
        // Its plants are saved with it, whether or not they changed.
        let job = if is_made_here(self) { job.with_plants() } else { job };
        let level = job.level();
        let copies: BTreeSet<TagId> = self.tags.copies().into_iter().map(|(id, _)| id).collect();
        let rows = level.expected_rows().into_iter().flat_map(|(kind, i)| level.placed_tags(kind, i));
        let mut placed: BTreeSet<TagId> = rows.map(|t| t.id).filter(|id| level.is_expected(*id)).collect();
        let plants = self.plants_to_lay(level)?;
        placed.extend(self.sets_to_come(plants.as_ref().map(|d| &d.plants)));
        let lights = self.own_lights(&placed);
        let lines = self.structure_lines();
        // A palette may still list one that was given back.
        let listed = level.blocks.iter().flat_map(|b| &b.palette).any(|t| level.is_expected(t.id));
        let light = |id: &TagId| lights.iter().any(|(own, ..)| own == id);
        let known = |id: &TagId| copies.contains(id) || light(id) || self.place_bring.coming.contains_key(id);
        let nothing = placed.is_empty() && lines.is_empty() && plants.is_none();
        if !placed.iter().all(known) || (nothing && !listed) {
            return Ok(job);
        }
        let map = self.session.map_name().ok_or("no map is open")?.to_owned();
        let (mut adds, mut left) = (self.takes_to_add(&placed), Vec::new());
        let new_light = |(_, key, text): (TagId, TagKey, String)| Add { group: fourcc_text(key.group), path: key.path, what: What::Source(text) };
        if !lines.is_empty() || !placed.is_disjoint(&copies) {
            let (own, not) = self.copies_to_add(&map)?;
            adds.extend(own);
            left = not;
        }
        // After the copies: a light may name one.
        adds.extend(lights.into_iter().map(new_light));
        if let Some(first) = left.first() {
            return Err(format!("{} of the map's own tags' fields can't be written, so nothing was saved: {first}", left.len()));
        }
        let level = level.clone();
        let bring = Bring { map, level, placed, adds, lines, flocks: None, plants, tree: self.tags_root() };
        Ok(job.with_finish(Arc::new(move |bytes: Vec<u8>| -> Result<Vec<u8>, String> {
            if nothing {
                return Ok(bytes);
            }
            let built = bring.into_map(bytes)?.ok_or("what the map does not hold did not go in")?;
            Ok(built.0)
        })))
    }
}
