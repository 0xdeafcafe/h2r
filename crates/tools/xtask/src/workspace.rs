//! The workspace's packages from `cargo metadata --no-deps`, and which of
//! them a set of changed files can affect (docs/dev/build-speed.md, "Test
//! only what changed").

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

/// Files whose change can change every package's build or test run.
const GLOBAL_FILES: &[&str] =
    &["Cargo.toml", "Cargo.lock", "rust-toolchain", "rust-toolchain.toml", ".config/nextest.toml"];
/// Directories of the same kind.
const GLOBAL_DIRS: &[&str] = &[".cargo/"];

/// Whether a change to `path` (relative to the root) affects every package.
pub fn is_global(path: &str) -> bool {
    GLOBAL_FILES.contains(&path) || GLOBAL_DIRS.iter().any(|d| path.starts_with(d))
}

#[derive(Debug, Clone, Default)]
pub struct Package {
    /// The package's directory relative to the workspace root, `/`-separated.
    pub dir: String,
    /// Workspace packages it builds against (normal and build dependencies).
    pub deps: BTreeSet<String>,
    /// Workspace packages only its tests, benches and examples build against.
    pub dev_deps: BTreeSet<String>,
    /// Whether it has a library target with doctests.
    pub doctests: bool,
    /// Its library target's crate name (`live_server` for `live-server`).
    pub lib_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Workspace {
    pub root: PathBuf,
    target: PathBuf,
    pub packages: BTreeMap<String, Package>,
    /// Workspace-relative directory to package, for dependency and file lookup.
    dirs: HashMap<PathBuf, String>,
}

/// Which packages a change affects, and why.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Affected {
    /// The packages to test.
    pub test: BTreeSet<String>,
    /// Each package a changed file belongs to or is named by: (file, the
    /// file is built only for the package's tests).
    pub why: BTreeMap<String, Vec<(String, bool)>>,
    /// Changed files that belong to no package and that no package names.
    pub unmapped: Vec<String>,
    /// A workspace-wide input changed, so every package is in `test`.
    pub global: Option<String>,
}

/// Files outside a package that its sources name: path (relative to the
/// root, a file or a directory) -> {package: named only from its tests}.
pub type OutsideInputs = BTreeMap<String, BTreeMap<String, bool>>;

/// Tests can exercise a second executable without linking its crate. Treat
/// those packages as dev dependencies, including what the executables link.
/// A binary in the test's own package (CARGO_BIN_EXE_h2, level-view,
/// h2-tools and h2-lab) already contributes its sources to that package.
pub fn runtime_programs(package: &str) -> &'static [&'static str] {
    match package {
        // h2 forwards commands to the executables beside it (cli/src/tools.rs).
        "cli" => &["h2-tools", "h2-lab"],
        _ => &[],
    }
}

/// Checkout reads made by tests through helpers, generated path lists or
/// directory walks. A test-only reader doesn't invalidate its consumers.
/// Literal includes, manifest paths and build scripts are scanned below.
const TEST_READS: &[(&str, &[&str])] = &[
    // zword/scan.rs walks these via cli_common::repo_root (H2_REPO_ROOT).
    ("cli", &["crates", "docs"]),
    ("sim-tags", &["crates/engine"]), // tests/raw_tag_sites.rs
    ("hooks", &["crates/hooking"]), // switches/table/tests.rs
    // raw_offsets.rs probes these sibling paths and skips absent directories.
    ("guest-layout", &[
        "crates/hooking/agent/src", "crates/hooking/live-telemetry/src",
        "crates/hooking/bots/src", "crates/hooking/native-render/src", "crates/hooking/sim/src",
    ]),
    // frame_world_ratchet.rs reads the sources by name.
    ("render-bridge", &[
        "crates/engine/scene-extract/src", "crates/engine/native-render/src", "crates/extensions/game/src",
        "crates/extensions/game-core/src", "crates/extensions/game-vr/src", "crates/games/h1-runtime/src",
        "crates/extensions/game-superbounce/src", "crates/extensions/game-rules/src",
        "crates/extensions/game-forge/src", "crates/extensions/game-theater/src", "crates/extensions/game-render/src",
    ]),
    // UI links (ours.flow) cite lines in other crates. Studio also opens
    // the checkout's content and checks that device builds can find it.
    ("studio", &[
        "crates/extensions/game-core/src", "crates/extensions/game-forge/src", "crates/extensions/game-theater/src",
        "content", "scripts/device.sh", "scripts/buck/go.mod",
    ]),
    ("level-packs", &["content/lighting"]), // lightmap_recipe::BUILT_IN
    ("sky-light", &["content/sky/tags"]), // formatted paths in tests/converted.rs
    ("h3-import", &["content"]), // repo_root().join("content")
    ("h1-campaign", &["crates/formats/tags/src/schema/layouts.txt"]),
    // tests/deploy.rs starts portal_test.sh, which runs the other scripts.
    ("uwp-host", &["ship/platform/xbox/deploy.sh", "ship/platform/xbox/portal.sh", "ship/platform/xbox/xbox.sh"]),
];

