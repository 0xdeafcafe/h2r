//! CI keys the units Cargo actually resolves for the selected test packages.
//! Unlike metadata, the unit graph distinguishes build and normal dependencies
//! even when the same crate compiles twice with different features.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

use crate::proc;
use crate::workspace::{Workspace, runtime_programs};

use super::hash;

/// Return a key fragment per package. Call again for the exact archive
/// selection before recording passes. Dropping a root can drop features.
pub fn resolved(ws: &Workspace, packages: &BTreeSet<String>) -> Result<BTreeMap<String, String>> {
    if packages.is_empty() {
        return Ok(BTreeMap::new());
    }
    let lock = read_lock(&std::fs::read_to_string(ws.root.join("Cargo.lock"))?)?;
    let graph = resolve(ws, &["test", "--no-run"], packages)?;
    let mut keys = graph.keys(&lock, packages)?;
    // The builder runs doctests with only the library packages. Their
    // features can differ from the archive when a binary enables an edge.
    if std::env::var("DOCTESTS").is_ok_and(|v| v.eq_ignore_ascii_case("true")) {
        let docs = crate::doc_packages(ws, packages);
        if !docs.is_empty() {
            let graph = resolve(ws, &["test", "--doc"], &docs)?;
            for (p, stamp) in graph.keys(&lock, &docs)? {
                keys.get_mut(&p).context("doctest outside selection")?.push_str(&format!(" docs={stamp}"));
            }
        }
    }
    // A program launched separately by a test need not be a Cargo edge.
    // Ask for its own default build, without unifying it with the tests.
    for (name, key) in &mut keys {
        for &program in runtime_programs(name) {
            let one = BTreeSet::from([program.to_owned()]);
            let binary = resolve(ws, &["build"], &one)?.keys(&lock, &one)?;
            key.push_str(&format!(" {program}={}", binary[program]));
        }
    }
    Ok(keys)
}

fn resolve(ws: &Workspace, args: &[&str], packages: &BTreeSet<String>) -> Result<Graph> {
    let mut cargo = proc::cargo(&ws.root);
    // Only the query needs the unstable switch. No compilation or build
    // scripts run here and the real build uses the pinned stable compiler.
    cargo.env("RUSTC_BOOTSTRAP", "1").args(args).args(["--locked", "--unit-graph", "-Z", "unstable-options"]);
    for package in packages {
        cargo.args(["-p", package]);
    }
    let (ok, output) = proc::output(&mut cargo)?;
    ensure!(ok, "could not resolve compiler units for {}", proc::show(&cargo));
    serde_json::from_str(&output).context("reading Cargo unit graph")
}

#[derive(Deserialize)]
struct Graph {
    version: u32,
    roots: Vec<usize>,
    units: Vec<Unit>,
}

#[derive(Deserialize)]
struct Unit {
    pkg_id: String,
    target: Target,
    mode: String,
    platform: Option<String>,
    profile: serde_json::Value,
    features: BTreeSet<String>,
    dependencies: Vec<Edge>,
}

#[derive(Deserialize)]
struct Target {
    kind: Vec<String>,
    name: String,
}

#[derive(Deserialize)]
struct Edge {
    index: usize,
    extern_crate_name: String,
}

// Cargo package ID -> full source revision and registry checksum.
// Dependence edges come from the selected build, not every optional
// dependency Cargo.lock lists for every target.
fn read_lock(text: &str) -> Result<BTreeMap<String, String>> {
    #[derive(Deserialize)]
    struct Lock {
        package: Vec<Package>,
    }
    #[derive(Deserialize)]
    struct Package {
        name: String,
        version: String,
        source: Option<String>,
        checksum: Option<String>,
    }
    let mut ids = BTreeMap::new();
    for p in toml::from_str::<Lock>(text)?.package {
        let Some(source) = p.source else { continue };
        let url = source.split('#').next().unwrap();
        let mut id = format!("{url}#");
        // Cargo elides the name if it is the last component of the URL.
        if url.split('?').next().unwrap().rsplit('/').next() != Some(p.name.as_str()) {
            id.push_str(&p.name);
            id.push('@');
        }
        id.push_str(&p.version);
        let stamp = format!("{source} {}", p.checksum.unwrap_or_default());
        // Cargo's documented unit graph also uses display IDs.
        ids.insert(format!("{} {} ({source})", p.name, p.version), stamp.clone());
        ids.insert(format!("{} {} ({url})", p.name, p.version), stamp.clone());
        ensure!(ids.insert(id.clone(), stamp).is_none(), "ambiguous Cargo.lock entry for {id}");
    }
    Ok(ids)
}

// Keep absolute checkout paths out of keys. Other units retain their
// complete registry or git package IDs.
fn local(id: &str) -> Option<(&str, &str)> {
    if let Some((package, _)) = id.split_once(" (path+file:") {
        return package.split_once(' ');
    }
    let (path, suffix) = id.strip_prefix("path+file:")?.rsplit_once('#')?;
    Some(suffix.split_once('@').unwrap_or((path.rsplit('/').next()?, suffix)))
}

