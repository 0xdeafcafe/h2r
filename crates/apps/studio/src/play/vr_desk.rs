//! The VR page's side of the game (docs/apps/studio/design/vr.md): the eye
//! frames read into `app::vr_desk`, the pacing kept as the page has it, and
//! each thing the page asks for done, once a frame.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use agent_proto::RpcError;
use agent_proto_vr::{VrFitParams, VrFitReply, VrReplayParams, VrStreamFramesParams, VrStreamFramesReply, VrStreamMeasureParams, VrStreamMeasureReply, method};
use serde_json::{Value, json};
use workspace::vr_tuning::{Pacing, Tuning};

use super::Play;
use super::grip::Target;
use super::link::Purpose;
use super::vr_bench::{BenchOp, HoldPatch};
use super::vr_editor::{EditorOp, plain_words};
use crate::app::App;
use crate::app::vr_desk::{Ask, Fitting, See, View};

/// How often the frames are read. The game keeps some seconds of them.
const FRAMES_EVERY: Duration = Duration::from_millis(250);
/// How often the game's settings are read again while the page shows.
const SETTINGS_EVERY: Duration = Duration::from_secs(2);
/// How often the game is asked what the hands did to a hold.
const FIT_EVERY: Duration = Duration::from_millis(200);

#[derive(Default)]
pub(super) struct State {
    /// The session followed, by its nonce.
    session: Option<u64>,
    asked_at: Option<Instant>,
    /// A read of the frames is under way.
    reading: bool,
    /// The game's tuning was asked for, once a session.
    tuning_asked: bool,
    /// What the game was last sent as pacing.
    sent: Option<Pacing>,
    /// The tuning the game was last sent the changes of, and which of its
    /// values it was ever sent: one put back is sent too.
    tuned: Option<Tuning>,
    told: BTreeSet<(String, String)>,
    settings_at: Option<Instant>,
    /// The page turned the body's camera on, and turns it off.
    body: bool,
    /// A recorded motion plays for the stand-in.
    motion: bool,
    fit: Fit,
}

/// The hands that fit a hold in the headset, as the game was asked for them.
#[derive(Default)]
struct Fit {
    /// The game was told they do.
    told: bool,
    asked_at: Option<Instant>,
    /// The load and local hand edit at the start of the read.
    reading: Option<(Target, u64)>,
    /// Only read edits after the first answer from this level load.
    epoch: Option<u64>,
    since: Option<u64>,
}

impl Play {
    /// Once a frame, after the VR stream, the bench and the editor.
    pub(super) fn vr_desk_pump(&mut self, app: &mut App, now: Instant) {
        if crate::api::tour_state::vr_readings() {
            return;
        }
        let session = self.is_paired().then(|| app.pairing.resolver.current().map(|s| s.nonce)).flatten();
        self.grip_follow(app);
        app.vr_desk.frames.follow(session);
        if self.vr_desk.session != session {
            self.vr_desk = State { session, ..State::default() };
            app.vr_desk.pacing.in_force = None;
            app.vr_desk.live_trouble = None;
            app.vr_desk.fitting = Fitting::default();
            app.vr_desk.stop_trial();
        }
        let looked_at = app.vr_desk.looked_at(now);
        if looked_at {
            let data = app.data_root();
            app.vr_desk.open_here(&data);
            if self.bench.root.is_none() {
                self.bench.root = app.vr_desk.root().map(std::path::Path::to_owned);
            }
            self.vr.perf.touch(now);
        }
        app.vr_desk.frames.runs.open(&app.data_root().join("studio").join("vr-frames"));
        if let Err(why) = app.vr_desk.trial_step(now) {
            app.error(why);
        }
        self.vr_desk_asks(app);
        self.vr_desk_mirror(app);
        self.vr_desk_view(app, looked_at);
        self.vr_desk_fit(app, now);
        if session.is_none() {
            return;
        }
        self.vr_desk_pacing(app, looked_at);
        if looked_at && self.vr_desk.settings_at.is_none_or(|t| now >= t + SETTINGS_EVERY) {
            self.vr_desk.settings_at = Some(now);
            self.editor_settings_again();
        }

        let due = self.vr_desk.asked_at.is_none_or(|t| now >= t + FRAMES_EVERY);
        if app.vr_desk.wants_frames(now) && due && !self.vr_desk.reading {
            if let Err(why) = self.require_method(method::VR_STREAM_FRAMES) {
                app.vr_desk.frames.trouble = Some(plain_words(&why));
                return;
            }
            self.vr_desk.asked_at = Some(now);
            self.vr_desk.reading = true;
            let params = VrStreamFramesParams { since: app.vr_desk.frames.since(), limit: None };
            self.call(method::VR_STREAM_FRAMES, json!(params), Purpose::VrDesk("frames"));
        }
    }

    /// Why the hands cannot fit a hold in the headset, if they cannot.
    pub fn vr_fit_blocked(&self, app: &App) -> Option<String> {
        self.grip_preview_blocked(app).or_else(|| self.require_method(method::VR_FIT).err()).map(|why| plain_words(&why))
    }

