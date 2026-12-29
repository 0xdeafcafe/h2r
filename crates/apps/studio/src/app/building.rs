//! The Building tool (docs/apps/studio/building-tool.md, "In Studio"): a
//! building made of whole structures of the disc, offered as cards, pulled
//! longer or shorter in hand, and stood in the open level.
//!
//! What it makes is `building_chunks`'s, off the disc through
//! `level_read::chunks`. Everything that takes longer than a frame is a job of
//! one or more steps, one job at a time ([`job`]), run on a thread of its own
//! or, in the browser, in what a frame has over ([`work`]). The window takes
//! what is done in with [`App::poll_building`], and `building.*`
//! (`api::building`) waits for it. Standing one in the level is [`stand`]'s.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use building_chunks::card::Card;
use building_chunks::grow::Miss;
use building_chunks::{Check, Fit, Form, Frame, Handle, Held, Kind, Made, Part, Pulls, Puts, Shape, Step, Wish, footing, outline};
use building_kit::Style;
use hostfs::PathExt as _;
use level_read::chunks::Ready;
use level_read::side_by_side;
use scenario_edit::geometry::Vec3;
use structure_pack::Stand;

use super::App;
use super::flat_picture;
use super::map_pack::Picture;
use super::structure::StructureError::{self, Failed, Invalid, NoDocument, Refused};

/// The levels a style is made of, cut one at a time.
#[cfg(any(test, not(feature = "native")))]
pub(crate) mod cuts;
mod job;
pub(crate) mod rooms;
pub(crate) mod stand;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(feature = "native")]
pub(crate) mod work;
#[cfg(not(feature = "native"))]
#[path = "browser/building_work.rs"]
pub(crate) mod work;

pub(crate) use job::Progress;
use job::{Done, Ended, Say, Shown};
use rooms::{InRooms, Rooms};
use stand::Stood;
use work::Work;

/// Buildings offered unless asked otherwise, and at most.
pub(crate) const COUNT: usize = 12;
pub(crate) const MOST: usize = 48;
/// Seeds tried for them, and how many at a time between two looks at whether
/// to go on.
///
/// A page tries them one after the other in what its frames have over, so it
/// tries fewer.
const TRIES: usize = match (cfg!(test), cfg!(feature = "native")) {
    (true, _) => 96,
    (_, true) => 1500,
    (_, false) => 480,
};
const BATCH: usize = if cfg!(feature = "native") { 48 } else { 1 };
/// The best so far are shown after so many tries.
const FIRST_LOOKS: [usize; 3] = [48, 144, 336];
/// With none good after so many there will be none.
const HOPELESS: usize = if cfg!(feature = "native") { 240 } else { 60 };
/// What making an offer is called while it runs.
const MAKING: &str = "Making buildings";
/// What fits at a handle, at most.
const FITS: usize = 8;
/// A card's picture, and the two of what is in hand.
const CARD: [usize; 2] = [320, 200];
const LARGE: [usize; 2] = [560, 350];
/// Lines the ghost is drawn with.
const LINES: usize = 1600;
/// Steps kept for Undo: each holds a whole building.
const KEPT: usize = 40;
/// The style shown first, when the disc has it.
pub(crate) const FIRST: &str = "delta-stone";

/// What is asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Ask {
    pub seed: u64,
    pub count: usize,
    pub wish: Wish,
    /// Others that go on from this one.
    pub like: Option<Like>,
}

/// The building others are to be like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Like {
    /// A card of the last offer.
    Card(u32),
    /// The one in hand, as it is now.
    Hand,
    /// Of any style, in the shape of the one in hand. A card of these takes
    /// its place, under its name and where it stands.
    Shape,
}

/// One building offered.
pub(crate) struct Offered {
    /// Its number, which no other card has while Studio runs.
    pub id: u32,
    pub made: Made,
    /// The structure it began as.
    pub base: String,
    pub picture: Option<Arc<Picture>>,
    /// How far it turns, in degrees, to lie as the one whose shape it has.
    turn: f32,
}

/// The buildings offered last.
#[derive(Default)]
pub(crate) struct Offer {
    pub style: String,
    pub seed: u64,
    /// How many seeds were tried for them, and how many cards were asked for.
    pub tried: usize,
    pub asked: usize,
    pub cards: Vec<Offered>,
    ready: Option<Arc<Ready>>,
    /// The buildings a card takes the place of, each with how far it was
    /// turned already: the one whose shape was asked for, and the cards taken
    /// for it since.
    shape: Vec<(Arc<InHand>, f32)>,
}

/// A building in hand, with all that is shown of it. It never changes: a step
/// makes another.
pub(crate) struct InHand {
    pub held: Held,
    pub handles: Vec<Handle>,
    /// Its storeys, roof, openings and stairs.
    pub parts: Vec<Part>,
    pub checks: Vec<Check>,
    pub frame: Frame,
    /// Its lines, and the ways round it that meet the ground, as it stands:
    /// its middle over 0,0 and its front to +x.
    pub lines: Vec<[Vec3; 2]>,
    pub rims: Vec<Vec<Vec3>>,
    pub pads: Vec<Vec<Vec3>>,
    /// From before its front, and from higher up.
    pub pictures: [Option<Arc<Picture>>; 2],
    pub ready: Arc<Ready>,
}

/// A building in hand, made either way.
#[derive(Clone)]
pub(crate) enum Kept {
    /// Of whole structures.
    Whole(Arc<InHand>),
    /// Of single pieces, round rooms ([`rooms`]).
    Pieces(Arc<InRooms>),
}

