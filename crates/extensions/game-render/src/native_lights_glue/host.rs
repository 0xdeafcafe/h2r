//! The scene's lights drawn as spheres over the structure
//! ([`Glue::frame_light_items`]): the guest's chosen lights
//! (`render_bridge::native_lights::chosen`, docs/engine/native-render/lighting/vibey-lighting.md)
//! and the host's own (`render_bridge::native_lights::host`,
//! docs/extensions/forge/forge-monitor-appearance.md, ML5), sphere lights with no guest
//! record. Each draws its layers 12 and 13 over the world's structure
//! parts its sphere meets and the open view's object parts, in the view's
//! target, as one external pass a light. A chosen light the view step
//! shadowed draws its shadow sequence first ([`shadow`]): its casters into
//! target 9, the map frozen, its layers 11 and 14. No shader gel is drawn.
//! The object parts' passes resolve as a gathered object entry's
//! ([`first_person`]).
mod first_person;
pub(crate) mod shadow;

use super::*;
use native_render::lighting::Lighting;
use render_bridge::native_lights::chosen::ChosenLight;
use render_bridge::native_lights::chosen::first_person::FirstPersonPart;
use render_bridge::native_lights::host::HostLight;

/// A light the passes draw as a sphere over the structure: a host light
/// or a chosen one.
#[derive(Clone, Copy)]
pub(super) struct Sphere<'a> {
    pub origin: [f32; 3],
    pub radius: f32,
    pub constants: &'a LightConstants,
    /// Drawn as a spot (docs/engine/native-render/lighting/flashlight-spot.md):
    /// layer 12 takes `engine::light_passes::spot_implementation`.
    pub spot: bool,
}

impl Sphere<'_> {
    /// The same light drawn as a spot.
    fn as_spot(self) -> Self {
        Self { spot: true, ..self }
    }

    /// Whether Evolved and Dynamic draw the light as a spot: a gelled
    /// first-person cone (`engine::light_passes::takes_spot`).
    fn takes_spot(&self) -> bool {
        let c = self.constants;
        engine::light_passes::takes_spot(c.flags, c.definition_flags as u8, c.gel.is_some())
    }
}

impl<'a> From<&'a HostLight> for Sphere<'a> {
    fn from(l: &'a HostLight) -> Self {
        Self {
            origin: l.origin,
            radius: l.radius,
            constants: &l.constants,
            spot: false,
        }
    }
}

impl<'a> From<&'a ChosenLight> for Sphere<'a> {
    fn from(l: &'a ChosenLight) -> Self {
        Self {
            origin: l.origin,
            radius: l.radius,
            constants: &l.constants,
            spot: false,
        }
    }
}

/// The whole target: [`intersect_scissor`] crops it to the view's.
const WHOLE: [u32; 4] = [0, 0, u32::MAX / 2, u32::MAX / 2];

/// The parts a host light draws, as `(layer, implementation, part)` in
/// the order the guest's lists draw them: layer 12's parts by their place
/// in the world's indices, then layer 13's. A part is in when its bounds
/// meet the light's sphere and its material is one the passes hold; the
/// implementation is the engine's choice for the light's flags and the
/// material's integer input 4 (`engine::light_passes::implementation`;
/// for a spot, `spot_implementation`), and a layer with none draws nothing.
pub(super) fn parts<'a>(
    draws: impl Iterator<Item = &'a WorldDraw>,
    materials: &HashMap<u16, LitMaterial>,
    light: Sphere<'_>,
) -> Vec<(usize, usize, WorldDraw)> {
    let c = light.constants;
    let mut met: Vec<&WorldDraw> = draws
        .filter(|d| d.bounds.meets_sphere(light.origin, light.radius))
        .collect();
    met.sort_by_key(|d| (d.first_index, d.index_count));
    let mut out = Vec::new();
    for layer in [DIFFUSE_LAYER, SPECULAR_LAYER] {
        for d in &met {
            let Some(m) = materials.get(&d.material) else {
                continue;
            };
            let int_input = m.instance.ints[4] as u16;
            let imp = if light.spot {
                engine::light_passes::spot_implementation(layer as u32, c.flags, c.definition_flags as u8, int_input, c.gel.is_some())
            } else {
                engine::light_passes::implementation(layer as u32, c.flags, c.definition_flags as u8, int_input)
            };
            if let Some(imp) = imp {
                out.push((layer, imp as usize, **d));
            }
        }
    }
    out
}

