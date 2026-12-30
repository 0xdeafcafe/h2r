//! What a person has in hand with the Join tool: the two sides they dragged
//! over, what they ask for, and the options they go through.
//!
//! ```text
//!  drag ─► side ─┐                 ┌─ straight() ──────────► Straight ─┐
//!                ├─► Between::Ready┤                                    ├─► keep: one undo step
//!  drag ─► side ─┘                 └─ Make, a person's press ► Four ────┘
//! ```

use std::collections::HashMap;
use std::sync::Arc;

use join_pieces::{Area, Made, Problem, Ticked};
use scenario_edit::geometry::Vec3;

use super::pick::{self, Caught, Drag};
use super::{Looked, Side, Turn};
use crate::app::App;

/// The two sides, as the window names them.
pub(crate) const SIDES: [&str; 2] = ["First area", "Second area"];

/// One side that was dragged over.
#[derive(Clone, Debug)]
pub(crate) struct Picked {
    pub side: Side,
    pub name: String,
    /// What of it is tinted in the picture.
    pub cells: Arc<Vec<[Vec3; 4]>>,
    pub middle: Vec3,
}

/// What a drag does with the sides that are there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Way {
    /// It is a side: the one that is missing, or the nearer of the two.
    #[default]
    Fresh,
    /// More of the side that was picked last.
    Add,
    /// Less of any.
    Away,
}

/// What the picture and the pane show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(not(feature = "native"), allow(dead_code, reason = "nobody is asked in the browser"))]
pub(crate) enum Stage {
    #[default]
    Asking,
    /// What goes straight across, which nobody was asked for.
    Straight,
    /// What an assistant makes.
    Options,
}

/// What is known of the two sides.
#[derive(Clone, Debug, Default)]
pub(crate) enum Between {
    /// One of them is not there.
    #[default]
    Nothing,
    Reading,
    Ready(Arc<Looked>),
    /// Why not, and the side that is at fault when it is one of them.
    Not(String, Option<usize>),
}

/// What a kept connection was made of: for as long as ick runs.
#[derive(Clone, Debug)]
pub(crate) struct Kept {
    /// What it was called when it was kept, so that another thing which has
    /// its number since is not taken for it.
    name: String,
    pub between: [String; 2],
    pub words: String,
    /// Who made it. None for what goes straight across.
    pub who: Option<String>,
    sides: [Picked; 2],
}

/// The tool's state. Nothing of the map changes until something is kept.
#[derive(Debug, Default)]
pub(crate) struct Work {
    /// The map the sides are of.
    map: Option<String>,
    sides: [Option<Picked>; 2],
    last: usize,
    pub words: String,
    pub ticked: Ticked,
    stage: Stage,
    between: Between,
    straight: Option<Box<Made>>,
    /// The option in the picture.
    shown: usize,
    kept: HashMap<u32, Kept>,
}

impl Work {
    pub(crate) fn side(&self, n: usize) -> Option<&Picked> {
        self.sides.get(n)?.as_ref()
    }

    pub(crate) fn stage(&self) -> Stage {
        self.stage
    }

    pub(crate) fn between(&self) -> &Between {
        &self.between
    }

    pub(crate) fn looked(&self) -> Option<&Arc<Looked>> {
        match &self.between {
            Between::Ready(looked) => Some(looked),
            _ => None,
        }
    }

    /// Which option is in the picture.
    pub(crate) fn shown(&self) -> usize {
        self.shown
    }

    /// Whether Escape has something to go back from.
    pub(crate) fn holds(&self) -> bool {
        self.stage != Stage::Asking || self.sides.iter().any(Option::is_some)
    }

    /// The side the next drag is.
    pub(crate) fn next_side(&self) -> Option<usize> {
        self.sides.iter().position(Option::is_none)
    }

    /// Lets side `n` go. The other one stays.
    pub(crate) fn let_go(&mut self, n: usize) {
        if let Some(side) = self.sides.get_mut(n) {
            *side = None;
            self.changed();
        }
    }

    pub(super) fn both(&self) -> Option<[Side; 2]> {
        let [first, second] = &self.sides;
        Some([first.as_ref()?.side.clone(), second.as_ref()?.side.clone()])
    }

    /// Four are asked for, or posed: they have the picture.
    #[cfg(feature = "native")]
    pub(super) fn options_begin(&mut self) {
        (self.stage, self.straight, self.shown) = (Stage::Options, None, 0);
    }

    /// The sides are others: what was made between them is not.
    fn changed(&mut self) {
        (self.stage, self.straight, self.between) = (Stage::Asking, None, Between::Nothing);
    }

    /// Which side a fresh drag is: the first that is missing, else the one
    /// on the same thing, else the nearer.
    fn is_for(&self, caught: &Caught) -> usize {
        let [Some(first), Some(second)] = &self.sides else { return self.next_side().unwrap_or(0) };
        let same = [first, second].map(|side| side.side.id == caught.of);
        if same[0] != same[1] {
            return usize::from(same[1]);
        }
        let at = pick::middle(&caught.points);
        let far = [first, second].map(|side| pick::how_far(&side.side.area.points, at));
        usize::from(far[1] < far[0])
    }

