//! BSP material passes for the current portal-visible clusters and placements.
//! Layer 15 is the sorted list: the structure's transparent parts and the
//! objects' ([`queue_transparents`]) in one order, the game's
//! (`native_render::layer_sort::transparent_order`).
use std::collections::HashSet;

use super::*;
use frame_scene::{ItemKey, LayerInputs, SceneBuilder};
use frame_types::TargetRef;
use native_render::layer_sort::{SortKey, geometry_class, transparent_order, view_depth};

pub(super) fn draw(
    state: &State,
    mem: &dyn GuestMemory,
    builder: &mut SceneBuilder,
    placements: &[u16],
    layer: u8,
    inputs: LayerInputs,
) {
    let (scene, view) = builder.open().expect("one_frame: BSP layer without a view");
    let view_index = view.key.view;
    let camera = view.camera;
    let token = crate::native_world_glue::view_token(scene.id.frame, u32::from(view_index));
    let owners: HashSet<_> = scene
        .clusters_of(view)
        .iter()
        .map(|&i| Owner::Cluster(i.into()))
        .chain(placements.iter().map(|&i| Owner::Instance(i.into())))
        .collect();
    // The objects' entries of the sorted list, queued by their producer.
    let objects = if layer == 15 {
        take_transparents(token)
    } else {
        None
    };
    let frames = frame_builder();
    // Layer three samples target one even when layer one emitted no geometry.
    if layer == 1 {
        frames.push(FrameOp::Clear {
            colour: TargetRef::Game(1),
            depth: TargetRef::None,
            clear: gfx::state::Clear {
                color: Some([0.0; 4]),
                depth: None,
                stencil: None,
                color_mask: None,
            },
        });
    }
    // Without structure parts the objects' entries draw alone.
    let only_objects = |objects: Option<ObjectTransparents>| {
        if let Some(objects) = objects {
            push_transparents(
                view_index,
                token,
                None,
                Vec::new(),
                Vec::new(),
                camera.position,
                objects,
                LayerSamples::new(),
                HashMap::new(),
                (Vec::new(), Vec::new(), false),
            );
        }
    };
    if owners.is_empty() {
        return only_objects(objects);
    }
    let ready = {
        let state = state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ready) = crate::native_world_glue::ready_or_pending(&state, mem, "layers") else {
            return only_objects(objects);
        };
        ready
    };
    let Some((layers, _)) = ready.stage(&ready.layers, "layers") else {
        return only_objects(objects);
    };
    // The load keeps only the layers the BSP's materials draw.
    let Some(data) = layers.layers.get(&layer) else {
        return only_objects(objects);
    };
    // A part the load could not plan draws as nothing, and so do the rest
    // of its material's parts; the other parts draw.
    let mut bad: HashSet<u16> = HashSet::new();
    for (owner, part, material, reason) in data
        .unavailable
        .iter()
        .filter(|(owner, ..)| owners.contains(owner))
    {
        let why = data
            .material_refused
            .get(material)
            .map_or("", String::as_str);
        render_bridge::gap::once(format_args!(
            "one_frame: BSP layer {layer} {owner:?} part {part}, material {material}: {reason}: {why}"
        ));
        bad.insert(*material);
    }
    let mut parts: Vec<_> = data
        .parts
        .iter()
        .map(|&(part, _)| part)
        .filter(|(owner, _)| owners.contains(owner))
        .filter(|key| {
            // The world's indices are 32-bit already; only the owner's
            // number rides the scene's 16-bit `LayerOwner`.
            let (Owner::Cluster(i) | Owner::Instance(i)) = key.0;
            if u16::try_from(i).is_err() {
                render_bridge::gap::once(format_args!(
                    "one_frame: BSP layer {layer} geometry {:?} part {}: owner number past 16 bits",
                    key.0, key.1
                ));
                return false;
            }
            let known = data.part_set.contains_key(key);
            if !known {
                let why = data.dropped.get(key).copied().unwrap_or("no shader datum for its material");
                render_bridge::gap::once(format_args!(
                    "one_frame: BSP layer {layer} geometry {:?} part {}: not in the shader set: {why}",
                    key.0, key.1
                ));
            }
            known
        })
        .collect();
    // Drops the parts of materials a step could not draw.
    let drop_materials = |parts: &mut Vec<(Owner, u8)>, bad: &HashSet<u16>| {
        if !bad.is_empty() {
            parts.retain(|key| !bad.contains(&data.part_set[key].0));
        }
    };
    drop_materials(&mut parts, &bad);
    if parts.is_empty() {
        return only_objects(objects);
    }
    let pass = LayerPass {
        layer,
        stencil_off: true,
        texaccum: true,
        items: 0..0,
        remainder: 0,
        inputs,
    };
    let index = match builder.push_layer(pass) {
        Ok(index) => index,
        Err(why) => {
            render_bridge::gap::once(format_args!(
                "one_frame: BSP layer {layer} material pass refused: {why:?}"
            ));
            return only_objects(objects);
        }
    };
    for (slot, &(owner, part)) in parts.iter().enumerate() {
        let (_, shader) = data.part_set[&(owner, part)];
        let owner = match owner {
            Owner::Cluster(i) => LayerOwner::Cluster(u16::try_from(i).unwrap_or_default()),
            Owner::Instance(i) => LayerOwner::Placement(u16::try_from(i).unwrap_or_default()),
        };
        builder
            .push_layer_item(
                LayerItem {
                    slot: slot as u32,
                    owner,
                    key: ItemKey {
                        record: 0,
                        shader,
                        section: 0,
                        part,
                        implementation: 0,
                    },
                    level: 0,
                    pass: 0,
                    model: u32::MAX,
                    rows: 0..0,
                    lighting: None,
                    flags: PartFlags::NONE,
                    subparts: None,
                    refusal: None,
                    prt: None,
                },
                &[],
            )
            .expect("one_frame: BSP material item");
    }
    let scene = builder.scene().expect("one_frame: BSP material scene");
    let pass = &scene.layer_passes[index as usize];
    let mut samples = LayerSamples::new();
    let mut fogs = HashMap::new();
    // The material's fog overrides the native pass's initial, disabled fog.
    let base_fog = [
        Some(0),
        Some(0),
        Some(0),
        Some(1.0f32.to_bits()),
        Some(1.0f32.to_bits()),
        Some(0),
        Some(0),
    ];
    for item in scene.items_of(pass) {
        let (material, _) = data.part_set[&parts[item.slot as usize]];
        if fogs.contains_key(&material) || bad.contains(&material) {
            continue;
        }
        let draw = match layer_pass::plan_item(pass, item, &mut Loaded(layers)) {
            Ok(draw) => draw,
            Err(why) => {
                render_bridge::gap::once(format_args!(
                    "one_frame: BSP layer {layer} material {material}: {why:?}"
                ));
                bad.insert(material);
                continue;
            }
        };
        let Some(words) = data.words.get(&material).and_then(|w| w.resolve(&base_fog)) else {
            render_bridge::gap::once(format_args!(
                "one_frame: BSP layer {layer} material {material}: its fog does not resolve"
            ));
            bad.insert(material);
            continue;
        };
        if let Some(constants) = sampled_constants(&draw) {
            samples.insert(material, constants);
        }
        fogs.insert(material, fog_of(&words));
    }
    drop_materials(&mut parts, &bad);
    if parts.is_empty() {
        return only_objects(objects);
    }
    // A pass with bump stages takes their matrices from the structure's
    // parameter block upload, which a flagged shader's prologue makes
    // (`0x0003c650`, `fog_gpu::LayerConstants::with_bump`), and a program
    // that reads `c[21..26]` takes those rows from it (`0x0003d000`,
    // `fog_gpu::LayerConstants::with_structure_rows`).
    let mut upload = None;
    for key in &parts {
        let (material, shader) = data.part_set[key];
        let Some(programs) = data.programs.get(&material) else { continue };
        if bad.contains(&material) {
            continue;
        }
        let bumps = |n: usize| native_render::fog_gpu::has_bump(&programs[n].program.def);
        let uploads = |n: usize| bumps(n) || programs[n].structure_reads != 0;
        if !(0..programs.len()).any(uploads) {
            continue;
        }
        if shader_flags(mem, shader) & 1 == 0 {
            render_bridge::gap::once(format_args!(
                "one_frame: BSP layer {layer} material {material}: a pass with bump stages or reading c[21..26] whose shader (flag bit 0) does not upload the structure's parameter block"
            ));
            bad.insert(material);
            continue;
        }
        if upload.is_none() {
            upload = native_render::structure_parameters::read(&Ro(mem));
        }
        let Some(upload) = upload.as_ref() else {
            render_bridge::gap::once(format_args!(
                "one_frame: BSP layer {layer} material {material}: the active structure's parameter block does not compute (bump matrices, c[21..26])"
            ));
            bad.insert(material);
            continue;
        };
        let entry = samples.entry(material).or_default();
        if entry.len() < programs.len() {
            entry.resize(programs.len(), None);
        }
        for n in (0..programs.len()).filter(|&n| uploads(n)) {
            let mut base = entry[n]
                .take()
                .unwrap_or_else(|| native_render::fog_gpu::LayerConstants::of_program(&programs[n].program));
            if bumps(n) {
                base = base.with_bump(upload);
            }
            if programs[n].structure_reads != 0 {
                base = base.with_structure_rows(upload, programs[n].structure_reads);
            }
            entry[n] = Some(base);
        }
    }
    drop_materials(&mut parts, &bad);
    // Every layer's engine targets, layer 15's too.
    let (targets, engines, world_view, unbound) = engine_targets(mem, data, &parts, layer);
    if !unbound.is_empty() {
        parts.retain(|key| {
            !data
                .engine_textures(data.part_set[key].0)
                .iter()
                .any(|id| unbound.contains(id))
        });
    }
    if parts.is_empty() {
        return only_objects(objects);
    }
    if layer == 15 {
        // The structure's entries are keyed as its queue keys them: the
        // class of the part's shader and the depth of its centre, no
        // radius (`native_scene_lists::transparent_bsp`).
        let bounds = ready.part_bounds.read().unwrap_or_else(|e| e.into_inner());
        let keys: Vec<Option<SortKey>> = parts
            .iter()
            .map(|&(owner, part)| {
                let Some(b) = bounds.get(&(owner, part)) else {
                    render_bridge::gap::once(format_args!(
                        "one_frame: transparent BSP part {:?} has no bounds", (owner, part)
                    ));
                    return None;
                };
                let position = std::array::from_fn(|i| (b.min[i] + b.max[i]) * 0.5);
                let (_, shader) = data.part_set[&(owner, part)];
                Some(SortKey {
                    class: geometry_class(shader_flags(mem, shader)),
                    depth: view_depth(position, camera.position, camera.forward, 0.0),
                    tie: 0,
                    plane: None,
                    position,
                })
            })
            .collect();
        drop(bounds);
        // A part without bounds has no place in the order and is not drawn.
        let (parts, keys): (Vec<_>, Vec<_>) = parts
            .into_iter()
            .zip(keys)
            .filter_map(|(part, key)| key.map(|key| (part, key)))
            .unzip();
        // The sorted handler's entry copy (`0x000352e0(0x16, 1)`): the
        // bound colour downsampled into the refraction target before the
        // layer-15 draws, what a pool surface's engine texture 20
        // samples. The stage makes it whether or not a live table entry
        // or an ocean's first copy already did.
        if engines.iter().any(|&(id, _)| supplied(layer, id).is_some()) {
            let to = TargetRef::Game(
                u8::try_from(render_bridge::water_end::ocean::COPY_INTO).expect("the refraction target's index"),
            );
            frames.push(FrameOp::Copy { from: TargetRef::SceneColour, to });
        }
        let objects = objects.unwrap_or_else(|| ObjectTransparents::empty(token));
        return push_transparents(
            view_index,
            token,
            Some(Arc::clone(&ready)),
            parts,
            keys,
            camera.position,
            objects,
            samples,
            fogs,
            (targets, engines, world_view),
        );
    }
    let slot = super::layer_slot(layer);
    if layer == 1 {
        frames.push(FrameOp::Bind {
            colour: TargetRef::Game(1),
            depth: TargetRef::SceneDepth,
        });
    }
    frames.push(FrameOp::Stage {
        slot: SlotAt {
            slot,
            view: view_index,
        },
        stage: Box::new(LayerViewPass {
            ready: Some(ready),
            objects: None,
            texaccum: None,
            layer,
            runs: vec![LayerRun::World(parts)],
            samples,
            fogs,
            stencil: gfx::state::StencilState::default(),
            copy_at: None,
            camera: None,
            token,
            targets,
            engines,
            world_view,
            objects_pass: native_render::passes::Pass::Objects,
        }),
    });
    if layer == 1 {
        frames.push(FrameOp::Bind {
            colour: TargetRef::SceneColour,
            depth: TargetRef::SceneDepth,
        });
    }
}

