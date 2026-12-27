//! Being a character or a vehicle of the running level
//! (docs/apps/studio/editor-play.md, "Get in or take over"): a vehicle is
//! sat in by the player's own body, a character is taken over, and one key
//! gives either back.
//!
//! ```text
//!  Play bar, Game menu, a vehicle's menu, a controller's Menu
//!    -> take    the game's sim.unit.enter or unit.possess, then the keys
//!  Escape, a controller's Menu, the Play bar, the Game menu
//!    -> give_back   sim.vehicle.unload or unit.release; the keys stay
//! ```
//!
//! The calls go on the session's own link. Who is near is read when it is
//! asked for and after a change, never on the render path. One call at a
//! time keeps a double click from taking or giving back a second body.
use agent_proto::sim::method as sim;
use agent_proto::{Phase, RpcError, possess as wire};
use map::TagId;
use scenario_edit::BlockKind;
use scenario_edit::geometry::{Vec3, dot, sub};
use serde_json::{Value, json};

use super::select::{self, BIPED, VEHICLE};
use super::{Play, camera, link::Purpose, mode_switch::Stance, need, pair::Request};
use crate::App;
use crate::app::tag_tree::leaf;
use crate::app::world::Source;
use crate::fields::row;
use crate::viewport::mirror::WorldPoses;

/// A live character or vehicle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Body {
    /// The game's handle of it.
    pub unit: u32,
    pub vehicle: bool,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    Refresh,
    Take(Body),
    Release,
    Ability(String),
}

impl Op {
    fn call(&self, app: &App) -> (&'static str, Value) {
        let state = &app.pairing.possession;
        match self {
            Self::Refresh => (wire::TARGETS, json!({})),
            Self::Take(body) if body.vehicle => {
                let player = app.pairing.player().map_or(0, |(p, _)| p.index);
                (sim::UNIT_ENTER, json!({"unit": format!("player.{player}"), "vehicle": vehicle_id(body.unit)}))
            }
            Self::Take(body) => (wire::POSSESS, json!({"unit": hex(body.unit)})),
            Self::Release => match &state.seat {
                Some(seat) => (sim::VEHICLE_UNLOAD, json!({"vehicle": vehicle_id(seat.body.unit)})),
                None => (wire::RELEASE, json!({})),
            },
            Self::Ability(id) => (wire::ABILITY, json!({"id": id, "unit": state.held().map(|p| &p.unit)})),
        }
    }

    /// What did not happen, when the game says no.
    fn failed(&self) -> &'static str {
        match self {
            Self::Refresh => "Who is near could not be read",
            Self::Take(body) if body.vehicle => "You could not get in",
            Self::Take(_) => "It could not be taken over",
            Self::Release => "It could not be given back",
            Self::Ability(_) => "That could not be done",
        }
    }
}

fn hex(unit: u32) -> String {
    format!("{unit:08x}")
}

fn unhex(unit: &str) -> Option<u32> {
    u32::from_str_radix(unit, 16).ok()
}

fn vehicle_id(unit: u32) -> String {
    format!("vehicle.{unit:08x}")
}

/// The vehicle the player was put in.
#[derive(Debug)]
struct Seat {
    body: Body,
    /// The level has shown them in it: once it does not, they got out.
    seen: bool,
}

#[derive(Default, Debug)]
pub(crate) struct State {
    pub snapshot: Option<wire::Targets>,
    pub error: Option<String>,
    pending: Option<(u64, Op)>,
    sequence: u64,
    observed: bool,
    /// The target may leave the candidate list when it becomes the player.
    name: Option<String>,
    seat: Option<Seat>,
    /// The one asked for last, for its name.
    took: Option<Body>,
    /// The keys go with the body that was asked for.
    keys: bool,
    /// The last giving back was refused: Escape frees the mouse instead.
    stuck: bool,
}

