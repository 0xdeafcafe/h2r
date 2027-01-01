//! Object instances from the view's visibility gather, each part in the
//! layers its item names (docs/engine/native-render/objects/native-objects.md, "The layers a
//! part draws in"): layer 3 in the opaque pass, layers 1, 5, 8, 20, 7, 2
//! and 17 as object stages of the native layers (`native_layers_glue`), and
//! the sorted list's layers 15, 18, 19 and 21 queued for slot 9, where they
//! draw in one order with the structure's.
use super::*;
use frame_scene::{
    InstanceInput, ItemKey, LayerItem, LayerOwner, LayerPass, Lighting, ObjectPlanInputs, SceneBuilder, SectionFade,
    StreamBytes, StructureLitSection, StructureStream, StructureStreams,
};
use native_render::layer_sort::SortKey;
use native_render::object_program_gpu::ObjectLayerEntry;
use render_bridge::native_scene_lists::DisplayPart;
use render_bridge::object_ledger::{self, DrawNote, Instanced};
use std::sync::atomic::AtomicU8;

/// The layers besides 3 an object part draws in as items of an object
/// stage under one_frame, in the order their stages are pushed: 1 before
/// layer 3 (it fills the accumulation target layer 3 samples), then 5, 8,
/// 20 and 7 as the structure's (`scene_step`), 2 after the lights and 17
/// with the transparents (`level_objects::layers::layer_slot`), then
/// the sorted list's ([`SORTED_LAYERS`]).
pub(crate) const ITEM_LAYERS: [u8; 11] = [1, 5, 8, 20, 7, 2, 17, SORTED_LAYER, 18, 19, 21];

/// The layers the sorted list's handlers draw (`0x00040f60` the
/// transparents, `0x00041cc0` the camouflage's 18 and 19, `0x000423c0` the
/// hologram's 21): one list, in slot 9, ordered together.
pub(crate) const SORTED_LAYERS: [u8; 4] = [SORTED_LAYER, 18, 19, 21];

/// Layers an object part's word can hold that another stage draws from the
/// scene, or that no pass of the disc holds. docs/engine/native-render/objects/native-objects.md,
/// "The layers a part draws in", names each one's owner.
pub(crate) const ELSEWHERE_LAYERS: [u8; 12] = [0, 4, 6, 9, 10, 11, 12, 13, 14, 16, 22, 23];

/// How many frames more the screens show the texture camera's picture: target
/// `0x12` keeps it until the next.
static SCREENS: AtomicU8 = AtomicU8::new(0);
/// Outside a cinematic every frame ends with the camera off, and the script
/// turns it on again each tick. A frame with no tick before it has none, and
/// the screens must not blink.
const SCREENS_STAY: u8 = 3;

/// Whether the screens in `view` show the texture camera's picture, which
/// this frame has when `is_live`. They don't in the camera's own view, whose
/// picture is the one being made.
fn screens_are_on(left: &AtomicU8, view: u8, is_live: bool) -> bool {
    if view & crate::render_object::TEXTURE_CAMERA_BIT != 0 {
        return false;
    }
    let frames = if is_live { SCREENS_STAY } else { left.load(Ordering::Relaxed).saturating_sub(1) };
    left.store(frames, Ordering::Relaxed);
    frames > 0
}

/// Where one_frame draws layer `layer` of an object part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Placed {
    /// Layer 3: the opaque pass ([`ObjectsPass`]).
    Opaque,
    /// One of [`ITEM_LAYERS`]: an item of the view's object stage of
    /// that layer (the sorted layers' in slot 9).
    Item,
    /// One of [`ELSEWHERE_LAYERS`]: another stage draws the layer (the
    /// lights' 12 and 13, the shadows' 10, 11 and 14), the fog and water
    /// stages draw only the structure's (16 and 6), or no pass of the disc
    /// has it. The part takes no item here.
    Elsewhere,
}

/// Where layer `layer` of an object part draws; `None` for one beyond
/// the engine's layers, which stops the frame by name.
pub(crate) fn placed(layer: u8) -> Option<Placed> {
    match layer {
        3 => Some(Placed::Opaque),
        l if ITEM_LAYERS.contains(&l) => Some(Placed::Item),
        l if ELSEWHERE_LAYERS.contains(&l) => Some(Placed::Elsewhere),
        _ => None,
    }
}

/// Whether layer `layer` draws in the sorted list ([`SORTED_LAYERS`]).
pub(crate) fn is_sorted(layer: u8) -> bool {
    SORTED_LAYERS.contains(&layer)
}

/// The layers of an item's layer word (`0x0001bf50`'s level row `+2`),
/// lowest first.
pub(crate) fn layer_bits(layers: u32) -> impl Iterator<Item = u8> {
    (0..32u8).filter(move |&n| layers & (1 << n) != 0)
}

/// The level a part's layer `layer` items draw at: the item's, except
/// the sorted list's, whose handler `0x00040f60` draws the template's
/// level 0 passes of layer 15 (`[template+0x5c]+4`, its first row,
/// `0x00040fbe`..`0x00040fd6`).
pub(crate) fn item_level(layer: u8, level: u8) -> u8 {
    if layer == SORTED_LAYER { 0 } else { level }
}

/// One part's item of a layer besides 3.
struct Candidate<'a> {
    layer: u8,
    handle: u32,
    model: u32,
    key: ItemKey,
    level: u8,
    lighting: Option<Lighting>,
    flags: PartFlags,
    rows: &'a [frame_scene::Row],
    sorted: Option<SortKey>,
    /// Why the item's draw cannot be made ([`LayerItem::refusal`]).
    refusal: Option<frame_scene::LayerObjectRefusal>,
    /// Its PRT stream ([`LayerItem::prt`]).
    prt: Option<frame_scene::PrtStream>,
}

/// The sorted list's key of an object part's entry (`first_person_items::SortedKey`).
fn sort_key(handle: u32, model: u32, part: &DisplayPart) -> Option<SortKey> {
    let Some(key) = part.sorted else {
        log_render_gap(format!("object {handle:#x} model {model:#x} part {} with layer 15 has no sorted entry", part.part));
        return None;
    };
    Some(SortKey {
        class: key.class as i32,
        depth: key.depth,
        tie: 0,
        plane: None,
        position: key.centre,
    })
}

/// A dirty pose's gap, logged once per object (warn).
fn log_gap(handle: u32, what: &str, why: &render_bridge::native_scene_lists::FrameModelsError) {
    logging::warn_once!(
        target: "native_objects",
        key: handle,
        "object {handle:#x} not drawn {what}: {why}"
    );
}

