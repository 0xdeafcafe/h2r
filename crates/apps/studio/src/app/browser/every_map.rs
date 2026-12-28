//! The tags of every map of the disc (docs/apps/studio-web/web-editor.md,
//! "Every map's tags at once"). The page's host hands in each map's list
//! (`h2_web::tag_lists`), and the Index of them all is made here: which levels
//! hold a tag, and what names it. It is there once every map is in, so no
//! answer is of half a disc.

use std::collections::BTreeMap;
use std::sync::Arc;

use ::tags::repo::TagKey;
use ::workspace::patches::MapInfo;
use content::package::MapScope;
use h2_web::tag_lists::MapTags;

use super::{App, NavAction};
use super::graph::{Address, Gathered, Index};
use super::shell::Dest;
use crate::web::start::Ask;

/// How many levels a line names before it counts the rest.
const NAMED: usize = 3;

/// How far the maps are read.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Stage {
    /// No disc is open.
    #[default]
    NoDisc,
    /// The browser is asked which of the lists it has from before.
    Looking,
    /// It lacks this many, and is to be told to read them.
    Unread { missing: usize, of: usize },
    /// It reads this map, after `done` others.
    Reading { map: String, done: usize, of: usize },
    /// All of them are in.
    Read,
    /// None could be read, and why.
    Failed(String),
}

impl Stage {
    /// Whether lists are on their way.
    fn runs(&self) -> bool {
        matches!(self, Stage::Looking | Stage::Reading { .. })
    }
}

#[derive(Default)]
pub(crate) struct EveryMap {
    /// The disc it is of, by [`crate::web::start::Start::discs`], and the
    /// converted levels beside it, by [`crate::web::others::Others::rev`].
    of: (u32, u32),
    pub stage: Stage,
    gathered: Gathered,
    failed: Vec<String>,
    /// The Index, and a number no other has.
    made: Option<(Arc<Index>, u64)>,
    /// What to show when the map of this name opens.
    then: Option<(String, Show)>,
}

/// What a level is opened for.
enum Show {
    Tag(Address),
    /// A field of one of its tags, or the tag alone.
    Field(map::TagId, Option<String>),
}

impl EveryMap {
    pub(crate) fn index(&self) -> Option<Arc<Index>> {
        self.made.as_ref().map(|(index, _)| Arc::clone(index))
    }

    /// Which Index it is, 0 with none.
    pub(crate) fn rev(&self) -> u64 {
        self.made.as_ref().map_or(0, |(_, rev)| *rev)
    }
}

/// The levels that hold a tag: `In ascension, lockout, zanzibar and 4 more`.
pub(crate) fn held_by(maps: &[String]) -> String {
    let named = maps[..maps.len().min(NAMED)].join(", ");
    match maps.len().saturating_sub(NAMED) {
        0 => format!("In {named}"),
        more => format!("In {named} and {more} more"),
    }
}

/// The class of a map whose kind the page has as `kind`
/// (`h2_web::report::MapReport`).
fn class_of(kind: &str) -> MapScope {
    match kind {
        "campaign" => MapScope::Campaign,
        "multiplayer" => MapScope::Multiplayer,
        "main menu" => MapScope::Mainmenu,
        _ => MapScope::Shared,
    }
}

impl App {
    /// Ask for the lists the browser has of a disc that was opened, and again
    /// when other levels are converted. Once a frame.
    pub(crate) fn poll_every_map(&mut self) {
        let of = (self.start.discs, self.start.others.rev());
        if self.start.disc.is_some() && self.every_map.of != of {
            if self.every_map.stage.runs() {
                self.start.ask(Ask::StopLists);
            }
            self.every_map = EveryMap { of, stage: Stage::Looking, ..Default::default() };
            self.start.ask(Ask::Lists { read: false });
        }
    }

    /// Read the maps whose lists are missing.
    pub(crate) fn read_every_map(&mut self) {
        self.every_map.gathered = Gathered::default();
        self.every_map.failed.clear();
        self.every_map.stage = Stage::Looking;
        self.start.ask(Ask::Lists { read: true });
    }

    /// Stop after the maps that are read, whose lists the browser keeps.
    pub(crate) fn stop_every_map(&mut self) {
        if let Stage::Reading { done, of, .. } = self.every_map.stage {
            self.every_map.stage = Stage::Unread { missing: of - done.min(of), of };
            self.every_map.gathered = Gathered::default();
        }
        self.start.ask(Ask::StopLists);
    }

    /// The map `file` is next, after `done` of `of`.
    pub(crate) fn map_listing(&mut self, file: &str, done: usize, of: usize) {
        if self.every_map.stage.runs() {
            self.every_map.stage = Stage::Reading { map: self.map_called(file), done, of };
        }
    }

    /// The list of the map `file`, or why it is not taken.
    pub(crate) fn map_listed(&mut self, file: &str, got: Result<&[u8], String>) {
        if !self.every_map.stage.runs() {
            return;
        }
        let map = self.map_called(file);
        match got.and_then(MapTags::decode) {
            Ok(list) => {
                let tags = list.tags.into_iter().map(|t| (t.key, t.uses, t.slots)).collect();
                self.every_map.gathered.add_slots(&map, list.scenario, tags);
            }
            Err(why) => self.every_map.failed.push(format!("{file}: {why}")),
        }
    }

