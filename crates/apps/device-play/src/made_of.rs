//! What the game is made of. The runtime and the translated module are each
//! built of some of the checkout's crates; a change to any other crate builds
//! nothing for a device. Cargo says which crates those are.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use serde_json::Value;

use crate::build::{Job, key, sources};
use crate::tools::{Call, Fail};

/// What each crate is built with.
const AROUND: &[&str] = &["Cargo.toml", "rust-toolchain.toml", ".cargo"];

/// What the runtime takes in beside its crates.
const PACKAGES: &[&str] = &["content", "third_party"];

/// What counts where Cargo gives no answer. The editor, the site and the
/// documents are not in it.
const ALL: &[&str] = &[
    "Cargo.lock",
    "Cargo.toml",
    "rust-toolchain.toml",
    ".cargo",
    "crates",
    "content",
    "third_party",
    ":(exclude)crates/apps/studio",
    ":(exclude)crates/apps/studio-web",
    ":(exclude)crates/apps/device-play",
    ":(exclude)crates/apps/h2-lab",
    ":(exclude)crates/live/live-server",
];

/// What the two parts of the game are made of now, each as one hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub runtime: String,
    pub module: String,
}

/// `host` is the runtime's crate. Nothing where Git knows nothing of the checkout: Cargo is asked each time.
pub fn game(job: &Job, host: &str) -> Result<Option<Game>, Fail> {
    let crates = crates(job)?;
    let of = |root: &str, more: &[&str]| -> Result<Option<String>, Fail> {
        let Some((folders, others)) = crates.as_ref().and_then(|c| c.under(root)) else {
            return sources(job, ALL);
        };
        let mut paths: Vec<&str> = folders.iter().map(String::as_str).collect();
        paths.extend(AROUND);
        paths.extend(more);
        // Another build's files.
        paths.push(":(exclude,glob)**/BUCK");
        Ok(sources(job, &paths)?.map(|s| key([s.as_str(), &others])))
    };
    let Some(module) = of("device-pack", &[])? else {
        return Ok(None);
    };
    Ok(of(host, PACKAGES)?.map(|runtime| Game { runtime, module }))
}

/// One of the checkout's own crates.
struct Own {
    /// Its folder in the checkout.
    folder: String,
    /// What it is built of, by name. What only its tests take is not in it.
    takes: BTreeSet<String>,
}

/// A crate as `Cargo.lock` has it.
#[derive(Default)]
struct Locked {
    /// Its name, version and hash.
    is: String,
    takes: Vec<String>,
}

struct Crates {
    own: BTreeMap<String, Own>,
    /// By name: more versions of one crate can be there.
    locked: BTreeMap<String, Vec<Locked>>,
}

fn crates(job: &Job) -> Result<Option<Crates>, Fail> {
    let call = Call::new("cargo")
        .args(["metadata", "--no-deps", "--offline", "--format-version", "1"])
        .dir(&job.places.root);
    let said = match job.run(&call) {
        Ok(said) => said,
        Err(Fail::Stopped) => return Err(Fail::Stopped),
        Err(_) => return Ok(None),
    };
    let Ok(lock) = fs::read_to_string(job.places.root.join("Cargo.lock")) else {
        return Ok(None);
    };
    let own = serde_json::from_slice(&said).ok().and_then(|v| own(&v));
    Ok(own.map(|own| Crates {
        own,
        locked: locked(&lock),
    }))
}

fn own(said: &Value) -> Option<BTreeMap<String, Own>> {
    let root = said["workspace_root"].as_str()?;
    let mut out = BTreeMap::new();
    for package in said["packages"].as_array()? {
        let manifest = package["manifest_path"].as_str()?;
        let folder = manifest
            .strip_prefix(root)?
            .strip_suffix("Cargo.toml")?
            .replace('\\', "/")
            .trim_matches('/')
            .to_owned();
        let takes = package["dependencies"]
            .as_array()?
            .iter()
            .filter(|d| d["kind"].as_str() != Some("dev"))
            .filter_map(|d| d["name"].as_str().map(str::to_owned))
            .collect();
        out.insert(package["name"].as_str()?.to_owned(), Own { folder, takes });
    }
    Some(out)
}

fn locked(lock: &str) -> BTreeMap<String, Vec<Locked>> {
    let mut out: BTreeMap<String, Vec<Locked>> = BTreeMap::new();
    for block in lock.split("[[package]]").skip(1) {
        let mut of = Locked::default();
        let mut name = "";
        for line in block.lines().map(str::trim) {
            if let Some(said) = line.strip_prefix("name = ") {
                name = said.trim_matches('"');
            }
            if ["name = ", "version = ", "source = ", "checksum = "]
                .iter()
                .any(|k| line.starts_with(k))
            {
                of.is.push_str(line);
                of.is.push('\n');
            }
            // `"syn 2.0.1",`: the version is there when there are more.
            if let Some(said) = line.strip_prefix('"') {
                let said = said.trim_end_matches(',').trim_end_matches('"');
                let taken = said.split(' ').next().unwrap_or_default();
                of.takes.push(taken.to_owned());
            }
        }
        out.entry(name.to_owned()).or_default().push(of);
    }
    out
}

