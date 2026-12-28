//! `h2 update`: a checkout from "new commits landed" to "game and Studio
//! ready to run", doing only what changed (docs/apps/cli/building.md,
//! "Fast update").
//!
//! 1. `--pull`: `git pull --ff-only`, refused on a tree with uncommitted
//!    changes.
//! 2. Rust: `h2`, `h2studio` and `level-view` in the play profile with the
//!    selection of `cargo h2-all`. Build the model runner separately so
//!    its features do not enter that build. Skipped when the receipt
//!    in the git directory
//!    (`<git dir>/h2-update`) says this commit was built and nothing that
//!    feeds Rust changed since.
//! 3. Image: the freshly built `h2 update --image-step` runs Play's module
//!    check (`boot::tier::plan`, then `boot::tier::prepare`) on Play's image
//!    folder. Only the new binary carries the new generator hash
//!    (crates/runtime/recomp/build.rs), so the check runs there, and its
//!    emit receipt and `H2_OBJ_CACHE` recompile only the shards that changed.
//! 4. Install: `h2`, Studio and its helpers copied side by side into the folder the
//!    running `h2` was installed in, else `~/.cargo/bin` (`--install DIR`
//!    picks another, `--no-install` skips it). It replaces `cargo install`,
//!    which builds in a new temporary target every time and installs no
//!    editor: the build here uses the checkout's own target folder.
//! 5. App (macOS): `~/Applications/ick.app`, which holds a copy of the
//!    installed `h2studio` and starts it through the installed `h2 studio`
//!    (crate::studio_app; `--app-dir`, `--no-app`); with
//!    `--dock`, a Dock tile for it, once. `--app-only` does only this.

use std::ffi::OsString;
use std::fmt::Display;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use anyhow::{Context, Result, bail, ensure};
use cli_help::Help;

use crate::studio_app;

/// Studio's binary, installed beside `h2` (crates/apps/studio).
pub(crate) const EDITOR_BIN: &str = "h2studio";
/// The renderer Studio shows a level with before the game is up, beside it
/// (docs/apps/studio/level-view.md). Also its package's name.
const LEVEL_BIN: &str = "level-view";
/// Studio's local texture model runner, installed beside the renderer.
pub(crate) const UPSCALE_BIN: &str = "texture-upscale-run";
/// The installed game binary's file name.
const H2_BIN: &str = if cfg!(windows) { "h2.exe" } else { "h2" };

static HELP: Help = Help {
    name: "h2 update",
    usage: &["h2 update [OPTIONS]"],
    summary: "Rebuild h2, h2studio and the game image from a checkout and install them, doing only what changed.",
    commands: &[],
    options: &[
        ("--pull", "git pull --ff-only first; refused when the tree has uncommitted changes"),
        ("--dry-run", "say what each step would rebuild and why, and change nothing"),
        ("--install <DIR>", "install h2, h2studio and Studio's helpers in DIR (default: where this h2 is installed, else ~/.cargo/bin)"),
        ("--no-install", "leave the installed programs alone"),
        ("--app-dir <DIR>", "macOS: where ick.app, Studio's app for the Dock, goes (default: ~/Applications)"),
        ("--no-app", "macOS: leave ick.app alone"),
        ("--app-only", "macOS: only write ick.app for the installed h2, nothing else"),
        ("--dock", "macOS: add ick.app to the Dock, once; never when it is already there"),
        ("--no-image", "leave the game image alone"),
        ("--force", "run cargo even when the receipt says this commit is built"),
        ("--disc <PATH>", "the disc the image is built from (default: $H2_DISC, else disc/ in the checkout)"),
        ("--out <PATH>", "the image folder (default: Play's, $H2_IMAGE, else $TMPDIR/h2boot)"),
        ("--repo <DIR>", "the checkout (default: the one this h2 runs in or was built from)"),
    ],
    sections: &[(
        "ENVIRONMENT",
        &[
            ("H2_OPT", "the image's clang level; keep it the same for h2 play"),
            ("H2_TIER", "fast updates the fast tier's module; anything else clang's"),
            ("H2_OBJ_CACHE", "shared clang objects (default here: the user cache's h2recomp/obj)"),
        ],
    )],
    examples: &["h2 update --pull", "h2 update --dry-run --pull", "h2 update --pull --no-install", "h2 update --app-only --dock"],
    see: &["docs/apps/cli/building.md"],
};

