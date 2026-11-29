//! Forge's projected models are records in the sorted hologram layer. The
//! world owns the scene copy and the mounted model owns the actual programs.
use super::*;
use frame_scene::{
    ItemKey, LayerItem, LayerOwner, LayerPass, Lighting, NodeMatrix, Row, SceneBuilder,
};
use game_markers::Place;
use guest_layout::{handle::DatumHandle, view::objects};
use native_render::object_program_gpu::{
    HOLOGRAM_LAYER, LayerState, MaterialConstant18, ObjectLayerEntry,
};
use render_bridge::native_objects::MarkerDraw;

struct Pass {
    part: u8,
    index: u8,
    implementation: usize,
    strip: bool,
}

/// Per-model description of the mounted hologram override. Passes must
/// cover every drawn part of a section before that section can project.
pub(super) struct Geometry {
    shaders: std::collections::BTreeMap<(u8, u32), HashMap<u16, Vec<Pass>>>,
    regions: Vec<tags::model::Region>,
    inverse_binds: Vec<NodeMatrix>,
}

impl Geometry {
    fn complete_shader(&self, indices: &[u16]) -> Option<((u8, u32), &HashMap<u16, Vec<Pass>>)> {
        self.shaders
            .iter()
            .find(|(_, sections)| indices.iter().all(|s| sections.contains_key(s)))
            .map(|(&material, sections)| (material, sections))
    }

    pub(super) fn from_model(geo: &RenderModelGeometry, lit: &LitModelInput) -> Self {
        let mut shaders = std::collections::BTreeMap::<_, HashMap<u16, Vec<Pass>>>::new();
        for part in lit.layers.iter().filter(|p| p.layer == HOLOGRAM_LAYER) {
            let Some(section) = geo.sections.get(usize::from(part.section)) else {
                continue;
            };
            let Some(mesh) = section.geometry.parts.get(usize::from(part.part)) else {
                continue;
            };
            let Some(passes) = part
                .passes
                .iter()
                .enumerate()
                .map(|(index, pass)| {
                    // Dynamic-object implementation, or the pass's sole implementation.
                    let implementation = if pass.count == 1 { 0 } else { 2 };
                    let implementation = pass
                        .implementations
                        .get(implementation)
                        .filter(|i| i.is_some())
                        .map(|_| implementation)
                        .or_else(|| pass.implementations.iter().position(Option::is_some))?;
                    Some(Pass {
                        part: part.part,
                        index: u8::try_from(index).ok()?,
                        implementation,
                        strip: !mesh.is_triangle_list(),
                    })
                })
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let parts = shaders
                .entry((part.level, part.shader_tag))
                .or_default()
                .entry(part.section)
                .or_default();
            // A part's own layer and the compiled override can name the same shader.
            if !parts.iter().any(|p| p.part == part.part) {
                parts.extend(passes);
            }
        }
        for sections in shaders.values_mut() {
            sections.retain(|&index, passes| {
                geo.sections[usize::from(index)]
                    .geometry
                    .parts
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.is_drawn())
                    .all(|(i, _)| passes.iter().any(|p| usize::from(p.part) == i))
            });
        }
        shaders.retain(|_, sections| !sections.is_empty());
        if shaders.is_empty() {
            return Self {
                shaders,
                regions: Vec::new(),
                inverse_binds: Vec::new(),
            };
        }
        let inverse_binds = geo
            .nodes
            .iter()
            .map(|n| native_render::model_load::inverse_bind(&n.wire.unknown_028))
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default();
        Self {
            shaders,
            regions: geo.regions.clone(),
            inverse_binds,
        }
    }

    /// A preview has no simulation RNG. When a region allows a choice,
    /// take its highest-weight authored permutation.
    pub(super) fn variant(&self, variant: &[tags::object::RegionChoice]) -> Vec<u16> {
        let mut sections = Vec::new();
        for region in &self.regions {
            let permutation = variant
                .iter()
                .find(|v| v.region.is_some() && v.region == region.name)
                .and_then(|v| {
                    v.permutations
                        .iter()
                        .max_by(|a, b| a.probability.total_cmp(&b.probability))
                })
                .and_then(|p| region.permutations.iter().find(|r| r.name == p.name))
                .or_else(|| region.permutations.first());
            if let Some(section) = permutation
                .and_then(|p| p.best_section())
                .and_then(|i| u16::try_from(i).ok())
                && !sections.contains(&section)
            {
                sections.push(section);
            }
        }
        sections
    }
}

