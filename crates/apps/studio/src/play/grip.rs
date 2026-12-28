//! The grip inspector's link to the game: drag the equipped weapon's grip
//! contact and see it in the headset's draw, with no rebuild
//! (docs/apps/studio/game-view.md, "The grip edit").
//!
//! * The source is a `vr-grip` item (`content/vr/grips/*.grip.yaml`), read once
//!   by [`Play::grip_open`]. Its contact is what the game holds as stock.
//! * A drag sends `vr.grip.set` through the one game session, only while the
//!   session is in Edit ([`Play::live_edits`]): a View session keeps the
//!   value locally and sends nothing. There is no equip, no flush of Pending
//!   and no implicit View to Edit. One call is in flight; further motion
//!   replaces the queued value and the newest is sent on the answer.
//! * One drag is one undo step. Undo of the step that returns to the stock
//!   contact sends `vr.grip.reset`; any other returns send `vr.grip.set`.
//! * A call carries the generation the last answer named (`base`). A stale
//!   refusal adopts the game's generation and sends the newest value again
//!   once; any other refusal stops the queue and keeps the game's last good
//!   grip.
//! * Save writes the package file ([`workspace::vr_grip::render`]); it never
//!   touches the game.
use std::path::{Path, PathBuf};

use agent_proto::{RpcError, method, sim::SessionKind};
use serde_json::Value;
use vr_grip::{VrGripDoc, VrGripReply, VrGripResetParams, VrGripSetParams, reason};

use super::Play;
use super::link::Purpose;
use super::pair::GripOp;
use super::session::Stamp;
use crate::app::App;

/// Centimetres to the world units the item and the wire hold (10 ft is
/// 304.8 cm): the L1 conversion.
pub const CM_PER_UNIT: f32 = 304.8;

/// What the last drag came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Nothing sent: no game edit lease, or nothing changed yet.
    Local(String),
    /// A call is in flight.
    Sent,
    /// The game answered: this generation is in force.
    Applied(u64),
    /// The game refused; the grip it holds is the last good one.
    Refused(String),
}

impl Default for Outcome {
    fn default() -> Self {
        Outcome::Local("nothing changed".into())
    }
}

struct Source {
    path: PathBuf,
    text: String,
    doc: VrGripDoc,
}

/// A call in flight: `None` is a reset.
struct Sent {
    id: u64,
    change: Change,
    retried: bool,
    target: Target,
}

/// A grip belongs to one load, even if the next level has the same name.
pub(super) struct Target {
    stamp: Stamp,
    map: String,
    epoch: u64,
}

struct Change {
    weapon: String,
    contact: Option<[f32; 3]>,
    /// Only edits from Hold can confirm a position in Hold.
    desk_revision: Option<u64>,
}

impl Target {
    pub(super) fn new(play: &Play, app: &App) -> Option<Self> {
        Some(Self {
            stamp: app.pairing.resolver.stamp()?,
            map: play.map()?.to_owned(),
            epoch: play.edits.epoch?,
        })
    }

    pub(super) fn current(&self, play: &Play, app: &App) -> bool {
        app.pairing.resolver.admits(self.stamp)
            && play.is_paired()
            && play.game_load().is_none()
            && play.edits.epoch == Some(self.epoch)
            && play.map().is_some_and(|map| map.eq_ignore_ascii_case(&self.map))
    }
}

impl Sent {
    fn matches(&self, reply: &VrGripReply, base: Option<u64>) -> bool {
        self.target.map.eq_ignore_ascii_case(&reply.map)
            && self.change.weapon.eq_ignore_ascii_case(&reply.weapon)
            && match self.change.contact {
                Some(at) => at == reply.contact && reply.generation > base.unwrap_or(0),
                None => reply.stock && reply.generation >= base.unwrap_or(0),
            }
    }
}

/// The inspector's state.
#[derive(Default)]
pub struct State {
    source: Option<Source>,
    /// What the item held when it was opened: the game's stock.
    stock: [f32; 3],
    /// What the file holds (opened or saved).
    saved: [f32; 3],
    /// What the inspector shows, world units.
    contact: [f32; 3],
    /// The generation the newest answer named; unknown before the first.
    generation: Option<u64>,
    sent: Option<Sent>,
    queued: Option<Change>,
    /// The latest Hold request acknowledged in full by this game.
    accepted: Option<(Target, Change)>,
    /// The newest value asked for (sent or queued; `Some(None)` a reset), so a
    /// release that changes nothing sends nothing.
    requested: Option<Option<[f32; 3]>>,
    dragging: Option<[f32; 3]>,
    undo: Vec<[f32; 3]>,
    ticket: u64,
    outcome: Outcome,
}

