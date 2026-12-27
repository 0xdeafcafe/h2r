//! The open level for the original Xbox (docs/apps/studio/xbox-export.md):
//! File > Export > Original Xbox, and the check of the same name in
//! Problems, which says while a level is made what the original has room for
//! and what of the level it does not get. The project is not changed.
//!
//! ```text
//! the level as it is open ─► a copy, on a thread ─► what comes from other maps, its fog
//!                                                                   │
//!      Problems, the export's window ◄─ workspace::xbox::make, on a thread ◄─┘
//! ```
//!
//! The check and the export are the same work, so they say the same. With
//! the World's switch on the original Xbox ([`PlayAs`]), Play plays that file
//! too (`play::as_xbox`).
use std::fmt::Write as _;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use ::content::disc_mark::{self, Way};
use ::content::package::Item;
use ::content::store::write_atomic;
use ::workspace::xbox::{self, Check, Fate, Place, Project, Swap, Unit};
use scenario_edit::marker_view::game_markers::record::tail_len;
use scenario_edit::save::PreviewSnapshot;
use serde_json::json;
use tempfile::TempDir;

use super::App;
use super::ToolKind;
use super::level_tab::LevelTab;
use super::play_package::{With, build_over_copy};
use super::problems::{Problem, Problems};
use crate::api::checks::Severity;
use crate::play::launch::PackageMap;
use crate::play::pair::Request;
use crate::play::with_package::Of;
use crate::play::{launch, look};

/// The source and the area of the check's rows in Problems.
pub const AREA: &str = "xbox";
/// The target's name in the menus and in Problems.
pub const NAME: &str = "Original Xbox";
/// The check, as Problems names it.
const CHECK: &str = "map.check";
/// How long a level is left alone before it is checked again.
const REST: Duration = Duration::from_secs(2);
/// How often the check looks whether the level changed.
const LOOK: Duration = Duration::from_millis(500);
const STOPPED: &str = "the work stopped short";
/// The picture of the original on the television of its day.
pub(crate) const SCREEN: [u32; 2] = [640, 480];

/// Which game Play plays the open level in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayAs {
    #[default]
    This,
    Xbox,
}

impl PlayAs {
    pub const ALL: [Self; 2] = [Self::This, Self::Xbox];

    /// Its name in the agent API (`game.preview {as}`).
    pub fn id(self) -> &'static str {
        match self {
            Self::This => "this",
            Self::Xbox => "xbox",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::This => "This game",
            Self::Xbox => NAME,
        }
    }

    pub fn does(self) -> &'static str {
        match self {
            Self::This => "Play plays the level as this build of the game has it",
            Self::Xbox => "Plays the Xbox file in our build of the original's code, not on the console itself",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.id() == text)
    }
}

/// The level played as the original Xbox has it.
#[derive(Default)]
struct Preview {
    plays_as: PlayAs,
    /// The picture is [`SCREEN`], not the size of the World.
    screen: bool,
    /// The game starts on the file once it is made.
    starts: bool,
    /// The level whose file the running game plays.
    runs: Option<Of>,
}

/// A level made for the original Xbox.
pub(crate) struct Made {
    pub check: Check,
    /// The file, kept for the export; none when something stops it.
    pub bytes: Option<Vec<u8>>,
    /// It holds something built from the player's own disc.
    pub of_disc: bool,
}

#[derive(Default)]
pub(crate) struct Xbox {
    watch: bool,
    running: Option<Running>,
    last: Option<Last>,
    /// The level the check will be of once it is left alone, since when.
    rest: Option<(Of, Instant)>,
    looked: Option<Instant>,
    /// The export's window is up.
    pub(crate) asks: bool,
    preview: Preview,
}

impl Xbox {
    /// A file is being made. The check says nothing: it runs time and again.
    pub(crate) fn exporting(&self) -> bool {
        self.running.as_ref().is_some_and(|r| r.job.keep)
    }
}

struct Job {
    of: Of,
    map: String,
    /// Keep the file, not the check alone.
    keep: bool,
    /// The open map or its unsaved edits hold something of the disc.
    of_disc: bool,
}

struct Running {
    job: Job,
    stage: Stage,
}

enum Stage {
    /// The level is written to a folder of its own.
    Copy(mpsc::Receiver<Result<TempDir, String>>),
    Make(mpsc::Receiver<Result<Made, String>>),
}