impl Kept {
    fn is(&self, other: &Kept) -> bool {
        match (self, other) {
            (Kept::Whole(a), Kept::Whole(b)) => Arc::ptr_eq(a, b),
            (Kept::Pieces(a), Kept::Pieces(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    fn frame(&self) -> &Frame {
        match self {
            Kept::Whole(hand) => &hand.frame,
            Kept::Pieces(hand) => &hand.frame,
        }
    }

    /// Round what of it stands above the ground, its middle over 0,0 and its
    /// front to +x. None when nothing does.
    fn sphere(&self) -> Option<(Vec3, f32)> {
        let mass = match self {
            Kept::Whole(hand) => &hand.held.mass,
            Kept::Pieces(hand) => &hand.body.mass,
        };
        let ([low, high], _) = mass.standing()?;
        let across: Vec3 = std::array::from_fn(|k| high[k] - low[k]);
        let middle = std::array::from_fn(|k| (low[k] + high[k]) * 0.5);
        Some((self.frame().point(middle), across.iter().map(|d| d * d).sum::<f32>().sqrt() * 0.5))
    }

    /// Whether `next` can be this one changed: it goes where this one was.
    fn goes_on_as(&self, next: &Kept) -> bool {
        match (self, next) {
            (Kept::Whole(a), Kept::Whole(b)) => a.began_as() == b.began_as(),
            (Kept::Pieces(a), Kept::Pieces(b)) => a.building.style == b.building.style,
            _ => false,
        }
    }

    /// The ways round it that meet the ground, and those the ground runs
    /// through.
    fn meets(&self) -> [&[Vec<Vec3>]; 2] {
        match self {
            Kept::Whole(hand) => [&hand.rims, &hand.pads],
            Kept::Pieces(hand) => [&hand.rims, &hand.pads],
        }
    }

    /// Why it cannot stand in a level.
    pub(crate) fn wrong(&self) -> Option<String> {
        match self {
            Kept::Whole(hand) => hand.wrong(),
            Kept::Pieces(hand) => hand.wrong(),
        }
    }

    /// What its file says.
    fn text(&self) -> Result<String, StructureError> {
        match self {
            Kept::Whole(hand) => hand.form().to_yaml().map_err(|e| Failed(e.to_string())),
            Kept::Pieces(hand) => hand.building.to_yaml().map_err(|e| Failed(e.to_string())),
        }
    }
}

/// A building's file, of either kind.
pub(crate) enum Filed {
    Whole(Form),
    Pieces(building_rooms::Building),
}

/// What else fits at one handle, for one part, or in a wall.
pub(crate) struct Fitting {
    /// The id of the handle or part, or what [`added`] says.
    pub handle: String,
    pub list: Vec<(Fit, Option<Arc<Picture>>)>,
    of: Arc<InHand>,
}

/// What a building in hand is called, its file and its number in the map.
#[derive(Clone, Default, PartialEq)]
struct Names {
    name: String,
    file: Option<String>,
    stands: Option<u32>,
    /// Where its ghost was when another came in hand, for Undo.
    at: Option<Stand>,
}

/// Where the open map has a building of a file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Standing {
    pub id: u32,
    pub at: Stand,
    /// It is built as the file says now.
    pub as_is: bool,
}

/// One thing Undo takes back.
enum Past {
    /// Another building came in hand, with names of its own, or this one
    /// changed.
    Hand { from: Option<Kept>, to: Option<Kept>, names: Option<Box<[Names; 2]>> },
    /// One was stood in the level.
    Stood(Box<Stood>),
}

/// Whose structures a job works with.
enum Of {
    /// Those of a style; in the browser as many of its levels as are cut.
    Style(Style),
    /// Those a building's file names, of its style.
    #[cfg_attr(feature = "native", allow(dead_code, reason = "a disc's style is read whole"))]
    Form(Style, Form),
    /// The ones a building was made of.
    Ready(Arc<Ready>),
}

/// What goes into a wall, as a person and the socket name it.
pub(crate) fn added(puts: Puts) -> &'static str {
    match puts {
        Puts::Opening => "opening",
        Puts::Stairs => "stairs",
        Puts::Wall => "wall",
    }
}

/// What [`App::building_step`] does at a handle or to a part.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Move {
    /// Pull it out by so many notches, or in below 0.
    Pull(i32),
    /// Make a storey this high, in units.
    Height(f32),
    /// Take an opening or stairs away: the wall beside it goes on there.
    Close,
    /// Take what fits there by its place in the last [`Fitting`].
    Swap(usize),
}

#[derive(Default)]
pub(crate) struct BuildingTool {
    /// The style chosen; none before one was.
    style: Option<String>,
    /// The styles of the disc at hand, and the sources they were read from.
    styles: Option<(Vec<PathBuf>, Vec<Style>)>,
    /// The structures read last, and of which sources.
    ready: Option<(Vec<PathBuf>, Arc<Ready>)>,
    work: Option<Work>,
    /// Why the last job came to nothing.
    problem: Option<String>,
    offer: Offer,
    cards: u32,
    hand: Option<Kept>,
    /// Building from single pieces.
    pub(crate) rooms: Rooms,
    fitting: Option<Fitting>,
    /// What the next press on the building puts in its wall there.
    adding: Option<Puts>,
    past: Vec<Past>,
    undone: Vec<Past>,
    names: Names,
    /// Where it would stand: a ghost of it is drawn there.
    ghost: Option<Stand>,
    /// The ghost goes with the pointer: a press puts it down.
    carried: bool,
    /// It has just come in hand, and the camera has not gone to it.
    unseen: bool,
    /// What the level has of the one in hand, and where.
    stood: Option<(Kept, Stand)>,
    /// The number of the one in hand in the map, and where the map's list had
    /// it when last looked at.
    seen: Option<(u32, Stand)>,
    /// The map it was stood in last.
    map: Option<String>,
    placing: Option<stand::Placing>,
    /// The levels that are being cut for the style.
    #[cfg(not(feature = "native"))]
    cuts: cuts::Cuts,
    /// The building that was last made anew with more of its style.
    #[cfg(not(feature = "native"))]
    widened: std::sync::Weak<InHand>,
}

fn picture(size: [usize; 2], pane: &building_kit::picture::Pane) -> Shown {
    flat_picture::picture(size[0] as u32, size[1] as u32, pane.rgba())
}

/// A card's picture: as someone who stands before it sees it.
fn portrait(ready: &Ready, mass: &building_chunks::Mass, base: usize) -> Shown {
    let front = ready.styled.sources[base].front;
    picture(CARD, &Card { mass, front, colours: &ready.colours }.standing(CARD))
}

impl InHand {
    /// All that is shown of `held`.
    pub(crate) fn new(ready: &Arc<Ready>, held: Held) -> InHand {
        let styled = &ready.styled;
        let frame = styled.frame(&held);
        let card = Card { mass: &held.mass, front: frame.front, colours: &ready.colours };
        let seams: Vec<_> = held.seams.iter().filter(|s| s.block.is_none()).map(|s| (s.axis, s.at)).collect();
        let rings = |list: Vec<Vec<Vec3>>| -> Vec<Vec<Vec3>> {
            list.into_iter().map(|ring| ring.into_iter().map(|p| frame.point(p)).collect()).collect()
        };
        let foot = footing(&held.mass);
        InHand {
            handles: styled.handles(&held),
            parts: styled.parts(&held),
            checks: styled.checks(&held),
            frame,
            lines: outline(&held.mass, LINES).into_iter().map(|ends| ends.map(|p| frame.point(p))).collect(),
            rims: rings(foot.rims),
            pads: rings(foot.pads),
            pictures: [picture(LARGE, &card.standing(LARGE)), picture(LARGE, &card.above(LARGE, &seams))],
            ready: ready.clone(),
            held,
        }
    }