// Skip Cargo's remaining fields (features, registry data, metadata, etc.)
// while parsing, instead of building a JSON tree for the whole workspace.
#[derive(Deserialize)]
struct Metadata {
    workspace_root: PathBuf,
    target_directory: Option<PathBuf>,
    packages: Vec<MetadataPackage>,
}

#[derive(Deserialize)]
struct MetadataPackage {
    name: String,
    manifest_path: PathBuf,
    #[serde(default)]
    targets: Vec<MetadataTarget>,
    #[serde(default)]
    dependencies: Vec<MetadataDependency>,
}

#[derive(Deserialize)]
struct MetadataTarget {
    #[serde(default)]
    kind: Vec<String>,
    name: Option<String>,
    doctest: Option<bool>,
}

#[derive(Deserialize)]
struct MetadataDependency {
    path: Option<PathBuf>,
    kind: Option<String>,
}

impl Workspace {
    /// Reads `cargo metadata --no-deps --format-version 1` output.
    pub fn from_metadata(json: &str) -> Result<Self> {
        let meta: Metadata = serde_json::from_str(json).context("reading cargo metadata")?;
        let root = meta.workspace_root;
        let target = meta.target_directory.unwrap_or_else(|| root.join("target"));
        let mut dirs = HashMap::with_capacity(meta.packages.len());
        let mut packages = BTreeMap::new();
        for p in &meta.packages {
            let parent = p.manifest_path.parent().context("manifest has no parent")?;
            let dir = parent.strip_prefix(&root).with_context(|| {
                format!("{} is outside the workspace root {}", parent.display(), root.display())
            })?;
            dirs.insert(dir.to_owned(), p.name.clone());
            let mut pkg = Package {
                dir: dir.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"),
                ..Package::default()
            };
            for t in &p.targets {
                if t.kind.iter().any(|k| matches!(k.as_str(), "lib" | "rlib" | "dylib" | "proc-macro")) {
                    pkg.lib_name = t.name.as_deref().map(|n| n.replace('-', "_"));
                    pkg.doctests = t.doctest.unwrap_or(true);
                }
            }
            packages.insert(p.name.clone(), pkg);
        }
        for p in meta.packages {
            let pkg = packages.get_mut(&p.name).expect("listed above");
            for dep in p.dependencies {
                let Some(path) = dep.path else { continue };
                let Ok(dir) = path.strip_prefix(&root) else { continue };
                let Some(target) = dirs.get(dir) else { continue };
                if *target == p.name {
                    continue;
                }
                if dep.kind.as_deref() == Some("dev") {
                    pkg.dev_deps.insert(target.clone());
                } else {
                    pkg.deps.insert(target.clone());
                }
            }
        }
        for (name, pkg) in &mut packages {
            for &program in runtime_programs(name) {
                if dirs.values().any(|owner| owner == program) {
                    pkg.dev_deps.insert(program.to_owned());
                }
            }
        }
        Ok(Workspace { root, target, packages, dirs })
    }

    /// Where cargo builds this workspace (the metadata's `target_directory`,
    /// which follows `CARGO_TARGET_DIR`).
    pub fn target_directory(&self) -> PathBuf {
        self.target.clone()
    }