impl State {
    pub fn clear(&mut self) {
        *self = Self {
            sequence: self.sequence,
            ..Default::default()
        };
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn held(&self) -> Option<&wire::Possessed> {
        self.snapshot.as_ref()?.possessed.as_ref()
    }

    /// The name of the vehicle the player was put in, or of the character
    /// they are.
    pub fn label(&self) -> Option<&str> {
        if let Some(seat) = &self.seat {
            return Some(&seat.body.name);
        }
        let held = self.held()?;
        Some(self.name.as_deref().unwrap_or(&held.unit))
    }

    /// The player sits in a vehicle they were put in.
    pub fn seated(&self) -> bool {
        self.seat.is_some()
    }

    /// The keys that count while the game has the keyboard.
    pub fn input_hint(&self) -> Option<String> {
        let mut parts = vec![self.label()?.to_owned()];
        if !self.seated() {
            let abilities = self.snapshot.iter().flat_map(|s| &s.abilities);
            parts.extend(abilities.zip(POWERS).map(|(ability, key)| format!("{key} {}", ability.label)));
        }
        let back = if self.seated() { "get out" } else { "back to your own body" };
        parts.push(format!("Esc, or Menu on a controller: {back}"));
        Some(parts.join(" · "))
    }

    pub fn status(&self) -> Value {
        json!({
            "busy": self.busy(),
            "error": self.error,
            "snapshot": self.snapshot,
            "vehicle": self.seat.as_ref().map(|s| json!({"unit": hex(s.body.unit), "name": s.body.name})),
        })
    }

    fn start(&mut self, op: Op) -> u64 {
        self.sequence += 1;
        self.pending = Some((self.sequence, op));
        self.error = None;
        self.stuck = false;
        self.sequence
    }

    fn operation(&self, id: u64) -> Option<&Op> {
        self.pending.as_ref().filter(|p| p.0 == id).map(|p| &p.1)
    }

    fn accept(&mut self, snapshot: wire::Targets) {
        if self.held() != snapshot.possessed.as_ref() {
            self.name = snapshot.possessed.as_ref().and_then(|held| {
                self.snapshot
                    .iter()
                    .chain(std::iter::once(&snapshot))
                    .flat_map(|s| &s.targets)
                    .find(|t| t.unit == held.unit)
                    .map(|t| t.name.clone())
                    .or_else(|| self.took.as_ref().filter(|b| unhex(&held.unit) == Some(b.unit)).map(|b| b.name.clone()))
            });
            self.observed = false;
        }
        self.snapshot = Some(snapshot);
    }
}

/// The keys of a character's abilities, in the menu's order: nobody has more
/// than three.
pub(crate) const POWERS: [&str; 3] = ["F7", "F8", "F9"];

const PLAY_FIRST: &str = "Play the level first (F5)";
const RESUME: &str = "Let the level run first (F6)";
const RECORDING: &str = "Let go of the actor in Cinematics first";
const BUSY: &str = "Wait for the game to answer";

/// Whether the running level can be asked, or only read (`read`).
fn ready(app: &App, read: bool) -> Result<(), String> {
    let game = app.pairing.published.as_ref().ok_or(PLAY_FIRST)?;
    match game["stance"].as_str() {
        Some("playing") => {}
        Some("edit") if read => {}
        Some("edit" | "session_paused") if app.pairing.held => return Err(PLAY_FIRST.into()),
        Some("edit" | "session_paused") => return Err(RESUME.into()),
        _ => {
            let runs = !app.pairing.held && app.pairing.link.as_deref().and_then(|l| l.own.as_ref()).is_some_and(|own| own.running);
            let why = game["stance_why"].as_str().filter(|_| runs);
            return Err(why.map_or_else(|| PLAY_FIRST.to_owned(), |why| format!("The level's game is not ready: {why}")));
        }
    }
    if !read && (app.cinematics.possessed.is_some() || app.cinematics.take.is_some()) {
        return Err(RECORDING.into());
    }
    Ok(())
}

/// Why nobody can be taken over, or given back, now.
pub(crate) fn off(app: &App) -> Option<String> {
    ready(app, false).err()
}

pub(crate) fn request(app: &mut App, op: Op) -> Result<(), String> {
    let state = &app.pairing.possession;
    if state.busy() {
        return Err(BUSY.into());
    }
    ready(app, op == Op::Refresh)?;
    match &op {
        Op::Ability(id)
            if state.held().is_none() || !state.snapshot.iter().flat_map(|s| &s.abilities).any(|a| a.id == *id) =>
        {
            return Err("Who you are now cannot do that".into());
        }
        Op::Release if state.label().is_none() => return Err("You are in your own body".into()),
        _ => {}
    }
    let id = app.pairing.possession.start(op);
    app.pairing.requests.push(Request::Possession(id));
    Ok(())
}

/// The live character or vehicle `unit` of the level that is shown.
fn body(app: &App, unit: u32) -> Option<Body> {
    let o = app.pairing.shown.as_ref()?.objects.iter().find(|o| o.id == unit)?;
    if !matches!(o.kind, BIPED | VEHICLE) {
        return None;
    }
    let vehicle = o.kind == VEHICLE;
    let name = o.tag.and_then(|t| app.tags.tag(TagId(t))).map(|t| row::words(leaf(&t.name)));
    let name = name.unwrap_or_else(|| if vehicle { "The vehicle" } else { "The character" }.to_owned());
    Some(Body { unit, vehicle, name })
}

/// The live one the game calls `unit` (eight hex digits), as the level shows
/// it or as the list of who is near has it.
pub(crate) fn find(app: &App, unit: &str) -> Result<Body, String> {
    let id = unhex(unit);
    let listed = app.pairing.possession.snapshot.iter().flat_map(|s| &s.targets).find(|t| t.unit == unit);
    let listed = listed.zip(id).map(|(t, unit)| Body { unit, vehicle: false, name: t.name.clone() });
    listed.or_else(|| body(app, id?)).ok_or_else(|| "Nobody alive in the level has that handle: refresh the list".to_owned())
}

/// The player is it already, or sits in it, or it is the body they left.
fn mine(app: &App, unit: u32) -> bool {
    let own = app.pairing.player().is_some_and(|(p, o)| p.unit == Some(unit) || o.parent == Some(unit));
    let held = app.pairing.possession.held().is_some_and(|h| [&h.unit, &h.own].into_iter().any(|u| unhex(u) == Some(unit)));
    own || held
}

/// What the placement `entry` is in the running level, for its menu, or why
/// it cannot be got into now.
pub(crate) fn placed(app: &App, entry: (BlockKind, usize)) -> Result<u32, String> {
    ready(app, false)?;
    match select::object_of(app, entry) {
        Some(unit) if mine(app, unit) => Err("You are in it".into()),
        Some(unit) => Ok(unit),
        None => Err("It is not in the running level now".into()),
    }
}

/// How far beside a vehicle the player is put before getting in, and over
/// its origin, world units.
const BESIDE: f32 = 1.5;
const OVER: f32 = 0.5;

/// Where the player stands to get into the placement `entry`: at its left,
/// where its driver gets in.
pub(crate) fn beside(app: &App, (kind, index): (BlockKind, usize)) -> Option<Vec3> {
    let marker = app.session.markers().iter().find(|m| m.block == kind && m.index == index)?;
    let (at, left) = (marker.position, marker.axes[1]);
    Some([at[0] + left[0] * BESIDE, at[1] + left[1] * BESIDE, at[2] + left[2] * BESIDE + OVER])
}

/// Why the placement `entry` cannot be got into from its menu. Where nobody
/// plays, the game is started for it, or played from its rest
/// (`play::upkeep`).
pub(crate) fn get_in_off(app: &App, entry: (BlockKind, usize)) -> Option<String> {
    let why = placed(app, entry).err()?;
    let rests = app.pairing.held && app.pairing.published.as_ref().is_some_and(|p| p["stance"] == "edit");
    let starts = rests || need::can_wait(app, need::Need::GetIn);
    (!starts || beside(app, entry).is_none()).then_some(why)
}

/// **Get in** from a placement's menu.
pub(crate) fn get_in(app: &mut App, entry: (BlockKind, usize)) -> Result<(), String> {
    if let Some(why) = get_in_off(app, entry) {
        return Err(why);
    }
    app.frame.world.asked = Source::Game;
    app.pairing.requests.push(Request::GetIn(entry));
    Ok(())
}

/// The one a command means: what is picked, else what the player looks at.
pub(crate) fn picked(app: &App) -> Option<Body> {
    let placed = match app.session.selection().as_slice() {
        [entry] => select::object_of(app, *entry),
        _ => None,
    };
    let picked = select::selected_object(app).or(placed).filter(|unit| !mine(app, *unit));
    picked.and_then(|unit| body(app, unit)).or_else(|| aimed(app))
}

/// The one the player looks at.
fn aimed(app: &App) -> Option<Body> {
    select::aimed_unit(app).filter(|unit| !mine(app, *unit)).and_then(|unit| body(app, unit))
}

/// One that can be taken, for the Play bar's list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Near {
    pub body: Body,
    /// World units from the player.
    pub away: f32,
    pub picked: bool,
    /// What it can do, for its tooltip.
    pub powers: Vec<String>,
}

