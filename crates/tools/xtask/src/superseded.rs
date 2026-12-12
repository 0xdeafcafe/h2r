//! Drops the workspace-crate units a newer build has superseded.
//!
//! Cargo never collects an old unit: when a merge, a feature change or a
//! dependency bump gives a crate a new hash, `lib<crate>-<old>.rlib`,
//! its `.rmeta`, `.d`, objects and test executables stay in `deps`, and
//! `.fingerprint/<package>-<old>/` and `build/<package>-<old>/` stay
//! beside them (docs/dev/build-speed.md, "Older copies of workspace units").
//!
//! A unit is one `.fingerprint/<package>-<hash>/` directory. Cargo's own
//! records say what it is:
//!
//! - the fingerprint file `<kind>-<target>` (`lib-engine`,
//!   `test-integration-test-it`, `run-build-script-build-script-build`)
//!   holds the unit's fingerprint, and its `.json` the crate's features,
//!   profile, `compile_kind` and rustflags, the fingerprints of the units
//!   it was built against (`deps`) and the build-script outputs it reads
//!   (`local`);
//! - `invoked.timestamp` is touched each time cargo runs rustc for it.
//!
//! The rule, for one `debug` (or `release`) directory:
//!
//! 1. Units group by (package, kind and target, features, profile,
//!    compile kind, rustflags, whether it has code or only metadata).
//!    Feature-set and profile variants therefore never supersede each
//!    other: the game's lib built for tests and for the bin are two groups,
//!    and a `cargo check` unit (metadata only) is not a variant of a build.
//!    An explicit single-target compact pass combines library feature
//!    sets, protecting every library built in the last two days.
//! 2. A test fingerprint without an executable or check output no longer
//!    roots a dependency tree. Each group's newest unit (by `invoked.timestamp`) is current, as is
//!    every unit built in the last hour (a build running beside this one)
//!    and every hash the caller names (the executables nextest listed, the
//!    running xtask).
//! 3. Everything a current unit links is current too: the closure over its
//!    `deps` fingerprints and the `build/<dir>/` outputs in its `local`.
//!    That keeps the older dependency variant a current test executable
//!    was built against, whichever unification of features made it.
//! 4. Every other unit of a workspace package is superseded: its
//!    fingerprint directory, its `build` directory and each `deps` file
//!    named `<stem>-<hash>[.ext]` go. Cargo rebuilds one it later needs
//!    (kache usually hits).
//!
//! Registry crates are never touched. Nothing is deleted without Cargo's
//! build lock on the directory (`.cargo-lock`): a held lock skips it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::Value;

use crate::prune::stem_hash;

/// A unit built within this time is never superseded.
const MIN_AGE: Duration = Duration::from_secs(3600);

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Retention {
    Normal,
    Compact,
}

/// One `.fingerprint/<package>-<hash>/` directory.
#[derive(Debug, Clone)]
pub struct Unit {
    pub dir_name: String,
    pub package: String,
    pub hash: String,
    /// What makes two units variants of one another.
    pub group: Option<String>,
    min_age: Duration,
    /// The unit's own fingerprint, from its fingerprint file.
    pub fingerprint: Option<u64>,
    /// The fingerprints of the units it was built against.
    pub deps: Vec<u64>,
    /// The `build/<dir>` names its fingerprint reads.
    pub local: Vec<String>,
    pub stamp: SystemTime,
}

/// A fingerprint file holds `u64::to_le_bytes` as 16 hex digits.
fn parse_fingerprint(text: &str) -> Option<u64> {
    let t = text.trim();
    if t.len() != 16 || !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0u8; 8];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&t[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(u64::from_le_bytes(bytes))
}

