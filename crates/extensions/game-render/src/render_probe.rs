//! What the agent's `render.stats` reads (crates/extensions/agent's `render`): the
//! frame owner's display-rate loop and the frame-stats window. Each reads as
//! `null` (or is absent) when it isn't running. [`frame`] is the producer of
//! `render.frame` and of `display_frame`.

use serde_json::{Value, json};

#[cfg(feature = "gpu")]
pub mod frame;
#[cfg(feature = "gpu")]
pub mod gpu;

#[cfg(feature = "gpu")]
/// The frame owner's display-rate loop
/// (`native_render::frame_graph::display_rate`): `render.stats`'
/// `display_rate`.
fn display_rate() -> Option<agent_proto_render::DisplayRateStats> {
    native_render::frame_graph::display_rate::stats().map(display_rate_of)
}

#[cfg(feature = "gpu")]
fn display_rate_of(s: native_render::frame_graph::display_rate::DisplayRateStats) -> agent_proto_render::DisplayRateStats {
    let f = s.frames;
    agent_proto_render::DisplayRateStats {
        rate_hz: f.rate_hz,
        shown_hz: f.shown_hz,
        capped: f.capped,
        swaps: f.swaps,
        blended: f.blended,
        swap_blends: f.swap_blends,
        between_newest: f.between_newest,
        failed: f.failed,
        resets: f.resets,
        avg_cost_us: f.avg_cost_us,
        marks_moved: s.marks_moved,
        marks_held: s.marks_held,
        head_moved: s.head_moved,
        objects_blended: s.objects_blended,
        objects_snapped: s.objects_snapped,
        parts_blended: s.parts_blended,
        parts_snapped: s.parts_snapped,
        native_parts_blended: s.native_parts_blended,
        native_parts_snapped: s.native_parts_snapped,
        native_parts_unmatched: s.native_parts_unmatched,
        lights_blended: s.lights_blended,
    }
}

#[cfg(feature = "gpu")]
/// Effects, particle systems and lens flares since the start
/// (`render.stats`' `effects`; docs/engine/native-render/objects/native-particles.md).
fn effects() -> Option<agent_proto_render::EffectStats> {
    let updates: std::collections::BTreeMap<String, u64> = render_bridge::one_frame::effect_counters().into_iter().collect();
    let live = native_render::particle_set::published()
        .map_or(0, |set| set.systems.iter().filter(|s| !s.births.is_empty()).count() as u64);
    Some(effect_stats_of(
        &updates,
        live,
        render_bridge::native_particle_walk::stats(),
        native_render::frame_graph::particles::stats(),
        render_bridge::flare_pass::stats(),
    ))
}

#[cfg(feature = "gpu")]
/// The wire shape of the effects' counts: `updates` the one frame's
/// `scene_effect_*` counters, `live` the systems with births in the set
/// last published.
fn effect_stats_of(
    updates: &std::collections::BTreeMap<String, u64>,
    live: u64,
    walks: render_bridge::native_particle_walk::WalkStats,
    stage: native_render::frame_graph::particles::StageStats,
    flares: render_bridge::flare_pass::PassStats,
) -> agent_proto_render::EffectStats {
    let update = |name: &str| updates.get(name).copied().unwrap_or(0);
    let skipped = [("capacity", stage.capacity), ("sprites", stage.sprites), ("no_camera", stage.no_camera)]
        .into_iter()
        .filter(|&(_, n)| n != 0)
        .map(|(name, n)| (name.to_owned(), n))
        .collect();
    agent_proto_render::EffectStats {
        views: update("scene_effect_views"),
        systems: update("scene_effect_systems"),
        unseen: update("scene_effect_unseen"),
        system_updates: update("scene_effect_system_updates"),
        stopped: update("scene_effect_stopped"),
        sorted_draws: update("scene_effect_sorted_draws"),
        layer_items: update("scene_effect_layer_items"),
        particles: agent_proto_render::EffectParticleStats {
            live,
            walks: walks.taken,
            births: walks.particles,
            refused: walks.refused,
            drawn: stage.drawn,
            skipped,
            made: stage.made,
            reused: stage.reused,
            record_us: stage.record_us,
            commands_us: stage.commands_us,
        },
        flares: agent_proto_render::EffectFlareStats {
            passes: flares.passes,
            lenses: flares.lenses,
            reflections: flares.reflections,
        },
    }
}