pub(crate) fn run(args: Vec<String>) -> Result<()> {
    let o = parse(args)?;
    if o.image_step {
        return image_step(&o);
    }
    if o.app_only {
        return app_only(&o);
    }
    update(&o)
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Opts {
    pull: bool,
    dry_run: bool,
    force: bool,
    no_image: bool,
    /// The internal image step the parent runs in the new `h2`.
    image_step: bool,
    /// `--install DIR`.
    install: Option<PathBuf>,
    no_install: bool,
    /// `--app-dir DIR`: where ick.app goes.
    app_dir: Option<PathBuf>,
    no_app: bool,
    app_only: bool,
    dock: bool,
    disc: Option<PathBuf>,
    out: Option<PathBuf>,
    repo: Option<PathBuf>,
}

fn parse(args: Vec<String>) -> Result<Opts> {
    let mut o = Opts::default();
    let mut it = args.into_iter();
    let value = |flag: &str, next: Option<String>| next.map(PathBuf::from).ok_or_else(|| HELP.error(format!("{flag} needs a value")));
    while let Some(a) = it.next() {
        match a.as_str() {
            "--pull" => o.pull = true,
            "--dry-run" => o.dry_run = true,
            "--force" => o.force = true,
            "--no-image" => o.no_image = true,
            "--image-step" => o.image_step = true,
            "--install" => o.install = Some(value("--install", it.next())?),
            "--no-install" => o.no_install = true,
            "--app-dir" => o.app_dir = Some(value("--app-dir", it.next())?),
            "--no-app" => o.no_app = true,
            "--app-only" => o.app_only = true,
            "--dock" => o.dock = true,
            "--disc" => o.disc = Some(value("--disc", it.next())?),
            "--out" => o.out = Some(value("--out", it.next())?),
            "--repo" => o.repo = Some(value("--repo", it.next())?),
            "-h" | "--help" => HELP.exit(),
            _ => return Err(HELP.error(format!("unknown argument {a:?}"))),
        }
    }
    Ok(o)
}

/// One step's line: its name, how long it took, what it did or skipped.
fn step(name: &str, since: Instant, msg: impl Display) {
    println!("{name:<7}{:>6.1}s  {msg}", since.elapsed().as_secs_f64());
}

fn update(o: &Opts) -> Result<()> {
    let repo = checkout(o.repo.as_deref())?;
    let git_dir = PathBuf::from(git(&repo, &["rev-parse", "--absolute-git-dir"])?);
    let receipt_path = git_dir.join("h2-update");
    let receipt = std::fs::read_to_string(&receipt_path).ok().and_then(|t| Receipt::parse(&t));
    println!("update: {}{}", repo.display(), if o.dry_run { " (dry run: nothing changes)" } else { "" });

    // 1. Pull.
    let t = Instant::now();
    let dirty = dirty_files(&repo)?;
    let mut head = git(&repo, &["rev-parse", "HEAD"])?;
    if o.pull {
        if !dirty.is_empty() {
            step("pull", t, format!("stopped: {} has uncommitted changes ({})", repo.display(), list(&dirty)));
            bail!("not pulling into a tree with uncommitted changes; commit or stash them, or run without --pull");
        }
        if o.dry_run {
            git(&repo, &["fetch", "--quiet"])?;
            let upstream = git(&repo, &["rev-parse", "@{u}"])?;
            let ff = Command::new("git")
                .current_dir(&repo)
                .args(["merge-base", "--is-ancestor", "HEAD", "@{u}"])
                .status()
                .context("running git")?
                .success();
            ensure!(ff, "HEAD and its upstream have diverged; git pull --ff-only would refuse");
            let n = git(&repo, &["rev-list", "--count", "HEAD..@{u}"])?;
            step("pull", t, format!("would fast-forward {n} commit(s) to {}", short(&upstream)));
            head = upstream;
        } else {
            let status = Command::new("git")
                .current_dir(&repo)
                .args(["pull", "--ff-only", "--quiet"])
                .status()
                .context("running git pull")?;
            ensure!(status.success(), "git pull --ff-only failed ({status})");
            let after = git(&repo, &["rev-parse", "HEAD"])?;
            if after == head {
                step("pull", t, "already up to date");
            } else {
                let n = git(&repo, &["rev-list", "--count", &format!("{head}..{after}")])?;
                step("pull", t, format!("fast-forwarded {n} commit(s), {} to {}", short(&head), short(&after)));
            }
            head = after;
        }
    } else {
        step("pull", t, "skipped (no --pull)");
    }
    let changed = receipt.as_ref().and_then(|r| changed_paths(&repo, &r.head, &head, &dirty));

    // 2. Rust.
    let t = Instant::now();
    let present = receipt.as_ref().is_some_and(|r| {
        r.h2.is_file() && r.editor.is_file() && studio_helpers(&r.editor).iter().all(|bin| bin.is_file())
    });
    let rust = plan_rust(&RustFacts {
        receipt: receipt.as_ref(),
        binaries_present: present,
        changed: changed.as_deref(),
        force: o.force,
    });
    let built: Option<(PathBuf, PathBuf)> = match &rust {
        RustStep::Skip(why) => {
            let r = receipt.as_ref().expect("a skip has a receipt");
            step("rust", t, format!("skipped: {why}"));
            if !o.dry_run && r.head != head {
                Receipt { head: head.clone(), ..r.clone() }.write(&receipt_path)?;
            }
            Some((r.h2.clone(), r.editor.clone()))
        }
        RustStep::Build(why) if o.dry_run => {
            step("rust", t, format!("would build h2, {EDITOR_BIN} and its helpers (play profile): {why}"));
            None
        }
        RustStep::Build(why) => {
            let running = std::env::current_exe().ok();
            let in_use = Aside::of(outputs(receipt.as_ref(), running.as_deref()))?;
            let b = cargo_build(&repo)?;
            drop(in_use);
            let (h2, editor) = (b.h2.context("cargo built no h2")?, b.editor.with_context(|| format!("cargo built no {EDITOR_BIN}"))?);
            for bin in studio_helpers(&editor) {
                ensure!(bin.is_file(), "cargo built no {}", bin.display());
            }
            Receipt { head: head.clone(), dirty: !dirty.is_empty(), h2: h2.clone(), editor: editor.clone() }.write(&receipt_path)?;
            step("rust", t, format!("built h2, {EDITOR_BIN} and its helpers, {} crate(s) compiled ({why})", b.compiled));
            Some((h2, editor))
        }
    };

    // 3. The game image.
    let t = Instant::now();
    if o.no_image {
        step("image", t, "skipped (--no-image)");
    } else {
        match &built {
            Some((h2, _)) => run_image_step(h2, o)?,
            None => {
                let fast = boot::tier::Choice::from_env()? == boot::tier::Choice::Fast;
                let msg = match guess_image(changed.as_deref(), fast) {
                    ImageGuess::Rebuild(paths) => format!("would rebuild: {} changed", list(&paths)),
                    ImageGuess::Same => "would stay: no generator input changed (the new h2 checks its stamp after the build)".into(),
                    ImageGuess::Unknown => "the new h2 checks the stamp after the build".into(),
                };
                step("image", t, msg);
            }
        }
    }

    // 4. Install.
    let t = Instant::now();
    let mut installed = None;
    if o.no_install {
        step("install", t, "skipped (--no-install)");
    } else {
        let running = std::env::current_exe().ok();
        let home = std::env::home_dir();
        let dir = install_dir(o.install.as_deref(), running.as_deref(), home.as_deref())?;
        installed = Some(dir.join(H2_BIN));
        match &built {
            None => step("install", t, format!("would copy h2, {EDITOR_BIN} and its helpers into {} after the build", dir.display())),
            Some((h2, editor)) => {
                if !o.dry_run {
                    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
                }
                let mut copied = Vec::new();
                let helpers = studio_helpers(editor);
                for src in [h2, editor].into_iter().chain(&helpers) {
                    let name = src.file_name().context("binary name")?;
                    let dst = dir.join(name);
                    if same_contents(src, &dst) {
                        continue;
                    }
                    copied.push(name.to_string_lossy().into_owned());
                    if !o.dry_run {
                        copy_atomic(src, &dst)?;
                    }
                }
                let verb = if o.dry_run { "would copy" } else { "copied" };
                let msg = if copied.is_empty() {
                    format!("skipped: {} already has these programs", dir.display())
                } else {
                    format!("{verb} {} into {}", copied.join(" and "), dir.display())
                };
                step("install", t, msg);
            }
        }
    }

    // 5. ick.app, then the Dock with --dock.
    app_steps(o, installed.as_deref())
}

/// `--app-only`: ick.app for the installed h2 (the running one, or the one
/// in `--install DIR`), then the Dock with `--dock`. No checkout needed.
fn app_only(o: &Opts) -> Result<()> {
    let running = std::env::current_exe().ok();
    let home = std::env::home_dir();
    let dir = install_dir(o.install.as_deref(), running.as_deref(), home.as_deref())?;
    let h2 = dir.join(H2_BIN);
    ensure!(h2.is_file(), "no h2 in {}; install it first: h2 update", dir.display());
    // Studio looks here for its helpers. With no h2studio the app itself is
    // refused (`studio_app::install`).
    for helper in studio_helpers(&h2) {
        if !helper.is_file() {
            eprintln!("warning: missing {}; h2 update installs it", helper.display());
        }
    }
    app_steps(o, Some(&h2))
}

/// Writes ick.app to run `h2 studio` from `h2` (`None`: `--no-install`, so
/// the app is left alone), then adds it to the Dock with `--dock`. macOS
/// only (docs/apps/cli/building.md, "ick in the Dock").
fn app_steps(o: &Opts, h2: Option<&Path>) -> Result<()> {
    let t = Instant::now();
    if !cfg!(target_os = "macos") {
        if o.dock || o.app_only || o.app_dir.is_some() {
            step("app", t, "skipped: ick.app is macOS only");
        }
        return Ok(());
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let dir = match &o.app_dir {
        Some(d) => d.clone(),
        None => studio_app::default_dir(home.as_deref())?,
    };
    let app = dir.join(studio_app::APP_NAME);
    match h2 {
        _ if o.no_app => step("app", t, "skipped (--no-app)"),
        None => step("app", t, "skipped (--no-install)"),
        Some(h2) if o.dry_run => step("app", t, format!("would write {} to run {} studio", app.display(), h2.display())),
        Some(h2) => {
            let env = studio_app::recorded_env(|k| std::env::var_os(k), obj_cache().as_deref());
            let msg = if studio_app::install(h2, &dir, &env)? {
                format!("wrote {} to run {} studio", app.display(), h2.display())
            } else {
                format!("skipped: {} already has this {EDITOR_BIN}", app.display())
            };
            step("app", t, msg);
        }
    }
    if o.dock {
        let t = Instant::now();
        let msg = match studio_app::pin(&app, o.dry_run)? {
            studio_app::Pinned::Already => format!("skipped: {} is already in the Dock", app.display()),
            studio_app::Pinned::WouldAdd => format!("would add {} to the Dock", app.display()),
            studio_app::Pinned::Added => format!("added {} to the Dock", app.display()),
        };
        step("dock", t, msg);
    }
    Ok(())
}

/// The checkout: `--repo`, the one `cargo run` runs in, the current
/// directory's, else the one this h2 was built from.
fn checkout(explicit: Option<&Path>) -> Result<PathBuf> {
    let is_checkout = |d: &Path| d.join("crates/apps/cli/Cargo.toml").is_file();
    if let Some(d) = explicit {
        ensure!(is_checkout(d), "{} is not an h2recomp checkout", d.display());
        return Ok(d.to_path_buf());
    }
    if let Some(d) = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from)
        && let Some(root) = d.ancestors().nth(3)
        && is_checkout(root)
    {
        return Ok(root.to_path_buf());
    }
    if let Ok(cwd) = std::env::current_dir()
        && let Ok(top) = git(&cwd, &["rev-parse", "--show-toplevel"])
        && is_checkout(Path::new(&top))
    {
        return Ok(top.into());
    }
    let baked = cli_common::repo_root();
    if is_checkout(&baked) {
        return Ok(baked.canonicalize().unwrap_or(baked));
    }
    bail!("no h2recomp checkout here or at {}; give one with --repo DIR", baked.display())
}

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git").current_dir(dir).args(args).output().context("running git")?;
    ensure!(
        out.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Tracked files with uncommitted changes, staged or not.
fn dirty_files(repo: &Path) -> Result<Vec<String>> {
    Ok(porcelain_paths(&git(repo, &["status", "--porcelain", "--untracked-files=no"])?))
}

fn porcelain_paths(text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| l.len() > 3)
        .map(|l| {
            let p = &l[3..];
            p.rsplit_once(" -> ").map_or(p, |(_, to)| to).to_owned()
        })
        .collect()
}

/// The files that differ between the last update's commit and `head`,
/// with the uncommitted ones. `None` when that commit is not in this
/// repository (rewritten history, another clone).
fn changed_paths(repo: &Path, base: &str, head: &str, dirty: &[String]) -> Option<Vec<String>> {
    git(repo, &["cat-file", "-e", &format!("{base}^{{commit}}")]).ok()?;
    let mut paths: Vec<String> = git(repo, &["diff", "--name-only", base, head])
        .ok()?
        .lines()
        .map(str::to_owned)
        .chain(dirty.iter().cloned())
        .collect();
    paths.sort();
    paths.dedup();
    Some(paths)
}

fn short(sha: &str) -> &str {
    &sha[..sha.len().min(10)]
}

/// Up to three paths and how many more.
fn list(paths: &[String]) -> String {
    let mut s = paths.iter().take(3).map(String::as_str).collect::<Vec<_>>().join(", ");
    if paths.len() > 3 {
        s.push_str(&format!(" and {} more", paths.len() - 3));
    }
    s
}

/// What the last update built, in `<git dir>/h2-update`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Receipt {
    head: String,
    /// The tree had uncommitted changes when it was built.
    dirty: bool,
    h2: PathBuf,
    editor: PathBuf,
}