/// The first-person owner whose third-person body the planar mirrors draw:
/// `owner` when it is in the view's gather and not the Forge camera's own
/// unit (`present`), and the Reflections row `row` draws mirrors
/// ([`native_render::options::mirrors_draw_own_body`]); `u32::MAX` is no owner.
pub(super) fn own_body_for_mirrors(owner: u32, present: bool, row: native_render::options::Reflections) -> Option<u32> {
    (owner != u32::MAX && present && native_render::options::mirrors_draw_own_body(row)).then_some(owner)
}

impl Glue {
    pub(super) fn draw_frame_objects(
        &self,
        mem: &dyn GuestMemory,
        handles: &[u32],
        lod: render_bridge::native_scene_lists::LodDetail,
        records: &frame_scene::ObjectRecords,
        builder: &mut SceneBuilder,
    ) {
        // The view's globals, as the sim published them after the view's
        // lighting step (`native_scene_lists::publish_records`).
        let globals = &records.view;
        let owner = globals.first_person_owner;
        // A kit body without an arms pose may have no first-person owner.
        // Never draw the camera's own unit over the editing view.
        let monitor = builder.view().and_then(|view| {
            if !crate::forge_view::editing(view.key.player) {
                return None;
            }
            sim_state::local_player(mem, crate::forge_view::USER).ok()??.unit(mem).ok()?.get()
        });
        let chair = monitor.and_then(|unit| {
            let rider = sim_state::object(mem, sim_state::ObjectId(unit)).ok()??;
            Some(rider.parent().ok()??.0)
        });
        let parked = crate::forge_view::parked();
        // `render.object`'s page of this view (`render_bridge::object_ledger`).
        let view = builder.view().map(|v| v.key.to_string()).unwrap_or_default();
        // Every object handed in leaves a note: `noted` tracks which have
        // one, and `settle` gives each of the rest the reason the stage
        // stopped short of it.
        let noted = std::cell::RefCell::new(HashSet::new());
        let note = |handle: u32, note: DrawNote| {
            noted.borrow_mut().insert(handle);
            object_ledger::note_draw(&view, handle, note)
        };
        let settle = |handles: &[u32], why: &'static str| {
            for &handle in handles {
                if !noted.borrow().contains(&handle) {
                    note(handle, DrawNote::Excluded(why));
                }
            }
        };
        let drawn: Vec<u32> = handles
            .iter()
            .copied()
            .filter(|&handle| {
                if handle == owner {
                    note(handle, DrawNote::Excluded("the first-person owner: its body draws as the first-person model"));
                } else if parked == Some(handle) {
                    note(handle, DrawNote::Excluded("parked by Forge's controls"));
                } else if monitor == Some(handle) || chair == Some(handle) {
                    note(handle, DrawNote::Excluded("the Forge camera's own unit"));
                } else {
                    return true;
                }
                false
            })
            .collect();
        // The view's own player, whose body the first person leaves out of
        // the view, drawn in the planar mirrors alone
        // (docs/engine/native-render/post/graphics-options.md, "The
        // player in the mirrors"): the owner is in the gather, is not the
        // Forge camera's unit, and the Reflections row draws mirrors.
        let reflected = own_body_for_mirrors(
            owner,
            handles.contains(&owner) && parked != Some(owner) && monitor != Some(owner) && chair != Some(owner),
            native_render::options::reflections(),
        );
        if drawn.is_empty() {
            return;
        }
        let Some((models, generation)) = self.load(mem) else {
            // Visible objects without their models: the map load has them
            // resident (`render_bridge::map_load`), so after it this stops
            // by name; before (a load it did not wait on) the frame is held.
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            // No load of this map: its name did not read, or a map change
            // raced the ask (`Glue::load`), and the next frame's ask starts it.
            let Some(state) = state.as_ref().filter(|s| s.generation == native_map_work::generation()) else {
                settle(&drawn, "the stage drew nothing: no object load for this map");
                render_bridge::map_load::not_resident("objects", "no object load for this map");
                return;
            };
            // MapState and its loader are the job token's only owners.
            // Publication becomes visible on the following frame.
            if state.published.is_none() && Arc::strong_count(&state.job) == 1 {
                settle(&drawn, "the stage drew nothing: the object loader finished without resident models");
                // A gap: the objects draw as nothing on this map.
                render_bridge::gap::once(format_args!(
                    "one_frame: object loader for {} finished without resident models",
                    state.name
                ));
                return;
            }
            settle(&drawn, "the stage drew nothing: the object models are still loading");
            state.check_held_back("object models");
            render_bridge::map_load::not_resident(
                "objects",
                format_args!("the object models for {}", state.name),
            );
            return;
        };
        self.refresh_edits(mem, &models, generation);
        let coverage = models.coverage.read().unwrap_or_else(|e| e.into_inner());
        // Sections remap their nodes from the mounted models, not the
        // guest's geometry cache, which one_frame never fills.
        let maps = |model: u32| {
            coverage
                .get(&TagId(model))
                .map(|cover| cover.node_maps.as_slice())
        };
        let mounted = render_bridge::native_scene_lists::DisplayGeometry::Mounted(&maps);
        // The records' parts, from the same mounted models: a model only
        // the native loader read (a weapon on the ground) has no parts in
        // the guest's cache.
        let section_parts = |model: u32| {
            coverage
                .get(&TagId(model))
                .map(|cover| cover.section_parts.as_slice())
        };
        let mut extracted = Vec::new();
        let mut seen = HashSet::new();
        for &handle in &drawn {
            let records =
                match render_bridge::native_scene_lists::frame_models(mem, records, globals, handle, lod, mounted, &section_parts) {
                    Ok(records) => records,
                    // No tick has built this pose yet (the first frames of a
                    // level, before a tick's end): a named gap, drawn when a
                    // tick has built it. docs/engine/native-render/objects/native-objects.md.
                    Err(why @ render_bridge::native_scene_lists::FrameModelsError::DirtyPose { .. }) => {
                        log_gap(handle, "until a tick builds its pose", &why);
                        note(handle, DrawNote::Refused { kind: "dirty_pose", why: why.to_string() });
                        continue;
                    }
                    // An overlay function the evaluator declines: a named gap,
                    // nothing drawn. Built-ins, export names and scripted
                    // overrides it answers are drawn.
                    Err(why @ render_bridge::native_scene_lists::FrameModelsError::FunctionOverlay { .. }) => {
                        log_gap(handle, "(object function overlay gap)", &why);
                        note(handle, DrawNote::Refused { kind: "function_overlay", why: why.to_string() });
                        continue;
                    }
                    // Any other refusal is a render gap: logged once, the
                    // object skipped (render gaps never panic).
                    Err(why @ render_bridge::native_scene_lists::FrameModelsError::Refused(_)) => {
                        log_gap(handle, "(model or pose extraction gap)", &why);
                        note(handle, DrawNote::Refused { kind: "refused", why: why.to_string() });
                        continue;
                    }
                };
            if records.is_empty() {
                let why = render_bridge::native_scene_lists::why_no_records(mem, globals, handle, lod);
                note(handle, DrawNote::NoRecords(why.sentence()));
            }
            extracted.extend(
                records
                    .into_iter()
                    .filter(|(object, model, _)| seen.insert((object.handle, *model))),
            );
        }
        // Clear the owner in a copy of the view globals so the mirror
        // walks the unit's own render model with the same object records.
        // Its opaque parts alone join the scene. The
        // plan keeps their draws out of the view (`plan::split_by`).
        // The walk also takes the unit's attachments, a held weapon's world
        // model among them: they are the body's, so `own_handles` names each
        // object it made records for, and they draw in the mirrors alone as
        // the body does (a first-person owner's weapons draw as first-person
        // models in its own view).
        let mut own_handles: HashSet<u32> = HashSet::new();
        if let Some(body) = reflected {
            let third = frame_scene::ViewRecord { first_person_owner: u32::MAX, ..*globals };
            match render_bridge::native_scene_lists::frame_models(mem, records, &third, body, lod, mounted, &section_parts) {
                Ok(own) => {
                    own_handles.extend(own.iter().map(|(object, _, _)| object.handle));
                    extracted.retain(|(object, _, _)| !own_handles.contains(&object.handle));
                    extracted.extend(own.into_iter().filter(|(object, model, _)| seen.insert((object.handle, *model))));
                }
                Err(why) => log_gap(body, "(own body for the mirrors)", &why),
            }
        }
        // The last record for each object and section supplies both the
        // stipple byte and the structure stream placement.
        let sections_by_owner: HashMap<_, _> = extracted
            .iter()
            .flat_map(|(object, _, sections)| {
                sections.iter().map(move |s| ((object.handle, s.section), SectionState {
                    fade: s.fade,
                    placement: s.placement,
                }))
            })
            .collect();
        let read = crate::native_world_glue::ReadMemory(mem);
        // An object whose records all belong to its attachments still says so.
        for &handle in &drawn {
            if !noted.borrow().contains(&handle) && !extracted.iter().any(|(object, _, _)| object.handle == handle) {
                note(handle, DrawNote::NoRecords("the model walk made records for other objects (its attachments) and none for this one".to_owned()));
            }
        }
        // The ambient these objects are lit by, for the live instances
        // (`game::instance_draw::lighting`).
        native_render::instance_models::note_ambient(
            extracted.iter().find_map(|(object, _, _)| object.lighting.as_ref().and_then(native_render::instance_models::ambient_of)),
        );
        // Where this stage's instances start: layer 3's plan draws these.
        let (_, first_instance) = builder.open_at().expect("one_frame: objects outside a view");
        let mut slot = 0;
        let mut candidates = Vec::new();
        // The objects holding a PRT entry, in walk order: the view's table
        // holds 24 (`engine::render::prt::MAX_ENTRIES`), and a later
        // object's layer-5 PRT draws find none.
        let mut prt_objects: Vec<u32> = Vec::new();
        // The Halo 1 parts the walk handed over, for the family's stages.
        let mut h1 = H1Draws::new(globals.time, builder.view().map(|v| v.camera.position));
        let h1_parts = Arc::clone(&models.h1);
        let h1_resident = h1_parts.lock().unwrap_or_else(|e| e.into_inner());
        // The Halo 3 parts likewise (`h3_render::objects`).
        let mut h3 = H3Draws::default();
        let h3_parts = Arc::clone(&models.h3);
        let h3_resident = h3_parts.lock().unwrap_or_else(|e| e.into_inner());
        for (object, model, sections) in &extracted {
            let (handle, model) = (object.handle, *model);
            // The owner's body and what it holds are drawn in the mirrors alone, and only their opaque parts.
            let body_only = own_handles.contains(&handle);
            let Some(cover) = coverage.get(&TagId(model)) else {
                log_render_gap(format!("object {handle:#x} mounted model {model:#x} has no coverage"));
                note(handle, DrawNote::NotResident { model });
                continue;
            };
            let instance = match builder
                .push_instance(InstanceInput {
                    key: InstanceKey(handle),
                    model,
                    definition: object.definition,
                    nodes: &object.nodes,
                    sphere: object.sphere,
                    lighting: object.lighting,
                    defaults: object.defaults,
                })
            {
                Ok(instance) => instance,
                Err(why) => {
                    log_render_gap(format!("object {handle:#x} model {model:#x} instance: {why:?}"));
                    note(handle, DrawNote::InstanceRefused { model, why: format!("{why:?}") });
                    continue;
                }
            };
            let mut made = Instanced { model, sections: sections.len() as u32, ..Instanced::default() };
            for section in sections {
                for why in &section.skipped {
                    made.skip(|| format!("section {}: {why}", section.section));
                }
                for part in &section.parts {
                    made.parts += 1;
                    let key = ItemKey {
                        record: 0,
                        shader: part.shader,
                        section: section.section,
                        part: part.part,
                        implementation: section.implementation,
                    };
                    let Some(&triangle_list) = cover.triangle_lists.get(&(section.section, part.part)) else {
                        log_render_gap(format!("model {model:#x} section {} part {} is not a drawn part", section.section, part.part));
                        made.skip(|| format!("section {} part {} is not a drawn part", section.section, part.part));
                        continue;
                    };
                    let flags = if triangle_list {
                        PartFlags::NONE
                    } else {
                        PartFlags::STRIP
                    };
                    for layer in layer_bits(part.layers) {
                        if body_only && !matches!(placed(layer), Some(Placed::Opaque)) {
                            continue;
                        }
                        match placed(layer) {
                            Some(Placed::Opaque) => {
                                if !cover.ranges.contains_key(&(section.section, part.part)) {
                                    log_render_gap(format!(
                                        "model {model:#x} opaque section {} part {} shader {:#x}: no layer-3 program",
                                        section.section, part.part, part.shader
                                    ));
                                    made.skip(|| format!("section {} part {} shader {:#x} has no layer-3 program", section.section, part.part, part.shader));
                                    continue;
                                }
                                made.opaque += 1;
                                // Layer 3 draws the item's own shader level
                                // (`0x0001bf50`; only the sorted layer 15 is
                                // always level 0, [`item_level`]).
                                builder
                                    .push_part_at_level(
                                        instance,
                                        slot,
                                        key,
                                        3,
                                        flags,
                                        None,
                                        None,
                                        item_level(3, part.level),
                                        &section.rows,
                                    )
                                    .expect("one_frame: object part order");
                                slot += 1;
                            }
                            Some(Placed::Item) => {
                                let sorted = if is_sorted(layer) {
                                    match sort_key(handle, model, part) {
                                        Some(key) => Some(key),
                                        None => {
                                            made.skip(|| format!("section {} part {} layer {layer} has no sorted entry", section.section, part.part));
                                            continue;
                                        }
                                    }
                                } else {
                                    None
                                };
                                let (refusal, prt) = match layer5(&read, layer, model, part.shader, section, cover, &mut prt_objects, handle) {
                                    Layer5::Draw(prt) => (None, prt),
                                    Layer5::Refused(why) => (Some(why), None),
                                    Layer5::NoEntry => {
                                        made.skip(|| format!("section {} part {} layer {layer} has no PRT entry (retail draws nothing)", section.section, part.part));
                                        continue;
                                    }
                                };
                                made.items += 1;
                                candidates.push(Candidate {
                                layer,
                                handle,
                                model,
                                key,
                                level: item_level(layer, part.level),
                                lighting: object.lighting,
                                flags,
                                rows: &section.rows,
                                sorted,
                                refusal,
                                prt,
                            })
                            }
                            Some(Placed::Elsewhere) => made.elsewhere += 1,
                            None => {
                                log_render_gap(format!(
                                    "model {model:#x} section {} part {} shader {:#x} layers {:#x}: object layer {layer} has no one_frame stage",
                                    section.section, part.part, part.shader, part.layers
                                ));
                                made.skip(|| format!("section {} part {} layer {layer} has no one_frame stage", section.section, part.part));
                            }
                        }
                    }
                }
                // The object's change colours, as its Halo 2 shaders read
                // them (vector inputs 42 to 45), for the Halo 3 parts.
                // Without the inputs' defaults a slot past the count is white.
                let defaults = object.defaults.unwrap_or(frame_scene::Defaults { vector: [0; 3], colour: [1.0f32.to_bits(); 3] });
                let colours = scene_extract::layout::object_lighting::change_colours(object.lighting.as_ref(), &defaults);
                // A weapon's function values, for a material whose map
                // frame follows them (the assault rifle's counter).
                let functions = if section.native.is_empty() { Default::default() } else { records.get(object.handle).map(|r| r.functions).unwrap_or_default() };
                for part in section.native.iter().filter(|_| !body_only) {
                    if !h3.add(h3_resident.as_ref(), model, object.handle, object.sphere, object.lighting.as_ref(), (colours, functions), section, part, &mut made) {
                        h1.add(h1_resident.as_ref(), model, section, part, &mut made);
                    }
                }
            }
            note(handle, DrawNote::Instanced(made));
        }
        drop(coverage);
        drop(h1_resident);
        drop(h3_resident);

