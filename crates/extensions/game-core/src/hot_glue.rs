//! Hot iteration on the agent API (docs/platform/hot-render/hot-iteration.md):
//! `edit.*` (live tag edits through the runtime's memory) and `render.*`
//! (the host renderer's WGSL overrides, parameters and toggles, on
//! `hot_render::global()`, which the renderer reads once a frame).
//!
//! Overrides come from `$H2_RENDER_OVERRIDES`, else the cache directory's
//! `render-overrides`, watched for changes. Tag names come from the loaded
//! map's file, found through the VFS as telemetry finds it.
//!
//! Live raw edits (docs/apps/studio/realtime-edits.md) read the map files
//! through the VFS and write [`vfs::RawOverlay::global`]; [`RawGlue`]
//! aliases each cache slot file the guest reads raw data from to the map
//! it holds, and every applied raw act queues its native refresh on
//! `render_bridge::native_edits`.
//!
//! Live collision commits (`edit.collision.*`) get the game's BSP
//! activation ([`install_collision_activation`]) and make the bots'
//! walls stale ([`install`]).
//! Every applied tag write and revert sends a notice per changed tag
//! (`hot_tags::TagWrite`) to the host copies of tag bytes ([`tag_written`]):
//! the native renderer's queue (`native_edits::Edit::Tag`), the animation
//! clip store, the HUD kit, aim assist and the bots' data. Before them,
//! [`MetaGlue`] copies the written bytes into the raw overlay at their
//! metadata's file offset, so a live open of the map
//! (`native_map::open`) and the guest's own re-reads of the file read the
//! edited tag.
//!
//! Grown tag blocks go to the edit arena (`hot_tags::arena`, in the HLE
//! reservation, pages mapped through the runtime's memory as it grows).
//! [`install`] hands back its [`hot_tags::arena::Link`] so the boot can
//! give it to `world.placement.edit`'s queue, which grows placement blocks
//! into the same arena.

use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::sync::{Arc, Mutex};

use map::ResourceFile;

/// Finds a map's host file by its active slot's VFS device path.
pub type MapLocator = Box<dyn Fn(&runtime::Guest) -> Option<vfs::HostFile> + Send + Sync>;

/// Finds the loaded map's bytes as the VFS serves them
/// (`map_override::active_map_bytes`): a host region, or the bytes of a
/// rewrite or a store level's image, which have no host file. Tag names
/// are read from these.
pub type MapSourceLocator = Box<dyn Fn(&runtime::Guest) -> Option<vfs::FileSource> + Send + Sync>;

/// Adds the hot methods to `agent` and, with `watch`, loads and watches
/// the override directory. Without (the debug menu's local agent, no
/// `H2_AGENT`) the directory is only named: nothing loads until
/// `render.reload` (the menu's Reload row) asks. Returns the edit arena's
/// link for `world.placement.edit` (`agent::sim::calls::Queue::set_arena`).
/// `edit.*` names tags from `sources`.
pub fn install(
    agent: &agent::Agent,
    rt: &Arc<runtime::Runtime>,
    maps: Option<MapLocator>,
    sources: Option<MapSourceLocator>,
    vfs: Option<Arc<Mutex<vfs::Vfs>>>,
    watch: bool,
    replaying: bool,
) -> hot_tags::arena::Link {
    #[cfg(feature = "gpu")]
    install_overrides(agent, watch);
    #[cfg(not(feature = "gpu"))]
    let _ = watch;
    install_edits(agent, rt, maps, sources, vfs, replaying)
}

#[cfg(feature = "gpu")]
fn install_overrides(agent: &agent::Agent, watch: bool) {
    let hub = hot_render::global();
    declare_pass_toggles(hub);
    declare_structure_toggles(hub);
    declare_light_toggles(hub);
    declare_sun_params(hub);
    declare_lightmap_params(hub);
    declare_cloud_params(hub);
    declare_atmosphere_params(hub);
    #[cfg(not(target_arch = "wasm32"))]
    {
        use native_render::contact_ao::{OVERRIDE_FILE, install_reload};
        hub.declare_native_shader(OVERRIDE_FILE);
        install_reload(
            |seen| hot_render::global().native_candidate(OVERRIDE_FILE, seen),
            |request, result| hot_render::global().report_native(OVERRIDE_FILE, request, result),
        );
    }
    agent::hot::add_render_methods(agent, hub);
    add_pass_methods(agent);
    if !watch {
        hub.set_dir(Some(agent_proto::hot::default_override_dir()));
        return;
    }
    let r = agent::hot::watch_overrides(hub, agent_proto::hot::default_override_dir());
    logging::info!(
        target: "render_overrides", "{} ({} loaded{}; docs/platform/hot-render/hot-iteration.md)",
        r.dir.as_deref().unwrap_or("-"),
        r.loaded.len(),
        if r.problems.is_empty() {
            String::new()
        } else {
            format!(
                ", {} not taken: render.overrides says why",
                r.problems.len()
            )
        }
    );
}

/// One `render.toggle` per native pass an object goes through
/// (`pass.objects`, `pass.shadows`, ...: `native_render::passes`), each
/// on at start; its setter switches the pass the frame graph and the
/// object setup read.
#[cfg(feature = "gpu")]
fn declare_pass_toggles(hub: &hot_render::Hub) {
    use native_render::passes::{self, Pass};
    for pass in Pass::ALL {
        hub.declare_toggle_with(pass.toggle(), true, pass.about(), move |on| passes::set_drawn(pass, on));
    }
}

