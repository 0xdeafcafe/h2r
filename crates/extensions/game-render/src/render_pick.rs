//! `render.pick`'s source (docs/extensions/agent/agent-api-render-checks.md,
//! "render.pick"): what is under one point of a view at the last sealed
//! frame. The ray is the view's own camera through the point; it is cast at
//! the drawn world's triangles (`native_render::world_pick`, through the
//! world host) and at the bounding spheres of the objects the view's gather
//! listed. The hits come back nearest first, a structure hit with the
//! native draw parts that share its material, named as `render.toggle`
//! takes them (`structure.*`).

use agent_proto_render::{PickHit, PickPart, PickTransparent, RenderPick, RenderPickParams, pick_kind};
use frame_scene::{FrameScene, LayerOwner, RenderCamera};
use guest_layout::GuestMemory;
use native_render::structure_toggles::Target;
use native_render::world::Owner;
use render_bridge::native_scene_lists::{ObjectFacts, object_facts};
use render_bridge::native_world::{StructureHit, StructurePick};

/// Hits answered when the call gives no `limit`.
const DEFAULT_LIMIT: usize = 8;

/// Registers the source with the agent.
pub fn install() {
    crate::render_agent::set_pick_source(source);
}

pub(crate) fn source(m: &mut dyn GuestMemory, p: &RenderPickParams) -> Result<RenderPick, String> {
    let scene = render_bridge::scene_step::last().ok_or("no scene has sealed yet")?;
    let index = view_index(&scene, p.view.as_deref())?;
    let view = &scene.views[index];
    let live = game_core::level_boot::editor().then(native_render::live_view::current).flatten();
    let camera = pick_camera(view.key, display_lens(view.camera), live);
    let [top, left, bottom, right] = view.camera.viewport;
    let window = crate::render_aspect::layout_report()
        .map(|((w, h), ..)| [w, h])
        .unwrap_or([
            u32::try_from(i32::from(right) - i32::from(left)).unwrap_or(0),
            u32::try_from(i32::from(bottom) - i32::from(top)).unwrap_or(0),
        ]);
    let ndc = ndc_of(p, window)?;
    let (origin, dir) = camera.ray(ndc);
    let structure = render_bridge::native_world::pick_structure(m, origin, dir, camera.far);
    let objects: Vec<Candidate> = scene
        .cluster_gathers
        .get(index)
        .and_then(Option::as_ref)
        .map(|g| g.objects.as_slice())
        .unwrap_or(&[])
        .iter()
        .filter_map(|&handle| {
            Some(Candidate {
                handle,
                facts: object_facts(m, handle).ok()?,
            })
        })
        .collect();
    let map = crate::health::loaded_map_name(m).ok();
    let names = map.map(|map| crate::world_pick_agent::tag_names(&map)).unwrap_or_default();
    let layers = layer_parts(&scene, index);
    let scene_id = scene.id.frame;
    let opaque = structure.as_ref().ok().and_then(|pick| {
        pick.hits
            .iter()
            .filter(|h| !h.hit.transparent)
            .map(|h| h.hit.distance)
            .min_by(f32::total_cmp)
    });
    let wanted = p.transparents.then(|| {
        // The parts the frame draws in the layers the world pass does not
        // own, besides the world's own transparents (layer 15).
        let extra: Vec<(Owner, u32)> = layers
            .iter()
            .filter(|l| !OPAQUE_LAYERS.contains(&l.layer))
            .map(|l| (l.owner, l.part))
            .collect();
        render_bridge::native_world::pick_parts(m, origin, dir, camera.far, &extra)
    });
    let mut answer = assemble(
        Pose {
            frame: scene_id,
            view: view.key.to_string(),
            window,
            origin,
            dir,
            camera,
        },
        structure,
        &objects,
        &layers,
        &|index| names.get(&index).cloned(),
        p.limit.unwrap_or(DEFAULT_LIMIT),
    );
    match wanted {
        Some(Ok(hits)) => answer.transparents = Some(transparents(opaque, hits, &layers, &|index| names.get(&index).cloned())),
        Some(Err(why)) => answer.notes.push(format!("transparents not tested: {why}")),
        None => {}
    }
    Ok(answer)
}

/// The layers the world pass draws opaque geometry in: not `transparents`.
const OPAQUE_LAYERS: [u8; 2] = [1, 3];

/// The layer of the world's sorted transparents.
const TRANSPARENT_LAYER: u8 = 15;

/// The display lens the frame draws a view through: its projection factor
/// widens the guest's. Under it a window point is where the pixel is.
pub(crate) fn display_lens(camera: RenderCamera) -> RenderCamera {
    native_render::camera::display_camera(camera, crate::native_world_glue::projection_factor())
}