    /// Have the player's left hand fit the hold while the page has it on. It
    /// goes on with the page hidden: whoever wears the headset sees neither.
    fn vr_desk_fit(&mut self, app: &mut App, now: Instant) {
        if app.vr_desk.fitting.on
            && let Some(why) = self.vr_fit_blocked(app)
        {
            app.info(why.clone());
            app.vr_desk.fitting = Fitting { trouble: Some(why), ..Fitting::default() };
        }
        let (on, fit) = (app.vr_desk.fitting.on, &mut self.vr_desk.fit);
        let due = fit.asked_at.is_none_or(|t| now >= t + FIT_EVERY);
        // Turned off, it is told so once, and says what was done last.
        if fit.reading.is_some() || !due || !(on || fit.told) || !self.is_paired() {
            return;
        }
        let Some(target) = Target::new(self, app) else { return };
        let fit = &mut self.vr_desk.fit;
        if fit.epoch != self.edits.epoch {
            fit.epoch = self.edits.epoch;
            fit.since = None;
        }
        fit.reading = Some((target, app.vr_desk.grip_revision));
        (fit.told, fit.asked_at) = (on, Some(now));
        let params = VrFitParams { on, since: fit.since };
        self.call(method::VR_FIT, json!(params), Purpose::VrDesk("fit"));
    }

    /// Do what the page asked for.
    fn vr_desk_asks(&mut self, app: &mut App) {
        for ask in app.vr_desk.take_asks() {
            match ask {
                Ask::Grip(doc) => {
                    // With no game the file is what counts.
                    if self.is_paired() {
                        self.grip_desk_preview(app, &doc);
                    }
                }

                Ask::Setting { key, value } => self.editor_request(app, EditorOp::Graphics(Some((key, value)))),
                Ask::Reach { class, slot, hold } => {
                    let patch = HoldPatch {
                        support_in_m: Some(hold.support_in_m),
                        support_out_m: Some(hold.support_out_m),
                        shoulder: Some(hold.shoulder),
                        damping_cutoff_hz: Some(hold.damping_cutoff_hz),
                        damping_beta: Some(hold.damping_beta),
                    };
                    self.bench_request(app, BenchOp::Hold { class: Some(class), slot: Some(slot), patch });
                }
                Ask::Measure(params) => {
                    let motion = app.vr_desk.frames.motion.as_ref().filter(|_| !params.stop);
                    let params = motion.map_or(params, |m| VrStreamMeasureParams {
                        still: true,
                        seconds: params.seconds.min(m.span_s as f32).max(VrStreamMeasureParams::SECONDS[0]),
                        ..params
                    });
                    let off = match self.require_method(method::VR_STREAM_MEASURE) {
                        Ok(()) if self.is_paired() => None,
                        Ok(()) => Some("No game is running to measure".to_owned()),
                        Err(why) => Some(plain_words(&why)),
                    };
                    match off {
                        None => self.call(method::VR_STREAM_MEASURE, json!(params), Purpose::VrDesk("measure")),
                        Some(why) => {
                            app.vr_desk.stop_trial();
                            app.info(why);
                        }
                    }
                }
            }
        }
    }

    /// Play the recorded motion for the stand-in from its beginning, or end it.
    fn vr_desk_motion(&mut self, name: Option<String>) {
        if name.is_none() && !self.vr_desk.motion {
            return;
        }
        self.vr_desk.motion = name.is_some();
        // The game refuses a second one beside one that plays.
        self.call(method::VR_REPLAY_STOP, Value::Null, Purpose::VrDesk("motion-stop"));
        if let Some(file) = name {
            self.call(method::VR_REPLAY, json!(VrReplayParams { file, ..VrReplayParams::default() }), Purpose::VrDesk("motion"));
        }
    }

    /// What the game's side holds that the page shows and edits.
    fn vr_desk_mirror(&mut self, app: &mut App) {
        let desk = &mut app.vr_desk;
        desk.settings_are(&self.editor.graphics.rows);
        desk.game_centre = self.bench.centre();
        desk.reach_is(self.bench.current().map(|(_, pair)| pair.get(pair.active)));
        desk.pacing.in_force = self.bench.pacing_in_force;
        if let Some(root) = desk.root().filter(|_| self.bench.root.is_none()) {
            self.bench.root = Some(root.to_owned());
        }
    }

    /// The body's camera runs while the page shows it. The editor takes
    /// the document's demand for eye pictures before it reads each frame.
    fn vr_desk_view(&mut self, app: &mut App, looked_at: bool) {
        let body = looked_at && app.vr_desk.view == View::Look && app.vr_desk.see == See::Body;
        let can = self.is_paired() && self.has_method(agent_proto_render::method::RENDER_VIEW);
        if body != self.vr_desk.body && (can || !body) {
            self.vr_desk.body = body;
            if self.bench.mirror != body {
                self.bench_request(app, BenchOp::Mirror(body));
            }
        }
    }