/// Guest memory, read only.
struct Ro<'a>(&'a dyn GuestMemory);

impl native_render::camera::GuestRead for Ro<'_> {
    fn read_u32(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// The shader's flags `+0x16`, which give a sorted entry its class
/// (`0x00040e10`).
fn shader_flags(mem: &dyn GuestMemory, shader: u32) -> u8 {
    const TAGS: u32 = 0x004e_3b44;
    (|| {
        let table = mem.u32(TAGS).ok()?;
        let data = mem
            .u32(table.checked_add((shader & 0xffff) * 16 + 8)?)
            .ok()?;
        mem.u8(data.checked_add(0x16)?).ok()
    })()
    .unwrap_or_else(|| panic!("one_frame: transparent shader {shader:#x}'s flags do not read"))
}

/// The render-target engine textures the `parts`' passes sample, as the
/// frame graph's targets (`LayerViewPass::samples`): the targets, each
/// engine texture id's index in them, and whether a pass samples the
/// view's own colour.
fn engine_targets(
    mem: &dyn GuestMemory, data: &LayerData, parts: &[(Owner, u8)], layer: u8,
) -> (Vec<TargetRef>, Vec<(u8, usize)>, bool, Vec<u8>) {
    let mut ids: Vec<u8> = parts.iter()
        .flat_map(|key| data.engine_textures(data.part_set[key].0))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    // What each id binds this frame: the one supply every stage shares
    // (`native_render::screen_look::bound`), over the words the switch reads.
    let words = engine_words(mem);
    let mut wanted: Vec<u8> = Vec::new();
    let mut engines = Vec::new();
    let mut world_view = false;
    // The ids that bind nothing a layer pass can sample: their parts do not draw.
    let mut unbound: Vec<u8> = Vec::new();
    for id in ids {
        use native_render::screen_look::Bound;
        let target = match native_render::screen_look::bound(id, &words) {
            Bound::Target(t) => t,
            Bound::Slot(address) => mem.u32(address)
                .unwrap_or_else(|_| panic!("one_frame: BSP layer {layer} engine texture {id}: the slot word {address:#x} does not read")),
            // The words choose the rasterizer default texture (18, 27):
            // the set binds it as a tag bitmap, so the draw gives no view
            // (`FogSet::supply`).
            Bound::Bitmap { offset, image: 0 } if offset == tags::material::RASTERIZER_DEFAULT && matches!(id, 18 | 27) => continue,
            // The widget's bitmap (16, `0x00019817` into `0x000143c0`): a
            // datum of -1 binds the default texture, as 18 and 27 do.
            Bound::Global => {
                let datum = mem.u32(0x004e_6978)
                    .unwrap_or_else(|_| panic!("one_frame: BSP layer {layer} engine texture {id}: the widget bitmap word does not read"));
                if datum != u32::MAX {
                    render_bridge::gap::once(format_args!(
                        "one_frame: BSP layer {layer} samples engine texture {id} with the widget bitmap {datum:#x} set: \
                         a layer pass is not given a widget's bitmap"
                    ));
                    unbound.push(id);
                }
                continue;
            }
            // The bound colour, copied before the layer's pass.
            Bound::View => {
                world_view = true;
                continue;
            }
            other => {
                render_bridge::gap::once(format_args!(
                    "one_frame: BSP layer {layer} samples engine texture {id}, which binds {other:?} this frame: \
                     a layer pass is not given it"
                ));
                unbound.push(id);
                continue;
            }
        };
        let Ok(target) = u8::try_from(target) else {
            render_bridge::gap::once(format_args!(
                "one_frame: BSP layer {layer} engine texture {id} names no render target ({target:#x})"
            ));
            unbound.push(id);
            continue;
        };
        let at = wanted.iter().position(|&w| w == target).unwrap_or_else(|| { wanted.push(target); wanted.len() - 1 });
        engines.push((id, at));
    }
    let targets = match crate::native_ocean_glue::sampled_targets(mem, &wanted) {
        Ok((targets, _)) => targets,
        Err(why) => {
            // A target the stage itself supplies keeps its parts: the
            // refraction target, which the layer-15 branch's copy fills
            // ([`supplied_views`]). The rest stay unbound.
            let ids: Vec<u8> = engines.iter().map(|&(id, _)| id).collect();
            let (supplied_targets, supplied_engines, left) = supplied_views(layer, &ids);
            if !left.is_empty() {
                render_bridge::gap::once(format_args!(
                    "one_frame: BSP layer {layer} engine texture targets {left:?}: {why}"
                ));
            }
            unbound.extend(left);
            engines = supplied_engines;
            supplied_targets
        }
    };
    (targets, engines, world_view, unbound)
}

/// The engine texture ids whose render target the layer's stage itself
/// supplies, with the frame-graph targets and the rebuilt `engines`
/// mapping ([`engine_targets`]' fallback when no live table entry names
/// them): the sorted layer's refraction target `0x16`, into which the
/// sorted handler's entry call (`0x000352e0(0x16, 1)`) downsamples the
/// bound colour before the layer-15 draws — the copy [`draw`]'s layer-15
/// branch pushes, standing in for that call. A map whose water
/// definitions draw no ocean (a null shader: Ivory Tower's single
/// definition) never makes the entry live, and its pool surfaces sample
/// the copy as engine texture 20. The ids with no supply of the stage's
/// own are left unbound, as before.
fn supplied_views(layer: u8, ids: &[u8]) -> (Vec<TargetRef>, Vec<(u8, usize)>, Vec<u8>) {
    let (mut targets, mut engines, mut unbound) = (Vec::new(), Vec::new(), Vec::new());
    for &id in ids {
        match supplied(layer, id) {
            Some(target) => {
                engines.push((id, targets.len()));
                targets.push(target);
            }
            None => unbound.push(id),
        }
    }
    (targets, engines, unbound)
}

/// The frame-graph target the layer's stage supplies for engine texture
/// `engine` when the guest's table holds no live entry for it: the sorted
/// layer's refraction target, what engine texture 20 binds
/// (`screen_look::engine_texture`). Another layer sampling it keeps the
/// gap: only the sorted layer's stage makes the copy.
fn supplied(layer: u8, engine: u8) -> Option<TargetRef> {
    let refraction = u8::try_from(render_bridge::water_end::ocean::COPY_INTO).expect("the refraction target's index");
    (layer == native_render::layers_load::TRANSPARENT_LAYER)
        .then(|| match native_render::screen_look::engine_texture(engine) {
            native_render::screen_look::EngineTexture::Target(target) if target == u32::from(refraction) => {
                Some(TargetRef::Game(refraction))
            }
            _ => None,
        })
        .flatten()
}

/// Slot 9's layer 15: the structure's `world` parts (with their `keys`)
/// and the objects' entries in the sorted list's order, entered in that
/// order (the structure's records come before the objects' in the walk,
/// `0x00044ac0`), one stage of runs. The Halo 1 object parts sort in the
/// same list by the same key; where one falls, the layer's stage is cut
/// and the family's stage (`native_render::h1::objects::ObjectStage`)
/// draws it there ([`pieces`]). Without one the layer is one stage.
#[allow(clippy::too_many_arguments)]
fn push_transparents(
    view: u8,
    token: u64,
    ready: Option<Arc<Ready>>,
    world: Vec<(Owner, u8)>,
    mut keys: Vec<SortKey>,
    camera: [f32; 3],
    objects: ObjectTransparents,
    samples: LayerSamples,
    fogs: HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])>,
    (targets, engines, world_view): (Vec<TargetRef>, Vec<(u8, usize)>, bool),
) {
    assert_eq!(
        objects.token, token,
        "one_frame: object transparents of another view"
    );
    keys.extend(objects.entries.iter().map(|e| e.key));
    keys.extend(objects.h1.iter().map(|e| e.key));
    let order = transparent_order(&keys, camera);
    let entries = objects.entries.into_iter().map(Entry::Halo2)
        .chain(objects.h1.into_iter().map(|e| Entry::Halo1(e.draw)))
        .collect();
    let slot = SlotAt { slot: Slot::Transparents, view };
    for piece in pieces(sorted_runs(&order, &world, entries)) {
        let runs = match piece {
            Piece::Halo1(draws) => {
                let Some(shared) = objects.h1_objects.as_ref() else {
                    render_bridge::gap::once("one_frame: halo 1 transparents queued without their parts");
                    continue;
                };
                frame_builder().push(FrameOp::Stage {
                    slot,
                    stage: Box::new(native_render::h1::objects::ObjectStage {
                        objects: Arc::clone(shared),
                        draws,
                        pass: native_render::passes::Pass::TransparentObjects,
                    }),
                });
                continue;
            }
            Piece::Layer(runs) => runs,
        };
        let runs: Vec<LayerRun> = runs
            .into_iter()
            .filter_map(|run| match run {
                Sorted::World(parts) => Some(LayerRun::World(parts)),
                Sorted::Objects(entries) => {
                    let draws: Vec<_> = entries
                        .into_iter()
                        .flat_map(|e| {
                            let model = e.model;
                            e.draws.into_iter().map(move |d| (model, d))
                        })
                        .collect();
                    (!draws.is_empty()).then_some(LayerRun::Objects(draws))
                }
            })
            .collect();
        if runs.is_empty() {
            continue;
        }
        frame_builder().push(FrameOp::Stage {
            slot,
            stage: Box::new(LayerViewPass {
                ready: ready.clone(),
                objects: objects.models.clone(),
                texaccum: objects.texaccum,
                layer: 15,
                runs,
                samples: samples.clone(),
                fogs: fogs.clone(),
                stencil: gfx::state::StencilState::default(),
                copy_at: None,
                camera: None,
                token,
                targets: targets.clone(),
                engines: engines.clone(),
                world_view,
                objects_pass: native_render::passes::Pass::TransparentObjects,
            }),
        });
    }
}

