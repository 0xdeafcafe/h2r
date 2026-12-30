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
    native_render::hot_params::declare(hub);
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
    // A debug view on a world built without the fixed pass's maps loads the
    // world again with them (`debug_mode::take_world_reload`); the world
    // drawn now stays until that one is complete.
    agent.add_method(method::RENDER_MODE, Access::Act, |p| {
        let v = native_render::debug_mode::mode_call(&p).map_err(|m| RpcError::new(agent_proto::code::INVALID_PARAMS, m))?;
        if native_render::debug_mode::take_world_reload() {
            render_bridge::native_map_work::reload_bsp_swap();
        }
        Ok(v)
    });
    // The live sun (`native_render::sun_live`): read where the sun's frame
    // builds its block, private like the mode.
    agent.add_method(method::RENDER_SUN, Access::Act, |p| {
        native_render::sun_live::call(&p).map_err(|m| RpcError::new(agent_proto::code::INVALID_PARAMS, m))
    });
    // The 3D sky, its bodies and the cloud layer (`environment_call`).
    agent.add_method(method::RENDER_ENVIRONMENT, Access::Act, |p| {
        environment_call(&p).map_err(|m| RpcError::new(agent_proto::code::INVALID_PARAMS, m))
    });
}

/// `render.environment` (docs/extensions/agent/agent-api-render-passes.md):
/// puts the sky choice (`day_cycle::set_sky_3d`), the 3D sky, adaptive
/// exposure and the cloud layer (`sky_clouds::set`) in force, each only when given, as a map load's
/// saved environment does (`level_light::sky_light_package`). The 3D sky is
/// one of: `bodies` (a list, or `"survey"`), or `preset` (a preset's name)
/// with `edits` (the owner's per-body edits over it), or `edits` alone over
/// the map's own preset: all resolved by the one selection
/// (`level_light::sky_selection`) a map load and Studio use. A `preset`
/// with no `sky` switches the 3D sky on. Every value is checked, and a
/// preset resolved against the loaded sky, before any is put, so a refusal
/// (a part the preset requires and the sky lacks, a preset that cannot be
/// drawn) changes nothing. `clouds` is a layer's fields by
/// `sky_clouds::FIELDS` name over the default layer, or null for no layer.
#[cfg(feature = "gpu")]
fn environment_call(p: &serde_json::Value) -> Result<serde_json::Value, String> {
    use serde_json::{Value, json};
    use sky_light::environment::SkyChoice;
    let obj = match p {
        Value::Null => serde_json::Map::new(),
        Value::Object(o) => o.clone(),
        _ => return Err("render.environment takes an object".into()),
    };
    if let Some(k) = obj.keys().find(|k| !["sky", "bodies", "preset", "edits", "clouds", "exposure", "reset", "parts"].contains(&k.as_str())) {
        return Err(format!("unknown field {k} (sky, bodies, preset, edits, clouds, exposure, reset, parts)"));
    }
    let parts = match obj.get("parts") {
        None | Some(Value::Bool(false)) => false,
        Some(Value::Bool(true)) => true,
        Some(_) => return Err("parts is true or false".into()),
    };
    if obj.contains_key("bodies") && (obj.contains_key("preset") || obj.contains_key("edits")) {
        return Err("give bodies, or preset with edits, not both: a preset is the bodies".into());
    }
    let reset = match obj.get("reset") {
        None | Some(Value::Bool(false)) => false,
        Some(Value::Bool(true)) => true,
        Some(_) => return Err("reset is true or false".into()),
    };
    if reset && ["sky", "bodies", "preset", "edits"].iter().any(|k| obj.contains_key(*k)) {
        return Err("reset puts the map's saved environment back; give it alone, then set a sky".into());
    }
    let sky = match obj.get("sky") {
        None => None,
        Some(Value::String(s)) => Some(SkyChoice::parse(s).ok_or_else(|| format!("sky is original or 3d, not {s:?}"))?),
        Some(_) => return Err("sky is original or 3d".into()),
    };
    let edits = match obj.get("edits") {
        None | Some(Value::Null) => Vec::new(),
        Some(v) => sky_light::selection::edits_from_json(v)?,
    };
    let pick = match obj.get("preset") {
        None => None,
        Some(Value::String(name)) if sky_light::environment::valid_preset_name(name) => Some(name.clone()),
        Some(_) => return Err("preset is a preset's name (a sky-preset item of the content/sky package: lower case letters, digits and _)".into()),
    };
    // The 3D sky: a selection resolved on the loaded sky, or bodies of its own.
    let selection = if pick.is_some() || obj.contains_key("edits") { Some(selected_sky(pick.as_deref(), &edits)?) } else { None };
    let bodies = match (&selection, obj.get("bodies")) {
        (Some(_), _) | (None, None) => None,
        (None, Some(Value::String(s))) if s == "survey" => Some(surveyed_bodies()?),
        (None, Some(v)) => Some(sky_light::sky3d::from_json(v)?),
    };
    let sky = sky.or_else(|| selection.as_ref().map(|_| SkyChoice::Threed));
    let clouds = match obj.get("clouds") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::Object(fields)) => {
            let mut layer = sky_clouds::SkyClouds::default();
            for (name, v) in fields {
                let v = v.as_f64().ok_or_else(|| format!("clouds.{name} is a number"))? as f32;
                if !layer.set_field(name, v) {
                    return Err(format!("no cloud field {name:?} (sky_clouds::FIELDS)"));
                }
            }
            layer.check()?;
            Some(Some(layer))
        }
        Some(_) => return Err("clouds is an object of fields or null".into()),
    };
    if let Some(v) = obj.get("exposure") {
        let settings = sky_light::exposure::ExposureDoc::from_json(v)?;
        native_render::exposure::set_settings(settings)?;
    }
    // The agent's sky is held for this map across its loads (a reload brings
    // the level up under it, a preset's far items loaded with it); the saved
    // environment file is never written.
    let map = level_light::sky_light_package::state()["map"].as_str().map(str::to_owned);
    if reset {
        level_light::sky_light_package::release();
        if let Some(map) = &map {
            let level = level_light::sky_light_package::Level { game: crate::sandbox::game_word(map).map(str::to_owned), bound: true };
            level_light::sky_light_package::reapply(&level);
        }
    } else if let Some(map) = &map {
        let held = level_light::sky_light_package::Hold {
            map: level_light::sky_light_package::bare(map),
            sky,
            selection: selection.as_ref().map(|_| (pick.clone(), edits.clone())),
            bodies: if selection.is_none() { bodies.clone() } else { None },
        };
        if held.sky.is_some() || held.selection.is_some() || held.bodies.is_some() {
            level_light::sky_light_package::hold(held);
        }
    }
    // A reset leaves the saved environment (`reapply`) in force; nothing else is set.
    if !reset {
    if let Some(sky) = sky {
        native_render::day_cycle::set_sky_3d(sky == SkyChoice::Threed);
    }
    if let Some((plan, hand)) = selection {
        // The selection stays installed: the sky's parts that arrive later
        // resolve it again, so an edit is never overwritten by a stale offer.
        level_light::sky_preset_package::apply(hand);
        native_render::sky_paint::set_preset(Some(native_render::sky_paint::Pending { preset: plan.preset, own: plan.own, edits: plan.edits, generation: None }));
    } else if let Some(bodies) = &bodies {
        level_light::sky_preset_package::apply(None);
        native_render::sky_paint::set_preset(None);
        native_render::sky_bodies::set_bodies(bodies);
    }
    }
    if let Some(layer) = clouds {
        sky_clouds::set(layer);
    }
    let on = native_render::day_cycle::sky_3d();
    let mut answer = json!({
        "sky": if on { SkyChoice::Threed.name() } else { SkyChoice::Original.name() },
        // The agent's sky is held for this map's next loads (`reset` drops it).
        "held": level_light::sky_light_package::held_map().is_some(),
        "bodies": native_render::sky_bodies::placed().len(),
        // Those asked for, of which a body whose part the camera's sky does
        // not offer is not in force.
        "bodies_wanted": native_render::sky_bodies::wanted_placed().len(),
        "clouds": sky_clouds::loaded().is_some(),
        "exposure": native_render::exposure::settings().json(),
        "compose": native_render::sky_compose::report(),
    });
    // `parts: true`: what the map load made of each sky model's parts, and
    // the far items wanted for each (`native_render::sky_paint::parts_report`).
    if parts {
        let report = native_render::sky_paint::parts_report();
        answer["sky_parts"] = report["sky_parts"].clone();
        answer["far"] = report["far"].clone();
        answer["sky_active"] = report["active"].clone();
        answer["sky_parts_dropped"] = report["trail_dropped"].clone();
    }
    Ok(answer)
}

