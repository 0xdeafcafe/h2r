//! Fast replay, without checking out or compiling old commits. The cost estimate
//! assumes a pass on the preceding commit. The separate failure audit uses the
//! changes *between CI runs*, carrying forward packages which did not pass.
//! Both use today's dependency graph. A lockfile change is a full run here:
//! reconstructing old Cargo feature resolutions requires the old checkouts.

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use serde_json::Value;

use crate::workspace::{OutsideInputs, Workspace};
use crate::{git, report};

type Packages = BTreeSet<String>;
type Counts = BTreeMap<String, usize>;

pub fn run(ws: &Workspace, args: &[String]) -> Result<()> {
    let mut args = args.iter().map(String::as_str).peekable();
    let mut commits = 400usize;
    if args.peek().is_some_and(|s| !s.starts_with('-')) {
        commits = args.next().unwrap().parse()?;
    }
    let mut runs = 5usize;
    let mut inventory = None;
    let mut ids = Vec::new();
    while let Some(opt) = args.next() {
        let value = args.next().with_context(|| format!("{opt} needs a value"))?;
        match opt {
            "--runs" => runs = value.parse()?,
            "--run" => ids.push(value.parse::<u64>()?),
            "--inventory" => inventory = Some(value),
            _ => bail!("unknown backtest argument {opt}"),
        }
    }
    ensure!(commits > 0 && runs <= 100, "expected positive commit count and 0..100 runs");
    let counts = counts(ws, inventory)?;
    let outside = ws.outside_inputs(git::outside_grep(&ws.root, &[])?.lines());
    let history = git::git(&ws.root, &[
        "log", "--first-parent", "--diff-merges=first-parent", "--no-renames", "--name-only",
        "-z", "--format=%x00%H", &format!("-{commits}"), "HEAD",
    ])?;
    let mut selected = 0usize;
    let mut samples = 0usize;
    let mut full = 0usize;
    let total = counts.values().sum::<usize>();
    ensure!(total > 0, "empty test inventory");
    println!("commit        packages   tests / {total}  reason if forced");
    for (sha, paths) in changes(&history) {
        let (packages, reason) = choose(ws, &outside, &paths);
        let tests = packages.iter().map(|p| counts.get(p).copied().unwrap_or_default()).sum::<usize>();
        println!("{}  {:8}  {tests:6}  {}", &sha[..12], packages.len(), reason.as_deref().unwrap_or_default());
        selected += tests;
        full += usize::from(reason.is_some());
        samples += 1;
    }
    ensure!(samples > 0, "no commits");
    let possible = total * samples;
    println!("{samples} first-parent commits, {full} forced full, {selected}/{possible} tests ({:.1}%)",
        selected as f64 * 100.0 / possible as f64);
    println!("Model: previous commit green, current graph, all on lock changes. No historical feature resolution.");
    if runs == 0 && ids.is_empty() {
        println!("Offline estimate only. No failure audit.");
        return Ok(());
    }
    audit(ws, &outside, runs, &ids)
}

// -z protects file names, including spaces and newlines. Git adds one newline
// between a non-empty commit's pretty header and its first path.
fn changes(history: &str) -> impl Iterator<Item = (&str, Vec<String>)> {
    history.trim_start_matches('\0').split("\0\0").filter(|s| !s.is_empty()).map(|entry| {
        let (sha, files) = entry.split_once('\0').unwrap_or((entry, ""));
        let files = files.strip_prefix('\n').unwrap_or(files);
        (sha, files.split_terminator('\0').map(str::to_owned).collect())
    })
}

fn choose(ws: &Workspace, outside: &OutsideInputs, files: &[String]) -> (Packages, Option<String>) {
    let affected = ws.affected(files, outside);
    let reason = affected.global.or_else(|| affected.unmapped.into_iter().next());
    if reason.is_some() {
        return (ws.packages.keys().cloned().collect(), reason);
    }
    (affected.test, None)
}

