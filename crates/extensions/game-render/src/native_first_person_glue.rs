//! Host for native first-person arms and weapon. Every item is planned at
//! the layer-3 call against the entry draw state before its guest draw is
//! surrendered. The two model calls are separate frame stages in guest
//! order.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use native_render::object_program_gpu::{PipelineState, PlannedDraw};
use native_render::object_state::EntryStates;
use native_render::object_streams::StreamFormats;
use native_render::program::ViewInputs;
use render_bridge::native_first_person::{Dropped, Host, Outcome};
use render_bridge::native_objects::NativeSet;

use crate::native_first_person_load::{self, MapState, Models};
use crate::native_objects_glue::device_state;
use crate::native_world_glue::{palettes_hold, stage_palettes};

/// Hook memory as the stream-format reader expects it.
struct Ro<'a>(&'a dyn GuestMemory);

impl scene_extract::GuestRead for Ro<'_> {
    fn read_u32(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// State every item's plan inherits, resolved before `Host::draw` returns.
#[derive(Clone, Debug)]
struct LayerEntry {
    states: EntryStates,
    fog_words: [Option<u32>; 7],
    specular: Option<u32>,
    w_buffered: bool,
    /// What the auxiliary state toggle sets for the first person's view,
    /// read at the call (`scene_extract::layout::aux_depth::read`), and only when
    /// the draw state holds it off: an item toggling it draws with these, and
    /// skipping its draw leaves what its epilogue would
    /// (`native_objects_glue::aux_depth_at_rest`, layer 3's rule).
    aux: Option<frame_scene::AuxDepth>,
    /// The texture accumulation target engine texture 3 binds at the call,
    /// where the pass can be given its level
    /// (`native_objects_glue::sampled_texaccum`); an item sampling it
    /// refuses without one.
    texaccum: Option<native_render::world_layers::Texaccum>,
    /// The polygon stipple at the call
    /// (`native_objects_glue::device_stipple`), and whether it holds what
    /// a faded record's epilogue leaves
    /// (`native_objects_glue::stipple_at_rest`): every draw masks with its
    /// record's pattern (`native_objects_glue::record_stipple`), and an
    /// item with a fade byte draws only from the rest state.
    stipple: Result<Option<[u32; 32]>, ()>,
    stipple_at_rest: bool,
    /// What a flagged shader's prologue uploads from the active
    /// structure's parameter block, where the draw state and the engine
    /// already hold it (`native_objects_glue::structure_at_rest`); an item
    /// uploading it refuses without.
    structure: Option<frame_scene::StructureParameters>,
    /// Whether the stencil-off flags (`native_render::skip::STENCIL_OFF_FLAGS`,
    /// bits 8..24) are set at the call; `None` when they do not read. With
    /// them set the geometry draw's prologue sets stencil mode 0 and its
    /// epilogue mode 1; without, a marked record's sets mode 2 and its
    /// epilogue mode 1 (`frame_scene::PartFlags::STENCIL_MARK`).
    stencil_off: Option<bool>,
    /// Whether the draw state holds stencil mode 1
    /// (`native_objects_glue::in_stencil_mode_1`): what either bracket's
    /// epilogue leaves, so skipping it is state-neutral only from there.
    stencil_mode_1: bool,
}

/// A live shader edit (`native_edits::Edit::Shader`;
/// docs/apps/studio/realtime-edits.md, "The native refresh") drops the
/// viewmodels' map state: the next ask starts a new load of map `name`,
/// whose open reads the edited shaders through the metadata overlay, and
/// its parts are not drawn until it publishes. Their programs are
/// compiled per model as the load reaches them, so a reload by name is
/// what rebuilds them.
fn reload_on_shader_edit(state: &Mutex<Option<MapState>>, name: &str) {
    use render_bridge::native_edits::{self, Consumer, Edit};
    if !native_edits::pending(Consumer::FirstPerson) {
        return;
    }
    let edits = native_edits::drain(Consumer::FirstPerson);
    // The raw model and image edits share this queue. Leave them for
    // `refresh_edits`, or for the load a shader edit starts below.
    for &edit in edits.iter().filter(|e| !matches!(e, Edit::Shader { .. })) {
        native_edits::push(edit);
    }
    if !edits.iter().any(|e| matches!(e, Edit::Shader { .. })) {
        return;
    }
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    let retired = state.take();
    drop(state);
    if let Some(retired) = retired {
        retired.retire();
        logging::info!(target: "native_first_person", "{name}: a shader edit reloads the viewmodels");
    }
}

/// The installed host: current map generation and this call's entry state.
pub struct Glue {
    state: Arc<Mutex<Option<MapState>>>,
    gpu: (wgpu::Device, wgpu::Queue),
    generation: Mutex<u64>,
    entry: Mutex<Option<LayerEntry>>,
    /// A live edit's image refresh is running ([`Glue::refresh_edits`]);
    /// edits wait in the queue until it ends, so they apply in order.
    refreshing: Arc<std::sync::atomic::AtomicBool>,
    /// How long the view's draws have waited on a compiling variant.
    warm: Mutex<WarmGate>,
}

impl Host for Glue {
    fn hidden_reason(&self, player: u8) -> Option<&'static str> {
        if self.show_world_body(player) {
            return Some("chase_camera");
        }
        crate::forge_view::editing(player).then_some("forge_monitor")
    }

    fn show_world_body(&self, _player: u8) -> bool {
        crate::spectator_view::CHASE_DRAWN.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn retire_map(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let generation = render_bridge::native_map_work::generation();
        if state.as_ref().is_some_and(|s| s.map_generation != generation) {
            let retired = state.take().expect("a stale map exists");
            drop(state);
            retired.retire();
            *self.entry.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    fn native(&self, mem: &mut dyn GuestMemory, prepare_draw: bool) -> Option<Arc<NativeSet>> {
        *self.entry.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let mut map_name = [0; 32];
        let name = crate::health::read_map_name(mem, &mut map_name).ok()?;
        if name.is_empty() {
            return None;
        }
        let map_generation = render_bridge::native_map_work::generation();
        reload_on_shader_edit(&self.state, &name);
        let current = |state: &Option<MapState>| {
            state
                .as_ref()
                .is_some_and(|s| s.name == name.as_ref() && s.map_generation == map_generation)
        };
        let cold = !current(&self.state.lock().unwrap_or_else(|e| e.into_inner()));
        if cold {
            let _dispatch = timeline::setup::dispatch();
            let (palettes, formats) = (stage_palettes(&*mem), StreamFormats::read(&Ro(mem)));
            let mut generation = self.generation.lock().unwrap_or_else(|e| e.into_inner());
            *generation += 1;
            let next = *generation;
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if map_generation != render_bridge::native_map_work::generation() {
                return None;
            }
            if !current(&state) {
                let models = Arc::new(Models::default());
                let set = Arc::new(NativeSet {
                    map: name.to_string(),
                    generation: next,
                    ..NativeSet::default()
                });
                let worker = native_first_person_load::spawn_worker(
                    Arc::clone(&set),
                    Arc::downgrade(&models),
                    Arc::downgrade(&self.state),
                    palettes,
                    formats,
                    self.gpu.clone(),
                    map_generation,
                );
                let retired = state.replace(MapState {
                    name: name.into_owned(),
                    generation: next,
                    map_generation,
                    models,
                    set,
                    next: None,
                    tried: Default::default(),
                    requested: Default::default(),
                    sent: Default::default(),
                    worker,
                });
                drop(state);
                if let Some(retired) = retired {
                    retired.retire();
                }
            }
        }
        let (set, models) = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let state = state.as_mut().filter(|s| s.map_generation == map_generation)?;
            state.activate(timeline::frames());
            (Arc::clone(&state.set), Arc::clone(&state.models))
        };
        self.refresh_edits(&models);
        if !prepare_draw {
            return Some(set);
        }
        let used = models
            .palettes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if used.iter().any(Option::is_some) {
            let now = stage_palettes(&*mem);
            if !palettes_hold(&used, &|stage| now[stage].clone()) {
                return None;
            }
        }

        let entry = {
            let table = gfx::xdk::RenderStateTable::for_build(gfx::xdk::HALO2_BUILD);
            let stencil_off = mem.u32(native_render::skip::STENCIL_OFF_FLAGS).ok().map(native_render::skip::fog_bytes_set);
            let stencil_mode_1 = crate::native_objects_glue::in_stencil_mode_1_with(mem, device_state::stencil(mem));
            let mut states = EntryStates::read(|state| {
                table.canonical_to_guest(state.index()).and_then(|slot| device_state::render_state(mem, slot))
            });
            // Inside the stencil-off bracket every part draws with the
            // test off (mode 0), as layer 3's walk takes it.
            if stencil_off == Some(true) {
                states.0.retain(|(r, _)| *r != gfx::state::RenderStateType::StencilEnable);
                states.0.push((gfx::state::RenderStateType::StencilEnable, 0));
            }
            LayerEntry {
                states,
                stencil_off,
                stencil_mode_1,
                fog_words: device_state::fog_words(mem),
                specular: crate::native_objects_glue::device_specular(mem),
                w_buffered: device_state::w_buffered(mem),
                aux: scene_extract::layout::aux_depth::read(&Ro(mem))
                    .filter(|_| crate::native_objects_glue::aux_depth_at_rest(mem)),
                texaccum: crate::native_objects_glue::sampled_texaccum(mem, true).ok().flatten(),
                stipple: crate::native_objects_glue::device_stipple(mem),
                stipple_at_rest: crate::native_objects_glue::stipple_at_rest(mem),
                structure: scene_extract::layout::structure_parameters::read(&Ro(mem))
                    .filter(|p| crate::native_objects_glue::structure_at_rest(mem, p)),
            }
        };
        if !entry.w_buffered {
            return None;
        }
        *self.entry.lock().unwrap_or_else(|e| e.into_inner()) = Some(entry);
        Some(set)
    }
    fn layer_pass_count(&self, model: u32, layer: u8, level: u8, section: u16, part: u8, shader: u32) -> Option<usize> {
        let models = self.state.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|s| Arc::clone(&s.models))?;
        let lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
        lit.as_ref()?.layer_pass_count(model, layer, level, section, part, shader)
    }
    fn resident(&self) -> Option<Arc<NativeSet>> {
        let generation = render_bridge::native_map_work::generation();
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.as_ref().filter(|s| s.map_generation == generation).map(|s| Arc::clone(&s.set))
    }
    fn want(&self, model: u32) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(state) = state.as_mut() else {
            return;
        };
        if let Some(why) = state.models.failed.lock().unwrap_or_else(|e| e.into_inner()).get(&model) {
            panic!("one_frame: first-person model {model:#x} failed to load: {why}");
        }
        if state.worker.as_ref().is_some_and(|w| !w.running()) && !state.set.definitions.contains_key(&(model as u16)) {
            panic!("one_frame: first-person model {model:#x} loader stopped");
        }
        state.requested.insert(model as u16, model);
        let index = model as u16;
        let first = state.tried.insert(index);
        // Answered by the worker, yet not in the set: sent once more
        // (`native_first_person_load::send_again`). An unanswered ask is
        // never repeated, so a model asked every frame while the worker
        // is busy costs one load, not one per frame.
        let lost = !first && native_first_person_load::send_again(
            state.sent.get(&index).copied().unwrap_or(0),
            state.models.answered.lock().unwrap_or_else(|e| e.into_inner()).get(&model).copied().unwrap_or(0),
            state.set.definitions.contains_key(&index),
            state.next.as_ref().is_some_and(|(_, next)| next.definitions.contains_key(&index)),
            render_bridge::map_load::loaded(),
        );
        if (first || lost)
            && let Some(worker) = &state.worker
        {
            if lost {
                logging::warn_once!(
                    target: "native_first_person",
                    key: u64::from(model),
                    "{}: first-person model {model:#010x} was asked for and never loaded; asked again",
                    state.name
                );
            }
            *state.sent.entry(index).or_default() += 1;
            let _ = worker.send(model);
        }
    }

    fn model_load(&self, model: u32) -> Option<native_render::hand_pose::body::ModelLoad> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let state = state.as_ref()?;
        let index = model as u16;
        Some(native_render::hand_pose::body::ModelLoad {
            asked: state.requested.contains_key(&index),
            tried: state.tried.contains(&index),
            sends: state.sent.get(&index).copied().unwrap_or(0),
            loaded: state.set.definitions.contains_key(&index),
            pending: state.next.as_ref().is_some_and(|(_, next)| next.definitions.contains_key(&index)),
            failed: state.models.failed.lock().unwrap_or_else(|e| e.into_inner()).get(&model).cloned(),
            worker: state.worker.as_ref().is_some_and(|w| w.running()),
            phase: state.models.phase.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            tag: state.models.resolved.lock().unwrap_or_else(|e| e.into_inner()).get(&model).cloned(),
        })
    }

    /// The first person's parts from the scene, drawn in slot 10
    /// (`render_bridge::native_first_person`) by one frame stage, as the
    /// scene's objects draw theirs (`native_objects_glue::draw_walk`): the
    /// entry draw state read at the call ([`Host::native`] with
    /// `prepare_draw`), each part planned from its instance and rows as
    /// extraction copied them ([`plan_parts`]), the pipelines warmed, and
    /// the stage pushed while the load it was planned against is current.
    /// A part the plan refuses is `unsupported`; a stage that cannot be
    /// pushed drops its parts as `reservation`.
    fn draw(
        &self,
        mem: &mut dyn GuestMemory,
        scene: &frame_scene::FrameScene,
        _view: &frame_scene::View,
        _slot: frame_scene::ViewSlot,
        _mode: u32,
        parts: &[u32],
    ) -> Outcome {
        let reserved = || {
            let mut out = Outcome::default();
            out.drop(Dropped::Reservation, parts.len());
            out
        };
        if crate::cinematic_pass::reflection_active(mem) || self.native(mem, true).is_none() {
            return reserved();
        }
        let Some(entry) = self.entry.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return reserved();
        };
        let Some((gpu, generation)) = self.state.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|s| (Arc::clone(&s.models), s.generation)) else {
            return reserved();
        };
        // An animated pass samples its constants at the render clock.
        let time = native_render::layer_pass::render_time(&Ro(mem));
        let plan = plan_parts(mem, &gpu, scene, parts, &entry, time);
        let committed = !plan.draws.is_empty() && self.commit(mem, &gpu, generation, &entry, &plan.draws);
        settle(plan.refused, plan.draws.len(), committed)
    }

    fn draw_frame(&self, mem: &mut dyn GuestMemory, scene: &frame_scene::FrameScene, view: &frame_scene::View) -> usize {
        use render_bridge::native_first_person::{Skipped, skipped};
        // The view's Halo 3 parts the extract left for the family's pass,
        // taken first so a skipped view leaves none to the next.
        let natives = render_bridge::native_scene_lists::take_first_person_natives();
        render_bridge::native_first_person::note_family("halo3", &natives, view.aux_depth.is_some());
        let Some(set) = self.native(mem, false) else {
            skipped(Skipped::StaleSet);
            return 0;
        };
        let (models, running) = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let Some(state) = state.as_ref().filter(|s| s.generation == set.generation
                && s.map_generation == render_bridge::native_map_work::generation()) else {
                skipped(Skipped::StaleSet);
                return 0;
            };
            (Arc::clone(&state.models), state.worker.as_ref().is_some_and(|w| w.running()))
        };
        let states = crate::native_objects_glue::opaque_states();
        let time = native_render::layer_pass::render_time(&Ro(mem));
        let mut draws = Vec::new();
        // The view's layers besides 3 (`FIRST_PERSON_ITEM_LAYERS`), each
        // with its items' draws. Layers 1 and 17 bind the material bank's
        // c[18] row, and every layer for a pass that reads it unset, as the
        // scene's objects' do.
        let mut layered: Vec<(u8, Vec<(u32, PlannedDraw)>)> = Vec::new();
        // Each draw's model, part and shader, in draw order over `draws`
        // then `layered`, for a gap that names one.
        let mut names: Vec<DrawName> = Vec::new();
        let mut layer_entry = native_render::object_program_gpu::ObjectLayerEntry {
            states: crate::native_objects_glue::opaque_states(),
            c18: crate::native_objects_glue::entry_states(mem).0.c18,
        };
        // Hardware `c[20]` through layer 3's parts: the bank's register
        // 2, then what each drawn pass that declares it leaves.
        let mut row20 = layer_entry.c18.row20();
        {
            let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
            for instance in scene.instances_of(view) {
                if !set.definitions.contains_key(&(instance.model as u16)) {
                    if let Some(why) = models.failed.lock().unwrap_or_else(|e| e.into_inner()).get(&instance.model) {
                        panic!("one_frame: first-person model {:#x} failed to load: {why}", instance.model);
                    }
                    if !running {
                        panic!("one_frame: first-person model {:#x} loader stopped", instance.model);
                    }
                    self.want(instance.model);
                    continue;
                }
                let lit = lit.as_ref().expect("one_frame: first-person geometry unavailable");
                for part in scene.parts_of(instance) {
                    let mut draw = lit.plan_part_of(instance.model, scene, instance, part, &states, time,
                        view.structure_parameters.as_ref(), false, row20).unwrap_or_else(|why| {
                            panic!("one_frame: first-person model {:#x} part {:?}: {why}", instance.model, part.key)
                        });
                    row20 = lit.row20_after(instance.model, row20, &draw);
                    // Layer 3's parts with record bit 11 draw under the
                    // toggle `0x00012d50` as the view's layers do.
                    draw.aux_depth = aux_for(part.flags, view);
                    draws.push((instance.model, draw));
                    names.push(DrawName { model: instance.model, key: part.key, layer: 3, pass: 0 });
                }
            }
            // Nothing is made before the first model has loaded, which on a
            // busy machine is frames after the view first asks for it.
            let Some(lit) = lit.as_mut() else {
                skipped(Skipped::Unresident);
                return 0;
            };
            let mut layer_names = Vec::new();
            // Layer 3's parts draw after layer 1 and before the later
            // layers: the `c[18]` row a part's pass writes is what a later
            // layer's pass that reads the register unset takes.
            let mut layer3 = Some(&draws);
            for pass in scene.layers_of(view) {
                if pass.layer != 1 && let Some(parts) = layer3.take() {
                    for (model, draw) in parts {
                        layer_entry.c18 = lit.c18_after(*model, layer_entry.c18, std::slice::from_ref(draw));
                    }
                }
                let mut planned = Vec::new();
                for item in scene.items_of(pass) {
                    match lit.plan_layer_item(item.model, pass.layer, scene, pass, item, &layer_entry) {
                        Ok(made) => {
                            layer_entry.c18 = lit.c18_after(item.model, layer_entry.c18, &made);
                            layer_names.extend(std::iter::repeat_n(
                                DrawName { model: item.model, key: item.key, layer: pass.layer, pass: item.pass }, made.len(),
                            ));
                            planned.extend(made.into_iter().map(|draw| (item.model, draw)));
                        }
                        // A render gap: logged once, the item drawn as nothing.
                        Err(why) => {
                            render_bridge::gap::once(format_args!(
                                "one_frame: first-person model {:#x} section {} part {} shader {:#x} layer {} pass {}: {why:?}",
                                item.model, item.key.section, item.key.part, item.key.shader, pass.layer, item.pass
                            ));
                        }
                    }
                }
                layered.push((pass.layer, planned));
            }
            names.extend(layer_names);
            // Every set's variants are asked for before any holds the
            // frame, so they compile together: one set at a time put each
            // later layer a whole queue round behind the one before.
            let (gpu, colour, depth) = crate::native_world_glue::pipeline_target();
            let states: Vec<PipelineState> = std::iter::once(&draws)
                .chain(layered.iter().map(|(_, planned)| planned))
                .flat_map(|set| lit.frame_pipeline_states(&gpu, colour, depth, set))
                .collect();
            // Only layer 3 (the arms and weapon) and layer 1 (the depth
            // and accumulation it draws over) hold the view; a later
            // layer's item still compiling is left out until it is ready.
            let holds: Vec<bool> = names.iter().map(|n| holds_view(n.layer)).collect();
            let admit = self.warm.lock().unwrap_or_else(|e| e.into_inner()).admit(timeline::frames(), &states, &holds);
            let (keep, overdue) = match admit {
                // A layer 1 or 3 variant still compiling: no part of the
                // view draws this frame, so the frame is held, as the
                // objects stage's is, rather than shown without the arms.
                Admit::Hold => {
                    skipped(Skipped::PipelinesWarming);
                    return 0;
                }
                Admit::Draw { keep, overdue } => (keep, overdue),
            };
            for (name, state) in names.iter().zip(&states) {
                match state {
                    PipelineState::Ready => {}
                    PipelineState::Warming if overdue => {
                        render_bridge::gap::once(format_args!(
                            "one_frame: first-person {name}: its pipeline is still compiling after {WARM_FRAMES} frames, so the view draws without it until it is ready"
                        ));
                    }
                    PipelineState::Warming => {}
                    PipelineState::Failed(why) => {
                        render_bridge::gap::once(format_args!("one_frame: first-person {name}: {why}"));
                    }
                }
            }
            // The layer-3 draws the host keeps, for `render.first_person`.
            render_bridge::native_first_person::note_drawn(
                names.iter().zip(&keep).filter(|(_, kept)| **kept)
                    .map(|(n, _)| (n.model, n.key.section, n.key.part, n.layer)).collect(),
            );
            let mut keep = keep.into_iter();
            draws.retain(|_| keep.next().unwrap_or(false));
            for (_, planned) in &mut layered {
                planned.retain(|_| keep.next().unwrap_or(false));
            }
        }
        // Layer 1 before layer 3: it writes the depth layer 3's `Equal`
        // passes test (the arms, part of the weapon) and the accumulation
        // target layer 3 samples; the rest after. All in the view's
        // transparents slot, where the first person draws over the world.
        let mut submitted = draws.len() + layered.iter().map(|(_, planned)| planned.len()).sum::<usize>();
        let slot = frame_types::SlotAt { slot: frame_types::Slot::Transparents, view: view.key.view };
        let h3 = h3_draws(self, &models, &set, natives, view);
        let token = crate::native_world_glue::view_token(scene.id.frame, u32::from(view.key.view));
        let layer_models: Arc<dyn crate::native_layers_glue::LayerModels> = Arc::<Models>::clone(&models);
        // The player chain's weapon screen copy (`0x0002afa0`, with the fog
        // byte set before the first person): a window of the view about the
        // centre anchor, filtered into the 64 by 64 target `0x10` the first
        // person's engine texture 27 samples (the sniper rifle's screen).
        // Read while the view's render camera and user are current.
        if let Some(Some(screen)) = render_bridge::sim_view::with_sim_owned(mem, scene_extract::hud::weapon_screen) {
            native_render::frame_builder().push(native_render::stage::FrameOp::CopyRegion {
                from: frame_types::TargetRef::SceneColour,
                to: frame_types::TargetRef::Slot(native_render::frame_graph::targets::WEAPON_SCREEN_SLOT),
                region: weapon_screen_region(screen.source()),
            });
        }
        let (first, later): (Vec<_>, Vec<_>) = layered.into_iter().filter(|(_, p)| !p.is_empty()).partition(|(layer, _)| *layer == 1);
        for (layer, planned) in first {
            let texaccum = crate::native_objects_glue::frame_accumulation(&planned);
            crate::native_layers_glue::push_object_layer_at(slot, token, layer, Arc::clone(&layer_models), planned, texaccum, native_render::passes::Pass::FirstPerson);
        }
        let h3_objects = Arc::clone(&models.h3);
        if !draws.is_empty() {
            let texaccum = crate::native_objects_glue::frame_accumulation(&draws);
            native_render::frame_builder().push(native_render::stage::FrameOp::Stage {
                slot,
                stage: Box::new(FirstPersonPass { models, draws, texaccum }),
            });
        }
        // The Halo 3 parts after layer 3's, opaque, lit by the owner's probe
        // (docs/games/h3/materials.md, "Object lighting").
        for (aux, draws) in h3 {
            if draws.is_empty() {
                continue;
            }
            // These resident parts bypass the translated layer lists. Count
            // both depth groups so a native-only view reports a submission.
            submitted += draws.len();
            let mut stage = h3_render::objects::ObjectStage::new(
                Arc::clone(&h3_objects), draws, native_render::passes::Pass::FirstPerson, aux,
            );
            if aux.is_some() && view.key.kind == frame_scene::ViewKind::Game && view.eyes.is_none()
                && !native_render::immersive::present()
            {
                // Capture the HUD's aim while its render camera and player
                // are current. The render thread must not read guest state.
                if let Some(Some(y)) = render_bridge::sim_view::with_sim_owned(mem, scene_extract::hud::aim) {
                    stage = stage.with_aim(y, view.camera.viewport);
                }
            }
            native_render::frame_builder().push(native_render::stage::FrameOp::Stage { slot, stage: Box::new(stage) });
        }
        for (layer, planned) in later {
            let texaccum = crate::native_objects_glue::frame_accumulation(&planned);
            crate::native_layers_glue::push_object_layer_at(slot, token, layer, Arc::clone(&layer_models), planned, texaccum, native_render::passes::Pass::FirstPerson);
        }
        submitted
    }

    /// The held cut's check (`render_bridge::native_first_person::check`):
    /// the parts planned as [`Host::draw`] plans them, with their
    /// pipelines warm, reserving and drawing nothing.
    fn plan(
        &self,
        mem: &mut dyn GuestMemory,
        scene: &frame_scene::FrameScene,
        _view: &frame_scene::View,
        parts: &[u32],
    ) -> Outcome {
        let reserved = || settle(0, parts.len(), false);
        if self.native(mem, true).is_none() {
            return reserved();
        }
        let Some(entry) = self.entry.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return reserved();
        };
        let Some(gpu) = self.state.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|s| Arc::clone(&s.models)) else {
            return reserved();
        };
        let time = native_render::layer_pass::render_time(&Ro(mem));
        let plan = plan_parts(mem, &gpu, scene, parts, &entry, time);
        let warm = !plan.draws.is_empty() && (|| {
            let (gpu_device, color, depth) = crate::native_world_glue::pipeline_target();
            let mut lit = gpu.lit.try_lock().ok()?;
            Some(lit.as_mut()?.prewarm_draws(&gpu_device, color, depth, &plan.draws))
        })() == Some(true);
        settle(plan.refused, plan.draws.len(), warm)
    }
}