        // Each layer's items, one per pass of the part's layer at its
        // level (`LayerItem::pass`), with the candidate each came from.
        let inputs = render_bridge::native_layers::layer_inputs(mem);
        let mut passes = Vec::new();
        {
            let lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
            let Some(lit) = lit.as_ref() else {
                render_bridge::gap::once("one_frame: mounted object geometry unavailable");
                return;
            };
            for layer in ITEM_LAYERS {
                let of_layer: Vec<usize> = (0..candidates.len())
                    .filter(|&i| candidates[i].layer == layer)
                    .collect();
                if of_layer.is_empty() {
                    continue;
                }
                let index = builder
                    .push_layer(LayerPass {
                        layer,
                        stencil_off: true,
                        texaccum: true,
                        items: 0..0,
                        remainder: 0,
                        inputs,
                    })
                    .expect("one_frame: object layer pass");
                let mut owners = Vec::new();
                for (slot, &i) in of_layer.iter().enumerate() {
                    let c = &candidates[i];
                    // A part the model holds no passes of still takes one
                    // item, so the plan names why.
                    let count = lit
                        .layer_pass_count(
                            c.model,
                            layer,
                            c.level,
                            c.key.section,
                            c.key.part,
                            c.key.shader,
                        )
                        .unwrap_or(1);
                    for pass in 0..count {
                        builder
                            .push_layer_item(
                                LayerItem {
                                    slot: slot as u32,
                                    owner: LayerOwner::Object(InstanceKey(c.handle)),
                                    key: c.key,
                                    level: c.level,
                                    pass: u8::try_from(pass)
                                        .expect("one_frame: object layer pass index"),
                                    model: c.model,
                                    rows: 0..0,
                                    lighting: c.lighting,
                                    flags: c.flags,
                                    subparts: None,
                                    refusal: c.refusal,
                                    prt: c.prt.clone(),
                                },
                                c.rows,
                            )
                            .expect("one_frame: object layer item");
                        owners.push(i);
                    }
                }
                passes.push((layer, index, owners));
            }
        }

