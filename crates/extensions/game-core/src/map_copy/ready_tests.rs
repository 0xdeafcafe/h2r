//! The copy machine held while its source resolves, and a donor map read
//! only once ready (docs/games/h1/asset-store.md, "Resolved ahead"): over a
//! VFS whose disc levels are store images that take a second to resolve,
//! the game thread's reads of another file, its look at the level and its
//! open of the level once ready each return within 50 ms, and only the
//! level asked for resolves.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use guest_layout::testing::FakeGuest;
use vfs::level_map::{ActiveSandbox, ImageJob, LevelBuilds, LevelMapBackend, SharedBuilds};
use vfs::store_map::LevelImage;

use super::*;

struct TempDir(PathBuf);
impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "h2-map-copy-ready-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join("disc/maps")).unwrap();
        Self(path)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const LEN: usize = 0x1000;

fn bytes(seed: u8) -> Vec<u8> {
    (0..LEN).map(|i| (i as u8).wrapping_mul(37) ^ (i >> 7) as u8 ^ seed).collect()
}

/// An image of `data` at `dir/<id>.{img,extents}`, one extent in the store
/// at `dir/raw` (as the vfs crate's level map tests build them).
fn image(dir: &Path, id: &str, data: &[u8]) -> LevelImage {
    use tags::repo::skeleton::{Extent, Extents, Skeleton};
    let (o, l, len) = (0x400u64, 0x200u64, data.len() as u64);
    let end = o + l;
    tags::repo::TagRepo::create(dir).unwrap().put_raw(&data[o as usize..end as usize]).unwrap();
    let mut skel = Skeleton { len, ranges: vec![(0, o), (end, len - end)], bytes: Vec::new() };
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

/// A builder whose every image takes a second, as a job off the builds'
/// lock; the jobs run: each one's level and the thread it ran on.
struct Slow {
    images: HashMap<String, LevelImage>,
    jobs: Jobs,
}

type Jobs = Arc<Mutex<Vec<(String, String)>>>;

/// The jobs run, by level.
fn counts(jobs: &Jobs) -> HashMap<String, u32> {
    let mut n = HashMap::new();
    for (level, _) in jobs.lock().unwrap().iter() {
        *n.entry(level.clone()).or_default() += 1;
    }
    n
}
impl LevelBuilds for Slow {
    fn id(&mut self, level: &str, _sandbox: &str) -> Result<Option<String>, String> {
        Ok(self.images.get(level).map(|i| i.id.clone()))
    }
    fn image(&mut self, level: &str, _sandbox: &str) -> Result<Option<LevelImage>, String> {
        std::thread::sleep(Duration::from_secs(1));
        Ok(self.images.get(level).cloned())
    }
    fn image_job(&mut self, level: &str, _sandbox: &str) -> Result<Option<ImageJob>, String> {
        let (img, jobs, level) = (self.images.get(level).cloned(), Arc::clone(&self.jobs), level.to_owned());
        Ok(Some(Box::new(move || {
            std::thread::sleep(Duration::from_secs(1));
            let thread = std::thread::current().name().unwrap_or("").to_owned();
            jobs.lock().unwrap().push((level, thread));
            Ok(img)
        })))
    }
}

struct Rig {
    _dir: TempDir,
    vfs: Arc<Mutex<vfs::Vfs>>,
    jobs: Jobs,
    /// Each level's image bytes.
    data: HashMap<String, Vec<u8>>,
}

/// A disc of three campaign levels (`c0`, `c1`, `c2`), each a store image that
/// takes a second to resolve, and a file that is no level, over the DVD
/// of a VFS.
fn rig(tag: &str) -> Rig {
    let dir = TempDir::new(tag);
    let (mut images, mut data) = (HashMap::new(), HashMap::new());
    for (i, l) in ["c0", "c1", "c2"].iter().enumerate() {
        std::fs::write(dir.0.join(format!("disc/maps/{l}.map")), vec![0xee; LEN]).unwrap();
        let d = bytes(i as u8 + 1);
        images.insert(l.to_string(), image(&dir.0, &format!("{l}id"), &d));
        data.insert(l.to_string(), d);
    }
    std::fs::write(dir.0.join("disc/maps/other.bin"), bytes(9)).unwrap();
    let jobs: Jobs = Arc::new(Mutex::new(Vec::new()));
    let builds = SharedBuilds(Arc::new(Mutex::new(Slow { images, jobs: Arc::clone(&jobs) })) as Arc<Mutex<dyn LevelBuilds>>);
    let backend = LevelMapBackend::new(
        vfs::DirDiscBackend::open(dir.0.join("disc")).unwrap(),
        &dir.0,
        builds,
        ActiveSandbox::default(),
    );
    let mut v = vfs::Vfs::new();
    v.mount(vfs::CDROM_DEVICE, backend).unwrap();
    Rig { _dir: dir, vfs: Arc::new(Mutex::new(v)), jobs, data }
}

fn file(level: &str) -> String {
    format!("{}\\maps\\{level}.map", vfs::CDROM_DEVICE)
}

/// The game's open and whole read of `name`, as the copy machine's.
fn read(v: &Mutex<vfs::Vfs>, name: &str) -> Vec<u8> {
    let mut v = v.lock().unwrap();
    let h = v.open(name, vfs::OpenOptions::default()).unwrap().handle;
    let mut buf = vec![0u8; LEN];
    assert_eq!(v.read(h, vfs::Offset::Absolute(0), &mut buf).unwrap(), LEN);
    v.close(h).unwrap();
    buf
}

/// The copy machine in state 1 with `path` to open.
fn opening(path: &str) -> FakeGuest {
    let mut g = FakeGuest::new();
    let mut p = path.as_bytes().to_vec();
    p.resize(SOURCE_PATH_LEN, 0);
    g.put_u32(crate::map_slots::STATE, OPEN_STATE).put(SOURCE_PATH, &p);
    g
}

#[test]
fn the_machine_holds_only_its_open_in_the_drawing_loops() {
    let g = opening("d:\\maps\\c0.map");
    assert_eq!(opening_source(&g).as_deref(), Some("d:\\maps\\c0.map"));
    let mut other = opening("d:\\maps\\c0.map");
    other.put_u32(crate::map_slots::STATE, 2);
    assert_eq!(opening_source(&other), None, "only state 1 opens");
    assert!(may_hold(MAIN_LOOP_RETURN) && may_hold(LOADING_LOOP_RETURN));
    assert!(!may_hold(0x0021_3fc5), "the flush loop opens at once");
    assert!(player_waits(LOADING_LOOP_RETURN), "the loading screen is the player waiting");
    assert!(!player_waits(MAIN_LOOP_RETURN), "the menu's prediction stays at background priority");
}

/// The menu's predictive copy asks for `c0` (state 1, `d:\maps\c0.map`):
/// each frame the hook looks (`source_waits`) and holds the step while the
/// level resolves on the level backend's worker. Every look and every game
/// read of another file returns within 50 ms; once ready, the machine's open
/// and read of `c0` returns within 50 ms with the image's bytes; `c1`, which
/// nothing asked for, never resolves.
#[test]
fn a_held_copy_opens_its_level_without_the_game_waiting() {
    let r = rig("copy");
    let path = opening_source(&opening("d:\\maps\\c0.map")).unwrap();
    let other = format!("{}\\maps\\other.bin", vfs::CDROM_DEVICE);
    let end = Instant::now() + Duration::from_secs(60);
    let (mut worst, mut frames) = (Duration::ZERO, 0);
    loop {
        assert!(Instant::now() < end, "c0 was never ready");
        let t = Instant::now();
        let held = source_waits(&r.vfs, &path, false);
        assert_eq!(read(&r.vfs, &other), bytes(9));
        worst = worst.max(t.elapsed());
        if !held {
            break;
        }
        frames += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(frames > 10, "the copy was held while c0 resolved ({frames} frames)");
    assert!(worst < Duration::from_millis(50), "a frame waited {worst:?}");

    let t = Instant::now();
    let got = read(&r.vfs, &file("c0"));
    let took = t.elapsed();
    assert_eq!(got, r.data["c0"], "the image's bytes");
    assert!(took < Duration::from_millis(50), "the machine's open of c0 waited {took:?}");
    assert_eq!(counts(&r.jobs), HashMap::from([("c0".to_owned(), 1)]), "only the predicted level resolved");
}

/// A donor map (the Forge hologram material's `00a_introduction`) read on
/// another thread through `when_ready`, as `native_map::open_ready` does:
/// its first look finds the level not ready and asks for it, and later
/// looks read it once ready. While it resolves the game thread's reads of
/// another file each return within 50 ms: the reader never holds the VFS
/// lock across the resolve, as `native_map::open` of a cold level did.
#[test]
fn a_donor_map_read_when_ready_holds_up_no_game_read() {
    let r = rig("donor");
    let name = file("c1");
    let reader = {
        let (v, name) = (Arc::clone(&r.vfs), name.clone());
        std::thread::spawn(move || {
            let end = Instant::now() + Duration::from_secs(60);
            let mut misses = 0;
            loop {
                assert!(Instant::now() < end, "c1 was never ready");
                let got = crate::native_map::when_ready(&v, &name, || {
                    let Some(vfs::FileSource::Stream(f)) = v.lock().unwrap().file_source(&name) else {
                        panic!("a store level is a stream");
                    };
                    let mut out = vec![0u8; f.len() as usize];
                    let mut at = 0;
                    while at < out.len() {
                        let n = f.read_at(at as u64, &mut out[at..]).unwrap();
                        assert!(n > 0);
                        at += n;
                    }
                    out
                });
                match got {
                    Some(out) => return (out, misses),
                    None => misses += 1,
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        })
    };
    let other = format!("{}\\maps\\other.bin", vfs::CDROM_DEVICE);
    let (mut worst, mut turns) = (Duration::ZERO, 0);
    while !reader.is_finished() {
        let t = Instant::now();
        assert_eq!(read(&r.vfs, &other), bytes(9));
        worst = worst.max(t.elapsed());
        turns += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
    let (got, misses) = reader.join().unwrap();
    assert_eq!(got, r.data["c1"], "the image's bytes");
    assert!(misses > 0, "the first look found c1 not ready");
    assert!(turns > 10, "the game thread ran while c1 resolved ({turns} turns)");
    assert!(worst < Duration::from_millis(50), "a game read waited {worst:?}");
    assert_eq!(counts(&r.jobs), HashMap::from([("c1".to_owned(), 1)]), "only the asked level resolved");
}

/// The hook's looks at `level` from a call returning to `ret`, each frame
/// with a game read of another file, until the level is ready: the frames
/// held and the slowest frame.
fn hold(r: &Rig, level: &str, ret: u32) -> (u32, Duration) {
    let path = opening_source(&opening(&format!("d:\\maps\\{level}.map"))).unwrap();
    let other = format!("{}\\maps\\other.bin", vfs::CDROM_DEVICE);
    let end = Instant::now() + Duration::from_secs(60);
    let (mut worst, mut frames) = (Duration::ZERO, 0);
    loop {
        assert!(Instant::now() < end, "{level} was never ready");
        let t = Instant::now();
        let held = source_waits(&r.vfs, &path, player_waits(ret));
        assert_eq!(read(&r.vfs, &other), bytes(9));
        worst = worst.max(t.elapsed());
        if !held {
            return (frames, worst);
        }
        frames += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The loading screen's hold (`0x1639c2`) is the player waiting: its level
/// (`c0`) resolves on a thread of its own at a load's priority
/// (`vfs-level-open`), not behind the worker's background work. The main
/// loop's prediction (`0x12b571`, `c1`) resolves on the background worker
/// (`vfs-level-ahead`). A loading-screen hold of a level the worker already
/// has in hand (`c2`, asked for by the menu first) raises the worker rather
/// than resolving the level twice. Every frame stays under 50 ms.
#[test]
fn a_loading_screen_hold_resolves_at_load_priority_and_the_menus_at_background() {
    let r = rig("urgent");
    let (frames, worst) = hold(&r, "c0", LOADING_LOOP_RETURN);
    assert!(frames > 10 && worst < Duration::from_millis(50), "c0: {frames} frames, worst {worst:?}");
    let (frames, worst) = hold(&r, "c1", MAIN_LOOP_RETURN);
    assert!(frames > 10 && worst < Duration::from_millis(50), "c1: {frames} frames, worst {worst:?}");

    // The menu asks for c2; once the worker has it in hand, the loading
    // screen holds it too.
    let c2 = opening_source(&opening("d:\\maps\\c2.map")).unwrap();
    assert!(source_waits(&r.vfs, &c2, player_waits(MAIN_LOOP_RETURN)));
    std::thread::sleep(Duration::from_millis(300));
    let (frames, worst) = hold(&r, "c2", LOADING_LOOP_RETURN);
    assert!(frames > 5 && worst < Duration::from_millis(50), "c2: {frames} frames, worst {worst:?}");

    let jobs = r.jobs.lock().unwrap().clone();
    let on = |level: &str| jobs.iter().filter(|(l, _)| l == level).map(|(_, t)| t.as_str()).collect::<Vec<_>>();
    assert_eq!(on("c0"), ["vfs-level-open"], "the loading screen's level on its own thread");
    assert_eq!(on("c1"), ["vfs-level-ahead"], "the menu's prediction on the background worker");
    assert_eq!(on("c2"), ["vfs-level-ahead"], "a level in hand is raised, not resolved twice");
    assert_eq!(jobs.len(), 3);
}
