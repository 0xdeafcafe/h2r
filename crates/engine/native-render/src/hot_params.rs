//! The renderer's tunable parameters on the hot-render hub
//! (docs/platform/hot-render/hot-iteration.md): the live sun and the day's
//! night dials, the lightmap knobs, the atmosphere and the cloud fields. Each is declared with a setter that
//! writes the renderer's process-global state (`sun_live`, `day_cycle`,
//! `options`, `atmosphere`, `sky_clouds`), which
//! the passes read at their next frame.
//!
//! The game declares them for `render.param` (`game_core::hot_glue`);
//! Studio declares them in its own process and writes them directly
//! (`studio::play::engine::Engine::set_param`), so the Environment tool
//! needs no game.
use hot_render::Hub;
use std::sync::atomic::{AtomicU8, Ordering};

const DEFAULT_PROBE_INTERVAL: u8 = 1;
static PROBE_INTERVAL: AtomicU8 = AtomicU8::new(DEFAULT_PROBE_INTERVAL);

/// Frames between face updates requested by structure materials alone.
/// Zero leaves these materials on their imported reflections.
pub(crate) fn probe_interval() -> u8 {
    PROBE_INTERVAL.load(Ordering::Relaxed)
}

fn interval(value: f32) -> u8 {
    if value.is_finite() { value.round().clamp(0.0, 8.0) as u8 } else { DEFAULT_PROBE_INTERVAL }
}

/// Declares every parameter of this module on `hub`. A second call
/// replaces each declaration with the same one.
pub fn declare(hub: &Hub) {
    crate::native_reload::declare(hub);
    declare_sun_params(hub);
    declare_lightmap_params(hub);
    declare_atmosphere_params(hub);
    declare_cloud_params(hub);
    crate::own_light::declare(hub);
}

/// The `sun.*` params (docs/apps/studio/inspect.md, "Values"): the live sun's
/// yaw and pitch in degrees (NaN, the default: the tag's) and its strength
/// multiplier, each written to `crate::sun_live`, which the sun's
/// frame reads.
pub fn declare_sun_params(hub: &Hub) {
    use crate::sun_live;
    hub.declare_param_with("sun.yaw", f32::NAN, "the sun's yaw in degrees (NaN: the tag's)", |v| {
        sun_live::set_yaw(v.is_finite().then(|| v.to_radians()));
    });
    hub.declare_param_with("sun.pitch", f32::NAN, "the sun's pitch in degrees (NaN: the tag's)", |v| {
        sun_live::set_pitch(v.is_finite().then(|| v.to_radians()));
    });
    hub.declare_param_with("sun.scale", 1.0, "the sun's strength multiplier (1: the tag's)", sun_live::set_scale);
    // The day cycle (docs/engine/native-render/lighting/dynamic-live-gi.md,
    // "Day and night"): a time of day on the map's world, the moon and the
    // night's floor.
    hub.declare_param_with("sun.time", f32::NAN, "the time of day in clock hours, noon 12 (NaN: the tag's sun)", sun_live::set_time);
    hub.declare_param_with("sun.time.speed", 0.0, "clock hours a game second (0: the time stands)", sun_live::set_speed);
    hub.declare_param_with("sun.time.real", 0.0, "1: the clock runs at the world's own day length", |v| sun_live::set_real(v > 0.5));
    use crate::day_cycle;
    hub.declare_param_with("sun.horizon", 0.0, "the skyline the sun sets behind, degrees over the level horizon all round (0 the sea's)", |v| {
        day_cycle::set_skyline(day_cycle::Skyline::level(if v.is_finite() { v } else { 0.0 }));
    });
    // The night's dials, one table (`sky_light::night::DIALS`): the moon,
    // the night floor, the hemisphere colours, the fog and the
    // dusk and dawn blends, each with its preset as the default.
    for d in sky_light::night::DIALS {
        let name = d.name;
        hub.declare_param_with(name, d.default, d.doc, move |v| {
            day_cycle::set_night(|n| {
                n.set_dial(name, v);
            });
        });
    }
}

