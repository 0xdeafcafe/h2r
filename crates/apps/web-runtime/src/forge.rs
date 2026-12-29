//! Forge's maps and files on the page (docs/apps/web-runtime/web-forge.md).
//!
//! The lobby's picks ask for a map's hash and for a build
//! (`game::map_variant::Elsewhere`); the page takes each ask between steps
//! ([`take_ask`]), has its worker do it over the visitor's disc
//! (`h2_web::forge_maps`) and brings the answer ([`answer`]). A built package
//! is put in `<data>/maps/forge-*`, as the native game's build is, and listed
//! ([`crate::levels::publish`]) before the pick is ready.
//!
//! The builds of the session that is played are asked for the same way
//! (`game::forge_glue::elsewhere`). Their map stays the page's file, which the
//! game loads in the place of the running one ([`crate::forge_copy`]).
//!
//! The map variants and prefabs a player saves are text files under the data
//! root. The page keeps them ([`changed_files`]) and puts them back before
//! the next boot ([`put_files`]).

use std::collections::{BTreeMap, VecDeque};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use bots::cache::MapData;
use content::manifest::{MANIFEST_FILE, Manifest};
use content::{MapId, store};
use forge::jobs::{Made, Work};
use forge_doc::ForgeDoc;
use game::forge_glue::elsewhere;
use game::map_variant::{self, Elsewhere, Maps, Refusal};
use hostfs::PathExt as _;
use serde::{Deserialize, Serialize};

/// The most the built maps of a visit may keep for the next one.
const KEPT_MAPS: u64 = 512 << 20;

/// How much of a built map is copied at a time.
const PIECE: usize = 1 << 20;

/// Where the player's files are, under the data root, and what each is called.
const OWN: [(&str, &str); 2] = [("map-variants", "h2mapvariant"), ("forge/prefabs", "h2prefab")];

/// What the page's worker is asked.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
enum Ask {
    /// The SHA-256 of the disc's map of that name.
    Hash { map: String },
    /// The package of `document`, whose id is `id`.
    Build { id: String, document: String },
    /// A build of the session that is played ([`elsewhere`]).
    Job { job: u64, work: Work },
}

/// What it answers.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
enum Answer {
    Hash { map: String, hash: Option<String> },
    Says { id: String, doing: String },
    /// The package's files, one after another in the page's file.
    Built { id: String, files: Vec<Part> },
    Failed { id: String, code: String, sentence: String },
    /// How far the session's build is.
    Doing { job: u64, doing: String },
    /// The session's build: the map, or the mesh, is the page's file.
    Made { job: u64, made: Made },
    NotMade { job: u64, sentence: String },
    /// Firefight's ([`crate::firefight`]).
    Kits(crate::firefight::Kits),
}

#[derive(Debug, Deserialize)]
pub(crate) struct Part {
    pub(crate) name: String,
    pub(crate) len: u64,
}

static ASKS: Mutex<VecDeque<Ask>> = Mutex::new(VecDeque::new());

fn asks() -> std::sync::MutexGuard<'static, VecDeque<Ask>> {
    ASKS.lock().unwrap_or_else(|e| e.into_inner())
}

struct Page;

impl Elsewhere for Page {
    fn hash(&self, map: &str) {
        asks().push_back(Ask::Hash { map: map.to_owned() });
    }

    fn build(&self, id: &MapId, doc: &ForgeDoc) {
        match doc.canonical_json() {
            Ok(document) => asks().push_back(Ask::Build { id: id.to_string(), document }),
            // The lobby's own document: it was read or made a moment ago.
            Err(e) => logging(&format!("Forge: a map variant does not write: {e}")),
        }
    }
}

/// The next ask as JSON, for the page's worker.
pub fn take_ask() -> Option<String> {
    let ask = asks().pop_front().or_else(|| elsewhere::take_ask().map(|(job, work)| Ask::Job { job, work }))?;
    serde_json::to_string(&ask).ok()
}

/// The packages the page's earlier builds left.
struct Library(PathBuf);

impl Maps for Library {
    fn installed(&self, _: &str) -> Option<content_hash::Sha256> {
        None
    }

