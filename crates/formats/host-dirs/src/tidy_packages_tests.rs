//! The packages cache keeps one entry per live base map, under a cap.
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::*;

const H: Duration = Duration::from_secs(3600);

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("h2-tidy-pkg-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, bytes: &[u8], now: SystemTime, ago: Duration) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
    fs::File::options().write(true).open(path).unwrap().set_modified(now - ago).unwrap();
}

/// A 64-digit hash of one repeated digit.
fn sha(c: char) -> String {
    c.to_string().repeat(64)
}

/// The entry for base `b` and key `k`, its receipt naming `map`.
fn entry(root: &Path, b: char, k: char, len: usize, map: &str, now: SystemTime, ago: Duration) -> String {
    let stem = format!("{}-{}", &sha(b)[..16], &sha(k)[..16]);
    let dir = root.join("packages/cache");
    write(&dir.join(format!("{stem}.splice")), &vec![0; len], now, ago);
    let receipt = format!("{{\n  \"key\": \"{}\",\n  \"map\": \"{map}\",\n  \"len\": 0\n}}", sha(k));
    write(&dir.join(format!("{stem}.json")), receipt.as_bytes(), now, ago);
    stem
}

fn has(root: &Path, stem: &str) -> bool {
    let dir = root.join("packages/cache");
    let (s, j) = (dir.join(format!("{stem}.splice")), dir.join(format!("{stem}.json")));
    assert_eq!(s.exists(), j.exists(), "{stem}: splice and receipt go together");
    s.exists()
}

fn stamps(root: &Path, shas: &[char]) {
    let text: String = shas
        .iter()
        .enumerate()
        .map(|(i, c)| format!("map{i}\t1\t2\t0\t1\t{}\n", sha(*c)))
        .collect();
    write(&root.join("tags/stamps.txt"), text.as_bytes(), SystemTime::now(), Duration::ZERO);
}

#[test]
fn one_entry_per_base_the_one_used_last() {
    let s = Scratch::new("newest");
    let now = SystemTime::now();
    stamps(&s.0, &['a']);
    let older = entry(&s.0, 'a', '1', 4, &sha('0'), now, 3 * H);
    let newer = entry(&s.0, 'a', '2', 4, &sha('0'), now, H);
    let mut r = Report::default();
    sweep(&s.0, now, &mut r);
    assert!(has(&s.0, &newer));
    assert!(!has(&s.0, &older));
    assert_eq!(r.files, 2);
}

#[test]
fn orphans_go_once_unused_for_a_day_and_live_bases_stay() {
    let s = Scratch::new("orphans");
    let now = SystemTime::now();
    stamps(&s.0, &['a']);
    let disc = entry(&s.0, 'a', '1', 4, &sha('0'), now, 5 * 24 * H);
    let orphan = entry(&s.0, 'b', '1', 4, &sha('0'), now, 2 * 24 * H);
    let fresh_orphan = entry(&s.0, 'c', '1', 4, &sha('0'), now, H);
    // A level image's map (a Halo 1 level as served) and a store level.
    write(&s.0.join("store/images/x.extents"), format!("h2 extents\nfile\t{}\nlength\t1\n", sha('d')).as_bytes(), now, H);
    let image = entry(&s.0, 'd', '1', 4, &sha('0'), now, 2 * 24 * H);
    write(&s.0.join("tags/maps/m.converted"), format!("converter 1\nfile {}\n", sha('e')).as_bytes(), now, H);
    let converted = entry(&s.0, 'e', '1', 4, &sha('0'), now, 2 * 24 * H);
    // A materialised package map's name.
    write(&s.0.join(format!("maps/cache/{}.map", sha('f'))), b"m", now, H);
    let package = entry(&s.0, 'f', '1', 4, &sha('0'), now, 2 * 24 * H);
    sweep(&s.0, now, &mut Report::default());
    for stem in [&disc, &fresh_orphan, &image, &converted, &package] {
        assert!(has(&s.0, stem), "{stem} stays");
    }
    assert!(!has(&s.0, &orphan));
}

