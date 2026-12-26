use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::*;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("h2-tidy-{name}-{}", std::process::id()));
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

/// Writes `path` with `len` bytes, last written `ago` before `now`.
fn file(path: &Path, len: usize, now: SystemTime, ago: Duration) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![0u8; len]).unwrap();
    let f = fs::File::options().write(true).open(path).unwrap();
    f.set_modified(now - ago).unwrap();
}

const H: Duration = Duration::from_secs(3600);

#[test]
fn cache_output_expires_after_three_days_and_kept_dirs_stay() {
    let s = Scratch::new("cache");
    let now = SystemTime::now();
    let c = &s.0;
    file(&c.join("frames/run-a/shot.png"), 10, now, 4 * 24 * H);
    file(&c.join("frames/run-b/shot.png"), 10, now, H);
    file(&c.join("collision/old.bsp"), 10, now, 4 * 24 * H);
    file(&c.join("collision/older.bsp"), 10, now, 15 * 24 * H);
    file(&c.join("jobpool/daemon.log"), 10, now, 90 * 24 * H);
    file(&c.join("capture-1-tick-2.png"), 10, now, 4 * 24 * H);
    file(&c.join("studio/cards/a10.map"), 10, now, 4 * 24 * H);
    file(&c.join("studio/imagegen/1-1/a.png"), 10, now, 4 * 24 * H);
    let r = sweep(Some(c), &[], now);
    assert!(!c.join("frames/run-a").exists(), "old output and its empty dir go");
    assert!(c.join("frames/run-b/shot.png").exists());
    assert!(c.join("collision/old.bsp").exists(), "keyed caches keep 14 days");
    assert!(!c.join("collision/older.bsp").exists());
    assert!(c.join("jobpool/daemon.log").exists(), "state is never swept");
    assert!(!c.join("capture-1-tick-2.png").exists());
    assert!(!c.join("studio/cards/a10.map").exists(), "a card's built map is output");
    assert!(c.join("studio/imagegen/1-1/a.png").exists(), "generated pictures keep 14 days");
    assert_eq!(r, Report { files: 4, bytes: 40 });
}

#[cfg(unix)]
#[test]
fn dead_sockets_go_and_live_ones_stay() {
    let s = Scratch::new("sock");
    let dead = s.0.join("cards-1.sock");
    let live = s.0.join("cards-2.sock");
    drop(std::os::unix::net::UnixListener::bind(&dead).unwrap());
    let _l = std::os::unix::net::UnixListener::bind(&live).unwrap();
    let later = SystemTime::now() + 2 * SOCKET_AGE;
    sweep(Some(&s.0), &[], later);
    assert!(!dead.exists());
    assert!(live.exists());
}

#[test]
fn auto_films_keep_the_newest_and_named_films_stay() {
    let s = Scratch::new("films");
    let now = SystemTime::now();
    for i in 0..AUTO_FILMS + 5 {
        file(&s.0.join(format!("films/auto-{i:03}.h2film")), 1, now, H * (i as u32 + 1));
    }
    file(&s.0.join("films/my-best-game.h2film"), 1, now, 1000 * H);
    let r = sweep(None, std::slice::from_ref(&s.0), now);
    assert_eq!(r.files, 5);
    assert!(s.0.join("films/auto-000.h2film").exists(), "the newest stays");
    assert!(!s.0.join(format!("films/auto-{:03}.h2film", AUTO_FILMS + 4)).exists());
    assert!(s.0.join("films/my-best-game.h2film").exists());
}

#[test]
fn old_lightmap_states_go_beyond_the_newest_two() {
    let s = Scratch::new("lm");
    let now = SystemTime::now();
    let bsp = s.0.join("lightmaps/coag-bsp0");
    let h = |c: char| c.to_string().repeat(64);
    for (c, days) in [('a', 1), ('b', 10), ('c', 20), ('d', 3)] {
        file(&bsp.join(format!("{}.h2lm", h(c))), 1, now, 24 * H * days);
        file(&bsp.join(format!("{}.h2lb", h(c))), 1, now, 24 * H * days);
    }
    file(&bsp.join("transport.h2gi"), 1, now, 100 * 24 * H);
    file(&bsp.join("receivers-1x.h2gi"), 1, now, 3 * 24 * H);
    file(&bsp.join("notes.txt"), 1, now, 100 * 24 * H);
    file(&bsp.join("receivers-2x.h2gi.tmp"), 1, now, 2 * 24 * H);
    sweep(None, std::slice::from_ref(&s.0), now);
    for c in ['a', 'd'] {
        assert!(bsp.join(format!("{}.h2lm", h(c))).exists(), "the newest two states stay");
    }
    for c in ['b', 'c'] {
        assert!(!bsp.join(format!("{}.h2lb", h(c))).exists(), "older states go");
    }
    assert!(!bsp.join("transport.h2gi").exists(), "a light transport cache unused for two weeks goes");
    assert!(bsp.join("receivers-1x.h2gi").exists(), "a recent one stays");
    assert!(bsp.join("notes.txt").exists(), "other files stay");
    assert!(!bsp.join("receivers-2x.h2gi.tmp").exists(), "abandoned partial writes go");
}