    /// The package whose directory holds `path` (relative to the root).
    pub fn package_of(&self, path: &str) -> Option<&str> {
        // Walk from the file up so a nested package claims its own files.
        Path::new(path).ancestors().find_map(|dir| self.dirs.get(dir).map(String::as_str))
    }

    /// Whether `path`, inside `package`, is built only for its tests.
    pub fn test_only(&self, package: &str, path: &str) -> bool {
        let dir = &self.packages[package].dir;
        let inner = path.strip_prefix(dir.as_str()).unwrap_or(path).trim_start_matches('/');
        matches!(inner.split('/').next(), Some("tests" | "benches" | "examples"))
    }

    /// `seeds`, every package that builds against one of them in turn, and
    /// the packages whose tests alone build against one of those.
    pub fn dependents(&self, seeds: &BTreeSet<String>) -> BTreeSet<String> {
        let mut rev: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (name, p) in &self.packages {
            for d in &p.deps {
                rev.entry(d.as_str()).or_default().push(name);
            }
        }
        let mut seen = BTreeSet::new();
        let mut stack: Vec<&str> = seeds.iter().map(String::as_str).collect();
        while let Some(c) = stack.pop() {
            if seen.insert(c.to_owned()) {
                stack.extend(rev.get(c).into_iter().flatten().copied());
            }
        }
        let tests: Vec<String> = self
            .packages
            .iter()
            .filter(|(_, p)| p.dev_deps.iter().any(|d| seen.contains(d)))
            .map(|(n, _)| n.clone())
            .collect();
        seen.extend(tests);
        seen
    }