/// The frame-stats window's per-frame means of the render counters
/// (`profile.counters` has the rest).
fn counters() -> Option<Value> {
    timeline::phase::window_summary().as_ref().map(render_counters)
}

fn render_counters(summary: &timeline::phase::Summary) -> Value {
    let mut counters = serde_json::Map::new();
    counters.insert("line".into(), json!(summary.short_line()));
    for (index, label) in timeline::phase::counter_columns() {
        let mean = summary.count_mean[index];
        if label == "shadow_walk_layers"
            || label.starts_with("native_ui_overlay_")
            || label.starts_with("native_ui_loading_")
            || (label.starts_with("native_scene_lists_")
                && (mean != 0.0 || label.ends_with("_native") || label.ends_with("_fallback"))) {
            counters.insert(label.into(), json!(mean));
        }
    }
    Value::Object(counters)
}

/// What the headset's culls rejected (`native_render::vr_cull`):
/// `render.stats`' `vr_cull`.
#[cfg(feature = "gpu")]
fn vr_cull() -> Option<agent_proto_render::VrCullStats> {
    let c = native_render::vr_cull::counts();
    Some(agent_proto_render::VrCullStats {
        draws: c.draws,
        head_over_ceiling: c.head_over_ceiling,
        gathers: c.gathers,
        clusters_found: c.clusters_found,
        clusters_dropped: c.clusters_dropped,
        windows_dropped: c.windows_dropped,
        parts_seen: c.parts_seen,
        parts_rejected: c.parts_rejected,
        objects_seen: c.objects_seen,
        objects_culled: c.objects_culled,
        objects_list_full: c.objects_list_full,
    })
}

/// The UI's layout now (`render.stats`'s `ui`): the window, the menu's
/// fit, how the HUD's corners anchor and the glyph pages' density.
fn ui_stats() -> Option<agent_proto_render::UiStats> {
    let report = crate::render_aspect::layout_report()?;
    let (atlas_scale, atlas_page) = crate::hud_overlay::atlas_state();
    Some(ui_stats_of(report, atlas_scale, atlas_page))
}

/// The report's wire shape ([`agent_proto_render::UiStats`]).
fn ui_stats_of(
    ((w, h), [sx, sy, ox, oy], pinned): ((u32, u32), [f32; 4], bool),
    atlas_scale: u32,
    atlas_page: u32,
) -> agent_proto_render::UiStats {
    agent_proto_render::UiStats {
        output: [w, h],
        scale: [sx, sy],
        offset: [ox, oy],
        anchor: if pinned { "pinned".into() } else { "centered".into() },
        atlas_scale,
        atlas_page,
    }
}

pub fn sources() -> crate::render_agent::RenderSources {
    crate::render_agent::RenderSources {
        #[cfg(feature = "gpu")]
        display_rate: Box::new(display_rate),
        #[cfg(not(feature = "gpu"))]
        display_rate: Box::new(|| None),
        ui: Box::new(ui_stats),
        #[cfg(feature = "gpu")]
        effects: Box::new(effects),
        #[cfg(not(feature = "gpu"))]
        effects: Box::new(|| None),
        counters: Box::new(counters),
        #[cfg(feature = "gpu")]
        vr_cull: Box::new(vr_cull),
        #[cfg(not(feature = "gpu"))]
        vr_cull: Box::new(|| None),
        water: Box::new(water),
        #[cfg(feature = "gpu")]
        uploads: Box::new(uploads),
        #[cfg(not(feature = "gpu"))]
        uploads: Box::new(|| None),
        #[cfg(feature = "gpu")]
        targets: Box::new(targets),
        #[cfg(not(feature = "gpu"))]
        targets: Box::new(|| None),
        #[cfg(feature = "gpu")]
        reflections: Box::new(reflections),
        #[cfg(not(feature = "gpu"))]
        reflections: Box::new(|| None),
    }
}

