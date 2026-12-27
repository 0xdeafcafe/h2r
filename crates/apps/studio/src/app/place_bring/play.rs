//! What the level has from other maps, in a play copy
//! (docs/apps/studio/editor-scenario.md, "From another map"). The copy is
//! written without those placements: a map cannot name a tag it lacks. A
//! build over it then lays the tags in from the tag tree, as the package's
//! own build does, and puts the placements back where they were
//! (`Scenario::left_out_doc`). The document's own copies of the map's tags
//! (`TagDoc::copy_tag`) come the same way, each whole as it stands, and a
//! model brought in is made of its file again with its edits after it. The
//! level's own fog goes in after them, as its package's item has it.
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use ::content::fog_doc::{FogDoc, LevelFog};
use ::content::{creatures_doc, level_doc};
use ::content::package::{Header, Item, Kind, Lock, Manifest, Maps, PACKAGE_FORMAT, Package};
use ::content::store::write_atomic;
use ::tags::defs::fourcc_text;
use ::tags::repo::TagKey;
use ::workspace::assets::Takes;
use ::workspace::edits::key_text;
use ::workspace::{Loaded, Report, TagEdit, Target, edits_text};
use content_hash::Sha256;
use map::{Map, TagId};
use scenario_edit::Scenario;
use scenario_edit::marker_view::game_markers::record::tail_len;

use super::super::tag_doc::Brought;
use super::super::{App, creatures, edit_lines};
use super::Coming;

/// A tag the build over a play copy adds.
struct Add {
    group: String,
    path: String,
    what: What,
}

enum What {
    /// As the map `from` has it. `drive` is the Halo 2 vehicle whose
    /// physics it runs, when not its own.
    Taken { from: String, drive: Option<String> },
    /// All of it, in lines.
    Whole(TagEdit),
    /// The model of a mesh file, and what is changed in its tags.
    Mesh(Arc<[u8]>, Vec<TagEdit>),
}

/// The package the build over the copy is of. It is written nowhere.
const PACKAGE: &str = "brought";

/// The play copy `file`: its map, and the flag areas it keeps after that.
fn read_copy(file: &Path) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut map = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let tail = tail_len(&mut Cursor::new(&map), map.len() as u64) as usize;
    let areas = map.split_off(map.len() - tail);
    Ok((map, areas))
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
    let level = packages.iter().flat_map(|p| &p.package.manifest.items).any(|i| i.kind == Kind::Creatures);
    let (base, areas) = read_copy(file)?;
    let scope = ::workspace::scope_of_bytes(&base).ok_or_else(|| format!("{}: the header does not read", file.display()))?;
    let target = Target { name: map, scope };
    let built = ::workspace::build_map_settled(&base, packages, &target, strict, Some(&mut Takes(tree.to_owned())))?;
    if !built.report.added.is_empty() || (level && !built.report.changed.is_empty()) {
        write_copy(file, built.bytes, &areas)?;
    }
    Ok(built.report)
}

/// The package that adds `adds` and has `docs` of the level.
fn package(map: &str, adds: &[Add], docs: Vec<(Kind, String)>) -> Result<Loaded, String> {
    let mut items: Vec<Held> = Vec::new();
    for (n, add) in adds.iter().enumerate() {
        let source = format!("{n}/added.{}.yaml", add.group);
        let path = Some(add.path.clone());
        match &add.what {
            What::Taken { from, drive } => {
                let mut text = format!("take: '{from}'\n");
                if let Some(drive) = drive {
                    text += &format!("drive: '{drive}'\n");
                }
                items.push((Kind::Tag, source, path, text.into_bytes()));
            }
            What::Mesh(glb, edits) => {
                items.push((Kind::Model, format!("{n}/added.glb"), path, glb.to_vec()));
                for (k, edit) in edits.iter().enumerate() {
                    let lines = edits_text(std::slice::from_ref(edit))?.into_bytes();
                    items.push((Kind::Edits, format!("{n}/lines-{k}.yaml"), Some(edit.tag.clone()), lines));
                }
            }
            What::Whole(edit) => {
                items.push((Kind::Tag, source, path, b"fields: {}\n".to_vec()));
                let lines = edits_text(std::slice::from_ref(edit))?.into_bytes();
                items.push((Kind::Edits, format!("{n}/lines.yaml"), Some(edit.tag.clone()), lines));
            }
        }
    }
    for (kind, text) in docs {
        let source = if kind == Kind::Creatures { creatures_doc::file(map) } else { level_doc::file(map) };
        items.push((kind, source, None, text.into_bytes()));
    }
    of_items(map, items)
}

