//! Play-check reports from the same headless runner as `h2 play-check`.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use play_check::{Game, LevelReport, RunReport, RunState, Status};
use scenario_edit::BlockKind;
use serde_json::{Value, json};

use super::{Action, App, Doc};
use crate::play::launch;
use crate::play::pair::{GameStart, Request};

mod catalogue;
mod fixture;
mod known;
mod page;
mod place;
pub(crate) use page::View;
pub(crate) use catalogue::Entry;

const REPORT: &str = "report.json";
const LOG: &str = "studio.log";
const READ_EVERY: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(crate) struct Spec {
    pub game: Option<String>,
    pub level: Option<String>,
    pub levels: Vec<String>,
    pub only: Option<String>,
    pub physics: Option<String>,
    /// Campaign: false plays with no hint of where the scripts wait.
    pub hints: Option<bool>,
    pub difficulty: Option<String>,
    pub out: Option<PathBuf>,
    pub image: Option<PathBuf>,
}

struct Runner {
    child: Child,
    stopping: bool,
    new_report: bool,
}

impl Runner {
    fn stop_file(&self, out: &Path) -> PathBuf {
        out.join(format!("stop.{}", self.child.id()))
    }

    fn request_stop(&mut self, out: &Path) -> Result<(), String> {
        fs::write(self.stop_file(out), b"").map_err(|why| format!("Could not stop the play check. {why}."))?;
        self.stopping = true;
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct PlayCheck {
    fixture: Option<fixture::Fixture>,
    catalogue: catalogue::Catalogue,
    known: known::Known,
    pub(crate) page: page::PageState,
    catalogue_read_error: Option<String>,
    out: PathBuf,
    mark: Option<(SystemTime, u64)>,
    next_read: Option<Instant>,
    report: Option<RunReport>,
    runner: Option<Runner>,
    error: Option<String>,
    opening: Option<Open>,
    opened: Option<Value>,
    place: Option<place::Place>,
}

struct Open {
    action: Action,
    source: Option<PathBuf>,
    level_started: bool,
    generation: u64,
    map: String,
    check: Option<String>,
    preview: bool,
    position: Option<[f32; 3]>,
    overview: Vec<[f32; 3]>,
    physics: Option<Game>,
    thing: Option<String>,
    message: String,
    play: bool,
}

impl PlayCheck {
    pub(crate) fn out(&self) -> &Path {
        &self.out
    }

    pub(crate) fn saved_picture(&self, path: &str) -> Option<std::sync::Arc<crate::app::map_pack::Picture>> {
        let relative = content::manifest::relative(path).ok()?;
        let root = self.out.canonicalize().ok()?;
        let file = root.join(relative).canonicalize().ok()?;
        file.starts_with(&root).then(|| super::map_cards::file_picture(&file)).flatten()
    }

    pub(crate) fn report(&self) -> Option<&RunReport> {
        self.report.as_ref()
    }

    pub(crate) fn starting(&self) -> bool {
        self.runner.as_ref().is_some_and(|run| !run.new_report)
    }

    pub(crate) fn running(&self) -> bool {
        self.runner.is_some() || self.fixture.is_some()
            && self.report.as_ref().is_some_and(|report| report.state == RunState::Running)
    }

    pub(crate) fn stopping(&self) -> bool {
        self.runner.as_ref().is_some_and(|run| run.stopping)
    }

    pub(crate) fn opening(&self) -> bool {
        self.opening.is_some()
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref().or_else(|| {
            self.report.as_ref().filter(|_| !self.starting())?.error.as_deref()
        })
    }

    pub(crate) fn open_error(&self) -> Option<&str> {
        let opened = self.opened.as_ref()?;
        opened["error"].as_str().or_else(|| opened["play_error"].as_str())
    }

    fn set_out(&mut self, out: PathBuf) {
        if self.out != out {
            self.out = out;
            self.mark = None;
            self.report = None;
            self.catalogue = Default::default();
            self.known = Default::default();
            self.catalogue_read_error = None;
            self.error = None;
            self.next_read = None;
        }
    }

    fn read_report(&mut self) -> bool {
        let path = self.out.join(REPORT);
        let Ok(meta) = path.metadata() else { return false };
        let mark = meta.modified().ok().map(|time| (time, meta.len()));
        if mark.is_some() && self.mark == mark {
            return false;
        }
        let result = fs::read(&path).map_err(|e| e.to_string()).and_then(|bytes| {
            serde_json::from_slice::<RunReport>(&bytes).map_err(|e| e.to_string())
        });
        self.mark = mark;
        match result {
            Ok(report) => {
                if let Some(run) = &mut self.runner {
                    if report.runner_pid != Some(run.child.id()) {
                        return false;
                    }
                    run.new_report = true;
                }
                self.report = Some(report);
            }
            Err(why) => self.error = Some(format!("Could not read the play-check report. {why}.")),
        }
        true
    }

    fn poll(&mut self) -> bool {
        if self.fixture.is_some() { return false; }
        let now = Instant::now();
        if self.next_read.is_some_and(|next| now < next) {
            return false;
        }
        self.next_read = Some(now + READ_EVERY);
        let changed = self.read_report();
        let Some(run) = &mut self.runner else { return changed };
        let status = match run.child.try_wait() {
            Ok(None) => return changed,
            Ok(Some(status)) => status.to_string(),
            Err(why) => format!("could not read its exit status: {why}"),
        };
        if run.stopping {
            let _ = fs::remove_file(run.stop_file(&self.out));
        }
        let new_report = run.new_report;
        self.runner = None;
        self.read_report();
        let finished = self.report.as_ref().is_some_and(|report| report.state != RunState::Running);
        if self.error.is_none() && !(new_report && finished) {
            let tail = last_log_line(&self.out.join(LOG));
            self.error = Some(match tail {
                Some(tail) => format!("The play check ended early. {tail}"),
                None => format!("The play check ended early ({status})."),
            });
        }
        true
    }

    pub(crate) fn stop(&mut self) -> Result<(), String> {
        if self.fixture.is_some() && self.running()
            && let Some(report) = &mut self.report
        {
            report.state = RunState::Stopped;
            report.current_level = None;
            return Ok(());
        }
        let run = self.runner.as_mut().ok_or("There is no play check to stop.")?;
        if run.stopping {
            return Ok(());
        }
        run.request_stop(&self.out)
    }

    pub(crate) fn level(&self, game: Game, name: &str) -> Result<LevelReport, String> {
        if name.is_empty() || matches!(name, "." | "..")
            || name.contains(['/', '\\', ':']) || name.chars().any(char::is_control)
        {
            return Err("Give a level name without a path.".into());
        }
        let path = self.out.join("levels").join(game.name()).join(format!("{}.json", name.to_ascii_lowercase()));
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|why| format!("Could not read the result for {name}. {why}.")),
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => {
                self.report.as_ref().and_then(|report| {
                    report.levels.iter().find(|row| row.level.game == game && row.level.name.eq_ignore_ascii_case(name))
                }).cloned().ok_or_else(|| format!("{name} has no saved play-check result."))
            }
            Err(why) => Err(format!("Could not read the result for {name}. {why}.")),
        }
    }