impl Crates {
    /// The folders of the checkout's crates `root` is built of, and the
    /// crates of others as the lock has them.
    fn under(&self, root: &str) -> Option<(Vec<String>, String)> {
        self.own.get(root)?;
        let mut met = BTreeSet::from([root.to_owned()]);
        let mut next = vec![root.to_owned()];
        while let Some(name) = next.pop() {
            let takes: Vec<&String> = match self.own.get(&name) {
                Some(own) => own.takes.iter().collect(),
                None => {
                    let all = self.locked.get(&name).into_iter().flatten();
                    all.flat_map(|l| &l.takes).collect()
                }
            };
            for name in takes {
                if met.insert(name.clone()) {
                    next.push(name.clone());
                }
            }
        }
        let folders = met.iter().filter_map(|n| self.own.get(n));
        let folders = folders.map(|o| o.folder.clone()).collect();
        let others = met.iter().filter(|n| !self.own.contains_key(*n));
        let others = others
            .filter_map(|n| self.locked.get(n))
            .flatten()
            .map(|l| l.is.as_str())
            .collect();
        Some((folders, others))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Kind;
    use crate::build::tests::with_job;
    use crate::temp::Temp;
    use crate::tools::acted::Acted;

    const LOCK: &str = r#"
[[package]]
name = "h2host"
version = "0.1.0"
dependencies = [
 "png",
 "sim",
]

[[package]]
name = "png"
version = "1.0.0"
checksum = "aa"
dependencies = [
 "flate 2.0.0",
]

[[package]]
name = "flate"
version = "2.0.0"
checksum = "bb"

[[package]]
name = "proptest"
version = "3.0.0"
checksum = "cc"
"#;

    fn metadata() -> String {
        let of = |name: &str, takes: &[(&str, Option<&str>)]| {
            let takes: Vec<Value> = takes
                .iter()
                .map(|(name, kind)| serde_json::json!({ "name": name, "kind": kind }))
                .collect();
            serde_json::json!({
                "name": name,
                "manifest_path": format!("/c/crates/{name}/Cargo.toml"),
                "dependencies": takes,
            })
        };
        serde_json::json!({
            "workspace_root": "/c",
            "packages": [
                of("h2host", &[("png", None), ("sim", None), ("proptest", Some("dev"))]),
                of("sim", &[]),
                of("device-pack", &[("lift", None), ("glue", Some("build"))]),
                of("lift", &[]),
                of("glue", &[]),
                of("editor", &[("sim", None)]),
            ],
        })
        .to_string()
    }

    /// Git says of a call which crates it was asked for.
    fn tools(changed: &'static str) -> Acted {
        Acted::default()
            .says("cargo metadata", metadata())
            .does(move |call| {
                let words = call.words();
                let asked = words.contains("ls-files -s") && words.contains(changed);
                asked.then(|| Ok(b"changed".to_vec()))
            })
    }

    fn made_of(changed: &'static str, lock: &str) -> Game {
        let temp = Temp::new("made-of");
        with_job(&temp, &tools(changed), Kind::Phone, |job| {
            fs::write(job.places.root.join("Cargo.lock"), lock).unwrap();
            game(job, "h2host").unwrap().unwrap()
        })
    }

    #[test]
    fn a_part_is_stale_only_when_a_crate_it_is_built_of_changed() {
        let before = made_of("nothing", LOCK);
        let sim = made_of("crates/sim", LOCK);
        assert_ne!(sim.runtime, before.runtime);
        assert_eq!(sim.module, before.module, "the translation is kept");
        for part in ["crates/lift", "crates/glue"] {
            let of = made_of(part, LOCK);
            assert_eq!(of.runtime, before.runtime);
            assert_ne!(of.module, before.module, "{part}");
        }
        assert_eq!(made_of("crates/editor", LOCK), before);
    }

    #[test]
    fn of_the_lock_only_what_a_part_takes_counts() {
        let before = made_of("nothing", LOCK);
        let tests = made_of("nothing", &LOCK.replace("\"cc\"", "\"dd\""));
        assert_eq!(tests, before, "a crate of the tests alone");
        let below = made_of("nothing", &LOCK.replace("\"bb\"", "\"dd\""));
        assert_ne!(below.runtime, before.runtime);
        assert_eq!(below.module, before.module);
    }

    #[test]
    fn without_cargos_answer_every_source_counts() {
        let temp = Temp::new("made-of-all");
        let tools = Acted::default()
            .fails("cargo metadata", "no such crate")
            .says("ls-files -s", "all");
        with_job(&temp, &tools, Kind::Phone, |job| {
            let game = game(job, "h2host").unwrap().unwrap();
            assert_eq!(game.runtime, game.module);
        });
        assert!(tools.asked(":(exclude)crates/apps/studio") > 0);
    }
}
