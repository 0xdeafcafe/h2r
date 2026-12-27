//! The Building tool's one job at a time, in the browser: a few steps a
//! frame, once the levels it needs are cut (docs/apps/studio/building-tool.md,
//! "In the browser"). The native twin is `app/building/work.rs`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use building_kit::Style;
use level_read::chunks::Ready;
use timeline::host_clock::Instant;

use super::cuts::{Cutting, News, Wants, goes_on};
use super::job::{Done, Ended, Job, Progress, Say};
use super::{BuildingTool, Of};
use crate::app::App;
use crate::app::structure::StructureError::{self, Failed, NoDocument};
use crate::web::start::Ask;

/// What a frame gives to the cutting and to the job, each, before it is
/// drawn. A step begun is finished.
const TURN: Duration = Duration::from_millis(6);

/// How large what is kept of a style is, in MB, by its key: the file
/// `h2 building make` keeps of it. One that was not measured is not here.
const KEPT: &[(&str, usize)] = &[];

const MB: usize = 1 << 20;

pub(crate) struct Work {
    say: Say,
    needs: Needs,
    /// What it works with, once that is there.
    ready: Option<Arc<Ready>>,
    doing: String,
    job: Job,
}

enum Needs {
    Nothing,
    /// The style, and whether all of it.
    Style(Style, bool),
}

impl Work {
    pub(crate) fn progress(&self) -> Progress {
        self.say.progress()
    }

    pub(crate) fn stop(&self) {
        self.say.stop();
    }
}

impl BuildingTool {
    /// The structures of `style`, as many as are there; all or none when it
    /// is to be `whole`.
    fn at_hand(&self, sources: &[PathBuf], style: &Style, whole: bool) -> Option<Arc<Ready>> {
        let (of, ready) = self.ready.as_ref()?;
        let fits = of == sources && ready.style.key == style.key && !(whole && self.cuts.is_part());
        fits.then(|| ready.clone())
    }

    /// `ready`, or the same with the levels that came in since.
    fn widest(&self, ready: Arc<Ready>) -> Arc<Ready> {
        match &self.ready {
            Some((_, all)) if goes_on(&ready, all) => all.clone(),
            _ => ready,
        }
    }

    /// The cutting that no work waits for: the pane has a line of its own
    /// for it.
    pub(crate) fn cutting(&self) -> Option<Cutting> {
        let waits = self.work.as_ref().is_some_and(|work| work.ready.is_none());
        self.cuts.state().filter(|_| !waits)
    }
}

impl App {
    /// The open disc, by how many were opened before it.
    pub(crate) fn halo2_sources(&self) -> Vec<PathBuf> {
        let disc = self.start.disc.as_ref().map(|_| Path::new("disc").join(self.start.discs.to_string()));
        disc.into_iter().collect()
    }

    /// The styles of the open disc, the ones chosen by hand first.
    pub(super) fn building_disc_styles(&self) -> Result<Vec<Style>, StructureError> {
        let disc = self.start.disc.as_ref();
        let disc = disc.ok_or_else(|| NoDocument("buildings are made of a Halo 2 disc's own: open one from Home".into()))?;
        let name = |file: &str| file.rsplit_once('.').map_or(file, |(stem, _)| stem).to_owned();
        let maps: Vec<String> = disc.maps.iter().map(|map| name(map.file())).collect();
        level_read::chunks::styles_of(&maps).map_err(|e| Failed(format!("{e:#}")))
    }

    /// Takes `job` on, with the structures of `of`: the levels that are not
    /// at hand are cut first.
    pub(super) fn building_start(&mut self, of: Of, doing: &str, job: Job) -> Result<Work, StructureError> {
        let sources = self.halo2_sources();
        let tool = &mut self.building;
        let (needs, ready) = match of {
            Of::Ready(ready) => (Needs::Nothing, Some(tool.widest(ready))),
            Of::Style(style) => (Needs::Style(style, false), None),
            Of::Whole(style) => (Needs::Style(style, true), None),
        };
        if let Needs::Style(style, whole) = &needs {
            if sources.is_empty() {
                return Err(NoDocument("open your Halo 2 disc first".into()));
            }
            let is_there = tool.at_hand(&sources, style, *whole).is_some();
            // One the visitor stopped goes on when it has to.
            if !is_there || tool.cuts.is_part() && !tool.cuts.is_of(&sources, style) {
                tool.cuts.go_on(&sources, style);
            }
        }
        let say = Say::default();
        say.doing(doing);
        Ok(Work { say, needs, ready, doing: doing.to_owned(), job })
    }

