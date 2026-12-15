//! `h2 lab test`: Rust test suites on the host's checkout at a commit,
//! through the repository's own runner, `cargo xtask test`
//! (docs/apps/cli/lab-runs.md, "Test runs"). The host writes the
//! run's output to [`LOG`] and keeps a [`TestSummary`] of it in the job's
//! `meta.json`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::proto::TestReq;

/// The run's output in `runs/<id>/`: the checkout, then `cargo xtask test`.
pub const LOG: &str = "test.log";

/// Most failures a summary keeps, and most message lines for each.
const FAILURES_MAX: usize = 200;
const MESSAGE_LINES: usize = 6;
/// Failures the summary lines name (all are in `meta.json`'s `tests`).
const FAILURES_SHOWN: usize = 20;

/// What `cargo xtask test` printed for the job's tests: nextest's `Summary`
/// lines and libtest's `test result:` lines summed, and each failed test
/// with the lines of its panic message.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TestSummary {
    /// Some run reported its counts. False when the build failed first.
    pub results: bool,
    pub passed: u64,
    pub failed: u64,
    /// Tests not run: libtest's ignored ones and nextest's skipped ones
    /// (ignored, or left out by `-E`), summed over the runs.
    pub ignored: u64,
    /// Packages xtask skipped because they passed before with the same
    /// inputs (its ledger).
    pub ledger: u64,
    pub failures: Vec<Failure>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Failure {
    /// nextest's `<binary id> <test>`, or libtest's `<crate> <test>`.
    pub name: String,
    /// The `thread '…' panicked at …` line and the message under it.
    pub message: Vec<String>,
}

/// What follows `cargo` for `req`: the runner with the job's packages,
/// tier and filter. The filter goes in one `--filter=` argument, so
/// nothing in it reads as another flag.
pub fn xtask_args(req: &TestReq) -> Vec<String> {
    let mut args = vec!["xtask".to_owned(), "test".to_owned()];
    for p in &req.packages {
        args.extend(["-p".to_owned(), p.clone()]);
    }
    if req.disc {
        args.push("--disc".into());
    }
    if let Some(f) = &req.filter {
        args.push(format!("--filter={f}"));
    }
    args
}

/// The disc variables of a `--disc` job, as `cargo xtask test` sets them
/// from its own `disc/` folder (`disc_env` in crates/tools/xtask/src/main.rs),
/// but from the host's `--disc`: `H2_DISC` is that image, and `H2_XBE`,
/// `H1_ISO` and `H2_ORACLE_FIXTURES` come from its folder. xtask keeps a
/// variable that is already set, so these win over the checkout's
/// `disc/`. `exists` says whether a file is there; `fixtures` are the
/// folder's `oracle/*.jsonl`, sorted.
pub fn disc_env(disc: &Path, exists: impl Fn(&Path) -> bool, fixtures: &[PathBuf]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let folder = disc.parent().unwrap_or(Path::new("."));
    if exists(disc) {
        out.insert("H2_DISC".to_owned(), show(disc));
    }
    for (var, file) in [("H2_XBE", "default.xbe"), ("H1_ISO", "halo1.iso")] {
        let path = folder.join(file);
        if exists(&path) {
            out.insert(var.to_owned(), show(&path));
        }
    }
    if !fixtures.is_empty() {
        let joined: Vec<String> = fixtures.iter().map(|p| show(p)).collect();
        out.insert("H2_ORACLE_FIXTURES".to_owned(), joined.join(":"));
    }
    out
}