/// An item: its kind, the file it is of, the tag it names, and the file.
type Held = (Kind, String, Option<String>, Vec<u8>);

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
        let tags = rows.into_iter().filter_map(|(kind, i)| s.object_tag(kind, i)).map(|t| t.id);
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
        let placed = self.brought_placed();
        let flocks = self.session.creatures_doc().map_err(|e| format!("the flocks are not in this play copy: {e}"))?;
        if placed.is_empty() && flocks.is_none() {
            return Ok(None);
        }
        let what = |e: String| match (placed.is_empty(), flocks.is_some()) {
            (true, _) => format!("the flocks are not in this play copy: {e}"),
            (false, false) => format!("what the level has from other maps is not in this play copy: {e}"),
            (false, true) => format!("what the level has from other maps, and its flocks, are not in this play copy: {e}"),
        };
        let scenario = self.session.scenario().ok_or("no scenario is open")?;
        let mut copy = Map::open(file).map_err(|e| what(e.to_string()))?;
        let mut copy = Scenario::read(&mut copy).map_err(|e| what(e.to_string()))?;
        let doc = scenario.left_out_doc(&mut copy, map, &|id| placed.contains(&id)).map_err(|e| what(e.to_string()))?;
        let mut docs = Vec::new();
        if let Some(doc) = doc {
            docs.push((Kind::Level, doc.to_toml()?));
        }
        let count = flocks.as_ref().map(|d| d.flocks.len());
        if let Some(doc) = &flocks {
            docs.push((Kind::Creatures, doc.to_toml()?));
        }
        if docs.is_empty() {
            return Ok(None);
        }
        let coming: Vec<Coming> = self.place_bring.coming.iter().filter(|(id, _)| placed.contains(id)).map(|(_, c)| c.clone()).collect();
        let mut adds: Vec<Add> = coming
            .into_iter()
            .map(|c| {
                let drive = self.drive_of(&c.key).as_ref().map(key_text);
                Add { group: fourcc_text(c.key.group), path: c.key.path, what: What::Taken { from: c.from, drive } }
            })
            .collect();
        // A copy may name the ones made before it, so all of them go in.
        let copies = if placed.iter().any(|id| self.tags.copied(*id).is_some()) { self.tags.copies() } else { Vec::new() };
        let mut left = Vec::new();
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
            let (edit, skipped) = edit_lines::whole(&self.tags, id).ok_or_else(|| what(format!("{} does not read", tag.name)))?;
            left.extend(skipped);
            adds.push(Add { group: fourcc_text(tag.group), path: tag.name.clone(), what: What::Whole(edit) });
        }
        let package = package(map, &adds, docs)?;
        let report = build_over(file, map, &[package], &BTreeSet::from([PACKAGE.to_owned()]), &self.tags_root()).map_err(what)?;
        let mut said = Vec::new();
        if !adds.is_empty() {
            said.push(format!("{} tags the map does not hold", report.added.len()));
        }
        if let Some(n) = count {
            said.push(format!("{n} flock{}", if n == 1 { "" } else { "s" }));
        }
        let mut said = format!("{} {} in the play copy", said.join(" and "), if said.len() == 1 && count == Some(1) { "is" } else { "are" });
        if let Some(first) = left.first() {
            said.push_str(&format!(", {} of the tags' fields are not ({first})", left.len()));
        }
        Ok(Some(said))
    }
}
