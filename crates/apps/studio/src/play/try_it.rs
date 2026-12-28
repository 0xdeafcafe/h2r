//! Trying a tag in Studio's own game (docs/apps/studio/design/tags.md,
//! "Trying it in the game"): a vehicle is driven, a weapon fired, a thing
//! with health shot at, from the tag page's Preview pane or `preview.try`.
//!
//! The range is a private map made over a snapshot of the edited tags.
//! The open level instead gets a temporary stage of live instances in
//! clear air ([`stage`]). Both use the same player, input and object calls.
//!
//! ```text
//!  start  mark the player, lay the stage, walk there, make it, get in, take the keys
//!  stop   let go of the keys, put the player back, take it all away, then
//!         Edit or Play and the World's camera as they were
//! ```
//!
//! One call is out at a time ([`Step`]), over the link everything else goes
//! on, so the calls come in the order they are listed.

use std::collections::{BTreeSet, VecDeque};
use std::time::{Duration, Instant};

use agent_proto::hot::method as hot;
use agent_proto::sim::method as sim;
use agent_proto::{Kind as Made, ObjectId, RpcError};
use map::TagId;
use scenario_edit::BlockKind;
use scenario_edit::geometry::{Camera, Vec3};
use serde_json::{Value, json};

use super::link::Purpose;
use super::need::{self, Need};
use super::pair::Request;
use super::playtest::Waiting;
use super::tag_sync::{Effect, change_effects};
use super::{LIFT, Play, camera, subject};
use crate::App;
use crate::app::live::Change;
use crate::app::tag_doc::TagDoc;
use crate::app::{tag_api, world::Source};

mod course;
mod effects;
mod kind;
mod live;
mod place;
mod range;
pub mod stage;

pub use kind::Kind;
pub use place::{Place, TryOptions};
use place::Effects;
use stage::{Pose, Spot};

/// The player's saved place, kept in the game while a tag is tried.
const SLOT: &str = "ick-try";
/// How long the player may take to be in the level.
const ARRIVE: Duration = Duration::from_secs(40);
/// How long typing rests before the thing is made again.
const QUIET: Duration = Duration::from_millis(400);
/// Frames the pane is not drawn before what it started is put away.
const UNSEEN: u32 = 30;
/// Player starts looked over for room.
const STARTS: usize = 8;

/// A part of the stage a vehicle is put at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Start,
    Ramp,
    Slope,
    Drop,
}

impl Part {
    pub const ALL: [Self; 4] = [Self::Start, Self::Ramp, Self::Slope, Self::Drop];

    pub fn id(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Ramp => "ramp",
            Self::Slope => "slope",
            Self::Drop => "drop",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Try { kind: Kind, tag: TagId, seat: Option<String> },
    Stop,
    /// A new one, at the start.
    Again,
    Upright,
    Seat(String),
    Go(Part),
    /// Another weapon in the player's hands.
    Hold(TagId),
}

/// Readings reported by the vehicle at the end of the trace.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveTelemetry {
    pub rpm: u32,
    pub gear: u8,
    /// Negative is left.
    pub steering_degrees: i16,
    pub wheels_down: [bool; 4],
}

/// What the pane and `preview.state` read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub place: Place,
    effects: Effects,
    /// The player has the subject and the pane can show its first frame.
    pub live: bool,
    pub restart: Option<String>,
    /// Fractions from the live object, independent of the still model's hits.
    pub vitality: Option<[f32; 2]>,
    /// Stream epoch, tick, ticks per second and world units per second.
    pub speed: Option<(u64, u64, f64, f32)>,
    pub drive: Option<DriveTelemetry>,
    /// What is tried, from the press of Try it until all is put away.
    pub on: Option<(Kind, TagId)>,
    /// What it waits for.
    pub busy: Option<&'static str>,
    pub leaving: bool,
    /// The stage stands. False on the level's own ground.
    pub stage: bool,
    pub seats: Vec<String>,
    pub seat: Option<String>,
    /// The weapon handed over.
    pub holds: Option<TagId>,
    /// The thing, as the game names it.
    pub thing: Option<String>,
    /// Why the last one ended, or what the last call could not do.
    pub why: Option<String>,
    /// What `why` is about.
    pub(super) of: Option<(Kind, TagId)>,
    /// Frames since the pane drew it.
    pub unseen: u32,
    /// The pane has drawn it, so it ends when the pane goes.
    pub(super) pane: bool,
}

impl View {
    /// A request can fail before the game is ready for its first step.
    pub(super) fn refused(&mut self, request: &Request, why: &str) {
        if let Request::Try(Op::Try { kind, tag, .. }) = request {
            self.of = Some((*kind, *tag));
            self.why = Some(why.to_owned());
        }
    }

    fn phase(&self, waiting: bool) -> &'static str {
        if self.leaving {
            "stopping"
        } else if self.live {
            "running"
        } else if self.on.is_some() || waiting {
            "starting"
        } else {
            "still"
        }
    }

    /// The pane shows it this frame.
    pub fn seen(&mut self) {
        self.unseen = 0;
        self.pane = true;
    }

    /// An API request can arrive with the tag open on another tab.
    pub fn first_tab(&self, tag: TagId) -> Option<Kind> {
        self.on.filter(|&(_, id)| id == tag && !self.pane && !self.leaving).map(|(kind, _)| kind)
    }

    /// Why trying `tag` as `kind` ended or did not start.
    pub fn ended(&self, kind: Kind, tag: TagId) -> Option<&str> {
        self.why.as_deref().filter(|_| self.on.is_none() && self.of == Some((kind, tag)))
    }

    /// Whether `tag` is being tried as `kind`.
    pub fn is(&self, kind: Kind, tag: TagId) -> bool {
        self.on == Some((kind, tag)) && !self.leaving
    }
}