/// `render.passes`, `render.pass.set` and `render.pass.reset` over
/// `native_render::pass_tree` (docs/extensions/agent/agent-api-render-passes.md).
/// The switches are private to the renderer's walk: they skip stages the
/// frame would have drawn and write nothing the sim reads.
#[cfg(feature = "gpu")]
fn add_pass_methods(agent: &agent::Agent) {
    use agent::Access;
    use agent_proto::RpcError;
    use agent_proto::hot::method;
    use native_render::pass_tree;
    agent.add_method(method::RENDER_PASSES, Access::Read, |_| {
        pass_tree::want();
        Ok(pass_tree::passes_json(pass_tree::latest().as_ref(), &pass_tree::overrides()))
    });
    agent.add_method(method::RENDER_PASS_SET, Access::Act, |p| {
        pass_tree::pass_set(&p).map_err(|m| RpcError::new(agent_proto::code::INVALID_PARAMS, m))
    });
    agent.add_method(method::RENDER_PASS_RESET, Access::Act, |_| Ok(pass_tree::pass_reset()));
    // The view's debug mode (docs/extensions/agent/agent-api-render-passes.md,
    // "render.mode"): the fixed passes read it where they write their frame
    // uniform, so it is as private as a pass switch.
    agent.add_method(method::RENDER_MODE, Access::Act, |p| {
        native_render::debug_mode::mode_call(&p).map_err(|m| RpcError::new(agent_proto::code::INVALID_PARAMS, m))
    });
    // The live sun (`native_render::sun_live`): read where the sun's frame
    // builds its block, private like the mode.
    agent.add_method(method::RENDER_SUN, Access::Act, |p| {
        native_render::sun_live::call(&p).map_err(|m| RpcError::new(agent_proto::code::INVALID_PARAMS, m))
    });
}

/// The `sun.*` params (docs/apps/studio/inspect.md, "Values"): the live sun's
/// yaw and pitch in degrees (NaN, the default: the tag's) and its strength
/// multiplier, each written to `native_render::sun_live`, which the sun's
/// frame reads.
#[cfg(feature = "gpu")]
fn declare_sun_params(hub: &hot_render::Hub) {
    use native_render::sun_live;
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
    use native_render::day_cycle;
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
    hub.declare_param_with("night.floor", 0.03, "the night sky's least light over the authored sky's", |v| {
        day_cycle::set_night(|n| n.floor = if v.is_finite() { v.max(0.0) } else { 0.03 });
    });
}