/// Whether a light that meets no Halo 2 lit part is a draw not made: not
/// when a Halo 3 surface took it (`h3_handles`, the lights
/// `h3_render::lights::offer` was given), which lights those in its own
/// pass.
fn no_lit_part_is_a_gap(h3_handles: &std::collections::HashSet<u32>, handle: u32) -> bool {
    !h3_handles.contains(&handle)
}

/// A ranked or host light that draws nothing this frame: counted
/// (`native_lights_scene_dropped`) and named once by its handle and `why`
/// (docs/engine/native-render/lighting/native-lights.md, "Counters").
fn unlit(handle: u32, why: &str) {
    timeline::native::Stage::Lights.count(timeline::native::Metric::SceneDropped, 1);
    render_bridge::gap::once(format_args!("one_frame: light {handle:#x} {why}"));
}

impl Glue {
    pub(super) fn frame_light_items(
        &self,
        mem: &mut dyn GuestMemory,
        lights: &[frame_scene::Light],
        host_lights: &[frame_scene::Light],
        beyond_guest: &[frame_scene::Light],
        glow: &[frame_scene::Light],
        guest_casts: &[u32],
        clusters: &[u16],
        placements: &[u16],
        fpu: engine::light_constants::Fpu,
    ) {
        // A Halo 3 level's surfaces take the view's lights in their own
        // passes under every Lighting value (docs/games/h3/dynamic-lighting.md).
        let mut h3_handles = std::collections::HashSet::new();
        if h3_render::objects::level().is_some() {
            let view = render_bridge::one_frame::scene_view(mem.u32(engine::render_loop::occlusion::guest::VIEW_INDEX).unwrap_or(0));
            let taken = lights.iter().chain(beyond_guest).chain(host_lights).filter_map(|l| match h3_render::lights::of_scene(l) {
                Ok(light) => {
                    h3_handles.insert(l.handle);
                    Some(light)
                }
                // Black: it adds nothing.
                Err(h3_render::lights::Refusal::Dark) => None,
                Err(why) => {
                    logging::warn_once!(target: "native_render", "halo 3 surfaces: a light is not drawn on them ({why:?}; light {:#x}, the first so refused)", l.handle);
                    None
                }
            });
            h3_render::lights::offer(view as u8, taken.collect());
        }
        // A light a Halo 3 surface took lights those surfaces in their own
        // pass; that it meets no Halo 2 lit part is not a gap.
        let no_part = |handle: u32| {
            if !no_lit_part_is_a_gap(&h3_handles, handle) {
                return;
            }
            unlit(handle, "meets no lit part in the view");
        };
        // Every light handed to the host: what the view's ranking drew and
        // the host's own (`native_lights_examined`).
        let handed = lights.len() + host_lights.len() + beyond_guest.len() + glow.len();
        timeline::native::Stage::Lights.count(timeline::native::Metric::Examined, handed as u64);
        let Some(ready) = scene_drawn(self.ready(mem)) else { return };
        // Lighting Dynamic shadows each light the guest draws that has a
        // source (docs/engine/native-render/lighting/dynamic-lighting.md, slice 6): the view's
        // world stage plans them, ranked for the view, and its receivers
        // look each up instead of the guest's map or the atlas tile.
        let dynamic = native_render::sun_world::receive_enabled();
        if dynamic {
            let view = render_bridge::one_frame::scene_view(mem.u32(engine::render_loop::occlusion::guest::VIEW_INDEX).unwrap_or(0));
            let offered = lights.iter().filter_map(native_render::local_shadows::Candidate::of).collect();
            native_render::local_shadows::offer(view as u8, offered);
        }
        for light in lights {
            if dynamic && native_render::local_shadows::Source::of(light).is_some() {
                let Some(draw) = render_bridge::native_lights::chosen::ready(light, true) else {
                    unlit(light.handle, "constants or animated gel");
                    continue;
                };
                // A part still loading keeps the light for this frame, as its
                // other passes are; it never falls back to the guest's map.
                let _ = scene_drawn(self.shadowed_light(mem, &ready, light, &draw, (clusters, placements), false, true));
                continue;
            }
            // A light the view step shadowed draws its shadow sequence;
            // with no caster it draws unshadowed, as the passes drop the
            // shadow byte (`0x0003119b`).
            if light.shadowed() {
                let Some(draw) = render_bridge::native_lights::chosen::ready(light, true) else {
                    unlit(light.handle, "constants or animated gel");
                    continue;
                };
                let view = (clusters, placements);
                if scene_drawn(self.shadowed_light(mem, &ready, light, &draw, view, false, false)) != Some(false) {
                    continue;
                }
            }
            let Some(draw) = render_bridge::native_lights::chosen::ready(light, false) else {
                unlit(light.handle, "constants or animated gel");
                continue;
            };
            // A cone the guest drew unshadowed that the renderer shadows
            // (Shadows Ultra, the flashlight first) draws its shadowed
            // sequence where the frame shadows cones; this unshadowed
            // pass is then drawn where it does not.
            let cones = if guest_casts.contains(&light.handle) {
                self.cone_sequence(mem, &ready, light, (clusters, placements))
            } else {
                None
            };
            // A gelled first-person cone (the flashlight) draws retail's
            // program in Retail frames and its spot, the gel program, in
            // Evolved and Dynamic frames
            // (docs/engine/native-render/lighting/flashlight-spot.md).
            let sphere = Sphere::from(&draw);
            if sphere.takes_spot() && native_render::glow_lights::spot_active() {
                let view = (clusters, placements);
                let retail = scene_drawn(self.host_light(mem, &ready, sphere, view, None, cones, Draws::Replaced));
                let spot = scene_drawn(self.host_light(mem, &ready, sphere.as_spot(), view, None, cones, Draws::Spot));
                if retail == Some(false) && spot == Some(false) {
                    no_part(light.handle);
                }
                continue;
            }
            if scene_drawn(self.host_light(mem, &ready, sphere, (clusters, placements), None, cones, Draws::Every)) == Some(false) {
                no_part(light.handle);
            }
        }
        for light in host_lights {
            let Some(draw) = render_bridge::native_lights::host::constants(mem, light, fpu) else {
                unlit(light.handle, "host constants");
                continue;
            };
            if scene_drawn(self.host_light(mem, &ready, Sphere::from(&draw), (clusters, placements), None, None, Draws::Host)) == Some(false) {
                no_part(light.handle);
            }
        }
        // The glow lights (docs/engine/native-render/lighting/glow-lights.md):
        // host lights whose stages Evolved and Dynamic frames alone draw
        // (`RunPass::glow`). One still loading is kept for the next frame.
        for light in glow {
            let Some(draw) = render_bridge::native_lights::host::constants(mem, light, fpu) else {
                unlit(light.handle, "glow constants");
                continue;
            };
            let Some(Some(prepared)) =
                scene_drawn(self.lit_prepared(mem, &ready, Sphere::from(&draw), (clusters, placements), None))
            else {
                continue;
            };
            push(&*mem, frame_types::Slot::Opaque, Box::new(RunPass::glow(prepared)));
        }
        // Vibey's own lights: the lit ones the guest did not draw, as stages an
        // Vibey frame alone records. A light with no constants or a shader gel
        // the guest's passes would make is not drawn. A cone the choice
        // shadows (`light.shadowed()`, Shadows Ultra) pushes its shadow
        // sequence too, drawn where the frame shadows cones; its unshadowed
        // draw is then drawn where it does not.
        for light in beyond_guest {
            let Some(draw) = render_bridge::native_lights::chosen::ready(light, false) else { continue };
            let mut cones = None;
            if light.shadowed() {
                cones = self.cone_sequence(mem, &ready, light, (clusters, placements));
            }
            let _ = scene_drawn(self.host_light(
                mem,
                &ready,
                Sphere::from(&draw),
                (clusters, placements),
                Some(Lighting::Vibey),
                cones,
                Draws::Every,
            ));
        }
    }

