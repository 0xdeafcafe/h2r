//! `cargo xtask`: the workspace's test and check runner
//! (docs/dev/build-speed.md, "The gate"; docs/dev/crate-structure.md,
//! "Gates"). See README.md beside this crate.

mod backtest;
mod ci;
mod builds;
mod census_slots;
mod crate_graph;
mod crate_table;
mod device;
mod docs_check;
mod docs_move;
mod features_match;
mod generators;
mod git;
mod import_check;
mod ledger;
mod manifests;
mod probe;
mod proc;
mod prune;
mod report;
mod studio_docs;
mod studio_tour;
mod superseded;
mod sweep;
mod workspace;
mod xml;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::report::{Summary, add_cases};
use crate::workspace::{Affected, OutsideInputs, Workspace};

const USAGE: &str = "\
cargo xtask <command> [options]

Commands:
  test       check, then test the packages a branch can have changed:
             one nextest run over all of them, then their doctests
  check      the desktop and host cargo checks, the crate rules, the crate
             table, and the docs check on changed docs
  affected   print the packages a branch can have changed, one per line
  ci-plan    select unproven packages for a CI test build
  ci-record  merge the build’s complete JUnit reports into its ledger
  backtest   replay CI selection over recent commits and historical failures
  prune      sweep a target directory after a build: superseded workspace
             units, test executables no unit owns, orphan .dSYM bundles and
             idle incremental dirs (`cargo xtask prune [--dry-run]
             [--target DIR | DIR]`; default: the workspace's target directory);
             `prune --builds [--dry-run] [ROOT]` sweeps every target in
             /Volumes/Builds/targets/h2recomp: orphans go, the rest lose
             superseded units and idle incremental dirs
  probe      the research tables that read the disc, maps, XBE or call graph
             (`cargo xtask probe` lists them)
  tags-gen   write the typed tag structs `sim-tags` reads through
             (crates/engine/sim-tags/src/generated.rs) from the tag
             definitions; `--check` only says whether the file is stale
  crate-graph  the crate graph: `sizes`, `closure PACKAGE [--features a,b] [--default]`,
             `modules CRATE/src [--closed a,b]`, `layers [--check]`, `game-split
             [--check]` (docs/dev/crate-structure.md); `crate-graph` alone says more
  crate-table  regenerate the crate table in docs/ARCHITECTURE.md from the
             manifests; `--check`, `--strict` and `--stdout` leave it alone
  docs-check [--strict] [PATH...]
             check the docs against the repository (docs/meta/docs-style.md)
  studio-docs [--check]
             write ick's docs, docs/apps/studio/README.md and its guide/, from
             the guide inside ick and its feature list
  studio-tour  photograph the built Studio in both themes (studio-tour --help)
  studio-match  measure Studio against its HTML drawings (studio-match --help)
  docs-move  move docs pages by scripts/docs-pathmap.tsv and repoint every
             citation: `--only PREFIX | --pages FILE | --all [--apply]`
  features-match [--target TRIPLE]
             fail when a crate in h2's build (`-p cli`) resolves other features
             beside h2studio (`-p cli -p studio`), so the two never compile
             it twice (docs/dev/build-speed.md, One feature set)
  import-check  the Halo 1 and Halo 3 importers over every map of the discs, with
             no ick build: `[--game halo1|halo3] [--map NAME] [--parts|--whole]`
             (docs/tools/import-check/import-check.md)
  device     a person's own devices: list, set up, build for, play on
             (`cargo xtask device` says more; docs/apps/device-play/device-play.md)
  gen        run a generator for checked-in data (`cargo xtask gen` lists them)
  census-slots  the instructions in the retail image that hard-code the object
             pool or physics component counts beside their globals, as TSV
             (`--xbe PATH`, `--pruned PATH`, `--md PATH`, `--function ADDR`;
             docs/engine/sim-objects/notes/2026-12-15-slot-count-census.md)

Options:
  --base <rev>       compare against the merge base with <rev> (default origin/master)
  -p, --package <p>  these packages instead of the affected ones (repeatable, or a,b)
  --all              every package in the workspace
  --exclude <p>      with --all: leave these packages out (repeatable, or a,b)
  --shard <k/n>      with --all: the k-th of n parts of the packages, evened out by
                     how much Rust they hold (CI runs the parts side by side)
  --disc             test: also the disc tier (ignored tests, the oracle, the differentials)
  --lib              test: library unit tests only, including ignored ones with --disc
                     (no doctests, package disc steps or ledger)
  --web              test: also the web app's tests and typecheck (automatic when web/ changed)
  --no-ledger        test: run every package, and record no pass
  --why              affected: say on stderr which file put each package in the set
  --dry-run          print the packages and the exact commands; run nothing
  -E, --filter <f>   test: only the tests nextest's filterset <f> picks
                     (e.g. 'test(mailbox)'); no doctests, no ledger
  --failed           test: only the tests that failed in the last run, in
                     their packages (from its JUnit report)
  --compact          prune one target more aggressively, dropping unreferenced
                     library feature variants built over 48 hours ago
  --check            tags-gen: say whether the generated file is stale; write nothing
";

#[derive(Debug, Clone, PartialEq)]
struct Opts {
    command: String,
    base: String,
    packages: Vec<String>,
    all: bool,
    exclude: Vec<String>,
    /// `--shard K/N`: part K (from 1) of N.
    shard: Option<(usize, usize)>,
    disc: bool,
    lib: bool,
    web: bool,
    no_ledger: bool,
    why: bool,
    dry_run: bool,
    /// `prune --builds`: sweep the whole Builds targets root.
    builds: bool,
    compact: bool,
    filter: Option<String>,
    failed: bool,
    check: bool,
    /// `prune`'s target directory.
    target: Option<PathBuf>,
}

fn parse_args(args: &[String]) -> Result<Opts> {
    let mut o = Opts {
        command: String::new(),
        base: "origin/master".into(),
        packages: Vec::new(),
        all: false,
        exclude: Vec::new(),
        shard: None,
        disc: false,
        lib: false,
        web: false,
        no_ledger: false,
        why: false,
        dry_run: false,
        builds: false,
        compact: false,
        filter: None,
        failed: false,
        check: false,
        target: None,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_owned())),
            _ => (a.as_str(), None),
        };
        let mut value = |name: &str| -> Result<String> {
            match inline.clone().or_else(|| it.next().cloned()) {
                Some(v) => Ok(v),
                None => bail!("{name} needs a value"),
            }
        };
        match flag {
            "--base" => o.base = value("--base")?,
            "-p" | "--package" => {
                o.packages.extend(value("--package")?.split(',').filter(|s| !s.is_empty()).map(str::to_owned))
            }
            "--all" | "--workspace" => o.all = true,
            "--exclude" => {
                o.exclude.extend(value("--exclude")?.split(',').filter(|s| !s.is_empty()).map(str::to_owned))
            }
            "--shard" => {
                let v = value("--shard")?;
                let part = v.split_once('/').and_then(|(k, n)| Some((k.parse().ok()?, n.parse().ok()?)));
                match part {
                    Some((k, n)) if (1..=n).contains(&k) => o.shard = Some((k, n)),
                    _ => bail!("--shard takes K/N with K from 1 to N, not {v}"),
                }
            }
            "--disc" => o.disc = true,
            "--lib" if inline.is_none() => o.lib = true,
            "--web" => o.web = true,
            "--no-ledger" => o.no_ledger = true,
            "--why" => o.why = true,
            "-E" | "--filter" => o.filter = Some(value("--filter")?),
            "--failed" => o.failed = true,
            "--check" => o.check = true,
            "--dry-run" | "-n" => o.dry_run = true,
            "--builds" => o.builds = true,
            "--compact" if inline.is_none() => o.compact = true,
            "--target" => o.target = Some(PathBuf::from(value("--target")?)),
            "-h" | "--help" | "help" => o.command = "help".into(),
            f if f.starts_with('-') => bail!("unknown option {f}\n\n{USAGE}"),
            c if o.command.is_empty() => o.command = c.to_owned(),
            c if o.command == "prune" && o.target.is_none() => o.target = Some(PathBuf::from(c)),
            c => bail!("unexpected argument {c}\n\n{USAGE}"),
        }
    }
    if o.command.is_empty() {
        o.command = "help".into();
    }
    if o.compact && (o.command != "prune" || o.builds) {
        bail!("--compact requires prune on a single target");
    }
    if (o.shard.is_some() || !o.exclude.is_empty()) && !o.all {
        bail!("--shard and --exclude need --all");
    }
    if o.lib && (o.command != "test" || o.failed) {
        bail!("--lib requires test and cannot narrow a --failed rerun");
    }
    if o.lib {
        o.no_ledger = true;
    }
    Ok(o)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("ci-plan" | "ci-record" | "ci-summary" | "ci-docs" | "backtest")) {
        let result = match args[0].as_str() {
            "ci-plan" => load_workspace().and_then(|ws| ci::plan(&ws, &args[1..])),
            "ci-docs" => ci::doc_failures(&args[1..]),
            "ci-summary" => ci::failure_summary(&args[1..]),
            "backtest" => load_workspace().and_then(|ws| backtest::run(&ws, &args[1..])),
            _ => ci::record(&args[1..]),
        };
        if let Err(e) = result {
            eprintln!("xtask: {e:#}");
            std::process::exit(2);
        }
        return;
    }
    if args.first().map(String::as_str) == Some("probe") {
        let code = match probe::run(&args[1..]) {
            Ok(true) => 0,
            Ok(false) => 1,
            Err(e) => {
                eprintln!("xtask: {e:#}");
                2
            }
        };
        std::process::exit(code);
    }
    if args.first().map(String::as_str) == Some("gen") {
        let code = match generators::run(&args[1..]) {
            Ok(true) => 0,
            Ok(false) => 1,
            Err(e) => {
                eprintln!("xtask: {e:#}");
                2
            }
        };
        std::process::exit(code);
    }
    if let Some(code) = repo_command(&args) {
        std::process::exit(code);
    }
    let code = match parse_args(&args).and_then(|o| run(&o)) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            eprintln!("xtask: {e:#}");
            2
        }
    };
    std::process::exit(code);
}

