//! How a Clanker works a campaign level out for itself
//! (docs/live/bots/journey.md). Each tick [`Journey::step`] takes what the
//! level offers a player ([`Sight`]) and the ground it can walk
//! ([`Ground`]), and answers what to do next ([`Do`]). It owns no game
//! memory and calls nothing: the glue is `game-superbounce`'s
//! `player_bot::journey`.
//!
//! ```text
//!  Sight ──▶ progress? ──▶ keep the aim ──▶ no nearer for a while ──▶ replan ──▶ give the aim a rest
//!                │                                                                   │
//!                └── none left ──▶ weigh: nav point, script hint, new ground, ◀──────┘
//!                                         switch, vehicle, enemy, shut door
//!                                  nothing left ──▶ search again ──▶ stuck, with why and what it tried
//! ```

mod ground;
mod sight;

pub use ground::{Ground, Reach};
pub use sight::{Door, Hint, Sight, Thing, Vec3};

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

/// Ticks in a second of play.
pub const SECOND: u32 = 30;
/// Nearer than ever by this much, in world units, is getting nearer.
const NEARER: f32 = 0.5;
/// Ticks without getting nearer before it plans the way afresh. As many
/// again, and it gives the aim a rest.
const REPLAN: u32 = 8 * SECOND;
/// While it fires, only one tick in this many counts as not getting nearer.
const FIGHTING: u32 = 4;
/// How long an aim that failed rests, for each time it has.
const REST: u32 = 30 * SECOND;
/// How long it stands by a shut door, or a script, before it looks elsewhere.
const PATIENCE: u32 = 40 * SECOND;
/// How long it goes on with nothing new before it says it is stuck.
const GIVE_UP: u32 = 75 * SECOND;
/// The most fruitless searches of the same ground before it is stuck.
const SEARCHES: u32 = 2;
/// Ground this near it counts as seen.
const SEEN: f32 = 4.0;
/// An aim is reached this near it, across.
const REACHED: f32 = 1.5;
/// And this far above or below it.
const LEVEL: f32 = 2.5;
/// What a switch is worth: more than ground it has not seen, which is 55,
/// and less than a place a script waits at. A door with a panel stays shut
/// until the panel is pressed, however much of the level is walked first.
const SWITCH: f32 = 75.0;
/// A press works this near a switch or a vehicle.
const PRESS: f32 = 1.6;
/// Ticks the button is held for a press.
const HOLD: u32 = 45;
/// Ground this near a shut door that stopped it can't be crossed.
const THRESHOLD: f32 = 1.5;
/// This near a door it stands against it.
const AGAINST: f32 = 2.5;
/// A way round this much longer is better than one by a door with no power.
const ROUND: f32 = 60.0;
/// A door this near stands in the way.
const DOORWAY: f32 = 5.0;
/// A floor under it that moves this far away at most carries it.
const CARRIED: f32 = 4.0;
/// Moved this far in one tick, somebody else moved it.
const MOVED: f32 = 12.0;
/// An aim it cannot walk to still draws it this much nearer, or not at all.
const DRAWN: f32 = 3.0;
/// The steps kept for the report.
const STEPS: usize = 400;

/// What it is trying to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Go to the marker on the screen.
    NavPoint,
    /// Go where a script waits for the player (only with hints).
    Hint,
    /// Go to ground it has not been on.
    Explore,
    /// Clear an enemy that keeps something shut.
    Fight,
    /// Stand by a shut door.
    Door,
    /// Press a switch.
    Switch,
    /// Get in a vehicle.
    Board,
    /// Get out of one.
    Leave,
    /// Stand still on a lift that moves.
    Lift,
}

/// Who thought of a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// The Clanker, from what a player can see.
    Itself,
    /// The scripts' own waits.
    Hint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Trying,
    Done,
    /// It could not get there, or it did nothing.
    Failed,
    /// Something better came up.
    Dropped,
}

/// One thing it decided, for the report.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub tick: u32,
    pub kind: Kind,
    /// The thing: a trigger's name, an object's id, a cell of ground.
    pub name: String,
    pub at: Vec3,
    pub by: By,
    pub outcome: Outcome,
}

