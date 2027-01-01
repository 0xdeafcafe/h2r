use super::*;
use crate::los::Walls;
use crate::nav::{NavMesh, Poly};

/// A synthetic cache header: the signatures, the name, the kind and a
/// checksum word.
fn header(name: &str, kind: u32, checksum: u32) -> Vec<u8> {
    let mut h = vec![0u8; MAP_HEADER_LEN];
    h[..4].copy_from_slice(b"daeh");
    h[4..8].copy_from_slice(&8u32.to_le_bytes());
    h[0x140..0x144].copy_from_slice(&kind.to_le_bytes());
    h[0x198..0x198 + name.len()].copy_from_slice(name.as_bytes());
    h[0x2d0..0x2d4].copy_from_slice(&checksum.to_le_bytes());
    h[0x7fc..].copy_from_slice(b"toof");
    h
}

fn data(bsp: f32) -> MapData {
    MapData {
        places: Default::default(),
        nav: NavMesh::new(
            vec![Poly::new(vec![[bsp, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 2.0, 0.0]])],
            vec![],
        ),
        walls: Walls::new(vec![[[5.0, 0.0, 0.0], [5.0, 1.0, 0.0], [5.0, 0.0, 1.0]]]),
    }
}

type Log = Arc<Mutex<Vec<String>>>;

struct Fake {
    key: String,
    header: Vec<u8>,
    bsps: usize,
    builds: Log,
}

impl Source for Fake {
    fn key(&self) -> &str {
        &self.key
    }
    fn header(&mut self) -> Result<Vec<u8>, String> {
        Ok(self.header.clone())
    }
    fn build(&mut self) -> Result<Vec<MapData>, String> {
        self.builds.lock().unwrap().push(self.key.clone());
        if self.bsps == 0 {
            return Err("no collision".into());
        }
        Ok((0..self.bsps).map(|k| data(k as f32)).collect())
    }
}

/// `(key, kind, checksum)` maps, all one BSP.
fn scan_of(maps: Arc<Mutex<Vec<(String, u32, u32)>>>, builds: Log) -> Scan {
    Box::new(move || {
        maps.lock()
            .unwrap()
            .iter()
            .map(|(k, kind, sum)| {
                Box::new(Fake {
                    key: k.clone(),
                    header: header(k, *kind, *sum),
                    bsps: 1,
                    builds: Arc::clone(&builds),
                }) as Box<dyn Source>
            })
            .collect()
    })
}

