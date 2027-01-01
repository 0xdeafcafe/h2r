//! `render.object`'s source (docs/extensions/agent/agent-api-render-checks.md,
//! "render.object"): one object's path through the native gather at the last
//! sealed frame, stage by stage. The guest's state is read now; the gather's
//! verdicts are the sealed frame's page of `render_bridge::object_ledger`.

use agent_proto_render::object_stage as stage;
use agent_proto_render::{RenderObject, RenderObjectGpu, RenderObjectGpuDraw, RenderObjectStage};
use frame_scene::{FrameScene, ViewKey, ViewKind};
use guest_layout::GuestMemory;
use render_bridge::native_scene_lists::{ObjectFacts, SCENE_LIGHT_WORDS, object_facts};
use render_bridge::object_ledger::{self, DrawNote, GatherNote, Page, ViewPage};
use render_bridge::object_ledger::Rejected;
use serde_json::{Value, json};

use crate::render_object_shaders::ShaderFacts;

/// Registers the source with the agent.
pub fn install() {
    crate::render_agent::set_object_source(source);
}

fn source(m: &mut dyn GuestMemory, handle: u32, view: Option<&str>) -> Result<RenderObject, String> {
    let scene = render_bridge::scene_step::last().ok_or("no scene has sealed yet")?;
    let page = object_ledger::sealed().filter(|(id, _)| *id == scene.id).map(|(_, page)| page);
    let facts = object_facts(m, handle);
    let map = crate::health::loaded_map_name(m).ok();
    let shaders = |shader: u32, implementation: usize| match &map {
        Some(map) => crate::render_object_shaders::resolve(map, shader, implementation),
        None => Err("no map is loaded".to_owned()),
    };
    let own_body = native_render::hand_pose::body::report_model();
    let mut out = explain_with(&scene, page.as_ref(), handle, view, facts, &shaders, own_body)?;
    // The gpu stage: arm the tap for this handle (a no-op when armed) and
    // read what the objects encode has recorded for it.
    let was_armed = native_render::object_tap::armed() == Some(handle);
    native_render::object_tap::arm(handle);
    let draws = native_render::object_tap::snapshot();
    add_gpu_stage(&mut out, &draws, was_armed);
    Ok(out)
}

/// Appends the `gpu` stage to `out` and to each of its `views`.
fn add_gpu_stage(out: &mut RenderObject, draws: &[native_render::object_tap::DrawTap], was_armed: bool) {
    let mut views = std::mem::take(&mut out.views);
    for v in std::iter::once(&mut *out).chain(views.iter_mut()) {
        let Some(n) = v.view.rsplit(':').next().and_then(|n| n.parse::<u8>().ok()) else { continue };
        let st = gpu_stage(draws, n, was_armed);
        if st.verdict == "fail" && v.stopped_at.is_none() {
            v.stopped_at = Some(st.stage.clone());
            v.reason = Some(st.detail.clone());
        }
        v.stages.push(st);
    }
    out.views = views;
}

/// Whether draw `e` is one `planned` record `d`'s part made: the same
/// section, part and implementation when both name them.
fn made_by(d: &native_render::object_tap::DrawTap, e: &native_render::object_tap::DrawTap) -> bool {
    match (d.key, e.key) {
        (Some(a), Some(b)) => (a, d.implementation) == (b, e.implementation),
        _ => (d.part, d.implementation) == (e.part, e.implementation),
    }
}

/// The `gpu` stage for view `view`: the recorded draws whose pass is that
/// view's.
fn gpu_stage(draws: &[native_render::object_tap::DrawTap], view: u8, was_armed: bool) -> RenderObjectStage {
    let prefix = format!("objects:view{view}:");
    let mine: Vec<RenderObjectGpuDraw> = draws
        .iter()
        .filter(|d| d.pass.starts_with(&prefix))
        // A part planned and never encoded stays listed; one with a draw
        // does not. A planned record names its part by section and index
        // there (`key`), a draw by its index in the lit set too.
        .filter(|d| d.outcome != "planned" || !draws.iter().any(|e| e.outcome != "planned" && e.pass.starts_with(&prefix) && made_by(d, e)))
        .map(|d| RenderObjectGpuDraw {
            pass: d.pass.clone(),
            outcome: d.outcome.clone(),
            reason: d.reason.clone(),
            target: [d.target.0, d.target.1],
            part: d.part,
            section: d.key.map(|k| k.0),
            section_part: d.key.map(|k| k.1),
            pixel_argb: d.pixel_argb,
            fitted_light: d.fitted_light,
            ambient_fill: d.ambient_fill,
            implementation: d.implementation,
            program: d.program,
            buffer: d.buffer,
            packets: d.packets,
            ranges: d.ranges.iter().map(|&(a, b)| [a, b]).collect(),
            base_vertex: d.base_vertex,
            part_indices: [d.part_indices.0, d.part_indices.1],
            palette: [d.palette.0, d.palette.1],
            cull: d.cull.clone(),
            front_face: d.front_face.clone(),
            depth_write: d.depth_write,
            depth_compare: d.depth_compare.clone(),
            blend: d.blend.clone(),
            alpha_test: d.alpha_test,
            color_writes: d.color_writes,
            stencil: d.stencil,
            stipple: d.stipple,
        })
        .collect();
    let encoded = mine.iter().filter(|d| d.outcome == "encoded").count();
    let planned_only = mine.iter().filter(|d| d.outcome == "planned").count();
    let data = serde_json::to_value(RenderObjectGpu { was_armed, draws: mine.clone() }).unwrap_or(Value::Null);
    if mine.is_empty() {
        let detail = if was_armed {
            "armed, and no draw of this object reached the objects encode or the plan since: its parts did not become draws, or the pass did not run".to_owned()
        } else {
            "armed by this ask: the next frame that encodes the objects pass fills this stage; ask again".to_owned()
        };
        return st(stage::GPU, "unknown", detail, data);
    }
    let mut detail = format!("{encoded} of {} draw(s) encoded ({planned_only} part(s) planned, none made)", mine.len());
    for d in &mine {
        match (d.section, d.section_part) {
            (Some(s), Some(p)) => detail.push_str(&format!("; s{s}p{p} (lit part {}) {} in {}", d.part, d.outcome, d.pass)),
            _ => detail.push_str(&format!("; part {} {} in {}", d.part, d.outcome, d.pass)),
        }
        match &d.reason {
            Some(r) => detail.push_str(&format!(" ({r})")),
            None => detail.push_str(&format!(
                ": {} packet(s), program {}, cull {}, blend {}",
                d.packets, d.program, d.cull, d.blend
            )),
        }
    }
    st(stage::GPU, if encoded > 0 { "pass" } else { "fail" }, detail, data)
}

/// A part's material: the shader datum and the layer-3 implementation its
/// record picked in, the answer.
pub type Shaders<'a> = &'a dyn Fn(u32, usize) -> Result<ShaderFacts, String>;

fn st(stage: &str, verdict: &str, detail: impl Into<String>, data: Value) -> RenderObjectStage {
    RenderObjectStage { stage: stage.to_owned(), verdict: verdict.to_owned(), detail: detail.into(), data }
}

/// The view's walk start cluster, when the gather left notes (`0xffff`: none).
fn start_cluster(note: Option<&GatherNote>) -> Option<u16> {
    note.map(|n| n.facts.start)
}

fn xyz(v: [f32; 3]) -> String {
    format!("({:.2}, {:.2}, {:.2})", v[0], v[1], v[2])
}

/// The texture cameras' copies of a game view carry this bit in the view
/// index (`render_bridge`'s `texture_camera::VIEW_BIT`).
pub(crate) const TEXTURE_CAMERA_BIT: u8 = 0x80;

