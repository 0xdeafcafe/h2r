//! The Environment tool inspector's calls on the paired game
//! (docs/apps/studio/light-lens.md, "Per-light inspector"): `sim.lights` for
//! the list and `render.pick {lights: true}` for a light picked in the view.
//! Asks are left by the lens and `light.inspect` (`app::light_inspect`) and
//! go out once a frame, so no caller holds the link. The dial sets and term
//! views need no call of their own: they are `render.param` sets the Engine
//! pump sends (`Engine::set_param`).
use std::time::{Duration, Instant};

use agent_proto::method::SIM_LIGHTS;
use agent_proto_render::method::RENDER_PICK;
use serde_json::{Value, json};

use super::Play;
use super::link::Purpose;
use crate::app::App;
use crate::app::light_inspect::Ask;

/// How often the list is read again while the inspector is looked at.
const EVERY: Duration = Duration::from_secs(2);

impl Play {
    /// Once a frame: the inspector's asks go to the game, and the list is
    /// read again when the lens or the API read it and the last read is old.
    pub(super) fn light_tools_pump(&mut self, app: &mut App, now: Instant) {
        let t = &mut app.pairing.light_tools.inspect;
        if !self.is_paired() {
            t.forget();
            t.wanted = false;
            return;
        }
        // Armed, the Inspect tool's next click in the World is also a light
        // pick (its own pick still hops the chain).
        if t.armed
            && let Some(at) = app.pairing.inspect.asks.iter().find_map(|a| match a {
                super::inspect::Ask::Pick { at, .. } => Some(*at),
                _ => None,
            })
        {
            t.armed = false;
            t.pick(at, true);
        }
        let mut asks = std::mem::take(&mut t.asks);
        if std::mem::take(&mut t.wanted) && t.last_list.is_none_or(|at| now.duration_since(at) >= EVERY) {
            asks.push(Ask::List);
        }
        let mut listed = false;
        let mut later = false;
        for ask in asks {
            match ask {
                Ask::List if listed => {}
                // One read at a time: asked again once the one in flight answers.
                Ask::List if t.listing => later = true,
                Ask::List => {
                    if !self.has_method(SIM_LIGHTS) {
                        t.note = Some(format!("the game does not offer {SIM_LIGHTS}"));
                        continue;
                    }
                    listed = true;
                    t.listing = true;
                    t.last_list = Some(now);
                    self.call(SIM_LIGHTS, Value::Null, Purpose::LightTools);
                }
                Ask::Pick(at) => {
                    if !self.has_method(RENDER_PICK) {
                        t.note = Some(format!("the game does not offer {RENDER_PICK}"));
                        continue;
                    }
                    t.pending.push(at);
                    let params = json!({"x": at[0], "y": at[1], "unit": "fraction", "lights": true});
                    self.call(RENDER_PICK, params, Purpose::LightTools);
                }
            }
        }
        if later {
            t.asks.push(Ask::List);
        }
        frame_if_known(app);
    }

    /// The game's answer to one of the inspector's calls.
    pub(super) fn light_tools_answer(&mut self, app: &mut App, method: &str, result: Result<Value, agent_proto::RpcError>) {
        let t = &mut app.pairing.light_tools.inspect;
        match (method, result) {
            (SIM_LIGHTS, Ok(v)) => t.listed(&v),
            (SIM_LIGHTS, Err(why)) => {
                t.listing = false;
                t.note = Some(format!("{SIM_LIGHTS}: {}", why.message));
            }
            (RENDER_PICK, Ok(v)) => t.picked_answer(&v),
            (RENDER_PICK, Err(why)) => {
                if !t.pending.is_empty() {
                    t.pending.remove(0);
                }
                t.note = Some(format!("{RENDER_PICK}: {}", why.message));
            }
            (_, Err(why)) => t.note = Some(why.message),
            _ => {}
        }
        frame_if_known(app);
    }
}

/// Frames the chosen light in the World once it is known, when the choice
/// asked for it.
fn frame_if_known(app: &mut App) {
    let t = &app.pairing.light_tools.inspect;
    if !t.frame_when_known || !t.pending.is_empty() {
        return;
    }
    let Some(light) = t.shown() else { return };
    app.pairing.light_tools.inspect.frame_when_known = false;
    frame_light(app, &light);
}

/// Brings the World's camera round to `light`, keeping the way it looks.
pub fn frame_light(app: &mut App, light: &crate::app::light_inspect::LightInfo) {
    let (centre, radius) = light.frame_sphere();
    let to = crate::camera::frame_sphere(app.session.camera(), centre, radius);
    let camera = app.session.camera_mut();
    *camera = to;
    camera.exact = None;
}
