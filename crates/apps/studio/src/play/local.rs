//! The Environment tool's values, held by Studio itself
//! (docs/apps/studio/light-lens.md, "Where the values live").
//!
//! The renderer's tunable values are process-global state the passes read
//! at their next frame: `sun_live`, `day_cycle`, `atmosphere`, `sky_clouds`,
//! the live bounce, the volumes and the lightmap knobs. They are declared
//! as parameters on the hot-render hub (`native_render::hot_params`, the
//! same declarations the game's `render.param` lists) and Studio writes them
//! there, in its own process, with no game paired. The rows here are shaped
//! as a `render.param` list so the dials (`play::look::dials`) read them as
//! they always did.
//!
//! A value the renderer leaves to the map (a NaN default: the sky-light
//! item's, the world's moon) shows the value in force, so every dial has a
//! number to draw.
use std::sync::Once;

use serde_json::{Value, json};

/// The hub with every renderer parameter declared (once per process).
pub fn hub() -> &'static hot_render::Hub {
    static DECLARED: Once = Once::new();
    let hub = hot_render::global();
    DECLARED.call_once(|| native_render::hot_params::declare(hub));
    hub
}

/// The value in force of a parameter whose own value is "the map's".
fn in_force(name: &str) -> Option<f32> {
    use native_render::{atmosphere, day_cycle};
    let look = atmosphere::in_force();
    Some(match name {
        "sky.authored" => look.authored,
        "sky.cloud" => look.cloud,
        "sky.repaint" => look.repaint,
        "atmo.rayleigh" => look.rayleigh,
        "atmo.mie" => look.mie,
        "atmo.albedo" => look.albedo,
        "atmo.scale" => look.scale,
        "fog.aerial" => look.aerial,
        "moon.strength" => day_cycle::night().strength_on(&day_cycle::world()),
        _ => return None,
    })
}

/// One parameter as a `render.param` row: its name, the value in force
/// (null when none), its default, what it does and whether it was set.
fn row_of(p: &hot_render::ParamInfo) -> Value {
    let finite = |v: f32| v.is_finite().then(|| json!(v));
    let value = finite(p.value).or_else(|| in_force(&p.name).and_then(finite));
    json!({
        "name": p.name, "value": value, "default": finite(p.default), "about": p.about, "set": p.set,
    })
}

/// Every parameter, as `render.param` lists them (sorted by name).
pub fn rows() -> Vec<Value> {
    hub().params().iter().map(row_of).collect()
}

/// Sets a parameter (`None`: its default) and answers its row.
pub fn set(name: &str, value: Option<f64>) -> Result<Value, String> {
    hub().set_param(name, value.map(|v| v as f32)).map(|p| row_of(&p))
}

/// The map's sky light and where it came from, as the Save to map reads
/// them (`level_light::sky_light_package::state`): the layer's `map`,
/// `source`, `path` and `package` are the item's.
pub fn layer() -> Value {
    let sky = level_light::sky_light_package::state();
    json!({
        "map": sky["map"], "source": sky["source"], "path": sky["path"], "package": sky["package"],
        "sky_light": sky,
    })
}