/// The `build/<dir>/` directory names a fingerprint's `local` entries read.
fn build_dirs(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => {
            let mut rest = s.as_str();
            while let Some(i) = rest.find("build/") {
                rest = &rest[i + 6..];
                let name = rest.split('/').next().unwrap_or_default();
                if stem_hash(name).is_some() {
                    out.push(name.to_owned());
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| build_dirs(x, out)),
        Value::Object(o) => o.values().for_each(|x| build_dirs(x, out)),
        _ => {}
    }
}

/// Cargo leaves a fingerprint when nextest's executable is removed.
/// A check-only test has a .rmeta, even if that file has zero length.
fn read_unit(
    dir: &Path,
    packages: &BTreeSet<String>,
    outputs: &BTreeMap<String, Vec<String>>,
    retention: Retention,
) -> Option<Unit> {
    let dir_name = dir.file_name()?.to_str()?.to_owned();
    let (package, hash) = stem_hash(&dir_name)?;
    if !packages.contains(package) {
        return None;
    }
    let (package, hash) = (package.to_owned(), hash.to_owned());
    let mut kind = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let n = e.file_name().into_string().ok()?;
        if !n.ends_with(".json") && dir.join(format!("{n}.json")).is_file() {
            kind = Some(n);
        }
    }
    let kind = kind?;
    let json: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("{kind}.json"))).ok()?).ok()?;
    let fingerprint = std::fs::read_to_string(dir.join(&kind)).ok().and_then(|t| parse_fingerprint(&t));
    let deps = json["deps"].as_array().into_iter().flatten().filter_map(|d| d.get(3)?.as_u64()).collect();
    let mut local = Vec::new();
    build_dirs(&json["local"], &mut local);
    let files = outputs.get(&hash).map(Vec::as_slice).unwrap_or_default();
    let missing_test = kind.starts_with("test-") && files.iter().all(|n| n.ends_with(".d"));
    let has_code = files.iter().any(|n| !n.ends_with(".rmeta") && !n.ends_with(".d"));
    let compact = retention == Retention::Compact && kind.starts_with("lib-");
    let min_age = if compact { Duration::from_secs(48 * 3600) } else { MIN_AGE };
    let group = (!missing_test).then(|| {
        let features = if compact { &Value::Null } else { &json["features"] };
        format!(
            "{package}|{kind}|{features}|{}|{}|{}|{has_code}",
            json["profile"], json["compile_kind"], json["rustflags"],
        )
    });
    let stamp = std::fs::metadata(dir.join("invoked.timestamp"))
        .or_else(|_| std::fs::metadata(dir))
        .and_then(|m| m.modified())
        .ok()?;
    Some(Unit { dir_name, package, hash, group, min_age, fingerprint, deps, local, stamp })
}

/// The indices of the superseded units (rule in the module comment).
/// `keep` names hashes that are current whatever their group says.
pub fn superseded(units: &[Unit], keep: &BTreeSet<String>, now: SystemTime) -> Vec<usize> {
    let mut newest: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, u) in units.iter().enumerate() {
        let Some(group) = u.group.as_deref() else { continue };
        let best = newest.entry(group).or_insert(i);
        let b = &units[*best];
        if (u.stamp, &u.hash) > (b.stamp, &b.hash) {
            *best = i;
        }
    }
    let by_fingerprint: BTreeMap<u64, usize> = units.iter().enumerate().filter_map(|(i, u)| Some((u.fingerprint?, i))).collect();
    let by_dir: BTreeMap<&str, usize> = units.iter().enumerate().map(|(i, u)| (u.dir_name.as_str(), i)).collect();

    let mut current = vec![false; units.len()];
    let mut stack: Vec<usize> = newest.values().copied().collect();
    for (i, u) in units.iter().enumerate() {
        let young = now.duration_since(u.stamp).map_or(true, |age| age < u.min_age);
        if young || keep.contains(&u.hash) {
            stack.push(i);
        }
    }
    while let Some(i) = stack.pop() {
        if std::mem::replace(&mut current[i], true) {
            continue;
        }
        let u = &units[i];
        stack.extend(u.deps.iter().filter_map(|d| by_fingerprint.get(d)));
        stack.extend(u.local.iter().filter_map(|d| by_dir.get(d.as_str())));
    }
    (0..units.len()).filter(|&i| !current[i]).collect()
}