/// The repository commands (`crate-graph`, `crate-table`, `docs-check`,
/// `docs-move`, `census-slots`, `features-match`, `device`) take their own flags and read the tree or the
/// image directly, so they run before the test runner's option parsing and
/// its `cargo metadata`. The exit
/// code, or `None` when `args` name another command.
fn repo_command(args: &[String]) -> Option<i32> {
    let (command, rest) = args.split_first()?;
    let handler: fn(&Path, &[String]) -> Result<i32> = match command.as_str() {
        "crate-graph" => crate_graph::run,
        "crate-table" => crate_table::run,
        "docs-check" => docs_check::run,
        "docs-move" => docs_move::run,
        "census-slots" => census_slots::run,
        "features-match" => features_match::run,
        "import-check" => import_check::run,
        "device" => device::run,
        "studio-docs" => studio_docs::run,
        "studio-tour" => studio_tour::run,
        "studio-match" => studio_tour::run_match,
        _ => return None,
    };
    let code = match docs_check::repo_root().and_then(|root| handler(&root, rest)) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("xtask: {e:#}");
            2
        }
    };
    Some(code)
}

fn run(o: &Opts) -> Result<bool> {
    if o.command == "help" {
        print!("{USAGE}");
        return Ok(true);
    }
    let ws = load_workspace()?;
    match o.command.as_str() {
        "test" => cmd_test(&ws, o),
        "check" => cmd_check(&ws, o),
        "affected" => cmd_affected(&ws, o),
        "tags-gen" => cmd_tags_gen(&ws, o),
        "prune" => cmd_prune(&ws, o),
        c => bail!("unknown command {c}\n\n{USAGE}"),
    }
}

fn load_workspace() -> Result<Workspace> {
    let mut c = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    c.args(["metadata", "--no-deps", "--format-version", "1", "--offline"]);
    let (ok, out) = proc::output(&mut c)?;
    if !ok {
        bail!("cargo metadata failed");
    }
    Workspace::from_metadata(&out)
}

/// The packages to work on, and what the branch changed.
struct Selection {
    packages: BTreeSet<String>,
    outside: OutsideInputs,
    affected: Option<Affected>,
    files: Vec<String>,
}