    /// The style and the structure it began as.
    fn began_as(&self) -> [&str; 2] {
        [&self.ready.style.key, &self.ready.styled.sources[self.held.base].key]
    }

    pub(crate) fn form(&self) -> Form {
        self.ready.styled.form_of(&self.held, &self.ready.style.key)
    }

    /// What was done to the game's own structure, in words.
    pub(crate) fn says(&self) -> Vec<String> {
        self.held.steps.iter().map(Step::says).collect()
    }

    /// The first thing wrong with it, in words.
    pub(crate) fn wrong(&self) -> Option<String> {
        let bad = self.checks.iter().find(|c| !c.ok)?;
        Some(format!("{}: {}", bad.name, bad.says))
    }

    /// What a person calls a handle: the side it is on as one faces the
    /// building.
    pub(crate) fn called(&self, handle: &Handle) -> String {
        if let Some((kind, n)) = handle.id.split_once('-').filter(|(kind, _)| matches!(*kind, "wing" | "joint")) {
            return format!("{} {n}", if kind == "wing" { "Wing" } else { "Open side" });
        }
        self.side(handle.out).into()
    }

    /// The side of the building that faces `out`, its own direction, as one
    /// faces the building.
    fn side(&self, out: Vec3) -> &'static str {
        let [x, y, z] = self.frame.vector(out);
        if z.abs() > x.abs().max(y.abs()) {
            if z > 0.0 { "Top" } else { "Foot" }
        } else if x.abs() >= y.abs() {
            if x > 0.0 { "Front" } else { "Back" }
        } else if y > 0.0 {
            "Right"
        } else {
            "Left"
        }
    }

    /// What a person calls a part.
    pub(crate) fn called_part(&self, part: &Part) -> String {
        let n = part.id.rsplit('-').next().unwrap_or_default();
        match (part.kind, &part.wall) {
            (Kind::Storey, _) => format!("Storey {n}"),
            (Kind::Roof, _) => "Roof".into(),
            (Kind::Stairs, _) => format!("Stairs {n}"),
            (Kind::Opening, Some(wall)) => format!("Opening {n}, {}", self.side(wall.out()).to_lowercase()),
            (Kind::Opening, None) => format!("Opening {n}"),
        }
    }

    /// What a person calls the handle or part `id`, or what goes in a wall.
    pub(crate) fn called_by(&self, id: &str) -> String {
        let handle = self.handles.iter().find(|h| h.id == id).map(|h| self.called(h));
        let part = || self.parts.iter().find(|p| p.id == id).map(|p| self.called_part(p));
        handle.or_else(part).unwrap_or_else(|| format!("New {id}"))
    }

    /// The edges of the box round a part, as the building stands.
    pub(crate) fn edges_of(&self, part: &Part) -> [[Vec3; 2]; 12] {
        let (low, high) = (part.block.low, part.block.high);
        let corner = |n: usize| self.frame.point(std::array::from_fn(|k| if n >> k & 1 == 0 { low[k] } else { high[k] }));
        std::array::from_fn(|i| {
            // Along `k`, from each of the four corners at its low end.
            let (k, n) = (i / 4, i % 4);
            let from = [(n & 1) << 1 | (n & 2) << 1, n & 1 | (n & 2) << 1, n][k];
            [corner(from), corner(from | 1 << k)]
        })
    }

    /// Every id a step can name.
    fn ids(&self) -> String {
        let handles = self.handles.iter().map(|h| h.id.as_str());
        handles.chain(self.parts.iter().map(|p| p.id.as_str())).collect::<Vec<_>>().join(", ")
    }

    /// Where a handle is and which way it is pulled, as the building stands.
    pub(crate) fn grip(&self, handle: &Handle) -> (Vec3, Vec3) {
        (self.frame.point(handle.at), self.frame.vector(handle.out))
    }
}

/// What a handle pulls, one of them and several.
fn part(pulls: Pulls) -> [&'static str; 2] {
    match pulls {
        Pulls::Bay => ["bay", "bays"],
        Pulls::Storey => ["storey", "storeys"],
        Pulls::Stretch => ["stretch of wall", "stretches of wall"],
        Pulls::Nothing | Pulls::Joint => ["", ""],
    }
}

/// What a pull of `times` at `handle` does, in words.
pub(crate) fn pulled(handle: &Handle, times: i32) -> String {
    let [one, many] = part(handle.pulls);
    let word = if times.abs() == 1 { one } else { many };
    match times {
        0 => "As it is".into(),
        1.. => format!("{times} more {word}"),
        _ => format!("{} {word} less", -times),
    }
}

/// `at` moved so that what a change left alone stays where it is, though the
/// middle of the building is elsewhere.
fn kept_still(at: Stand, from: &Frame, to: &Frame) -> Stand {
    let (a, b) = (from.point([0.0; 3]), to.point([0.0; 3]));
    let by = at.vector([a[0] - b[0], a[1] - b[1], 0.0]);
    Stand { at: [at.at[0] + by[0], at.at[1] + by[1], at.at[2]], ..at }
}

/// The way `[cos, sin]` points, in degrees.
fn degrees([c, s]: [f32; 2]) -> f32 {
    s.atan2(c).to_degrees()
}

/// The best `count` of `made`, each with how far it turns to lie as `shape`,
/// the building it is to have the shape of.
fn best_of(ready: &Ready, made: Vec<Made>, shape: Option<&InHand>, count: usize) -> Vec<(Made, f32)> {
    let Some(hand) = shape else {
        return ready.styled.best(made, count).into_iter().map(|m| (m, 0.0)).collect();
    };
    let near = ready.styled.nearest(made, &Shape::new(&hand.held.mass), count).into_iter();
    near.map(|(m, by)| {
        let front = ready.styled.sources[m.base].front;
        (m, degrees(front) - degrees(hand.frame.front) - degrees(by))
    })
    .collect()
}

