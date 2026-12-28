//! One run of object draws as a frame stage.

use super::*;

/// Pushes an objects stage in view `view`'s opaque slot.
pub fn push_objects(view: u32, pass: ObjectsPass) {
    native_render::stage::frame_builder().push(objects_op(view, pass));
}

/// An objects stage in view `view`'s opaque slot.
pub fn objects_op(view: u32, mut pass: ObjectsPass) -> native_render::stage::FrameOp {
    pass.view = view;
    native_render::stage::FrameOp::Stage {
        slot: frame_types::SlotAt {
            slot: match pass.slot {
                ViewSlot::OpaqueBase => frame_types::Slot::Opaque,
                ViewSlot::Late => frame_types::Slot::AfterLights,
                slot => panic!("objects: unexpected view slot {slot:?}"),
            },
            view: view as u8,
        },
        stage: Box::new(pass),
    }
}

/// One sorted run's objects: the draws planned at the walk, in the list's
/// order. The stage owns everything it records from (`models` is an
/// `Arc`; `draws` and `texaccum` are owned values) and reads no guest
/// state after the walk.
pub struct ObjectsPass {
    /// The view slot the run draws in ([`render_bridge::native_objects::SLOT`]).
    pub slot: ViewSlot,
    /// The view it draws in, set by [`push_objects`]; the tap's label.
    pub view: u32,
    pub models: Arc<Models>,
    /// The planned draws with their model index.
    pub draws: Vec<(u32, PlannedDraw)>,
    /// What draws in place of `draws` under Dynamic lighting: a sky whose
    /// painted stars go with the day ([`sky::stars`]). `None` when it is the
    /// same, as for every other pass.
    pub dynamic: Option<Vec<(u32, PlannedDraw)>>,
    /// The sky's parts a far model of the 3D sky replaces, planned as they
    /// were ([`sky::plan`]): drawn after `draws` in a mirror, which has no
    /// far models, never in the view; and in the opaque base's pass, the
    /// view's own player's body (`plan::split_by`), which the first person
    /// leaves out of the view and the planar mirrors draw. Empty for every
    /// other pass.
    pub mirror_extra: Vec<(u32, PlannedDraw)>,
    /// The sky's parts the 3D sky's bodies replace, planned as they were:
    /// drawn after `draws` in a mirror or probe that does not replay the
    /// live bodies (the clouds' cubes; a frame whose sky stages the replay
    /// has none for), never in the view and never in a replay that does
    /// ([`native_render::sky_draw::reflecting`]). Empty for every other pass.
    pub mirror_bodies: Vec<(u32, PlannedDraw)>,
    /// Logical dimensions used by engine texture 3.
    pub texaccum: Option<(u32, u32)>,
    /// Each drawn object's bounding sphere in the scene as drawn
    /// ([`Stage::set_bounds`]): what a mirror culls the draws by.
    ///
    /// [`Stage::set_bounds`]: native_render::stage::Stage::set_bounds
    pub spheres: HashMap<frame_scene::InstanceKey, ([f32; 3], f32)>,
    /// The 3D sky's bodies that draw right after this run of the sky's
    /// parts ([`native_render::stage::Stage::bodies_after`]); 0 for every
    /// other run.
    pub bodies_after: u32,
    /// The sky's painted clouds that the clouds with depth stand in for, by
    /// section and part (`PlannedDraw::key`): among `draws` in their order,
    /// and left out of the view in a frame that draws those
    /// (`sky_clouds::drawn`). A mirror and a probe, where no cloud with
    /// depth is drawn, keep them (docs/engine/native-render/post/clouds.md,
    /// "One kind at a time"). Empty for every other pass.
    pub given: Vec<(u16, u8)>,
    /// The run is the 3D sky's: it keeps its look in the world debug views
    /// (`debug_mode::objects_grey`), as the structure's sky does.
    pub sky: bool,
}

impl native_render::stage::Stage for ObjectsPass {
    fn set_model_rows(&mut self, rows: &[frame_scene::Row]) {
        for (_, draw) in self.all_draws() {
            draw.set_model_rows(rows);
        }
    }

    fn set_aux_depth(&mut self, swaps: &[(frame_scene::AuxDepth, frame_scene::AuxDepth)]) {
        for (_, draw) in self.all_draws() {
            draw.set_aux_depth(swaps);
        }
    }