/// Why it says it is stuck.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// Nothing it knows of can be walked to.
    NoWay,
    /// A shut door or a thing stands in the way.
    Blocked,
    /// It has been everywhere and a script still waits.
    Script,
    /// No ground is under it: it fell out of the level.
    Fell,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stuck {
    pub tick: u32,
    pub at: Vec3,
    pub cause: Cause,
    pub why: String,
    /// What it tried since it last got anywhere, newest last.
    pub tried: Vec<String>,
}

/// How it stands, for the report.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub hints: bool,
    pub aim: Option<Step>,
    pub stuck: Option<Stuck>,
    /// Steps that worked: found by itself, and with a hint.
    pub by_itself: u32,
    pub by_hint: u32,
    /// Pieces of ground it has been on.
    pub ground_seen: u32,
    /// Searches of the same ground started again.
    pub searches: u32,
    /// Ticks since it last got anywhere.
    pub quiet_ticks: u32,
    /// The latest steps, oldest first.
    pub steps: Vec<Step>,
}

/// What a script's place is worth that comes before the last one passed: less
/// than new ground.
const LEFT: f32 = 30.0;
/// Dying this often on the way to a script's place, it stays away.
const DEATHS: u32 = 3;

/// Whether a trigger's name says it kills: the box under a cliff, or the edge
/// of the level.
pub fn deadly(name: &str) -> bool {
    name.split('_').any(|word| matches!(word, "kill" | "bounds" | "oob"))
}

/// What the seat does this tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Do {
    /// Walk or drive here. `None`: stand where it is.
    pub goal: Option<Vec3>,
    /// Plan the way afresh.
    pub replan: bool,
    /// Hold the action button.
    pub press: bool,
    /// Look here: the game takes a press for the thing looked at.
    pub look: Option<Vec3>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key(Kind, String);

#[derive(Clone, Debug)]
struct Aim {
    kind: Kind,
    name: String,
    /// The thing itself.
    at: Vec3,
    /// Where it walks: `at`, or the nearest ground to it.
    goal: Vec3,
    /// It ends at ground short of the thing.
    short: bool,
    since: u32,
    best: f32,
    still: u32,
    replanned: bool,
    pressed: u32,
    /// The way round a door that stays shut: the point to walk to now, how
    /// far is left of it, and when it was last looked at.
    lead: Option<Vec3>,
    left: Option<f32>,
    led_at: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Tries {
    failed: u32,
    done: u32,
    rests_until: u32,
}

/// What it knows of a structure it is not in.
#[derive(Clone, Debug, Default)]
struct Elsewhere {
    seen: HashSet<u32>,
    ever: HashSet<u32>,
    /// How often the way to a place failed from there.
    failed: BTreeMap<Key, u32>,
}

/// One Clanker's way through one level.
#[derive(Clone, Debug)]
pub struct Journey {
    hints: bool,
    /// Ground seen in this search, and ever.
    seen: HashSet<u32>,
    ever: HashSet<u32>,
    /// The structure that ground is in, and what it knows of the others: the
    /// cells of each are numbered from 0.
    structure: i32,
    others: BTreeMap<i32, Elsewhere>,
    /// How often it died on the way to a script's place. A save loaded
    /// doesn't take that back.
    deaths: HashMap<String, u32>,
    /// What the scripts have waited for, and the doors that have opened:
    /// only the first time of each is getting somewhere.
    waits: HashSet<String>,
    opened: HashSet<String>,
    /// Ground it could not get onto, and doors that stopped it.
    walls: HashSet<u32>,
    barred: HashSet<String>,
    /// The places the scripts waited at in the last tick, in the level's
    /// order, and the last of those a script went on from.
    asked: HashMap<String, Option<u32>>,
    passed: Option<u32>,
    /// The structures it has been in.
    been: HashSet<i32>,
    think_at: u32,
    tries: BTreeMap<Key, Tries>,
    aim: Option<Aim>,
    steps: Vec<Step>,
    by_itself: u32,
    by_hint: u32,
    searches: u32,
    quiet: u32,
    tried: Vec<String>,
    stuck: Option<Stuck>,
    tick: Option<u32>,
    last: Option<Marks>,
}

/// What a change of counts as getting somewhere.
#[derive(Clone, Debug, PartialEq)]
struct Marks {
    at: Vec3,
    bsp: i32,
    save: Option<u32>,
    doors: Vec<(String, bool)>,
    enemies: usize,
    riding: bool,
}

fn across(a: Vec3, b: Vec3) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The ground an aim explores.
fn ground_of(aim: &Aim) -> Option<u32> {
    (aim.kind == Kind::Explore).then(|| aim.name.strip_prefix("ground ")?.parse().ok())?
}

fn apart(a: Vec3, b: Vec3) -> f32 {
    across(a, b).hypot(a[2] - b[2])
}

/// Whether a shut door at `door` holds a body at `at` from the ground at
/// `cell`. One that stands against the door can step back from it.
fn bars(door: Vec3, at: Vec3, cell: Vec3) -> bool {
    let back = |p: Vec3| [p[0] - door[0], p[1] - door[1]];
    let (me, it) = (back(at), back(cell));
    let same_side = me[0] * it[0] + me[1] * it[1] > 0.0;
    apart(cell, door) <= THRESHOLD && !(apart(at, door) <= AGAINST && same_side)
}

/// The nearest of `things` to `at`.
fn nearest<T>(things: &[T], at: Vec3, of: impl Fn(&T) -> Vec3) -> Option<&T> {
    things
        .iter()
        .min_by(|a, b| apart(of(a), at).total_cmp(&apart(of(b), at)))
}

impl Journey {
    /// `hints`: it may weigh what the scripts wait for.
    pub fn new(hints: bool) -> Self {
        Self {
            hints,
            seen: HashSet::new(),
            ever: HashSet::new(),
            structure: 0,
            others: BTreeMap::new(),
            deaths: HashMap::new(),
            waits: HashSet::new(),
            opened: HashSet::new(),
            walls: HashSet::new(),
            barred: HashSet::new(),
            asked: HashMap::new(),
            passed: None,
            been: HashSet::new(),
            think_at: 0,
            tries: BTreeMap::new(),
            aim: None,
            steps: Vec::new(),
            by_itself: 0,
            by_hint: 0,
            searches: 0,
            quiet: 0,
            tried: Vec::new(),
            stuck: None,
            tick: None,
            last: None,
        }
    }

