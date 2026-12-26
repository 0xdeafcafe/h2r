//! `cargo xtask crate-graph`: measure the workspace's crate graph
//! (docs/dev/crate-structure.md). Reads the manifests with `manifests` and
//! the source files; cargo is not run and nothing is built.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Result, bail};
use regex::Regex;

use crate::manifests::{self, Pkg, Rules};

pub const USAGE: &str = "\
cargo xtask crate-graph <command>

  sizes
      One row per crate: lines of Rust, files, internal dependencies out and
      in, the rebuild cone, integration test binaries.
  closure <package> [--features a,b] [--default]
      The workspace crates a build of <package> compiles with those features:
      `closure cli --features host` is the host-only build.
  modules <crate>/src [--closed a,b,c]
      The module graph inside one crate: for each top-level module, the other
      top-level modules it names through `crate::`. With --closed, list every
      reference that leaves the given set and exit 1 if there is one: the
      readiness check before that set moves to its own crate.
  game-split [--check]
      The `game` crate's split (target crates by module name, scanning
      crates/extensions/game*/src and crates/games/h1-runtime/src): every
      reference between target crates the layering refuses, minus the
      allowlist of open breaks, printed per break. --check exits 1 on a
      refused reference no break explains, or on a break whose edges are gone
      (remove its entry).
  layers [--check]
      Each domain's crates, and every dependency the domain rules in
      scripts/crate-domains.toml refuse. A crate's domain is its directory,
      crates/<domain>/<crate>; while a crate still sits flat in crates/ it is
      the planned one. --check exits 1 on a refused dependency, a crate
      outside its domain directory once any crate has moved, a crate no
      domain claims, or a stale exception.

The rebuild cone of a crate is the crate plus everything that depends on it,
in lines: what an edit to it recompiles.
";

/// Runs `crate-graph <args>` from the repository `root`; the exit code.
pub fn run(root: &Path, args: &[String]) -> Result<i32> {
    let Some(cmd) = args.first() else {
        eprint!("{USAGE}");
        return Ok(1);
    };
    let rest = &args[1..];
    match cmd.as_str() {
        "sizes" => sizes(root),
        "closure" => closure(root, rest),
        "modules" => modules(root, rest),
        "layers" => layers(root, rest),
        "game-split" => game_split(root, rest),
        _ => {
            eprint!("{USAGE}");
            Ok(1)
        }
    }
}

/// `12345` as `12,345`.
pub fn fmt_int(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A percentage rounded to a whole number, ties to even as Python prints it.
fn percent(part: usize, whole: usize) -> String {
    format!("{:.0}", 100.0 * part as f64 / whole as f64)
}

fn count_lines(bytes: &[u8]) -> usize {
    let newlines = bytes.iter().filter(|&&b| b == b'\n').count();
    newlines + usize::from(bytes.last().is_some_and(|&b| b != b'\n'))
}

fn is_test(rel: &str) -> bool {
    rel.starts_with("tests/") || rel.contains("/tests/") || rel.ends_with("tests.rs")
}

/// `(all lines, test lines, files, src lines)` of a package's Rust.
fn crate_lines(pkg: &Pkg) -> (usize, usize, usize, usize) {
    let root = pkg.manifest_path.parent().unwrap_or(Path::new("."));
    let (mut total, mut tests, mut files, mut src) = (0, 0, 0, 0);
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(ft) = e.file_type() else { continue };
            let is_dir = if ft.is_symlink() { false } else { ft.is_dir() };
            if is_dir {
                if name != "target" && !path.join("Cargo.toml").exists() {
                    stack.push(path);
                }
                continue;
            }
            if !name.ends_with(".rs") {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else { continue };
            let n = count_lines(&bytes);
            let rel = manifests::rel(root, &path);
            total += n;
            files += 1;
            if is_test(&rel) {
                tests += n;
            }
            if rel.starts_with("src/") {
                src += n;
            }
        }
    }
    (total, tests, files, src)
}

fn internal_deps(pkgs: &[Pkg]) -> HashMap<String, BTreeSet<String>> {
    let names: HashSet<&str> = pkgs.iter().map(|p| p.name.as_str()).collect();
    let mut deps: HashMap<String, BTreeSet<String>> = pkgs.iter().map(|p| (p.name.clone(), BTreeSet::new())).collect();
    for p in pkgs {
        for d in &p.dependencies {
            if names.contains(d.name.as_str()) && d.path.is_some() && d.kind.is_none() {
                deps.get_mut(&p.name).unwrap().insert(d.name.clone());
            }
        }
    }
    deps
}

fn reach(start: &str, edges: &HashMap<String, BTreeSet<String>>) -> HashSet<String> {
    let mut seen: HashSet<String> = HashSet::from([start.to_owned()]);
    let mut stack = vec![start.to_owned()];
    while let Some(x) = stack.pop() {
        if let Some(next) = edges.get(&x) {
            for y in next {
                if seen.insert(y.clone()) {
                    stack.push(y.clone());
                }
            }
        }
    }
    seen
}