    /// The shadow sequence of a cone the choice shadows ([`Self::shadowed_light`]
    /// with its passes taken in Vibey frames with Shadows Ultra alone), and the
    /// gate the cone's unshadowed draw takes: [`Cones::Unshadowed`] when the
    /// sequence is in the frame. A cone with no caster draws unshadowed, as
    /// the guest's passes drop the shadow byte; one that cannot be drawn
    /// (missing constants or projection, a part loading) is marked kept and
    /// draws unshadowed.
    fn cone_sequence(
        &self,
        mem: &mut dyn GuestMemory,
        ready: &Arc<Ready>,
        light: &frame_scene::Light,
        view: (&[u16], &[u16]),
    ) -> Option<Cones> {
        let kept = || frame_builder().push(FrameOp::Cone(ConeMark::Kept));
        let Some(draw) = render_bridge::native_lights::chosen::ready(light, true) else {
            render_bridge::gap::once(format_args!("one_frame: cone {:#x} shadowed constants or animated gel", light.handle));
            kept();
            return None;
        };
        match scene_drawn(self.shadowed_light(mem, ready, light, &draw, view, true, false)) {
            Some(true) => {
                frame_builder().push(FrameOp::Cone(ConeMark::Drawn));
                Some(Cones::Unshadowed)
            }
            Some(false) => None,
            None => {
                kept();
                None
            }
        }
    }