/// The main player view: the first game view that is not a texture
/// camera's copy (the lowest key, so the local player's `game:0:0`).
pub(crate) fn main_view(scene: &FrameScene) -> Option<usize> {
    let game = |v: &&frame_scene::View| v.key.kind == frame_scene::ViewKind::Game;
    scene
        .views
        .iter()
        .enumerate()
        .filter(|(_, v)| game(v) && v.key.view & TEXTURE_CAMERA_BIT == 0)
        .min_by_key(|(_, v)| v.key)
        .or_else(|| scene.views.iter().enumerate().filter(|(_, v)| game(v)).min_by_key(|(_, v)| v.key))
        .map(|(i, _)| i)
}

/// Body `+4` bit 24: `object_uses_cinematic_lighting`.
const CINEMATIC_LIGHTING: u32 = 1 << 24;

fn floats(words: &[u32]) -> Vec<f32> {
    words.iter().map(|w| f32::from_bits(*w)).collect()
}

fn vec3(l: &frame_scene::Lighting, offset: u32) -> [f32; 3] {
    let v = l.vector(offset);
    [f32::from_bits(v[0]), f32::from_bits(v[1]), f32::from_bits(v[2])]
}

/// One opaque part: its record's section, part and picked implementation,
/// and its material by name with each texture stage ([`ShaderFacts`]).
fn part_json(p: &frame_scene::PartDraw, shaders: Shaders<'_>) -> Value {
    let mut out = json!({
        "section": p.key.section, "part": p.key.part, "layer": p.layer,
        "shader_datum": format!("{:#010x}", p.key.shader), "implementation": p.key.implementation,
        "flags": p.flags.names(),
    });
    let facts = match shaders(p.key.shader, p.key.implementation) {
        Ok(f) => f.json(),
        Err(why) => json!({"error": why, "every_stage_bound": null}),
    };
    if let (Some(o), Some(f)) = (out.as_object_mut(), facts.as_object()) {
        o.extend(f.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    out
}

/// The `lighting` stage: what the object's lighting is made from and what
/// the scene holds for it. The lighting is the copy the instance carries
/// (the cache record's `+0x44`, `0x78` bytes; docs/engine/native-render/objects/native-objects.md,
/// "Object lighting"). The sample point is body `+0x30`, the bounding
/// sphere's centre (`0x0003dfe0` samples it; the origin at `+0x64` is not
/// read). A cinematic-lit object (body `+4` bit 24) takes the scene block's
/// lights instead of a sample, so the lighting's `+0x10..+0x64` must equal
/// the block's `+0x1c..+0x70`: `scene_block_copied` says whether it does.
/// The object's last lighting sample, step by step
/// (`engine::sim_lightmap::object::trace`): where its rays went and why
/// the sample fell back, for an object lit grey by the default lighting.
fn ray_json(t: &engine::sim_lightmap::object::trace::Trace) -> serde_json::Value {
    let colour = |c: Option<u32>| c.map(|c| [16, 8, 0].map(|s| ((c >> s) & 0xff) as f32 / 255.0));
    let rays: Vec<_> = t
        .rays
        .iter()
        .map(|r| {
            let queries: Vec<_> = r
                .queries
                .iter()
                .map(|q| {
                    json!({
                        "hit": q.hit,
                        "object": q.object.map(|o| format!("{o:#010x}")),
                        "structure": q.structure.as_ref().map(|s| json!({
                            "kind": s.kind, "leaf": s.leaf, "plane": s.plane, "cluster": s.cluster,
                            "run_count": s.count, "section_resident": s.section,
                            "plane_matches": s.plane_matches, "triangle": s.triangle,
                        })),
                    })
                })
                .collect();
            json!({
                "queries": queries, "resolved": r.resolved, "sampler": r.sampler,
                "light": colour(r.light), "albedo": colour(r.albedo),
                "page": r.page.as_ref().map(|p| json!({
                    "page": p.page, "palette": p.palette, "uv": p.uv, "result": p.result,
                    "page_light": p.page_light, "bundle_light": p.bundle_light,
                    "from": if p.bundle_light.is_some() { "bundle" } else { "retail_page" },
                })),
            })
        })
        .collect();
    json!({"unlit": t.unlit, "rays": rays, "sky": t.sky, "sampled": t.sampled, "reason": t.reason()})
}

/// Which arm of the light build (`0x000d4080`, `light::build`) makes the
/// sampled record: `"level"` where a game's level source lights the
/// objects and writes its light over the build's
/// (`engine::render::level_light`: a Halo 3 level's probes), `"halo1"` on
/// a converted Halo 1 level (Halo 1's `0x91660` at half range),
/// `"default"` otherwise. A `gldf` entry, which no level names today, is
/// not told apart from the default arm.
fn lighting_arm(f: &ObjectFacts) -> &'static str {
    if engine::render::level_light::claimed().is_some() {
        "level"
    } else if f.halo1_lighting {
        "halo1"
    } else {
        "default"
    }
}

/// Where the object's record takes its light from, as the setup's refresh
/// picks it (`0x0003db00`; `frame_scene::LightClass`): the scene block
/// (body `+4` bit 24), its root's record (an attachment, body `+0x14`), a
/// light of the active structure (body `+0xd0`), else its own sample.
fn light_source(f: &ObjectFacts) -> &'static str {
    if f.body_flags & CINEMATIC_LIGHTING != 0 {
        "scene_block"
    } else if f.parent != u32::MAX {
        "root_sample"
    } else if f.structure_light != u16::MAX {
        "structure_light"
    } else {
        "sample"
    }
}

fn lighting_stage(
    f: &ObjectFacts,
    lighting: Option<&frame_scene::Lighting>,
    ray: Option<&engine::sim_lightmap::object::trace::Trace>,
    from: Option<&str>,
) -> RenderObjectStage {
    let cinematic = f.body_flags & CINEMATIC_LIGHTING != 0;
    let scene = f.scene_lights;
    let scene_json = scene.map(|w| {
        let v = |o: usize| [f32::from_bits(w[o]), f32::from_bits(w[o + 1]), f32::from_bits(w[o + 2])];
        json!({
            "ambient": v(0), "primary_colour": v(8), "primary_direction": v(11),
            "secondary_colour": v(14), "secondary_direction": v(17),
            "falloff": [f32::from_bits(w[6]), f32::from_bits(w[7])],
        })
    });
    let Some(l) = lighting else {
        let detail = format!(
            "the instance carries no lighting{}",
            if cinematic { " (cinematic-lit: it would take the scene block's lights)" } else { "" }
        );
        return st(
            stage::LIGHTING,
            "unknown",
            detail,
            json!({"cinematic": cinematic, "sample_point": f.bound_centre, "origin": f.position, "scene_block": scene_json}),
        );
    };
    let copied = scene.map(|w| (0..SCENE_LIGHT_WORDS).all(|i| l.word(0x10 + 4 * i as u32) == w[i]));
    let count = l.colour_count();
    let dark = |v: [f32; 3]| v.iter().all(|c| *c <= 0.0);
    let (ambient, primary, secondary) = (vec3(l, 0x10), vec3(l, 0x30), vec3(l, 0x48));
    let light_source = light_source(f);
    let source = match light_source {
        "scene_block" => "the scene block (cinematic lighting)".to_owned(),
        "root_sample" => format!("its root's record (attached to {:#010x})", f.parent),
        "structure_light" => format!("the active structure's light {}", f.structure_light),
        _ => "the object's own sample (the lightmap at the bound centre)".to_owned(),
    };
    let arm = lighting_arm(f);
    let mut detail = format!(
        "lit from {source}: ambient {} primary {} secondary {}, {count} colour slot(s), implementation byte {:#04x}, {arm} arm",
        xyz(ambient), xyz(primary), xyz(secondary), l.implementation_byte(),
    );
    if cinematic && copied == Some(false) {
        detail.push_str("; the lighting is NOT the scene block's lights");
    }
    if dark(ambient) && dark(primary) && dark(secondary) && count == 0 {
        detail.push_str("; every light is zero, so the object draws black");
    }
    let bundle_installed = engine::sim_lightmap::bundle::installed();
    let bundle_answering = engine::sim_lightmap::bundle::state().is_some();
    if let Some(page) = ray.and_then(|t| t.rays.iter().rev().find_map(|r| r.page.as_ref())) {
        let from = match page.bundle_light {
            Some(_) => "our bundle's light",
            None if bundle_answering => "the retail page's light (the bundle has no such page)",
            None => "the retail page's light",
        };
        detail.push_str(&format!("; its last sample read page {} at ({:.3}, {:.3}): {from}", page.page, page.uv[0], page.uv[1]));
    }
    if let Some(view) = from {
        detail.push_str(&format!("; the lighting of its instance in {view} (the object draws as the first-person model)"));
    }
    let mut data = json!({
        "cinematic": cinematic,
        "source": if cinematic { "scene_block" } else { "sample" },
        "light_source": light_source,
        "structure_light": (f.structure_light != u16::MAX).then_some(f.structure_light),
        "holds_sample": f.holds_sample,
        "bundle": {"installed": bundle_installed, "answering": bundle_answering},
        "arm": arm,
        "level_source": engine::render::level_light::claimed(),
        "instance_view": from,
        "sample_point": f.bound_centre, "origin": f.position,
        "scene_block": scene_json, "scene_block_copied": copied,
        "ray": ray.map(ray_json),
        // A Dynamic view scales the direct part of the record by the live sun's
        // shadow (`native_render::sun_world`): an object the sun's map does not
        // light (a cinematic's) then loses that share.
        "sun_receive": native_render::sun_world::receive_enabled(),
    });
    if let (Some(o), Value::Object(values)) = (data.as_object_mut(), lighting_values(l)) {
        o.extend(values);
    }
    st(stage::LIGHTING, "info", detail, data)
}

