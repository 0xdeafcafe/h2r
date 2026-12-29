//! CI carries the existing package ledger between disposable runners.
//! The plan and the reports travel only within this run. A cache miss costs
//! work, never coverage. See docs/dev/build-speed.md, "The test ledger".
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::{git, ledger, report, workspace::{self, OutsideInputs, Workspace}, xml};

const MAC: &str = "app,app-icon,audio,emit,game-vr,gfx,h1-render,h3-render,hostfault,input,level-frame,level-light,light-bake,perf,reference-kit,render-bridge,runtime,shaders,simd,sse-oracle";
const STUDIO: &str = "studio,studio-director,studio-proto,incursion-live,hud-kit,hud-kit-core,scenario-core,scenario-edit,geometry-edit,level-picture,texture-upscale";
const APPLE: &str = "studio,level-view,native-render,game-render,level-mist,level-objects,tags-material,background,timeline";
// Test the model runner separately so its feature set stays out of Studio.
const UPSCALE: &str = "texture-upscale-run,texture-upscale-wire";
type Names = BTreeSet<String>;
type Map = BTreeMap<String, String>;

fn packages(ws: &Workspace, suite: &str, requested: &str) -> Result<Names> {
    let list = match suite {
        "workspace" => {
            let mut names: Names = ws.packages.keys().cloned().collect();
            for name in [MAC, STUDIO, APPLE, UPSCALE].into_iter().flat_map(|s| s.split(',')) {
                ensure!(ws.packages.contains_key(name), "unknown suite package {name}");
                names.remove(name);
            }
            return Ok(names);
        }
        "mac" => {
            let mut names = packages(ws, "apple", "")?;
            for name in MAC.split(',') {
                ensure!(ws.packages.contains_key(name), "unknown suite package {name}");
                names.insert(name.to_owned());
            }
            return Ok(names);
        }
        "studio" => STUDIO,
        "apple" => APPLE,
        "windows" => "studio,studio-proto,level-view",
        "upscale-linux" | "upscale-apple" | "upscale-windows" => UPSCALE,
        "branch" | "branch-studio" => requested,
        _ => bail!("unknown test suite {suite}"),
    };
    let mut names = Names::new();
    for p in list.split(',') {
        ensure!(ws.packages.contains_key(p), "unknown package {p:?}");
        names.insert(p.to_owned());
    }
    Ok(names)
}

#[derive(Serialize, Deserialize, Default)]
struct Ledger {
    // At most one proven configuration per package. A different feature
    // resolution may evict a pass, but can never confer one.
    passed: BTreeMap<String, Pass>,
    outside: Map,
}

#[derive(Serialize, Deserialize)]
struct Pass {
    key: String,
    run: String,
}

#[derive(Serialize, Deserialize, Default)]
struct Plan {
    previous: Ledger,
    keys: Map,
    libraries: Map,
    parts: usize,
}

// A changed file that has no owner and no known reader must invalidate
// even a pass from another branch. Include deletions and renames.
fn unknown(ws: &Workspace, outside: &OutsideInputs) -> Result<Map> {
    let mut files = Map::new();
    let listing = git::git(&ws.root, &["ls-tree", "-r", "-z", "HEAD"])?;
    for line in listing.split_terminator('\0') {
        let (info, path) = line.split_once('\t').context("invalid git tree")?;
        if workspace::is_global(path) || ws.package_of(path).is_some() {
            continue;
        }
        if !Path::new(path).ancestors().any(|a| a.to_str().is_some_and(|s| outside.contains_key(s))) {
            files.insert(path.into(), info.into());
        }
    }
    Ok(files)
}

fn changed(old: &Map, new: &Map) -> Option<String> {
    old.keys().chain(new.keys()).find(|k| old.get(*k) != new.get(*k)).cloned()
}