        let scene = builder.scene().expect("one_frame: objects outside a scene");
        let view = builder.view().expect("one_frame: objects outside a view");
        let (_, end_instance) = builder.open_at().expect("one_frame: objects outside a view");
        // Layers 1 and 17 bind the material bank's c[18] row, and every
        // layer for a pass that reads it unset; the plan carries it from
        // draw to draw through layer 1, layer 3's parts and the later
        // layers, in retail's order (`plan::layer_order`).
        let layer_entry = ObjectLayerEntry {
            states: opaque_states(),
            c18: entry_states(mem).0.c18,
        };
        // What the render thread's planning of the layers reads, taken here
        // by value (docs/engine/frame-scene/frame-scene.md, "6.1 Object
        // planning on the render thread"); the planner is `plan.rs`. Layer
        // 1's stipple rows are layer 3's (`fade_rows`).
        let mut plan = ObjectPlanInputs {
            view: 0,
            instances: first_instance..end_instance,
            time: globals.time,
            // While the cinematic's reflection tint is set, a reflective
            // model draws from the variant built for it.
            tint: crate::cinematic_pass::reflection_tint(mem),
            // Hardware `c[20]` through the parts: the bank's register 2,
            // then what each drawn pass that declares it leaves.
            row20: layer_entry.c18.row20(),
            fades: fade_rows(&sections_by_owner, |byte| {
                engine::render_loop::opaque_material::faded_rows(mem, byte, &[u32::MAX; 32], 0x1f80)
            }),
            ..ObjectPlanInputs::default()
        };
        {
            let lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
            let Some(lit) = lit.as_ref() else {
                render_bridge::gap::once("one_frame: mounted object geometry unavailable");
                return;
            };
            let first = first_instance as usize..end_instance as usize;
            take_structure_lit(&mut plan, &read, &models, lit, scene, &scene.instances[first], &sections_by_owner);
        }
        // Structure lighting and layer 5's PRT share one format table.
        if !plan.structure_lit.is_empty() || candidates.iter().any(|c| c.prt.is_some()) {
            plan.stream_formats = StreamFormats::read(&read).map(|f| f.bytes());
        }
        let view_index = view.key.view;
        let token = crate::native_world_glue::view_token(scene.id.frame, u32::from(view_index));
        let layer_models: Arc<dyn crate::native_layers_glue::LayerModels> =
            Arc::<Models>::clone(&models);
        // The sorted layers' (15, 18, 19, 21) entries, one per candidate,
        // keyed here; the plan makes their draws.
        let (sorted_of, entries) = sorted_entries(&passes, candidates.len(), |i| {
            (candidates[i].sorted.expect("one_frame: a sorted candidate's key"), candidates[i].model)
        });
        let sorted = (!entries.is_empty()).then(|| Arc::new(crate::native_layers_glue::SortedCell::default()));
        // The Halo 1 transparents join Halo 2's entries in the one list.
        if !entries.is_empty() || !h1.sorted.is_empty() {
            crate::native_layers_glue::queue_transparents(
                crate::native_layers_glue::ObjectTransparents {
                    token,
                    models: Some(Arc::clone(&layer_models)),
                    texaccum: None,
                    entries,
                    planned: sorted.clone(),
                    h1: std::mem::take(&mut h1.sorted),
                    h1_objects: Some(Arc::clone(&h1_parts)),
                    // The structure's own, added by its layer 15.
                    h3: Vec::new(),
                    h3_ready: None,
                },
            );
        }
        // The Halo 1 opaque parts draw after layer 3's, depth-tested
        // against them on the same W-buffer.
        let mut h1_opaque = Vec::new();
        if !h1.opaque.is_empty() {
            h1_opaque.push(native_render::stage::FrameOp::Stage {
                slot: frame_types::SlotAt { slot: frame_types::Slot::Opaque, view: view_index },
                stage: Box::new(h1_render::objects::ObjectStage {
                    objects: Arc::clone(&h1_parts),
                    draws: std::mem::take(&mut h1.opaque),
                    pass: native_render::passes::Pass::Objects,
                }),
            });
        }
        // The Halo 3 opaque parts likewise.
        if !h3.opaque.is_empty() {
            let is_filmed = screens_are_on(&SCREENS, view_index, render_bridge::one_frame::texture_camera_live());
            h1_opaque.push(native_render::stage::FrameOp::Stage {
                slot: frame_types::SlotAt { slot: frame_types::Slot::Opaque, view: view_index },
                stage: Box::new(h3_render::objects::ObjectStage::new(
                    Arc::clone(&h3_parts), std::mem::take(&mut h3.opaque), native_render::passes::Pass::Objects, None,
                ).filmed(is_filmed)),
            });
        }
        // Every layer is planned where the render thread takes the scene
        // (`native_render::Frame::plan`), from the scene's instances, parts,
        // layer passes and items and the inputs above.
        let plan = builder.push_object_plan(plan).expect("one_frame: objects outside a view");
        native_render::stage::frame_builder().push(native_render::stage::FrameOp::Plan(Box::new(super::plan::ObjectsPlan {
            models: Arc::clone(&models),
            formation: super::formation::snapshot(),
            plan,
            view: view_index,
            token,
            own_body: own_handles.iter().copied().collect(),
            layers: super::plan::LayerPlans { passes, entry: layer_entry, sorted_of, sorted },
            h1: h1_opaque,
        })));
    }
}