#[cfg(feature = "gpu")]
/// The live reflections' probes and marked draws
/// (`native_render::frame_graph::{probe, reflections}`): `render.stats`'
/// `reflections`, absent before the first display frame.
fn reflections() -> Option<agent_proto_render::ReflectionStats> {
    use native_render::frame_graph::{probe, reflections};
    probe::stats().map(|probes| reflections_of(probes, reflections::marked_draws()))
}

#[cfg(feature = "gpu")]
fn reflections_of(
    probes: Vec<native_render::frame_graph::probe::ProbeStats>,
    marked: native_render::frame_graph::reflections::MarkedDraws,
) -> agent_proto_render::ReflectionStats {
    agent_proto_render::ReflectionStats {
        probes: probes
            .into_iter()
            .map(|p| agent_proto_render::ReflectionProbeStats {
                view: p.view,
                centre: p.centre,
                faces_drawn: p.faces_drawn,
                whole: p.whole,
                age_frames: p.age_frames,
                objects: p.objects,
                stage_draws: p.stage_draws.iter().map(|(n, d)| (n.to_string(), *d)).collect(),
            })
            .collect(),
        marked_draws: agent_proto_render::MarkedDrawStats { probe: marked.probe, mirror: marked.mirror, cube: marked.cube },
    }
}

#[cfg(feature = "gpu")]
/// The upload rings' queue writes since the start (`gfx::ring::flushed`):
/// `render.stats`' `uploads`.
fn uploads() -> Option<agent_proto_render::UploadStats> {
    let (writes, bytes) = gfx::ring::flushed();
    Some(agent_proto_render::UploadStats { writes, bytes })
}

#[cfg(feature = "gpu")]
/// The renderer's live targets by kind (`native_render::target_stats`):
/// `render.stats`' `targets`.
fn targets() -> Option<std::collections::BTreeMap<String, agent_proto_render::TargetKindStats>> {
    native_render::target_stats::snapshot().map(|t| {
        t.into_iter()
            .map(|(k, v)| (k.to_string(), agent_proto_render::TargetKindStats { count: v.count, bytes: v.bytes }))
            .collect()
    })
}

/// The water's counts (`render_bridge::water_stats`): `render.stats`'
/// `water`.
fn water() -> Option<agent_proto_render::WaterStats> {
    render_bridge::water_stats::snapshot().map(water_of)
}

fn water_of(c: render_bridge::water_stats::WaterCounts) -> agent_proto_render::WaterStats {
    agent_proto_render::WaterStats { found: c.found, drawn: c.drawn, refused: c.refused }
}

#[cfg(test)]
mod water_tests {
    use super::*;

    /// The three tables reach the wire field for field.
    #[test]
    fn the_water_counts_reach_the_wire() {
        let mut c = render_bridge::water_stats::WaterCounts::default();
        c.found.insert("oceans".into(), 1);
        c.found.insert("edge_parts".into(), 12);
        c.drawn.insert("oceans".into(), 30);
        c.refused.insert("ocean_occluded".into(), 4);
        c.refused.insert("ocean_gap:water ocean: program".into(), 2);
        let v = serde_json::to_value(water_of(c)).unwrap();
        assert_eq!(v["found"]["oceans"], 1);
        assert_eq!(v["found"]["edge_parts"], 12);
        assert_eq!(v["drawn"]["oceans"], 30);
        assert_eq!(v["refused"]["ocean_occluded"], 4);
        assert_eq!(v["refused"]["ocean_gap:water ocean: program"], 2);
    }
}