impl State {
    pub fn contact(&self) -> [f32; 3] {
        self.contact
    }

    pub fn contact_cm(&self) -> [f32; 3] {
        self.contact.map(|c| c * CM_PER_UNIT)
    }

    pub fn is_open(&self) -> bool {
        self.source.is_some()
    }

    pub fn dirty(&self) -> bool {
        self.contact.map(f32::to_bits) != self.saved.map(f32::to_bits)
    }

    pub fn outcome(&self) -> &Outcome {
        &self.outcome
    }

    pub fn generation(&self) -> Option<u64> {
        self.generation
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn weapon(&self) -> Option<&str> {
        self.source.as_ref().map(|s| s.doc.weapon.as_str())
    }

    pub fn path(&self) -> Option<&Path> {
        self.source.as_ref().map(|s| s.path.as_path())
    }

    /// For `game.status` and the inspector.
    pub fn view(&self) -> Value {
        serde_json::json!({
            "open": self.is_open(),
            "path": self.path(),
            "weapon": self.weapon(),
            "contact_cm": self.contact_cm(),
            "stock_cm": self.stock.map(|c| c * CM_PER_UNIT),
            "dirty": self.dirty(),
            "generation": self.generation,
            "undo": self.undo.len(),
            "sending": self.sent.is_some() || self.queued.is_some(),
            "outcome": match &self.outcome {
                Outcome::Local(why) => serde_json::json!({"state": "local", "why": why}),
                Outcome::Sent => serde_json::json!({"state": "sent"}),
                Outcome::Applied(g) => serde_json::json!({"state": "applied", "generation": g}),
                Outcome::Refused(why) => serde_json::json!({"state": "refused", "why": why}),
            },
        })
    }
}

/// Where `content/vr/grips/shotgun.grip.yaml` is, searching upward from the
/// working directory.
pub fn default_source() -> Option<PathBuf> {
    let here = std::env::current_dir().ok()?;
    here.ancestors()
        .map(|dir| dir.join("content/vr/grips/shotgun.grip.yaml"))
        .find(|p| p.is_file())
}

impl Play {
    /// The solo game accepted this exact right-hand contact. The answer
    /// says nothing about the other points, roll or a frame being drawn.
    pub fn vr_grip_confirmed(&self, app: &App) -> bool {
        let Some((target, change)) = &self.grip.accepted else { return false };
        let Some(docs) = app.vr_desk.hold.docs() else { return false };
        change.desk_revision == Some(app.vr_desk.grip_revision)
            && change.weapon.eq_ignore_ascii_case(&docs.grip.weapon)
            && change.contact == Some(docs.grip.grip.p)
            && target.current(self, app)
            && self.grip_preview_blocked(app).is_none()
            && !app.vr_desk.fitting.moving
    }

    /// A right-hand edit reported by vr.fit was applied by the game itself.
    pub(super) fn grip_fitted(&mut self, app: &App, target: Target, edit: &agent_proto_vr::VrFitEdit) {
        if self.grip.sent.is_none() {
            self.grip.accepted = Some((target, Change {
                weapon: edit.weapon.clone(),
                contact: Some(edit.at),
                desk_revision: Some(app.vr_desk.grip_revision),
            }));
        }
    }

    /// A disconnected link may never return a pending call. In particular
    /// the first drag in the next session must not queue behind it.
    pub(super) fn grip_follow(&mut self, app: &App) {
        if self.grip.sent.as_ref().is_some_and(|sent| !sent.target.current(self, app)) {
            self.grip.sent = None;
            self.grip.queued = None;
            self.grip.outcome = Outcome::Refused("The game or level changed".into());
        }
        if self.grip.accepted.is_some() && !self.vr_grip_confirmed(app) {
            self.grip.accepted = None;
        }
        if !self.is_paired() {
            self.grip.generation = None;
        }
    }

    /// Reads a `vr-grip` file into the inspector.
    pub fn grip_open(&mut self, path: &Path) -> Result<(), String> {
        if self.grip.sent.is_some() {
            return Err("Wait for the game to finish applying the grip".into());
        }
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let doc =
            workspace::vr_grip::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let at = doc.grip.p;
        self.grip = State {
            stock: at,
            saved: at,
            contact: at,
            generation: self.grip.generation,
            ticket: self.grip.ticket,
            source: Some(Source {
                path: path.to_owned(),
                text,
                doc,
            }),
            ..State::default()
        };
        Ok(())
    }

    /// Why a change is not sent to the game, if it is not.
    pub fn grip_blocked(&self, app: &App) -> Option<String> {
        if self.grip.source.is_none() {
            return Some("open a grip first".into());
        }
        self.grip_preview_blocked(app)
    }