fn summary(rows: &[(String, Names)]) -> Result<()> {
    let mut text = "| Decision | Packages | Names |\n|---|---:|---|\n".to_string();
    for (label, names) in rows {
        let mut list = names.iter().take(12).cloned().collect::<Vec<_>>().join(", ");
        if names.len() > 12 {
            list.push_str(&format!(" and {} more", names.len() - 12));
            println!("{label}: {}", joined(names));
        }
        text.push_str(&format!("| {label} | {} | {list} |\n", names.len()));
    }
    print!("{text}");
    if let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY") {
        fs::OpenOptions::new().append(true).create(true).open(path)?.write_all(text.as_bytes())?;
    }
    Ok(())
}

fn read_previous(path: &Path) -> Result<Ledger> {
    match fs::read(path) {
        Ok(data) => Ok(serde_json::from_slice(&data)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Ledger::default()),
        Err(e) => Err(e.into()),
    }
}

fn joined(names: &Names) -> String {
    names.iter().cloned().collect::<Vec<_>>().join(",")
}

pub fn plan(ws: &Workspace, args: &[String]) -> Result<()> {
    let [directory, suite, requested, count, mode] = args else {
        bail!("ci-plan DIR SUITE PACKAGES PARTS select|all|filtered");
    };
    let parts: usize = count.parse()?;
    ensure!((1..=32).contains(&parts), "parts must be between 1 and 32");
    ensure!(matches!(mode.as_str(), "select" | "all" | "filtered"), "invalid ledger mode");
    let dir = Path::new(directory);
    fs::create_dir_all(dir)?;
    let mut previous = read_previous(&dir.join("ledger.json"))?;
    let eligible = packages(ws, suite, requested)?;
    let mut run = eligible.clone();
    let mut hits = BTreeMap::<String, Names>::new();
    let mut keys = Map::new();
    if mode != "filtered" {
        let outside = ws.outside_inputs(git::outside_grep(&ws.root, &[])?.lines());
        let unplaced = unknown(ws, &outside)?;
        if !previous.outside.is_empty() && let Some(file) = changed(&previous.outside, &unplaced) {
            println!("Unmapped input {file:?} changed. Running the whole {suite} selection.");
        }
        previous.outside = unplaced;
        let salt = ledger::hash(&serde_json::to_string(&previous.outside)?);
        let command = format!("nextest 0.9.150 xtask {suite} {salt} docs={}", std::env::var("DOCTESTS").unwrap_or_default());
        let inputs = ledger::read_ci_inputs(ws, &outside, &eligible, &command)?;
        // Removing roots can change feature unification. Re-resolve the
        // actual build, never label its passes with the larger build's key.
        while !run.is_empty() {
            let resolved = match ledger::resolved(ws, &run) {
                Ok(value) => value,
                Err(error) => {
                    println!("::warning::Cannot prove the build inputs ({error:#}). Running every eligible package.");
                    previous.passed.clear();
                    keys.clear();
                    hits.clear();
                    run = eligible.clone();
                    break;
                }
            };
            let mut skip = Names::new();
            keys.clear();
            for p in &run {
                let Some(mut text) = ledger::key_text(ws, &outside, &inputs, p) else {
                    println!("No clean key for {p}, running without recording");
                    continue;
                };
                text.push_str(resolved.get(p).context("missing resolved package")?);
                let key = ledger::hash(&text);
                if let Some(pass) = previous.passed.get(p).filter(|v| v.key == key) {
                    hits.entry(pass.run.clone()).or_default().insert(p.clone());
                    if mode == "select" {
                        skip.insert(p.clone());
                        continue;
                    }
                }
                keys.insert(p.clone(), key);
            }
            if skip.is_empty() { break; }
            run.retain(|p| !skip.contains(p));
        }
    }
    let mut rows = vec![("Run".to_owned(), run.clone())];
    let reused = if mode == "select" { "Already passed" } else { "Rechecking pass" };
    if hits.is_empty() { rows.push((reused.into(), Names::new())); }
    for (id, names) in hits { rows.push((format!("{reused} in {id}"), names)); }
    rows.push(("Not reached".into(), ws.packages.keys().filter(|n| !eligible.contains(*n)).cloned().collect()));
    if run.is_empty() {
        println!("Nothing to run. All selected packages already passed.");
        rows[0].0 = "Nothing to run".to_owned();
    }
    summary(&rows)?;
    let docs = crate::doc_packages(ws, &run);
    let matrix: Vec<_> = (1..=parts).collect();
    let output = format!("packages={}\ndocs={}\nmatrix={}\n", joined(&run), joined(&docs), serde_json::to_string(&matrix)?);
    fs::OpenOptions::new().append(true).open(std::env::var("GITHUB_OUTPUT")?)?.write_all(output.as_bytes())?;
    let libraries = docs.iter().filter_map(|p| ws.packages[p].lib_name.clone().map(|lib| (lib, p.clone()))).collect();
    fs::write(dir.join("plan.json"), serde_json::to_vec(&Plan { previous, keys, libraries, parts })?)?;
    Ok(())
}

