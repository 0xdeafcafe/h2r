//! `render.scene`'s source (docs/extensions/agent/agent-api.md): the frame step's
//! last sealed `FrameScene` (`render_bridge::scene_step`, docs/engine/frame-scene/frame-scene.md),
//! summarised per view (with its fog, water and post passes, slice 5),
//! with the stages its frame queued ([`note_sealed`]) and those that drew
//! nothing for work they had (`stalled`, `agent_proto_render::stalled_stages`),
//! and written whole as JSON on `dump`. The live mirror's `camera` layer reads
//! the same last sealed scene ([`install_cameras`]).

use std::collections::BTreeMap;
use std::sync::Mutex;

use agent_proto_render::{SceneLateRecord, ScenePostRecord, SceneReply, SceneViewRecord};
use frame_scene::{FrameScene, SceneId, ViewKind};

/// The last sealed frame's stages: its scene and each stage name's count.
static SEALED_STAGES: Mutex<Option<(SceneId, BTreeMap<String, u64>)>> = Mutex::new(None);

/// Counts the stages of a sealed frame by name, for `render.scene`'s
/// `frame_stage_*` counters and `stalled` (the render glue's seal).
pub fn note_sealed(scene: SceneId, names: impl IntoIterator<Item = &'static str>) {
    *SEALED_STAGES.lock().unwrap_or_else(|e| e.into_inner()) = Some((scene, stage_census(names)));
}

/// Stage names as `frame_stage_*` counters, with how many of each.
fn stage_census(names: impl IntoIterator<Item = &'static str>) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    for name in names {
        *out.entry(agent_proto_render::frame_stage_counter(name))
            .or_insert(0) += 1;
    }
    out
}

/// The census of `scene`'s frame as counters, with
/// `agent_proto_render::FRAME_STAGES_COUNTED`; none when the last sealed frame
/// is another scene's (or no frame has sealed).
fn sealed_stages(scene: SceneId) -> BTreeMap<String, u64> {
    let sealed = SEALED_STAGES.lock().unwrap_or_else(|e| e.into_inner());
    match sealed.as_ref() {
        Some((id, census)) if *id == scene => {
            let mut out = census.clone();
            out.insert(agent_proto_render::FRAME_STAGES_COUNTED.to_owned(), 1);
            out
        }
        _ => BTreeMap::new(),
    }
}

/// Registers the source with the agent.
pub fn install() {
    crate::render_agent::set_scene_source(source);
    crate::render_object::install();
    crate::render_particles::install();
    crate::render_sun_tiles::install();
    crate::render_sun_coverage::install();
    crate::render_cluster_glue::install();
    crate::render_pick::install();
    crate::render_lights::install();
    crate::render_flares::install();
    crate::render_first_person::install();
    crate::render_effects::install();
    crate::render_target::install();
}

/// The live mirror's `camera` layer (docs/apps/live-mirror/live-mirror.md,
/// "Cameras"): each view of the last sealed scene and the objects it drew.
/// The stream worker calls it; the sealed scene is a shared immutable
/// value, so the game thread does nothing for it.
pub fn install_cameras(agent: &agent::Agent) {
    agent.set_camera_source(std::sync::Arc::new(cameras));
}

fn cameras(out: &mut Vec<agent_proto::live::View>) -> Result<(), String> {
    if let Some(scene) = render_bridge::scene_step::last() {
        out.extend(scene.views.iter().map(|v| live_view(&scene, v)));
    }
    Ok(())
}

fn live_view(scene: &FrameScene, v: &frame_scene::View) -> agent_proto::live::View {
    // The order of agent_proto::live::VIEW_KINDS.
    let kind = match v.key.kind {
        ViewKind::Game => 0,
        ViewKind::Cinematic => 1,
        ViewKind::Alternate => 2,
        ViewKind::FirstPerson => 3,
    };
    let c = &v.camera;
    agent_proto::live::View {
        key: agent_proto::live::view_key(kind, v.key.player, v.key.view),
        scene_tick: scene.id.tick,
        position: c.position,
        forward: c.forward,
        up: c.up,
        fov: c.fov,
        near: c.near,
        far: c.far,
        viewport: c.viewport,
        cut: v.cut,
        drawn: scene.instances_of(v).iter().map(|i| i.key.0).collect(),
    }
}