/// `name`'s unit hash: the first `-<16 hex digits>` followed by a `.` or
/// the end, as in `libengine-<hash>.rlib` or `game-<hash>.x-cgu.0.rcgu.o`.
fn name_hash(name: &str) -> Option<&str> {
    for (i, _) in name.match_indices('-') {
        let rest = &name[i + 1..];
        let Some(h) = rest.get(..16) else { continue };
        if h.bytes().all(|b| b.is_ascii_hexdigit()) && (rest.len() == 16 || rest.as_bytes()[16] == b'.') {
            return Some(h);
        }
    }
    None
}

/// What a superseded unit holds on disk.
#[derive(Debug, Clone, Default)]
pub struct Doomed {
    pub package: String,

    pub paths: Vec<PathBuf>,
    /// Bytes of every file.
    pub bytes: u64,
    /// Bytes deleting frees: files with no other hard link (kache's store
    /// holds the others).
    pub freed: u64,
}

pub(crate) fn sizes(p: &Path) -> (u64, u64) {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => std::fs::read_dir(p)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| sizes(&e.path()))
            .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1)),
        Ok(m) => (m.len(), if links(&m) <= 1 { m.len() } else { 0 }),
        Err(_) => (0, 0),
    }
}

/// A file's hard links. Only unix reports them; elsewhere a file counts as
/// its only link, so deleting it frees its bytes.
#[cfg(unix)]
fn links(m: &std::fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    m.nlink()
}

#[cfg(not(unix))]
fn links(_: &std::fs::Metadata) -> u64 {
    1
}

/// The superseded units of one profile directory (`debug`), with their files.
pub fn plan(profile: &Path, packages: &BTreeSet<String>, keep: &BTreeSet<String>, now: SystemTime, retention: Retention) -> Vec<Doomed> {
    let mut by_hash: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // Never infer that a test is missing from an incomplete directory listing.
    let Ok(entries) = std::fs::read_dir(profile.join("deps")) else { return Vec::new() };
    for entry in entries {
        let Ok(e) = entry else { return Vec::new() };
        if let Ok(n) = e.file_name().into_string()
            && let Some(h) = name_hash(&n)
        {
            by_hash.entry(h.to_owned()).or_default().push(n);
        }
    }
    let fp = profile.join(".fingerprint");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&fp).into_iter().flatten().flatten().map(|e| e.path()).collect();
    dirs.sort();
    let units: Vec<Unit> = dirs.iter().filter_map(|d| read_unit(d, packages, &by_hash, retention)).collect();
    superseded(&units, keep, now)
        .into_iter()
        .map(|i| {
            let u = &units[i];
            let mut paths = vec![fp.join(&u.dir_name)];
            let build = profile.join("build").join(&u.dir_name);
            if build.exists() {
                paths.push(build);
            }
            for n in by_hash.get(&u.hash).into_iter().flatten() {
                paths.push(profile.join("deps").join(n));
            }
            let (bytes, freed) = paths.iter().map(|p| sizes(p)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
            Doomed { package: u.package.clone(), paths, bytes, freed }
        })
        .collect()
}

/// The `debug`/`release` directories (those with a `.fingerprint`) of a
/// target directory, including those under a target triple.
pub fn profile_dirs(target: &Path) -> Vec<PathBuf> {
    let subdirs = |d: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        v.sort();
        v
    };
    let mut out = Vec::new();
    for p in subdirs(target) {
        if p.join(".fingerprint").is_dir() {
            out.push(p);
        } else {
            out.extend(subdirs(&p).into_iter().filter(|q| q.join(".fingerprint").is_dir()));
        }
    }
    out
}

/// What a pass did, or would have done.
#[derive(Debug, Default, Clone)]
pub struct Outcome {
    pub units: usize,
    pub bytes: u64,
    /// Bytes deleting frees (files with no other hard link).
    pub freed: u64,
    /// Per package: units and bytes freed.
    pub by_package: BTreeMap<String, (usize, u64)>,
    /// Profile directories skipped because cargo's lock was held.
    pub busy: Vec<PathBuf>,
}

