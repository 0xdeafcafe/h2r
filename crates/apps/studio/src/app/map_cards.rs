//! The Maps list's cards: each map's name as the game's menus show it, its
//! description and its picture, for every group (docs/apps/studio/editor-scenario.md,
//! "The Maps list's cards"). Read from the user's own files when a source
//! opens, on a thread of their own so opening the editor never waits on
//! them; nothing of them is in the repository.
//!
//! - **Halo 2** (the open disc or folder): `mainmenu.map`'s level lists
//!   (`tags::ui_levels`, the reader the boot's map select and the Live
//!   catalog share): the multiplayer list the Select Map dialog shows and
//!   the campaign levels the Select Level screen shows, keyed by the map
//!   file stem of each entry's scenario path. Each picture is the bitmap
//!   tag the entry names, decoded from the main menu map (its raw data in
//!   that map or `shared.map`). [`source_levels`] gives Games and the Open
//!   level picker the same names and pictures of a source that is not open.
//!   A loose map no such list names (a downloaded one, or one of Halo 2 for
//!   Windows) says both itself (`ark_install::level_card`).
//! - **Map Pack**: the installed records ([`super::map_pack`]), and what
//!   each map's own scenario says ([`read_own`]): the disc's main menu was
//!   made before them and lists none.
//! - **Halo 1** (an open Halo 1 disc or folder): `ui.map`'s map and level
//!   lists (`h1_convert::ui`, as a conversion's card is made) for the name
//!   and description; the picture is the menu's own in `ui.map`
//!   ([`halo1_menu_picture`], `h1_convert::ui::menu_preview`), else the
//!   level's rendered card under the data root, once `h2 h1 cards` has
//!   made it (docs/games/h1/level-cards.md). [`halo1_menu_pictures`] reads
//!   them for the Open level picker from any Halo 1 source, a folder of
//!   Halo Custom Edition with its `bitmaps.map` too.
//! - **Packages** (yours and converted Halo 1 maps): a converted map's
//!   store `menu.png` (`h1_store::MENU_PICTURE`), else the manifest's
//!   `[package] image` and `description` ([`read_packages`]). A picture set
//!   in Studio ([`super::map_picture`]) comes ahead of the store's.
//! - **Store levels** (converted Halo 1 and Halo 3 levels): the store
//!   entry's name and description and the picture the picker reads
//!   ([`App::store_level_card`]), for the World panel's level card.
//!
//! A map with none (the shared caches, the main menu itself, or a map the
//! lists do not name) keeps its file name and a line on what it is; every
//! surface that shows a level draws the one placeholder for it
//! (`ui::kit::card::poster::poster`).
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use editor_core::MapSource;
use h1_view::view::H1Source;
use editor_core::map_groups::MapGroup;
use editor_core::packages::PackageEntry;
use map::{Map, ResourceFile};
use tags::ui_levels::{self, CampaignLevel, MpLevel};

use super::App;
use super::map_pack::Picture;

/// What a card is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Campaign,
    Multiplayer,
    /// A map package's own picture and description.
    Package,
}

/// One map's card.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// The game's name for it (English).
    pub name: String,
    pub description: String,
    pub picture: Option<Arc<Picture>>,
    pub kind: Kind,
}

/// A source map as the pickers and agent API list it.
#[derive(Clone)]
pub struct MapEntry<'a> {
    pub stem: &'a str,
    /// What it is called (`app::level_names`).
    pub label: Cow<'a, str>,
    pub group: MapGroup,
    pub card: Option<&'a Card>,
    pub halo1: bool,
}

impl MapEntry<'_> {
    pub fn sort(entries: &mut [Self]) {
        entries.sort_by_cached_key(|entry| (entry.group.sort_key(&entry.label), entry.stem));
    }

    /// Take the final section so callers can put their other maps before it.
    pub fn take_shared(entries: &mut Vec<Self>) -> Vec<Self> {
        let first = entries.partition_point(|entry| entry.group != MapGroup::SharedAndMenu);
        entries.split_off(first)
    }
}

