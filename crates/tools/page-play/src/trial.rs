//! A tag that is tried in the grid room (docs/tools/try-range/try-range.md): a
//! vehicle is driven, a weapon fired, a thing with health shot at. The room is
//! a game of its own, made for the tag. One call is out at a time, so they come
//! in the order they are listed: stand there, make it, get in.

use std::collections::VecDeque;

use serde_json::{Value, json};
use try_range::{Colours, Kind, LIFT, Part, Pose, SPOT};

use crate::calls::{PATIENCE, PLAYER, RETRY};

/// Frames the pane is not drawn before what it started is put away.
const UNSEEN: u32 = 30;

/// A tag by its four letters and its name, which are the same in the level and
/// in the room; its number is not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub group: String,
    pub name: String,
}

/// What is tried, and what is needed for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Trying {
    pub kind: Kind,
    pub tag: Tag,
    /// The object the game makes for it, and what the game lists it as; none
    /// for a weapon, which is handed over.
    pub makes: Option<(Tag, &'static str)>,
    pub weapon: Option<Tag>,
    pub seats: Vec<String>,
    pub seat: Option<String>,
    pub colours: Colours,
}

impl Trying {
    /// What the worker makes the room for (web/src/halo2/studio/model.ts,
    /// `RangeAsk`).
    pub fn room(&self) -> Value {
        json!({"group": self.tag.group, "name": self.tag.name, "driven": self.kind == Kind::Drive, "colours": self.colours})
    }

    /// What makes a new one of it, after the Spartan stands.
    fn fresh(&self) -> impl Iterator<Item = Step> {
        let make = self.makes.is_some().then(|| Step::Make(SPOT.made(self.kind)));
        let sit = (self.kind == Kind::Drive).then_some(Step::Sit);
        let give = self.weapon.clone().map(Step::Give);
        [make, sit, give].into_iter().flatten()
    }
}

/// Something done to the one that is on.
#[derive(Clone, Debug, PartialEq)]
pub enum TrialOp {
    /// A new one, at the start.
    Again,
    Upright,
    Seat(String),
    Go(Part),
    /// Another weapon in the Spartan's hands.
    Hold(Tag),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Step {
    /// The Spartan at the start, once he is in the room.
    Stand,
    Make(Pose),
    Sit,
    Give(Tag),
    /// Read where it is, to turn it over there.
    Find,
    Put(Pose),
    Delete,
}

impl Step {
    fn words(&self) -> &'static str {
        match self {
            Self::Stand => "Going there",
            Self::Make(_) => "Making it",
            Self::Sit => "Getting in",
            Self::Give(_) => "Handing it over",
            Self::Find | Self::Put(_) => "Putting it there",
            Self::Delete => "Taking the last one away",
        }
    }
}

/// What became of a call.
pub(crate) enum Went {
    On,
    /// The trial cannot go on, and why.
    Ends(String),
}

#[derive(Clone, Debug)]
pub struct Trial {
    pub(crate) trying: Trying,
    queue: VecDeque<Step>,
    flight: Option<Step>,
    /// The thing, as the game names it.
    thing: Option<String>,
    live: bool,
    why: Option<String>,
    next: f64,
    until: Option<f64>,
    unseen: u32,
    /// The pane drew it at least once.
    pane: bool,
}

impl Trial {
    pub(crate) fn new(trying: Trying) -> Self {
        let queue = std::iter::once(Step::Stand).chain(trying.fresh()).collect();
        Self { trying, queue, flight: None, thing: None, live: false, why: None, next: 0.0, until: None, unseen: 0, pane: false }
    }

    pub fn is(&self, kind: Kind, tag: &Tag) -> bool {
        self.trying.kind == kind && self.trying.tag == *tag
    }

    pub fn kind(&self) -> Kind {
        self.trying.kind
    }

    /// The Spartan has it.
    pub fn live(&self) -> bool {
        self.live
    }