    pub fn report(&self) -> Report {
        Report {
            hints: self.hints,
            aim: self.aim.as_ref().and_then(|_| self.steps.last().cloned()),
            stuck: self.stuck.clone(),
            by_itself: self.by_itself,
            by_hint: self.by_hint,
            ground_seen: self.ever.len() as u32
                + self.others.values().map(|o| o.ever.len() as u32).sum::<u32>(),
            searches: self.searches,
            quiet_ticks: self.quiet,
            steps: self.steps.clone(),
        }
    }

    /// One tick.
    pub fn step(&mut self, s: &Sight, ground: &dyn Ground) -> Do {
        if let Some(aim) = self.aim.as_ref().filter(|a| !s.alive && a.kind == Kind::Hint) {
            *self.deaths.entry(aim.name.clone()).or_default() += 1;
        }
        if s.cinematic || !s.alive {
            // The scripts, or a new life, have the player.
            self.last = None;
            self.end(Outcome::Dropped);
            return Do::default();
        }
        // A save loaded: the clock runs back and what was open may be shut.
        if self.tick.is_some_and(|t| s.tick < t) {
            self.end(Outcome::Dropped);
            self.afresh();
            self.tries.clear();
            self.asked.clear();
            self.passed = None;
        }
        self.tick = Some(s.tick);
        self.look(s, ground);
        if let Some(floor) = lift_under(s) {
            if self.aim.as_ref().is_none_or(|a| a.kind != Kind::Lift) {
                self.begin(s, Kind::Lift, floor.id.clone(), floor.at, s.at, false);
            }
            self.quiet = 0;
            return Do::default();
        }
        if self.aim.as_ref().is_some_and(|a| a.kind == Kind::Lift) {
            self.finish();
        }
        self.guide(s, ground);
        let was = self.aim.clone();
        let (goal, replan, press) = self.follow(s);
        let lead = self.aim.as_ref().and_then(|a| a.lead);
        let goal = goal.map(|goal| lead.unwrap_or(goal));
        if let (Some(was), None) = (&was, &self.aim) {
            self.learn(was, s, ground);
        }
        self.judge(s, ground);
        if self.aim.is_some() {
            return Do {
                goal,
                replan,
                press,
                look: self.pressed_thing(press),
            };
        }
        if s.tick >= self.think_at {
            self.choose(s, ground);
            if self.aim.is_none() {
                self.think_at = s.tick + SECOND / 2;
            }
        }
        self.guide(s, ground);
        Do {
            goal: self.aim.as_ref().map(|a| a.lead.unwrap_or(a.goal)),
            replan: false,
            press,
            look: self.pressed_thing(press),
        }
    }

