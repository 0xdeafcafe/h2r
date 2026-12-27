//! What the level has from other maps, in a play copy
//! (docs/apps/studio/editor-scenario.md, "From another map"). The copy is
//! written without those placements: a map cannot name a tag it lacks. A
//! build over it then lays the tags in from the tag tree, as the package's
//! own build does, and puts the placements back where they were
//! (`Scenario::left_out_doc`). The level's own fog goes in the same way, as
//! its package's item has it.
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::Path;

use ::content::fog_doc::{self, FogDoc};
use ::content::level_doc;
use ::content::package::{Header, Item, Kind, Lock, Manifest, Maps, PACKAGE_FORMAT, Package};
use ::content::store::write_atomic;
use ::tags::defs::fourcc_text;
use ::workspace::assets::Takes;
use ::workspace::{Loaded, Report, Target};
use content_hash::Sha256;
use map::{Map, TagId};
use scenario_edit::Scenario;
use scenario_edit::marker_view::game_markers::record::tail_len;

use super::super::App;

/// The package the build over the copy is of. It is written nowhere.
const PACKAGE: &str = "brought";
/// The one the level's own fog is of.
const FOG: &str = "level-fog";

/// `packages` built over the play copy `file` of `map`, other maps' tags
/// read from `tree`. `strict` are the ones that stop it when they are
/// refused; the copy is then as it was, and so it is when nothing was added.
/// The flag areas a copy keeps after its map stay.
pub(in crate::app) fn build_over(
    file: &Path,
    map: &str,
    packages: &[Loaded],
    strict: &BTreeSet<String>,
    tree: &Path,
) -> Result<Report, String> {
    build_when(file, map, packages, strict, tree, |report| !report.added.is_empty())
}

/// [`build_over`], where `writes` says whether the copy takes what was built.
fn build_when(
    file: &Path,
    map: &str,
    packages: &[Loaded],
    strict: &BTreeSet<String>,
    tree: &Path,
    writes: impl FnOnce(&Report) -> bool,
) -> Result<Report, String> {
    let at = |e: std::io::Error| format!("{}: {e}", file.display());
    let copy = std::fs::read(file).map_err(at)?;
    let tail = tail_len(&mut Cursor::new(&copy), copy.len() as u64) as usize;
    let (base, areas) = copy.split_at(copy.len() - tail);
    let scope = ::workspace::scope_of_bytes(base).ok_or_else(|| format!("{}: the header does not read", file.display()))?;
    let target = Target { name: map, scope };
    let mut built = ::workspace::build_map_settled(base, packages, &target, strict, Some(&mut Takes(tree.to_owned())))?;
    if writes(&built.report) {
        built.bytes.extend_from_slice(areas);
        write_atomic(file, &built.bytes).map_err(at)?;
    }
    Ok(built.report)
}

/// The package that adds `takes`, each a tag's group, its path and the map
/// it is taken from, and has the level `doc`.
fn package(map: &str, takes: &[(String, String, String)], doc: String) -> Result<Loaded, String> {
    let taken = |(n, (group, path, from)): (usize, &(String, String, String))| {
        (Kind::Tag, format!("{n}/taken.{group}.yaml"), Some(path.clone()), format!("take: '{from}'\n"))
    };
    let mut items: Vec<Held> = takes.iter().enumerate().map(taken).collect();
    items.push((Kind::Level, level_doc::file(map), None, doc));
    of_items(PACKAGE, "What the level has from other maps", map, items)
}

/// An item: its kind, the file it is of, the tag it names, and the file.
type Held = (Kind, String, Option<String>, String);

fn of_items(id: &str, name: &str, map: &str, held: Vec<Held>) -> Result<Loaded, String> {
    let mut files = BTreeMap::new();
    let mut items = Vec::new();
    for (kind, source, tag, text) in held {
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
        files.insert(source, text.into_bytes());
    }
    let info = Header {
        format: PACKAGE_FORMAT,
        id: id.into(),
        name: name.into(),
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
    /// The tags of other maps the level places, which a play copy is
    /// written without ([`Self::brought_into`] puts them in).
    pub(crate) fn brought_placed(&self) -> BTreeSet<TagId> {
        let Some(s) = self.session.scenario() else { return BTreeSet::new() };
        let rows = s.left_out_of_play();
        let tags = rows.into_iter().filter_map(|(kind, i)| s.object_tag(kind, i)).map(|t| t.id);
        tags.filter(|id| self.place_bring.coming.contains_key(id)).collect()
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

    /// Answers what of it the build left out, and why.
    fn fog_into(&self, file: &Path, map: &str) -> Result<Vec<String>, String> {
        let doc = self.session.fog_doc().map_err(|e| e.to_string())?;
        let Some(doc) = doc else { return Ok(Vec::new()) };
        let doc = FogDoc { map: map.to_owned(), ..doc };
        let item = (Kind::Fog, fog_doc::file(map), None, doc.to_toml()?);
        let package = of_items(FOG, "The level's own fog", map, vec![item])?;
        let strict = BTreeSet::from([FOG.to_owned()]);
        let writes = |r: &Report| !r.added.is_empty() || !r.changed.is_empty();
        Ok(build_when(file, map, &[package], &strict, &self.tags_root(), writes)?.skipped)
    }

    /// Put what the level has from other maps into the play copy `file` of
    /// `map`, which was written without. `None` when it has nothing; the
    /// copy is as it was when this fails.
    pub fn brought_into(&self, file: &Path, map: &str) -> Result<Option<String>, String> {
        let placed = self.brought_placed();
        if placed.is_empty() {
            return Ok(None);
        }
        let what = |e: String| format!("what the level has from other maps is not in this play copy: {e}");
        let scenario = self.session.scenario().ok_or("no scenario is open")?;
        let mut copy = Map::open(file).map_err(|e| what(e.to_string()))?;
        let mut copy = Scenario::read(&mut copy).map_err(|e| what(e.to_string()))?;
        let doc = scenario.left_out_doc(&mut copy, map, &|id| placed.contains(&id)).map_err(|e| what(e.to_string()))?;
        let Some(doc) = doc else { return Ok(None) };
        let takes: Vec<(String, String, String)> = self
            .place_bring
            .coming
            .iter()
            .filter(|(id, _)| placed.contains(id))
            .map(|(_, c)| (fourcc_text(c.key.group), c.key.path.clone(), c.from.clone()))
            .collect();
        let package = package(map, &takes, doc.to_toml()?)?;
        let report = build_over(file, map, &[package], &BTreeSet::from([PACKAGE.to_owned()]), &self.tags_root()).map_err(what)?;
        Ok(Some(format!("{} tags of other maps are in the play copy", report.added.len())))
    }
}
