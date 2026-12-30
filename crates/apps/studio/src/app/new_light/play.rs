//! The light tags to come in a play copy (docs/apps/studio/level-lights.md,
//! "New lights"): which of them the open level places, the tag items of the
//! packages that make those and what they name, and the build the writer of a
//! copy runs on its own thread (`scenario_edit::scenario::play_tags`).
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use ::content::package::{Header, Item, Kind, Lock, Manifest, Maps, PACKAGE_FORMAT, Package};
use ::map::{FourCC, TagId};
use ::map::build::Block;
use ::tags::repo::TagKey;
use ::workspace::Loaded;
use content_hash::{Hasher, Sha256};
use scenario_edit::MapSource;
use scenario_edit::scenario::play_tags::PlayTags;
use serde_yaml_ng::{Mapping, Value as Yaml};

use super::super::lighting::tag_id_of;
use super::super::{App, package_doc};
use super::{Coming, LIGH, MGS2, yaml_text};

/// The tags last built, by [`PlayTags::key`]. A copy after an edit of
/// anything but a light takes them as they are.
#[derive(Clone, Debug, Default)]
pub struct Built(Arc<Mutex<Option<([u8; 32], Vec<Block>)>>>);

/// What a play copy holds of the lights to come.
#[derive(Clone, Debug, Default)]
pub struct InPlay {
    built: Built,
    /// Counts the changes of a light tag to come.
    pub(in crate::app) rev: u64,
    /// [`Self::rev`] when the game's copy was made; none before the first.
    copied: Option<u64>,
    /// Why a placed light is not in the copy, one line each.
    left_out: Vec<String>,
}

/// A tag a package adds for the open map.
struct Source {
    item: Item,
    text: Vec<u8>,
}

fn fold(key: &TagKey) -> TagKey {
    TagKey::new(key.group, key.path.to_ascii_lowercase())
}

/// The tags `yaml` names, `<group>:<path>`, anywhere in it.
fn names(yaml: &Yaml, out: &mut Vec<TagKey>) {
    match yaml {
        Yaml::String(s) => {
            let key = s.split_once(':').and_then(|(group, path)| {
                let group: FourCC = group.parse().ok()?;
                (!path.is_empty()).then(|| TagKey::new(group, path.replace('/', "\\")))
            });
            out.extend(key);
        }
        Yaml::Sequence(l) => l.iter().for_each(|v| names(v, out)),
        Yaml::Mapping(m) => m.values().for_each(|v| names(v, out)),
        _ => {}
    }
}

/// Puts `key` in `out` after the tags it names that the map does not hold.
/// `out` may be left with some of them when it answers why it cannot.
fn take(app: &App, sources: &BTreeMap<TagKey, Source>, key: &TagKey, out: &mut Vec<TagKey>, open: &mut Vec<TagKey>) -> Result<(), String> {
    if out.contains(key) {
        return Ok(());
    }
    if open.contains(key) {
        return Err(format!("{key} names itself"));
    }
    let source = sources.get(key).ok_or_else(|| format!("{key} is in neither the map nor a tag item of its packages"))?;
    let doc: Mapping = serde_yaml_ng::from_slice(&source.text).map_err(|e| format!("{key} does not read: {e}"))?;
    let mut named = Vec::new();
    names(&Yaml::Mapping(doc), &mut named);
    open.push(key.clone());
    for k in named {
        if tag_id_of(&app.tags, &format!("{}:{}", ::tags::defs::fourcc_text(k.group), k.path)).is_none() {
            take(app, sources, &fold(&k), out, open)?;
        }
    }
    open.pop();
    out.push(key.clone());
    Ok(())
}