impl Receipt {
    fn parse(text: &str) -> Option<Self> {
        let mut r = Receipt::default();
        for line in text.lines() {
            let (k, v) = line.split_once(' ')?;
            match k {
                "head" => r.head = v.to_owned(),
                "dirty" => r.dirty = v == "true",
                "h2" => r.h2 = v.into(),
                "editor" => r.editor = v.into(),
                _ => {}
            }
        }
        (!r.head.is_empty() && !r.h2.as_os_str().is_empty() && !r.editor.as_os_str().is_empty()).then_some(r)
    }

    fn render(&self) -> String {
        format!(
            "head {}\ndirty {}\nh2 {}\neditor {}\n",
            self.head,
            self.dirty,
            self.h2.display(),
            self.editor.display()
        )
    }

    fn write(&self, path: &Path) -> Result<()> {
        std::fs::write(path, self.render()).with_context(|| format!("writing {}", path.display()))
    }
}

/// What the Rust step decides from.
struct RustFacts<'a> {
    receipt: Option<&'a Receipt>,
    /// The programs from the last build still exist.
    binaries_present: bool,
    /// Files changed since the receipt's commit, uncommitted ones included.
    changed: Option<&'a [String]>,
    force: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum RustStep {
    Skip(String),
    Build(String),
}