    /// What it is at.
    pub fn busy(&self) -> Option<&'static str> {
        self.flight.as_ref().or(self.queue.front()).map(Step::words)
    }

    /// What the last thing asked for could not do.
    pub fn why(&self) -> Option<&str> {
        self.why.as_deref()
    }

    pub fn seats(&self) -> &[String] {
        &self.trying.seats
    }

    pub fn seat(&self) -> Option<&str> {
        self.trying.seat.as_deref()
    }

    /// The weapon that was handed over.
    pub fn holds(&self) -> Option<&Tag> {
        self.trying.weapon.as_ref()
    }

    /// The pane draws it this frame.
    pub fn seen(&mut self) {
        self.unseen = 0;
        self.pane = true;
    }

    /// Once a frame: whether the pane it is shown in was left.
    pub(crate) fn left(&mut self) -> bool {
        self.unseen = self.unseen.saturating_add(1);
        self.pane && self.unseen > UNSEEN
    }

    pub(crate) fn does(&mut self, op: TrialOp) {
        self.why = None;
        match op {
            TrialOp::Again => {
                self.queue.extend([Step::Stand, Step::Delete]);
                self.queue.extend(self.trying.fresh());
            }
            TrialOp::Upright => self.queue.push_back(Step::Find),
            TrialOp::Seat(seat) => {
                self.trying.seat = Some(seat);
                self.queue.extend([Step::Stand, Step::Sit]);
            }
            TrialOp::Go(part) => self.queue.extend(SPOT.pose(part).map(Step::Put)),
            TrialOp::Hold(tag) => {
                self.trying.weapon = Some(tag.clone());
                self.queue.push_back(Step::Give(tag));
            }
        }
    }

    /// The next call, when it is time for one.
    pub(crate) fn call(&mut self, now: f64) -> Option<(&'static str, Value)> {
        if self.flight.is_some() || now < self.next {
            return None;
        }
        let step = loop {
            let step = self.queue.pop_front()?;
            // Nothing was made, or it is gone.
            if self.thing.is_some() || !matches!(step, Step::Sit | Step::Find | Step::Put(_) | Step::Delete) {
                break step;
            }
        };
        let call = self.asks(&step);
        self.flight = Some(step);
        Some(call)
    }

    fn asks(&self, step: &Step) -> (&'static str, Value) {
        let (thing, kind) = (&self.thing, self.trying.kind);
        match step {
            Step::Stand => ("sim.state.set", json!({"player": PLAYER, "pos": SPOT.stand(kind), "yaw": SPOT.yaw(), "pitch": 0.0})),
            Step::Make(pose) => {
                let tag = self.trying.makes.as_ref().map(|(tag, _)| &tag.name);
                ("sim.spawn", json!({"tag": tag, "pos": pose.pos, "yaw": pose.yaw()}))
            }
            Step::Sit => {
                let mut params = json!({"unit": PLAYER, "vehicle": thing});
                if let Some(seat) = &self.trying.seat {
                    params["seat"] = json!(seat);
                }
                ("sim.unit.enter", params)
            }
            Step::Give(tag) => ("sim.give", json!({"player": PLAYER, "weapon": tag.name})),
            Step::Find => ("world.object", json!({"id": thing})),
            Step::Put(pose) => ("world.object.set", json!({"id": thing, "pos": pose.pos, "forward": pose.forward, "up": pose.up})),
            Step::Delete => ("world.object.delete", json!({"id": thing})),
        }
    }

    pub(crate) fn heard(&mut self, got: Result<Value, String>, now: f64) -> Went {
        let Some(step) = self.flight.take() else { return Went::On };
        match got {
            Ok(reply) => self.done(&step, &reply),
            Err(why) => self.refused(step, why, now),
        }
    }

    fn done(&mut self, step: &Step, reply: &Value) -> Went {
        match step {
            Step::Stand => self.until = None,
            Step::Make(_) => {
                let kind = self.trying.makes.as_ref().map_or("vehicle", |(_, kind)| *kind);
                self.thing = reply["object"].as_str().map(|id| format!("{kind}.{id}"));
                if self.thing.is_none() {
                    return Went::Ends("The game did not say what it made".to_owned());
                }
            }
            Step::Find => {
                let pose = place_in(reply).unwrap_or_else(|| (SPOT.start(self.trying.kind), SPOT.yaw()));
                let ([x, y, z], yaw) = pose;
                self.queue.push_front(Step::Put(Pose::upright([x, y, z + 2.0 * LIFT], yaw)));
            }
            Step::Delete => self.thing = None,
            Step::Sit | Step::Give(_) | Step::Put(_) => {}
        }
        self.live |= self.queue.is_empty();
        Went::On
    }

    fn refused(&mut self, step: Step, why: String, now: f64) -> Went {
        match step {
            // The Spartan is made some ticks into the room.
            Step::Stand if now < *self.until.get_or_insert(now + PATIENCE) => {
                self.next = now + RETRY;
                self.queue.push_front(Step::Stand);
                Went::On
            }
            Step::Stand => Went::Ends(format!("Your Spartan did not get there: {why}")),
            Step::Sit => Went::Ends(format!("You could not get in: {why}")),
            Step::Make(_) | Step::Give(_) => Went::Ends(why),
            Step::Delete => {
                self.thing = None;
                Went::On
            }
            Step::Find | Step::Put(_) => {
                self.why = Some(why);
                Went::On
            }
        }
    }
}

/// Where `world.object` says a thing is, and the way it faces.
fn place_in(reply: &Value) -> Option<([f32; 3], f32)> {
    let object = reply.get("object").filter(|v| v.is_object()).unwrap_or(reply);
    let axis = |n: usize| object["pos"][n].as_f64().map(|v| v as f32);
    Some(([axis(0)?, axis(1)?, axis(2)?], object["yaw"].as_f64()? as f32))
}