    fn cached(&self, id: &MapId) -> Option<PathBuf> {
        let dir = package_dir(&self.0, id);
        let manifest = Manifest::from_toml(&hostfs::read_to_string(dir.join(MANIFEST_FILE)).ok()?).ok()?;
        let present = manifest.forge.iter().all(|l| dir.join(&l.file).fs_is_file() && dir.join(&l.document_file).fs_is_file());
        (manifest.map_id() == *id && manifest.validate_in(&dir).is_ok() && present).then_some(dir)
    }

    fn build(&mut self, doc: &ForgeDoc) -> Result<PathBuf, Refusal> {
        Err(Refusal::new("variant_build", format!("{} could not be built.", doc.title)))
    }
}

fn package_dir(data: &Path, id: &MapId) -> PathBuf {
    store::maps_dir(data).join(format!("forge-{}", &id.to_string()[..16]))
}

/// The lobby's maps are the page's from here on. Once, before the boot; a
/// kit asked for before it ([`prepare`]) keeps its pick.
pub fn install(data: &Path) {
    static DONE: std::sync::Once = std::sync::Once::new();
    DONE.call_once(|| {
        elsewhere::install();
        map_variant::install_elsewhere(Box::new(Library(data.to_owned())), Box::new(Page));
        if let Err(e) = prune(data, KEPT_MAPS) {
            logging(&format!("Forge: the maps kept from earlier visits were not tidied: {e}"));
        }
    });
}

/// Ask for the Forge kit of the disc's map `map` before the boot, for a game
/// that starts in Forge on it. The page answers what [`take_ask`] gives until
/// there is nothing more; [`start`] then picks the built map.
pub fn prepare(data: &Path, map: &str) {
    install(data);
    map_variant::follow_mode(true, None, Some(map), || game::skulls::DEFAULT_PROFILE.to_owned());
}

/// The game that starts in Forge opens with the map variant `text`, what its
/// file holds, as the desktop's `--forge --map-variant` does. One of another
/// map, or of another copy of it, is refused by the session, in the game.
pub fn open(text: &str) -> Result<(), String> {
    game::forge_glue::request_draft_bytes(text.as_bytes(), "What ick handed over").map(drop)
}

/// `level` started in Forge: on the kit [`prepare`] had built, else on the
/// level as it is, as the desktop's `--forge` starts a level it was handed.
pub fn start(level: &mut game::level_boot::Request) -> Result<(), String> {
    use game::lobby_start::{Mode, set_mode};
    if level.kind != game::level_boot::Kind::Multiplayer {
        return Err(format!("play {}: Forge edits multiplayer levels, and this is a campaign one", level.name));
    }
    set_mode(Mode::Forge);
    if map_variant::picked().is_none() {
        return Ok(());
    }
    if let Some(why) = map_variant::hold() {
        return Err(why);
    }
    let Some(id) = map_variant::kit_start() else { return Ok(()) };
    let catalogue = game::map_select::current().ok_or("Forge needs the multiplayer map list, which was not made")?;
    let map = catalogue.package_map(id).ok_or_else(|| format!("The Forge kit for {} has no place in the map list", level.name))?;
    level.scenario = map.path.clone();
    level.map = map.id;
    Ok(())
}