#[cfg(all(test, feature = "gpu"))]
mod tests {
    use super::*;

    /// The probes and the marked draws reach the wire field for field.
    #[test]
    fn the_reflection_counters_reach_the_wire() {
        let probe = native_render::frame_graph::probe::ProbeStats {
            view: 1,
            centre: [1.0, 2.0, 3.0],
            faces_drawn: 10,
            whole: true,
            age_frames: 3,
            objects: 0,
            stage_draws: vec![("world", 4), ("sky", 0)],
        };
        let marked = native_render::frame_graph::reflections::MarkedDraws { probe: 7, mirror: 2, cube: 5 };
        let v = serde_json::to_value(reflections_of(vec![probe], marked)).unwrap();
        assert_eq!(v["probes"][0]["view"], 1);
        assert_eq!(v["probes"][0]["centre"], json!([1.0, 2.0, 3.0]));
        assert_eq!(v["probes"][0]["stage_draws"], json!({"world": 4, "sky": 0}));
        assert_eq!((&v["probes"][0]["faces_drawn"], &v["probes"][0]["whole"], &v["probes"][0]["age_frames"]), (&json!(10), &json!(true), &json!(3)));
        assert_eq!((&v["marked_draws"]["probe"], &v["marked_draws"]["mirror"], &v["marked_draws"]["cube"]), (&json!(7), &json!(2), &json!(5)));
    }

    #[test]
    fn the_effects_report_is_the_wire_shape() {
        let updates = [
            ("scene_effect_views".to_owned(), 3),
            ("scene_effect_systems".to_owned(), 12),
            ("scene_effect_unseen".to_owned(), 4),
            ("scene_effect_system_updates".to_owned(), 8),
            ("scene_effect_sorted_draws".to_owned(), 6),
            ("scene_effect_layer_items".to_owned(), 1),
        ]
            .into_iter()
            .collect();
        let mut walks = render_bridge::native_particle_walk::WalkStats { taken: 5, particles: 40, ..Default::default() };
        walks.refused.insert("orientation_2".into(), 2);
        let stage = native_render::frame_graph::particles::StageStats { views: 5, drawn: 4, sprites: 1, made: 1, reused: 3, record_us: 90, commands_us: 40, ..Default::default() };
        let flares = render_bridge::flare_pass::PassStats { passes: 3, lenses: 2, reflections: 6 };
        let e = effect_stats_of(&updates, 2, walks, stage, flares);
        assert_eq!((e.views, e.systems, e.unseen, e.system_updates, e.stopped), (3, 12, 4, 8, 0), "a counter not reported is 0");
        assert_eq!((e.sorted_draws, e.layer_items), (6, 1));
        assert_eq!((e.particles.live, e.particles.walks, e.particles.births, e.particles.drawn), (2, 5, 40, 4));
        assert_eq!(e.particles.refused.get("orientation_2"), Some(&2));
        let skipped: Vec<_> = e.particles.skipped.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        assert_eq!(skipped, [("sprites", 1)], "zero causes are left out");
        assert_eq!((e.particles.made, e.particles.reused, e.particles.record_us, e.particles.commands_us), (1, 3, 90, 40));
        assert_eq!((e.flares.passes, e.flares.lenses, e.flares.reflections), (3, 2, 6));
    }

    #[test]
    fn the_ui_report_is_the_wire_shape() {
        // 16:9: the safe area's fit with the HUD's corners pinned, the
        // pages rasterised at the display's density.
        let v = ui_stats_of(((1920, 1080), [0.75, 1.0, 80.0, 0.0], true), 3, 2048);
        assert_eq!(v.output, [1920, 1080]);
        assert_eq!((v.scale, v.offset), ([0.75, 1.0], [80.0, 0.0]));
        assert_eq!(v.anchor, "pinned");
        assert_eq!((v.atlas_scale, v.atlas_page), (3, 2048));
        // A 4:3 window: identity, centered corners, no atlas yet.
        let v = ui_stats_of(((640, 480), [1.0, 1.0, 0.0, 0.0], false), 0, 0);
        assert_eq!(v.scale, [1.0, 1.0]);
        assert_eq!(v.anchor, "centered");
        assert_eq!((v.atlas_scale, v.atlas_page), (0, 0));
    }