/// Who and what is near the player: what is picked, then the nearest. The
/// characters are as last read from the game, the vehicles as shown now.
pub(crate) fn near(app: &App) -> Vec<Near> {
    let selected = picked(app).map(|b| b.unit);
    let sample = app.pairing.shown.as_ref();
    let from = sample.zip(app.pairing.player()).and_then(|(sample, (_, own))| WorldPoses::unit_position(sample, own));
    let mut all: Vec<Near> = Vec::new();
    for t in app.pairing.possession.snapshot.iter().flat_map(|s| &s.targets) {
        let Some(unit) = unhex(&t.unit).filter(|unit| !mine(app, *unit)) else { continue };
        let powers = t.abilities.iter().map(|a| a.label.clone()).collect();
        all.push(Near { body: Body { unit, vehicle: false, name: t.name.clone() }, away: t.distance, picked: selected == Some(unit), powers });
    }
    if let Some((sample, from)) = sample.zip(from) {
        for o in sample.objects.iter().filter(|o| o.kind == VEHICLE && !mine(app, o.id)) {
            let Some((body, at)) = body(app, o.id).zip(WorldPoses::unit_position(sample, o)) else { continue };
            let gap = sub(at, from);
            all.push(Near { body, away: dot(gap, gap).sqrt(), picked: selected == Some(o.id), powers: Vec::new() });
        }
    }
    all.retain(|n| n.away.is_finite());
    all.sort_by(|a, b| b.picked.cmp(&a.picked).then(a.away.total_cmp(&b.away)).then(a.body.unit.cmp(&b.body.unit)));
    all
}

