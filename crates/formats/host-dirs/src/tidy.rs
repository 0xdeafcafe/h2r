//! What the game, Studio and the lab host leave in the per-user cache and
//! data directories, kept to a bound (docs/runtime/vfs/storage.md,
//! "Tidying").
//!
//! Nothing here is the player's: saves, settings, screenshots, named films,
//! extracted tags and converted maps are never touched. What goes:
//!
//! | Where                                   | Goes when                         |
//! |-----------------------------------------|-----------------------------------|
//! | cache: capture and debug output dirs    | not written for [`OUTPUT_AGE`]    |
//! | cache: every other dir but [`KEPT`]     | not written for [`CACHE_AGE`]     |
//! | cache: `*.sock` nobody listens on       | older than [`SOCKET_AGE`]         |
//! | data: `films/auto-*`                    | beyond the newest [`AUTO_FILMS`]  |
//! | data: `lightmaps/<bsp>/<hash>.*`        | beyond the newest [`LIGHTMAP_STATES`] states and older than [`LIGHTMAP_AGE`] |
//! | data: `lightmaps/**/*.h2gi`             | not written for [`CACHE_AGE`]     |
//! | data: `lightmaps/<map>.<pid>.level.map` | its process gone, or older than [`CACHE_AGE`] |
//! | data: `packages/cache`                  | not used for [`CACHE_AGE`]; one entry per base map; orphans; over a cap ([`packages`]) |
//! | data: `cache/` (no current writer)      | at once; of the census and block-out rasters the newest stays; `forge-play` after [`CACHE_AGE`] |
//! | data: `logs`                            | older than [`CACHE_AGE`]          |
//! | data: `*.tmp`                           | older than [`TMP_AGE`]            |
//! | temp: [`STUDIO_TEMP`] + `<pid>`         | its Studio gone ([`studio_temp`], at each Studio's start) |
//!
//! [`run_due`] runs it at most once per [`EVERY`] per cache directory, on
//! a background thread; every failure is skipped, never reported as an
//! error: tidying must never stop the game.
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const DAY: Duration = Duration::from_secs(24 * 3600);
/// Agent captures, frame dumps, traces and other output nobody reads twice.
pub const OUTPUT_AGE: Duration = Duration::from_secs(3 * 24 * 3600);
/// Keyed caches: rebuilt on a miss.
pub const CACHE_AGE: Duration = Duration::from_secs(14 * 24 * 3600);
/// A socket file this old with no listener is a dead process's.
pub const SOCKET_AGE: Duration = Duration::from_secs(10 * 60);
/// A partial write this old was abandoned.
pub const TMP_AGE: Duration = DAY;
/// Automatic film recordings kept per data root.
pub const AUTO_FILMS: usize = 20;
/// Lightmap bundle states kept per BSP whatever their age: the one in use
/// and the one a partial bake carries pages from.
pub const LIGHTMAP_STATES: usize = 2;
/// Older lightmap states go after this.
pub const LIGHTMAP_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
/// How often [`run_due`] sweeps.
pub const EVERY: Duration = Duration::from_secs(6 * 3600);

/// Cache dirs written as output: captures, frame dumps, traces. A nested
/// path (`studio/cards`, a built map per card) is output while the rest of
/// its parent (`studio/imagegen`, paid-for pictures) keeps [`CACHE_AGE`].
pub const OUTPUT: &[&str] = &[
    "a247",
    "bots",
    "captures",
    "coverage",
    "follow",
    "frames",
    "inputs",
    "pictures",
    "scenes",
    "sim-parity",
    "snapshots",
    "studio/cards",
    "traces",
    "vr-recordings",
];

/// Cache dirs that are state or tools, never swept: the job pool, cargo
/// slots, test ledgers, the code graph, the Linux sysroot, installed
/// helpers, trained models (days of work, and made once), and the lab
/// driver's own dir (the lab prunes it).
pub const KEPT: &[&str] = &[
    "bin",
    "cargo-slots",
    "graph",
    "jobpool",
    "lab",
    "linux-sysroot",
    "models",
    "test-ledger",
];

/// The stamp file in the cache dir [`run_due`] reads and writes.
const STAMP: &str = ".tidy-stamp";

/// What a sweep removed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub files: u64,
    pub bytes: u64,
}

impl Report {
    fn add(&mut self, bytes: u64) {
        self.files += 1;
        self.bytes += bytes;
    }
}

/// The folders one Studio keeps in the temporary folder, up to its process
/// id: the maps it plays from, and those its level renderer reads. Nothing
/// after the id, or a `-` and more.
pub const STUDIO_TEMP: &[&str] = &["h2studio-play-", "h2studio-level-"];