/// The `lightmap.scale` param (docs/apps/studio/inspect.md, "Values"): a
/// multiplier on the structure's retail lightmap page, written to
/// `native_render::options`, which the translated passes' frame block
/// (`program::frame_pixel`) and the Halo 1 placeholder's (`h1::world::frame_bytes`)
/// carry.
#[cfg(feature = "gpu")]
fn declare_lightmap_params(hub: &hot_render::Hub) {
    hub.declare_param_with(
        "lightmap.scale",
        1.0,
        "the lightmap page's multiplier (1: retail's page)",
        native_render::options::set_lightmap_scale,
    );
    // The knobs the Lighting row sets, forced over it
    // (docs/engine/native-render/post/graphics-options.md, "Internal
    // knobs"): an A/B of one knob under one lighting on a running game.
    hub.declare_param_with(
        "lightmap.source",
        0.0,
        "the lightmap set (0 the Lighting row's, 1 retail, 2 rebaked)",
        native_render::options::set_lightmap_source,
    );
    hub.declare_param_with(
        "shadows.source",
        0.0,
        "the shadows (0 the Lighting row's, 1 retail, 2 high, 3 ultra, 4 off)",
        native_render::options::set_shadows_source,
    );
    hub.declare_param_with(
        "ao.source",
        0.0,
        "the ambient occlusion (0 the Lighting row's, 1 off, 2 contact)",
        native_render::options::set_ao_source,
    );
    hub.declare_param_with(
        "lightmap.view",
        0.0,
        "the bundle arm's term (0 light, 1 ambient+vectors, 2 sun, 3 shade, 4 baked V, 5 ambient)",
        native_render::options::set_lightmap_view,
    );
    // The live sun's bounce under Dynamic (docs/engine/native-render/lighting/live-bounce.md,
    // "The live sun's bounce"): on or off, and its bounce alone in the
    // bundle's `ambient`.
    hub.declare_param_with(
        "gi.bounce",
        1.0,
        "the live sun's bounce under Dynamic (1 on, 0 off: the baked bounce)",
        native_render::live_bounce::set_enabled,
    );
    // The glowing objects' lights under Evolved and Dynamic
    // (docs/engine/native-render/lighting/glow-lights.md):
    // on or off for an A/B, and a multiplier on their colour.
    hub.declare_param_with(
        "glow.lights",
        1.0,
        "the glowing objects' lights under Evolved and Dynamic (1 on, 0 off)",
        native_render::glow_lights::set_enabled,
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
        native_render::glow_lights::set_emitted_enabled,
    );
    hub.declare_param_with(
        "flashlight.spot",
        1.0,
        "the flashlight as a gelled spot under Evolved and Dynamic (1 on, 0 off: retail's program)",
        native_render::glow_lights::set_spot_enabled,
    );
    hub.declare_param_with(
        "glow.lights.scale",
        2.0,
        "a multiplier on the glow lights' colour (1: the glow's own; 2 by default, brighter than the glow)",
        native_render::glow_lights::set_scale,
    );
    hub.declare_param_with(
        "gi.bounce.view",
        0.0,
        "1: the live sun's bounce alone where the bundle's ambient is (0: drawn)",
        native_render::live_bounce::set_view,
    );
    // Bright Dynamic, Lighting Dynamic's live light
    // (docs/engine/native-render/lighting/dynamic-live-gi.md, "Dials"):
    // every one a dial of the Studio Environment tool's Live bounce group.
    let dials: [(&str, f32, &str, fn(f32)); 12] = [
        ("gi.sky", 1.5, "Dynamic: the sky light's strength", native_render::live_bounce::set_sky),
        ("gi.lamps", 2.0, "Dynamic: the placed lights' strength", native_render::live_bounce::set_lamps),
        ("gi.glow", 2.0, "Dynamic: the glowing materials' strength", native_render::live_bounce::set_glow),
        ("gi.fill", 1.0, "Dynamic: the fill's share (the light of emitters the disc lacks)", native_render::live_bounce::set_fill),
        ("gi.floor", 0.03, "Dynamic: the least light, a dim sky colour (page units)", native_render::live_bounce::set_floor),
        ("gi.bounces", 3.0, "Dynamic: bounce passes a burst runs after a change", native_render::live_bounce::set_bounces),
        ("gi.bounce.gain", 1.0, "Dynamic: the bounce colour's scale", native_render::live_bounce::set_gain),
        ("gi.exposure", 1.0, "Dynamic: the light's exposure", native_render::live_bounce::set_exposure),
        ("gi.exposure.auto", 1.0, "Dynamic: auto exposure against the bake's meter (1 on, 0 off)", native_render::live_bounce::set_auto),
        ("gi.shoulder", 0.8, "Dynamic: where the light starts to roll off towards 1.5 (0: none)", native_render::live_bounce::set_shoulder),
        ("gi.water", 1.0, "Evolved and Dynamic: the light water reflects onto its surroundings, the sun's glint and the sky's mirror image (0: none)", native_render::live_bounce::set_water),
        ("gi.attached", 1.0, "Dynamic: the attached lights' (flashlights') strength in the solve", native_render::live_bounce::set_attached),
    ];
    for (name, default, about, set) in dials {
        hub.declare_param_with(name, default, about, set);
    }
    // Dynamic's volumetrics, the froxel grid (dynamic-live-gi.md, "Haze
    // and shafts"): the Studio Environment tool's Volumetrics group.
    let volumes: [(&str, f32, &str, fn(f32)); 10] = [
        ("vol.on", 1.0, "Dynamic: the froxel grid's haze and shafts (1 on, 0 off)", native_render::volumes::set_on),
        ("vol.density", 1.0, "Dynamic: the haze's density, a scale of the base extinction", native_render::volumes::set_density),
        ("vol.g", 0.7, "Dynamic: the sun's scattering anisotropy g (0 even, towards 1 forward)", native_render::volumes::set_g),
        ("vol.sun", 1.0, "Dynamic: the sun's in-scatter strength", native_render::volumes::set_sun),
        ("vol.lamps", 150.0, "Dynamic: the lamps' and flashlights' in-scatter over the light they give a wall", native_render::volumes::set_lamps),
        ("vol.sky", 1.0, "Dynamic: the sky light's in-scatter strength", native_render::volumes::set_sky),
        ("vol.history", 0.1, "Dynamic: the sun and sky visibility history's time constant, seconds (0: one frame)", native_render::volumes::set_history),
        ("vol.height", 40.0, "Dynamic: the haze's height scale over the level's floor, world units (0: even)", native_render::volumes::set_height),
        ("vol.planar", 1.0, "Dynamic: the level's planar fog in the air (0: none)", native_render::volumes::set_planar),
        ("vol.vr", 0.0, "Dynamic: the froxel grid in VR (1 on, 0 off)", native_render::volumes::set_vr),
    ];
    for (name, default, about, set) in volumes {
        hub.declare_param_with(name, default, about, set);
    }
    hub.declare_param_with(
        "gi.view",
        0.0,
        "Dynamic: one term alone (0 all, 1 sky, 2 bounce, 3 lamps, 4 fill, 5 exposure as grey)",
        native_render::live_bounce::set_term,
    );
    // The live sun on blended particles and their smoke's shadow
    // (docs/engine/native-render/objects/native-particles.md, "Sun and
    // smoke shadows").
    hub.declare_param_with(
        "particle.sun",
        native_render::particle_light::SUN_DEFAULT,
        "Dynamic: the sun's share of a blended particle's light, through the cascades (0: retail's colour)",
        native_render::particle_light::set_sun,
    );
    hub.declare_param_with(
        "particle.shadow",
        native_render::particle_light::SHADOW_DEFAULT,
        "Dynamic: the gain on blended particles' opacity in the soft shadow they cast on the ground (0: none)",
        native_render::particle_light::set_shadow,
    );
}