    /// Vibey's first-person lights over the first-person view's parts: each
    /// a stage of a Vibey frame alone after the view's own draw, over the
    /// object parts of `view` ([`Self::lit_prepared`] with no structure).
    pub(super) fn first_person_light_items(
        &self,
        mem: &mut dyn GuestMemory,
        scene: &frame_scene::FrameScene,
        view: &frame_scene::View,
        lights: &[frame_scene::Light],
    ) {
        let Some(ready) = scene_drawn(self.ready(mem)) else { return };
        for light in lights {
            let Some(draw) = render_bridge::native_lights::chosen::ready(light, false) else { continue };
            let prepared = scene_drawn(self.lit_prepared(
                mem,
                &ready,
                Sphere::from(&draw),
                (&[], &[]),
                Some((scene, view)),
            ));
            if let Some(Some(prepared)) = prepared {
                push_at(
                    view.key.view,
                    frame_types::Slot::Transparents,
                    Box::new(RunPass::only(prepared, Lighting::Vibey)),
                );
            }
        }
    }

    /// One sphere light's passes: its parts resolved with its constants,
    /// the whole view as the clip, and the draw pushed as a stage; `false`
    /// when none of its parts in the view draws (nothing is pushed). A part
    /// whose material has no pass in the layer or whose program the light
    /// cannot read is refused by name; a variant still building keeps the
    /// light for this frame.
    fn host_light(
        &self,
        mem: &mut dyn GuestMemory,
        ready: &Arc<Ready>,
        light: Sphere<'_>,
        view: (&[u16], &[u16]),
        only: Option<Lighting>,
        cones: Option<Cones>,
        draws: Draws,
    ) -> Result<bool, Keep> {
        let Some(prepared) = self.lit_prepared(mem, ready, light, view, None)? else {
            return Ok(false);
        };
        let stage = RunPass { light: prepared, only, cones, draws };
        push(&*mem, frame_types::Slot::Opaque, Box::new(stage));
        Ok(true)
    }