fn map_entries<'a>(
    stems: &'a [String],
    groups: &HashMap<String, MapGroup>,
    cards: &'a CardSet,
    halo1: bool,
    name: impl Fn(&'a str, Option<&'a Card>) -> Cow<'a, str>,
) -> Vec<MapEntry<'a>> {
    let mut entries: Vec<_> = stems
        .iter()
        .map(|stem| {
            let card = cards.get(stem);
            let group = match groups.get(stem).copied().unwrap_or(MapGroup::Other) {
                MapGroup::Other => MapGroup::classify(
                    stem,
                    match card.map(|card| card.kind) {
                        Some(Kind::Campaign) => MapGroup::Campaign,
                        Some(Kind::Multiplayer) => MapGroup::Multiplayer,
                        _ => MapGroup::Other,
                    },
                ),
                group => group,
            };
            let card = card.filter(|_| group != MapGroup::SharedAndMenu);
            MapEntry {
                stem,
                label: name(stem, card),
                group,
                card,
                halo1,
            }
        })
        .collect();
    MapEntry::sort(&mut entries);
    entries
}

mod file_picture;
pub(super) use file_picture::file_picture;
pub use file_picture::package_picture;
pub use super::flat_picture::picture;

/// Cards by key (a map file stem, or a package directory), any case.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cards(HashMap<String, Card>);

impl Cards {
    pub fn get(&self, key: &str) -> Option<&Card> {
        self.0.get(&key.to_ascii_lowercase())
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    fn put(&mut self, key: &str, card: Card) {
        self.0.insert(key.to_ascii_lowercase(), card);
    }
    /// Adds `card` under `key` unless the key has one already.
    fn add(&mut self, key: &str, card: Card) {
        self.0.entry(key.to_ascii_lowercase()).or_insert(card);
    }
}

/// The cards the main menu's lists give: the campaign levels, then the
/// multiplayer maps (on the disc no stem is in both; the first wins),
/// each keyed by its map file stem. An entry with no stem or no name is
/// left out. `decode` turns a picture's bitmap datum into RGBA; each
/// datum is decoded once.
pub fn cards_from(
    campaign: &[CampaignLevel],
    mp: &[MpLevel],
    decode: &mut dyn FnMut(u32) -> Option<Picture>,
) -> Cards {
    let mut decoded: HashMap<u32, Option<Arc<Picture>>> = HashMap::new();
    let mut picture_of = |id: Option<u32>| {
        let id = id?;
        decoded
            .entry(id)
            .or_insert_with(|| decode(id).and_then(|p| picture(p.width, p.height, p.rgba)))
            .clone()
    };
    let mut out = Cards::default();
    let levels = campaign
        .iter()
        .map(|l| (l.stem(), &l.name, &l.description, l.picture, Kind::Campaign));
    let maps = mp.iter().map(|l| {
        (
            l.stem(),
            &l.name,
            &l.description,
            l.picture,
            Kind::Multiplayer,
        )
    });
    for (stem, name, description, pic, kind) in levels.chain(maps) {
        let Some(stem) = stem else { continue };
        if name.is_empty() || out.get(stem).is_some() {
            continue;
        }
        out.add(
            stem,
            Card {
                name: name.clone(),
                description: description.clone(),
                picture: picture_of(pic),
                kind,
            },
        );
    }
    out
}

/// The Halo 2 source's cards, from its `mainmenu.map`. Blocking: run it
/// off the UI thread. Fails only when neither list can be read.
pub fn read_halo2(source: &MapSource) -> Result<Cards, String> {
    let mut map = source
        .open_map("mainmenu")
        .map_err(|e| format!("mainmenu.map: {e:#}"))?;
    let campaign = ui_levels::read_campaign(&mut map);
    let mp = ui_levels::read_mp(&mut map);
    if let (Err(c), Err(m)) = (&campaign, &mp) {
        return Err(format!(
            "mainmenu.map's level lists: campaign: {c}; multiplayer: {m}"
        ));
    }
    let mut files = resource_files(source);
    Ok(cards_from(
        &campaign.unwrap_or_default(),
        &mp.unwrap_or_default(),
        &mut |id| decode(&mut map, &mut files, id),
    ))
}

/// The cards `mainmenu.map`'s level lists give the Halo 2 disc or folder at
/// `path` ([`read_halo2`]); none when it has no main menu that reads.
/// Blocking.
fn halo2_menu_cards(path: &Path) -> Cards {
    let Ok(source) = MapSource::open(path) else {
        return Cards::default();
    };
    if source.location("mainmenu").is_err() {
        return Cards::default();
    }
    read_halo2(&source).unwrap_or_default()
}

/// What a game's own files say of a level: the name its menu shows, when it
/// is not the one everybody knows the map file by, and its picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub name: Option<String>,
    pub picture: Option<Arc<Picture>>,
}