    /// `package`, what its tests build against, and all those build
    /// against in turn: what a test run of `package` compiles of ours.
    pub fn closure(&self, package: &str) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![package.to_owned()];
        stack.extend(self.packages[package].dev_deps.iter().cloned());
        while let Some(c) = stack.pop() {
            if seen.insert(c.clone()) {
                stack.extend(self.packages[&c].deps.iter().cloned());
            }
        }
        seen
    }

    /// Union of the test closures, including the selected packages themselves.
    pub fn test_members(&self, packages: &BTreeSet<String>) -> BTreeSet<String> {
        packages.iter().flat_map(|p| self.closure(p)).collect()
    }

    /// The packages a change to `files` can affect. `outside` is
    /// [`Workspace::outside_inputs`].
    pub fn affected(&self, files: &[String], outside: &OutsideInputs) -> Affected {
        let mut out = Affected::default();
        for f in files {
            if is_global(f) {
                out.global.get_or_insert_with(|| f.clone());
                continue;
            }
            let owner = self.package_of(f);
            if let Some(owner) = owner {
                out.why.entry(owner.to_owned()).or_default().push((f.clone(), self.test_only(owner, f)));
            }
            let mut readers: BTreeMap<&str, bool> = BTreeMap::new();
            for (target, pkgs) in outside {
                if f == target || f.starts_with(&format!("{target}/")) {
                    for (p, tests) in pkgs {
                        let r = readers.entry(p.as_str()).or_insert(true);
                        *r = *r && *tests;
                    }
                }
            }
            for (p, tests) in &readers {
                out.why.entry((*p).to_owned()).or_default().push((f.clone(), *tests));
            }
            if owner.is_none() && readers.is_empty() {
                out.unmapped.push(f.clone());
            }
        }
        if out.global.is_some() {
            out.test = self.packages.keys().cloned().collect();
            return out;
        }
        let built: BTreeSet<String> =
            out.why.iter().filter(|(_, fs)| !fs.iter().all(|(_, t)| *t)).map(|(p, _)| p.clone()).collect();
        out.test = self.dependents(&built);
        out.test.extend(out.why.keys().cloned());
        out
    }

    /// Files outside a package named by its code. Includes resolve from
    /// the source file, build scripts and manifest joins from the package.
    pub fn outside_inputs<'a>(&self, grep_lines: impl IntoIterator<Item = &'a str>) -> OutsideInputs {
        let mut found = OutsideInputs::new();
        for &(name, paths) in TEST_READS {
            if self.packages.contains_key(name) {
                for &path in paths {
                    found.entry(path.to_owned()).or_default().insert(name.to_owned(), true);
                }
            }
        }
        // boot's registration/prune_check.rs walks crates only if it finds
        // the retail image. Keep unrelated source edits out of disc-free CI.
        if self.packages.contains_key("boot")
            && (std::env::var_os("H2_XBE").is_some() || self.root.join("disc/default.xbe").is_file())
        {
            found.entry("crates".into()).or_default().insert("boot".into(), true);
        }
        for line in grep_lines {
            let mut parts = line.splitn(3, ':');
            let (Some(source), Some(_), Some(text)) = (parts.next(), parts.next(), parts.next()) else { continue };
            let Some(owner) = self.package_of(source) else { continue };
            let owner_dir = &self.packages[owner].dir;
            let source_dir = source.rsplit_once('/').map_or("", |(d, _)| d);
            let mut named: Vec<(String, String)> = Vec::new();
            for opener in ["include!(", "include_str!(", "include_bytes!("] {
                for s in quoted_after(text, opener, true) {
                    named.push((source_dir.to_owned(), s));
                }
            }
            for s in quoted_after(text, "#[path", true) {
                named.push((source_dir.to_owned(), s));
            }
            for s in quoted_after(text, "CARGO_MANIFEST_DIR", false) {
                if s.starts_with("../") || s.starts_with("/../") {
                    named.push((owner_dir.clone(), s.trim_start_matches('/').to_owned()));
                }
            }
            // build.rs often enumerates whole input directories and emits
            // rerun-if-changed in a loop. Record the literals as well as
            // direct directives, even for paths absent in this checkout.
            if source_dir == owner_dir && source.ends_with("/build.rs") {
                for literal in text.split('"').skip(1).step_by(2) {
                    let path = literal.split_once("rerun-if-changed=").map_or(literal, |(_, path)| path);
                    if path.starts_with("../") {
                        // recomp hashes only the lock closure of its inputs.
                        // workspace/build.rs, by contrast, hashes all the bytes.
                        if owner == "recomp" && path == "../../../Cargo.lock" {
                            continue;
                        }
                        named.push((owner_dir.clone(), path.to_owned()));
                    }
                }
            }
            // A wrapped include or concat can put its argument on the
            // next line. A separate .join is relative to the manifest.
            let trimmed = text.trim_start();
            if trimmed.starts_with('"') || trimmed.starts_with(".join(") {
                for literal in trimmed.split('"').skip(1).step_by(2) {
                    let path = literal.trim_start_matches('/');
                    if path.starts_with("../") {
                        if !literal.starts_with('/') && trimmed.starts_with('"') {
                            named.push((source_dir.to_owned(), path.to_owned()));
                        }
                        named.push((owner_dir.clone(), path.to_owned()));
                    }
                }
            }
            for (base, path) in named {
                if !path.contains("..") {
                    continue;
                }
                let Some(target) = normalize(&format!("{base}/{path}")) else { continue };
                // Not the package's own files, and not a directory above it
                // (code that only finds the checkout's root).
                if self.package_of(&target) == Some(owner) {
                    continue;
                }
                if target.is_empty() || format!("{owner_dir}/").starts_with(&format!("{target}/")) {
                    continue;
                }
                let tests = self.test_only(owner, source);
                let r = found.entry(target).or_default().entry(owner.to_owned()).or_insert(true);
                *r = *r && tests;
            }
        }
        found
    }
}

/// The double-quoted strings that follow each `opener` in `text`. With
/// `first_only`, only the first string after each opener (the argument of
/// `include_str!(...)`); otherwise every string up to the next `;`.
fn quoted_after(text: &str, opener: &str, first_only: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(opener) {
        rest = &rest[at + opener.len()..];
        if !first_only {
            // `env!("CARGO_MANIFEST_DIR")`: the opener's own closing quote.
            rest = rest.strip_prefix('"').unwrap_or(rest);
        }
        let end = rest.find(';').unwrap_or(rest.len());
        let mut seg = &rest[..end];
        while let Some(q) = seg.find('"') {
            let body = &seg[q + 1..];
            let mut s = String::new();
            let mut chars = body.char_indices();
            let mut close = None;
            while let Some((i, c)) = chars.next() {
                match c {
                    '\\' => {
                        if let Some((_, n)) = chars.next() {
                            s.push(n);
                        }
                    }
                    '"' => {
                        close = Some(i);
                        break;
                    }
                    c => s.push(c),
                }
            }
            let Some(close) = close else { break };
            out.push(s);
            if first_only {
                break;
            }
            seg = &body[close + 1..];
        }
    }
    out
}