struct Last {
    of: Of,
    made: Result<Made, String>,
}

/// How far the export is.
pub(crate) enum State<'a> {
    Working,
    Failed(&'a str),
    Done(&'a Made),
}

/// An export that was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub file: PathBuf,
    /// What is in the file and what is not, beside it.
    pub beside: PathBuf,
    pub bytes: usize,
    pub of_disc: bool,
}

/// What a thread needs to make the file of its copy.
struct Work {
    dir: TempDir,
    map: String,
    with: Option<Arc<With>>,
    tree: PathBuf,
    items: Vec<(String, usize, Item)>,
    /// `sources/<map>` of a level made here.
    sources: Option<PathBuf>,
    of_disc: bool,
    lacks: Vec<String>,
}

fn copy_in(dir: &Path, map: &str) -> PathBuf {
    dir.join(format!("{map}.map"))
}

/// Runs `work` on a thread of its own and wakes the window once it is done.
fn aside<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<mpsc::Receiver<Result<T, String>>, String> {
    let (tx, rx) = mpsc::sync_channel(1);
    let run = move || {
        // Nobody listens once Studio closes.
        let _ = tx.send(work());
        super::new_map::wake();
    };
    std::thread::Builder::new().name(name.into()).spawn(run).map_err(|e| format!("no thread to work on: {e}"))?;
    Ok(rx)
}

/// What a thread sent; `None` before it did, unless `wait`.
fn sent<T>(rx: &mpsc::Receiver<Result<T, String>>, wait: bool) -> Option<Result<T, String>> {
    if wait {
        return Some(rx.recv().unwrap_or_else(|_| Err(STOPPED.into())));
    }
    match rx.try_recv() {
        Ok(got) => Some(got),
        Err(mpsc::TryRecvError::Empty) => None,
        Err(mpsc::TryRecvError::Disconnected) => Some(Err(STOPPED.into())),
    }
}

impl Work {
    fn run(self) -> Result<Made, String> {
        let file = copy_in(self.dir.path(), &self.map);
        if let Some(with) = &self.with {
            build_over_copy(&file, with, &self.tree)?;
        }
        let mut level = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let tail = tail_len(&mut Cursor::new(&level), level.len() as u64) as usize;
        level.truncate(level.len() - tail);
        let painted = self.sources.as_deref().map(starter_map::sky::with_clouds_painted).transpose();
        let painted = painted.map_err(|e| e.to_string())?.flatten();
        let skies: Vec<_> = painted.into_iter().map(|[was, now]| Swap { was, now }).collect();
        let items: Vec<_> = self.items.iter().map(|(package, n, item)| (package.as_str(), *n, item)).collect();
        let project =
            Project { items: &items, map: &self.map, skies: &skies, flag_areas: tail > 0, lacks: &self.lacks };
        let made = xbox::make(&level, &project)?;
        Ok(Made { check: made.check, bytes: made.bytes, of_disc: self.of_disc || disc_mark::holds(&level) })
    }
}