fn maps(list: &[(&str, u32, u32)]) -> Arc<Mutex<Vec<(String, u32, u32)>>> {
    Arc::new(Mutex::new(
        list.iter().map(|&(k, a, b)| (k.to_owned(), a, b)).collect(),
    ))
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bots-autonav-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const MP: u32 = 1;
const CAMPAIGN: u32 = 0;

#[test]
fn builder_relocated_equipment_and_starts_still_seed_navigation() {
    use map::build::{Block, TagPayload::Built, TagSet};
    use map::{CacheType, FourCC, Map};
    use std::io::Cursor;

    let mut set = TagSet::new(CacheType::Multiplayer, "pad", "pad");
    for group in [b"eqip", b"itmc", b"matg", b"scnr"] {
        set.add_group(FourCC(*group), None, None);
    }
    let item = set
        .add_tag(FourCC(*b"eqip"), "overshield", Built(Block::zeroed(4)))
        .unwrap();
    let mut choice = Block::zeroed(0x10);
    choice.tag_id(8, item);
    let mut collection = Block::zeroed(0x10);
    collection.block(0, 1, choice);
    let id = set
        .add_tag(FourCC(*b"itmc"), "shield", Built(collection))
        .unwrap();

    // Match Incursion's two equipment records and eight starts. The builder
    // stores shared blocks only in their first owner, outside the scenario.
    let mut equipment = Block::zeroed(2 * 0x90).shared(1);
    equipment.tag_id(0x90 + 0x5c, id).put_f32(0x90 + 0x40, 1.);
    let mut starts = Block::zeroed(8 * 0x34).shared(2);
    starts.put_f32(7 * 0x34, -4.5);
    let mut owner = Block::zeroed(16);
    owner
        .block(0, 2, equipment.clone())
        .block(8, 8, starts.clone());
    set.globals = set
        .add_tag(FourCC(*b"matg"), "globals", Built(owner))
        .unwrap();
    let mut scenario = Block::zeroed(0x338);
    scenario.block(0x120, 2, equipment).block(0x100, 8, starts);
    set.scenario = set
        .add_tag(FourCC(*b"scnr"), "pad", Built(scenario))
        .unwrap();

    let mut map = Map::from_reader(Cursor::new(set.build().unwrap().0)).unwrap();
    let mut bytes = map.read_tag_bytes(set.scenario).unwrap();
    assert_eq!(bytes.len(), 0x338);
    let pads = pads::read(&bytes, &mut map).unwrap();
    assert_eq!(pads.len(), 1);
    assert_eq!((pads[0].site, pads[0].at), (1, [1., 0., 0.]));
    let points = scenario_starts(&bytes, &mut map).unwrap();
    assert_eq!(points.len(), 8);
    assert_eq!(points[7], [-4.5, 0., 0.]);
    mark_in_map(&mut map, &mut data(0.)).unwrap();

    // A pointer outside the map's metadata must still fail the build.
    bytes[0x124..0x128].fill(0xff);
    assert!(pads::read(&bytes, &mut map).is_err());
    bytes[0x104..0x108].fill(0xff);
    assert!(scenario_starts(&bytes, &mut map).is_err());
}

#[test]
fn the_switch_is_on_unless_set_to_off() {
    assert!(enabled(None));
    assert!(enabled(Some("")));
    assert!(enabled(Some("1")));
    assert!(enabled(Some("on")));
    for off in ["0", " 0 ", "off", "OFF", "false", "no"] {
        assert!(!enabled(Some(off)), "{off:?}");
    }
}

#[test]
fn the_header_gives_name_kind_and_a_fingerprint_of_every_byte() {
    let h = MapHeader::parse(&header("lockout", MP, 7)).unwrap();
    assert_eq!(h.name, "lockout");
    assert!(h.multiplayer);
    assert_eq!(h.kind, map::CacheType::Multiplayer);
    assert!(!MapHeader::parse(&header("01a_tutorial", CAMPAIGN, 7)).unwrap().multiplayer);
    // An edit changes the checksum, so the fingerprint.
    let other = MapHeader::parse(&header("lockout", MP, 8)).unwrap();
    assert_ne!(h.fingerprint, other.fingerprint);
    assert_eq!(h.fingerprint, MapHeader::parse(&header("lockout", MP, 7)).unwrap().fingerprint);
    assert!(MapHeader::parse(&[0u8; 16]).is_err());
    assert!(MapHeader::parse(&vec![0u8; MAP_HEADER_LEN]).is_err());
    assert!(MapHeader::parse(&header("", MP, 7)).is_err());
}

#[test]
fn staleness_missing_fresh_other_map_old_generator_old_format_damaged() {
    let dir = tmp("status");
    assert_eq!(status(&dir, "lockout", 1), Status::Missing);
    write_map(&dir, "lockout", 1, &[data(0.0)]).unwrap();
    assert_eq!(status(&dir, "lockout", 1), Status::Fresh);
    assert_eq!(status(&dir, "lockout", 2), Status::OtherMap);
    let file = dir.join(cache::file_name("lockout", 0));
    let old = Stamp {
        generator: cache::GENERATOR.wrapping_sub(1),
        fingerprint: 1,
    };
    std::fs::write(&file, data(0.0).to_bytes(old)).unwrap();
    assert_eq!(status(&dir, "lockout", 1), Status::OldGenerator(cache::GENERATOR.wrapping_sub(1)));
    // A version 1 file (no stamp).
    let mut v1 = cache::MAGIC.to_vec();
    v1.extend_from_slice(&1u32.to_le_bytes());
    v1.extend_from_slice(&[0u8; 16]);
    std::fs::write(&file, &v1).unwrap();
    assert_eq!(status(&dir, "lockout", 1), Status::OldFormat(1));
    std::fs::write(&file, b"garbage, not a bots file").unwrap();
    assert_eq!(status(&dir, "lockout", 1), Status::Damaged);
    std::fs::write(&file, &cache::MAGIC[..]).unwrap();
    assert_eq!(status(&dir, "lockout", 1), Status::Damaged);
    for s in [Status::Missing, Status::Damaged, Status::OldFormat(1), Status::OldGenerator(0), Status::OtherMap] {
        assert!(s.stale(), "{s:?}");
    }
    assert!(!Status::Fresh.stale());
    std::fs::remove_dir_all(&dir).unwrap();
}

fn leftovers(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".tmp"))
        .collect()
}

