//! Levels served by (level, sandbox) (docs/games/h1/asset-store.md, slice 6):
//! an invented store and an invented disc whose map holds other bytes, so a
//! byte from the disc shows.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tags::repo::TagRepo;
use tags::repo::skeleton::{Extent, Extents, Skeleton};
use vfs::level_map::{ActiveSandbox, LevelBuilds, LevelMapBackend, SharedBuilds};
use vfs::store_map::LevelImage;
use vfs::*;

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "h2-level-map-it-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn bytes(seed: u8, len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| (i.wrapping_mul(37) as u8) ^ (i >> 9) as u8 ^ seed)
        .collect()
}

fn meta(len: u64, dir: bool) -> Metadata {
    Metadata {
        basic: BasicInfo {
            attributes: ATTR_READONLY | if dir { ATTR_DIRECTORY } else { 0 },
            ..Default::default()
        },
        end_of_file: len,
        allocation_size: len.div_ceil(2048) * 2048,
    }
}

/// A disc of one map.
struct Disc(String, Vec<u8>);
impl Backend for Disc {
    fn read_only(&self) -> bool {
        true
    }
    fn stat(&mut self, path: &str) -> Result<Metadata> {
        if path.eq_ignore_ascii_case("maps") {
            return Ok(meta(0, true));
        }
        if path.eq_ignore_ascii_case(&self.0) {
            return Ok(meta(self.1.len() as u64, false));
        }
        Err(Error::ObjectNameNotFound)
    }
    fn read_directory(&mut self, _path: &str) -> Result<Vec<DirectoryEntry>> {
        Ok(vec![DirectoryEntry {
            name: "level.map".into(),
            metadata: meta(self.1.len() as u64, false),
        }])
    }
    fn read_at(&mut self, path: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        if !path.eq_ignore_ascii_case(&self.0) {
            return Err(Error::ObjectNameNotFound);
        }
        let start = (offset as usize).min(self.1.len());
        let n = (self.1.len() - start).min(buffer.len());
        buffer[..n].copy_from_slice(&self.1[start..start + n]);
        Ok(n)
    }
    fn volume_info(&mut self) -> Result<VolumeInfo> {
        Err(Error::NotSupported)
    }
}

const LEN: usize = 0x3000;
const RAW: (u64, u64) = (0x1000, 0x400);

/// An image of `data` under `dir`, its extent at `RAW` a raw file of `store`.
fn image(dir: &Path, store: &Path, id: &str, data: &[u8]) -> LevelImage {
    let len = data.len() as u64;
    let (o, l) = RAW;
    let end = o + l;
    TagRepo::create(store)
        .unwrap()
        .put_raw(&data[o as usize..end as usize])
        .unwrap();
    let mut skel = Skeleton {
        len,
        ranges: vec![(0, o), (end, len - end)],
        bytes: Vec::new(),
    };
    skel.bytes.extend_from_slice(&data[..o as usize]);
    skel.bytes.extend_from_slice(&data[end as usize..]);
    let ext = Extents {
        file: tags::repo::hex(&tags::repo::sha256(data)),
        len,
        extents: vec![Extent {
            offset: o,
            len: l,
            hash: tags::repo::hex(&tags::repo::sha256(&data[o as usize..end as usize])),
        }],
    };
    let img = LevelImage {
        id: id.to_owned(),
        skeleton: dir.join(format!("{id}.img")),
        extents: dir.join(format!("{id}.extents")),
    };
    std::fs::write(&img.skeleton, skel.encode().unwrap()).unwrap();
    std::fs::write(&img.extents, ext.to_text()).unwrap();
    img
}

type Answer = std::result::Result<Option<LevelImage>, String>;

/// (level, sandbox) to its answer; a pair with none is native.
#[derive(Default)]
struct Fake {
    answers: HashMap<(String, String), Answer>,
    id_checks: usize,
    /// The thread of each `image` and `build_job` call, with its level.
    calls: Vec<(std::thread::ThreadId, String)>,
}
impl Fake {
    fn answer(&self, level: &str, sandbox: &str) -> Answer {
        self.answers
            .get(&(level.to_owned(), sandbox.to_owned()))
            .cloned()
            .unwrap_or(Ok(None))
    }
}
impl LevelBuilds for Fake {
    fn id(&mut self, level: &str, sandbox: &str) -> std::result::Result<Option<String>, String> {
        self.id_checks += 1;
        self.answer(level, sandbox).map(|a| a.map(|i| i.id))
    }
    fn image(&mut self, level: &str, sandbox: &str) -> Answer {
        self.calls.push((std::thread::current().id(), level.to_owned()));
        self.answer(level, sandbox)
    }
    fn build_job(
        &mut self,
        level: &str,
        _sandbox: &str,
    ) -> std::result::Result<Option<vfs::level_map::BuildJob>, String> {
        self.calls.push((std::thread::current().id(), level.to_owned()));
        Ok(None)
    }
}