/// Makes the player `body`, or puts them in it, in the World's picture and
/// with the keyboard, the mouse and the controller.
fn take(app: &mut App, body: Body) -> Result<(), String> {
    request(app, Op::Take(body))?;
    app.pairing.possession.keys = true;
    app.frame.world.asked = Source::Game;
    Ok(())
}

/// [`crate::app::Action::TakeOver`]: the live `unit`, or with none the one a
/// command means ([`picked`]).
pub(crate) fn take_over(app: &mut App, unit: Option<u32>) -> Result<(), String> {
    ready(app, false)?;
    let body = unit.map_or_else(|| picked(app), |unit| body(app, unit).or_else(|| find(app, &hex(unit)).ok()));
    take(app, body.ok_or("Pick a vehicle or a character, or look at one")?)
}

/// Escape while the game has the keys: what was taken is given back, and the
/// player is themselves again with the keys still theirs. False when there
/// is nothing to give back, or the game did not take it: the mouse goes free.
pub(crate) fn give_back(app: &mut App) -> bool {
    let state = &app.pairing.possession;
    !state.stuck && state.label().is_some() && request(app, Op::Release).is_ok()
}

/// Menu on a controller while the game is played with it: takes over what
/// the player looks at, and gives it back.
pub(crate) fn controller(app: &mut App) {
    // A tag that is tried has the player to itself.
    if app.pairing.trying.on.is_some() || app.pairing.possession.busy() {
        return;
    }
    let done = if app.pairing.possession.label().is_some() {
        request(app, Op::Release)
    } else {
        match aimed(app) {
            Some(body) => take(app, body),
            None => return app.info("Look at a vehicle or a character, then press Menu"),
        }
    };
    if let Err(why) = done {
        app.error(why);
    }
}

