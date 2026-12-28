//! The pictures of the open level, recoloured many at once
//! (docs/apps/studio/design/colour.md, "The level's pictures").
//!
//! ```text
//!  the level's map ─ read ─> what it wears, once a level (read.rs), and
//!                            which other levels have the same
//!  the pane's bars ─> draft ─┐
//!  the package's recipes ────┴─> paint, on a thread ─> the World's picture
//!  Keep ─> the package's recipes (`app::recolour`), one step of Undo
//! ```
//!
//! A recolour is a recipe. The pixels it makes are only ever painted into
//! the picture the World shows; a build makes them again out of the disc's.
//! While a pane is open what it does is a draft, over the recipes the
//! package has: putting it back leaves nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Duration;

use bitmap_edit::{Ramp, Recolour};
use map::TagId;
use scenario_edit::scene;
use timeline::host_clock::Instant;

use crate::app::films::title_words;
use crate::app::map_pack::Picture;
use crate::app::App;

mod original;
mod read;
pub(crate) mod stored;

pub(crate) use read::{Kind, Worn};

/// How long a picture that is asked for is shown in a colour no level has.
const FLASH: Duration = Duration::from_millis(700);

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

/// What the reader has, in this order.
enum Answer {
    All(Result<Vec<Worn>, String>),
    /// It takes a moment longer: the sheet does not wait for it.
    Elsewhere(read::Elsewhere),
}

/// The level being read. It stops when nobody waits for it.
struct Reading {
    answer: Receiver<Answer>,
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
    made: Receiver<Made>,
}

/// A picture's tag and number, and it: none when it does not read.
type Made = (u32, u64, Option<Painted>);

/// One change that was kept.
#[derive(Clone, Debug, PartialEq)]
struct Step {
    serial: u64,
    before: Vec<(TagId, Recolour)>,
    after: Vec<(TagId, Recolour)>,
    /// The step of the level's colours that was made with it: the two are
    /// one to Undo.
    with: Option<u64>,
}

/// A picture that is shown where it is, and since when.
struct Flash {
    tag: u32,
    since: Instant,
}

#[derive(Default)]
pub(crate) struct Pictures {
    /// Which load of a level all of it is of (`Session::world_rev`).
    world: u64,
    stage: Stage,
    reading: Option<Reading>,
    all: Arc<Vec<Worn>>,
    /// The other levels that have a picture, in words, by its tag.
    elsewhere: BTreeMap<u32, Arc<Vec<String>>>,
    /// What an open pane does, over what is kept.
    draft: Recipes,
    /// The draft waits, and the World wears what is kept.
    hidden: bool,
    flash: Option<Flash>,
    /// The picture whose card the pointer rests on: lit as long as it does.
    over: Option<u32>,
    /// What the World is to wear, and what the painter was last asked for,
    /// which has a flash over it.
    worn: Recipes,
    asked: Recipes,
    painter: Option<Painter>,
    painted: BTreeMap<u32, Painted>,
    serial: u64,
    /// The number that is waited for.
    waits: Option<u64>,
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

    /// The other levels that have picture `tag`, none until they are read.
    pub(crate) fn elsewhere(&self, tag: TagId) -> Arc<Vec<String>> {
        self.elsewhere.get(&tag.0).cloned().unwrap_or_default()
    }

    /// The recipe the World wears of each picture that has one.
    pub(crate) fn worn(&self) -> &Recipes {
        &self.worn
    }

    /// Lights every face that wears `tag`, or none any more.
    pub(super) fn over(&mut self, tag: Option<TagId>) {
        self.over = tag.map(|tag| tag.0);
    }

    /// Shows what is kept in the draft's place, or the draft again.
    pub(super) fn hide(&mut self, hidden: bool) {
        self.hidden = hidden;
    }

    /// The World does not wear all it was asked to yet.
    pub(super) fn behind(&self) -> bool {
        self.waits.is_some()
    }

    /// Every picture that was painted since the level opened. One whose
    /// recolour was taken away stays, as it was before it.
    pub(crate) fn painted(&self) -> impl Iterator<Item = (TagId, &Painted)> {
        self.painted.iter().map(|(tag, p)| (TagId(*tag), p))
    }
}