struct Rig {
    dir: TempDir,
    fake: Arc<Mutex<Fake>>,
    active: ActiveSandbox,
    backend: LevelMapBackend<Disc>,
    disc: Vec<u8>,
}

fn rig() -> Rig {
    let dir = TempDir::new();
    let disc = bytes(0xff, LEN);
    let fake = Arc::new(Mutex::new(Fake::default()));
    let active = ActiveSandbox::default();
    let shared = SharedBuilds(fake.clone() as Arc<Mutex<dyn LevelBuilds>>);
    let backend = LevelMapBackend::new(
        Disc("maps\\level.map".into(), disc.clone()),
        &dir.0,
        shared,
        active.clone(),
    );
    Rig {
        dir,
        fake,
        active,
        backend,
        disc,
    }
}

impl Rig {
    fn give(&self, level: &str, sandbox: &str, a: Answer) {
        self.fake
            .lock()
            .unwrap()
            .answers
            .insert((level.to_owned(), sandbox.to_owned()), a);
    }
    fn read(&mut self, n: usize) -> Vec<u8> {
        let mut buf = vec![0u8; n];
        let got = self.backend.read_at("maps\\level.map", 0, &mut buf).unwrap();
        buf.truncate(got);
        buf
    }
}

const PATH: &str = "maps\\level.map";

#[test]
fn level_map_only_checks_a_build_id_after_serving_the_map() {
    let mut r = rig();
    assert!(!r.backend.map_changed(PATH));
    assert_eq!(r.fake.lock().unwrap().id_checks, 0);
    r.backend.stat(PATH).unwrap();
    assert!(!r.backend.map_changed(PATH));
    assert_eq!(r.fake.lock().unwrap().id_checks, 1);
}

/// The native sandbox is the inner backend's file; another is its image,
/// built for that pair.
#[test]
fn level_map_serves_native_from_the_disc_and_a_sandbox_from_its_image() {
    let mut r = rig();
    let built = bytes(3, LEN + 0x40);
    let img = image(&r.dir.0, &r.dir.0, "aaaa", &built);
    r.give("level", "halo1", Ok(Some(img)));
    assert_eq!(r.backend.stat(PATH).unwrap().end_of_file, LEN as u64);
    assert_eq!(r.read(LEN), r.disc);
    assert_eq!(r.backend.level_of("level"), None);

    r.active.set("halo1");
    assert!(r.backend.map_changed(PATH), "native to halo1 is a change");
    r.backend.opened(PATH);
    assert_eq!(r.backend.stat(PATH).unwrap().end_of_file, built.len() as u64);
    assert_eq!(r.read(built.len()), built);
    assert_eq!(r.backend.level_of("level"), Some("aaaa"));
    assert_eq!(r.backend.sandbox_of("level"), Some("halo1"));
    let listed = r.backend.read_directory("maps").unwrap();
    assert_eq!(listed[0].metadata.end_of_file, built.len() as u64);
}

/// A level served from its image is a stream of the image's bytes to a
/// reader outside the VFS (the native renderer's map open); a native one
/// is the inner backend's source.
#[test]
fn level_map_an_image_is_a_file_source_of_its_bytes() {
    let mut r = rig();
    let built = bytes(5, LEN + 0x40);
    let img = image(&r.dir.0, &r.dir.0, "bbbb", &built);
    r.give("level", "halo1", Ok(Some(img)));
    r.active.set("halo1");
    r.backend.opened(PATH);
    let Some(FileSource::Stream(f)) = r.backend.file_source(PATH) else {
        panic!("an image is a stream");
    };
    assert_eq!(f.len(), built.len() as u64);
    let mut got = vec![0u8; built.len()];
    let mut at = 0;
    while at < got.len() {
        let n = f.read_at(at as u64, &mut got[at..]).unwrap();
        assert!(n > 0, "short at {at}");
        at += n;
    }
    assert_eq!(got, built);
    // The VFS's own reads go on from where they were.
    assert_eq!(r.read(built.len()), built);
}