fn counters() -> BTreeMap<String, u64> {
    let mut counts: BTreeMap<String, u64> = render_bridge::scene_step::counters()
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .chain(render_bridge::native_layers::counters())
        .chain(render_bridge::native_hud::kept::counters())
        .chain(render_bridge::native_targets::counters())
        .chain(render_bridge::native_flare_query::counters())
        .chain(render_bridge::native_flare_draw::counters())
        .chain(render_bridge::native_hud::walk::counters())
        .chain(render_bridge::native_hud::strings::counters())
        .chain(crate::hud_native::refusal_counters())
        .chain(render_bridge::native_sky::counters())
        .chain(render_bridge::native_first_person::counters())
        .chain(render_bridge::one_frame::hud_counters())
        .chain(render_bridge::one_frame::effect_counters())
        .chain(render_bridge::native_hud::loading::counters())
        .collect();
    #[cfg(feature = "gpu")]
    counts.extend(crate::native_post_glue::counters());
    counts
}

fn source(dump: bool) -> Result<SceneReply, String> {
    let counters = counters();
    let Some(scene) = render_bridge::scene_step::last() else {
        return Ok(SceneReply {
            counters,
            first_person_visibility_first_mismatch: render_bridge::native_lights::slot_visibility::first_mismatch(),
            atmosphere: atmosphere(),
            ..SceneReply::default()
        });
    };
    let mut reply = reply(&scene, counters);
    if dump {
        reply.dump = Some(write_dump(&scene)?);
    }
    Ok(reply)
}

/// The summary of `scene`.
fn reply(scene: &FrameScene, mut counters: BTreeMap<String, u64>) -> SceneReply {
    counters.extend(sealed_stages(scene.id));
    let mut reply = summary(scene, counters);
    reply.stalled = agent_proto_render::stalled_stages(&reply.views, &reply.counters);
    reply
}

fn summary(scene: &FrameScene, counters: BTreeMap<String, u64>) -> SceneReply {
    let hash = format!("{:016x}", frame_scene::summary_hash(scene));
    let private_frame = crate::render_agent::private_graph::last_stats().filter(|p| {
        p.map_epoch == scene.id.map_epoch && p.frame == scene.id.frame && p.tick == scene.id.tick && p.scene_hash == hash
    });
    let display_frame = crate::render_agent::private_graph::display_stats().filter(|p| {
        p.map_epoch == scene.id.map_epoch && p.frame == scene.id.frame && p.tick == scene.id.tick
    });
    SceneReply {
        display_frame,
        private_frame,
        sealed: true,
        map_epoch: scene.id.map_epoch as u32,
        frame: scene.id.frame,
        tick: scene.id.tick,
        hash,
        cut: scene.cut.names().into_iter().map(str::to_owned).collect(),
        views: scene
            .views
            .iter()
            .enumerate()
            .map(|(index, v)| {
                let gather = scene.cluster_gathers.get(index).and_then(Option::as_ref);
                let c = scene.counts(v);
                let d = scene.decorator_counts(v);
                SceneViewRecord {
                    key: v.key.to_string(),
                    cut: v.cut,
                    clusters: c.clusters,
                    visibility_clusters: gather.map(|g| g.visible.len() as u32),
                    structure_clusters: gather.map(|g| g.structure.len() as u32),
                    visibility_objects: gather.map(|g| g.objects.len() as u32),
                    visibility_source: gather.map(|g| g.source.name().to_owned()),
                    visibility_start: gather.and_then(|g| g.start),
                    eye_outside: gather.is_some_and(|g| g.eye_outside),
                    visibility_clusters_list: gather.map(|g| g.visible.clone()).unwrap_or_default(),
                    structure_cluster_total: gather.map(|g| g.total_clusters).filter(|&n| n != 0),
                    instances: c.instances,
                    parts: c.parts,
                    rows: c.rows,
                    lights: c.lights,
                    lights_candidates: c.lights_candidates,
                    lights_with_constants: c.lights_with_constants,
                    shadows: c.shadows,
                    light_layers: light_layers(scene, v),
                    layer_items: c.layers.iter().fold(BTreeMap::new(), |mut m, &(layer, items, _)| {
                        *m.entry(layer.to_string()).or_insert(0) += items;
                        m
                    }),
                    layer_remainder: c.layers.iter().map(|&(_, _, r)| r).sum(),
                    remainder: c.remainder,
                    part_flags: c.flagged.iter().map(|&(name, n)| (name.to_owned(), n)).collect(),
                    carried: BTreeMap::new(),
                    camera_use: BTreeMap::new(),
                    decorators: d.draws,
                    decorator_instances: d.instances,
                    decorator_remainder: d.remainder,
                    fog: v.fog.as_ref().map(|l| late(scene, l)),
                    water: v.water.as_ref().map(|l| late(scene, l)),
                    post: v.post.as_ref().map(|p| ScenePostRecord {
                        colour: p.colour,
                        late: p.late,
                        view_kind: p.view_kind,
                        screen_effects: p.screen_effects,
                        screen_effects_gated: p.screen_effects_gated,
                        colour_pass: p.colour_pass.is_some(),
                        effects: p.effects.len() as u32,
                        functions: p
                            .functions
                            .iter()
                            .map(|f| agent_proto_render::ScenePostFunction {
                                entry: f.entry,
                                datum: f.datum,
                                indices: f.indices,
                                inputs: f.inputs.map(f32::from_bits),
                                values: f.values.map(f32::from_bits),
                            })
                            .collect(),
                    }),
                }
            })
            .collect(),
        counters,
        stalled: Vec::new(),
        entries: None,
        carried: None,
        carried_census: None,
        carried_checkpoint: None,
        carried_activation: None,
        first_person_visibility_first_mismatch: render_bridge::native_lights::slot_visibility::first_mismatch(),
        dump: None,
        atmosphere: atmosphere(),
    }
}

