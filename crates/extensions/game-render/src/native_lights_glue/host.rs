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
    /// Drawn as a beam, the flashlight's spot
    /// (docs/engine/native-render/lighting/flashlight-spot.md) or a
    /// headlight (docs/engine/native-render/lighting/headlights.md):
    /// layer 12 takes `engine::light_passes::spot_implementation`.
    pub spot: bool,
}

impl Sphere<'_> {
    /// Whether Dynamic draw the light as a spot: a gelled
    /// first-person cone (`engine::light_passes::takes_spot`).
    fn takes_spot(&self) -> bool {
        let c = self.constants;
        engine::light_passes::takes_spot(c.flags, c.definition_flags as u8, c.gel.is_some())
    }

    /// Whether Dynamic draw the light as a headlight's beam: an
    /// unshadowed third-person frustum whose parent object is a vehicle
    /// (`engine::light_passes::takes_headlight`, [`vehicle_owned`]).
    fn takes_headlight(&self, vehicle_owner: bool) -> bool {
        let c = self.constants;
        engine::light_passes::takes_headlight(c.flags, c.definition_flags as u8, vehicle_owner)
    }
}

/// Whether `light` belongs to a live vehicle (object type 1): the light
/// record's driving object (`+0x4c`), else the object it is attached to
/// (`+0x58`), the anchor `sim_objects::lights` reads too. An object's
/// attached `ligh` (the Warthog's `headlights_light`) carries its vehicle
/// at `+0x4c` and none at `+0x58`, so the parent alone misses it.
fn vehicle_owned(mem: &dyn GuestMemory, light: &frame_scene::Light) -> bool {
    use guest_layout::view::objects;
    let Ok(Some(Ok(record))) = engine::render::light::read(mem, guest_layout::DatumHandle(light.handle)) else {
        return false;
    };
    let anchor = if record.driver_object.is_none() { record.parent_object } else { record.driver_object };
    !anchor.is_none() && matches!(objects::get(mem, anchor), Ok(Some((kind, _))) if kind == objects::VEHICLE)
}

/// How much further, and how much brighter, than its tag says `light` is
/// drawn: a headlight's beam is (`headlights.range`, `headlights.scale`), and
/// no other light.
pub(crate) fn drawn_over_tag(mem: &dyn GuestMemory, light: &frame_scene::Light) -> (f32, f32) {
    use native_render::glow_lights::{headlights_active, headlights_range, headlights_scale};
    let constants = light.candidate.as_ref().and_then(|c| c.constants.as_ref()).map(|v| v.unshadowed);
    let beam = |c: LightConstants| {
        // One the renderer shadows is not drawn as a beam.
        !(native_render::sun_world::receive_enabled() && native_render::local_shadows::Source::of(light).is_some())
            && engine::light_passes::takes_headlight(c.flags, c.definition_flags as u8, true)
            && vehicle_owned(mem, light)
    };
    if headlights_active() && light.host.is_none() && constants.is_some_and(beam) {
        (headlights_range(), headlights_scale())
    } else {
        (1.0, 1.0)
    }
}

/// The beam of a headlight (docs/engine/native-render/lighting/headlights.md):
/// its constants with the soft disc where it has no gel, its reach and
/// colour scaled by `headlights.range` and `headlights.scale`
/// (`native_render::headlights::beam`), and its sphere grown to hold it.
/// The sphere is the posed frustum's (`frame`: the candidate's volume and
/// the lamp's position, `headlights::frustum_reach`), the pose the
/// constants were made from; without one, the record's bounds scaled about
/// the lamp (`headlights::reach`).
fn headlight_beam(
    light: Sphere<'_>,
    frame: Option<(&frame_scene::LightVolume, [f32; 3])>,
    range: f32,
    scale: f32,
) -> (native_render::headlights::Beam, [f32; 3], f32) {
    use native_render::headlights::{beam, frustum_reach, reach};
    let made = beam(*light.constants, range, scale);
    let posed = match frame {
        Some((&frame_scene::LightVolume::Projected { origin, axis, far, far_extent, .. }, position)) => {
            frustum_reach(origin, axis, position, far, far_extent, range)
        }
        _ => None,
    };
    let (origin, radius) = posed.unwrap_or_else(|| reach(light.constants, light.origin, light.radius, range));
    (made, origin, radius)
}