/// Frames (`timeline::frames`) the view is held on a variant still
/// compiling before it draws without it: a compile that never ends must
/// not hide the arms and weapon for good.
const WARM_FRAMES: u64 = 600;

/// A first-person draw as a gap names it: its model, part, shader and layer.
#[derive(Clone, Copy, Debug)]
struct DrawName {
    model: u32,
    key: frame_scene::ItemKey,
    layer: u8,
    pass: u8,
}

impl std::fmt::Display for DrawName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f, "model {:#x} section {} part {} shader {:#x} layer {}",
            self.model, self.key.section, self.key.part, self.key.shader, self.layer
        )?;
        if self.layer != 3 {
            write!(f, " pass {}", self.pass)?;
        }
        Ok(())
    }
}

/// Whether a draw on `layer` holds the view while its variant compiles:
/// layer 3, the arms and weapon, and layer 1, which writes the depth and
/// accumulation layer 3 draws over. A later layer's item (an
/// illumination, a reflection, a Halo 1 weapon's counter digits on layer
/// 7) is left out until it is ready, as the scene's objects leave theirs
/// (`native_objects_glue::plan::holds_object`): a new variant of one must not
/// hide the arms and weapon while the level's compiles queue ahead of it.
/// The weapon screen's window of the view (`[x, y, w, h]` in the view's
/// target's guest pixels, `scene_extract::hud::WeaponScreen::source`) in
/// the frame graph's normalized coordinates over the scene colour, which
/// holds the guest's 640 by 480 target at the render scale.
fn weapon_screen_region([x, y, w, h]: [f32; 4]) -> [f32; 4] {
    let (gw, gh) = native_render::frame_graph::targets::GUEST;
    let (gw, gh) = (gw as f32, gh as f32);
    [x / gw, y / gh, w / gw, h / gh]
}

