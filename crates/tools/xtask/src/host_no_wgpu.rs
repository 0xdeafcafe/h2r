//! `cargo xtask host-no-wgpu`: h2's host build links no GPU renderer
//! (docs/dev/crate-structure.md, "Gates").
//!
//! Resolves `-p cli --no-default-features --features host` with `cargo tree`
//! for Apple and for Linux, and fails with the first dependency path to each
//! crate of `DENIED`. Each package and feature selection is resolved by
//! itself: a joint build would merge the desktop features into the host's.
//! The desktop build on the same targets is the positive control. It must
//! reach every denied crate, so a renamed crate or a misread tree is an
//! error instead of a pass.
//!
//! Only normal dependency edges are read. The CPU side of the renderer
//! (`gfx`, `naga`, `game-render`, `scene-extract`) is in the host build and
//! is not denied.

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use crate::proc;

const USAGE: &str = "\
cargo xtask host-no-wgpu

Resolve h2's host build (`cargo tree -p cli --no-default-features
--features host`, normal edges) for Apple and Linux and fail when it reaches
wgpu or a renderer crate. The desktop build must reach every one of them.
";

const TARGETS: [&str; 2] = ["aarch64-apple-darwin", "x86_64-unknown-linux-gnu"];

/// Exact package names the host build must not reach and desktop must.
const DENIED: [&str; 6] = ["wgpu", "wgpu-core", "wgpu-hal", "native-render", "h1-render", "h3-render"];

/// Direct dependencies of `cli` in both builds.
const EXPECTED: [&str; 2] = ["boot", "cmd-host"];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Profile {
    Host,
    Desktop,
}

impl Profile {
    fn name(self) -> &'static str {
        match self {
            Profile::Host => "host",
            Profile::Desktop => "desktop",
        }
    }

    fn cargo_args(self) -> &'static [&'static str] {
        match self {
            Profile::Host => &["--no-default-features", "--features", "host"],
            Profile::Desktop => &[],
        }
    }
}

/// One line of the tree: a package at its depth below the root.
#[derive(Debug, PartialEq)]
struct Node {
    depth: usize,
    name: String,
    /// `{p}` after the name: the version, and a path or git crate's source.
    source: String,
    features: Vec<String>,
}

pub fn run(root: &Path, args: &[String]) -> Result<i32> {
    match args {
        [] => {}
        [a] if matches!(a.as_str(), "-h" | "--help" | "help") => {
            print!("{USAGE}");
            return Ok(0);
        }
        [a, ..] => bail!("unexpected argument {a}\n\n{USAGE}"),
    }
    let mut found = Vec::new();
    for target in TARGETS {
        for profile in [Profile::Desktop, Profile::Host] {
            let what = format!("{} build for {target}", profile.name());
            let paths = resolve(root, profile, target).and_then(|out| check(&out, profile)).with_context(|| what.clone())?;
            found.extend(paths.into_iter().map(|p| format!("{what}: {p}")));
        }
    }
    if found.is_empty() {
        println!("host-no-wgpu: h2's host build reaches none of {} on {}", DENIED.join(", "), TARGETS.join(" or "));
        return Ok(0);
    }
    println!("host-no-wgpu: h2's host build reaches the GPU renderer:");
    for f in &found {
        println!("  {f}");
    }
    println!("Make the dependency optional and turn it on from the `gpu` or `desktop` feature.");
    Ok(1)
}

fn tree_args(profile: Profile, target: &str) -> Vec<&str> {
    let mut args = vec!["tree", "--locked", "-p", "cli"];
    args.extend(profile.cargo_args());
    args.extend(["-e", "normal", "--prefix", "depth", "-f", "{p}|{f}", "--target", target]);
    args
}

fn resolve(root: &Path, profile: Profile, target: &str) -> Result<String> {
    let mut c = proc::cargo(root);
    c.args(tree_args(profile, target));
    println!("$ {}", proc::show(&c));
    let (ok, out) = proc::output(&mut c)?;
    ensure!(ok, "cargo tree failed");
    Ok(out)
}

/// The first path to each denied crate in a host tree. An error when the
/// tree is not the build asked for, or when desktop lacks a denied crate.
fn check(out: &str, profile: Profile) -> Result<Vec<String>> {
    let tree = parse(out)?;
    validate_root(&tree, profile)?;
    let mut paths = Vec::new();
    for name in DENIED {
        let at = tree.iter().position(|n| n.name == name);
        match (profile, at) {
            (Profile::Host, Some(i)) => paths.push(path_to(&tree, i)),
            (Profile::Desktop, None) => {
                bail!("the desktop control does not reach {name}: update DENIED in host_no_wgpu.rs if the crate was renamed or removed")
            }
            _ => {}
        }
    }
    Ok(paths)
}

/// `cargo tree --prefix depth -f '{p}|{f}'`: `2boot v0.1.0 (/path)|gpu,rules`,
/// with ` (*)` after a subtree already printed. Every line must parse, under
/// a single root.
fn parse(out: &str) -> Result<Vec<Node>> {
    let mut tree: Vec<Node> = Vec::new();
    for line in out.lines().filter(|l| !l.trim().is_empty()) {
        let node = parse_line(line).with_context(|| format!("unreadable cargo tree line: {line}"))?;
        let nested = match tree.last() {
            None => node.depth == 0,
            Some(last) => (1..=last.depth + 1).contains(&node.depth),
        };
        ensure!(nested, "cargo tree line at an unexpected depth: {line}");
        tree.push(node);
    }
    ensure!(!tree.is_empty(), "cargo tree printed no packages");
    Ok(tree)
}

fn parse_line(line: &str) -> Option<Node> {
    let line = line.trim();
    let digits = line.find(|c: char| !c.is_ascii_digit())?;
    let depth = line[..digits].parse().ok()?;
    let (package, features) = line[digits..].split_once('|')?;
    let (name, source) = package.split_once(' ')?;
    if name.is_empty() || !source.starts_with('v') {
        return None;
    }
    let features = features.trim().trim_end_matches("(*)").trim();
    Some(Node {
        depth,
        name: name.to_owned(),
        source: source.to_owned(),
        features: features.split(',').filter(|f| !f.is_empty()).map(str::to_owned).collect(),
    })
}

/// The tree is this workspace's `cli` with the profile's features, and holds
/// the direct dependencies both builds have.
fn validate_root(tree: &[Node], profile: Profile) -> Result<()> {
    let root = tree.first().context("cargo tree printed no packages")?;
    ensure!(
        root.name == "cli" && root.source.replace('\\', "/").ends_with("/crates/apps/cli)"),
        "the tree's root is {} {}, not crates/apps/cli",
        root.name,
        root.source
    );
    let has = |f: &str| root.features.iter().any(|x| x == f);
    let selected = match profile {
        Profile::Host => has("host") && !has("desktop") && !has("default"),
        Profile::Desktop => has("host") && has("desktop") && has("default"),
    };
    ensure!(selected, "cli resolved the features {:?}, not the {} build's", root.features, profile.name());
    for name in EXPECTED {
        ensure!(tree.iter().any(|n| n.depth == 1 && n.name == name), "cli does not depend directly on {name}");
    }
    Ok(())
}

/// `cli -> boot -> wgpu`: the packages above line `at`, by their depths.
fn path_to(tree: &[Node], at: usize) -> String {
    let mut path = vec![tree[at].name.as_str()];
    let mut depth = tree[at].depth;
    for node in tree[..at].iter().rev() {
        if node.depth < depth {
            depth = node.depth;
            path.push(&node.name);
        }
    }
    path.reverse();
    path.join(" -> ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "\
0cli v0.1.0 (/repo/crates/apps/cli)|host
1boot v0.1.0 (/repo/crates/apps/boot)|rules
2game-render v0.1.0 (/repo/crates/extensions/game-render)|rules
3naga v30.0.2|wgsl-in
1cmd-host v0.1.0 (/repo/crates/apps/cmd-host)|
2boot v0.1.0 (/repo/crates/apps/boot)|rules (*)
";

    const DESKTOP: &str = "\
0cli v0.1.0 (/repo/crates/apps/cli)|default,desktop,host
1boot v0.1.0 (/repo/crates/apps/boot)|gpu,rules
2h1-render v0.1.0 (/repo/crates/games/h1-render)|
3native-render v0.1.0 (/repo/crates/engine/native-render)|default,gpu
4wgpu v30.0.2|default,metal
5wgpu-core v30.0.2|metal
6wgpu-hal v30.0.2|metal
2h3-render v0.1.0 (/repo/crates/games/h3-render)|
1cmd-host v0.1.0 (/repo/crates/apps/cmd-host)|desktop
2wgpu v30.0.2|default,metal (*)
";

    fn error(out: &str, profile: Profile) -> String {
        format!("{:#}", check(out, profile).unwrap_err())
    }

    #[test]
    fn host_no_wgpu_passes_a_clean_host_and_a_full_desktop() {
        assert_eq!(check(HOST, Profile::Host).unwrap(), Vec::<String>::new());
        assert_eq!(check(DESKTOP, Profile::Desktop).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn host_no_wgpu_reports_the_first_path_to_each_denied_crate() {
        let leaking = DESKTOP.replace("|default,desktop,host", "|host");
        assert_eq!(
            check(&leaking, Profile::Host).unwrap(),
            [
                "cli -> boot -> h1-render -> native-render -> wgpu",
                "cli -> boot -> h1-render -> native-render -> wgpu -> wgpu-core",
                "cli -> boot -> h1-render -> native-render -> wgpu -> wgpu-core -> wgpu-hal",
                "cli -> boot -> h1-render -> native-render",
                "cli -> boot -> h1-render",
                "cli -> boot -> h3-render",
            ]
        );
        // A sibling's subtree is not part of the path.
        let late = format!("{HOST}2wgpu v30.0.2|metal (*)\n");
        assert_eq!(check(&late, Profile::Host).unwrap(), ["cli -> cmd-host -> wgpu"]);
    }

    #[test]
    fn host_no_wgpu_matches_whole_package_names() {
        let near = format!("{HOST}2wgpu-types v30.0.2|std\n2my-native-render v0.1.0|wgpu\n");
        assert_eq!(check(&near, Profile::Host).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn host_no_wgpu_needs_every_denied_crate_in_the_desktop_control() {
        for name in DENIED {
            let without = DESKTOP.replace(&format!("{name} v"), &format!("renamed-{name} v"));
            let e = error(&without, Profile::Desktop);
            assert!(e.contains(&format!("does not reach {name}:")), "{name}: {e}");
        }
    }

    #[test]
    fn host_no_wgpu_refuses_another_root_or_feature_set() {
        for (out, profile, want) in [
            (HOST.replace("0cli ", "0studio "), Profile::Host, "not crates/apps/cli"),
            (HOST.replace("/repo/crates/apps/cli)", "/repo/other/cli)"), Profile::Host, "not crates/apps/cli"),
            (HOST.replacen("|host", "|", 1), Profile::Host, "not the host build's"),
            (DESKTOP.to_owned(), Profile::Host, "not the host build's"),
            (HOST.to_owned(), Profile::Desktop, "not the desktop build's"),
            (HOST.replace("1boot ", "1boots "), Profile::Host, "directly on boot"),
            (HOST.replace("1cmd-host ", "1cmd-hosts "), Profile::Host, "directly on cmd-host"),
        ] {
            let e = error(&out, profile);
            assert!(e.contains(want), "{want}: {e}");
        }
    }

    #[test]
    fn host_no_wgpu_refuses_an_empty_or_unreadable_tree() {
        for (out, want) in [
            (String::new(), "no packages"),
            ("\n\n".to_owned(), "no packages"),
            (format!("{HOST}wgpu v30.0.2|metal\n"), "unreadable"),
            (format!("{HOST}2wgpu v30.0.2\n"), "unreadable"),
            (format!("{HOST}4wgpu v30.0.2|metal\n"), "unexpected depth"),
            (format!("{HOST}{HOST}"), "unexpected depth"),
            (HOST.replacen("0cli", "1cli", 1), "unexpected depth"),
        ] {
            let e = error(&out, Profile::Host);
            assert!(e.contains(want), "{want}: {e}");
        }
    }

    #[test]
    fn host_no_wgpu_resolves_cli_alone_on_an_explicit_target() {
        for target in TARGETS {
            let host = tree_args(Profile::Host, target).join(" ");
            assert_eq!(
                host,
                format!("tree --locked -p cli --no-default-features --features host -e normal --prefix depth -f {{p}}|{{f}} --target {target}")
            );
            let desktop = tree_args(Profile::Desktop, target).join(" ");
            assert_eq!(desktop, format!("tree --locked -p cli -e normal --prefix depth -f {{p}}|{{f}} --target {target}"));
        }
    }

    #[test]
    fn host_no_wgpu_takes_no_options() {
        let e = run(Path::new("."), &["--target".to_owned()]).unwrap_err();
        assert!(e.to_string().contains("unexpected argument --target"));
    }
}
