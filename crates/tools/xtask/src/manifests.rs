//! The workspace's manifests read without cargo (docs/dev/crate-structure.md).
//!
//! [`packages`] returns what `cargo metadata --no-deps` would for the
//! fields the crate commands use: name, directory, description, features,
//! dependencies (workspace inheritance resolved), targets by cargo's
//! auto-discovery rules, and `package.metadata.h2`. It parses the
//! `Cargo.toml` files directly, so it runs in the middle of a move, on a tree
//! cargo would refuse, and it builds nothing.
//!
//! [`domain_of`] is a crate's domain: the directory between `crates/` and the
//! crate (`crates/<domain>/<crate>`). For a crate that still sits flat in
//! `crates/`, it is where `scripts/crate-domains.toml` places it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, anyhow};

/// The rules file, relative to the repository root.
pub const RULES: &str = "scripts/crate-domains.toml";

#[derive(Debug, Clone, PartialEq)]
pub struct Dep {
    pub name: String,
    /// `None` for a normal dependency, `dev` or `build` otherwise.
    pub kind: Option<String>,
    pub optional: bool,
    pub features: Vec<String>,
    pub uses_default_features: bool,
    /// The path of a path dependency, normalised, absolute when the root is.
    pub path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub name: Option<String>,
    pub kind: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Pkg {
    pub name: String,
    /// The crate directory relative to the root, `/`-separated.
    pub dir: String,
    pub manifest_path: PathBuf,
    pub description: Option<String>,
    pub features: BTreeMap<String, Vec<String>>,
    pub dependencies: Vec<Dep>,
    pub targets: Vec<Target>,
    /// `package.metadata.h2`.
    pub meta_h2: Option<toml::Table>,
}

#[derive(Debug, Clone, Default)]
pub struct Domain {
    pub uses: Vec<String>,
    pub crates: Vec<String>,
    pub guest_free: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Exception {
    pub from: String,
    pub to: String,
    pub until: String,
}

#[derive(Debug, Clone, Default)]
pub struct Rules {
    /// The domains in the file's order, lowest first.
    pub domains: Vec<(String, Domain)>,
    pub exceptions: Vec<Exception>,
}

impl Rules {
    pub fn domain(&self, name: &str) -> Option<&Domain> {
        self.domains.iter().find(|(n, _)| n == name).map(|(_, d)| d)
    }