/// From this radius on an actor of a film is a room the others stand in. Its
/// lamps reach in through its own stored shade, which is not drawn, and would
/// light all of it: it keeps the level's light.
const FILM_SET: f32 = 2.5;

/// A view's Halo 3 object draws (docs/games/h3/materials.md, "Object
/// materials"): each part the item walk handed over whose part is
/// resident in the family's pass, lit by its object's probe and tinted by
/// its object's change colours. The family's stage draws a blended
/// material after its opaque ones, unsorted.
#[derive(Default)]
struct H3Draws {
    opaque: Vec<h3_render::objects::Draw>,
    /// The probe of the object last added, by its handle and sphere.
    probe: Option<((u32, ([f32; 3], f32)), h3_render::probe::Probe)>,
}

impl H3Draws {
    /// Part `native` of `section` of `model`, the object `object` whose bounding
    /// sphere is `sphere` with change colours `colours` and, a weapon,
    /// `functions` values: drawn when it is a resident Halo 3 part
    /// (true), else left to the Halo 1 family (false).
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        resident: Option<&h3_render::objects::H3Objects>,
        model: u32,
        object: u32,
        sphere: ([f32; 3], f32),
        lighting: Option<&Lighting>,
        (colours, functions): (h3_render::reference::ChangeColours, frame_scene::FunctionValues),
        section: &render_bridge::native_scene_lists::DisplaySection,
        native: &engine::render::light_gather::first_person_items::Native,
        made: &mut Instanced,
    ) -> bool {
        let Ok(part) = u8::try_from(native.part) else { return false };
        let key = (model, section.section, part);
        if resident.is_some_and(|r| r.unsupported(key)) {
            // A Halo 3 part its family cannot draw on an object (the load
            // named it): not Halo 1's either.
            made.parts += 1;
            made.skip(|| format!("section {} part {part}: halo 3 part its family does not draw on an object", section.section));
            return true;
        }
        if resident.and_then(|r| r.look(key)).is_none() {
            return false;
        }
        made.parts += 1;
        made.opaque += 1;
        let probe = match self.probe {
            Some((of, probe)) if of == (object, sphere) => probe,
            _ => {
                let probe = h3_render::objects::level().map_or_else(
                    || h3_render::object_light::record_probe(lighting),
                    |level| level.probes().at_sphere(sphere.0, sphere.1),
                );
                let probe = match native_render::film_lights::of(object).filter(|_| sphere.1 < FILM_SET) {
                    Some(lit) => h3_render::probe::lit_by_a_film(&probe, &lit),
                    None => probe,
                };
                self.probe = Some(((object, sphere), probe));
                probe
            }
        };
        self.opaque.push(h3_render::objects::Draw { key, palette: section.rows.clone(), probe, change_colours: colours, functions, scene_rows: None, sphere: Some(sphere) });
        true
    }
}

/// A view's Halo 1 object draws (docs/engine/native-render/h1-shaders.md,
/// "Objects in the frame"): each part the item walk handed over
/// (`first_person_items::Native`, never read as a `shad`) whose part is
/// resident in the family's pass, opaque or keyed for the sorted list.
struct H1Draws {
    /// The eye and the render clock (seconds); `None` when either does not
    /// read, and the parts draw nothing.
    at: Option<([f32; 3], f32)>,
    opaque: Vec<h1_render::objects::Draw>,
    sorted: Vec<crate::native_layers_glue::SortedH1>,
}

impl H1Draws {
    fn new(time: Option<f64>, eye: Option<[f32; 3]>) -> Self {
        Self { at: eye.zip(time.map(|t| t as f32)), opaque: Vec::new(), sorted: Vec::new() }
    }