/// The bodies the camera's sky model of the loaded level reads as
/// (`sky_paint::surveyed`: the parts of the sky model the last view drew, of
/// this map load only; `sky3d::bodies_from_survey`), as Studio's `env.sky`
/// survey reads them; `Err` naming why when it reads none.
#[cfg(feature = "gpu")]
fn surveyed_bodies() -> Result<Vec<sky_light::sky3d::Body>, String> {
    let parts = native_render::sky_paint::surveyed();
    if parts.is_empty() {
        return Err("bodies \"survey\": the loaded sky offered no part named for a ring, planet or moon (a part named for one whose picture draws nothing is logged \"no paint for its body\")".into());
    }
    let (bodies, said) = sky_light::sky3d::bodies_from_survey(&parts);
    if bodies.is_empty() {
        return Err(format!("bodies \"survey\": the sky's parts read as no body ({})", said.join("; ")));
    }
    Ok(bodies)
}

/// The selection of preset `pick` (else the map's own) with `edits`, resolved
/// against the loaded sky's survey (`level_light::sky_selection::Plan`), and
/// the air the pick hands. `Err` naming why when the package has no such
/// preset, the preset cannot be drawn, or a part it requires is not in the
/// loaded sky: nothing is put in force.
#[cfg(feature = "gpu")]
fn selected_sky(
    pick: Option<&str>,
    edits: &[sky_light::selection::BodyEdit],
) -> Result<(level_light::sky_selection::Plan, Option<level_light::sky_preset_package::Hand>), String> {
    let dir = crate::native_map::checkout_path(level_light::sky_light_package::DIR);
    let presets = level_light::sky_preset_package::load_dir(&dir);
    let state = level_light::sky_light_package::state();
    let map = state["map"].as_str().unwrap_or_default().to_owned();
    let at = level_light::sky_preset_package::At { game: crate::sandbox::game_word(&map), slot: None };
    let plan = level_light::sky_selection::plan_at(&presets, &map, at, pick, edits)
        .map_err(|why| format!("preset: {why}"))?
        .ok_or_else(|| "preset: no preset is picked and none is this map's own".to_owned())?;
    let resolved = plan.resolve(&native_render::sky_paint::surveyed());
    if !resolved.complete() {
        return Err(format!("preset {:?} needs parts the loaded sky lacks ({})", plan.label, resolved.failures.join("; ")));
    }
    if resolved.bodies.is_empty() && plan.preset.far.is_empty() && !plan.preset.bodies.is_empty() {
        return Err(format!("preset {:?} draws no body on the loaded sky ({})", plan.label, resolved.said().join("; ")));
    }
    let hand = plan.hand();
    Ok((plan, hand))
}