    /// A light's layers 12 and 13 prepared ([`Self::host_light`]); `None`
    /// when they draw nothing.
    fn lit_prepared(
        &self,
        mem: &mut dyn GuestMemory,
        ready: &Arc<Ready>,
        light: Sphere<'_>,
        (clusters, placements): (&[u16], &[u16]),
        open: Option<(&frame_scene::FrameScene, &frame_scene::View)>,
    ) -> Result<Option<PreparedLight>, Keep> {
        let world = ready.lights.get().ok_or(Keep::NoWorld)?;
        let c = light.constants;
        let wanted = parts(view_draws(world, clusters, placements), &world.materials, light);
        let mut planned: Vec<Planned> = Vec::new();
        let mut pending = false;
        for part in wanted {
            match world.resolve_parts(c, [part], false) {
                Ok(done) => {
                    for next in done {
                        match planned.last_mut() {
                            Some(last)
                                if last.placement.is_none() && next.placement.is_none()
                                    && last.material == next.material
                                    && last.layer == next.layer
                                    && Arc::ptr_eq(&last.compiled, &next.compiled) =>
                            {
                                last.ranges.extend(next.ranges);
                            }
                            _ => planned.push(next),
                        }
                    }
                }
                Err(Keep::MaterialPending) => pending = true,
                Err(why @ Keep::Refused(_)) => super::part_refused(&why),
                Err(why) => return Err(why),
            }
        }
        let objects: Vec<FirstPersonPart> = open_objects(light, open)?.into_iter().map(|(_, part)| part).collect();
        if !objects.is_empty() {
            let models = self.model_lights(mem, ready)?;
            let int_input = |shader| models.instances.get(&shader).map(|(_, i)| i.ints[4] as u16);
            for (layer, imp, k) in first_person::wanted(&objects, int_input, c, light.spot) {
                let part = &objects[k];
                let entry = first_person::model_entry(&models, part, imp as u8)
                    .ok_or(Keep::Unsupported("object light stream unavailable"))?;
                planned.extend(
                    super::skip_refused(world.resolve_model(c, &models, layer, &entry, &part.rows, None, false, part.aux_depth))?
                        .into_iter()
                        .flatten(),
                );
            }
            planned.sort_by_key(|p| p.layer);
        }
        if pending {
            return Err(Keep::MaterialPending);
        }
        if planned.is_empty() {
            return Ok(None);
        }
        Ok(Some(self.prepare_planned(&*mem, Arc::clone(ready), *c, planned, None, Some(WHOLE))?))
    }