/// The `lightmap.scale` param (docs/apps/studio/inspect.md, "Values"): a
/// multiplier on the structure's retail lightmap page, written to
/// `crate::options`, which the translated passes' frame block
/// (`program::frame_pixel`) and the Halo 1 placeholder's (`h1::world::frame_bytes`)
/// carry.
pub fn declare_lightmap_params(hub: &Hub) {
    hub.declare_param_with(
        "reflections.probe_interval",
        DEFAULT_PROBE_INTERVAL as f32,
        "frames between live world material probe faces (1 to 8, 0 for authored reflections)",
        |value| PROBE_INTERVAL.store(interval(value), Ordering::Relaxed),
    );
    hub.declare_param_with(
        "lightmap.scale",
        1.0,
        "the lightmap page's multiplier (1: retail's page)",
        crate::options::set_lightmap_scale,
    );
    // The knobs the Lighting row sets, forced over it
    // (docs/engine/native-render/post/graphics-options.md, "Internal
    // knobs"): an A/B of one knob under one lighting on a running game.
    hub.declare_param_with(
        "lightmap.source",
        0.0,
        "the lightmap set (0 the Lighting row's, 1 retail, 2 rebaked)",
        crate::options::set_lightmap_source,
    );
    hub.declare_param_with(
        "shadows.source",
        0.0,
        "the shadows (0 the Lighting row's, 1 retail, 2 high, 3 ultra, 4 off)",
        crate::options::set_shadows_source,
    );
    hub.declare_param_with(
        "lightmap.view",
        0.0,
        "the bundle arm's term (0 light, 1 ambient+vectors, 2 sun, 3 shade, 4 baked V, 5 ambient)",
        crate::options::set_lightmap_view,
    );
    // The glowing objects' lights under Dynamic
    // (docs/engine/native-render/lighting/glow-lights.md):
    // on or off for an A/B, and a multiplier on their colour.
    hub.declare_param_with(
        "glow.lights",
        1.0,
        "the glowing objects' lights under Dynamic (1 on, 0 off)",
        crate::glow_lights::set_enabled,
    );
    // The plasma bolts' and shield flashes' lights under Dynamic
    // (docs/engine/native-render/lighting/emitted-lights.md), and the
    // flashlight drawn as a spot there
    // (docs/engine/native-render/lighting/flashlight-spot.md): on or off
    // for an A/B.
    hub.declare_param_with(
        "emitted.lights",
        1.0,
        "plasma bolts' and shield flashes' lights under Dynamic (1 on, 0 off)",
        crate::glow_lights::set_emitted_enabled,
    );
    // Gunfire and explosion lights (dynamic-lighting.md, "Gunfire and
    // explosions"): retail ranks three lights a view and fades the rest out.
    hub.declare_param_with(
        "lights.budget",
        crate::glow_lights::DEFAULT_BUDGET as f32,
        "the game's lights a Dynamic view ranks at full weight (3: retail's; muzzle flashes and blasts fade out past it)",
        crate::glow_lights::set_budget,
    );
    hub.declare_param_with(
        "flashlight.spot",
        1.0,
        "the flashlight as a gelled spot under Dynamic (1 on, 0 off: retail's program)",
        crate::glow_lights::set_spot_enabled,
    );
    hub.declare_param_with(
        "flashlight.focus",
        crate::glow_lights::DEFAULT_FOCUS,
        "Dynamic flashlight focus (1 original width, 2 tightest)",
        crate::glow_lights::set_spot_focus,
    );
    // Vehicle headlights as soft beams under Dynamic
    // (docs/engine/native-render/lighting/headlights.md): on or off for an
    // A/B, their reach and their strength.
    hub.declare_param_with(
        "headlights.beam",
        1.0,
        "vehicle headlights as soft beams under Dynamic (1 on, 0 off: retail's program)",
        crate::glow_lights::set_headlights_enabled,
    );
    hub.declare_param_with(
        "headlights.range",
        crate::headlights::DEFAULT_RANGE,
        "Dynamic headlight reach, times the tag's (1 to 4)",
        crate::glow_lights::set_headlights_range,
    );
    hub.declare_param_with(
        "headlights.scale",
        crate::headlights::DEFAULT_SCALE,
        "Dynamic headlight strength, times the tag's colour (0 to 16)",
        crate::glow_lights::set_headlights_scale,
    );
    hub.declare_param_with(
        "glow.lights.scale",
        2.0,
        "a multiplier on the glow lights' colour (1: the glow's own; 2 by default, brighter than the glow)",
        crate::glow_lights::set_scale,
    );
    // Dynamic with no bake (dynamic-live-gi.md, "No bake"): the live sun
    // and the sky term where the BSP has no bundle of ours yet.
    hub.declare_param_with(
        "nobake.sun",
        crate::nobake::SUN_STRENGTH,
        "Dynamic with no bake: the live sun's strength (page units) before the bundle arrives",
        crate::nobake::set_sun,
    );
    hub.declare_param_with(
        "nobake.sky",
        crate::nobake::SKY_GAIN,
        "Dynamic with no bake: the sky term's gain before the bundle arrives",
        crate::nobake::set_sky,
    );
    // Dynamic's look dials (dynamic-cluster-light.md, "Dials") and the
    // exposure lock for measures against Retail.
    hub.declare_param_with("dynamic.detail", crate::cluster_light::dials::DETAIL, "Dynamic: maximum share of the map's lightmap and bump shading at authored daylight", crate::cluster_light::dials::set_detail);
    hub.declare_param_with("dynamic.ambient", crate::cluster_light::dials::AMBIENT, "Dynamic: a scale on the sky's hemisphere and bounce in every cluster (1: as built)", crate::cluster_light::dials::set_ambient);
    hub.declare_param_with("dynamic.sun", crate::cluster_light::dials::SUN, "Dynamic: a scale on the clusters' sun (1: as built)", crate::cluster_light::dials::set_sun);
    hub.declare_param_with("dynamic.sun_saturation", crate::cluster_light::dials::SUN_SATURATION, "Dynamic: how much of the sky light's hue the sun keeps (1 all, 0 white)", crate::cluster_light::dials::set_sun_saturation);
    // The probe volume (dynamic-cluster-light.md, "Probe volume"): the
    // environment's bounce through openings plus the glow and lights, in
    // place of a cluster's one hemisphere colour.
    hub.declare_param_with("dynamic.gi", crate::cluster_light::dials::GI, "Dynamic: 1 lights interiors from the probe volume, 0 from each cluster's hemisphere and bounce", crate::cluster_light::dials::set_gi);
    hub.declare_param_with("dynamic.gi.bounce", crate::cluster_light::dials::GI_BOUNCE, "Dynamic: a scale on the sun's bounce in the probe volume (1: as traced)", crate::cluster_light::dials::set_gi_bounce);
    hub.declare_param_with("dynamic.gi.fill", crate::cluster_light::dials::GI_FILL, "Dynamic: the share of a cluster's hemisphere and bounce kept where the probe volume sees no sky", crate::cluster_light::dials::set_gi_fill);
    hub.declare_param_with("exposure.lock", f32::NAN, "Dynamic: hold the exposure at these stops (NaN: adaptive)", crate::exposure::set_lock);
    // The 3D sky's night stars: the cut under which the stars bitmap's
    // texels go dark (lighting/day-night.md, "Stars").
    hub.declare_param_with(
        "sky.star_cut",
        crate::sky_compose::STAR_CUT,
        "3D sky at night: the stars bitmap's brightness under which a texel is cut to black (0 none, 0.9 most); a full star keeps its brightness",
        crate::sky_compose::set_star_cut,
    );
    // Isolating a lens flare's parts (`flare_debug`).
    hub.declare_param_with(
        "flare.skip",
        0.0,
        "Lens flares: a bit mask of reflection indices left out (bit 0 is reflection 0; 0 none)",
        crate::flare_debug::set_skip,
    );
    hub.declare_param_with("flare.glow", 1.0, "Lens flares: the late glow (1 on, 0 off)", crate::flare_debug::set_glow);
    hub.declare_param_with(
        "flare.depth",
        1.0,
        "Lens flares: the reflections' depth test (1 as the lens asks, 0 none)",
        crate::flare_debug::set_depth,
    );
    hub.declare_param_with("flare.sky", 1.0, "Lens flares: the sky's flares (1 on, 0 off)", crate::flare_debug::set_sky);
    // The live sun on blended particles and their smoke's shadow
    // (docs/engine/native-render/objects/native-particles.md, "Sun and
    // smoke shadows").
    hub.declare_param_with(
        "particle.sun",
        crate::particle_light::SUN_DEFAULT,
        "Dynamic: the sun's share of a blended particle's light, through the cascades (0: retail's colour)",
        crate::particle_light::set_sun,
    );
    hub.declare_param_with(
        "particle.shadow",
        crate::particle_light::SHADOW_DEFAULT,
        "Dynamic: the gain on blended particles' opacity in the soft shadow they cast on the ground (0: none)",
        crate::particle_light::set_shadow,
    );
}