/// The Studio that made the folder `name` of the temporary folder.
fn studio_of(name: &str) -> Option<u32> {
    let rest = STUDIO_TEMP.iter().find_map(|prefix| name.strip_prefix(prefix))?;
    rest.split('-').next()?.parse().ok()
}

/// Removes from `temp` the folders of every Studio that no longer runs: one
/// that is killed leaves its maps there, a few hundred megabytes each time.
pub fn studio_temp(temp: &Path) -> Report {
    studio_temp_of(temp, running)
}

fn studio_temp_of(temp: &Path, running: impl Fn(u32) -> bool) -> Report {
    let mut r = Report::default();
    let Ok(entries) = fs::read_dir(temp) else { return r };
    for e in entries.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(studio_of) else { continue };
        if e.file_type().is_ok_and(|t| t.is_dir()) && !running(pid) {
            whole(&e.path(), &mut r);
        }
    }
    r
}

/// Removes `dir` and all in it. Links are removed, never followed.
fn whole(dir: &Path, r: &mut Report) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => whole(&path, r),
            Ok(meta) => remove_file(&path, &meta, r),
            Err(_) => {}
        }
    }
    let _ = fs::remove_dir(dir);
}

/// The data roots under the app data dir: each child holding any of
/// `films`, `lightmaps`, `packages` or `logs` (`data`, `data-vr`, ...).
pub fn data_roots(app_data: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(app_data) else { return Vec::new() };
    let mut roots: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| ["films", "lightmaps", "packages", "logs"].iter().any(|d| p.join(d).is_dir()))
        .collect();
    roots.sort();
    roots
}

/// Sweeps `cache` and each of `data_roots` now, as of `now`.
pub fn sweep(cache: Option<&Path>, data_roots: &[PathBuf], now: SystemTime) -> Report {
    let mut r = Report::default();
    if let Some(cache) = cache {
        sweep_cache(cache, now, &mut r);
    }
    for root in data_roots {
        sweep_data(root, now, &mut r);
    }
    r
}

/// Sweeps this host's cache dir and every data root under its app data dir,
/// plus `extra` data roots (`--data`, `H2_DATA`), on a background thread,
/// when the last sweep is older than [`EVERY`]. Returns at once.
pub fn run_due(extra: &[PathBuf]) {
    let Some(cache) = crate::cache() else { return };
    let mut roots = crate::data().map(|d| data_roots(&d)).unwrap_or_default();
    for e in extra {
        if !roots.contains(e) {
            roots.push(e.clone());
        }
    }
    let now = SystemTime::now();
    let stamp = cache.join(STAMP);
    if fs::metadata(&stamp)
        .and_then(|m| m.modified())
        .is_ok_and(|t| now.duration_since(t).unwrap_or_default() < EVERY)
    {
        return;
    }
    if fs::create_dir_all(&cache).is_err() || fs::write(&stamp, b"").is_err() {
        return;
    }
    let _ = std::thread::Builder::new().name("tidy".into()).spawn(move || {
        sweep(Some(&cache), &roots, now);
    });
}

fn age(meta: &fs::Metadata, now: SystemTime) -> Duration {
    meta.modified().ok().and_then(|t| now.duration_since(t).ok()).unwrap_or_default()
}

fn remove_file(path: &Path, meta: &fs::Metadata, r: &mut Report) {
    if fs::remove_file(path).is_ok() {
        r.add(meta.len());
    }
}

/// Removes every file under `dir` not written for `max`, then the dirs left
/// empty (never `dir` itself). Symlinks are removed, never followed.
fn expire(dir: &Path, max: Duration, now: SystemTime, r: &mut Report) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if meta.is_dir() {
            expire(&path, max, now, r);
            let _ = fs::remove_dir(&path);
        } else if is_socket(&meta) {
            if age(&meta, now) >= SOCKET_AGE && !listening(&path) {
                remove_file(&path, &meta, r);
            }
        } else if age(&meta, now) >= max {
            remove_file(&path, &meta, r);
        }
    }
}