fn sizes(root: &Path) -> Result<i32> {
    let pkgs = manifests::packages(root)?;
    let deps = internal_deps(&pkgs);
    let mut rdeps: HashMap<String, BTreeSet<String>> = HashMap::new();
    for (n, ds) in &deps {
        for d in ds {
            rdeps.entry(d.clone()).or_default().insert(n.clone());
        }
    }
    let lines: HashMap<&str, (usize, usize, usize, usize)> = pkgs.iter().map(|p| (p.name.as_str(), crate_lines(p))).collect();
    let all_src: usize = lines.values().map(|l| l.3).sum();
    let bins = |p: &Pkg| p.targets.iter().filter(|t| t.kind.first().map(String::as_str) == Some("test")).count();
    println!(
        "{} crates, {} lines of Rust ({} under src/), {} integration test binaries\n",
        pkgs.len(),
        fmt_int(lines.values().map(|l| l.0).sum()),
        fmt_int(all_src),
        pkgs.iter().map(bins).sum::<usize>()
    );
    println!("| crate | lines | of which tests | files | deps out | deps in | rebuild cone | test binaries |");
    println!("|---|---:|---:|---:|---:|---:|---:|---:|");
    let mut order: Vec<&Pkg> = pkgs.iter().collect();
    order.sort_by_key(|p| std::cmp::Reverse(lines[p.name.as_str()].0));
    let empty = BTreeSet::new();
    for p in order {
        let (total, tests, files, _) = lines[p.name.as_str()];
        let cone: usize = reach(&p.name, &rdeps).iter().map(|x| lines.get(x.as_str()).map_or(0, |l| l.3)).sum();
        println!(
            "| `{}` | {} | {} | {} | {} | {} | {}% | {} |",
            p.name,
            fmt_int(total),
            fmt_int(tests),
            files,
            deps[&p.name].len(),
            rdeps.get(&p.name).unwrap_or(&empty).len(),
            percent(cone, all_src),
            bins(p)
        );
    }
    Ok(0)
}

/// The crates a build of `root_pkg` with `feats` (and `default` features)
/// compiles: `(active crates with their enabled features, direct third-party
/// crates)`.
fn closure_of(pkgs: &[Pkg], root_pkg: &str, feats: &BTreeSet<String>, default: bool) -> Result<(BTreeMap<String, BTreeSet<String>>, BTreeSet<String>)> {
    let by_name: HashMap<&str, &Pkg> = pkgs.iter().map(|p| (p.name.as_str(), p)).collect();
    if !by_name.contains_key(root_pkg) {
        bail!("no such package: {root_pkg}");
    }
    let mut enabled: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut active: BTreeSet<String> = BTreeSet::new();
    let mut external: BTreeSet<String> = BTreeSet::new();
    let mut start = feats.clone();
    if default {
        start.insert("default".to_owned());
    }
    let mut work: Vec<(String, BTreeSet<String>)> = vec![(root_pkg.to_owned(), start)];
    while let Some((name, wanted)) = work.pop() {
        let p = by_name[name.as_str()];
        let first = !active.contains(&name);
        let mut fresh = false;
        let mut stack: Vec<String> = wanted.into_iter().collect();
        active.insert(name.clone());
        while let Some(f) = stack.pop() {
            let on = enabled.entry(name.clone()).or_default();
            if on.contains(&f) {
                continue;
            }
            if !p.features.contains_key(&f) && !f.starts_with("dep:") {
                if !p.dependencies.iter().any(|d| d.name == f && d.optional) {
                    continue;
                }
                on.insert(format!("dep:{f}"));
            }
            on.insert(f.clone());
            fresh = true;
            if let Some(more) = p.features.get(&f) {
                stack.extend(more.iter().cloned());
            }
        }
        if !(fresh || first) {
            continue;
        }
        let on = enabled.entry(name.clone()).or_default().clone();
        for d in &p.dependencies {
            let dn = d.name.as_str();
            if matches!(d.kind.as_deref(), Some("dev" | "build")) {
                continue;
            }
            let used = !d.optional
                || on.contains(&format!("dep:{dn}"))
                || on.contains(dn)
                || on.iter().any(|e| e.starts_with(&format!("{dn}/")));
            if !used {
                continue;
            }
            if !by_name.contains_key(dn) || d.path.is_none() {
                external.insert(dn.to_owned());
                continue;
            }
            let mut df: BTreeSet<String> = d.features.iter().cloned().collect();
            if d.uses_default_features {
                df.insert("default".to_owned());
            }
            for e in &on {
                for prefix in [format!("{dn}/"), format!("{dn}?/")] {
                    if let Some(rest) = e.strip_prefix(&prefix) {
                        df.insert(rest.to_owned());
                    }
                }
            }
            work.push((dn.to_owned(), df));
        }
    }
    enabled.retain(|n, _| active.contains(n));
    for n in &active {
        enabled.entry(n.clone()).or_default();
    }
    Ok((enabled, external))
}

fn closure(root: &Path, args: &[String]) -> Result<i32> {
    let Some(root_pkg) = args.first() else {
        eprint!("{USAGE}");
        return Ok(1);
    };
    let default = args.iter().any(|a| a == "--default");
    let mut feats: BTreeSet<String> = BTreeSet::new();
    if let Some(i) = args.iter().position(|a| a == "--features") {
        let Some(list) = args.get(i + 1) else { bail!("--features needs a value") };
        feats = list.split(',').filter(|f| !f.is_empty()).map(str::to_owned).collect();
    }
    let pkgs = manifests::packages(root)?;
    let (enabled, external) = closure_of(&pkgs, root_pkg, &feats, default)?;
    let by_name: HashMap<&str, &Pkg> = pkgs.iter().map(|p| (p.name.as_str(), p)).collect();
    let src: HashMap<&String, usize> = enabled.keys().map(|n| (n, crate_lines(by_name[n.as_str()]).3)).collect();
    let everything: usize = pkgs.iter().map(|p| crate_lines(p).3).sum();
    let in_closure: usize = src.values().sum();
    println!(
        "{root_pkg} [{}{}]: {} of {} workspace crates, {} of {} src lines ({}%), {} direct third-party crates",
        if feats.is_empty() { "-".to_owned() } else { feats.iter().cloned().collect::<Vec<_>>().join(",") },
        if default { " +default" } else { "" },
        enabled.len(),
        pkgs.len(),
        fmt_int(in_closure),
        fmt_int(everything),
        percent(in_closure, everything),
        external.len()
    );
    let mut order: Vec<&String> = enabled.keys().collect();
    order.sort_by_key(|n| std::cmp::Reverse(src[n]));
    for n in order {
        let on: Vec<&str> = enabled[n].iter().map(String::as_str).filter(|f| !f.starts_with("dep:")).collect();
        let tail = if on.is_empty() { String::new() } else { format!("  [{}]", on.join(",")) };
        println!("  {:>8}  {n}{tail}", fmt_int(src[n]));
    }
    Ok(0)
}