/// The posed volume and lamp position of `light`'s candidate.
fn posed_frame(light: &frame_scene::Light) -> Option<(&frame_scene::LightVolume, [f32; 3])> {
    let c = light.candidate.as_ref()?;
    Some((c.volume.as_ref()?, c.position))
}

thread_local! {
    /// The parts the last [`Glue::lit_prepared`] on this thread reached,
    /// for the light's outcome (`render_bridge::native_lights::outcome`).
    static LAST_PARTS: std::cell::Cell<Option<Parts>> = const { std::cell::Cell::new(None) };
}

use render_bridge::native_lights::outcome::{self, Outcome, Parts};

/// What one light's pass tried ([`Glue::one_light`]), for its
/// [`Outcome`].
struct Trace {
    stages: Vec<outcome::Stage>,
    vehicle: Option<bool>,
    flags: u32,
    definition_byte: u8,
}

impl Trace {
    /// A shadowed stage, whose parts are not counted.
    fn push_plain(&mut self, draws: &'static str, light: Sphere<'_>, result: String) {
        self.stages.push(outcome::Stage {
            draws,
            origin: light.origin,
            radius: light.radius,
            implementation: None,
            gel: light.constants.gel,
            result,
            parts: None,
            passes: 1,
            record: None,
        });
    }
}

/// A stage's result as `sim.lights` names it ([`outcome::Stage::result`]).
fn stage_text(result: &Result<bool, Keep>) -> String {
    match result {
        Ok(true) => "drawn".into(),
        Ok(false) => "no_part".into(),
        Err(why) if why.loading() => format!("loading: {why}"),
        Err(why) => format!("gap: {why}"),
    }
}