/// A file open keeps its image when the sandbox changes; `map_changed`
/// reports the change once; the next open has the other image.
#[test]
fn level_map_an_open_file_keeps_its_image_when_the_sandbox_changes() {
    let mut r = rig();
    let one = bytes(1, LEN);
    let two = bytes(2, LEN + 0x10);
    let a = image(&r.dir.0, &r.dir.0, "aaaa", &one);
    let b = image(&r.dir.0, &r.dir.0, "bbbb", &two);
    r.give("level", "halo1", Ok(Some(a)));
    r.give("level", "halo2", Ok(Some(b)));
    r.active.set("halo1");
    r.backend.opened(PATH);
    assert_eq!(r.read(LEN), one);
    assert!(!r.backend.map_changed(PATH));

    r.active.set("halo2");
    assert!(r.backend.map_changed(PATH), "the sandbox moved");
    assert_eq!(r.read(LEN), one, "the open handle keeps what it opened");
    assert!(!r.backend.map_changed(PATH), "reported once");
    r.backend.closed(PATH);
    r.backend.opened(PATH);
    assert_eq!(r.read(LEN + 0x10), two);
    assert_eq!(r.backend.stat(PATH).unwrap().end_of_file, (LEN + 0x10) as u64);
    assert_eq!(r.backend.level_of("level"), Some("bbbb"));
    assert!(!r.backend.map_changed(PATH));
}

/// The same sandbox over a store that changed (another `LevelId`) is a
/// changed map too; with nothing open it is taken at once.
#[test]
fn level_map_a_new_image_id_under_the_same_sandbox_is_a_changed_map() {
    let mut r = rig();
    let one = bytes(1, LEN);
    let two = bytes(5, LEN);
    r.give("level", "halo1", Ok(Some(image(&r.dir.0, &r.dir.0, "aaaa", &one))));
    r.active.set("halo1");
    assert_eq!(r.read(LEN), one);
    assert!(!r.backend.map_changed(PATH));
    r.give("level", "halo1", Ok(Some(image(&r.dir.0, &r.dir.0, "cccc", &two))));
    assert!(r.backend.map_changed(PATH));
    assert!(!r.backend.map_changed(PATH));
    assert_eq!(r.read(LEN), two);
}

/// A build that fails refuses the open, and never serves the disc's file
/// in its place.
#[test]
fn level_map_a_failed_build_refuses_the_open() {
    let mut r = rig();
    r.give("level", "halo1", Err("a key is missing: halo1\\x.weap".into()));
    r.active.set("halo1");
    assert!(r.backend.stat(PATH).is_err());
    let mut buf = [0u8; 16];
    assert!(r.backend.read_at(PATH, 0, &mut buf).is_err());
    // Back to native: the disc's.
    r.active.set("native");
    assert!(r.backend.map_changed(PATH));
    assert_eq!(r.read(LEN), r.disc);
}

#[test]
fn level_map_a_refused_stat_can_retry_under_another_sandbox_without_a_slot() {
    let mut r = rig();
    r.give("level", "bad", Err("missing tag".into()));
    r.active.set("bad");
    assert!(matches!(r.backend.stat(PATH), Err(Error::FileCorrupt)));

    // No slot was copied, so no map_changed call precedes this stat.
    r.active.set("native");
    assert_eq!(r.backend.stat(PATH).unwrap().end_of_file, LEN as u64);
    assert_eq!(r.read(LEN), r.disc);
}

#[test]
fn level_map_eviction_does_not_forget_a_copied_slots_build() {
    let mut r = rig();
    r.active.set("halo1");
    for (i, name) in ["level", "other", "third"].iter().enumerate() {
        let img = image(&r.dir.0, &r.dir.0, name, &bytes(i as u8, LEN));
        r.give(name, "halo1", Ok(Some(img)));
        let path = format!("maps\\{name}.map");
        r.backend.opened(&path);
        r.backend.closed(&path);
    }
    assert_eq!(r.backend.level_of("level"), None);
    assert!(!r.backend.map_changed(PATH), "eviction alone is no change");
    assert_eq!(r.backend.level_of("level"), None, "check leaves image cold");
    r.active.set("native");
    assert!(r.backend.map_changed(PATH), "the guest still holds halo1");
    assert!(!r.backend.map_changed(PATH), "reported once");
    assert_eq!(r.read(LEN), r.disc);
}

