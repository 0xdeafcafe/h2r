//! Inspect's calls on the paired game (docs/apps/studio/inspect.md, "Pick
//! anything" and "Time"): the Inspect tool's click is `render.pick`, whose
//! answer the chain hops on ([`crate::app::inspect::landing`]); the strip's
//! speed is `cheat.set game_speed`, sent to Studio's own game only. Asks are
//! left by the picture, the strip and the agent API, and go out once a frame
//! ([`Play::inspect_pump`]) so no caller holds the link.
use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::Play;
use super::link::Purpose;
use crate::app::App;
use crate::app::graph::Address;

/// The strip's speeds: the label and the game's `game_speed`.
pub const SPEEDS: [(&str, f64); 4] = [("1x", 1.0), ("1/2", 0.5), ("1/4", 0.25), ("1/10", 0.1)];
/// The strip's step sizes, in ticks.
pub const STEPS: [u64; 3] = [1, 5, 30];

const PICK: &str = "render.pick";
const CHEAT: &str = "cheat.set";

/// A call the UI or the API asks of the game.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// A click at a point of the picture (fractions), Shift for the pixel.
    Pick { at: [f32; 2], shift: bool },
    /// `game_speed`, an index of [`SPEEDS`].
    Speed(usize),
}

/// What Inspect holds of the game: the tool, the strip and the last pick.
#[derive(Debug, Default)]
pub struct Inspect {
    /// The Inspect tool of the World's strip is on: a click picks.
    pub on: bool,
    /// The last sealed-frame answer. No continuous sampling while playing.
    pub sample: Option<Value>,
    pub point: Option<[f32; 2]>,
    paused: bool,
    session: Option<(String, String)>,
    pub edge: usize,
    pub vertices: bool,
    pub lens: usize,
    pub focus_face: Option<String>,
    pub check_note: Option<String>,
    pub asks: Vec<Ask>,
    /// The speed shown, an index of [`SPEEDS`].
    pub speed: usize,
    /// The step size shown, an index of [`STEPS`].
    pub step: usize,
    /// The last pick's other hits, nearest first: the rail's rows.
    pub rail: Vec<Address>,
    /// `render.pick`'s rows by address, for the Face lens's `bary` and `vertices`.
    pub hits: BTreeMap<String, Value>,
    /// Where the last pick hopped.
    pub landed: Option<Address>,
    /// The game's refusal or why nothing was asked.
    pub note: Option<String>,
    /// The points of the picks in flight, oldest first.
    pending: Vec<([f32; 2], bool)>,
}

impl Inspect {
    pub fn step_ticks(&self) -> u64 {
        STEPS[self.step.min(STEPS.len() - 1)]
    }

    pub fn json(&self) -> Value {
        json!({
            "on": self.on,
            "frame": self.sample.as_ref().and_then(|v| v["frame"].as_u64()),
            "lens": (["Face", "Why", "Layers", "Values"].get(self.lens)),
            "speed": SPEEDS[self.speed.min(SPEEDS.len() - 1)].1,
            "step": self.step_ticks(),
            "landed": self.landed.as_ref().map(ToString::to_string),
            "rail": self.rail.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "note": self.note,
        })
    }
}

impl Play {
    /// Once a frame: the asks go to the game.
    pub fn inspect_pump(&mut self, app: &mut App) {
        let published = app.pairing.published.as_ref();
        let paused = published.is_some_and(|s| s["paused"] == true);
        let session = published.map(|s| (s["session"]["instance"].to_string(), s["map"].to_string()));
        let state = &mut app.pairing.inspect;
        if state.session != session || (state.paused && !paused) {
            for key in state.hits.keys() {
                app.inspect_cache.faces.remove(key);
            }
            if state.sample.take().is_some() {
                state.landed = None;
                state.rail.clear();
                state.hits.clear();
                state.point = None;
            }
            state.pending.clear();
            state.session = session;
        }
        state.paused = paused;
        let asks = std::mem::take(&mut state.asks);
        if asks.is_empty() {
            return;
        }
        let rect = super::pane_size::pick_rect(app);
        let state = &mut app.pairing.inspect;
        if !self.is_paired() {
            state.note = Some("no game is paired".into());
            return;
        }
        for ask in asks {
            match ask {
                Ask::Pick { at, shift } => {
                    if !self.has_method(PICK) {
                        state.note = Some(format!("the game does not offer {PICK}"));
                        continue;
                    }
                    let [x, y] = super::pane_size::in_frame(rect, at);
                    state.pending.push(([x, y], shift));
                    // The light probe replays the lights. Only ask for it on
                    // a deliberate pixel pick, never on a normal click.
                    let params = json!({"x": x, "y": y, "unit": "fraction", "lights": shift, "transparents": shift});
                    self.call(PICK, params, Purpose::Inspect);
                }
                Ask::Speed(i) => {
                    if !self.own_game() {
                        state.note = Some("the speed is for ick's own game: the game here is not its own".into());
                        continue;
                    }
                    let i = i.min(SPEEDS.len() - 1);
                    state.speed = i;
                    let params = json!({"name": "game_speed", "value": SPEEDS[i].1});
                    self.call(CHEAT, params, Purpose::Inspect);
                }
            }
        }
    }

    /// The game's answer to one of Inspect's calls.
    pub(super) fn inspect_answer(&mut self, app: &mut App, method: &str, result: Result<Value, agent_proto::RpcError>) {
        match (method, result) {
            (PICK, Ok(answer)) => {
                if app.pairing.inspect.pending.is_empty() { return; }
                let (at, shift) = app.pairing.inspect.pending.remove(0);
                app.land_pick(&answer, at, shift);
            }
            (PICK, Err(why)) => {
                let state = &mut app.pairing.inspect;
                if !state.pending.is_empty() {
                    state.pending.remove(0);
                }
                state.note = Some(format!("{PICK}: {}", why.message));
            }
            (_, Ok(_)) => app.pairing.inspect.note = None,
            (m, Err(why)) => app.pairing.inspect.note = Some(format!("{m}: {}", why.message)),
        }
    }
}