/// The state as `preview.state` answers it.
pub fn wire(app: &App) -> Value {
    let v = &app.pairing.trying;
    let waiting = queued(app).is_some();
    let place = if v.on.is_some() { v.place } else { app.pairing.trial_options.place };
    let options = app.pairing.trial_options;
    let effects = if v.on.is_some() { v.effects } else { options.for_trial(crate::theme::motion::reduced()) };
    let name = |id: TagId| crate::app::edit_lines::tag_ref(&app.tags, id);
    json!({
        "phase": v.phase(waiting),
        "place": place.id(),
        "effects": options.effects,
        "range_effects": match effects {
            Effects::Off => "off",
            Effects::Glow => "glow",
            Effects::Full => "full",
        },
        "restart": v.restart,
        "body": v.vitality.map(|v| v[0]),
        "shield": v.vitality.map(|v| v[1]),
        "speed": v.speed.map(|(_, _, _, speed)| speed),
        "speed_tick": v.speed.map(|(_, tick, _, _)| tick),
        "on": v.on.is_some(),
        "as": v.on.map(|(kind, _)| kind.id()),
        "tag": v.on.map(|(_, tag)| name(tag)),
        "ready": v.live && !v.leaving && v.busy.is_none(),
        "busy": v.busy,
        "stage": v.stage,
        "thing": v.thing,
        "seats": v.seats,
        "seat": v.seat,
        "holds": v.holds.map(name),
        "keys": app.pairing.input.captured(),
        "why": v.why,
        "starting": if v.phase(waiting) == "starting" {
            v.busy.or_else(|| queued(app).map(|(k, _)| need_of(k).reason()))
        } else { None },
    })
}

/// Why `tag` cannot be tried as `kind` now.
pub fn off(app: &App, kind: Kind, tag: TagId) -> Option<String> {
    if app.browsing().is_some() {
        return Some("Open the level first: this one is only looked at".into());
    }
    let Some(t) = app.tags.tag(tag) else { return Some("The open level does not have it".into()) };
    if !Kind::of(t.group).contains(&kind) {
        return Some(format!("There is nothing to {} here", if kind == Kind::Damage { "break" } else { kind.id() }));
    }
    if app.cinematics.possessed.is_some() || app.cinematics.take.is_some() {
        return Some("Release the actor in Cinematics first".into());
    }
    if app.pairing.trial_options.place == Place::Range {
        if app.pairing.game_start() == super::pair::GameStart::Never {
            return Some(super::pair::GAME_NEVER.into());
        }
        return (!app.session.is_open()).then(|| "Open a level to supply the range's tags".into());
    }
    let published = app.pairing.published.as_ref();
    let ready = match published.and_then(|p| p["stance"].as_str()) {
        Some("playing" | "edit") => Ok(()),
        Some("session_paused") => Err("The game is paused: resume it first".to_owned()),
        _ => Err(match published.and_then(|p| p["stance_why"].as_str()) {
            Some(why) => format!("The level's game is not ready: {why}"),
            None => "It is tried in the open level's game, and none is running".to_owned(),
        }),
    };
    // The game is started for it, or is on its way (`play::need`).
    if let Err(why) = ready
        && !need::can_wait(app, need_of(kind))
    {
        return Some(why);
    }
    None
}

fn need_of(kind: Kind) -> Need {
    match kind {
        Kind::Drive => Need::Drive,
        Kind::Fire => Need::Fire,
        Kind::Damage => Need::Damage,
    }
}

/// `tag` is tried as `kind` as soon as the game that starts for it is ready.
pub fn waits(app: &App, kind: Kind, tag: TagId) -> bool {
    queued(app) == Some((kind, tag))
}

fn queued(app: &App) -> Option<(Kind, TagId)> {
    app.pairing.requests.iter().chain(app.pairing.play_due.iter().map(|(_, r)| r)).find_map(|r| match r {
        Request::Try(Op::Try { kind, tag, .. }) => Some((*kind, *tag)),
        _ => None,
    })
}

/// Leaves `op` for the next frame, or says why not.
pub fn request(app: &mut App, op: Op) -> Result<(), String> {
    if op == Op::Stop && queued(app).is_some() {
        app.pairing.requests.retain(|r| !matches!(r, Request::Try(Op::Try { .. })));
        if matches!(app.pairing.play_due, Some((_, Request::Try(_)))) {
            app.pairing.play_due = None;
        }
        if app.pairing.trying.on.is_none() {
            return Ok(());
        }
    }
    let v = &app.pairing.trying;
    match &op {
        Op::Try { kind, tag, seat } => {
            if v.on.is_some() || queued(app).is_some() {
                return Err("It is being tried already".into());
            }
            if let Some(why) = off(app, *kind, *tag) {
                return Err(why);
            }
            if let Some(seat) = seat {
                has_seat(&seats(&app.tags, *tag), seat)?;
            }
            // Said now, not after the stage is up.
            if *kind == Kind::Fire {
                fired_by(&app.tags, *tag)?;
            }
            app.pairing.trying = View::default();
        }
        _ if v.on.is_none() => return Err("Nothing is being tried".into()),
        Op::Stop => {}
        _ if v.leaving => return Err("It is being put away".into()),
        _ if !v.live || v.busy.is_some() => return Err("Wait until it is ready".into()),
        Op::Again => {}
        Op::Hold(_) if v.on.is_some_and(|(kind, _)| kind == Kind::Drive) => return Err("Your hands are on the wheel".into()),
        Op::Hold(tag) if app.tags.tag(*tag).is_some_and(|t| &t.group.0 == b"weap") => {}
        Op::Hold(_) => return Err("Only a weapon of this level can be held".into()),
        _ if v.on.is_some_and(|(kind, _)| kind != Kind::Drive) => return Err("That is for a vehicle being driven".into()),
        Op::Seat(seat) => has_seat(&v.seats, seat)?,
        Op::Go(part @ (Part::Ramp | Part::Slope)) if !v.stage => {
            return Err(format!("There was no room for the stage here, so there is no {}", part.id()));
        }
        Op::Upright | Op::Go(_) => {}
    }
    app.pairing.requests.push(Request::Try(op));
    Ok(())
}