#[cfg(all(test, feature = "gpu"))]
mod environment_tests {
    use super::environment_call;
    use serde_json::json;

    /// The state is process-global: one test holds it from start to end.
    #[test]
    fn the_environment_is_put_in_force_and_a_refusal_changes_nothing() {
        let was = (native_render::day_cycle::sky_3d(), sky_clouds::loaded());
        let initial_exposure = native_render::exposure::settings();
        let ring = json!({"kind": "ring"});
        let a = environment_call(&json!({"sky": "3d", "bodies": [ring], "clouds": {"coverage": 0.7}})).unwrap();
        let exposure = environment_call(&json!({"exposure": {"target": -3.5, "day_max": 0.75}})).unwrap();
        assert_eq!(exposure["exposure"]["target"], -3.5);
        assert_eq!(native_render::exposure::settings().day_max, 0.75);
        let invalid = json!({"sky":"original", "exposure": {"day_max": 2.0, "night_max": 1.0}});
        assert!(environment_call(&invalid).is_err());
        assert!(native_render::day_cycle::sky_3d());
        assert_eq!(native_render::exposure::settings().target, -3.5);
        native_render::exposure::set_settings(initial_exposure).unwrap();
        let compose = a["compose"].clone();
        assert!(compose["luts"].is_object() && compose["seen"].is_object(), "the compose report: {compose}");
        assert_eq!((&a["sky"], &a["bodies"], &a["clouds"]), (&json!("3d"), &json!(1), &json!(true)));
        assert!(native_render::day_cycle::sky_3d());
        let layer = sky_clouds::loaded().unwrap();
        assert!((layer.field("coverage").unwrap() - 0.7).abs() < 1e-6);
        // A bad cloud field: the valid sky beside it is not taken.
        let bad = environment_call(&json!({"sky": "original", "clouds": {"nope": 1.0}}));
        assert!(bad.is_err_and(|e| e.contains("nope")));
        assert!(native_render::day_cycle::sky_3d());
        assert!(environment_call(&json!({"sky": "flat"})).is_err());
        assert!(environment_call(&json!({"bogus": 1})).is_err());
        // `parts` round-trips: absent, the answer has no sky_parts; true, it
        // carries them and the far report; not a bool, refused.
        assert!(a.get("sky_parts").is_none());
        let with = environment_call(&json!({"parts": true})).unwrap();
        assert!(with["sky_parts"].is_array() && with["far"]["refusals"].is_array(), "{with}");
        assert!(environment_call(&json!({"parts": false})).unwrap().get("sky_parts").is_none());
        assert!(environment_call(&json!({"parts": "yes"})).is_err());
        // The held sky (`reset`): given alone; with no map loaded nothing is held.
        assert!(environment_call(&json!({"reset": true, "sky": "3d"})).is_err());
        assert!(environment_call(&json!({"reset": 1})).is_err());
        assert_eq!(environment_call(&json!({"reset": true})).unwrap()["held"], false);
        assert_eq!(environment_call(&json!({"sky": "3d"})).unwrap()["held"], false, "no map, no hold");
        // A selection is checked whole before any of it is put: a bodies list
        // beside a preset, a name that is not one, an edit that changes
        // nothing, and a sky switched with them all leave the sky as it was.
        for bad in [
            json!({"sky": "original", "bodies": [], "preset": "delta_halo"}),
            json!({"sky": "original", "preset": "Not A Name"}),
            json!({"sky": "original", "preset": "delta_halo", "edits": [{"kind": "moon"}]}),
        ] {
            assert!(environment_call(&bad).is_err(), "{bad}");
            assert!(native_render::day_cycle::sky_3d(), "a refusal changes nothing: {bad}");
        }
        // No sky loaded in the test: the survey reads nothing and says so.
        native_render::sky_paint::begin_survey();
        let none = environment_call(&json!({"bodies": "survey"}));
        assert!(none.is_err_and(|e| e.contains("survey")));
        let b = environment_call(&json!({"sky": "original", "bodies": [], "clouds": null})).unwrap();
        assert_eq!((&b["sky"], &b["bodies"], &b["clouds"]), (&json!("original"), &json!(0), &json!(false)));
        assert_eq!(b["compose"]["sky_3d"], false);
        native_render::day_cycle::set_sky_3d(was.0);
        sky_clouds::set(was.1);
    }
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
/// `light.skip<N>` and `light.others<N>` on first use. Each is read where a
/// light run records its draws (`native_render::light_toggles`).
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
    hub.declare_toggle_family(
        lights::OTHERS_PREFIX,
        "every pass of every light but one (its N; off: it draws alone)",
        lights::apply_others,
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
    let sources = sources.map(Arc::new);
    if let Some(locate) = sources.clone() {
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
        sources,
        vfs: vfs_for_meta,
        overlay: vfs::RawOverlay::global().clone(),
        spaces: SpacesCache::default(),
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
/// (`agent::hot::collision::QueuedActivation`), and the wake of objects near
/// changed live hulls (`world.instance.*`;
/// docs/apps/studio/realtime-edits.md, "Collision").
pub fn install_collision_activation(agent: &agent::Agent, calls: agent::sim::calls::Shared) {
    // The same calls wake the objects near live hulls that change
    // (`agent::sim::calls::Call::WakeNear`).
    agent.set_instance_wake(calls.clone());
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

/// The loaded map's [`Spaces`], read once per map source and scenario.
/// The source is kept (a host file without its generation lease), so a
/// rebuilt image or a new override copy is never taken for the one read.
#[derive(Default)]
pub struct SpacesCache {
    held: Option<(vfs::FileSource, u32, Spaces)>,
}

impl SpacesCache {
    /// The regions of the map `source` serves, for scenario `scenario`.
    /// `None` is a map the VFS serves no bytes for: "the loaded map's file
    /// is not found".
    pub fn get(&mut self, source: Option<vfs::FileSource>, scenario: u32) -> Result<&Spaces, String> {
        let source = unleased(source.ok_or("the loaded map's file is not found")?);
        let fresh = self.held.as_ref().is_none_or(|(s, sc, _)| *sc != scenario || !same_bytes(s, &source));
        if fresh {
            let map = crate::map_override::open_source(source.clone())
                .ok_or("the loaded map's bytes do not open as a map")?;
            self.held = Some((source, scenario, Spaces::of(&map)));
        }
        Ok(&self.held.as_ref().expect("set above").2)
    }
}

/// `source` without a host file's generation lease: the cache names the
/// bytes, it does not keep a displaced private copy alive.
fn unleased(source: vfs::FileSource) -> vfs::FileSource {
    let strip = |f: vfs::HostFile| vfs::HostFile { generation: None, ..f };
    match source {
        vfs::FileSource::Host(f) => vfs::FileSource::Host(strip(f)),
        vfs::FileSource::Spliced(vfs::SplicedFile { base: vfs::SpliceBase::Host(f), overlay }) => {
            vfs::FileSource::Spliced(vfs::SplicedFile { base: vfs::SpliceBase::Host(strip(f)), overlay })
        }
        other => other,
    }
}

/// Whether `a` and `b` serve the same bytes: a host region by its path and
/// extent, shared bytes (an image's reader, a rewrite's buffer or overlay)
/// by identity.
fn same_bytes(a: &vfs::FileSource, b: &vfs::FileSource) -> bool {
    use vfs::{FileSource as S, SpliceBase as B};
    let host = |a: &vfs::HostFile, b: &vfs::HostFile| a.path == b.path && a.offset == b.offset && a.len == b.len;
    let stream = |a: &vfs::StreamFile, b: &vfs::StreamFile| {
        Arc::ptr_eq(&a.reader, &b.reader) && a.offset == b.offset && a.len == b.len
    };
    match (a, b) {
        (S::Host(a), S::Host(b)) => host(a, b),
        (S::Memory(a), S::Memory(b)) => Arc::ptr_eq(a, b),
        (S::Stream(a), S::Stream(b)) => stream(a, b),
        (S::Spliced(a), S::Spliced(b)) => {
            Arc::ptr_eq(&a.overlay, &b.overlay)
                && match (&a.base, &b.base) {
                    (B::Host(a), B::Host(b)) => host(a, b),
                    (B::Stream(a), B::Stream(b)) => stream(a, b),
                    _ => false,
                }
        }
        _ => false,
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
///
/// The map's regions are read from the bytes the VFS serves at the cache
/// slot the game copied the level from (`map_override::active_map_bytes`,
/// the same source its tag names come from): a host file, an editor
/// override's file (Studio's per-launch `store-*` directory), or a store
/// level's image (a converted `halo1_`/`halo3_` level), which streams and has
/// no host file. Only a map the VFS serves no bytes for is unbacked
/// (`native_edits::set_unbacked`).
struct MetaGlue {
    sources: Option<Arc<MapSourceLocator>>,
    vfs: Option<Arc<Mutex<vfs::Vfs>>>,
    overlay: vfs::RawOverlay,
    spaces: SpacesCache,
}

impl MetaGlue {
    fn spaces(&mut self, g: &runtime::Guest) -> Result<&Spaces, String> {
        let locate = self.sources.as_ref().ok_or("the loaded map's file is not known")?;
        let source = locate(g);
        let scenario = hot_tags::index::index(g)?.scenario;
        self.spaces.get(source, scenario)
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
            Err(why) => {
                logging::warn!(
                    target: "hot_edits", "tag {:#010x}: not in the metadata overlay ({why}); native copies read the file's bytes",
                    n.tag
                );
                // The native refresh then applies nothing from the file
                // (`native_world_glue::refresh_world`).
                render_bridge::native_edits::set_unbacked(&why);
            }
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
/// * `pgcm`: refresh the Pogo chase camera from its selected tag,
///   keeping the last good settings if this edit is invalid.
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
        crate::pogo_camera_tag::GROUP => {
            let read = |at: u32, out: &mut [u8]| g.read_bytes(at, out, 1).is_ok();
            let tag = crate::map_tags::Entry { datum: n.tag, address: n.address, size: n.size };
            crate::pogo_camera_tag::written(&read, tag);
        }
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
