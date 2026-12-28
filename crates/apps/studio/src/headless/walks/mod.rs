//! Native proof walks. See docs/apps/studio/proof-walks.md.
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, ensure};
use dear_imgui_rs::Key;

use super::{Headless, ONE_CONTEXT, cine_shots};
use crate::app::{App, being_read, package_doc};
use crate::script::{Button, Step};

mod asset_join;
mod assets;
mod face;
mod film;
mod drawn;
mod geometry;
mod gameplay;
mod landscape;
mod level_checks;
mod mocap;
mod motion;
mod picture;
mod placement;
mod play_changes;
mod ready;
mod sound;
mod spark;
mod world;
mod workspace;

const SIZE: [f32; 2] = [1440., 900.];
const OPEN: &str = "##studio-bar>##bar-maps";

/// Only this survives a restart. In particular it owns no editor state.
struct Run {
    name: &'static str,
    dir: PathBuf,
    data: tempfile::TempDir,
    disc: String,
    number: usize,
    lines: Vec<String>,
    failed: bool,
}

impl Run {
    fn record(&mut self, step: &str, faults: Vec<String>) -> Result<()> {
        self.number += 1;
        let verdict = if faults.is_empty() {
            "yes".to_owned()
        } else {
            format!("broken: {}", faults.join(", ").replace(['\n', '\r'], " "))
        };
        let line = format!("{} | {} {step} | {verdict}\n", self.name, self.number);
        self.failed |= !faults.is_empty();
        self.lines.push(line.clone());
        let mut log = OpenOptions::new().create(true).append(true).open(self.dir.with_file_name("walks.txt"))?;
        log.write_all(line.as_bytes())?;
        Ok(())
    }

    fn open(&mut self) -> Result<Walk<'_>> {
        self.open_with_world(true)
    }

    /// Native ick with nothing open.
    fn start(&mut self, world: bool) -> Result<Walk<'_>> {
        // Launch settings only.
        let app = self.fresh();
        self.open_on(app, world)
    }

    /// ick on this walk's data folder, with nothing opened.
    fn fresh(&self) -> App {
        let mut app = App::new();
        app.set_data_root(self.data.path().join("data"));
        app.edits_to_target();
        app
    }

    /// A walk in `app`, which opens no disc of its own accord.
    fn open_on(&mut self, app: App, world: bool) -> Result<Walk<'_>> {
        let h = Headless::new(SIZE, 1.)?;
        let mut app = Box::new(app);
        app.no_window = true;
        app.loads.background = true;
        app.pairing.game_never = true;
        app.pairing.level_view.enabled = world;
        if !world {
            app.frame.world_beside = Some(false);
        }
        Ok(Walk::of(self, h, app))
    }

    fn open_with_world(&mut self, world: bool) -> Result<Walk<'_>> {
        // Even the ISO is opened in the level picker.
        let mut w = self.start(world)?;
        w.step("disc", |w| {
            w.input(Step::Wait(5))?;
            w.click(OPEN)?;
            if w.h.scene.find("##open-more").is_ok() {
                w.click("##open-more")?;
            }
            crate::probe::want(vec!["##here-source-path".into()]);
            let opened = w.click("###open-browse");
            crate::probe::want(Vec::new());
            opened?;
            w.click("##here-source-path")?;
            w.input(Step::Type(w.run.disc.clone()))?;
            w.key(Key::Enter)?;
            w.until("disc catalogue", |w| w.app.opening_source().is_none() && !w.app.maps().is_empty())
        });
        Ok(w)
    }

}

/// A fatal setup error is a step too. Ordinary failures stay with their
/// step, so an unavailable control cannot skip the rest of the walk.
fn walk(name: &'static str, body: impl FnOnce(&mut Run) -> Result<()>) -> Result<()> {
    walk_bare(name, |run| {
        let disc = cine_shots::disc().context("missing disc/halo2.iso or H2_DISC")?;
        run.disc = disc.canonicalize()?.to_string_lossy().into_owned();
        body(run)
    })
}