/// An object entry of the sorted list: Halo 2's (its layer-15 pass draws)
/// or a Halo 1 part's (the family's draw).
#[derive(Debug, PartialEq)]
pub(crate) enum Entry<O, H> {
    Halo2(O),
    Halo1(H),
}

/// One stage of slot 9's layer 15: a run of the layer's own (structure
/// parts and Halo 2 object entries), or the Halo 1 draws between them.
#[derive(Debug, PartialEq)]
pub(crate) enum Piece<W, O, H> {
    Layer(Vec<Sorted<W, O>>),
    Halo1(Vec<H>),
}

/// The sorted list's runs cut where a Halo 1 entry falls: each stretch of
/// structure runs and Halo 2 entries is one [`Piece::Layer`] (its runs as
/// they were), each stretch of Halo 1 entries one [`Piece::Halo1`], in the
/// list's order. A list without a Halo 1 entry is one piece of the runs
/// given.
pub(crate) fn pieces<W, O, H>(runs: Vec<Sorted<W, Entry<O, H>>>) -> Vec<Piece<W, O, H>> {
    let mut out: Vec<Piece<W, O, H>> = Vec::new();
    for run in runs {
        match run {
            Sorted::World(parts) => match out.last_mut() {
                Some(Piece::Layer(layer)) => layer.push(Sorted::World(parts)),
                _ => out.push(Piece::Layer(vec![Sorted::World(parts)])),
            },
            Sorted::Objects(entries) => {
                // The run's first entry starts a run of its own, as it did.
                let mut fresh = true;
                for entry in entries {
                    match entry {
                        Entry::Halo2(o) => match out.last_mut() {
                            Some(Piece::Layer(layer)) => match layer.last_mut() {
                                Some(Sorted::Objects(run)) if !fresh => run.push(o),
                                _ => layer.push(Sorted::Objects(vec![o])),
                            },
                            _ => out.push(Piece::Layer(vec![Sorted::Objects(vec![o])])),
                        },
                        Entry::Halo1(h) => match out.last_mut() {
                            Some(Piece::Halo1(run)) => run.push(h),
                            _ => out.push(Piece::Halo1(vec![h])),
                        },
                    }
                    fresh = false;
                }
            }
        }
    }
    out
}