fn has_seat(seats: &[String], seat: &str) -> Result<(), String> {
    if seats.iter().any(|s| s == seat) {
        return Ok(());
    }
    Err(match seats {
        [] => "It has no seats".to_owned(),
        _ => format!("It has no seat {seat:?}: it has {}", seats.join(", ")),
    })
}

/// The labels of a vehicle's seats, the driver's first as the tag has them.
pub fn seats(doc: &TagDoc, tag: TagId) -> Vec<String> {
    let Ok(read) = tag_api::read_tag(doc, tag) else { return Vec::new() };
    let fields = &read["fields"];
    let rows = fields["seats"].as_array().or_else(|| fields["unit"]["seats"].as_array());
    rows.into_iter().flatten().filter_map(|s| s["label"].as_str()).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// The tags `tag` names, of the groups in `of`.
fn names(doc: &TagDoc, tag: TagId, of: &[&[u8; 4]]) -> Vec<TagId> {
    let links = doc.tag_refs(tag, None).links;
    links.iter().map(|l| l.tag).filter(|id| doc.tag(*id).is_some_and(|t| of.contains(&&t.group.0))).collect()
}

/// The weapon that shows `tag` when it is fired: itself, the first that
/// fires the projectile, or the first the effect comes from.
pub fn fired_by(doc: &TagDoc, tag: TagId) -> Result<TagId, String> {
    let entry = doc.tag(tag).ok_or("The open level does not have it")?;
    if &entry.group.0 == b"weap" {
        return Ok(tag);
    }
    let group = entry.group.0;
    let weapons: Vec<TagId> = doc.tags().iter().filter(|t| &t.group.0 == b"weap").map(|t| t.id).collect();
    if let Some(w) = weapons.iter().find(|w| names(doc, **w, &[&group]).contains(&tag)) {
        return Ok(*w);
    }
    let by_shot = |w: &&TagId| names(doc, **w, &[b"proj"]).into_iter().any(|p| names(doc, p, &[&group]).contains(&tag));
    if &group == b"effe"
        && let Some(w) = weapons.iter().find(by_shot)
    {
        return Ok(*w);
    }
    Err("No weapon of this level fires it".into())
}

/// The object tag that is made, and the kind the game lists it as.
fn made_of(doc: &TagDoc, tag: TagId) -> Result<(TagId, Made), String> {
    if doc.tag(tag).is_some_and(|t| &t.group.0 == b"bipd") {
        return Ok((tag, Made::Actor));
    }
    crate::app::subject::spawn_tag(doc, tag)
}

/// `tag` and what is read from when its object is made: its model and the
/// model's collision and physics.
fn family(doc: &TagDoc, tag: TagId) -> BTreeSet<TagId> {
    let mut out = BTreeSet::from([tag]);
    let models = names(doc, tag, &[b"hlmt"]);
    for model in &models {
        out.extend(names(doc, *model, &[b"mode", b"coll", b"phmo", b"jmad"]));
    }
    out.extend(models);
    out
}

/// One thing to do, in order.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    Build,
    Patch,
    Mark,
    Lay,
    Walk,
    /// Until the player is in the level.
    Arrive,
    /// The player to where they stand, out of any seat.
    Stand,
    Make(Pose),
    Sit,
    Give(TagId),
    Put(Pose),
    Keys,
    Delete,
    Recall,
    Lift,
    /// Edit or Play, as it was.
    Rest,
    /// The World's camera, as it was, once the game rests.
    Settle,
}

impl Step {
    /// What the pane says while it is done.
    fn words(&self) -> &'static str {
        match self {
            Self::Build => "Building the range",
            Self::Patch => "Sending the changes",
            Self::Mark | Self::Lay => "Laying the stage",
            Self::Walk | Self::Arrive | Self::Stand => "Going there",
            Self::Make(_) => "Making it",
            Self::Sit => "Getting in",
            Self::Give(_) => "Handing it over",
            Self::Put(_) => "Putting it there",
            Self::Keys => "Taking the keys",
            Self::Delete | Self::Recall | Self::Lift | Self::Rest | Self::Settle => "Putting the level back",
        }
    }
}

/// How the game stood before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Was {
    Playing,
    /// Edit, the Spartan frozen where he stood.
    Frozen,
    /// Edit, with no Spartan in play.
    Resting,
}

struct Before {
    was: Was,
    camera: Camera,
    view: camera::Mode,
    asked: Source,
    /// The weapon in the player's hands.
    weapon: Option<TagId>,
}

