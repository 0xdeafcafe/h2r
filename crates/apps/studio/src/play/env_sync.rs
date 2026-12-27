//! The Light/Sky panel's sky choice and clouds on the running game
//! (docs/apps/studio/frame.md, "One World"; docs/apps/studio/light-lens.md,
//! "On the game"): the 3D sky (`env.sky {choice: "3d"}`, its bodies) and the
//! cloud layer the panel edits reach the game as one `render.environment`.
//!
//! The game takes a sky and a layer as a map load puts them in force; it
//! has no tag of Studio's unsaved edits and, for a map with no `clds` tag,
//! no layer for a `clouds.<field>` param to sit over, so the whole layer
//! goes, not only the fields that moved. A layer the map does not hold (a
//! disc map's, which only the `content/sky` item gives) goes at once, with
//! no edit ([`cloud_for`]). Only what differs from a game's own start is
//! sent: a new game is sent nothing while the sky is the original and its
//! map holds the layer unedited ([`Sync::step`]); else it is sent the full
//! state once, and each change after it. [`Sync::step`] is the whole
//! policy over a [`Link`], so tests drive it with the invented game
//! (`play::testing::StageGame`); `Play::env_pump` runs it once a frame.

use agent_proto::hot::method;
use serde_json::{Map, Value, json};
use sky_clouds::SkyClouds;
use sky_light::environment::SkyChoice;
use sky_light::sky3d::{self, Body};

use super::Play;
use super::link::Purpose;
use super::stage::Link;
use crate::App;

/// What the panel holds of the cloud layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cloud {
    /// The map holds the layer and there is no edit, or there is no layer:
    /// the game's own stands.
    Untouched,
    /// The layer in force in Studio (the map's tag or the draft over it).
    Layer(SkyClouds),
    /// Remove was chosen: no layer.
    Removed,
}

/// What the game is to be told of its clouds, for the `layer` Studio draws.
/// `in_the_map`: the open map holds the tag, so the game's copy of it does.
/// `edited`: a draft is held over it. `sent`: the game has had a layer (or a
/// removal) from Studio, which the next one must overwrite.
pub fn cloud_for(removed: bool, in_the_map: bool, edited: bool, sent: bool, layer: Option<SkyClouds>) -> Cloud {
    match layer {
        _ if removed => Cloud::Removed,
        Some(layer) if !in_the_map || edited || sent => Cloud::Layer(layer),
        None if sent => Cloud::Removed,
        _ => Cloud::Untouched,
    }
}

/// The `clouds` object of `render.environment`: every field of the layer.
pub fn layer_fields(layer: &SkyClouds) -> Value {
    let fields: Map<String, Value> = sky_clouds::FIELDS
        .iter()
        .filter_map(|(name, _)| Some(((*name).to_owned(), json!(layer.field(name)?))))
        .collect();
    Value::Object(fields)
}

/// The `render.environment` params for the panel's state.
pub fn params(sky: SkyChoice, bodies: &[Body], cloud: Cloud) -> Value {
    let mut p = json!({"sky": sky.name(), "bodies": sky3d::json(bodies)});
    match cloud {
        Cloud::Untouched => {}
        Cloud::Layer(l) => p["clouds"] = layer_fields(&l),
        Cloud::Removed => p["clouds"] = Value::Null,
    }
    p
}

/// The `render.environment` params for a sky that is a preset's pick and
/// its edits: the game resolves the pick on its own level's sky with the
/// one resolution a reload uses (the bodies are not sent).
pub fn params_for_pick(sky: SkyChoice, preset: Option<&str>, edits: &[sky_light::selection::BodyEdit], cloud: Cloud) -> Value {
    let mut p = params(sky, &[], cloud);
    p.as_object_mut().map(|o| o.remove("bodies"));
    if let Some(name) = preset {
        p["preset"] = json!(name);
    }
    p["edits"] = sky_light::selection::edits_json(edits);
    p
}

/// What a game starts with: the original sky, no bodies, its own layer.
fn start() -> Value {
    params(SkyChoice::Original, &[], Cloud::Untouched)
}

/// What the game has been told of the environment.
#[derive(Debug, Default)]
pub struct Sync {
    /// The last params sent and the pairing they went to.
    sent: Option<(u64, Value)>,
    /// The Clouds row last sent and the pairing it went to.
    row: Option<(u64, bool)>,
}

/// The game's `settings.set`.
const SETTINGS_SET: &str = "settings.set";

/// The `settings.set` params that put the game's Clouds row
/// (`graphics.clouds`) on or off. The player's own setting may hold it Off,
/// where a layer sent shows nothing.
pub fn clouds_row_params(on: bool) -> Value {
    json!({"key": "graphics.clouds", "value": if on { "on" } else { "off" }})
}

/// The keys of the sky's own state, which the game takes together.
const SKY: [&str; 4] = ["sky", "bodies", "preset", "edits"];

