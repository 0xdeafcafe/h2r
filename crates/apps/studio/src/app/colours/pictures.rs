//! The pictures of the open level, recoloured many at once
//! (docs/apps/studio/design/colour.md, "The level's pictures").
//!
//! ```text
//!  the level's map ─ read ─> what it wears, once a level (read.rs)
//!  the pane's bars ─> draft ─┐
//!  the package's recipes ────┴─> paint, on a thread ─> the World's picture
//!  Keep ─> the package's recipes (`app::recolour`), one step of Undo
//! ```
//!
//! A recolour is a recipe. The pixels it makes are only ever painted into
//! the picture the World shows; a build makes them again out of the disc's.
//! While a pane is open what it does is a draft, over the recipes the
//! package has: putting it back leaves nothing.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use bitmap_edit::Recolour;
use map::TagId;
use scenario_edit::{MapSource, scene};

use crate::app::map_pack::Picture;
use crate::app::tag_browse::bitmap_picture;
use crate::app::App;

mod read;
pub(crate) mod stored;

pub(crate) use read::{Kind, Worn};

/// Recipes by picture.
pub(crate) type Recipes = BTreeMap<u32, Recolour>;

/// How far the sheet is.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Stage {
    /// Nobody asked for it.
    #[default]
    Unread,
    Reading,
    Read,
    Failed(String),
}

/// The level being read. It stops when nobody waits for it.
struct Reading {
    answer: Receiver<Result<Vec<Worn>, String>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A picture of the level as the World is to show it, and when it was made:
/// a later one is larger.
#[derive(Clone)]
pub(crate) struct Painted {
    pub serial: u64,
    pub picture: Arc<Picture>,
}

/// The thread that recolours pictures whole. It takes the newest recipes,
/// and leaves those that came between.
struct Painter {
    /// A picture's recipe, none for as it was, and its number.
    ask: Sender<(u32, Recolour, u64)>,
    made: Receiver<(u32, Painted)>,
}

/// One change that was kept.
#[derive(Clone, Debug, PartialEq)]
struct Step {
    serial: u64,
    before: Vec<(TagId, Recolour)>,
    after: Vec<(TagId, Recolour)>,
}

#[derive(Default)]
pub(crate) struct Pictures {
    /// Which load of a level all of it is of (`Session::world_rev`).
    world: u64,
    stage: Stage,
    reading: Option<Reading>,
    all: Arc<Vec<Worn>>,
    /// What an open pane does, over what is kept.
    draft: Recipes,
    /// What the World was last asked to wear.
    asked: Recipes,
    painter: Option<Painter>,
    painted: BTreeMap<u32, Painted>,
    serial: u64,
    done: Vec<Step>,
    undone: Vec<Step>,
}

impl Pictures {
    pub(crate) fn stage(&self) -> &Stage {
        &self.stage
    }

    /// What the level wears, the picture that covers most first.
    pub(crate) fn all(&self) -> Arc<Vec<Worn>> {
        self.all.clone()
    }

    /// The recipe the World wears of each picture that has one.
    pub(crate) fn worn(&self) -> &Recipes {
        &self.asked
    }

    pub(crate) fn draft(&self) -> &Recipes {
        &self.draft
    }