struct On {
    world: u64,
    effects: Effects,
    building: Option<range::Building>,
    range: Option<range::Running>,
    frame: Option<u64>,
    live: bool,
    restart: Option<String>,
    kind: Kind,
    tag: TagId,
    /// What is made for it: the vehicle, or the object of a model.
    make: Option<(TagId, Made)>,
    /// The weapon fired.
    weapon: Option<TagId>,
    /// Tags whose edits the thing is made again for.
    of: BTreeSet<TagId>,
    pairing: u64,
    /// The level the player arrived in.
    epoch: Option<Option<u64>>,
    before: Before,
    spot: Spot,
    laid: bool,
    marked: bool,
    armed: bool,
    seats: Vec<String>,
    seat: Option<String>,
    thing: Option<ObjectId>,
    queue: VecDeque<Step>,
    flight: Option<(u64, Step)>,
    /// Since when the step at the front has waited.
    since: Option<Instant>,
    owed: Option<Instant>,
    leaving: bool,
    why: Option<String>,
}

#[derive(Default)]
pub(super) struct State {
    on: Option<Box<On>>,
    ticket: u64,
    /// Asked for while another is put away.
    next: Option<Op>,
}

impl State {
    pub(super) fn in_range(&self) -> bool {
        self.on.as_ref().is_some_and(|on| on.building.is_some() || on.range.is_some())
    }

    /// Whether a tag is being tried: the subject does not stand meanwhile.
    pub(super) fn is_on(&self) -> bool {
        self.on.is_some()
    }
}

/// How a step went.
enum Went {
    Done,
    Waits,
    /// A call is out for it.
    Sent,
}

impl Play {
    /// `Request::Try`.
    pub(super) fn try_request(&mut self, app: &mut App, op: Op) {
        match op {
            Op::Try { .. } if self.trying.is_on() => {
                self.trying.next = Some(op);
                self.try_leave(app, None);
            }
            Op::Try { kind, tag, seat } => {
                if let Err(why) = self.try_start(app, kind, tag, seat) {
                    app.pairing.trying.why = Some(why.clone());
                    app.pairing.trying.of = Some((kind, tag));
                    app.error(why);
                }
            }
            Op::Stop => {
                self.trying.next = None;
                self.try_leave(app, None);
            }
            op => self.try_act(app, op),
        }
    }

    fn try_start(&mut self, app: &mut App, kind: Kind, tag: TagId, seat: Option<String>) -> Result<(), String> {
        if let Some(why) = off(app, kind, tag) {
            return Err(why);
        }
        let (make, weapon) = match kind {
            Kind::Fire => (None, Some(fired_by(&app.tags, tag)?)),
            _ => (Some(made_of(&app.tags, tag)?), None),
        };
        self.try_begin(app, kind, tag, make, weapon, seat)
    }

    /// Everything is known: the calls it needs are there, or nothing starts.
    fn try_begin(
        &mut self,
        app: &mut App,
        kind: Kind,
        tag: TagId,
        make: Option<(TagId, Made)>,
        weapon: Option<TagId>,
        seat: Option<String>,
    ) -> Result<(), String> {
        let options = app.pairing.trial_options;
        let range = options.place == Place::Range;
        let effects = options.for_trial(crate::theme::motion::reduced());
        let needs: &[&str] = match kind {
            Kind::Drive => &[sim::STATE_SET, sim::SPAWN, sim::OBJECT_DELETE, sim::UNIT_ENTER],
            Kind::Fire => &[sim::STATE_SET, sim::GIVE],
            Kind::Damage => &[sim::STATE_SET, sim::SPAWN, sim::OBJECT_DELETE],
        };
        let building = if range {
            let subject = make.map(|(id, _)| id).or(weapon).ok_or("Nothing to put on the range")?;
            Some(range::start(app, subject, kind == Kind::Drive, effects)?)
        } else {
            for method in needs {
                self.require_method(method)?;
            }
            None
        };
        let was = match self.stance(app) {
            _ if range => Was::Resting,
            super::mode_switch::Stance::Playing => Was::Playing,
            super::mode_switch::Stance::Edit if self.sim_paused() => Was::Frozen,
            super::mode_switch::Stance::Edit => Was::Resting,
            super::mode_switch::Stance::SessionPaused => return Err("The game is paused: resume it first".into()),
            super::mode_switch::Stance::Foreign(why) => return Err(format!("The level's game is not ready: {why}")),
        };
        let held = app.pairing.player().and_then(|(p, _)| p.held);
        let shown = app.pairing.shown.as_ref();
        let weapon_before = held.and_then(|held| shown?.objects.iter().find(|o| o.id == held)?.tag).map(TagId);
        let before = Before {
            was,
            camera: *app.session.camera(),
            view: app.pairing.view.mode(),
            asked: app.frame.world.asked,
            weapon: weapon_before,
        };
        let mut of = make.map_or_else(|| BTreeSet::from([tag]), |(id, _)| family(&app.tags, id));
        of.extend(weapon);
        let seats = if kind == Kind::Drive { seats(&app.tags, tag) } else { Vec::new() };
        let (spot, mut queue) = if range {
            (course::SPOT, VecDeque::from([Step::Build, Step::Arrive, Step::Stand]))
        } else {
            (spot_for(app, self.has_method(hot::WORLD_INSTANCE_SET)),
                VecDeque::from([Step::Mark, Step::Lay, Step::Walk, Step::Arrive, Step::Stand]))
        };
        queue.extend(fresh(kind, &spot, weapon));
        queue.push_back(Step::Keys);
        self.trying.on = Some(Box::new(On {
            world: app.session.world_rev(),
            effects,
            building,
            range: None,
            frame: None,
            live: false,
            restart: None,
            kind,
            tag,
            make,
            weapon,
            of,
            pairing: self.pairing_id,
            epoch: None,
            before,
            spot,
            laid: false,
            marked: false,
            armed: false,
            seat: seat.or_else(|| seats.first().cloned()),
            seats,
            thing: None,
            queue,
            flight: None,
            since: None,
            owed: None,
            leaving: false,
            why: None,
        }));
        app.pairing.trying = View::default();
        self.try_publish(app);
        Ok(())
    }

