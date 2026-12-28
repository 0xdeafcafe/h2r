//! Creatures (docs/apps/studio/creatures.md): the open level's flocks and
//! herds, what is selected of them, what a press on the picture puts down,
//! and the commands the tool, the viewport and `creature.*` share.
//!
//! The document is the session's (`scenario_edit::Session::flocks`): every
//! command is one step of the map's own undo, and a drag is one step until
//! [`CreatureAction::EndGesture`]. [`file`] keeps them in the level's
//! package, [`life`] has them go about in the World, by [`steer`].

use ::content::creatures_doc::{CREATURE, Flock, MANNERS, MOST, Manner, N, Rule, Sink, Source};
use scenario_edit::geometry::Vec3;
use scenario_edit::volumes::Frame;

use super::encounters::{Refusal, fresh_name};
use super::interact::asset_tag;
use super::tag_tree::leaf;
use super::{App, rendered_bsp};
use crate::viewport::desk::Desk;

pub mod file;
pub mod life;
pub mod steer;

use steer::Body;

/// How tall the area of a new flock is, over the ground: of what flies, and
/// of what walks.
const TALL: [f32; 2] = [8.0, 4.0];
/// The least an area is across, so that a press alone gives one with room.
const ACROSS: f32 = 6.0;
/// The speed a creature is given in the preview when its tag has none:
/// what walks takes its speed from elsewhere.
const WALKS: f32 = 0.6;
/// Where in a creature's tag the numbers of its body are.
const PHYSICS_FLAGS: u32 = 0xd4;
const FLIES: u32 = 0x10;
const SPEED: u32 = 0x14c;
const QUICKENS: u32 = 0x154;
const TURN: u32 = 0x15c;

/// A part of the level's flocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    Flock(usize),
    /// Where some of it come in: the flock, and which.
    Source(usize, usize),
    /// Where some of it go.
    Sink(usize, usize),
}

impl Pick {
    pub fn flock(self) -> usize {
        match self {
            Pick::Flock(f) | Pick::Source(f, _) | Pick::Sink(f, _) => f,
        }
    }

    pub fn kind(self) -> &'static str {
        match self {
            Pick::Flock(_) => "flock",
            Pick::Source(..) => "source",
            Pick::Sink(..) => "sink",
        }
    }

    /// Where it stands: a flock has no place of its own.
    pub fn place(self, flocks: &[Flock]) -> Option<Vec3> {
        let flock = flocks.get(self.flock())?;
        match self {
            Pick::Flock(_) => None,
            Pick::Source(_, n) => flock.sources.get(n).map(|s| s.at),
            Pick::Sink(_, n) => flock.sinks.get(n).map(|s| s.at),
        }
    }

    fn is_there(self, flocks: &[Flock]) -> bool {
        match self {
            Pick::Flock(f) => f < flocks.len(),
            _ => self.place(flocks).is_some(),
        }
    }
}

/// What a press on the level puts down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Put {
    /// A flock, with the area a drag draws.
    #[default]
    Flock,
    /// A place the selected flock comes from.
    Source,
    /// A place it goes to.
    Sink,
    /// The selected flock's area, drawn anew.
    Area,
}

impl Put {
    pub const ALL: [Put; 4] = [Put::Flock, Put::Source, Put::Sink, Put::Area];

    pub fn id(self) -> &'static str {
        match self {
            Put::Flock => "flock",
            Put::Source => "source",
            Put::Sink => "sink",
            Put::Area => "area",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }
}

/// The Creature tool's state.
pub struct CreaturesTool {
    pub selected: Option<Pick>,
    pub placing: Option<Put>,
    /// What a new flock is of, `crea:<path>`. None: the level's first.
    pub creature: Option<String>,
    /// How a new flock goes about. None: by whether its creature flies.
    pub manner: Option<&'static Manner>,
    /// The tool is in hand.
    pub on: bool,
    /// The preview moves while the tool is in hand. Else it stands.
    pub moving: bool,
    /// Draw one example flight for the selected flock.
    pub show_flight: bool,
    pub life: life::Life,
    /// The picture draws the creatures: a mark stands only for one whose
    /// model the open map has not got.
    pub drawn: bool,
    /// The flocks the last play copy was made with.
    copied: Option<Vec<Flock>>,
    /// The merge key of the drag in progress.
    gesture: Option<u64>,
    /// The world the selection was made in: a new map clears it.
    world: Option<u64>,
}