    /// The drawn objects' spheres, which a mirror's draw culls by.
    fn set_bounds(&mut self, scene: &frame_scene::FrameScene) {
        let drawn: HashSet<frame_scene::InstanceKey> = self.draws.iter().chain(&self.mirror_extra).chain(&self.mirror_bodies).map(|(_, d)| d.instance).collect();
        self.spheres = scene.instances.iter().filter(|i| drawn.contains(&i.key)).map(|i| (i.key, i.sphere)).collect();
    }

    fn name(&self) -> &'static str { "objects" }

    /// Layer 3's run is the opaque objects'; the late run is the sky's.
    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(if self.slot == ViewSlot::OpaqueBase { native_render::passes::Pass::Objects } else { native_render::passes::Pass::Sky })
    }

    /// The opaque base's objects are layer 3; the late run is the sky's.
    fn layer(&self) -> Option<u8> { (self.slot == ViewSlot::OpaqueBase).then_some(3) }

    /// A far model of the 3D sky (a `sky` stage in the opaque base,
    /// `far.rs`) is not replayed in the mirrors and probes: they draw the
    /// painted part it replaces (`far_painted`), so each target holds one
    /// representation of it, not a ship over a painting.
    fn mirrors(&self) -> bool { !(self.sky && self.slot == ViewSlot::OpaqueBase) }

    fn probe_objects(&self) -> bool { !self.sky && self.slot == ViewSlot::OpaqueBase }

    fn bodies_after(&self) -> u32 { self.bodies_after }

    fn gives_clouds(&self) -> bool { !self.given.is_empty() }

    /// A far model of the 3D sky draws on the walk's far layer
    /// (`native_render::sky_far_layer`): its own depth, so the level's
    /// neither hides nor shadows it.
    fn far_layer(&self) -> bool { self.far() }

    fn record_mirrored(
        &mut self, t: &gfx::external::ExternalAttachments, request: &native_render::program::ViewInputs,
    ) -> native_render::stage::StageWork {
        // A reflection that cannot draw its objects shows the world without
        // them; the frame goes on (a gap, logged once per reason).
        match self.mirrored_packets(t, request) {
            Ok(draws) => native_render::stage::StageWork::Draws(draws),
            Err(why) => logging::gap!(
                native_render::stage::StageWork::Draws(gfx::external::ExternalDraws {
                    ranges: 0,
                    packets: Vec::new(),
                    discards: false,
                    writes: Vec::new(),
                }),
                "objects mirror: {why}; the reflection draws no objects"
            ),
        }
    }

    /// The texture accumulation target, then the texture camera's
    /// (`native_render::object_program::CAMERA_TARGET`) when a draw samples
    /// it ([`Self::camera_index`]).
    fn samples(&self) -> Vec<frame_types::TargetRef> {
        let camera = self.wants_camera().then_some(frame_types::TargetRef::Game(native_render::object_program::CAMERA_TARGET as u8));
        self.texaccum.map(|_| frame_types::TargetRef::Game(1)).into_iter().chain(camera).collect()
    }

    fn record(
        &mut self, t: &gfx::external::ExternalAttachments, request: &native_render::program::ViewInputs,
    ) -> native_render::stage::StageWork {
        // Layer 3's marked cube fetches (a live-cube level's stems,
        // `EngineStages::live_cubes`) read the view's early rows and its
        // probe (docs/engine/native-render/h1-live-reflections.md, slice 4).
        let _rows = (self.slot == ViewSlot::OpaqueBase).then(|| native_render::frame_graph::reflections::bind(t));
        match self.packets(t, request) {
            Ok(draws) => native_render::stage::StageWork::Draws(draws),
            Err(why) => unimplemented!("objects: {why}"),
        }
    }

    /// Both eyes in one multiview pass (docs/engine/native-render/stereo-single-pass.md)
    /// when every draw reads its eye through the eye block
    /// (`LitObjects::stereo_ready`; the texture accumulation target is a
    /// layered peek the frame graph copies both eyes' into,
    /// [`native_render::object_program::ObjectPass::texaccum`]) and, under Dynamic lighting, the world
    /// stage of the run writes the sun's block for both eyes
    /// ([`native_render::stereo::single_pass::sun_block_stereo`]), and each
    /// draw's multiview pipeline is made: until then the eyes are walked
    /// apart.
    fn stereo(
        &mut self, device: &wgpu::Device, (color, depth): (wgpu::TextureFormat, wgpu::TextureFormat),
        lighting: native_render::lighting::Lighting, _sharp_shadows: bool,
    ) -> bool {
        let sun_unshared = lighting == native_render::lighting::Lighting::Dynamic
            && !native_render::stereo::single_pass::sun_block_stereo();
        let draws = self.in_view(lighting);
        let draws = draws.as_ref();
        if sun_unshared || draws.is_empty() {
            return false;
        }
        let mut lit = self.models.lit.lock().unwrap_or_else(|e| e.into_inner());
        let Some(lit) = lit.as_mut() else { return false };
        if !lit.stereo_ready(draws) {
            return false;
        }
        let _multiview = native_render::program::multiview_scope();
        lit.prewarm_draws(device, color, depth, draws)
    }

    /// [`Self::record`] for both eyes: the same packets, drawn by the
    /// multiview pipelines in the pass the frame graph opens on the
    /// two-layer targets.
    fn record_stereo(
        &mut self, t: &gfx::external::ExternalAttachments, request: &native_render::program::ViewInputs,
    ) -> native_render::stage::StageWork {
        let _multiview = native_render::program::multiview_scope();
        match self.packets(t, request) {
            Ok(draws) => native_render::stage::StageWork::Draws(draws),
            Err(why) => unimplemented!("objects stereo: {why}"),
        }
    }
}