    /// Something done to the one that is on.
    fn try_act(&mut self, app: &App, op: Op) {
        let here = self.try_thing_at(app);
        let Some(on) = self.trying.on.as_mut().filter(|on| !on.leaving) else { return };
        on.why = None;
        match op {
            Op::Again => {
                on.queue.push_back(Step::Stand);
                on.queue.push_back(Step::Delete);
                on.queue.extend(fresh(on.kind, &on.spot, on.weapon));
            }
            Op::Upright => {
                let (pos, yaw) = here.unwrap_or((on.spot.start(on.kind), on.spot.yaw()));
                on.queue.push_back(Step::Put(upright([pos[0], pos[1], pos[2] + 2.0 * LIFT], yaw)));
            }
            Op::Seat(seat) => {
                on.seat = Some(seat);
                on.queue.extend([Step::Stand, Step::Sit]);
            }
            Op::Go(part) => {
                if let Some(pose) = on.spot.pose(part) {
                    on.queue.push_back(Step::Put(pose));
                }
            }
            Op::Hold(tag) => {
                on.weapon = Some(tag);
                on.queue.push_back(Step::Give(tag));
            }
            Op::Try { .. } | Op::Stop => {}
        }
    }

    /// Where the thing is, and the way it faces in degrees from +x.
    fn try_thing_at(&self, app: &App) -> Option<(Vec3, f32)> {
        let thing = self.trying.on.as_ref()?.thing?;
        let shown = app.pairing.shown.as_ref()?;
        let o = shown.objects.iter().find(|o| o.id == thing.key)?;
        Some((o.position, o.forward[1].atan2(o.forward[0]).to_degrees()))
    }

    /// Puts everything back: at once when it is stopped, or with `why` when
    /// it could not go on.
    fn try_leave(&mut self, app: &mut App, why: Option<String>) {
        app.pairing.input.request_release();
        let Some(on) = self.trying.on.as_mut() else { return };
        if on.leaving {
            return;
        }
        on.leaving = true;
        on.owed = None;
        if why.is_some() {
            on.why = why;
        }
        on.queue.clear();
        on.since = None;
        if on.building.is_some() || on.range.is_some() {
            self.try_done(app);
            return;
        }
        on.queue.extend([Step::Recall]);
        if on.armed
            && let Some(weapon) = on.before.weapon
        {
            on.queue.push_back(Step::Give(weapon));
        }
        on.queue.extend([Step::Delete, Step::Lift, Step::Rest, Step::Settle]);
    }

    /// The game it was in is gone, and what was made with it.
    fn try_gone(&mut self, app: &mut App) {
        let Some(on) = self.trying.on.take() else { return };
        self.close_range(app, &on);
        app.pairing.input.request_release();
        if app.session.world_rev() == on.world {
            *app.session.camera_mut() = on.before.camera;
            app.frame.world.asked = on.before.asked;
        }
        self.subject_again();
        self.try_publish(app);
        app.pairing.trying.why = on.why
            .or_else(|| app.pairing.exited.as_ref().map(|exit| exit.why.clone()))
            .or_else(|| Some("The level was loaded again, which ended it".into()));
    }

    /// After the writes the game took this frame: a field of the thing that
    /// is read only when it is made has it made again, once the typing rests.
    pub(super) fn try_follow(&mut self, app: &App, written: &[Change], now: Instant) {
        let Some(on) = self.trying.on.as_mut().filter(|on| !on.leaving) else { return };
        if on.range.is_some() || on.building.is_some() {
            return;
        }
        let ours = |c: &&Change| c.tag.is_some_and(|t| t == on.tag || on.of.contains(&t));
        if written.iter().filter(ours).any(|c| change_effects(&app.tags, c).iter().any(|(e, _)| *e == Effect::Reload)) {
            on.restart = Some("Restart the level to use this change".into());
        }
        let again = written.iter().filter(ours).any(|c| change_effects(&app.tags, c).iter().any(|(e, _)| *e == Effect::NextSpawn));
        if again {
            on.owed = Some(now + QUIET);
        }
    }