impl Outcome {
    fn add(&mut self, d: &Doomed) {
        self.units += 1;
        self.bytes += d.bytes;
        self.freed += d.freed;
        let e = self.by_package.entry(d.package.clone()).or_default();
        e.0 += 1;
        e.1 += d.freed;
    }

    pub fn merge(&mut self, o: Outcome) {
        self.units += o.units;
        self.bytes += o.bytes;
        self.freed += o.freed;
        for (k, v) in o.by_package {
            let e = self.by_package.entry(k).or_default();
            e.0 += v.0;
            e.1 += v.1;
        }
        self.busy.extend(o.busy);
    }
}

/// Cargo's build locks on a profile directory: its `.cargo-lock`, and the
/// target directory's when there is one. None when one is held.
pub(crate) fn lock(profile: &Path) -> Option<Vec<File>> {
    let mut paths = vec![profile.join(".cargo-lock")];
    if let Some(root) = profile.parent().map(|p| p.join(".cargo-lock")).filter(|p| p.exists()) {
        paths.push(root);
    }
    let mut held = Vec::new();
    for p in paths {
        let f = File::options().read(true).write(true).create(true).truncate(false).open(&p).ok()?;
        f.try_lock().ok()?;
        held.push(f);
    }
    Some(held)
}

/// Deletes (or, with `dry_run`, only counts) the superseded units of one
/// profile directory, holding cargo's lock on it. A dry run takes no lock
/// and writes nothing.
pub fn prune_profile(
    profile: &Path,
    packages: &BTreeSet<String>,
    keep: &BTreeSet<String>,
    dry_run: bool,
    retention: Retention,
) -> Outcome {
    let mut out = Outcome::default();
    let _lock = if dry_run {
        None
    } else {
        match lock(profile) {
            Some(l) => Some(l),
            None => {
                out.busy.push(profile.to_owned());
                return out;
            }
        }
    };
    for d in plan(profile, packages, keep, SystemTime::now(), retention) {
        if !dry_run {
            // The fingerprint goes first: it is the first path.
            for p in &d.paths {
                let _ = match std::fs::symlink_metadata(p) {
                    Ok(m) if m.is_dir() => std::fs::remove_dir_all(p),
                    Ok(_) => std::fs::remove_file(p),
                    Err(_) => Ok(()),
                };
            }
        }
        out.add(&d);
    }
    out
}