/// Between seals the display moves game view zero to the editor eye
/// (`native_render::head_present::placed`). Keep its projection, including
/// the margin, and cast from the same eye even while the game is held.
fn pick_camera(
    key: frame_scene::ViewKey,
    camera: RenderCamera,
    live: Option<native_render::live_view::Eye>,
) -> RenderCamera {
    if key.kind == frame_scene::ViewKind::Game && key.view == native_render::live_view::VIEW
        && let Some(eye) = live
    {
        return RenderCamera { position: eye.position, forward: eye.forward, up: eye.up, ..camera };
    }
    camera
}

/// The scene's view `name` (a view key), or the main player view.
pub(crate) fn view_index(scene: &FrameScene, name: Option<&str>) -> Result<usize, String> {
    match name {
        None => crate::render_object::main_view(scene)
            .ok_or_else(|| "the sealed scene has no game view".to_owned()),
        Some(name) => scene
            .views
            .iter()
            .position(|v| v.key.to_string() == name)
            .ok_or_else(|| {
                format!(
                    "the sealed scene has no view {name} (it has: {})",
                    scene
                        .views
                        .iter()
                        .map(|v| v.key.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }),
    }
}

/// The structure's items of each layer pass of the view: `(layer, owner,
/// part, shader tag index)`, for the layers the world pass does not own.
fn layer_parts(scene: &FrameScene, index: usize) -> Vec<LayerPart> {
    let Some(view) = scene.views.get(index) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for pass in scene.layers_of(view) {
        for item in scene.items_of(pass) {
            let owner = match item.owner {
                LayerOwner::Cluster(c) => Owner::Cluster(c.into()),
                LayerOwner::Placement(i) => Owner::Instance(i.into()),
                LayerOwner::Object(_) => continue,
            };
            out.push(LayerPart {
                layer: pass.layer,
                owner,
                part: u32::from(item.key.part),
                shader: item.key.shader & 0xffff,
            });
        }
    }
    out
}

/// One structure item of a layer pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerPart {
    pub layer: u8,
    pub owner: Owner,
    pub part: u32,
    /// The item's shader, by tag index.
    pub shader: u32,
}

/// An object the view's gather listed, with what the guest holds of it.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub handle: u32,
    pub facts: ObjectFacts,
}

/// Where the ray starts and for which view.
pub struct Pose {
    pub frame: u64,
    pub view: String,
    pub window: [u32; 2],
    pub origin: [f32; 3],
    pub dir: [f32; 3],
    pub camera: RenderCamera,
}

/// A window point as the camera's `-1..=1` clip coordinates (x right, y
/// up): `fraction`s are of the window, `pixels` from its top left.
pub fn ndc_of(p: &RenderPickParams, window: [u32; 2]) -> Result<[f32; 2], String> {
    let fraction = match p.unit.as_deref() {
        Some("fraction") => true,
        Some("pixels") => false,
        _ => p.x <= 1.0 && p.y <= 1.0,
    };
    let (u, v) = if fraction {
        (p.x, p.y)
    } else {
        if window[0] == 0 || window[1] == 0 {
            return Err("the window's size is not known yet".into());
        }
        (p.x / window[0] as f32, p.y / window[1] as f32)
    };
    if u > 1.0 || v > 1.0 {
        return Err(format!(
            "the point ({}, {}) is outside the {}x{} window",
            p.x, p.y, window[0], window[1]
        ));
    }
    Ok([u * 2.0 - 1.0, 1.0 - v * 2.0])
}

/// The non-opaque structure parts a ray crosses, nearest first. `hits` are
/// the world's transparent parts and the parts of `layers`' non-opaque
/// layers the ray met (`render_bridge::native_world::pick_parts`); a
/// transparent part is in layer 15 and in each of `layers` that names it. A
/// part is `behind_opaque` when the nearest opaque structure hit
/// (`opaque`, its distance) is nearer.
pub fn transparents(
    opaque: Option<f32>,
    hits: Vec<StructureHit>,
    layers: &[LayerPart],
    name: &dyn Fn(u32) -> Option<String>,
) -> Vec<PickTransparent> {
    let mut out = Vec::new();
    for h in hits {
        let w = h.hit;
        let (cluster, instance) = match w.owner {
            Owner::Cluster(c) => (u16::try_from(c).ok(), None),
            Owner::Instance(i) => (None, u16::try_from(i).ok()),
        };
        let mut in_layers: Vec<u8> = layers
            .iter()
            .filter(|l| l.owner == w.owner && l.part == w.part && !OPAQUE_LAYERS.contains(&l.layer))
            .map(|l| l.layer)
            .collect();
        if w.transparent {
            in_layers.push(TRANSPARENT_LAYER);
        }
        in_layers.sort_unstable();
        in_layers.dedup();
        let behind_opaque = opaque.is_some_and(|d| d < w.distance);
        for layer in in_layers {
            out.push(PickTransparent {
                cluster,
                instance,
                part: w.part,
                layer,
                shader: h
                    .shader
                    .map(|s| name(s).unwrap_or_else(|| format!("tag {s:#06x}"))),
                distance: w.distance,
                point: w.point,
                behind_opaque,
                toggle: Target::Part(w.owner, w.part).toggle(),
            });
        }
    }
    out.sort_by(|a, b| a.distance.total_cmp(&b.distance).then(a.layer.cmp(&b.layer)));
    out
}