/// The last game view's screen fog call (`render_bridge::native_fog_quad::last`).
fn atmosphere() -> Option<agent_proto_render::SceneAtmosphere> {
    render_bridge::native_fog_quad::last().map(|a| agent_proto_render::SceneAtmosphere {
        calls: a.calls,
        setup: a.setup.to_owned(),
        mode: a.mode,
        density: a.density,
        colour: a.colour,
        near: a.near,
        far: a.far,
        clip_far: a.clip_far,
        ramp: a.ramp,
        placed: a.placed,
    })
}

/// A late layer's summary (docs/engine/frame-scene/frame-scene.md, slice 5).
fn late(scene: &FrameScene, layer: &frame_scene::LateLayer) -> SceneLateRecord {
    let c = scene.late_counts(layer);
    SceneLateRecord {
        draws: c.draws,
        items: c.items,
        materials: c.materials,
        parts: c.parts,
        drawn: c.drawn,
        kept: c.kept,
        device_words: c.device_words,
    }
}

/// The view's lights by each layer their passes draw.
fn light_layers(scene: &FrameScene, view: &frame_scene::View) -> BTreeMap<String, u32> {
    let mut out = BTreeMap::new();
    for light in scene.lights_of(view) {
        for step in scene.steps_of(light).iter().filter(|s| s.draws) {
            *out.entry(step.layer.to_string()).or_insert(0) += 1;
        }
    }
    out
}

/// An instance with no part in the dump says why (`no_parts`): the object
/// stage's cause for it, from the ledger page of this scene's frame
/// (`render_bridge::object_ledger`); `render.object` says the same by stage.
fn note_no_parts(scene: &FrameScene, dump: &mut serde_json::Value) {
    let Some((id, page)) = render_bridge::object_ledger::sealed() else { return };
    if id != scene.id {
        return;
    }
    let Some(instances) = dump.get_mut("instances").and_then(|i| i.as_array_mut()) else { return };
    for view in &scene.views {
        let key = view.key.to_string();
        for i in view.instances.start..view.instances.end {
            let Some(instance) = scene.instances.get(i as usize) else { continue };
            if instance.parts.start != instance.parts.end {
                continue;
            }
            let why = render_bridge::object_ledger::no_parts_reason(&page, &key, instance.key.0)
                .or_else(|| {
                    page.views.get(&key).and_then(|p| p.draws.get(&instance.key.0)).map(|_| {
                        "the object stage made the instance with no opaque part and left no other cause".to_owned()
                    })
                });
            if let (Some(why), Some(row)) = (why, instances.get_mut(i as usize)) {
                row["no_parts"] = serde_json::Value::String(why);
            }
        }
    }
}