fn counts(ws: &Workspace, inventory: Option<&str>) -> Result<Counts> {
    let mut counts = Counts::new();
    if let Some(path) = inventory {
        let list: Value = serde_json::from_slice(&std::fs::read(path)?)?;
        for (binary, suite) in list["rust-suites"].as_object().context("missing rust-suites")? {
            let name = suite["package-name"].as_str().unwrap_or_else(|| report::package_of_binary(binary));
            ensure!(ws.packages.contains_key(name), "unknown inventory package {name}");
            let n = suite["testcases"].as_object().context("missing testcases")?.values()
                .filter(|t| t["filter-match"]["status"] == "matches").count();
            *counts.entry(name.to_owned()).or_default() += n;
        }
        println!("Counts cover matching cases in {path} ({} packages).", counts.len());
    } else {
        println!("Estimated from tracked Rust test attributes. Includes disabled tests and misses generated ones.");
        let lines = git::git(&ws.root, &[
            "grep", "-c", "-E", r"^[[:space:]]*#\[([a-zA-Z0-9_]+::)*test(\]|\()", "--", "*.rs",
        ])?;
        for line in lines.lines() {
            let (path, n) = line.rsplit_once(':').context("git grep count")?;
            if let Some(pkg) = ws.package_of(path) {
                *counts.entry(pkg.to_owned()).or_default() += n.parse::<usize>()?;
            }
        }
    }
    Ok(counts)
}

