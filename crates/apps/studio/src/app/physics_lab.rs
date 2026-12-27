//! The physics inspector's state (docs/apps/studio/physics-lab.md): the
//! live simulation's rigid bodies and projectiles, the one followed, and a
//! bounded run of its samples and events. Everything here is what the
//! paired game answered; nothing is simulated in Studio, and no event says
//! why something happened.
//!
//! History is scrubbed by pinning a sample ([`PhysicsLab::pick`]); that
//! never moves the game's time. [`frame_cursor`] points the World's camera
//! at the pinned sample. Readings are dropped once nothing looks at them.
//!
//! The calls go out from `play::physics_lab` a cycle at a time
//! ([`PhysicsLab::begin`]), and each answer comes back to
//! [`PhysicsLab::answer`]; the cycle is applied once all of them have.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use agent_proto::havok::method::{BODIES, CONTACTS};
use agent_proto::havok::{Bodies, Body, Contact, Contacts, Side};
use agent_proto::method::{WORLD_OBJECT, WORLD_QUERY};
use serde_json::{Value, json};

use crate::app::App;

/// Samples kept of the followed body; the oldest go first.
pub const MAX_SAMPLES: usize = 600;
/// Events kept; the oldest go first.
pub const MAX_EVENTS: usize = 200;
/// Bodies one cycle lists.
pub const BODY_LIMIT: usize = 128;
/// Projectiles one cycle lists.
const TRANSIENT_LIMIT: usize = 64;
/// The least time between the starts of two cycles.
const INTERVAL: Duration = Duration::from_millis(100);
/// How long one `physics.inspect` call keeps the game being read.
pub const LEASE: Duration = Duration::from_secs(10);
/// With no panel drawn and no lease for this long, the readings are dropped.
/// Longer than the gap between two updates, so one frame's miss keeps them.
pub const HIDDEN_AFTER: Duration = Duration::from_millis(500);
/// The sphere the World's camera frames a sample by, in world units.
const FRAME_RADIUS: f32 = 1.0;
/// A cycle with no answer for this long is given up.
const STALE: Duration = Duration::from_secs(15);

/// What the readings belong to; any change drops them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub pairing: u64,
    pub map: String,
    pub activation: u64,
}

/// The body or object followed: an object id, a body's entity, or both
/// once a listing has tied them together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Subject {
    pub object: Option<String>,
    pub entity: Option<String>,
}

impl Subject {
    pub fn object(id: &str) -> Self {
        Self {
            object: Some(id.to_owned()),
            entity: None,
        }
    }

    pub fn label(&self) -> String {
        match (&self.object, &self.entity) {
            (Some(o), _) => o.clone(),
            (None, Some(e)) => format!("body {e}"),
            (None, None) => String::new(),
        }
    }

    fn matches(&self, b: &Body) -> bool {
        match (&self.entity, &self.object) {
            (Some(e), _) => b.entity == *e,
            (None, Some(o)) => b.object.as_ref() == Some(o),
            (None, None) => false,
        }
    }
}

/// A projectile in flight: it has no rigid body, so it is read as a world
/// object.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transient {
    pub id: String,
    pub name: Option<String>,
    pub pos: Option<[f64; 3]>,
    pub velocity: Option<[f64; 3]>,
}

/// The followed body's contact with one partner, its points added up.
#[derive(Clone, Debug, PartialEq)]
pub struct ContactRow {
    /// The partner's object id, `level`, or `body <entity>`.
    pub partner: String,
    pub points: usize,
    /// The solver's impulses on its last step, added.
    pub impulse: f64,
    /// The least separation; negative is penetration.
    pub distance: f64,
}

/// One reading of the followed body.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    /// Counts up over the samples; a pinned one keeps its number as older
    /// ones leave.
    pub serial: u64,
    /// Read straight after the sample before it: the trail joins the two.
    /// False for the first, and after the subject was not there.
    pub joined: bool,
    /// The game's tick at the object read (the session's last status when
    /// there is no object).
    pub tick: u64,
    pub pos: [f64; 3],
    pub velocity: Option<[f64; 3]>,
    pub angular_velocity: Option<[f64; 3]>,
    /// World units a second.
    pub speed: Option<f64>,
    pub forward: Option<[f64; 3]>,
    /// The body's `active`, `inactive` or `fixed`; `None` with no body
    /// listed.
    pub state: Option<String>,
    /// `None`: contacts were not read for this sample.
    pub contacts: Option<Vec<ContactRow>>,
}

/// Something that differed between two readings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub tick: u64,
    /// `contact`, `contact_end`, `state`, `gone`, `back`, `appeared`,
    /// `disappeared` or `rewound`.
    pub kind: &'static str,
    pub text: String,
}