impl App {
    /// Why the open level can't go to the original Xbox, if it can't.
    pub fn xbox_export_off(&self) -> Option<&'static str> {
        match self.session.source().filter(|_| self.session.is_open()) {
            None => Some("Open a level first"),
            Some(source) if source.is_store() => {
                Some("This level is another Halo's, brought in for this build: the original plays Halo 2's only")
            }
            Some(_) => None,
        }
    }

    pub(crate) fn xbox_watched(&self) -> bool {
        self.xbox.watch
    }

    /// Turns the check in Problems on or off.
    pub(crate) fn watch_xbox(&mut self, on: bool) {
        self.xbox.watch = on;
        (self.xbox.rest, self.xbox.looked) = (None, None);
        self.read_play_package();
        let now = Of::level(self);
        if on && !self.xbox.last.as_ref().is_some_and(|l| l.of == now) {
            self.check_xbox();
        }
        self.tell_xbox();
    }

    /// Checks the level as it is now.
    pub(crate) fn check_xbox(&mut self) {
        if self.xbox.running.is_none()
            && let Err(why) = self.start_xbox(false)
        {
            self.xbox_failed(why);
        }
    }

    /// The check did not start: it is not tried again until the level
    /// changes.
    fn xbox_failed(&mut self, why: String) {
        self.read_play_package();
        self.xbox.last = Some(Last { of: Of::level(self), made: Err(why) });
        self.tell_xbox();
    }

    /// File > Export > Original Xbox: what the file will be, before a person
    /// says where it goes.
    pub(crate) fn ask_xbox_export(&mut self) {
        if let Some(why) = self.xbox_export_off() {
            return self.error(why);
        }
        self.xbox.asks = true;
        if let Err(why) = self.begin_xbox() {
            self.xbox_failed(why);
        }
    }

    /// The export's window goes, and the file it held.
    pub(crate) fn leave_xbox_export(&mut self) {
        self.xbox.asks = false;
        if self.xbox.preview.starts {
            return;
        }
        if let Some(job) = self.xbox.running.as_mut().map(|r| &mut r.job) {
            job.keep = false;
        }
        if let Some(Last { made: Ok(made), .. }) = &mut self.xbox.last {
            made.bytes = None;
        }
    }

    /// Starts making the file, unless it is made of the level as it is now.
    pub(crate) fn begin_xbox(&mut self) -> Result<(), String> {
        self.push_bitmap_changes();
        self.read_play_package();
        let now = Of::level(self);
        if let Some(r) = &mut self.xbox.running
            && r.job.of == now
        {
            r.job.keep = true;
            return Ok(());
        }
        let ready = |l: &Last| l.of == now && matches!(&l.made, Ok(m) if m.bytes.is_some() || !m.check.fits());
        if self.xbox.last.as_ref().is_some_and(ready) {
            return Ok(());
        }
        self.start_xbox(true)
    }

    fn start_xbox(&mut self, keep: bool) -> Result<(), String> {
        if let Some(why) = self.xbox_export_off() {
            return Err(why.into());
        }
        self.sync_modeling();
        self.sync_play_tags();
        self.read_play_package();
        let source = self.session.source().ok_or("no level is open")?.clone();
        let scenario = self.session.scenario().ok_or("the level has no scenario")?;
        let snapshot = PreviewSnapshot::showing(scenario, &self.geometry_writes(), &self.bitmap_changes());
        let map = look::bare(self.session.map_name().ok_or("the level has no name")?);
        let root = launch::scratch();
        let at = |e: std::io::Error| format!("{}: {e}", root.display());
        std::fs::create_dir_all(&root).map_err(at)?;
        let dir = tempfile::Builder::new().prefix("xbox-").tempdir_in(&root).map_err(at)?;
        let file = copy_in(dir.path(), &map);
        let copy = aside("ick xbox copy", move || {
            snapshot.write(&source, &file).map_err(|e| format!("writing {}: {e}", file.display()))?;
            Ok(dir)
        })?;
        // What can't be read counts as marked.
        let of_disc = self.open_map_stays(Way::Export).is_some();
        let job = Job { of: Of::level(self), map, keep, of_disc };
        self.xbox.running = Some(Running { job, stage: Stage::Copy(copy) });
        Ok(())
    }

    /// The copy is written: what the level has beside its own map goes in,
    /// as it does in a copy for this game, and a thread makes the file of it.
    fn xbox_copied(&mut self, job: &Job, dir: TempDir) -> Result<mpsc::Receiver<Result<Made, String>>, String> {
        let file = copy_in(dir.path(), &job.map);
        let mut lacks = Vec::new();
        self.sky_takes_into(&file, &job.map)?;
        lacks.extend(self.brought_into(&file, &job.map).err());
        match self.fog_into(&file, &job.map) {
            Ok(skipped) => lacks.extend(skipped),
            Err(why) => lacks.push(format!("the level's fog is not in it: {why}")),
        }
        let with = self.level_package().cloned();
        lacks.extend(with.iter().flat_map(|w| w.left.iter().cloned()));
        let made_here = self.structure_package().and_then(|name| self.structure_package_dir(&name).ok());
        let work = Work {
            dir,
            map: job.map.clone(),
            with,
            tree: self.tags_root(),
            items: self.carried_items(),
            sources: made_here.map(|dir| dir.join("sources").join(&job.map)),
            of_disc: job.of_disc,
            lacks,
        };
        aside("ick xbox map", move || work.run())
    }

    /// Takes the job a step on with what its thread sent.
    fn step_xbox(&mut self, r: Running, wait: bool) {
        let Running { job, stage } = r;
        match stage {
            Stage::Copy(rx) => match sent(&rx, wait) {
                None => self.xbox.running = Some(Running { job, stage: Stage::Copy(rx) }),
                Some(copy) => {
                    self.read_play_package();
                    if job.of != Of::level(self) {
                        return self.xbox_overtaken(job.keep);
                    }
                    match copy.and_then(|dir| self.xbox_copied(&job, dir)) {
                        Ok(rx) => self.xbox.running = Some(Running { job, stage: Stage::Make(rx) }),
                        Err(why) => self.xbox_made(job, Err(why)),
                    }
                }
            },
            Stage::Make(rx) => match sent(&rx, wait) {
                None => self.xbox.running = Some(Running { job, stage: Stage::Make(rx) }),
                Some(made) => self.xbox_made(job, made),
            },
        }
    }

    /// The level changed before its copy was whole. The check is made again
    /// when the level is left alone, the export at once.
    fn xbox_overtaken(&mut self, keep: bool) {
        if keep && let Err(why) = self.start_xbox(true) {
            self.xbox_failed(why);
        }
    }

    fn xbox_made(&mut self, job: Job, made: Result<Made, String>) {
        let made = made.map(|m| Made { bytes: m.bytes.filter(|_| job.keep), ..m });
        self.xbox.last = Some(Last { of: job.of, made });
        self.tell_xbox();
    }

    /// Each frame: the work that is done, and a check once the level has been
    /// left alone.
    pub(crate) fn poll_xbox(&mut self) {
        if let Some(r) = self.xbox.running.take() {
            return self.step_xbox(r, false);
        }
        if std::mem::take(&mut self.xbox.preview.starts) {
            return self.start_xbox_preview();
        }
        if !self.xbox.watch || self.xbox.looked.is_some_and(|at| at.elapsed() < LOOK) {
            return;
        }
        self.xbox.looked = Some(Instant::now());
        if !self.session.is_open() {
            if self.xbox.last.take().is_some() {
                self.tell_xbox();
            }
            return;
        }
        self.read_play_package();
        let now = Of::level(self);
        if self.xbox.last.as_ref().is_some_and(|l| l.of == now) {
            self.xbox.rest = None;
            return;
        }
        match &self.xbox.rest {
            Some((was, since)) if *was == now => {
                if since.elapsed() >= REST {
                    self.xbox.rest = None;
                    self.check_xbox();
                }
            }
            _ => self.xbox.rest = Some((now, Instant::now())),
        }
    }

    /// Waits until nothing is being made (the API, tests).
    pub fn wait_xbox(&mut self) {
        while let Some(r) = self.xbox.running.take() {
            self.step_xbox(r, true);
        }
    }

    pub(crate) fn xbox_state(&self) -> State<'_> {
        match self.xbox.last.as_ref().filter(|_| self.xbox.running.is_none()) {
            None => State::Working,
            Some(Last { made: Ok(made), .. }) => State::Done(made),
            Some(Last { made: Err(why), .. }) => State::Failed(why),
        }
    }

    /// Which game Play plays the open level in: this one, for a level the
    /// original could not have.
    pub fn plays_as(&self) -> PlayAs {
        if self.xbox_export_off().is_some() { PlayAs::This } else { self.xbox.preview.plays_as }
    }

    /// The World's switch, and `game.preview {as}`. The original's file is
    /// made and played at once; back on this game, the preview ends.
    pub fn set_plays_as(&mut self, to: PlayAs) -> Result<(), String> {
        match to {
            PlayAs::Xbox => {
                self.play_xbox()?;
                self.xbox.preview.plays_as = to;
            }
            PlayAs::This => {
                self.xbox.preview.plays_as = to;
                self.xbox.preview.starts = false;
                if self.xbox.preview.runs.is_some() {
                    self.pairing.requests.push(Request::EndGame);
                }
            }
        }
        Ok(())
    }

    /// Makes the file of the level as it is now, then plays it.
    pub(crate) fn play_xbox(&mut self) -> Result<(), String> {
        if let Some(why) = self.xbox_export_off() {
            return Err(why.into());
        }
        self.begin_xbox()?;
        self.xbox.preview.starts = true;
        Ok(())
    }

    /// The file is made: the game starts on it, or what stops it is shown.
    fn start_xbox_preview(&mut self) {
        self.read_play_package();
        let now = Of::level(self);
        let made = match self.xbox.last.as_ref().filter(|l| l.of == now).map(|l| &l.made) {
            Some(Err(why)) => Err(why.clone()),
            Some(Ok(made)) if !made.check.fits() => {
                self.xbox.asks = true;
                return self.error("The level can't play as on the original Xbox yet: the window lists what has to change");
            }
            Some(Ok(Made { bytes: Some(bytes), .. })) => self.xbox_map(bytes),
            // The level changed, or its file was let go of: it is made again.
            Some(Ok(_)) | None => return self.play_xbox().unwrap_or_else(|why| self.error(format!("{NAME}: {why}"))),
        };
        match made {
            Ok(map) => {
                self.pairing.requests.push(Request::StartXbox(map));
                self.preview.focus_game = true;
            }
            Err(why) => self.error(format!("{NAME}: {why}")),
        }
        if !self.xbox.asks
            && let Some(Last { made: Ok(made), .. }) = &mut self.xbox.last
        {
            made.bytes = None;
        }
    }

    /// The made file in a folder of its own, for the game to play.
    fn xbox_map(&self, bytes: &[u8]) -> Result<PackageMap, String> {
        let name = look::bare(self.session.map_name().ok_or("the level has no name")?);
        let map = PackageMap::new(&name).map_err(|e| e.to_string())?;
        let file = copy_in(map.dir(), &name);
        std::fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        Ok(map)
    }

    /// The game started on the file of the level as it is now.
    pub(crate) fn xbox_started(&mut self) {
        self.xbox.preview.runs = Some(Of::level(self));
    }

    pub(crate) fn xbox_ended(&mut self) {
        self.xbox.preview.runs = None;
    }

    /// The running game plays the original's file of the level.
    pub fn xbox_plays(&self) -> bool {
        self.xbox.preview.runs.is_some()
    }

    /// It is of the level as it is now.
    pub(crate) fn xbox_plays_this(&mut self) -> bool {
        self.read_play_package();
        let now = Of::level(self);
        self.xbox.preview.runs.as_ref() == Some(&now)
    }

    /// The preview is at the size of the original's own picture.
    pub fn xbox_screen(&self) -> bool {
        self.xbox.preview.screen
    }

    pub fn set_xbox_screen(&mut self, on: bool) {
        self.xbox.preview.screen = on;
    }

    /// The size of the running preview's picture, where it is not the
    /// World's.
    pub(crate) fn xbox_picture(&self) -> Option<[u32; 2]> {
        (self.xbox_plays() && self.xbox_screen()).then_some(SCREEN)
    }

    /// A map file's name for the export, beside one for this game.
    pub(crate) fn xbox_save_name(&self) -> String {
        format!("{}_xbox.map", self.session.map_name().map_or("level".into(), look::bare))
    }

    /// Writes the file that was made to `path`, and beside it what it is.
    pub(crate) fn write_xbox(&mut self, path: &Path) -> Result<Written, String> {
        if let Some(why) = self.save_refusal(path).or_else(|| self.open_map_stays(Way::OwnDevice)) {
            return Err(why);
        }
        self.read_play_package();
        let now = Of::level(self);
        let last = self
            .xbox
            .last
            .as_ref()
            .filter(|l| l.of == now)
            .ok_or("the level changed since the file was made: export it again")?;
        let made = last.made.as_ref().map_err(Clone::clone)?;
        let Some(bytes) = &made.bytes else {
            let stops: Vec<_> = made.check.of(Fate::Stops).map(xbox::Row::line).collect();
            return Err(if stops.is_empty() { "the file is not made yet".into() } else { stops.join("\n") });
        };
        let map = self.session.map_name().unwrap_or("the level").to_owned();
        let beside = path.with_extension("map.txt");
        let at = |file: &Path, e: std::io::Error| format!("{}: {e}", file.display());
        // The words first: a file with the disc in it never lies without them.
        write_atomic(&beside, record(&map, made).as_bytes()).map_err(|e| at(&beside, e))?;
        write_atomic(path, bytes).map_err(|e| at(path, e))?;
        let written = Written { file: path.to_owned(), beside, bytes: bytes.len(), of_disc: made.of_disc };
        self.info(format!("{map} for the original Xbox: {}", path.display()));
        if written.of_disc {
            self.info("It holds geometry of your own disc, so it goes to your own Xbox and to nobody else");
        }
        Ok(written)
    }
}

