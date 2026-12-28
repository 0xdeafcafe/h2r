//! `cargo xtask features-match`: h2 and h2studio resolve one feature set
//! (docs/dev/build-speed.md, "One feature set").
//!
//! `cargo h2 …` builds `cli` alone; `h2 update`, `cargo h2-all` and `just
//! update` build `-p cli -p studio -p level-view` together. The texture model runner
//! has its own build. When a crate both reach resolves
//! different features in the two builds, Cargo compiles it, and everything
//! above it (boot, game-render, cli itself), once for each. This runs both
//! resolutions with `cargo tree` and fails, naming each crate and the
//! features only the joint build turns on, when a crate in h2's build
//! resolves differently with Studio beside it. Crates only Studio reaches
//! are not compared: h2 never builds them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Result, bail};

use crate::proc;

const USAGE: &str = "\
cargo xtask features-match [--target TRIPLE]

Resolve `cargo tree -p cli` and `cargo tree -p cli -p studio -p level-view`
(normal edges, the host target unless --target names one) and fail when a crate
in h2's build has different features with h2studio beside it.
";

/// A crate by name and version, its source left out.
type Crate = String;
/// Each crate's feature sets in one resolution: a crate built for the host
/// (a proc macro's dependencies) and for the target can differ, so a crate
/// can hold more than one.
type Resolution = BTreeMap<Crate, BTreeSet<BTreeSet<String>>>;

pub fn run(root: &Path, args: &[String]) -> Result<i32> {
    let mut target = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--target" => match it.next() {
                Some(t) => target = Some(t.clone()),
                None => bail!("--target needs a value\n\n{USAGE}"),
            },
            "-h" | "--help" | "help" => {
                print!("{USAGE}");
                return Ok(0);
            }
            other => bail!("unexpected argument {other}\n\n{USAGE}"),
        }
    }
    let alone = resolve(root, &["cli"], target.as_deref())?;
    let joint = resolve(root, &["cli", "studio", "level-view"], target.as_deref())?;
    let differ = compare(&alone, &joint);
    if differ.is_empty() {
        println!("features-match: the {} crates of h2's build resolve the same features with h2studio beside it", alone.len());
        return Ok(0);
    }
    println!("features-match: {} crates of h2's build resolve other features with h2studio beside it,", differ.len());
    println!("so `cargo h2` and `h2 update` compile them (and everything above them) twice:");
    for d in &differ {
        println!("  {d}");
    }
    println!(
        "Give h2studio `default-features = false` and h2 desktop's own features where it only adds `default`, \
         or turn the extra features on from cli's `desktop` feature (docs/dev/build-speed.md, \"One feature set\")."
    );
    Ok(1)
}

fn resolve(root: &Path, packages: &[&str], target: Option<&str>) -> Result<Resolution> {
    let mut c = proc::cargo(root);
    c.args(["tree", "--locked"]);
    for p in packages {
        c.args(["-p", p]);
    }
    c.args(["-e", "normal", "--prefix", "none", "-f", "{p}|{f}"]);
    if let Some(t) = target {
        c.args(["--target", t]);
    }
    println!("$ {}", proc::show(&c));
    let (ok, out) = proc::output(&mut c)?;
    if !ok {
        bail!("cargo tree failed for {}", packages.join(", "));
    }
    Ok(parse(&out))
}

/// `cargo tree --prefix none -f '{p}|{f}'` lines into each crate's feature
/// sets. `{p}` is `name vX.Y.Z` and, for a path or git crate, its source in
/// parentheses; a repeated subtree ends in ` (*)`.
fn parse(out: &str) -> Resolution {
    let mut r = Resolution::new();
    for line in out.lines() {
        let line = line.trim();
        let Some((package, features)) = line.split_once('|') else {
            continue;
        };
        let mut words = package.split_whitespace();
        let (Some(name), Some(version)) = (words.next(), words.next()) else {
            continue;
        };
        let features = features.trim().trim_end_matches("(*)").trim();
        let set: BTreeSet<String> = features.split(',').map(str::trim).filter(|f| !f.is_empty()).map(str::to_owned).collect();
        r.entry(format!("{name} {version}")).or_default().insert(set);
    }
    r
}

/// Each crate of `alone` whose feature sets `joint` changes, as
/// `name version: +added -dropped`.
fn compare(alone: &Resolution, joint: &Resolution) -> Vec<String> {
    let mut out = Vec::new();
    for (krate, sets) in alone {
        let Some(other) = joint.get(krate) else {
            out.push(format!("{krate}: not in the joint build"));
            continue;
        };
        if sets == other {
            continue;
        }
        let union = |s: &BTreeSet<BTreeSet<String>>| s.iter().flatten().cloned().collect::<BTreeSet<String>>();
        let (a, b) = (union(sets), union(other));
        let added: Vec<&str> = b.difference(&a).map(String::as_str).collect();
        let dropped: Vec<&str> = a.difference(&b).map(String::as_str).collect();
        let mut words = Vec::new();
        if !added.is_empty() {
            words.push(format!("+{}", added.join(" +")));
        }
        if !dropped.is_empty() {
            words.push(format!("-{}", dropped.join(" -")));
        }
        if words.is_empty() {
            words.push(format!("{} feature sets in h2's build, {} with h2studio", sets.len(), other.len()));
        }
        out.push(format!("{krate}: {}", words.join(" ")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALONE: &str = "\
cli v0.1.0 (/repo/crates/apps/cli)|default,desktop,host
boot v0.1.0 (/repo/crates/apps/boot)|gpu,rules
bytemuck v1.25.2|derive
syn v2.0.1|full
syn v2.0.1|default,full
bytemuck v1.25.2|derive (*)
";

    #[test]
    fn features_match_reads_every_feature_set_once() {
        let r = parse(ALONE);
        assert_eq!(r.len(), 4);
        assert_eq!(r["syn v2.0.1"].len(), 2);
        assert_eq!(r["bytemuck v1.25.2"].len(), 1);
        assert!(r["cli v0.1.0"].iter().next().unwrap().contains("desktop"));
    }

    #[test]
    fn features_match_names_what_studio_adds_and_ignores_its_own_crates() {
        let alone = parse(ALONE);
        let joint = ALONE
            .replace("boot v0.1.0 (/repo/crates/apps/boot)|gpu,rules", "boot v0.1.0 (/repo/crates/apps/boot)|default,gpu,rules")
            .replace("bytemuck v1.25.2|derive", "bytemuck v1.25.2|aarch64_simd,derive");
        let joint = parse(&format!("{joint}studio v0.1.0 (/repo/crates/apps/studio)|default,native\ntiny-skia v0.11.4|simd\n"));
        assert_eq!(compare(&alone, &alone), Vec::<String>::new());
        let differ = compare(&alone, &joint);
        assert_eq!(differ, ["boot v0.1.0: +default", "bytemuck v1.25.2: +aarch64_simd"]);
    }
}
