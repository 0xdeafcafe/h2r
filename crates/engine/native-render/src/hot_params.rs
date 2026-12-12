//! The renderer's tunable parameters on the hot-render hub
//! (docs/platform/hot-render/hot-iteration.md): the live sun and the day's
//! night dials, the lightmap knobs, Dynamic's live bounce and volumes, the
//! atmosphere and the cloud fields. Each is declared with a setter that
//! writes the renderer's process-global state (`sun_live`, `day_cycle`,
//! `options`, `live_bounce`, `volumes`, `atmosphere`, `sky_clouds`), which
//! the passes read at their next frame.
//!
//! The game declares them for `render.param` (`game_core::hot_glue`);
//! Studio declares them in its own process and writes them directly
//! (`studio::play::engine::Engine::set_param`), so the Environment tool
//! needs no game.
use hot_render::Hub;

/// Declares every parameter of this module on `hub`. A second call
/// replaces each declaration with the same one.
pub fn declare(hub: &Hub) {
    declare_sun_params(hub);
    declare_lightmap_params(hub);
    declare_atmosphere_params(hub);
    declare_cloud_params(hub);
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
    hub.declare_param_with("moon.on", 1.0, "the moon lights the night (1 on, 0 off)", |v| day_cycle::set_night(|n| n.moon = v > 0.5));
    hub.declare_param_with("moon.strength", f32::NAN, "the moon's strength over the sun's (NaN: the world's, 1/70 a planet's)", |v| {
        day_cycle::set_night(|n| n.strength = (v.is_finite() && v >= 0.0).then_some(v));
    });
    hub.declare_param_with("moon.colour", 1.0, "the moonlight's colour, 0 white to 1 blue-white (2 twice as blue)", |v| {
        day_cycle::set_night(|n| n.colour = day_cycle::Night::colour_of(v));
    });
    hub.declare_param_with("moon.offset", 0.0, "the moon's degrees past the sun's opposite", |v| {
        day_cycle::set_night(|n| n.offset = if v.is_finite() { v } else { 0.0 });
    });
    hub.declare_param_with("sun.horizon", 0.0, "the skyline the sun sets behind, degrees over the level horizon all round (0 the sea's)", |v| {
        day_cycle::set_skyline(day_cycle::Skyline::level(if v.is_finite() { v } else { 0.0 }));
    });
    hub.declare_param_with("ring.shine", 1.0, "the light the 3D sky's sunlit ring sends the level, over its own (0 off)", |v| {
        day_cycle::set_night(|n| n.ring = if v.is_finite() { v.max(0.0) } else { 1.0 });
    });
    hub.declare_param_with("night.floor", 0.03, "the night sky's least light over the authored sky's", |v| {
        day_cycle::set_night(|n| n.floor = if v.is_finite() { v.max(0.0) } else { 0.03 });
    });
}