static CRATE_PATH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bcrate::(\w+)").unwrap());
static CRATE_GROUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bcrate::\{([^}]*)\}").unwrap());
static GROUP_ITEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|,)\s*(\w+)").unwrap());

fn rs_files_below(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn modules(root: &Path, args: &[String]) -> Result<i32> {
    let Some(first) = args.first() else {
        eprint!("{USAGE}");
        return Ok(1);
    };
    let src = if Path::new(first).is_absolute() { PathBuf::from(first) } else { root.join(first) };
    let closed: Option<BTreeSet<String>> = match args.iter().position(|a| a == "--closed") {
        Some(i) => {
            let Some(list) = args.get(i + 1) else { bail!("--closed needs a value") };
            Some(list.split(',').map(str::to_owned).collect())
        }
        None => None,
    };
    let mut files: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let mut entries: Vec<String> = fs::read_dir(&src)?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    entries.sort();
    for entry in entries {
        let path = src.join(&entry);
        if let Some(stem) = entry.strip_suffix(".rs") {
            files.entry(stem.to_owned()).or_default().push(path);
        } else if path.is_dir() {
            files.entry(entry).or_default().extend(rs_files_below(&path));
        }
    }
    let names: BTreeSet<String> = files.keys().cloned().collect();
    let mut deps: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut lines: HashMap<String, usize> = HashMap::new();
    let mut sites: HashMap<(String, String), Vec<String>> = HashMap::new();
    for (module, paths) in &files {
        let mut found = BTreeSet::new();
        let mut n = 0;
        for path in paths {
            let Ok(bytes) = fs::read(path) else { continue };
            let text = String::from_utf8_lossy(&bytes);
            for (i, line) in text.lines().enumerate() {
                n += 1;
                let mut hit: BTreeSet<String> = CRATE_PATH.captures_iter(line).map(|c| c[1].to_owned()).collect();
                for g in CRATE_GROUP.captures_iter(line) {
                    hit.extend(GROUP_ITEM.captures_iter(&g[1]).map(|c| c[1].to_owned()));
                }
                for other in hit {
                    if names.contains(&other) && &other != module {
                        found.insert(other.clone());
                        sites.entry((module.clone(), other)).or_default().push(format!("{}:{}", manifests::rel(root, path), i + 1));
                    }
                }
            }
        }
        deps.insert(module.clone(), found);
        lines.insert(module.clone(), n);
    }
    if let Some(closed) = closed {
        let unknown: Vec<&String> = closed.difference(&names).collect();
        if !unknown.is_empty() {
            let quoted: Vec<String> = unknown.iter().map(|u| format!("'{u}'")).collect();
            eprintln!("not top-level modules of {first}: [{}]", quoted.join(", "));
            return Ok(1);
        }
        let mut leaving: Vec<(String, String)> = Vec::new();
        for m in &closed {
            for o in &deps[m] {
                if !closed.contains(o) {
                    leaving.push((m.clone(), o.clone()));
                }
            }
        }
        leaving.sort();
        let total: usize = leaving.iter().map(|e| sites[e].len()).sum();
        println!(
            "{} modules, {} lines; {} module edges ({} references) leave the set",
            closed.len(),
            fmt_int(closed.iter().map(|m| lines[m]).sum()),
            leaving.len(),
            total
        );
        for e in &leaving {
            let s = &sites[e];
            let shown: Vec<&str> = s.iter().take(6).map(String::as_str).collect();
            println!("  {} -> {}: {}{}", e.0, e.1, shown.join(" "), if s.len() > 6 { " ..." } else { "" });
        }
        return Ok(i32::from(!leaving.is_empty()));
    }
    let mut used_by: HashMap<&String, usize> = HashMap::new();
    for ds in deps.values() {
        for o in ds {
            *used_by.entry(o).or_default() += 1;
        }
    }
    let mut order: Vec<&String> = names.iter().collect();
    order.sort_by_key(|m| std::cmp::Reverse(lines[*m]));
    for m in order {
        let uses: Vec<&str> = deps[m].iter().map(String::as_str).collect();
        println!(
            "{m:32} {:>7} lines  used by {:>3}  uses: {}",
            fmt_int(lines[m]),
            used_by.get(m).copied().unwrap_or(0),
            if uses.is_empty() { "-".to_owned() } else { uses.join(" ") }
        );
    }
    Ok(0)
}

/// What the layer rules say about the workspace.
#[derive(Debug, Default)]
pub struct LayerReport {
    /// Each domain with the crates in it, in the rules' order; empty domains
    /// are left out.
    pub members: Vec<(String, Vec<String>)>,
    /// Whether any crate already sits in a domain directory.
    pub moved: bool,
    /// Refused dependencies the rules excuse, as printed.
    pub excused: Vec<String>,
    pub problems: Vec<String>,
}

pub fn layer_report(pkgs: &[Pkg], rules: &Rules, root: &Path) -> LayerReport {
    let names: HashSet<&str> = pkgs.iter().map(|p| p.name.as_str()).collect();
    let mut deps: HashMap<&str, BTreeSet<&str>> = HashMap::new();
    for p in pkgs {
        for d in &p.dependencies {
            if names.contains(d.name.as_str()) && d.path.is_some() && (d.kind.is_none() || d.kind.as_deref() == Some("build")) {
                deps.entry(p.name.as_str()).or_default().insert(d.name.as_str());
            }
        }
    }
    let planned = rules.planned();
    let where_: HashMap<&str, (Option<String>, bool)> =
        pkgs.iter().map(|p| (p.name.as_str(), manifests::domain_of(p, rules, &planned, root))).collect();
    let moved = where_.values().any(|(_, placed)| *placed);
    let by_name: HashMap<&str, &Pkg> = pkgs.iter().map(|p| (p.name.as_str(), p)).collect();
    let mut sorted_names: Vec<&str> = names.iter().copied().collect();
    sorted_names.sort();
    let mut problems = Vec::new();
    for n in sorted_names.iter().copied() {
        let (d, placed) = &where_[n];
        match d {
            None => problems.push(format!("{n}: no domain; add it to a `crates` list in {}", manifests::RULES)),
            Some(d) if moved && !placed => problems.push(format!("{n}: at {}, belongs in crates/{d}/", by_name[n].dir)),
            Some(d) if *placed && planned.get(n).is_some_and(|p| p != d) => {
                problems.push(format!("{n}: in crates/{d}/, but {} places it in {}", manifests::RULES, planned[n]))
            }
            _ => {}
        }
    }
    // A crate directory no workspace glob matches is invisible above.
    let member_dirs: HashSet<&str> = pkgs.iter().map(|p| p.dir.as_str()).collect();
    let mut flat: Vec<String> = fs::read_dir(root.join("crates"))
        .map(|rd| rd.flatten().filter(|e| e.path().join("Cargo.toml").is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    flat.sort();
    for name in flat {
        let rel = format!("crates/{name}");
        if moved && !member_dirs.contains(rel.as_str()) {
            problems.push(format!(
                "{name}: at {rel}, outside the workspace; belongs in crates/{}/",
                planned.get(&name).map(String::as_str).unwrap_or("<domain>")
            ));
        }
    }
    let guest_free: HashSet<&str> = rules.domains.iter().flat_map(|(_, d)| d.guest_free.iter().map(String::as_str)).collect();
    let excused: HashMap<(&str, &str), &manifests::Exception> =
        rules.exceptions.iter().map(|e| ((e.from.as_str(), e.to.as_str()), e)).collect();
    let mut refused: BTreeMap<(&str, &str), String> = BTreeMap::new();
    for n in sorted_names.iter().copied() {
        let Some(ds) = deps.get(n) else { continue };
        for d in ds.iter().copied() {
            let (Some(a), Some(b)) = (where_[n].0.as_deref(), where_[d].0.as_deref()) else { continue };
            let uses = rules.domain(a).map(|x| x.uses.clone()).unwrap_or_default();
            if a != b && !uses.iter().any(|u| u == b) {
                let may = if uses.is_empty() { "nothing".to_owned() } else { uses.join(", ") };
                refused.insert((n, d), format!("{n} ({a}) depends on {d} ({b}); {a} may use: {may}"));
            } else if guest_free.contains(n) && !guest_free.contains(d) && !matches!(b, "formats" | "platform") {
                refused.insert((n, d), format!("{n} is guest-free and depends on {d} ({b})"));
            }
        }
    }
    // Direct exceptions must never smuggle an extension into the core.
    // Include optional, target-specific and build edges from the same
    // dependency set as the regular layer check.
    for root in sorted_names.iter().copied() {
        if root != "h2-game" && where_[root].0.as_deref() != Some("engine") {
            continue;
        }
        let mut seen = HashSet::from([root]);
        let mut queue = std::collections::VecDeque::from([(root, root.to_owned())]);
        while let Some((from, path)) = queue.pop_front() {
            for &to in deps.get(from).into_iter().flatten() {
                if !seen.insert(to) {
                    continue;
                }
                let next = format!("{path} -> {to}");
                if where_[to].0.as_deref() == Some("extensions") {
                    problems.push(format!("core reaches an extension: {next}. Select its implementation in the app"));
                } else {
                    queue.push_back((to, next));
                }
            }
        }
    }
    let mut report = LayerReport { moved, ..LayerReport::default() };
    for (name, _) in &rules.domains {
        let mut members: Vec<String> =
            sorted_names.iter().filter(|n| where_[*n].0.as_deref() == Some(name.as_str())).map(|n| (*n).to_owned()).collect();
        members.sort();
        if !members.is_empty() {
            report.members.push((name.clone(), members));
        }
    }
    for (key, text) in &refused {
        match excused.get(key) {
            Some(e) => report.excused.push(format!("excused: {text}; until {}", e.until)),
            None => problems.push(format!("refused dependency: {text}")),
        }
    }
    let mut stale: Vec<(&str, &str)> = excused.keys().copied().collect();
    stale.sort();
    for (a, b) in stale {
        if names.contains(a) && names.contains(b) && !refused.contains_key(&(a, b)) {
            problems.push(format!("stale exception: {a} -> {b} is no longer refused; delete it from {}", manifests::RULES));
        }
    }
    report.problems = problems;
    report
}

fn layers(root: &Path, args: &[String]) -> Result<i32> {
    let pkgs = manifests::packages(root)?;
    let rules = manifests::rules(root)?;
    let report = layer_report(&pkgs, &rules, root);
    for (name, members) in &report.members {
        println!("{name:11} {}", members.join(" "));
    }
    if !report.moved {
        println!("(no crate sits in a domain directory yet: these are the planned domains)");
    }
    for line in &report.excused {
        println!("{line}");
    }
    for p in &report.problems {
        eprintln!("crate-graph: {p}");
    }
    Ok(i32::from(args.iter().any(|a| a == "--check") && !report.problems.is_empty()))
}

// --- game-split -----------------------------------------------------------
// Target crate of each top-level module of the `game` crate, by name, so the
// table holds while modules move into crates/extensions/game*/src and
// crates/games/h1-runtime/src.
const SPLIT_TOP: &str = "registration hs_runtime plan agent_methods agent_route guest_calls snapshot_probe mixer_meter medal_announcer_tests core_whole_game_tests";
const SPLIT_VR: &str = "head_eyes head_pose_server head_pose_adb head_look_glue head_audio head_testcard \
hand_aim_glue hand_authority hand_interact shield_hand xr_projection vr_rig vr_grip \
vr_capture vr_wide frame_writer aim_hit pickup_cue grunt_carry_glue middle_finger app_control render_record vr_tuning menu_panel vr_record vr_body \
vr_cull_snapshot stream_perf eye_wire";
const SPLIT_RENDER: &str = "scene_glue relight hud_native hud_overlay modal_blur_glue movie_display_glue \
loading_host flare_store lights_agent cinematic_pass vr_grip_package vr_tuning_package sky_tags sky_light_package material_look_package lightmap_state rebake_job auto_rebake dynamic_prep instance_draw terrain_draw built_light debug_views live_cubes \
agent_spawn_view agent_flycam world_pick_agent";
const SPLIT_RULES: &str = "rules firefight actor_net actor_net_link objective_hud";
const SPLIT_SB: &str = "teabag player_bot player_goto";
/// Leaf-to-leaf edges that stay (the leaf DAG); anything into core is allowed.
const SPLIT_ALLOW: &[(&str, &str)] = &[("forge", "rules"), ("theater", "rules"), ("theater", "forge"), ("h1", "render"), ("vr", "render")];

/// Open breaks of the split design: id and the `src>dst` module edges still
/// present. Delete a break's entry when it lands.
const SPLIT_BREAKS: &[(&str, &str)] = &[];

/// Crates that exist so far and the module-table crate each one holds. A
/// module declared in another crate's lib.rs than its table crate is
/// misplaced.
const SPLIT_HOMES: &[(&str, &str)] = &[
    ("game-core", "core"),
    ("game-vr", "vr"),
    ("h1-runtime", "h1"),
    ("game-superbounce", "superbounce"),
    ("game-rules", "rules"),
    ("game-forge", "forge"),
    ("game-theater", "theater"),
    ("game-render", "render"),
];
/// Modules that wait in `game` for a crate that does not exist yet.
const SPLIT_WAITING: &[&str] = &[];

/// Target crate of a module of the game crate (split design 1.5).
pub fn split_crate(m: &str) -> &'static str {
    let has = |list: &str| list.split_whitespace().any(|x| x == m);
    if has(SPLIT_TOP) {
        "top"
    } else if has(SPLIT_VR) {
        "vr"
    } else if has(SPLIT_RENDER) {
        "render"
    } else if has(SPLIT_RULES) {
        "rules"
    } else if has(SPLIT_SB) {
        "superbounce"
    } else if m == "theater" || m == "theater_ui" {
        "theater"
    } else if m == "forge_view" {
        "core"
    } else if m == "monitor_model" || m.starts_with("forge_") {
        "forge"
    } else if matches!(m, "native_map" | "render_counters" | "render_rng" | "render_aspect") {
        "core"
    } else if m.starts_with("native_") || m.starts_with("render_") {
        "render"
    } else if m == "h1_options" || m == "h1_options_row" {
        "core"
    } else if m.starts_with("h1_") {
        "h1"
    } else if matches!(m, "superbounce_font" | "bounce_model" | "superbounce_options" | "pogo_loadout" | "pogo_camera_tag") {
        // Map activation and live tag writes belong to core, including camera settings.
        "core"
    } else if m.starts_with("superbounce_") || m.starts_with("pogo") {
        "superbounce"
    } else {
        "core"
    }
}

/// First identifier of each item at depth 1 of the `{` at `s[i]`.
pub fn group_heads(s: &str, i: usize) -> Vec<String> {
    let b = s.as_bytes();
    let (mut depth, mut expect, mut j) = (0i32, true, i);
    let mut out = Vec::new();
    while j < b.len() {
        let c = b[j];
        if c == b'{' {
            depth += 1;
            if depth == 1 {
                expect = true;
            }
        } else if c == b'}' {
            depth -= 1;
            if depth == 0 {
                break;
            }
        } else if c == b',' && depth == 1 {
            expect = true;
        } else if expect && depth == 1 && (c.is_ascii_alphabetic() || c == b'_') {
            let mut k = j;
            while k < b.len() && (b[k].is_ascii_alphanumeric() || b[k] == b'_') {
                k += 1;
            }
            out.push(s[j..k].to_owned());
            j = k;
            expect = false;
            continue;
        }
        j += 1;
    }
    out
}

fn game_srcs(root: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = fs::read_dir(root.join("crates/extensions")) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let src = e.path().join("src");
            if name.starts_with("game") && src.is_dir() {
                out.push(src);
            }
        }
    }
    out.sort_by_key(|p| p.to_string_lossy().into_owned());
    out.push(root.join("crates/games/h1-runtime/src"));
    out
}