fn sweep_cache(cache: &Path, now: SystemTime, r: &mut Report) {
    for nested in OUTPUT.iter().filter(|d| d.contains('/')) {
        expire(&cache.join(nested), OUTPUT_AGE, now, r);
    }
    let Ok(entries) = fs::read_dir(cache) else { return };
    for e in entries.flatten() {
        let path = e.path();
        let name = e.file_name();
        let name = name.to_string_lossy();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if meta.is_dir() {
            if KEPT.contains(&name.as_ref()) {
                continue;
            }
            let max = if OUTPUT.contains(&name.as_ref()) { OUTPUT_AGE } else { CACHE_AGE };
            expire(&path, max, now, r);
        } else if is_socket(&meta) {
            if age(&meta, now) >= SOCKET_AGE && !listening(&path) {
                remove_file(&path, &meta, r);
            }
        } else if name != STAMP && age(&meta, now) >= OUTPUT_AGE {
            // Loose captures (`capture-*.png`) and other strays.
            remove_file(&path, &meta, r);
        }
    }
}

#[path = "tidy_packages.rs"]
pub mod packages;

fn sweep_data(root: &Path, now: SystemTime, r: &mut Report) {
    auto_films(&root.join("films"), r);
    lightmaps(&root.join("lightmaps"), now, r);
    packages::sweep(root, now, r);
    lightmap_scratch(&root.join("lightmaps"), now, r);
    old_data_cache(&root.join("cache"), now, r);
    expire(&root.join("logs"), CACHE_AGE, now, r);
    tmp_files(root, now, r);
}

/// Keeps the newest [`AUTO_FILMS`] `auto-*` films; named films stay.
fn auto_films(dir: &Path, r: &mut Report) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut films: Vec<(SystemTime, PathBuf, fs::Metadata)> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("auto-"))
        .filter_map(|e| {
            let meta = fs::symlink_metadata(e.path()).ok().filter(|m| m.is_file())?;
            Some((meta.modified().ok()?, e.path(), meta))
        })
        .collect();
    films.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    for (_, path, meta) in films.into_iter().skip(AUTO_FILMS) {
        remove_file(&path, &meta, r);
    }
}

/// A lightmap state's hash: a 64-hex-digit file stem.
fn state_of(name: &str) -> Option<&str> {
    let stem = name.split('.').next()?;
    (stem.len() == 64 && stem.bytes().all(|b| b.is_ascii_hexdigit())).then_some(stem)
}

/// Per BSP dir: the newest [`LIGHTMAP_STATES`] states stay; older states
/// not written for [`LIGHTMAP_AGE`] go.
fn lightmaps(dir: &Path, now: SystemTime, r: &mut Report) {
    let Ok(bsps) = fs::read_dir(dir) else { return };
    for bsp in bsps.flatten() {
        let Ok(files) = fs::read_dir(bsp.path()) else { continue };
        let mut states: BTreeMap<String, (SystemTime, Vec<(PathBuf, fs::Metadata)>)> = BTreeMap::new();
        for f in files.flatten() {
            let name = f.file_name();
            let Some(state) = state_of(&name.to_string_lossy()).map(str::to_owned) else { continue };
            let Ok(meta) = fs::symlink_metadata(f.path()) else { continue };
            if !meta.is_file() {
                continue;
            }
            let t = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let entry = states.entry(state).or_insert((SystemTime::UNIX_EPOCH, Vec::new()));
            entry.0 = entry.0.max(t);
            entry.1.push((f.path(), meta));
        }
        let mut states: Vec<_> = states.into_values().collect();
        states.sort_by_key(|b| std::cmp::Reverse(b.0));
        for (newest, files) in states.into_iter().skip(LIGHTMAP_STATES) {
            if now.duration_since(newest).unwrap_or_default() < LIGHTMAP_AGE {
                continue;
            }
            for (path, meta) in files {
                remove_file(&path, &meta, r);
            }
        }
    }
}

/// `*.tmp` files under `root` not written for [`TMP_AGE`]: abandoned
/// partial writes. Does not descend into `tags` (extracted, large, never
/// holds one).
fn tmp_files(dir: &Path, now: SystemTime, r: &mut Report) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if meta.is_dir() {
            if e.file_name() != "tags" {
                tmp_files(&path, now, r);
            }
        } else if path.extension().is_some_and(|x| x == "tmp") && age(&meta, now) >= TMP_AGE {
            remove_file(&path, &meta, r);
        }
    }
}

/// The bake's scratch under `lightmaps/`: light transport and receiver
/// caches (`**/*.h2gi`) not written for [`CACHE_AGE`], and the maps a bake
/// serves itself (`lightmaps/<map>.<pid>.level.map`,
/// `h2 lighting lightmaps`): at once when that process is gone, else
/// after [`CACHE_AGE`].
fn lightmap_scratch(dir: &Path, now: SystemTime, r: &mut Report) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        let name = e.file_name();
        let name = name.to_string_lossy();
        if meta.is_dir() {
            h2gi_files(&path, now, r);
        } else if let Some(rest) = name.strip_suffix(".level.map") {
            let gone_pid = rest
                .rsplit_once('.')
                .and_then(|(_, pid)| pid.parse::<u32>().ok())
                .is_some_and(|pid| !running(pid));
            if gone_pid || age(&meta, now) >= CACHE_AGE {
                remove_file(&path, &meta, r);
            }
        }
    }
}

