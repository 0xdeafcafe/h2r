//! The VR page's side of the game (docs/apps/studio/design/vr.md): the eye
//! frames read into `app::vr_desk`, the pacing kept as the page has it, and
//! each thing the page asks for done, once a frame.

use std::time::{Duration, Instant};

use agent_proto::RpcError;
use agent_proto_vr::{VrStreamFramesParams, VrStreamFramesReply, VrStreamMeasureReply, method};
use serde_json::{Value, json};
use workspace::vr_tuning::Pacing;

use super::Play;
use super::link::Purpose;
use super::vr_bench::{BenchOp, HoldPatch};
use super::vr_editor::{EditorOp, KeysOp, plain_words};
use crate::app::App;
use crate::app::vr_desk::{Ask, See, View};

/// How often the frames are read. The game keeps some seconds of them.
const FRAMES_EVERY: Duration = Duration::from_millis(250);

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
    /// The page knows the key map the file has.
    keys_read: bool,
    /// The page turned the body's camera on, and turns it off.
    body: bool,
    /// The page asked for the eyes' picture.
    eyes: bool,
}

impl Play {
    /// Once a frame, after the VR stream, the bench and the editor.
    pub(super) fn vr_desk_pump(&mut self, app: &mut App, now: Instant) {
        let session = self.is_paired().then(|| app.pairing.resolver.current().map(|s| s.nonce)).flatten();
        app.vr_desk.frames.follow(session);
        if self.vr_desk.session != session {
            self.vr_desk = State { session, keys_read: self.vr_desk.keys_read, ..State::default() };
            app.vr_desk.pacing.in_force = None;
            app.vr_desk.pacing_trouble = None;
        }
        let looked_at = app.vr_desk.looked_at(now);
        if looked_at {
            app.vr_desk.open_here();
            self.vr.perf.touch(now);
        }
        app.vr_desk.frames.runs.open(&app.data_root().join("studio").join("vr-frames"));
        self.vr_desk_asks(app);
        self.vr_desk_mirror(app);
        self.vr_desk_view(app, looked_at);
        if session.is_none() {
            return;
        }
        self.vr_desk_pacing(app, looked_at);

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

    /// Do what the page asked for.
    fn vr_desk_asks(&mut self, app: &mut App) {
        for ask in app.vr_desk.take_asks() {
            match ask {
                Ask::Grip(doc) => {
                    // With no game the file is what counts.
                    if self.is_paired() {
                        self.grip_preview(app, &doc);
                    }
                }
                Ask::Keys(map) => self.editor_request(app, EditorOp::Keys(KeysOp::Put(map))),
                Ask::KeysSaved(map) => self.editor.keys.saved = map,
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
                Ask::Measure(params) => match self.require_method(method::VR_STREAM_MEASURE) {
                    Ok(()) if self.is_paired() => self.call(method::VR_STREAM_MEASURE, json!(params), Purpose::VrDesk("measure")),
                    Ok(()) => app.info("No game is running to measure"),
                    Err(why) => app.info(plain_words(&why)),
                },
            }
        }
    }

    /// What the game's side holds that the page shows and edits.
    fn vr_desk_mirror(&mut self, app: &mut App) {
        let desk = &mut app.vr_desk;
        let keys = &self.editor.keys;
        if std::mem::replace(&mut self.vr_desk.keys_read, true) {
            desk.keys_moved(&keys.map);
        } else {
            desk.keys = keys.map.clone();
        }
        if desk.keys_saved != keys.saved {
            desk.keys_saved = keys.saved.clone();
        }
        if desk.settings != self.editor.graphics.rows {
            desk.settings.clone_from(&self.editor.graphics.rows);
        }
        desk.reach_is(self.bench.current().map(|(_, pair)| pair.get(pair.active)));
        desk.pacing.in_force = self.bench.pacing_in_force;
        if let Some(root) = desk.root().filter(|_| self.bench.root.is_none()) {
            self.bench.root = Some(root.to_owned());
        }
    }

    /// The eyes' picture and the body's camera run while the page shows them.
    fn vr_desk_view(&mut self, app: &mut App, looked_at: bool) {
        let shows = |see: &[See]| looked_at && app.vr_desk.view == View::Picture && see.contains(&app.vr_desk.see);
        let (eyes, body) = (shows(&[See::Eye, See::Both]), shows(&[See::Body]));
        let can = self.is_paired() && self.has_method(agent_proto_render::method::RENDER_VIEW);
        if body != self.vr_desk.body && (can || !body) {
            self.vr_desk.body = body;
            if self.bench.mirror != body {
                self.bench_request(app, BenchOp::Mirror(body));
            }
        }
        let eyes = eyes && self.vr.on() && self.can_stream_eyes();
        if eyes != self.vr_desk.eyes {
            self.vr_desk.eyes = eyes;
            if self.editor.stream.on != eyes {
                self.editor_request(app, EditorOp::Stream { on: Some(eyes), fps: None });
            }
        }
    }

    /// Keep the game's pacing as the page has it.
    fn vr_desk_pacing(&mut self, app: &mut App, looked_at: bool) {
        let can = self.has_method(method::VR_TUNING) && self.has_method(method::VR_TUNING_SET);
        if !can {
            return;
        }
        if looked_at && !std::mem::replace(&mut self.vr_desk.tuning_asked, true) {
            self.bench_read_quietly();
        }
        if let Some(why) = self.bench.refused.take() {
            app.vr_desk.pacing_trouble = Some(plain_words(&why));
        }
        let to = app.vr_desk.pacing.now;
        // A game goes by its own package until something is changed here.
        let edited = app.vr_desk.pacing_dirty() || self.vr_desk.sent.is_some();
        if edited && self.vr_desk.sent != Some(to) && self.bench.pacing_in_force != Some(to) {
            self.vr_desk.sent = Some(to);
            self.bench_request(app, BenchOp::Pacing(to));
        }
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
                        Some(Ok(_)) => app.info("The measurement is kept"),
                        Some(Err(why)) => app.error(why),
                        None => {}
                    },
                    Err(why) => app.vr_desk.frames.trouble = Some(why),
                }
            }
            "measure" => match said.and_then(|v| serde_json::from_value::<VrStreamMeasureReply>(v).map_err(|e| e.to_string())) {
                Ok(reply) if reply.running => app.vr_desk.frames.measure(&reply, now),
                // It ends by itself: its last frames are read first.
                Ok(_) => {}
                Err(why) => app.error(why),
            },
            _ => {}
        }
    }
}