    /// Keep the game's pacing and its tuning as the page has them.
    fn vr_desk_pacing(&mut self, app: &mut App, looked_at: bool) {
        let can = self.has_method(method::VR_TUNING) && self.has_method(method::VR_TUNING_SET);
        if !can {
            return;
        }
        if looked_at && !std::mem::replace(&mut self.vr_desk.tuning_asked, true) {
            self.bench_read_quietly();
        }
        if let Some(why) = self.bench.refused.take() {
            app.vr_desk.live_trouble = Some(plain_words(&why));
        }
        self.vr_desk_tuning(app);
        let to = app.vr_desk.wanted().0;
        // A game goes by its own package until something is changed here.
        let edited = app.vr_desk.pacing_dirty() || app.vr_desk.trial.is_some() || self.vr_desk.sent.is_some();
        if edited && self.vr_desk.sent != Some(to) && self.bench.pacing_in_force != Some(to) {
            self.vr_desk.sent = Some(to);
            self.bench_request(app, BenchOp::Pacing(to));
        }
    }

    /// Send what of comfort, the menu, the HUD and the buttons differs from
    /// the file, and what did and went back.
    fn vr_desk_tuning(&mut self, app: &mut App) {
        let desk = app.vr_desk.wanted().1;
        let state = &mut self.vr_desk;
        if state.tuned.unwrap_or(desk.saved) == desk.now {
            return;
        }
        let mut laid = desk.changed();
        state.told.extend(laid.iter().map(|(s, k, _)| (s.clone(), k.clone())));
        let now = serde_json::to_value(desk.now).unwrap_or_default();
        for (section, key) in &state.told {
            if !laid.iter().any(|(s, k, _)| s == section && k == key) {
                let of = &now[section.as_str()];
                laid.push((section.clone(), key.clone(), if key.is_empty() { of.clone() } else { of[key.as_str()].clone() }));
            }
        }
        state.tuned = Some(desk.now);
        self.bench_request(app, BenchOp::Tuning(laid));
    }

    pub(super) fn vr_desk_answer(&mut self, app: &mut App, what: &'static str, result: Result<Value, RpcError>) {
        let now = Instant::now();
        let said = result.map_err(|e| plain_words(&e.message));
        match what {
            "frames" => {
                self.vr_desk.reading = false;
                let said = said.and_then(|v| serde_json::from_value::<VrStreamFramesReply>(v).map_err(|e| format!("The frames do not read: {e}")));
                match said {
                    Ok(reply) => match app.vr_desk.frames.take(reply, self.bench.pacing_in_force, now) {
                        Some(Ok(id)) => {
                            self.vr_desk_motion(None);
                            if app.vr_desk.trial.is_none() {
                                app.info("The measurement is kept");
                            } else if app.vr_desk.trial_kept(&id, now) {
                                app.info("Measured as it is set, beside what is saved");
                            }
                        }
                        Some(Err(why)) => {
                            self.vr_desk_motion(None);
                            app.vr_desk.stop_trial();
                            app.error(why);
                        }
                        None => {}
                    },
                    Err(why) => app.vr_desk.frames.trouble = Some(why),
                }
            }
            "measure" => match said.and_then(|v| serde_json::from_value::<VrStreamMeasureReply>(v).map_err(|e| e.to_string())) {
                Ok(reply) if reply.running => {
                    app.vr_desk.frames.measure(&reply, now);
                    if reply.of.is_some_and(|of| of.still) {
                        self.vr_desk_motion(app.vr_desk.frames.motion.as_ref().map(|m| m.name.clone()));
                    }
                }
                // It ends by itself: its last frames are read first.
                Ok(_) => {}
                Err(why) => {
                    app.vr_desk.stop_trial();
                    app.error(why);
                }
            },
            "fit" => {
                let Some((target, revision)) = self.vr_desk.fit.reading.take() else { return };
                if !target.current(self, app) {
                    self.vr_desk.fit.since = None;
                    return;
                }
                match said.and_then(|v| serde_json::from_value::<VrFitReply>(v).map_err(|e| e.to_string())) {
                    Ok(reply) => {
                        let since = self.vr_desk.fit.since.replace(reply.at);
                        let settled = !reply.moving && reply.trouble.is_none() && revision == app.vr_desk.grip_revision;
                        let fitting = &mut app.vr_desk.fitting;
                        (fitting.moving, fitting.trouble) = (reply.moving, reply.trouble.map(|t| plain_words(&t)));
                        for edit in reply.edits.iter().filter(|e| since.is_some_and(|n| n < e.n && e.n <= reply.at)) {
                            if let Err(why) = app.vr_desk.fitted(edit) {
                                app.info(why);
                            } else if settled
                                && edit.did == agent_proto_vr::VrFitDid::Right
                                && edit.n == reply.at
                            {
                                self.grip_fitted(app, target, edit);
                                break;
                            }
                        }
                    }
                    Err(why) => {
                        self.vr_desk.fit.told = false;
                        app.vr_desk.fitting = Fitting { trouble: Some(why.clone()), ..Fitting::default() };
                        app.error(why);
                    }
                }
            }
            "motion" => {
                if let Err(why) = said {
                    self.vr_desk.motion = false;
                    app.vr_desk.stop_trial();
                    app.error(format!("The recorded motion does not play: {why}"));
                }
            }
            _ => {}
        }
    }
}