/// An image whose raw file is gone is refused where it loads, with the
/// hash in the line, not served until a copy of the whole map meets the
/// extent (a map copy stops there and the game returns to the menu).
#[test]
fn level_map_an_image_with_a_raw_file_gone_refuses_the_open() {
    let mut r = rig();
    let built = bytes(7, LEN);
    let img = image(&r.dir.0, &r.dir.0, "cccc", &built);
    let (o, l) = RAW;
    let hash = tags::repo::hex(&tags::repo::sha256(&built[o as usize..(o + l) as usize]));
    std::fs::remove_file(r.dir.0.join("raw").join(&hash[..2]).join(&hash)).unwrap();
    r.give("level", "halo1", Ok(Some(img)));
    r.active.set("halo1");
    assert!(matches!(r.backend.stat(PATH), Err(Error::FileCorrupt)));
    let mut buf = [0u8; 16];
    assert_eq!(r.backend.read_at(PATH, 0, &mut buf), Err(Error::FileCorrupt));
}

/// A scan over every level (the lighting rebuild's) keeps no image it has
/// closed past the newest two used; an open one stays, and a dropped one
/// serves its bytes again at its next open.
#[test]
fn level_map_drops_closed_images_past_the_newest_two() {
    let mut r = rig();
    r.active.set("halo1");
    let levels = ["l0", "l1", "l2", "l3"];
    let mut data = Vec::new();
    for (i, l) in levels.iter().enumerate() {
        let built = bytes(10 + i as u8, LEN);
        let img = image(&r.dir.0, &r.dir.0, &format!("id{i}"), &built);
        r.give(l, "halo1", Ok(Some(img)));
        data.push(built);
    }
    let path = |l: &str| format!("maps\\{l}.map");
    // l0 stays open through the scan.
    r.backend.opened(&path("l0"));
    for l in &levels[1..] {
        r.backend.opened(&path(l));
        assert_eq!(r.backend.stat(&path(l)).unwrap().end_of_file, LEN as u64);
        r.backend.closed(&path(l));
    }
    assert_eq!(r.backend.level_of("l0"), Some("id0"), "an open image is kept");
    assert_eq!(r.backend.level_of("l1"), None, "the oldest closed image is dropped");
    assert_eq!(r.backend.level_of("l2"), Some("id2"));
    assert_eq!(r.backend.level_of("l3"), Some("id3"));
    r.backend.opened(&path("l1"));
    let mut buf = vec![0u8; LEN];
    assert_eq!(r.backend.read_at(&path("l1"), 0, &mut buf).unwrap(), LEN);
    assert_eq!(buf, data[1], "a dropped level loads again");
}

#[test]
fn studio_pins_the_open_layout_and_streams_raw_ranges_on_both_paths() {
    use vfs::level_map::{LevelPaths, LevelServe};
    for imported in [false, true] {
        let mut r = rig();
        let data = bytes(0x21, LEN);
        let hash = tags::repo::hex(&tags::repo::sha256(&data));
        let img = image(&r.dir.0, &r.dir.0, "studio", &data);
        if imported {
            r.give("level", "native", Ok(Some(img)));
        } else {
            let maps = r.dir.0.join("maps");
            std::fs::create_dir_all(&maps).unwrap();
            std::fs::rename(img.skeleton, maps.join("level.skel")).unwrap();
            std::fs::rename(img.extents, maps.join("level.extents")).unwrap();
        }
        let mut serve = LevelServe {
            root: r.dir.0.clone(),
            builds: SharedBuilds(r.fake.clone()),
            active: r.active.clone(),
            paths: LevelPaths::default(),
            preview: None,
        };
        assert!(serve.pin_preview("level", &"ab".repeat(32), imported).is_err());
        assert!(serve.preview.is_none());
        serve.pin_preview("level", &hash, imported).unwrap();
        r.give("level", "native", Err("must not rebuild a pinned document".into()));
        r.backend = r.backend.with_preview(serve.preview.clone());
        assert_eq!(r.read(LEN), data);
        assert!(!r.backend.map_changed("maps\\level.map"));
        assert!(matches!(r.backend.file_source("maps\\level.map"), Some(FileSource::Stream(_))));
        let path = "offer\\level.map";
        serve.paths.register(path, "level");
        let mut offer = LevelMapBackend::on_paths(
            Disc(path.into(), r.disc), serve.root, serve.builds, serve.active, serve.paths,
        ).with_preview(serve.preview);
        let mut range = [0; 64];
        let at = RAW.0 - 16;
        assert_eq!(offer.read_at(path, at, &mut range).unwrap(), range.len());
        assert_eq!(range, &data[at as usize..at as usize + range.len()]);
    }
}