/// What a pass draws under `lighting`: `dynamic` in place of `draws` under
/// Dynamic when there is such.
pub(crate) fn shown<'a, T>(draws: &'a [T], dynamic: Option<&'a [T]>, lighting: gfx::external::Lighting) -> &'a [T] {
    dynamic.filter(|_| lighting == gfx::external::Lighting::Dynamic).unwrap_or(draws)
}

impl ObjectsPass {
    fn all_draws(&mut self) -> impl Iterator<Item = &mut (u32, PlannedDraw)> {
        self.draws.iter_mut().chain(self.dynamic.iter_mut().flatten()).chain(&mut self.mirror_extra).chain(&mut self.mirror_bodies)
    }

    /// What the view draws under `lighting` ([`shown`]): without the painted
    /// clouds in a frame whose clouds have depth ([`Self::given`]).
    fn in_view(&self, lighting: gfx::external::Lighting) -> std::borrow::Cow<'_, [(u32, PlannedDraw)]> {
        let all = shown(&self.draws, self.dynamic.as_deref(), lighting);
        if self.given.is_empty() || !sky_clouds::drawn() {
            return all.into();
        }
        all.iter().filter(|(_, d)| !self.given.contains(&d.key)).cloned().collect::<Vec<_>>().into()
    }

    /// Draws `more` after the pass's own, whatever the lighting.
    pub fn extend(&mut self, more: Vec<(u32, PlannedDraw)>) {
        if let Some(dynamic) = &mut self.dynamic {
            dynamic.extend(more.iter().cloned());
        }
        self.draws.extend(more);
    }

    /// The run is a far model of the 3D sky (`far.rs`): a `sky` stage in the
    /// opaque base.
    pub fn far(&self) -> bool {
        self.sky && self.slot == ViewSlot::OpaqueBase
    }

    /// The label `render.object`'s `gpu` stage names this encode by
    /// ([`native_render::object_tap`]).
    pub fn tap_scope(&self, mirror: bool) -> native_render::object_tap::PassScope {
        let slot = if self.slot == ViewSlot::OpaqueBase { "opaque" } else { "late" };
        native_render::object_tap::pass_scope(native_render::object_tap::Pass::Objects { view: self.view, slot, mirror })
    }

    /// Whether a draw samples the texture camera's picture (engine texture 18).
    pub fn wants_camera(&self) -> bool {
        self.draws.iter().any(|(_, d)| d.camera)
    }

    /// The camera's place in [`Stage::samples`]: after the texture
    /// accumulation target when there is one.
    pub fn camera_index(&self) -> usize {
        usize::from(self.texaccum.is_some())
    }

    pub fn packets(
        &self, t: &gfx::external::ExternalAttachments, request: &native_render::program::ViewInputs,
    ) -> Result<gfx::external::ExternalDraws, &'static str> {
        // The sky's run before the first body's part holds none when the
        // body's part is the sky's first: it draws nothing, and stands
        // where the bodies follow it.
        let draws = self.in_view(t.lighting);
        let draws = draws.as_ref();
        if draws.is_empty() {
            return Ok(gfx::external::ExternalDraws { ranges: 0, packets: Vec::new(), discards: false, writes: Vec::new() });
        }
        let accumulation = texaccum_level(t, self.texaccum)?;
        let picture = camera_level(t, self.wants_camera(), self.camera_index())?;
        let mut lit = self.models.lit.lock().unwrap_or_else(|e| e.into_inner());
        let lit = lit.as_mut().ok_or("planned object geometry unavailable")?;
        if draws.iter().any(|(model, draw)| !lit.has_draw_assets(*model, draw)) {
            return Err("planned object geometry or material unavailable");
        }
        if draws.iter().any(|(_, d)| d.indices.is_empty()) {
            return Err("planned object indices empty");
        }
        let view = ViewInputs { size: t.size, ..*request };
        let _tap = self.tap_scope(false);
        // The Lighting row's Dynamic value: the world stage of this view
        // wrote the sun's block ahead of its draws, so the objects' lit
        // passes take the cascades' shadow (docs/engine/native-render/lighting/dynamic-lighting.md,
        // slice 5). Anywhere else their share is zero: retail's colour.
        // A far model takes the sky's sun in its own lighting, never the
        // level's cascades.
        lit.set_sun_live(t.lighting == gfx::external::Lighting::Dynamic && !self.far());
        lit.set_fitted_ambient(!self.sky && !self.far() && self.slot == ViewSlot::OpaqueBase && (self.models.seams.fitted_scene)());
        lit.set_debug_grey(!self.sky && native_render::debug_mode::objects_grey());
        let live = self.live_objects(t.lighting);
        let atmosphere = self.object_scale(t.lighting, true);
        let draws = lit.draws_with_view(&t.device, &t.queue, &t.uploads, t.color_format, t.depth_format, t.size, &view,
            (self.models.seams.projection_factor)(), draws, accumulation, None, None, picture, atmosphere,
            live.as_ref().map(|f| f as &native_render::object_program_gpu::LiveLighting<'_>), false)?;
        Ok(draws)
    }
}