/// Why none of the first `tried` came to anything, by what most of them
/// lacked.
fn why_none(missed: &BTreeMap<Miss, usize>, tried: usize) -> String {
    let most = missed.iter().max_by_key(|(_, count)| **count).map(|(miss, _)| *miss);
    let why = most.map_or("the style has no whole structures", Miss::says);
    format!("No whole building came of {tried} tries. Of most of them: {why}. Build it from single pieces instead")
}

/// Asks for one as large as `held`, with as many ways in.
fn as_large(held: &Held) -> Wish {
    let [x, y, z] = held.judged.size;
    Wish { long: Some(x.max(y)), wide: Some(x.min(y)), high: Some(z), openings: Some(held.judged.doors) }
}

/// Whether a file can be called `name`: `sources/<map>/<name>.building.yaml`.
pub(crate) fn is_name(name: &str) -> bool {
    let fine = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    !name.is_empty() && name.len() <= 48 && !name.starts_with('-') && name.chars().all(fine)
}

const SUFFIX: &str = ".building.yaml";

impl BuildingTool {
    /// The one in hand, when it is made of whole structures.
    pub(crate) fn hand(&self) -> Option<&Arc<InHand>> {
        match self.hand.as_ref()? {
            Kept::Whole(hand) => Some(hand),
            Kept::Pieces(_) => None,
        }
    }

    /// The one in hand, when it is made of single pieces.
    pub(crate) fn rooms(&self) -> Option<&Arc<InRooms>> {
        match self.hand.as_ref()? {
            Kept::Pieces(hand) => Some(hand),
            Kept::Whole(_) => None,
        }
    }

    /// The one in hand, made either way.
    pub(crate) fn held(&self) -> Option<&Kept> {
        self.hand.as_ref()
    }

    /// What its file is called.
    pub(crate) fn name(&self) -> &str {
        &self.names.name
    }

    pub(crate) fn rename(&mut self, name: String) {
        self.names.name = name;
    }

    pub(crate) fn offer(&self) -> &Offer {
        &self.offer
    }

    pub(crate) fn fitting(&self) -> Option<&Fitting> {
        self.fitting.as_ref()
    }

    /// How far the job that runs is.
    pub(crate) fn progress(&self) -> Option<Progress> {
        self.work.as_ref().map(Work::progress)
    }

    pub(crate) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// The style chosen.
    pub(crate) fn style(&self) -> Option<&str> {
        self.style.as_deref()
    }

    pub(crate) fn ghost(&self) -> Option<Stand> {
        self.ghost
    }

    /// What the next press on the building puts in its wall there.
    pub(crate) fn adding(&self) -> Option<Puts> {
        self.adding.filter(|_| !self.is_busy() && !self.is_carried())
    }

    pub(crate) fn add_next(&mut self, puts: Option<Puts>) {
        self.adding = puts;
    }

    /// Where the pointer has the ghost, or turned another way.
    pub(crate) fn set_ghost(&mut self, at: Option<Stand>) {
        self.ghost = at;
    }

    /// The middle and the size of one that has just come in hand and has a
    /// place, once: the camera goes there.
    pub(crate) fn first_seen(&mut self) -> Option<(Vec3, f32)> {
        let (at, hand) = (self.ghost?, self.hand.as_ref()?);
        if !std::mem::take(&mut self.unseen) {
            return None;
        }
        let (middle, radius) = hand.sphere()?;
        Some((at.point(middle), radius))
    }

    /// Whether the ghost goes with the pointer.
    pub(crate) fn is_carried(&self) -> bool {
        self.carried && self.hand.is_some()
    }

    /// Takes the ghost up, or puts it down where it is.
    pub(crate) fn carry(&mut self, on: bool) {
        self.carried = on || self.ghost.is_none();
    }

    /// Whether a job runs, or the map is being built with one: nothing can be
    /// pulled then.
    pub(crate) fn is_busy(&self) -> bool {
        self.work.is_some() || self.placing.is_some() || self.rooms.progress().is_some()
    }

    /// Whether the job that runs makes an offer: a card of it can be taken.
    pub(crate) fn is_offering(&self) -> bool {
        self.work.as_ref().is_some_and(|w| w.progress().doing == MAKING)
    }

    /// The level is being built with one, or without it.
    pub(crate) fn placing_now(&self) -> bool {
        self.placing.is_some()
    }

    /// Whether the level has the one in hand just as it is.
    pub(crate) fn is_as_it_stands(&self) -> bool {
        self.names.stands.is_some()
            && self.stood.as_ref().is_some_and(|(hand, at)| {
                self.ghost == Some(*at) && self.hand.as_ref().is_some_and(|now| now.is(hand))
            })
    }

    /// Its number in the map, once it stands there.
    pub(crate) fn stands(&self) -> Option<u32> {
        self.names.stands
    }

    /// The next placing stands another, and leaves the last where it is.
    pub(crate) fn stand_another(&mut self) {
        self.names.stands = None;
        self.stood = None;
        self.carried = true;
    }

    pub(crate) fn can_undo(&self) -> bool {
        !self.is_busy() && !self.past.is_empty()
    }

    pub(crate) fn can_redo(&self) -> bool {
        !self.is_busy() && !self.undone.is_empty()
    }