impl Graph {
    fn keys(&self, lock: &BTreeMap<String, String>, packages: &BTreeSet<String>) -> Result<BTreeMap<String, String>> {
        ensure!(self.version == 1, "unsupported Cargo unit graph {}", self.version);
        let mut memo = BTreeMap::new();
        let mut roots = BTreeMap::<&str, Vec<String>>::new();
        for &index in &self.roots {
            let unit = self.units.get(index).context("invalid Cargo root index")?;
            let (name, _) = local(&unit.pkg_id).with_context(|| format!("unknown workspace root {}", unit.pkg_id))?;
            roots.entry(name).or_default().push(self.digest(index, lock, &mut memo)?);
        }
        let mut keys = BTreeMap::new();
        for name in packages {
            let stamps = roots.get_mut(name.as_str()).with_context(|| format!("no Cargo units for {name}"))?;
            stamps.sort_unstable();
            keys.insert(name.clone(), hash(&stamps.concat()));
        }
        Ok(keys)
    }

    // Hash edges as well as nodes. Swapping which of two versions a
    // dependency uses can keep the set of linked versions unchanged.
    fn digest(&self, index: usize, lock: &BTreeMap<String, String>, memo: &mut BTreeMap<usize, String>) -> Result<String> {
        if let Some(key) = memo.get(&index) {
            return Ok(key.clone());
        }
        let unit = self.units.get(index).context("invalid Cargo dependency index")?;
        let id = &unit.pkg_id;
        let package = if let Some((name, version)) = local(id) {
            format!("{name}@{version}")
        } else {
            let stamp = lock.get(id).with_context(|| format!("Cargo.lock has no source for {id}"))?;
            format!("{id} {stamp}")
        };
        let mut deps = Vec::new();
        for edge in &unit.dependencies {
            deps.push((&edge.extern_crate_name, self.digest(edge.index, lock, memo)?));
        }
        deps.sort_unstable();
        let stamp = serde_json::to_string(&(
            package, &unit.target.name, &unit.target.kind, &unit.mode, &unit.platform, &unit.profile, &unit.features, deps,
        ))?;
        let key = hash(&stamp);
        memo.insert(index, key.clone());
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const LOCK: &str = r#"
        [[package]]
        name = "used"
        version = "1.0.0"
        source = "registry+https://example/index"
        checksum = "first"

        [[package]]
        name = "other"
        version = "1.0.0"
        source = "registry+https://example/index"
        checksum = "unrelated"

        [[package]]
        name = "tool"
        version = "0.1.0"
        source = "git+https://example/tool?branch=main#rev1"
    "#;

    fn graph() -> Graph {
        let unit = |id: &str, deps: Vec<usize>| {
            let dependencies: Vec<_> = deps.iter().map(|i| json!({"index": i, "extern_crate_name": "dep"})).collect();
            json!({"pkg_id": id, "target": {"kind": ["lib"], "name": "lib"}, "features": [],
                   "profile": {"name": "test"}, "mode": "build", "dependencies": dependencies})
        };
        serde_json::from_value(json!({"version": 1, "roots": [0, 3], "units": [
            unit("path+file:///repo/crates/a#0.1.0", vec![1]),
            unit("registry+https://example/index#used@1.0.0", vec![2]),
            unit("git+https://example/tool?branch=main#0.1.0", vec![]),
            unit("path+file:///repo/crates/renamed#b@0.1.0", vec![4]),
            unit("registry+https://example/index#other@1.0.0", vec![]),
        ]})).unwrap()
    }

    fn keys(g: &Graph, lock: &str) -> BTreeMap<String, String> {
        g.keys(&read_lock(lock).unwrap(), &BTreeSet::from(["a".into(), "b".into()])).unwrap()
    }

    #[test]
    fn only_reachable_checksums_and_git_revisions_invalidate_a_pass() {
        let g = graph();
        let before = keys(&g, LOCK);
        for changed in [LOCK.replace("first", "second"), LOCK.replace("rev1", "rev2")] {
            let after = keys(&g, &changed);
            assert_ne!(before["a"], after["a"]);
            assert_eq!(before["b"], after["b"]);
        }
        assert_eq!(before["a"], keys(&g, &LOCK.replace("unrelated", "new"))["a"]);
        assert!(g.keys(&BTreeMap::new(), &BTreeSet::from(["a".into()])).is_err());
    }

    #[test]
    fn display_ids_preserve_package_ownership_and_lock_inputs() {
        let mut g = graph();
        g.units[0].pkg_id = "a 0.1.0 (path+file:///repo/crates/a)".into();
        g.units[1].pkg_id = "used 1.0.0 (registry+https://example/index)".into();
        assert_ne!(keys(&g, LOCK)["a"], keys(&g, &LOCK.replace("first", "second"))["a"]);
    }

    #[test]
    fn features_of_the_root_and_its_dependencies_affect_the_pass() {
        let before = keys(&graph(), LOCK);
        for i in [0, 1, 2] {
            let mut g = graph();
            g.units[i].features.insert("gpu".into());
            let after = keys(&g, LOCK);
            assert_ne!(before["a"], after["a"]);
            assert_eq!(before["b"], after["b"]);
        }
    }
}
