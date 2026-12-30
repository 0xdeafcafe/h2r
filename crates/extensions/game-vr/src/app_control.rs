//! The Quest app's own controls on the game: `POST /app` on the pose
//! server (`head_pose_server.rs`) and the agent method `vr.app`
//! (docs/extensions/agent/agent-api-input.md, "vr.app"; the app side is
//! `ship/platform/quest/app/src/main/cpp/ui.c`, docs/extensions/game/vr-head-look.md,
//! "The app's own menu").
//!
//! | `op` | Does |
//! |---|---|
//! | `pause` | holds the campaign's pause latch (the one the pause menu sets) |
//! | `resume` | releases the latch this module holds, and only that one |
//! | `quality` | `auto`, `sharp` or `fast`: the stream's tuning values |
//! | `flat` | closes the headset service (VR off on the game side) |
//! | `menu` | asks for the game's own pause menu (`agent_proto::editor::pause_menu`): an editor-mode game's pad gate hides Start, and lets this one press through |
//! | `status` | changes nothing |
//!
//! The pause is a want ([`WANT`]) that a hook before the UI update
//! ([`FEATURE`]) turns into the latch: the latch lives in guest memory,
//! and the UI update runs while the game is paused. Resume is the app's
//! user's own act, and the module never resumes by itself: a headset taken
//! off, a lost focus and a quit all pause, and the game stays paused until
//! `resume`.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use timeline::host_clock::Instant;

use agent_proto::{RpcError, code};
use game_core::lab_takeover::CampaignPause;
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use hooks::{Builder, Feature, Flow, Manifest};
use serde::{Deserialize, Serialize};

/// The feature's name (`H2_FEATURES=-vr-app-pause` leaves the pause to the menu).
pub const FEATURE: &str = "vr-app-pause";

/// A stream quality preset: what the app's Quality row cycles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    /// The shipped tuning.
    Auto,
    /// The centre as sharp as the stock warp closes at, for GPU time.
    Sharp,
    /// A smaller drawn and encoded eye, for a slow Mac or a busy link.
    Fast,
}

impl Quality {
    pub fn name(self) -> &'static str {
        match self {
            Quality::Auto => "auto",
            Quality::Sharp => "sharp",
            Quality::Fast => "fast",
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => Quality::Sharp,
            2 => Quality::Fast,
            _ => Quality::Auto,
        }
    }

    fn to_u8(self) -> u8 {
        self as u8
    }

    /// The tuning's stream block for this preset, over the shipped one.
    pub fn stream(self) -> vr_tuning::Stream {
        let base = vr_tuning::Stream::default();
        match self {
            Quality::Auto => base,
            Quality::Sharp => vr_tuning::Stream { render_scale: 1.8, ..base },
            Quality::Fast => vr_tuning::Stream {
                render_scale: 1.0,
                overscan_deg: 8.0,
                eye_cap: [1536, 1728],
                ..base
            },
        }
    }
}

/// What the app asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Pause,
    Resume,
    Quality(Quality),
    Flat,
    Menu,
    Status,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    op: String,
    #[serde(default)]
    quality: Option<Quality>,
    /// Why, for the log (`unmount`, `focus`, `quit`, `menu`).
    #[serde(default)]
    why: Option<String>,
}

/// Reads one request body; the reason, if any, is for the log.
pub fn parse(body: &[u8]) -> Result<(Op, Option<String>), String> {
    let r: Request = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    let op = match (r.op.as_str(), r.quality) {
        ("pause", None) => Op::Pause,
        ("resume", None) => Op::Resume,
        ("flat", None) => Op::Flat,
        ("menu", None) => Op::Menu,
        ("status", None) => Op::Status,
        ("quality", Some(q)) => Op::Quality(q),
        ("quality", None) => return Err("quality needs `quality`: auto, sharp or fast".into()),
        ("pause" | "resume" | "flat" | "menu" | "status", Some(_)) => {
            return Err(format!("{} takes no `quality`", r.op));
        }
        (other, _) => return Err(format!("unknown op {other:?}: pause, resume, quality, flat, menu, status")),
    };
    Ok((op, r.why))
}