/// What one lighting copy holds, as the object's programs read it
/// (docs/engine/native-render/objects/native-objects-programs.md): the
/// record's owner, the ambient, primary and secondary lights, the sample's
/// colour, the colour slots, and the share a sun-receiving pass scales by
/// the live shadow.
fn lighting_values(l: &frame_scene::Lighting) -> Value {
    let count = l.colour_count();
    let slots: Vec<[f32; 3]> = (0..u32::from(count).min(4))
        .map(|s| {
            // `0x00131bb0`: a packed `0x00RRGGBB` word over 255.
            let c = l.word(0x64 + 4 * s);
            [16, 8, 0].map(|shift| ((c >> shift) & 0xff) as f32 * (1.0 / 255.0))
        })
        .collect();
    json!({
        "owner": format!("{:#010x}", l.word(0)),
        "ambient": vec3(l, 0x10), "primary_colour": vec3(l, 0x30), "primary_direction": vec3(l, 0x3c),
        "secondary_colour": vec3(l, 0x48), "secondary_direction": vec3(l, 0x54),
        "sample": floats(&[l.word(0x1c), l.word(0x20), l.word(0x24)]),
        "colour_count": count, "implementation_byte": l.implementation_byte(), "colour_slots": slots,
        "direct_share": native_render::sun_world::direct_share(Some(l)),
    })
}

/// The `first_person` stage: each instance the first-person view `view`
/// drew for the handle (the first-person owner's arms and the VR own body;
/// a held weapon's first-person model), with the lighting each carries.
/// `own_body` is the VR own body's model datum
/// (`native_render::hand_pose::body::report_model`). An instance is lit
/// from its first-person row's lighting owner's record
/// (`setup::viewmodels`), so a unit's arms and own body carry the same
/// words: `same_lighting` says whether they do.
fn first_person_stage(view: &str, instances: &[&frame_scene::Instance], own_body: Option<u32>) -> RenderObjectStage {
    let role = |i: &frame_scene::Instance| if own_body == Some(i.model) { "own_body" } else { "first_person_model" };
    let list: Vec<Value> = instances
        .iter()
        .map(|i| {
            json!({
                "role": role(i),
                "model": format!("{:#010x}", i.model),
                "definition": format!("{:#010x}", i.definition),
                "sphere_centre": i.sphere.0, "sphere_radius": i.sphere.1,
                "parts": i.parts.end - i.parts.start,
                "lighting": i.lighting.as_ref().map(lighting_values),
            })
        })
        .collect();
    let lit: Vec<&frame_scene::Lighting> = instances.iter().filter_map(|i| i.lighting.as_ref()).collect();
    let same = lit.windows(2).all(|w| w[0].words == w[1].words);
    let mut detail = format!("{} instance(s) in {view}", instances.len());
    for i in instances {
        detail.push_str(&format!("; {} model {:#010x}: ", role(i), i.model));
        match &i.lighting {
            Some(l) => detail.push_str(&format!(
                "owner {:#010x} ambient {} primary {} secondary {} sample {}",
                l.word(0), xyz(vec3(l, 0x10)), xyz(vec3(l, 0x30)), xyz(vec3(l, 0x48)), xyz(vec3(l, 0x1c)),
            )),
            None => detail.push_str("no lighting"),
        }
    }
    if lit.len() > 1 {
        detail.push_str(if same { "; every instance carries the same lighting" } else { "; the instances' lighting DIFFERS" });
    }
    st(
        stage::FIRST_PERSON,
        "info",
        detail,
        json!({"view": view, "instances": list, "same_lighting": (lit.len() > 1).then_some(same)}),
    )
}

/// The answer from the sealed `scene`, its ledger `page` (none when the
/// ledger holds another frame's), and the guest's `facts` for `handle`.
/// `view` is a view key, `"all"`, or none for the main player view.
pub fn explain(
    scene: &FrameScene,
    page: Option<&Page>,
    handle: u32,
    view: Option<&str>,
    facts: Result<ObjectFacts, String>,
) -> Result<RenderObject, String> {
    explain_with(scene, page, handle, view, facts, &|_, _| Err("no tags were read".to_owned()), None)
}

/// [`explain`] with `shaders`, which names each part's material, and
/// `own_body`, the VR own body's model datum, which names its first-person
/// instance.
pub fn explain_with(
    scene: &FrameScene,
    page: Option<&Page>,
    handle: u32,
    view: Option<&str>,
    facts: Result<ObjectFacts, String>,
    shaders: Shaders<'_>,
    own_body: Option<u32>,
) -> Result<RenderObject, String> {
    let index = match view {
        Some("all") | None => main_view(scene).ok_or_else(|| "the sealed scene has no game view".to_owned())?,
        Some(name) => scene.views.iter().position(|v| v.key.to_string() == name).ok_or_else(|| {
            format!(
                "the sealed scene has no view {name} (it has: {})",
                scene.views.iter().map(|v| v.key.to_string()).collect::<Vec<_>>().join(", ")
            )
        })?,
    };
    let mut out = explain_view(scene, page, handle, index, &facts, shaders, own_body);
    if view == Some("all") {
        out.views = (0..scene.views.len()).map(|i| explain_view(scene, page, handle, i, &facts, shaders, own_body)).collect();
    }
    Ok(out)
}