#[test]
fn the_write_is_atomic_and_leaves_no_temporary_file() {
    let dir = tmp("atomic");
    let path = dir.join("lockout.0.bots");
    std::fs::write(&path, b"old").unwrap();
    // The previously interrupted write is ignored.
    let abandoned = dir.join(".lockout.0.bots.abandoned.tmp");
    std::fs::write(&abandoned, b"half").unwrap();
    write_atomic(&path, b"new and whole").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"new and whole");
    assert_eq!(std::fs::read(&abandoned).unwrap(), b"half");
    std::fs::remove_file(abandoned).unwrap();
    assert!(leftovers(&dir).is_empty());
    // A rename that fails (a directory in the way) leaves what was there
    // and no temporary file.
    let blocked = dir.join("blocked.0.bots");
    std::fs::create_dir(&blocked).unwrap();
    std::fs::write(blocked.join("keep"), b"x").unwrap();
    assert!(write_atomic(&blocked, b"new").is_err());
    assert!(blocked.join("keep").is_file());
    assert!(leftovers(&dir).is_empty());
    // No directory: an error, nothing written.
    assert!(write_atomic(&dir.join("gone").join("x.bots"), b"new").is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn same_process_atomic_writers_do_not_share_temporary_files() {
    let dir = tmp("writers");
    let path = dir.join("map.cache");
    let a = vec![0xa5; 8192];
    let b = vec![0x9b; 4096];
    std::thread::scope(|scope| {
        let one = scope.spawn(|| write_atomic(&path, &a));
        write_atomic(&path, &b).unwrap();
        one.join().unwrap().unwrap();
    });
    let written = std::fs::read(&path).unwrap();
    assert!(written == a || written == b);
    assert!(leftovers(&dir).is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_region_digest_covers_exactly_the_pinned_region() {
    use std::io::Cursor;

    let h = header("rooms", MP, 2);
    let mut bytes = b"container header".to_vec();
    let base = bytes.len();
    bytes.extend_from_slice(&h);
    bytes.extend_from_slice(b"synthetic map");
    let end = bytes.len();
    bytes.extend_from_slice(b"outside the region");
    let expected = Sha256::of(&bytes[base..end]);
    let current = Arc::new(Mutex::new(bytes));
    let opened = Arc::clone(&current);
    let mut region = Region::new(
        "rooms",
        base as u64,
        (end - base) as u64,
        Box::new(move || Ok(Box::new(Cursor::new(opened.lock().unwrap().clone())))),
    );

    assert_eq!(region.header().unwrap(), h);
    current.lock().unwrap()[end - 1] ^= 1;
    assert_eq!(region.cache_digest(), Some(expected));
    assert_eq!(region.header().unwrap(), h, "the changed tail has the same header");
    assert_ne!(region.cache_digest(), Some(expected));
    current.lock().unwrap().truncate(end - 1);
    assert_eq!(region.header().unwrap(), h);
    assert_eq!(region.cache_digest(), None, "never cache a short region");
}

#[test]
fn shared_cache_preserves_all_bsp_bytes_and_rebuilds_on_a_miss() {
    struct CachedFake {
        source: Fake,
        digest: Sha256,
    }

    impl Source for CachedFake {
        fn key(&self) -> &str {
            self.source.key()
        }
        fn header(&mut self) -> Result<Vec<u8>, String> {
            self.source.header()
        }
        fn cache_digest(&mut self) -> Option<Sha256> {
            Some(self.digest)
        }
        fn build(&mut self) -> Result<Vec<MapData>, String> {
            self.source.build()
        }
    }

    let root = tmp("shared");
    let shared = root.join("machine-cache");
    let builds: Log = Arc::default();
    let calls: Log = Arc::default();
    let lines: Log = Arc::default();
    let run = |dir: PathBuf, digest: Sha256, force: bool| {
        let builds = Arc::clone(&builds);
        let source = move || {
            vec![Box::new(CachedFake {
                source: Fake {
                    key: "rooms".into(),
                    header: header("rooms", MP, 21),
                    bsps: 2,
                    builds: Arc::clone(&builds),
                },
                digest,
            }) as Box<dyn Source>]
        };
        let (worker, _) = Worker::new(dir, Box::new(source));
        let (calls, lines) = (Arc::clone(&calls), Arc::clone(&lines));
        let sum = worker
            .shared_cache(Some(shared.clone()))
            .force(force)
            .on_built(move |map, _| calls.lock().unwrap().push(map.into()))
            .log(move |line| lines.lock().unwrap().push(line.into()))
            .run();
        assert_eq!(sum.built, ["rooms"]);
        assert!(sum.failed.is_empty());
    };
    let bytes = |dir: &Path| {
        (0..2)
            .flat_map(|k| [cache::file_name("rooms", k), crate::vis::file_name("rooms", k)])
            .map(|name| std::fs::read(dir.join(name)).unwrap())
            .collect::<Vec<_>>()
    };

    let digest = Sha256::of(b"synthetic source");
    let cold = root.join("cold");
    run(cold.clone(), digest, false);
    let original = bytes(&cold);
    assert_eq!(builds.lock().unwrap().len(), 1);

    let warm = root.join("warm");
    run(warm.clone(), digest, false);
    assert_eq!(bytes(&warm), original);
    assert_eq!(builds.lock().unwrap().len(), 1);
    assert!(lines.lock().unwrap().iter().any(|line| line.contains("2 BSPs restored")));

    // A nav file already in the data directory can recover just its grid.
    let main_grid = warm.join(crate::vis::file_name("rooms", 0));
    std::fs::remove_file(main_grid).unwrap();
    run(warm.clone(), digest, false);
    assert_eq!(bytes(&warm), original);
    assert_eq!(builds.lock().unwrap().len(), 1);

    // A changed grid bit or header with its old checksum must be ignored.
    let grid = shared_cache::grid_path(&shared, Sha256::of(&original[0]));
    let mut corrupted = std::fs::read(&grid).unwrap();
    let last_payload_byte = corrupted.len() - 33;
    corrupted[last_payload_byte] ^= 1;
    std::fs::write(&grid, &corrupted).unwrap();
    let repaired = root.join("repaired-grid");
    run(repaired.clone(), digest, false);
    assert_eq!(bytes(&repaired), original);
    assert_eq!(builds.lock().unwrap().len(), 1);
    assert_ne!(std::fs::read(grid).unwrap(), corrupted);

    let other = Sha256::of(b"same map header, different synthetic tail");
    run(root.join("changed-input"), other, false);
    assert_eq!(builds.lock().unwrap().len(), 2);

    std::fs::write(shared_cache::nav_path(&shared, digest), b"truncated nav entry").unwrap();
    run(root.join("repaired-nav"), digest, false);
    assert_eq!(builds.lock().unwrap().len(), 3);

    let forced = root.join("forced");
    lines.lock().unwrap().clear();
    run(forced.clone(), digest, true);
    assert_eq!(bytes(&forced), original);
    assert_eq!(builds.lock().unwrap().len(), 4);
    assert!(lines.lock().unwrap().iter().all(|line| !line.contains("shared cache")));
    assert_eq!(calls.lock().unwrap().len(), 6, "only nav writes offer a new mesh");

    std::fs::remove_dir_all(&shared).unwrap();
    std::fs::write(&shared, b"the cache root is unavailable").unwrap();
    let uncached = root.join("unavailable-cache");
    run(uncached.clone(), digest, false);
    assert_eq!(bytes(&uncached), original);
    assert_eq!(builds.lock().unwrap().len(), 5);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_map_is_written_bsp_zero_last() {
    let dir = tmp("order");
    let files = write_map(&dir, "deltatowers", 9, &[data(0.0), data(1.0), data(2.0)]).unwrap();
    let names: Vec<String> = files
        .iter()
        .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["deltatowers.1.bots", "deltatowers.2.bots", "deltatowers.0.bots"]);
    for (k, f) in [(1, &files[0]), (2, &files[1]), (0, &files[2])] {
        let (d, s) = MapData::from_bytes(&std::fs::read(f).unwrap()).unwrap();
        assert_eq!(d, data(k as f32));
        assert_eq!(s, Stamp::now(9));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_queue_puts_the_wanted_map_first_and_keeps_one_per_key() {
    let builds: Log = Arc::default();
    let mut q = Queue::default();
    let mut scan = scan_of(maps(&[("a", MP, 0), ("b", MP, 0), ("c", MP, 0)]), Arc::clone(&builds));
    for s in scan() {
        q.push(s);
    }
    q.prioritise("C");
    assert_eq!(q.keys(), ["c", "a", "b"]);
    // Pushed again: replaced, at the back.
    q.push(scan().remove(0));
    assert_eq!(q.keys(), ["c", "b", "a"]);
    q.prioritise("nothing");
    assert_eq!(q.keys(), ["c", "b", "a"]);
    q.push_for(scan().remove(0), Some(4));
    q.push(scan().remove(0));
    let active = q.jobs.back().unwrap();
    assert_eq!(active.source.key(), "a");
    assert_eq!(active.generation, Some(4), "a later hint keeps the active slot's job");
}

#[test]
fn a_pass_builds_the_current_map_first_then_the_stale_ones_and_skips_the_rest() {
    let dir = tmp("pass");
    let builds: Log = Arc::default();
    let list = maps(&[
        ("ascension", MP, 1),
        ("lockout", MP, 1),
        ("01a_tutorial", CAMPAIGN, 1),
        ("zanzibar", MP, 1),
    ]);
    let lines: Log = Arc::default();
    let built_seen: Log = Arc::default();
    let (w, _) = Worker::new(dir.clone(), scan_of(Arc::clone(&list), Arc::clone(&builds)));
    let (l, b) = (Arc::clone(&lines), Arc::clone(&built_seen));
    let sum = w
        .first(Some("zanzibar".into()))
        .log(move |s| l.lock().unwrap().push(s.to_owned()))
        .on_built(move |name, _| b.lock().unwrap().push(name.to_owned()))
        .run();
    assert_eq!(*builds.lock().unwrap(), ["zanzibar", "ascension", "lockout"]);
    assert_eq!(*built_seen.lock().unwrap(), ["zanzibar", "ascension", "lockout"]);
    assert_eq!(sum.built, ["zanzibar", "ascension", "lockout"]);
    assert_eq!((sum.fresh, sum.skipped), (0, 1));
    let lines = lines.lock().unwrap().clone();
    // Two lines a map (the nav mesh, then its grid) and the summary.
    assert_eq!(lines.len(), 7, "{lines:?}");
    assert!(lines[0].starts_with("bots: built the nav mesh for zanzibar (none yet)"), "{}", lines[0]);
    assert!(lines[1].starts_with("bots: built the visibility grid for zanzibar (none yet)"), "{}", lines[1]);
    assert!(lines[6].starts_with("bots: nav meshes: 3 built, 0 up to date"), "{}", lines[6]);
    for m in ["zanzibar", "ascension", "lockout"] {
        assert_eq!(crate::vis::status(&dir, m), crate::vis::Status::Fresh, "{m}");
    }
    assert!(!dir.join(cache::file_name("01a_tutorial", 0)).exists());

    // Again: all up to date, nothing built.
    builds.lock().unwrap().clear();
    let (w, _) = Worker::new(dir.clone(), scan_of(Arc::clone(&list), Arc::clone(&builds)));
    let sum = w.log(|_| {}).run();
    assert!(builds.lock().unwrap().is_empty());
    assert_eq!((sum.built.len(), sum.fresh), (0, 3));

    // Lockout edited: only it is built again.
    list.lock().unwrap()[1].2 = 2;
    let lines: Log = Arc::default();
    let l = Arc::clone(&lines);
    let (w, _) = Worker::new(dir.clone(), scan_of(Arc::clone(&list), Arc::clone(&builds)));
    let sum = w.log(move |s| l.lock().unwrap().push(s.to_owned())).run();
    assert_eq!(*builds.lock().unwrap(), ["lockout"]);
    assert_eq!(sum.fresh, 2);
    assert!(lines.lock().unwrap()[0].contains("(the map changed)"));

    // Forced (`--force`): built though fresh; multiplayer only.
    builds.lock().unwrap().clear();
    let (w, _) = Worker::new(dir.clone(), scan_of(Arc::clone(&list), Arc::clone(&builds)));
    let sum = w.force(true).log(|_| {}).run();
    assert_eq!((sum.built.len(), sum.skipped), (3, 1));
    // And any kind (`h2 bots nav <map>`).
    let (w, _) = Worker::new(dir.clone(), scan_of(Arc::clone(&list), Arc::clone(&builds)));
    let sum = w.force(true).any_kind(true).log(|_| {}).run();
    assert_eq!(sum.built.len(), 4);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_menu_and_shared_maps_are_never_used_and_multiplayer_is_built() {
    use map::CacheType as K;
    for name in ["mainmenu", "MainMenu", "shared", "single_player_shared", " shared ", ""] {
        for kind in [None, Some(K::Multiplayer), Some(K::Campaign)] {
            assert_eq!(map_use(name, kind), MapUse::Never, "{name:?} {kind:?}");
        }
    }
    // By kind, whatever the name.
    for kind in [K::MainMenu, K::Shared, K::SinglePlayerShared] {
        assert_eq!(map_use("renamed", Some(kind)), MapUse::Never, "{kind:?}");
    }
    assert_eq!(map_use("lockout", Some(K::Multiplayer)), MapUse::Build);
    // Only the name: the build reads the header before it builds.
    assert_eq!(map_use("lockout", None), MapUse::Build);
    assert_eq!(map_use("01a_tutorial", Some(K::Campaign)), MapUse::LoadOnly);
    assert_eq!(map_use("odd", Some(K::Unknown(9))), MapUse::LoadOnly);
}

#[test]
fn a_player_drive_builds_only_the_requested_campaign_mesh() {
    let dir = tmp("campaign-drive");
    let builds: Log = Arc::default();
    let list = maps(&[("intro", CAMPAIGN, 1), ("island", CAMPAIGN, 1)]);
    for _ in 0..2 {
        let (worker, handle) = Worker::new(dir.clone(), scan_of(Arc::clone(&list), Arc::clone(&builds)));
        let log = Arc::clone(&builds);
        let worker = worker.on_demand(move |name, _| {
            let kind = if name == "unknown" { 9 } else { CAMPAIGN };
            Some(Box::new(Fake {
                key: name.to_owned(),
                header: header(name, kind, 1),
                bsps: 1,
                builds: Arc::clone(&log),
            }))
        });
        handle.want("intro");
        handle.want_active("island", Some(r"D:\maps\island.map".into()), 7);
        handle.want_active("unknown", None, 7);
        let sum = worker.log(|_| {}).run();
        assert!(sum.failed.is_empty());
        assert_eq!(*builds.lock().unwrap(), ["island"], "reuse the mesh on the next request");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_worker_never_wants_scans_or_builds_the_menu_and_shared_maps() {
    let dir = tmp("ui");
    let builds: Log = Arc::default();
    let list = maps(&[
        ("mainmenu", 2, 1),
        ("shared", 3, 1),
        ("single_player_shared", 4, 1),
        // Named like a played map, but the header says main menu.
        ("menu_copy", 2, 1),
        ("lockout", MP, 1),
    ]);
    let (w, h) = Worker::new(dir.clone(), scan_of(Arc::clone(&list), Arc::clone(&builds)));
    h.want("mainmenu");
    h.want("Shared");
    assert!(h.0.wants.lock().unwrap().maps.is_empty());
    h.want("lockout");
    let source = r"D:\maps\other-stem.map";
    h.want_active("LOCKOUT", Some(source.to_owned()), 7);
    h.want("lockout");
    {
        let wants = h.0.wants.lock().unwrap();
        assert_eq!(wants.maps.len(), 1);
        assert_eq!(wants.maps[0].name, "lockout");
        assert_eq!(wants.maps[0].path.as_deref(), Some(source));
        assert_eq!(wants.maps[0].generation, Some(7));
    }
    // Even forced and of any kind (`h2 bots nav mainmenu --force`).
    let sum = w.force(true).any_kind(true).log(|_| {}).run();
    assert_eq!(*builds.lock().unwrap(), ["lockout"]);
    assert_eq!(sum.built, ["lockout"]);
    assert_eq!(sum.skipped, 1, "menu_copy, by its header");
    for n in ["mainmenu", "shared", "single_player_shared", "menu_copy"] {
        assert!(!dir.join(cache::file_name(n, 0)).exists(), "{n}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The grid the worker builds is saved where the game loads from
/// (`cache::dir`, as `boot::bot_glue` and `boot::bots_nav_auto` use), and
/// the game's load (`vis::load` over the `.bots` file's walls and stamp)
/// takes it; the next pass leaves the map alone.
#[test]
fn a_built_grid_is_saved_where_the_game_loads_it_and_used() {
    let root = tmp("vis-roundtrip");
    let dir = cache::dir(&root);
    let builds: Log = Arc::default();
    let list = maps(&[("lockout", MP, 1)]);
    let (w, _) = Worker::new(dir.clone(), scan_of(Arc::clone(&list), Arc::clone(&builds)));
    assert_eq!(w.log(|_| {}).run().built, ["lockout"]);
    // As the game does when the map loads.
    let bytes = std::fs::read(cache::dir(&root).join(cache::file_name("lockout", 0))).unwrap();
    let (d, stamp) = MapData::from_bytes(&bytes).unwrap();
    let line = crate::vis::load(&cache::dir(&root), "lockout", 0, stamp, &d.walls);
    assert!(line.starts_with("bots: lockout: visibility grid: "), "{line}");
    let expect = crate::vis::build(&d.nav, &d.walls);
    assert_eq!(d.walls.vis().map(|v| &**v), Some(&expect));
    assert!(!dir.join(crate::vis::part_name("lockout", 0)).exists());
    // Up to date, grid and all: nothing built.
    builds.lock().unwrap().clear();
    let (w, _) = Worker::new(dir.clone(), scan_of(Arc::clone(&list), Arc::clone(&builds)));
    let sum = w.log(|_| {}).run();
    assert!(builds.lock().unwrap().is_empty());
    assert_eq!((sum.built.len(), sum.fresh), (0, 1));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_failed_map_is_counted_and_the_rest_go_on() {
    let dir = tmp("fail");
    let builds: Log = Arc::default();
    let b = Arc::clone(&builds);
    let scan: Scan = Box::new(move || {
        vec![
            Box::new(Fake { key: "bad".into(), header: header("bad", MP, 0), bsps: 0, builds: Arc::clone(&b) })
                as Box<dyn Source>,
            Box::new(Fake { key: "junk".into(), header: vec![1, 2, 3], bsps: 1, builds: Arc::clone(&b) }),
            Box::new(Fake { key: "good".into(), header: header("good", MP, 0), bsps: 1, builds: Arc::clone(&b) }),
        ]
    });
    let (w, _) = Worker::new(dir.clone(), scan);
    let sum = w.log(|_| {}).run();
    assert_eq!(sum.built, ["good"]);
    assert_eq!(sum.failed, ["bad", "junk"]);
    assert_eq!(status(&dir, "bad", 0), Status::Missing);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_wanted_map_installed_after_boot_is_built_while_the_worker_waits() {
    let dir = tmp("want");
    let builds: Log = Arc::default();
    let list = maps(&[("lockout", MP, 1)]);
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let (w, h) = Worker::new(dir.clone(), scan_of(Arc::clone(&list), Arc::clone(&builds)));
    let w = w
        .stay(true)
        .log(|_| {})
        .on_built(move |name, _| tx.send(name.to_owned()).unwrap());
    let t = std::thread::spawn(move || w.run());
    let wait = |rx: &std::sync::mpsc::Receiver<String>| rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
    assert_eq!(wait(&rx), "lockout");
    // A community map arrives; the game loads it.
    list.lock().unwrap().push(("new_map".into(), MP, 1));
    h.want("new_map");
    assert_eq!(wait(&rx), "new_map");
    // Wanted again unchanged: looked at, not built.
    h.want("lockout");
    // Lockout replaced by a package: built again when wanted.
    list.lock().unwrap()[0].2 = 5;
    h.want("lockout");
    assert_eq!(wait(&rx), "lockout");
    h.stop();
    let sum = t.join().unwrap();
    assert_eq!(sum.built, ["lockout", "new_map", "lockout"]);
    assert_eq!(*builds.lock().unwrap(), ["lockout", "new_map", "lockout"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn only_results_for_the_current_visit_can_publish() {
    let mut l = Loaded::default();
    // Nothing loaded: nothing goes in.
    assert!(!l.accepts("lockout", 0));
    l.changed("lockout");
    let first = l.generation;
    assert!(l.accepts("LOCKOUT", first));
    assert!(!l.accepts("zanzibar", first));
    l.changed("zanzibar");
    assert!(!l.accepts("lockout", first));
    // A campaign level moves to another of its structures, and back to the
    // first with the next level.
    assert!(l.moved(2) && !l.moved(2));
    l.changed("lockout");
    assert!(!l.moved(0));
    l.changed("lockout");
    assert!(!l.accepts("lockout", first), "a late build/read from the first visit");
    assert!(l.accepts("lockout", l.generation));
}

#[test]
fn a_mesh_made_elsewhere_is_taken_by_the_loaded_map_whichever_load() {
    let mut l = Loaded::default();
    assert!(!l.holds("lockout"), "nothing loaded");
    l.changed("lockout");
    assert!(l.holds("LOCKOUT"));
    assert!(!l.holds("zanzibar"));
    l.changed("lockout");
    assert!(l.holds("lockout"), "a later load of the same map");
}

#[test]
fn a_warm_file_must_match_the_active_slots_header() {
    let first = Stamp::now(0x1234);
    let bytes = data(1.0).to_bytes(first);
    assert_eq!(decode_cached(&bytes, Some(first)).unwrap().1, first);
    assert_eq!(decode_cached(&bytes, Some(Stamp::now(0x5678))).unwrap_err(), Status::OtherMap);
    let expected = Stamp { generator: first.generator.wrapping_add(1), ..first };
    assert_eq!(decode_cached(&bytes, Some(expected)).unwrap_err(), Status::OldGenerator(first.generator));
}


#[test]
fn each_boot_owns_the_worker_serving_its_maps() {
    let (_, first) = Worker::new(PathBuf::new(), Box::new(Vec::new));
    let (_, second) = Worker::new(PathBuf::new(), Box::new(Vec::new));
    let first_boot = set_handle(first.clone());
    let second_boot = set_handle(second.clone());
    assert!(first.0.wants.lock().unwrap().stop);
    drop(first_boot);
    assert!(Arc::ptr_eq(&handle().unwrap().0, &second.0));
    drop(second_boot);
    assert!(second.0.wants.lock().unwrap().stop);
    assert!(handle().is_none());
}

struct Scanning {
    scans: Arc<Mutex<u32>>,
    panic: bool,
}

impl Source for Scanning {
    fn key(&self) -> &str {
        "spotty"
    }
    fn header(&mut self) -> Result<Vec<u8>, String> {
        Ok(header("spotty", MP, 1))
    }
    fn build(&mut self) -> Result<Vec<MapData>, String> {
        Ok(vec![data(0.0)])
    }
    fn spots(&mut self) -> Option<Result<Vec<superbounce::Spot>, String>> {
        *self.scans.lock().unwrap() += 1;
        if self.panic {
            panic!("the scanner expected a surface");
        }
        Some(Err("no geometry".into()))
    }
}

#[test]
fn a_scan_that_panics_or_fails_leaves_a_marker_and_is_not_repeated() {
    for panic in [true, false] {
        let dir = tmp(if panic { "spots-panic" } else { "spots-fail" });
        let scans = Arc::new(Mutex::new(0u32));
        for launch in 0..2 {
            let s = Arc::clone(&scans);
            let source = move || {
                vec![Box::new(Scanning { scans: Arc::clone(&s), panic }) as Box<dyn Source>]
            };
            let (w, _) = Worker::new(dir.clone(), Box::new(source));
            let sum = w.run();
            assert!(sum.failed.is_empty(), "launch {launch}: {:?}", sum.failed);
        }
        assert_eq!(*scans.lock().unwrap(), 1, "scanned once, panic {panic}");
        let stamp = crate::spots::stamp(MapHeader::parse(&header("spotty", MP, 1)).unwrap().fingerprint);
        assert_eq!(crate::spots::read(&dir, "spotty", stamp), Some(Vec::new()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// The page's worker: one mesh a map however often it is asked for, each turn
/// only what was asked since the last, and not a file.
#[test]
fn a_worker_in_memory_builds_once_a_turn_and_writes_nothing() {
    let dir = tmp("in-memory");
    let builds: Log = Arc::default();
    let maps = Arc::new(Mutex::new(vec![("rooms".to_owned(), MP, 21)]));
    let (worker, handle) = Worker::new(dir.clone(), Box::new(Vec::new));
    let mut scan = scan_of(Arc::clone(&maps), Arc::clone(&builds));
    let mut turn = worker.in_memory(true).on_demand(move |name, _| scan().into_iter().find(|s| s.key() == name)).turns();
    assert!(turn());
    assert!(builds.lock().unwrap().is_empty(), "nothing was asked for");
    handle.want("rooms");
    assert!(turn());
    // The map loads: the mesh made ahead of it is the one it gets.
    handle.want_active("rooms", None, u64::MAX);
    assert!(turn());
    assert_eq!(*builds.lock().unwrap(), ["rooms"]);
    // Another build of the level is another mesh.
    maps.lock().unwrap()[0].2 = 22;
    handle.want("rooms");
    assert!(turn());
    assert_eq!(builds.lock().unwrap().len(), 2);
    handle.stop();
    assert!(!turn());
    assert!(!dir.exists() || std::fs::read_dir(&dir).unwrap().next().is_none(), "no file was written");
}