    /// This frame's part of the cutting and of the job. What that ended
    /// with, once it has.
    pub(super) fn building_turn(&mut self) -> Option<Ended> {
        let sources = self.halo2_sources();
        self.building_cuts(&sources);
        let tool = &mut self.building;
        let mut work = tool.work.take()?;
        if work.say.stopped() {
            if work.ready.is_none() {
                tool.cuts.stop();
            }
            return Some((None, Ok(Done::Stopped)));
        }
        let Some(ready) = work.ready.clone() else {
            if let Needs::Style(style, whole) = &work.needs {
                work.ready = tool.at_hand(&sources, style, *whole);
                let why = tool.cuts.problem().map(str::to_owned);
                let gone = || (!tool.cuts.is_of(&sources, style)).then(|| "another disc was opened".to_owned());
                if work.ready.is_none()
                    && let Some(why) = why.or_else(gone)
                {
                    return Some((None, Err(why)));
                }
            }
            // What it does is drawn before its first step.
            match work.ready {
                Some(_) => work.say.doing(&work.doing),
                None => work.say.is(tool.cuts.progress()),
            }
            tool.work = Some(work);
            return None;
        };
        let start = Instant::now();
        loop {
            if let Some(done) = (work.job)(&ready, &work.say) {
                return Some((None, done));
            }
            if start.elapsed() >= TURN {
                break;
            }
        }
        tool.work = Some(work);
        None
    }

    /// This frame's part of the cutting: what came is measured, and the next
    /// level asked for.
    fn building_cuts(&mut self, sources: &[PathBuf]) {
        let tool = &mut self.building;
        if !tool.cuts.is_from(sources) {
            tool.cuts.forget();
        }
        let start = Instant::now();
        let ready = match tool.cuts.turn(&|| start.elapsed() < TURN) {
            Some(News::First(ready)) => Some((ready, false)),
            Some(News::All(ready)) => Some((ready, true)),
            None => None,
        };
        while let Some(wants) = self.building.cuts.wants() {
            self.start.ask(match wants {
                Wants::Cut(level) => Ask::Cut(level),
                Wants::Stop => Ask::StopCut,
            });
        }
        if let Some((ready, whole)) = ready {
            for note in ready.notes.iter().filter(|_| whole) {
                self.info(format!("buildings: {note}"));
            }
            self.building.ready = Some((sources.to_vec(), Arc::new(ready)));
        }
    }

    /// How far the cut of `level` is.
    pub(crate) fn building_heard(&mut self, level: &str, doing: &str, done: usize, of: usize) {
        self.building.cuts.heard(level, doing, done, of);
    }

    /// The buildings of `level`: whether they were `kept` from before, and
    /// why they are not for the next time. Or why they could not be cut.
    pub(crate) fn building_cut(&mut self, level: &str, got: Result<(&[u8], bool, Option<String>), String>) {
        if let Ok((bytes, false, unkept)) = &got {
            let mb = bytes.len().div_ceil(MB);
            self.info(match unkept {
                None => format!("Cut the buildings of {level} out of your disc: {mb} MB, kept in this browser"),
                Some(why) => format!("Cut the buildings of {level} out of your disc: {mb} MB. They are cut again on your next visit, as this browser did not keep them: {why}"),
            });
        }
        self.building.cuts.cut(level, got.map(|(bytes, ..)| bytes));
    }

    /// Goes on with the cutting that no work waits for, or stops it.
    pub(crate) fn building_cut_on(&mut self, on: bool) {
        if on {
            self.building.cuts.resume();
        } else {
            self.building.cuts.stop();
        }
    }

    /// Whether the levels of `style` are still to be cut, all of them.
    pub(crate) fn building_uncut(&self, style: &Style) -> bool {
        let sources = self.halo2_sources();
        self.building.at_hand(&sources, style, false).is_none() && !self.building.cuts.is_of(&sources, style)
    }
}

/// How much of `style` this browser keeps, in MB, when that is known.
pub(crate) fn kept(style: &Style) -> Option<usize> {
    KEPT.iter().find(|(key, _)| *key == style.key).map(|(_, mb)| *mb)
}