/// `a/b/../c` -> `a/c`; None when the path climbs above the root.
pub fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for c in path.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            c => parts.push(c),
        }
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn dep(root: &str, dir: &str, kind: Option<&str>) -> Value {
        json!({ "name": dir, "path": format!("{root}/{dir}"), "kind": kind })
    }

    /// formats/a <- runtime/b <- apps/c; tools/d dev-depends on b; apps/e
    /// depends on d; runtime/b/probe is nested in b's directory.
    fn sample() -> Workspace {
        let root = "/w";
        let pkg = |name: &str, dir: &str, deps: Vec<Value>| {
            json!({
                "name": name,
                "manifest_path": format!("{root}/{dir}/Cargo.toml"),
                "dependencies": deps,
                "targets": [{ "kind": ["lib"], "name": name, "doctest": true }],
            })
        };
        let meta = json!({
            "workspace_root": root,
            "target_directory": "/w/target",
            "packages": [
                pkg("a", "crates/formats/a", vec![]),
                pkg("b", "crates/runtime/b", vec![dep(root, "crates/formats/a", None)]),
                pkg("probe", "crates/runtime/b/probe", vec![]),
                pkg("c", "crates/apps/c", vec![dep(root, "crates/runtime/b", Some("build"))]),
                pkg("d", "crates/tools/d", vec![dep(root, "crates/runtime/b", Some("dev"))]),
                pkg("e", "crates/apps/e", vec![dep(root, "crates/tools/d", None)]),
            ],
        });
        Workspace::from_metadata(&meta.to_string()).unwrap()
    }

    fn files(f: &[&str]) -> Vec<String> {
        f.iter().map(|s| s.to_string()).collect()
    }

    fn set(s: &[&str]) -> BTreeSet<String> {
        s.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn reads_the_metadata() {
        let ws = sample();
        assert_eq!(ws.packages["b"].dir, "crates/runtime/b");
        assert_eq!(ws.packages["b"].deps, set(&["a"]));
        assert_eq!(ws.packages["c"].deps, set(&["b"]));
        assert_eq!(ws.packages["d"].dev_deps, set(&["b"]));
        assert_eq!(ws.packages["a"].lib_name.as_deref(), Some("a"));
        assert_eq!(ws.target, PathBuf::from("/w/target"));
    }

    #[test]
    fn resolves_only_workspace_paths_and_keeps_library_settings() {
        let meta = json!({
            "workspace_root": "/w",
            "packages": [
                {
                    "name": "app", "manifest_path": "/w/Cargo.toml",
                    "metadata": {"unrelated": [{"path": "/w/other"}]},
                    "dependencies": [
                        {"name": "util", "rename": "alias", "path": "/w/util", "kind": null},
                        {"name": "app", "path": "/w"},
                        {"name": "other", "path": "/outside/other"},
                        {"name": "other", "path": "/w/nonmember"},
                        {"name": "other", "source": "registry"}
                    ],
                    "targets": [
                        {"kind": ["rlib", "cdylib"], "name": "my-lib", "doctest": false},
                        {"kind": ["bin"], "name": "app"}
                    ]
                },
                {
                    "name": "util", "manifest_path": "/w/util/Cargo.toml",
                    "targets": [{"kind": ["proc-macro"], "name": "helper"}]
                },
                {"name": "other", "manifest_path": "/w/other/Cargo.toml"}
            ]
        });
        let ws = Workspace::from_metadata(&meta.to_string()).unwrap();
        assert_eq!(ws.target, PathBuf::from("/w/target"));
        assert_eq!(ws.package_of("src/main.rs"), Some("app"));
        assert_eq!(ws.package_of("util/src/lib.rs"), Some("util"));
        assert_eq!(ws.packages["app"].deps, set(&["util"]));
        assert_eq!(ws.packages["app"].lib_name.as_deref(), Some("my_lib"));
        assert!(!ws.packages["app"].doctests);
        assert!(ws.packages["util"].doctests);
    }

    #[test]
    fn rejects_manifests_outside_the_workspace() {
        let meta = json!({
            "workspace_root": "/w",
            "packages": [{"name": "other", "manifest_path": "/w2/other/Cargo.toml"}]
        });
        let err = Workspace::from_metadata(&meta.to_string()).unwrap_err();
        assert!(err.to_string().contains("outside the workspace root"));
    }

    #[test]
    fn maps_paths_to_packages_nested_first() {
        let ws = sample();
        assert_eq!(ws.package_of("crates/runtime/b/src/lib.rs"), Some("b"));
        assert_eq!(ws.package_of("crates/runtime/b/probe/src/lib.rs"), Some("probe"));
        assert_eq!(ws.package_of("crates/runtime/bb/src/lib.rs"), None);
        assert_eq!(ws.package_of("docs/x.md"), None);
        assert!(ws.test_only("b", "crates/runtime/b/tests/it.rs"));
        assert!(!ws.test_only("b", "crates/runtime/b/src/tests.rs"));
    }

    #[test]
    fn a_source_change_takes_every_reverse_dependency() {
        let ws = sample();
        let got = ws.affected(&files(&["crates/formats/a/src/lib.rs"]), &OutsideInputs::new());
        // d only dev-depends on b, so e (which depends on d) is not affected.
        assert_eq!(got.test, set(&["a", "b", "c", "d"]));
        assert!(got.unmapped.is_empty());
        assert_eq!(got.global, None);
    }

    #[test]
    fn a_test_change_takes_its_package_alone() {
        let ws = sample();
        let got = ws.affected(&files(&["crates/runtime/b/tests/it.rs"]), &OutsideInputs::new());
        assert_eq!(got.test, set(&["b"]));
        assert_eq!(got.why["b"], vec![("crates/runtime/b/tests/it.rs".to_string(), true)]);
    }

    #[test]
    fn a_root_file_change_takes_everything() {
        let ws = sample();
        for f in ["Cargo.lock", "Cargo.toml", ".cargo/config.toml", ".config/nextest.toml", "rust-toolchain.toml"] {
            let got = ws.affected(&files(&["docs/x.md", f]), &OutsideInputs::new());
            assert_eq!(got.test.len(), 6, "{f}");
            assert_eq!(got.global.as_deref(), Some(f));
        }
        assert!(!is_global("crates/formats/a/Cargo.toml"));
        assert!(!is_global(".config/other.toml"));
    }

    #[test]
    fn unmapped_files_are_reported() {
        let ws = sample();
        let got = ws.affected(&files(&["docs/x.md", "web/src/a.ts"]), &OutsideInputs::new());
        assert!(got.test.is_empty());
        assert_eq!(got.unmapped, files(&["docs/x.md", "web/src/a.ts"]));
    }

    #[test]
    fn files_named_from_outside_count_for_their_readers() {
        let ws = sample();
        let grep = [
            r#"crates/apps/c/src/lib.rs:3:const X: &str = include_str!("../../../../docs/x.md");"#,
            r#"crates/formats/a/tests/it.rs:9:#[path = "../../../runtime/b/tests/common/mod.rs"]"#,
            r#"crates/apps/e/src/lib.rs:4:let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../disc/a.iso");"#,
            r#"crates/apps/e/src/lib.rs:5:let own = include_bytes!("../assets/icon.png");"#,
            r#"crates/apps/e/src/lib.rs:6:let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");"#,
        ];
        let outside = ws.outside_inputs(grep.iter().copied());
        assert_eq!(outside["docs/x.md"], BTreeMap::from([("c".to_string(), false)]));
        assert_eq!(outside["crates/runtime/b/tests/common/mod.rs"], BTreeMap::from([("a".to_string(), true)]));
        assert_eq!(outside["disc/a.iso"], BTreeMap::from([("e".to_string(), false)]));
        // Its own files and the checkout root are not outside inputs.
        assert_eq!(outside.len(), 3, "{outside:?}");

        let got = ws.affected(&files(&["docs/x.md"]), &outside);
        assert_eq!(got.test, set(&["c"]));
        assert!(got.unmapped.is_empty());
        // Named only from a's tests: a is tested, its dependents are not
        // (b is there because b's own test file changed).
        let got = ws.affected(&files(&["crates/runtime/b/tests/common/mod.rs"]), &outside);
        assert_eq!(got.test, set(&["a", "b"]));
    }

    #[test]
    fn a_forwarded_program_and_its_library_reach_the_driving_test() {
        let root = "/w";
        let ws = Workspace::from_metadata(&json!({
            "workspace_root": root,
            "packages": [
                {"name": "cli", "manifest_path": "/w/front/Cargo.toml"},
                {"name": "h2-tools", "manifest_path": "/w/tools/Cargo.toml", "dependencies": [dep(root, "lib", None)]},
                {"name": "lib", "manifest_path": "/w/lib/Cargo.toml"},
                {"name": "other", "manifest_path": "/w/other/Cargo.toml", "dependencies": [dep(root, "front", None)]}
            ]
        }).to_string()).unwrap();
        assert_eq!(ws.closure("cli"), set(&["cli", "h2-tools", "lib"]));
        assert_eq!(ws.closure("other"), set(&["cli", "other"]));
        let changed = ws.affected(&files(&["lib/src/lib.rs"]), &ws.outside_inputs([]));
        assert_eq!(changed.test, set(&["cli", "h2-tools", "lib"]));
    }

    #[test]
    fn a_checkout_read_through_a_helper_is_a_test_input() {
        let ws = Workspace::from_metadata(&json!({
            "workspace_root": "/w",
            "packages": [
                {"name": "sky-light", "manifest_path": "/w/sky-light/Cargo.toml"},
                {"name": "consumer", "manifest_path": "/w/consumer/Cargo.toml", "dependencies": [dep("/w", "sky-light", None)]}
            ]
        }).to_string()).unwrap();
        let outside = ws.outside_inputs([]);
        let changed = ws.affected(&files(&["content/sky/tags/earth.wrld.yaml"]), &outside);
        assert!(changed.unmapped.is_empty());
        assert_eq!(changed.test, set(&["sky-light"]));
    }

    #[test]
    fn build_script_directives_and_directory_walks_reach_dependants() {
        let ws = sample();
        let outside = ws.outside_inputs([
            r#"crates/formats/a/build.rs:1:let dirs = ["../../../content/sky", "../../../content/ui"];"#,
            r#"crates/formats/a/build.rs:2:println!("cargo:rerun-if-changed=../shared/input.h");"#,
        ]);
        for file in ["content/sky/tags/new.yaml", "content/ui/screens/menu.yaml", "crates/formats/shared/input.h"] {
            let got = ws.affected(&files(&[file]), &outside);
            assert_eq!(got.test, set(&["a", "b", "c", "d"]), "{file}");
        }
    }

    #[test]
    fn wrapped_include_and_manifest_join_use_their_own_bases() {
        let ws = sample();
        let outside = ws.outside_inputs([
            r#"crates/apps/c/src/lib.rs:3:    "../../../../content/ui/sample.yaml""#,
            r#"crates/tools/d/tests/it.rs:9:    .join("../../../web/test/fixtures/pack");"#,
        ]);
        assert!(!outside["content/ui/sample.yaml"]["c"]);
        assert!(outside["web/test/fixtures/pack"]["d"]);
    }

    #[test]
    fn closure_is_what_a_test_build_compiles() {
        let ws = sample();
        assert_eq!(ws.closure("d"), set(&["a", "b", "d"]));
        assert_eq!(ws.closure("e"), set(&["d", "e"]));
        assert_eq!(ws.test_members(&set(&["d", "e"])), set(&["a", "b", "d", "e"]));
    }

    #[test]
    fn normalizes_paths() {
        assert_eq!(normalize("crates/apps/c/../../../docs/x.md").as_deref(), Some("docs/x.md"));
        assert_eq!(normalize("a/./b//c").as_deref(), Some("a/b/c"));
        assert_eq!(normalize("a/../.."), None);
    }
}
