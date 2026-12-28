//! One level started at once, with no menu (docs/apps/web-runtime/web-runtime.md,
//! "A level Studio hands over"): Studio in the browser plays what it has
//! open. Two inputs, one start:
//!
//! - option `play=<map stem>` alone: the disc's own level, served as the
//!   disc's always are (through the packages' rewrite);
//! - `h2rt_play_map(handle)` too: the page holds the level's whole map file
//!   (a level with unsaved edits, or one made on the page). It is served at
//!   `maps\<stem>.map` in place of the disc's ([`PlayDisc`]), byte for byte
//!   and read as it is needed, never held whole.
//!
//! The level's kind and scenario are its map header's; its ids are the
//! level list's, in its own globals or else in the menu's.

use crate::options::Play;
use game::level_boot::{self, Difficulty, Kind, Request};
use std::io::BufReader;
use vfs::{
    ATTR_READONLY, Backend, BasicInfo, DirectoryEntry, FileSource, HostFile, Metadata, Result, StreamFile, VolumeInfo,
};

/// The served path of the map called `stem`.
fn map_path(stem: &str) -> String {
    format!("maps\\{stem}.map")
}

/// The last part of a scenario path, the name the game opens its map by.
fn short(scenario: &str) -> &str {
    scenario.rsplit(['\\', '/']).next().unwrap_or(scenario)
}

/// The start for the map in `level`, its ids from its own level list or
/// `menu`'s (the disc's `mainmenu.map`).
pub fn request(level: &StreamFile, menu: Option<&StreamFile>, wanted: &Play) -> std::result::Result<Request, String> {
    let name = &wanted.stem;
    let difficulty = wanted.difficulty.as_deref().map(Difficulty::parse).transpose().map_err(|e| format!("play {name}: {e:#}"))?.unwrap_or_default();
    let mut map = map::Map::from_region(BufReader::new(level.reader()), 0, level.len())
        .map_err(|e| format!("play {name}: not a level the game can read: {e}"))?;
    let kind = match map.header().cache_type {
        map::CacheType::Campaign => Kind::Campaign,
        map::CacheType::Multiplayer => Kind::Multiplayer,
        _ => return Err(format!("play {name}: this map is not a level; the game cannot start in it")),
    };
    let scenario = map.header().scenario_path.clone();
    if scenario.is_empty() || scenario.len() >= level_boot::OPT_PATH_LEN as usize {
        return Err(format!("play {name}: its scenario path is {} characters, and the game holds 1 to {}", scenario.len(), level_boot::OPT_PATH_LEN - 1));
    }
    if !short(&scenario).eq_ignore_ascii_case(name) {
        return Err(format!("play {name}: the level inside is {}; the game opens a level by that name", short(&scenario)));
    }
    let ids = ids(&mut map, kind, &scenario).or_else(|| {
        let menu = menu?;
        let mut menu = map::Map::from_region(BufReader::new(menu.reader()), 0, menu.len()).ok()?;
        self::ids(&mut menu, kind, &scenario)
    });
    let (campaign, id) = ids.unwrap_or((u32::MAX, u32::MAX));
    let mut request = Request {
        name: name.clone(),
        scenario,
        campaign,
        map: id,
        difficulty,
        kind,
        variant: None,
        options: None,
    };
    let chosen = wanted.variant.is_some() || wanted.time_limit.is_some() || wanted.score.is_some();
    if !chosen {
        return Ok(request);
    }
    if kind == Kind::Campaign {
        return Err(format!("play {name}: a game type is for multiplayer levels, and this is a campaign one"));
    }
    request
        .set_stock_variant(wanted.variant.as_deref(), wanted.time_limit, wanted.score)
        .map_err(|e| format!("play {name}: {e:#}"))?;
    Ok(request)
}