/// Whether cargo runs. A skip needs proof that the binaries are this
/// tree's; anything less runs cargo, which rebuilds only what changed.
fn plan_rust(f: &RustFacts) -> RustStep {
    let Some(r) = f.receipt else {
        return RustStep::Build("no build recorded by h2 update yet".into());
    };
    if f.force {
        return RustStep::Build("--force".into());
    }
    if !f.binaries_present {
        return RustStep::Build("the binaries the last update built are gone".into());
    }
    if r.dirty {
        return RustStep::Build("the last build had uncommitted changes".into());
    }
    let Some(changed) = f.changed else {
        return RustStep::Build(format!("{} is not in this repository", short(&r.head)));
    };
    let rust: Vec<String> = changed.iter().filter(|p| feeds_rust(p)).cloned().collect();
    if !rust.is_empty() {
        return RustStep::Build(format!("{} changed since {}", list(&rust), short(&r.head)));
    }
    if changed.is_empty() {
        RustStep::Skip(format!("{} is built, nothing changed", short(&r.head)))
    } else {
        RustStep::Skip(format!("only docs changed since {} ({})", short(&r.head), list(changed)))
    }
}

/// Whether a changed path can change a binary. Only the docs tree, CI
/// workflows and top-level Markdown are left out: crates embed their own
/// READMEs and content files.
fn feeds_rust(path: &str) -> bool {
    !(path.starts_with("docs/") || path.starts_with(".github/") || (!path.contains('/') && path.ends_with(".md")))
}

/// What the module's build stamp hashes (crates/runtime/recomp/build.rs,
/// `GENERATOR_SOURCE_HASH`), from the checkout's root, plus the module ABI
/// version and the lift pruning inputs the stamp records. A test keeps the
/// list in step with build.rs.
const IMAGE_INPUTS: &[&str] = &[
    "crates/formats/xbe/src",
    "crates/recompiler/analyze/src",
    "crates/recompiler/ir/src",
    "crates/recompiler/lift/src",
    "crates/recompiler/opt/src",
    "crates/recompiler/emit/src",
    "crates/recompiler/emit/c",
    "crates/recompiler/x87/src",
    "crates/runtime/runtime/include",
    "crates/runtime/recomp/c",
    "crates/runtime/recomp/src/render_entries.rs",
    "crates/runtime/runtime/src/cpu.rs",
    "crates/runtime/recomp/src/prune.rs",
];

/// What the fast tier's stamp adds (`FAST_TIER_SOURCE_HASH`). Its
/// `Cargo.lock` part is the Cranelift packages' entries only, so a lock
/// change is a maybe.
const FAST_INPUTS: &[&str] = &[
    "crates/recompiler/clif/src",
    "crates/recompiler/lowering/src",
    "crates/recompiler/simd/src",
    "crates/formats/map/src/arena.rs",
    "Cargo.lock",
];

#[derive(Debug, PartialEq, Eq)]
enum ImageGuess {
    /// These changed paths feed the module's stamp.
    Rebuild(Vec<String>),
    /// None did.
    Same,
    /// No record of what changed.
    Unknown,
}

/// A dry run's forecast for the image before the new h2 exists to check
/// the stamp itself.
fn guess_image(changed: Option<&[String]>, fast: bool) -> ImageGuess {
    let Some(changed) = changed else { return ImageGuess::Unknown };
    let hit: Vec<String> = changed.iter().filter(|p| feeds_image(p, fast)).cloned().collect();
    if hit.is_empty() { ImageGuess::Same } else { ImageGuess::Rebuild(hit) }
}

fn feeds_image(path: &str, fast: bool) -> bool {
    let lists: &[&[&str]] = if fast { &[IMAGE_INPUTS, FAST_INPUTS] } else { &[IMAGE_INPUTS] };
    // build.rs hashes the .rs, .c and .h files of its folders.
    let source = [".rs", ".c", ".h"].iter().any(|e| path.ends_with(e));
    lists.iter().flat_map(|l| l.iter()).any(|i| path == *i || (source && path.starts_with(&format!("{i}/"))))
}

const JOINT_BUILD: &[&str] = &["-p", "cli", "-p", "studio", "-p", LEVEL_BIN, "--bin", "h2", "--bin", EDITOR_BIN, "--bin", LEVEL_BIN];
pub(crate) const UPSCALE_BUILD: &[&str] = &["-p", UPSCALE_BIN, "--bin", UPSCALE_BIN];

fn cargo_args(manifest: &Path, selection: &[&str]) -> Vec<OsString> {
    let mut a: Vec<OsString> = ["build", "--profile", "play", "--locked", "--message-format", "json-render-diagnostics", "--manifest-path"]
        .iter()
        .map(OsString::from)
        .collect();
    a.push(manifest.into());
    a.extend(selection.iter().map(OsString::from));
    a
}

/// What cargo's JSON messages say it built.
#[derive(Debug, Default, PartialEq, Eq)]
struct Built {
    h2: Option<PathBuf>,
    editor: Option<PathBuf>,
    /// Crates compiled rather than found fresh.
    compiled: usize,
}

impl Built {
    fn read(&mut self, line: &str) {
        let Ok(m) = serde_json::from_str::<serde_json::Value>(line) else { return };
        if m["reason"] != "compiler-artifact" {
            return;
        }
        if m["fresh"] == false {
            self.compiled += 1;
        }
        let Some(exe) = m["executable"].as_str() else { return };
        match m["target"]["name"].as_str() {
            Some("h2") => self.h2 = Some(exe.into()),
            Some(name) if name == EDITOR_BIN => self.editor = Some(exe.into()),
            _ => {}
        }
    }
}