    /// `{crate name: domain}` as crate-domains.toml places them.
    pub fn planned(&self) -> HashMap<String, String> {
        let mut out = HashMap::new();
        for (name, d) in &self.domains {
            for c in &d.crates {
                out.insert(c.clone(), name.clone());
            }
        }
        out
    }
}

pub fn load(path: &Path) -> Result<toml::Table> {
    let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    text.parse::<toml::Table>().with_context(|| format!("parsing {}", path.display()))
}

/// Python's `os.path.normpath` for a path: `.` and empty parts go, `..`
/// cancels a name before it, a leading `..` stays. An empty result is `.`.
pub fn normpath(path: &Path) -> PathBuf {
    let absolute = path.has_root();
    let mut parts: Vec<std::ffi::OsString> = Vec::new();
    for c in path.components() {
        match c {
            Component::Normal(s) => parts.push(s.to_owned()),
            Component::ParentDir => {
                if parts.last().is_some_and(|l| l != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..".into());
                }
            }
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    let mut out = PathBuf::new();
    if absolute {
        out.push("/");
    }
    for p in parts {
        out.push(p);
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

/// `path` relative to `root`, `/`-separated; the path itself when it is not
/// under `root`.
pub fn rel(root: &Path, path: &Path) -> String {
    let p = path.strip_prefix(root).unwrap_or(path);
    let s = p.to_string_lossy().replace('\\', "/");
    if s.is_empty() { ".".to_owned() } else { s }
}

/// Directories matching one glob pattern (`*` and `?` inside a path
/// segment, as the workspace's `members` use), sorted by path.
fn glob_dirs(root: &Path, pattern: &str) -> Vec<PathBuf> {
    let mut level: Vec<PathBuf> = vec![root.to_path_buf()];
    for seg in pattern.split('/').filter(|s| !s.is_empty() && *s != ".") {
        let mut next = Vec::new();
        if !seg.contains(['*', '?', '[']) {
            for d in &level {
                let p = d.join(seg);
                if p.exists() {
                    next.push(p);
                }
            }
        } else {
            for d in &level {
                let Ok(rd) = fs::read_dir(d) else { continue };
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if name.starts_with('.') && !seg.starts_with('.') {
                        continue;
                    }
                    if wildcard(seg, &name) {
                        next.push(e.path());
                    }
                }
            }
        }
        level = next;
    }
    level.sort();
    level
}

/// `*` and `?` matching of one path segment.
fn wildcard(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    fn go(p: &[char], n: &[char]) -> bool {
        match p.first() {
            None => n.is_empty(),
            Some('*') => (0..=n.len()).any(|i| go(&p[1..], &n[i..])),
            Some('?') => !n.is_empty() && go(&p[1..], &n[1..]),
            Some(c) => n.first() == Some(c) && go(&p[1..], &n[1..]),
        }
    }
    go(&p, &n)
}

fn strings(v: Option<&toml::Value>) -> Vec<String> {
    v.and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect())
        .unwrap_or_default()
}

/// The member directories of the workspace, relative to `root`.
pub fn member_dirs(root: &Path, ws: &toml::Table) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for pattern in strings(ws.get("members")) {
        for hit in glob_dirs(root, &pattern) {
            if hit.join("Cargo.toml").is_file() {
                let r = rel(root, &hit);
                if !out.contains(&r) {
                    out.push(r);
                }
            }
        }
    }
    let excluded: HashSet<String> = strings(ws.get("exclude"))
        .iter()
        .map(|e| normpath(Path::new(e)).to_string_lossy().into_owned())
        .collect();
    out.into_iter().filter(|m| !excluded.contains(m)).collect()
}

fn dependencies(
    manifest: &toml::Table,
    crate_dir: &Path,
    root: &Path,
    ws_deps: &toml::Table,
) -> Vec<Dep> {
    let mut out = Vec::new();

    let mut add = |table: Option<&toml::Value>, kind: Option<&str>| {
        let Some(table) = table.and_then(|t| t.as_table()) else { return };
        for (key, spec) in table {
            let mut spec: toml::Table = match spec {
                toml::Value::String(v) => {
                    let mut t = toml::Table::new();
                    t.insert("version".into(), toml::Value::String(v.clone()));
                    t
                }
                toml::Value::Table(t) => t.clone(),
                _ => continue,
            };
            let optional = spec.get("optional").and_then(|v| v.as_bool()).unwrap_or(false);
            let mut features = strings(spec.get("features"));
            let mut defaults = spec.get("default-features").and_then(|v| v.as_bool()).unwrap_or(true);
            let mut base = crate_dir.to_path_buf();
            if spec.get("workspace").and_then(|v| v.as_bool()).unwrap_or(false) {
                let inherited: toml::Table = match ws_deps.get(key) {
                    Some(toml::Value::String(v)) => {
                        let mut t = toml::Table::new();
                        t.insert("version".into(), toml::Value::String(v.clone()));
                        t
                    }
                    Some(toml::Value::Table(t)) => t.clone(),
                    _ => toml::Table::new(),
                };
                let mut merged_features = strings(inherited.get("features"));
                merged_features.extend(features);
                features = merged_features;
                defaults = inherited.get("default-features").and_then(|v| v.as_bool()).unwrap_or(true) && defaults;
                let mut merged = inherited;
                for (k, v) in &spec {
                    if k != "workspace" {
                        merged.insert(k.clone(), v.clone());
                    }
                }
                spec = merged;
                base = root.to_path_buf();
            }
            let package = spec.get("package").and_then(|v| v.as_str());
            let path = spec.get("path").and_then(|v| v.as_str());
            out.push(Dep {
                name: package.unwrap_or(key).to_owned(),
                kind: kind.map(str::to_owned),
                optional,
                features,
                uses_default_features: defaults,
                path: path.map(|p| normpath(&base.join(p))),
            });
        }
    };

    for (section, kind) in [("dependencies", None), ("dev-dependencies", Some("dev")), ("build-dependencies", Some("build"))] {
        add(manifest.get(section), kind);
        if let Some(targets) = manifest.get("target").and_then(|t| t.as_table()) {
            for tables in targets.values() {
                add(tables.get(section), kind);
            }
        }
    }
    out
}

fn tables(v: Option<&toml::Value>) -> Vec<toml::Table> {
    v.and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|t| t.as_table().cloned()).collect())
        .unwrap_or_default()
}

/// Cargo's targets: declared ones, then auto-discovered ones.
fn targets(manifest: &toml::Table, crate_dir: &Path, name: &str) -> Vec<Target> {
    let pkg = manifest.get("package").and_then(|p| p.as_table());
    let auto = |key: &str| pkg.and_then(|p| p.get(key)).and_then(|v| v.as_bool()).unwrap_or(true);
    let mut out = Vec::new();

    let lib = manifest.get("lib").and_then(|l| l.as_table()).cloned().unwrap_or_default();
    let lib_path = crate_dir.join(lib.get("path").and_then(|v| v.as_str()).unwrap_or("src/lib.rs"));
    if lib_path.is_file() {
        let mut kinds = strings(lib.get("crate-type"));
        if kinds.is_empty() {
            kinds = if lib.get("proc-macro").and_then(|v| v.as_bool()).unwrap_or(false) {
                vec!["proc-macro".to_owned()]
            } else {
                vec!["lib".to_owned()]
            };
        }
        out.push(Target {
            name: Some(lib.get("name").and_then(|v| v.as_str()).map(str::to_owned).unwrap_or_else(|| name.replace('-', "_"))),
            kind: kinds,
        });
    }

    let discovered = |sub: &str, kind: &str, enabled: bool, declared: &[toml::Table], out: &mut Vec<Target>| {
        let names: HashSet<String> = declared.iter().filter_map(|t| t.get("name").and_then(|v| v.as_str()).map(str::to_owned)).collect();
        let paths: HashSet<String> = declared
            .iter()
            .filter_map(|t| t.get("path").and_then(|v| v.as_str()))
            .map(|p| normpath(Path::new(p)).to_string_lossy().into_owned())
            .collect();
        for t in declared {
            out.push(Target { name: t.get("name").and_then(|v| v.as_str()).map(str::to_owned), kind: vec![kind.to_owned()] });
        }
        if !enabled {
            return;
        }
        let d = crate_dir.join(sub);
        let Ok(rd) = fs::read_dir(&d) else { return };
        let mut entries: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        entries.sort();
        for entry in entries {
            let full = d.join(&entry);
            let (target, rel_path) = if entry.ends_with(".rs") && full.is_file() {
                (entry[..entry.len() - 3].to_owned(), format!("{sub}/{entry}"))
            } else if full.join("main.rs").is_file() {
                (entry.clone(), format!("{sub}/{entry}/main.rs"))
            } else {
                continue;
            };
            if !names.contains(&target) && !paths.contains(&rel_path) {
                out.push(Target { name: Some(target), kind: vec![kind.to_owned()] });
            }
        }
    };

    let bins = tables(manifest.get("bin"));
    if crate_dir.join("src/main.rs").is_file() && auto("autobins") {
        let declared_main = bins.iter().any(|b| {
            let p = b.get("path").and_then(|v| v.as_str()).unwrap_or("");
            normpath(Path::new(p)).to_string_lossy() == "src/main.rs" || b.get("name").and_then(|v| v.as_str()) == Some(name)
        });
        if !declared_main {
            out.push(Target { name: Some(name.to_owned()), kind: vec!["bin".to_owned()] });
        }
    }
    discovered("src/bin", "bin", auto("autobins"), &bins, &mut out);
    discovered("tests", "test", auto("autotests"), &tables(manifest.get("test")), &mut out);
    discovered("examples", "example", auto("autoexamples"), &tables(manifest.get("example")), &mut out);
    discovered("benches", "bench", auto("autobenches"), &tables(manifest.get("bench")), &mut out);
    out
}

/// Every workspace member, in discovery order.
pub fn packages(root: &Path) -> Result<Vec<Pkg>> {
    let top = load(&root.join("Cargo.toml"))?;
    let ws = top.get("workspace").and_then(|w| w.as_table()).cloned().unwrap_or_default();
    let ws_deps = ws.get("dependencies").and_then(|d| d.as_table()).cloned().unwrap_or_default();
    let mut out: Vec<Pkg> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut queue: std::collections::VecDeque<String> = member_dirs(root, &ws).into();
    while let Some(dir) = queue.pop_front() {
        if !seen.insert(dir.clone()) {
            continue;
        }
        let crate_dir = root.join(&dir);
        let manifest = load(&crate_dir.join("Cargo.toml"))?;
        let Some(pkg) = manifest.get("package").and_then(|p| p.as_table()) else { continue };
        let name = pkg.get("name").and_then(|n| n.as_str()).ok_or_else(|| anyhow!("{dir}/Cargo.toml: package has no name"))?.to_owned();
        let deps = dependencies(&manifest, &crate_dir, root, &ws_deps);
        let features = manifest
            .get("features")
            .and_then(|f| f.as_table())
            .map(|f| f.iter().map(|(k, v)| (k.clone(), strings(Some(v)))).collect())
            .unwrap_or_default();
        let meta_h2 = pkg.get("metadata").and_then(|m| m.as_table()).and_then(|m| m.get("h2")).and_then(|h| h.as_table()).cloned();
        let description = pkg.get("description").and_then(|d| d.as_str()).map(str::to_owned);
        // A path dependency inside the workspace root is a member too
        // (`crates/runtime/runtime/test-probe` is matched by no glob).
        for d in &deps {
            if let Some(p) = &d.path
                && p.join("Cargo.toml").is_file()
            {
                let dep_rel = rel(root, p);
                if !dep_rel.starts_with("..") && !Path::new(&dep_rel).is_absolute() {
                    queue.push_back(dep_rel);
                }
            }
        }
        let new = Pkg {
            name: name.clone(),
            dir: dir.clone(),
            manifest_path: crate_dir.join("Cargo.toml"),
            description,
            features,
            dependencies: deps,
            targets: targets(&manifest, &crate_dir, &name),
            meta_h2,
        };
        match out.iter().position(|p| p.name == name) {
            Some(i) => out[i] = new,
            None => out.push(new),
        }
    }
    Ok(out)
}

/// scripts/crate-domains.toml: the domains in the file's order, lowest
/// first, and the exceptions.
pub fn rules(root: &Path) -> Result<Rules> {
    let path = root.join(RULES);
    let table = load(&path)?;
    let text = fs::read_to_string(&path)?;
    let header = regex::Regex::new(r"(?m)^\[([A-Za-z0-9_-]+)\][ \t]*(?:#.*)?$").unwrap();
    let mut domains = Vec::new();
    for c in header.captures_iter(&text) {
        let name = &c[1];
        let Some(t) = table.get(name).and_then(|t| t.as_table()) else { continue };
        domains.push((
            name.to_owned(),
            Domain { uses: strings(t.get("uses")), crates: strings(t.get("crates")), guest_free: strings(t.get("guest_free")) },
        ));
    }
    let exceptions = tables(table.get("exception"))
        .into_iter()
        .map(|e| {
            let get = |k: &str| e.get(k).and_then(|v| v.as_str()).unwrap_or("").to_owned();
            Exception { from: get("from"), to: get("to"), until: get("until") }
        })
        .collect();
    Ok(Rules { domains, exceptions })
}

/// `(domain, placed)`. `placed` is false while the crate sits outside a
/// domain directory; the domain is then the planned one, or `None`. A domain
/// directory holds crates and is not one (`crates/runtime/runtime` is a
/// crate until the move, and a domain after it).
pub fn domain_of(pkg: &Pkg, rules: &Rules, planned: &HashMap<String, String>, root: &Path) -> (Option<String>, bool) {
    let parts: Vec<&str> = pkg.dir.split('/').collect();
    if parts.len() >= 3
        && parts[0] == "crates"
        && rules.domain(parts[1]).is_some()
        && !root.join("crates").join(parts[1]).join("Cargo.toml").is_file()
    {
        return (Some(parts[1].to_owned()), true);
    }
    (planned.get(&pkg.name).cloned(), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normpath_matches_python() {
        let n = |s: &str| normpath(Path::new(s)).to_string_lossy().into_owned();
        assert_eq!(n("a/./b/../c"), "a/c");
        assert_eq!(n("../a"), "../a");
        assert_eq!(n("a/../../b"), "../b");
        assert_eq!(n(""), ".");
        assert_eq!(n("/a/../.."), "/");
    }

    #[test]
    fn wildcards_match_one_segment() {
        assert!(wildcard("*", "abc"));
        assert!(wildcard("h?-*", "h1-map"));
        assert!(!wildcard("a*b", "ac"));
    }

    #[test]
    fn rules_keep_the_files_domain_order() {
        let dir = std::env::temp_dir().join(format!("xtask-rules-{}", std::process::id()));
        fs::create_dir_all(dir.join("scripts")).unwrap();
        fs::write(
            dir.join(RULES),
            "[zeta]\nuses = []\ncrates = [\"a\"]\n\n[alpha]\nuses = [\"zeta\"]\ncrates = [\"b\", \"c\"]\nguest_free = [\"c\"]\n\n[[exception]]\nfrom = \"b\"\nto = \"a\"\nuntil = \"later\"\n",
        )
        .unwrap();
        let r = rules(&dir).unwrap();
        let names: Vec<&str> = r.domains.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["zeta", "alpha"]);
        assert_eq!(r.planned().get("c").map(String::as_str), Some("alpha"));
        assert_eq!(r.domain("alpha").unwrap().guest_free, ["c"]);
        assert_eq!(r.exceptions.len(), 1);
        assert_eq!(r.exceptions[0].until, "later");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_crate_in_a_domain_directory_is_placed() {
        let rules = Rules {
            domains: vec![("formats".into(), Domain::default())],
            exceptions: Vec::new(),
        };
        let planned: HashMap<String, String> = [("flat".to_owned(), "formats".to_owned())].into();
        let pkg = |name: &str, dir: &str| Pkg {
            name: name.into(),
            dir: dir.into(),
            manifest_path: PathBuf::new(),
            description: None,
            features: BTreeMap::new(),
            dependencies: Vec::new(),
            targets: Vec::new(),
            meta_h2: None,
        };
        let root = Path::new("/nonexistent-root");
        assert_eq!(domain_of(&pkg("tags", "crates/formats/tags"), &rules, &planned, root), (Some("formats".into()), true));
        assert_eq!(domain_of(&pkg("flat", "crates/flat"), &rules, &planned, root), (Some("formats".into()), false));
        assert_eq!(domain_of(&pkg("lost", "crates/lost"), &rules, &planned, root), (None, false));
    }
}
