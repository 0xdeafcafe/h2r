//! The Building tool's one job at a time, in the browser: a few steps a
//! frame, once the levels it needs are cut (docs/apps/studio/building-tool.md,
//! "In the browser"). The native twin is `app/building/work.rs`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use building_chunks::Form;
use building_kit::Style;
use level_read::chunks::Ready;
use timeline::host_clock::Instant;

use super::cuts::{Cutting, News, Wants, goes_on, has_all};
use super::job::{Done, Ended, Job, Progress, Say};
use super::{BuildingTool, InHand, Kept, Of};
use crate::app::App;
use crate::app::structure::StructureError::{self, Failed, NoDocument};
use crate::web::start::Ask;

/// What a frame gives to the cutting and to the job, each, before it is
/// drawn. A step begun is finished.
const TURN: Duration = Duration::from_millis(6);

/// About how large what is kept of a style is, in MB, by its key: the file
/// `h2studio` keeps of it. The browser's is the same, in one piece a level.
/// One that was not measured is not here.
const KEPT: &[(&str, usize)] = &[("delta-stone", 37), ("forerunner-halls", 5)];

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
    /// What there is of the style.
    Style(Style),
    /// The structures a building's file names, of the style.
    Form(Style, Form),
    /// Nothing: it makes the building in hand anew.
    Widen,
}

impl Needs {
    fn style(&self) -> Option<(&Style, Option<&Form>)> {
        match self {
            Needs::Nothing | Needs::Widen => None,
            Needs::Style(style) => Some((style, None)),
            Needs::Form(style, form) => Some((style, Some(form))),
        }
    }
}

impl Work {
    pub(crate) fn progress(&self) -> Progress {
        self.say.progress()
    }

    pub(crate) fn stop(&self) {
        self.say.stop();
    }

    /// What there is to show before it is done.
    pub(super) fn early(&self) -> Option<Done> {
        self.say.take_early()
    }
}

impl BuildingTool {
    /// The structures of `style`, as many as are there. With a `form`, none
    /// unless its own are among them or no more will come.
    fn at_hand(&self, sources: &[PathBuf], (style, form): (&Style, Option<&Form>)) -> Option<Arc<Ready>> {
        let (of, ready) = self.ready.as_ref()?;
        let is_enough = || !self.cuts.is_part() || form.is_none_or(|form| has_all(ready, form));
        let fits = of == sources && ready.style.key == style.key && is_enough();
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
            Of::Style(style) => (Needs::Style(style), None),
            Of::Form(style, form) => (Needs::Form(style, form), None),
        };
        if let Some((style, form)) = needs.style() {
            if sources.is_empty() {
                return Err(NoDocument("open your Halo 2 disc first".into()));
            }
            let is_there = tool.at_hand(&sources, (style, form)).is_some();
            // One the visitor stopped goes on when it has to.
            if !is_there || tool.cuts.is_part() && !tool.cuts.is_of(&sources, style) {
                tool.cuts.go_on(&sources, style);
            }
            if let Some(form) = form.filter(|_| !is_there) {
                tool.cuts.put_first(form);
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
        self.building_widen(&sources);
        let tool = &mut self.building;
        let mut work = tool.work.take()?;
        if work.say.stopped() {
            if work.ready.is_none() {
                tool.cuts.stop();
            }
            return Some((None, Ok(Done::Stopped)));
        }
        let Some(ready) = work.ready.clone() else {
            if let Some((style, form)) = work.needs.style() {
                work.ready = tool.at_hand(&sources, (style, form));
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
                let done = match (&work.needs, done) {
                    // It is the same building, so there is nothing to undo.
                    (Needs::Widen, Ok(Done::Changed(hand))) => {
                        tool.show(Some(Kept::Whole(Arc::new(*hand))));
                        Ok(Done::Stopped)
                    }
                    (_, done) => done,
                };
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
            Some(News::Own(ready)) => {
                if let Some(work) = &mut tool.work
                    && matches!(work.needs, Needs::Form(..))
                    && work.ready.is_none()
                {
                    work.ready = Some(Arc::new(ready));
                    work.say.doing(&work.doing);
                }
                None
            }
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

    /// Makes a building that was opened with its own structures alone anew,
    /// once these are among those of the style, so that it takes from the
    /// others too.
    fn building_widen(&mut self, sources: &[PathBuf]) {
        let tool = &mut self.building;
        let (None, Some(Kept::Whole(hand)), Some((of, all))) = (&tool.work, &tool.hand, &tool.ready) else { return };
        let (own, is_tried) = (&hand.ready, tool.widened.as_ptr() == Arc::as_ptr(hand));
        let is_wider = own.style.key == all.style.key && own.styled.sources.len() < all.styled.sources.len();
        if is_tried || of != sources || !is_wider || goes_on(own, all) {
            return;
        }
        let form = hand.form();
        if !has_all(all, &form) {
            return;
        }
        let doing = "Taking in the rest of the style";
        let job: Job = Box::new(move |ready, _| {
            let held = ready.styled.hold_form(&form).map_err(|e| e.to_string());
            Some(held.map(|held| Done::Changed(Box::new(InHand::new(ready, held)))))
        });
        let say = Say::default();
        say.doing(doing);
        let ready = Some(all.clone());
        tool.widened = Arc::downgrade(hand);
        tool.work = Some(Work { say, needs: Needs::Widen, ready, doing: doing.into(), job });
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
        self.building.at_hand(&sources, (style, None)).is_none() && !self.building.cuts.is_of(&sources, style)
    }
}

/// How much of `style` this browser keeps, in MB, when that is known.
pub(crate) fn kept(style: &Style) -> Option<usize> {
    KEPT.iter().find(|(key, _)| *key == style.key).map(|(_, mb)| *mb)
}