fn holds_view(layer: u8) -> bool {
    matches!(layer, 1 | 3)
}

/// What the view does with its draws' pipelines this frame ([`WarmGate::admit`]).
#[derive(Debug, PartialEq, Eq)]
enum Admit {
    /// Hold the frame: a variant of a draw that holds the view
    /// ([`holds_view`]) is still compiling.
    Hold,
    /// Draw the draws marked `true` in `keep`, each one whose pipeline is
    /// ready. `overdue`: a variant has been compiling for [`WARM_FRAMES`]
    /// frames or more.
    Draw { keep: Vec<bool>, overdue: bool },
}

/// How long the view's draws have waited on a compiling variant.
#[derive(Debug, Default)]
struct WarmGate {
    /// The frame the current wait began.
    since: Option<u64>,
}

impl WarmGate {
    /// The view's decision at `frame` over its draws' `states`, `holds`
    /// saying draw by draw whether it holds the view ([`holds_view`]):
    /// held while a holding draw's variant compiles, for at most
    /// [`WARM_FRAMES`] frames in a row; past that, and always for a failed
    /// variant or a compiling one of a draw that does not hold, the view
    /// draws the ready draws without the rest.
    fn admit(&mut self, frame: u64, states: &[PipelineState], holds: &[bool]) -> Admit {
        let keep = states.iter().map(|s| *s == PipelineState::Ready).collect();
        if !states.contains(&PipelineState::Warming) {
            self.since = None;
            return Admit::Draw { keep, overdue: false };
        }
        let since = *self.since.get_or_insert(frame);
        let overdue = frame.saturating_sub(since) >= WARM_FRAMES;
        let holding = states.iter().zip(holds).any(|(s, &h)| h && *s == PipelineState::Warming);
        if holding && !overdue {
            return Admit::Hold;
        }
        Admit::Draw { keep, overdue }
    }
}