    /// The switch a press is for.
    fn pressed_thing(&self, press: bool) -> Option<Vec3> {
        self.aim.as_ref().filter(|aim| press && aim.kind == Kind::Switch).map(|aim| aim.at)
    }

    /// The ground is another's now: that of `structure`. What it was after
    /// and had given up on is looked at again there: no way to a place from
    /// one structure says nothing of the way from the next.
    ///
    /// A way that left its structure counts against it there. Two structures
    /// that each have the way to a place lead through the other would hand
    /// the Clanker to and fro for good.
    pub fn new_ground(&mut self, structure: i32) {
        if structure != self.structure
            && let Some(aim) = &self.aim
        {
            match ground_of(aim) {
                Some(cell) => {
                    self.seen.insert(cell);
                }
                None => self.tries.entry(Key(aim.kind, aim.name.clone())).or_default().failed += 1,
            }
        }
        self.end(Outcome::Dropped);
        self.afresh();
        self.tries.retain(|key, _| key.0 != Kind::Explore);
        let there = self.others.remove(&structure).unwrap_or_default();
        let here = Elsewhere {
            seen: std::mem::replace(&mut self.seen, there.seen),
            ever: std::mem::replace(&mut self.ever, there.ever),
            failed: self.tries.iter().filter(|(_, t)| t.failed > 0).map(|(k, t)| (k.clone(), t.failed)).collect(),
        };
        if structure != self.structure {
            for (key, tries) in &mut self.tries {
                tries.failed = there.failed.get(key).copied().unwrap_or(0);
            }
            self.others.insert(std::mem::replace(&mut self.structure, structure), here);
        }
    }

    /// Whether a script waits at the place called `name` to kill who comes.
    fn kills(&self, name: &str) -> bool {
        deadly(name) || self.deaths.get(name).is_some_and(|n| *n >= DEATHS)
    }

    /// Everything that failed is worth another try, at once.
    fn afresh(&mut self) {
        self.tries.values_mut().for_each(|t| t.rests_until = 0);
        self.walls.clear();
        self.think_at = 0;
    }

    /// Takes in the tick: the ground seen, and whether it got anywhere.
    fn look(&mut self, s: &Sight, ground: &dyn Ground) {
        let marks = Marks {
            at: s.at,
            bsp: s.bsp,
            save: s.last_save,
            doors: s.doors.iter().map(|d| (d.id.clone(), d.shut())).collect(),
            enemies: s.enemies.len(),
            riding: s.riding.is_some(),
        };
        let before = self.last.replace(marks.clone());
        let mut news = false;
        if let Some(b) = before {
            if apart(b.at, s.at) > MOVED {
                // Moved by a script, a teleporter or the tester: start afresh here.
                self.end(Outcome::Dropped);
                self.afresh();
                self.tries.clear();
                news = true;
            }
            let mut opened = false;
            for (id, shut) in &marks.doors {
                if !shut && b.doors.iter().any(|(was, w)| was == id && *w) {
                    self.barred.remove(id);
                    opened |= self.opened.insert(id.clone());
                }
            }
            if opened || b.bsp != marks.bsp || b.riding != marks.riding {
                // New ground may be open: every aim that failed is worth another try.
                self.afresh();
            }
            // To and fro between two structures is getting nowhere, and the
            // enemies of one are not in the other.
            let fewer = b.bsp == marks.bsp && marks.enemies < b.enemies;
            news |= opened || b.save != marks.save || fewer;
        }
        news |= self.been.insert(s.bsp);
        for wait in &s.waits {
            news |= self.waits.insert(wait.clone());
        }
        self.listen(s);
        if let Some(here) = ground.on(s.at) {
            let mut near = vec![here];
            ground.next(here, &mut near);
            for cell in near {
                if apart(ground.middle(cell), s.at) <= SEEN || cell == here {
                    self.seen.insert(cell);
                    news |= self.ever.insert(cell);
                }
            }
        }
        if news {
            self.quiet = 0;
            self.searches = 0;
            self.tried.clear();
            self.stuck = None;
        } else {
            self.quiet += 1;
        }
    }