    /// A shadowed light's passes ([`shadow`]): its caster and receiver
    /// groups resolved, then the whole sequence pushed (target 9's clear,
    /// the casters, the freeze, layers 11, 14, 12 and 13), or nothing while
    /// a part is loading. `Ok(false)` when it has no caster: nothing is
    /// pushed and the light draws unshadowed.
    ///
    /// A `local` light (Lighting Dynamic) takes the world stage's local
    /// shadow in place of the guest's: no caster draw, target 9 or freeze
    /// (the plan's faces are drawn by the world stage), its receivers look
    /// the light up by datum, and it always draws (`Ok(true)`).
    fn shadowed_light(
        &self,
        mem: &mut dyn GuestMemory,
        ready: &Arc<Ready>,
        scene: &frame_scene::Light,
        light: &ChosenLight,
        (clusters, placements): (&[u16], &[u16]),
        cone: bool,
        local: bool,
    ) -> Result<bool, Keep> {
        use frame_types::{Slot, TargetRef};
        let world = ready.lights.get().ok_or(Keep::NoWorld)?;
        let sphere = Sphere::from(light);
        let c = &light.constants;
        let mut met: Vec<WorldDraw> = view_draws(world, clusters, placements)
            .filter(|d| d.bounds.meets_sphere(sphere.origin, sphere.radius))
            .copied()
            .collect();
        met.sort_by_key(|d| (d.first_index, d.index_count));
        let objects = open_objects(sphere, None)?;
        let owner = scene.candidate.as_ref().and_then(|c| c.owner);
        let models = if objects.is_empty() { None } else { Some(self.model_lights(mem, ready)?) };
        let rows: Vec<shadow::ObjectRow> = objects
            .iter()
            .map(|(key, part)| shadow::ObjectRow {
                owner: shadow::owner_match(owner, *key),
                material: models.as_ref().and_then(|m| {
                    let layers = *m.layers.get(&part.shader)?;
                    let (_, instance) = m.instances.get(&part.shader)?;
                    Some((layers, instance.ints[4] as u16))
                }),
            })
            .collect();
        let groups = shadow::parts(c, &met, &world.materials, &rows);
        if groups.casters.is_empty() && !local {
            return Ok(false);
        }
        let (projection, map) = if local {
            ([0; native_render::shadow_look::PROJECTION_DWORDS], shadow::TARGET_9)
        } else {
            shadow::projection(scene).map_err(Keep::Unsupported)?
        };
        let resolve = |layer: usize, parts: &shadow::LayerParts, gel: Option<u32>| -> Result<Vec<Planned>, Keep> {
            let mut out = world.resolve_shadow_parts(c, layer, parts.world.clone(), gel)?;
            for &(imp, k) in &parts.objects {
                let models = models.as_ref().ok_or(Keep::Loading("the map's model shadow parts"))?;
                let part = &objects[k].1;
                let entry = first_person::model_entry(models, part, imp as u8)
                    .ok_or(Keep::Unsupported("object shadow stream unavailable"))?;
                out.extend(
                    super::skip_refused(world.resolve_shadow_model(c, layer, models, &entry, &part.rows, gel))?
                        .into_iter()
                        .flatten(),
                );
            }
            Ok(out)
        };
        let casters = if local { Vec::new() } else { resolve(CASTER_LAYER, &groups.casters, None)? };
        let receivers = resolve(RECEIVER_LAYER, &groups.receivers, c.gel)?;
        let opacity = resolve(OPACITY_LAYER, &groups.opacity, c.gel)?;
        let lit = self.lit_prepared(mem, ready, sphere, (clusters, placements), None)?;
        let frozen = shadow::Frozen::default();
        let prepare = |draws: Vec<Planned>, projected: bool| -> Result<Option<PreparedLight>, Keep> {
            if draws.is_empty() {
                return Ok(None);
            }
            let mut p = self.prepare_planned(&*mem, Arc::clone(ready), *c, draws, None, Some(WHOLE))?;
            p.projection = projected.then_some(projection);
            Ok(Some(p))
        };
        if local {
            // The receivers' vertex programs read the shadow block, whose
            // texture coordinates the lookup does not use.
            let receivers = prepare(receivers, false)?.map(|mut p| {
                p.local = Some(scene.handle);
                p
            });
            let opacity = prepare(opacity, false)?;
            if let Some(p) = receivers {
                push(&*mem, frame_types::Slot::Opaque, Box::new(RunPass::new(p)));
            }
            if let Some(p) = opacity {
                let scene_targets = (TargetRef::SceneColour, TargetRef::SceneDepth);
                let bind = |colour, depth| frame_builder().push(FrameOp::Bind { colour, depth });
                bind(TargetRef::Game(1), TargetRef::SceneDepth);
                push(&*mem, frame_types::Slot::Opaque, Box::new(RunPass::new(p)));
                bind(scene_targets.0, scene_targets.1);
            }
            if let Some(p) = lit {
                push(&*mem, frame_types::Slot::Opaque, Box::new(RunPass::new(p)));
            }
            return Ok(true);
        }
        let mut caster = prepare(casters, true)?.ok_or(Keep::Unsupported("a shadowed light with no caster draw"))?;
        let tile = cone.then(|| shadow::Tile::of(scene));
        caster.caster_map = Some(map);
        caster.tile = tile;
        let receivers = prepare(receivers, true)?.map(|mut p| {
            p.frozen = Some(frozen.clone());
            p
        });
        // Layer 14 draws without the shadow block (`shadow_look`).
        let opacity = prepare(opacity, false)?;
        // A cone the renderer shadows (`cone`) takes the whole sequence in
        // Vibey frames with Shadows Ultra alone: its binds and clear are gated
        // as its passes are, so every other frame leaves target 9 alone.
        let op = |op: FrameOp| {
            frame_builder().push(if cone { FrameOp::OnCones(Box::new(op)) } else { op });
        };
        let pass = |p: PreparedLight| Box::new(if cone { RunPass::shadowed_cone(p) } else { RunPass::new(p) });
        let bind = |colour, depth| op(FrameOp::Bind { colour, depth });
        let scene_targets = (TargetRef::SceneColour, TargetRef::SceneDepth);
        let target_9 = (TargetRef::Slot(render_bridge::target_bind::STATIC), TargetRef::Game(9));
        bind(target_9.0, target_9.1);
        op(FrameOp::Clear {
            colour: TargetRef::None,
            depth: target_9.1,
            clear: shadow::MAP_CLEAR,
        });
        push(&*mem, Slot::Opaque, pass(caster));
        push(&*mem, Slot::Opaque, Box::new(shadow::Freeze { light: scene.handle, frozen, map, tile, cone }));
        bind(scene_targets.0, scene_targets.1);
        if let Some(p) = receivers {
            push(&*mem, Slot::Opaque, pass(p));
        }
        if let Some(p) = opacity {
            bind(TargetRef::Game(1), TargetRef::SceneDepth);
            push(&*mem, Slot::Opaque, pass(p));
            bind(scene_targets.0, scene_targets.1);
        }
        if let Some(p) = lit {
            push(&*mem, Slot::Opaque, pass(p));
        }
        Ok(true)
    }
}

