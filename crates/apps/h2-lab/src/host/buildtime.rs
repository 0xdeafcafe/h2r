//! A build-time job (`h2 lab buildtime`, docs/apps/cli/lab.md, "Build-time
//! benchmarks"): Rust edit-loop builds timed on the lab's checkout and
//! Cargo target, one revision after another. The checkout is the one image
//! jobs and host updates build (`src/current`), so a settled tree here is
//! warm for them too. Results go in `runs/<id>/`: `buildtime.tsv`, each
//! build's log and Cargo timing report, and `<label>-env.txt`.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};

use crate::buildtime::{self as bt, TSV, TSV_HEADER};
use crate::proto::{BtArm, BtCase, BuildtimeReq};
use crate::{build_cache, transfer};
use super::{HostConfig, JobOutcome, Shared, status_for_outcome};

pub(super) fn run(
    sh: &Arc<Shared>,
    id: &str,
    req: &BuildtimeReq,
    started: Instant,
) -> Result<JobOutcome> {
    let cfg = &sh.cfg;
    let run_dir = cfg.dir("runs").join(id);
    let mut log = File::create(run_dir.join("run.log"))?;
    writeln!(log, "lab job {id} · {} · profile {}", req.name, req.profile)?;
    let table = run_dir.join(TSV);
    fs::write(&table, format!("{TSV_HEADER}\n"))?;
    sh.update(id, |m| {
        m.state = "running".into();
        m.run_elapsed_s = Some(started.elapsed().as_secs_f64());
    });
    let job = Job {
        sh,
        id,
        req,
        src: cfg.dir("src/current"),
        run_dir,
        table,
        log,
    };
    let failed = job.arms()?;
    if failed > 0 {
        let note = format!("{failed} timed build(s) failed (runs/{id}/<label>-<case>-{}.log)", req.profile);
        sh.update(id, |m| m.notes.push(note));
    }
    Ok(JobOutcome::Finished(Some(status_for_outcome(if failed == 0 {
        "Returned"
    } else {
        "Failed"
    }))))
}

struct Job<'a> {
    sh: &'a Arc<Shared>,
    id: &'a str,
    req: &'a BuildtimeReq,
    src: PathBuf,
    run_dir: PathBuf,
    table: PathBuf,
    log: File,
}

impl Job<'_> {
    fn cfg(&self) -> &HostConfig {
        &self.sh.cfg
    }

    /// Every revision in order. Returns how many timed builds failed.
    fn arms(&self) -> Result<usize> {
        let mut failed = 0;
        for (n, arm) in self.req.arms.iter().enumerate() {
            writeln!(&self.log, "lab: revision {}/{}: {} ({})", n + 1, self.req.arms.len(), arm.label, arm.rev)?;
            failed += self.arm(arm)?;
        }
        Ok(failed)
    }

    fn arm(&self, arm: &BtArm) -> Result<usize> {
        let id = self.id;
        let git = build_cache::checkout_command(self.cfg(), &arm.rev)?;
        let st = self.sh.step(id, git, &self.log)?;
        ensure!(st.success(), "checking out {} failed (run.log)", arm.rev);
        // Best effort, as for an image build (`host::lfs_step`).
        self.sh.step(id, build_cache::lfs_command(self.cfg()), &self.log)?;
        self.write_env(arm)?;
        let mut failed = 0;
        self.settle(&arm.label, "start")?;
        failed += usize::from(self.timed(&arm.label, "noop")? != 0);
        for case in &self.req.cases {
            failed += self.case(arm, case)?;
        }
        let dirty = transfer::git(&self.src)
            .args(["status", "--porcelain", "--untracked-files=no"])
            .output()
            .context("running git status")?;
        ensure!(
            dirty.stdout.is_empty(),
            "the checkout is not clean after {}:\n{}",
            arm.label,
            String::from_utf8_lossy(&dirty.stdout)
        );
        Ok(failed)
    }

    /// One edit: insert, timed build, restore, settle. The file is put back
    /// whatever the build did.
    fn case(&self, arm: &BtArm, case: &BtCase) -> Result<usize> {
        let path = pick_file(&self.src, &case.files).with_context(|| {
            format!("case {} at {}: none of {} exists", case.name, arm.label, case.files.join(";"))
        })?;
        let original = fs::read(&path)?;
        let text = String::from_utf8(original.clone())
            .with_context(|| format!("{} is not UTF-8", path.display()))?;
        let edited = bt::insert_after_anchor(&text, &case.anchor, unique())
            .with_context(|| format!("case {} in {}", case.name, path.display()))?;
        fs::write(&path, edited)?;
        let timed = self.timed(&arm.label, &case.name);
        let restored = fs::write(&path, &original);
        let exit = timed?;
        restored.with_context(|| format!("restoring {}", path.display()))?;
        self.settle(&arm.label, &case.name)?;
        Ok(usize::from(exit != 0))
    }

    /// An untimed build back to the clean tree. It must succeed, or the
    /// numbers after it mean nothing.
    fn settle(&self, label: &str, after: &str) -> Result<()> {
        let cfg = self.cfg();
        let mut w = &self.log;
        build_cache::ensure_free_for_profile(
            cfg,
            Some(&self.src),
            &self.req.profile,
            &mut || build_cache::disk(&cfg.root).map(|d| d.free_bytes),
            &mut w,
        )?;
        let name = format!("{label}-settle-{after}-{}.log", self.req.profile);
        let out = File::create(self.run_dir.join(&name))?;
        let cargo = build_cache::timed_cargo_command(cfg, &self.src, &self.req.profile);
        let st = self.sh.step(self.id, cargo, &out)?;
        ensure!(st.success(), "settle build {after} at {label} failed (runs/{}/{name})", self.id);
        Ok(())
    }

    /// One timed build as case `case`; appends its row. Returns its exit code.
    fn timed(&self, label: &str, case: &str) -> Result<i32> {
        let cfg = self.cfg();
        let profile = &self.req.profile;
        // Pruning is for the untimed builds; a timed one only needs room.
        if cfg.disk_floor > 0
            && let Some(d) = build_cache::disk(&cfg.root)
            && d.free_bytes < cfg.disk_floor
        {
            bail!("{}", build_cache::floor_message(d.free_bytes, cfg.disk_floor));
        }
        let stem = format!("{label}-{case}-{profile}");
        let log_path = self.run_dir.join(format!("{stem}.log"));
        let out = File::create(&log_path)?;
        let cargo = build_cache::timed_cargo_command(cfg, &self.src, profile);
        let load1 = load1();
        let wall = SystemTime::now();
        let t = Instant::now();
        let st = self.sh.step(self.id, cargo, &out)?;
        let seconds = t.elapsed().as_secs_f64();
        // A signal is the shell's 128 + N.
        let exit = st.code().or_else(|| st.signal().map(|s| 128 + s)).unwrap_or(-1);
        let crates = bt::compiled_crates(&fs::read_to_string(&log_path).unwrap_or_default());
        if let Some(report) = newest_timing(&build_cache::target_dir(cfg), wall) {
            let _ = fs::copy(report, self.run_dir.join(format!("{stem}.html")));
        }
        let row = bt::tsv_row(label, case, profile, seconds, exit, load1, &crates);
        let mut table = OpenOptions::new().append(true).open(&self.table)?;
        writeln!(table, "{row}")?;
        writeln!(&self.log, "lab: {label} {case} {profile}: {seconds:.1} s, exit {exit}")?;
        Ok(exit)
    }

    /// `<label>-env.txt`: what the numbers were measured on.
    fn write_env(&self, arm: &BtArm) -> Result<()> {
        let rustc = Command::new("rustc")
            .arg("-V")
            .current_dir(&self.src)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_default();
        let free = build_cache::disk(&self.cfg().root).map_or(0, |d| d.free_bytes >> 30);
        let unix = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        fs::write(
            self.run_dir.join(format!("{}-env.txt", arm.label)),
            format!("rev {} {rustc} free={free}G unix={unix}\n", arm.rev),
        )?;
        Ok(())
    }
}