impl ObjectsPass {
    /// Views and their mirror/probe replays share the body's sky change.
    /// The upload removes the scale for individual draws with live probes.
    pub fn object_scale(&self, lighting: gfx::external::Lighting, camera_fog: bool) -> Option<native_render::surface_fog::Atmosphere> {
        if self.sky || self.slot != ViewSlot::OpaqueBase {
            return None;
        }
        let camera = if camera_fog { native_render::surface_fog::current() } else { None };
        native_render::surface_fog::scene_scale(lighting, camera)
    }

    /// The world has published this view's sun. Sample the same sphere as
    /// the displayed body, including interpolation, without changing the
    /// sealed scene or the guest's record shared with auxiliary draws.
    pub fn live_objects(
        &self, lighting: gfx::external::Lighting,
    ) -> Option<impl Fn(frame_scene::InstanceKey) -> Option<frame_scene::Lighting> + '_> {
        if self.sky || self.slot != ViewSlot::OpaqueBase || lighting != gfx::external::Lighting::Dynamic
            || !native_render::sun_world::cascades_live() || self.spheres.is_empty()
        {
            return None;
        }
        let sample = engine::render::level_light::live_objects()?;
        Some(move |key| {
            let &(centre, radius) = self.spheres.get(&key)?;
            Some(host::level_lighting(&sample(centre, radius)))
        })
    }

    /// [`Self::packets`] in a mirror (the ocean's or a lake's) or a face of
    /// the live environment probe (the sky's): the draws whose object's
    /// sphere meets the replay's volume (`mirror::frustum_of` of `request`;
    /// a draw of no scene object, the sky's, is kept), each with its cull
    /// winding turned in a mirror (the mirrored camera reverses it), its
    /// pipeline made now if it is not resident.
    pub fn mirrored_packets(
        &self, t: &gfx::external::ExternalAttachments, request: &native_render::program::ViewInputs,
    ) -> Result<gfx::external::ExternalDraws, &'static str> {
        // A replay that lays the live 3D sky leaves the bodies' painted parts out.
        let bodies: &[(u32, PlannedDraw)] = if native_render::sky_draw::reflecting() { &[] } else { &self.mirror_bodies };
        // A probe face's camera is an ordinary one: its winding stays.
        let turned = native_render::frame_graph::mirror::turned(request);
        let mirror = turned;
        let probe = (!self.sky && !mirror).then(|| native_render::frame_graph::probe::ObjectCull::new(request));
        // The eye sits inside the local body. Its mirror-only parts must
        // never enter the probe, even if a limb crosses a face boundary.
        let extra: &[(u32, PlannedDraw)] = if probe.is_some() { &[] } else { &self.mirror_extra };
        let volume = native_render::frame_graph::mirror::frustum_of(request);
        let seen = |draw: &PlannedDraw| {
            if let Some(cull) = &probe {
                return self.spheres.get(&draw.instance).is_some_and(|&s| cull.visible(s));
            }
            self.spheres.get(&draw.instance).is_none_or(|&(c, r)| {
                volume.may_see(&native_render::world::Aabb { min: [c[0] - r, c[1] - r, c[2] - r], max: [c[0] + r, c[1] + r, c[2] + r] })
            })
        };
        // The clouds' own two cubes take the sky without its painted clouds,
        // or with their cover kept (docs/engine/native-render/post/clouds.md,
        // "In the painting's place").
        let replay = native_render::clouds::replay();
        let turned: Vec<(u32, PlannedDraw)> = shown(&self.draws, self.dynamic.as_deref(), t.lighting).iter().chain(extra).chain(bodies).filter(|(_, draw)| seen(draw) && (replay.painted() || !self.given.contains(&draw.key))).map(|(model, draw)| {
            let mut draw = draw.clone();
            (draw.state.blend, draw.state.color_writes) = replay.state(self.given.contains(&draw.key), draw.state.blend, draw.state.color_writes);
            if turned && draw.state.primitive.cull_mode.is_some() {
                draw.state.primitive.front_face = native_render::frame_graph::mirror::flip_winding(draw.state.primitive.front_face);
            }
            (*model, draw)
        }).collect();
        // Every object outside the mirror's (or a probe face's) frustum: it
        // draws none, which is no error.
        if turned.is_empty() {
            if mirror && !(self.draws.is_empty() && self.mirror_extra.is_empty() && bodies.is_empty()) {
                logging::warn_once!(
                    target: "native_objects",
                    key: "mirror: none seen",
                    "objects mirror: none of the view's {} draws meets the mirror's volume (clip row {:?})",
                    self.draws.len(),
                    request.constants[2]
                );
            }
            return Ok(gfx::external::ExternalDraws { ranges: 0, packets: Vec::new(), discards: false, writes: Vec::new() });
        }
        // Empty probe faces take no model lock or material lookup.
        let accumulation = texaccum_level(t, self.texaccum)?;
        let picture = camera_level(t, self.wants_camera(), self.camera_index())?;
        let mut lit = self.models.lit.lock().unwrap_or_else(|e| e.into_inner());
        let lit = lit.as_mut().ok_or("planned object geometry unavailable")?;
        if turned.iter().any(|(model, draw)| !lit.has_draw_assets(*model, draw)) {
            return Err("planned object geometry or material unavailable");
        }
        if turned.iter().any(|(_, draw)| draw.indices.is_empty()) {
            return Err("planned object indices empty");
        }
        let view = ViewInputs { size: t.size, ..*request };
        // The frame graph installs the reflected projection for layer 3.
        lit.set_sun_live(self.slot == ViewSlot::OpaqueBase && t.lighting == gfx::external::Lighting::Dynamic);
        lit.set_fitted_ambient(!self.sky && !self.far() && self.slot == ViewSlot::OpaqueBase && (self.models.seams.fitted_scene)());
        lit.set_debug_grey(!self.sky && native_render::debug_mode::objects_grey());
        let _tap = self.tap_scope(true);
        let live = self.live_objects(t.lighting);
        lit.draws_with_view(&t.device, &t.queue, &t.uploads, t.color_format, t.depth_format, t.size, &view,
            (self.models.seams.projection_factor)(), &turned, accumulation, None, None, picture, self.object_scale(t.lighting, false),
            live.as_ref().map(|f| f as &native_render::object_program_gpu::LiveLighting<'_>), true)
    }
}