/// A walk that opens no disc.
fn walk_bare(name: &'static str, body: impl FnOnce(&mut Run) -> Result<()>) -> Result<()> {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    ensure!(!name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'), "bad walk name");
    let dir = std::env::temp_dir().join("studio-walks").join(name);
    if dir.exists() {
        // A game run may still need the previous package. Never mix its
        // files with a new run, even if the new save fails.
        let previous = tempfile::Builder::new().prefix("previous-").tempdir_in(dir.parent().unwrap())?;
        fs::rename(&dir, previous.path().join(name))?;
        let _ = previous.keep();
    }
    fs::create_dir_all(&dir)?;
    let mut run =
        Run { name, dir, data: tempfile::tempdir()?, disc: String::new(), number: 0, lines: Vec::new(), failed: false };
    if let Err(e) = body(&mut run) {
        run.record("setup", vec![format!("{e:#}")])?;
    }
    ensure!(!run.failed, "\n{}", run.lines.concat());
    Ok(())
}

struct Walk<'a> {
    run: &'a mut Run,
    h: Headless,
    app: Box<App>,
    faults: Vec<String>,
    last: Option<picture::Picture>,
    /// This part of the walk is about something that is still being read.
    mid_read: bool,
    /// The reads that never ended. They are waited for once.
    stuck: usize,
}

impl<'a> Walk<'a> {
    fn of(run: &'a mut Run, h: Headless, app: Box<App>) -> Self {
        Self { run, h, app, faults: Vec::new(), last: None, mid_read: false, stuck: 0 }
    }
}