static MOD_DECL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*[;{]").unwrap());
static PATH_MOD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"#\[path\s*=\s*"([^"]+)"\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)"#).unwrap());
static MOD_BLOCK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bmod\s+\w+\s*\{").unwrap());
static REFERENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(crate|(?:super::)+)(\{|\w+)?").unwrap());
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\w+").unwrap());
static LINE_COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"//[^\n]*").unwrap());

fn declared_mods(text: &str) -> Vec<String> {
    MOD_DECL.captures_iter(text).map(|c| c[1].to_owned()).collect()
}

fn dedup(v: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    v.into_iter().filter(|x| seen.insert(x.clone())).collect()
}

/// The module edges `{(src, dst): references}` of one source file, `module`
/// being the top-level module it belongs to and `mp` its path of modules.
pub fn file_edges(txt: &str, module: &str, mp: &[String], modset: &HashSet<String>, edges: &mut BTreeMap<(String, String), usize>) {
    let b = txt.as_bytes();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for im in MOD_BLOCK.find_iter(txt) {
        let mut d = 0i32;
        let mut j = im.end() - 1;
        while j < b.len() {
            d += i32::from(b[j] == b'{') - i32::from(b[j] == b'}');
            if d == 0 {
                break;
            }
            j += 1;
        }
        spans.push((im.end(), j.min(b.len().saturating_sub(1))));
    }
    for mo in REFERENCE.captures_iter(txt) {
        let head = mo.get(1).unwrap();
        let k = if head.as_str() == "crate" {
            if b.get(head.end()..head.end() + 2) != Some(&b"::"[..]) {
                continue;
            }
            head.end() + 2
        } else {
            let nsup = head.as_str().matches("super").count();
            let start = mo.get(0).unwrap().start();
            let extra = spans.iter().filter(|(a, e)| *a <= start && start < *e).count();
            let full_len = mp.len() + extra;
            if nsup > full_len || full_len - nsup > 0 {
                continue; // stays inside this module
            }
            head.end()
        };
        let heads: Vec<String> = if b.get(k) == Some(&b'{') {
            group_heads(txt, k)
        } else {
            match txt.get(k..).and_then(|rest| WORD.find(rest)) {
                Some(w) => vec![w.as_str().to_owned()],
                None => Vec::new(),
            }
        };
        for t in heads {
            if modset.contains(&t) && t != module {
                *edges.entry((module.to_owned(), t)).or_default() += 1;
            }
        }
    }
}

/// Module edges `{(src, dst): references}` over the game crates' sources.
fn game_edges(root: &Path) -> BTreeMap<(String, String), usize> {
    let mut mods: Vec<String> = Vec::new();
    let mut files: HashMap<PathBuf, (String, Vec<String>)> = HashMap::new();
    for src in game_srcs(root) {
        let Ok(lib_bytes) = fs::read(src.join("lib.rs")) else { continue };
        let text = String::from_utf8_lossy(&lib_bytes).into_owned();
        let here = declared_mods(&text);
        for m in dedup(here.clone()) {
            if !mods.contains(&m) {
                mods.push(m);
            }
        }
        for m in &here {
            let f = src.join(format!("{m}.rs"));
            if f.exists() {
                files.insert(f, (m.clone(), vec![m.clone()]));
            }
            let d = src.join(m);
            if d.is_dir() {
                for p in rs_files_below(&d) {
                    let relp = manifests::rel(&src, &p);
                    let stem = relp.strip_suffix(".rs").unwrap_or(&relp);
                    let mut parts: Vec<String> = stem.split('/').map(str::to_owned).collect();
                    if parts.last().is_some_and(|l| l == "mod") {
                        parts.pop();
                    }
                    files.entry(p).or_insert((m.clone(), parts));
                }
            }
        }
        for c in PATH_MOD.captures_iter(&text) {
            files.insert(manifests::normpath(&src.join(&c[1])), (c[2].to_owned(), vec![c[2].to_owned()]));
        }
    }
    let modset: HashSet<String> = mods.into_iter().collect();
    let mut edges = BTreeMap::new();
    for (f, (m, mp)) in &files {
        let Ok(bytes) = fs::read(f) else { continue };
        let txt = LINE_COMMENT.replace_all(&String::from_utf8_lossy(&bytes), "").into_owned();
        file_edges(&txt, m, mp, &modset, &mut edges);
    }
    edges
}

/// `(module, crate dir)` declared in a crate that is not its table crate.
fn split_misplaced(root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for src in game_srcs(root) {
        let Ok(bytes) = fs::read(src.join("lib.rs")) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        let crate_name = src.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        for m in dedup(declared_mods(&text)) {
            let want = split_crate(&m);
            if SPLIT_WAITING.contains(&m.as_str()) && crate_name == "game" {
                continue;
            }
            let home = SPLIT_HOMES.iter().find(|(c, _)| *c == crate_name).map(|(_, h)| *h);
            match home {
                Some(h) if want != h => out.push((m, crate_name.clone())),
                None if SPLIT_HOMES.iter().any(|(_, h)| *h == want) => out.push((m, crate_name.clone())),
                _ => {}
            }
        }
    }
    out
}

pub fn split_refused(a: &str, b: &str) -> bool {
    let (ca, cb) = (split_crate(a), split_crate(b));
    !(ca == cb || ca == "top" || cb == "core" || SPLIT_ALLOW.contains(&(ca, cb)))
}

fn game_split(root: &Path, args: &[String]) -> Result<i32> {
    let edges = game_edges(root);
    let mut broken: HashMap<(String, String), &str> = HashMap::new();
    for (brk, pairs) in SPLIT_BREAKS {
        for p in pairs.split_whitespace() {
            if let Some((a, b)) = p.split_once('>') {
                broken.insert((a.to_owned(), b.to_owned()), *brk);
            }
        }
    }
    let mut per_break: HashMap<&str, Vec<String>> = HashMap::new();
    let mut forbidden: Vec<(&'static str, &'static str, String, String, usize)> = Vec::new();
    for ((a, b), n) in &edges {
        if !split_refused(a, b) {
            continue;
        }
        match broken.get(&(a.clone(), b.clone())) {
            Some(brk) => per_break.entry(*brk).or_default().push(format!("{a}>{b}")),
            None => forbidden.push((split_crate(a), split_crate(b), a.clone(), b.clone(), *n)),
        }
    }
    let mut stale: Vec<String> = broken
        .keys()
        .filter(|(a, b)| !edges.contains_key(&(a.clone(), b.clone())) || !split_refused(a, b))
        .map(|(a, b)| format!("{a}>{b}"))
        .collect();
    stale.sort();
    for (brk, _) in SPLIT_BREAKS {
        println!("{brk:28} {:>3} module edges", per_break.get(brk).map_or(0, Vec::len));
    }
    println!("{:28} {:>3} module edges", "open breaks", per_break.values().map(Vec::len).sum::<usize>());
    println!("unexplained refused edges: {}", forbidden.len());
    let misplaced = split_misplaced(root);
    println!("modules outside their crate: {}", misplaced.len());
    for (m, c) in &misplaced {
        println!("  {m} is in {c}, the table puts it in {}", split_crate(m));
    }
    for (ca, cb, a, b, n) in &forbidden {
        println!("  {ca} -> {cb}: {a} -> {b} ({n} references)");
    }
    if !stale.is_empty() {
        println!("allowlist edges that no longer exist (remove them): {}", stale.join(" "));
    }
    let check = args.iter().any(|a| a == "--check");
    Ok(i32::from(check && (!forbidden.is_empty() || !stale.is_empty() || !misplaced.is_empty())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifests::{Dep, Domain, Exception};

    fn dep(name: &str, kind: Option<&str>) -> Dep {
        Dep {
            name: name.into(),
            kind: kind.map(str::to_owned),
            optional: false,
            features: Vec::new(),
            uses_default_features: true,
            path: Some(PathBuf::from(format!("/x/{name}"))),
        }
    }

    fn pkg(name: &str, dir: &str, deps: Vec<Dep>) -> Pkg {
        Pkg {
            name: name.into(),
            dir: dir.into(),
            manifest_path: PathBuf::from(format!("/x/{dir}/Cargo.toml")),
            description: None,
            features: BTreeMap::new(),
            dependencies: deps,
            targets: Vec::new(),
            meta_h2: None,
        }
    }

    fn domain(uses: &[&str], crates: &[&str], guest_free: &[&str]) -> Domain {
        let v = |s: &[&str]| s.iter().map(|x| (*x).to_owned()).collect();
        Domain { uses: v(uses), crates: v(crates), guest_free: v(guest_free) }
    }

    fn rules(exceptions: Vec<Exception>) -> Rules {
        Rules {
            domains: vec![
                ("formats".into(), domain(&[], &["tags"], &[])),
                ("engine".into(), domain(&["formats"], &["sim", "pure"], &["pure"])),
                ("apps".into(), domain(&["formats", "engine"], &["cli"], &[])),
            ],
            exceptions,
        }
    }

    #[test]
    fn integers_get_thousands_separators() {
        assert_eq!(fmt_int(0), "0");
        assert_eq!(fmt_int(999), "999");
        assert_eq!(fmt_int(1000), "1,000");
        assert_eq!(fmt_int(1234567), "1,234,567");
    }

    #[test]
    fn counts_lines_like_a_text_file() {
        assert_eq!(count_lines(b""), 0);
        assert_eq!(count_lines(b"a\nb\n"), 2);
        assert_eq!(count_lines(b"a\nb"), 2);
    }

    #[test]
    fn a_dependency_up_the_layers_is_refused() {
        let pkgs = vec![pkg("tags", "crates/tags", vec![dep("cli", None)]), pkg("cli", "crates/cli", vec![]), pkg("sim", "crates/sim", vec![]), pkg("pure", "crates/pure", vec![])];
        let r = layer_report(&pkgs, &rules(Vec::new()), Path::new("/nonexistent-root"));
        assert!(
            r.problems.iter().any(|p| p == "refused dependency: tags (formats) depends on cli (apps); formats may use: nothing"),
            "{:?}",
            r.problems
        );
        assert!(!r.moved);
    }

    #[test]
    fn an_allowed_and_a_dev_dependency_pass() {
        let pkgs = vec![
            pkg("cli", "crates/cli", vec![dep("sim", None), dep("tags", Some("dev"))]),
            pkg("sim", "crates/sim", vec![dep("tags", None)]),
            pkg("tags", "crates/tags", vec![dep("cli", Some("dev"))]),
            pkg("pure", "crates/pure", vec![]),
        ];
        let r = layer_report(&pkgs, &rules(Vec::new()), Path::new("/nonexistent-root"));
        assert!(r.problems.is_empty(), "{:?}", r.problems);
    }

    #[test]
    fn core_cannot_reach_an_extension_through_an_allowed_domain() {
        let mut rules = rules(Vec::new());
        rules.domains.push(("extensions".into(), domain(&[], &["wide"], &[])));
        rules.domains.push(("games".into(), domain(&["formats"], &["h2-game"], &[])));
        rules.domains[0].1.uses.push("extensions".into());
        let pkgs = vec![
            pkg("h2-game", "crates/h2-game", vec![dep("tags", None)]),
            pkg("tags", "crates/tags", vec![dep("wide", Some("build"))]),
            pkg("wide", "crates/wide", vec![]),
        ];
        let report = layer_report(&pkgs, &rules, Path::new("/nonexistent-root"));
        assert!(report.problems.iter().any(|p| p.contains("h2-game -> tags -> wide")));
    }

    #[test]
    fn a_guest_free_crate_may_not_use_a_guest_crate() {
        let pkgs = vec![pkg("pure", "crates/pure", vec![dep("sim", None)]), pkg("sim", "crates/sim", vec![]), pkg("tags", "crates/tags", vec![]), pkg("cli", "crates/cli", vec![])];
        let r = layer_report(&pkgs, &rules(Vec::new()), Path::new("/nonexistent-root"));
        assert_eq!(r.problems, ["refused dependency: pure is guest-free and depends on sim (engine)"]);
    }

    #[test]
    fn an_exception_excuses_a_refusal_and_goes_stale_with_it() {
        let ex = |from: &str, to: &str| Exception { from: from.into(), to: to.into(), until: "the move".into() };
        let refused = vec![pkg("tags", "crates/tags", vec![dep("cli", None)]), pkg("cli", "crates/cli", vec![]), pkg("sim", "crates/sim", vec![]), pkg("pure", "crates/pure", vec![])];
        let r = layer_report(&refused, &rules(vec![ex("tags", "cli")]), Path::new("/nonexistent-root"));
        assert!(r.problems.is_empty(), "{:?}", r.problems);
        assert_eq!(r.excused, ["excused: tags (formats) depends on cli (apps); formats may use: nothing; until the move"]);
        let clean = vec![pkg("tags", "crates/tags", vec![]), pkg("cli", "crates/cli", vec![]), pkg("sim", "crates/sim", vec![]), pkg("pure", "crates/pure", vec![])];
        let r = layer_report(&clean, &rules(vec![ex("tags", "cli")]), Path::new("/nonexistent-root"));
        assert_eq!(r.problems, ["stale exception: tags -> cli is no longer refused; delete it from scripts/crate-domains.toml"]);
    }

    #[test]
    fn a_crate_no_domain_claims_is_a_problem() {
        let pkgs = vec![pkg("stray", "crates/stray", vec![])];
        let r = layer_report(&pkgs, &rules(Vec::new()), Path::new("/nonexistent-root"));
        assert_eq!(r.problems, ["stray: no domain; add it to a `crates` list in scripts/crate-domains.toml"]);
    }

    #[test]
    fn closure_follows_features_and_skips_dev_dependencies() {
        let mut host = pkg("cli", "crates/cli", vec![dep("core", None), dep("game", None), dep("t", Some("dev"))]);
        host.dependencies[1].optional = true;
        host.features.insert("full".into(), vec!["dep:game".into()]);
        host.features.insert("default".into(), vec![]);
        let pkgs = vec![host, pkg("core", "crates/core", vec![]), pkg("game", "crates/game", vec![]), pkg("t", "crates/t", vec![])];
        let (on, ext) = closure_of(&pkgs, "cli", &BTreeSet::new(), false).unwrap();
        assert_eq!(on.keys().map(String::as_str).collect::<Vec<_>>(), ["cli", "core"]);
        assert!(ext.is_empty());
        let (on, _) = closure_of(&pkgs, "cli", &BTreeSet::from(["full".to_owned()]), false).unwrap();
        assert_eq!(on.keys().map(String::as_str).collect::<Vec<_>>(), ["cli", "core", "game"]);
        assert!(closure_of(&pkgs, "nope", &BTreeSet::new(), false).is_err());
    }

    #[test]
    fn modules_split_into_their_target_crates() {
        assert_eq!(split_crate("registration"), "top");
        assert_eq!(split_crate("vr_rig"), "vr");
        assert_eq!(split_crate("forge_thing"), "forge");
        assert_eq!(split_crate("forge_view"), "core");
        assert_eq!(split_crate("h1_hud"), "h1");
        assert_eq!(split_crate("h1_options"), "core");
        assert_eq!(split_crate("render_rng"), "core");
        assert_eq!(split_crate("render_pass"), "render");
        assert_eq!(split_crate("anything_else"), "core");
    }

    #[test]
    fn the_leaf_dag_allows_its_edges_only() {
        assert!(!split_refused("forge_thing", "rules"));
        assert!(split_refused("rules", "forge_thing"));
        assert!(!split_refused("vr_rig", "scene_glue"));
        assert!(!split_refused("registration", "vr_rig"));
        assert!(!split_refused("vr_rig", "anything_core"));
        assert!(split_refused("vr_rig", "h1_hud"));
    }

    #[test]
    fn group_heads_take_the_first_name_of_each_item() {
        let s = "crate::{a, b::{c, d}, e as f, _g}";
        let open = s.find('{').unwrap();
        assert_eq!(group_heads(s, open), ["a", "b", "e", "_g"]);
    }

    #[test]
    fn references_through_crate_and_super_become_module_edges() {
        let modset: HashSet<String> = ["a", "b", "c", "d"].iter().map(|s| (*s).to_owned()).collect();
        let mut edges = BTreeMap::new();
        let txt = "use crate::b::X;\nuse crate::{c, d::Y};\nlet z = crate::a::f();\nuse super::b;\nmod inner { use super::c; }\n";
        // File `a/mod.rs`: its module path is ["a"]. `super::b` leaves `a`;
        // inside `mod inner`, `super::c` stays in `a`.
        file_edges(txt, "a", &["a".to_owned()], &modset, &mut edges);
        let keys: Vec<(&str, &str)> = edges.keys().map(|(s, d)| (s.as_str(), d.as_str())).collect();
        assert_eq!(keys, [("a", "b"), ("a", "c"), ("a", "d")]);
        assert_eq!(edges[&("a".to_owned(), "b".to_owned())], 2);
        // `super::c` is in `mod inner` of `a`, one level down: stays inside.
        assert_eq!(edges[&("a".to_owned(), "c".to_owned())], 1);
    }
}