    /// Takes what `drag` was over away from the sides. Whether that was any.
    fn take_away(&mut self, drag: &Drag) -> bool {
        let mut any = false;
        for side in &mut self.sides {
            let Some(picked) = side else { continue };
            let points = &mut picked.side.area.points;
            let was = points.len();
            points.retain(|p| !drag.holds(*p));
            if points.len() == was {
                continue;
            }
            any = true;
            if points.is_empty() {
                *side = None;
                continue;
            }
            picked.middle = pick::middle(points);
            Arc::make_mut(&mut picked.cells).retain(|cell| !drag.holds(pick::middle(cell)));
        }
        if any {
            self.changed();
        }
        any
    }
}

impl App {
    /// The box a person drew over a part of the level. Which side it is, for
    /// one that is there.
    pub(crate) fn join_drag(&mut self, drag: &Drag, way: Way) -> Result<usize, String> {
        if way == Way::Away {
            let had = self.join.work.last;
            return if self.join.work.take_away(drag) { Ok(had) } else { Err("Nothing of either side is in that".into()) };
        }
        let last = self.join.work.last;
        let more = self.join.work.side(last).filter(|_| way == Way::Add).map(|p| p.side.id);
        let nothing = "Nothing is there to join to: drag over a floor, a wall or an open edge";
        let caught = pick::caught(&self.session, drag, more).ok_or(nothing)?;
        let n = if more.is_some() { last } else { self.join.work.is_for(&caught) };
        let name = match caught.of {
            Some(id) => self.structure_name(id)?,
            None => "The level".to_owned(),
        };
        let had = self.join.work.sides[n].take().filter(|_| more.is_some());
        let (mut points, mut cells) = had.map(|had| (had.side.area.points, Arc::unwrap_or_clone(had.cells))).unwrap_or_default();
        points.extend(caught.points);
        cells.extend(caught.cells);
        let work = &mut self.join.work;
        let middle = pick::middle(&points);
        let side = Side { id: caught.of, area: Area { points, ..Area::default() } };
        work.sides[n] = Some(Picked { side, name, cells: Arc::new(cells), middle });
        work.last = n;
        work.changed();
        Ok(n)
    }

    /// Keeps what is known of the two sides to what they are now. The tool
    /// calls it each frame it is in hand.
    pub(crate) fn follow_join(&mut self) {
        let map = self.session.map_name();
        if self.join.work.map.as_deref() != map {
            let map = map.map(str::to_owned);
            self.join_forget();
            // What is asked for and who is asked stay for the next map.
            let work = &mut self.join.work;
            work.sides = [None, None];
            work.changed();
            work.kept.clear();
            work.map = map;
        }
        let gone = |side: &Option<Picked>| side.as_ref().and_then(|p| p.side.id).is_some_and(|id| self.standing.get(id).is_none());
        if let Some(n) = self.join.work.sides.iter().position(gone) {
            self.join.work.let_go(n);
        }
        let Some(sides) = self.join.work.both() else {
            self.join.work.between = Between::Nothing;
            return;
        };
        self.join.work.between = match self.join_look(&sides) {
            Ok(Some(looked)) => Between::Ready(looked),
            Ok(None) => Between::Reading,
            Err(Problem::Nothing(n)) => Between::Not(Problem::Nothing(n).to_string(), Some(n)),
            Err(Problem::Words(why)) => Between::Not(why, None),
        };
    }

    /// Why nothing can be laid between the two sides now, if nothing can.
    pub(crate) fn join_sides_off(&self) -> Option<String> {
        if let Some(n) = self.join.work.next_side() {
            return Some(format!("Drag over the {} first", SIDES[n].to_lowercase()));
        }
        match &self.join.work.between {
            Between::Ready(_) => None,
            Between::Not(why, _) => Some(why.clone()),
            Between::Nothing | Between::Reading => Some("The two sides are being read".into()),
        }
    }

    /// Shows what goes straight across. Nobody is asked for it.
    pub(crate) fn join_straight(&mut self) -> Result<(), String> {
        if let Some(why) = self.join_sides_off() {
            return Err(why);
        }
        let made = self.join.work.looked().ok_or("The two sides are being read")?.join.straight()?;
        let work = &mut self.join.work;
        (work.straight, work.stage) = (Some(Box::new(made)), Stage::Straight);
        Ok(())
    }

    /// What is in the picture, before it is kept.
    pub(crate) fn join_shown(&self) -> Option<(&Arc<Looked>, &Made)> {
        let work = &self.join.work;
        match work.stage {
            Stage::Asking => None,
            Stage::Straight => Some((work.looked()?, work.straight.as_deref()?)),
            Stage::Options => match self.join_turns().get(work.shown)? {
                Turn::In(made) => Some((self.join_of_turns()?, made)),
                _ => None,
            },
        }
    }