    pub(crate) fn json(&self) -> Value {
        let state = match (self.runner.as_ref(), self.report.as_ref()) {
            (Some(run), _) if run.stopping => json!("stopping"),
            (Some(run), _) if !run.new_report => json!("starting"),
            (Some(_), _) => json!("running"),
            (None, _) if self.error.is_some() => json!("failed"),
            (None, Some(report)) => json!(report.state),
            (None, None) => json!("idle"),
        };
        json!({
            "state": state,
            "page": self.page,
            "out": self.out,
            "report": self.report.as_ref().filter(|_| !self.starting()),
            "error": self.error(),
            "opening": self.opening.as_ref().map(|open| json!({"level": open.map, "check": open.check})),
            "opened": self.opened,
        })
    }
}

impl Drop for PlayCheck {
    fn drop(&mut self) {
        if let Some(run) = &mut self.runner
            && run.child.try_wait().is_ok_and(|status| status.is_none())
        {
            let _ = run.request_stop(&self.out);
        }
    }
}

impl App {
    fn play_check_dir(&self) -> PathBuf {
        self.data_root().join("studio").join("play-check")
    }

    pub(crate) fn play_check_start(&mut self, spec: Spec) -> Result<(), String> {
        self.poll_play_check_report();
        if self.play_check.running() {
            return Err("A play check is already running.".into());
        }
        if let Some(fixture) = &self.play_check.fixture {
            self.play_check.report = Some(fixture.start(&spec)?);
            return Ok(());
        }
        let h2 = self.rebuild.run_instead(super::rebuild::Part::Game)
            .filter(|path| path.is_file()).map(Path::to_owned)
            .or_else(|| launch::find_h2(None))
            .ok_or(launch::NO_H2)?;
        let disc = self.play_disc().ok_or("Open the Halo 2 disc or set H2_DISC to run a play check.")?;
        let out = spec.out.unwrap_or_else(|| self.play_check_dir());
        fs::create_dir_all(&out).map_err(|why| format!("Could not make {}. {why}.", out.display()))?;
        let log = File::create(out.join(LOG)).map_err(|why| format!("Could not open the play-check log. {why}."))?;
        let stderr = log.try_clone().map_err(|why| format!("Could not open the play-check log. {why}."))?;
        self.play_check.set_out(out.clone());
        self.play_check.read_report();
        let mut command = Command::new(h2);
        command.arg("play-check").arg("--disc").arg(disc)
            .arg("--data").arg(self.data_root()).arg("--out").arg(&out)
            .stdin(Stdio::null()).stdout(log).stderr(stderr);
        for (flag, value) in [
            ("--game", spec.game), ("--level", spec.level),
            ("--only", spec.only), ("--physics", spec.physics),
            ("--difficulty", spec.difficulty),
        ] {
            if let Some(value) = value {
                command.arg(flag).arg(value);
            }
        }
        if spec.hints == Some(false) {
            command.arg("--no-hints");
        }
        if let Some(image) = spec.image {
            command.arg("--image").arg(image);
        }
        for level in spec.levels {
            command.arg("--level").arg(level);
        }
        let child = command.spawn().map_err(|why| format!("Could not start the play check. {why}."))?;
        self.play_check.runner = Some(Runner { child, stopping: false, new_report: false });
        self.play_check.error = None;
        Ok(())
    }