impl Default for CreaturesTool {
    fn default() -> Self {
        Self {
            selected: None,
            placing: Some(Put::Flock),
            creature: None,
            manner: None,
            on: false,
            moving: true,
            show_flight: false,
            life: life::Life::default(),
            drawn: false,
            copied: None,
            gesture: None,
            world: None,
        }
    }
}

/// One thing changed of a flock.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Name(String),
    /// `crea:<path>`: of the map, or of another, which it is brought from.
    Creature(String),
    Count([i16; 2]),
    Flag(u16, bool),
    Number(N, f32),
    Rule(Rule, bool),
    /// All its numbers but its sizes.
    Manner(&'static Manner),
    /// Where source `.0` is, and what it is like.
    Source(usize, Source),
    Sink(usize, Sink),
    Structure(i16),
    /// It stays in trigger volume `.0`, or in none.
    Area(Option<usize>),
}

impl Change {
    fn label(&self) -> String {
        match self {
            Change::Name(_) => "Name flock".into(),
            Change::Creature(_) => "Flock's creature".into(),
            Change::Count(_) => "Flock's number".into(),
            Change::Flag(..) => "Flock's switch".into(),
            Change::Number(n, _) => format!("Flock: {}", n.is().name.to_lowercase()),
            Change::Rule(r, on) => format!("{} {}", if *on { "Flock:" } else { "Flock without:" }, r.name().to_lowercase()),
            Change::Manner(m) => format!("Flock goes about as {}", m.name.to_lowercase()),
            Change::Source(..) => "Where a flock comes from".into(),
            Change::Sink(..) => "Where a flock goes".into(),
            Change::Structure(_) => "Flock's structure".into(),
            Change::Area(_) => "Flock's area".into(),
        }
    }
}

/// A command of the Creature tool.
#[derive(Clone, Debug, PartialEq)]
pub enum CreatureAction {
    Select(Option<Pick>),
    Arm(Option<Put>),
    /// What new flocks are of, and how they go about.
    Hold { creature: Option<String>, manner: Option<&'static Manner> },
    /// A flock of what is held, with one place it comes from in the middle
    /// of `area`: on the level's ground, as a drag drew it.
    Add { name: Option<String>, area: Frame },
    AddSource { flock: usize, source: Source },
    AddSink { flock: usize, sink: Sink },
    /// Its area takes this box.
    Area { flock: usize, frame: Frame, drag: bool },
    Change { flock: usize, change: Change, drag: bool },
    EndGesture,
    Remove(Pick),
    /// A flock like it, with its own area beside it.
    Copy(usize),
    /// Bring the camera round to it.
    Frame(Pick),
    Moving(bool),
}

/// A creature a flock can be of.
#[derive(Clone, Debug, PartialEq)]
pub struct Species {
    /// `crea:<path>`, as a flock has it.
    pub id: String,
    pub name: String,
    /// The open map holds it. Else it is one to come from another.
    pub here: bool,
    /// None for one whose tag the open map has not got.
    pub body: Option<Body>,
}

impl Species {
    /// What the palettes and the pictures call it.
    pub fn asset(&self) -> String {
        format!("tag:{}", self.id)
    }
}

/// `red_deer` as people write it: `Red deer`.
pub fn plain(path: &str) -> String {
    let name = leaf(path).replace(['_', '-'], " ");
    let mut letters = name.trim().chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
}

/// How tall the area of a flock is made, over the ground.
pub fn tall(flies: bool) -> f32 {
    TALL[usize::from(!flies)]
}

/// `area` as tall as `flies` wants and no narrower than [`ACROSS`], where
/// the new flock comes in, and how far round there.
fn room(mut area: Frame, flies: bool) -> (Frame, Vec3, f32) {
    let grow: [f32; 2] = std::array::from_fn(|k| (ACROSS - area.size[k]).max(0.0));
    if let Some(axes) = area.axes() {
        for k in 0..2 {
            for (o, a) in area.origin.iter_mut().zip(axes[k]) {
                *o -= a * grow[k] * 0.5;
            }
            area.size[k] += grow[k];
        }
    }
    area.size[2] = area.size[2].max(tall(flies));
    let middle = area.center().unwrap_or(area.origin);
    let side = area.size[0].min(area.size[1]);
    if flies {
        (area, middle, side.min(area.size[2]) * 0.25)
    } else {
        // On the ground: the lowest of the area.
        (area, [middle[0], middle[1], area.origin[2]], side * 0.25)
    }
}

impl CreaturesTool {
    /// Clear the flight trails and restart the preview from its usual seeds.
    /// The play or pause switch keeps its current state.
    pub fn restart(&mut self) {
        self.life.restart();
    }