fn transform(place: Place) -> NodeMatrix {
    NodeMatrix {
        scale: 1.0,
        forward: place.forward,
        left: place.left,
        up: place.up,
        position: place.at,
    }
}

fn biped(mem: &dyn GuestMemory, player: u8) -> Option<(u32, u32)> {
    let handle = crate::forge_controls::parked().or_else(|| {
        crate::skulls_custom::local_units(mem)
            .ok()?
            .into_iter()
            .find(|u| u.user == i16::from(player) && u.kind == objects::BIPED)
            .map(|u| u.unit)
    })?;
    let (objects::BIPED, body) = objects::get(mem, DatumHandle(handle)).ok()?? else {
        return None;
    };
    Some((body.definition(mem).ok()??.raw(), handle))
}

/// The posed skin matrices in model space. A new placement uses its bind
/// pose, for which each skin matrix is the identity.
fn live_skin(
    mem: &dyn GuestMemory,
    handle: u32,
    definition: u32,
    geo: &Geometry,
) -> Option<(Vec<NodeMatrix>, Option<Lighting>)> {
    let frame = native_render::objects::read_object(&Ro(mem), handle)?;
    if frame.definition != definition || frame.nodes.len() != geo.inverse_binds.len() {
        return None;
    }
    let (_, body) = objects::get(mem, DatumHandle(handle)).ok()??;
    let up = body.up(mem).ok()?;
    let forward = body.forward(mem).ok()?;
    let left = [
        up[1] * forward[2] - up[2] * forward[1],
        up[2] * forward[0] - up[0] * forward[2],
        up[0] * forward[1] - up[1] * forward[0],
    ];
    let root = transform(Place {
        at: body.position(mem).ok()?,
        forward,
        left,
        up,
    });
    let inverse = native_render::bodies::inverse(&root)?;
    let skin = frame
        .nodes
        .iter()
        .zip(&geo.inverse_binds)
        .map(|(node, bind)| inverse.compose(node).compose(bind))
        .collect();
    Some((skin, frame.lighting))
}

struct ModelRecord<'a> {
    model: u32,
    level: u8,
    shader: u32,
    sections: Vec<(u16, &'a [Pass], Vec<NodeMatrix>)>,
    lighting: Option<Lighting>,
}

fn model_record<'a>(
    mem: &dyn GuestMemory,
    models: &Models,
    covers: &'a HashMap<TagId, ModelCoverage>,
    definition: u32,
    handle: Option<u32>,
) -> Option<ModelRecord<'a>> {
    let model = *models.index.get(&(definition as u16))?;
    let cover = covers.get(&TagId(model))?;
    let geo = &cover.hologram;
    let indices = geo.variant(models.marker_variants.get(&definition)?);
    let ((level, shader), complete) = geo.complete_shader(&indices)?;
    let pose = handle.and_then(|h| live_skin(mem, h, definition, geo));
    let mut sections = Vec::new();
    for section in indices {
        let passes = &complete[&section];
        let maps = cover.node_maps.get(usize::from(section))?;
        let node =
            native_render::object_nodes::section_node(&Ro(mem), model, u32::from(section)).ok()?;
        let palette: Vec<usize> = if let Ok(node) = usize::try_from(node) {
            vec![node]
        } else if maps.is_empty() {
            (0..cover
                .nodes
                .clamp(1, native_render::object_nodes::MAX_PALETTE))
                .collect()
        } else {
            maps.iter().copied().map(usize::from).collect()
        };
        if palette.len() > native_render::object_nodes::MAX_PALETTE {
            return None;
        }
        let skin = palette
            .into_iter()
            .map(|n| match &pose {
                Some((skin, _)) => skin.get(n).copied(),
                None => Some(NodeMatrix::IDENTITY),
            })
            .collect::<Option<Vec<_>>>()?;
        sections.push((section, passes.as_slice(), skin));
    }
    (!sections.is_empty()).then_some(ModelRecord {
        model,
        level,
        shader,
        sections,
        lighting: pose.and_then(|(_, l)| l),
    })
}