/// The first of `files` (relative to `src`) that is a file.
fn pick_file(src: &Path, files: &[String]) -> Option<PathBuf> {
    files.iter().map(|f| src.join(f)).find(|p| p.is_file())
}

/// A number no earlier edit used: nanoseconds since the epoch.
fn unique() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64)
}

/// The machine's one-minute load average, 0 when it can't be read.
fn load1() -> f64 {
    let mut avg = [0f64; 1];
    // SAFETY: `avg` holds the one sample asked for.
    let n = unsafe { libc::getloadavg(avg.as_mut_ptr(), 1) };
    if n == 1 { avg[0] } else { 0.0 }
}

/// The newest Cargo timing report under `target` written since `since`.
fn newest_timing(target: &Path, since: SystemTime) -> Option<PathBuf> {
    fs::read_dir(target.join("cargo-timings"))
        .ok()?
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.starts_with("cargo-timing-") && name.ends_with(".html")
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .filter(|(t, _)| *t >= since)
        .max()
        .map(|(_, p)| p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_existing_alternative_wins() {
        let dir = std::env::temp_dir().join(format!("h2lab-bt-pick-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("b")).unwrap();
        fs::write(dir.join("b/x.rs"), "").unwrap();
        fs::write(dir.join("b/y.rs"), "").unwrap();
        let files = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(pick_file(&dir, &files(&["a/x.rs", "b/x.rs", "b/y.rs"])), Some(dir.join("b/x.rs")));
        assert_eq!(pick_file(&dir, &files(&["a/x.rs"])), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_report_written_since_the_build_started_counts() {
        let dir = std::env::temp_dir().join(format!("h2lab-bt-timing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let reports = dir.join("cargo-timings");
        fs::create_dir_all(&reports).unwrap();
        fs::write(reports.join("cargo-timing.html"), "latest").unwrap();
        let before = SystemTime::now() + std::time::Duration::from_secs(60);
        assert_eq!(newest_timing(&dir, before), None);
        fs::write(reports.join("cargo-timing-20260101T000000Z.html"), "x").unwrap();
        let found = newest_timing(&dir, SystemTime::now() - std::time::Duration::from_secs(60));
        assert_eq!(found, Some(reports.join("cargo-timing-20260101T000000Z.html")));
        let _ = fs::remove_dir_all(&dir);
    }
}