/// Three store levels at data-partition paths, each with an image under
/// `halo1` and `halo2`, served over a disc that holds none of them, with
/// `sandbox` in force from the start.
fn table_rig(sandbox: &str) -> (Rig, LevelMapBackend<Disc>, Vec<(String, Vec<u8>, Vec<u8>)>) {
    use vfs::level_map::LevelPaths;
    let r = rig();
    r.active.set(sandbox);
    let paths = LevelPaths::default();
    let mut levels = Vec::new();
    for (i, l) in ["t0", "t1", "t2"].iter().enumerate() {
        let one = bytes(40 + i as u8, LEN);
        let two = bytes(60 + i as u8, LEN + 0x20);
        let a = image(&r.dir.0, &r.dir.0, &format!("{l}a"), &one);
        let b = image(&r.dir.0, &r.dir.0, &format!("{l}b"), &two);
        r.give(l, "halo1", Ok(Some(a)));
        r.give(l, "halo2", Ok(Some(b)));
        paths.register(&format!("offer{i}\\{l}.map"), l);
        levels.push((format!("offer{i}\\{l}.map"), one, two));
    }
    let shared = SharedBuilds(r.fake.clone() as Arc<Mutex<dyn LevelBuilds>>);
    let table = LevelMapBackend::on_paths(
        Disc("maps\\level.map".into(), r.disc.clone()),
        &r.dir.0,
        shared,
        r.active.clone(),
        paths,
    );
    (r, table, levels)
}

fn read_all(b: &mut LevelMapBackend<Disc>, path: &str, len: usize) -> Vec<u8> {
    let mut buf = vec![0u8; len];
    assert_eq!(b.read_at(path, 0, &mut buf).unwrap(), len);
    buf
}

/// The thread that asks for a level (the game's, whose map list opens
/// every multiplayer level) never builds, opens or checks one: a level
/// not yet ready resolves on a thread of its own, over the DVD as over
/// the data partition's table, and serves the same bytes.
#[test]
fn level_map_a_load_on_the_game_thread_never_builds() {
    let game = std::thread::current().id();
    let (r, mut table, levels) = table_rig("halo1");
    for (path, one, _) in &levels {
        assert_eq!(table.stat(path).unwrap().end_of_file, LEN as u64);
        table.opened(path);
        assert_eq!(read_all(&mut table, path, LEN), *one);
        table.closed(path);
    }
    let mut dvd = rig();
    let built = bytes(9, LEN);
    let img = image(&dvd.dir.0, &dvd.dir.0, "dddd", &built);
    dvd.give("level", "halo1", Ok(Some(img)));
    dvd.active.set("halo1");
    assert_eq!(dvd.read(LEN), built);
    for fake in [&r.fake, &dvd.fake] {
        let calls = &fake.lock().unwrap().calls;
        assert!(!calls.is_empty(), "the levels were built somewhere");
        assert!(
            calls.iter().all(|(thread, _)| *thread != game),
            "a build ran on the asking thread: {calls:?}"
        );
    }
}

/// The table's levels are built and opened ahead under the sandbox in
/// force, once each: the map list reading every level again (past the
/// two idle images the backend holds) asks for no build, and a new
/// sandbox resolves each level again under it.
#[test]
fn level_map_table_levels_are_ready_ahead_once_per_sandbox() {
    let (r, mut table, levels) = table_rig("halo1");
    assert!(table.settle(std::time::Duration::from_secs(30)));
    assert_eq!(table.ready_levels(), 3);
    let builds = |r: &Rig| r.fake.lock().unwrap().calls.len();
    // build_job and image, once per level.
    assert_eq!(builds(&r), 6);
    for _ in 0..3 {
        for (path, one, _) in &levels {
            table.opened(path);
            assert_eq!(read_all(&mut table, path, LEN), *one);
            table.closed(path);
        }
    }
    assert_eq!(builds(&r), 6, "a listing read no level again");

    r.active.set("halo2");
    assert!(table.settle(std::time::Duration::from_secs(30)));
    assert_eq!(builds(&r), 12);
    for (path, _, two) in &levels {
        table.opened(path);
        assert_eq!(read_all(&mut table, path, LEN + 0x20), *two);
        table.closed(path);
    }
    assert_eq!(builds(&r), 12);
}