/// Narrow the gel around its own axis. In the projected frame (0x497a0)
/// c33 and c34 each contain a transverse vector plus a multiple of c35's
/// forward vector. Keep that multiple, including the map's offsets, and
/// magnify only the transverse component. The distance and front tests
/// (c35 and c36), colour, sway and original frame stay unchanged.
fn focused_spot(mut light: LightConstants, focus: f32) -> LightConstants {
    let axis = [16, 17, 18].map(|i| f32::from_bits(light.frame[i]));
    let dot = |v: [f32; 3]| v[0] * axis[0] + v[1] * axis[1] + v[2] * axis[2];
    let length2 = dot(axis);
    if focus == 1.0 || !length2.is_normal() {
        return light;
    }
    for start in [8, 12] {
        let row = [0, 1, 2].map(|i| f32::from_bits(light.frame[start + i]));
        let along = dot(row) / length2;
        for i in 0..3 {
            light.frame[start + i] = (row[i] + (focus - 1.0) * (row[i] - along * axis[i])).to_bits();
        }
    }
    light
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
        glow: &[frame_scene::Light],
        clusters: &[u16],
        placements: &[u16],
        fpu: engine::light_constants::Fpu,
    ) {
        // A Halo 3 level's surfaces take the view's lights in their own
        // passes under every Lighting value (docs/games/h3/dynamic-lighting.md).
        let mut h3_handles = std::collections::HashSet::new();
        if let Some(level) = h3_render::objects::level() {
            let view = render_bridge::one_frame::scene_view(mem.u32(engine::render_loop::occlusion::guest::VIEW_INDEX).unwrap_or(0));
            let taken = lights.iter().chain(host_lights).filter_map(|l| match h3_render::lights::of_scene(l) {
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
            h3_render::lights::offer(&level, view as u8, taken.collect());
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
        let handed = lights.len() + host_lights.len() + glow.len();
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
        let view_index = render_bridge::one_frame::scene_view(mem.u32(engine::render_loop::occlusion::guest::VIEW_INDEX).unwrap_or(0)) as u8;
        for light in lights {
            // What the host made of the light, for `sim.lights`' `host`
            // (render_bridge::native_lights::outcome).
            let mut trace = Trace { stages: Vec::new(), vehicle: None, flags: light.flags, definition_byte: light.definition_flags as u8 };
            let (branch, why) = self.one_light(mem, &ready, light, (clusters, placements), &no_part, &mut trace);
            outcome::record(light.handle, Outcome {
                view: view_index,
                branch,
                why,
                flags: trace.flags,
                definition_byte: trace.definition_byte,
                vehicle: trace.vehicle,
                stages: trace.stages,
            });
        }
        for light in host_lights {
            let Some(draw) = render_bridge::native_lights::host::constants(mem, light, fpu) else {
                unlit(light.handle, "host constants");
                continue;
            };
            if scene_drawn(self.host_light(mem, &ready, Sphere::from(&draw), (clusters, placements), Draws::Host, None)) == Some(false) {
                no_part(light.handle);
            }
        }
        // The glow lights (docs/engine/native-render/lighting/glow-lights.md):
        // host lights whose stages Dynamic frames alone draw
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
    }

    /// One of the view's lights ([`Self::frame_light_items`]): the branch
    /// it takes and, for one that draws nothing, why. Each stage tried goes
    /// in `trace`.
    #[allow(clippy::too_many_arguments)]
    fn one_light(
        &self,
        mem: &mut dyn GuestMemory,
        ready: &Arc<Ready>,
        light: &frame_scene::Light,
        view: (&[u16], &[u16]),
        no_part: &dyn Fn(u32),
        trace: &mut Trace,
    ) -> (&'static str, Option<String>) {
        let dynamic = native_render::sun_world::receive_enabled();
        if dynamic && native_render::local_shadows::Source::of(light).is_some() {
            let Some(draw) = render_bridge::native_lights::chosen::ready(light, true) else {
                unlit(light.handle, "constants or animated gel");
                return ("unlit", Some("constants or animated gel".into()));
            };
            // A part still loading keeps the light for this frame, as its
            // other passes are; it never falls back to the guest's map.
            let result = self.shadowed_light(mem, ready, light, &draw, view, true);
            trace.push_plain("local_shadow", Sphere::from(&draw), stage_text(&result));
            let _ = scene_drawn(result);
            return ("local_shadow", None);
        }
        // A light the view step shadowed draws its shadow sequence;
        // with no caster it draws unshadowed, as the passes drop the
        // shadow byte (`0x0003119b`).
        if light.shadowed() {
            let Some(draw) = render_bridge::native_lights::chosen::ready(light, true) else {
                unlit(light.handle, "constants or animated gel");
                return ("unlit", Some("constants or animated gel".into()));
            };
            let result = self.shadowed_light(mem, ready, light, &draw, view, false);
            trace.push_plain("shadowed", Sphere::from(&draw), stage_text(&result));
            if scene_drawn(result) != Some(false) {
                return ("shadowed", None);
            }
        }
        let Some(draw) = render_bridge::native_lights::chosen::ready(light, false) else {
            unlit(light.handle, "constants or animated gel");
            return ("unlit", Some("constants or animated gel".into()));
        };
        let sphere = Sphere::from(&draw);
        trace.flags = sphere.constants.flags;
        trace.definition_byte = sphere.constants.definition_flags as u8;
        // A gelled first-person cone (the flashlight) draws retail's
        // program in Retail frames and its spot, the gel program, in
        // Dynamic frames
        // (docs/engine/native-render/lighting/flashlight-spot.md).
        if sphere.takes_spot() && native_render::glow_lights::spot_active() {
            let retail = self.traced(mem, ready, sphere, view, Draws::Replaced, light.handle, trace);
            let constants = focused_spot(*sphere.constants, native_render::glow_lights::spot_focus());
            let focused = Sphere { constants: &constants, spot: true, ..sphere };
            let spot = self.traced(mem, ready, focused, view, Draws::Spot, light.handle, trace);
            if retail == Some(false) && spot == Some(false) {
                no_part(light.handle);
                return ("spot", Some("meets no lit part in the view".into()));
            }
            return ("spot", None);
        }
        // A vehicle's headlight draws retail's program in Retail frames
        // and its beam, the gel program over the soft disc with the
        // longer reach, in Dynamic frames
        // (docs/engine/native-render/lighting/headlights.md).
        if native_render::glow_lights::headlights_active() {
            let vehicle = vehicle_owned(&*mem, light);
            trace.vehicle = Some(vehicle);
            if sphere.takes_headlight(vehicle) {
                use native_render::glow_lights::{headlights_range, headlights_scale};
                let retail = self.traced(mem, ready, sphere, view, Draws::Replaced, light.handle, trace);
                let (made, origin, radius) =
                    headlight_beam(sphere, posed_frame(light), headlights_range(), headlights_scale());
                let beam = Sphere { origin, radius, constants: &made.constants, spot: true };
                let drawn = self.traced_passes(mem, ready, beam, view, Draws::Spot, light.handle, trace, made.passes);
                if retail == Some(false) && drawn == Some(false) {
                    no_part(light.handle);
                    return ("headlight", Some("meets no lit part in the view".into()));
                }
                return ("headlight", None);
            }
        }
        if self.traced(mem, ready, sphere, view, Draws::Every, light.handle, trace) == Some(false) {
            no_part(light.handle);
            return ("every", Some("meets no lit part in the view".into()));
        }
        ("every", None)
    }

    /// [`Self::host_light`] for light `handle`, its stage and the parts it
    /// reached put in `trace`, the result as [`scene_drawn`] takes it.
    #[allow(clippy::too_many_arguments)]
    fn traced(
        &self,
        mem: &mut dyn GuestMemory,
        ready: &Arc<Ready>,
        light: Sphere<'_>,
        view: (&[u16], &[u16]),
        draws: Draws,
        handle: u32,
        trace: &mut Trace,
    ) -> Option<bool> {
        self.traced_passes(mem, ready, light, view, draws, handle, trace, 1)
    }

    /// [`Self::traced`] for a stage drawn `passes` times over the same
    /// parts (a headlight's beam, `native_render::headlights::Beam`).
    #[allow(clippy::too_many_arguments)]
    fn traced_passes(
        &self,
        mem: &mut dyn GuestMemory,
        ready: &Arc<Ready>,
        light: Sphere<'_>,
        view: (&[u16], &[u16]),
        draws: Draws,
        handle: u32,
        trace: &mut Trace,
        passes: u32,
    ) -> Option<bool> {
        LAST_PARTS.with(|p| p.set(None));
        let result = self.host_light_passes(mem, ready, light, view, draws, Some(handle), passes);
        let c = light.constants;
        let implementation = if light.spot {
            engine::light_passes::spot_implementation(DIFFUSE_LAYER as u32, c.flags, c.definition_flags as u8, 0, c.gel.is_some())
        } else {
            engine::light_passes::implementation(DIFFUSE_LAYER as u32, c.flags, c.definition_flags as u8, 0)
        };
        trace.stages.push(outcome::Stage {
            draws: draws.name(),
            origin: light.origin,
            radius: light.radius,
            implementation,
            gel: c.gel,
            result: stage_text(&result),
            passes,
            parts: LAST_PARTS.with(|p| p.take()),
            record: None,
        });
        scene_drawn(result)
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
        draws: Draws,
        trace: Option<u32>,
    ) -> Result<bool, Keep> {
        self.host_light_passes(mem, ready, light, view, draws, trace, 1)
    }

    /// [`Self::host_light`] pushed `passes` times: the same prepared draws,
    /// which an additive program adds up. The last carries `trace`.
    #[allow(clippy::too_many_arguments)]
    fn host_light_passes(
        &self,
        mem: &mut dyn GuestMemory,
        ready: &Arc<Ready>,
        light: Sphere<'_>,
        view: (&[u16], &[u16]),
        draws: Draws,
        trace: Option<u32>,
        passes: u32,
    ) -> Result<bool, Keep> {
        let Some(prepared) = self.lit_prepared(mem, ready, light, view, None)? else {
            return Ok(false);
        };
        for _ in 1..passes {
            let stage = RunPass { light: prepared.clone(), draws, trace: None };
            push(&*mem, frame_types::Slot::Opaque, Box::new(stage));
        }
        let stage = RunPass { light: prepared, draws, trace };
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
        let mut counts = Parts { met: wanted.len() as u32, ..Parts::default() };
        let note = |counts: Parts| LAST_PARTS.with(|p| p.set(Some(counts)));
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
                Err(Keep::MaterialPending) => {
                    pending = true;
                    counts.pending += 1;
                }
                Err(why @ Keep::Refused(_)) => {
                    super::part_refused(&why);
                    counts.refused += 1;
                }
                Err(why) => {
                    note(counts);
                    return Err(why);
                }
            }
        }
        counts.planned = planned.len() as u32;
        note(counts);
        // Each part with its object's lighting, whose function values an
        // animated pass samples by.
        let (objects, lightings): (Vec<FirstPersonPart>, Vec<Option<frame_scene::Lighting>>) =
            open_objects(light, open)?.into_iter().map(|(_, part, lighting)| (part, lighting)).unzip();
        counts.objects = objects.len() as u32;
        note(counts);
        if !objects.is_empty() {
            let models = self.model_lights(mem, ready)?;
            let int_input = |shader| models.instances.get(&shader).map(|(_, i)| i.ints[4] as u16);
            for (layer, imp, k) in first_person::wanted(&objects, int_input, c, light.spot) {
                let part = &objects[k];
                let entry = first_person::model_entry(&models, part, imp as u8)
                    .ok_or(Keep::Unsupported("object light stream unavailable"))?;
                planned.extend(
                    super::skip_refused(world.resolve_model(
                        c, &models, layer, &entry, &part.rows, None, false, part.aux_depth, lightings[k].as_ref(),
                    ))?
                        .into_iter()
                        .flatten(),
                );
            }
            planned.sort_by_key(|p| p.layer);
            counts.planned = planned.len() as u32;
            note(counts);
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
            .map(|(key, part, _)| shadow::ObjectRow {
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
        caster.caster_map = Some(map);
        let receivers = prepare(receivers, true)?.map(|mut p| {
            p.frozen = Some(frozen.clone());
            p
        });
        // Layer 14 draws without the shadow block (`shadow_look`).
        let opacity = prepare(opacity, false)?;
        let op = |op: FrameOp| frame_builder().push(op);
        let pass = |p: PreparedLight| Box::new(RunPass::new(p));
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
        push(&*mem, Slot::Opaque, Box::new(shadow::Freeze { light: scene.handle, frozen, map }));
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
/// with their instance and its lighting (whose function values an animated
/// light pass samples by); `open` is the scene and view when the caller holds
/// the builder already (the scene step's lock is not taken again). A part
/// whose subpart spans or auxiliary depth were not read is named once and
/// left out.
fn open_objects(
    light: Sphere<'_>,
    open: Option<(&frame_scene::FrameScene, &frame_scene::View)>,
) -> Result<Vec<(frame_scene::InstanceKey, FirstPersonPart, Option<frame_scene::Lighting>)>, Keep> {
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
                    instance.lighting,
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
    fn flashlight_focus_scales_only_across_the_beam() {
        let mut c = light(0).constants;
        c.frame[8..12].copy_from_slice(&[1.5_f32, -0.5, 0.0, 0.125].map(f32::to_bits));
        c.frame[12..16].copy_from_slice(&[0.75_f32, 0.75, -2.0, -0.25].map(f32::to_bits));
        c.frame[16..20].copy_from_slice(&[1.0_f32, 1.0, 0.0, 0.5].map(f32::to_bits));
        assert_eq!(focused_spot(c, 1.0), c);
        let mut expected = c;
        expected.frame[8..11].copy_from_slice(&[1.75_f32, -0.75, 0.0].map(f32::to_bits));
        expected.frame[14] = (-2.5_f32).to_bits();
        assert_eq!(focused_spot(c, 1.25), expected, "unchanged axis, gel offsets, depth and colour");
        c.frame[16..19].fill(0);
        assert_eq!(focused_spot(c, 1.25), c, "a degenerate axis cannot define a lens");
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

    /// A headlight's beam (docs/engine/native-render/lighting/headlights.md):
    /// layer 12 takes the gel program over the soft disc, even where retail
    /// takes the specular one, and its sphere reaches the parts further out.
    #[test]
    fn a_headlight_beam_draws_the_gel_program_over_the_parts_it_reaches() {
        let draws = [draw(10, 0, 1.0), draw(20, 0, 3.0)];
        let materials = HashMap::from([(0, material(1))]);
        // A frustum (no context-zero bit) with a bright colour B.
        let lamp = light(engine::light_passes::flag::SPECULAR);
        let sphere = Sphere::from(&lamp);
        assert!(sphere.takes_headlight(true) && !sphere.takes_headlight(false));
        let ids = |got: Vec<(usize, usize, WorldDraw)>| got.iter().map(|(l, i, d)| (*l, *i, d.first_index)).collect::<Vec<_>>();
        let retail = parts(draws.iter(), &materials, sphere);
        assert_eq!(ids(retail), [(12, 0, 10)], "retail: the specular program, the near part");
        let (made, origin, radius) = headlight_beam(sphere, None, 2.0, 1.0);
        assert_eq!(made.passes, 1, "scale 1: one draw");
        let constants = made.constants;
        assert_eq!(constants.gel, Some(native_render::headlights::GEL));
        assert_eq!((origin, radius), ([0.0; 3], 4.0));
        let beam = Sphere { origin, radius, constants: &constants, spot: true };
        assert_eq!(ids(parts(draws.iter(), &materials, beam)), [(12, 3, 10), (12, 3, 20)], "the beam: the gel program, both parts");
        // With the posed frustum, the beam's sphere is the frustum's, not
        // the record's bounds: a lamp at x = 20 pointing along +x reaches
        // the part at x = 30 whatever its bounds say.
        let volume = frame_scene::LightVolume::Projected {
            kind: 2,
            origin: [19.5, 0.0, 0.0],
            axis: [1.0, 0.0, 0.0],
            near: 0.6,
            far: 6.0,
            far_extent: [3.0, 2.0],
        };
        let (_, origin, radius) = headlight_beam(sphere, Some((&volume, [20.0, 0.0, 0.0])), 2.0, 1.0);
        assert_eq!(origin, [25.75, 0.0, 0.0]);
        let beam = Sphere { origin, radius, constants: &constants, spot: true };
        let far = [draw(30, 0, 30.0), draw(40, 0, 1.0)];
        assert_eq!(ids(parts(far.iter(), &materials, beam)), [(12, 3, 30)], "the part ahead, not the bounds' one");
    }

    #[test]
    fn a_part_with_a_material_the_passes_do_not_hold_is_left_out() {
        let draws = [draw(10, 7, 0.0), draw(20, u16::MAX, 0.0)];
        let materials = HashMap::from([(0, material(0))]);
        assert!(parts(draws.iter(), &materials, Sphere::from(&light(1))).is_empty());
    }
}