/// The worker's answer (JSON, [`Answer`]); `read` reads the page's file that
/// came with it, whose handle is `handle`, and `whole` is all of it, for one
/// the page keeps.
pub fn answer(
    data: &Path,
    text: &str,
    handle: u32,
    whole: &dyn Fn() -> vfs::StreamFile,
    read: &mut dyn FnMut(u64, &mut [u8]) -> io::Result<usize>,
) -> Result<(), String> {
    let id = |id: &str| id.parse::<MapId>().map_err(|_| format!("Forge: {id:?} is not a map's id"));
    match serde_json::from_str(text).map_err(|e| format!("Forge: an answer does not read: {e}"))? {
        Answer::Hash { map, hash } => {
            let hash = hash.map(|h| h.parse().map_err(|_| format!("Forge: {h:?} is not a hash"))).transpose()?;
            map_variant::elsewhere::hash_answered(&map, hash);
        }
        Answer::Says { id: of, doing } => map_variant::elsewhere::says(&id(&of)?, &doing),
        Answer::Failed { id: of, code, sentence } => {
            map_variant::elsewhere::build_answered(&id(&of)?, Err(refusal(&code, sentence)));
        }
        Answer::Built { id: of, files } => {
            let id = id(&of)?;
            let built = put_package(data, &id, &files, read).map_err(|e| {
                logging(&format!("Forge: the built map was not kept: {e}"));
                Refusal::new("variant_build", format!("The built map could not be kept in this browser: {e}"))
            });
            // The start looks the package up in the list.
            crate::levels::publish();
            crate::levels::sync_data();
            map_variant::elsewhere::build_answered(&id, built);
        }
        Answer::Doing { job, doing } => elsewhere::says(job, &doing),
        Answer::NotMade { job, sentence } => {
            elsewhere::answered(job, Err(sentence), None);
        }
        Answer::Made { job, made } => {
            let mesh = matches!(made, Made::Nav { .. }).then(|| mesh(&whole())).transpose();
            let map = matches!(made, Made::Ground { .. } | Made::Copy);
            let wanted = match mesh {
                Ok(mesh) => elsewhere::answered(job, Ok(made), mesh),
                Err(why) => elsewhere::answered(job, Err(why), None),
            };
            // The map of a session that is over is not kept.
            if wanted && map {
                crate::forge_copy::offer(handle, whole());
            }
        }
        Answer::Kits(made) => crate::firefight::answer(data, made, read),
    }
    Ok(())
}

/// The bots' mesh in `file`.
fn mesh(file: &vfs::StreamFile) -> Result<MapData, String> {
    let bytes = file.read_all().map_err(|e| format!("The nav did not reach the game: {e}"))?;
    MapData::from_bytes(&bytes).map(|(mesh, _)| mesh).ok_or_else(|| "The nav did not reach the game whole.".into())
}

/// The refusal of the rules table a worker's code names.
fn refusal(code: &str, sentence: String) -> Refusal {
    const CODES: [&str; 4] = ["variant_expect", "variant_print", "variant_base_missing", "variant_base_hash"];
    let code = CODES.into_iter().find(|c| *c == code).unwrap_or("variant_build");
    Refusal::new(code, sentence)
}

/// The package of `id` under `<data>/maps`.
fn put_package(data: &Path, id: &MapId, files: &[Part], read: &mut dyn FnMut(u64, &mut [u8]) -> io::Result<usize>) -> io::Result<PathBuf> {
    let dir = package_dir(data, id);
    put_at(&dir, files, 0, read)?;
    Ok(dir)
}

/// The package `dir` of `files`, one after another in what `read` reads from
/// `at` on, in the place of what is there. Its manifest is written last: a
/// folder without one is no package.
pub(crate) fn put_at(dir: &Path, files: &[Part], mut at: u64, read: &mut dyn FnMut(u64, &mut [u8]) -> io::Result<usize>) -> io::Result<()> {
    if dir.fs_is_dir() {
        hostfs::remove_dir_all(dir)?;
    }
    hostfs::create_dir_all(dir)?;
    let mut placed = Vec::with_capacity(files.len());
    for part in files {
        if part.name.is_empty() || part.name.starts_with('.') || part.name.contains(['/', '\\']) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{:?} is not a package's file", part.name)));
        }
        placed.push((at, part));
        at += part.len;
    }
    placed.sort_by_key(|(_, part)| part.name == MANIFEST_FILE);
    let mut piece = vec![0; PIECE];
    for (mut at, part) in placed {
        let end = at + part.len;
        let mut file = hostfs::File::create(dir.join(&part.name))?;
        while at < end {
            let want = PIECE.min((end - at) as usize);
            let got = read(at, &mut piece[..want])?;
            if got == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            file.write_all(&piece[..got])?;
            at += got as u64;
        }
    }
    Ok(())
}

/// Remove built maps until the rest take `most` at the most. One that is
/// picked again is built again.
fn prune(data: &Path, most: u64) -> io::Result<()> {
    let root = store::maps_dir(data);
    if !root.fs_is_dir() {
        return Ok(());
    }
    let mut kept = 0;
    for entry in hostfs::read_dir(&root)?.flatten() {
        let dir = entry.path();
        if !entry.file_name().to_string_lossy().starts_with("forge-") || !dir.fs_is_dir() {
            continue;
        }
        let mut size = 0;
        for file in hostfs::read_dir(&dir)?.flatten() {
            size += file.metadata()?.len();
        }
        if kept + size > most || !dir.join(MANIFEST_FILE).fs_is_file() {
            hostfs::remove_dir_all(&dir)?;
        } else {
            kept += size;
        }
    }
    Ok(())
}

