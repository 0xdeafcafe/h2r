//! What the level has from other maps, in a play copy
//! (docs/apps/studio/editor-scenario.md, "From another map"). The copy is
//! written without those placements: a map cannot name a tag it lacks. A
//! build over it then lays the tags in from the tag tree, as the package's
//! own build does, and puts the placements back where they were
//! (`Scenario::left_out_doc`).
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::Path;

use ::content::level_doc;
use ::content::package::{Header, Item, Kind, Lock, Manifest, Maps, PACKAGE_FORMAT, Package};
use ::content::store::write_atomic;
use ::tags::defs::fourcc_text;
use ::workspace::assets::Takes;
use ::workspace::edits::key_text;
use ::workspace::{Loaded, Report, Target};
use content_hash::Sha256;
use map::{Map, TagId};
use scenario_edit::Scenario;
use scenario_edit::marker_view::game_markers::record::tail_len;

use super::super::App;
use super::Coming;

/// The package the build over the copy is of. It is written nowhere.
const PACKAGE: &str = "brought";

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
    let at = |e: std::io::Error| format!("{}: {e}", file.display());
    let copy = std::fs::read(file).map_err(at)?;
    let tail = tail_len(&mut Cursor::new(&copy), copy.len() as u64) as usize;
    let (base, areas) = copy.split_at(copy.len() - tail);
    let scope = ::workspace::scope_of_bytes(base).ok_or_else(|| format!("{}: the header does not read", file.display()))?;
    let target = Target { name: map, scope };
    let mut built = ::workspace::build_map_settled(base, packages, &target, strict, Some(&mut Takes(tree.to_owned())))?;
    if !built.report.added.is_empty() {
        built.bytes.extend_from_slice(areas);
        write_atomic(file, &built.bytes).map_err(at)?;
    }
    Ok(built.report)
}

/// One take of [`package`].
struct Take {
    group: String,
    path: String,
    /// The map it is from.
    from: String,
    /// The Halo 2 vehicle whose physics it runs, when not its own.
    drive: Option<String>,
}

/// The package that adds `takes` and has the level `doc`.
fn package(map: &str, takes: &[Take], doc: String) -> Result<Loaded, String> {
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
    for (n, take) in takes.iter().enumerate() {
        let source = format!("{n}/taken.{}.yaml", take.group);
        items.push(item(Kind::Tag, &source, Some(take.path.clone())));
        let mut text = format!("take: '{}'\n", take.from);
        if let Some(drive) = &take.drive {
            text += &format!("drive: '{drive}'\n");
        }
        files.insert(source, text.into_bytes());
    }
    let source = level_doc::file(map);
    items.push(item(Kind::Level, &source, None));
    files.insert(source, doc.into_bytes());
    let info = Header {
        format: PACKAGE_FORMAT,
        id: PACKAGE.into(),
        name: "What the level has from other maps".into(),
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

    /// Put what the level has from other maps into the play copy `file` of
    /// `map`, which was written without. `None` when it has nothing; the
    /// copy is as it was when this fails.
    pub fn brought_into(&mut self, file: &Path, map: &str) -> Result<Option<String>, String> {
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
        let coming: Vec<Coming> = self.place_bring.coming.iter().filter(|(id, _)| placed.contains(id)).map(|(_, c)| c.clone()).collect();
        let takes: Vec<Take> = coming
            .into_iter()
            .map(|c| Take {
                group: fourcc_text(c.key.group),
                drive: self.drive_of(&c.key).as_ref().map(key_text),
                path: c.key.path,
                from: c.from,
            })
            .collect();
        let package = package(map, &takes, doc.to_toml()?)?;
        let report = build_over(file, map, &[package], &BTreeSet::from([PACKAGE.to_owned()]), &self.tags_root()).map_err(what)?;
        Ok(Some(format!("{} tags of other maps are in the play copy", report.added.len())))
    }
}