    pub fn in_gesture(&self) -> bool {
        self.gesture.is_some()
    }

    /// Whether they go about on the picture now.
    pub fn moves(&self) -> bool {
        self.on && self.moving
    }
}

impl Desk<'_> {
    /// What is selected of the flocks, while it is there.
    pub(crate) fn creature_selected(&self) -> Option<Pick> {
        let pick = self.creatures.selected?;
        (self.creatures.world == Some(self.session.world_rev()) && pick.is_there(self.session.flocks())).then_some(pick)
    }

    /// What is selected while the tool is in hand: the keys that go to it
    /// and take it out go by it.
    pub(crate) fn creature_in_hand(&self) -> Option<Pick> {
        self.creature_selected().filter(|_| self.creatures.on)
    }

    /// The box flock `index` stays in.
    pub(crate) fn flock_frame(&self, index: usize) -> Option<Frame> {
        flock_frame(self.session, index)
    }
}

/// The box flock `index` of the open map stays in. None for one with no
/// area, and for an area that moves with an object.
pub fn flock_frame(session: &scenario_edit::Session, index: usize) -> Option<Frame> {
    let area = usize::try_from(session.flocks().get(index)?.area).ok()?;
    let volume = session.volumes()?.triggers.get(area)?;
    volume.in_world().then_some(volume.frame)
}

impl App {
    /// The tool came into the hand, or went.
    pub(super) fn creatures_in_hand(&mut self, on: bool) {
        if !on {
            self.creature_end_gesture();
            self.creatures.life.rest();
        } else if !self.creatures.on {
            self.creatures.placing = Some(Put::Flock);
        }
        self.creatures.on = on;
    }

    pub(crate) fn run_creature(&mut self, action: CreatureAction) {
        if let Err(why) = self.creature_apply(action) {
            self.error(format!("Creatures: {}", why.message()));
        }
    }

    /// Why the open map's flocks cannot be changed.
    pub fn creatures_off(&self) -> Option<String> {
        let Some(s) = self.session.scenario() else { return Some("Open a level first".into()) };
        if let Some(why) = s.flocks_error() {
            return Some(format!("The level's flocks could not be read: {why}"));
        }
        if !self.kept_in_package() {
            return Some("Creatures are kept in a package, and this map is saved as a file of its own".into());
        }
        self.level_file.creatures.unread.as_deref().map(|why| {
            format!("The creatures saved for this level did not open ({why}), so what is changed here could not be saved over them")
        })
    }