fn cargo_build(repo: &Path) -> Result<Built> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut built = Built::default();
    // The joint selection is cargo h2-all. Keep the model runner's feature
    // set isolated with its own invocation.
    let manifest = repo.join("Cargo.toml");
    for (selection, label) in [(JOINT_BUILD, "the desktop programs"), (UPSCALE_BUILD, UPSCALE_BIN)] {
        let mut child = Command::new(&cargo)
            .current_dir(repo)
            .args(cargo_args(&manifest, selection))
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .with_context(|| format!("running {}", cargo.to_string_lossy()))?;
        for line in BufReader::new(child.stdout.take().context("cargo's output")?).lines() {
            built.read(&line?);
        }
        let status = child.wait()?;
        ensure!(status.success(), "building {label} failed ({status})");
    }
    Ok(built)
}

/// The shared clang object cache an update uses when `H2_OBJ_CACHE` is
/// unset (docs/recompiler/emit/build-cache.md).
fn obj_cache() -> Option<PathBuf> {
    host_dirs::cache().map(|cache| cache.join("obj"))
}

/// Runs the image step in `h2`, the binary this update built.
fn run_image_step(h2: &Path, o: &Opts) -> Result<()> {
    let mut c = Command::new(h2);
    c.args(image_step_args(o));
    if std::env::var_os("H2_OBJ_CACHE").is_none_or(|v| v.is_empty())
        && let Some(cache) = obj_cache()
    {
        c.env("H2_OBJ_CACHE", cache);
    }
    let status = c.status().with_context(|| format!("running {}", h2.display()))?;
    ensure!(status.success(), "updating the game image failed ({status})");
    Ok(())
}

fn image_step_args(o: &Opts) -> Vec<OsString> {
    let mut a = vec![OsString::from("update"), "--image-step".into()];
    if o.dry_run {
        a.push("--dry-run".into());
    }
    for (flag, v) in [("--disc", &o.disc), ("--out", &o.out)] {
        if let Some(v) = v {
            a.push(flag.into());
            a.push(v.into());
        }
    }
    a
}

/// Play's module check on Play's image folder, in the new h2.
fn image_step(o: &Opts) -> Result<()> {
    let t = Instant::now();
    let disc = match &o.disc {
        Some(d) => d.clone(),
        None => match cli_common::default_disc() {
            Ok(d) => d,
            Err(e) => {
                step("image", t, format!("skipped: {e:#}"));
                return Ok(());
            }
        },
    };
    let out = o.out.clone().unwrap_or_else(crate::play_cmd::default_image_dir);
    let xbe = boot::read_xbe(&disc).with_context(|| format!("opening {}", disc.display()))?;
    // Nothing runs here, so a `bridge` start's quick module is not wanted:
    // the update builds clang's.
    let choice = match boot::tier::Choice::from_env()? {
        boot::tier::Choice::Bridge => boot::tier::Choice::Clang,
        c => c,
    };
    let plan = boot::tier::plan(&xbe, &out, choice);
    let opt = std::env::var("H2_OPT").ok().filter(|v| !v.is_empty());
    let what = format!(
        "{} tier in {}, {}",
        plan.tier.name(),
        out.display(),
        opt.map_or_else(|| "H2_OPT unset".to_owned(), |v| format!("H2_OPT={v}"))
    );
    if !plan.build {
        step("image", t, format!("image up to date ({what})"));
        return Ok(());
    }
    let why = stale_reason(&xbe, &plan);
    if o.dry_run {
        step("image", t, format!("would rebuild: {why} ({what})"));
        return Ok(());
    }
    let jobs = std::thread::available_parallelism().map_or(4, |n| n.get());
    boot::tier::prepare(&xbe, &disc, &out, choice, jobs, false).context("updating the game image")?;
    step("image", t, format!("rebuilt: {why} ({what})"));
    Ok(())
}

fn stale_reason(xbe: &[u8], plan: &boot::tier::Plan) -> String {
    let Ok(old) = std::fs::read_to_string(boot::stamp_path(&plan.dylib)) else {
        return "no module yet".into();
    };
    let new = match plan.tier {
        boot::tier::Tier::Fast => boot::tier::fast_stamp(xbe),
        _ => boot::build_stamp(xbe),
    };
    let changes = stamp_changes(&old, &new);
    if changes.is_empty() {
        "the module is missing".into()
    } else {
        format!("{} changed", changes.join(", "))
    }
}

/// The fields of a module stamp, by name, as `recomp`'s `stamp_for` and
/// `tier::fast_stamp_with` write them.
const STAMP_FIELDS: &[(&str, &str)] = &[
    ("xbe", "the disc image"),
    ("generator", "the generator sources"),
    ("entries", "the retail entries"),
    ("pruning", "the lift pruning"),
    ("passes", "the IR passes"),
    ("codegen", "the code generation"),
    ("abi", "the module ABI"),
    ("flags", "the compiler flags (H2_OPT)"),
];