/// What a first-person part with `flags` draws under: the view's auxiliary
/// state (`0x00012d50` on) when its record has bit 11, else the device's.
fn aux_for(flags: frame_scene::PartFlags, view: &frame_scene::View) -> Option<frame_scene::AuxDepth> {
    view.aux_depth.filter(|_| flags.contains(frame_scene::PartFlags::AUX_DEPTH))
}

#[cfg(test)]
mod warm_tests {
    use super::*;
    use PipelineState::{Failed, Ready, Warming};

    fn draw(keep: Vec<bool>, overdue: bool) -> Admit {
        Admit::Draw { keep, overdue }
    }

    #[test]
    fn the_weapon_screen_window_is_normalized_over_the_guest_target() {
        assert_eq!(super::weapon_screen_region([280.0, 180.0, 80.0, 120.0]), [0.4375, 0.375, 0.125, 0.25]);
        assert_eq!(super::weapon_screen_region([0.0, 0.0, 640.0, 480.0]), [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn a_compiling_variant_holds_the_view_until_the_budget_then_draws_without_it() {
        let mut gate = WarmGate::default();
        let states = [Ready, Warming, Ready];
        let holds = [true; 3];
        // Held from the first frame a variant compiles, to the budget.
        assert_eq!(gate.admit(100, &states, &holds), Admit::Hold);
        assert_eq!(gate.admit(100 + WARM_FRAMES - 1, &states, &holds), Admit::Hold);
        // Past it the ready draws draw: the arms are not hidden for good.
        assert_eq!(gate.admit(100 + WARM_FRAMES, &states, &holds), draw(vec![true, false, true], true));
        // Once it compiles the whole view draws, and a later wait starts
        // its own budget.
        assert_eq!(gate.admit(100 + WARM_FRAMES + 1, &[Ready; 3], &holds), draw(vec![true; 3], false));
        assert_eq!(gate.admit(5000, &states, &holds), Admit::Hold);
    }

    #[test]
    fn a_failed_variant_never_holds_the_view() {
        let mut gate = WarmGate::default();
        let failed = Failed("shader variant compilation failed");
        assert_eq!(gate.admit(7, &[failed, Ready], &[true; 2]), draw(vec![false, true], false));
        assert_eq!(gate.admit(7, &[], &[]), draw(Vec::new(), false));
    }

    /// A Halo 1 assault rifle's counter digits are layer-7 items
    /// (`illum_detail`, `h1_convert::shad::ILLUM_DETAIL`), a variant no
    /// other draw of the level shares. On Rat Race it compiled behind the
    /// level's queue for about 550 frames, and the view, held for it, drew
    /// neither the arms nor the rifle. The arms and weapon (layer 3) and
    /// layer 1 draw at once; the digits join when ready, and only a wait
    /// past the budget is overdue (a gap).
    #[test]
    fn a_later_layers_compiling_item_never_hides_the_arms_and_weapon() {
        let mut gate = WarmGate::default();
        let layers = [1u8, 3, 3, 7, 7];
        let holds: Vec<bool> = layers.iter().map(|&l| holds_view(l)).collect();
        let states = [Ready, Ready, Ready, Warming, Warming];
        let without_digits = vec![true, true, true, false, false];
        assert_eq!(gate.admit(100, &states, &holds), draw(without_digits.clone(), false));
        assert_eq!(gate.admit(100 + WARM_FRAMES, &states, &holds), draw(without_digits, true));
        assert_eq!(gate.admit(100 + WARM_FRAMES + 1, &[Ready; 5], &holds), draw(vec![true; 5], false));
        // A layer 1 or 3 variant compiling still holds the view.
        assert_eq!(gate.admit(900, &[Ready, Warming, Ready, Warming, Ready], &holds), Admit::Hold);
        assert_eq!(gate.admit(901, &[Warming, Ready, Ready, Ready, Ready], &holds), Admit::Hold);
        assert!(!holds_view(7) && !holds_view(8) && !holds_view(20));
    }

    #[test]
    fn a_gap_names_the_model_part_shader_and_layer() {
        let key = frame_scene::ItemKey { record: 0, shader: 0xe1a0_0123, section: 2, part: 1, implementation: 0 };
        let base = DrawName { model: 0xe0f0_0042, key, layer: 3, pass: 0 };
        assert_eq!(base.to_string(), "model 0xe0f00042 section 2 part 1 shader 0xe1a00123 layer 3");
        let item = DrawName { layer: 8, pass: 1, ..base };
        assert_eq!(item.to_string(), "model 0xe0f00042 section 2 part 1 shader 0xe1a00123 layer 8 pass 1");
    }
}

#[cfg(test)]
mod aux_tests {
    use super::*;
    use frame_scene::{AuxDepth, PartFlags, SceneBuilder, SceneId, ViewKey, ViewKind};

    fn aux() -> AuxDepth {
        AuxDepth { at_hand: false, scale: 0.5, rows: [[0.5; 4]; 4], clip: [0.5, 100.0], rest_rows: [[1.0; 4]; 4], rest_clip: [1.0, 100.0] }
    }

    fn view(with: bool) -> (std::sync::Arc<frame_scene::FrameScene>, usize) {
        let mut b = SceneBuilder::default();
        b.begin(SceneId { map_epoch: 1, frame: 1, tick: 1 });
        let camera = frame_scene::Camera {
            position: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], fov: 1.0, projection_xy: None,
            viewport: [0, 0, 480, 640], near: 0.1, far: 100.0,
        };
        b.open_view(ViewKey { kind: ViewKind::FirstPerson, player: 0, view: 0 }, camera).unwrap();
        if with {
            b.set_aux_depth(aux()).unwrap();
        }
        (b.seal(Default::default()).unwrap(), 0)
    }

    #[test]
    fn a_bit_11_part_draws_under_the_views_toggle_and_another_does_not() {
        let (scene, i) = view(true);
        assert_eq!(aux_for(PartFlags::AUX_DEPTH, &scene.views[i]), Some(aux()));
        assert_eq!(aux_for(PartFlags::default(), &scene.views[i]), None);
        let (bare, i) = view(false);
        assert_eq!(aux_for(PartFlags::AUX_DEPTH, &bare.views[i]), None);
    }
}

/// What a call's draw comes to: the parts the plan refused are
/// `unsupported`; the planned ones are drawn when their stage was pushed,
/// else each is a `reservation` drop.
fn settle(refused: usize, planned: usize, committed: bool) -> Outcome {
    let mut out = Outcome::default();
    out.drop(Dropped::Unsupported, refused);
    if committed {
        out.drawn = planned;
    } else {
        out.drop(Dropped::Reservation, planned);
    }
    out
}

impl Glue {
    /// Pushes one first-person stage of `draws` while load `generation`
    /// (whose models are `gpu`) is the current map's: `false`, and nothing
    /// is drawn, when the pipelines are still warming or the load moved on.
    fn commit(
        &self,
        mem: &mut dyn GuestMemory,
        gpu: &Arc<Models>,
        generation: u64,
        entry: &LayerEntry,
        draws: &[(u32, PlannedDraw)],
    ) -> bool {
        let (gpu_device, color, depth) = crate::native_world_glue::pipeline_target();
        let warmed = gpu
            .lit
            .try_lock()
            .ok()
            .and_then(|mut lit| lit.as_mut().map(|lit| lit.prewarm_draws(&gpu_device, color, depth, draws)));
        if warmed != Some(true) {
            return false;
        }
        let texaccum = entry.texaccum.filter(|_| draws.iter().any(|(_, draw)| draw.texaccum));
        let pass = Box::new(FirstPersonPass {
            models: Arc::clone(gpu),
            draws: draws.to_vec(),
            texaccum: texaccum.map(|t| t.size),
        });
        let view = render_bridge::one_frame::scene_view(mem
            .u32(engine::render_loop::occlusion::guest::VIEW_INDEX)
            .unwrap_or(u32::MAX));
        // The load the pass was planned against, held to the push.
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !state.as_ref().is_some_and(|state| {
            state.generation == generation
                && state.map_generation == render_bridge::native_map_work::generation()
                && Arc::ptr_eq(&state.models, gpu)
        }) {
            return false;
        }
        native_render::stage::frame_builder().push(native_render::stage::FrameOp::Stage {
            slot: frame_types::SlotAt { slot: frame_types::Slot::Opaque, view: view as u8 },
            stage: pass,
        });
        true
    }

    /// Applies the queued live edits to the first-person models
    /// (docs/apps/studio/realtime-edits.md, "The native refresh"): an edited
    /// `mode` that was asked for is asked of the loader again, which
    /// reads it from the map file the raw overlay serves edited and
    /// replaces it in the draw set; each edited image is decoded again
    /// and its textures rewritten, on a worker
    /// ([`native_first_person_load::refresh_images`]).
    fn refresh_edits(&self, models: &Arc<Models>) {
        use render_bridge::native_edits::{self, Consumer, Edit};
        if !native_edits::pending(Consumer::FirstPerson)
            || self.refreshing.load(std::sync::atomic::Ordering::Acquire)
        {
            return;
        }
        let (name, map_generation) = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let Some(state) = state
                .as_ref()
                .filter(|s| s.map_generation == render_bridge::native_map_work::generation())
            else {
                return;
            };
            (state.name.clone(), state.map_generation)
        };
        let edits = native_edits::drain(Consumer::FirstPerson);
        let mut images = Vec::new();
        {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let Some(state) = state.as_ref() else { return };
            for edit in edits {
                match edit {
                    Edit::Model { tag } => {
                        if let Some(&asked) = state.requested.get(&(tag as u16))
                            && let Some(worker) = &state.worker
                        {
                            let _ = worker.send(asked);
                        }
                    }
                    Edit::Image { bitmap, image } => images.push((map::TagId(bitmap), image)),
                    Edit::Section { .. } | Edit::Tag { .. } | Edit::Shader { .. } => {}
                }
            }
        }
        if images.is_empty() {
            return;
        }
        self.refreshing
            .store(true, std::sync::atomic::Ordering::Release);
        let refreshing = Arc::clone(&self.refreshing);
        let (models, queue) = (Arc::clone(models), self.gpu.1.clone());
        let launched = background::spawn("native-first-person edits", move || {
            native_first_person_load::refresh_images(
                &name,
                map_generation,
                &models,
                &images,
                &queue,
            );
            refreshing.store(false, std::sync::atomic::Ordering::Release);
        });
        if let Err(e) = launched {
            self.refreshing
                .store(false, std::sync::atomic::Ordering::Release);
            logging::warn!(
                target: "native_first_person", "could not start the live edit refresh ({e}); the models keep their pixels until the map reloads"
            );
        }
    }
}

/// Installs the host beside the other native render stages.
pub fn install() {
    *LAYER_SOURCE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let gpu = crate::native_world_glue::upload_device();
    let state = Arc::new(Mutex::new(None));
    *LAYER_SOURCE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&state));
    render_bridge::native_first_person::set_host(Arc::new(Glue {
        gpu,
        state,
        generation: Mutex::new(0),
        entry: Mutex::new(None),
        refreshing: Arc::default(),
        warm: Mutex::default(),
    }));
}