/// The hashes that name the running xtask and the executables nextest listed.
pub fn keep_hashes(binaries: &[PathBuf]) -> BTreeSet<String> {
    let me = std::env::current_exe().ok();
    binaries
        .iter()
        .chain(me.iter())
        .filter_map(|b| b.file_name()?.to_str().and_then(name_hash).map(str::to_owned))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("xtask-superseded-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn hex(fp: u64) -> String {
        fp.to_le_bytes().iter().map(|b| format!("{b:02x}")).collect()
    }

    fn ago(secs: u64) -> SystemTime {
        SystemTime::now() - Duration::from_secs(secs)
    }

    /// Writes a unit: its fingerprint directory, and `deps` files named
    /// for `hash`. `deps` are the fingerprints it was built against.
    #[allow(clippy::too_many_arguments)]
    fn unit(profile: &Path, pkg: &str, hash: &str, kind: &str, features: &str, fp: u64, deps: &[u64], age: u64, files: &[&str]) {
        let d = profile.join(".fingerprint").join(format!("{pkg}-{hash}"));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(kind), hex(fp)).unwrap();
        let deps: Vec<String> = deps.iter().map(|x| format!("[1,\"d\",false,{x}]")).collect();
        let json = format!(
            "{{\"features\":\"{features}\",\"profile\":7,\"compile_kind\":0,\"rustflags\":[],\"deps\":[{}],\"local\":[]}}",
            deps.join(",")
        );
        std::fs::write(d.join(format!("{kind}.json")), json).unwrap();
        let stamp = d.join("invoked.timestamp");
        std::fs::write(&stamp, b"t").unwrap();
        File::options().write(true).open(&stamp).unwrap().set_modified(ago(age)).unwrap();
        for f in files {
            std::fs::write(profile.join("deps").join(f.replace("{h}", hash)), b"xxxx").unwrap();
        }
    }

    fn packages() -> BTreeSet<String> {
        ["engine", "sim-core"].iter().map(|s| s.to_string()).collect()
    }

    const H1: &str = "1111111111111111";
    const H2: &str = "2222222222222222";
    const H3: &str = "3333333333333333";
    const H4: &str = "4444444444444444";
    const H5: &str = "5555555555555555";
    const T6: &str = "6666666666666666";
    const R1: &str = "aaaaaaaaaaaaaaaa";
    const DAY: u64 = 86400;

    fn fixture(root: &Path) -> PathBuf {
        let p = root.join("debug");
        std::fs::create_dir_all(p.join("deps")).unwrap();
        let lib = &["libengine-{h}.rlib", "libengine-{h}.rmeta", "engine-{h}.d"];
        // engine lib: an old and a new hash, same features: the old goes.
        unit(&p, "engine", H1, "lib-engine", "a", 101, &[], DAY * 5, lib);
        unit(&p, "engine", H2, "lib-engine", "a", 102, &[], DAY, lib);
        // another feature set: stays whatever its age.
        unit(&p, "engine", H3, "lib-engine", "b", 103, &[], DAY * 9, lib);
        // sim-core lib: an older variant that the engine test links.
        unit(&p, "sim-core", H5, "lib-sim_core", "", 105, &[], DAY * 6, &["libsim_core-{h}.rlib"]);
        unit(&p, "sim-core", H4, "lib-sim_core", "", 104, &[], DAY, &["libsim_core-{h}.rlib"]);
        unit(&p, "engine", T6, "test-lib-engine", "a", 106, &[105], DAY, &["engine-{h}", "engine-{h}.d"]);
        // a registry crate: never touched, though it looks superseded.
        unit(&p, "anyhow", R1, "lib-anyhow", "", 107, &[], DAY * 5, &["libanyhow-{h}.rlib"]);
        unit(&p, "anyhow", "bbbbbbbbbbbbbbbb", "lib-anyhow", "", 108, &[], DAY, &["libanyhow-{h}.rlib"]);
        p
    }

    fn names(p: &Path, keep: &BTreeSet<String>) -> Vec<String> {
        let mut v: Vec<String> = plan(p, &packages(), keep, SystemTime::now(), Retention::Normal).iter().map(|d| d.paths[0].file_name().unwrap().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn a_fingerprint_file_is_little_endian_hex() {
        assert_eq!(parse_fingerprint(&hex(7310401899778893351)), Some(7310401899778893351));
        assert_eq!(parse_fingerprint("2766a9b1cbc37365"), Some(7310401899778893351));
        assert_eq!(parse_fingerprint("nothex"), None);
    }

    #[test]
    fn unit_hashes_come_from_deps_names() {
        assert_eq!(name_hash(&format!("libengine-{H1}.rlib")), Some(H1));
        assert_eq!(name_hash(&format!("engine-{H1}")), Some(H1));
        assert_eq!(name_hash(&format!("game-{H1}.game.abc-cgu.0.rcgu.o")), Some(H1));
        assert_eq!(name_hash(&format!("h2-app-{H1}.d")), Some(H1));
        assert_eq!(name_hash("libfoo.rlib"), None);
    }

    #[test]
    fn the_plan_drops_only_superseded_workspace_units() {
        let root = temp("plan");
        let p = fixture(&root);
        // H1 is the older engine lib of its group. H5 is older than H4 but
        // the engine test links it. The other feature set, the registry
        // crate and every newest unit stay.
        assert_eq!(names(&p, &BTreeSet::new()), vec![format!("engine-{H1}")]);
        let d = &plan(&p, &packages(), &BTreeSet::new(), SystemTime::now(), Retention::Normal)[0];
        assert!(d.bytes >= 12 && d.freed == d.bytes, "{d:?}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn missing_test_releases_its_dependencies_but_check_outputs_and_pins_keep_them() {
        let root = temp("missing");
        let p = fixture(&root);
        let exe = p.join(format!("deps/engine-{T6}"));
        std::fs::remove_file(&exe).unwrap();
        let stale = names(&p, &BTreeSet::new());
        assert!(stale.contains(&format!("engine-{T6}")));
        assert!(stale.contains(&format!("sim-core-{H5}")));
        assert_eq!(names(&p, &BTreeSet::from([T6.to_string()])), vec![format!("engine-{H1}")]);
        std::fs::write(p.join(format!("deps/libengine-{T6}.rmeta")), []).unwrap();
        assert_eq!(names(&p, &BTreeSet::new()), vec![format!("engine-{H1}")]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn compact_keeps_recent_libraries_and_the_graph_of_live_tests() {
        let root = temp("compact");
        let p = fixture(&root);
        unit(&p, "engine", "7777777777777777", "lib-engine", "c", 107, &[], DAY + 1, &["libengine-{h}.rlib"]);
        let dry = prune_profile(&p, &packages(), &BTreeSet::new(), true, Retention::Compact);
        assert_eq!(dry.units, 2);
        assert!(p.join(format!("deps/libengine-{H3}.rlib")).exists());
        let done = prune_profile(&p, &packages(), &BTreeSet::new(), false, Retention::Compact);
        assert_eq!(done.bytes, dry.bytes);
        assert!(!p.join(format!("deps/libengine-{H3}.rlib")).exists());
        assert!(p.join(format!("deps/libsim_core-{H5}.rlib")).exists());
        assert!(p.join("deps/libengine-7777777777777777.rlib").exists());
        assert_eq!(prune_profile(&p, &packages(), &BTreeSet::new(), true, Retention::Compact).units, 0);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_unit_nothing_links_goes_once_its_dependent_is_superseded() {
        let root = temp("chain");
        let p = fixture(&root);
        // A newer engine test of the same group: the older one, the only
        // link to sim-core H5, is superseded, and H5 with it.
        unit(&p, "engine", "7777777777777777", "test-lib-engine", "a", 109, &[104], 7200, &["engine-{h}"]);
        assert_eq!(names(&p, &BTreeSet::new()), vec![format!("engine-{H1}"), format!("engine-{T6}"), format!("sim-core-{H5}")]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn young_and_named_units_stay() {
        let root = temp("keep");
        let p = fixture(&root);
        // H1 touched 10 minutes ago, H2 5 minutes ago: H2 is the newest,
        // and H1 stays as a build beside this one may link it.
        unit(&p, "engine", H1, "lib-engine", "a", 101, &[], 600, &[]);
        unit(&p, "engine", H2, "lib-engine", "a", 102, &[], 300, &[]);
        assert!(names(&p, &BTreeSet::new()).is_empty());
        // Old again, but nextest listed it.
        unit(&p, "engine", H1, "lib-engine", "a", 101, &[], DAY * 5, &[]);
        unit(&p, "engine", H2, "lib-engine", "a", 102, &[], DAY, &[]);
        assert_eq!(names(&p, &BTreeSet::new()).len(), 1);
        assert!(names(&p, &[H1.to_owned()].into()).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_check_unit_is_not_a_variant_of_a_build_unit() {
        let root = temp("check");
        let p = fixture(&root);
        // An older metadata-only unit of the engine lib (cargo check).
        unit(&p, "engine", "8888888888888888", "lib-engine", "a", 110, &[], DAY * 8, &["libengine-{h}.rmeta"]);
        assert_eq!(names(&p, &BTreeSet::new()), vec![format!("engine-{H1}")]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn prune_deletes_a_units_files_and_a_dry_run_does_not() {
        let root = temp("delete");
        let p = fixture(&root);
        std::fs::create_dir_all(p.join(format!("build/engine-{H1}/out"))).unwrap();
        std::fs::write(p.join(format!("build/engine-{H1}/out/x")), b"yy").unwrap();
        std::fs::write(p.join(format!("deps/engine-{H1}.engine.abc-cgu.0.rcgu.o")), b"zz").unwrap();
        std::fs::create_dir_all(p.join(format!("deps/engine-{H1}.dSYM"))).unwrap();

        let dry = prune_profile(&p, &packages(), &BTreeSet::new(), true, Retention::Normal);
        assert_eq!(dry.units, 1);
        assert!(p.join(format!("deps/libengine-{H1}.rlib")).exists());
        assert!(!p.join(".cargo-lock").exists(), "a dry run writes nothing");

        let out = prune_profile(&p, &packages(), &BTreeSet::new(), false, Retention::Normal);
        assert_eq!((out.units, out.bytes), (dry.units, dry.bytes));
        assert_eq!(out.by_package.get("engine").map(|v| v.0), Some(1));
        for gone in [
            format!(".fingerprint/engine-{H1}"),
            format!("build/engine-{H1}"),
            format!("deps/libengine-{H1}.rlib"),
            format!("deps/libengine-{H1}.rmeta"),
            format!("deps/engine-{H1}.d"),
            format!("deps/engine-{H1}.engine.abc-cgu.0.rcgu.o"),
            format!("deps/engine-{H1}.dSYM"),
        ] {
            assert!(!p.join(&gone).exists(), "{gone} stays");
        }
        for kept in [
            format!(".fingerprint/engine-{H2}"),
            format!("deps/libengine-{H2}.rlib"),
            format!("deps/libengine-{H3}.rlib"),
            format!("deps/libsim_core-{H5}.rlib"),
            format!("deps/libanyhow-{R1}.rlib"),
        ] {
            assert!(p.join(&kept).exists(), "{kept} goes");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_held_build_lock_skips_the_directory() {
        let root = temp("lock");
        let p = fixture(&root);
        let held = File::options().read(true).write(true).create(true).truncate(false).open(p.join(".cargo-lock")).unwrap();
        held.lock().unwrap();
        let out = prune_profile(&p, &packages(), &BTreeSet::new(), false, Retention::Normal);
        assert_eq!((out.units, out.busy.len()), (0, 1));
        assert!(p.join(format!("deps/libengine-{H1}.rlib")).exists());
        drop(held);
        assert_eq!(prune_profile(&p, &packages(), &BTreeSet::new(), false, Retention::Normal).units, 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_build_script_output_a_current_unit_reads_stays() {
        let root = temp("local");
        let p = fixture(&root);
        let run = "run-build-script-build-script-build";
        unit(&p, "engine", "9999999999999999", run, "", 120, &[], DAY * 5, &[]);
        unit(&p, "engine", "9999999999999998", run, "", 121, &[], DAY, &[]);
        // The current test unit reads the older run's output.
        let j = p.join(format!(".fingerprint/engine-{T6}/test-lib-engine.json"));
        let text = std::fs::read_to_string(&j).unwrap().replace(
            "\"local\":[]",
            "\"local\":[{\"RerunIfChanged\":{\"output\":\"debug/build/engine-9999999999999999/output\"}}]",
        );
        std::fs::write(&j, text).unwrap();
        assert_eq!(names(&p, &BTreeSet::new()), vec![format!("engine-{H1}")]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn profile_dirs_finds_debug_release_and_triples() {
        let root = temp("dirs");
        for d in ["debug", "release", "aarch64-unknown/debug", "doc"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        for d in ["debug", "release", "aarch64-unknown/debug"] {
            std::fs::create_dir_all(root.join(d).join(".fingerprint")).unwrap();
        }
        let got: Vec<String> = profile_dirs(&root).iter().map(|p| p.strip_prefix(&root).unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(got, vec!["aarch64-unknown/debug", "debug", "release"]);
        let _ = std::fs::remove_dir_all(root);
    }
}