    /// The authored pose editor needs the same lease and runtime method.
    pub fn grip_preview_blocked(&self, app: &App) -> Option<String> {
        if !self.is_paired() {
            return Some("not paired".into());
        }
        if !self.live_edits {
            return Some("View mode: grant the edit lease first (game.edit)".into());
        }
        self.session_refusal(app)
            .or_else(|| (self.session != Some(SessionKind::Local)).then(|| "Grip edits need a solo game".into()))
            .or_else(|| (self.game_load().is_some() || self.edits.epoch.is_none()).then(|| "Waiting for the level to load".into()))
            .or_else(|| self.require_method(method::VR_GRIP_SET).err())
            .or_else(|| self.require_method(method::VR_GRIP_RESET).err())
            .or_else(|| {
                self.map()
                    .is_none()
                    .then(|| "the game has no map yet".into())
            })
    }

    /// A drag begins: its start is the one undo step the drag makes.
    pub fn grip_begin_drag(&mut self) {
        if self.grip.source.is_some() && self.grip.dragging.is_none() {
            self.grip.dragging = Some(self.grip.contact);
        }
    }

    /// The drag's newest value (world units). The latest finite value is
    /// sent; a value that is not a number is dropped.
    pub fn grip_drag(&mut self, app: &mut App, contact: [f32; 3]) {
        if self.grip.source.is_none() || !contact.iter().all(|c| c.is_finite()) {
            return;
        }
        self.grip_begin_drag();
        self.grip.contact = contact;
        self.grip_send(app, Some(contact));
    }

    /// The drag ends: one undo step, and the final value is sent.
    pub fn grip_end_drag(&mut self, app: &mut App) {
        let Some(start) = self.grip.dragging.take() else {
            return;
        };
        if start.map(f32::to_bits) != self.grip.contact.map(f32::to_bits) {
            self.grip.undo.push(start);
        }
        let last = Some(self.grip.contact.map(f32::to_bits));
        if self
            .grip
            .requested
            .is_none_or(|r| r.map(|v| v.map(f32::to_bits)) != last)
        {
            self.grip_send(app, Some(self.grip.contact));
        }
    }

    /// Undo one drag: the contact it started from. Returning to the stock
    /// contact resets the game's grip.
    pub fn grip_undo(&mut self, app: &mut App) {
        let Some(previous) = self.grip.undo.pop() else {
            return;
        };
        self.grip.dragging = None;
        self.grip.contact = previous;
        let stock = previous.map(f32::to_bits) == self.grip.stock.map(f32::to_bits);
        self.grip_send(app, if stock { None } else { Some(previous) });
    }

    /// Writes the package file with the shown contact.
    pub fn grip_save(&mut self) -> Result<PathBuf, String> {
        let source = self.grip.source.as_mut().ok_or("open a grip first")?;
        let mut doc = source.doc.clone();
        doc.grip.p = self.grip.contact;
        let text = workspace::vr_grip::render(&doc, &source.text)?;
        std::fs::write(&source.path, &text)
            .map_err(|e| format!("{}: {e}", source.path.display()))?;
        source.doc = doc;
        source.text = text;
        self.grip.saved = self.grip.contact;
        Ok(source.path.clone())
    }

    /// One `game.grip` operation.
    pub(super) fn grip_request(&mut self, app: &mut App, op: GripOp) {
        match op {
            GripOp::Open(path) => {
                let Some(path) = path.or_else(default_source) else {
                    app.error("grip: content/vr/grips/shotgun.grip.yaml is not found from the working directory: name a path");
                    return;
                };
                if let Err(why) = self.grip_open(&path) {
                    app.error(format!("grip: {why}"));
                }
            }
            GripOp::Begin => self.grip_begin_drag(),
            GripOp::Drag(contact) => self.grip_drag(app, contact),
            GripOp::End => self.grip_end_drag(app),
            GripOp::Undo => self.grip_undo(app),
            GripOp::Save => match self.grip_save() {
                Ok(path) => app.info(format!("grip saved to {}", path.display())),
                Err(why) => app.error(format!("grip: {why}")),
            },
        }
    }

    /// Sends `value` (a reset for `None`), or queues it behind the call in
    /// flight. Nothing leaves in View.
    fn grip_send(&mut self, app: &mut App, value: Option<[f32; 3]>) {
        self.grip.accepted = None;
        if let Some(why) = self.grip_blocked(app) {
            self.grip.queued = None;
            self.grip.outcome = Outcome::Local(why);
            return;
        }
        let Some(weapon) = self.grip.weapon().map(str::to_owned) else { return };
        self.grip.requested = Some(value);
        self.grip_enqueue(app, Change { weapon, contact: value, desk_revision: None });
    }