impl Play {
    fn possession_error(&self, app: &mut App, why: String) {
        let state = &mut app.pairing.possession;
        let op = state.pending.take().map(|(_, op)| op);
        state.error = Some(why.clone());
        state.keys = false;
        if op == Some(Op::Release) {
            state.stuck = true;
            // The vehicle is gone, or was left.
            state.seat = None;
        }
        app.error(format!("{}: {why}", op.map_or("The game did not answer", |op| op.failed())));
    }

    pub(super) fn possession_request(&self, app: &mut App, id: u64) {
        let Some(op) = app.pairing.possession.operation(id) else {
            return;
        };
        let (method, params) = op.call(app);
        let read = *op == Op::Refresh;
        let ready = match self.stance(app) {
            Stance::Foreign(why) => Err(why),
            Stance::Edit if !read => Err(RESUME),
            Stance::SessionPaused => Err(RESUME),
            _ if self.figure_wait.is_some() => Err("Wait for the mode change to finish"),
            _ if self.status.as_ref().is_none_or(|s| s.at.phase != Phase::Gameplay) => Err("Wait for gameplay"),
            _ if !read && (app.cinematics.possessed.is_some() || app.cinematics.take.is_some()) => Err(RECORDING),
            _ => Ok(()),
        };
        if let Err(why) = ready.map_err(str::to_owned).and_then(|_| self.require_method(method)) {
            self.possession_error(app, why);
            return;
        }
        self.call(method, params, Purpose::Possession(id));
    }

    pub(super) fn possession_answer(&self, app: &mut App, id: u64, result: Result<Value, RpcError>) {
        let Some(op) = app.pairing.possession.operation(id).cloned() else {
            return;
        };
        let value = match result {
            Ok(value) => value,
            // The game's words for it name its own routine.
            Err(error) if error.message.starts_with("the game seated no one") => {
                return self.possession_error(app, "somebody drives it, or this body has no way to sit in it".into());
            }
            Err(error) => return self.possession_error(app, error.message),
        };
        let state = &mut app.pairing.possession;
        let keys = std::mem::take(&mut state.keys);
        state.pending = None;
        match &op {
            Op::Refresh => {
                match serde_json::from_value(value) {
                    Ok(answer) => state.accept(answer),
                    Err(e) => self.possession_error(app, format!("Invalid unit list from the game: {e}")),
                }
                return;
            }
            Op::Take(body) if body.vehicle => state.seat = Some(Seat { body: body.clone(), seen: false }),
            Op::Take(body) => (state.seat, state.took) = (None, Some(body.clone())),
            Op::Release => state.seat = None,
            Op::Ability(_) => {}
        }
        if matches!(op, Op::Take(_)) && self.is_playing(app) {
            if keys {
                // The camera is the player's while they have the keys, and
                // then what it was.
                app.pairing.input.request_capture();
            } else {
                app.pairing.view.choose(camera::Mode::Player, None);
            }
        }
        // Re-read together. An action can itself change the list
        // (for example, turning camouflage on offers turning it off).
        let follow = app.pairing.possession.start(Op::Refresh);
        self.possession_request(app, follow);
    }