fn explain_view(
    scene: &FrameScene,
    page: Option<&Page>,
    handle: u32,
    index: usize,
    facts: &Result<ObjectFacts, String>,
    shaders: Shaders<'_>,
    own_body: Option<u32>,
) -> RenderObject {
    let v = &scene.views[index];
    let key = v.key.to_string();
    let mut out = RenderObject {
        handle: format!("{handle:#010x}"),
        frame: scene.id.frame,
        tick: scene.id.tick,
        view: key.clone(),
        ..Default::default()
    };
    let view_page: Option<&ViewPage> = page.and_then(|p| p.views.get(&key));
    let gather = scene.cluster_gathers.get(index).and_then(Option::as_ref);
    let note: Option<&GatherNote> = view_page.and_then(|p| p.gather.as_ref());
    let mut stages = Vec::new();

    // state
    let facts = match facts {
        Ok(f) => {
            let deleted = f.header_flags & 0x10 != 0;
            let hidden = f.body_flags & 1 != 0;
            stages.push(st(
                stage::STATE,
                "info",
                format!(
                    "live: header flags {:#04x}{}, body flags {:#x}{}, parent {}, origin {} (the cinematic's nodes can place it elsewhere), bound {} r {:.2}, placement {}",
                    f.header_flags,
                    if deleted { " (deleted)" } else { "" },
                    f.body_flags,
                    if hidden { " (hidden)" } else { "" },
                    if f.parent == u32::MAX { "none".to_owned() } else { format!("{:#010x}", f.parent) },
                    xyz(f.position),
                    xyz(f.bound_centre),
                    f.bound_radius,
                    f.placement,
                ),
                json!({
                    "header_flags": f.header_flags, "kind": f.kind, "cluster": f.cluster,
                    "body_flags": f.body_flags, "deleted": deleted, "hidden": hidden,
                    "parent": (f.parent != u32::MAX).then(|| format!("{:#010x}", f.parent)),
                    "definition": format!("{:#010x}", f.definition),
                    "render_model": f.render_model.filter(|m| *m != u32::MAX).map(|m| format!("{m:#010x}")),
                    "position": f.position, "bound_centre": f.bound_centre,
                    "bound_radius": f.bound_radius, "placement": f.placement,
                }),
            ));
            Some(f)
        }
        Err(why) => {
            stages.push(st(stage::STATE, "fail", why.clone(), Value::Null));
            None
        }
    };

    // cluster
    if let (Some(f), Some(g)) = (&facts, gather) {
        let seen = g.visible.contains(&f.cluster);
        stages.push(st(
            stage::CLUSTER,
            "info",
            format!(
                "header cluster {} is {} of the view's {} visible clusters",
                f.cluster,
                if seen { "one" } else { "not among the" },
                g.visible.len()
            ),
            json!({
                "cluster": f.cluster, "visible": seen, "visible_clusters": g.visible.len(),
                "visible_cluster_list": g.visible, "start_cluster": start_cluster(note),
            }),
        ));
    }

    // object list
    let listed = gather.is_some_and(|g| g.objects.contains(&handle));
    match gather {
        None => stages.push(st(stage::OBJECT_LIST, "unknown", "the view carries no gather", Value::Null)),
        Some(_) if listed => {
            stages.push(st(stage::OBJECT_LIST, "pass", "in the view's object list", json!({"source": gather.map(|g| g.source.name()), "visible_cluster_list": gather.map(|g| g.visible.clone()), "start_cluster": start_cluster(note)})));
        }
        Some(g) => {
            let rejected = note.and_then(|n| n.rejected.binary_search_by_key(&handle, |r| r.handle).ok().map(|i| n.rejected[i]));
            let flags = note.map(|n| n.facts.view_flags);
            let (detail, data) = match (rejected, note) {
                (Some(r), Some(n)) => {
                    let mode = ["portal windows", "the view sphere", "no clip"].get(usize::from(n.facts.clip_mode)).copied().unwrap_or("?");
                    let text = match r.why {
                        Rejected::Clip => format!(
                            "culled by the view's clip ({mode}) from cluster {}: sphere {} r {:.2} is outside",
                            r.cluster, xyz(r.centre), r.radius
                        ),
                        Rejected::ListFull => format!(
                            "dropped: the view's object list was full (capacity {}); cluster {} referenced it",
                            n.facts.capacity, r.cluster
                        ),
                        Rejected::Partition { kind } => format!(
                            "dropped: view flag 0x400 keeps only type-7 objects of a cluster's first partition; it is type {kind} (cluster {})",
                            r.cluster
                        ),
                    };
                    (text, json!({"rejected": format!("{:?}", r.why), "cluster": r.cluster, "centre": r.centre, "radius": r.radius}))
                }
                (None, Some(n)) if n.facts.view_flags & 0x40 != 0 => (
                    "the view lists no objects (view flag 0x40)".to_owned(),
                    json!({"view_flags": n.facts.view_flags}),
                ),
                (None, Some(n)) => (
                    format!(
                        "not referenced by any of the view's {} reached clusters (it is in no cluster's object references there, so nothing tested it)",
                        n.facts.clusters
                    ),
                    json!({
                        "view_flags": flags, "clusters_reached": n.facts.clusters,
                        "visible_cluster_list": g.visible, "start_cluster": start_cluster(note),
                    }),
                ),
                (_, None) => (
                    format!(
                        "not in the view's {} listed objects; the gather left no notes (the gather was not Rust-made, or this frame's page is gone)",
                        g.objects.len()
                    ),
                    Value::Null,
                ),
            };
            stages.push(st(stage::OBJECT_LIST, "fail", detail, data));
        }
    }

    // records and parts
    let instance = scene.instances_of(v).iter().find(|i| i.key.0 == handle);
    let notes = view_page.and_then(|p| p.draws.get(&handle));
    if listed || instance.is_some() {
        match notes {
            None if instance.is_some() => {
                stages.push(st(stage::RECORDS, "pass", "an instance is in the scene (no stage note: another stage made it)", Value::Null))
            }
            None => stages.push(st(
                stage::RECORDS,
                "unknown",
                "the object stage left no note for it in this view",
                Value::Null,
            )),
            Some(notes) => {
                for n in notes {
                    let (verdict, detail, data) = match n {
                        DrawNote::Excluded(why) => ("fail", format!("left to another stage: {why}"), Value::Null),
                        DrawNote::NoRecords(why) => ("fail", format!("no render records: {why}"), Value::Null),
                        DrawNote::Refused { kind, why } => ("fail", format!("extraction refused ({kind}): {why}"), Value::Null),
                        DrawNote::NotResident { model } => (
                            "fail",
                            format!("model {model:#010x} is not resident in the mounted models"),
                            json!({"model": format!("{model:#010x}")}),
                        ),
                        DrawNote::InstanceRefused { model, why } => (
                            "fail",
                            format!("the scene builder refused the instance of model {model:#010x}: {why}"),
                            Value::Null,
                        ),
                        DrawNote::Instanced(i) => (
                            "pass",
                            format!(
                                "model {:#010x}: {} section(s), {} part(s): {} opaque, {} in item layers, {} in other stages' layers",
                                i.model, i.sections, i.parts, i.opaque, i.items, i.elsewhere
                            ),
                            json!({
                                "model": format!("{:#010x}", i.model), "sections": i.sections, "parts": i.parts,
                                "opaque": i.opaque, "items": i.items, "elsewhere": i.elsewhere, "skipped": i.skipped,
                            }),
                        ),
                    };
                    stages.push(st(stage::RECORDS, verdict, detail, data));
                }
            }
        }
    }
    if let Some(i) = instance {
        let parts = i.parts.end - i.parts.start;
        let reason = notes.and_then(|n| {
            n.iter().find_map(|n| match n {
                DrawNote::Instanced(i) => i.no_parts(),
                _ => None,
            })
        });
        stages.push(if parts > 0 {
            let list: Vec<Value> = scene.parts_of(i).iter().map(|p| part_json(p, shaders)).collect();
            let unbound = list.iter().filter(|p| p["every_stage_bound"] == json!(false)).count();
            let mut detail = format!("{parts} opaque part(s) in the scene");
            for p in &list {
                detail.push_str(&format!(
                    "; section {} part {}: {} ({}), implementation {}",
                    p["section"], p["part"], p["shader"].as_str().unwrap_or("?"), p["template"].as_str().unwrap_or("?"),
                    p["implementation"],
                ));
                if p["every_stage_bound"] == json!(false) {
                    detail.push_str(" (a texture stage is not bound)");
                }
            }
            st(
                stage::PARTS,
                if unbound > 0 { "fail" } else { "pass" },
                detail,
                json!({"parts": parts, "list": list, "parts_with_unbound_stage": unbound}),
            )
        } else {
            st(
                stage::PARTS,
                "fail",
                format!("an instance with no opaque part: {}", reason.as_deref().unwrap_or("the stage left no cause")),
                json!({"parts": 0}),
            )
        });
    }

    // The instances this game view's first-person view drew for the
    // handle: the first-person owner draws there, not in the game view.
    let first_person = (v.key.kind != ViewKind::FirstPerson)
        .then_some(ViewKey { kind: ViewKind::FirstPerson, ..v.key })
        .and_then(|key| scene.view(key))
        .map(|fp| (fp.key.to_string(), scene.instances_of(fp).iter().filter(|i| i.key.0 == handle).collect::<Vec<_>>()))
        .filter(|(_, mine)| !mine.is_empty());

    // lighting
    if let Some(f) = &facts {
        let ray = engine::sim_lightmap::object::trace::last(handle);
        // Drawn only in the first-person view: its first lit instance's.
        let from_first_person = match (instance, &first_person) {
            (None, Some((key, mine))) => mine.iter().find_map(|i| i.lighting.as_ref()).map(|l| (key.as_str(), l)),
            _ => None,
        };
        stages.push(match from_first_person {
            Some((key, l)) => lighting_stage(f, Some(l), ray.as_ref(), Some(key)),
            None => lighting_stage(f, instance.and_then(|i| i.lighting.as_ref()), ray.as_ref(), None),
        });
    }
    if let Some((key, mine)) = &first_person {
        stages.push(first_person_stage(key, mine, own_body));
    }

    // outcome
    let items = notes
        .into_iter()
        .flatten()
        .any(|n| matches!(n, DrawNote::Instanced(i) if i.items > 0));
    let first_fail = stages.iter().find(|s| s.verdict == "fail");
    let opaque = instance.is_some_and(|i| i.parts.end > i.parts.start);
    out.outcome = match (instance, opaque, items) {
        (Some(_), true, _) => "drawn",
        (Some(_), false, true) => "partial",
        _ => "not_drawn",
    }
    .to_owned();
    if out.outcome != "drawn" {
        if let Some(f) = first_fail {
            out.stopped_at = Some(f.stage.clone());
            out.reason = Some(f.detail.clone());
        } else if page.is_none() {
            out.reason = Some("the ledger holds another frame than the sealed scene: ask again".to_owned());
        }
    }
    out.stages = stages;
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use frame_scene::scene::ClusterGather;
    use frame_scene::{
        InstanceInput, InstanceKey, ItemKey, NodeMatrix, RenderCamera, SceneBuilder, SceneId, Stamp, ViewKey, ViewKind,
        VisibilitySource,
    };
    use render_bridge::object_ledger::{GatherFacts, Instanced, Rejection};

    use super::*;

    const KEY: &str = "game:0:0";

    fn scene(objects: &[u32], instances: &[(u32, u32)]) -> Arc<FrameScene> {
        let mut b = SceneBuilder::default();
        b.begin(SceneId { map_epoch: 1, frame: 9, tick: 4 });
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
        b.set_clusters([3, 4]).unwrap();
        b.set_cluster_gather(ClusterGather {
            mode: 0,
            visible: vec![3, 4],
            structure: vec![3, 4],
            objects: objects.to_vec(),
            source: VisibilitySource::Rust,
            start: None, eye_outside: false, total_clusters: 0,
        })
        .unwrap();
        let nodes = [NodeMatrix::IDENTITY];
        for &(handle, parts) in instances {
            let i = b
                .push_instance(InstanceInput {
                    key: InstanceKey(handle),
                    definition: 1,
                    model: 2,
                    nodes: &nodes,
                    sphere: ([0.0; 3], 1.0),
                    lighting: None,
                    defaults: None,
                })
                .unwrap();
            for part in 0..parts {
                let key = ItemKey { record: 1, shader: 2, section: 0, part: part as u8, implementation: 0 };
                b.push_part(i, part, key, 3, &[[0.0; 4]; 3]).unwrap();
            }
        }
        b.seal(Stamp::default()).unwrap()
    }

    fn facts(cluster: u16) -> ObjectFacts {
        ObjectFacts {
            header_flags: 0x01,
            kind: 6,
            cluster,
            body_flags: 0,
            parent: u32::MAX,
            definition: 0xe100_0001,
            render_model: Some(0xe200_0001),
            position: [0.0; 3],
            bound_centre: [10.0, 2.0, 1.0],
            bound_radius: 0.8,
            placement: -1,
            scene_lights: None,
            halo1_lighting: false,
            structure_light: u16::MAX,
            holds_sample: false,
        }
    }

    fn page(gather: GatherNote, draws: &[(u32, DrawNote)]) -> Page {
        let mut v = ViewPage { gather: Some(gather), draws: BTreeMap::new() };
        for (h, n) in draws {
            v.draws.entry(*h).or_default().push(n.clone());
        }
        Page { views: BTreeMap::from([(KEY.to_owned(), v)]) }
    }

    fn gather_note(rejected: Vec<Rejection>) -> GatherNote {
        GatherNote { facts: GatherFacts { start: 3, view_flags: 0, capacity: 64, clip_mode: 0, clusters: 2 }, rejected }
    }

    #[test]
    fn an_object_no_cluster_references_stops_at_the_list_with_that_cause() {
        let s = scene(&[0xe100_0001], &[]);
        let p = page(gather_note(Vec::new()), &[]);
        let r = explain(&s, Some(&p), 0xe591_027a, None, Ok(facts(9))).unwrap();
        assert_eq!((r.outcome.as_str(), r.stopped_at.as_deref()), ("not_drawn", Some("object_list")));
        let why = r.reason.unwrap();
        assert!(why.contains("not referenced by any of the view's 2 reached clusters"), "{why}");
        let cluster = r.stages.iter().find(|s| s.stage == "cluster").unwrap();
        assert!(cluster.detail.contains("not among the"), "{}", cluster.detail);
    }

    #[test]
    fn a_culled_object_names_the_clip_and_its_sphere() {
        let s = scene(&[], &[]);
        let rej = Rejection { handle: 0xe591_027a, why: Rejected::Clip, cluster: 4, centre: [10.0, 2.0, 1.0], radius: 0.8 };
        let p = page(gather_note(vec![rej]), &[]);
        let r = explain(&s, Some(&p), 0xe591_027a, None, Ok(facts(4))).unwrap();
        let why = r.reason.unwrap();
        assert!(why.contains("culled by the view's clip (portal windows) from cluster 4"), "{why}");
        assert!(why.contains("(10.00, 2.00, 1.00)"), "{why}");
    }

    #[test]
    fn a_listed_object_with_no_records_says_which_check() {
        let h = 0xe3d0_0161;
        let s = scene(&[h], &[]);
        let p = page(gather_note(Vec::new()), &[(h, DrawNote::NoRecords("suppressed: object 0xe3d00161 in its attachment chain is hidden (body flag bit 0)".into()))]);
        let r = explain(&s, Some(&p), h, None, Ok(facts(3))).unwrap();
        assert_eq!(r.stopped_at.as_deref(), Some("records"));
        assert!(r.reason.unwrap().contains("hidden (body flag bit 0)"));
        let list = r.stages.iter().find(|s| s.stage == "object_list").unwrap();
        assert_eq!(list.verdict, "pass");
    }

    #[test]
    fn an_instance_with_zero_parts_carries_the_stages_cause() {
        let h = 0xe3d1_0162;
        let s = scene(&[h], &[(h, 0)]);
        let made = Instanced { model: 0xe200_0002, sections: 1, parts: 2, items: 0, elsewhere: 2, ..Default::default() };
        let p = page(gather_note(Vec::new()), &[(h, DrawNote::Instanced(made))]);
        let r = explain(&s, Some(&p), h, None, Ok(facts(3))).unwrap();
        assert_eq!((r.outcome.as_str(), r.stopped_at.as_deref()), ("not_drawn", Some("parts")));
        assert!(r.reason.unwrap().contains("draw only in layers another stage owns"));
    }

    #[test]
    fn a_drawn_object_passes_every_stage_and_a_partial_one_says_so() {
        let h = 0xe100_0005;
        let made = Instanced { model: 1, sections: 1, parts: 3, opaque: 3, ..Default::default() };
        let s = scene(&[h], &[(h, 3)]);
        let p = page(gather_note(Vec::new()), &[(h, DrawNote::Instanced(made))]);
        let r = explain(&s, Some(&p), h, None, Ok(facts(3))).unwrap();
        assert_eq!((r.outcome.as_str(), r.stopped_at, r.reason), ("drawn", None, None));
        assert!(r.stages.iter().all(|s| s.verdict != "fail"));

        let layered = Instanced { model: 1, sections: 1, parts: 2, items: 2, ..Default::default() };
        let s = scene(&[h], &[(h, 0)]);
        let p = page(gather_note(Vec::new()), &[(h, DrawNote::Instanced(layered))]);
        let r = explain(&s, Some(&p), h, None, Ok(facts(3))).unwrap();
        assert_eq!(r.outcome, "partial");
    }

    fn lit(words: &[(u32, f32)]) -> frame_scene::Lighting {
        let mut w = [0u32; frame_scene::LIGHTING_WORDS];
        for (offset, v) in words {
            w[(*offset / 4) as usize] = v.to_bits();
        }
        frame_scene::Lighting { words: w, root: None, functions: Default::default() }
    }

    /// A cinematic-lit object's lighting stage says where it is lit from,
    /// the colours and directions it draws with, and whether the scene
    /// block's lights reached it.
    #[test]
    fn the_lighting_stage_names_the_cinematic_lights_and_whether_they_reached_the_object() {
        let mut block = [0u32; SCENE_LIGHT_WORDS];
        for (i, w) in block.iter_mut().enumerate() {
            *w = (i as f32 + 1.0).to_bits();
        }
        let mut f = facts(3);
        f.body_flags = 0x0128_0900;
        f.scene_lights = Some(block);
        // The lighting's +0x10.. is the block's +0x1c..
        let words: Vec<(u32, f32)> = (0..SCENE_LIGHT_WORDS as u32).map(|i| (0x10 + 4 * i, i as f32 + 1.0)).collect();
        let l = lit(&words);
        let s = lighting_stage(&f, Some(&l), None, None);
        assert_eq!(s.verdict, "info");
        assert_eq!(s.data["cinematic"], json!(true));
        assert_eq!(s.data["source"], json!("scene_block"));
        assert_eq!(s.data["scene_block_copied"], json!(true));
        assert_eq!(s.data["ambient"], json!([1.0, 2.0, 3.0]));
        assert_eq!(s.data["primary_colour"], json!([9.0, 10.0, 11.0]));
        assert_eq!(s.data["secondary_colour"], json!([15.0, 16.0, 17.0]));
        assert_eq!(s.data["sample_point"], json!([10.0, 2.0, 1.0]));
        assert!(!s.detail.contains("black") && !s.detail.contains("NOT"));
        // A lighting the scene block did not reach, all zero, is named.
        let s = lighting_stage(&f, Some(&lit(&[])), None, None);
        assert_eq!(s.data["scene_block_copied"], json!(false));
        assert!(s.detail.contains("NOT the scene block's lights"), "{}", s.detail);
        assert!(s.detail.contains("draws black"), "{}", s.detail);
        // No lighting on the instance is unknown, not a guess.
        assert_eq!(lighting_stage(&f, None, None, None).verdict, "unknown");
    }

    /// The lighting stage names where the record's light comes from (its
    /// own sample, its root's, a structure light) and, for a sample, which
    /// page it read and whether our bundle's light or the retail page's
    /// stood there.
    #[test]
    fn the_lighting_stage_names_the_light_source_and_the_page_the_sample_read() {
        use engine::sim_lightmap::object::trace::{PageRead, Ray, Trace};
        let mut f = facts(3);
        let l = lit(&[(0x10, 0.2)]);
        assert_eq!(lighting_stage(&f, Some(&l), None, None).data["light_source"], json!("sample"));
        f.structure_light = 4;
        let s = lighting_stage(&f, Some(&l), None, None);
        assert_eq!((s.data["light_source"].clone(), s.data["structure_light"].clone()), (json!("structure_light"), json!(4)));
        assert!(s.detail.contains("the active structure's light 4"), "{}", s.detail);
        f.parent = 0xe100_0007;
        assert_eq!(lighting_stage(&f, Some(&l), None, None).data["light_source"], json!("root_sample"));

        let f = facts(3);
        let read = PageRead { page: 5, palette: 2, uv: [0.25, 0.5], result: 0, page_light: [0.8, 0.8, 0.7], bundle_light: None };
        let mut t = Trace { sampled: true, ..Trace::default() };
        t.rays.push(Ray { resolved: true, sampler: Some(0), page: Some(read.clone()), ..Ray::default() });
        let s = lighting_stage(&f, Some(&l), Some(&t), None);
        let page = &s.data["ray"]["rays"][0]["page"];
        assert_eq!((page["page"].clone(), page["from"].clone()), (json!(5), json!("retail_page")));
        assert!(s.detail.contains("read page 5"), "{}", s.detail);
        t.rays[0].page = Some(PageRead { bundle_light: Some([0.1, 0.1, 0.1]), ..read });
        let s = lighting_stage(&f, Some(&l), Some(&t), None);
        assert_eq!(s.data["ray"]["rays"][0]["page"]["from"], json!("bundle"));
        assert!(s.detail.contains("our bundle's light"), "{}", s.detail);
    }

    /// The parts stage names each part's shader and template and the
    /// picked implementation's texture stages; a stage with nothing to
    /// bind fails the stage.
    #[test]
    fn the_parts_stage_names_each_parts_material_and_whether_every_stage_bound() {
        use crate::render_object_shaders::{ImplFacts, ShaderFacts, StageFacts};
        let stage = |stage, source: &str, bound| StageFacts {
            stage,
            source: source.to_owned(),
            bitmap: (source == "bitmap").then(|| "objects\\hull_bump".to_owned()),
            bound,
        };
        let shader_facts = |bound| ShaderFacts {
            shader: "objects\\hull".to_owned(),
            template: "shaders\\shader_templates\\opaque\\tex_bump_env".to_owned(),
            declared: 4,
            picked: Some(ImplFacts {
                index: 0,
                vertex_shader: Some("lightmap_dynamic_env".to_owned()),
                stages: vec![stage(0, "engine:3", true), stage(2, "bitmap", bound)],
                inputs: vec!["vector 15 -> pixel c0 slot 2 mask 0x00ffffff".to_owned()],
            }),
            error: None,
        };
        let s = scene(&[5], &[(5, 3)]);
        let p = page(gather_note(vec![]), &[]);
        let bound = explain_with(&s, Some(&p), 5, None, Ok(facts(3)), &|_, _| Ok(shader_facts(true)), None).unwrap();
        let parts = bound.stages.iter().find(|s| s.stage == "parts").unwrap();
        assert_eq!(parts.verdict, "pass");
        assert_eq!(parts.data["list"].as_array().unwrap().len(), 3);
        assert_eq!(parts.data["list"][0]["template"], json!("shaders\\shader_templates\\opaque\\tex_bump_env"));
        assert_eq!(parts.data["list"][0]["implementation"]["stages"][1]["bitmap"], json!("objects\\hull_bump"));
        assert_eq!(parts.data["list"][0]["every_stage_bound"], json!(true));
        assert!(parts.detail.contains("objects\\hull") && parts.detail.contains("tex_bump_env"), "{}", parts.detail);
        let unbound = explain_with(&s, Some(&p), 5, None, Ok(facts(3)), &|_, _| Ok(shader_facts(false)), None).unwrap();
        let parts = unbound.stages.iter().find(|s| s.stage == "parts").unwrap();
        assert_eq!(parts.verdict, "fail");
        assert_eq!(parts.data["parts_with_unbound_stage"], json!(3));
        assert!(parts.detail.contains("a texture stage is not bound"), "{}", parts.detail);
        // Tags that do not read say so per part and leave the verdict.
        let none = explain(&s, Some(&p), 5, None, Ok(facts(3))).unwrap();
        let parts = none.stages.iter().find(|s| s.stage == "parts").unwrap();
        assert_eq!(parts.verdict, "pass");
        assert_eq!(parts.data["list"][0]["every_stage_bound"], Value::Null);
    }

    #[test]
    fn a_missing_object_a_foreign_ledger_and_a_missing_view_are_named() {
        let s = scene(&[], &[]);
        let r = explain(&s, None, 7, None, Err("handle 0x00000007 is not a live object".into())).unwrap();
        assert_eq!(r.stopped_at.as_deref(), Some("state"));
        assert!(explain(&s, None, 7, Some("game:3:0"), Err(String::new())).unwrap_err().contains("no view game:3:0"));
        let none = FrameScene::default();
        assert!(explain(&none, None, 7, None, Err(String::new())).unwrap_err().contains("no game view"));
    }

    /// The first-person owner `owner` as the native gather leaves it: in
    /// the game view's object list with no instance there, and in the
    /// first-person view one instance per `(model, ambient)`, each lit
    /// with that ambient.
    fn first_person_scene(owner: u32, instances: &[(u32, f32)]) -> Arc<FrameScene> {
        let mut b = SceneBuilder::default();
        b.begin(SceneId { map_epoch: 1, frame: 9, tick: 4 });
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
        let game = ViewKey { kind: ViewKind::Game, player: 0, view: 0 };
        b.open_view(game, camera).unwrap();
        b.set_clusters([3]).unwrap();
        b.set_cluster_gather(ClusterGather {
            mode: 0,
            visible: vec![3],
            structure: vec![3],
            objects: vec![owner],
            source: VisibilitySource::Rust,
            start: None, eye_outside: false, total_clusters: 0,
        })
        .unwrap();
        b.open_view(ViewKey { kind: ViewKind::FirstPerson, ..game }, camera).unwrap();
        let nodes = [NodeMatrix::IDENTITY];
        for &(model, ambient) in instances {
            let i = b
                .push_instance(InstanceInput {
                    key: InstanceKey(owner),
                    definition: 0xe100_0001,
                    model,
                    nodes: &nodes,
                    sphere: ([3.7, 8.55, 0.33], 1.0),
                    lighting: Some(lit(&[(0, f32::from_bits(owner)), (0x10, ambient), (0x14, ambient), (0x18, ambient)])),
                    defaults: None,
                })
                .unwrap();
            let key = ItemKey { record: 1, shader: 2, section: 0, part: 0, implementation: 2 };
            b.push_part(i, 0, key, 3, &[[0.0; 4]; 3]).unwrap();
        }
        b.seal(Stamp::default()).unwrap()
    }

    /// The first-person owner draws only in the first-person view: its
    /// lighting stage reads that view's instance, and the `first_person`
    /// stage gives each instance there (the arms, the VR own body) with
    /// its role and lighting, and whether they carry the same lighting.
    #[test]
    fn the_first_person_owners_instances_report_their_lighting() {
        let (owner, arms, body) = (0xe3d0_0040, 0xe200_0010, 0xe200_0020);
        let excluded = DrawNote::Excluded("the first-person owner: its body draws as the first-person model");
        let p = page(gather_note(Vec::new()), &[(owner, excluded)]);
        let s = first_person_scene(owner, &[(arms, 0.25), (body, 0.25)]);
        let r = explain_with(&s, Some(&p), owner, None, Ok(facts(3)), &|_, _| Err("no tags".into()), Some(body)).unwrap();
        let lighting = r.stages.iter().find(|s| s.stage == "lighting").unwrap();
        assert_eq!(lighting.verdict, "info", "{}", lighting.detail);
        assert_eq!(lighting.data["instance_view"], json!("first_person:0:0"));
        assert_eq!(lighting.data["ambient"], json!([0.25, 0.25, 0.25]));
        assert!(lighting.detail.contains("first_person:0:0"), "{}", lighting.detail);
        let fp = r.stages.iter().find(|s| s.stage == "first_person").expect("a first_person stage");
        let list = fp.data["instances"].as_array().unwrap();
        let roles: Vec<_> = list.iter().map(|i| (i["model"].as_str().unwrap().to_owned(), i["role"].as_str().unwrap().to_owned())).collect();
        assert_eq!(
            roles,
            [("0xe2000010".to_owned(), "first_person_model".to_owned()), ("0xe2000020".to_owned(), "own_body".to_owned())]
        );
        assert_eq!(list[1]["lighting"]["ambient"], json!([0.25, 0.25, 0.25]));
        assert_eq!(list[1]["lighting"]["owner"], json!("0xe3d00040"));
        assert_eq!(fp.data["same_lighting"], json!(true));
        assert!(fp.detail.contains("same lighting"), "{}", fp.detail);
        // The arms bright and the body dark: the stage names the split.
        let s = first_person_scene(owner, &[(arms, 0.6), (body, 0.05)]);
        let r = explain_with(&s, Some(&p), owner, None, Ok(facts(3)), &|_, _| Err("no tags".into()), Some(body)).unwrap();
        let fp = r.stages.iter().find(|s| s.stage == "first_person").unwrap();
        assert_eq!(fp.data["same_lighting"], json!(false));
        assert!(fp.detail.contains("DIFFERS"), "{}", fp.detail);
        // An object with no first-person instance has no such stage.
        let s = scene(&[5], &[(5, 1)]);
        let r = explain(&s, None, 5, None, Ok(facts(3))).unwrap();
        assert!(r.stages.iter().all(|s| s.stage != "first_person"));
    }

    fn two_view_scene(objects: &[u32]) -> Arc<FrameScene> {
        let mut b = SceneBuilder::default();
        b.begin(SceneId { map_epoch: 1, frame: 9, tick: 4 });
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
        // The texture camera's copy is drawn first and has one cluster.
        b.open_view(ViewKey { kind: ViewKind::Game, player: 255, view: 128 }, camera).unwrap();
        b.set_clusters([9]).unwrap();
        b.set_cluster_gather(ClusterGather {
            mode: 0,
            visible: vec![9],
            structure: vec![9],
            objects: Vec::new(),
            source: VisibilitySource::Rust,
            start: None, eye_outside: false, total_clusters: 0,
        })
        .unwrap();
        b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera).unwrap();
        b.set_clusters([3, 4]).unwrap();
        b.set_cluster_gather(ClusterGather {
            mode: 0,
            visible: vec![3, 4],
            structure: vec![3, 4],
            objects: objects.to_vec(),
            source: VisibilitySource::Rust,
            start: None, eye_outside: false, total_clusters: 0,
        })
        .unwrap();
        b.seal(Stamp::default()).unwrap()
    }

    #[test]
    fn the_default_view_is_the_main_one_and_all_lists_each() {
        let h = 0xe100_0007;
        let s = two_view_scene(&[h]);
        let r = explain(&s, None, h, None, Ok(facts(3))).unwrap();
        assert_eq!(r.view, "game:0:0");
        let list = r.stages.iter().find(|s| s.stage == "object_list").unwrap();
        assert_eq!(list.verdict, "pass");
        let cluster = r.stages.iter().find(|s| s.stage == "cluster").unwrap();
        assert_eq!(cluster.data["visible_cluster_list"], json!([3, 4]));

        let all = explain(&s, None, h, Some("all"), Ok(facts(3))).unwrap();
        assert_eq!(all.view, "game:0:0");
        let keys: Vec<_> = all.views.iter().map(|v| v.view.as_str()).collect();
        assert_eq!(keys, ["game:255:128", "game:0:0"]);
        let verdict = |v: &RenderObject| v.stages.iter().find(|s| s.stage == "object_list").unwrap().verdict.clone();
        assert_eq!((verdict(&all.views[0]).as_str(), verdict(&all.views[1]).as_str()), ("fail", "pass"));
        let tex = explain(&s, None, h, Some("game:255:128"), Ok(facts(3))).unwrap();
        assert_eq!(tex.view, "game:255:128");
    }

    #[test]
    fn the_object_list_fail_names_the_reached_clusters_and_the_start() {
        let s = scene(&[], &[]);
        let p = page(gather_note(Vec::new()), &[]);
        let r = explain(&s, Some(&p), 0xe591_027a, None, Ok(facts(9))).unwrap();
        let list = r.stages.iter().find(|s| s.stage == "object_list").unwrap();
        assert_eq!(list.data["visible_cluster_list"], json!([3, 4]));
        assert_eq!(list.data["start_cluster"], json!(3));
    }
    #[test]
    fn a_sorted_layer_keeps_its_view_and_the_same_parts_mirror_draw() {
        use native_render::object_tap::{DrawTap, Pass, pass_label, pass_scope};

        let draw = || DrawTap {
            pass: pass_label(),
            part: 17,
            key: Some((2, 3)),
            outcome: "encoded".into(),
            packets: 1,
            ..Default::default()
        };
        let layer = |view| {
            let _tap = pass_scope(Pass::Layer { view, layer: 15 });
            draw()
        };
        let records = {
            let _tap = pass_scope(Pass::Objects { view: 1, slot: "late", mirror: true });
            [layer(0), layer(1), draw()]
        };
        assert_eq!(pass_label(), "objects");
        let labels = |view| {
            let stage = gpu_stage(&records, view, true);
            let data: RenderObjectGpu = serde_json::from_value(stage.data).unwrap();
            data.draws.into_iter().map(|d| d.pass).collect::<Vec<_>>()
        };
        assert_eq!(labels(0), ["objects:view0:layer15"]);
        assert_eq!(labels(1), ["objects:view1:layer15", "objects:view1:late:mirror"]);
    }

    #[test]
    fn the_gpu_stage_reports_encoded_and_dropped_draws_per_view() {
        use native_render::object_tap::DrawTap;
        let s = scene(&[0xe591_027a], &[(0xe591_027a, 1)]);
        let mut out = explain(&s, None, 0xe591_027a, None, Ok(facts(3))).unwrap();
        // Nothing recorded: armed by this ask.
        add_gpu_stage(&mut out, &[], false);
        let g = out.stages.last().unwrap();
        assert_eq!((g.stage.as_str(), g.verdict.as_str()), ("gpu", "unknown"));
        assert!(g.detail.contains("armed by this ask"));
        // One encoded draw in this view, one dropped in another.
        let encoded = DrawTap {
            pass: "objects:view0:opaque".into(),
            outcome: "encoded".into(),
            packets: 1,
            ranges: vec![(0, 36)],
            target: (640, 480),
            pixel_argb: Some([[0x7f01_0000; 9], [0xff00_0044; 9]]),
            fitted_light: Some(true),
            ambient_fill: Some(true),
            ..Default::default()
        };
        let other = DrawTap { pass: "objects:view1:opaque".into(), outcome: "dropped".into(), reason: Some("x".into()), ..Default::default() };
        let mut out = explain(&s, None, 0xe591_027a, None, Ok(facts(3))).unwrap();
        add_gpu_stage(&mut out, &[encoded.clone(), other], true);
        let g = out.stages.last().unwrap();
        assert_eq!(g.verdict, "pass");
        let data: RenderObjectGpu = serde_json::from_value(g.data.clone()).unwrap();
        assert!(data.was_armed);
        assert_eq!(data.draws.len(), 1, "only this view's draws");
        assert_eq!(data.draws[0].ranges, vec![[0, 36]]);
        assert_eq!(data.draws[0].target, [640, 480]);
        assert_eq!(data.draws[0].pixel_argb, encoded.pixel_argb);
        assert_eq!(data.draws[0].fitted_light, Some(true));
        assert_eq!(data.draws[0].ambient_fill, Some(true));
        // Every draw dropped: the stage fails and names the stop.
        let dropped = DrawTap { outcome: "dropped".into(), reason: Some("object pipeline pending or invalid".into()), ..encoded };
        let mut out = explain(&s, None, 0xe591_027a, None, Ok(facts(3))).unwrap();
        add_gpu_stage(&mut out, &[dropped], true);
        assert_eq!(out.stages.last().unwrap().verdict, "fail");
        assert!(out.reason.as_deref().unwrap_or("").contains("pipeline pending"));
    }

    #[test]
    fn the_gpu_stage_lists_every_part_across_passes_and_the_planned_never_encoded() {
        use native_render::object_tap::DrawTap;
        let s = scene(&[0xe58400fb], &[(0xe58400fb, 5)]);
        let d = |pass: &str, part: usize, outcome: &str| DrawTap {
            pass: pass.into(),
            part,
            outcome: outcome.into(),
            packets: usize::from(outcome == "encoded"),
            ranges: vec![(0, 36)],
            ..Default::default()
        };
        let mut recs = vec![
            d("objects:view0:opaque", 0, "encoded"),
            d("objects:view0:opaque", 1, "encoded"),
            d("objects:view0:late", 2, "encoded"),
            d("objects:view0:late:mirror", 2, "encoded"),
            d("objects:view0:held", 3, "dropped"),
        ];
        for part in 0..5 {
            recs.push(d("objects:view0:planned", part, "planned"));
        }
        let mut out = explain(&s, None, 0xe58400fb, None, Ok(facts(3))).unwrap();
        add_gpu_stage(&mut out, &recs, true);
        let data: RenderObjectGpu = serde_json::from_value(out.stages.last().unwrap().data.clone()).unwrap();
        let by = |o: &str| data.draws.iter().filter(|d| d.outcome == o).map(|d| d.part).collect::<Vec<_>>();
        assert_eq!(by("encoded"), [0, 1, 2, 2]);
        assert_eq!(by("dropped"), [3]);
        assert_eq!(by("planned"), [4]);
        assert_eq!(data.draws.len(), 6);
    }

    /// The Blood Gulch warthog: the scene names the hull's parts s1p0 and
    /// s1p1, its draws are lit parts 36 and 37. A planned record is met by
    /// the draw of its section and part, never by a lit index that only
    /// happens to equal its index in the section.
    #[test]
    fn a_planned_part_is_met_by_its_sections_draw_not_by_lit_index() {
        use native_render::object_tap::DrawTap;
        let s = scene(&[0xe2b0_003f], &[(0xe2b0_003f, 3)]);
        let draw = |part: usize, key: (u16, u8)| DrawTap {
            pass: "objects:view0:opaque".into(),
            part,
            key: Some(key),
            outcome: "encoded".into(),
            packets: 1,
            ranges: vec![(0, 36)],
            ..Default::default()
        };
        let planned = |section: u16, part: u8| DrawTap {
            pass: "objects:view0:planned".into(),
            part: usize::from(part),
            key: Some((section, part)),
            outcome: "planned".into(),
            ..Default::default()
        };
        // Lit part 0 is s0p0; s1p0 drew as lit part 36, s1p1 as 37; s1p5
        // made no draw.
        let recs = [draw(0, (0, 0)), draw(36, (1, 0)), draw(37, (1, 1)), planned(0, 0), planned(1, 0), planned(1, 1), planned(1, 5)];
        let mut out = explain(&s, None, 0xe2b0_003f, None, Ok(facts(3))).unwrap();
        add_gpu_stage(&mut out, &recs, true);
        let g = out.stages.last().unwrap();
        let data: RenderObjectGpu = serde_json::from_value(g.data.clone()).unwrap();
        let planned: Vec<_> = data.draws.iter().filter(|d| d.outcome == "planned").map(|d| (d.section, d.section_part)).collect();
        assert_eq!(planned, [(Some(1), Some(5))], "only s1p5 made no draw");
        assert_eq!(data.draws.iter().filter(|d| d.outcome == "encoded").count(), 3);
        assert!(g.detail.contains("s1p0 (lit part 36) encoded"), "{}", g.detail);
    }
}