/// `scenario`'s campaign and map ids in `map`'s level list.
fn ids<R: std::io::Read + std::io::Seek>(map: &mut map::Map<R>, kind: Kind, scenario: &str) -> Option<(u32, u32)> {
    let globals = map.globals()?.id;
    let matg = map.read_tag_bytes(globals).ok()?;
    let mut read = |addr: u32, size: u32| {
        let at = map.file_offset(addr, size).ok()?;
        map.read_file_range(at, size.into()).ok()
    };
    match kind {
        Kind::Campaign => level_boot::ids_for(&level_boot::campaign_levels(&matg, &mut read), scenario),
        Kind::Multiplayer => level_boot::multiplayer_levels(&matg, &mut read)
            .into_iter()
            .find(|(_, path)| path.eq_ignore_ascii_case(scenario))
            .map(|(id, _)| (u32::MAX, id)),
    }
}

/// The map called `stem` as `disc` serves it, for a reader beside the guest.
pub fn on_disc(disc: &mut impl Backend, stem: &str) -> Option<StreamFile> {
    match disc.file_source(&map_path(stem))? {
        FileSource::Stream(file) => Some(file),
        _ => None,
    }
}

/// The DVD with one map file replaced (or added) by the page's.
pub struct PlayDisc<B> {
    inner: B,
    played: Option<(String, StreamFile)>,
}

impl<B: Backend> PlayDisc<B> {
    /// `inner` with `file` at the map called `stem`; `None` changes nothing.
    pub fn new(inner: B, played: Option<(&str, StreamFile)>) -> Self {
        Self { inner, played: played.map(|(stem, file)| (map_path(stem), file)) }
    }

    fn file(&self, path: &str) -> Option<&StreamFile> {
        self.played.as_ref().filter(|(at, _)| at.eq_ignore_ascii_case(path)).map(|(_, file)| file)
    }

    fn meta(file: &StreamFile) -> Metadata {
        let len = file.len();
        Metadata {
            basic: BasicInfo { attributes: ATTR_READONLY, ..Default::default() },
            end_of_file: len,
            allocation_size: len.next_multiple_of(2048),
        }
    }
}

impl<B: Backend> Backend for PlayDisc<B> {
    fn snapshot_map_bindings(&self) -> std::result::Result<Vec<(String, String)>, vfs::StateError> {
        self.inner.snapshot_map_bindings()
    }
    fn read_only(&self) -> bool {
        self.inner.read_only()
    }
    fn stat(&mut self, path: &str) -> Result<Metadata> {
        match self.file(path) {
            Some(file) => Ok(Self::meta(file)),
            None => self.inner.stat(path),
        }
    }
    fn read_directory(&mut self, path: &str) -> Result<Vec<DirectoryEntry>> {
        let mut entries = self.inner.read_directory(path)?;
        let Some((at, file)) = &self.played else {
            return Ok(entries);
        };
        let Some((folder, name)) = at.rsplit_once('\\') else {
            return Ok(entries);
        };
        if !folder.eq_ignore_ascii_case(path) {
            return Ok(entries);
        }
        let metadata = Self::meta(file);
        match entries.iter_mut().find(|e| e.name.eq_ignore_ascii_case(name)) {
            Some(entry) => entry.metadata = metadata,
            None => entries.push(DirectoryEntry { name: name.to_owned(), metadata }),
        }
        Ok(entries)
    }
    fn read_at(&mut self, path: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        match self.file(path) {
            Some(file) => file.read_at(offset, buffer).map_err(|_| vfs::Error::IoDeviceError),
            None => self.inner.read_at(path, offset, buffer),
        }
    }
    fn volume_info(&mut self) -> Result<VolumeInfo> {
        self.inner.volume_info()
    }
    fn host_file(&mut self, path: &str) -> Option<HostFile> {
        if self.file(path).is_some() {
            return None;
        }
        self.inner.host_file(path)
    }
    fn identity(&mut self, path: &str) -> Option<String> {
        if self.file(path).is_some() {
            return None;
        }
        self.inner.identity(path)
    }
    fn file_source(&mut self, path: &str) -> Option<FileSource> {
        match self.file(path) {
            Some(file) => Some(FileSource::Stream(file.clone())),
            None => self.inner.file_source(path),
        }
    }
    fn film_source(&mut self, path: &str) -> Result<Option<vfs::FilmMapSource>> {
        if self.file(path).is_some() {
            return Ok(None);
        }
        self.inner.film_source(path)
    }
    fn map_id(&mut self, path: &str) -> Option<content::MapId> {
        if self.file(path).is_some() {
            return None;
        }
        self.inner.map_id(path)
    }
    fn map_ranges(&mut self, path: &str) -> Option<Vec<(u64, u64)>> {
        if self.file(path).is_some() {
            return None;
        }
        self.inner.map_ranges(path)
    }
    fn opened(&mut self, path: &str) {
        self.inner.opened(path)
    }
    fn closed(&mut self, path: &str) {
        self.inner.closed(path)
    }
    fn rescan(&mut self) {
        self.inner.rescan()
    }
    fn map_changed(&mut self, path: &str) -> bool {
        self.inner.map_changed(path)
    }
    fn resolves_on_use(&mut self, path: &str) -> bool {
        self.file(path).is_none() && self.inner.resolves_on_use(path)
    }
    fn prepare(&mut self, path: &str) -> bool {
        self.file(path).is_none() && self.inner.prepare(path)
    }
}