/// What the app (and the agent) read back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// The campaign is paused now, by anyone (this module or the pause menu).
    pub paused: bool,
    /// This module holds the latch.
    pub held: bool,
    /// A pause can be held: a campaign is running. False in the menus and in
    /// multiplayer, where the app's pause has nothing to hold.
    pub available: bool,
    pub quality: Quality,
    /// Why the last request did nothing.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub error: Option<String>,
}

/// The app wants the game paused.
static WANT: AtomicBool = AtomicBool::new(false);
/// What the hook saw on its last pass.
static HELD: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(false);
static AVAILABLE: AtomicBool = AtomicBool::new(false);
/// A pass of the hook has run since the want last changed.
static SEEN: AtomicBool = AtomicBool::new(false);
static QUALITY: AtomicU8 = AtomicU8::new(0);
static LATCH: Mutex<Option<CampaignPause>> = Mutex::new(None);

/// What the hook does with the latch on one pass.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Nothing,
    /// Set the latch.
    Acquire,
    /// Clear the latch this module set.
    Release,
    /// Another holder has the pause (the pause menu): the want is dropped,
    /// so closing that menu does not pause again.
    GiveUp,
    /// No campaign to pause: the want is dropped.
    Unavailable,
    /// The campaign ended under the latch: forget it.
    Forget,
}

/// The pure decision: `paused` is the latch bytes' state (`None` with no
/// campaign running), `held` whether this module set it.
pub fn decide(want: bool, held: bool, paused: Option<bool>) -> Step {
    match (want, held, paused) {
        (true, false, Some(false)) => Step::Acquire,
        (true, false, Some(true)) => Step::GiveUp,
        (true, false, None) => Step::Unavailable,
        (false, true, Some(_)) => Step::Release,
        (_, true, None) => Step::Forget,
        _ => Step::Nothing,
    }
}

/// One pass over guest memory, from the hook.
pub fn drive(m: &mut dyn GuestMemory) {
    let mut latch = LATCH.lock().unwrap_or_else(|e| e.into_inner());
    let want = WANT.load(Ordering::SeqCst);
    let state = CampaignPause::is_paused(m);
    match decide(want, latch.is_some(), state) {
        Step::Acquire => match CampaignPause::acquire(m) {
            Some(p) => *latch = Some(p),
            None => WANT.store(false, Ordering::SeqCst),
        },
        Step::Release => {
            if let Some(p) = latch.take() {
                p.release(m);
            }
        }
        Step::GiveUp | Step::Unavailable => WANT.store(false, Ordering::SeqCst),
        Step::Forget => {
            *latch = None;
        }
        Step::Nothing => {}
    }
    PAUSED.store(CampaignPause::is_paused(m).unwrap_or(false), Ordering::SeqCst);
    AVAILABLE.store(state.is_some(), Ordering::SeqCst);
    HELD.store(latch.is_some(), Ordering::SeqCst);
    SEEN.store(true, Ordering::SeqCst);
}

/// The state as the hook last saw it.
pub fn status() -> Status {
    Status {
        paused: PAUSED.load(Ordering::SeqCst),
        held: HELD.load(Ordering::SeqCst),
        available: AVAILABLE.load(Ordering::SeqCst),
        quality: Quality::from_u8(QUALITY.load(Ordering::SeqCst)),
        error: None,
    }
}

/// How long a pause or resume waits for the hook to apply it (the UI update
/// runs every frame).
const APPLY_WAIT: Duration = Duration::from_millis(400);