    /// Once a frame.
    pub(super) fn try_update(&mut self, app: &mut App, now: Instant) {
        if crate::api::tour_state::advance_drive(app) {
            return;
        }
        let view = &mut app.pairing.trying;
        view.unseen = view.unseen.saturating_add(1);
        let left = view.pane && view.unseen > UNSEEN;
        let Some(on) = self.trying.on.as_ref() else {
            if let Some(op) = self.trying.next.take() {
                self.try_request(app, op);
            }
            return;
        };
        crate::perf::keep_drawing("a tag tried in the game");
        if on.world != app.session.world_rev() {
            self.try_gone(app);
            return;
        }
        if on.building.is_some() || (on.range.is_some() && on.epoch.is_none()) {
            if left {
                self.try_leave(app, None);
            } else {
                self.try_steps(app, now);
                self.try_publish(app);
            }
            return;
        }
        let epoch = self.edits.epoch;
        if on.pairing != self.pairing_id || !self.is_paired() || !self.own_game() || on.epoch.is_some_and(|e| e != epoch) {
            self.try_gone(app);
            return;
        }
        // Edit pressed, or the page left: the level is wanted back.
        let stopped = on.epoch.is_some() && on.queue.is_empty() && on.flight.is_none() && self.rest(app) == super::mode_switch::Rest::Unmounted;
        if (left || stopped) && !on.leaving {
            self.try_leave(app, None);
        }
        self.range_changes(app);
        let here = self.try_thing_at(app);
        if let Some(on) = self.trying.on.as_mut()
            && on.queue.is_empty()
            && on.flight.is_none()
            && on.owed.is_some_and(|due| now >= due)
        {
            on.owed = None;
            let (pos, yaw) = here.unwrap_or((on.spot.start(on.kind), on.spot.yaw()));
            on.queue.extend([Step::Stand, Step::Delete]);
            on.queue.extend(fresh(on.kind, &on.spot, on.weapon).into_iter().map(|step| match step {
                Step::Make(_) => Step::Make(upright(pos, yaw)),
                step => step,
            }));
        }
        self.try_steps(app, now);
        self.try_publish(app);
    }

    fn try_steps(&mut self, app: &mut App, now: Instant) {
        loop {
            let Some(on) = self.trying.on.as_mut().filter(|on| on.flight.is_none()) else { return };
            let Some(step) = on.queue.front().cloned() else { return };
            let since = *on.since.get_or_insert(now);
            match self.try_step(app, &step, now) {
                Ok(Went::Waits) if step == Step::Build || now.saturating_duration_since(since) < ARRIVE => return,
                Ok(Went::Waits) if step == Step::Settle => self.try_done(app),
                Ok(Went::Waits) if step == Step::Keys => self.try_leave(app, Some("The game did not send a picture".into())),
                Ok(Went::Waits) => self.try_leave(app, Some("The player did not get there: try it again".into())),
                Ok(Went::Done) => self.try_pop(),
                Ok(Went::Sent) => {
                    self.try_pop();
                    return;
                }
                Err(why) => {
                    self.try_pop();
                    self.try_failed(app, &step, why);
                }
            }
        }
    }

    fn try_pop(&mut self) {
        if let Some(on) = self.trying.on.as_mut() {
            on.queue.pop_front();
            on.since = None;
        }
    }

    fn try_send(&mut self, step: &Step, method: &str, params: Value) -> Result<Went, String> {
        self.require_method(method)?;
        self.trying.ticket += 1;
        let ticket = self.trying.ticket;
        if let Some(on) = self.trying.on.as_mut() {
            on.flight = Some((ticket, step.clone()));
        }
        self.call(method, params, Purpose::Try(ticket));
        Ok(Went::Sent)
    }