/// The first-person host's map state, which the first person's layers
/// 1, 7, 8 and 20 draw their object items from (`native_layers_glue`): set at
/// install.
static LAYER_SOURCE: Mutex<Option<Arc<Mutex<Option<MapState>>>>> = Mutex::new(None);

impl crate::native_layers_glue::LayerModels for Models {
    fn lit(&self) -> &Mutex<Option<native_render::object_program_gpu::LitObjects>> {
        &self.lit
    }

    fn projection_factor(&self) -> f32 {
        crate::native_world_glue::projection_factor()
    }
}

#[derive(Default)]
struct ViewPlan {
    /// Parts the plan refused, each counted with its reason.
    refused: usize,
    /// Exact planned draws, in the view's order.
    draws: Vec<(u32, PlannedDraw)>,
}

/// Plans every offered part (`parts`, indices into `scene.parts`) of the
/// first person's view from its instance and rows as extraction copied
/// them (`LitObjects::plan_part_of`, the scene objects' planner). Only a
/// fully resolved plan is a draw: a missing model, program, constant,
/// entry field or W mode is a refusal here, before `Host::draw` returns,
/// never a silent encode-time omission.
fn plan_parts(
    mem: &dyn GuestMemory,
    models: &Models,
    scene: &frame_scene::FrameScene,
    parts: &[u32],
    entry: &LayerEntry,
    time: Option<f64>,
) -> ViewPlan {
    let mut out = ViewPlan::default();
    let Ok(lit) = models.lit.try_lock() else {
        out.refused = parts.len();
        count_refusal("the first-person models are being replaced");
        return out;
    };
    // Hardware `c[20]` through the parts: the bank's register 2, then
    // what each drawn pass that declares it leaves.
    let mut row20 = crate::native_objects_glue::bank_row20(mem);
    for &index in parts {
        let planned = (|| -> Result<(u32, PlannedDraw), String> {
            let part = scene.parts.get(index as usize).ok_or("the part is not in the scene")?;
            let instance = scene.instances.get(part.instance as usize).ok_or("the part's instance is not in the scene")?;
            let model = instance.model;
            if !entry.w_buffered {
                return Err("the draws are not W-buffered".into());
            }
            // A record's fade byte: its prologue sets the stipple pattern
            // the byte picks and its epilogue the rest one
            // (`frame_scene::PartFlags::FADE`).
            let faded = part.flags.contains(frame_scene::PartFlags::FADE);
            if faded && !entry.stipple_at_rest {
                return Err("the record's fade byte, where the draw state does not hold the rest stipple and a cached fade of one, which its epilogue leaves".into());
            }
            let stipple = crate::native_objects_glue::record_stipple(mem, entry.stipple, part.key.record, faded)
                .map_err(|()| "the polygon stipple's pattern, which the stipple switch or the record's fade does not give exactly")?;
            // A shader whose prologue uploads the structure's parameter
            // block (`frame_scene::PartFlags::STRUCTURE_PARAMETERS`).
            if part.flags.contains(frame_scene::PartFlags::STRUCTURE_PARAMETERS) && entry.structure.is_none() {
                return Err("the structure's parameter block, whose upload the draw state and the engine do not hold".into());
            }
            // The stencil brackets the geometry draw's prologue and
            // epilogue make, as layer 3's walk draws them: mode 0 with the
            // stencil-off flags set, mode 2 for a marked record otherwise,
            // each leaving mode 1.
            let stencil_off = entry.stencil_off.ok_or("the stencil-off flags, which do not read")?;
            let marked = !stencil_off && part.flags.contains(frame_scene::PartFlags::STENCIL_MARK);
            if (stencil_off || marked) && !entry.stencil_mode_1 {
                return Err("the stencil bracket of the geometry draw, where the draw state does not hold stencil mode 1, which its epilogue leaves".into());
            }
            let lit = lit.as_ref().ok_or("no first-person model is uploaded")?;
            let mut draw = lit.plan_part_of(model, scene, instance, part, &entry.states, time, entry.structure.as_ref(), false, row20)?;
            row20 = lit.row20_after(model, row20, &draw);
            if marked {
                native_render::object_state::mark(&mut draw.state);
            }
            draw.stipple = stipple;
            // A record toggling the auxiliary state draws with what the
            // toggle sets for the first person's view.
            if part.flags.contains(frame_scene::PartFlags::AUX_DEPTH) {
                draw.aux_depth = Some(
                    entry.aux.ok_or("the auxiliary depth state, which the draw state does not hold off")?,
                );
            }
            // A flagged shader's item before the frame's structure target
            // copy (`frame_scene::PartFlags::TARGET_UNCOPIED`): drawn unless
            // its program has flag bit 20, whose draw would make the copy.
            if native_render::object_program_gpu::makes_target_copy(part.flags, [lit.planned_pass(model, &draw)]) {
                return Err("the shader's flag bit 0 before the frame's structure target copy, with a program of flag bit 20, whose draw would make the copy".into());
            }
            if draw.texaccum && entry.texaccum.is_none() {
                return Err(
                    "it samples the texture accumulation target, which is not bound or not given to this pass"
                        .into(),
                );
            }
            crate::native_objects_glue::layer_draw_fog(
                lit, model, &mut draw, &entry.fog_words, entry.specular,
            ).ok_or("the first-person fog or final combiner state is unavailable")?;
            Ok((model, draw))
        })();
        match planned {
            Ok(draw) => out.draws.push(draw),
            Err(why) => {
                out.refused += 1;
                count_refusal(&why);
            }
        }
    }
    out
}

