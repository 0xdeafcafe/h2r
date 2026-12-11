//! The View menu's Shading on the running game (docs/apps/studio/frame.md,
//! "One World", "Lighting looks"): Game, Flat, Lightmap only, Texel density and Collision
//! reach the game's picture as they reach the Draft, each time the choice
//! changes and again to each game Studio pairs.
//!
//! | Shading | The game is told |
//! |---|---|
//! | Game | `render.mode {name: "lit"}` |
//! | Flat | `render.mode {name: "flat"}` |
//! | Lightmap only | `render.mode {name: "lightmap"}` |
//! | Texel density | `render.mode {name: "lightmap_density"}` |
//! | Collision | `render.mode {name: "lit"}`, every structure layer off (`render.toggle structure.layer<N>`) and the Collision geometry overlay on (`debug.view`) |
//!
//! The game has no mode that draws the collision BSP's surfaces; it draws the
//! BSP's edges as `debug.view` world lines. Collision is those lines with the
//! render BSP's layers hidden, so the world is the collision BSP and the
//! objects. [`Sync::step`] is the whole policy over a [`Link`], so tests
//! drive it with the invented game (`play::testing::StageGame`);
//! `Play::shading_pump` runs it once a frame over the real link.

use agent_proto::debug::View;
use agent_proto::hot::method;
use scenario_edit::native_view::Lighting as Shading;
use serde_json::{Value, json};

use super::Play;
use super::link::Purpose;
use super::overlays;
use super::stage::Link;
use crate::App;

/// The structure layers the game draws (`structure.layer<N>` toggles,
/// docs/extensions/agent/agent-api-edit.md, "Structure toggles"); Collision
/// hides each.
pub const STRUCTURE_LAYERS: [u8; 7] = [1, 3, 5, 7, 8, 15, 20];

/// The `render.mode` name a shading draws the game's frame in.
pub fn mode_name(shading: Shading) -> &'static str {
    match shading {
        Shading::Game | Shading::Collision => "lit",
        Shading::Flat => "flat",
        Shading::LightmapOnly => "lightmap",
        Shading::LightmapDensity => "lightmap_density",
    }
}

/// Why the paired game keeps its own picture for `shading` though it is
/// told the mode (`render.mode` then reads it): the game's world is
/// uploaded without the fixed pass's base maps and lightmap pages
/// (`native_world_glue.rs`, `GpuWorld::with_programs`), and the debug views
/// of those three draw from them (`GpuWorld::has_debug_maps`). `None` for
/// a look the game draws.
pub fn not_drawn_by_game(shading: Shading) -> Option<&'static str> {
    match shading {
        Shading::Flat | Shading::LightmapOnly | Shading::LightmapDensity => {
            Some("The game does not draw this look yet: its picture stays as it is")
        }
        Shading::Game | Shading::Collision => None,
    }
}

/// The `render.toggle` params that hide or show structure layer `layer`.
fn layer(layer: u8, on: bool) -> Value {
    json!({"name": format!("structure.layer{layer}"), "on": on})
}

/// What the game has been told of the shading.
#[derive(Debug, Default)]
pub struct Sync {
    /// The shading last sent and the pairing it went to.
    sent: Option<(Shading, u64)>,
    /// Collision turned the geometry overlay on, so leaving turns it off.
    forced_lines: bool,
}

impl Sync {
    /// The shading the game draws in, as far as this has sent it.
    pub fn sent(&self) -> Option<Shading> {
        self.sent.map(|(s, _)| s)
    }

    /// Whether `pairing` is a game this has sent nothing to yet.
    pub fn is_new(&self, pairing: u64) -> bool {
        self.sent.is_none_or(|(_, p)| p != pairing)
    }

    /// The own game was not there this frame: the next one is told again.
    pub fn forget(&mut self) {
        self.sent = None;
    }

    /// Once a frame, with the pairing the game is on and the shading the
    /// View menu holds. A new game that is to draw the Game shading is sent
    /// nothing (it starts lit, its structure drawn); any other is sent what
    /// the shading needs, and the same game one change when the choice
    /// moves. `own` is a game Studio started: only it takes the Collision
    /// composition (its toggles and overlay). Returns the `render.mode` name
    /// the game now draws, when this sent one.
    pub fn step(
        &mut self,
        game: &mut dyn Link,
        pairing: u64,
        want: Shading,
        own: bool,
        overlays: &mut overlays::Sync,
    ) -> Result<Option<&'static str>, String> {
        // A new game starts at Game, its structure drawn.
        let fresh = self.sent.is_none_or(|(_, p)| p != pairing);
        let was = if fresh { Shading::Game } else { self.sent().unwrap_or(Shading::Game) };
        if fresh && want != Shading::Collision && std::mem::take(&mut self.forced_lines) {
            // The overlay the last game's Collision turned on is not on in this one.
            overlays.set(View::CollisionGeometry, false);
        }
        if was == want {
            self.sent = Some((want, pairing));
            return Ok(None);
        }
        let mut mode = None;
        if mode_name(was) != mode_name(want) {
            game.call(method::RENDER_MODE, json!({"name": mode_name(want)}))?;
            mode = Some(mode_name(want));
        }
        if own && (was == Shading::Collision) != (want == Shading::Collision) {
            let hide = want == Shading::Collision;
            for n in STRUCTURE_LAYERS {
                game.call(method::RENDER_TOGGLE, layer(n, !hide))?;
            }
            if hide {
                if !overlays.is_on(View::CollisionGeometry) {
                    overlays.set(View::CollisionGeometry, true);
                    self.forced_lines = true;
                }
            } else if std::mem::take(&mut self.forced_lines) {
                overlays.set(View::CollisionGeometry, false);
            }
        }
        self.sent = Some((want, pairing));
        Ok(mode)
    }
}

/// The real game's link: the call goes to the link's thread and its answer
/// is not held up for. `render.mode`'s answer is read by the bench
/// (`Engine::mode`).
struct Queued<'a>(&'a Play);

impl Link for Queued<'_> {
    fn call(&mut self, name: &str, params: Value) -> Result<Value, String> {
        let purpose = if name == method::RENDER_MODE { Purpose::Engine } else { Purpose::Control("shading") };
        self.0.call(name, params, purpose);
        Ok(Value::Null)
    }
}

impl Play {
    /// Once a frame: the View menu's Shading, over the paired game's link.
    /// With no game that offers `render.mode` there is nothing to send, and
    /// the next one is told the shading again.
    pub(super) fn shading_pump(&mut self, app: &mut App) {
        if !self.is_paired() || !self.has_method(method::RENDER_MODE) {
            app.pairing.shading.forget();
            return;
        }
        let own = self.child_endpoint.is_some() && self.endpoint() == self.child_endpoint.as_ref();
        let want = app.lighting;
        let pairing = self.pairing_id;
        let p = &mut app.pairing;
        // A new game starts lit: no debug mode of the last one outlives it.
        if p.shading.is_new(pairing) {
            p.engine.mode = None;
        }
        match p.shading.step(&mut Queued(self), pairing, want, own, &mut p.overlays) {
            Ok(Some(mode)) => p.engine.mode = (mode != "lit").then(|| mode.to_owned()),
            Ok(None) => {}
            Err(why) => app.error(why),
        }
    }
}

#[cfg(test)]
mod tests;