    #[test]
    fn render_stats_exposes_shadow_stage_means() {
        use timeline::phase::{FrameSample, Summary, counter_columns};
        let mut first = FrameSample::default();
        for (index, name) in counter_columns() {
            first.counts[index] = match name {
                "native_scene_lists_object_shadow_caster_native" => 4,
                "native_ui_overlay_items" => 6,
                "native_ui_overlay_batches" => 2,
                "native_ui_loading_frames" => 4,
                _ => 0,
            };
        }
        let frames = [first, FrameSample::default()];
        let counters = render_counters(&Summary::of(frames.iter()).unwrap());
        assert_eq!(counters["native_scene_lists_object_shadow_caster_native"], 2.0);
        for gone in ["fallback", "residency"] {
            let column = format!("native_scene_lists_object_shadow_caster_{gone}");
            assert!(counters.get(&column).is_none(), "{column}: the guest-fallback result columns are gone");
        }
        assert_eq!(counters["shadow_walk_layers"], 0.0);
        assert_eq!(counters["native_ui_overlay_items"], 3.0);
        assert_eq!(counters["native_ui_overlay_batches"], 1.0);
        assert_eq!(counters["native_ui_loading_frames"], 2.0, "the loading screen's counters reach render.scene");
        assert_eq!(counters["native_ui_loading_skipped_inactive"], 0.0, "zero or not");
        assert_eq!(counters["native_ui_loading_outside_frames"], 0.0, "zero or not");
        assert_eq!(counters["native_ui_overlay_refused_texture"], 0.0, "every overlay counter, zero or not");
        assert!(counters.get("native_ui_items").is_none(), "the guest-draw UI counters stay in profile.counters");
    }

    #[test]
    fn the_display_rate_reaches_the_wire_field_for_field() {
        use frame_scene::display::DisplayStats;
        use native_render::frame_graph::display_rate::DisplayRateStats;
        let v = display_rate_of(DisplayRateStats {
            frames: DisplayStats { rate_hz: 120, shown_hz: 60, capped: true, swaps: 9, blended: 7, swap_blends: 3, between_newest: 2, failed: 1, resets: 4, avg_cost_us: 850 },
            marks_moved: 11,
            marks_held: 2,
            head_moved: 3,
            objects_blended: 21,
            objects_snapped: 5,
            parts_blended: 40,
            parts_snapped: 6,
            native_parts_blended: 15,
            native_parts_snapped: 3,
            native_parts_unmatched: 2,
            lights_blended: 8,
        });
        let v = serde_json::to_value(v).unwrap();
        assert_eq!(v["rate_hz"], 120);
        assert_eq!(v["shown_hz"], 60);
        assert_eq!(v["capped"], true);
        assert_eq!((&v["swaps"], &v["blended"], &v["swap_blends"]), (&json!(9), &json!(7), &json!(3)));
        assert_eq!((&v["between_newest"], &v["failed"], &v["resets"]), (&json!(2), &json!(1), &json!(4)));
        assert_eq!(v["avg_cost_us"], 850);
        assert_eq!((&v["marks_moved"], &v["marks_held"], &v["head_moved"]), (&json!(11), &json!(2), &json!(3)));
        assert_eq!((&v["objects_blended"], &v["objects_snapped"]), (&json!(21), &json!(5)));
        assert_eq!((&v["parts_blended"], &v["parts_snapped"], &v["lights_blended"]), (&json!(40), &json!(6), &json!(8)));
        assert_eq!(v["native_parts_blended"], 15);
        assert_eq!(v["native_parts_snapped"], 3);
        assert_eq!(v["native_parts_unmatched"], 2);
    }
}