    pub(crate) fn play_check_source_is_here(&self, game: Game, name: &str) -> bool {
        if self.play_check.fixture.is_some() { return false; }
        if game == Game::Halo2 {
            self.maps().iter().any(|stem| stem.eq_ignore_ascii_case(name))
                || self.play_check.entries().iter().any(|entry| {
                    entry.level.game == game && entry.level.name.eq_ignore_ascii_case(name)
                        && entry.installed
                })
        } else {
            h1_store::key::Game::from_dir(game.name()).is_some_and(|game| self.store_holds(game, name))
        }
    }

    pub(crate) fn play_check_try_off(&self) -> Option<&'static str> {
        if self.pairing.game_start() == GameStart::Never {
            Some(crate::play::pair::GAME_NEVER)
        } else if self.play_check.opening() || self.loads.busy() {
            Some("Wait for the level that is opening")
        } else {
            None
        }
    }

    pub(crate) fn play_check_run_off(&self) -> Option<&'static str> {
        if self.play_check.running() {
            Some("A play check is already running")
        } else if self.play_check.fixture.is_none() && self.play_disc().is_none() {
            Some("Open the Halo 2 disc to run a play check")
        } else {
            None
        }
    }


    pub(crate) fn poll_play_check_report(&mut self) -> bool {
        if self.play_check.out.as_os_str().is_empty() {
            self.play_check.set_out(self.play_check_dir());
        }
        self.play_check.known.read(&self.play_check.out);
        self.play_check.poll()
    }

    pub(crate) fn poll_play_check(&mut self) -> bool {
        let changed = self.poll_play_check_report();
        self.poll_play_check_open() || changed
    }

    /// Take a saved failure to World. Level and check names come from the report.
    pub(crate) fn play_check_open(
        &mut self,
        game: Game,
        name: &str,
        id: &str,
        play: bool,
    ) -> Result<(), String> {
        self.poll_play_check_report();
        if self.play_check.fixture.is_some() { return Err("The stand-in report cannot start or open a real level.".into()); }
        self.play_check.has_fault(game, name, id)?;
        self.play_check_frame(game, name, Some(id), play, false)
    }

    /// Open any recorded location, including a passing movement trial.
    pub(crate) fn play_check_visit(&mut self, game: Game, name: &str, id: &str, play: bool) -> Result<(), String> {
        if self.play_check.fixture.is_some() {
            return Err("The stand-in report cannot start or open a real level.".into());
        }
        self.poll_play_check_report();
        let result = self.play_check.level(game, name)?;
        let check = result.checks.iter().find(|row| row.id == id)
            .ok_or_else(|| format!("{name} has no saved check named {id}."))?;
        if play && !check.position.is_some_and(|p| p.iter().all(|coordinate| (*coordinate as f32).is_finite())) {
            return Err("This check did not record a position.".into());
        }
        self.play_check_frame(game, name, Some(id), play, false)
    }

    /// Show the real level in the check page, with its camera on an observed
    /// place. The loading path is shared with Open in the level.
    pub(crate) fn play_check_preview(&mut self, game: Game, name: &str, check: Option<&str>) -> Result<(), String> {
        self.play_check_frame(game, name, check, false, true)
    }

    fn play_check_frame(
        &mut self,
        game: Game,
        name: &str,
        id: Option<&str>,
        play: bool,
        preview: bool,
    ) -> Result<(), String> {
        if self.play_check.opening() || self.loads.busy() {
            return Err("Wait for the level that is opening.".into());
        }
        self.poll_play_check_report();
        let level = self.play_check.level(game, name)?;
        let check = id.map(|id| {
            level.checks.iter().find(|row| row.id == id)
                .ok_or_else(|| format!("{name} has no saved check named {id}."))
        }).transpose()?;
        let stem = level.level.name.clone();
        let store_game = match game {
            Game::Halo1 => Some(h1_store::key::Game::Halo1),
            Game::Halo2 => None,
            Game::Halo3 => Some(h1_store::key::Game::Halo3),
        };
        let map = store_game.map_or_else(|| stem.clone(), |game| game.map_name(&stem));
        let action = store_game.map_or_else(
            || Action::SelectMap(stem.clone()),
            |game| Action::OpenStoreLevel { game, map: stem.clone() },
        );
        let at = check.and_then(|row| row.position).map(|p| p.map(|x| x as f32)).filter(|p| p.iter().all(|x| x.is_finite()));
        let already_open = self.loaded_map() == Some(&map) && self.opened_package.is_none();
        let needs_disc = !already_open && !match store_game {
            Some(_) => self.source().is_some_and(|s| s.location("shared").is_ok()),
            None => self.maps().iter().any(|map| map.eq_ignore_ascii_case(&stem)),
        };
        let source = if needs_disc {
            Some(self.play_disc().ok_or("Open the Halo 2 disc to open this level.")?)
        } else {
            None
        };
        let open = Open {
            action,
            source,
            level_started: already_open,
            generation: self.loads.generation(),
            map,
            check: id.map(str::to_owned),
            preview,
            position: at,
            overview: if preview && id.is_none() && self.play_check.page.view == View::Campaign {
                level.checks.iter().filter(|row| row.is_campaign_place())
                    .filter_map(|row| row.position.map(|p| p.map(|x| x as f32)))
                    .filter(|p| p.iter().all(|x| x.is_finite())).collect()
            } else {
                Vec::new()
            },
            physics: check.and_then(|row| row.requested_physics),
            thing: check.and_then(|row| row.thing.clone()),
            message: check.map(|row| row.message.clone()).unwrap_or_default(),
            play,
        };
        self.play_check.opened = None;
        self.play_check.place = None;
        self.play_check.opening = Some(open);
        Ok(())
    }

    fn poll_play_check_open(&mut self) -> bool {
        if self.loads.busy() {
            return false;
        }
        let Some(mut open) = self.play_check.opening.take() else { return false };
        let result = if self.loads.generation() != open.generation {
            Err("Another level was opened.".to_owned())
        } else {
            (|| {
                if let Some(source) = open.source.take() {
                    self.perform(Action::OpenSource(source), false).map_err(|why| why.to_string())?;
                    if self.loads.busy() {
                        return Ok(None);
                    }
                }
                if !open.level_started {
                    self.perform(open.action.clone(), false).map_err(|why| why.to_string())?;
                    open.level_started = true;
                    if self.loads.busy() {
                        return Ok(None);
                    }
                }
                if self.loaded_map() != Some(&open.map) {
                    return Err(format!("{} did not open.", open.map));
                }
                self.perform(Action::OpenDoc(Doc::Map), false).map_err(|why| why.to_string())?;
                if !open.preview {
                    self.bring_world_forward();
                }
                let picked = open.thing.as_deref().and_then(placement).filter(|(kind, index)| {
                    self.session.scenario().is_some_and(|level| *index < level.block(*kind).len())
                }).or_else(|| {
                    let at = open.position.filter(|_| open.thing.is_none())?;
                    place::nearest(self.session.markers(), at)
                });
                self.perform(Action::Select(picked), false).map_err(|why| why.to_string())?;
                if let Some(camera) = page::route_camera(&open.overview) {
                    *self.session.camera_mut() = camera;
                } else if let Some(at) = open.position {
                    self.look_at_check(at);
                    self.play_check.place = (!open.preview).then(|| place::Place {
                        map: open.map.clone(),
                        at,
                        words: open.message.clone(),
                        picked: self.session.selected(),
                    });
                }
                if open.preview && self.play_check.page.view != View::Levels {
                    self.open_link_page(super::shell::LinkPage::LevelChecks);
                }
                let play_error = open.play.then(|| self.play_check_retry(open.position, open.physics)).and_then(Result::err);
                Ok(Some(json!({
                    "level": open.map,
                    "check": open.check,
                    "position": open.position,
                    "physics": open.physics,
                    "thing": open.thing,
                    "picked": picked.is_some(),
                    "play_requested": open.play && play_error.is_none(),
                    "play_error": play_error,
                })))
            })()
        };
        match result {
            Ok(None) => {
                open.generation = self.loads.generation();
                self.play_check.opening = Some(open);
            }
            Ok(Some(opened)) => {
                if let Some(why) = opened["play_error"].as_str() {
                    self.error(why.to_owned());
                }
                self.play_check.opened = Some(opened);
            }
            Err(why) => {
                self.error(why.clone());
                self.play_check.opened = Some(json!({"level": open.map, "check": open.check, "error": why}));
            }
        }
        true
    }

    fn play_check_retry(&mut self, at: Option<[f32; 3]>, physics: Option<Game>) -> Result<(), String> {
        self.pairing.resolver.may_launch().map_err(|why| why.to_string())?;
        if self.pairing.game_start() == GameStart::Never {
            return Err(crate::play::pair::GAME_NEVER.into());
        }
        self.pairing.requests.push(Request::RetryCheck { world: self.session.world_rev(), position: at, physics });
        Ok(())
    }
}