/// What the files of `source` say of each level in it, by lower-case stem,
/// with nothing of them converted. Blocking.
pub fn source_levels(source: &level_sources::Found) -> HashMap<String, Seen> {
    let stems: Vec<&str> = source.levels.iter().filter(|l| l.mode != level_sources::Mode::Shared).map(|l| l.stem.as_str()).collect();
    if source.game == h1_store::finder::GAME {
        let mut pictures = halo1_menu_pictures(&source.path, &stems);
        let seen = |stem: &&str| {
            let key = stem.to_ascii_lowercase();
            let picture = pictures.remove(&key);
            (key, Seen { name: written_name(&source.path, stem), picture })
        };
        return stems.iter().map(seen).collect();
    }
    if source.game != level_sources::host::GAME {
        return HashMap::new();
    }
    // The menu of Halo 2 for Windows is not laid out as the Xbox game's.
    let windows = source.slug == cmd_import::Kind::Halo2Vista.slug();
    let mut listed = if windows { Cards::default() } else { halo2_menu_cards(&source.path) };
    let seen = |stem: &str| {
        let key = stem.to_ascii_lowercase();
        if let Some(card) = listed.0.remove(&key) {
            return Some((key, Seen { name: Some(card.name), picture: card.picture }));
        }
        let card = ark_install::level_card::of_file(&level_sources::map_file(&source.path, stem)?)?;
        let picture = card.picture.and_then(|p| picture(p.width, p.height, p.rgba));
        Some((key, Seen { name: Some(card.name), picture }))
    };
    stems.into_iter().filter_map(seen).collect()
}

/// The name of the map file `stem` in the folder `dir` as somebody wrote it,
/// when that is more than the stem: a map people made has no other name.
fn written_name(dir: &Path, stem: &str) -> Option<String> {
    let file = level_sources::map_file(dir, stem)?;
    let written = file.file_stem()?.to_str()?;
    (written != written.to_lowercase()).then(|| written.replace('_', " "))
}

/// The main menu's raw-resource files in `source`: itself (as the local
/// map and as the main menu) and `shared.map`, those it has.
fn resource_files(source: &MapSource) -> assets::ResourceFiles {
    let mut files = assets::ResourceFiles::new();
    for (file, name) in [
        (ResourceFile::Local, "mainmenu"),
        (ResourceFile::MainMenu, "mainmenu"),
        (ResourceFile::Shared, "shared"),
    ] {
        let Ok((path, region)) = source.location(name) else {
            continue;
        };
        let (base, length) = match region {
            Some(r) => r,
            None => match std::fs::metadata(&path) {
                Ok(m) => (0, m.len()),
                Err(_) => continue,
            },
        };
        let _ = files.set(file, assets::Region { path, base, length });
    }
    files
}

/// Bitmap tag `id`'s first image, its base level as RGBA: through the
/// bitmap decoder, else (a linear `ARGB8888` image in the map's own file,
/// as the menu's level pictures are) read directly.
fn decode<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    id: u32,
) -> Option<Picture> {
    decoded(map, files, id).or_else(|| linear(map, id))
}

fn decoded<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    id: u32,
) -> Option<Picture> {
    let tags::TagData::Bitmap(b) = tags::DecodedTag::read(map, map::TagId(id)).ok()?.data else {
        return None;
    };
    let image = b.images.first()?;
    let d = assets::decode_image(image, files).ok()?;
    let l = d.levels.into_iter().find(|l| l.level == 0 && l.face == 0)?;
    let n = (l.width * l.height * 4) as usize;
    Some(Picture {
        width: l.width,
        height: l.height,
        rgba: l.rgba.get(..n)?.to_vec(),
    })
}

/// What the level in `map` says of itself (`ui_levels::read_own`), its
/// picture in the map with it. Blocking.
pub fn read_own<R: Read + Seek>(map: &mut Map<R>) -> Option<Card> {
    let own = ui_levels::read_own(map).ok()??;
    let picture = own.picture.and_then(|id| linear(map, id)).map(Arc::new);
    let kind = if own.campaign { Kind::Campaign } else { Kind::Multiplayer };
    Some(Card { name: own.name, description: own.description, picture, kind })
}