    /// Part `native` of `section` of `model`: drawn by its look, or named
    /// in the object's note and the gap log.
    fn add(
        &mut self,
        resident: Option<&h1_render::objects::H1Objects>,
        model: u32,
        section: &render_bridge::native_scene_lists::DisplaySection,
        native: &engine::render::light_gather::first_person_items::Native,
        made: &mut Instanced,
    ) {
        use h1_render::{look::Family, objects::Draw};
        made.parts += 1;
        let s = section.section;
        let Ok(part) = u8::try_from(native.part) else {
            made.skip(|| format!("section {s} halo 1 part {}: past an item key's parts", native.part));
            return;
        };
        let key = (model, s, part);
        let Some(look) = resident.and_then(|r| r.look(key)) else {
            log_render_gap(format!("model {model:#x} section {s} part {part}: halo 1 shader {:#x} has no resident part", native.shader));
            made.skip(|| format!("section {s} part {part}: halo 1 part not resident"));
            return;
        };
        let Some((eye, time)) = self.at else {
            log_render_gap("halo 1 object parts: the view's eye or the render clock does not read".to_owned());
            made.skip(|| format!("section {s} part {part}: no eye or render clock for its halo 1 draw"));
            return;
        };
        if look.family == Family::Plasma {
            logging::warn_once!(
                target: "native_objects",
                "halo 1 spla on an object draws with no object: its functions A to D and change colours are not read yet (intensity 1, no offset, white)"
            );
        }
        let draw = Draw { key, palette: section.rows.clone(), object: None, time, eye };
        match look.transparent_entry() {
            None => {
                made.opaque += 1;
                self.opaque.push(draw);
            }
            Some(entry) => {
                made.items += 1;
                // Halo 2's class for an object transparent and the depth its
                // record's entry would take, so the two sort as one list.
                let item = h1_render::object::sort_item(entry, native.depth, 0);
                self.sorted.push(crate::native_layers_glue::SortedH1 {
                    key: SortKey { class: item.class, depth: item.depth, tie: 0, plane: None, position: native.centre },
                    draw,
                });
            }
        }
    }
}

struct SectionState {
    fade: u8,
    placement: u16,
}

/// Layers 1 and 3 share the stipple table. Evaluate each distinct fade
/// byte once per view, including its 32 row reads. Solid records need
/// no lookup. The render plan takes only masks with visible work.
fn fade_rows(
    records: &HashMap<(u32, u16), SectionState>,
    mut pattern: impl FnMut(u8) -> Option<[u32; 32]>,
) -> Vec<SectionFade> {
    let mut masks = HashMap::new();
    let mut out = Vec::new();
    for (&(instance, section), state) in records {
        if state.fade == u8::MAX {
            continue;
        }
        let rows = masks.entry(state.fade).or_insert_with(|| {
            let Some(rows) = pattern(state.fade) else {
                render_bridge::gap::once("one_frame: a fade's stipple pattern does not compute");
                return None;
            };
            (rows != [u32::MAX; 32]).then_some(rows)
        });
        if let Some(rows) = *rows {
            out.push(SectionFade { instance, section, rows });
        }
    }
    out.sort_by_key(|f| (f.instance, f.section));
    out
}

/// What a layer-5 item of render model `model` with shader `shader` adds
/// to its draw (docs/engine/native-render/objects/native-objects-prt.md):
/// a draw that adds the PRT stream (`scene_extract::layout::prt::adds_stream`)
/// takes the object's PRT entry, which the setup builds
/// (`engine::render::prt::build`, read back in [`DisplaySection::prt`]),
/// and the section's vertices of the model's mounted PRT stream
/// ([`ModelCoverage::prt`]), at a byte offset into it
/// ([`frame_scene::PrtStream::data`]). An object without an entry, or past
/// the view's 24 (`objects`, in walk order), draws nothing, as retail's
/// stream setup finds no stream. Other layers and draws that add no
/// stream take nothing.
///
/// [`DisplaySection::prt`]: render_bridge::native_scene_lists::DisplaySection::prt
#[allow(clippy::too_many_arguments)]
fn layer5(
    read: &dyn scene_extract::GuestRead, layer: u8, model: u32, shader: u32, section: &render_bridge::native_scene_lists::DisplaySection,
    cover: &ModelCoverage, objects: &mut Vec<u32>, handle: u32,
) -> Layer5 {
    use frame_scene::LayerObjectRefusal::Layer5Stream;
    use scene_extract::layout::prt::EntryRead;
    if layer != native_render::object_program_gpu::PRT_LAYER {
        return Layer5::Draw(None);
    }
    match scene_extract::layout::prt::adds_stream(read, model, shader) {
        Ok(true) => {}
        Ok(false) => return Layer5::Draw(None),
        Err(why) => return Layer5::Refused(why),
    }
    let entry = match &section.prt {
        Ok(EntryRead::Entry(entry)) => entry,
        Ok(EntryRead::NoEntry) => return Layer5::NoEntry,
        Ok(EntryRead::NoBlock) => return Layer5::Refused(Layer5Stream),
        Err(why) => return Layer5::Refused(*why),
    };
    if !objects.contains(&handle) {
        if objects.len() >= engine::render::prt::MAX_ENTRIES as usize {
            return Layer5::NoEntry;
        }
        objects.push(handle);
    }
    let stream = match &cover.prt {
        Some(Ok(stream)) => stream,
        Some(Err(why)) => {
            log_render_gap(format!("model {model:#x} PRT stream: {why}"));
            return Layer5::Refused(Layer5Stream);
        }
        None => {
            log_render_gap(format!("model {model:#x} has a PRT block and no mounted PRT stream"));
            return Layer5::Refused(Layer5Stream);
        }
    };
    Layer5::Draw(Some(frame_scene::PrtStream {
        kind: stream.kind,
        stride: stream.stride,
        data: entry.offset(stream.kind),
        constants: entry.constants.clone(),
    }))
}

/// What [`layer5`] makes of an item.
enum Layer5 {
    /// The item draws, with its PRT stream when its draw adds one.
    Draw(Option<frame_scene::PrtStream>),
    /// It cannot draw here: the plan names why.
    Refused(frame_scene::LayerObjectRefusal),
    /// Its object has no PRT entry: the draw draws nothing.
    NoEntry,
}