    fn try_step(&mut self, app: &mut App, step: &Step, now: Instant) -> Result<Went, String> {
        let Some(on) = self.trying.on.as_ref() else { return Ok(Went::Waits) };
        let player = format!("player.{}", app.pairing.player().map_or(0, |(p, _)| p.index));
        match step {
            Step::Build => self.try_launch_range(app),
            Step::Patch => self.range_patch(app),
            Step::Mark if app.pairing.player().is_none() => Ok(Went::Done),
            Step::Mark => self.try_send(step, sim::PLAYER_MARK, json!({"slot": SLOT, "player": player})),
            Step::Lay if !on.spot.built => Ok(Went::Done),
            Step::Lay => {
                let made = on.spot.instances(on.kind == Kind::Fire);
                self.try_send(step, hot::WORLD_INSTANCE_SET, json!({"instances": made}))
            }
            Step::Walk => {
                let at = on.spot.stand(on.kind);
                self.feedback.clear_moves();
                self.walk_here(app, Some(at));
                Ok(Went::Done)
            }
            Step::Arrive => {
                if let Some(range) = &on.range {
                    if self.package_preview.as_ref() != Some(&range.built.package) || self.pairing_id != on.pairing {
                        return Err(app.pairing.exited.as_ref().map(|e| e.why.clone())
                            .unwrap_or_else(|| "The range closed before the player arrived".into()));
                    }
                    if let Some(why) = &app.pairing.start_failure {
                        return Err(why.clone());
                    }
                    if let super::Conn::Lost(why) = &self.conn {
                        return Err(why.clone());
                    }
                    if !self.own_reached || !self.is_paired() || self.edits.epoch.is_none() {
                        return Ok(Went::Waits);
                    }
                    if self.edits.checksum != Some(range.built.checksum) {
                        return Err("The game loaded a different map from the range".into());
                    }
                }
                if let Some(why) = self.refused_move_at(now) {
                    return Err(why.to_owned());
                }
                let there = self.is_playing(app)
                    && self.waiting == Waiting::Idle
                    && self.pending_spawn.is_none()
                    && self.edits.opening_walk.is_none()
                    && !self.feedback.moving()
                    && app.pairing.player().is_some_and(|(p, _)| p.local_user.is_some());
                if !there {
                    return Ok(Went::Waits);
                }
                let epoch = self.edits.epoch;
                if let Some(on) = self.trying.on.as_mut() {
                    on.epoch = Some(epoch);
                }
                Ok(Went::Done)
            }
            Step::Stand => {
                let params = json!({"player": player, "pos": on.spot.stand(on.kind), "yaw": on.spot.yaw(), "pitch": 0.0});
                self.try_send(step, sim::STATE_SET, params)
            }
            Step::Make(pose) => {
                let Some((tag, _)) = on.make else { return Ok(Went::Done) };
                let tag = on.in_game(&app.tags, tag)?;
                let yaw = pose.forward[1].atan2(pose.forward[0]).to_degrees();
                self.try_send(step, sim::SPAWN, subject::spawn_params(format!("{:#010x}", tag.0), pose.pos, Some(yaw)))
            }
            Step::Sit => {
                let Some(thing) = on.thing else { return Ok(Went::Done) };
                let mut params = json!({"unit": player, "vehicle": thing.to_string()});
                if let Some(seat) = &on.seat {
                    params["seat"] = json!(seat);
                }
                self.try_send(step, sim::UNIT_ENTER, params)
            }
            Step::Give(tag) => {
                let tag = on.in_game(&app.tags, *tag)?;
                let params = json!({"player": player, "weapon": format!("{:#010x}", tag.0)});
                self.try_send(step, sim::GIVE, params)
            }
            Step::Put(pose) => {
                let Some(thing) = on.thing else { return Err("There is nothing to put there: start over".into()) };
                let params = json!({"id": thing.to_string(), "pos": pose.pos, "forward": pose.forward, "up": pose.up});
                self.try_send(step, sim::OBJECT_SET, params)
            }
            Step::Keys => {
                if app.pairing.trying.pane {
                    let frame = app.pairing.picture.as_ref().and_then(|p| p.frame()).map(|f| f.present);
                    if let Some(picture) = &app.pairing.picture
                        && let super::picture::State::Failed(why) = picture.state(now)
                    {
                        return Err(why);
                    }
                    // A frame of the right level can still predate the
                    // player's move, the seat or the change of weapon.
                    if on.frame.is_none() {
                        let last = frame.unwrap_or_default().max(self.status.as_ref().map_or(0, |s| s.at.present));
                        self.trying.on.as_mut().unwrap().frame = Some(last);
                        return Ok(Went::Waits);
                    }
                    if frame <= on.frame || !self.picture_shown(app) {
                        return Ok(Went::Waits);
                    }
                    app.pairing.input.request_capture();
                }
                self.trying.on.as_mut().unwrap().live = true;
                Ok(Went::Done)
            }
            Step::Delete => {
                let Some(thing) = on.thing else { return Ok(Went::Done) };
                self.try_send(step, sim::OBJECT_DELETE, json!({"id": thing.to_string()}))
            }
            Step::Recall if !on.marked => Ok(Went::Done),
            Step::Recall => self.try_send(step, sim::PLAYER_RECALL, json!({"slot": SLOT})),
            Step::Lift if !on.laid => Ok(Went::Done),
            Step::Lift => {
                let ids = stage::ids(on.kind == Kind::Fire);
                self.try_send(step, hot::WORLD_INSTANCE_REMOVE, json!({"ids": ids}))
            }
            Step::Rest => {
                let (was, view) = (on.before.was, on.before.view);
                match was {
                    Was::Playing if self.is_playing(app) => app.pairing.view.choose(view, None),
                    Was::Frozen if self.is_playing(app) => self.pause_request(app),
                    Was::Resting => self.stop_request(app),
                    Was::Playing | Was::Frozen => {}
                }
                Ok(Went::Done)
            }
            Step::Settle => {
                let playing = on.before.was == Was::Playing;
                if !playing && (self.is_playing(app) || self.figure_wait.is_some()) {
                    return Ok(Went::Waits);
                }
                self.try_done(app);
                Ok(Went::Waits)
            }
        }
    }

    /// All is put away: the World is looked at from where it was.
    fn try_done(&mut self, app: &mut App) {
        let Some(on) = self.trying.on.take() else { return };
        self.close_range(app, &on);
        if !self.is_playing(app) {
            // The camera does not fly out of the player's head: it never
            // left.
            self.spartan = None;
            app.pairing.flight = None;
        }
        *app.session.camera_mut() = on.before.camera;
        app.frame.world.asked = on.before.asked;
        self.subject_again();
        self.try_publish(app);
        app.pairing.trying.why = on.why;
    }

    /// `step` did not go. What is only tidying goes on; what the try is made
    /// of ends it.
    fn try_failed(&mut self, app: &mut App, step: &Step, why: String) {
        let Some(on) = self.trying.on.as_mut() else { return };
        match step {
            Step::Patch => on.restart = Some(format!("Restart the range to use this change. {why}")),
            // With no Spartan yet there is no place to go back to.
            Step::Mark | Step::Recall => app.log_debug(format!("trying it in the game: {why}")),
            Step::Lay => self.try_on_ground(app),
            _ if on.leaving => {
                app.log_debug(format!("putting the level back: {why}"));
                if *step == Step::Delete {
                    on.thing = None;
                }
            }
            Step::Delete => on.thing = None,
            Step::Sit => self.try_leave(app, Some(format!("You could not get in: {why}"))),
            Step::Put(_) => on.why = Some(why),
            _ => self.try_leave(app, Some(why)),
        }
    }

    /// The game does not hold the stage up: the level's own ground does.
    fn try_on_ground(&mut self, app: &App) {
        let Some(on) = self.trying.on.as_mut().filter(|on| !on.leaving) else { return };
        on.spot = ground_spot(app);
        // What was made of the old place.
        let weapon = on.weapon;
        on.queue.retain(|s| !matches!(s, Step::Make(_) | Step::Sit | Step::Give(_) | Step::Keys));
        on.queue.extend(fresh(on.kind, &on.spot, weapon));
        on.queue.push_back(Step::Keys);
    }