// Missing, interrupted or unexplained reports never prove a pass. A
// normal test failure leaves other packages' evidence intact.
fn finish(mut plan: Plan, reports: &[Vec<report::Case>], complete: bool, run: &str) -> Ledger {
    let mut failed = Names::new();
    let mut tested = Names::new();
    for case in reports.iter().flatten() {
        tested.insert(case.package.clone());
        if !case.failed { continue; }
        failed.insert(case.package.clone());
        if let Some(pass) = plan.previous.passed.get(&case.package)
            && plan.keys.get(&case.package) == Some(&pass.key) {
            println!("::error title=Ledger contradiction::{} {} failed on inputs passed in run {}. Check the input map and test stability.",
                case.package, case.name, pass.run);
        }
    }
    for (name, key) in plan.keys {
        plan.previous.passed.remove(&name);
        if complete && reports.len() == plan.parts && tested.contains(&name) && !failed.contains(&name) {
            plan.previous.passed.insert(name, Pass { key, run: run.to_owned() });
        }
    }
    plan.previous
}

// Each part reports as it finishes, before its siblings and the final merge.
pub fn failure_summary(args: &[String]) -> Result<()> {
    let [path, plan] = args else { bail!("ci-summary JUNIT PLAN"); };
    let plan: Plan = serde_json::from_slice(&fs::read(plan)?)?;
    let cases = report::junit_cases(&xml::parse(&fs::read_to_string(path)?)?);
    describe_failures(&plan, &cases)
}

// A named doctest failure must not cancel the nextest parts. Carry it
// into the report merge and fail that job after invalidating the pass.
// A compiler error still fails the archive matrix immediately.
pub fn doc_failures(args: &[String]) -> Result<()> {
    let [directory, path] = args else { bail!("ci-docs DIR LOG"); };
    let dir = Path::new(directory);
    let plan: Plan = serde_json::from_slice(&fs::read(dir.join("plan.json"))?)?;
    let log = fs::read_to_string(path)?;
    let mut cases = Vec::new();
    let mut names = Names::new();
    for block in report::parse_libtest(&log).into_iter().filter(|b| b.doc && b.failed > 0) {
        let package = plan.libraries.get(&block.header).context("unrecognised doctest library")?;
        ensure!(block.failed == block.failures.len(), "unexplained doctest failures");
        names.insert(package.clone());
        for (name, output) in block.failures {
            cases.push(report::Case { package: package.clone(), name, failed: true, output, secs: 0.0 });
        }
    }
    describe_failures(&plan, &cases)?;
    ensure!(!cases.is_empty() && !log.contains("error: could not compile"), "doctests failed to build");
    println!("::error::Doctests failed for {}. See this job's summary.", joined(&names));
    fs::write(dir.join("failed-docs.json"), serde_json::to_vec(&names)?)?;
    Ok(())
}

fn describe_failures(plan: &Plan, cases: &[report::Case]) -> Result<()> {
    let mut out = fs::OpenOptions::new().append(true).create(true).open(std::env::var("GITHUB_STEP_SUMMARY")?)?;
    for case in cases.iter().filter(|c| c.failed) {
        writeln!(out, "### {} {}\n", case.package, case.name)?;
        if let Some(pass) = plan.previous.passed.get(&case.package)
            && plan.keys.get(&case.package) == Some(&pass.key) {
            writeln!(out, "**Ledger contradiction. Passed in run {} on the same inputs.**\n", pass.run)?;
        }
        for line in case.output.lines().take(24) {
            writeln!(out, "    {}", line.chars().take(500).collect::<String>())?;
        }
        writeln!(out)?;
    }
    Ok(())
}