/// Emit a record at the placement. A marker owns its section's palette,
/// shader and passes independently of any object in the visibility list.
impl ModelRecord<'_> {
    fn emit(&self, record: u16, at: Place, mut push: impl FnMut(LayerItem, &[Row])) {
        let placement = transform(at);
        for (section, passes, skin) in &self.sections {
            let rows: Vec<Row> = skin
                .iter()
                .flat_map(|node| {
                    let node = placement.compose(node);
                    [0, 1, 2].map(|i| {
                        [
                            node.scale * node.forward[i],
                            node.scale * node.left[i],
                            node.scale * node.up[i],
                            node.position[i],
                        ]
                    })
                })
                .collect();
            for p in *passes {
                push(
                    LayerItem {
                        slot: 0,
                        owner: LayerOwner::Object(InstanceKey(0xffff_0000 | u32::from(record))),
                        key: ItemKey {
                            record,
                            shader: self.shader,
                            section: *section,
                            part: p.part,
                            implementation: p.implementation,
                        },
                        level: self.level,
                        pass: p.index,
                        model: self.model,
                        rows: 0..0,
                        lighting: self.lighting,
                        flags: if p.strip {
                            PartFlags::STRIP
                        } else {
                            PartFlags::NONE
                        },
                        subparts: None,
                        refusal: None,
                        prt: None,
                    },
                    &rows,
                );
            }
        }
    }
}