/// The words beside an exported file: what it is of, what is not in it, and
/// that it stays with its maker when it has the disc in it.
fn record(map: &str, made: &Made) -> String {
    let mut out = format!("{map}, for Halo 2 on the original Xbox. Made with {}.\n\nRoom\n", crate::product!());
    for g in &made.check.gauges {
        let _ = writeln!(out, "  {}: {}", g.what, g.told());
    }
    out.push_str("\nWhat is not in it as it is in the project\n");
    if made.check.rows.is_empty() {
        out.push_str("  Nothing: all of it is there.\n");
    }
    for line in made.check.lines() {
        let _ = writeln!(out, "  {line}");
    }
    if made.of_disc {
        let _ = write!(
            out,
            "\n{}\nThe map holds geometry of its maker's own disc. It goes to their own Xbox and to nobody else: File > Share map makes what others build from their own disc.\n",
            disc_mark::WORDS
        );
    }
    out
}

/// The place of a row that is no asset, in its problem's `field`.
pub(crate) fn place_word(place: &Place) -> Option<String> {
    match place {
        Place::Map | Place::Item { .. } | Place::Tag(_) => None,
        Place::Placements(_) => Some("placements".into()),
        Place::Script(name) => Some(format!("script {name}")),
        Place::Sky => Some("sky".into()),
    }
}