/// The answer: structure and object hits of one ray, nearest first.
/// `layers` are the view's layer-pass structure items; `name` gives a tag's
/// name by its index.
pub fn assemble(
    pose: Pose,
    structure: Result<StructurePick, String>,
    objects: &[Candidate],
    layers: &[LayerPart],
    name: &dyn Fn(u32) -> Option<String>,
    limit: usize,
) -> RenderPick {
    let mut out = RenderPick {
        frame: pose.frame,
        view: pose.view,
        window: pose.window,
        origin: pose.origin,
        direction: pose.dir,
        ..Default::default()
    };
    let mut hits: Vec<PickHit> = Vec::new();
    match structure {
        Ok(pick) => {
            for h in pick.hits {
                let w = h.hit;
                let (cluster, instance) = match w.owner {
                    Owner::Cluster(c) => (u16::try_from(c).ok(), None),
                    Owner::Instance(i) => (None, u16::try_from(i).ok()),
                };
                let mut parts: Vec<(u8, u32)> = h.same_material.clone();
                parts.extend(
                    layers
                        .iter()
                        .filter(|l| l.owner == w.owner && h.shader == Some(l.shader))
                        .map(|l| (l.layer, l.part)),
                );
                parts.sort_unstable();
                parts.dedup();
                hits.push(PickHit {
                    kind: pick_kind::STRUCTURE.into(),
                    distance: w.distance,
                    point: w.point,
                    cluster,
                    instance,
                    bsp: Some(pick.bsp),
                    material: Some(w.material).filter(|m| *m != u16::MAX),
                    part: Some(w.part),
                    triangle: Some(w.triangle),
                    bary: Some(w.bary),
                    vertices: Some(w.vertices),
                    shader: h
                        .shader
                        .map(|s| name(s).unwrap_or_else(|| format!("tag {s:#06x}"))),
                    parts: parts
                        .into_iter()
                        .map(|(layer, part)| PickPart {
                            layer,
                            part,
                            toggle: Target::Part(w.owner, part).toggle(),
                        })
                        .collect(),
                    tested: "triangles".into(),
                    ..Default::default()
                });
            }
        }
        Err(why) => out.notes.push(format!("structure not tested: {why}")),
    }
    let mut skipped = 0;
    for c in objects {
        let f = &c.facts;
        if f.header_flags & 0x10 != 0 || f.body_flags & 1 != 0 {
            skipped += 1;
            continue;
        }
        let Some(distance) = native_render::world_pick::ray_sphere(
            pose.origin,
            pose.dir,
            f.bound_centre,
            f.bound_radius,
        )
        .filter(|d| *d <= pose.camera.far) else {
            continue;
        };
        hits.push(PickHit {
            kind: pick_kind::OBJECT.into(),
            distance,
            point: [0, 1, 2].map(|k| pose.origin[k] + pose.dir[k] * distance),
            cluster: Some(f.cluster).filter(|c| *c != u16::MAX),
            handle: Some(format!("{:#010x}", c.handle)),
            id: Some(format!("{:#010x}", c.handle)),
            definition: Some(
                name(f.definition & 0xffff)
                    .unwrap_or_else(|| format!("tag {:#010x}", f.definition)),
            ),
            tested: "bounding_sphere".into(),
            ..Default::default()
        });
    }
    if skipped > 0 {
        out.notes.push(format!(
            "{skipped} deleted or hidden objects in the view's list were left out"
        ));
    }
    out.notes.push(
        "objects are tested by bounding sphere, which is wider than the model; a nearer sphere may hide behind a nearer wall, so read distances".into(),
    );
    hits.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    hits.truncate(limit);
    out.hits = hits;
    out
}

#[cfg(test)]
mod tests;