/// What to say of pictures that are in other levels too, each of `of` the
/// levels one of them is in: none with none of them in another.
fn said_of(of: &[Arc<Vec<String>>]) -> Option<String> {
    let shared: Vec<_> = of.iter().filter(|levels| !levels.is_empty()).collect();
    let levels: BTreeSet<&String> = shared.iter().flat_map(|levels| levels.iter()).collect();
    let are = match shared.len() {
        1 => "1 of the pictures is".to_owned(),
        n => format!("{n} of the pictures are"),
    };
    let (other, stay) = match levels.len() {
        0 => return None,
        1 => ("1 other level".to_owned(), "stays as it is"),
        n => (format!("{n} other levels"), "stay as they are"),
    };
    Some(format!("This level gets its own copies. {are} in {other} too, which {stay}."))
}

/// `over` in the place of what `kept` has for the same picture. A recipe
/// that does nothing takes the kept one away.
fn laid(kept: Vec<(TagId, Recolour)>, over: &Recipes) -> Recipes {
    let mut out: Recipes = kept.into_iter().map(|(tag, how)| (tag.0, how)).collect();
    out.extend(over.iter().map(|(tag, how)| (*tag, how.clone())));
    out.retain(|_, how| !how.is_nothing());
    out
}

/// What a picture has while it is shown where it is: its light and dark in a
/// red no level has.
fn loud() -> Recolour {
    let stops = vec![(0.0, [0.45, 0.0, 0.3]), (1.0, [1.0, 0.35, 0.8])];
    Recolour { gradient: Some(Ramp { stops, how_far: 1.0 }), ..Recolour::default() }
}

/// What the painter has to do for the World to go from `was` to `now`.
fn changes(was: &Recipes, now: &Recipes) -> Vec<(u32, Recolour)> {
    let gone = was.keys().filter(|tag| !now.contains_key(*tag)).map(|tag| (*tag, Recolour::default()));
    let new = now.iter().filter(|(tag, how)| was.get(*tag) != Some(*how)).map(|(tag, how)| (*tag, how.clone()));
    gone.chain(new).collect()
}