/// The asset of a row's place, in the words Problems and the agent API open.
pub(crate) fn asset(place: &Place) -> Option<String> {
    match place {
        Place::Item { package, index } => Some(format!("item:{package}:{index}")),
        Place::Tag(tag) => Some(format!("tag:{tag}")),
        _ => None,
    }
}

fn problem(code: &str, severity: Severity, message: String, what: &str, place: &Place) -> Problem {
    Problem {
        source: super::problems::source_of(AREA),
        area: AREA.to_owned(),
        code: format!("{AREA}.{code}"),
        severity,
        message,
        target: what.to_owned(),
        path: None,
        asset: asset(place),
        tool: Some(ToolKind::Scenario),
        field: place_word(place),
        at: None,
    }
}

impl App {
    /// The rows of the last check: what stops an export is an error, the rest
    /// is noted.
    fn xbox_rows(&self) -> Vec<Problem> {
        let Some(Last { made: Ok(made), .. }) = &self.xbox.last else { return Vec::new() };
        let mut out: Vec<_> = made
            .check
            .rows
            .iter()
            .map(|r| {
                let severity = if r.fate == Fate::Stops { Severity::Error } else { Severity::Note };
                problem(r.fate.word(), severity, r.line(), &r.what, &r.place)
            })
            .collect();
        // One that is over is a row of its own already.
        for g in made.check.gauges.iter().filter(|g| !g.over()) {
            let code = if g.unit == Unit::Bytes { "size" } else { "count" };
            out.push(problem(code, Severity::Note, format!("{}: {}", g.what, g.told()), "Room", &g.place));
        }
        out
    }