    /// Every picture that was painted since the level opened. One whose
    /// recolour was taken away stays, as it was before it.
    pub(crate) fn painted(&self) -> impl Iterator<Item = (TagId, &Painted)> {
        self.painted.iter().map(|(tag, p)| (TagId(*tag), p))
    }
}

/// `over` in the place of what `kept` has for the same picture. A recipe
/// that does nothing takes the kept one away.
fn laid(kept: Vec<(TagId, Recolour)>, over: &Recipes) -> Recipes {
    let mut out: Recipes = kept.into_iter().map(|(tag, how)| (tag.0, how)).collect();
    out.extend(over.iter().map(|(tag, how)| (*tag, how.clone())));
    out.retain(|_, how| !how.is_nothing());
    out
}

/// What the painter has to do for the World to go from `was` to `now`.
fn changes(was: &Recipes, now: &Recipes) -> Vec<(u32, Recolour)> {
    let gone = was.keys().filter(|tag| !now.contains_key(*tag)).map(|tag| (*tag, Recolour::default()));
    let new = now.iter().filter(|(tag, how)| was.get(*tag) != Some(*how)).map(|(tag, how)| (*tag, how.clone()));
    gone.chain(new).collect()
}

impl Painter {
    fn start(source: MapSource) -> Result<Self, String> {
        let (ask, asks) = channel::<(u32, Recolour, u64)>();
        let (send, made) = channel();
        std::thread::Builder::new()
            .name("studio-recolour".into())
            .spawn(move || {
                let mut map = None;
                let mut files = scene::resource_files(&source);
                // As they are on the disc, of those recoloured so far.
                let mut whole: BTreeMap<u32, Option<Arc<Picture>>> = BTreeMap::new();
                while let Ok(first) = asks.recv() {
                    let mut newest = BTreeMap::from([(first.0, (first.1, first.2))]);
                    newest.extend(asks.try_iter().map(|(tag, how, serial)| (tag, (how, serial))));
                    for (tag, (how, serial)) in newest {
                        if map.is_none() {
                            map = source.open().ok();
                        }
                        let Some(map) = &mut map else { return };
                        let as_it_was = whole.entry(tag).or_insert_with(|| bitmap_picture(map, &mut files, TagId(tag), 0).ok().map(Arc::new));
                        let Some(was) = as_it_was else { continue };
                        let mut picture = (**was).clone();
                        how.picture(&mut picture.rgba);
                        if send.send((tag, Painted { serial, picture: Arc::new(picture) })).is_err() {
                            return;
                        }
                    }
                }
            })
            .map_err(|e| format!("the pictures cannot be recoloured in the background: {e}"))?;
        Ok(Self { ask, made })
    }
}

impl App {
    /// Starts over for another level. Once a frame.
    pub(super) fn pictures_follow(&mut self) {
        let world = self.session.world_rev();
        if self.colours.pictures.world != world {
            self.colours.pictures = Pictures { world, ..Pictures::default() };
        }
        self.pictures_read_on();
        self.pictures_paint();
    }

    /// Reads which pictures the level has, once: for a pane that shows them.
    pub(crate) fn pictures_wanted(&mut self) {
        let p = &mut self.colours.pictures;
        if p.stage != Stage::Unread {
            return;
        }
        let Some(source) = self.session.source().cloned() else { return };
        let mut stands = read::Stands::new();
        for m in self.session.markers() {
            if let Some(object) = m.object {
                *stands.entry(object.0).or_default() += m.scale * m.scale;
            }
        }
        let (send, answer) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::Builder::new().name("studio-worn-pictures".into()).spawn(move || {
            let _ = send.send(read::read(&source, &stands, &stopped));
        });
        match thread {
            Ok(_) => (p.stage, p.reading) = (Stage::Reading, Some(Reading { answer, stop })),
            Err(e) => p.stage = Stage::Failed(format!("the level's pictures cannot be read in the background: {e}")),
        }
    }

    /// Reads them again after they did not read.
    pub(crate) fn pictures_again(&mut self) {
        if matches!(self.colours.pictures.stage, Stage::Failed(_)) {
            self.colours.pictures.stage = Stage::Unread;
        }
        self.pictures_wanted();
    }

    fn pictures_read_on(&mut self) {
        let p = &mut self.colours.pictures;
        let Some(reading) = &p.reading else { return };
        let answer = match reading.answer.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(answer) => answer,
            Err(TryRecvError::Disconnected) => Err("the level's pictures did not read: the reader stopped".into()),
        };
        p.reading = None;
        match answer {
            Ok(all) => (p.all, p.stage) = (Arc::new(all), Stage::Read),
            Err(why) => p.stage = Stage::Failed(why),
        }
    }

    /// Has the World wear what is kept, with the draft over it.
    fn pictures_paint(&mut self) {
        let kept = self.recolours_kept();
        let p = &mut self.colours.pictures;
        while let Some((tag, painted)) = p.painter.as_ref().and_then(|w| w.made.try_recv().ok()) {
            if p.painted.get(&tag).is_none_or(|was| was.serial < painted.serial) {
                p.painted.insert(tag, painted);
            }
        }
        let now = laid(kept, &p.draft);
        if now == p.asked {
            return;
        }
        if p.painter.is_none() {
            let Some(source) = self.session.source().cloned() else { return };
            match Painter::start(source) {
                Ok(painter) => p.painter = Some(painter),
                Err(why) => {
                    p.asked = now;
                    self.error(why);
                    return;
                }
            }
        }
        for (tag, how) in changes(&p.asked, &now) {
            p.serial += 1;
            if let Some(painter) = &p.painter {
                let _ = painter.ask.send((tag, how, p.serial));
            }
        }
        p.asked = now;
    }