static REFUSED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static REASONS: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn count_refusal(why: &str) {
    REFUSED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut reasons = REASONS.lock().unwrap_or_else(|e| e.into_inner());
    let reasons = reasons.get_or_insert_with(HashSet::new);
    if reasons.len() < 64 && reasons.insert(why.to_owned()) {
        logging::warn!(
            target: "native_first_person", "a part is not drawn: {why} (each reason logged once)"
        );
    }
}

/// The Halo 3 family's draws of the view's native parts (`natives`):
/// each whose model has loaded and whose part is resident in the
/// family's pass, lit by the probe intersecting its owner's bounds and tinted by its
/// record owner's change colours. A model not
/// loaded yet is asked for (it may have no other part, so no instance
/// asks for it) and draws nothing this frame.
fn h3_draws(
    glue: &Glue,
    models: &Models,
    set: &NativeSet,
    natives: Vec<render_bridge::native_scene_lists::FirstPersonNative>,
    view: &frame_scene::View,
) -> [(Option<frame_scene::AuxDepth>, Vec<h3_render::objects::Draw>); 2] {
    // The look-down body stays at world depth. Arms and held models
    // share the auxiliary depth group and use their family lens in flat play.
    let mut out = [(None, Vec::new()), (view.aux_depth, Vec::new())];
    if natives.is_empty() {
        return out;
    }
    use render_bridge::native_first_person::{Admission, note_admissions};
    let mut admissions = Vec::with_capacity(natives.len());
    let resident = models.h3.lock().unwrap_or_else(|e| e.into_inner());
    let level = h3_render::objects::level();
    let mut probe: Option<([f32; 3], f32, h3_render::probe::Probe)> = None;
    for native in natives {
        if !set.definitions.contains_key(&(native.model as u16)) {
            glue.want(native.model);
            admissions.push(Admission::MissingModel);
            continue;
        }
        let key = (native.model, native.section, native.part);
        if resident.as_ref().and_then(|r| r.look(key)).is_none() {
            admissions.push(Admission::MissingPart);
            continue;
        }
        let lit = match (level.as_ref(), probe) {
            (None, _) => h3_render::object_light::record_probe(native.lighting.as_ref()),
            (_, Some((at, radius, p))) if at == native.centre && radius == native.radius => p,
            (Some(level), _) => {
                let p = level.probes().at_sphere(native.centre, native.radius);
                probe = Some((native.centre, native.radius, p));
                p
            }
        };
        let group = usize::from(aux_for(native.flags, view).is_some());
        out[group].1.push(h3_render::objects::Draw { key, palette: native.rows, probe: lit, change_colours: native.change_colours, functions: native.functions, scene_rows: Some(native.scene_rows), sphere: None });
        admissions.push(Admission::Submitted);
    }
    note_admissions("halo3", &admissions);
    out
}