pub(super) fn prepare(
    glue: &Glue,
    mem: &dyn GuestMemory,
    builder: &SceneBuilder,
) -> Option<MarkerDraw> {
    let view = builder.view()?;
    if view.key.kind != frame_scene::ViewKind::Game {
        return None;
    }
    let key = view.key;
    let spawns = crate::forge_glue::markers_world::spawn_holograms(view.camera.position);
    let ghost = crate::forge_glue::placement_ghost();
    if spawns.is_empty() && ghost.is_none() {
        return None;
    }
    let (models, generation) = glue.load(mem)?;
    glue.refresh_edits(mem, &models, generation);
    let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
    let covers = models.coverage.read().unwrap_or_else(|e| e.into_inner());
    let lights = lit.as_mut()?;
    let mut pass = LayerPass {
        layer: HOLOGRAM_LAYER,
        stencil_off: true,
        texaccum: false,
        items: 0..0,
        remainder: 0,
        inputs: native_render::layer_inputs::read(&Ro(mem)),
    };
    let entry = ObjectLayerEntry {
        states: opaque_states(),
        c18: MaterialConstant18::new([0.; 4], None, None),
    };
    let mut items = Vec::new();
    let mut draws = Vec::new();
    let mut replaced = None;
    let spawn_source = if spawns.is_empty() {
        None
    } else {
        biped(mem, key.player)
    };
    let mut sources = Vec::new();
    let mut places = Vec::new();
    let mut gather = |definition: u32, handle, markers: &[(Place, f32)], held| {
        let Some(model) = model_record(mem, &models, &covers, definition, handle) else {
            crate::say_once(format!(
                "Forge: definition {definition:#010x} has no complete mounted layer 21 model"
            ));
            return;
        };
        let source = sources.len();
        sources.push((model, held));
        for &(place, strength) in markers {
            let depth: f32 = (0..3)
                .map(|k| (place.at[k] - view.camera.position[k]) * view.camera.forward[k])
                .sum();
            places.push((depth, place, strength, source));
        }
    };
    if let Some((definition, handle)) = spawn_source {
        gather(definition, Some(handle), &spawns, None);
    }
    if let Some(g) = ghost {
        gather(
            g.definition,
            g.handle,
            &[(g.place, game_markers::look::HELD_ALPHA)],
            g.handle,
        );
    }
    places.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (record, (_, at, strength, source)) in places.into_iter().enumerate() {
        let (source, held) = &sources[source];
        let first = items.len();
        let first_draw = draws.len();
        let mut error = None;
        source.emit(
            u16::try_from(record).expect("Forge marker budget exceeds record IDs"),
            at,
            |mut item, rows| {
                if error.is_some() {
                    return;
                }
                item.slot = items.len() as u32;
                // Selectors 37 and 40 take the projected object's effect strength.
                let lighting = item.lighting.get_or_insert_with(|| {
                    let mut words = [0; frame_scene::LIGHTING_WORDS];
                    if let Some(defaults) = pass.inputs.defaults {
                        for i in [0x10, 0x30, 0x3c, 0x48, 0x54] {
                            words[i / 4..i / 4 + 3].copy_from_slice(&defaults.vector);
                        }
                    }
                    Lighting { words, root: None, functions: Default::default() }
                });
                lighting.root = Some(strength.to_bits());
                match lights.plan_layer_record(
                    source.model,
                    HOLOGRAM_LAYER,
                    &pass,
                    &item,
                    rows,
                    &entry,
                    view.aux_depth.as_ref(),
                    view.structure_parameters.as_ref(),
                    LayerState::Native,
                ) {
                    Ok(planned) if !planned.is_empty() => {
                        draws.extend(planned.into_iter().map(|mut d| {
                            // The retail hologram_simple pass takes final alpha from
                            // r1.a = scanline_noise * c1[2].a * 2. Retain its time sample.
                            d.pixel.c1[2][3] *= strength;
                            (source.model, d)
                        }));
                        items.push((item, rows.to_vec()));
                    }
                    Ok(_) => error = Some("the pass produced no draw".to_owned()),
                    Err(why) => error = Some(why.to_string()),
                }
            },
        );
        if let Some(why) = error {
            crate::say_once(format!(
                "Forge: model {:#010x} layer 21: {why}",
                source.model
            ));
            items.truncate(first);
            draws.truncate(first_draw);
        } else if held.is_some() && draws.len() > first_draw {
            replaced = *held;
        }
    }
    if draws.is_empty() {
        return None;
    }
    let (device, colour, depth) = crate::native_world_glue::pipeline_target();
    match lights.frame_pipelines_ready(&device, colour, depth, &draws) {
        Ok(true) => {}
        Ok(false) => return None,
        Err(why) => {
            // A gap: the markers draw as nothing.
            render_bridge::gap::once(format_args!("Forge: hologram pipeline: {why}"));
            return None;
        }
    }
    let texaccum = crate::native_objects_glue::frame_accumulation(&draws);
    drop(lit);
    drop(covers);
    pass.texaccum = texaccum.is_some();
    Some(MarkerDraw {
        replaced,
        submit: Box::new(move |builder| {
            builder
                .push_layer(pass)
                .expect("Forge: hologram layer without a view");
            render_bridge::native_layers::count(
                u32::from(HOLOGRAM_LAYER),
                "taken",
                items.len() as u64,
            );
            for (item, rows) in items {
                builder
                    .push_layer_item(item, &rows)
                    .expect("Forge: hologram record without its layer");
            }
            crate::native_layers_glue::push_holograms(key.view, models, draws, texaccum)
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_sections_of_a_marker_use_one_complete_override() {
        let passes = || {
            vec![Pass {
                part: 0,
                index: 0,
                implementation: 0,
                strip: false,
            }]
        };
        let geometry = Geometry {
            shaders: [
                ((0, 5), [(1, passes())].into()),
                ((0, 9), [(1, passes()), (2, passes())].into()),
            ]
            .into(),
            regions: vec![],
            inverse_binds: vec![],
        };
        assert_eq!(geometry.complete_shader(&[1, 2]).unwrap().0, (0, 9));
        assert!(geometry.complete_shader(&[1, 3]).is_none());
    }

    #[test]
    fn spawn_record_carries_the_player_model_and_placed_skin_into_each_shader_pass() {
        let passes = [
            Pass {
                part: 5,
                index: 0,
                implementation: 2,
                strip: true,
            },
            Pass {
                part: 5,
                index: 1,
                implementation: 0,
                strip: true,
            },
        ];
        let shoulder = NodeMatrix {
            position: [0.25, 0., 0.6],
            ..NodeMatrix::IDENTITY
        };
        let model = ModelRecord {
            model: 0xe004_0004,
            level: 1,
            shader: 0xe009_0009,
            sections: vec![(7, &passes, vec![NodeMatrix::IDENTITY, shoulder])],
            lighting: None,
        };
        let place = Place {
            at: [3., 4., 5.],
            forward: [0., 1., 0.],
            left: [-1., 0., 0.],
            up: [0., 0., 1.],
        };
        let mut emitted = vec![];
        model.emit(17, place, |item, rows| emitted.push((item, rows.to_vec())));
        assert_eq!(emitted.len(), 2);
        for (index, (item, rows)) in emitted.iter().enumerate() {
            assert_eq!(item.model, model.model);
            assert_eq!(item.owner, LayerOwner::Object(InstanceKey(0xffff_0011)));
            assert_eq!(item.level, 1);
            assert_eq!(
                (item.pass, item.key.implementation),
                (index as u8, passes[index].implementation)
            );
            assert_eq!(
                (
                    item.key.record,
                    item.key.section,
                    item.key.part,
                    item.key.shader
                ),
                (17, 7, 5, model.shader)
            );
            assert!(item.flags.contains(PartFlags::STRIP));
            assert_eq!(
                rows,
                &vec![
                    [0., -1., 0., 3.],
                    [1., 0., 0., 4.],
                    [0., 0., 1., 5.],
                    [0., -1., 0., 3.],
                    [1., 0., 0., 4.25],
                    [0., 0., 1., 5.6]
                ]
            );
        }
    }
}