/// The atmosphere's params under Lighting Dynamic
/// (docs/engine/native-render/lighting/dynamic-live-gi.md, "Dials"):
/// `sky.authored`, `sky.cloud`, `sky.repaint`, `atmo.rayleigh`, `atmo.mie`,
/// `atmo.albedo`, `atmo.scale` and `fog.aerial`, one per field of the map's
/// `sky-light` item (`crate::atmosphere::FIELDS`), NaN (the
/// default) for the item's value. A set value holds across map loads
/// until reset; Studio's Environment tool lists them and its Save writes them
/// into the map's item.
pub fn declare_atmosphere_params(hub: &Hub) {
    for &(param, _, about) in crate::atmosphere::FIELDS {
        let about = format!("{about} (NaN: the map's sky-light item)");
        hub.declare_param_with(param, f32::NAN, &about, move |v| {
            if let Err(why) = crate::atmosphere::set_override(param, v.is_finite().then_some(v)) {
                logging::warn!(target: "atmosphere", "{param} not set: {why}");
            }
        });
    }
}

/// The `clouds.*` params (docs/engine/native-render/post/clouds.md,
/// "Tuning live"): one per field of the map's cloud layer
/// (`sky_clouds::FIELDS`), NaN (the default) for the loaded
/// item's value. A set value goes over the loaded layer at the next frame
/// and holds across map loads until reset; one the layer cannot run on is
/// logged and left out (`render.clouds` lists the overrides in force).
pub fn declare_cloud_params(hub: &Hub) {
    for &(field, about) in sky_clouds::FIELDS {
        let about = format!("{about} (NaN: the map's item)");
        hub.declare_param_with(&format!("clouds.{field}"), f32::NAN, &about, move |v| {
            if let Err(why) = sky_clouds::set_override(field, v.is_finite().then_some(v)) {
                logging::warn!(target: "clouds", "clouds.{field} not set: {why}");
            }
        });
    }
    // The painted cloud layers the map's item lists (clouds.md, "The
    // painted clouds"): on, they fade out over the item's blend band as
    // the volumetric layer fades in; off, both draw whole, for an A/B.
    hub.declare_toggle_with(
        "clouds.crossfade",
        true,
        "the sky's painted cloud layers below the blend band, the volumetric clouds above (off: both draw whole)",
        sky_clouds::set_crossfade,
    );
}