/// `*.h2gi` under `dir` not written for [`CACHE_AGE`].
fn h2gi_files(dir: &Path, now: SystemTime, r: &mut Report) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if meta.is_dir() {
            h2gi_files(&path, now, r);
        } else if path.extension().is_some_and(|x| x == "h2gi") && age(&meta, now) >= CACHE_AGE {
            remove_file(&path, &meta, r);
        }
    }
}

/// Whether process `pid` is running (`kill -0`). When that cannot be
/// asked, it is taken to be.
fn running(pid: u32) -> bool {
    if pid == std::process::id() {
        return true;
    }
    #[cfg(unix)]
    {
        let asked = std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        !matches!(asked, Ok(s) if !s.success())
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// What `<data>/cache/` holds that a current writer names: the Forge
/// looks census (`forge-looks.json`, the one the game reads, and
/// `forge-looks-<key>.json`), the Forge play copies (`forge-play/`) and
/// the block-out rasters (`forge-blockout/`).
const DATA_CACHE_KEPT: &[&str] = &["forge-looks.json", "forge-play", "forge-blockout"];

/// The data root's `cache/`: everything no current writer names goes at
/// once (an older layout's caches); of the census by key only the newest
/// stays, of the block-out rasters the newest file, and play copies not
/// written for [`CACHE_AGE`] go.
fn old_data_cache(dir: &Path, now: SystemTime, r: &mut Report) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut census: Vec<(SystemTime, PathBuf, fs::Metadata)> = Vec::new();
    for e in entries.flatten() {
        let path = e.path();
        let name = e.file_name();
        let name = name.to_string_lossy();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if path.extension().is_some_and(|x| x == "tmp") {
            // A write under way, or abandoned: [`tmp_files`]' rule.
            continue;
        }
        if name.starts_with("forge-looks-") && name.ends_with(".json") && meta.is_file() {
            census.push((meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), path, meta));
        } else if name == "forge-play" && meta.is_dir() {
            expire(&path, CACHE_AGE, now, r);
        } else if name == "forge-blockout" && meta.is_dir() {
            newest_only(&path, r);
        } else if meta.is_dir() {
            expire(&path, Duration::ZERO, now, r);
            let _ = fs::remove_dir(&path);
        } else if !DATA_CACHE_KEPT.contains(&name.as_ref()) {
            remove_file(&path, &meta, r);
        }
    }
    census.sort_by_key(|b| std::cmp::Reverse(b.0));
    for (_, path, meta) in census.into_iter().skip(1) {
        remove_file(&path, &meta, r);
    }
}

/// Every file directly in `dir` but the newest.
fn newest_only(dir: &Path, r: &mut Report) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut files: Vec<(SystemTime, PathBuf, fs::Metadata)> = entries
        .flatten()
        .filter_map(|e| {
            let meta = fs::symlink_metadata(e.path()).ok().filter(|m| m.is_file())?;
            if e.path().extension().is_some_and(|x| x == "tmp") {
                return None;
            }
            Some((meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), e.path(), meta))
        })
        .collect();
    files.sort_by_key(|b| std::cmp::Reverse(b.0));
    for (_, path, meta) in files.into_iter().skip(1) {
        remove_file(&path, &meta, r);
    }
}

/// Marks a cache entry used, so [`CACHE_AGE`] counts from its last read.
pub fn touch(path: &Path) {
    if let Ok(f) = fs::File::options().write(true).open(path) {
        let _ = f.set_modified(SystemTime::now());
    }
}

#[cfg(unix)]
fn is_socket(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::FileTypeExt;
    meta.file_type().is_socket()
}

#[cfg(not(unix))]
fn is_socket(_: &fs::Metadata) -> bool {
    false
}

/// Whether a process accepts connections on the socket at `path`.
#[cfg(unix)]
fn listening(path: &Path) -> bool {
    match std::os::unix::net::UnixStream::connect(path) {
        Ok(_) => true,
        // Refused or gone: nobody listens. Anything else: leave it be.
        Err(e) => !matches!(
            e.kind(),
            std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound
        ),
    }
}

#[cfg(not(unix))]
fn listening(_: &Path) -> bool {
    true
}

#[cfg(test)]
#[path = "tidy_tests.rs"]
mod tests;