fn wait_applied(done: impl Fn(&Status) -> bool) -> Status {
    let until = Instant::now() + APPLY_WAIT;
    loop {
        let s = status();
        if done(&s) || Instant::now() >= until {
            return s;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Puts the quality preset's stream block in force, over the tuning in force
/// (the path `vr.tuning.set` writes). A headset is a client of the owner's
/// own game, so the solo-game lease of that method is not asked here.
fn apply_quality(q: Quality) -> Result<(), String> {
    let mut t = vr_tuning::get();
    t.stream = q.stream();
    t.check()?;
    vr_tuning::set(t);
    Ok(())
}

/// Applies one op and answers the state after it. A refusal answers the
/// state with `error` set.
pub fn handle(op: Op, why: Option<&str>) -> Status {
    let why = why.unwrap_or("");
    match op {
        Op::Status => status(),
        Op::Pause => {
            logging::info!(target: "vr_app", "pause ({why})");
            SEEN.store(false, Ordering::SeqCst);
            WANT.store(true, Ordering::SeqCst);
            let mut s = wait_applied(|s| s.held || s.paused);
            if !s.paused && !s.held {
                s.error = Some(if s.available {
                    "the game did not take the pause".into()
                } else {
                    "no campaign is running to pause".into()
                });
                WANT.store(false, Ordering::SeqCst);
            }
            s
        }
        Op::Resume => {
            logging::info!(target: "vr_app", "resume ({why})");
            WANT.store(false, Ordering::SeqCst);
            let mut s = wait_applied(|s| !s.held);
            if s.paused && !s.held {
                s.error = Some("paused by the game's own menu: resume there".into());
            }
            s
        }
        Op::Quality(q) => {
            logging::info!(target: "vr_app", "quality {} ({why})", q.name());
            match apply_quality(q) {
                Ok(()) => {
                    QUALITY.store(q.to_u8(), Ordering::SeqCst);
                    status()
                }
                Err(e) => Status { error: Some(e), ..status() },
            }
        }
        Op::Menu => {
            logging::info!(target: "vr_app", "the game's pause menu ({why})");
            agent_proto::editor::pause_menu::ask();
            status()
        }
        Op::Flat => {
            logging::info!(target: "vr_app", "back to the flat screen ({why})");
            // After the answer has gone out: closing the service ends the
            // connection this request came in on.
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(250));
                crate::head_look_glue::vr_stream_stop();
            });
            status()
        }
    }
}

/// `vr.app`'s params are the request body.
pub fn call(params: serde_json::Value) -> Result<serde_json::Value, RpcError> {
    let body = serde_json::to_vec(&params).map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))?;
    let (op, why) = parse(&body).map_err(|e| RpcError::new(code::INVALID_PARAMS, e))?;
    serde_json::to_value(handle(op, why.as_deref())).map_err(|e| RpcError::new(code::UNAVAILABLE, e.to_string()))
}

/// The hook that turns the want into the latch.
pub struct AppPause;