#[test]
fn a_whole_map_built_from_a_live_base_is_live_too() {
    let s = Scratch::new("chain");
    let now = SystemTime::now();
    stamps(&s.0, &['a']);
    // Mainmenu with its pictures (base a) is map 9; the set's rebuild over it.
    let carded = entry(&s.0, 'a', '1', 4, &sha('9'), now, 2 * 24 * H);
    let over = entry(&s.0, '9', '2', 4, &sha('0'), now, 2 * 24 * H);
    sweep(&s.0, now, &mut Report::default());
    assert!(has(&s.0, &carded));
    assert!(has(&s.0, &over));
}

#[test]
fn a_current_base_id_names_a_live_base_and_a_stale_one_goes() {
    let s = Scratch::new("ids");
    let now = SystemTime::now();
    stamps(&s.0, &['a']);
    let map = s.0.join("studio-built.map");
    write(&map, b"bytes", now, H);
    let identity = |len: u64| {
        let meta = fs::metadata(&map).unwrap();
        let mtime = meta.modified().unwrap().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
        #[cfg(unix)]
        let inode = {
            use std::os::unix::fs::MetadataExt;
            format!("{}:{}", meta.dev(), meta.ino())
        };
        #[cfg(not(unix))]
        let inode = "-".to_owned();
        format!("host {} @0+{len} file {len} {mtime} {inode}", map.display())
    };
    let ids = s.0.join("packages/cache/base-ids");
    write(&ids.join("current"), format!("{}\n{}\n", identity(5), sha('b')).as_bytes(), now, 30 * 24 * H);
    write(&ids.join("stale"), format!("{}\n{}\n", identity(6), sha('c')).as_bytes(), now, H);
    let built = entry(&s.0, 'b', '1', 4, &sha('0'), now, 2 * 24 * H);
    let gone = entry(&s.0, 'c', '1', 4, &sha('0'), now, 2 * 24 * H);
    sweep(&s.0, now, &mut Report::default());
    assert!(ids.join("current").exists(), "a current base id stays whatever its age");
    assert!(!ids.join("stale").exists());
    assert!(has(&s.0, &built));
    assert!(!has(&s.0, &gone));
}

#[test]
fn without_stamps_nothing_is_an_orphan() {
    let s = Scratch::new("nostamps");
    let now = SystemTime::now();
    let e = entry(&s.0, 'b', '1', 4, &sha('0'), now, 5 * 24 * H);
    sweep(&s.0, now, &mut Report::default());
    assert!(has(&s.0, &e));
    assert_eq!(live_bases(&s.0), None);
}

#[test]
fn the_cap_drops_the_least_recently_used() {
    let s = Scratch::new("cap");
    let now = SystemTime::now();
    stamps(&s.0, &['a', 'b', 'c']);
    let a = entry(&s.0, 'a', '1', 100, &sha('0'), now, 3 * H);
    let b = entry(&s.0, 'b', '1', 100, &sha('0'), now, 2 * H);
    let c = entry(&s.0, 'c', '1', 100, &sha('0'), now, H);
    let receipt = fs::metadata(s.0.join(format!("packages/cache/{c}.json"))).unwrap().len();
    sweep_capped(&s.0, now, 2 * (100 + receipt), &mut Report::default());
    assert!(!has(&s.0, &a));
    assert!(has(&s.0, &b));
    assert!(has(&s.0, &c));
}

#[test]
fn unused_for_two_weeks_goes_whatever_its_base() {
    let s = Scratch::new("age");
    let now = SystemTime::now();
    stamps(&s.0, &['a']);
    let e = entry(&s.0, 'a', '1', 4, &sha('0'), now, 15 * 24 * H);
    sweep(&s.0, now, &mut Report::default());
    assert!(!has(&s.0, &e));
}