/// The call that takes a game told `before` to `want`: all of it, but for a
/// sky that has not changed. A sky named in a call replaces the game's own (a
/// preset's air and far things with it), so a layer sent alone names none.
fn call_of(before: &Value, want: &Value) -> Value {
    let mut call = want.clone();
    if SKY.iter().all(|key| before.get(key) == want.get(key))
        && let Some(fields) = call.as_object_mut()
    {
        fields.retain(|key, _| !SKY.contains(&key.as_str()));
    }
    call
}

impl Sync {
    /// Whether the game has been sent a cloud layer (or its removal), which
    /// a later edit put back must overwrite.
    pub fn clouds_sent(&self) -> bool {
        self.sent.as_ref().is_some_and(|(_, v)| v.get("clouds").is_some())
    }

    /// The own game was not there this frame: the next one is told again.
    pub fn forget(&mut self) {
        self.sent = None;
        self.row = None;
    }

    /// Once a frame, with the pairing the game is on: puts the game's Clouds
    /// row at `on` when it is not what this game was last told; a new game is
    /// told the first time a layer is wanted. `true` when it sent.
    pub fn step_clouds_row(&mut self, game: &mut dyn Link, pairing: u64, on: bool) -> Result<bool, String> {
        let before = match self.row {
            Some((p, v)) if p == pairing => v,
            _ => false,
        };
        if on == before {
            self.row = Some((pairing, on));
            return Ok(false);
        }
        game.call(SETTINGS_SET, clouds_row_params(on))?;
        self.row = Some((pairing, on));
        Ok(true)
    }


    /// Once a frame, with the pairing the game is on and the panel's state:
    /// sends `render.environment` when it differs from what the game was
    /// last sent (a new game: from its own start). `true` when it sent.
    pub fn step(&mut self, game: &mut dyn Link, pairing: u64, want: Value) -> Result<bool, String> {
        let before = match &self.sent {
            Some((p, v)) if *p == pairing => v.clone(),
            _ => start(),
        };
        if want == before {
            self.sent = Some((pairing, want));
            return Ok(false);
        }
        game.call(method::RENDER_ENVIRONMENT, call_of(&before, &want))?;
        self.sent = Some((pairing, want));
        Ok(true)
    }
}

/// The real game's link: the call goes to the link's thread and its answer
/// is not held up for.
struct Queued<'a>(&'a Play);

impl Link for Queued<'_> {
    fn call(&mut self, name: &str, params: Value) -> Result<Value, String> {
        self.0.call(name, params, Purpose::Control("environment"));
        Ok(Value::Null)
    }
}

impl Play {
    /// Once a frame: the panel's sky and clouds, over the own game's link.
    /// With no game Studio started that offers `render.environment` (a
    /// connected game is read-only) nothing is sent, and the next one is told
    /// the state again.
    pub(super) fn env_pump(&mut self, app: &mut App) {
        let own = self.child_endpoint.is_some() && self.endpoint() == self.child_endpoint.as_ref();
        if !(own && self.is_paired() && self.has_method(method::RENDER_ENVIRONMENT)) || self.game_load().is_some() {
            app.pairing.env.forget();
            return;
        }
        // What the pane names is what is sent, whether or not the World's
        // picture has drawn since the map opened.
        crate::app::clouds::sync(app);
        // Studio paints the clouds of a sky of the level's own, and the game
        // gives them their depth all the same.
        let layer = sky_clouds::get().or_else(|| crate::app::clouds::of_the_level(app));
        let in_the_map = crate::app::clouds::in_the_map(app);
        let sent = app.pairing.env.clouds_sent();
        let e = &app.pairing.environment;
        let cloud = cloud_for(e.cloud_removed, in_the_map, !e.draft.clouds.is_empty(), sent, layer);
        // A sky that is a selection (a pick, or the map's own preset, and its
        // edits) is sent as that selection; a sky of bodies of its own as them.
        let mut want = if e.draft.resolved && e.draft.sky == SkyChoice::Threed {
            params_for_pick(e.draft.sky, e.draft.preset.as_deref(), &e.draft.edits, cloud)
        } else {
            params(e.draft.sky, &e.draft.bodies, cloud)
        };
        // Include an explicit default once after resetting an override.
        let held = app.pairing.env.sent.as_ref().is_some_and(|(id, p)| *id == self.pairing_id && p.get("exposure").is_some());
        if held || e.draft.exposure != Default::default() || e.saved.as_ref().is_some_and(|s| s.exposure != Default::default()) {
            want["exposure"] = e.draft.exposure.json();
        }
        let clouds_on = !e.cloud_removed && layer.is_some();
        let pairing = self.pairing_id;
        if let Err(why) = app.pairing.env.step_clouds_row(&mut Queued(self), pairing, clouds_on) {
            app.error(why);
        }
        if let Err(why) = app.pairing.env.step(&mut Queued(self), pairing, want) {
            app.error(why);
        }
    }
}

#[cfg(test)]
mod tests;
