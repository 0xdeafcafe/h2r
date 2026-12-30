//! The light inspector's calls on the paired game
//! (docs/apps/studio/light-lens.md, "Per-light inspector"): `sim.lights` for
//! the list and `render.pick {lights: true}` for a light picked in the view.
//! Asks are left by `light.inspect` (`app::light_inspect`) and
//! go out once a frame, so no caller holds the link. The dial sets and term
//! views need no call of their own: they are `render.param` sets the Engine
//! pump sends (`Engine::set_param`). Cluster light's `render.cluster.*`
//! calls go out here too, one at a time (docs/apps/studio/cluster-light.md).
use std::time::{Duration, Instant};

use agent_proto::method::SIM_LIGHTS;
use agent_proto::hot::method::RENDER_TOGGLE;
use agent_proto_render::method::{RENDER_CLUSTER_INFO, RENDER_PICK, RENDER_SUN_COVERAGE};
use serde_json::{Value, json};

use super::Play;
use super::link::{Call, Purpose};
use crate::app::App;
use crate::app::environment::clusters;
use crate::app::light_inspect::Ask; use timeline::host_clock;

/// `render.toggle`'s params that put `name` back as the game starts with it.
fn back_on(name: &str) -> Value {
    json!({"name": name, "on": null})
}

/// How often the list is read again while the inspector is looked at.
const EVERY: Duration = Duration::from_secs(2);

impl Play {
    /// Once a frame: the inspector's asks go to the game, and the list is
    /// read again when the lens or the API read it and the last read is old.
    pub(super) fn light_tools_pump(&mut self, app: &mut App, now: Instant) {
        let shadows = &mut app.pairing.environment.shadows;
        if !self.is_paired() || self.game_load().is_some() || self.map().is_none() || self.map() != app.session.map_name() {
            shadows.off("Waiting for a game with this level");
        } else if app.pairing.engine.lighting_shown() != super::engine::Lighting::Dynamic {
            shadows.off("Select Evolve to inspect sun shadows");
        } else if shadows.wanted {
            if !self.has_method(RENDER_SUN_COVERAGE) {
                shadows.off("This game does not report shadow coverage");
            } else if let Some(map) = app.session.map_name()
                && shadows.request(host_clock::Instant::now(), self.pairing_id, map)
            {
                self.call(RENDER_SUN_COVERAGE, Value::Null, Purpose::LightTools);
            }
        }
        self.clusters_pump(app, now);
        self.lighting_pump(app, now);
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
                    let [x, y] = at;
                    let params = json!({"x": x, "y": y, "unit": "fraction", "lights": true});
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
        if method.starts_with("render.cluster.") {
            let result = result.map_err(|e| (e.code, e.message));
            app.pairing.environment.clusters.answer(self.pairing_id, result, Instant::now());
            return;
        }
        let t = &mut app.pairing.light_tools.inspect;
        if method == RENDER_SUN_COVERAGE {
            app.pairing.environment.shadows.answer(
                self.pairing_id, app.session.map_name().unwrap_or_default(),
                result.map_err(|e| e.message), host_clock::Instant::now(),
            );
            return;
        }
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

impl Play {
    /// The Lighting tool's solo and mute (docs/apps/studio/lighting-editor.md,
    /// "Solo and mute"): a waiting switch asks its pick, and what the game
    /// has not been told yet goes out as `render.toggle`. A game that is let
    /// go gets every light back with the last calls ([`Self::lights_back`]).
    fn lighting_pump(&mut self, app: &mut App, now: Instant) {
        let t = &mut app.lighting_tool;
        if !self.is_paired() {
            t.solo = None;
            t.muted.clear();
            t.waiting = None;
            return;
        }
        crate::app::lighting::tick(app, now);
        let off = app.lighting_tool.off();
        if off == self.lights_off {
            return;
        }
        if !self.has_method(RENDER_TOGGLE) {
            app.lighting_tool.said = Some(format!("The game does not offer {RENDER_TOGGLE}"));
            return;
        }
        let was = std::mem::replace(&mut self.lights_off, off.clone());
        for name in was.difference(&off) {
            self.call(RENDER_TOGGLE, back_on(name), Purpose::LightTools);
        }
        for name in off.difference(&was) {
            self.call(RENDER_TOGGLE, json!({"name": name, "on": false}), Purpose::LightTools);
        }
    }

    /// The last calls to a game that is let go with lights switched off: it
    /// plays on, and nothing else would turn them back on.
    pub(super) fn lights_back(&mut self) -> Vec<Call> {
        let off = std::mem::take(&mut self.lights_off);
        off.iter().map(|name| Call { method: RENDER_TOGGLE.into(), params: back_on(name), purpose: Purpose::LightTools }).collect()
    }

    /// Cluster light's one call this frame, if any
    /// (`app::environment::clusters`): writes to the game Studio started,
    /// reads while the section or `env.get` looks.
    fn clusters_pump(&mut self, app: &mut App, now: Instant) {
        let root = app.data_root();
        let open = app.session.map_name();
        let g = clusters::Game {
            paired: self.is_paired(),
            pair: self.pairing_id,
            map: self.map(),
            open,
            loading: self.game_load().is_some(),
            own: self.own_game(),
            offered: self.has_method(RENDER_CLUSTER_INFO),
            dynamic: app.pairing.engine.lighting_shown() == super::engine::Lighting::Dynamic,
            eye: app.session.camera().eye(),
        };
        if let Some((method, params)) = app.pairing.environment.clusters.next(&g, &root, now) {
            self.call(method, params, Purpose::LightTools);
        }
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