/// The structure streams layer 3's structure-lit parts gather
/// (`super::structure_lit_streams`), taken by value for the render
/// thread's plan: each placed section's streams,
/// and each stream's bytes for the vertices of the buffer the part's draw
/// takes ([`LitObjects::structure_lit_vertices`]).
fn take_structure_lit(
    plan: &mut ObjectPlanInputs, read: &crate::native_world_glue::ReadMemory<'_>, models: &Models, lit: &LitObjects,
    scene: &frame_scene::FrameScene, instances: &[frame_scene::Instance], records: &HashMap<(u32, u16), SectionState>,
) {
    use scene_extract::layout::structure_lit::{adds_streams, streams};
    let stream = |s: scene_extract::layout::structure_lit::Stream| StructureStream { kind: s.kind, stride: s.stride, data: s.data };
    for instance in instances {
        let model = Some(models.drawn_model(instance.model, plan.tint))
            .filter(|&m| lit.has(m))
            .unwrap_or(instance.model);
        for part in scene.parts_of(instance) {
            let (handle, section) = (instance.key.0, part.key.section);
            let Some(&SectionState { placement, .. }) = records.get(&(handle, section)) else { continue };
            if !adds_streams(part.key.implementation, placement) {
                continue;
            }
            let at = match plan.structure_lit.iter().position(|s| s.instance == handle && s.section == section) {
                Some(at) => at,
                None => {
                    let streams = streams(read, placement, section)
                        .map(|s| StructureStreams { colour: s.colour.map(stream), lighting: s.lighting.map(stream) });
                    plan.structure_lit.push(StructureLitSection { instance: handle, section, placement, streams });
                    plan.structure_lit.len() - 1
                }
            };
            let Some(streams) = plan.structure_lit[at].streams.as_ref().ok().copied() else { continue };
            let Some(count) = lit.structure_lit_vertices(model, &part.key, part.level) else { continue };
            for s in [streams.colour, streams.lighting].into_iter().flatten() {
                let len = count.checked_mul(usize::from(s.stride)).filter(|&n| n <= native_render::object_program_gpu::MAX_PRT_BYTES);
                let Some(len) = len else { continue };
                if plan.bytes(s.data, len).is_some() {
                    continue;
                }
                if let Ok(bytes) = read.0.bytes(s.data, len) {
                    plan.stream_bytes.push(StreamBytes { data: s.data, bytes });
                }
            }
        }
    }
}

/// The sorted list's object entries before their draws are planned: one
/// per candidate of a sorted layer's pass in `passes` (each `(layer, pass
/// index, the candidate of each item)`), in the passes' then the items'
/// order, keyed and modelled by `key`; and, for each of the `candidates`,
/// its entry's index. Every candidate takes its entry, whether or not its
/// passes plan a draw: the game's list holds an entry for each layer-15
/// item, and one whose draw returns early still takes its place in the
/// order.
pub(crate) fn sorted_entries(
    passes: &[(u8, u32, Vec<usize>)],
    candidates: usize,
    key: impl Fn(usize) -> (SortKey, u32),
) -> (Vec<Option<usize>>, Vec<crate::native_layers_glue::SortedObject>) {
    let mut of = vec![None; candidates];
    let mut entries = Vec::new();
    for (layer, _, owners) in passes {
        if !is_sorted(*layer) {
            continue;
        }
        for &owner in owners {
            let Some(slot) = of.get_mut(owner) else { continue };
            if slot.is_none() {
                let (key, model) = key(owner);
                *slot = Some(entries.len());
                entries.push(crate::native_layers_glue::SortedObject { key, model, draws: Vec::new() });
            }
        }
    }
    (of, entries)
}