pub fn record(args: &[String]) -> Result<()> {
    let [directory, status] = args else { bail!("ci-record DIR success|failure|incomplete"); };
    let dir = Path::new(directory);
    let mut plan: Plan = serde_json::from_slice(&fs::read(dir.join("plan.json"))?)?;
    // The part summaries compare against the original plan. Preserve
    // unrelated results published by other lanes since planning.
    let latest = dir.join("ledger.json");
    if latest.is_file() {
        plan.previous.passed = read_previous(&latest)?.passed;
    }
    let mut reports = Vec::new();
    for part in 1..=plan.parts {
        let path = dir.join(format!("part-{part}.xml"));
        if path.is_file() {
            let doc = xml::parse(&fs::read_to_string(path)?)?;
            reports.push(report::junit_cases(&doc));
        }
    }
    let failures = reports.iter().flatten().any(|c| c.failed && plan.keys.contains_key(&c.package));
    let complete = status == "success" || (status == "failure" && failures);
    let mut result = finish(plan, &reports, complete, &std::env::var("GITHUB_RUN_ID")?);
    let failed_docs = dir.join("failed-docs.json");
    if failed_docs.is_file() {
        for p in serde_json::from_slice::<Names>(&fs::read(failed_docs)?)? {
            result.passed.remove(&p);
        }
    }
    fs::write(dir.join("ledger.json"), serde_json::to_vec(&result)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_suites_include_every_package_and_the_standalone_apple_checks() {
        let names: Names = [MAC, STUDIO, APPLE, UPSCALE, "another"].into_iter()
            .flat_map(|group| group.split(',')).map(str::to_owned).collect();
        let members: Vec<_> = names.iter().map(|name| serde_json::json!({
            "name": name, "manifest_path": format!("/repo/{name}/Cargo.toml")
        })).collect();
        let ws = Workspace::from_metadata(&serde_json::json!({
            "workspace_root": "/repo", "packages": members
        }).to_string()).unwrap();
        let suite = |id| packages(&ws, id, "").unwrap();
        let mac = suite("mac");
        let linux = suite("studio");
        let other = suite("workspace");
        assert!(suite("apple").is_subset(&mac));
        assert_eq!(mac.intersection(&linux).cloned().collect::<Names>(), Names::from(["studio".into()]));
        assert_eq!(other, Names::from(["another".into()]));
        let upscale = suite("upscale-linux");
        assert_eq!(upscale, suite("upscale-apple"));
        assert_eq!(upscale, suite("upscale-windows"));
        assert_eq!(mac.into_iter().chain(linux).chain(upscale).chain(other).collect::<Names>(), names);
        assert!(packages(&ws, "branch", "studio,missing").is_err());
    }

    #[test]
    fn only_a_complete_run_can_prove_the_other_packages() {
        let plan = || Plan {
            previous: Ledger { passed: BTreeMap::from([("bad".into(), Pass { key: "b".into(), run: "1".into() })]), ..Ledger::default() },
            keys: Map::from([("ok".into(), "a".into()), ("bad".into(), "b".into()), ("empty".into(), "c".into())]),
            libraries: Map::new(),
            parts: 2,
        };
        let report = |name: &str, failed| report::Case {
            package: name.into(), name: "test".into(), failed, secs: 0.0, output: String::new(),
        };
        let reports = [vec![report("ok", false)], vec![report("bad", true)]];
        assert!(finish(plan(), &reports[..1], true, "2").passed.is_empty());
        assert!(finish(plan(), &reports, false, "2").passed.is_empty());
        let done = finish(plan(), &reports, true, "2");
        assert_eq!(done.passed.len(), 1);
        assert_eq!(done.passed["ok"].run, "2");
    }

    #[test]
    fn unowned_deletions_are_changes_too() {
        let old = Map::from([("scripts/input.txt".into(), "blob".into())]);
        assert_eq!(changed(&old, &Map::new()).as_deref(), Some("scripts/input.txt"));
        assert_eq!(changed(&old, &old), None);
    }
}