fn placement(thing: &str) -> Option<(BlockKind, usize)> {
    let (block, index) = thing.split_once(':')?;
    Some((BlockKind::from_name(block)?, index.parse().ok()?))
}

fn last_log_line(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(8192))).ok()?;
    BufReader::new(file).lines().map_while(Result::ok)
        .filter(|line| !line.trim().is_empty()).last()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_level_placement_can_be_picked_across_launches() {
        assert_eq!(placement("starting_locations:2"), Some((BlockKind::StartingLocations, 2)));
        assert_eq!(placement("vehicles:7"), Some((BlockKind::Vehicles, 7)));
        assert_eq!(placement("vehicle.e0010007"), None);
    }

    #[test]
    fn a_level_remains_available_after_a_run_on_another_level() {
        let out = tempfile::tempdir().unwrap();
        let dir = out.path().join("levels").join("halo1");
        fs::create_dir_all(&dir).unwrap();
        let level = LevelReport::new(play_check::Level {
            game: Game::Halo1,
            name: "bloodgulch".into(),
            load_name: "halo1/bloodgulch".into(),
            kind: Some(play_check::Kind::Multiplayer),
        });
        fs::write(dir.join("bloodgulch.json"), serde_json::to_vec(&level).unwrap()).unwrap();
        let mut view = PlayCheck::default();
        view.out = out.path().to_owned();
        view.report = Some(RunReport::new(0));
        assert_eq!(view.level(Game::Halo1, "BloodGulch").unwrap(), level);
        assert!(view.level(Game::Halo3, "BloodGulch").is_err());
    }
}