    /// What each step Undo (`undo`), or Redo, takes did, the next one first.
    pub(crate) fn steps(&self, undo: bool) -> impl Iterator<Item = &'static str> {
        let stack = if undo { &self.past } else { &self.undone };
        stack.iter().rev().map(|past| match past {
            Past::Stood(_) => "stand the building in the level",
            Past::Hand { names: Some(_), .. } => "take a building in hand",
            Past::Hand { to: None, .. } => "put the building down",
            Past::Hand { .. } => "change the building",
        })
    }

    fn remember(&mut self, past: Past) {
        self.past.push(past);
        if self.past.len() > KEPT {
            self.past.remove(0);
        }
        self.undone.clear();
    }

    /// Puts `hand` in hand, the ghost of it where the last one was.
    fn show(&mut self, hand: Option<Kept>) {
        if let (Some(at), Some(from), Some(to)) = (self.ghost, &self.hand, &hand)
            && from.goes_on_as(to)
        {
            self.ghost = Some(kept_still(at, from.frame(), to.frame()));
        }
        (self.fitting, self.adding) = (None, None);
        self.rooms.let_go();
        self.hand = hand;
    }

    /// Puts another building in hand, or this one changed: `names` when it
    /// is another.
    fn take(&mut self, hand: Kept, names: Option<Names>) {
        let to = Some(hand);
        let names = names.map(|new| {
            // One that is not in the level yet leaves its place to the next.
            let free = self.ghost.filter(|_| self.names.stands.is_none() && !self.carried);
            let old = Names { at: self.ghost, ..self.names.clone() };
            Box::new([old, Names { at: new.at.or(free), ..new }])
        });
        self.remember(Past::Hand { from: self.hand.clone(), to: to.clone(), names: names.clone() });
        self.show(to);
        if let Some([_, new]) = names.as_deref() {
            self.name_as(new.clone());
        }
    }

    /// `to` takes the place of `from` wherever that is kept, and is no step:
    /// it is the same building with more of its style read.
    fn swap(&mut self, from: &Kept, to: Kept) {
        if let Some((stood, _)) = self.stood.as_mut().filter(|(stood, _)| stood.is(from)) {
            *stood = to.clone();
        }
        if self.hand.as_ref().is_some_and(|now| now.is(from)) {
            self.show(Some(to));
        }
    }

    /// The one in hand is `names` from here on, its ghost where that has it.
    fn name_as(&mut self, names: Names) {
        self.ghost = names.at;
        self.carried = names.at.is_none();
        self.stood = None;
        self.names = names;
    }

    /// Takes in what a job ended with.
    fn finish(&mut self, ended: Result<Done, String>) {
        let done = match ended {
            Ok(done) => done,
            Err(why) => {
                self.problem = Some(why);
                return;
            }
        };
        match done {
            Done::Stopped => {}
            Done::Offer { ready, seed, tried, asked, cards, shape } => {
                let cards = cards.into_iter().map(|(made, picture, turn)| {
                    self.cards += 1;
                    let base = ready.styled.sources[made.base].key.clone();
                    Offered { id: self.cards, made, base, picture, turn }
                });
                let cards = cards.collect();
                let style = ready.style.key.clone();
                self.offer = Offer { style, seed, tried, asked, cards, ready: Some(ready), shape: shape.map(|of| (of, 0.0)).into_iter().collect() };
                if self.offer.cards.is_empty() {
                    self.problem = Some(format!("none of the {tried} tried is worth showing: ask for another size, or another seed"));
                }
            }
            Done::Opened { hand, name, file, standing } => {
                let (stands, at) = (standing.map(|s| s.id), standing.map(|s| s.at));
                self.take(Kept::Whole(Arc::new(*hand)), Some(Names { name, file, stands, at }));
                self.unseen = true;
                self.stood = standing.filter(|s| s.as_is).and_then(|s| Some((self.hand.clone()?, s.at)));
            }
            Done::Changed(hand) => self.take(Kept::Whole(Arc::new(*hand)), None),
            Done::Swapped { hand, by, turn } => {
                let at = self.ghost.map(|g| Stand { turn: (g.turn + by).rem_euclid(360.0), ..g });
                let (names, carried) = (Names { at, ..self.names.clone() }, self.carried);
                self.take(Kept::Whole(Arc::new(*hand)), Some(names));
                self.carried |= carried;
                self.offer.shape.extend(self.hand().cloned().map(|hand| (hand, turn)));
            }
            Done::Fits { of, handle, list } => {
                // Only while the same building is in hand.
                if self.hand().is_some_and(|h| Arc::ptr_eq(h, &of)) {
                    self.fitting = Some(Fitting { handle, list, of });
                }
            }
        }
    }

    /// Another level is about to be shown, `package` when it is one, or the
    /// same one again: the files and the numbers are the other map's.
    pub(super) fn left(&mut self, package: Option<&str>) {
        if package.is_some() && self.map.as_deref() == package {
            return;
        }
        (self.map, self.ghost) = (package.map(str::to_owned), None);
        (self.stood, self.carried) = (None, true);
        self.names = Names { name: std::mem::take(&mut self.names.name), ..Names::default() };
        for list in [&mut self.past, &mut self.undone] {
            list.retain(|p| matches!(p, Past::Hand { .. }));
            for past in list {
                if let Past::Hand { names: Some(names), .. } = past {
                    for n in names.iter_mut() {
                        (n.file, n.stands, n.at) = (None, None, None);
                    }
                }
            }
        }
    }

    /// Another map is called `map` now: the files and the numbers are not its.
    pub(super) fn forget(&mut self, map: &str) {
        if self.map.as_deref() == Some(map) {
            self.map = None;
            self.left(Some(map));
        }
    }

    fn free(&self) -> Result<(), StructureError> {
        match &self.work {
            Some(work) => Err(Refused(work.progress().said())),
            None if self.placing.is_some() => Err(Refused("the building is being built into the level".into())),
            None if self.rooms.progress().is_some() => Err(Refused(self.rooms.progress().unwrap_or_default().said())),
            None => Ok(()),
        }
    }

    fn in_hand(&self) -> Result<&Arc<InHand>, StructureError> {
        self.hand().ok_or_else(|| Refused("no building of whole structures is in hand: open a card or a file".into()))
    }

    fn card(&self, id: u32) -> Result<(&Offered, &Arc<Ready>), StructureError> {
        let card = self.offer.cards.iter().find(|c| c.id == id);
        card.zip(self.offer.ready.as_ref())
            .ok_or_else(|| Invalid(format!("card: there is no card {id} among those offered last")))
    }
}

#[cfg_attr(test, heard_macro::heard(looks(building_styles)))]
impl App {
    /// The styles of the disc at hand, the ones chosen by hand first.
    pub(crate) fn building_styles(&mut self) -> Result<Vec<Style>, StructureError> {
        let sources = self.halo2_sources();
        if let Some((of, styles)) = &self.building.styles
            && *of == sources
        {
            return Ok(styles.clone());
        }
        let styles = self.building_disc_styles()?;
        self.building.styles = Some((sources, styles.clone()));
        Ok(styles)
    }