    /// A mirror can be behind the control reply. Wait for it to show this
    /// body before interpreting a later change as death, release or respawn,
    /// and the seat before one as getting out.
    pub(super) fn observe_possession(&self, app: &mut App) {
        let bridge = &mut app.pairing;
        let Some(sample) = &bridge.shown else { return };
        let Some(player) = sample.players.iter().find(|p| p.local_user == Some(0)) else {
            return;
        };
        let state = &mut bridge.possession;
        if let Some(seat) = &mut state.seat {
            let sits = player.unit.and_then(|unit| sample.objects.iter().find(|o| o.id == unit)).and_then(|o| o.parent);
            if sits == Some(seat.body.unit) {
                seat.seen = true;
            } else if seat.seen {
                state.seat = None;
            }
        }
        let Some(held) = state.held() else { return };
        let is = player.unit == unhex(&held.unit);
        if state.busy() || state.error.is_some() || !self.is_playing(app) {
            return;
        }
        let state = &mut app.pairing.possession;
        if is {
            state.observed = true;
        } else if state.observed {
            state.observed = false;
            let _ = request(app, Op::Refresh);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::api::Api;
    use crate::play::{testing::fake::until, tests::paired_with, warm::PlayState};
    use agent::Access;
    use agent_proto::{Endpoint, sim::SessionKind};
    use std::sync::{Arc, Mutex};
    use studio_proto::{code, method::GAME_POSSESSION};

    #[test]
    fn a_late_target_list_cannot_cross_a_map_change() {
        let play = Play::new();
        let mut app = App::new();
        let before = app.pairing.possession.start(Op::Refresh);
        app.pairing.possession.clear();
        let after = app.pairing.possession.start(Op::Refresh);
        play.possession_answer(&mut app, before, Ok(json!({})));
        assert!(app.pairing.possession.busy());
        assert_eq!(app.pairing.possession.error, None);
        play.possession_answer(&mut app, after, Err(RpcError::new(-1, "no live player")));
        assert!(!app.pairing.possession.busy());
        assert_eq!(app.pairing.possession.error.as_deref(), Some("no live player"));
    }

    fn warthog() -> Body {
        Body { unit: crate::play::testing::fake::VEHICLE, vehicle: true, name: "Warthog".into() }
    }

    /// A vehicle that is gone cannot be got out of: nothing is held any
    /// more, and Escape frees the mouse.
    #[test]
    fn a_refused_giving_back_leaves_escape_to_the_mouse() {
        let play = Play::new();
        let mut app = App::new();
        app.pairing.possession.seat = Some(Seat { body: warthog(), seen: true });
        assert_eq!(
            app.pairing.possession.input_hint().as_deref(),
            Some("Warthog · Esc, or Menu on a controller: get out")
        );
        let id = app.pairing.possession.start(Op::Release);
        assert_eq!(Op::Release.call(&app), (sim::VEHICLE_UNLOAD, json!({"vehicle": "vehicle.00100002"})));
        play.possession_answer(&mut app, id, Err(RpcError::new(-1, "the vehicle is gone")));
        assert!(app.pairing.possession.stuck && app.pairing.possession.label().is_none());
        assert!(!give_back(&mut app));
    }

    /// The keys come with the body that was asked for in the window, and not
    /// with one an agent asked for, which only has the camera.
    #[test]
    fn the_keys_come_once_the_game_has_put_you_in() {
        for keys in [true, false] {
            let play = Play::new();
            let mut app = App::new();
            app.pairing.play_state = PlayState::Playing;
            let id = app.pairing.possession.start(Op::Take(warthog()));
            app.pairing.possession.keys = keys;
            assert!(!format!("{:?}", app.pairing.input).contains("want: Capture"));
            play.possession_answer(&mut app, id, Ok(json!({})));
            assert!(app.pairing.possession.seated());
            assert_eq!(format!("{:?}", app.pairing.input).contains("want: Capture"), keys);
        }
    }

    /// With no level running every way in says so in the same words.
    #[test]
    fn nobody_is_taken_over_before_the_level_plays() {
        let mut app = App::new();
        assert_eq!(off(&app).as_deref(), Some(PLAY_FIRST));
        assert_eq!(placed(&app, (BlockKind::Vehicles, 0)), Err(PLAY_FIRST.to_owned()));
        assert_eq!(take_over(&mut app, None), Err(PLAY_FIRST.to_owned()));
        assert!(near(&app).is_empty() && picked(&app).is_none());
        assert!(!app.pairing.possession.busy());
    }

    #[test]
    fn a_vehicle_is_got_into_and_escape_gets_out() {
        let record = Arc::new(Mutex::new(Vec::new()));
        let (_temp, game, mut app, mut play) = paired_with("get-in", "example", SessionKind::Local, |game| {
            for (method, access, reply) in [
                (wire::TARGETS, Access::Read, json!(wire::Targets::default())),
                (sim::UNIT_ENTER, Access::Act, json!({})),
                (sim::VEHICLE_UNLOAD, Access::Act, json!({"accepted": 1})),
            ] {
                let record = record.clone();
                game.agent.add_method(method, access, move |params| {
                    record.lock().unwrap().push((method, params));
                    Ok(reply.clone())
                });
            }
        });
        play.child_endpoint = Some(Endpoint::Unix(game.path.clone()));
        play.own_game = Some(("example".into(), true));
        play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
        app.pairing.play_state = PlayState::Playing;
        play.publish(&mut app);
        assert_eq!(off(&app), None);
        let unit = crate::play::testing::fake::VEHICLE;
        assert!(near(&app).iter().any(|n| n.body.unit == unit && n.body.vehicle));
        assert!(!near(&app).iter().any(|n| n.body.unit == crate::play::testing::fake::UNIT), "the player is not near themselves");

        take_over(&mut app, Some(unit)).unwrap();
        assert!(take_over(&mut app, Some(unit)).is_err(), "one at a time");
        until(&mut play, &mut app, "the seat", |_, a| !a.pairing.possession.busy());
        assert!(app.pairing.possession.seated());
        assert_eq!(app.frame.world.asked, Source::Game);

        assert!(give_back(&mut app), "Escape gets out and keeps the keys");
        assert!(!give_back(&mut app), "and pressed again before the answer frees the mouse");
        until(&mut play, &mut app, "out", |_, a| !a.pairing.possession.busy());
        assert!(!app.pairing.possession.seated() && !give_back(&mut app));
        let calls: Vec<_> = record.lock().unwrap().iter().filter(|(m, _)| m.starts_with("sim.")).cloned().collect();
        assert_eq!(
            calls,
            [
                (sim::UNIT_ENTER, json!({"unit": "player.0", "vehicle": "vehicle.00100002"})),
                (sim::VEHICLE_UNLOAD, json!({"vehicle": "vehicle.00100002"})),
            ]
        );
    }

    #[test]
    fn world_possession_is_scoped_to_play_and_refreshes_changed_abilities() {
        let record = Arc::new(Mutex::new(Vec::new()));
        let (_temp, game, mut app, mut play) = paired_with("puppet", "example", SessionKind::Local, |game| {
            let mut state = wire::Targets::default();
            let cloak = wire::Ability {
                id: "cloak".into(),
                label: "Cloak".into(),
            };
            state.targets.push(wire::Target {
                unit: "abcd1234".into(),
                name: "Elite".into(),
                team: 3,
                distance: 7.0,
                abilities: vec![cloak.clone()],
            });
            let shared = Arc::new(Mutex::new(state));
            for method in [wire::TARGETS, wire::POSSESS, wire::RELEASE, wire::ABILITY] {
                let (record, shared, cloak) = (record.clone(), shared.clone(), cloak.clone());
                let access = if method == wire::TARGETS {
                    Access::Read
                } else {
                    Access::Act
                };
                game.agent.add_method(method, access, move |params| {
                    record.lock().unwrap().push((method, params.clone()));
                    let mut state = shared.lock().unwrap();
                    match method {
                        wire::TARGETS => Ok(json!(&*state)),
                        wire::POSSESS => {
                            state.targets.clear();
                            state.possessed = Some(wire::Possessed {
                                player: "player.0".into(),
                                unit: params["unit"].as_str().unwrap().into(),
                                own: "00100001".into(),
                                actor: Some("1234abcd".into()),
                            });
                            state.abilities = vec![cloak.clone()];
                            Ok(json!(state.possessed))
                        }
                        wire::ABILITY => {
                            state.abilities = vec![wire::Ability {
                                id: "reveal".into(),
                                label: "Reveal".into(),
                            }];
                            Ok(params)
                        }
                        wire::RELEASE => {
                            state.possessed = None;
                            state.abilities.clear();
                            Ok(json!({"unit":"00100001"}))
                        }
                        _ => unreachable!(),
                    }
                });
            }
        });
        let mut api = Api::new();
        assert_eq!(
            api.call(&mut app, GAME_POSSESSION, json!({"op":"refresh"}))
                .unwrap_err()
                .code,
            code::REFUSED
        );
        assert_eq!(
            api.call(&mut app, GAME_POSSESSION, json!({"op":"possess","unit":"x"}))
                .unwrap_err()
                .code,
            code::INVALID_PARAMS
        );
        play.child_endpoint = Some(Endpoint::Unix(game.path.clone()));
        play.own_game = Some(("example".into(), true));
        play.child = Some(
            std::process::Command::new("/bin/sleep")
                .arg("30")
                .spawn()
                .unwrap()
                .into(),
        );
        app.pairing.play_state = PlayState::Playing;
        play.sim_paused = true;
        play.publish(&mut app);
        let wait = |play: &mut Play, app: &mut App| {
            until(play, app, "the possession reply", |_, app| {
                !app.pairing.possession.busy()
            });
            assert_eq!(app.pairing.possession.error, None);
        };
        api.call(&mut app, GAME_POSSESSION, json!({"op":"refresh"})).unwrap();
        wait(&mut play, &mut app);
        let take = json!({"op":"possess","unit":"ABCD1234"});
        assert_eq!(
            api.call(&mut app, GAME_POSSESSION, take.clone()).unwrap_err().code,
            code::REFUSED
        );
        play.sim_paused = false;
        play.publish(&mut app);
        assert!(find(&app, "bad00bad").is_err());
        assert_eq!(api.call(&mut app, GAME_POSSESSION, take.clone()).unwrap()["busy"], true);
        assert_eq!(
            api.call(&mut app, GAME_POSSESSION, take).unwrap_err().code,
            code::REFUSED
        );
        wait(&mut play, &mut app);
        assert_eq!(app.pairing.possession.label(), Some("Elite"));
        assert_eq!(
            app.pairing.possession.input_hint().as_deref(),
            Some("Elite · F7 Cloak · Esc, or Menu on a controller: back to your own body")
        );
        let ability = json!({"op":"ability","id":"cloak"});
        api.call(&mut app, GAME_POSSESSION, ability.clone()).unwrap();
        wait(&mut play, &mut app);
        let status = api.call(&mut app, GAME_POSSESSION, json!({"op":"status"})).unwrap();
        assert_eq!(status["snapshot"]["abilities"][0]["id"], "reveal");
        assert_eq!(
            api.call(&mut app, GAME_POSSESSION, ability).unwrap_err().code,
            code::REFUSED
        );
        api.call(&mut app, GAME_POSSESSION, json!({"op":"release"})).unwrap();
        wait(&mut play, &mut app);
        assert!(app.pairing.possession.held().is_none());
        assert_eq!(
            *record.lock().unwrap(),
            [
                (wire::TARGETS, json!({})),
                (wire::POSSESS, json!({"unit":"abcd1234"})),
                (wire::TARGETS, json!({})),
                (wire::ABILITY, json!({"id":"cloak","unit":"abcd1234"})),
                (wire::TARGETS, json!({})),
                (wire::RELEASE, json!({})),
                (wire::TARGETS, json!({})),
            ]
        );
    }
}