/// What differs between two stamps, by field.
fn stamp_changes(old: &str, new: &str) -> Vec<&'static str> {
    fn fields(s: &str) -> Vec<(&'static str, String)> {
        let mut out: Vec<(&'static str, String)> = vec![("", String::new())];
        for word in s.split_whitespace() {
            match STAMP_FIELDS.iter().find(|&&(k, _)| k == word) {
                Some(&(k, _)) if !out.iter().any(|&(seen, _)| seen == k) => out.push((k, String::new())),
                _ => {
                    let v = &mut out.last_mut().expect("a field").1;
                    v.push(' ');
                    v.push_str(word);
                }
            }
        }
        out
    }
    fn get<'a>(f: &'a [(&'static str, String)], k: &str) -> Option<&'a str> {
        f.iter().find(|&&(n, _)| n == k).map(|(_, v)| v.as_str())
    }
    let (a, b) = (fields(old), fields(new));
    let mut changes: Vec<&'static str> = STAMP_FIELDS
        .iter()
        .filter(|&&(k, _)| get(&a, k) != get(&b, k))
        .map(|&(_, name)| name)
        .collect();
    if changes.is_empty() && old != new {
        changes.push("the stamp");
    }
    changes
}

/// Where the install step puts `h2` and `h2studio`: `--install DIR`, the
/// folder of the running `h2` when that is an installed copy, else
/// `~/.cargo/bin` (where `cargo install` put it).
fn install_dir(explicit: Option<&Path>, running: Option<&Path>, home: Option<&Path>) -> Result<PathBuf> {
    if let Some(d) = explicit {
        ensure!(d.is_dir(), "--install {}: no such folder", d.display());
        return Ok(d.to_path_buf());
    }
    if let Some(dir) = running.and_then(Path::parent)
        && !in_cargo_target(dir)
    {
        return Ok(dir.to_path_buf());
    }
    Ok(home.context("no home folder is set; give the folder: --install DIR")?.join(".cargo/bin"))
}

/// Whether `dir` is a cargo output folder (`<target>/play`,
/// `<target>/<triple>/play`): cargo marks a target's root with
/// `CACHEDIR.TAG`.
fn in_cargo_target(dir: &Path) -> bool {
    dir.ancestors().take(3).any(|a| a.join("CACHEDIR.TAG").is_file())
}

/// Whether two files hold the same bytes (false when either is missing).
fn same_contents(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else { return false };
    if ma.len() != mb.len() {
        return false;
    }
    let (Ok(fa), Ok(fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else { return false };
    let (mut ra, mut rb) = (BufReader::with_capacity(1 << 20, fa), BufReader::with_capacity(1 << 20, fb));
    let (mut ba, mut bb) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    loop {
        let (Ok(na), Ok(nb)) = (read_full(&mut ra, &mut ba), read_full(&mut rb, &mut bb)) else { return false };
        if na != nb || ba[..na] != bb[..nb] {
            return false;
        }
        if na == 0 {
            return true;
        }
    }
}

fn read_full(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// What marks a program moved aside while it runs ([`Aside`]).
const OLD: &str = ".old-";

/// Programs moved aside so that new ones can take their names. Windows does
/// not let a running program's file be written or replaced, but renames it,
/// and `h2 update` replaces the very `h2.exe` that runs it. Dropped, one
/// that nothing replaced has its name back, and the others go once they no
/// longer run: the next update removes what this one cannot.
#[derive(Default)]
struct Aside(Vec<(PathBuf, PathBuf)>);

impl Aside {
    /// Moves those of `files` that Windows would not let be written. A Unix
    /// system lets them all.
    fn of(files: impl IntoIterator<Item = PathBuf>) -> Result<Aside> {
        let mut aside = Aside::default();
        for file in files {
            if cfg!(windows) && file.is_file() {
                sweep_old(&file);
                // Written, not appended to: only that is refused.
                if std::fs::OpenOptions::new().write(true).open(&file).is_err() {
                    aside.take(&file)?;
                }
            }
        }
        Ok(aside)
    }

    fn take(&mut self, file: &Path) -> Result<()> {
        let name = file.file_name().context("a program's name")?.to_string_lossy();
        let old = file.with_file_name(format!("{name}{OLD}{}", std::process::id()));
        std::fs::rename(file, &old).with_context(|| format!("moving {}, which is running, aside", file.display()))?;
        self.0.push((file.to_path_buf(), old));
        Ok(())
    }
}

impl Drop for Aside {
    fn drop(&mut self) {
        for (file, old) in &self.0 {
            let _ = if file.exists() { std::fs::remove_file(old) } else { std::fs::rename(old, file) };
        }
    }
}

/// Removes what earlier updates moved aside for `file` and has ended since.
fn sweep_old(file: &Path) {
    let Some(prefix) = file.file_name().map(|n| format!("{}{OLD}", n.to_string_lossy())) else { return };
    for other in file.parent().and_then(|dir| dir.read_dir().ok()).into_iter().flatten().flatten() {
        if other.file_name().to_string_lossy().starts_with(&prefix) {
            let _ = std::fs::remove_file(other.path());
        }
    }
}

fn studio_helpers(beside: &Path) -> [PathBuf; 2] {
    [LEVEL_BIN, UPSCALE_BIN].map(|name| beside.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
}

/// The files the build writes its programs to, where the last build or this
/// `h2` says they are: each is one file under two names, cargo's in the
/// profile's folder and the linker's, by the crate's name, in its `deps`.
fn outputs(receipt: Option<&Receipt>, running: Option<&Path>) -> Vec<PathBuf> {
    let last = receipt.and_then(|r| r.h2.parent());
    let own = running.and_then(Path::parent).filter(|dir| in_cargo_target(dir));
    let mut dirs: Vec<&Path> = last.into_iter().chain(own).collect();
    dirs.dedup();
    let exe = std::env::consts::EXE_SUFFIX;
    dirs.into_iter()
        .flat_map(|dir| {
            ["h2", EDITOR_BIN, LEVEL_BIN, UPSCALE_BIN].into_iter().flat_map(move |name| {
                [dir.join(format!("{name}{exe}")), dir.join("deps").join(format!("{}{exe}", name.replace('-', "_")))]
            })
        })
        .collect()
}

/// Copy beside `dst`, then rename over it, so a running `h2` keeps its
/// file and a failed copy leaves the old one.
fn copy_atomic(src: &Path, dst: &Path) -> Result<()> {
    let name = dst.file_name().context("install name")?.to_string_lossy();
    let tmp = dst.with_file_name(format!(".{name}.update"));
    std::fs::copy(src, &tmp).with_context(|| format!("copying {} to {}", src.display(), tmp.display()))?;
    let _in_use = Aside::of([dst.to_path_buf()])?;
    std::fs::rename(&tmp, dst).with_context(|| format!("replacing {}", dst.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(p: &[&str]) -> Vec<String> {
        p.iter().map(|s| s.to_string()).collect()
    }

    fn receipt() -> Receipt {
        Receipt {
            head: "0123456789abcdef".into(),
            dirty: false,
            h2: "/t/play/h2".into(),
            editor: "/t/play/h2studio".into(),
        }
    }

    fn rust(r: Option<&Receipt>, present: bool, changed: Option<&[String]>, force: bool) -> RustStep {
        plan_rust(&RustFacts { receipt: r, binaries_present: present, changed, force })
    }

    #[test]
    fn help_lists_every_flag() {
        cli_help::assert_help_documented!(
            HELP,
            &[
                "--image-step",
                "--absolute-git-dir",
                "--porcelain",
                "--show-toplevel",
                "--name-only",
                "--ff-only",
                "--quiet",
                "--is-ancestor",
                "--count",
                "--profile",
                "--locked",
                "--message-format",
                "--manifest-path",
                "--bin",
                "-p",
                "-e",
            ]
        );
    }

    #[test]
    fn rust_skips_only_with_proof_the_binaries_are_this_trees() {
        let r = receipt();
        let none: Vec<String> = Vec::new();
        assert!(matches!(rust(Some(&r), true, Some(&none), false), RustStep::Skip(_)));
        let docs = paths(&["docs/apps/cli/building.md", "README.md", ".github/workflows/ci.yml"]);
        assert!(matches!(rust(Some(&r), true, Some(&docs), false), RustStep::Skip(why) if why.contains("only docs")));
        for changed in [
            paths(&["crates/apps/studio/src/app.rs"]),
            paths(&["Cargo.lock"]),
            paths(&["crates/apps/cli/README.md"]),
            paths(&["content/ui/screens/skulls.mp.yaml"]),
            paths(&["docs/x.md", "rust-toolchain.toml"]),
        ] {
            assert!(matches!(rust(Some(&r), true, Some(&changed), false), RustStep::Build(_)), "{changed:?}");
        }
        assert!(matches!(rust(None, false, None, false), RustStep::Build(_)));
        assert!(matches!(rust(Some(&r), false, Some(&none), false), RustStep::Build(_)), "binaries gone");
        assert!(matches!(rust(Some(&r), true, None, false), RustStep::Build(_)), "commit unknown");
        assert_eq!(rust(Some(&r), true, Some(&none), true), RustStep::Build("--force".into()));
        let dirty = Receipt { dirty: true, ..receipt() };
        assert!(matches!(rust(Some(&dirty), true, Some(&none), false), RustStep::Build(_)), "built from edits since reverted");
    }

    #[test]
    fn the_image_rebuilds_only_for_generator_inputs() {
        let emit = paths(&["crates/recompiler/emit/src/c.rs", "crates/apps/studio/src/app.rs"]);
        assert_eq!(guess_image(Some(&emit), false), ImageGuess::Rebuild(paths(&["crates/recompiler/emit/src/c.rs"])));
        for p in ["crates/recompiler/emit/c/rt.h", "crates/runtime/runtime/include/abi.h", "crates/runtime/runtime/src/cpu.rs", "crates/runtime/recomp/c/bridge.c"] {
            assert!(matches!(guess_image(Some(&paths(&[p])), false), ImageGuess::Rebuild(_)), "{p}");
        }
        let studio = paths(&["crates/apps/studio/src/app.rs", "crates/runtime/runtime/src/kernel.rs", "crates/recompiler/emit/README.md", "docs/x.md"]);
        assert_eq!(guess_image(Some(&studio), false), ImageGuess::Same);
        let clif = paths(&["crates/recompiler/clif/src/lib.rs"]);
        assert_eq!(guess_image(Some(&clif), false), ImageGuess::Same);
        assert!(matches!(guess_image(Some(&clif), true), ImageGuess::Rebuild(_)));
        assert!(matches!(guess_image(Some(&paths(&["Cargo.lock"])), true), ImageGuess::Rebuild(_)));
        assert_eq!(guess_image(None, false), ImageGuess::Unknown);
    }

    /// Every folder and file recomp's build.rs hashes is an image input here.
    #[test]
    fn image_inputs_follow_recomps_build_script() {
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/recomp/build.rs");
        let text = std::fs::read_to_string(&build).expect("crates/runtime/recomp/build.rs");
        let mut seen = 0;
        for (i, lit) in text.split('"').enumerate() {
            let path = if i % 2 == 0 {
                continue;
            } else if let Some(root) = lit.strip_prefix("../../../") {
                root.to_owned()
            } else if let Some(crates) = lit.strip_prefix("../../") {
                format!("crates/{crates}")
            } else if lit == "c" || lit == "src/render_entries.rs" {
                format!("crates/runtime/recomp/{lit}")
            } else {
                continue;
            };
            seen += 1;
            assert!(
                IMAGE_INPUTS.contains(&path.as_str()) || FAST_INPUTS.contains(&path.as_str()),
                "{path} feeds the module stamp in build.rs but not update's forecast"
            );
        }
        assert!(seen > 10, "build.rs's inputs were not found");
    }

    #[test]
    fn receipt_round_trips_and_rejects_partial_text() {
        let r = Receipt { dirty: true, h2: "/a b/play/h2".into(), ..receipt() };
        assert_eq!(Receipt::parse(&r.render()), Some(r));
        assert_eq!(Receipt::parse("head abc\n"), None);
        assert_eq!(Receipt::parse(""), None);
    }

    #[test]
    fn options_parse() {
        let p = |a: &[&str]| parse(a.iter().map(|s| s.to_string()).collect()).unwrap();
        assert_eq!(p(&[]), Opts::default(), "installs by default");
        assert_eq!(p(&["--install", "/opt/bin", "--pull"]), Opts { install: Some("/opt/bin".into()), pull: true, ..Opts::default() });
        assert!(p(&["--no-install"]).no_install);
        assert_eq!(
            p(&["--app-only", "--dock", "--app-dir", "/a", "--no-app"]),
            Opts { app_only: true, dock: true, app_dir: Some("/a".into()), no_app: true, ..Opts::default() }
        );
        assert!(!p(&[]).dock, "the Dock only on --dock");
        assert!(parse(vec!["--app-dir".into()]).is_err());
        assert!(parse(vec!["--install".into()]).is_err());
        assert!(parse(vec!["--disc".into()]).is_err());
        assert!(parse(vec!["bogus".into()]).is_err());
        let o = p(&["--dry-run", "--disc", "a.iso", "--out", "img"]);
        assert_eq!(
            image_step_args(&o),
            ["update", "--image-step", "--dry-run", "--disc", "a.iso", "--out", "img"].map(OsString::from)
        );
    }

    #[test]
    fn the_build_is_the_joint_play_build() {
        let args = |selection| cargo_args(Path::new("/src/Cargo.toml"), selection).into_iter().map(|s| s.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let a = args(JOINT_BUILD);
        assert!(a.starts_with(&paths(&["build", "--profile", "play", "--locked"])));
        assert!(a.ends_with(&paths(&["/src/Cargo.toml", "-p", "cli", "-p", "studio", "-p", LEVEL_BIN, "--bin", "h2", "--bin", EDITOR_BIN, "--bin", LEVEL_BIN])));
        let a = args(UPSCALE_BUILD);
        assert!(a.starts_with(&paths(&["build", "--profile", "play", "--locked"])));
        assert!(a.ends_with(&paths(&["/src/Cargo.toml", "-p", UPSCALE_BIN, "--bin", UPSCALE_BIN])));
    }

    #[test]
    fn cargo_messages_name_the_binaries_and_count_compiles() {
        let mut b = Built::default();
        b.read(r#"{"reason":"compiler-artifact","target":{"name":"runtime","kind":["lib"]},"executable":null,"fresh":false}"#);
        b.read(r#"{"reason":"compiler-artifact","target":{"name":"h2","kind":["bin"]},"executable":"/t/play/h2","fresh":false}"#);
        b.read(r#"{"reason":"compiler-artifact","target":{"name":"h2studio","kind":["bin"]},"executable":"/t/play/h2studio","fresh":true}"#);
        b.read(r#"{"reason":"build-finished","success":true}"#);
        b.read("not json");
        assert_eq!(b, Built { h2: Some("/t/play/h2".into()), editor: Some("/t/play/h2studio".into()), compiled: 2 });
    }

    #[test]
    fn stamp_changes_name_the_fields() {
        let old = "xbe 01 generator aa entries 02 pruning 03 passes all codegen Default abi 4 flags [\"-O2\"]\n";
        assert!(stamp_changes(old, old).is_empty());
        let new = old.replace("generator aa", "generator bb").replace("-O2", "-O1");
        assert_eq!(stamp_changes(old, &new), ["the generator sources", "the compiler flags (H2_OPT)"]);
        assert_eq!(stamp_changes(old, &format!("{old}host module 1\n")), ["the compiler flags (H2_OPT)"]);
        assert_eq!(stamp_changes("tier fast xbe 01", "tier clang xbe 01"), ["the stamp"]);
    }

    #[test]
    fn porcelain_names_the_new_path_of_a_rename() {
        assert_eq!(porcelain_paths(" M a.rs\nR  old.rs -> new.rs\nA  b c.rs\n"), paths(&["a.rs", "new.rs", "b c.rs"]));
    }

    #[test]
    fn install_goes_where_this_h2_is_installed_else_cargo_bin() {
        let d = std::env::temp_dir().join(format!("h2-update-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (bin, target) = (d.join("bin"), d.join("target"));
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(target.join("aarch64-apple-darwin/play")).unwrap();
        std::fs::write(target.join("CACHEDIR.TAG"), b"").unwrap();
        let home = d.join("home");
        let at = |running: &Path| install_dir(None, Some(running), Some(&home)).unwrap();
        assert_eq!(at(&bin.join("h2")), bin, "an installed h2 updates itself");
        let cargo_bin = home.join(".cargo/bin");
        assert_eq!(at(&target.join("play/h2")), cargo_bin, "cargo h2 update");
        assert_eq!(at(&target.join("aarch64-apple-darwin/play/h2")), cargo_bin);
        assert_eq!(install_dir(Some(&bin), Some(&target.join("play/h2")), None).unwrap(), bin);
        assert!(install_dir(Some(&d.join("nowhere")), None, Some(&home)).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_program_moved_aside_comes_back_unless_a_new_one_took_its_name() {
        let d = std::env::temp_dir().join(format!("h2-update-aside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (h2, editor) = (d.join("h2.exe"), d.join("h2studio.exe"));
        for file in [&h2, &editor] {
            std::fs::write(file, b"old").unwrap();
        }
        let mut aside = Aside::default();
        aside.take(&h2).unwrap();
        aside.take(&editor).unwrap();
        assert!(!h2.exists() && !editor.exists());
        std::fs::write(&h2, b"new").unwrap();
        drop(aside);
        assert_eq!(std::fs::read(&h2).unwrap(), b"new");
        assert_eq!(std::fs::read(&editor).unwrap(), b"old", "its build failed");
        assert_eq!(d.read_dir().unwrap().count(), 2, "nothing is left beside them");

        // One that still ran at its update goes at the next.
        std::fs::write(d.join("h2.exe.old-1"), b"older").unwrap();
        sweep_old(&h2);
        assert_eq!(d.read_dir().unwrap().count(), 2);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_builds_files_are_the_last_builds_and_this_programs() {
        let d = std::env::temp_dir().join(format!("h2-update-outputs-{}", std::process::id()));
        std::fs::create_dir_all(d.join("play")).unwrap();
        std::fs::write(d.join("CACHEDIR.TAG"), b"").unwrap();
        let exe = std::env::consts::EXE_SUFFIX;
        let own = outputs(None, Some(&d.join("play/h2")));
        assert!(own.contains(&d.join(format!("play/h2{exe}"))));
        assert!(own.contains(&d.join(format!("play/deps/level_view{exe}"))), "the linker's name: {own:?}");
        assert!(own.contains(&d.join(format!("play/texture-upscale-run{exe}"))));
        assert!(own.contains(&d.join(format!("play/deps/texture_upscale_run{exe}"))));
        assert_eq!(own.len(), 8);
        assert!(outputs(None, Some(Path::new("/installed/bin/h2"))).is_empty(), "an installed h2 is no output");
        assert_eq!(outputs(Some(&receipt()), None)[0], Path::new("/t/play").join(format!("h2{exe}")));
        std::fs::remove_dir_all(d).unwrap();
    }

    /// What `h2 update` does to the `h2.exe` that runs it. The test's own
    /// program stands in for it.
    #[cfg(windows)]
    #[test]
    fn a_running_program_is_replaced() {
        const STAYS: &str = "H2_TEST_UPDATE_CHILD";
        if std::env::var_os(STAYS).is_some() {
            let _ = std::io::stdin().read(&mut [0u8; 1]);
            return;
        }
        let d = std::env::temp_dir().join(format!("h2-update-running-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (new, h2) = (d.join("new.exe"), d.join("h2.exe"));
        std::fs::write(&new, b"new").unwrap();
        std::fs::copy(std::env::current_exe().unwrap(), &h2).unwrap();
        let mut running = Command::new(&h2)
            .args(["--exact", "update_cmd::tests::a_running_program_is_replaced"])
            .env(STAYS, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let replaced = copy_atomic(&new, &h2);
        drop(running.stdin.take());
        running.wait().unwrap();
        replaced.unwrap();
        assert_eq!(std::fs::read(&h2).unwrap(), b"new");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn install_copies_only_what_differs() {
        let d = std::env::temp_dir().join(format!("h2-update-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (src, dst) = (d.join("src"), d.join("dst"));
        std::fs::write(&src, b"new h2").unwrap();
        assert!(!same_contents(&src, &dst), "missing");
        std::fs::write(&dst, b"old h2").unwrap();
        assert!(!same_contents(&src, &dst), "same size, other bytes");
        copy_atomic(&src, &dst).unwrap();
        assert!(same_contents(&src, &dst));
        assert!(!d.join(".dst.update").exists());
        std::fs::remove_dir_all(d).unwrap();
    }
}