    /// Shows option `n`, once it is in.
    #[cfg(feature = "native")]
    pub(crate) fn join_show(&mut self, n: usize) {
        if matches!(self.join_turns().get(n), Some(Turn::In(_))) {
            self.join.work.shown = n;
        }
    }

    /// Next is 1 and Previous -1, round those that are in.
    pub(crate) fn join_step(&mut self, by: i32) {
        let there: Vec<usize> = self.join_turns().iter().enumerate().filter(|(_, t)| matches!(t, Turn::In(_))).map(|(n, _)| n).collect();
        let Some(at) = there.iter().position(|n| *n == self.join.work.shown) else {
            self.join.work.shown = there.first().copied().unwrap_or(0);
            return;
        };
        self.join.work.shown = there[(at as i32 + by).rem_euclid(there.len() as i32) as usize];
    }

    /// One has just come in: the first of them is shown.
    pub(crate) fn join_show_first(&mut self) {
        if self.join.work.stage == Stage::Options && self.join_shown().is_none() {
            self.join_step(0);
        }
    }

    /// Takes what is shown on to the edges it stops short of.
    pub(crate) fn join_fill(&mut self) -> Result<(), String> {
        let (looked, made) = self.join_shown().ok_or("Nothing is shown to fill")?;
        let filled = Box::new(looked.join.filled(made)?);
        if self.join.work.stage == Stage::Straight {
            self.join.work.straight = Some(filled);
            return Ok(());
        }
        let n = self.join.work.shown;
        self.join_put_turn(n, filled);
        Ok(())
    }

    /// Stands what is shown in the map as one thing, one undo step, and lets
    /// the sides go. Its number.
    pub(crate) fn join_keep_shown(&mut self) -> Result<u32, String> {
        let (looked, made) = self.join_shown().ok_or("Nothing is shown to keep")?;
        let (looked, made) = (looked.clone(), made.clone());
        let id = self.join_keep(&looked, &made)?;
        let who = (self.join.work.stage == Stage::Options).then(|| self.join_maker()).flatten();
        let name = self.structure_name(id)?;
        let work = &mut self.join.work;
        if let [Some(first), Some(second)] = work.sides.clone() {
            let words = if who.is_some() { work.words.clone() } else { String::new() };
            work.kept.insert(id, Kept { name, between: looked.join.names.clone(), words, who, sides: [first, second] });
        }
        self.join_leave();
        Ok(id)
    }

    /// What number `id` was made of, when it was made here.
    pub(crate) fn join_kept(&self, id: u32) -> Option<&Kept> {
        let kept = self.join.work.kept.get(&id)?;
        self.structure_name(id).is_ok_and(|name| name == kept.name).then_some(kept)
    }

    /// Puts the sides and the words of a kept one back in the tool's hand.
    pub(crate) fn join_again(&mut self, id: u32) -> Result<(), String> {
        let kept = self.join_kept(id).cloned().ok_or("What it was made of is not known any more")?;
        let work = &mut self.join.work;
        work.sides = kept.sides.map(Some);
        work.words = kept.words;
        work.changed();
        self.take_world_tool(crate::app::world_tool::WorldTool::Join)
    }

    /// Escape: one step back. What is being made is stopped, then what is
    /// shown goes out of the picture, and then the side picked last is let
    /// go. Options that were asked for are there to go back to.
    pub(crate) fn join_back(&mut self) {
        if self.join.work.stage == Stage::Options && self.join_is_working() {
            self.join_stop();
            if self.join_turns().iter().any(|t| matches!(t, Turn::In(_))) {
                return self.join_show_first();
            }
        }
        let work = &mut self.join.work;
        if std::mem::take(&mut work.stage) != Stage::Asking {
            work.straight = None;
            return;
        }
        let last = work.last;
        let side = if work.sides[last].is_some() { Some(last) } else { work.sides.iter().position(Option::is_some) };
        if let Some(n) = side {
            work.let_go(n);
        }
    }

    /// Lets all of it go: the options, the sides and the words.
    pub(crate) fn join_leave(&mut self) {
        let work = &mut self.join.work;
        work.sides = [None, None];
        work.words.clear();
        work.changed();
        self.join_forget();
    }
}

/// The parts of the tool that ask an assistant, which the browser has none
/// of (`web::gated`).
#[cfg(not(feature = "native"))]
impl App {
    pub(crate) fn join_turns(&self) -> &[Turn] {
        &[]
    }

    fn join_of_turns(&self) -> Option<&Arc<Looked>> {
        None
    }

    fn join_put_turn(&mut self, _: usize, _: Box<Made>) {}

    fn join_maker(&mut self) -> Option<String> {
        None
    }

    pub(crate) fn join_is_working(&self) -> bool {
        false
    }

    pub(crate) fn join_stop(&mut self) {}

    fn join_forget(&mut self) {}
}