/// Whether `path`, from the data root on, is one of the player's files.
fn own(path: &str) -> bool {
    let clean = path.split('/').all(|part| !part.is_empty() && !part.starts_with('.') && !part.contains('\\'));
    clean && OWN.iter().any(|(folder, ext)| {
        path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
            && path.rsplit_once('.').is_some_and(|(_, e)| e == *ext)
    })
}

/// The player's files are `files` (JSON, text by path from the data root on)
/// and no others: what the page kept. Before the boot.
pub fn put_files(data: &Path, files: &str) -> Result<(), String> {
    let files: BTreeMap<String, String> = serde_json::from_str(files).map_err(|e| format!("Forge: the kept files do not read: {e}"))?;
    let io = |path: &Path, e: io::Error| format!("Forge: {}: {e}", path.display());
    for (folder, _) in OWN {
        let dir = data.join(folder);
        if dir.fs_is_dir() {
            hostfs::remove_dir_all(&dir).map_err(|e| io(&dir, e))?;
        }
    }
    for (path, text) in files {
        if !own(&path) {
            logging(&format!("Forge: {path:?} is not a map variant or a prefab, and is left out"));
            continue;
        }
        let path = data.join(path);
        store::write_atomic(&path, text.as_bytes()).map_err(|e| io(&path, e))?;
    }
    Ok(())
}

/// The player's files as [`put_files`] takes them.
fn files(data: &Path) -> io::Result<BTreeMap<String, String>> {
    fn walk(data: &Path, folder: &str, into: &mut BTreeMap<String, String>) -> io::Result<()> {
        let dir = data.join(folder);
        if !dir.fs_is_dir() {
            return Ok(());
        }
        for entry in hostfs::read_dir(&dir)?.flatten() {
            let path = format!("{folder}/{}", entry.file_name().to_string_lossy());
            if entry.path().fs_is_dir() {
                walk(data, &path, into)?;
            } else if own(&path) {
                into.insert(path, hostfs::read_to_string(entry.path())?);
            }
        }
        Ok(())
    }
    let mut all = BTreeMap::new();
    for (folder, _) in OWN {
        walk(data, folder, &mut all)?;
    }
    Ok(all)
}

/// The player's files, when the game wrote or removed one since the last call.
pub fn changed_files(data: &Path) -> Option<String> {
    static SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = forge::files::revision();
    if SEEN.swap(now, std::sync::atomic::Ordering::Relaxed) == now {
        return None;
    }
    match files(data) {
        Ok(files) => serde_json::to_string(&files).ok(),
        Err(e) => {
            logging(&format!("Forge: the saved files do not read back: {e}"));
            None
        }
    }
}