    /// What picture `tag` is to be for now, over what is kept: nothing is
    /// written. A recipe that does nothing shows it as the disc has it.
    pub(crate) fn pictures_draft(&mut self, to: impl IntoIterator<Item = (TagId, Recolour)>) {
        self.colours.pictures.draft = to.into_iter().map(|(tag, how)| (tag.0, how)).collect();
    }

    /// The recipe picture `tag` has, the draft's before the package's.
    pub(crate) fn pictures_recipe(&self, tag: TagId) -> Option<Recolour> {
        let draft = self.colours.pictures.draft.get(&tag.0).cloned();
        draft.or_else(|| self.recolour_kept(tag)).filter(|how| !how.is_nothing())
    }

    /// Keeps the draft in the package, as one step of Undo. Answers what to
    /// say of it.
    pub(crate) fn pictures_keep(&mut self) -> Result<Vec<String>, String> {
        let draft = self.colours.pictures.draft.clone();
        let recipes: Vec<(TagId, Recolour)> = draft.into_iter().map(|(tag, how)| (TagId(tag), how)).collect();
        let said = self.pictures_change(&recipes)?;
        self.colours.pictures.draft.clear();
        Ok(said)
    }

    /// [`App::recolour_keep`], as one step of Undo.
    pub(crate) fn pictures_change(&mut self, recipes: &[(TagId, Recolour)]) -> Result<Vec<String>, String> {
        let after: Vec<(TagId, Recolour)> = recipes
            .iter()
            .filter(|(tag, how)| self.recolour_kept(*tag).unwrap_or_default() != *how)
            .cloned()
            .collect();
        let before = after.iter().map(|(tag, _)| (*tag, self.recolour_kept(*tag).unwrap_or_default())).collect();
        let said = self.recolour_keep(&after)?;
        if !said.is_empty() {
            let serial = self.tags.next_step();
            let p = &mut self.colours.pictures;
            p.undone.clear();
            p.done.push(Step { serial, before, after });
        }
        Ok(said)
    }

    /// The number of the newest recolour not undone.
    pub(in crate::app) fn pictures_newest(&self) -> Option<u64> {
        self.colours.pictures.done.last().map(|s| s.serial)
    }

    /// And of the one Redo takes, when no step after `floor` came between.
    pub(in crate::app) fn pictures_undone(&self, floor: u64) -> Option<u64> {
        self.colours.pictures.undone.last().map(|s| s.serial).filter(|serial| *serial > floor)
    }

    /// Takes the newest recolour back, or does it again. What it was, in
    /// words.
    pub(in crate::app) fn pictures_step(&mut self, undo: bool) -> Result<String, String> {
        let p = &mut self.colours.pictures;
        let step = if undo { p.done.last() } else { p.undone.last() }.ok_or("nothing was recoloured")?.clone();
        self.recolour_keep(if undo { &step.before } else { &step.after })?;
        let p = &mut self.colours.pictures;
        let (from, to) = if undo { (&mut p.done, &mut p.undone) } else { (&mut p.undone, &mut p.done) };
        from.pop();
        let many = step.after.len();
        to.push(step);
        Ok(if many == 1 { "recolouring a picture".into() } else { format!("recolouring {many} pictures") })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(hue: f32) -> Recolour {
        Recolour { hue, ..Recolour::default() }
    }

    #[test]
    fn a_draft_lies_over_what_is_kept_and_nothing_takes_it_away() {
        let kept = vec![(TagId(1), turn(10.0)), (TagId(2), turn(20.0))];
        let draft = Recipes::from([(2, Recolour::default()), (3, turn(30.0))]);
        assert_eq!(laid(kept.clone(), &draft), Recipes::from([(1, turn(10.0)), (3, turn(30.0))]));
        assert_eq!(laid(kept, &Recipes::new()).len(), 2);
    }

    #[test]
    fn only_what_changed_is_painted_and_what_went_is_as_it_was() {
        let was = Recipes::from([(1, turn(10.0)), (2, turn(20.0))]);
        let now = Recipes::from([(1, turn(10.0)), (2, turn(25.0)), (3, turn(30.0))]);
        assert_eq!(changes(&was, &now), [(2, turn(25.0)), (3, turn(30.0))]);
        assert_eq!(changes(&was, &Recipes::from([(1, turn(10.0))])), [(2, Recolour::default())]);
        assert!(changes(&was, &was).is_empty());
    }
}