    /// The answer to one of the calls.
    pub(super) fn try_answer(&mut self, app: &mut App, ticket: u64, result: Result<Value, RpcError>) {
        let Some(on) = self.trying.on.as_mut() else { return };
        let Some((_, step)) = on.flight.take_if(|(t, _)| *t == ticket) else { return };
        let reply = match result {
            Ok(reply) => reply,
            Err(e) => return self.try_failed(app, &step, e.message),
        };
        match step {
            Step::Patch => on.acknowledge(&reply),
            Step::Mark => on.marked = true,
            Step::Lay => {
                on.laid = true;
                if reply["collides"] != true || reply["bodies"] != true {
                    // It stands there and holds nothing: it goes at once.
                    on.queue.push_front(Step::Lift);
                    self.try_on_ground(app);
                }
            }
            Step::Lift => on.laid = false,
            Step::Make(_) => {
                let kind = on.make.map_or(Made::Vehicle, |(_, kind)| kind);
                on.thing = reply["object"].as_str().and_then(|hex| ObjectId::parse(&format!("{}.{hex}", kind.as_str())));
                if on.thing.is_none() {
                    self.try_leave(app, Some("The game did not say what it made".into()));
                }
            }
            Step::Give(_) => on.armed = !on.leaving,
            Step::Delete => on.thing = None,
            _ => {}
        }
    }

    fn try_publish(&self, app: &mut App) {
        if crate::api::tour_state::game_readings() {
            return;
        }
        let was = std::mem::take(&mut app.pairing.trying);
        app.pairing.trying = match &self.trying.on {
            None => View { why: was.why, of: was.of, ..View::default() },
            Some(on) => View {
                effects: on.effects,
                place: if on.range.is_some() || on.building.is_some() { Place::Range } else { Place::Level },
                live: on.live && !on.leaving,
                restart: on.restart.clone(),
                speed: on.thing.filter(|_| on.live && !on.leaving && on.kind == Kind::Drive).and_then(|thing| {
                    let sample = app.pairing.shown.as_ref().filter(|s| !s.stale)?;
                    let rate = app.pairing.mirror.as_ref()?.tick_rate()?;
                    let object = sample.objects.iter().find(|o| o.id == thing.key)?;
                    let [x, y, z] = object.velocity;
                    let speed = x.hypot(y).hypot(z);
                    (speed.is_finite() && rate.is_finite() && rate > 0.0).then_some((sample.epoch, sample.tick, rate, speed))
                }),
                drive: None,
                vitality: on.thing.filter(|_| on.kind == Kind::Damage).and_then(|thing| {
                    let object = app.pairing.shown.as_ref()?.objects.iter().find(|o| o.id == thing.key)?;
                    Some([object.body, object.shield])
                }),
                on: Some((on.kind, on.tag)),
                busy: on.flight.as_ref().map(|(_, step)| step).filter(|s| **s != Step::Patch)
                    .or(on.queue.front()).map(Step::words),
                leaving: on.leaving,
                stage: on.range.is_some() || (on.laid && on.spot.built),
                seats: on.seats.clone(),
                seat: on.seat.clone(),
                holds: on.weapon,
                thing: on.thing.map(|t| t.to_string()),
                why: on.why.clone(),
                of: Some((on.kind, on.tag)),
                unseen: was.unseen,
                pane: was.pane,
            },
        };
    }
}

/// What makes a new one of it, after the player stands.
fn fresh(kind: Kind, spot: &Spot, weapon: Option<TagId>) -> Vec<Step> {
    let make = Step::Make(upright(spot.start(kind), spot.yaw() + if kind == Kind::Damage { 90.0 } else { 0.0 }));
    match kind {
        Kind::Drive => vec![make, Step::Sit],
        Kind::Fire => weapon.map(Step::Give).into_iter().collect(),
        Kind::Damage => std::iter::once(make).chain(weapon.map(Step::Give)).collect(),
    }
}

/// Level, facing `yaw` degrees from +x.
fn upright(pos: Vec3, yaw: f32) -> Pose {
    let (s, c) = yaw.to_radians().sin_cos();
    Pose { pos, forward: [c, s, 0.0], up: [0.0, 0.0, 1.0] }
}

/// Where the World looks, then the level's player starts.
fn near(app: &App) -> Vec<Vec3> {
    let mut out = vec![app.session.camera().target];
    if let Some(s) = app.session.scenario() {
        let starts = 0..s.block(BlockKind::StartingLocations).len().min(STARTS);
        out.extend(starts.filter_map(|n| s.get(BlockKind::StartingLocations, n, "position").ok()?.as_vec3()));
    }
    out
}

fn spot_for(app: &App, stage: bool) -> Spot {
    let cast = |ray: &scenario_edit::geometry::Ray| app.session.surface_hit(ray);
    if !stage {
        return ground_spot(app);
    }
    stage::find(&near(app), &cast).unwrap_or_else(|| ground_spot(app))
}

/// The ground under where the World looks, for a level with no room.
fn ground_spot(app: &App) -> Spot {
    let at = super::ground(app, app.session.camera().target);
    let ahead = app.session.camera().forward();
    let quarter = (ahead[1].atan2(ahead[0]) / std::f32::consts::FRAC_PI_2).round().rem_euclid(4.0) as u8;
    Spot { at: [at[0], at[1], at[2] - LIFT], quarter, built: false }
}

// The tests drive `play::testing::fake`, a Unix-socket game.
#[cfg(all(test, unix))]
mod tests;