/// The graph's logical dimensions for object programs sampling engine texture 3.
pub fn frame_accumulation(draws: &[(u32, PlannedDraw)]) -> Option<(u32, u32)> {
    draws.iter().any(|(_, draw)| draw.texaccum).then(|| {
        native_render::frame_graph::targets::game(1).expect("object accumulation target").size
    })
}

/// The texture accumulation level a pass sampling `target` (the guest's
/// engine texture 3, read when the pass was planned:
/// `world_layers::Texaccum::read`) binds on this target copy: the first
/// sampled level the targets give (the target's texture header), at the
/// target's guest size. `None` without a target;
/// an error when the level is not given or is one of the attachments
/// the pass draws into (the layer that accumulates into it).
pub fn texaccum_level(
    t: &gfx::external::ExternalAttachments, size: Option<(u32, u32)>,
) -> Result<Option<Texaccum<'_>>, &'static str> {
    texaccum_level_at(t, size, 0)
}

/// [`texaccum_level`] where the pass's `Stage::samples` give the target at
/// `index` (a pass that samples other targets first, as a layer stage does).
pub fn texaccum_level_at(
    t: &gfx::external::ExternalAttachments, size: Option<(u32, u32)>, index: usize,
) -> Result<Option<Texaccum<'_>>, &'static str> {
    let Some(guest_size) = size else { return Ok(None) };
    let level = t.sampled.get(index).and_then(Option::as_ref).ok_or("object texture accumulation unavailable")?;
    if level.view.texture() == t.color.texture() || level.view.texture() == t.depth.texture() {
        return Err("object texture accumulation is an attachment");
    }
    Ok(Some(Texaccum { view: &level.view, layers: &level.layers, guest_size }))
}