/// A call of a cycle.
pub type Ask = (&'static str, Value);

#[derive(Debug, Default)]
struct Cycle {
    id: u64,
    started: Option<Instant>,
    tick: u64,
    waiting: Vec<&'static str>,
    bodies: Option<Bodies>,
    contacts: Option<Vec<Contact>>,
    /// The followed object's read; `Some(None)` when the game says it is gone.
    object: Option<Option<Value>>,
    object_tick: Option<u64>,
    transients: Option<(Vec<Transient>, bool)>,
}

#[derive(Debug)]
pub struct PhysicsLab {
    /// The World has its pane.
    pub open: bool,
    /// The panel was drawn since the last pump.
    pub wanted: bool,
    /// List bodies within `radius` of this object's; empty lists them all.
    pub focus: String,
    pub radius: f32,
    lease: Option<Instant>,
    key: Option<Key>,
    subject: Option<Subject>,
    /// The followed object was not in the world at its last read.
    pub gone: bool,
    /// The followed object's tag name.
    pub name: Option<String>,
    pub bodies: Vec<Body>,
    /// Bodies in the world, before the focus and the limit.
    pub total: usize,
    /// More bodies matched than were listed.
    pub more: bool,
    pub transients: Vec<Transient>,
    /// The last projectile listing was whole, so ids can be compared.
    transients_whole: bool,
    samples: VecDeque<Sample>,
    next_serial: u64,
    /// The pinned sample's serial; `None` follows the latest.
    picked: Option<u64>,
    /// The subject was not read since the last sample.
    gap: bool,
    /// The UI frame the panel last drew in: the trail shows with it.
    pub drawn_frame: Option<usize>,
    /// When the panel was last drawn or an agent's lease last held.
    seen: Option<Instant>,
    events: VecDeque<Event>,
    /// Why nothing (or not everything) is being read.
    pub note: Option<String>,
    cycle: Option<Cycle>,
    next_id: u64,
    last_begin: Option<Instant>,
}

impl Default for PhysicsLab {
    fn default() -> Self {
        Self {
            open: false,
            wanted: false,
            focus: "player.0".into(),
            radius: 10.0,
            lease: None,
            key: None,
            subject: None,
            gone: false,
            name: None,
            bodies: Vec::new(),
            total: 0,
            more: false,
            transients: Vec::new(),
            transients_whole: false,
            samples: VecDeque::new(),
            next_serial: 0,
            picked: None,
            gap: false,
            drawn_frame: None,
            seen: None,
            events: VecDeque::new(),
            note: None,
            cycle: None,
            next_id: 0,
            last_begin: None,
        }
    }
}

impl PhysicsLab {
    /// A paired game with a level is being followed.
    pub fn live(&self) -> bool {
        self.key.is_some()
    }

    pub fn subject(&self) -> Option<&Subject> {
        self.subject.as_ref()
    }

    pub fn samples(&self) -> &VecDeque<Sample> {
        &self.samples
    }

    /// The level the readings belong to.
    pub fn map(&self) -> Option<&str> {
        self.key.as_ref().map(|k| k.map.as_str())
    }

    /// Whether the newest sample is shown, not a pinned one.
    pub fn following(&self) -> bool {
        self.picked.is_none()
    }

    /// The sample shown and its place in the history: the pinned one (the
    /// oldest once it has left), else the latest.
    pub fn cursor(&self) -> Option<(usize, &Sample)> {
        let last = self.samples.len().checked_sub(1)?;
        let at = self.picked.map_or(last, |serial| {
            self.samples
                .partition_point(|s| s.serial < serial)
                .min(last)
        });
        Some((at, &self.samples[at]))
    }

    /// Pins the sample at `index`, clamped to the history. The game's time
    /// does not move.
    pub fn pick(&mut self, index: usize) {
        let at = index.min(self.samples.len().saturating_sub(1));
        self.picked = self.samples.get(at).map(|s| s.serial);
    }

    /// Pins the sample `by` places from the one shown.
    pub fn pick_by(&mut self, by: isize) {
        if let Some((at, _)) = self.cursor() {
            self.pick(at.saturating_add_signed(by));
        }
    }

    /// Follows the newest sample again.
    pub fn latest(&mut self) {
        self.picked = None;
    }

    pub fn events(&self) -> &VecDeque<Event> {
        &self.events
    }

    /// A call is out.
    pub fn pending(&self) -> bool {
        self.cycle.is_some()
    }

    /// Follows `subject`, dropping the previous one's samples and events.
    pub fn select(&mut self, subject: Option<Subject>) {
        if self.subject == subject {
            return;
        }
        self.subject = subject;
        self.clear_history();
        self.gone = false;
        self.name = None;
        // The calls out are for the old subject.
        self.cycle = None;
    }

    pub fn clear_history(&mut self) {
        self.samples.clear();
        self.events.clear();
        self.picked = None;
        self.gap = false;
    }

    /// Lists around `focus` (empty: every body) within `radius`.
    pub fn look_at(&mut self, focus: &str, radius: f32) {
        if self.focus != focus || self.radius != radius {
            self.focus = focus.to_owned();
            self.radius = radius;
            self.cycle = None;
        }
    }

    pub fn renew_lease(&mut self, now: Instant) {
        self.lease = Some(now + LEASE);
    }

    pub fn end_lease(&mut self) {
        self.lease = None;
    }

    /// Whether the game should be read now: the panel was drawn or an agent
    /// asked lately. Takes the panel's flag. Hidden for [`HIDDEN_AFTER`],
    /// the selection and every reading are dropped, so nothing old shows when
    /// the panel comes back.
    pub fn take_wanted(&mut self, now: Instant) -> bool {
        let shown = std::mem::take(&mut self.wanted);
        let asked = self.lease.is_some_and(|t| t > now);
        if shown || asked {
            self.seen = Some(now);
            return true;
        }
        self.cycle = None;
        if self
            .seen
            .is_none_or(|t| now.duration_since(t) >= HIDDEN_AFTER)
        {
            self.forget();
        }
        false
    }

    /// The game and level now. A different one drops the readings and the
    /// selection; `None` (no paired game) drops them too.
    pub fn follow(&mut self, key: Option<Key>) {
        if self.key == key {
            return;
        }
        self.key = key;
        self.last_begin = None;
        self.forget();
    }

    /// Drops the selection and every reading.
    fn forget(&mut self) {
        self.subject = None;
        self.clear_history();
        self.gone = false;
        self.name = None;
        self.bodies.clear();
        self.total = 0;
        self.more = false;
        self.transients.clear();
        self.transients_whole = false;
        self.note = None;
        self.cycle = None;
    }

    /// The next cycle's calls and its id, when one is due. `offered` says
    /// which methods the game has; `tick` is its last status's.
    pub fn begin(
        &mut self,
        now: Instant,
        tick: u64,
        offered: impl Fn(&str) -> bool,
    ) -> Option<(u64, Vec<Ask>)> {
        self.key.as_ref()?;
        if let Some(c) = &self.cycle {
            if c.started.is_some_and(|t| now.duration_since(t) < STALE) {
                return None;
            }
            self.cycle = None;
            self.note = Some("the game did not answer; asking again".into());
        }
        if self
            .last_begin
            .is_some_and(|t| now.duration_since(t) < INTERVAL)
        {
            return None;
        }
        let mut asks = Vec::new();
        if let Some(s) = &self.subject {
            if let Some(id) = &s.object {
                asks.push((WORLD_OBJECT, json!({"id": id})));
            }
            if offered(CONTACTS) && !self.gone {
                match &s.object {
                    Some(id) => asks.push((CONTACTS, json!({"object": id}))),
                    None => asks.push((CONTACTS, json!({}))),
                }
            }
        }
        if offered(BODIES) {
            let params = if self.focus.is_empty() {
                json!({"limit": BODY_LIMIT})
            } else {
                json!({"near": self.focus, "radius": self.radius, "limit": BODY_LIMIT})
            };
            asks.push((BODIES, params));
        } else {
            self.note = Some(format!("the game does not offer {BODIES}"));
        }
        if offered(WORLD_QUERY) {
            // The query always includes id and kind. Only optional fields belong here.
            let params = json!({"kind": ["projectile"], "fields": ["tag_name", "pos", "velocity"], "limit": TRANSIENT_LIMIT});
            asks.push((WORLD_QUERY, params));
        }
        if asks.is_empty() {
            return None;
        }
        self.next_id += 1;
        self.last_begin = Some(now);
        self.cycle = Some(Cycle {
            id: self.next_id,
            started: Some(now),
            tick,
            waiting: asks.iter().map(|a| a.0).collect(),
            ..Cycle::default()
        });
        Some((self.next_id, asks))
    }

    /// One answer of cycle `id` (`Err`: the code and message). An answer of
    /// a dropped cycle does nothing.
    pub fn answer(&mut self, id: u64, method: &str, result: Result<Value, (i64, String)>) {
        let Some(cycle) = self.cycle.as_mut().filter(|c| c.id == id) else {
            return;
        };
        let Some(at) = cycle.waiting.iter().position(|m| *m == method) else {
            return;
        };
        cycle.waiting.swap_remove(at);
        match result {
            Ok(v) => {
                if method == BODIES {
                    match serde_json::from_value::<Bodies>(v) {
                        Ok(b) => cycle.bodies = Some(b),
                        Err(e) => self.note = Some(format!("{method}: {e}")),
                    }
                } else if method == CONTACTS {
                    match serde_json::from_value::<Contacts>(v) {
                        Ok(c) => cycle.contacts = Some(c.contacts),
                        Err(e) => self.note = Some(format!("{method}: {e}")),
                    }
                } else if method == WORLD_OBJECT {
                    cycle.object_tick = tick_of(&v["at"]);
                    cycle.object = Some(Some(v["object"].clone()));
                } else if method == WORLD_QUERY {
                    let list = v["objects"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(transient)
                        .collect();
                    cycle.transients = Some((list, !v["more"].as_bool().unwrap_or(false)));
                }
            }
            Err((code, _))
                if code == agent_proto::code::GONE
                    && (method == WORLD_OBJECT || method == CONTACTS) =>
            {
                if method == WORLD_OBJECT {
                    cycle.object = Some(None);
                }
            }
            Err((_, why)) => self.note = Some(format!("{method}: {why}")),
        }
        if cycle.waiting.is_empty()
            && let Some(done) = self.cycle.take()
        {
            self.apply(done);
        }
    }

    fn apply(&mut self, cycle: Cycle) {
        let tick = cycle.object_tick.unwrap_or(cycle.tick);
        if self.samples.back().is_some_and(|s| tick < s.tick) {
            self.samples.clear();
            self.picked = None;
            self.push_event(
                tick,
                "rewound",
                "the game's tick went back; earlier samples dropped".into(),
            );
        }
        if let Some((list, whole)) = cycle.transients {
            self.apply_transients(tick, list, whole);
        }
        let listed_bodies = cycle.bodies.is_some();
        if let Some(b) = cycle.bodies {
            self.bodies = b.bodies;
            self.total = b.total;
            self.more = b.more;
            self.note = None;
        }
        let Some(mut subject) = self.subject.clone() else {
            return;
        };
        let body = listed_bodies
            .then(|| self.bodies.iter().find(|b| subject.matches(b)).cloned())
            .flatten();
        if let Some(b) = &body {
            subject.entity.get_or_insert_with(|| b.entity.clone());
            if subject.object.is_none() {
                subject.object.clone_from(&b.object);
            }
        }
        self.subject = Some(subject.clone());

        let object = match cycle.object {
            Some(Some(o)) => {
                if std::mem::take(&mut self.gone) {
                    self.push_event(
                        tick,
                        "back",
                        format!("{} is in the world again", subject.label()),
                    );
                }
                if let Some(name) = o["tag_name"].as_str() {
                    self.name = Some(name.to_owned());
                }
                Some(o)
            }
            Some(None) => {
                self.lose(tick, &subject);
                return;
            }
            None => None,
        };
        // With no object id, only a whole, unfocused listing can say a body left.
        if subject.object.is_none()
            && listed_bodies
            && body.is_none()
            && !self.more
            && self.focus.is_empty()
        {
            self.lose(tick, &subject);
            return;
        }

        let object_pos = object.as_ref().and_then(|o| vec3(&o["pos"]));
        let Some(pos) = body.as_ref().map(|b| b.pos).or(object_pos) else {
            self.gap = true;
            return;
        };
        let velocity = body
            .as_ref()
            .map(|b| b.velocity)
            .or_else(|| object.as_ref().and_then(|o| vec3(&o["velocity"])));
        let sample = Sample {
            serial: 0,
            joined: false,
            tick,
            pos,
            velocity,
            angular_velocity: body.as_ref().map(|b| b.angular_velocity),
            speed: velocity.map(length),
            forward: object.as_ref().and_then(|o| vec3(&o["forward"])),
            state: body.as_ref().map(|b| b.state.clone()),
            contacts: cycle.contacts.map(|c| rows(&c, &subject)),
        };
        self.push_sample(sample);
    }

    /// The followed thing was not there; says so once.
    fn lose(&mut self, tick: u64, subject: &Subject) {
        self.gap = true;
        if !std::mem::replace(&mut self.gone, true) {
            self.push_event(
                tick,
                "gone",
                format!(
                    "{} is no longer in the world (cause not observed)",
                    subject.label()
                ),
            );
        }
    }

    fn apply_transients(&mut self, tick: u64, list: Vec<Transient>, whole: bool) {
        if whole && self.transients_whole {
            let before: Vec<String> = self.transients.iter().map(|t| t.id.clone()).collect();
            let gone: Vec<String> = before
                .iter()
                .filter(|id| !list.iter().any(|t| t.id == **id))
                .cloned()
                .collect();
            let new: Vec<String> = list
                .iter()
                .filter(|t| !before.contains(&t.id))
                .map(|t| t.id.clone())
                .collect();
            for id in new {
                self.push_event(tick, "appeared", format!("{id} appeared"));
            }
            for id in gone {
                self.push_event(tick, "disappeared", format!("{id} is no longer listed"));
            }
        }
        self.transients = list;
        self.transients_whole = whole;
    }

    /// Adds a sample and the events it makes against the last one. A second
    /// reading of one tick replaces the first, so a paused game fills nothing.
    fn push_sample(&mut self, mut sample: Sample) {
        let tick = sample.tick;
        let gap = std::mem::take(&mut self.gap);
        sample.joined = !self.samples.is_empty() && !gap;
        self.next_serial += 1;
        sample.serial = self.next_serial;
        if let Some(last) = self.samples.back().cloned() {
            if let (Some(a), Some(b)) = (&last.state, &sample.state)
                && a != b
            {
                self.push_event(tick, "state", format!("body {a} -> {b}"));
            }
            if let (Some(a), Some(b)) = (&last.contacts, &sample.contacts) {
                let names = |rows: &[ContactRow]| -> BTreeMap<String, ()> {
                    rows.iter().map(|r| (r.partner.clone(), ())).collect()
                };
                let (a, b) = (names(a), names(b));
                for p in b.keys().filter(|p| !a.contains_key(*p)) {
                    self.push_event(tick, "contact", format!("contact with {p}"));
                }
                for p in a.keys().filter(|p| !b.contains_key(*p)) {
                    self.push_event(
                        tick,
                        "contact_end",
                        format!("contact with {p} no longer listed"),
                    );
                }
            }
            if last.tick == tick {
                // Contacts not read this time are still the last ones read.
                if sample.contacts.is_none() {
                    sample.contacts = last.contacts;
                }
                // A second reading of a tick is the same place in the history.
                sample.serial = last.serial;
                sample.joined = last.joined && !gap;
                self.samples.pop_back();
            }
        }
        self.samples.push_back(sample);
        while self.samples.len() > MAX_SAMPLES {
            self.samples.pop_front();
        }
    }

    fn push_event(&mut self, tick: u64, kind: &'static str, text: String) {
        self.events.push_back(Event { tick, kind, text });
        while self.events.len() > MAX_EVENTS {
            self.events.pop_front();
        }
    }

    /// The state as `physics.inspect` answers it, with the last `history`
    /// samples.
    pub fn view(&self, history: usize) -> Value {
        let skip = self.samples.len().saturating_sub(history);
        json!({
            "live": self.live(),
            "map": self.key.as_ref().map(|k| &k.map),
            "open": self.open,
            "selected": self.subject.as_ref().map(|s| json!({
                "object": s.object, "entity": s.entity, "name": self.name, "gone": self.gone,
            })),
            "focus": self.focus,
            "radius": self.radius,
            "total_bodies": self.total,
            "more": self.more,
            "bodies": self.bodies.iter().map(|b| json!({
                "entity": b.entity, "object": b.object, "state": b.state, "pos": b.pos,
                "speed": length(b.velocity), "mass": b.mass, "distance": b.distance,
            })).collect::<Vec<_>>(),
            "projectiles": self.transients.iter().map(|t| json!({
                "id": t.id, "name": t.name, "pos": t.pos, "velocity": t.velocity,
            })).collect::<Vec<_>>(),
            "samples": self.samples.iter().skip(skip).map(sample_json).collect::<Vec<_>>(),
            "sample_count": self.samples.len(),
            "cursor": self.cursor().map(|(index, s)| json!({
                "index": index, "following": self.following(), "sample": sample_json(s),
            })),
            "events": self.events.iter().map(|e| json!({"tick": e.tick, "kind": e.kind, "text": e.text})).collect::<Vec<_>>(),
            "pending": self.pending(),
            "note": self.note,
        })
    }
}

/// Points the World's camera at the shown sample, leaving the game's time
/// and its simulation alone. The view goes to the editor camera, so the
/// game's picture follows. Refused with no sample or another level open.
pub fn frame_cursor(app: &mut App) -> Result<(), &'static str> {
    let lab = &app.physics_lab;
    let Some((_, sample)) = lab.cursor() else {
        return Err("no sample to frame");
    };
    let centre = sample.pos.map(|n| n as f32);
    if lab.map() != app.session.map_name() {
        return Err("open the game's level in ick to frame a sample");
    }
    if app.pairing.view.mode() != crate::play::camera::Mode::Editor {
        app.pairing
            .view
            .choose(crate::play::camera::Mode::Editor, None);
    }
    let to = crate::camera::frame_sphere(app.session.camera(), centre, FRAME_RADIUS);
    let camera = app.session.camera_mut();
    *camera = to;
    camera.exact = None;
    Ok(())
}

fn sample_json(s: &Sample) -> Value {
    json!({
        "tick": s.tick,
        "pos": s.pos,
        "velocity": s.velocity,
        "angular_velocity": s.angular_velocity,
        "speed": s.speed,
        "forward": s.forward,
        "state": s.state,
        "contacts": s.contacts.as_ref().map(|rows| rows.iter().map(|r| json!({
            "partner": r.partner, "points": r.points, "impulse": r.impulse, "distance": r.distance,
        })).collect::<Vec<_>>()),
    })
}

pub fn length(v: [f64; 3]) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

fn tick_of(at: &Value) -> Option<u64> {
    at["tick"].as_u64().or_else(|| at["ticks"].as_u64())
}

fn vec3(v: &Value) -> Option<[f64; 3]> {
    serde_json::from_value(v.clone()).ok()
}

fn transient(o: &Value) -> Option<Transient> {
    Some(Transient {
        id: o["id"].as_str()?.to_owned(),
        name: o["tag_name"].as_str().map(str::to_owned),
        pos: vec3(&o["pos"]),
        velocity: vec3(&o["velocity"]),
    })
}

fn partner(side: &Side) -> String {
    match (&side.object, &side.datum) {
        (Some(o), _) => o.clone(),
        (None, None) if side.fixed => "level".into(),
        _ => format!("body {}", side.entity),
    }
}

/// The subject's contacts, one row a partner. A list asked by object has
/// that object as `a`; an unfiltered one is matched by entity.
fn rows(contacts: &[Contact], subject: &Subject) -> Vec<ContactRow> {
    let mut out: BTreeMap<String, ContactRow> = BTreeMap::new();
    for c in contacts {
        let other = match (&subject.object, &subject.entity) {
            (Some(_), _) => &c.b,
            (None, Some(e)) if c.a.entity == *e => &c.b,
            (None, Some(e)) if c.b.entity == *e => &c.a,
            _ => continue,
        };
        let name = partner(other);
        let row = out.entry(name.clone()).or_insert(ContactRow {
            partner: name,
            points: 0,
            impulse: 0.0,
            distance: f64::INFINITY,
        });
        for p in &c.points {
            row.points += 1;
            row.impulse += p.impulse;
            row.distance = row.distance.min(p.distance);
        }
    }
    out.into_values()
        .map(|mut r| {
            if r.points == 0 {
                r.distance = 0.0;
            }
            r
        })
        .collect()
}

#[cfg(test)]
impl PhysicsLab {
    /// Asks the game nothing more and drops what is on its way, so what the
    /// pane lists stays as a test put it.
    pub(crate) fn hold_still(&mut self) {
        self.cycle = None;
        self.last_begin = Some(Instant::now() + std::time::Duration::from_secs(3600));
    }

    /// Records a bare reading at `pos`, as a cycle would.
    pub(crate) fn record(&mut self, tick: u64, pos: [f64; 3]) {
        self.push_sample(Sample {
            serial: 0,
            joined: false,
            tick,
            pos,
            velocity: None,
            angular_velocity: None,
            speed: None,
            forward: None,
            state: None,
            contacts: None,
        });
    }

    /// The last reading was against `count` others.
    pub(crate) fn against(&mut self, count: usize) {
        let row = |n| ContactRow { partner: format!("crate.{n}"), points: 1, impulse: 0.0, distance: 0.0 };
        if let Some(sample) = self.samples.back_mut() {
            sample.contacts = Some((0..count).map(row).collect());
        }
    }

    /// `count` things happened to the followed one.
    pub(crate) fn happened(&mut self, count: usize) {
        (0..count).for_each(|n| self.push_event(n as u64, "state", format!("event {n}")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pinned_sample_holds_while_history_grows_and_leaves() {
        let mut lab = PhysicsLab::default();
        assert!(lab.cursor().is_none());
        for t in 0..10 {
            lab.record(t, [t as f64, 0.0, 0.0]);
        }
        let shown = |lab: &PhysicsLab| lab.cursor().map(|(i, s)| (i, s.tick)).unwrap();
        assert_eq!(shown(&lab), (9, 9));
        lab.pick_by(-1);
        lab.record(10, [10.0, 0.0, 0.0]);
        assert_eq!((shown(&lab), lab.following()), ((8, 8), false));
        lab.pick_by(1);
        assert_eq!(shown(&lab), (9, 9));
        lab.pick(1000);
        assert_eq!(shown(&lab), (10, 10), "clamped");
        lab.pick(0);
        lab.pick_by(-1);
        assert_eq!(shown(&lab), (0, 0));
        for t in 11..(MAX_SAMPLES as u64 + 20) {
            lab.record(t, [0.0; 3]);
        }
        assert_eq!(shown(&lab), (0, 20), "the pinned one left: the oldest kept");
        lab.latest();
        assert_eq!(shown(&lab).1, MAX_SAMPLES as u64 + 19);
    }

    #[test]
    fn a_second_reading_keeps_the_pin_and_a_gap_breaks_the_join() {
        let (mut lab, mut now) = lab();
        cycle(&mut lab, &mut now, 1, Some(1), "active", false, &[]);
        cycle(&mut lab, &mut now, 1, Some(2), "active", false, &[]);
        lab.pick(1);
        let serial = lab.cursor().unwrap().1.serial;
        cycle(&mut lab, &mut now, 1, Some(2), "active", false, &[]);
        assert_eq!(lab.cursor().unwrap().1.serial, serial);
        cycle(&mut lab, &mut now, 3, None, "active", false, &[]);
        cycle(&mut lab, &mut now, 1, Some(4), "active", false, &[]);
        let joined: Vec<bool> = lab.samples().iter().map(|s| s.joined).collect();
        assert_eq!(joined, [false, true, false]);
    }

    #[test]
    fn hidden_readings_are_dropped_after_a_grace() {
        let (mut lab, now) = lab();
        lab.record(1, [0.0; 3]);
        lab.wanted = true;
        assert!(lab.take_wanted(now));
        assert!(!lab.take_wanted(now + HIDDEN_AFTER / 2));
        assert_eq!(lab.samples().len(), 1, "one missed frame keeps them");
        assert!(!lab.take_wanted(now + HIDDEN_AFTER));
        assert!(lab.samples().is_empty() && lab.subject().is_none() && lab.live());
    }

    fn key(map: &str) -> Key {
        Key {
            pairing: 1,
            map: map.into(),
            activation: 7,
        }
    }

    fn body(object: &str, speed: f64, state: &str) -> Value {
        json!({"entity": "000000aa", "state": state, "object": object, "datum": "e0000001",
               "pos": [1.0, 2.0, 3.0], "velocity": [speed, 0.0, 0.0], "angular_velocity": [0.0, 0.0, 0.0],
               "inv_mass": 0.5, "mass": 2.0, "friction": 0.5, "restitution": 0.1})
    }

    /// One whole cycle: `object` `None` answers GONE.
    fn cycle(
        lab: &mut PhysicsLab,
        now: &mut Instant,
        tick: u64,
        object: Option<u64>,
        state: &str,
        level: bool,
        shots: &[&str],
    ) {
        *now += INTERVAL;
        let (id, asks) = lab.begin(*now, tick, |_| true).expect("a cycle is due");
        for (method, params) in asks {
            let result = match method {
                WORLD_OBJECT => match object {
                    Some(t) => Ok(json!({"at": {"tick": t, "ticks": t + 100},
                        "object": {"pos": [1.0, 2.0, 3.0], "forward": [1.0, 0.0, 0.0], "tag_name": "crates\\box"}})),
                    None => Err((agent_proto::code::GONE, "gone".into())),
                },
                CONTACTS => {
                    assert_eq!(params["object"], "crate.00000001");
                    let contacts = if level {
                        json!([{"a": {"entity": "000000aa", "object": "crate.00000001", "datum": "e0000001"},
                                "b": {"entity": "000000bb", "fixed": true},
                                "points": [{"pos": [0,0,0], "normal": [0,0,1], "distance": -0.01, "impulse": 2.0,
                                            "friction": 0.5, "restitution": 0.0},
                                           {"pos": [0,0,0], "normal": [0,0,1], "distance": 0.02, "impulse": 1.0,
                                            "friction": 0.5, "restitution": 0.0}]}])
                    } else {
                        json!([])
                    };
                    Ok(json!({"contacts": contacts}))
                }
                BODIES => Ok(
                    json!({"total": 9, "bodies": if object.is_some() { vec![body("crate.00000001", 3.0, state)] } else { vec![] }}),
                ),
                WORLD_QUERY => {
                    for field in params["fields"].as_array().unwrap() {
                        assert!(agent_proto::OBJECT_FIELDS.contains(&field.as_str().unwrap()));
                    }
                    Ok(json!({"objects": shots.iter().map(|s| json!({"id": s})).collect::<Vec<_>>(), "more": false}))
                }
                _ => panic!("unexpected physics request {method}"),
            };
            lab.answer(id, method, result);
        }
        assert!(!lab.pending());
    }

    fn lab() -> (PhysicsLab, Instant) {
        let mut lab = PhysicsLab::default();
        lab.follow(Some(key("example")));
        lab.select(Some(Subject::object("crate.00000001")));
        (lab, Instant::now())
    }

    fn kinds(lab: &PhysicsLab) -> Vec<&str> {
        lab.events().iter().map(|e| e.kind).collect()
    }

    #[test]
    fn samples_carry_the_object_tick_and_events_name_only_what_changed() {
        let (mut lab, mut now) = lab();
        cycle(&mut lab, &mut now, 1, Some(10), "active", false, &[]);
        cycle(
            &mut lab,
            &mut now,
            1,
            Some(11),
            "active",
            true,
            &["projectile.01"],
        );
        let s = lab.samples().back().unwrap();
        assert_eq!(
            (s.tick, s.speed, s.state.as_deref()),
            (11, Some(3.0), Some("active"))
        );
        assert_eq!(
            s.contacts.as_ref().unwrap(),
            &[ContactRow {
                partner: "level".into(),
                points: 2,
                impulse: 3.0,
                distance: -0.01
            }],
        );
        assert_eq!(lab.subject().unwrap().entity.as_deref(), Some("000000aa"));
        assert_eq!(lab.name.as_deref(), Some("crates\\box"));
        cycle(&mut lab, &mut now, 1, Some(12), "inactive", false, &[]);
        assert_eq!(
            kinds(&lab),
            ["appeared", "contact", "disappeared", "state", "contact_end"]
        );
    }

    #[test]
    fn a_paused_game_keeps_one_sample_a_tick_and_gone_is_said_once() {
        let (mut lab, mut now) = lab();
        for _ in 0..3 {
            cycle(&mut lab, &mut now, 1, Some(20), "active", false, &[]);
        }
        assert_eq!(lab.samples().len(), 1);
        cycle(&mut lab, &mut now, 21, None, "active", false, &[]);
        assert!(lab.gone);
        cycle(&mut lab, &mut now, 22, None, "active", false, &[]);
        assert_eq!(kinds(&lab), ["gone"]);
        assert!(lab.events()[0].text.contains("cause not observed"));
    }

    #[test]
    fn history_is_bounded_and_a_tick_going_back_starts_it_again() {
        let (mut lab, mut now) = lab();
        for t in 0..(MAX_SAMPLES as u64 + 5) {
            cycle(
                &mut lab,
                &mut now,
                0,
                Some(100 + t),
                "active",
                t % 2 == 0,
                &[],
            );
        }
        assert_eq!(lab.samples().len(), MAX_SAMPLES);
        assert_eq!(lab.events().len(), MAX_EVENTS);
        cycle(&mut lab, &mut now, 0, Some(3), "active", false, &[]);
        assert_eq!(lab.samples().len(), 1);
        assert!(kinds(&lab).contains(&"rewound"));
    }

    #[test]
    fn another_level_drops_everything_and_late_answers() {
        let (mut lab, mut now) = lab();
        cycle(&mut lab, &mut now, 1, Some(5), "active", true, &[]);
        now += INTERVAL;
        let (id, _) = lab.begin(now, 6, |_| true).unwrap();
        lab.follow(Some(key("other")));
        lab.answer(
            id,
            BODIES,
            Ok(json!({"total": 1, "bodies": [body("crate.00000001", 0.0, "active")]})),
        );
        assert!(
            lab.subject().is_none()
                && lab.samples().is_empty()
                && lab.bodies.is_empty()
                && !lab.pending()
        );
    }

    #[test]
    fn nothing_is_read_while_hidden_and_no_game_means_no_calls() {
        let mut lab = PhysicsLab::default();
        let now = Instant::now();
        assert!(!lab.take_wanted(now));
        lab.wanted = true;
        assert!(lab.take_wanted(now));
        assert!(!lab.take_wanted(now), "drawn once is wanted once");
        lab.renew_lease(now);
        assert!(lab.take_wanted(now + Duration::from_secs(1)));
        assert!(!lab.take_wanted(now + LEASE));
        assert!(lab.begin(now, 0, |_| true).is_none(), "no level");
    }
}