/// The part of a file a map is, the whole of it with none.
type Region = Option<(u64, u64)>;

/// [`read_own`] of the map at `region` of `path`.
fn own_card(path: &Path, region: Region) -> Option<Card> {
    let file = std::fs::File::open(path).ok()?;
    let (base, len) = match region {
        Some(region) => region,
        None => (0, file.metadata().ok()?.len()),
    };
    read_own(&mut Map::from_region(std::io::BufReader::new(file), base, len).ok()?)
}

fn linear<R: Read + Seek>(map: &mut Map<R>, id: u32) -> Option<Picture> {
    let t = tags::rgba_bitmap::Template::read(map, map::TagId(id)).ok()?;
    let (width, height) = t.size();
    let rgba = t.rgba(map).ok()?;
    Some(Picture {
        width: width.into(),
        height: height.into(),
        rgba,
    })
}

/// The open Halo 1 source's cards for `maps`, from its `ui.map`'s map
/// and level lists (`h1_convert::ui`), each with its rendered picture under
/// `data_root` when there is one. Blocking.
pub fn read_halo1(source: &H1Source, maps: &[String], data_root: &Path) -> Result<Cards, String> {
    let ui = halo1_ui(source).map_err(|e| format!("Halo 1's ui.map: {e}"))?;
    let mut out = Cards::default();
    for m in maps {
        let lower = m.to_ascii_lowercase();
        let card = match h1_convert::ui::mp_card(&ui, &lower) {
            Ok(Some(c)) => Some((c, Kind::Multiplayer)),
            _ => h1_convert::ui::campaign_card(&ui, &lower)
                .ok()
                .flatten()
                .map(|c| (c, Kind::Campaign)),
        };
        if let Some((c, kind)) = card {
            let level = match kind {
                Kind::Campaign => workspace::card::LevelKind::Campaign,
                _ => workspace::card::LevelKind::Multiplayer,
            };
            let rendered = || {
                let p = workspace::card::destinations(data_root, &lower, level).into_iter().next()?;
                package_picture(p.parent()?, p.file_name()?.to_str()?)
            };
            out.add(
                m,
                Card {
                    name: c.name,
                    description: c.description,
                    picture: halo1_menu_picture(&ui, &lower).or_else(rendered),
                    kind,
                },
            );
        }
    }
    Ok(out)
}

/// `source`'s `ui.map`. That of a folder is Halo Custom Edition's, which has
/// its pictures in the `bitmaps.map` beside it: opened as a file it finds it.
fn halo1_ui(source: &H1Source) -> Result<h1_map::H1Map, String> {
    match level_sources::map_file(source.path(), "ui") {
        Some(file) => h1_map::H1Map::open(file).map_err(|e| e.to_string()),
        None => source.open_map("ui").map_err(|e| format!("{e:#}")),
    }
}

/// The picture Halo 1's own menu shows for map `stem` (lower case), read
/// from `ui.map`'s menu bitmaps (`h1_convert::ui::menu_preview`, and
/// `windows_preview` for the maps Halo for Windows added); `None` for a map
/// the menu lists do not name, or a `ui.map` whose bitmaps do not read (one
/// for Windows with no `bitmaps.map` beside it).
pub fn halo1_menu_picture(ui: &h1_map::H1Map, stem: &str) -> Option<Arc<Picture>> {
    let listed = h1_convert::ui::menu_preview(ui, stem).ok().flatten();
    let rgba = listed.or_else(|| h1_convert::ui::windows_preview(ui, stem).ok().flatten())?;
    let [w, h] = h1_convert::ui::PREVIEW_SIZE;
    picture(w, h, rgba)
}

/// The menu pictures of `stems` in the Halo 1 disc or folder at `path`
/// ([`halo1_menu_picture`]), by lower-case stem; empty when it has no
/// `ui.map` that reads. Blocking.
pub fn halo1_menu_pictures(path: &Path, stems: &[&str]) -> HashMap<String, Arc<Picture>> {
    let Some(ui) = H1Source::open(path).ok().and_then(|s| halo1_ui(&s).ok()) else {
        return HashMap::new();
    };
    stems
        .iter()
        .filter_map(|s| {
            let lower = s.to_ascii_lowercase();
            let p = halo1_menu_picture(&ui, &lower)?;
            Some((lower, p))
        })
        .collect()
}