/// One run of the sorted list: structure parts, or object entries.
#[derive(Debug, PartialEq)]
pub(crate) enum Sorted<W, O> {
    World(Vec<W>),
    Objects(Vec<O>),
}

/// `order` (indices into `world`, then into `objects`) as runs, split
/// where it changes between the structure's and the objects'.
pub(crate) fn sorted_runs<W: Copy, O>(
    order: &[usize],
    world: &[W],
    objects: Vec<O>,
) -> Vec<Sorted<W, O>> {
    let mut objects: Vec<Option<O>> = objects.into_iter().map(Some).collect();
    let mut out: Vec<Sorted<W, O>> = Vec::new();
    for &i in order {
        if let Some(&part) = world.get(i) {
            match out.last_mut() {
                Some(Sorted::World(run)) => run.push(part),
                _ => out.push(Sorted::World(vec![part])),
            }
            continue;
        }
        let entry = objects
            .get_mut(i - world.len())
            .and_then(Option::take)
            .expect("one_frame: a sorted entry outside the list, or twice");
        match out.last_mut() {
            Some(Sorted::Objects(run)) => run.push(entry),
            _ => out.push(Sorted::Objects(vec![entry])),
        }
    }
    out
}

/// The words the engine-texture switch (`0x00019530`) reads, as the guest
/// holds them now (`native_render::screen_look::EngineWords`).
pub(super) fn engine_words(mem: &dyn GuestMemory) -> native_render::screen_look::EngineWords {
    let byte = |address| mem.u8(address).is_ok_and(|b| b != 0);
    native_render::screen_look::EngineWords {
        light_context: mem.u32(0x0048_58c8).is_ok_and(|w| w & 0xffff != 0),
        fog: byte(0x0048_5a76),
        flag_485607: byte(0x0048_5607),
        // `0x00025960`: the first live of targets `0x14` and `0x12`.
        target_18: [0x14u32, 0x12].into_iter().find(|&t| crate::native_shadows_glue::target_header(mem, t).is_some()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pool surface's refraction (engine texture 20, target `0x16`) is
    /// the one render target the sorted layer's stage supplies itself:
    /// the copy the layer-15 branch pushes for it, so its parts survive a
    /// table with no live entry — Ivory Tower's, whose single water
    /// definition has a null shader and draws no ocean to make one.
    /// Every other id, and the same id in another layer, stays unbound,
    /// as the live table alone names its content.
    #[test]
    fn the_refraction_target_is_supplied_where_no_table_entry_is_live() {
        let (targets, engines, unbound) = supplied_views(15, &[17, 20]);
        assert_eq!(targets, [TargetRef::Game(0x16)]);
        assert_eq!(engines, [(20, 0)]);
        assert_eq!(unbound, [17]);
        let (_, engines, unbound) = supplied_views(15, &[2, 13]);
        assert!(engines.is_empty());
        assert_eq!(unbound, [2, 13]);
        assert!(supplied(15, 20).is_some());
        assert!(supplied(1, 20).is_none(), "another layer makes no copy of its own");
        assert!(supplied(15, 5).is_none(), "the view's own colour is a copy, not a target");
        assert!(supplied(15, 17).is_none(), "the scene copy is the objects', not a layer target");
    }

    fn key(depth: f32) -> SortKey {
        SortKey {
            class: 3,
            depth,
            tie: 0,
            plane: None,
            position: [0.0; 3],
        }
    }

    /// An object part between two structure parts in depth draws between
    /// them: the list is one order, cut into runs where the owner changes.
    #[test]
    fn object_entries_interleave_with_the_structure_by_depth() {
        let world = ['a', 'b', 'c'];
        let keys = [key(-1.0), key(-8.0), key(-3.0), key(-5.0), key(-0.5)];
        let order = transparent_order(&keys, [0.0; 3]);
        assert_eq!(order, [1, 3, 2, 0, 4]);
        let runs = sorted_runs(&order, &world, vec!["x", "y"]);
        assert_eq!(
            runs,
            [
                Sorted::World(vec!['b']),
                Sorted::Objects(vec!["x"]),
                Sorted::World(vec!['c', 'a']),
                Sorted::Objects(vec!["y"]),
            ]
        );
    }

    /// Without a Halo 1 entry the layer is one stage of the runs as they
    /// were: Halo 2's output is the same list.
    #[test]
    fn a_list_without_halo_1_entries_is_one_piece_of_its_runs() {
        let world = ['a', 'b', 'c'];
        let keys = [key(-1.0), key(-8.0), key(-3.0), key(-5.0), key(-0.5)];
        let order = transparent_order(&keys, [0.0; 3]);
        let plain = sorted_runs(&order, &world, vec!["x", "y"]);
        let tagged = sorted_runs(&order, &world, vec![Entry::<_, ()>::Halo2("x"), Entry::Halo2("y")]);
        let got = pieces(tagged);
        assert_eq!(got.len(), 1);
        let Piece::Layer(runs) = &got[0] else { panic!("{got:?}") };
        assert_eq!(*runs, plain);
    }

    /// A Halo 1 transparent between a structure part and a Halo 2 object
    /// part in depth draws between them: the layer's stage is cut there,
    /// and the family's stage stands in the gap.
    #[test]
    fn a_halo_1_entry_cuts_the_layer_at_its_depth() {
        let world = ['a', 'b'];
        // a -1, b -8; Halo 2 x -5; Halo 1 h -3, g -6.
        let keys = [key(-1.0), key(-8.0), key(-5.0), key(-3.0), key(-6.0)];
        let order = transparent_order(&keys, [0.0; 3]);
        assert_eq!(order, [1, 4, 2, 3, 0]);
        let entries = vec![Entry::Halo2("x"), Entry::Halo1('h'), Entry::Halo1('g')];
        let got = pieces(sorted_runs(&order, &world, entries));
        assert_eq!(
            got,
            [
                Piece::Layer(vec![Sorted::World(vec!['b'])]),
                Piece::Halo1(vec!['g']),
                Piece::Layer(vec![Sorted::Objects(vec!["x"])]),
                Piece::Halo1(vec!['h']),
                Piece::Layer(vec![Sorted::World(vec!['a'])]),
            ]
        );
    }

    #[test]
    fn objects_alone_are_one_run() {
        let runs = sorted_runs::<char, _>(&[1, 0], &[], vec![1, 2]);
        assert_eq!(runs, [Sorted::Objects(vec![2, 1])]);
    }

    /// Layer 15's list keeps every entry once, in the sorted order, whatever
    /// the mix: a structure part and an object part at one depth both draw,
    /// and the runs' lengths add up to the entries given.
    #[test]
    fn every_sorted_entry_is_in_exactly_one_run() {
        let world = ['a', 'b', 'c', 'd'];
        let keys = [key(-4.0), key(-4.0), key(-2.0), key(-2.0), key(-4.0), key(-1.0)];
        let order = transparent_order(&keys, [0.0; 3]);
        let mut seen = order.clone();
        seen.sort_unstable();
        assert_eq!(seen, [0, 1, 2, 3, 4, 5]);
        let runs = sorted_runs(&order, &world, vec!['x', 'y']);
        let drawn: usize = runs
            .iter()
            .map(|run| match run {
                Sorted::World(parts) => parts.len(),
                Sorted::Objects(entries) => entries.len(),
            })
            .sum();
        assert_eq!(drawn, 6);
    }

    #[test]
    #[should_panic(expected = "outside the list, or twice")]
    fn an_entry_sorted_twice_is_a_named_stop() {
        sorted_runs::<char, _>(&[0, 0], &[], vec![1]);
    }
}