    /// A script that begins to wait at a place wants the player there now:
    /// what came of the place before no longer counts, and searching the
    /// ground or standing at a door can wait.
    fn listen(&mut self, s: &Sight) {
        let now: HashMap<String, Option<u32>> = s.hints.iter().map(|h| (h.name.clone(), h.order)).collect();
        let gone = self.asked.iter().filter(|(name, _)| !now.contains_key(*name));
        if let Some(order) = gone.filter_map(|(_, order)| *order).max() {
            self.passed = Some(order);
        }
        let mut new = false;
        for name in now.keys().filter(|name| !self.asked.contains_key(*name)) {
            new = true;
            if let Some(tries) = self.tries.get_mut(&Key(Kind::Hint, name.clone())) {
                tries.failed = 0;
                tries.rests_until = 0;
            }
        }
        self.asked = now;
        if self.hints && new && self.aim.as_ref().is_some_and(|a| matches!(a.kind, Kind::Door | Kind::Explore)) {
            self.end(Outcome::Dropped);
            self.think_at = 0;
        }
    }

    /// Notes the ground it got to, which it may not stand on when it flies
    /// or drives over it, and what stopped an aim that failed, so it doesn't
    /// try all the ground behind it one piece at a time.
    fn learn(&mut self, was: &Aim, s: &Sight, ground: &dyn Ground) {
        let outcome = self.steps.last().map(|s| s.outcome);
        if outcome == Some(Outcome::Done)
            && let Some(cell) = ground_of(was)
        {
            self.seen.insert(cell);
            self.ever.insert(cell);
        }
        let failed = outcome == Some(Outcome::Failed);
        if !failed || !matches!(was.kind, Kind::Explore | Kind::NavPoint | Kind::Hint) {
            return;
        }
        let door = nearest(&s.doors, s.at, |d| d.at);
        if let Some(d) = door.filter(|d| d.shut() && apart(d.at, s.at) <= DOORWAY) {
            self.barred.insert(d.id.clone());
        } else if was.kind == Kind::Explore {
            self.walls.extend(ground.on(was.at));
        }
    }

    /// Goes on with the aim it has. It ends the aim when it is done or
    /// has failed.
    fn follow(&mut self, s: &Sight) -> (Option<Vec3>, bool, bool) {
        let Some(aim) = &mut self.aim else {
            return (None, false, false);
        };
        let d = aim.left.unwrap_or_else(|| apart(s.at, aim.goal));
        let there = across(s.at, aim.goal) <= REACHED && (s.at[2] - aim.goal[2]).abs() <= LEVEL;
        let waited = s.tick.saturating_sub(aim.since);
        if d < aim.best - NEARER {
            aim.best = d;
            aim.still = 0;
            aim.replanned = false;
        } else if !s.firing || s.tick.is_multiple_of(FIGHTING) {
            // A fight on the way is no standstill, but an aim that a fight
            // never lets it nearer to ends too, this many times later.
            aim.still += 1;
        }
        let stopped = aim.still >= 2 * REPLAN;
        let goal = Some(aim.goal);
        match aim.kind {
            Kind::Explore | Kind::NavPoint if there => {
                if aim.short {
                    self.fail()
                } else {
                    self.finish()
                }
            }
            Kind::Hint => {
                let Some(hint) = s.hints.iter().find(|h| h.name == aim.name) else {
                    // The script went on.
                    self.finish();
                    return (None, false, false);
                };
                if hint.inside {
                    // Inside, and the script still waits: something else is wanted too.
                    if waited > PATIENCE {
                        self.fail()
                    }
                    return (self.aim.as_ref().map(|a| a.goal), false, false);
                }
                if there && aim.short || stopped {
                    self.fail()
                }
            }
            Kind::Switch | Kind::Board if across(s.at, aim.at) <= PRESS || (aim.kind == Kind::Switch && there) => {
                if aim.kind == Kind::Board && s.riding.is_some() {
                    self.finish();
                    return (None, false, false);
                }
                aim.pressed += 1;
                if aim.pressed <= HOLD {
                    return (goal, false, true);
                }
                if aim.kind == Kind::Switch {
                    self.finish()
                } else {
                    self.fail()
                }
            }
            Kind::Leave => {
                if s.riding.is_none() {
                    self.finish();
                } else if aim.pressed > 3 * HOLD {
                    self.fail();
                } else {
                    // Held for a while, let go for a while.
                    aim.pressed += 1;
                    return (None, false, aim.pressed % (2 * HOLD) < HOLD);
                }
            }
            Kind::Door => {
                let open = s
                    .doors
                    .iter()
                    .find(|d| d.id == aim.name)
                    .is_none_or(|d| !d.shut());
                if open {
                    self.finish();
                } else if waited > PATIENCE {
                    self.fail();
                }
            }
            Kind::Fight => match nearest(&s.enemies, s.at, |e| e.at) {
                None => self.finish(),
                Some(_) if stopped || waited > 2 * PATIENCE => self.fail(),
                Some(e) => {
                    // It moves, and so does the aim.
                    aim.goal = e.at;
                    aim.at = e.at;
                }
            },
            _ if stopped => self.fail(),
            _ => {}
        }
        let Some(aim) = &mut self.aim else {
            return (None, false, false);
        };
        let replan = aim.still >= REPLAN && !aim.replanned;
        aim.replanned |= replan;
        (Some(aim.goal), replan, false)
    }