#[test]
fn package_cache_expires_from_its_last_use() {
    let s = Scratch::new("pkg");
    let now = SystemTime::now();
    let old = s.0.join("packages/cache/a-b.splice");
    let used = s.0.join("packages/cache/c-d.splice");
    file(&old, 1, now, 15 * 24 * H);
    file(&used, 1, now, 15 * 24 * H);
    touch(&used);
    sweep(None, std::slice::from_ref(&s.0), now + H);
    assert!(!old.exists());
    assert!(used.exists());
}

#[test]
fn data_roots_are_the_children_with_game_output() {
    let s = Scratch::new("roots");
    fs::create_dir_all(s.0.join("data/films")).unwrap();
    fs::create_dir_all(s.0.join("data-vr/lightmaps")).unwrap();
    fs::create_dir_all(s.0.join("live/db")).unwrap();
    assert_eq!(data_roots(&s.0), vec![s.0.join("data"), s.0.join("data-vr")]);
}

#[test]
fn a_bakes_served_map_goes_with_its_process() {
    let s = Scratch::new("levelmap");
    let now = SystemTime::now();
    let lm = s.0.join("lightmaps");
    // No process has pid 4194304 or above on macOS or Linux by default.
    let dead = lm.join("coagulation.4194399.level.map");
    let mine = lm.join(format!("coagulation.{}.level.map", std::process::id()));
    let old = lm.join("ascension.level.map");
    let recent = lm.join("lockout.level.map");
    file(&dead, 1, now, H);
    file(&mine, 1, now, H);
    file(&old, 1, now, 15 * 24 * H);
    file(&recent, 1, now, H);
    sweep(None, std::slice::from_ref(&s.0), now);
    assert!(!dead.exists(), "its bake is gone");
    assert!(mine.exists(), "a running bake's map stays");
    assert!(!old.exists(), "older than two weeks");
    assert!(recent.exists());
}

#[test]
fn the_old_data_cache_keeps_only_what_a_writer_names() {
    let s = Scratch::new("datacache");
    let now = SystemTime::now();
    let c = s.0.join("cache");
    file(&c.join("forge-looks.json"), 1, now, 100 * 24 * H);
    file(&c.join("forge-looks-aaaa.json"), 1, now, 2 * H);
    file(&c.join("forge-looks-bbbb.json"), 1, now, H);
    file(&c.join("forge-looks-cccc.json.tmp"), 1, now, H);
    file(&c.join("forge-blockout/dev-3"), 1, now, 5 * 24 * H);
    file(&c.join("forge-blockout/dev-2"), 1, now, 9 * 24 * H);
    file(&c.join("forge-play/lockout.map"), 1, now, H);
    file(&c.join("forge-play/old.map"), 1, now, 15 * 24 * H);
    file(&c.join("maps/zanzibar.map"), 1, now, H);
    file(&c.join("stray.bin"), 1, now, H);
    sweep(None, std::slice::from_ref(&s.0), now);
    assert!(c.join("forge-looks.json").exists(), "the census the game reads stays");
    assert!(c.join("forge-looks-bbbb.json").exists(), "the newest census by key stays");
    assert!(!c.join("forge-looks-aaaa.json").exists());
    assert!(c.join("forge-looks-cccc.json.tmp").exists(), "a write under way is left to the tmp rule");
    assert!(c.join("forge-blockout/dev-3").exists());
    assert!(!c.join("forge-blockout/dev-2").exists());
    assert!(c.join("forge-play/lockout.map").exists());
    assert!(!c.join("forge-play/old.map").exists());
    assert!(!c.join("maps").exists(), "no writer names it");
    assert!(!c.join("stray.bin").exists());
}

/// A killed Studio's folders go; a running one's, and what is not a
/// Studio's, stay.
#[test]
fn a_dead_studios_temp_folders_go_and_a_running_ones_stay() {
    let s = Scratch::new("studio-temp");
    let now = SystemTime::now();
    let t = &s.0;
    for name in [
        "h2studio-play-41/maps/example.map",
        "h2studio-play-41/reload-0/example.map",
        "h2studio-level-41-aB3xYz/edit-1.map",
        "h2studio-play-42/maps/example.map",
        "h2studio-level-42-aB3xYz/edit-1.map",
        "h2studio-level-aB3xYz/edit-1.map",
        "h2studio-presets/one.json",
        "h2studio-play-41x/maps/example.map",
        "other-41/file",
    ] {
        file(&t.join(name), 10, now, H);
    }
    let r = studio_temp_of(t, |pid| pid == 42);
    assert_eq!(r, Report { files: 3, bytes: 30 });
    let mut left: Vec<_> = fs::read_dir(t).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    left.sort();
    assert_eq!(left, [
        "h2studio-level-42-aB3xYz",
        "h2studio-level-aB3xYz",
        "h2studio-play-41x",
        "h2studio-play-42",
        "h2studio-presets",
        "other-41",
    ]);
}

/// The Studio that asks is running.
#[test]
fn a_studio_never_removes_its_own_temp_folder() {
    let s = Scratch::new("studio-own-temp");
    let own = s.0.join(format!("h2studio-play-{}", std::process::id()));
    file(&own.join("maps/example.map"), 10, SystemTime::now(), H);
    assert_eq!(studio_temp(&s.0), Report::default());
    assert!(own.join("maps/example.map").exists());
}