/// The texture camera's picture a pass whose draws sample engine texture 18
/// binds: the sampled level at `index` ([`ObjectsPass::camera_index`]), at
/// the target's guest size. `None` when no draw samples it; an error when
/// the level is not given or is one of the attachments.
pub fn camera_level(
    t: &gfx::external::ExternalAttachments, wanted: bool, index: usize,
) -> Result<Option<Texaccum<'_>>, &'static str> {
    if !wanted {
        return Ok(None);
    }
    let level = t.sampled.get(index).and_then(Option::as_ref).ok_or("object texture camera unavailable")?;
    if level.view.texture() == t.color.texture() || level.view.texture() == t.depth.texture() {
        return Err("object texture camera is an attachment");
    }
    Ok(Some(Texaccum { view: &level.view, layers: &level.layers, guest_size: native_render::object_program::CAMERA_SIZE }))
}

/// What a drawn part with neither a layer-3 program nor a layer-15 pass is
/// made of ([`ModelCoverage::unlayered`]): `material` (of the model's
/// materials), its loaded material `lit` when it loaded, else the load's
/// refusal from `refused`.
pub fn unlayered_part(material: u16, kind: impl std::fmt::Debug, lit: Option<&native_render::object_program_gpu::LitMaterial>, refused: &[String]) -> String {
    let Some(lit) = lit else {
        let prefix = format!("material {material}: ");
        let why = refused.iter().find(|r| r.starts_with(&prefix)).map_or("it did not load", |r| &r[prefix.len()..]);
        return format!("material {material} (kind {kind:?}): {why}");
    };
    let m = &lit.material;
    let layers: Vec<String> = m.layers.iter().map(|l| format!("{} at lod {} ({} passes)", l.layer, l.lod, l.passes.len())).collect();
    let layer3 = if m.layers.iter().any(|l| l.layer == 3) { "its layer 3 did not compile" } else { "no layer 3" };
    format!(
        "material {material} (kind {kind:?}), shader {:#010x}, template {:#010x}: {layer3}; layers [{}]",
        m.shader.0, m.template.0, layers.join(", ")
    )
}