/// The packages' pictures under `maps` (`<data>/maps`), keyed by package
/// directory. A converted Halo 1 map's is its game's own menu picture when
/// the import kept one: `menus` holds `(directory, the store level's
/// `level_store::MENU_PICTURE`)`. Any other, or one with no menu picture,
/// has its `[package] image`: `images` holds `(directory, image)` for each
/// package naming one. Blocking.
pub fn read_packages(maps: &Path, menus: &[(String, PathBuf)], images: &[(String, String)]) -> Cards {
    let mut out = Cards::default();
    let menus = menus.iter().filter_map(|(dir, path)| Some((dir, file_picture(path)?)));
    let images = images.iter().filter_map(|(dir, image)| Some((dir, package_picture(&maps.join(dir), image)?)));
    // The first a directory gets stays (`Cards::add`).
    for (dir, p) in menus.chain(images) {
        out.add(
            dir,
            Card {
                name: dir.clone(),
                description: String::new(),
                picture: Some(p),
                kind: Kind::Package,
            },
        );
    }
    out
}

/// One group's cards and the reader filling them.
#[derive(Default)]
pub struct CardSet {
    cards: Cards,
    rx: Option<mpsc::Receiver<Result<Cards, String>>>,
}

impl CardSet {
    /// Forget the cards and read new ones with `job` on its own thread.
    /// A reader still running for the old ones is left to finish unheard.
    fn start(&mut self, job: impl FnOnce() -> Result<Cards, String> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(job());
        });
        self.cards = Cards::default();
        self.rx = Some(rx);
    }

    fn clear(&mut self) {
        *self = Self::default();
    }

    /// Takes the reader's result once it is there (waiting for it with
    /// `wait`); the reader's error, if it failed.
    fn poll(&mut self, wait: bool) -> Option<String> {
        let rx = self.rx.as_ref()?;
        let got = if wait {
            rx.recv().ok()
        } else {
            match rx.try_recv() {
                Ok(r) => Some(r),
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => None,
            }
        };
        self.rx = None;
        match got {
            Some(Ok(cards)) => {
                self.cards = cards;
                None
            }
            Some(Err(e)) => Some(e),
            None => Some("the reader stopped".into()),
        }
    }

    pub fn get(&self, key: &str) -> Option<&Card> {
        self.cards.get(key)
    }
    /// Whether the reader is still running.
    pub fn loading(&self) -> bool {
        self.rx.is_some()
    }
    pub fn cards(&self) -> &Cards {
        &self.cards
    }
}

/// What a map with no card is, by its file stem, for the Maps list's
/// tooltip.
pub fn halo2_note(map: &str) -> &'static str {
    match map.to_ascii_lowercase().as_str() {
        "mainmenu" => {
            "The main menu: its screens, and the level lists that name and picture the other maps. Not a level."
        }
        "shared" => {
            "Shared by the multiplayer maps: the tags and art they have in common. Not a level."
        }
        "single_player_shared" => {
            "Shared by the campaign levels: the tags and art they have in common. Not a level."
        }
        _ => "Not in the main menu's level lists, so it has no name or picture of its own.",
    }
}

/// The name of a map that is not a level (the menus, the shared maps), by
/// its file stem: none of the game's level lists name it, so this does.
pub fn shared_map_name(stem: &str) -> Option<&'static str> {
    Some(match stem.to_ascii_lowercase().as_str() {
        "mainmenu" => "Main menu",
        "shared" => "Shared",
        "single_player_shared" => "Single-player shared",
        "ui" => "Menus",
        _ => return None,
    })
}

/// [`halo2_note`] for a Halo 1 map.
pub fn halo1_note(map: &str) -> &'static str {
    match map.to_ascii_lowercase().as_str() {
        "ui" => "Halo 1's menus: the map and level lists' names and pictures. Not a level.",
        _ => "Not in Halo 1's map or level lists, so it has no name or picture of its own.",
    }
}