/// One first-person call's preplanned draws.
struct FirstPersonPass {
    models: Arc<Models>,
    draws: Vec<(u32, PlannedDraw)>,
    /// Logical dimensions used by engine texture 3.
    texaccum: Option<(u32, u32)>,
}

impl FirstPersonPass {
    /// The call's packets for the frame's open pass on these attachments.
    fn packets(
        &self,
        target: &gfx::external::ExternalAttachments,
        request: &native_render::program::ViewInputs,
    ) -> Result<gfx::external::ExternalDraws, &'static str> {
        let mut guard = self.models.lit.lock().unwrap_or_else(|e| e.into_inner());
        let lit = guard
            .as_mut()
            .ok_or("planned first-person geometry unavailable")?;
        if !self
            .draws
            .iter()
            .all(|(model, draw)| lit.has(*model) && !draw.indices.is_empty())
        {
            return Err("planned first-person geometry unavailable");
        }
        let view = ViewInputs { size: target.size, ..*request };
        let accumulation = crate::native_objects_glue::texaccum_level(target, self.texaccum)?;
        // The weapon screen copy (engine texture 27), after the
        // accumulation level in `Stage::samples`.
        let screen = if self.draws.iter().any(|(_, d)| d.weapon_screen) {
            let at = usize::from(self.texaccum.is_some());
            let level = target.sampled.get(at).and_then(Option::as_ref).ok_or("first-person weapon screen unavailable")?;
            Some(level.view.clone())
        } else {
            None
        };
        lit.set_weapon_screen(screen);
        let draws = lit.draws_with_view(
            &target.device,
            &target.queue,
            &target.uploads,
            target.color_format,
            target.depth_format,
            target.size,
            &view,
            crate::native_world_glue::projection_factor(),
            &self.draws,
            accumulation,
            None, None, None, native_render::surface_fog::first_person(target.lighting), None, false,
        )?;
        Ok(draws)
    }
}