    /// What keeps flock `index` from doing what it says in the game.
    pub fn flock_faults(&self, index: usize) -> Vec<&'static str> {
        let flocks = self.session.flocks();
        let Some(flock) = flocks.get(index) else { return Vec::new() };
        let mut out = flock.faults(self.session.volumes().map_or(0, |v| v.triggers.len()));
        if flocks[..index].iter().filter(|f| f.bsp == flock.bsp).count() >= MOST {
            out.push("Its structure has ten flocks before it, and the game runs no more than that");
        }
        out
    }

    /// The creatures of the open map, and those to come it names, by name.
    pub fn species(&self) -> Vec<Species> {
        let mut out: Vec<Species> = self
            .tags
            .tags()
            .iter()
            .filter(|t| t.group.0 == *b"crea")
            .map(|t| Species { id: format!("{CREATURE}{}", t.name), name: plain(&t.name), here: true, body: self.read_body(t.id) })
            .collect();
        #[cfg(feature = "native")]
        for c in self.brought().filter(|c| c.key.group.0 == *b"crea") {
            out.push(Species { id: format!("{CREATURE}{}", c.key.path), name: plain(&c.key.path), here: false, body: None });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        out
    }

    fn read_body(&self, id: map::TagId) -> Option<Body> {
        let t = self.tags.tag(id).filter(|t| t.address != 0)?;
        let word = |at: u32| -> Option<[u8; 4]> { self.tags.read(id, t.address + at, 4)?.try_into().ok() };
        let number = |at: u32, none: f32| -> Option<f32> {
            let v = f32::from_le_bytes(word(at)?);
            Some(if v.is_finite() && v > 0.0 { v } else { none })
        };
        let flies = u32::from_le_bytes(word(PHYSICS_FLAGS)?) & FLIES != 0;
        let speed = number(SPEED, if flies { 2.0 } else { WALKS })?;
        Some(Body { flies, speed, turn: number(TURN, 2.0)?, quickens: number(QUICKENS, speed * 2.0)? })
    }

    /// The body of creature `id`, `crea:<path>`. One the open map has not
    /// got flies: most do.
    pub fn creature_body(&self, id: &str) -> Body {
        let held = asset_tag(&self.tags, id).ok().and_then(|t| self.read_body(t.id));
        held.unwrap_or(Body { flies: true, speed: 2.0, turn: 2.0, quickens: 4.0 })
    }

    /// What a new flock is of.
    pub fn creature_held(&self) -> Option<String> {
        self.creatures.creature.clone().or_else(|| self.species().into_iter().next().map(|s| s.id))
    }

    /// How a new flock of `creature` goes about.
    pub fn manner_held(&self, creature: &str) -> &'static Manner {
        let all: &'static [Manner] = &MANNERS;
        self.creatures.manner.unwrap_or_else(|| if self.creature_body(creature).flies { &all[0] } else { &all[2] })
    }

    /// `creature` as a flock names it, brought in from the map that has it
    /// when this one has not.
    fn creature_known(&mut self, creature: &str) -> Result<String, Refusal> {
        let id = creature.strip_prefix("tag:").unwrap_or(creature).replace('/', "\\");
        if !id.starts_with(CREATURE) || id.len() == CREATURE.len() {
            return Err(Refusal::Params(format!("{creature} is no creature: crea:<path>")));
        }
        #[cfg(feature = "native")]
        self.bring_named(&format!("tag:{id}")).map_err(Refusal::Refused)?;
        #[cfg(not(feature = "native"))]
        if asset_tag(&self.tags, &id).is_err() {
            let name = plain(&id);
            return Err(Refusal::Refused(format!("{name} is not in this level, and a page brings no creature in from another")));
        }
        Ok(id)
    }

    /// The structure `at` is in, 0 where none says so.
    fn structure_at(&mut self, at: Vec3) -> i16 {
        let list = self.scenario_bsps();
        let held = list.iter().find(|b| b.bounds.is_some_and(|b| rendered_bsp::inside(b, at)));
        held.and_then(|b| i16::try_from(b.index).ok()).unwrap_or(0)
    }

    /// Run `action`. Answers what it made or selected, if anything.
    pub fn creature_apply(&mut self, action: CreatureAction) -> Result<Option<Pick>, Refusal> {
        let world = Some(self.session.world_rev());
        if self.creatures.world != world {
            self.creatures.world = world;
            self.creatures.selected = None;
            self.creatures.gesture = None;
            self.creatures.creature = None;
        }
        match &action {
            CreatureAction::Arm(put) => {
                self.creatures.placing = *put;
                return Ok(None);
            }
            CreatureAction::Moving(on) => {
                if self.creatures.moving != *on {
                    self.creatures.moving = *on;
                    self.creatures.life.reset_clock();
                }
                return Ok(None);
            }
            CreatureAction::EndGesture => {
                self.creature_end_gesture();
                return Ok(None);
            }
            _ => {}
        }
        // Looking is no change.
        let looks = matches!(action, CreatureAction::Select(_) | CreatureAction::Frame(_));
        if let Some(why) = self.creatures_off().filter(|_| !looks) {
            return Err(Refusal::Refused(why));
        }
        self.sync_tags();
        let drags = matches!(action, CreatureAction::Change { drag: true, .. } | CreatureAction::Area { drag: true, .. });
        let merge = if drags {
            Some(match self.creatures.gesture {
                Some(key) => key,
                None => *self.creatures.gesture.insert(self.session.new_key()),
            })
        } else {
            self.creature_end_gesture();
            None
        };
        let here = |app: &App, pick: Pick| {
            if pick.is_there(app.session.flocks()) { Ok(()) } else { Err(Refusal::Params(format!("no {} there", pick.kind()))) }
        };
        let made = match action {
            CreatureAction::Select(pick) => {
                if let Some(p) = pick {
                    here(self, p)?;
                }
                pick
            }
            CreatureAction::Hold { creature, manner } => {
                if let Some(creature) = creature {
                    self.creatures.creature = Some(self.creature_known(&creature)?);
                }
                self.creatures.manner = manner.or(self.creatures.manner);
                return Ok(self.creatures.selected);
            }
            CreatureAction::Add { name, area } => Some(Pick::Flock(self.creature_add(name, area)?)),
            CreatureAction::AddSource { flock, source } => {
                here(self, Pick::Flock(flock))?;
                let n = self.session.edit_flocks("Add where a flock comes from", None, |all| {
                    all[flock].sources.push(source);
                    Ok(all[flock].sources.len() - 1)
                })?;
                Some(Pick::Source(flock, n))
            }
            CreatureAction::AddSink { flock, sink } => {
                here(self, Pick::Flock(flock))?;
                let n = self.session.edit_flocks("Add where a flock goes", None, |all| {
                    let flock = &mut all[flock];
                    flock.sinks.push(sink);
                    // An end nothing makes for would do nothing.
                    if !flock.has(Rule::Sink) {
                        flock.rule(Rule::Sink, true);
                    }
                    Ok(flock.sinks.len() - 1)
                })?;
                Some(Pick::Sink(flock, n))
            }
            CreatureAction::Area { flock, frame, .. } => {
                here(self, Pick::Flock(flock))?;
                self.session.flock_area(flock, &frame, merge)?;
                self.creatures.life.clear_flight(flock);
                Some(Pick::Flock(flock))
            }
            CreatureAction::Change { flock, change, .. } => {
                here(self, Pick::Flock(flock))?;
                self.creature_change(flock, change, merge)?;
                self.creatures.life.clear_flight(flock);
                return Ok(self.creatures.selected);
            }
            CreatureAction::Remove(pick) => {
                here(self, pick)?;
                let label = match pick {
                    Pick::Flock(_) => "Remove flock",
                    Pick::Source(..) => "Remove where a flock comes from",
                    Pick::Sink(..) => "Remove where a flock goes",
                };
                self.session.edit_flocks(label, None, |all| {
                    match pick {
                        Pick::Flock(f) => drop(all.remove(f)),
                        Pick::Source(f, n) => drop(all[f].sources.remove(n)),
                        Pick::Sink(f, n) => drop(all[f].sinks.remove(n)),
                    }
                    Ok(())
                })?;
                (!matches!(pick, Pick::Flock(_))).then_some(Pick::Flock(pick.flock()))
            }
            CreatureAction::Copy(flock) => {
                here(self, Pick::Flock(flock))?;
                Some(Pick::Flock(self.creature_copy(flock)?))
            }
            CreatureAction::Frame(pick) => {
                here(self, pick)?;
                let at = self.creature_point(pick).ok_or_else(|| Refusal::Refused("it has no place in the level yet".into()))?;
                self.session.camera_mut().target = at;
                return Ok(Some(pick));
            }
            CreatureAction::Arm(_) | CreatureAction::Moving(_) | CreatureAction::EndGesture => None,
        };
        self.creatures.selected = made;
        Ok(made)
    }

    /// Where the camera goes for `pick`: a flock's area, else where the
    /// first of it come in.
    pub fn creature_point(&self, pick: Pick) -> Option<Vec3> {
        let flocks = self.session.flocks();
        let first = || Pick::Source(pick.flock(), 0).place(flocks).or_else(|| Pick::Sink(pick.flock(), 0).place(flocks));
        pick.place(flocks).or_else(|| flock_frame(&self.session, pick.flock())?.center()).or_else(first)
    }

    fn creature_add(&mut self, name: Option<String>, area: Frame) -> Result<usize, Refusal> {
        let creature = self
            .creature_held()
            .ok_or_else(|| Refusal::Refused("pick a creature first: this map has none of its own, so it comes from another".into()))?;
        let creature = self.creature_known(&creature)?;
        let manner = self.manner_held(&creature);
        let flies = self.creature_body(&creature).flies;
        let (area, at, radius) = room(area, flies);
        let taken = self.session.flocks().iter().map(|f| f.name.clone());
        let word: String = leaf(&creature).chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(24).collect();
        let name = name.unwrap_or_else(|| fresh_name(if word.is_empty() { "flock" } else { &word }, taken));
        let mut flock = Flock {
            name,
            creature,
            bsp: self.structure_at(at),
            count: manner.count,
            sources: vec![Source { at, radius, ..Source::default() }],
            ..Flock::default()
        };
        flock.go_about(manner);
        if manner.number(N::Sink) != 0.0 && area.size[0].is_finite() {
            // It passes through: from the one side of the area to the other.
            let [forward, ..] = area.axes().unwrap_or([[1.0, 0.0, 0.0]; 3]);
            let reach = (area.size[0] * 0.5 - 1.0).max(0.5);
            let end = |way: f32| std::array::from_fn(|k| at[k] + forward[k] * reach * way);
            flock.sources[0].at = end(-1.0);
            flock.sources[0].yaw = forward[1].atan2(forward[0]);
            flock.sinks = vec![Sink { at: end(1.0), radius: 1.0 }];
        }
        Ok(self.session.add_flock(flock, Some(&area))?)
    }

    /// A flock like `index`, a little to the side, with an area of its own
    /// when it has one.
    fn creature_copy(&mut self, index: usize) -> Result<usize, Refusal> {
        let frame = flock_frame(&self.session, index);
        let mut flock = self.session.flocks()[index].clone();
        let side = frame.map_or(2.0, |f| f.size[0] + 1.0);
        let way = frame.and_then(|f| f.axes()).map_or([1.0, 0.0, 0.0], |a| a[0]);
        let moved = |at: Vec3| -> Vec3 { std::array::from_fn(|k| at[k] + way[k] * side) };
        flock.sources.iter_mut().for_each(|s| s.at = moved(s.at));
        flock.sinks.iter_mut().for_each(|s| s.at = moved(s.at));
        let word = flock.name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('_').to_owned();
        let taken = self.session.flocks().iter().map(|f| f.name.clone());
        flock.name = fresh_name(if word.is_empty() { "flock" } else { &word }, taken);
        let frame = frame.map(|f| Frame { origin: moved(f.origin), ..f });
        Ok(self.session.add_flock(flock, frame.as_ref())?)
    }

    fn creature_change(&mut self, index: usize, mut change: Change, merge: Option<u64>) -> Result<(), Refusal> {
        if let Change::Creature(id) = &change {
            change = Change::Creature(self.creature_known(id)?);
        }
        let volumes = self.session.volumes().map_or(0, |v| v.triggers.len());
        match &change {
            Change::Area(Some(area)) if *area >= volumes => return Err(Refusal::Params(format!("no trigger volume {area}"))),
            Change::Number(_, v) if !v.is_finite() => return Err(Refusal::Params("needs a number".into())),
            Change::Source(n, _) if *n >= self.session.flocks()[index].sources.len() => {
                return Err(Refusal::Params(format!("the flock comes from no place {n}")));
            }
            Change::Sink(n, _) if *n >= self.session.flocks()[index].sinks.len() => {
                return Err(Refusal::Params(format!("the flock goes to no place {n}")));
            }
            _ => {}
        }
        let label = change.label();
        self.session.edit_flocks(&label, merge, |all| {
            let flock = &mut all[index];
            match change {
                Change::Name(name) => flock.name = name,
                Change::Creature(id) => flock.creature = id,
                Change::Count(count) => flock.count = count,
                Change::Flag(flag, on) => flock.set(flag, on),
                Change::Number(n, v) => flock.numbers[n] = v,
                Change::Rule(rule, on) => flock.rule(rule, on),
                Change::Manner(manner) => flock.go_about(manner),
                Change::Source(n, source) => flock.sources[n] = source,
                Change::Sink(n, sink) => flock.sinks[n] = sink,
                Change::Structure(bsp) => flock.bsp = bsp,
                Change::Area(area) => flock.area = area.and_then(|a| i16::try_from(a).ok()).unwrap_or(-1),
            }
            Ok(())
        })?;
        Ok(())
    }

    fn creature_end_gesture(&mut self) {
        if self.creatures.gesture.take().is_some() {
            self.session.seal();
        }
    }
}

#[cfg(all(test, feature = "native"))]
#[path = "creatures_tests.rs"]
mod tests;