/// The oracle fixtures beside the disc: `<folder>/oracle/*.jsonl`, sorted.
pub fn oracle_fixtures(disc: &Path) -> Vec<PathBuf> {
    let Some(folder) = disc.parent() else { return Vec::new() };
    let mut out: Vec<PathBuf> = std::fs::read_dir(folder.join("oracle"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    out.sort();
    out
}

impl TestSummary {
    /// Reads the output of `cargo xtask test`: nextest runs (its status
    /// lines, the `Summary` line and the output of failed tests under
    /// `STDOUT:`/`STDERR:` headers) and libtest runs (doctests and the disc
    /// tier's `cargo test` steps). A captured test's own `test result:`
    /// line inside nextest's output is not counted again.
    pub fn parse(log: &str) -> TestSummary {
        let mut s = TestSummary::default();
        let mut failed: Vec<String> = Vec::new();
        // Panic messages by the test they belong to (a header's name, else
        // the panicking thread's name).
        let mut messages: Vec<(String, Vec<String>)> = Vec::new();
        // Inside the output nextest captured for a test.
        let mut captured = false;
        // The test whose output follows (a nextest header or libtest's
        // `---- name stdout ----`).
        let mut context: Option<String> = None;
        // The libtest binary running (`Running … (…/deps/name-hash)`,
        // `Doc-tests name`).
        let mut binary: Option<String> = None;
        let mut lines = log.lines().map(str::trim).peekable();
        while let Some(line) = lines.next() {
            if let Some(name) = nextest_header(line) {
                captured = true;
                context = Some(name.to_owned());
                continue;
            }
            if let Some((status, name)) = nextest_status(line) {
                captured = false;
                context = None;
                if is_failure(status) && !failed.iter().any(|f| f == name) {
                    failed.push(name.to_owned());
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("Summary [") {
                captured = false;
                context = None;
                if let Some((_, counts)) = rest.split_once("] ").and_then(|(_, r)| r.split_once(':')) {
                    s.results = true;
                    for part in counts.split(',') {
                        let (n, what) = count(part);
                        if what.starts_with("passed") {
                            s.passed += n;
                        } else if what.starts_with("skipped") {
                            s.ignored += n;
                        } else if what.contains("failed") || what.starts_with("timed out") {
                            s.failed += n;
                        }
                    }
                }
                continue;
            }
            if ends_capture(line) {
                captured = false;
                context = None;
                if let Some(rest) = line.strip_prefix("Running ") {
                    binary = libtest_binary(rest);
                } else if let Some(rest) = line.strip_prefix("Doc-tests ") {
                    binary = Some(format!("{} doc", rest.trim()));
                } else if let Some(rest) = line.strip_prefix("xtask: ")
                    && let Some((n, what)) = rest.split_once(' ')
                    && what.starts_with("packages passed before with the same inputs")
                {
                    s.ledger += n.parse::<u64>().unwrap_or(0);
                }
                continue;
            }
            if let Some(panic) = panic_thread(line) {
                let mut message = vec![line.to_owned()];
                while message.len() < MESSAGE_LINES {
                    let Some(next) = lines.peek() else { break };
                    if next.is_empty()
                        || next.starts_with("note: ")
                        || next.starts_with("stack backtrace:")
                        || next.starts_with("test result:")
                        || next.starts_with("failures:")
                        || next.starts_with("Summary [")
                        || ends_capture(next)
                        || panic_thread(next).is_some()
                        || nextest_header(next).is_some()
                        || nextest_status(next).is_some()
                    {
                        break;
                    }
                    message.push(lines.next().unwrap_or_default().to_owned());
                }
                let key = context.clone().unwrap_or_else(|| panic.to_owned());
                if !messages.iter().any(|(k, _)| *k == key) {
                    messages.push((key, message));
                }
                continue;
            }
            if captured {
                continue;
            }
            if let Some(rest) = line.strip_prefix("---- ")
                && let Some(name) = rest.strip_suffix(" stdout ----")
            {
                context = Some(qualified(&binary, name));
                continue;
            }
            if let Some(name) = line.strip_prefix("test ").and_then(|r| r.strip_suffix(" ... FAILED")) {
                let name = qualified(&binary, name);
                if !failed.contains(&name) {
                    failed.push(name);
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("test result: ") {
                context = None;
                let counts = rest.split_once(". ").map_or(rest, |(_, c)| c);
                s.results = true;
                for part in counts.split(';') {
                    let (n, what) = count(part);
                    match what {
                        "passed" => s.passed += n,
                        "failed" => s.failed += n,
                        "ignored" => s.ignored += n,
                        _ => {}
                    }
                }
            }
        }
        for name in failed.into_iter().take(FAILURES_MAX) {
            let message = messages
                .iter()
                .find(|(k, _)| *k == name)
                .or_else(|| {
                    messages.iter().find(|(k, _)| {
                        name.ends_with(&format!(" {k}")) || name.ends_with(&format!("::{k}"))
                    })
                })
                .map(|(_, m)| m.clone())
                .unwrap_or_default();
            s.failures.push(Failure { name, message });
        }
        s
    }

    /// The job's summary lines: the counts, then each failure (up to
    /// [`FAILURES_SHOWN`]) with its message.
    pub fn lines(&self) -> Vec<String> {
        if !self.results && self.ledger == 0 {
            return vec![format!(
                "tests: no results in {LOG}; the build or a check failed before the tests ran"
            )];
        }
        let mut first = format!(
            "tests: {} passed, {} failed, {} ignored",
            self.passed, self.failed, self.ignored
        );
        if self.ledger > 0 {
            first.push_str(&format!(", {} packages passed before (ledger)", self.ledger));
        }
        let mut out = vec![first];
        for f in self.failures.iter().take(FAILURES_SHOWN) {
            out.push(format!("FAILED {}", f.name));
            out.extend(f.message.iter().map(|l| format!("    {l}")));
        }
        if self.failures.len() > FAILURES_SHOWN {
            out.push(format!(
                "and {} more failures (meta.json tests, {LOG})",
                self.failures.len() - FAILURES_SHOWN
            ));
        }
        out
    }
}

fn show(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// `" 12 passed (1 slow)"` as `(12, "passed (1 slow)")`.
fn count(part: &str) -> (u64, &str) {
    let part = part.trim();
    let (n, what) = part.split_once(' ').unwrap_or((part, ""));
    (n.parse().unwrap_or(0), what.trim())
}

/// A nextest status line, `FAIL [   0.004s] ( 3/12) binary test::name`, as
/// its status and test name.
fn nextest_status(line: &str) -> Option<(&str, &str)> {
    let (status, rest) = line.split_once(" [")?;
    let status = status.trim();
    if status.is_empty()
        || !status.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b" +-".contains(&b))
    {
        return None;
    }
    let (time, name) = rest.split_once("] ")?;
    let time = time.trim();
    if !time.ends_with('s') || !time.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut name = name.trim();
    // nextest's progress counter, `( 3/12)`.
    if let Some(rest) = name.strip_prefix('(')
        && let Some((counter, after)) = rest.split_once(')')
        && counter.trim().split('/').all(|n| n.parse::<u64>().is_ok())
    {
        name = after.trim();
    }
    (!name.is_empty()).then_some((status, name))
}

/// A final failure: not a retry (`TRY 1 FAIL`) that may pass later.
fn is_failure(status: &str) -> bool {
    !status.starts_with("TRY")
        && (status.contains("FAIL")
            || status.starts_with("SIG")
            || status.starts_with("TIMEOUT")
            || status.starts_with("ABORT"))
}

/// A nextest output header, `--- STDERR: binary test::name ---` or
/// `──── STDOUT: binary test::name`, as the test's name.
fn nextest_header(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches(['-', '─', ' ']);
    if rest.len() == line.len() {
        return None;
    }
    let rest = ["STDOUT:", "STDERR:", "OUTPUT:"].iter().find_map(|h| rest.strip_prefix(h))?;
    let name = rest.trim_end_matches(['-', '─', ' ']).trim();
    (!name.is_empty()).then_some(name)
}

/// `thread 'a::b' panicked at src/x.rs:1:2:` as `a::b`.
fn panic_thread(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("thread '")?;
    let (name, after) = rest.split_once('\'')?;
    after.trim_start().starts_with("panicked").then_some(name)
}

/// A line of cargo's or xtask's own, after which no test output continues.
fn ends_capture(line: &str) -> bool {
    ["Running ", "Doc-tests ", "Compiling ", "Finished ", "Starting ", "xtask: ", "error: "]
        .iter()
        .any(|p| line.starts_with(p))
        || line.starts_with("Cancelling")
}

/// `unittests src/lib.rs (target/debug/deps/engine-0a1b2c3d)` as `engine`.
fn libtest_binary(running: &str) -> Option<String> {
    let path = running.rsplit_once('(')?.1.trim_end_matches(')');
    let file = Path::new(path).file_name()?.to_str()?;
    Some(file.rsplit_once('-').map_or(file, |(name, _)| name).to_owned())
}

fn qualified(binary: &Option<String>, name: &str) -> String {
    match binary {
        Some(b) => format!("{b} {name}"),
        None => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo xtask test -p a -p b` with one failing nextest test, then the
    /// doctests (libtest) with one failure. nextest's profile shows failure
    /// output at once and again at the end.
    const NEXTEST_AND_DOCTESTS: &str = "\
xtask: 2 packages named with -p
   Compiling h2-lab v0.1.0 (/lab/src/current/crates/apps/h2-lab)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 41.20s
────────────
 Nextest run ID 1c2d with nextest profile: xtask
    Starting 14 tests across 3 binaries (2 tests skipped)
        FAIL [   0.012s] ( 3/14) h2-lab testrun::tests::sums
──── STDOUT:             h2-lab testrun::tests::sums

running 1 test
test testrun::tests::sums ... FAILED

failures:

failures:
    testrun::tests::sums

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 120 filtered out; finished in 0.01s

──── STDERR:             h2-lab testrun::tests::sums
thread 'testrun::tests::sums' panicked at crates/apps/h2-lab/src/testrun.rs:12:9:
assertion `left == right` failed
  left: 1
 right: 2
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

        PASS [   0.020s] (14/14) h2-lab::lab cargo_checks_sync
────────────
     Summary [   2.311s] 14 tests run: 13 passed, 1 failed, 2 skipped
        FAIL [   0.012s] ( 3/14) h2-lab testrun::tests::sums
──── STDOUT:             h2-lab testrun::tests::sums

running 1 test
test testrun::tests::sums ... FAILED

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 120 filtered out; finished in 0.01s

──── STDERR:             h2-lab testrun::tests::sums
thread 'testrun::tests::sums' panicked at crates/apps/h2-lab/src/testrun.rs:12:9:
assertion `left == right` failed
  left: 1
 right: 2
error: test run failed
   Doc-tests h2_lab

running 3 tests
test crates/apps/h2-lab/src/lib.rs - run (line 10) ... ok
test crates/apps/h2-lab/src/proto.rs - parse (line 20) ... FAILED
test crates/apps/h2-lab/src/proto.rs - job_name (line 30) ... ignored

failures:

---- crates/apps/h2-lab/src/proto.rs - parse (line 20) stdout ----
Test executable failed (exit status: 101).

stderr:
thread 'main' panicked at crates/apps/h2-lab/src/proto.rs:4:1:
no request
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace


failures:
    crates/apps/h2-lab/src/proto.rs - parse (line 20)

test result: FAILED. 1 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.40s

tests, per package
  package  passed  failed  skipped  slowest
! h2-lab       13       1        2  0.0s cargo_checks_sync
";

    #[test]
    fn nextest_and_doctest_output_sum_and_name_each_failure_with_its_panic() {
        let s = TestSummary::parse(NEXTEST_AND_DOCTESTS);
        assert!(s.results);
        assert_eq!((s.passed, s.failed, s.ignored, s.ledger), (14, 2, 3, 0));
        assert_eq!(s.failures.len(), 2, "{s:#?}");
        assert_eq!(s.failures[0].name, "h2-lab testrun::tests::sums");
        assert_eq!(
            s.failures[0].message,
            [
                "thread 'testrun::tests::sums' panicked at crates/apps/h2-lab/src/testrun.rs:12:9:",
                "assertion `left == right` failed",
                "left: 1",
                "right: 2",
            ]
        );
        assert_eq!(s.failures[1].name, "h2_lab doc crates/apps/h2-lab/src/proto.rs - parse (line 20)");
        assert_eq!(
            s.failures[1].message,
            ["thread 'main' panicked at crates/apps/h2-lab/src/proto.rs:4:1:", "no request"]
        );
        let lines = s.lines();
        assert_eq!(lines[0], "tests: 14 passed, 2 failed, 3 ignored");
        assert_eq!(lines[1], "FAILED h2-lab testrun::tests::sums");
        assert_eq!(lines[2], "    thread 'testrun::tests::sums' panicked at crates/apps/h2-lab/src/testrun.rs:12:9:");
    }

    /// The older nextest format (`--- STDERR: … ---`, no counter), and a
    /// disc-tier `cargo test` step's libtest output.
    const OLD_NEXTEST_AND_LIBTEST: &str = "\
xtask: 1 packages passed before with the same inputs (ledger /Users/lab/Library/Caches/h2recomp/xtask-ledger)
    Starting 3 tests across 1 binary
        SIGSEGV [   0.300s] engine::differential render_matches
--- STDERR:              engine::differential render_matches ---
thread 'render_matches' panicked at crates/engine/engine/tests/differential.rs:40:5:
frame 12 differs
     Summary [   0.900s] 3 tests run: 2 passed, 1 failed
     Running unittests src/lib.rs (/lab/target/debug/deps/lift-0a1b2c3d4e5f)

running 4 tests
test oracle::matches ... ok
test oracle::reads_fixture ... FAILED
test oracle::slow ... ignored
test oracle::writes ... ok

failures:

---- oracle::reads_fixture stdout ----

thread 'oracle::reads_fixture' panicked at crates/recompiler/lift/src/oracle.rs:9:5:
called `Result::unwrap()` on an `Err` value: NotFound

failures:
    oracle::reads_fixture

test result: FAILED. 2 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.02s
";

    #[test]
    fn older_nextest_and_libtest_steps_name_the_binary_and_count_the_ledger() {
        let s = TestSummary::parse(OLD_NEXTEST_AND_LIBTEST);
        assert_eq!((s.passed, s.failed, s.ignored, s.ledger), (4, 2, 1, 1));
        let names: Vec<&str> = s.failures.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["engine::differential render_matches", "lift oracle::reads_fixture"]);
        assert_eq!(s.failures[0].message[1], "frame 12 differs");
        assert_eq!(
            s.failures[1].message,
            [
                "thread 'oracle::reads_fixture' panicked at crates/recompiler/lift/src/oracle.rs:9:5:",
                "called `Result::unwrap()` on an `Err` value: NotFound",
            ]
        );
        assert_eq!(
            s.lines()[0],
            "tests: 4 passed, 2 failed, 1 ignored, 1 packages passed before (ledger)"
        );
    }

    #[test]
    fn a_build_error_has_no_results() {
        let log = "\
   Compiling map v0.1.0
error[E0425]: cannot find value `x` in this scope
error: could not compile `map` (lib test) due to 1 previous error
";
        let s = TestSummary::parse(log);
        assert!(!s.results && s.failures.is_empty());
        assert_eq!(s.lines(), [format!("tests: no results in {LOG}; the build or a check failed before the tests ran")]);
        // A passing run has one line.
        let s = TestSummary::parse("     Summary [   1.000s] 5 tests run: 5 passed (1 slow), 1 skipped\n");
        assert_eq!(s.lines(), ["tests: 5 passed, 0 failed, 1 ignored"]);
    }

    #[test]
    fn a_retry_is_not_a_failure_and_a_timeout_is() {
        let log = "\
  TRY 1 FAIL [   0.100s] map flaky
  TRY 2 PASS [   0.100s] map flaky
     TIMEOUT [ 300.000s] map hangs
     Summary [ 300.200s] 2 tests run: 1 passed (1 flaky), 1 timed out
";
        let s = TestSummary::parse(log);
        assert_eq!((s.passed, s.failed), (1, 1));
        let names: Vec<&str> = s.failures.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["map hangs"]);
    }

    #[test]
    fn the_runner_gets_each_package_the_disc_tier_and_one_filter_argument() {
        let req = TestReq {
            name: "t".into(),
            build: Default::default(),
            packages: vec!["map".into(), "h2-lab".into()],
            filter: Some("test(=a) | test(-b)".into()),
            disc: true,
        };
        assert_eq!(
            xtask_args(&req),
            ["xtask", "test", "-p", "map", "-p", "h2-lab", "--disc", "--filter=test(=a) | test(-b)"]
        );
        let plain = TestReq { filter: None, disc: false, ..req };
        assert_eq!(xtask_args(&plain), ["xtask", "test", "-p", "map", "-p", "h2-lab"]);
    }

    #[test]
    fn disc_variables_come_from_the_hosts_disc_and_its_folder() {
        let disc = Path::new("/discs/h2.iso");
        let fixtures = [PathBuf::from("/discs/oracle/a.jsonl"), PathBuf::from("/discs/oracle/b.jsonl")];
        let have = |p: &Path| p != Path::new("/discs/halo1.iso");
        let env = disc_env(disc, have, &fixtures);
        assert_eq!(env.get("H2_DISC").map(String::as_str), Some("/discs/h2.iso"));
        assert_eq!(env.get("H2_XBE").map(String::as_str), Some("/discs/default.xbe"));
        assert!(!env.contains_key("H1_ISO"));
        assert_eq!(
            env.get("H2_ORACLE_FIXTURES").map(String::as_str),
            Some("/discs/oracle/a.jsonl:/discs/oracle/b.jsonl")
        );
        assert!(disc_env(disc, |_| false, &[]).is_empty());
    }
}