    /// How far all the ground is from here: round the doors that stopped it,
    /// and rather not by one that has no power.
    fn reach(&self, s: &Sight, ground: &dyn Ground) -> Reach {
        let shut = |by: &dyn Fn(&Door) -> bool| -> Vec<Vec3> {
            s.doors.iter().filter(|d| d.shut() && by(d)).map(|d| d.at).collect()
        };
        let barred = shut(&|d| self.barred.contains(&d.id));
        let locked = shut(&|d| d.locked);
        let held = |doors: &[Vec3], c: u32| doors.iter().any(|&d| bars(d, s.at, ground.middle(c)));
        Reach::over(
            ground,
            s.at,
            &|c| self.walls.contains(&c) || held(&barred, c),
            &|c| if held(&locked, c) { ROUND } else { 0.0 },
        )
    }

    /// Who walks for it takes the shortest way, and knows nothing of doors.
    /// While one could be in the way it is led along this one's.
    fn guide(&mut self, s: &Sight, ground: &dyn Ground) {
        let Some(aim) = &self.aim else { return };
        let there = aim.lead.is_some_and(|lead| across(s.at, lead) <= REACHED);
        if !there && aim.led_at.is_some_and(|at| s.tick.saturating_sub(at) < SECOND) {
            return;
        }
        let in_the_way = |d: &Door| d.shut() && (d.locked || self.barred.contains(&d.id));
        let led = s.riding.is_none() && ground.ready() && s.doors.iter().any(in_the_way);
        let way = led.then(|| {
            let reach = self.reach(s, ground);
            let (goal, left) = reach.to(ground, aim.goal)?;
            Some((reach.lead(ground, s.at, goal), left))
        });
        let (lead, left) = match way.flatten() {
            Some((lead, left)) => (lead, Some(left)),
            None => (None, None),
        };
        let Some(aim) = &mut self.aim else { return };
        if left.is_some() != aim.left.is_some() {
            // What is left is counted another way.
            aim.best = f32::INFINITY;
        }
        (aim.lead, aim.left, aim.led_at) = (lead, left, Some(s.tick));
    }