fn write_dump(scene: &FrameScene) -> Result<String, String> {
    let dir = agent_proto::cache_dir().join("scenes");
    std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    let path = dir.join(format!("scene-{}-{}.json", scene.id.frame, scene.id.tick));
    let mut value = serde_json::to_value(scene).map_err(|e| format!("scene to JSON: {e}"))?;
    note_no_parts(scene, &mut value);
    let json = serde_json::to_vec(&value).map_err(|e| format!("scene to JSON: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("writing {}: {e}", path.display()))?;
    Ok(path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_scene::{
        InstanceInput, InstanceKey, ItemKey, LayerItem, LayerOwner, LayerPass, LightStep,
        LightTarget, NodeMatrix, PartFlags, RenderCamera, SceneBuilder, SceneId, SceneLight, Stamp,
        ViewKey, ViewKind,
    };

    /// The frame's stage census reaches the reply only for its own scene,
    /// and a stage its views gave work that queued nothing is `stalled`.
    #[test]
    fn the_sealed_frames_stages_name_what_stalled() {
        let mut b = SceneBuilder::default();
        let id = SceneId {
            map_epoch: 5,
            frame: 31,
            tick: 900,
        };
        b.begin(id);
        let camera = RenderCamera {
            position: [0.0; 3],
            forward: [0.0, 1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        };
        b.open_view(
            ViewKey {
                kind: ViewKind::Game,
                player: 0,
                view: 0,
            },
            camera,
        )
        .unwrap();
        b.set_clusters(vec![1, 2, 3]).unwrap();
        let scene = b.seal(Stamp::default()).unwrap();

        note_sealed(SceneId { frame: 30, ..id }, ["world"]);
        let other = reply(&scene, BTreeMap::new());
        assert!(
            !other
                .counters
                .contains_key(agent_proto_render::FRAME_STAGES_COUNTED),
            "another frame's census"
        );
        assert!(other.stalled.is_empty());

        note_sealed(id, ["objects", "post: glow", "objects"]);
        let r = reply(&scene, BTreeMap::new());
        assert_eq!(r.counters[agent_proto_render::FRAME_STAGES_COUNTED], 1);
        assert_eq!(r.counters["frame_stage_objects"], 2);
        assert_eq!(r.counters["frame_stage_post__glow"], 1);
        assert_eq!(
            r.stalled,
            ["world"],
            "the view's clusters drew no world stage"
        );
        note_sealed(id, ["world"]);
        assert!(reply(&scene, BTreeMap::new()).stalled.is_empty());
    }
    #[test]
    fn the_camera_layer_takes_each_views_camera_and_drawn_handles() {
        let mut b = SceneBuilder::default();
        b.begin(SceneId {
            map_epoch: 2,
            frame: 9,
            tick: 77,
        });
        let camera = RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [0.0, 1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        };
        b.open_view(
            ViewKey {
                kind: ViewKind::FirstPerson,
                player: 1,
                view: 2,
            },
            camera,
        )
        .unwrap();
        let nodes = [NodeMatrix::IDENTITY];
        for key in [0x0001_0005, 0x0002_0009] {
            b.push_instance(InstanceInput {
                key: InstanceKey(key),
                definition: 1,
                model: 2,
                nodes: &nodes,
                sphere: ([0.0; 3], 1.0),
                lighting: None,
                defaults: None,
            })
            .unwrap();
        }
        let scene = b.seal(Stamp::default()).unwrap();
        let view = live_view(&scene, &scene.views[0]);
        assert_eq!(view.name(), "first_person:1:2");
        assert_eq!(view.scene_tick, 77);
        assert_eq!(
            (view.position, view.forward, view.up),
            (camera.position, camera.forward, camera.up)
        );
        assert_eq!(
            (view.fov, view.near, view.far, view.viewport),
            (camera.fov, camera.near, camera.far, camera.viewport)
        );
        assert_eq!(view.cut, scene.views[0].cut);
        assert_eq!(view.drawn, [0x0001_0005, 0x0002_0009]);
    }

    #[test]
    fn a_dump_says_why_an_instance_has_no_parts() {
        use render_bridge::object_ledger::{self as ledger, DrawNote, Instanced};
        let id = SceneId { map_epoch: 5, frame: 2, tick: 8 };
        let mut b = SceneBuilder::default();
        b.begin(id);
        let camera = RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.0,
        };
        b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera).unwrap();
        let nodes = [NodeMatrix::IDENTITY];
        let mut push = |handle| {
            b.push_instance(InstanceInput {
                key: InstanceKey(handle),
                definition: 1,
                model: 2,
                nodes: &nodes,
                sphere: ([0.0; 3], 1.0),
                lighting: None,
                defaults: None,
            })
            .unwrap()
        };
        push(0xe3d1_0162);
        push(0xe3d0_0161);
        // Neither instance has a part; only the first was noted by the stage.
        let scene = b.seal(Stamp::default()).unwrap();

        ledger::clear();
        ledger::begin();
        let none = Instanced { model: 2, sections: 1, parts: 2, elsewhere: 2, ..Default::default() };
        ledger::note_draw("game:0:0", 0xe3d1_0162, DrawNote::Instanced(none));
        ledger::seal(id);
        let mut dump = serde_json::to_value(&*scene).unwrap();
        note_no_parts(&scene, &mut dump);
        let why = dump["instances"][0]["no_parts"].as_str().expect("a reason on the bare instance");
        assert!(why.contains("draw only in layers another stage owns"), "{why}");
        // An instance the object stage never noted keeps no reason it cannot give.
        assert!(dump["instances"][1].get("no_parts").is_none(), "{}", dump["instances"][1]);

        // Another frame's page is not this scene's.
        ledger::begin();
        ledger::seal(SceneId { frame: 3, ..id });
        let mut other = serde_json::to_value(&*scene).unwrap();
        note_no_parts(&scene, &mut other);
        assert!(other["instances"][0].get("no_parts").is_none());
        ledger::clear();
    }

    #[test]
    fn a_scene_summarises_per_view() {
        let mut b = SceneBuilder::default();
        b.begin(SceneId { map_epoch: 3, frame: 40, tick: 12 });
        let camera = RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.0,
        };
        b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera).unwrap();
        b.set_clusters([1, 2]).unwrap();
        b.set_cluster_gather(frame_scene::scene::ClusterGather {
            mode: 0, visible: vec![1, 2, 3, 4], structure: vec![3, 1, 2],
            objects: vec![0x0001_0005], source: frame_scene::VisibilitySource::Rust, start: None, eye_outside: false, total_clusters: 0,
        }).unwrap();
        let nodes = [NodeMatrix::IDENTITY];
        let i = b
            .push_instance(InstanceInput {
                key: InstanceKey(5),
                definition: 1,
                model: 2,
                nodes: &nodes,
                sphere: ([0.0; 3], 1.0),
                lighting: None,
                defaults: None,
            })
            .unwrap();
        let key = ItemKey { record: 1, shader: 2, section: 0, part: 0, implementation: 0 };
        b.push_part(i, 4, key, 3, &[[0.0; 4]; 3]).unwrap();
        b.push_part_flagged(i, 5, key, 3, PartFlags::STENCIL_MARK, None, &[[0.0; 4]; 3]).unwrap();
        b.add_remainder(1).unwrap();
        let step = |layer| LightStep { layer, stencil: Some(0), target: LightTarget::View, draws: true };
        let light = |handle, flags| SceneLight {
            handle, definition: 9, flags, definition_flags: 0, additional_casters: false, steps: 0..0, ..Default::default()
        };
        b.push_light(light(1, 4), &[step(11), step(12)]).unwrap();
        b.push_light(light(2, 0), &[step(12)]).unwrap();
        b.push_layer(LayerPass { layer: 5, stencil_off: false, texaccum: false, items: 0..0, remainder: 0, inputs: Default::default() }).unwrap();
        let world = LayerItem {
            slot: 0, key, level: 0, pass: 0, owner: LayerOwner::Cluster(3), model: u32::MAX, rows: 0..0, lighting: None,
            flags: frame_scene::PartFlags::NONE, subparts: None, refusal: None, prt: None,
        };
        b.push_layer_item(world.clone(), &[]).unwrap();
        b.push_layer_item(LayerItem { slot: 1, ..world }, &[]).unwrap();
        b.add_layer_remainder(1).unwrap();
        let decorator = frame_scene::DecoratorDraw {
            slot: 6, layer: 3, set: 1, shader: 2, variant: 0, pass: 0, argument: 0, lod_constant: [0.0; 4],
            sphere: [0.0, 0.0, 0.0, f32::INFINITY], instances: 0..0,
        };
        let instance = frame_scene::DecoratorInstance { index: 0, model: 0, first_index: 0, index_count: 3, registers: [[0.0; 4]; 5] };
        b.push_decorator(decorator, &[instance, instance]).unwrap();
        b.add_decorator_remainder(1).unwrap();
        let key = ViewKey { kind: ViewKind::Game, player: 0, view: 0 };
        let parts = [frame_scene::LatePart { owner: frame_scene::Owner::Cluster(3), part: 0 }];
        let device = [Some(1), Some(3), Some(0), Some(0), Some(0), Some(0), None];
        b.set_late(key, 16, frame_scene::LateInput { draws: true, device, items: Some(4), materials: &[], parts: &parts }).unwrap();
        b.late_drawn(key, 16).unwrap();
        b.set_post(key, frame_scene::PostParams {
            colour: true, late: false, view_kind: 1, screen_effects: 1, screen_effects_gated: true, colour_pass: None, effects: 0..0, functions: Vec::new(),
        })
        .unwrap();
        b.post_colour(key, [0; 7]).unwrap();
        let scene = b.seal(Stamp::default()).unwrap();
        let r = reply(&scene, BTreeMap::new());
        assert!(r.sealed);
        assert_eq!((r.map_epoch, r.frame, r.tick), (3, 40, 12));
        assert_eq!(r.hash.len(), 16);
        let v = &r.views[0];
        assert_eq!(v.key, "game:0:0");
        assert_eq!((v.clusters, v.instances, v.parts, v.rows, v.remainder), (2, 1, 2, 6, 1));
        assert_eq!((v.visibility_clusters, v.structure_clusters), (Some(4), Some(3)));
        assert_eq!((v.visibility_objects, v.visibility_source.as_deref()), (Some(1), Some("rust")));
        let dump = serde_json::to_value(&*scene).unwrap();
        assert_eq!(dump["cluster_gathers"][0]["structure"], serde_json::json!([3, 1, 2]));
        assert_eq!((v.lights, v.shadows), (2, 1));
        assert_eq!((v.lights_candidates, v.lights_with_constants), (2, 0));
        assert_eq!(v.light_layers, BTreeMap::from([("11".to_owned(), 1), ("12".to_owned(), 2)]));
        assert_eq!((v.layer_items.clone(), v.layer_remainder), (BTreeMap::from([("5".to_owned(), 2)]), 1));
        assert_eq!(v.part_flags, BTreeMap::from([("stencil_mark".to_owned(), 1)]));
        assert_eq!((v.decorators, v.decorator_instances, v.decorator_remainder), (1, 2, 1));
        let fog = v.fog.expect("the fog ran");
        assert_eq!((fog.draws, fog.items, fog.parts, fog.drawn, fog.kept, fog.device_words), (true, 4, 1, true, 3, 6));
        assert!(v.water.is_none(), "the water did not run");
        let post = v.post.as_ref().expect("the post passes ran");
        assert_eq!((post.colour, post.colour_pass, post.effects, post.view_kind), (true, true, 0, 1));
        assert!(serde_json::to_string(&*scene).unwrap().contains("\"slot\":4"));
        assert!(r.carried.is_none() && v.carried.is_empty(), "no sink, no carried part");
    }
}