/// The atmosphere's params under Lighting Dynamic
/// (docs/engine/native-render/lighting/dynamic-live-gi.md, "Dials"):
/// `sky.authored`, `sky.cloud`, `sky.repaint`, `atmo.rayleigh`, `atmo.mie`,
/// `atmo.albedo`, `atmo.scale` and `fog.aerial`, one per field of the map's
/// `sky-light` item (`native_render::atmosphere::FIELDS`), NaN (the
/// default) for the item's value. A set value holds across map loads
/// until reset; Studio's Environment tool lists them and its Save writes them
/// into the map's item.
#[cfg(feature = "gpu")]
fn declare_atmosphere_params(hub: &hot_render::Hub) {
    for &(param, _, about) in native_render::atmosphere::FIELDS {
        let about = format!("{about} (NaN: the map's sky-light item)");
        hub.declare_param_with(param, f32::NAN, &about, move |v| {
            if let Err(why) = native_render::atmosphere::set_override(param, v.is_finite().then_some(v)) {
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
#[cfg(feature = "gpu")]
fn declare_cloud_params(hub: &hot_render::Hub) {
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

/// The layers whose structure parts the native stages draw, each a listed
/// `structure.layer<N>` toggle: 1, 5, 7, 8 and 20 through the layer
/// passes, 3 through the world pass, 15 through the sorted transparents.
#[cfg(feature = "gpu")]
const STRUCTURE_LAYERS: [u8; 7] = [1, 3, 5, 7, 8, 15, 20];

/// The `structure.*` toggles (docs/extensions/agent/agent-api-render-checks.md,
/// "Structure toggles"): one per layer in [`STRUCTURE_LAYERS`], and the
/// family that makes `structure.cluster<C>.part<P>` and
/// `structure.instance<I>.part<P>` on first use. Each hides what the
/// stages read through `native_render::structure_toggles`.
#[cfg(feature = "gpu")]
fn declare_structure_toggles(hub: &hot_render::Hub) {
    use native_render::structure_toggles::{self as structure, Target};
    for layer in STRUCTURE_LAYERS {
        let target = Target::Layer(layer);
        hub.declare_toggle_with(
            &target.toggle(),
            true,
            &format!("the structure parts of layer {layer} (off: skipped; objects have pass.*)"),
            move |on| structure::set_drawn(target, on),
        );
    }
    hub.declare_toggle_family(
        structure::PREFIX,
        "one structure part in every layer it draws (render.pick names them)",
        structure::apply,
    );
}

/// The `light.*` toggles (docs/extensions/agent/agent-api-edit.md, "Light
/// toggles"): layers 12 and 13 of every light, and the family that makes
/// `light.skip<N>` on first use. Each is read where a light run records
/// its draws (`native_render::light_toggles`).
#[cfg(feature = "gpu")]
fn declare_light_toggles(hub: &hot_render::Hub) {
    use native_render::light_toggles as lights;
    for (layer, what) in [(lights::LAYER_DIFFUSE, "diffuse"), (lights::LAYER_SPECULAR, "specular")] {
        hub.declare_toggle_with(
            &lights::layer_toggle(layer),
            true,
            &format!("every light's layer {layer} passes ({what}; off: skipped)"),
            move |on| lights::set_layer(layer, on),
        );
    }
    hub.declare_toggle_family(
        lights::SKIP_PREFIX,
        "every pass of one light (N from the native_lights log line; off: skipped)",
        lights::apply,
    );
}

/// `edit.*` over the runtime's memory; the edit arena's link.
fn install_edits(
    agent: &agent::Agent,
    rt: &Arc<runtime::Runtime>,
    maps: Option<MapLocator>,
    sources: Option<MapSourceLocator>,
    vfs: Option<Arc<Mutex<vfs::Vfs>>>,
    replaying: bool,
) -> hot_tags::arena::Link {
    let arena = hot_tags::arena::shared();
    let mut editor = hot_tags::Editor::new().with_arena(arena.clone());
    let maps = maps.map(Arc::new);
    if let Some(locate) = sources {
        editor = editor.with_names(Box::new(move |g| names(g, &locate)));
    }
    let vfs_for_meta = vfs.clone();
    editor = editor.with_raw(
        Box::new(RawGlue { vfs, overlay: vfs::RawOverlay::global().clone() }),
        Box::new(|r| render_bridge::native_edits::push(native_edit(r))),
    );
    // A live collision commit on the active structure makes the bots'
    // line-of-sight walls stale: rebuilt from the committed BSP
    // (docs/apps/studio/realtime-edits.md, "Collision").
    agent.on_structure_collision(|c| {
        if c.active {
            bots::autonav::collision_edited(Arc::clone(&c.bsp));
        }
    });
    let mut meta = MetaGlue {
        maps: maps.clone(),
        vfs: vfs_for_meta,
        overlay: vfs::RawOverlay::global().clone(),
        spaces: None,
    };
    editor = editor.with_tag_writes(Box::new(move |g: &mut runtime::Guest, n: &hot_tags::TagWrite| {
        meta.put(g, n);
        tag_written(g, n);
    }));
    let pages_rt = Arc::clone(rt);
    let rt = Arc::clone(rt);
    agent::hot::add_edit_methods(
        agent,
        editor,
        Arc::new(move |f: &mut dyn FnMut(&mut runtime::Guest)| f(&mut rt.memory())),
        |g| crate::agent_glue::session_view(g),
        move |g| {
            Some(maps.as_ref()?(g)?.path.display().to_string())
        },
        replaying,
    );
    hot_tags::arena::Link {
        arena,
        pages: Arc::new(move |f: &mut dyn FnMut(&mut dyn hot_tags::arena::Pages)| {
            let mut memory = pages_rt.memory();
            let guest: &mut runtime::Guest = &mut memory;
            f(guest)
        }),
    }
}

/// The BSP activation `edit.collision.commit` runs with `activate` or
/// `mode: rebuild`: the deactivate and activate pair `BSP_SWITCH` calls,
/// queued on the agent's guest calls for the next tick
/// (`agent::hot::collision::QueuedActivation`;
/// docs/apps/studio/realtime-edits.md, "Collision").
pub fn install_collision_activation(agent: &agent::Agent, calls: agent::sim::calls::Shared) {
    agent.set_collision_activation(Box::new(agent::hot::collision::QueuedActivation::new(calls)));
}

/// Tag lookup for `sim.give` and `sim.spawn`: the loaded map's tags by
/// datum or by name (names from the map's bytes, a store level's image
/// included), as `edit.*` finds them.
pub fn map_tags(
    rt: &Arc<runtime::Runtime>,
    sources: Option<MapSourceLocator>,
) -> agent::sim::calls::MapTags {
    let mut editor = hot_tags::Editor::new();
    if let Some(locate) = sources {
        editor = editor.with_names(Box::new(move |g| names(g, &locate)));
    }
    let rt = Arc::clone(rt);
    agent::sim::calls::MapTags {
        editor,
        guest: Arc::new(move |f: &mut dyn FnMut(&mut runtime::Guest)| f(&mut rt.memory())),
    }
}

/// The names of the map loaded in `g`, from its bytes as the VFS serves
/// them. A store level's image has no host file; its name table holds
/// every tag's store path (docs/games/h1/asset-store.md, "Build on load").
fn names(g: &runtime::Guest, locate: &MapSourceLocator) -> Option<hot_tags::Names> {
    hot_tags::Names::from_map(&crate::map_override::open_source(locate(g)?)?)
}

/// Each tag's metadata region in a map's file, by tag index slot: the
/// ordinary metadata, or a structure BSP's or lightmap's own region
/// (docs/formats/map/map-format.md, "BSP and lightmap metadata").
#[derive(Clone, Debug, Default)]
pub struct Spaces {
    slots: std::collections::HashMap<u32, map::AddressSpace>,
}

impl Spaces {
    pub fn of<R: Read + Seek>(map: &map::Map<R>) -> Spaces {
        Spaces {
            slots: map
                .tags()
                .iter()
                .filter_map(|t| Some((t.id.0 & 0xffff, t.location?.space)))
                .collect(),
        }
    }

    /// The file offset of `len` bytes at guest address `at` in tag `tag`
    /// (matched by index, as `native_map::tag_of` does): `None` outside
    /// the tag's region, as a block moved into the edit arena is.
    pub fn offset(&self, tag: u32, at: u32, len: u32) -> Option<u64> {
        self.slots.get(&(tag & 0xffff))?.translate(at, len).ok()
    }
}

/// Puts each span of tag `tag` (its guest address and the bytes guest
/// memory holds there now) into `overlay` at its file offset in `file`,
/// as metadata. A span outside the tag's region is left out. How many
/// went in.
pub fn overlay_metadata(
    overlay: &vfs::RawOverlay,
    file: &str,
    spaces: &Spaces,
    tag: u32,
    spans: &[(u32, Vec<u8>)],
) -> usize {
    let mut put = 0;
    for (at, bytes) in spans {
        let Ok(len) = u32::try_from(bytes.len()) else { continue };
        if let Some(offset) = spaces.offset(tag, *at, len) {
            overlay.put_metadata(file, offset, bytes);
            put += 1;
        }
    }
    put
}

/// The metadata overlay (docs/apps/studio/realtime-edits.md, "The edit
/// overlay"): every applied tag write and revert, as guest memory holds
/// it after, at its file offset in the loaded map. The entries mirror
/// guest bytes, so they never refuse a snapshot
/// (`vfs::RawOverlay::holds_raw`); a new map clears them with the rest
/// of the overlay.
struct MetaGlue {
    maps: Option<Arc<MapLocator>>,
    vfs: Option<Arc<Mutex<vfs::Vfs>>>,
    overlay: vfs::RawOverlay,
    /// The loaded map's regions, keyed by its file and scenario.
    spaces: Option<((std::path::PathBuf, u64, u64, u32), Spaces)>,
}

impl MetaGlue {
    fn spaces(&mut self, g: &runtime::Guest) -> Result<&Spaces, String> {
        let locate = self.maps.as_ref().ok_or("the loaded map's file is not known")?;
        let file = locate(g).ok_or("the loaded map's file is not found")?;
        let scenario = hot_tags::index::index(g)?.scenario;
        let key = (file.path.clone(), file.offset, file.len, scenario);
        if self.spaces.as_ref().is_none_or(|(k, _)| *k != key) {
            let reader = std::fs::File::open(&file.path).map_err(|e| e.to_string())?;
            let map = map::Map::from_region(std::io::BufReader::new(reader), file.offset, file.len)
                .map_err(|e| e.to_string())?;
            self.spaces = Some((key, Spaces::of(&map)));
        }
        Ok(&self.spaces.as_ref().expect("set above").1)
    }

    fn put(&mut self, g: &runtime::Guest, n: &hot_tags::TagWrite) {
        if n.spans.is_empty() {
            return;
        }
        let name = match loaded_name(g) {
            Ok(name) => overlay_name(ResourceFile::Local, &name),
            Err(_) => return,
        };
        // The guest re-reads a BSP's region from its slot at a switch:
        // the slot serves the overlay as the map.
        if let Some(vfs) = &self.vfs {
            let vfs = vfs.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(why) = alias_slots(g, &vfs, &self.overlay) {
                logging::warn!(target: "hot_edits", "tag {:#010x}: the guest's slot does not read the metadata overlay ({why})", n.tag);
            }
        }
        let spans: Vec<(u32, Vec<u8>)> = n
            .spans
            .iter()
            .filter_map(|r| {
                let mut b = vec![0; r.end.checked_sub(r.start)? as usize];
                g.read_bytes(r.start, &mut b, 1).ok()?;
                Some((r.start, b))
            })
            .collect();
        let overlay = self.overlay.clone();
        match self.spaces(g) {
            Ok(spaces) => {
                overlay_metadata(&overlay, &name, spaces, n.tag, &spans);
            }
            Err(why) => logging::warn!(
                target: "hot_edits", "tag {:#010x}: not in the metadata overlay ({why}); native copies read the file's bytes",
                n.tag
            ),
        }
    }
}

const SBSP: u32 = u32::from_be_bytes(*b"sbsp");
const JMAD: u32 = u32::from_be_bytes(*b"jmad");
/// `jmad` header's animation block pair (docs/formats/tags/animation.md, "Tag layout").
const ANIMATION_BLOCK: u32 = 0x2c;
const NHDT: u32 = u32::from_be_bytes(*b"nhdt");
const LTMP: u32 = u32::from_be_bytes(*b"ltmp");
const BITM: u32 = u32::from_be_bytes(*b"bitm");

/// The host subscribers of a tag-write notice
/// (docs/apps/studio/realtime-edits.md, "Realtime coverage", R8), called with
/// the guest held right after the edit applied:
///
/// * every tag: `native_edits::Edit::Tag`, for the native copies (a
///   `shad`, `stem`, `spas` or `vrtx` is queued as `Edit::Shader`, R10);
/// * every tag: `sim_bridge::tag_store::written`, the simulation's typed copy
///   (docs/engine/sim-tags/tag-store.md);
/// * `jmad`: the clip store drops the graph's animation records, including
///   a previous array displaced by a move or revert;
/// * `nhdt`: the HUD kit copies the edited widget records again;
/// * `weap`, `matg`: aim assist adopts the edited fields as retail;
/// * `sbsp`: the bots' data is marked stale;
/// * `sbsp`, `ltmp`, `bitm`: the lightmap store (`engine::sim_lightmap`)
///   loads again at its next sample;
/// * `clds`, `wrld`: the map's cloud layer and world are read again and put
///   in force (`crate::sky_tag_store::written`, docs/engine/native-render/post/
///   clouds.md, "The cloud tag").
fn tag_written(g: &mut runtime::Guest, n: &hot_tags::TagWrite) {
    let group = n.group.as_u32();
    render_bridge::native_edits::push(render_bridge::native_edits::Edit::Tag { group, tag: n.tag });
    // The simulation's typed copy of the tag (docs/engine/sim-tags/tag-store.md).
    sim_bridge::tag_store::written(&*g, n.tag);
    match group {
        JMAD => {
            for range in animation_clip_ranges(g, n) {
                engine::sim_anim::STORE.flush_range(range.start, range.end);
            }
        }
        NHDT => {
            if let Err(e) = crate::hud_kit::tag_written(g, n.range.start, n.range.end) {
                logging::info!(target: "hud_kit", "an edited nhdt {:#010x} was not copied again ({e:?}); it shows at the next game", n.tag);
            }
        }
        crate::aim_assist::WEAP | crate::aim_assist::MATG => {
            crate::aim_assist::tag_written(&*g, group, n.tag, n.address, n.range.start, n.range.end);
        }
        SBSP => {
            bots::cache::mark_stale(format!("a live edit wrote sbsp {:#010x}", n.tag));
            engine::sim_lightmap::invalidate();
        }
        LTMP | BITM => engine::sim_lightmap::invalidate(),
        crate::sky_tag_store::CLDS | crate::sky_tag_store::WRLD => {
            let read = |at: u32, out: &mut [u8]| g.read_bytes(at, out, 1).is_ok();
            crate::sky_tag_store::written(&read, group, n.tag, n.address, n.size);
        }
        _ => {}
    }
}

/// The cache key is in an animation record, not the graph header. The
/// records can be shared metadata or in the edit arena after a move.
fn animation_clip_ranges(g: &runtime::Guest, notice: &hot_tags::TagWrite) -> Vec<Range<u32>> {
    if notice.size < ANIMATION_BLOCK + 8 {
        return Vec::new();
    }
    let Some(pair_end) = notice.address.checked_add(ANIMATION_BLOCK + 8) else {
        return Vec::new();
    };
    let root = pair_end - 8;
    let current = g.u32(root).ok().zip(g.u32(root + 4).ok());
    current
        .into_iter()
        .chain(
            notice
                .moved_blocks
                .iter()
                .filter(|m| m.root == root)
                .map(|m| m.previous),
        )
        .filter_map(|(count, at)| {
            if count == 0 || at == 0 {
                return None;
            }
            let len = count.checked_mul(tags::anim::ANIMATION_SIZE as u32)?;
            let end = at.checked_add(len)?;
            g.check(at, len as usize, runtime::guest::Access::Read, 1).ok()?;
            Some(at..end)
        })
        .collect()
}

fn native_edit(r: hot_tags::Refresh) -> render_bridge::native_edits::Edit {
    use render_bridge::native_edits::Edit;
    match r {
        hot_tags::Refresh::Section { bsp, kind, index, grown } => Edit::Section { bsp, kind, index, grown },
        hot_tags::Refresh::Model { tag } => Edit::Model { tag },
        hot_tags::Refresh::Image { bitmap, image } => Edit::Image { bitmap, image },
    }
}

/// The raw overlay's name for the file a raw pointer selects: the loaded
/// map's cache header name for [`ResourceFile::Local`] (what
/// `native_map::open` is called with), the shared maps' stems otherwise.
pub fn overlay_name(file: ResourceFile, map: &str) -> String {
    match file {
        ResourceFile::Local => map.to_ascii_lowercase(),
        ResourceFile::MainMenu => "mainmenu".into(),
        ResourceFile::Shared => "shared".into(),
        ResourceFile::SinglePlayerShared => "single_player_shared".into(),
    }
}

/// The cache slot holding each selector's file (docs/runtime/cache-slots.md,
/// "The slot files"): shared 0, single-player shared 1, main menu 2, the
/// loaded map the current slot.
fn slot_of(g: &runtime::Guest, file: ResourceFile) -> Result<u32, String> {
    Ok(match file {
        ResourceFile::Shared => 0,
        ResourceFile::SinglePlayerShared => 1,
        ResourceFile::MainMenu => 2,
        ResourceFile::Local => g
            .u32(crate::map_slots::CURRENT)
            .ok()
            .filter(|s| (2..=5).contains(s))
            .ok_or("the loaded map's cache slot is unknown")?,
    })
}

/// The guest's object name for slot `slot`'s file: `cache%03d.map` on Z:
/// for slots 0 and 1, on N: for 2 to 5, through the drive links.
fn slot_object(vfs: &vfs::Vfs, slot: u32) -> Result<String, String> {
    let drive = if slot < 2 { 'Z' } else { 'N' };
    vfs.namespace
        .resolve(&format!(r"\??\{drive}:\cache{slot:03}.map"))
        .map_err(|e| format!("cache slot {slot}: {e:?}"))
}

/// The VFS object the guest copied a selector's file from.
fn source_of(g: &runtime::Guest, file: ResourceFile) -> Result<String, String> {
    if file == ResourceFile::Local {
        return crate::map_slots::active_file(g).ok_or_else(|| "the loaded map's file is unknown".into());
    }
    crate::pad_speaker::SHARED_MAPS
        .iter()
        .find(|(f, _)| *f == file)
        .map(|(_, path)| (*path).to_owned())
        .ok_or_else(|| "no shared map for that selector".into())
}

fn loaded_name(g: &runtime::Guest) -> Result<String, String> {
    let mut b = [0u8; 32];
    g.read_bytes(crate::health::CACHE_MAP_NAME, &mut b, 1)
        .map_err(|_| "the loaded map's name is unreadable")?;
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    let name = String::from_utf8_lossy(&b[..end]).into_owned();
    if name.is_empty() {
        return Err("no map is loaded".into());
    }
    Ok(name)
}

/// The lightmap store's reader of the loaded map
/// (docs/engine/sim-bridge/sim-render-split.md, "6. Render scratch and stamps"): raw
/// geometry blocks and bitmap levels through the VFS and the raw overlay,
/// the bytes the guest's caches read.
pub fn install_lightmap_files(vfs: Arc<Mutex<vfs::Vfs>>) {
    engine::sim_lightmap::set_raw_files(Box::new(LightmapFiles {
        glue: RawGlue { vfs: Some(vfs), overlay: vfs::RawOverlay::global().clone() },
        bound: Vec::new(),
    }));
}

/// The reader, with each file selector's path and overlay name taken at
/// the store's load ([`engine::sim_lightmap::RawFiles::bind`]), so a
/// block read at its first ask needs no guest.
struct LightmapFiles {
    glue: RawGlue,
    bound: Vec<(ResourceFile, Result<String, String>, String)>,
}

impl engine::sim_lightmap::RawFiles for LightmapFiles {
    fn bind(&mut self, g: &runtime::Guest) {
        self.bound = [
            ResourceFile::Local,
            ResourceFile::MainMenu,
            ResourceFile::Shared,
            ResourceFile::SinglePlayerShared,
        ]
        .into_iter()
        .map(|file| (file, source_of(g, file), self.glue.name(g, file)))
        .collect();
    }

    fn read_raw(&mut self, pointer: u32, size: u32) -> Result<Vec<u8>, String> {
        let p = map::RawPointer::decode(pointer).ok_or("the raw pointer is 0xffffffff")?;
        let (_, path, name) = self
            .bound
            .iter()
            .find(|(f, _, _)| *f == p.file)
            .ok_or("the reader is not bound to a map")?;
        let (source, own) = self.glue.source_at(path.as_ref().map_err(|e| e.clone())?)?;
        self.glue.read_from(source, own, name, u64::from(p.offset), size as usize)
    }
}

/// `hot_tags::RawFiles` over the VFS and the process's raw overlay.
struct RawGlue {
    vfs: Option<Arc<Mutex<vfs::Vfs>>>,
    overlay: vfs::RawOverlay,
}

impl RawGlue {
    fn vfs(&self) -> Result<std::sync::MutexGuard<'_, vfs::Vfs>, String> {
        let vfs = self.vfs.as_ref().ok_or("no VFS is mounted")?;
        Ok(vfs.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn name(&self, g: &runtime::Guest, file: ResourceFile) -> String {
        overlay_name(file, &loaded_name(g).unwrap_or_default())
    }

    /// The selector's own file: its bytes source and length.
    fn source(&self, g: &runtime::Guest, file: ResourceFile) -> Result<(vfs::FileSource, u64), String> {
        self.source_at(&source_of(g, file)?)
    }

    /// `len` bytes at `offset` of `source` (`own` bytes long), with the raw
    /// overlay's edits of the file named `name` applied.
    fn read_from(&self, source: vfs::FileSource, own: u64, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, String> {
        let mut buf = vec![0u8; len];
        let inside = own.saturating_sub(offset).min(len as u64) as usize;
        match source {
            vfs::FileSource::Host(h) => {
                let mut f = std::fs::File::open(&h.path).map_err(|e| e.to_string())?;
                f.seek(SeekFrom::Start(h.offset + offset)).map_err(|e| e.to_string())?;
                f.read_exact(&mut buf[..inside]).map_err(|e| e.to_string())?;
            }
            vfs::FileSource::Memory(b) => {
                let at = offset as usize;
                buf[..inside].copy_from_slice(&b[at..at + inside]);
            }
            vfs::FileSource::Spliced(f) => {
                let mut source = f.open().map_err(|e| e.to_string())?;
                content::patch::Source::read_exact_at(&mut source, offset, &mut buf[..inside])
                    .map_err(|e| e.to_string())?;
            }
            vfs::FileSource::Stream(f) => {
                f.read_exact_at(offset, &mut buf[..inside]).map_err(|e| e.to_string())?;
            }
        }
        let served = self.overlay.apply(name, offset, &mut buf, inside);
        if served < len {
            return Err(format!("{name}: {len} bytes at {offset:#x} run past the file"));
        }
        Ok(buf)
    }

    /// The file at `path`: its bytes source and length.
    fn source_at(&self, path: &str) -> Result<(vfs::FileSource, u64), String> {
        let path = path.to_owned();
        let source = {
            let mut vfs = self.vfs()?;
            vfs.file_source(&path)
                .or_else(|| vfs.host_file(&path).map(vfs::FileSource::Host))
        }
        .ok_or_else(|| format!("{path}: no readable source"))?;
        let len = match &source {
            vfs::FileSource::Host(h) => h.len,
            vfs::FileSource::Memory(b) => b.len() as u64,
            vfs::FileSource::Spliced(f) => f.len(),
            vfs::FileSource::Stream(f) => f.len(),
        };
        Ok((source, len))
    }
}

/// Aliases each cache slot file the guest reads to the map it holds, so
/// the guest's reads serve `overlay` as the map. The loaded map's slot
/// must resolve; a shared map's may not.
fn alias_slots(g: &runtime::Guest, vfs: &vfs::Vfs, overlay: &vfs::RawOverlay) -> Result<(), String> {
    let map = loaded_name(g)?;
    for file in [
        ResourceFile::Local,
        ResourceFile::MainMenu,
        ResourceFile::Shared,
        ResourceFile::SinglePlayerShared,
    ] {
        let object = slot_of(g, file).and_then(|slot| slot_object(vfs, slot));
        match object {
            Ok(object) => overlay.alias(&object, &overlay_name(file, &map)),
            // The guest pages the loaded map in from its slot; without
            // it a live raw write would be lost at the next page-in.
            Err(why) if file == ResourceFile::Local => return Err(why),
            Err(_) => {}
        }
    }
    Ok(())
}

impl hot_tags::RawFiles for RawGlue {
    fn ready(&mut self, g: &runtime::Guest) -> Result<(), String> {
        let vfs = self.vfs()?;
        alias_slots(g, &vfs, &self.overlay)
    }

    fn read(&mut self, g: &runtime::Guest, file: ResourceFile, offset: u64, len: usize) -> Result<Vec<u8>, String> {
        let (source, own) = self.source(g, file)?;
        self.read_from(source, own, &self.name(g, file), offset, len)
    }

    fn held(&mut self, g: &runtime::Guest, file: ResourceFile, offset: u64, len: u64) -> Vec<(u64, Vec<u8>)> {
        self.overlay.held(&self.name(g, file), offset, len)
    }

    fn put(&mut self, g: &runtime::Guest, file: ResourceFile, offset: u64, bytes: &[u8]) {
        self.overlay.put(&self.name(g, file), offset, bytes);
    }

    fn restore(&mut self, g: &runtime::Guest, file: ResourceFile, offset: u64, len: u64, runs: &[(u64, Vec<u8>)]) {
        self.overlay.restore(&self.name(g, file), offset, len, runs);
    }

    fn append(&mut self, g: &runtime::Guest, file: ResourceFile, bytes: &[u8], align: u64) -> Result<u64, String> {
        let (_, own) = self.source(g, file)?;
        Ok(self.overlay.append(&self.name(g, file), own, bytes, align))
    }

    fn drop_appended(&mut self, g: &runtime::Guest, file: ResourceFile, offset: u64) -> bool {
        self.overlay.drop_appended(&self.name(g, file), offset)
    }

    fn clear(&mut self) {
        self.overlay.clear();
    }

    fn summary(&self) -> serde_json::Value {
        let s = self.overlay.summary();
        serde_json::json!({"entries": s.entries, "bytes": s.bytes, "appended": s.appended,
            "appended_bytes": s.appended_bytes, "metadata": s.metadata,
            "metadata_bytes": s.metadata_bytes, "files": s.files})
    }
}

#[cfg(test)]
mod tests;