    /// The style to build in: `key`, else the one chosen, else the first.
    fn building_style(&mut self, key: Option<&str>) -> Result<Style, StructureError> {
        let styles = self.building_styles()?;
        let key = key.or(self.building.style.as_deref());
        let found = match key {
            Some(key) => styles.iter().find(|s| s.key == key),
            None => styles.iter().find(|s| s.key == FIRST).or(styles.first()),
        };
        found.cloned().ok_or_else(|| match key {
            Some(key) => {
                let all: Vec<&str> = styles.iter().map(|s| s.key.as_str()).collect();
                Invalid(format!("style: this disc has no {key}, only {}", all.join(", ")))
            }
            None => NoDocument("this disc has no level whose structures are known".into()),
        })
    }

    /// Runs `job` with the structures of `of`, read off the disc first when
    /// they are not at hand.
    fn building_work(
        &mut self,
        of: Of,
        doing: &str,
        job: impl FnOnce(&Arc<Ready>, &Say) -> Result<Done, String> + Send + 'static,
    ) -> Result<(), StructureError> {
        let mut job = Some(job);
        self.building_steps(of, doing, move |ready, say| job.take().map(|job| job(ready, say)))
    }

    /// The same, of a job of many steps: `job` takes the next each time it is
    /// called, and answers what came of it all with the last.
    fn building_steps(
        &mut self,
        of: Of,
        doing: &str,
        job: impl FnMut(&Arc<Ready>, &Say) -> Option<Result<Done, String>> + Send + 'static,
    ) -> Result<(), StructureError> {
        self.building.free()?;
        if let Of::Style(style) | Of::Form(style, _) = &of {
            self.building.style = Some(style.key.clone());
        }
        let work = self.building_start(of, doing, Box::new(job))?;
        self.building.problem = None;
        self.building.work = Some(work);
        Ok(())
    }

