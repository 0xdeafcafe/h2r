//! What the level has from other maps, in a play copy
//! (docs/apps/studio/editor-scenario.md, "From another map"). The copy is
//! written without those placements: a map cannot name a tag it lacks. A
//! build over it then lays the tags in from the tag tree, as the package's
//! own build does, and puts the placements back where they were
//! (`Scenario::left_out_doc`). The document's own copies of the map's tags
//! (`TagDoc::copy_tag`) come the same way, each whole as it stands.
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::Path;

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
}

/// The package the build over the copy is of. It is written nowhere.
const PACKAGE: &str = "brought";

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
    let at = |e: std::io::Error| format!("{}: {e}", file.display());
    let copy = std::fs::read(file).map_err(at)?;
    let tail = tail_len(&mut Cursor::new(&copy), copy.len() as u64) as usize;
    let (base, areas) = copy.split_at(copy.len() - tail);
    let scope = ::workspace::scope_of_bytes(base).ok_or_else(|| format!("{}: the header does not read", file.display()))?;
    let target = Target { name: map, scope };
    let mut built = ::workspace::build_map_settled(base, packages, &target, strict, Some(&mut Takes(tree.to_owned())))?;
    let level = |p: &Loaded| p.package.manifest.items.iter().any(|i| i.kind == Kind::Creatures);
    if !built.report.added.is_empty() || (packages.iter().any(level) && !built.report.changed.is_empty()) {
        built.bytes.extend_from_slice(areas);
        write_atomic(file, &built.bytes).map_err(at)?;
    }
    Ok(built.report)
}

/// The package that adds `adds` and has `docs` of the level.
fn package(map: &str, adds: &[Add], docs: Vec<(Kind, String)>) -> Result<Loaded, String> {
    let maps = || Maps::Names(vec![map.to_owned()]);
    let item = |kind: Kind, source: &str, tag: Option<String>| Item {
        kind,
        source: Some(source.to_owned()),
        inputs: Vec::new(),
        tag,
        maps: maps(),
        replaces: None,
        was: None,
        like: None,
        preset: None,
    };
    let mut files = BTreeMap::new();
    let mut items = Vec::new();
    for (n, add) in adds.iter().enumerate() {
        let source = format!("{n}/added.{}.yaml", add.group);
        items.push(item(Kind::Tag, &source, Some(add.path.clone())));
        match &add.what {
            What::Taken { from, drive } => {
                let mut text = format!("take: '{from}'\n");
                if let Some(drive) = drive {
                    text += &format!("drive: '{drive}'\n");
                }
                files.insert(source, text.into_bytes());
            }
            What::Whole(edit) => {
                files.insert(source, b"fields: {}\n".to_vec());
                let lines = format!("{n}/lines.yaml");
                items.push(item(Kind::Edits, &lines, Some(edit.tag.clone())));
                files.insert(lines, edits_text(std::slice::from_ref(edit))?.into_bytes());
            }
        }
    }
    for (kind, text) in docs {
        let source = if kind == Kind::Creatures { creatures_doc::file(map) } else { level_doc::file(map) };
        items.push(item(kind, &source, None));
        files.insert(source, text.into_bytes());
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

    /// [`Self::brought_into`], said: a copy that could not have them plays
    /// without.
    pub(crate) fn brought_to_play(&mut self, file: &Path, map: &str) {
        match self.brought_into(file, map) {
            Ok(Some(said)) => self.info(said),
            Ok(None) => {}
            Err(why) => self.notice(why),
        }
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
        for (id, _) in copies {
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