impl Feature for AppPause {
    fn manifest(&self) -> Manifest {
        Manifest::new(FEATURE, "The Quest app's menu pauses and resumes the campaign")
            .doc("docs/extensions/game/vr-head-look.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), hooks::BuildError> {
        b.raw()
            .before(&points::UI_UPDATE, "the Quest app's pause latch", move |c| {
                let mut mem = c.ctx.runtime().memory();
                drive(&mut *mem);
                Ok(Flow::Continue)
            })
            // Every other hook before the UI update goes first; one that
            // takes the frame (a dialog opening) delays the latch a frame.
            .after_feature("live-join-link")
            .after_feature("theater-link")
            .after_feature("forge-screens")
            .after_feature("lab-takeover")
            .after_feature(game_core::pause_change_map::FEATURE)
            .after_feature(game_core::variant_quick::page::ROW_FEATURE)
            .after_feature("theater-pause-driver")
            .after_feature("vr-headset")
            .optional();
        // The latch this module set is not in the saved state: a load under
        // it would leave the campaign paused with nobody to let it go.
        b.snapshot(hooks::SnapshotPolicy::forbid_while(|| {
            (WANT.load(Ordering::Relaxed) || HELD.load(Ordering::Relaxed))
                .then(|| "the headset app holds the campaign paused".to_string())
        }));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_parse_and_refuse() {
        let p = |s: &str| parse(s.as_bytes()).map(|(op, _)| op);
        assert_eq!(p(r#"{"op":"pause"}"#), Ok(Op::Pause));
        assert_eq!(p(r#"{"op":"resume","why":"menu"}"#), Ok(Op::Resume));
        assert_eq!(p(r#"{"op":"quality","quality":"sharp"}"#), Ok(Op::Quality(Quality::Sharp)));
        assert_eq!(p(r#"{"op":"flat"}"#), Ok(Op::Flat));
        assert_eq!(p(r#"{"op":"menu","why":"menu"}"#), Ok(Op::Menu));
        assert!(p(r#"{"op":"menu","quality":"fast"}"#).is_err());
        assert_eq!(p(r#"{"op":"status"}"#), Ok(Op::Status));
        assert!(p(r#"{"op":"quality"}"#).is_err());
        assert!(p(r#"{"op":"quality","quality":"ultra"}"#).is_err());
        assert!(p(r#"{"op":"pause","quality":"fast"}"#).is_err());
        assert!(p(r#"{"op":"dance"}"#).is_err());
        assert!(p("nope").is_err());
        assert_eq!(parse(br#"{"op":"pause","why":"unmount"}"#).unwrap().1.as_deref(), Some("unmount"));
    }

    /// Only a want sets the latch, only the module's own latch is released
    /// and a pause somebody else holds is never taken over or resumed.
    #[test]
    fn the_latch_follows_the_want_and_never_resumes_by_itself() {
        // wanted, free to take
        assert_eq!(decide(true, false, Some(false)), Step::Acquire);
        // wanted, the pause menu already holds it: drop the want
        assert_eq!(decide(true, false, Some(true)), Step::GiveUp);
        // wanted, no campaign
        assert_eq!(decide(true, false, None), Step::Unavailable);
        // held and still wanted: leave it, however long it takes
        assert_eq!(decide(true, true, Some(true)), Step::Nothing);
        // the user resumed
        assert_eq!(decide(false, true, Some(true)), Step::Release);
        // nothing wanted, nothing held: whoever pauses, we do not touch it
        assert_eq!(decide(false, false, Some(true)), Step::Nothing);
        assert_eq!(decide(false, false, Some(false)), Step::Nothing);
        // the campaign ended under us
        assert_eq!(decide(true, true, None), Step::Forget);
        assert_eq!(decide(false, true, None), Step::Forget);
    }

    #[test]
    fn the_presets_are_stream_values_the_tuning_accepts() {
        for q in [Quality::Auto, Quality::Sharp, Quality::Fast] {
            let mut t = vr_tuning::VrTuning::default();
            t.stream = q.stream();
            assert_eq!(t.check(), Ok(()), "{}", q.name());
        }
        assert_eq!(Quality::Auto.stream(), vr_tuning::Stream::default());
        assert!(Quality::Sharp.stream().render_scale > Quality::Auto.stream().render_scale);
        assert!(Quality::Fast.stream().render_scale < Quality::Auto.stream().render_scale);
        assert!(Quality::Fast.stream().eye_cap[0] < Quality::Auto.stream().eye_cap[0]);
        assert_eq!(Quality::from_u8(Quality::Fast.to_u8()), Quality::Fast);
    }

    #[test]
    fn a_status_and_a_refusal_read_back_as_json() {
        let s = Status { paused: true, held: false, available: true, quality: Quality::Fast, error: Some("x".into()) };
        let j = serde_json::to_string(&s).unwrap();
        assert!(j.contains(r#""quality":"fast""#), "{j}");
        assert_eq!(serde_json::from_str::<Status>(&j).unwrap(), s);
        assert!(!serde_json::to_string(&Status { error: None, ..s }).unwrap().contains("error"));
    }
}