    /// Makes many buildings of `style` and keeps the best as cards.
    pub(crate) fn building_offer(&mut self, style: Option<&str>, ask: Ask) -> Result<(), StructureError> {
        if ask.count == 0 || ask.count > MOST {
            return Err(Invalid(format!("count: from 1 to {MOST}, not {}", ask.count)));
        }
        let like = match ask.like {
            Some(Like::Card(id)) => {
                let (card, ready) = self.building.card(id)?;
                Some((card.made.base, card.made.steps.clone(), ready.clone()))
            }
            Some(Like::Hand) => {
                let hand = self.building.in_hand()?;
                Some((hand.held.base, hand.held.steps.clone(), hand.ready.clone()))
            }
            Some(Like::Shape) | None => None,
        };
        let shape = match ask.like {
            Some(Like::Shape) => Some(self.building.in_hand()?.clone()),
            _ => None,
        };
        let of = match &like {
            Some((.., ready)) => Of::Ready(ready.clone()),
            None => Of::Style(self.building_style(style)?),
        };
        // The window and the game go on meanwhile.
        let at_once = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).max(1);
        let first = ask.seed.wrapping_mul(TRIES as u64).wrapping_add(1);
        let wish = shape.as_ref().map_or(ask.wish, |hand| as_large(&hand.held));
        let (mut good, mut tried) = (Vec::new(), 0);
        let mut missed: BTreeMap<Miss, usize> = BTreeMap::new();
        let (mut best, mut pictures) = (None::<Vec<(Made, f32)>>, Vec::new());
        self.building_steps(of, MAKING, move |ready, say| {
            if say.stopped() {
                return Some(Ok(Done::Stopped));
            }
            // A style none of whose structures can be cut has nothing after
            // the last try that it had not after these.
            if good.is_empty() && tried >= HOPELESS {
                return Some(Err(why_none(&missed, tried)));
            }
            if tried < TRIES {
                say.at(tried, TRIES);
                let (from, count) = (first.wrapping_add(tried as u64), BATCH.min(TRIES - tried));
                let made = match &like {
                    Some((base, steps, _)) => ready.alike(from, count, (*base, &steps[..]), at_once),
                    None => ready.attempts(from, count, &wish, at_once),
                };
                for one in made {
                    match one {
                        Ok(made) => good.push(made),
                        Err(why) => *missed.entry(why).or_default() += 1,
                    }
                }
                tried += count;
                // The best so far are shown while the rest are tried.
                if FIRST_LOOKS.contains(&tried) && !good.is_empty() && shape.is_none() {
                    let best = ready.styled.best(good.clone(), ask.count);
                    let cards = side_by_side(at_once, best.len(), |i| portrait(ready, &best[i].mass, best[i].base));
                    let cards = best.into_iter().zip(cards).map(|(made, picture)| (made, picture, 0.0)).collect();
                    say.early(Done::Offer { ready: ready.clone(), seed: ask.seed, tried, asked: ask.count, cards, shape: None });
                }
                return None;
            }
            let best = best.get_or_insert_with(|| best_of(ready, std::mem::take(&mut good), shape.as_deref(), ask.count));
            if pictures.len() < best.len() {
                let (from, count) = (pictures.len(), BATCH.min(best.len() - pictures.len()));
                pictures.extend(side_by_side(at_once, count, |i| {
                    let (made, _) = &best[from + i];
                    portrait(ready, &made.mass, made.base)
                }));
                return None;
            }
            let cards = std::mem::take(best).into_iter().zip(std::mem::take(&mut pictures));
            let cards = cards.map(|((made, turn), picture)| (made, picture, turn)).collect();
            Some(Ok(Done::Offer { ready: ready.clone(), seed: ask.seed, tried, asked: ask.count, cards, shape: shape.clone() }))
        })
    }

    /// Ends the offer or the read under way: what it made is gone. False when
    /// nothing ran. The tool is free at once: a level being read off the disc
    /// takes many seconds, and nobody waits for the rest of it.
    pub(crate) fn building_stop(&mut self) -> bool {
        let Some(work) = self.building.work.take() else { return false };
        work.stop();
        true
    }

    /// Puts a card in hand. One in the shape of the building in hand takes
    /// its place.
    pub(crate) fn building_open_card(&mut self, id: u32) -> Result<(), StructureError> {
        let (card, ready) = self.building.card(id)?;
        // The rest of an offer is not waited for once one is chosen.
        let is_offering = self.building.is_offering();
        let (base, steps, turn, ready) = (card.made.base, card.made.steps.clone(), card.turn, ready.clone());
        if is_offering {
            self.building_stop();
        }
        let is_in_hand = |(of, _): &&(Arc<InHand>, f32)| self.building.hand().is_some_and(|now| Arc::ptr_eq(now, of));
        if let Some((_, had)) = self.building.offer.shape.iter().find(is_in_hand) {
            let by = turn - had;
            return self.building_work(Of::Ready(ready), "Changing the building", move |ready, _| {
                let held = ready.styled.hold(base, &steps).map_err(|e| e.to_string())?;
                Ok(Done::Swapped { hand: Box::new(InHand::new(ready, held)), by, turn })
            });
        }
        let name = self.building_free_name(&ready.style.key);
        self.building_work(Of::Ready(ready), "Opening the building", move |ready, _| {
            let held = ready.styled.hold(base, &steps).map_err(|e| e.to_string())?;
            Ok(Done::Opened { hand: Box::new(InHand::new(ready, held)), name, file: None, standing: None })
        })
    }

    /// Puts the open map's building `name` in hand.
    pub(crate) fn building_open_file(&mut self, name: &str) -> Result<(), StructureError> {
        let filed = self.building_read(name)?.1;
        let standing = self.building_standing(name, &filed);
        let form = match filed {
            Filed::Whole(form) => form,
            Filed::Pieces(own) => {
                let style = self.building_style(Some(&own.style))?;
                let names = Names {
                    name: name.to_owned(),
                    file: Some(name.to_owned()),
                    stands: standing.map(|s| s.id),
                    at: standing.map(|s| s.at),
                };
                return self.rooms_open(style, own, names, standing.is_some_and(|s| s.as_is));
            }
        };
        let style = self.building_style(Some(&form.style))?;
        let name = name.to_owned();
        self.building_work(Of::Form(style, form.clone()), "Opening the building", move |ready, _| {
            let held = ready.styled.hold_form(&form).map_err(|e| e.to_string())?;
            Ok(Done::Opened { hand: Box::new(InHand::new(ready, held)), file: Some(name.clone()), name, standing })
        })
    }

    /// Changes the building in hand at a handle or a part of it, or takes
    /// what fits there.
    pub(crate) fn building_step(&mut self, id: &str, does: Move) -> Result<(), StructureError> {
        self.building.free()?;
        let hand = self.building.in_hand()?.clone();
        let handle = hand.handles.iter().find(|h| h.id == id).cloned();
        let part = hand.parts.iter().find(|p| p.id == id).cloned();
        let fitting = self.building.fitting.as_ref().filter(|f| f.handle == id && Arc::ptr_eq(&f.of, &hand));
        if handle.is_none() && part.is_none() && fitting.is_none() {
            return Err(Invalid(format!("handle: the building has no {id}, only {}", hand.ids())));
        }
        let of = Of::Ready(hand.ready.clone());
        let doing = "Changing the building";
        match does {
            Move::Pull(0) => Err(Invalid("times: 1 or more adds, -1 or less takes away".into())),
            Move::Pull(times) => {
                let handle = handle.ok_or_else(|| Invalid(format!("times: {id} is not pulled")))?;
                self.building_work(of, doing, move |ready, _| {
                    let held = ready.styled.pull(&hand.held, &handle, times).map_err(|e| e.to_string())?;
                    Ok(Done::Changed(Box::new(InHand::new(ready, held))))
                })
            }
            Move::Height(high) => {
                let part = part.filter(|p| p.kind == Kind::Storey);
                let part = part.ok_or_else(|| Invalid(format!("height: {id} is not a storey")))?;
                self.building_work(of, doing, move |ready, _| {
                    let held = ready.styled.raise(&hand.held, &part, high).map_err(|e| e.to_string())?;
                    Ok(Done::Changed(Box::new(InHand::new(ready, held))))
                })
            }
            Move::Close => {
                let part = part.filter(|p| matches!(p.kind, Kind::Opening | Kind::Stairs));
                let part = part.ok_or_else(|| Invalid(format!("close: {id} is not an opening or stairs")))?;
                self.building_work(of, doing, move |ready, _| {
                    let held = ready.styled.close(&hand.held, &part).map_err(|e| e.to_string())?;
                    Ok(Done::Changed(Box::new(InHand::new(ready, held))))
                })
            }
            Move::Swap(n) => {
                let fitting = fitting.ok_or_else(|| Refused(format!("ask what fits at {id} first: building.fits")))?;
                let (fit, _) = fitting.list.get(n).ok_or_else(|| Invalid(format!("with: {} things fit there", fitting.list.len())))?;
                let held = fit.held.clone();
                self.building_work(of, doing, move |ready, _| Ok(Done::Changed(Box::new(InHand::new(ready, held)))))
            }
        }
    }

    /// Looks for what else fits at a handle or for a part.
    pub(crate) fn building_fits(&mut self, id: &str) -> Result<(), StructureError> {
        self.building.free()?;
        let hand = self.building.in_hand()?.clone();
        let handle = hand.handles.iter().find(|h| h.id == id).cloned();
        let part = hand.parts.iter().find(|p| p.id == id).cloned();
        match (handle, part) {
            (Some(handle), _) => self.look_for(id, hand, move |ready, held| ready.styled.fits(held, &handle, 1, FITS)),
            (None, Some(part)) if part.kind == Kind::Storey => {
                Err(Invalid(format!("handle: {id} is made higher or lower with building.step, and nothing else fits there")))
            }
            (None, Some(part)) => self.look_for(id, hand, move |ready, held| ready.styled.fits_for(held, &part, 1, FITS)),
            (None, None) => Err(Invalid(format!("handle: the building has no {id}, only {}", hand.ids()))),
        }
    }

    /// Looks for the openings or stairs that go in the wall of the building
    /// in hand at `at`, with its middle over 0,0 and its front to +x.
    pub(crate) fn building_adds(&mut self, at: Vec3, puts: Puts) -> Result<(), StructureError> {
        self.building.free()?;
        let hand = self.building.in_hand()?.clone();
        let wall = hand.ready.styled.wall_at(&hand.held, hand.frame.own(at));
        let wall = wall.ok_or_else(|| Invalid("at: the building has no straight wall there".into()))?;
        self.look_for(added(puts), hand, move |ready, held| ready.styled.fits_on(held, &wall, puts, FITS))
    }

    /// Runs `find` on `hand`, and draws what it gives.
    fn look_for(
        &mut self,
        id: &str,
        hand: Arc<InHand>,
        find: impl FnOnce(&Ready, &Held) -> Vec<Fit> + Send + 'static,
    ) -> Result<(), StructureError> {
        let handle = id.to_owned();
        self.building_work(Of::Ready(hand.ready.clone()), "Looking for what fits", move |ready, _| {
            let list = find(ready, &hand.held).into_iter().map(|fit| {
                let picture = portrait(ready, &fit.held.mass, fit.held.base);
                (fit, picture)
            });
            let list = list.collect();
            Ok(Done::Fits { of: hand.clone(), handle, list })
        })
    }

    /// Undo and Redo: a step of the building in hand, or a placing.
    pub(crate) fn building_undo_redo(&mut self, undo: bool) -> Result<(), StructureError> {
        self.building.free()?;
        let list = if undo { &mut self.building.past } else { &mut self.building.undone };
        let word = if undo { "undo" } else { "redo" };
        let past = list.pop().ok_or_else(|| Refused(format!("nothing to {word} in the building")))?;
        match past {
            Past::Hand { from, to, names } => {
                let hand = if undo { &from } else { &to }.clone();
                self.building.show(hand);
                if let Some(names) = &names {
                    self.building.name_as(names[usize::from(!undo)].clone());
                }
                let list = if undo { &mut self.building.undone } else { &mut self.building.past };
                list.push(Past::Hand { from, to, names });
                self.rooms_stepped();
                Ok(())
            }
            Past::Stood(stood) => self.building_stand_again(stood, undo),
        }
    }

    /// Takes a finished job in, each frame.
    pub(crate) fn poll_building(&mut self) {
        self.follow_standing();
        self.poll_rooms();
        if let Some(early) = self.building.work.as_ref().and_then(Work::early) {
            self.building.finish(Ok(early));
        }
        let ended = self.building_turn();
        self.building_ended(ended);
    }

    fn building_ended(&mut self, ended: Option<Ended>) {
        let Some((ready, ended)) = ended else { return };
        self.building.work = None;
        if let Some(ready) = ready {
            for note in &ready.notes {
                self.info(format!("buildings: {note}"));
            }
            self.building.ready = Some((self.halo2_sources(), ready));
        }
        if let Err(why) = &ended {
            self.info(format!("the building: {why}"));
        }
        self.building.finish(ended);
    }

    /// The folder of the open package's building files.
    #[cfg(feature = "native")]
    fn building_dir(&self) -> Result<PathBuf, StructureError> {
        let name = self.opened_package().ok_or_else(|| NoDocument("no package is open to keep a building in".into()))?;
        Ok(self.structure_package_dir(name)?.join("sources").join(name))
    }

    /// The folder of the open map's building files: a map's own that was made
    /// here, else Unsorted's, beside its ground.
    #[cfg(not(feature = "native"))]
    fn building_dir(&self) -> Result<PathBuf, StructureError> {
        use super::{package_doc, patch_store::SCRATCH};
        if let Some(name) = self.opened_package() {
            return Ok(self.structure_package_dir(name)?.join("sources").join(name));
        }
        let map = self.session.map_name().ok_or_else(|| NoDocument("no level is open to keep a building of".into()))?;
        let dir = package_doc::local_dir(&self.data_root(), SCRATCH).map_err(|e| NoDocument(e.to_string()))?;
        Ok(dir.join("sources").join(map))
    }

    /// The buildings the open package has, by name.
    pub(crate) fn building_files(&self) -> Vec<String> {
        let Ok(dir) = self.building_dir() else { return Vec::new() };
        let read = hostfs::read_dir(dir).into_iter().flatten().flatten();
        let name = |e: hostfs::DirEntry| Some(e.file_name().to_str()?.strip_suffix(SUFFIX)?.to_owned());
        let mut out: Vec<String> = read.filter_map(name).collect();
        out.sort_unstable();
        out
    }

    /// The file of the open package's building `name`, as it was read.
    pub(crate) fn building_read(&self, name: &str) -> Result<(PathBuf, Filed), StructureError> {
        if !is_name(name) {
            return Err(Invalid(format!("file: {name:?} is not a building's name")));
        }
        let at = self.building_dir()?.join(format!("{name}{SUFFIX}"));
        let text = hostfs::read_to_string(&at).map_err(|e| NoDocument(format!("{}: {e}", at.display())))?;
        let broken = |why: String| Failed(format!("{}: {why}", at.display()));
        let filed = if building_rooms::Building::is_one(&text) {
            Filed::Pieces(building_rooms::Building::parse(&text).map_err(|e| broken(e.to_string()))?)
        } else {
            Filed::Whole(Form::parse(&text).map_err(|e| broken(e.to_string()))?)
        };
        Ok((at, filed))
    }

    /// A name no building of the open package has.
    fn building_free_name(&self, style: &str) -> String {
        let had = self.building_files();
        let mut n = 1;
        loop {
            let name = format!("{style}-{n}").to_ascii_lowercase().replace('_', "-");
            if !had.contains(&name) {
                return name;
            }
            n += 1;
        }
    }

    /// Writes the building in hand to `sources/<map>/<name>.building.yaml` of
    /// the open package. Another building's file is only written over with
    /// `replace`.
    pub(crate) fn building_save(&mut self, name: Option<&str>, replace: bool) -> Result<PathBuf, StructureError> {
        let hand = self.building.held().cloned();
        let hand = hand.ok_or_else(|| Refused("no building is in hand: open a card or a file".into()))?;
        let name = name.unwrap_or(&self.building.names.name).to_owned();
        if !is_name(&name) {
            return Err(Invalid(format!("name: small letters, digits and dashes, not {name:?}")));
        }
        // Unsorted is made by its first file.
        #[cfg(not(feature = "native"))]
        if self.opened_package().is_none() {
            self.save_package(None).map_err(Failed)?;
        }
        let dir = self.building_dir()?;
        let at = dir.join(format!("{name}{SUFFIX}"));
        if at.fs_exists() && !replace && self.building.names.file.as_ref() != Some(&name) {
            return Err(Refused(format!("the map has a building {name} already: give another name, or replace it")));
        }
        let text = hand.text()?;
        hostfs::create_dir_all(&dir)
            .and_then(|()| content::store::write_atomic(&at, text.as_bytes()))
            .map_err(|e| Failed(format!("{}: {e}", at.display())))?;
        self.building.names.file = Some(name.clone());
        self.building.names.name = name;
        Ok(at)
    }
}