impl native_render::stage::Stage for FirstPersonPass {
    fn set_model_rows(&mut self, rows: &[frame_scene::Row]) {
        for (_, draw) in &mut self.draws {
            draw.set_model_rows(rows);
        }
    }

    fn set_aux_depth(&mut self, swaps: &[(frame_scene::AuxDepth, frame_scene::AuxDepth)]) {
        for (_, draw) in &mut self.draws {
            draw.set_aux_depth(swaps);
        }
    }

    fn name(&self) -> &'static str { "first_person" }

    fn pass(&self) -> Option<native_render::passes::Pass> { Some(native_render::passes::Pass::FirstPerson) }

    fn samples(&self) -> Vec<frame_types::TargetRef> {
        let screen = self.draws.iter().any(|(_, d)| d.weapon_screen)
            .then_some(frame_types::TargetRef::Slot(native_render::frame_graph::targets::WEAPON_SCREEN_SLOT));
        self.texaccum.map(|_| frame_types::TargetRef::Game(1)).into_iter().chain(screen).collect()
    }

    fn record(
        &mut self,
        target: &gfx::external::ExternalAttachments,
        view: &native_render::program::ViewInputs,
    ) -> native_render::stage::StageWork {
        match self.packets(target, view) {
            Ok(draws) => native_render::stage::StageWork::Draws(draws),
            Err(why) => unimplemented!("first person: {why}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_committed_pass_draws_every_planned_part_and_names_each_drop() {
        let out = settle(2, 5, true);
        assert_eq!(out.drawn, 5);
        assert_eq!(out.dropped, vec![(Dropped::Unsupported, 2)]);
        let out = settle(1, 4, false);
        assert_eq!(out.drawn, 0);
        assert_eq!(out.dropped, vec![(Dropped::Unsupported, 1), (Dropped::Reservation, 4)]);
        assert_eq!(out.dropped_total(), 5);
        assert_eq!(settle(0, 3, true), Outcome { drawn: 3, dropped: vec![] });
    }
}