thread_local! {
    static GIVEN: std::cell::RefCell<Option<StreamFile>> = const { std::cell::RefCell::new(None) };
}

/// The page holds the played level's whole map file: `file`, for the next
/// machine ([`take`]).
pub fn give(file: StreamFile) {
    GIVEN.with(|g| *g.borrow_mut() = Some(file));
}

/// What the page gave, once.
pub fn take() -> Option<StreamFile> {
    GIVEN.with(|g| g.borrow_mut().take())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use vfs::MemoryBackend;

    fn bytes(text: &[u8]) -> StreamFile {
        StreamFile::whole(Arc::new(text.to_vec()))
    }

    /// A disc whose `maps` folder holds `lockout.map`.
    fn disc() -> MemoryBackend {
        let mut m = MemoryBackend::new("disc", 1, 1 << 20);
        m.create("maps", true, 0).unwrap();
        m.create("maps\\lockout.map", false, 0).unwrap();
        m.write_at("maps\\lockout.map", 0, b"the disc's").unwrap();
        m
    }

    #[test]
    fn the_played_map_stands_in_for_the_discs_and_nothing_else_moves() {
        let mut d = PlayDisc::new(disc(), Some(("lockout", bytes(b"edited!"))));
        assert_eq!(d.stat("maps\\lockout.map").unwrap().end_of_file, 7);
        let mut buf = [0; 16];
        assert_eq!(d.read_at("MAPS\\Lockout.map", 2, &mut buf).unwrap(), 5);
        assert_eq!(&buf[..5], b"ited!");
        assert_eq!(d.read_at("maps\\lockout.map", 7, &mut buf).unwrap(), 0);
        assert!(matches!(d.file_source("maps\\lockout.map"), Some(FileSource::Stream(f)) if f.len() == 7));
        assert_eq!(d.read_directory("maps").unwrap().len(), 1);

        let mut plain = PlayDisc::new(disc(), None);
        assert_eq!(plain.stat("maps\\lockout.map").unwrap().end_of_file, 10);
    }

    #[test]
    fn a_map_the_disc_has_not_is_listed_beside_its_own() {
        let mut d = PlayDisc::new(disc(), Some(("mine", bytes(b"made"))));
        let names: Vec<String> = d.read_directory("maps").unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["lockout.map", "mine.map"]);
        assert_eq!(d.stat("maps\\lockout.map").unwrap().end_of_file, 10);
        assert_eq!(d.stat("maps\\mine.map").unwrap().end_of_file, 4);
    }

    #[test]
    fn a_file_that_is_no_level_says_so() {
        let wanted = Play { stem: "mine".into(), ..Play::default() };
        let why = request(&bytes(b"not a map"), None, &wanted).unwrap_err();
        assert!(why.starts_with("play mine: not a level the game can read"), "{why}");
    }

    #[test]
    fn the_given_file_is_taken_once() {
        give(bytes(b"x"));
        assert_eq!(take().map(|f| f.len()), Some(1));
        assert!(take().is_none());
    }
}