/// The package of `tags` alone, each source in a directory of its own (two
/// packages may name a file alike).
fn package(sources: &BTreeMap<TagKey, Source>, tags: &[TagKey]) -> Result<Loaded, String> {
    let mut files = BTreeMap::new();
    let mut items = Vec::new();
    for (n, source) in tags.iter().filter_map(|k| sources.get(k)).enumerate() {
        let file = source.item.source.as_deref().unwrap_or_default();
        let path = format!("{n}/{}", file.rsplit('/').next().unwrap_or(file));
        files.insert(path.clone(), source.text.clone());
        items.push(Item { source: Some(path), maps: Maps::default(), ..source.item.clone() });
    }
    let info = Header {
        format: PACKAGE_FORMAT,
        id: "new-lights".into(),
        name: "The level's new lights".into(),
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

fn play_tags(loaded: Loaded, map: String, source: &MapSource, built: Built) -> PlayTags {
    let want: Vec<TagKey> = loaded.package.manifest.items.iter().filter_map(::workspace::added_tag).collect();
    let mut h = Hasher::default();
    let mut add = |bytes: &[u8]| {
        h.update(&(bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    };
    add(map.as_bytes());
    add(format!("{:?} {:?} {:?}", source.path, source.region, source.store_hash()).as_bytes());
    for item in &loaded.package.manifest.items {
        add(item.tag.as_deref().unwrap_or_default().as_bytes());
        let file = item.source.as_deref().unwrap_or_default();
        add(file.as_bytes());
        add(loaded.files.get(file).map_or(&[][..], Vec::as_slice));
    }
    let Sha256(key) = h.finish();
    let tags = want.iter().map(|k| (k.group, k.path.clone())).collect();
    let build = move |source: &MapSource| {
        let mut held = built.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((of, blocks)) = &*held
            && *of == key
        {
            return Ok(blocks.clone());
        }
        let mut from = source.open().map_err(|e| e.to_string())?;
        let blocks = ::workspace::new_tags(&mut from, &loaded, &map, &want)?;
        *held = Some((key, blocks.clone()));
        Ok(blocks)
    };
    PlayTags { tags, key, build: Arc::new(build) }
}

impl Coming {
    /// Its tags' sources, when the level's own save builds them in: the
    /// beam's, then the light's.
    fn own_sources(&self) -> Option<Vec<(TagKey, String)>> {
        let path = self.key.strip_prefix("ligh:").filter(|_| self.is_the_levels())?;
        let light = yaml_text(&self.doc).ok()?;
        let beam = self.beam.iter().map(|text| (TagKey::new(MGS2, path), text.clone()));
        Some(beam.chain([(TagKey::new(LIGH, path), light)]).collect())
    }
}

impl App {
    /// Gives the level the build of the light tags to come that it places,
    /// as they are now, for the next play copy. Before each copy.
    pub fn sync_play_tags(&mut self) {
        self.lighting_tool.in_play.left_out.clear();
        let made = if self.lighting_tool.coming.is_empty() { None } else { self.placed_to_come() };
        self.session.set_play_tags(made);
    }

    fn placed_to_come(&mut self) -> Option<PlayTags> {
        let s = self.session.scenario()?;
        let placed: BTreeSet<_> = s.expected_rows().into_iter().flat_map(|(kind, i)| s.placed_tags(kind, i)).map(|t| t.id).collect();
        if placed.is_empty() {
            return None;
        }
        self.sync_tags();
        let map = self.session.map_name()?.to_ascii_lowercase();
        let source = self.session.source()?.clone();
        let sources = self.tag_sources(&map);
        let (mut tags, mut left) = (Vec::new(), Vec::new());
        for c in placed.iter().filter_map(|id| self.lighting_tool.coming.get(id)) {
            let Some(path) = c.key.strip_prefix("ligh:") else { continue };
            let mut with = tags.clone();
            match take(self, &sources, &fold(&TagKey::new(LIGH, path)), &mut with, &mut Vec::new()) {
                Ok(()) => tags = with,
                Err(why) => left.push(format!("{}: {why}", c.key)),
            }
        }
        let made = package(&sources, &tags).map(|loaded| play_tags(loaded, map, &source, self.lighting_tool.in_play.built.clone()));
        let made = made.map_err(|why| left.push(why)).ok();
        self.lighting_tool.in_play.left_out = left;
        made.filter(|_| !tags.is_empty())
    }

    /// The sources of the new lights' tags the level's own file is to hold,
    /// for those of `placed` that are such, each with its light's id. A beam
    /// comes before the light that names it.
    pub(in crate::app) fn own_lights(&self, placed: &BTreeSet<TagId>) -> Vec<(TagId, TagKey, String)> {
        let coming = placed.iter().filter_map(|id| Some((*id, self.lighting_tool.coming.get(id)?.own_sources()?)));
        coming.flat_map(|(id, sources)| sources.into_iter().map(move |(key, text)| (id, key, text))).collect()
    }

    /// The tags the packages add for `map`, a light to come as the Lighting
    /// tool holds it.
    fn tag_sources(&self, map: &str) -> BTreeMap<TagKey, Source> {
        let data = self.data_root();
        let mut packages = self.stack_packages();
        for c in self.lighting_tool.coming.values() {
            if !c.is_the_levels() && !packages.contains(&c.package) {
                packages.push(c.package.clone());
            }
        }
        let mut out = BTreeMap::new();
        for (key, text) in self.lighting_tool.coming.values().filter_map(Coming::own_sources).flatten() {
            let item = Item {
                kind: Kind::Tag,
                source: Some(super::source_file(&key)),
                inputs: Vec::new(),
                tag: Some(key.path.clone()),
                maps: Maps::default(),
                replaces: None,
                was: None,
                like: None,
                preset: None,
            };
            out.insert(fold(&key), Source { item, text: text.into_bytes() });
        }
        for id in packages {
            // A package that does not load is named by the packages list.
            let Ok((mut loaded, _)) = package_doc::loaded_local(&data, &id) else { continue };
            for item in std::mem::take(&mut loaded.package.manifest.items) {
                if item.kind != Kind::Tag || item.replaces.is_some() || !item.maps.takes(map) {
                    continue;
                }
                let (Some(key), Some(file)) = (::workspace::added_tag(&item), item.source.as_deref()) else { continue };
                let held = self.lighting_tool.coming.values().find(|c| c.package == id && c.source == file);
                let text = held.and_then(|c| yaml_text(&c.doc).ok()).map(String::into_bytes).or_else(|| loaded.files.remove(file));
                if let Some(text) = text {
                    // The first package keeps a path, as in a build.
                    out.entry(fold(&key)).or_insert(Source { item, text });
                }
            }
        }
        out
    }

    /// A play copy was made: what of the lights to come it holds, and a
    /// notice of any it does not.
    pub fn play_copy_made(&mut self) {
        let play = &mut self.lighting_tool.in_play;
        play.copied = Some(play.rev);
        self.creatures_copied();
        // Another map's things go in after the copy is written
        // (`place_bring::play`), which says so when they cannot.
        let brought = self.brought_placed();
        let n = self.session.scenario().map_or(0, |s| {
            let rows = s.left_out_of_play();
            let comes = |kind, i| s.placed_tags(kind, i).iter().all(|t| !s.is_expected(t.id) || brought.contains(&t.id));
            rows.into_iter().filter(|&(kind, i)| !comes(kind, i)).count()
        });
        if n == 0 {
            return;
        }
        let what = if n == 1 { "1 new light is".to_owned() } else { format!("{n} new lights are") };
        let why = self.lighting_tool.in_play.left_out.join("; ");
        self.notice(format!("{what} not in this play copy: {why}"));
    }

    /// Whether a light tag to come changed since the game's copy was made.
    /// The game reads it as the level loads.
    pub fn play_lights_changed(&self) -> bool {
        let play = &self.lighting_tool.in_play;
        play.copied.is_some_and(|rev| rev != play.rev)
    }

    pub fn play_lights_rev(&self) -> u64 {
        self.lighting_tool.in_play.rev
    }
}