impl Walk<'_> {
    fn step(&mut self, name: &str, act: impl FnOnce(&mut Self) -> Result<()>) {
        if let Err(e) = act(self) {
            self.faults.push(format!("{e:#}"));
        }
        if let Err(e) = self.read_out() {
            self.faults.push(format!("{e:#}"));
        }
        let path = self.run.dir.join(format!("{:02}-{name}.png", self.run.number + 1));
        if let Err(e) = self.capture(&path) {
            self.faults.push(format!("picture: {e:#}"));
        }
        if let Err(e) = self.run.record(name, std::mem::take(&mut self.faults)) {
            self.run.failed = true;
            self.run.lines.push(format!("writing walks.txt: {e}\n"));
        }
    }

    fn check(&mut self, ok: bool, why: impl Into<String>) {
        if !ok {
            self.faults.push(why.into());
        }
    }

    fn words(&mut self, window: &str, words: &str) {
        self.check(crate::probe::says(window, words), format!("{window} did not draw {words:?}"));
    }

    /// Plays `step`, and waits for what the page then reads: the next press
    /// or look is at what is there to stay. Not within a drag, nor in the
    /// sleeps of [`Walk::until`], which waits for a thing of its own.
    fn input(&mut self, step: Step) -> Result<()> {
        self.h.step(&mut self.app, &step).with_context(|| format!("{step:?}"))?;
        if matches!(step, Step::Move(_) | Step::Hover(_) | Step::Down | Step::Sleep(_)) {
            return Ok(());
        }
        self.read_out()
    }

    /// Draws until nothing the page asked for is being read on a thread
    /// (`app/being_read.rs`). What came in may have the page ask for more, so
    /// it takes a few frames with none. A day that runs has the Sky page read
    /// without end, and is not waited for.
    fn read_out(&mut self) -> Result<()> {
        const QUIET: usize = 3;
        /// As long as a campaign level's first picture has.
        const LIMIT: Duration = Duration::from_secs(180);
        let start = Instant::now();
        let mut quiet = if self.reads() { 0 } else { QUIET };
        while quiet < QUIET {
            if start.elapsed() > LIMIT {
                self.stuck = being_read::running();
                return Err(anyhow!("{} reads had not ended after three minutes: {:?}", self.stuck, self.app.status()));
            }
            self.h.frames(&mut self.app, 1)?;
            quiet += 1;
            if self.reads() {
                quiet = 0;
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        Ok(())
    }

    fn reads(&self) -> bool {
        !self.mid_read && !self.app.pairing.environment.playing() && being_read::running() > self.stuck
    }

    fn click(&mut self, name: &str) -> Result<()> {
        self.input(Step::Click(name.into(), Button::Left))
    }

    /// An off-screen item may have an ID. Bring it into the pane before
    /// pressing, so the click cannot land on a different control.
    fn reveal(&mut self, pane: &str, name: &str) -> Result<()> {
        for _ in 0..24 {
            let win = self.h.scene.windows.iter().find(|w| w.name.contains(pane)).context("missing scrolling pane")?;
            let [_, top, _, bottom] = win.inner;
            let ([_, a, _, b], _) = self.h.scene.find(&format!("{pane}>{name}"))?;
            if a >= top && b <= bottom {
                return Ok(());
            }
            self.h.aim(&format!("win:{pane}"))?;
            self.input(Step::Wait(2))?;
            self.input(Step::Wheel(if a < top { 1. } else { -1. }))?;
        }
        Err(anyhow!("could not scroll {name} into {pane}"))
    }

    fn key(&mut self, key: Key) -> Result<()> {
        self.input(Step::Key(key, 1))
    }

    /// `key` with Command on a Mac and with Ctrl elsewhere, as the window
    /// hands them on: a text box there takes Command+A and not Ctrl+A.
    fn shortcut(&mut self, key: Key, shift: bool) -> Result<()> {
        let command = if cfg!(target_os = "macos") { Key::ModSuper } else { Key::ModCtrl };
        self.h.hold(command, true);
        self.h.hold(Key::ModShift, shift);
        let sent = self.key(key);
        self.h.hold(Key::ModShift, false);
        self.h.hold(command, false);
        sent?;
        self.input(Step::Wait(3))
    }

    fn until(&mut self, what: &str, ready: impl Fn(&Self) -> bool) -> Result<()> {
        self.until_for(Duration::from_secs(60), what, ready)
    }

    fn until_for(&mut self, limit: Duration, what: &str, ready: impl Fn(&Self) -> bool) -> Result<()> {
        let start = Instant::now();
        while !ready(self) {
            ensure!(start.elapsed() < limit, "timed out waiting for {what}: {:?}", self.app.status());
            self.input(Step::Sleep(15))?;
        }
        self.input(Step::Wait(2))
    }

    fn level(&mut self, name: &str) {
        self.step("level", |w| {
            w.choose_level(name)?;
            if w.app.pairing.level_view.enabled {
                w.settled()?;
            }
            Ok(())
        });
    }

    fn choose_level(&mut self, name: &str) -> Result<()> {
        ensure!(!self.app.maps().is_empty(), "disc catalogue unavailable");
        self.click(OPEN)?;
        self.input(Step::Type(name.into()))?;
        self.click(&format!("###here-h2-{name}"))?;
        self.click("###open-selection-ok")?;
        self.until("level", |w| w.app.loading().is_none() && w.app.session.map_name() == Some(name))
    }

    /// Keep a full local package, including its manifest and base file.
    fn hand_over(&self, id: &str, request: serde_json::Value) -> Result<()> {
        let from = package_doc::local_dir(&self.app.data_root(), id).map_err(|e| anyhow!("{e}"))?;
        self.hand_over_from(&from, &Path::new("packages").join(id), request)
    }

    fn hand_over_from(&self, from: &Path, relative: &Path, request: serde_json::Value) -> Result<()> {
        fn copy(from: &Path, to: &Path) -> Result<()> {
            fs::create_dir_all(to)?;
            for item in fs::read_dir(from)? {
                let item = item?;
                let dest = to.join(item.file_name());
                let kind = item.file_type()?;
                if kind.is_dir() {
                    copy(&item.path(), &dest)?;
                } else {
                    ensure!(kind.is_file(), "not a package file: {:?}", item.path());
                    fs::copy(item.path(), dest)?;
                }
            }
            Ok(())
        }
        let game = self.run.dir.join("game");
        copy(from, &game.join(relative))?;
        fs::write(game.join("check.json"), serde_json::to_vec_pretty(&request)?)?;
        Ok(())
    }
}