fn select(ws: &Workspace, o: &Opts) -> Result<Selection> {
    let need_ledger = o.command == "test" && !o.no_ledger;
    if !o.packages.is_empty() {
        let unknown: Vec<&String> = o.packages.iter().filter(|p| !ws.packages.contains_key(*p)).collect();
        if !unknown.is_empty() {
            bail!("no such package: {}", unknown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "));
        }
        // Explicit selection only needs a scan for ledger keys. Only the test
        // closure can contribute readers, even if they name files elsewhere.
        let packages = o.packages.iter().cloned().collect();
        let outside = if need_ledger {
            let members = ws.test_members(&packages);
            let dirs: Vec<_> = members.iter().map(|m| ws.packages[m].dir.as_str()).collect();
            ws.outside_inputs(git::outside_grep(&ws.root, &dirs)?.lines())
        } else {
            OutsideInputs::new()
        };
        return Ok(Selection { packages, outside, affected: None, files: Vec::new() });
    }
    let outside = if o.all && !need_ledger {
        OutsideInputs::new()
    } else {
        ws.outside_inputs(git::outside_grep(&ws.root, &[])?.lines())
    };
    if o.all {
        // The changed files only decide whether the web checks run.
        let files = git::changed_files(&ws.root, &o.base).unwrap_or_default();
        let mut packages: BTreeSet<String> = ws.packages.keys().cloned().collect();
        for p in &o.exclude {
            if !packages.remove(p) {
                bail!("--exclude: no such package: {p}");
            }
        }
        if let Some((k, n)) = o.shard {
            let size = |p: &String| rust_bytes(&ws.root.join(&ws.packages[p].dir));
            let sizes = packages.iter().map(|p| (p.clone(), size(p))).collect();
            packages = shards(sizes, n).swap_remove(k - 1);
        }
        return Ok(Selection { packages, outside, affected: None, files });

    }
    let files = git::changed_files(&ws.root, &o.base)?;
    let affected = ws.affected(&files, &outside);
    Ok(Selection { packages: affected.test.clone(), outside, affected: Some(affected), files })
}

/// The bytes of Rust under `dir`, a stand-in for how long it takes to build.
fn rust_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => rust_bytes(&e.path()),
            Ok(_) if e.path().extension().is_some_and(|x| x == "rs") => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// `sizes` in `n` parts of even total size: largest first, each to the
/// lightest part. Every package is in exactly one.
fn shards(mut sizes: Vec<(String, u64)>, n: usize) -> Vec<BTreeSet<String>> {
    sizes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut parts = vec![(0u64, BTreeSet::new()); n];
    for (package, size) in sizes {
        let part = parts.iter_mut().min_by_key(|p| p.0).expect("n is at least 1");
        part.0 += size;
        part.1.insert(package);
    }
    parts.into_iter().map(|p| p.1).collect()
}

fn describe(ws: &Workspace, o: &Opts, sel: &Selection) {

    if !o.packages.is_empty() {
        println!("xtask: {} packages named with -p", sel.packages.len());
        return;
    }
    if o.all {
        let part = o.shard.map_or(String::new(), |(k, n)| format!(", part {k} of {n}"));
        println!("xtask: every package ({}{part})", sel.packages.len());
        return;
    }
    let a = sel.affected.as_ref().expect("set without -p or --all");
    println!(
        "xtask: {} files changed against the merge base with {}; {} packages changed, {} of {} to test",
        sel.files.len(),
        o.base,
        a.why.len(),
        a.test.len(),
        ws.packages.len()
    );
    if let Some(g) = &a.global {
        println!("xtask: {g} changed, which can change every package");
    }
    if !a.unmapped.is_empty() {
        let shown: Vec<&str> = a.unmapped.iter().take(8).map(String::as_str).collect();
        let more = if a.unmapped.len() > 8 { format!(", and {} more", a.unmapped.len() - 8) } else { String::new() };
        println!(
            "xtask: {} changed files belong to no package and no package names them (not tested by cargo): {}{more}",
            a.unmapped.len(),
            shown.join(", ")
        );
    }
}

/// Generate `sim-tags`'s structs from the definitions: `tags`'s `tags_gen`
/// example (docs/engine/sim-tags/tag-store.md). With `--check`, only check the file.
fn cmd_tags_gen(ws: &Workspace, o: &Opts) -> Result<bool> {
    let file = ws.root.join("crates/engine/sim-tags/src/generated.rs");
    let mut c = proc::cargo(&ws.root);
    c.args(["run", "--locked", "-q", "-p", "tags", "--example", "tags_gen", "--"]);
    if o.check {
        c.arg("--check");
    }
    c.arg(&file);
    proc::run(&mut c)
}

fn cmd_affected(ws: &Workspace, o: &Opts) -> Result<bool> {
    let sel = select(ws, o)?;
    if o.why
        && let Some(a) = &sel.affected
    {
        for (p, files) in &a.why {
            let only = if files.iter().all(|(_, t)| *t) { ", its tests only" } else { "" };
            let more = if files.len() > 1 { format!(" and {} more", files.len() - 1) } else { String::new() };
            eprintln!("changed: {p} ({}{more}){only}", files[0].0);
        }
        if let Some(g) = &a.global {
            eprintln!("changed: every package ({g})");
        }
        for f in &a.unmapped {
            eprintln!("unmapped: {f}");
        }
    }
    for p in &sel.packages {
        println!("{p}");
    }
    Ok(true)
}

/// `-p a -p b ...`, or `--workspace` when that is every package.
fn package_args(ws: &Workspace, packages: &BTreeSet<String>) -> Vec<String> {
    if packages.len() == ws.packages.len() {
        return vec!["--workspace".into()];
    }
    packages.iter().flat_map(|p| ["-p".to_owned(), p.clone()]).collect()
}

/// The desktop and host checks of `cli`. Both build into this tree's
/// one target directory, so they run one after the other: two cargo
/// processes on one target only wait on each other's lock.
fn check_commands(ws: &Workspace) -> Vec<(String, Command)> {
    let mut desktop = proc::cargo(&ws.root);
    desktop.args(["check", "--locked", "-p", "cli"]);
    let mut host = proc::cargo(&ws.root);
    host.args(["check", "--locked", "-p", "cli", "--no-default-features", "--features", "host"]);
    vec![("check cli".into(), desktop), ("check cli, host features".into(), host)]
}

/// Studio's web build on the host (docs/apps/studio-web/web-editor.md,
/// "Building it"): `native` off, `web` on. Nothing else compiles that
/// feature set, so a native-only module reached from the shell, the theme
/// or `h2-web` shows here, long before the wasm32 build is tried.
fn studio_web_check(ws: &Workspace) -> (String, Command) {
    let mut c = proc::cargo(&ws.root);
    c.args(["check", "--locked", "-p", "studio", "--no-default-features", "--features", "web"]);
    ("check studio, web features".into(), c)
}

#[derive(Clone, Copy, PartialEq)]
enum Tier {
    Normal,
    Disc,
}

// The Studio archive contains only test harnesses. Keep their inputs
// stable across commits without changing the identity of a playable build
// or overriding a caller's explicit (even partial) build stamp.
fn studio_test_stamp(c: &mut Command, packages: &BTreeSet<String>, has: impl Fn(&str) -> bool) {
    if packages.contains("studio")
        && packages.iter().all(|p| matches!(p.as_str(), "studio" | "studio-director" | "studio-proto"))
        && !["H2_BUILD_SHA", "H2_BUILD_BRANCH", "H2_BUILD_UNIX", "SOURCE_DATE_EPOCH"].into_iter().any(has)
    {
        c.env("H2_BUILD_SHA", "unknown").env("H2_BUILD_BRANCH", "unknown").env("H2_BUILD_UNIX", "0");
    }
}

fn nextest_command(ws: &Workspace, packages: &BTreeSet<String>, tier: Tier, list: bool, o: &Opts) -> Command {
    let filter = o.filter.as_deref();
    let mut c = proc::cargo(&ws.root);
    if tier == Tier::Normal {
        studio_test_stamp(&mut c, packages, |key| std::env::var_os(key).is_some());
    }
    // A named gap logs and carries on in a game; in a test it panics, so a
    // gap never passes (logging::gap, docs/runtime/switches.md `H2_GAPS`).
    c.env("H2_GAPS", "panic");
    if list {
        c.args(["nextest", "list", "--locked", "--profile", "xtask", "--message-format", "json"]);
    } else {
        c.args(["nextest", "run", "--locked", "--profile", "xtask", "--no-fail-fast"]);
        c.arg("--no-tests=warn");
        // A filtered run is a few tests: list each one and show the output
        // the profile keeps for a pass (`success-output`), so a lane sees
        // that its cases ran (the builtin differential's "N cases match").
        if filter.is_some() {
            c.args(["--status-level", "pass", "--final-status-level", "pass"]);
        }
    }
    // Apply the target selection to the cleanup list too. A test name
    // filter alone still builds examples and integration binaries.
    if o.lib {
        c.arg("--lib");
    }
    // nextest ORs repeated `-E`s, so the disc tier's filter is one
    // expression: the caller's filter and not the benches.
    match (tier, filter) {
        (Tier::Disc, Some(f)) => {
            c.args(["--run-ignored", "ignored-only", "-E"]).arg(format!("({f}) & not test(/bench|slow/)"));
        }
        (Tier::Disc, None) => {
            c.args(["--run-ignored", "ignored-only", "-E", "not test(/bench|slow/)"]);
        }
        (Tier::Normal, Some(f)) => {
            c.args(["-E", f]);
        }
        (Tier::Normal, None) => {}
    }
    c.args(package_args(ws, packages));
    c
}

fn doc_packages(ws: &Workspace, packages: &BTreeSet<String>) -> BTreeSet<String> {
    packages.iter().filter(|p| ws.packages[*p].doctests).cloned().collect()
}

fn doc_command(ws: &Workspace, packages: &BTreeSet<String>) -> Command {
    let mut c = proc::cargo(&ws.root);
    c.args(["test", "--locked", "--doc"]);
    for p in packages {
        c.args(["-p", p]);
    }
    c
}

/// The disc tier's `cargo test` steps: (label, package, cargo arguments,
/// extra environment). Each runs when its package is being tested.
const DISC_STEPS: &[(&str, &str, &[&str], &[(&str, &str)])] = &[
    ("lift oracle", "lift", &["test", "--locked", "-p", "lift", "--features", "oracle-fixtures", "--test", "oracle"], &[]),
    // It runs the engine's unit tests too, and those expect a named gap to panic, as under nextest.
    (
        "engine differentials",
        "engine",
        &["test", "--locked", "-p", "engine", "--features", "differential"],
        &[("H2_GAPS", "panic")],
    ),
    (
        "native-render differentials",
        "native-render",
        &["test", "--locked", "-p", "native-render", "--features", "differential"],
        &[],
    ),
    ("runtime on flat RAM", "runtime", &["test", "--locked", "-p", "runtime"], &[("H2_EMIT_FLAT_RAM", "1"), ("H2_FLAT_RAM", "1")]),
    // An unmapped access carries on by default (runtime ffi/unmapped.rs); the fault tests expect the stop.
    (
        "emit on flat RAM",
        "emit",
        &[
            "test", "--locked", "-p", "emit", "--test", "fast_copy", "--test", "perf", "--test", "differential", "--test",
            "second_executor",
        ],
        &[("H2_EMIT_FLAT_RAM", "1"), ("H2_GAPS", "panic")],
    ),
];

/// The disc variables to set: each one unset in `env` whose file is in
/// `disc`. `fixtures` are the oracle's `.jsonl` files found there.
fn disc_env(
    disc: Option<&Path>,
    env: impl Fn(&str) -> Option<String>,
    exists: impl Fn(&Path) -> bool,
    fixtures: &[PathBuf],
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(disc) = disc else { return out };
    for (var, file) in [("H2_XBE", "default.xbe"), ("H2_DISC", "halo2.iso"), ("H1_ISO", "halo1.iso")] {
        let path = disc.join(file);
        if env(var).is_none() && exists(&path) {
            out.insert(var.to_owned(), path.to_string_lossy().into_owned());
        }
    }
    if env("H2_ORACLE_FIXTURES").is_none() && !fixtures.is_empty() {
        let joined: Vec<String> = fixtures.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        out.insert("H2_ORACLE_FIXTURES".into(), joined.join(":"));
    }
    out
}

/// The oracle fixture files in `disc/oracle/`, sorted.
fn oracle_fixtures(disc: Option<&Path>) -> Vec<PathBuf> {
    let Some(dir) = disc.map(|d| d.join("oracle")) else { return Vec::new() };
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    out.sort();
    out
}

fn web_commands(ws: &Workspace) -> Vec<(String, Command)> {
    let web = ws.root.join("web");
    let bun = |args: &[&str]| {
        let mut c = Command::new("bun");
        c.current_dir(&web).args(args);
        c
    };
    let mut out = Vec::new();
    if !web.join("node_modules").is_dir() {
        out.push(("web: bun install".to_owned(), bun(&["install", "--frozen-lockfile"])));
    }
    out.push(("web: bun test".to_owned(), bun(&["test"])));
    out.push(("web: typecheck".to_owned(), bun(&["run", "typecheck"])));
    out
}

/// What became of each step, for the final lines.
struct Steps(Vec<(String, &'static str, String)>);

impl Steps {
    fn add(&mut self, label: impl Into<String>, ok: bool, detail: impl Into<String>) {
        self.0.push((label.into(), if ok { "PASS" } else { "FAIL" }, detail.into()));
    }
    fn note(&mut self, label: impl Into<String>, status: &'static str, detail: impl Into<String>) {
        self.0.push((label.into(), status, detail.into()));
    }
    fn ok(&self) -> bool {
        self.0.iter().all(|(_, s, _)| *s != "FAIL")
    }
    fn print(&self) {
        let width = self.0.iter().map(|(l, _, _)| l.len()).max().unwrap_or(0);
        println!();
        for (label, status, detail) in &self.0 {
            let sep = if detail.is_empty() { "" } else { "  " };
            println!("xtask: {label:width$}  {status:10}{sep}{detail}");
        }
        println!("xtask: {}", if self.ok() { "PASSED" } else { "FAILED" });
    }
}

/// One nextest run: its exit status, and the tests it ran and skipped.
struct NextestRun {
    ok: bool,
    cases: Option<Vec<report::Case>>,
    skipped: Option<BTreeMap<String, usize>>,
    /// The run's own test executables, stale ones and debug-info leftovers
    /// deleted after the run, and the bytes freed.
    pruned: (usize, u64),
    /// Superseded workspace-crate units deleted after the run.
    superseded: superseded::Outcome,
}

// Listing invokes Cargo again and can rebuild the test binaries. Hosted
// runners discard the workspace and nextest already reports the total skipped.
fn list_for_cleanup() -> bool {
    std::env::var_os("GITHUB_ACTIONS").is_none()
}

/// `drop` deletes the run's own executables after it (`prune::drop_ran`);
/// a run another tier follows keeps them for it.
fn run_nextest(
    ws: &Workspace, packages: &BTreeSet<String>, tier: Tier, env: &BTreeMap<String, String>, o: &Opts, drop: bool,
) -> Result<NextestRun> {
    // The xtask profile's JUnit report (.config/nextest.toml). nextest's
    // store is `target/nextest` under the workspace root whatever
    // CARGO_TARGET_DIR says.
    let junit = ws.root.join("target/nextest/xtask/junit.xml");
    let _ = std::fs::remove_file(&junit);
    let mut c = nextest_command(ws, packages, tier, false, o);
    c.envs(env);
    let ok = proc::run(&mut c)?;
    let cases = match std::fs::read_to_string(&junit) {
        Ok(text) => Some(report::junit_cases(&xml::parse(&text).with_context(|| format!("reading {}", junit.display()))?)),
        Err(_) => None,
    };
    let mut skipped = None;
    let mut pruned = (0, 0);
    let mut dropped = superseded::Outcome::default();
    if cases.is_some() && list_for_cleanup() {
        let mut l = nextest_command(ws, packages, tier, true, o);
        l.envs(env);
        if let Ok((true, out)) = proc::output(&mut l)
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&out)
        {
            skipped = Some(report::skipped_from_list(&v));
            let binaries = prune::binaries_from_list(&v);
            pruned = prune::prune(&binaries);
            dropped = prune_superseded(ws, &binaries);
            if drop {
                let (n, b) = prune::drop_ran(&binaries);
                pruned = (pruned.0 + n, pruned.1 + b);
            }
        }
    }
    Ok(NextestRun { ok, cases, skipped, pruned, superseded: dropped })
}

/// Deletes the superseded workspace-crate units (`superseded.rs`) of the
/// profile directories the run's executables are in, under cargo's lock.
fn prune_superseded(ws: &Workspace, binaries: &[PathBuf]) -> superseded::Outcome {
    let packages: BTreeSet<String> = ws.packages.keys().cloned().collect();
    let keep = superseded::keep_hashes(binaries);
    let profiles: BTreeSet<PathBuf> =
        binaries.iter().filter_map(|b| Some(b.parent()?.parent()?.to_owned())).filter(|p| p.join(".fingerprint").is_dir()).collect();
    let mut out = superseded::Outcome::default();
    for p in profiles {
        out.merge(superseded::prune_profile(&p, &packages, &keep, false, superseded::Retention::Normal));
    }
    out
}

/// `cargo xtask prune [--dry-run] [TARGET]`: the superseded workspace-crate
/// units of every profile directory in the target directory.
fn cmd_prune(ws: &Workspace, o: &Opts) -> Result<bool> {
    if o.builds {
        return builds::cmd(ws, o.target.as_deref(), o.dry_run);
    }
    let target = match &o.target {
        Some(t) => t.clone(),
        None => ws.target_directory(),
    };
    let profiles = superseded::profile_dirs(&target);
    if profiles.is_empty() {
        bail!("{} has no profile directory with a .fingerprint", target.display());
    }
    let packages: BTreeSet<String> = ws.packages.keys().cloned().collect();
    let retention = if o.compact { superseded::Retention::Compact } else { superseded::Retention::Normal };
    let (total, files, inc) = sweep::sweep(&target, &packages, o.dry_run, retention);
    println!("{}: {} superseded units, {} other entries ({} MiB), {} MiB of idle incremental", target.display(), total.units, files.entries, files.bytes >> 20, inc >> 20);
    let mut top: Vec<(&String, &(usize, u64))> = total.by_package.iter().collect();
    top.sort_by_key(|e| std::cmp::Reverse(e.1.1));
    for (name, (n, b)) in top.into_iter().take(12) {
        println!("  {name:<28} {n:>5} units {:>8} MiB", b >> 20);
    }
    for p in &total.busy {
        println!("skipped {}: cargo holds its build lock", p.display());
    }
    let verb = if o.dry_run { "would free" } else { "freed" };
    println!(
        "{verb} {} MiB in {} superseded units ({} MiB of files; the rest is hard-linked elsewhere), {} MiB in {} other entries, {} MiB of incremental",
        total.freed >> 20, total.units, total.bytes >> 20, files.bytes >> 20, files.entries, inc >> 20
    );
    Ok(true)
}

/// Adds a `cargo test` run's blocks to `summary` under `package_of`.
fn add_libtest(summary: &mut Summary, blocks: &[report::LibtestBlock], prefix: &str, package_of: impl Fn(&report::LibtestBlock) -> String) {
    for b in blocks {
        if b.passed + b.failed + b.ignored == 0 && b.failures.is_empty() {
            continue;
        }
        // A doctest count cannot fill in an unknown nextest skip count.
        let s = summary.entry(package_of(b)).or_insert_with(|| report::PackageSummary {
            skipped: Some(0),
            ..Default::default()
        });
        s.passed += b.passed;
        s.failed += b.failed.max(b.failures.len());
        if let Some(skipped) = &mut s.skipped {
            *skipped += b.ignored;
        }
        for (name, out) in &b.failures {
            s.failures.push((format!("{prefix}{name}"), out.clone()));
        }
    }
}

/// `--failed`: the last run's failed tests as a filterset and their
/// packages, from the JUnit report the run left.
fn last_failed(ws: &Workspace) -> Result<Option<(String, Vec<String>)>> {
    let junit = ws.root.join("target/nextest/xtask/junit.xml");
    let text = std::fs::read_to_string(&junit).with_context(|| format!("--failed reads {}", junit.display()))?;
    let cases = report::junit_cases(&xml::parse(&text).with_context(|| format!("reading {}", junit.display()))?);
    Ok(failed_filter(&cases))
}

fn failed_filter(cases: &[report::Case]) -> Option<(String, Vec<String>)> {
    let failed: Vec<_> = cases.iter().filter(|c| c.failed).collect();
    if failed.is_empty() {
        return None;
    }
    let filter = failed.iter().map(|c| format!("(package({}) & test(={}))", c.package, c.name)).collect::<Vec<_>>().join(" | ");
    let packages: BTreeSet<String> = failed.iter().map(|c| c.package.clone()).collect();
    Some((filter, packages.into_iter().collect()))
}

fn cmd_test(ws: &Workspace, o: &Opts) -> Result<bool> {
    let mut o = o.clone();
    if o.failed {
        let Some((filter, packages)) = last_failed(ws)? else {
            println!("xtask: the last run had no failed test");
            return Ok(true);
        };
        println!("xtask: rerunning the last run's failed tests in {}", packages.join(", "));
        o.filter = Some(filter);
        o.packages = packages;
    }
    // A filtered run proves only some tests: no ledger, no doctests.
    if o.filter.is_some() {
        o.no_ledger = true;
    }
    let o = &o;
    let sel = select(ws, o)?;
    describe(ws, o, &sel);
    let web = o.web || sel.files.iter().any(|f| f.starts_with("web/"));

    // The ledger: packages that passed before with the same inputs.
    let command = "nextest run --profile xtask; test --doc";
    let mut keys = BTreeMap::new();
    let mut ledgered = Vec::new();
    let ledger_dir = ledger::dir();
    let mut to_run = sel.packages.clone();
    if !o.no_ledger && !sel.packages.is_empty() {
        let inputs = ledger::read_inputs(ws, &sel.outside, &sel.packages, command)?;
        for p in &sel.packages {
            let Some(text) = ledger::key_text(ws, &sel.outside, &inputs, p) else { continue };
            let key = ledger::hash(&text);
            if ledger::passed(&ledger_dir, &key) {
                ledgered.push(p.clone());
                to_run.remove(p);
            }
            keys.insert(p.clone(), key);
        }
        if !ledgered.is_empty() {
            println!("xtask: {} packages passed before with the same inputs (ledger {})", ledgered.len(), ledger_dir.display());
        }
    }

    let mut checks = if sel.packages.contains("cli") { check_commands(ws) } else { Vec::new() };
    if sel.packages.contains("studio") {
        checks.push(studio_web_check(ws));
    }
    let docs = if o.lib || o.filter.is_some() { BTreeSet::new() } else { doc_packages(ws, &to_run) };
    let disc_dir = git::disc_dir(&ws.root);
    let fixtures = oracle_fixtures(disc_dir.as_deref());
    let disc_vars = disc_env(disc_dir.as_deref(), |v| std::env::var(v).ok(), Path::exists, &fixtures);
    let have = |var: &str| std::env::var_os(var).is_some() || disc_vars.contains_key(var);
    let disc_steps: Vec<_> = DISC_STEPS.iter().filter(|s| o.disc && !o.lib && sel.packages.contains(s.1)).collect();
    let webs = if web { web_commands(ws) } else { Vec::new() };

    if o.dry_run {
        println!("xtask: packages to test ({}):", to_run.len());
        for p in &to_run {
            println!("  {p}");
        }
        println!("xtask: commands:");
        for (_, c) in &checks {
            println!("  {}", proc::show(c));
        }
        if !to_run.is_empty() {
            println!("  {}", proc::show(&nextest_command(ws, &to_run, Tier::Normal, false, o)));
            if list_for_cleanup() {
                println!("  {}", proc::show(&nextest_command(ws, &to_run, Tier::Normal, true, o)));
            }
        }
        if !docs.is_empty() {
            println!("  {}", proc::show(&doc_command(ws, &docs)));
        }
        if o.disc && !sel.packages.is_empty() {
            let mut c = nextest_command(ws, &sel.packages, Tier::Disc, false, o);
            c.envs(&disc_vars);
            println!("  {}", proc::show(&c));
            for (_, _, args, env) in &disc_steps {
                let mut c = proc::cargo(&ws.root);
                c.args(*args).envs(&disc_vars).envs(env.iter().copied());
                println!("  {}", proc::show(&c));
            }
            if !have("H2_XBE") {
                println!("xtask: no disc (no default.xbe in disc/ and no H2_XBE): the disc tier would fail");
            }
        }
        for (_, c) in &webs {
            println!("  {}   (beside the Rust tests)", proc::show(c));
        }
        return Ok(true);
    }

    let mut steps = Steps(Vec::new());

    // The web app's checks run beside everything else, their output held
    // until they finish so it does not interleave with cargo's.
    let web_thread = (!webs.is_empty()).then(|| {
        std::thread::spawn(move || {
            let mut results = Vec::new();
            for (label, cmd) in webs {
                let shown = proc::show(&cmd);
                let r = proc::run_merged(cmd, false);
                let failed = !matches!(r, Ok((true, _)));
                results.push((label, shown, r.map_err(|e| format!("{e:#}"))));
                if failed {
                    break;
                }
            }
            results
        })
    });

    if checks.is_empty() {
        steps.note("check cli", "NOT NEEDED", "cli is not affected");
    }
    for (label, mut c) in checks {
        let ok = proc::run(&mut c)?;
        steps.add(label, ok, "");
    }

    let mut summary = Summary::new();
    // Whether every failure of the runs is a failed test the summary names
    // (not a build error): only then are the other packages' passes real.
    let mut explained = true;
    if to_run.is_empty() {
        steps.note("tests", if ledgered.is_empty() { "NOT NEEDED" } else { "LEDGER" }, "no package to run");
    } else {
        // With --disc the normal tier gets the disc too: its differentials
        // read `H2_XBE` and pass vacuously without it.
        let normal_env = if o.disc { disc_vars.clone() } else { BTreeMap::new() };
        let r = run_nextest(ws, &to_run, Tier::Normal, &normal_env, o, !o.disc)?;
        if r.pruned.0 > 0 {
            let (n, b) = r.pruned;
            steps.note("prune", "DONE", format!("{n} test executables and debug leftovers, {} MiB", b >> 20));
        }
        if r.superseded.units > 0 {
            let s = &r.superseded;
            steps.note("prune", "DONE", format!("{} superseded workspace units, {} MiB", s.units, s.freed >> 20));
        }
        match &r.cases {
            Some(cases) => {
                add_cases(&mut summary, cases, r.skipped.as_ref());
                let failed = cases.iter().filter(|c| c.failed).count();
                explained = r.ok || failed > 0;
                let detail = format!("{} tests in {} packages, {failed} failed", cases.len(), to_run.len());
                if !explained {
                    steps.add("tests", false, format!("{detail}; nextest exited nonzero anyway (see above)"));
                } else {
                    steps.add("tests", failed == 0 && r.ok, detail);
                }
            }
            None => {
                explained = false;
                steps.add("tests", false, "nextest ran no tests: a build error, or cargo-nextest is missing (see above)");
            }
        }
    }

    let mut doc_explained = true;
    if !docs.is_empty() {
        let (ok, out) = proc::run_merged(doc_command(ws, &docs), true)?;
        let blocks = report::parse_libtest(&out);
        let by_lib: BTreeMap<String, String> =
            ws.packages.iter().filter_map(|(n, p)| p.lib_name.clone().map(|l| (l, n.clone()))).collect();
        let doc_blocks: Vec<_> = blocks.into_iter().filter(|b| b.doc).collect();
        add_libtest(&mut summary, &doc_blocks, "doc: ", |b| by_lib.get(&b.header).cloned().unwrap_or_else(|| b.header.clone()));
        let failed: usize = doc_blocks.iter().map(|b| b.failed.max(b.failures.len())).sum();
        doc_explained = ok || failed > 0;
        steps.add("doctests", ok, format!("{} packages, {failed} failed", docs.len()));
    }

    print!("{}", report::render("tests, per package", &summary, &ledgered));

    // Record the passes: each package with no failure, from runs whose
    // every failure is accounted for.
    if !o.no_ledger && explained && doc_explained {
        let head = git::git(&ws.root, &["rev-parse", "--short=12", "HEAD"]).unwrap_or_default();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        for p in &to_run {
            let Some(key) = keys.get(p) else { continue };
            if summary.get(p).is_none_or(|s| s.failed == 0) {
                let note = format!("{p} passed at unix {now}, commit {}, in {}\n", head.trim(), ws.root.display());
                ledger::record(&ledger_dir, key, &note)?;
            }
        }
    }

    if o.disc {
        disc_tier(ws, &sel.packages, &disc_vars, &disc_steps, &have, o, &mut steps)?;
    }

    if let Some(t) = web_thread {
        let results = t.join().map_err(|_| anyhow::anyhow!("the web thread panicked"))?;
        for (label, shown, r) in results {
            println!("\n$ {shown}");
            match r {
                Ok((ok, out)) => {
                    print!("{out}");
                    steps.add(label, ok, "");
                }
                Err(e) => steps.add(label, false, e),
            }
        }
    } else if !o.web {
        steps.note("web", "NOT NEEDED", "web/ did not change (--web runs it)");
    }

    steps.print();
    Ok(steps.ok())
}

type DiscStep = (&'static str, &'static str, &'static [&'static str], &'static [(&'static str, &'static str)]);

/// Whether every package has a disc step of its own, so a nextest run of
/// ignored tests that finds none leaves nothing unrun.
fn disc_steps_cover(packages: &BTreeSet<String>, disc_steps: &[&DiscStep]) -> bool {
    packages.iter().all(|p| disc_steps.iter().any(|s| s.1 == p))
}

fn disc_tier(
    ws: &Workspace,
    packages: &BTreeSet<String>,
    disc_vars: &BTreeMap<String, String>,
    disc_steps: &[&DiscStep],
    have: &dyn Fn(&str) -> bool,
    o: &Opts,
    steps: &mut Steps,
) -> Result<()> {
    let filter = o.filter.as_deref();
    // An empty package list would be the whole workspace to nextest.
    if packages.is_empty() {
        steps.note("disc tier", "NOT NEEDED", "no package to test");
        return Ok(());
    }
    if !have("H2_XBE") {
        steps.add("disc tier", false, "no disc: put default.xbe (and the ISOs) in disc/, or set H2_XBE");
        return Ok(());
    }
    let mut summary = Summary::new();
    let r = run_nextest(ws, packages, Tier::Disc, disc_vars, o, true)?;
    match &r.cases {
        Some(cases) if !cases.is_empty() => {
            add_cases(&mut summary, cases, r.skipped.as_ref());
            let failed = cases.iter().filter(|c| c.failed).count();
            steps.add("disc tests", r.ok && failed == 0, format!("{} tests, {failed} failed", cases.len()));
        }
        _ if !r.ok => steps.add("disc tests", false, "nextest failed before running a disc test"),
        _ if filter.is_some() => steps.note("disc tests", "NOT NEEDED", "no ignored test matches the filter"),
        _ if disc_steps_cover(packages, disc_steps) => steps.note(
            "disc tests",
            "NOT NEEDED",
            "no ignored test in the selected packages; their disc steps below run the disc tests",
        ),
        _ => steps.add("disc tests", false, "no disc test ran; a disc tier that runs nothing proves nothing"),
    }
    // A filtered run proves its own tests; the whole-package disc steps
    // (the lift oracle, the map suites) run unfiltered, so they wait for an
    // unfiltered run.
    // A filter of one `test(name)` also runs inside the cargo-test disc steps (a
    // differential behind its package's feature) as libtest's name filter, ignored
    // tests included; any other filterset waits for an unfiltered run.
    let name = filter.and_then(single_test_name);
    if filter.is_some() && name.is_none() {
        if !disc_steps.is_empty() {
            steps.note("disc steps", "SKIPPED", "a filtered run; run without -E (or with one test(name)) for them");
        }
        return Ok(());
    }
    for (label, package, args, env) in disc_steps {
        if name.is_some() && *package == "lift" {
            continue;
        }
        if *package == "lift" && !have("H2_ORACLE_FIXTURES") {
            steps.add(*label, false, "no fixtures: set H2_ORACLE_FIXTURES, or put the .jsonl files in disc/oracle/");
            continue;
        }
        let mut c = proc::cargo(&ws.root);
        c.args(*args).envs(disc_vars).envs(env.iter().copied());
        if let Some(name) = name {
            c.args(["--", name, "--include-ignored"]);
        }
        let (ok, out) = proc::run_merged(c, true)?;
        let blocks = report::parse_libtest(&out);
        let ran: usize = blocks.iter().map(|b| b.passed + b.failed).sum();
        add_libtest(&mut summary, &blocks, &format!("{label}: "), |_| (*package).to_owned());
        if ran == 0 {
            steps.add(*label, false, "ran no tests");
        } else {
            steps.add(*label, ok, format!("{ran} tests"));
        }
    }
    print!("{}", report::render("disc tier, per package", &summary, &[]));
    Ok(())
}

/// The name in a filterset that is exactly `test(name)` (a plain name, no
/// operators), for libtest's filter.
fn single_test_name(filter: &str) -> Option<&str> {
    let inner = filter.trim().strip_prefix("test(")?.strip_suffix(')')?;
    let plain = !inner.is_empty() && inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':');
    plain.then_some(inner)
}

fn cmd_check(ws: &Workspace, o: &Opts) -> Result<bool> {
    let files = git::changed_files(&ws.root, &o.base)?;
    let docs: Vec<String> = files
        .iter()
        .filter(|f| f.starts_with("docs/") && f.ends_with(".md") && ws.root.join(f).is_file())
        .cloned()
        .collect();
    // The repository checks are this binary's own commands.
    let exe = std::env::current_exe().context("could not find the xtask binary")?;
    let repo = |args: &[&str]| {
        let mut c = Command::new(&exe);
        c.current_dir(&ws.root).args(args);
        c
    };
    let mut cmds = check_commands(ws);
    cmds.push(studio_web_check(ws));
    cmds.push(("crate rules".into(), repo(&["crate-graph", "layers", "--check"])));
    cmds.push(("crate table".into(), repo(&["crate-table", "--check"])));
    cmds.push(("studio docs".into(), repo(&["studio-docs", "--check"])));
    if !docs.is_empty() {
        let mut args = vec!["docs-check"];
        args.extend(docs.iter().map(String::as_str));
        cmds.push((format!("docs check ({} changed)", docs.len()), repo(&args)));
    }
    if o.dry_run {
        for (_, c) in &cmds {
            println!("  {}", proc::show(c));
        }
        return Ok(true);
    }
    let mut steps = Steps(Vec::new());
    for (label, mut c) in cmds {
        let ok = proc::run(&mut c)?;
        steps.add(label, ok, "");
    }
    if docs.is_empty() {
        steps.note("docs check", "NOT NEEDED", format!("no doc changed against {}", o.base));
    }
    steps.print();
    Ok(steps.ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn only_unstamped_studio_suites_get_a_fixed_revision() {
        let stamp = |names: &str, supplied: &str| {
            let mut c = Command::new("cargo");
            studio_test_stamp(&mut c, &args(names).into_iter().collect(), |key| key == supplied);
            proc::show(&c)
        };
        let fixed = "H2_BUILD_BRANCH=unknown H2_BUILD_SHA=unknown H2_BUILD_UNIX=0 cargo";
        assert_eq!(stamp("studio", ""), fixed);
        assert_eq!(stamp("studio studio-proto studio-director", ""), fixed);
        assert_eq!(stamp("studio-director", ""), "cargo");
        assert_eq!(stamp("studio cli", ""), "cargo");
        for key in ["H2_BUILD_SHA", "H2_BUILD_BRANCH", "H2_BUILD_UNIX", "SOURCE_DATE_EPOCH"] {
            assert_eq!(stamp("studio", key), "cargo");
        }
    }

    #[test]
    fn a_package_with_only_a_disc_step_has_no_ignored_tests_to_run() {
        let steps: Vec<&DiscStep> = DISC_STEPS.iter().collect();
        let set = |p: &[&str]| p.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<String>>();
        assert!(disc_steps_cover(&set(&["engine"]), &steps));
        assert!(!disc_steps_cover(&set(&["engine", "no-such-package"]), &steps));
        assert!(!disc_steps_cover(&set(&["engine"]), &[]));
    }

    #[test]
    fn shards_hold_every_package_once_and_even_out() {
        let sizes: Vec<_> = (0..23u64).map(|i| (format!("p{i}"), i * 10)).collect();
        let parts = shards(sizes.clone(), 4);
        let mut all: Vec<_> = parts.iter().flatten().cloned().collect();
        all.sort();
        let mut want: Vec<_> = sizes.iter().map(|s| s.0.clone()).collect();
        want.sort();
        assert_eq!(all, want);
        let load = |p: &BTreeSet<String>| sizes.iter().filter(|s| p.contains(&s.0)).map(|s| s.1).sum::<u64>();
        let loads: Vec<_> = parts.iter().map(load).collect();
        assert!(loads.iter().max().unwrap() - loads.iter().min().unwrap() <= 60, "{loads:?}");
        assert_eq!(parse_args(&args("test --all --shard 2/4")).unwrap().shard, Some((2, 4)));
        assert_eq!(parse_args(&args("test --all --exclude a,b")).unwrap().exclude, ["a", "b"]);
        for bad in ["test --exclude a", "test --all --shard 0/4", "test --all --shard 5/4", "test --all --shard 2", "test --shard 1/2"] {
            assert!(parse_args(&args(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn parses_the_command_line() {

        let o = parse_args(&args("test --base master -p a,b --package c --disc --dry-run")).unwrap();
        assert_eq!(o.command, "test");
        assert_eq!(o.base, "master");
        assert_eq!(o.packages, vec!["a", "b", "c"]);
        assert!(o.disc && o.dry_run && !o.web && !o.all);
        let o = parse_args(&args("affected --base=HEAD~3 --why")).unwrap();
        assert_eq!((o.command.as_str(), o.base.as_str(), o.why), ("affected", "HEAD~3", true));
        let o = parse_args(&args("prune --dry-run /t/target")).unwrap();
        assert_eq!((o.command.as_str(), o.dry_run, o.target), ("prune", true, Some(PathBuf::from("/t/target"))));
        assert_eq!(parse_args(&args("prune --target /t/x")).unwrap().target, Some(PathBuf::from("/t/x")));
        assert_eq!(parse_args(&args("prune --target /t/x")).unwrap().target, Some(PathBuf::from("/t/x")));
        assert_eq!(parse_args(&args("prune")).unwrap().target, None);
        assert!(parse_args(&args("prune /a /b")).is_err());
        assert!(parse_args(&args("prune --compact --dry-run")).unwrap().compact);
        assert!(parse_args(&args("prune --compact --builds")).is_err());
        assert!(parse_args(&args("test --compact")).is_err());
        assert_eq!(parse_args(&[]).unwrap().command, "help");
        assert!(parse_args(&args("test --frobnicate")).is_err());
        assert!(parse_args(&args("test --base")).is_err());
    }

    #[test]
    fn library_selection_applies_to_both_tiers_and_cleanup() {
        let ws = Workspace::from_metadata(r#"{"workspace_root":"/w","packages":[]}"#).unwrap();
        let packages = BTreeSet::from(["boot".to_owned()]);
        let selected = parse_args(&args("test --lib --disc -E test(profile)")).unwrap();
        let default = parse_args(&args("test --disc -E test(profile)")).unwrap();
        assert!(selected.lib && selected.no_ledger);
        assert!(parse_args(&args("test --failed --lib")).is_err());
        assert!(parse_args(&args("check --lib")).is_err());
        for tier in [Tier::Normal, Tier::Disc] {
            for list in [true, false] {
                let command = |o| nextest_command(&ws, &packages, tier, list, o);
                let lib = command(&selected);
                assert_eq!(lib.get_args().filter(|a| *a == "--lib").count(), 1);
                assert!(lib.get_args().filter(|a| *a != "--lib").eq(command(&default).get_args()));
            }
        }
    }

    #[test]
    fn a_filter_and_failed_parse() {
        let o = parse_args(&args("test -E test(mailbox) --failed")).unwrap();
        assert_eq!(o.filter.as_deref(), Some("test(mailbox)"));
        assert!(o.failed);
        assert_eq!(parse_args(&args("test --filter=test(a)")).unwrap().filter.as_deref(), Some("test(a)"));
    }

    #[test]
    fn the_failed_filter_names_each_failed_test_in_its_package() {
        let case = |package: &str, name: &str, failed| report::Case {
            package: package.into(),
            name: name.into(),
            secs: 0.0,
            failed,
            output: String::new(),
        };
        assert!(failed_filter(&[case("a", "x", false)]).is_none());
        let (filter, packages) =
            failed_filter(&[case("game", "m::t", true), case("game", "ok", false), case("boot", "r::u", true)]).unwrap();
        assert_eq!(filter, "(package(game) & test(=m::t)) | (package(boot) & test(=r::u))");
        assert_eq!(packages, ["boot", "game"]);
    }

    #[test]
    fn disc_variables_come_from_the_disc_directory_when_unset() {
        let disc = Path::new("/d");
        let fixtures = vec![PathBuf::from("/d/oracle/a.jsonl"), PathBuf::from("/d/oracle/b.jsonl")];
        let env = |v: &str| (v == "H1_ISO").then(|| "/mine/halo1.iso".to_owned());
        let exists = |p: &Path| p != Path::new("/d/halo2.iso");
        let got = disc_env(Some(disc), env, exists, &fixtures);
        assert_eq!(got.get("H2_XBE").map(String::as_str), Some("/d/default.xbe"));
        assert_eq!(got.get("H2_DISC"), None, "no file");
        assert_eq!(got.get("H1_ISO"), None, "already set");
        assert_eq!(got.get("H2_ORACLE_FIXTURES").map(String::as_str), Some("/d/oracle/a.jsonl:/d/oracle/b.jsonl"));
        assert!(disc_env(None, |_| None, |_| true, &fixtures).is_empty());
    }

    #[test]
    fn doctest_blocks_count_per_package() {
        let blocks = vec![
            report::LibtestBlock { header: "live_server".into(), doc: true, passed: 2, ignored: 1, ..Default::default() },
            report::LibtestBlock {
                header: "tags".into(),
                doc: true,
                passed: 1,
                failed: 1,
                failures: vec![("src/lib.rs - f (line 3)".into(), "boom".into())],
                ..Default::default()
            },
            report::LibtestBlock { header: "empty".into(), doc: true, ..Default::default() },
        ];
        let mut summary = Summary::new();
        add_libtest(&mut summary, &blocks, "doc: ", |b| b.header.replace('_', "-"));
        assert_eq!(summary["live-server"].passed, 2);
        assert_eq!(summary["live-server"].skipped, Some(1));
        assert_eq!(summary["tags"].failed, 1);
        assert_eq!(summary["tags"].failures[0].0, "doc: src/lib.rs - f (line 3)");
        assert!(!summary.contains_key("empty"));
    }
}