    /// What Problems lists of the check: nothing with it off.
    pub(super) fn xbox_problems(&self) -> Problems {
        let mut out = Problems::default();
        if !self.xbox.watch {
            return out;
        }
        out.rows = self.xbox_rows();
        match &self.xbox.last {
            Some(Last { made: Ok(_), .. }) => {
                out.ran.push(json!({"source": AREA, "check": CHECK, "findings": out.rows.len()}));
            }
            Some(Last { made: Err(why), .. }) => out.skipped.push(json!({"source": AREA, "check": CHECK, "why": why})),
            None => {}
        }
        out
    }

    fn tell_xbox(&mut self) {
        let fresh = self.xbox_problems();
        self.problems.merge(fresh, &[AREA]);
    }

    /// Opens what a row that is no tag and no item is about.
    pub(super) fn open_xbox_row(&mut self, p: &Problem) -> Result<(), String> {
        match p.field.as_deref() {
            Some("sky") => return self.open_skybox(None),
            Some("placements") => {
                self.open_world()?;
                self.choose_level_tab(LevelTab::Outliner);
            }
            Some(_) => {
                self.open_world()?;
                self.choose_level_tab(LevelTab::Scripts);
            }
            None => self.open_world()?,
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "xbox_tests.rs"]
mod tests;