    /// There are no more lists: `missing` maps of `of` are to be read, or
    /// with none missing all of them came but the `failed`. `unkept` is why
    /// the browser does not have them for the next visit.
    pub(crate) fn maps_listed(&mut self, missing: usize, of: usize, failed: Vec<String>, unkept: Option<String>) {
        if !self.every_map.stage.runs() {
            return;
        }
        let every = &mut self.every_map;
        let mut all = std::mem::take(&mut every.failed);
        all.extend(failed);
        let mut gathered = std::mem::take(&mut every.gathered);
        every.stage = if missing > 0 {
            Stage::Unread { missing, of }
        } else if gathered.maps() == 0 {
            Stage::Failed(all.first().cloned().unwrap_or_else(|| "The disc has no maps".to_owned()))
        } else {
            all.iter().cloned().for_each(|why| gathered.failed(why));
            every.made = Some((Arc::new(gathered.finish()), super::next_level()));
            Stage::Read
        };
        for why in all {
            self.error(format!("All levels goes without {why}"));
        }
        if let Some(why) = unkept {
            self.info(format!("This browser does not keep the lists of the levels' tags for the next visit: {why}"));
        }
    }

    /// What the header of the disc's map `file` calls it, which is what an
    /// open map goes by.
    fn map_called(&self, file: &str) -> String {
        let maps = self.start.maps();
        let named = maps.filter(|m| m.file().eq_ignore_ascii_case(file) && !m.name.is_empty()).map(|m| m.name.clone()).next();
        named.unwrap_or_else(|| file.strip_suffix(".map").unwrap_or(file).to_owned())
    }

    /// The levels that hold the tag at `address`, the one to open for it
    /// first: a level before a map the others share, and the smallest.
    pub(crate) fn levels_with(&self, address: &Address) -> Vec<String> {
        let mut held = self.every_map.index().and_then(|index| index.reach(address)).unwrap_or_default();
        held.sort_by_cached_key(|name| {
            let map = self.start.maps().find(|m| m.name == *name);
            let level = map.is_some_and(|m| matches!(&m.kind[..], "multiplayer" | "campaign"));
            (!level, map.map_or(u64::MAX, |m| m.bytes))
        });
        held
    }

    /// How far the levels are read, by the names of the native build's
    /// (`app/graph.rs`): `ready`, `building`, `none` or `failed`.
    pub(crate) fn index_status(&self) -> serde_json::Value {
        match &self.every_map.stage {
            _ if self.every_map.index().is_some() => serde_json::json!({ "state": "ready" }),
            Stage::Reading { done, of, .. } => serde_json::json!({ "state": "building", "maps_done": done, "maps_total": of }),
            Stage::Failed(why) => serde_json::json!({ "state": "failed", "error": why }),
            Stage::NoDisc | Stage::Looking | Stage::Unread { .. } | Stage::Read => serde_json::json!({ "state": "none" }),
        }
    }

    /// The maps of the disc as a patch asks of them, each with those of
    /// `keys` it holds; `None` until every map's list is in.
    pub(crate) fn disc_maps(&self, keys: &[TagKey]) -> Option<BTreeMap<String, MapInfo>> {
        let index = self.every_map.index()?;
        let listed = self.start.maps().filter(|m| index.maps.contains_key(&m.name));
        let mut maps: BTreeMap<String, MapInfo> = listed.map(|m| (m.name.clone(), MapInfo { class: class_of(&m.kind), tags: BTreeMap::new() })).collect();
        for key in keys {
            for map in index.reach(&Address::tag(key)).unwrap_or_default() {
                if let Some(info) = maps.get_mut(&map) {
                    info.tags.insert(key.clone(), None);
                }
            }
        }
        Some(maps)
    }

    /// Open the level called `map`, and then the tag at `tag` in it.
    pub(crate) fn open_in(&mut self, map: &str, tag: Option<&Address>) -> Result<(), String> {
        if self.loaded_map() == Some(map) {
            return match tag {
                Some(tag) => self.go(Dest::Hop { address: tag.clone(), lens: "primary".to_owned() }),
                None => self.open_world(),
            };
        }
        self.open_for(map, tag.cloned().map(Show::Tag))
    }

    /// Open the level called `map` at a field of `tag` in it, or at the tag.
    pub(super) fn open_at_field(&mut self, map: &str, tag: map::TagId, field: Option<String>) -> Result<(), String> {
        self.open_for(map, Some(Show::Field(tag, field)))
    }

    /// Open the level called `map`, which is not the one that is open.
    fn open_for(&mut self, map: &str, show: Option<Show>) -> Result<(), String> {
        if let Some(doing) = &self.start.reading {
            return Err(format!("{doing} is being read: open {map} after it"));
        }
        let path = self.start.maps().find(|m| m.name == map).map(|m| m.path.clone());
        let path = path.ok_or_else(|| format!("There is no level {map} on the open disc, or converted"))?;
        self.every_map.then = show.map(|show| (map.to_owned(), show));
        self.start.ask(Ask::Map(path));
        Ok(())
    }

    /// A map opened: show the tag it was opened for, if it was for one.
    pub(crate) fn show_awaited(&mut self) {
        let Some((map, show)) = self.every_map.then.take() else { return };
        if self.loaded_map() != Some(&map[..]) {
            return;
        }
        let shown = match show {
            Show::Tag(address) => self.go(Dest::Hop { address, lens: "primary".to_owned() }),
            Show::Field(tag, path) => self.go_to_tag(NavAction::Go { tag, path, element: None }),
        };
        if let Err(why) = shown {
            self.error(why);
        }
    }
}