fn logging(line: &str) {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    crate::host::log_line(line);
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    eprintln!("{line}");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(byte: u8) -> MapId {
        MapId([byte; 32])
    }

    fn reader(bytes: &[u8]) -> impl FnMut(u64, &mut [u8]) -> io::Result<usize> {
        move |at, buf| {
            // Short reads, as a page's file may give.
            let rest = &bytes[at as usize..];
            let n = rest.len().min(buf.len()).min(3);
            buf[..n].copy_from_slice(&rest[..n]);
            Ok(n)
        }
    }

    fn part(name: &str, len: u64) -> Part {
        Part { name: name.into(), len }
    }

    #[test]
    fn a_built_package_is_put_under_the_maps_folder() {
        let data = tempfile::tempdir().unwrap();
        let files = [part(MANIFEST_FILE, 4), part("materialised.map", 7)];
        let dir = put_package(data.path(), &id(7), &files, &mut reader(b"nameabcdefg")).unwrap();
        assert_eq!(dir, data.path().join("maps/forge-0707070707070707"));
        assert_eq!(std::fs::read(dir.join(MANIFEST_FILE)).unwrap(), b"name");
        assert_eq!(std::fs::read(dir.join("materialised.map")).unwrap(), b"abcdefg");
    }

    #[test]
    fn a_package_that_ends_early_has_no_manifest_and_a_path_is_refused() {
        let data = tempfile::tempdir().unwrap();
        let files = [part(MANIFEST_FILE, 4), part("materialised.map", 9)];
        assert!(put_package(data.path(), &id(7), &files, &mut reader(b"nameabc")).is_err());
        assert!(!data.path().join("maps/forge-0707070707070707").join(MANIFEST_FILE).exists());
        assert_eq!(Library(data.path().to_owned()).cached(&id(7)), None);
        assert!(put_package(data.path(), &id(7), &[part("../x", 1)], &mut reader(b"x")).is_err());
    }

    #[test]
    fn kept_maps_stay_under_the_cap_and_other_packages_are_left() {
        let data = tempfile::tempdir().unwrap();
        for (name, len) in [("forge-1", 60), ("forge-2", 60), ("drift", 900)] {
            let dir = data.path().join("maps").join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(MANIFEST_FILE), vec![0; len]).unwrap();
        }
        let half = data.path().join("maps/forge-3");
        std::fs::create_dir_all(&half).unwrap();
        prune(data.path(), 100).unwrap();
        let mut left: Vec<_> = std::fs::read_dir(data.path().join("maps")).unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left.len(), 2, "one built map fits: {left:?}");
        assert!(left.contains(&"drift".to_owned()) && !half.exists());
    }

    #[test]
    fn the_players_files_are_the_pages_and_read_back_the_same() {
        let data = tempfile::tempdir().unwrap();
        let old = data.path().join("map-variants/lockout/old.h2mapvariant");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, "old").unwrap();
        let kept = r#"{"forge/prefabs/tower.h2prefab":"{}","map-variants/lockout/castle.h2mapvariant":"{ }","map-variants/../x.h2mapvariant":"no","settings.toml":"no"}"#;
        put_files(data.path(), kept).unwrap();
        assert!(!old.exists() && !data.path().join("settings.toml").exists());
        let back = files(data.path()).unwrap();
        assert_eq!(back.keys().collect::<Vec<_>>(), ["forge/prefabs/tower.h2prefab", "map-variants/lockout/castle.h2mapvariant"]);
        assert_eq!(back["map-variants/lockout/castle.h2mapvariant"], "{ }");
    }

    #[test]
    fn asks_are_the_workers_words() {
        Page.hash("lockout");
        assert_eq!(take_ask().as_deref(), Some(r#"{"kind":"hash","map":"lockout"}"#));
        assert_eq!(take_ask(), None);
    }

    #[test]
    fn a_sessions_build_is_the_workers_words() {
        let ask = Ask::Job { job: 3, work: Work::Donors { classes: vec!["grunt".into()] } };
        assert_eq!(serde_json::to_string(&ask).unwrap(), r#"{"kind":"job","job":3,"work":{"make":"donors","classes":["grunt"]}}"#);
        let made: Answer = serde_json::from_str(r#"{"kind":"made","job":3,"made":{"made":"copy"}}"#).unwrap();
        assert!(matches!(made, Answer::Made { job: 3, made: Made::Copy }));
        let not: Answer = serde_json::from_str(r#"{"kind":"notMade","job":3,"sentence":"No."}"#).unwrap();
        assert!(matches!(not, Answer::NotMade { job: 3, sentence } if sentence == "No."));
    }

    #[test]
    fn a_mesh_comes_back_as_it_was_and_half_of_one_is_refused() {
        let bytes = MapData::default().to_bytes(bots::cache::Stamp::now(0));
        let file = |bytes: &[u8]| vfs::StreamFile::whole(std::sync::Arc::new(bytes.to_vec()));
        assert_eq!(mesh(&file(&bytes)).unwrap(), MapData::default());
        assert!(mesh(&file(&bytes[..bytes.len() / 2])).is_err());
    }

    #[test]
    fn a_code_the_table_has_not_is_a_failed_build() {
        assert_eq!(refusal("variant_print", "x".into()).code, "variant_print");
        assert_eq!(refusal("zzz", "x".into()).code, "variant_build");
    }
}