/// The `lightmap.scale` param (docs/apps/studio/inspect.md, "Values"): a
/// multiplier on the structure's retail lightmap page, written to
/// `crate::options`, which the translated passes' frame block
/// (`program::frame_pixel`) and the Halo 1 placeholder's (`h1::world::frame_bytes`)
/// carry.
pub fn declare_lightmap_params(hub: &Hub) {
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
        "ao.source",
        0.0,
        "the ambient occlusion (0 the Lighting row's, 1 off, 2 contact)",
        crate::options::set_ao_source,
    );
    hub.declare_param_with(
        "lightmap.view",
        0.0,
        "the bundle arm's term (0 light, 1 ambient+vectors, 2 sun, 3 shade, 4 baked V, 5 ambient)",
        crate::options::set_lightmap_view,
    );
    // The live sun's bounce under Dynamic (docs/engine/native-render/lighting/live-bounce.md,
    // "The live sun's bounce"): on or off, and its bounce alone in the
    // bundle's `ambient`.
    hub.declare_param_with(
        "gi.bounce",
        1.0,
        "the live sun's bounce under Dynamic (1 on, 0 off: the baked bounce)",
        crate::live_bounce::set_enabled,
    );
    // The glowing objects' lights under Evolved and Dynamic
    // (docs/engine/native-render/lighting/glow-lights.md):
    // on or off for an A/B, and a multiplier on their colour.
    hub.declare_param_with(
        "glow.lights",
        1.0,
        "the glowing objects' lights under Evolved and Dynamic (1 on, 0 off)",
        crate::glow_lights::set_enabled,
    );
    // The plasma bolts' and shield flashes' lights under Evolved and Dynamic
    // (docs/engine/native-render/lighting/emitted-lights.md), and the
    // flashlight drawn as a spot there
    // (docs/engine/native-render/lighting/flashlight-spot.md): on or off
    // for an A/B.
    hub.declare_param_with(
        "emitted.lights",
        1.0,
        "plasma bolts' and shield flashes' lights under Evolved and Dynamic (1 on, 0 off)",
        crate::glow_lights::set_emitted_enabled,
    );
    hub.declare_param_with(
        "flashlight.spot",
        1.0,
        "the flashlight as a gelled spot under Evolved and Dynamic (1 on, 0 off: retail's program)",
        crate::glow_lights::set_spot_enabled,
    );
    hub.declare_param_with(
        "glow.lights.scale",
        2.0,
        "a multiplier on the glow lights' colour (1: the glow's own; 2 by default, brighter than the glow)",
        crate::glow_lights::set_scale,
    );
    hub.declare_param_with(
        "gi.bounce.view",
        0.0,
        "1: the live sun's bounce alone where the bundle's ambient is (0: drawn)",
        crate::live_bounce::set_view,
    );
    // Bright Dynamic, Lighting Dynamic's live light
    // (docs/engine/native-render/lighting/dynamic-live-gi.md, "Dials"):
    // every one a dial of the Studio Environment tool's Live bounce group.
    let dials: [(&str, f32, &str, fn(f32)); 12] = [
        ("gi.sky", 1.5, "Dynamic: the sky light's strength", crate::live_bounce::set_sky),
        ("gi.lamps", 3.0, "Dynamic: the placed lights' strength", crate::live_bounce::set_lamps),
        ("gi.glow", 2.5, "Dynamic: the glowing materials' strength", crate::live_bounce::set_glow),
        ("gi.fill", 1.0, "Dynamic: the fill's share (the light of emitters the disc lacks)", crate::live_bounce::set_fill),
        ("gi.floor", 0.03, "Dynamic: the least light, a dim sky colour (page units)", crate::live_bounce::set_floor),
        ("gi.bounces", 3.0, "Dynamic: bounce passes a burst runs after a change", crate::live_bounce::set_bounces),
        ("gi.bounce.gain", 1.0, "Dynamic: the bounce colour's scale", crate::live_bounce::set_gain),
        ("gi.exposure", 1.0, "Dynamic: the light's exposure", crate::live_bounce::set_exposure),
        ("gi.exposure.auto", 1.0, "Dynamic: auto exposure against the bake's meter (1 on, 0 off)", crate::live_bounce::set_auto),
        ("gi.shoulder", 0.8, "Dynamic: where the light starts to roll off towards 1.5 (0: none)", crate::live_bounce::set_shoulder),
        ("gi.water", 1.0, "Evolved and Dynamic: the light water reflects onto its surroundings, the sun's glint and the sky's mirror image (0: none)", crate::live_bounce::set_water),
        ("gi.attached", 1.0, "Dynamic: the attached lights' (flashlights') strength in the solve", crate::live_bounce::set_attached),
    ];
    for (name, default, about, set) in dials {
        hub.declare_param_with(name, default, about, set);
    }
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
    // Dynamic's volumetrics, the froxel grid (dynamic-live-gi.md, "Haze
    // and shafts"): the Studio Environment tool's Volumetrics group.
    let volumes: [(&str, f32, &str, fn(f32)); 10] = [
        ("vol.on", 1.0, "Dynamic: the froxel grid's haze and shafts (1 on, 0 off)", crate::volumes::set_on),
        ("vol.density", 1.0, "Dynamic: the haze's density, a scale of the base extinction", crate::volumes::set_density),
        ("vol.g", 0.7, "Dynamic: the sun's scattering anisotropy g (0 even, towards 1 forward)", crate::volumes::set_g),
        ("vol.sun", 1.0, "Dynamic: the sun's in-scatter strength", crate::volumes::set_sun),
        ("vol.lamps", 150.0, "Dynamic: the lamps' and flashlights' in-scatter over the light they give a wall", crate::volumes::set_lamps),
        ("vol.sky", 1.0, "Dynamic: the sky light's in-scatter strength", crate::volumes::set_sky),
        ("vol.history", 0.1, "Dynamic: the sun and sky visibility history's time constant, seconds (0: one frame)", crate::volumes::set_history),
        ("vol.height", 40.0, "Dynamic: the haze's height scale over the level's floor, world units (0: even)", crate::volumes::set_height),
        ("vol.planar", 1.0, "Dynamic: the level's planar fog in the air (0: none)", crate::volumes::set_planar),
        ("vol.vr", 0.0, "Dynamic: the froxel grid in VR (1 on, 0 off)", crate::volumes::set_vr),
    ];
    for (name, default, about, set) in volumes {
        hub.declare_param_with(name, default, about, set);
    }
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
    hub.declare_param_with(
        "gi.view",
        0.0,
        "Dynamic: one term alone (0 all, 1 sky, 2 bounce, 3 lamps, 4 fill, 5 exposure as grey)",
        crate::live_bounce::set_term,
    );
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