/// The world's structure parts in the view: its clusters' and its
/// placements'.
fn view_draws<'a>(
    world: &'a LightsWorld,
    clusters: &'a [u16],
    placements: &'a [u16],
) -> impl Iterator<Item = &'a WorldDraw> + 'a {
    world.clusters.values().map(|(_, draw)| draw).filter(move |d| match d.owner {
        Owner::Cluster(i) => u16::try_from(i).is_ok_and(|v| clusters.contains(&v)),
        Owner::Instance(i) => u16::try_from(i).is_ok_and(|v| placements.contains(&v)),
    })
}

/// The open view's object parts whose instance's sphere meets `light`'s,
/// with their instance; `open` is the scene and view when the caller holds
/// the builder already (the scene step's lock is not taken again). A part
/// whose subpart spans or auxiliary depth were not read is named once and
/// left out.
fn open_objects(
    light: Sphere<'_>,
    open: Option<(&frame_scene::FrameScene, &frame_scene::View)>,
) -> Result<Vec<(frame_scene::InstanceKey, FirstPersonPart)>, Keep> {
    let from = |scene: &frame_scene::FrameScene, view: &frame_scene::View| {
        let mut parts = Vec::new();
        for instance in scene.instances_of(view) {
            let (centre, radius) = instance.sphere;
            let distance2: f32 = (0..3).map(|i| (centre[i] - light.origin[i]).powi(2)).sum();
            if distance2 > (radius + light.radius).powi(2) {
                continue;
            }
            for part in scene.parts_of(instance) {
                // A part drawn as subparts lights the spans the emitter
                // submits for them, and one with auxiliary depth its view's
                // rows and clip. One whose extraction read neither draws no
                // light, and the rest of the light's receivers still do.
                let aux_depth = part.flags.contains(frame_scene::PartFlags::AUX_DEPTH).then_some(view.aux_depth);
                if aux_depth == Some(None) {
                    render_bridge::gap::once("one_frame: object light part with auxiliary depth the view does not hold");
                    continue;
                }
                if part.subparts.is_some() && part.emissions.is_none() {
                    render_bridge::gap::once("one_frame: object light part with subparts whose spans extraction did not read");
                    continue;
                }
                parts.push((
                    instance.key,
                    FirstPersonPart {
                        model: instance.model,
                        section: part.key.section,
                        part: part.key.part,
                        shader: part.key.shader,
                        rows: part.rows.clone(),
                        emissions: part.emissions.clone().filter(|_| part.subparts.is_some()),
                        aux_depth: aux_depth.flatten(),
                    },
                ));
            }
        }
        Ok(parts)
    };
    match open {
        Some((scene, view)) => from(scene, view),
        None => render_bridge::scene_step::with_open(|open| {
            let (scene, view) = open.expect("one_frame: object lights without view");
            from(scene, view)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_render::world::Aabb;

    /// A light a Halo 3 surface took is lit there; only a light nothing
    /// drew is a draw not made.
    #[test]
    fn a_light_a_halo3_surface_took_is_not_a_gap_when_no_halo2_part_meets_it() {
        let taken = std::collections::HashSet::from([0x10u32]);
        assert!(!no_lit_part_is_a_gap(&taken, 0x10));
        assert!(no_lit_part_is_a_gap(&taken, 0x11));
        assert!(no_lit_part_is_a_gap(&Default::default(), 0x10));
    }

    fn draw(first: u32, material: u16, at: f32) -> WorldDraw {
        WorldDraw {
            owner: Owner::Cluster(0),
            part: 0,
            material,
            lightmap: None,
            first_index: first,
            index_count: 3,
            bounds: Aabb {
                min: [at, 0.0, 0.0],
                max: [at + 1.0, 1.0, 1.0],
            },
            batch: 0,
            inputs: 1,
        }
    }

    fn material(int_input: i32) -> LitMaterial {
        let mut instance = EngineInputs::default();
        instance.ints[4] = int_input;
        LitMaterial {
            shader: TagId(1),
            instance,
            layers: 1 << 12 | 1 << 13,
        }
    }

    fn light(flags: u32) -> HostLight {
        HostLight {
            seat: 1,
            origin: [0.0, 0.0, 0.0],
            radius: 2.0,
            constants: LightConstants {
                frame: [0; 36],
                flags,
                colour_a: [0; 3],
                colour_b: [0; 3],
                mode: 0,
                definition_flags: 0,
                definition_8a: 0,
                definition_80: 0,
                falloff_0: 0,
                default_colour: [0; 3],
                gel: None,
                animated_gel: false,
            },
        }
    }

    #[test]
    fn a_sphere_light_draws_layer_12_over_the_parts_it_meets_in_world_order() {
        let draws = [draw(30, 0, 1.0), draw(10, 0, 0.5), draw(20, 0, 50.0)];
        let materials = HashMap::from([(0, material(0))]);
        // Context zero (bit 0): the sphere implementation, one.
        let got = parts(draws.iter(), &materials, Sphere::from(&light(1)));
        assert_eq!(
            got.iter()
                .map(|(l, i, d)| (*l, *i, d.first_index))
                .collect::<Vec<_>>(),
            [(12, 1, 10), (12, 1, 30)],
            "the far part is left out; the others by their place in the indices"
        );
    }

    #[test]
    fn layer_13_draws_only_for_a_specular_light_over_a_material_that_asks() {
        let draws = [draw(10, 0, 0.0), draw(20, 1, 0.0)];
        let materials = HashMap::from([(0, material(1)), (1, material(0))]);
        // Bits 0 and 1: context zero with a colour B above the threshold.
        let got = parts(draws.iter(), &materials, Sphere::from(&light(3)));
        assert_eq!(
            got.iter()
                .map(|(l, i, d)| (*l, *i, d.first_index))
                .collect::<Vec<_>>(),
            [(12, 1, 10), (12, 1, 20), (13, 0, 10)],
            "layer 13 only for the material whose integer input 4 is set"
        );
        let plain = parts(draws.iter(), &materials, Sphere::from(&light(1)));
        assert!(
            plain.iter().all(|(l, ..)| *l == 12),
            "no colour B, no layer 13"
        );
    }

    #[test]
    fn a_part_with_a_material_the_passes_do_not_hold_is_left_out() {
        let draws = [draw(10, 7, 0.0), draw(20, u16::MAX, 0.0)];
        let materials = HashMap::from([(0, material(0))]);
        assert!(parts(draws.iter(), &materials, Sphere::from(&light(1))).is_empty());
    }
}