/// A builder whose every image takes `delay`: as a job off the builds'
/// lock (`image_job`), or under it (`image`, which the backend never calls
/// when there is a job).
struct Slow {
    images: HashMap<String, LevelImage>,
    jobs: Arc<AtomicU64>,
    delay: std::time::Duration,
}
impl LevelBuilds for Slow {
    fn id(&mut self, level: &str, _sandbox: &str) -> std::result::Result<Option<String>, String> {
        Ok(self.images.get(level).map(|i| i.id.clone()))
    }
    fn image(&mut self, level: &str, _sandbox: &str) -> Answer {
        std::thread::sleep(self.delay);
        Ok(self.images.get(level).cloned())
    }
    fn image_job(
        &mut self,
        level: &str,
        _sandbox: &str,
    ) -> std::result::Result<Option<vfs::level_map::ImageJob>, String> {
        let (img, jobs, delay) = (self.images.get(level).cloned(), Arc::clone(&self.jobs), self.delay);
        Ok(Some(Box::new(move || {
            std::thread::sleep(delay);
            jobs.fetch_add(1, Ordering::SeqCst);
            Ok(img)
        })))
    }
}

/// While two levels resolve (two seconds each) and a census reads them
/// as a background reader (asking for each, reading it once ready), the
/// game thread's read of another file through the same VFS and its
/// identity check (`LevelBuilds::id`, what `opened` and `map_changed`
/// ask) each return within 50 ms: no thread waits on a resolve with the
/// VFS or the builds' lock held.
#[test]
fn level_map_a_slow_resolve_holds_up_no_game_read_nor_identity_check() {
    use std::time::{Duration, Instant};
    use vfs::level_map::LevelPaths;
    const DEVICE: &str = "\\Device\\Levels";
    let dir = TempDir::new();
    let paths = LevelPaths::default();
    let mut images = HashMap::new();
    let mut levels = Vec::new();
    for (i, l) in ["s0", "s1"].iter().enumerate() {
        let data = bytes(80 + i as u8, LEN);
        images.insert(l.to_string(), image(&dir.0, &dir.0, &format!("{l}id"), &data));
        paths.register(&format!("maps\\{l}.map"), l);
        levels.push((format!("{DEVICE}\\maps\\{l}.map"), data));
    }
    let jobs = Arc::new(AtomicU64::new(0));
    let slow = Arc::new(Mutex::new(Slow {
        images,
        jobs: Arc::clone(&jobs),
        delay: Duration::from_secs(2),
    }));
    let active = ActiveSandbox::default();
    active.set("halo1");
    let disc = bytes(7, LEN);
    let backend = LevelMapBackend::on_paths(
        Disc("maps\\level.map".into(), disc.clone()),
        &dir.0,
        SharedBuilds(slow.clone() as Arc<Mutex<dyn LevelBuilds>>),
        active,
        paths,
    );
    let mut fs = Vfs::new();
    fs.mount(DEVICE, backend).unwrap();
    let fs = Arc::new(Mutex::new(fs));

    let census = {
        let (fs, levels) = (Arc::clone(&fs), levels.clone());
        std::thread::spawn(move || {
            vfs::level_map::background_reader();
            let end = Instant::now() + Duration::from_secs(60);
            for (path, data) in &levels {
                loop {
                    assert!(Instant::now() < end, "{path} was never ready");
                    let mut v = fs.lock().unwrap();
                    if v.resolves_on_use(path) {
                        assert!(v.prepare(path), "a store level is made ready when asked for");
                        drop(v);
                        std::thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    let h = v.open(path, OpenOptions::default()).unwrap().handle;
                    let mut buf = vec![0u8; data.len()];
                    assert_eq!(v.read(h, Offset::Absolute(0), &mut buf).unwrap(), data.len());
                    v.close(h).unwrap();
                    assert_eq!(&buf, data, "{path}: the image's bytes");
                    break;
                }
            }
        })
    };

    let other = format!("{DEVICE}\\maps\\level.map");
    let (mut worst_read, mut worst_id, mut turns) = (Duration::ZERO, Duration::ZERO, 0);
    while !census.is_finished() {
        let t = Instant::now();
        {
            let mut v = fs.lock().unwrap();
            let h = v.open(&other, OpenOptions::default()).unwrap().handle;
            let mut buf = vec![0u8; LEN];
            assert_eq!(v.read(h, Offset::Absolute(0), &mut buf).unwrap(), LEN);
            v.close(h).unwrap();
            assert_eq!(buf, disc);
        }
        worst_read = worst_read.max(t.elapsed());
        let t = Instant::now();
        assert_eq!(slow.lock().unwrap().id("s0", "halo1").unwrap().as_deref(), Some("s0id"));
        worst_id = worst_id.max(t.elapsed());
        turns += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
    census.join().unwrap();
    assert!(jobs.load(Ordering::SeqCst) >= 2, "both levels resolved through their jobs");
    assert!(turns > 10, "the game thread ran while the levels resolved ({turns} turns)");
    assert!(worst_read < Duration::from_millis(50), "a game read waited {worst_read:?}");
    assert!(worst_id < Duration::from_millis(50), "an identity check waited {worst_id:?}");
}

/// A disc of several files: `maps\` and whatever else, by lower-case path.
struct Shelf(HashMap<String, Vec<u8>>);
impl Backend for Shelf {
    fn read_only(&self) -> bool {
        true
    }
    fn stat(&mut self, path: &str) -> Result<Metadata> {
        if path.eq_ignore_ascii_case("maps") {
            return Ok(meta(0, true));
        }
        let f = self.0.get(&path.to_ascii_lowercase()).ok_or(Error::ObjectNameNotFound)?;
        Ok(meta(f.len() as u64, false))
    }
    fn read_directory(&mut self, path: &str) -> Result<Vec<DirectoryEntry>> {
        let dir = format!("{}\\", path.to_ascii_lowercase());
        Ok(self
            .0
            .iter()
            .filter_map(|(p, f)| {
                let name = p.strip_prefix(&dir).filter(|n| !n.contains('\\'))?;
                Some(DirectoryEntry {
                    name: name.to_owned(),
                    metadata: meta(f.len() as u64, false),
                })
            })
            .collect())
    }
    fn read_at(&mut self, path: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        let f = self.0.get(&path.to_ascii_lowercase()).ok_or(Error::ObjectNameNotFound)?;
        let start = (offset as usize).min(f.len());
        let n = (f.len() - start).min(buffer.len());
        buffer[..n].copy_from_slice(&f[start..start + n]);
        Ok(n)
    }
    fn volume_info(&mut self) -> Result<VolumeInfo> {
        Err(Error::NotSupported)
    }
}

/// A disc map of `len` bytes whose 0x800-byte header (`daeh` ... `toof`)
/// has cache type `kind` (0 campaign, 1 multiplayer, 2 main menu).
fn disc_map(kind: u32, seed: u8, len: usize) -> Vec<u8> {
    let mut m = bytes(seed, len);
    m[..4].copy_from_slice(b"daeh");
    m[0x140..0x144].copy_from_slice(&kind.to_le_bytes());
    m[0x7fc..0x800].copy_from_slice(b"toof");
    m
}

/// A disc of two campaign levels (`c0`, `c1`), a multiplayer level (`m0`)
/// and the main menu, each with an image in the store that takes `delay`
/// to resolve, served over the DVD (`LevelMapBackend::new`) with `sandbox`
/// in force from the start.
fn campaign_disc(
    dir: &TempDir,
    sandbox: &str,
    delay: std::time::Duration,
) -> (LevelMapBackend<Shelf>, ActiveSandbox, Arc<AtomicU64>, Vec<(String, Vec<u8>)>) {
    let mut files = HashMap::new();
    let mut images = HashMap::new();
    let mut levels = Vec::new();
    for (i, (l, kind)) in [("c0", 0), ("c1", 0), ("m0", 1), ("mainmenu", 2)].iter().enumerate() {
        files.insert(format!("maps\\{l}.map"), disc_map(*kind, 90 + i as u8, LEN));
        let data = bytes(100 + i as u8, LEN);
        images.insert(l.to_string(), image(&dir.0, &dir.0, &format!("{l}id"), &data));
        if *kind == 0 {
            levels.push((format!("maps\\{l}.map"), data));
        }
    }
    files.insert("maps\\notes.txt".into(), bytes(7, LEN));
    let jobs = Arc::new(AtomicU64::new(0));
    let slow = Arc::new(Mutex::new(Slow { images, jobs: Arc::clone(&jobs), delay }));
    let active = ActiveSandbox::default();
    active.set(sandbox);
    let backend = LevelMapBackend::new(
        Shelf(files),
        &dir.0,
        SharedBuilds(slow as Arc<Mutex<dyn LevelBuilds>>),
        active.clone(),
    );
    (backend, active, jobs, levels)
}

/// The guest opens campaign levels in the menus (the main loop's predictive
/// copy, `0x163820`, opens the session's level on the game thread) and our
/// readers open one at a game's start (the Forge hologram material from
/// `00a_introduction`). Over the DVD the worker resolves the disc's
/// campaign levels ahead under the native sandbox, and only them (not the
/// multiplayer level, not the main menu): while they resolve (half a second
/// each) the game thread's read of another file and its identity check
/// each return within 50 ms, and once they are ready the game's open and
/// read of each returns within 50 ms, with its image's bytes and no
/// resolve of its own.
#[test]
fn level_map_campaign_levels_are_ready_before_the_game_opens_them() {
    use std::time::{Duration, Instant};
    const DEVICE: &str = "\\Device\\Disc";
    let dir = TempDir::new();
    let (backend, _active, jobs, levels) =
        campaign_disc(&dir, vfs::level_map::NATIVE, Duration::from_millis(500));
    let mut fs = Vfs::new();
    fs.mount(DEVICE, backend).unwrap();

    let other = format!("{DEVICE}\\maps\\notes.txt");
    let end = Instant::now() + Duration::from_secs(60);
    let (mut worst_read, mut turns) = (Duration::ZERO, 0);
    loop {
        // Not ready: a first look would wait (asked as a background reader,
        // which only looks).
        let pending = levels.iter().any(|(path, _)| {
            vfs::level_map::as_background_reader(|| fs.resolves_on_use(&format!("{DEVICE}\\{path}")))
        });
        if !pending {
            break;
        }
        assert!(Instant::now() < end, "the campaign levels were never ready");
        let t = Instant::now();
        let h = fs.open(&other, OpenOptions::default()).unwrap().handle;
        let mut buf = vec![0u8; LEN];
        assert_eq!(fs.read(h, Offset::Absolute(0), &mut buf).unwrap(), LEN);
        fs.close(h).unwrap();
        worst_read = worst_read.max(t.elapsed());
        turns += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(turns > 10, "the game thread ran while the levels resolved ({turns} turns)");
    assert!(worst_read < Duration::from_millis(50), "a game read waited {worst_read:?}");
    assert_eq!(jobs.load(Ordering::SeqCst), 2, "the two campaign levels resolved ahead, nothing else");

    for (path, data) in &levels {
        let t = Instant::now();
        let h = fs.open(&format!("{DEVICE}\\{path}"), OpenOptions::default()).unwrap().handle;
        let mut buf = vec![0u8; data.len()];
        assert_eq!(fs.read(h, Offset::Absolute(0), &mut buf).unwrap(), data.len());
        fs.close(h).unwrap();
        let took = t.elapsed();
        assert_eq!(&buf, data, "{path}: the image's bytes");
        assert!(took < Duration::from_millis(50), "the game's open of {path} waited {took:?}");
    }
    assert_eq!(jobs.load(Ordering::SeqCst), 2, "the game's opens resolved nothing");
}

/// Under another sandbox a campaign level is a build of its own: none is
/// resolved ahead. Back under the native sandbox, the disc's campaign
/// levels are, and only they.
#[test]
fn level_map_campaign_levels_are_resolved_ahead_under_the_native_sandbox_only() {
    use std::time::Duration;
    let dir = TempDir::new();
    let (backend, active, jobs, _) = campaign_disc(&dir, "halo1", Duration::from_millis(50));
    assert!(backend.settle(Duration::from_secs(30)));
    assert_eq!(backend.ready_levels(), 0);
    assert_eq!(jobs.load(Ordering::SeqCst), 0, "no campaign level resolved under halo1");

    active.set(vfs::level_map::NATIVE);
    assert!(backend.settle(Duration::from_secs(60)));
    assert_eq!(backend.ready_levels(), 2);
    assert_eq!(jobs.load(Ordering::SeqCst), 2, "c0 and c1, not m0 nor the main menu");
}