impl App {
    /// Give the pickers invented map lists: `(stem, title, kind)` for each
    /// game (a stem with no title keeps its file name). For the frame shots.
    #[cfg(test)]
    pub(crate) fn set_map_lists_for_test(&mut self, h2: &[(&str, &str, Option<Kind>)], h1: &[(&str, &str, Option<Kind>)]) {
        let build = |list: &[(&str, &str, Option<Kind>)]| {
            let mut cards = Cards::default();
            for (stem, name, kind) in list {
                if let (false, Some(kind)) = (name.is_empty(), kind) {
                    let card = Card { name: (*name).into(), description: String::new(), picture: None, kind: *kind };
                    cards.add(stem, card);
                }
            }
            (list.iter().map(|(s, ..)| (*s).to_owned()).collect::<Vec<_>>(), cards)
        };
        let (maps, cards) = build(h2);
        (self.maps, self.h2_cards.cards) = (maps, cards);
        let (maps, cards) = build(h1);
        (self.h1_maps, self.h1_cards.cards) = (maps, cards);
    }

    pub fn halo2_map_entries(&self) -> Vec<MapEntry<'_>> {
        let names = &self.content.names;
        map_entries(&self.maps, &self.h2_map_groups, &self.h2_cards, false, |stem, card| {
            let read = card.map(|card| card.name.as_str()).or_else(|| names.of_level(level_sources::host::GAME, stem));
            Cow::Borrowed(read.unwrap_or(stem))
        })
    }

    pub fn halo1_map_entries(&self) -> Vec<MapEntry<'_>> {
        map_entries(&self.h1_maps, &self.h1_map_groups, &self.h1_cards, true, |stem, card| {
            Cow::Owned(self.name_in(cmd_import::Game::Halo1, stem, card.map(|card| card.name.as_str())))
        })
    }

    /// The open Halo 1 source's card for map `name`, once read.
    pub(super) fn halo1_card(&self, name: &str) -> Option<&Card> {
        self.h1_cards.get(name)
    }

    /// The open Halo 2 source's card for map `name`, once read.
    pub fn halo2_card(&self, name: &str) -> Option<&Card> {
        self.h2_cards.get(name)
    }

    /// The card of the Map Pack's map `name`, once read.
    pub(super) fn pack_card(&self, name: &str) -> Option<&Card> {
        self.pack_cards.get(name)
    }

    /// Shows `card` for map `name`: what the edits make of the disc's
    /// ([`super::map_picture`]).
    pub(super) fn set_halo2_card(&mut self, name: &str, card: Card) {
        self.h2_cards.cards.put(name, card);
    }
    /// Whether the Halo 2 source's cards are still being read.
    pub fn halo2_cards_loading(&self) -> bool {
        self.h2_cards.loading()
    }
    /// The picture of the package in directory `dir` (`<data>/maps/<dir>`).
    pub fn package_picture(&self, dir: &str) -> Option<&Arc<Picture>> {
        self.pkg_cards.get(dir)?.picture.as_ref()
    }

    /// The card of store level `stem` of `game` (a converted Halo 1 or Halo 3
    /// level): its name (`app::level_names`), its entry's English
    /// description, and its game's picture as the Open level picker shows
    /// it (read from the source's files, [`App::level_picture`]), else the
    /// one the store keeps beside the level (`h1_store::preview_path`: the
    /// menu picture first).
    pub(super) fn store_level_card(&self, game: h1_store::key::Game, stem: &str) -> Option<Card> {
        let root = self.tags_root();
        let entry = h1_store::LevelEntry::find(&root, &format!("{}/{stem}", game.dir())).ok()??.1;
        let found: &[level_sources::Found] = self.content().map_or(&[], |f| &f.levels);
        let from_source = found
            .iter()
            .filter(|f| f.game == game.dir() && f.levels.iter().any(|l| l.stem.eq_ignore_ascii_case(stem)))
            .find_map(|f| self.level_picture(&f.path, stem).cloned());
        let picture = from_source.or_else(|| file_picture(&h1_store::preview_path(&root.join(game.dir()), stem)?));
        let en = |m: &std::collections::BTreeMap<String, String>| m.get("en").cloned();
        Some(Card {
            name: self.name_in_store(game, stem),
            description: en(&entry.info.descriptions).unwrap_or_default(),
            picture,
            kind: match entry.kind {
                h1_store::LevelKind::Campaign => Kind::Campaign,
                _ => Kind::Multiplayer,
            },
        })
    }

    /// Read the open Halo 2 source's cards, when it has a main menu map.
    pub(super) fn read_halo2_cards(&mut self, path: PathBuf) {
        let has_menu = self
            .source
            .as_ref()
            .is_some_and(|s| s.location("mainmenu").is_ok());
        if !has_menu {
            self.h2_cards.clear();
            return;
        }
        self.h2_cards.start(move || {
            let source = MapSource::open(&path).map_err(|e| format!("{e:#}"))?;
            read_halo2(&source)
        });
    }

    /// Read the Map Pack's cards: each map's own, else its installed
    /// record's.
    pub(super) fn read_pack_cards(&mut self) {
        let maps: Vec<(String, PathBuf, Region, Card)> = (self.map_pack().iter())
            .filter_map(|m| {
                let (path, region) = self.pack_location(&m.map)?.ok()?;
                let record = Card {
                    name: m.name.clone(),
                    description: m.description.clone(),
                    picture: m.picture.clone(),
                    kind: Kind::Multiplayer,
                };
                Some((m.map.clone(), path, region, record))
            })
            .collect();
        if maps.is_empty() {
            self.pack_cards.clear();
            return;
        }
        self.pack_cards.start(move || {
            let mut out = Cards::default();
            for (stem, path, region, record) in maps {
                out.add(&stem, own_card(&path, region).unwrap_or(record));
            }
            Ok(out)
        });
    }

    /// Read the open Halo 1 source's cards, when it has `ui.map`.
    pub(super) fn read_halo1_cards(&mut self) {
        let Some(source) = self.h1.clone() else {
            self.h1_cards.clear();
            return;
        };
        if !self.h1_maps.iter().any(|m| m.eq_ignore_ascii_case("ui")) {
            self.h1_cards.clear();
            return;
        }
        let maps = self.h1_maps.clone();
        let data = self.data_root();
        self.h1_cards.start(move || read_halo1(&source, &maps, &data));
    }

    /// Read the packages' pictures, when any names one or is a converted
    /// Halo 1 map (its menu picture in the store, [`read_packages`]).
    pub(super) fn read_package_cards(&mut self) {
        let images: Vec<(String, String)> = self
            .packages
            .iter()
            .filter_map(|e: &PackageEntry| Some((e.dir.clone(), e.image.clone()?)))
            .collect();
        let store = content::store::tags_root(&self.data_root()).join(h1_store::key::Game::Halo1.dir());
        let menus: Vec<(String, PathBuf)> = self
            .packages
            .iter()
            .filter(|e| !e.image.as_deref().is_some_and(super::map_picture::set_here))
            .filter_map(|e: &PackageEntry| {
                let map = &e.halo1.as_ref()?.map;
                (!map.is_empty()).then(|| (e.dir.clone(), h1_store::level_dir(&store, map).join(h1_store::MENU_PICTURE)))
            })
            .collect();
        if images.is_empty() && menus.is_empty() {
            self.pkg_cards.clear();
            return;
        }
        let maps = self.session.maps_dir();
        self.pkg_cards
            .start(move || Ok(read_packages(&maps, &menus, &images)));
    }

    /// Take the cards readers have finished; log a reader's failure.
    pub fn poll_cards(&mut self) {
        self.take_cards(false);
    }

    /// Wait for every card reader running, then take their cards (for
    /// screenshots and tests).
    pub fn wait_cards(&mut self) {
        self.take_cards(true);
    }

    fn take_cards(&mut self, wait: bool) {
        let reading = self.h2_cards.loading();
        let mut notes = Vec::new();
        for (what, set) in [
            ("the Halo 2 maps' names and pictures", &mut self.h2_cards),
            ("the Halo 1 maps' names and pictures", &mut self.h1_cards),
            ("the Map Pack's names and pictures", &mut self.pack_cards),
            ("the packages' pictures", &mut self.pkg_cards),
        ] {
            if let Some(e) = set.poll(wait) {
                notes.push(format!("{what}: {e}"));
            }
        }
        for n in notes {
            self.info(n);
        }
        if reading && !self.h2_cards.loading() && let Some(path) = self.source.as_ref().map(|s| s.path().to_owned()) {
            for (stem, card) in &self.h2_cards.cards.0 {
                self.content.names.put(level_sources::host::GAME, &path, stem, Some(&card.name));
            }
            self.keep_level_names();
        }
    }
}