    /// Preview only the authored contact. The live inspector's draft,
    /// source file and undo stack stay independent.
    pub fn grip_preview(&mut self, app: &App, doc: &VrGripDoc) {
        self.preview_contact(app, doc, None);
    }

    pub(super) fn grip_desk_preview(&mut self, app: &App, doc: &VrGripDoc) {
        self.preview_contact(app, doc, Some(app.vr_desk.grip_revision));
    }

    fn preview_contact(&mut self, app: &App, doc: &VrGripDoc, desk_revision: Option<u64>) {
        self.grip.accepted = None;
        if let Some(why) = self.grip_preview_blocked(app).or_else(|| doc.check().err()) {
            self.grip.queued = None;
            self.grip.outcome = Outcome::Refused(why);
            return;
        }
        self.grip.requested = None;
        self.grip_enqueue(app, Change {
            weapon: doc.weapon.clone(),
            contact: Some(doc.grip.p),
            desk_revision,
        });
    }

    fn grip_enqueue(&mut self, app: &App, change: Change) {
        if self.grip.sent.is_some() {
            self.grip.queued = Some(change);
        } else {
            self.grip_call(app, change, false);
        }
    }

    fn grip_call(&mut self, app: &App, change: Change, retried: bool) {
        let Some(target) = Target::new(self, app) else { return };
        let map = target.map.clone();
        let base = self.grip.generation;
        let weapon = change.weapon.clone();
        let (name, params) = match change.contact {
            Some(contact) => (
                method::VR_GRIP_SET,
                serde_json::to_value(VrGripSetParams {
                    map,
                    weapon,
                    datum: None,
                    base,
                    contact,
                }),
            ),
            None => (
                method::VR_GRIP_RESET,
                serde_json::to_value(VrGripResetParams {
                    map,
                    weapon,
                    datum: None,
                    base,
                }),
            ),
        };
        let Ok(params) = params else { return };
        self.grip.ticket += 1;
        let id = self.grip.ticket;
        self.grip.sent = Some(Sent {
            id,
            change,
            retried,
            target,
        });
        self.grip.outcome = Outcome::Sent;
        self.call(name, params, Purpose::Grip(id));
    }

    /// The game's answer to the call `id`.
    pub(super) fn grip_answer(&mut self, app: &mut App, id: u64, result: Result<Value, RpcError>) {
        let Some(sent) = self.grip.sent.take_if(|s| s.id == id) else {
            return;
        };
        if !sent.target.current(self, app) {
            // The session ended or became another: what was queued was for the old one.
            self.grip.queued = None;
            self.grip.outcome = Outcome::Refused("the game session changed".into());
            return;
        }
        match result {
            Ok(reply) => match serde_json::from_value::<VrGripReply>(reply) {
                Ok(reply) if sent.matches(&reply, self.grip.generation) => {
                    self.grip.generation = Some(reply.generation);
                    self.grip.outcome = Outcome::Applied(reply.generation);
                    if let Some(next) = self.grip.queued.take() {
                        if let Some(why) = self.grip_preview_blocked(app) {
                            self.grip.outcome = Outcome::Local(why);
                        } else {
                            self.grip_call(app, next, false);
                        }
                    } else if sent.change.desk_revision.is_some() {
                        self.grip.accepted = Some((sent.target, sent.change));
                    }
                }
                Ok(_) => {
                    self.grip.queued = None;
                    self.grip.outcome = Outcome::Refused("The game answered for a different grip".into());
                }
                Err(e) => {
                    self.grip.queued = None;
                    self.grip.outcome =
                        Outcome::Refused(format!("the game's answer does not read: {e}"));
                }
            },
            Err(e) => {
                let stale = e
                    .data
                    .as_ref()
                    .is_some_and(|d| d["reason"] == reason::STALE);
                if let (true, false, Some(current)) = (
                    stale,
                    sent.retried,
                    e.data.as_ref().and_then(|d| d["generation"].as_u64()),
                ) {
                    // Another writer moved the generation: adopt it and send the newest value once more.
                    self.grip.generation = Some(current);
                    if let Some(why) = self.grip_preview_blocked(app) {
                        self.grip.queued = None;
                        self.grip.outcome = Outcome::Local(why);
                        return;
                    }
                    let newest = self.grip.queued.take().unwrap_or(sent.change);
                    self.grip_call(app, newest, true);
                    return;
                }
                self.grip.queued = None;
                if stale {
                    self.grip.generation = e
                        .data
                        .as_ref()
                        .and_then(|d| d["generation"].as_u64())
                        .or(self.grip.generation);
                }
                self.grip.outcome = Outcome::Refused(e.message);
            }
        }
    }
}