impl Painter {
    fn start(from: original::Origin) -> Result<Self, String> {
        let (ask, asks) = channel::<(u32, Recolour, u64)>();
        let (send, made) = channel();
        std::thread::Builder::new()
            .name("studio-recolour".into())
            .spawn(move || {
                let mut map = None;
                let mut files = scene::resource_files(&from.open);
                let mut disc = None;
                // As they were before, of those recoloured so far.
                let mut whole: BTreeMap<u32, Option<Arc<Picture>>> = BTreeMap::new();
                while let Ok(first) = asks.recv() {
                    let mut newest = BTreeMap::from([(first.0, (first.1, first.2))]);
                    newest.extend(asks.try_iter().map(|(tag, how, serial)| (tag, (how, serial))));
                    // By their numbers: the last to come is the newest.
                    let mut newest: Vec<_> = newest.into_iter().map(|(tag, (how, serial))| (serial, tag, how)).collect();
                    newest.sort_by_key(|(serial, ..)| *serial);
                    for (serial, tag, how) in newest {
                        if map.is_none() {
                            map = from.open.open().ok();
                            disc = from.disc();
                        }
                        let Some(map) = &mut map else { return };
                        let as_it_was = whole.entry(tag).or_insert_with(|| original::original(map, &mut files, disc.as_mut(), TagId(tag)).ok().map(Arc::new));
                        let painted = as_it_was.as_ref().map(|was| {
                            let mut picture = (**was).clone();
                            how.picture(&mut picture.rgba);
                            Painted { serial, picture: Arc::new(picture) }
                        });
                        if send.send((tag, serial, painted)).is_err() {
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
    /// Lets go of what is of the level that was open before.
    fn pictures_of_this_level(&mut self) {
        let world = self.session.world_rev();
        if self.colours.pictures.world != world {
            self.colours.pictures = Pictures { world, ..Pictures::default() };
        }
    }

    /// Starts over for another level. Once a frame.
    pub(crate) fn pictures_follow(&mut self) {
        self.pictures_of_this_level();
        self.pictures_read_on();
        self.pictures_paint();
    }

    /// Reads which pictures the level has, once: for a pane that shows them.
    pub(crate) fn pictures_wanted(&mut self) {
        if self.colours.pictures.stage != Stage::Unread {
            return;
        }
        let Some(from) = self.pictures_from() else { return };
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
            let all = read::read(&from, &stands, &stopped);
            let kept = all.as_ref().map(Clone::clone).unwrap_or_default();
            if send.send(Answer::All(all)).is_ok() && !kept.is_empty() {
                let _ = send.send(Answer::Elsewhere(read::elsewhere(&from, &kept, &stopped)));
            }
        });
        let p = &mut self.colours.pictures;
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
            Err(TryRecvError::Disconnected) => {
                p.reading = None;
                if p.stage == Stage::Reading {
                    p.stage = Stage::Failed("the level's pictures did not read: the reader stopped".into());
                }
                return;
            }
        };
        match answer {
            Answer::All(Ok(all)) => (p.all, p.stage) = (Arc::new(all), Stage::Read),
            Answer::All(Err(why)) => (p.stage, p.reading) = (Stage::Failed(why), None),
            Answer::Elsewhere(levels) => {
                p.reading = None;
                let title = |map: String| self.halo2_card(&map).map(|c| c.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| title_words(&map));
                let words = levels.into_iter().map(|(tag, maps)| (tag, Arc::new(maps.into_iter().map(title).collect()))).collect();
                self.colours.pictures.elsewhere = words;
            }
        }
    }

    /// Has the World wear what is kept, with the draft over it.
    fn pictures_paint(&mut self) {
        // A map that is a file of its own has no package to keep them in.
        let kept = if self.kept_in_package() { self.recolours_kept() } else { Vec::new() };
        let p = &mut self.colours.pictures;
        loop {
            match p.painter.as_ref().map(|w| w.made.try_recv()) {
                Some(Ok((tag, serial, painted))) => {
                    p.waits = p.waits.filter(|n| *n > serial);
                    p.painted.extend(painted.map(|painted| (tag, painted)));
                }
                // The painter stopped: nothing more comes.
                Some(Err(TryRecvError::Disconnected)) => {
                    p.waits = None;
                    break;
                }
                Some(Err(TryRecvError::Empty)) | None => break,
            }
        }
        if p.behind() {
            crate::perf::keep_drawing("recolouring");
        }
        p.worn = if p.hidden { laid(kept, &Recipes::new()) } else { laid(kept, &p.draft) };
        let mut now = p.worn.clone();
        p.flash = p.flash.take().filter(|f| f.since.elapsed() < FLASH);
        if let Some(flash) = p.flash.as_ref().filter(|_| !p.hidden) {
            now.insert(flash.tag, loud());
            crate::perf::keep_drawing("a picture shown where it is");
        }
        if let Some(over) = p.over.filter(|_| !p.hidden) {
            now.insert(over, loud());
        }
        if now == p.asked {
            return;
        }
        if self.colours.pictures.painter.is_none() {
            let Some(from) = self.pictures_from() else { return };
            match Painter::start(from) {
                Ok(painter) => self.colours.pictures.painter = Some(painter),
                Err(why) => {
                    self.colours.pictures.asked = now;
                    self.error(why);
                    return;
                }
            }
        }
        let p = &mut self.colours.pictures;
        for (tag, how) in changes(&p.asked, &now) {
            p.serial += 1;
            if let Some(painter) = &p.painter
                && painter.ask.send((tag, how, p.serial)).is_ok()
            {
                p.waits = Some(p.serial);
            }
        }
        p.asked = now;
    }

    /// What picture `tag` is to be for now, over what is kept: nothing is
    /// written. A recipe that does nothing shows it as the disc has it.
    pub(crate) fn pictures_draft(&mut self, to: impl IntoIterator<Item = (TagId, Recolour)>) {
        self.colours.pictures.draft = to.into_iter().map(|(tag, how)| (tag.0, how)).collect();
    }

    /// What Keep does to the other levels that have the drafted pictures.
    pub(crate) fn pictures_copies(&self) -> Option<String> {
        let p = &self.colours.pictures;
        said_of(&p.draft.keys().map(|tag| p.elsewhere(TagId(*tag))).collect::<Vec<_>>())
    }

    /// What picture `tag` is to be: the draft's recipe before the package's.
    pub(crate) fn pictures_recipe(&self, tag: TagId) -> Recolour {
        let draft = self.colours.pictures.draft.get(&tag.0).cloned();
        draft.or_else(|| self.recolour_kept(tag)).unwrap_or_default()
    }

    /// Shows where in the level picture `tag` is, for a moment.
    pub(super) fn pictures_flash(&mut self, tag: TagId) {
        self.colours.pictures.flash = Some(Flash { tag: tag.0, since: Instant::now() });
    }

    /// Brings the camera to the largest face of the level itself that wears
    /// picture `tag`, and lights it for a moment.
    pub(super) fn pictures_look(&mut self, tag: TagId) -> Result<(), String> {
        let all = self.colours.pictures.all();
        let worn = all.iter().find(|w| w.tag == tag).ok_or("The level does not wear this picture")?;
        let (centre, radius) = worn.at.ok_or_else(|| format!("{} is only on things that stand in the level", worn.name()))?;
        let to = crate::camera::frame_sphere(self.session.camera(), centre, radius);
        let camera = self.session.camera_mut();
        *camera = to;
        camera.exact = None;
        self.pictures_flash(tag);
        Ok(())
    }

    /// Keeps the draft in the package, as one step of Undo. Answers what to
    /// say of it.
    /// `with` is the number of the step of the level's colours made just
    /// before it, which Undo takes with it.
    pub(super) fn pictures_keep(&mut self, with: Option<u64>) -> Result<Vec<String>, String> {
        let draft = self.colours.pictures.draft.clone();
        let recipes: Vec<(TagId, Recolour)> = draft.into_iter().map(|(tag, how)| (TagId(tag), how)).collect();
        let said = self.pictures_put(&recipes, with)?;
        self.colours.pictures.draft.clear();
        Ok(said)
    }

    /// [`App::recolour_keep`], as one step of Undo.
    pub(crate) fn pictures_change(&mut self, recipes: &[(TagId, Recolour)]) -> Result<Vec<String>, String> {
        self.pictures_put(recipes, None)
    }

    fn pictures_put(&mut self, recipes: &[(TagId, Recolour)], with: Option<u64>) -> Result<Vec<String>, String> {
        // No frame may have been drawn since the level opened, and the next
        // would drop this step with what the level before had.
        self.pictures_of_this_level();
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
            p.done.push(Step { serial, before, after, with });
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

    /// The step that goes with the one numbered `serial`, which is being
    /// undone or done again: the colours under a recolour, and the recolour
    /// over them.
    pub(in crate::app) fn pictures_go_with(&self, undo: bool, serial: u64) -> Option<u64> {
        let p = &self.colours.pictures;
        if undo {
            p.done.last().filter(|s| s.serial == serial)?.with
        } else {
            p.undone.last().filter(|s| s.with == Some(serial)).map(|s| s.serial)
        }
    }

    /// The number of each of those steps, the next one first, how many
    /// pictures it recoloured, and the step of the colours that goes with it.
    pub(in crate::app) fn pictures_steps(&self, undo: bool) -> impl Iterator<Item = (u64, usize, Option<u64>)> {
        let p = &self.colours.pictures;
        let stack = if undo { &p.done } else { &p.undone };
        stack.iter().rev().map(|s| (s.serial, s.after.len(), s.with))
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
    fn a_picture_other_levels_have_is_said_to_stay_there() {
        let of = |levels: &[&str]| Arc::new(levels.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>());
        assert_eq!(said_of(&[of(&[]), of(&[])]), None);
        assert_eq!(said_of(&[of(&["A"]), of(&[])]).unwrap(), "This level gets its own copies. 1 of the pictures is in 1 other level too, which stays as it is.");
        assert!(said_of(&[of(&["A", "B"]), of(&["B", "C"])]).unwrap().ends_with("2 of the pictures are in 3 other levels too, which stay as they are."));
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