/// The sorted draws the plan made (each with its model, and the candidate
/// `from` names for it) by entry, as `of` gives each candidate's
/// ([`sorted_entries`]): `entries` lists, each in plan order.
pub(crate) fn sorted_draws(
    planned: Vec<(u32, PlannedDraw)>, from: &[usize], of: &[Option<usize>], entries: usize,
) -> Vec<Vec<PlannedDraw>> {
    let mut out: Vec<Vec<PlannedDraw>> = (0..entries).map(|_| Vec::new()).collect();
    for ((_, draw), &owner) in planned.into_iter().zip(from) {
        if let Some(list) = of.get(owner).copied().flatten().and_then(|e| out.get_mut(e)) {
            list.push(draw);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screens_go_on_over_a_frame_without_a_tick_and_never_in_the_camera_s_view() {
        let left = AtomicU8::new(0);
        assert!(!screens_are_on(&left, 0, false), "no camera has been on");
        assert!(screens_are_on(&left, 0, true));
        assert!(!screens_are_on(&left, crate::render_object::TEXTURE_CAMERA_BIT, true));
        assert_eq!([(); 3].map(|()| screens_are_on(&left, 0, false)), [true, true, false]);
    }

    /// A part with layer 15 and no sorted entry is a gap, not a panic.
    #[test]
    fn a_layer_15_part_without_a_sorted_entry_is_a_gap() {
        let part = DisplayPart { part: 4, shader: 0, level: 0, layers: 1 << 15, sorted: None };
        assert!(sort_key(0x1234, 0xe57b_0406, &part).is_none());
    }

    /// Every engine layer 0..=21 (and the unused 22 and 23) has a place,
    /// so no layer word stops the frame; only a bit past the engine's
    /// layers does.
    #[test]
    fn every_engine_layer_has_a_place() {
        for layer in 0..=23u8 {
            assert!(placed(layer).is_some(), "layer {layer} has no owner");
        }
        assert_eq!(placed(24), None);
        assert_eq!(placed(31), None);
    }

    /// A faded record's draws mask with its byte's table pattern in the
    /// layers the stipple is on for (1 and 3), and in no other.
    #[test]
    fn a_faded_record_masks_in_layers_1_and_3_only() {
        let mut m = guest_layout::testing::FakeGuest::new();
        m.put_f32(0x0045_dbb4, 0.125).put_f32(0x0045_dbdc, 0.02)
            .put_f32(0x0044_541c, 2.0).put_f32(0x004b_8494, 1.0)
            .put_f32(engine::light_constants::constant::ONE, 1.0);
        for row in 0..32u32 {
            m.put_u32(0x0048_7288 + 0x80 + 4 * row, 0x0101_0000 | row);
        }
        let state = |fade| SectionState { fade, placement: 0 };
        let records = HashMap::from([((7, 2), state(4)), ((7, 3), state(u8::MAX)), ((5, 1), state(4))]);
        let mut reads = Vec::new();
        let fades = fade_rows(&records, |byte| {
            reads.push(byte);
            engine::render_loop::opaque_material::faded_rows(&m, byte, &[u32::MAX; 32], 0x1f80)
        });
        assert_eq!(reads, [4]);
        assert_eq!(fades.len(), 2);
        assert_eq!(fades[0].instance, 5);
        // Advancing the source before planning cannot change the mask.
        m.put_u32(0x0048_7288 + 0x80, 0);
        let inputs = ObjectPlanInputs { fades, ..Default::default() };
        let owner = InstanceKey(7);
        for layer in [1, 3] {
            let rows = level_objects::plan::stipple(&inputs, owner, 2, layer).expect("masks");
            assert_eq!((rows[0], rows[31]), (0x0101_0000, 0x0101_001f));
            assert_eq!(inputs.fade(5, 1), Some(rows));
        }
        for layer in [5, 7, 8, 15, 17, 20] {
            assert_eq!(level_objects::plan::stipple(&inputs, owner, 2, layer), None, "layer {layer}");
        }
        assert_eq!(inputs.fade(7, 3), None, "a solid record");
        assert_eq!(inputs.fade(7, 9), None, "a section without a record");
    }

    /// A fade with no visible work, or one whose pattern does not compute,
    /// adds no mask and is still looked up once for the records sharing it.
    #[test]
    fn a_fade_without_a_mask_is_looked_up_once() {
        let state = |fade| SectionState { fade, placement: 0 };
        let records = HashMap::from([((1, 0), state(4)), ((1, 1), state(4)), ((2, 0), state(9)), ((2, 1), state(9))]);
        let mut reads = Vec::new();
        let fades = fade_rows(&records, |byte| {
            reads.push(byte);
            (byte == 4).then_some([u32::MAX; 32])
        });
        reads.sort_unstable();
        assert_eq!(reads, [4, 9]);
        assert!(fades.is_empty());
    }

    /// Coagulation's 0x13c08 part (layers 3, 10, 11, 12, 13 and 16) draws
    /// in the opaque pass and leaves the rest to the shadow, light and fog
    /// stages; the item layers and the elsewhere layers are named.
    #[test]
    fn each_layer_of_a_part_has_its_owner() {
        let got: Vec<_> = layer_bits(0x13c08).map(|l| (l, placed(l))).collect();
        assert_eq!(
            got,
            [
                (3, Some(Placed::Opaque)),
                (10, Some(Placed::Elsewhere)),
                (11, Some(Placed::Elsewhere)),
                (12, Some(Placed::Elsewhere)),
                (13, Some(Placed::Elsewhere)),
                (16, Some(Placed::Elsewhere)),
            ]
        );
        for layer in [1, 2, 5, 7, 8, 15, 17, 18, 19, 20, 21] {
            assert_eq!(placed(layer), Some(Placed::Item), "layer {layer}");
        }
        for layer in [0, 4, 6, 9, 14, 22, 23] {
            assert_eq!(placed(layer), Some(Placed::Elsewhere), "layer {layer}");
        }
    }

    /// The sets partition the layers: no layer is both an item and drawn
    /// elsewhere, and the sorted layers are items.
    #[test]
    fn the_layer_sets_do_not_overlap() {
        for layer in ELSEWHERE_LAYERS {
            assert!(!ITEM_LAYERS.contains(&layer) && layer != 3, "layer {layer}");
        }
        assert!(SORTED_LAYERS.iter().all(|l| ITEM_LAYERS.contains(l)));
        assert!(is_sorted(15) && is_sorted(21) && !is_sorted(7));
    }

    /// A host with no game draws the layers between layer 3 and the lights
    /// in the game's order.
    #[test]
    fn a_host_draws_the_games_layers_over_layer_3() {
        use level_objects::host::{ONE, OVER, OVERLAY};
        let between = ITEM_LAYERS.iter().skip_while(|&&l| l != ONE).skip(1).take_while(|&&l| l != OVERLAY);
        assert!(between.eq(&OVER), "{OVER:?}");
    }

    /// Layer 2 draws after the lights and 17 with the transparents, as
    /// the structure's do.
    #[test]
    fn late_object_layers_take_the_structures_slots() {
        use frame_types::Slot;
        assert_eq!(crate::native_layers_glue::layer_slot(2), Slot::AfterLights);
        assert_eq!(
            crate::native_layers_glue::layer_slot(17),
            Slot::Transparents
        );
        assert_eq!(crate::native_layers_glue::layer_slot(5), Slot::Opaque);
    }

    /// A transparent-only part (layer 15 alone) takes no opaque part; a
    /// mixed section's opaque part (layer 3) draws in the opaque pass and
    /// its transparent part in the sorted list.
    #[test]
    fn a_mixed_sections_parts_split_between_the_opaque_pass_and_the_sorted_list() {
        let opaque = 1 << 3;
        let transparent = 1 << 15;
        assert!(layer_bits(transparent).all(|l| placed(l) == Some(Placed::Item)));
        assert_eq!(
            layer_bits(opaque).map(placed).collect::<Vec<_>>(),
            [Some(Placed::Opaque)]
        );
    }

    /// Each candidate of a sorted layer's pass takes one entry, in the
    /// passes' then the items' order (a candidate's several passes share
    /// it); the other layers' candidates take none.
    #[test]
    fn each_sorted_candidate_takes_one_entry_in_pass_order() {
        let key = |depth| SortKey { class: 0, depth, tie: 0, plane: None, position: [0.0; 3] };
        let passes = vec![(1, 0, vec![0]), (15, 1, vec![2, 2, 1]), (18, 2, vec![3]), (17, 3, vec![4])];
        let (of, entries) = sorted_entries(&passes, 5, |i| (key(i as f32), 0x100 + i as u32));
        assert_eq!(of, [None, Some(1), Some(0), Some(2), None]);
        let got: Vec<_> = entries.iter().map(|e| (e.key.depth, e.model, e.draws.len())).collect();
        assert_eq!(got, [(2.0, 0x102, 0), (1.0, 0x101, 0), (3.0, 0x103, 0)]);
    }

    /// No draws planned: every entry's list is empty, one per entry.
    #[test]
    fn no_sorted_draws_leave_each_entry_empty() {
        let lists = sorted_draws(Vec::new(), &[], &[Some(0), None, Some(1)], 2);
        assert_eq!(lists.len(), 2);
        assert!(lists.iter().all(Vec::is_empty));
    }

    /// The sorted list's items draw the template's level 0, the other
    /// layers' the item's level.
    #[test]
    fn the_sorted_handler_draws_level_0() {
        assert_eq!(item_level(SORTED_LAYER, 2), 0);
        assert_eq!(item_level(7, 2), 2);
    }

    #[test]
    fn the_owners_body_is_planned_for_the_mirrors_only_where_they_draw() {
        use native_render::options::Reflections::{Full, Planar, Retail};
        assert_eq!(own_body_for_mirrors(7, true, Full), Some(7));
        assert_eq!(own_body_for_mirrors(7, true, Planar), Some(7));
        assert_eq!(own_body_for_mirrors(7, true, Retail), None, "Retail draws no mirror");
        assert_eq!(own_body_for_mirrors(u32::MAX, true, Full), None, "no first-person owner");
        assert_eq!(own_body_for_mirrors(7, false, Full), None, "not in the gather, or the Forge camera's unit");
    }
}