    /// Weighs what there is to do and takes the best of it.
    fn choose(&mut self, s: &Sight, ground: &dyn Ground) {
        let reach = self.reach(s, ground);
        let mut best: Option<(f32, Kind, String, Vec3, Vec3, bool)> = None;
        // `worth` against the way there. A place the level names is worth
        // walking across it for. Ground is taken as it comes.
        let mut offer = |kind: Kind, name: &str, at: Vec3, worth: f32, draws: bool| {
            let tries = self
                .tries
                .get(&Key(kind, name.to_owned()))
                .copied()
                .unwrap_or_default();
            if s.tick < tries.rests_until {
                return;
            }
            // A panel on a wall or a door's frame is pressed from the ground
            // beside it: the ground under it may be the far side's.
            let stand = (kind == Kind::Switch).then(|| reach.beside(ground, at, PRESS)).flatten();
            let (goal, way, short) = match stand.or_else(|| reach.to(ground, at)) {
                Some((goal, way)) => (goal, way, false),
                None if !reach.known() => (at, apart(s.at, at), false),
                // Wheels and wings go straight for it.
                None if kind == Kind::Explore && s.riding.is_some() => {
                    (at, apart(s.at, at), false)
                }
                None if draws => match reach.towards(ground, at) {
                    Some((goal, way)) if apart(goal, at) + DRAWN < apart(s.at, at) => {
                        (goal, way + 40.0, true)
                    }
                    _ => return,
                },
                None => return,
            };
            let step = if matches!(kind, Kind::NavPoint | Kind::Hint) { 0.05 } else { 0.25 };
            // A place a script waits at again after it went on is wanted again.
            let again = if kind == Kind::Hint { 10.0 } else { 30.0 };
            // The mission waits there whatever held the way up the last time:
            // one failure leaves it worth more than new ground.
            let failed = if kind == Kind::Hint { 12.0 } else { 30.0 };
            let score = worth - step * way - failed * tries.failed as f32 - again * tries.done as f32;
            if best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, kind, name.to_owned(), at, goal, short));
            }
        };
        for p in &s.nav_points {
            if across(p.at, s.at) > REACHED {
                offer(Kind::NavPoint, &p.id, p.at, 120.0, true);
            }
        }
        if self.hints {
            for h in s.hints.iter().filter(|h| !self.kills(&h.name)) {
                let at = reach.best(ground, &h.spots, h.at).unwrap_or(h.at);
                // One the level has gone on without: a script may wait there
                // to the end.
                let left = h.order.is_some_and(|order| self.passed.is_some_and(|passed| order < passed));
                offer(Kind::Hint, &h.name, at, if left { LEFT } else { 80.0 }, true);
            }
        }
        for t in &s.switches {
            offer(Kind::Switch, &t.id, t.at, SWITCH, false);
        }
        if let Some((cell, at)) = reach.unseen(ground, &self.seen) {
            offer(Kind::Explore, &format!("ground {cell}"), at, 55.0, false);
        }
        if s.riding.is_some()
            && let Some((cell, at)) = reach.beyond(ground, s.at, &self.ever)
        {
            // Wheels and wings cross what feet can't.
            offer(Kind::Explore, &format!("ground {cell}"), at, 40.0, true);
        }
        if s.riding.is_none()
            && let Some(v) = nearest(&s.vehicles, s.at, |v| v.at)
        {
            // A last resort on foot: worth less than any ground left.
            offer(Kind::Board, &v.id, v.at, 10.0, false);
        }
        if best.is_none() || best.as_ref().is_some_and(|b| b.0 < 0.0) {
            // Nothing good left on this side: what holds the way?
            if let Some(e) = nearest(&s.enemies, s.at, |e| e.at) {
                self.try_or(s, Kind::Fight, &e.id, e.at, e.at);
            }
            if self.aim.is_none() && s.riding.is_some() {
                self.try_or(s, Kind::Leave, "the vehicle", s.at, s.at);
            }
            let shut: Vec<Door> = s.doors.iter().filter(|d| d.shut()).cloned().collect();
            if self.aim.is_none()
                && let Some(d) = nearest(&shut, s.at, |d| d.at)
            {
                let stand = reach.towards(ground, d.at).map_or(s.at, |(g, _)| g);
                self.try_or(s, Kind::Door, &d.id, d.at, stand);
            }
        }
        if self.aim.is_none()
            && let Some((_, kind, name, at, goal, short)) = best
        {
            self.begin(s, kind, name, at, goal, short);
        }
        if self.aim.is_none() && self.searches < SEARCHES && self.quiet > PATIENCE {
            // It has been everywhere: look over the same ground again.
            self.searches += 1;
            self.seen.clear();
            self.afresh();
            self.tried.push("searched the same ground again".into());
        }
    }

    /// Begins an aim unless it rests.
    fn try_or(&mut self, s: &Sight, kind: Kind, name: &str, at: Vec3, goal: Vec3) {
        let rests = self
            .tries
            .get(&Key(kind, name.to_owned()))
            .is_some_and(|t| s.tick < t.rests_until);
        if !rests {
            self.begin(s, kind, name.to_owned(), at, goal, false);
        }
    }

    /// Says it is stuck once its own tries have run out.
    fn judge(&mut self, s: &Sight, ground: &dyn Ground) {
        if self.stuck.is_some() {
            return;
        }
        let spent = self.aim.is_none() && self.searches >= SEARCHES && self.quiet >= GIVE_UP;
        // Going round the same few aims for this long is no better.
        let circles = self.quiet >= 4 * GIVE_UP;
        let fell =
            ground.ready() && ground.on(s.at).is_none() && s.falling && self.quiet >= PATIENCE;
        if !(spent || circles || fell) {
            return;
        }
        let door =
            nearest(&s.doors, s.at, |d| d.at).filter(|d| d.shut() && apart(d.at, s.at) <= DOORWAY);
        let (cause, why) = if fell {
            (
                Cause::Fell,
                "There is no ground under me and I am still falling.".to_owned(),
            )
        } else if let Some(d) = door {
            (
                Cause::Blocked,
                format!("{} stays shut and nothing I did opened it.", d.id),
            )
        } else if let Some(h) = s
            .hints
            .iter()
            .find(|h| !h.inside && self.failed(Kind::Hint, &h.name))
        {
            (Cause::NoWay, format!("I found no way to {}.", h.name))
        } else if let Some(p) = s
            .nav_points
            .iter()
            .find(|p| self.failed(Kind::NavPoint, &p.id))
        {
            (
                Cause::NoWay,
                format!("I found no way to the marker {}.", p.id),
            )
        } else if let Some(w) = s.waits.first() {
            (
                Cause::Script,
                format!("I have been everywhere I can walk and a script still waits: {w}"),
            )
        } else {
            (
                Cause::NoWay,
                "I have been everywhere I can walk and nothing opened.".to_owned(),
            )
        };
        self.stuck = Some(Stuck {
            tick: s.tick,
            at: s.at,
            cause,
            why,
            tried: self.tried.clone(),
        });
    }

    fn failed(&self, kind: Kind, name: &str) -> bool {
        self.tries
            .get(&Key(kind, name.to_owned()))
            .is_some_and(|t| t.failed > 0)
    }

    fn begin(&mut self, s: &Sight, kind: Kind, name: String, at: Vec3, goal: Vec3, short: bool) {
        self.end(Outcome::Dropped);
        if self.steps.len() == STEPS {
            self.steps.remove(0);
        }
        self.steps.push(Step {
            tick: s.tick,
            kind,
            name: name.clone(),
            at,
            by: if kind == Kind::Hint {
                By::Hint
            } else {
                By::Itself
            },
            outcome: Outcome::Trying,
        });
        self.aim = Some(Aim {
            kind,
            name,
            at,
            goal,
            short,
            since: s.tick,
            best: apart(s.at, goal),
            still: 0,
            replanned: false,
            pressed: 0,
            lead: None,
            left: None,
            led_at: None,
        });
    }

    fn finish(&mut self) {
        self.end(Outcome::Done);
    }

    fn fail(&mut self) {
        self.end(Outcome::Failed);
    }

    fn end(&mut self, outcome: Outcome) {
        let Some(aim) = self.aim.take() else { return };
        if let Some(step) = self.steps.last_mut() {
            step.outcome = outcome;
        }
        let tries = self
            .tries
            .entry(Key(aim.kind, aim.name.clone()))
            .or_default();
        match outcome {
            Outcome::Done => {
                tries.done += 1;
                if aim.kind == Kind::Hint {
                    self.by_hint += 1;
                } else {
                    self.by_itself += 1;
                }
                if aim.kind == Kind::Switch {
                    self.tried.push(format!("pressed {}", aim.name));
                }
            }
            Outcome::Failed => {
                tries.failed += 1;
                tries.rests_until = self.tick.unwrap_or(0) + REST * tries.failed;
                self.tried.push(match aim.kind {
                    Kind::NavPoint => format!("went for the marker {}", aim.name),
                    Kind::Hint => format!("went for {}, where a script waits", aim.name),
                    Kind::Explore => format!("tried to walk to {}", aim.name),
                    Kind::Fight => format!("fought {}", aim.name),
                    Kind::Door => format!("waited at {}", aim.name),
                    Kind::Switch => format!("tried to reach the switch {}", aim.name),
                    Kind::Board => format!("tried to get in {}", aim.name),
                    Kind::Leave => "tried to get out of the vehicle".into(),
                    Kind::Lift => format!("rode {}", aim.name),
                });
            }
            Outcome::Trying | Outcome::Dropped => {}
        }
    }
}

/// The moving floor that carries it.
fn lift_under(s: &Sight) -> Option<&Door> {
    s.climbing.then_some(())?;
    nearest(&s.doors, s.at, |d| d.at).filter(|d| d.moving && apart(d.at, s.at) <= CARRIED)
}

#[cfg(test)]
mod tests;
