//! Bakes the commit, branch and build time into the watermark
//! (`app::watermark::BuildInfo`). Without git (a source tarball) they read
//! `unknown`. `H2_BUILD_SHA`, `H2_BUILD_BRANCH` and `H2_BUILD_UNIX`
//! override them. The timestamp also honours `SOURCE_DATE_EPOCH`.

use std::path::{Path, PathBuf};
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn main() {
    let dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    for v in [
        "H2_BUILD_SHA",
        "H2_BUILD_BRANCH",
        "H2_BUILD_UNIX",
        "SOURCE_DATE_EPOCH",
    ] {
        println!("cargo:rerun-if-env-changed={v}");
    }
    // Rerun when HEAD moves (a commit, a checkout) and when the crate's
    // sources change, so the build time follows a rebuild of the shell.
    println!("cargo:rerun-if-changed=src");
    let sha = std::env::var("H2_BUILD_SHA").ok().filter(|s| !s.is_empty());
    let branch = std::env::var("H2_BUILD_BRANCH")
        .ok()
        .filter(|s| !s.is_empty());
    if (sha.is_none() || branch.is_none())
        && let Some(git_dir) = git(&dir, &["rev-parse", "--absolute-git-dir"])
    {
        let git_dir = PathBuf::from(git_dir);
        println!("cargo:rerun-if-changed={}", git_dir.join("HEAD").display());
        if sha.is_none()
            && let Some(r) = git(&dir, &["symbolic-ref", "-q", "HEAD"])
        {
            let common = git(&dir, &["rev-parse", "--git-common-dir"])
                .map(|c| {
                    let c = PathBuf::from(c);
                    if c.is_absolute() { c } else { dir.join(c) }
                })
                .unwrap_or_else(|| git_dir.clone());
            // A loose ref wins over packed-refs. Packing it removes the
            // watched file and makes Cargo rerun this script.
            let head = common.join(r);
            println!("cargo:rerun-if-changed={}", head.display());
            if !head.is_file() {
                println!(
                    "cargo:rerun-if-changed={}",
                    common.join("packed-refs").display()
                );
            }
        }
    }
    let sha = sha
        .or_else(|| git(&dir, &["rev-parse", "--short=7", "HEAD"]))
        .unwrap_or_else(|| "unknown".into());
    let branch = branch
        .or_else(|| git(&dir, &["symbolic-ref", "-q", "--short", "HEAD"]))
        .unwrap_or_else(|| {
            if sha == "unknown" {
                "unknown".into()
            } else {
                "detached".into()
            }
        });
    // Keep a test-only watermark out of the compiler environment watched
    // by cc-rs. A project-wide reproducible build still uses SOURCE_DATE_EPOCH.
    let time = ["H2_BUILD_UNIX", "SOURCE_DATE_EPOCH"]
        .into_iter()
        .find_map(|key| std::env::var(key).ok()?.parse::<u64>().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs())
        });
    println!("cargo:rustc-env=H2_BUILD_SHA={sha}");
    println!("cargo:rustc-env=H2_BUILD_BRANCH={branch}");
    println!("cargo:rustc-env=H2_BUILD_UNIX={time}");
}