// No logs or credentials are kept. Strip colours before matching the status
// lines. Only names and IDs from the matched lines reach the terminal.
fn get(path: &str) -> Result<String> {
    let out = Command::new("gh")
        .args(["api", "--method", "GET", "--allow-escape-sequences", &format!("repos/{{owner}}/{{repo}}/actions/{path}")])
        .output().context("running gh api")?;
    ensure!(out.status.success(), "could not read {path}: {}", String::from_utf8_lossy(&out.stderr));
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn json(path: &str) -> Result<Value> {
    Ok(serde_json::from_str(&get(path)?)?)
}

fn failures(log: &str) -> BTreeSet<(String, String)> {
    let colours = Regex::new(r"\x1b\[[0-9;]*m").unwrap();
    let status = Regex::new(
        r"\b(?:FAIL|TIMEOUT|ABORT|SIG[A-Z]+|LEAK)\s+\[[^\]]*\]\s+(?:\([^)]*\)\s+)?([\w:.\-/]+)\s+([\w:.\-/]+)"
    ).unwrap();
    let doc_start = Regex::new(r"\bDoc-tests\s+([\w-]+)").unwrap();
    let doc_case = Regex::new(r"\btest ([[:print:]]+) \.\.\. FAILED").unwrap();
    let mut docs = None;
    let mut failures = BTreeSet::new();
    for line in log.lines() {
        let plain = colours.replace_all(line, "");
        if let Some(c) = status.captures(&plain) {
            failures.insert((report::package_of_binary(&c[1]).to_owned(), format!("{} {}", &c[1], &c[2])));
        } else if let Some(c) = doc_start.captures(&plain) {
            docs = Some(c[1].to_owned());
        } else if plain.contains("test result:") {
            docs = None;
        } else if let (Some(lib), Some(c)) = (&docs, doc_case.captures(&plain)) {
            failures.insert((lib.clone(), format!("Doc-tests {lib} {}", &c[1])));
        }
    }
    failures
}

fn audit(ws: &Workspace, outside: &OutsideInputs, runs: usize, ids: &[u64]) -> Result<()> {
    let history = if ids.is_empty() {
        let list = json(&format!("workflows/ci.yml/runs?branch=master&event=schedule&status=completed&per_page={runs}"))?;
        list["workflow_runs"].as_array().context("no workflow_runs")?.iter().rev().cloned().collect::<Vec<_>>()
    } else {
        ids.iter().map(|id| json(&format!("runs/{id}"))).collect::<Result<Vec<_>>>()?
    };
    let mut base: Option<&str> = None;
    let mut pending = Packages::new();
    let mut seen = 0usize;
    let mut missed = 0usize;
    let mut unknown = 0usize;
    for run in &history {
        let id = run["id"].as_u64().context("run ID")?;
        let sha = run["head_sha"].as_str().context("run commit")?;
        ensure!(sha.len() == 40 && sha.bytes().all(|c| c.is_ascii_hexdigit()), "invalid run commit");
        if !matches!(run["conclusion"].as_str(), Some("success" | "failure")) {
            println!("Run {id} cancelled or incomplete, no passes recorded.");
            continue;
        }
        let parent = format!("{sha}^");
        let from = base.as_deref().unwrap_or(&parent);
        let delta = git::git(&ws.root, &["diff", "--name-only", "--no-renames", "-z", from, sha, "--"])
            .with_context(|| format!("run {id} needs both commits locally"))?;
        let paths = delta.split_terminator('\0').map(str::to_owned).collect::<Vec<_>>();
        let (mut chosen, reason) = choose(ws, outside, &paths);
        chosen.extend(pending.iter().cloned());
        println!("Run {id} {}..{}  {} packages  {}", &from[..12], &sha[..12], chosen.len(), reason.unwrap_or_default());
        let result = json(&format!("runs/{id}/jobs?per_page=100"))?;
        let jobs = result["jobs"].as_array().context("no jobs")?;
        ensure!(result["total_count"].as_u64() == Some(jobs.len() as u64), "incomplete job list for {id}");
        let mut tested = false;
        let mut failed = Packages::new();
        for job in jobs {
            let name = job["name"].as_str().context("job name")?;
            if !(name.contains("tests (") || name.contains("Studio (") || name.contains("Build and test")
                || name.starts_with("tests in the docs (")
                || name.ends_with("Map loading") || name.ends_with("Content tools") || name == "macos-latest"
                || job["steps"].as_array().into_iter().flatten().any(|s| s["name"] == "Run tests")) {
                continue;
            }
            if job["conclusion"] == "skipped" {
                continue;
            }
            tested = true;
            if job["conclusion"] == "success" {
                continue;
            }
            let job_id = job["id"].as_u64().context("job ID")?;
            let cases = failures(&get(&format!("jobs/{job_id}/logs"))?);
            if cases.is_empty() {
                eprintln!("UNVERIFIED {id}/{job_id}: failed or incomplete test job with no named failures");
                unknown += 1;
            }
            for (mut package, case) in cases {
                if case.starts_with("Doc-tests ")
                    && let Some((name, _)) = ws.packages.iter().find(|(_, p)| p.lib_name.as_ref() == Some(&package))
                {
                    package = name.clone();
                }
                let found = chosen.contains(&package);
                println!("{} {id}/{job_id} {case}", if found { "chosen" } else { "MISS" });
                seen += 1;
                missed += usize::from(!found);
                failed.insert(package);
            }
        }
        if tested {
            base = Some(sha);
            pending = failed;
        }
    }
    println!("{seen} named failures, {missed} misses, {unknown} unverified jobs");
    ensure!(seen > 0, "no failure evidence in sample, pass --run <id> or increase --runs");
    ensure!(missed == 0 && unknown == 0, "failure replay did not pass");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_preserves_paths_and_empty_commits() {
        let entries = changes("\0aaa\0\none\0tw\no\0\0bbb\0\0ccc\0\nthree\0").collect::<Vec<_>>();
        assert_eq!(entries, [("aaa", vec!["one".to_owned(), "tw\no".to_owned()]), ("bbb", vec![]),
            ("ccc", vec!["three".to_owned()])]);
    }

    #[test]
    fn a_path_without_a_reader_forces_the_full_selection() {
        let ws = Workspace::from_metadata(r#"{"workspace_root":"/w","packages":[
            {"name":"a","manifest_path":"/w/a/Cargo.toml"},
            {"name":"b","manifest_path":"/w/b/Cargo.toml"}
        ]}"#).unwrap();
        let outside = OutsideInputs::new();
        let (one, why) = choose(&ws, &outside, &["a/tests/example.rs".to_owned()]);
        assert_eq!(one, Packages::from(["a".into()]));
        assert_eq!(why, None);
        let (all, why) = choose(&ws, &outside, &["new/fixture".to_owned()]);
        assert_eq!(all, Packages::from(["a".into(), "b".into()]));
        assert_eq!(why.as_deref(), Some("new/fixture"));
    }

    #[test]
    fn replay_reads_coloured_nextest_and_deduplicates_the_summary() {
        let log = "date   \x1b[31mFAIL\x1b[0m [   5.028s] (1674/3431) level-frame::studio_game_parity follows_sun\n\
                   date   FAIL [   5.028s] (1674/3431) level-frame::studio_game_parity follows_sun\n\
                   date  TIMEOUT [ 300.000s] studio headless::tests::opens\n\
                   date   PASS [   0.001s] studio other\n\
                   date   Doc-tests level_light\n\
                   date test src/lib.rs - sample (line 5) ... FAILED";
        let cases = failures(log);
        assert_eq!(cases.len(), 3);
        assert!(cases.contains(&("level_light".to_owned(), "Doc-tests level_light src/lib.rs - sample (line 5)".to_owned())));
        assert!(cases.contains(&("level-frame".to_owned(), "level-frame::studio_game_parity follows_sun".to_owned())));
        assert!(cases.contains(&("studio".to_owned(), "studio headless::tests::opens".to_owned())));
    }
}
