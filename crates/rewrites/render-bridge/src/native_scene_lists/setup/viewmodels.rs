//! Build the per-seat arms, weapon and look-down body sections in private record scratch.
use super::*;
use engine::render::light_gather::first_person_items as items;
use frame_scene::{InstanceInput, InstanceKey, ItemKey, LayerItem, LayerOwner, LayerPass, PartFlags, SceneBuilder};
use native_render::{object_nodes, objects, object_walk, skip};
use scene_extract::GuestRead;

/// The first person's layers besides 3 whose object items its view draws,
/// in the order their stages are pushed: 1 before layer 3 (it writes the
/// depth layer 3's `Equal` tests and the accumulation target it samples),
/// then 8, 20 and 7 after it, as the scene's objects
/// (`native_objects_glue::frame::ITEM_LAYERS`), and last the transparents'
/// 15 of its sorted pass `0x00040870`, where the shield overlays draw.
pub const FIRST_PERSON_ITEM_LAYERS: [u8; 5] = [1, 8, 20, 7, SORTED_LAYER];

/// The render record's flag bit 11: the arms' and weapon's records keep the
/// auxiliary depth (`sections::prepare`, the first-person row's byte `+8`);
/// the look-down body's record does not. Only the former move to the hand.
const MOVED_WITH_GUN: u32 = 1 << 11;

/// Whether the first-person record with render flags `flags` is drawn: the
/// look-down body (a record without bit 11) is not while hand aim holds the
/// rig (`native_render::immersive::rig_active`), as the gun's hand at real
/// arm's length would sit inside the Chief's chest. Flat play draws it.
pub(crate) fn record_drawn(flags: u32, rig_active: bool) -> bool {
    !rig_active || flags & MOVED_WITH_GUN != 0
}

/// One first-person model row (`sections::FIRST_PERSON_MODELS`) as the
/// gun's grip needs it: its owner, whether it moves with the gun (byte `+8`
/// bit 0, the records' bit 11) and its node 0 as the guest posed it, in the
/// world (`+0xc`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ModelRoot {
    pub owner: u32,
    pub moved: bool,
    pub root: frame_scene::NodeMatrix,
}

/// The first person's model rows, up to `sections::MODEL_LIMIT`.
fn model_roots(m: &dyn GuestMemory) -> Result<Vec<ModelRoot>> {
    let count = (m.u16(sections::FIRST_PERSON_COUNT)? as i16).max(0) as u32;
    (0..count.min(sections::MODEL_LIMIT))
        .map(|i| {
            let row = at(sections::FIRST_PERSON_MODELS, i * sections::FIRST_PERSON_STRIDE)?;
            let mut w = [0f32; 13];
            for (k, v) in w.iter_mut().enumerate() {
                *v = m.f32(at(row, 0xc + 4 * k as u32)?)?;
            }
            Ok(ModelRoot {
                owner: m.u32(at(row, 4)?)?,
                moved: m.u8(at(row, 8)?)? & 1 != 0,
                root: frame_scene::NodeMatrix::from_words(&w),
            })
        })
        .collect()
}

/// The right weapon's root, where the gun's grip is
/// (`native_render::hand_pose::retail_grip`): node 0 of a row that moves
/// with the gun and is not the unit's (the arms' row is the unit's, each
/// weapon's its own); with two weapons (dual wield), the one furthest to
/// `camera`'s right. `None` with no weapon row.
pub(crate) fn right_weapon_root(rows: &[ModelRoot], unit: u32, camera: &frame_scene::Camera) -> Option<frame_scene::NodeMatrix> {
    let frame = native_render::hand_pose::camera_frame(camera)?;
    let left_of = |p: [f32; 3]| (0..3).map(|i| (p[i] - camera.position[i]) * frame.left[i]).sum::<f32>();
    rows.iter()
        .filter(|r| r.moved && r.owner != unit && r.owner != NONE && r.root.is_finite())
        .min_by(|a, b| left_of(a.root.position).total_cmp(&left_of(b.root.position)))
        .map(|r| r.root)
}

/// The transparents' layer, drawn at its template's level 0 (`0x00040fbe`).
const SORTED_LAYER: u8 = 15;

/// How many passes model `model` holds of layer `layer` at `level` for a
/// part (`section`, `part`, `shader`): `None` when it holds none, which
/// still takes one item so the plan names why.
pub type LayerPassCount<'a> = &'a dyn Fn(u32, u8, u8, u16, u8, u32) -> Option<usize>;

/// `mounted` holds the first-person models' section node maps: one_frame
/// never fills the guest's geometry cache. Each part draws in layer 3 and
/// takes one item per pass (`passes`) in each of its
/// [`FIRST_PERSON_ITEM_LAYERS`].
pub(crate) fn append(
    m: &dyn GuestMemory,
    camera: frame_scene::Camera,
    mounted: DisplayGeometry<'_>,
    parts: &items::MountedParts,
    passes: LayerPassCount<'_>,
    builder: &mut SceneBuilder,
) -> std::result::Result<(), String> {
    extract(m, camera, mounted, parts, passes, builder).map_err(|why| format!("{why:?}"))
}

/// One part's item of a layer besides 3.
struct Candidate {
    layer: u8,
    handle: u32,
    model: u32,
    key: ItemKey,
    level: u8,
    lighting: Option<frame_scene::Lighting>,
    flags: PartFlags,
    subparts: Option<frame_scene::Subparts>,
    rows: Vec<frame_scene::Row>,
}

/// The owner and lighting pointer of private render record `record`, as the
/// walk that wrote it knew them: the slot's lighting owner and its render-state
/// cache record's `+0x44` (`0x0003ddd0`, which `sections::prepare` checked
/// names the slot's owner). The view model's owner is the first-person unit or
/// its weapon, whose bodies the guest never points at this private record, so
/// the guest's live check (`objects::record_owner`) refuses it; the record's
/// lighting word is not asked to name its owner back.
fn private_owner(written: &[WrittenRecord], record: u16) -> Option<(u32, u32)> {
    written.iter().find(|w| w.record == record).map(|w| (w.owner, w.lighting))
}

fn extract(
    m: &dyn GuestMemory,
    camera: frame_scene::Camera,
    mounted: DisplayGeometry<'_>,
    parts: &items::MountedParts,
    passes: LayerPassCount<'_>,
    builder: &mut SceneBuilder,
) -> Result<()> {
    let owner = m.u32(sections::FIRST_PERSON_OWNER)?;
    let objects = Pool::read(m, ptr(m, OBJECTS)?, 12)?;
    let body = objects.body(m, owner)?;
    let centre = m.vec3(at(body, 0x30)?)?;
    let radius = m.f32(at(body, 0x3c)?)?;
    let depth = camera.depth_of(centre).abs().max(m.f32(MIN_DEPTH)?);
    let height = f32::from(camera.viewport[2]) - f32::from(camera.viewport[0]);
    let pixels = 0.5 * height * camera.projection()[1][1].abs() * radius / depth
        * m.f32(SIZE_FACTOR)? * m.f32(OBJECT_SIZE_SCALE)?;
    let scene = Scene { tags: ptr(m, TAGS)?, objects, frame: m.u32(FRAME)?, vis: MAIN_VIS,
        kind: 0, retry: false, lod: LodDetail::Highest, private: true, geometry: Some(mounted) };
    let state = ObjectState {
        centre, radius, pixels, distance: depth, opacity: u8::MAX, lock_pose: false,
        flags: section_flags(m, MAIN_VIS, scene.tags, 0xf000)?, mode: 1 | 0x208, clip_mask: u16::MAX,
        group: 31, group_cookie: NONE, group_counter: 0, attachment: NONE,
        mirror_alpha: 0., effect_alpha: 0., group_depth: 0., mirror_mode: false,
    };
    let mut scratch = Staged::new(m);
    scratch.set_u32(palette::PALETTE_CURSOR, 0)?;
    let prepared = sections::prepare(&mut scratch, scene, owner, state)?;
    scratch.set_u32(records::COUNT, 0)?;
    scratch.set_u32(records::ATTACHMENT_COUNT, 0)?;
    scratch.set_u32(records::CURRENT_VIS, MAIN_VIS)?;
    let walk = Walk { scene, ancestors: Vec::new(), private_groups: 0, records: Default::default(), overlaid: Default::default() };
    // The shield impact and overshield: the visit draws the arms' model
    // again with each overlay's shader on records with bit 15, before
    // the base records (`Walk::visit`, `0x0004bf8f`..`0x0004c032`).
    for overlay in prepared.variant_overlays.iter().flatten() {
        let pass = ObjectState {
            flags: state.flags | 0x8000,
            attachment: overlay.attachment,
            effect_alpha: overlay.alpha,
            ..state
        };
        walk.emit(&mut scratch, &prepared, pass, false)?;
    }
    walk.emit(&mut scratch, &prepared, state, true)?;
    let written = walk.records.take();
    let count = scratch.u32(records::COUNT)?.min(32);
    scratch.set_u32(items::RECORD_COUNT, count)?;
    for i in 0..count {
        scratch.set_u16(items::RECORDS + 2 * i, i as u16)?;
    }
    let selected = items::mounted_records(&scratch, 0, parts)
        .map_err(|_| Refusal::ObjectModel(ObjectModelRefusal::FirstPersonItems))?;
    let mem = crate::native_world::Mem(&mut scratch);
    // The gun at the right hand (`native_render::hand_pose`): the arms'
    // and weapon's nodes and rows move rigidly before any layer item copies
    // them, so layers 1 and 3 keep their rows bit-equal. The look-down body
    // (a record without bit 11) stays on the unit. The right weapon's root
    // is what lands on the controller's grip.
    let weapon_root = model_roots(m).ok().and_then(|rows| right_weapon_root(&rows, owner, &camera));
    let gun = native_render::hand_pose::current(&camera, weapon_root.as_ref());
    let hand_aim_live = native_render::immersive::rig_active();
    let mut last = None;
    // `vr.rig {bones: true}` asked for these instances (`native_render::rig_probe`).
    let probing = native_render::rig_probe::armed();
    let mut probe = Vec::new();
    let mut candidates = Vec::new();
    // The shaders each object's parts draw with: the names their animated
    // properties read are the object's function values
    // (`functions::give`).
    let mut shaders: std::collections::HashMap<u32, Vec<u32>> = std::collections::HashMap::new();
    for part in &selected.made {
        if let Some((handle, _)) = private_owner(&written, part.record) {
            shaders.entry(handle).or_default().push(part.shader);
        }
    }
    for (slot, part) in selected.made.into_iter().enumerate() {
        // A shield overlay's part draws in layer 15 alone.
        let drawn = FIRST_PERSON_ITEM_LAYERS.iter().any(|&l| part.layers & (1 << l) != 0);
        if part.layers & (1 << 3) == 0 && !drawn {
            crate::gap::once(format_args!(
                "first-person: shader {:#x} layers {:#x} has no layer-3 or item layer pass; the part draws nothing",
                part.shader, part.layers
            ));
            continue;
        }
        let address = skip::RENDER_RECORDS + u32::from(part.record) * skip::RENDER_RECORD_SIZE;
        let model = mem.read_u32(address + object_nodes::RECORD_MODEL).ok_or(Refusal::Layout)?;
        let Some((handle, record_lighting)) = private_owner(&written, part.record) else {
            return Err(Refusal::Lighting(LightingRefusal::FirstPersonOwner {
                record: part.record,
            }));
        };
        let flags = mem.read_u32(address).ok_or(Refusal::Layout)?;
        if !record_drawn(flags, hand_aim_live) {
            continue;
        }
        let at_hand = gun.filter(|_| flags & MOVED_WITH_GUN != 0);
        let (instance, lighting) = match last {
            Some((previous, id, lighting)) if previous == (model, handle) => (id, lighting),
            _ => {
                let mut object = objects::read_object(&mem, handle).ok_or(Refusal::ObjectModel(
                    ObjectModelRefusal::OwnerRead { object: handle },
                ))?;
                // The lighting the view model's own setup refreshed in the
                // private record (`sections::prepare`), not the guest's copy
                // the owner's cache handle names: as the display path reads
                // its records' (`setup::display`).
                object.lighting = Some(
                    <frame_scene::Lighting as scene_extract::layout::object_lighting::LightingRead>::read(&mem, record_lighting)
                        .ok_or(Refusal::Lighting(LightingRefusal::LightingRead { lighting: record_lighting, owner: handle }))?,
                );
                if let (Some(lighting), Some(of)) = (object.lighting.as_mut(), shaders.get(&handle)) {
                    super::functions::give(m, scene.tags, of, lighting);
                }
                if let Some(x) = &at_hand {
                    native_render::hand_pose::apply_nodes(x, &mut object.nodes);
                }
                if probing {
                    probe.push(native_render::rig_probe::Instance {
                        object: handle,
                        definition: object.definition,
                        at_hand: at_hand.is_some(),
                        sphere: object.sphere,
                        nodes: object.nodes.clone(),
                    });
                }
                let id = builder.push_instance(InstanceInput {
                    key: InstanceKey(handle), model, definition: object.definition,
                    nodes: &object.nodes, sphere: object.sphere, lighting: object.lighting, defaults: object.defaults,
                }).map_err(|_| Refusal::Layout)?;
                last = Some(((model, handle), id, object.lighting));
                (id, object.lighting)
            }
        };
        let key = ItemKey { record: part.record, shader: part.shader,
            section: ((mem.read_u32(address + object_nodes::RECORD_KEY).ok_or(Refusal::Layout)? >> 9) & 0x1ff) as u16,
            part: u8::try_from(part.part).map_err(|_| Refusal::Layout)?, implementation: object_nodes::record_implementation(flags) };
        let section = parts.get(&model).and_then(|sections| sections.get(usize::from(key.section)))
            .ok_or(Refusal::ObjectModel(ObjectModelRefusal::FirstPersonItems))?;
        let mut rows = object_nodes::node_rows(&mem, address)
            .map_err(|_| Refusal::Palette(PaletteRefusal::NodeRows { record: address }))?;
        if let Some(x) = &at_hand {
            native_render::hand_pose::apply_rows(x, &mut rows);
        }
        if part.layers & (1 << 3) != 0 {
            let (flags, subparts) = object_walk::mounted_layer_part(&mem, 3, address, key, section).map_err(|_| {
                Refusal::ObjectModel(ObjectModelRefusal::FirstPersonLayer {
                    record: part.record.into(),
                })
            })?;
            let emissions = match &subparts {
                Some(chosen) => Some(
                    object_walk::mounted_emissions(chosen, &section.subparts, flags.contains(frame_scene::PartFlags::STRIP))
                        .map_err(|_| Refusal::Layout)?,
                ),
                None => None,
            };
            builder.push_part_emitted(instance, slot as u32, key, 3, flags, subparts, emissions, &rows)
                .map_err(|_| Refusal::Layout)?;
        }
        for layer in FIRST_PERSON_ITEM_LAYERS {
            if part.layers & (1 << layer) == 0 {
                continue;
            }
            // A layer item that does not read is a gap: it draws nothing,
            // and the part's layer 3 and other layers still draw.
            let (flags, subparts) = match object_walk::mounted_layer_part(&mem, layer, address, key, section) {
                Ok(read) => read,
                Err(why) => {
                    crate::gap::once(format_args!(
                        "first-person: shader {:#x} layer {layer} item does not read ({why:?}); it draws nothing",
                        part.shader
                    ));
                    continue;
                }
            };
            // A record with bit 11 keeps `AUX_DEPTH`: the view holds the
            // toggle's rows and clip (`View::aux_depth`), and layer 3's
            // parts take them too (`native_first_person_glue`), so layer
            // 3's `Equal` test meets layer 1's depth.
            let level = if layer == SORTED_LAYER { 0 } else { u8::try_from(part.level).map_err(|_| Refusal::Layout)? };
            candidates.push(Candidate { layer, handle, model, key, level, lighting, flags, subparts, rows: rows.clone() });
        }
    }
    if probing {
        native_render::rig_probe::fill(probe);
    }
    let inputs = crate::native_layers::layer_inputs(m);
    for layer in FIRST_PERSON_ITEM_LAYERS {
        let of_layer: Vec<&Candidate> = candidates.iter().filter(|c| c.layer == layer).collect();
        if of_layer.is_empty() {
            continue;
        }
        builder.push_layer(LayerPass { layer, stencil_off: true, texaccum: true, items: 0..0, remainder: 0, inputs })
            .map_err(|_| Refusal::Layout)?;
        for (slot, c) in of_layer.into_iter().enumerate() {
            let count = passes(c.model, layer, c.level, c.key.section, c.key.part, c.key.shader).unwrap_or(1);
            for pass in 0..count {
                builder.push_layer_item(LayerItem {
                    slot: slot as u32,
                    owner: LayerOwner::Object(InstanceKey(c.handle)),
                    key: c.key,
                    level: c.level,
                    pass: u8::try_from(pass).map_err(|_| Refusal::Layout)?,
                    model: c.model,
                    rows: 0..0,
                    lighting: c.lighting,
                    flags: c.flags,
                    subparts: c.subparts.clone(),
                    refusal: None,
                    prt: None,
                }, &c.rows).map_err(|_| Refusal::Layout)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_look_down_body_is_not_drawn_while_hand_aim_holds_the_rig() {
        assert!(record_drawn(0, false), "flat play keeps the body");
        assert!(record_drawn(MOVED_WITH_GUN, false));
        assert!(!record_drawn(0x0f, true), "no bit 11 is the body: hidden with hand aim");
        assert!(record_drawn(MOVED_WITH_GUN | 0x0f, true), "the arms and weapon stay");
    }

    fn row(owner: u32, moved: bool, position: [f32; 3]) -> ModelRoot {
        ModelRoot { owner, moved, root: frame_scene::NodeMatrix { position, ..frame_scene::NodeMatrix::IDENTITY } }
    }

    #[test]
    fn the_grip_is_the_right_weapons_root_not_the_arms_or_body() {
        const UNIT: u32 = 0xe001_0001;
        let camera = frame_scene::Camera {
            position: [0.0, 0.0, 1.0], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0],
            fov: 1.0, projection_xy: None, viewport: [0, 0, 640, 480], near: 0.01, far: 512.0,
        };
        let arms = row(UNIT, true, [0.0, 0.0, 0.9]);
        let body = row(UNIT, false, [0.0, 0.0, 0.5]);
        let right = row(0xe002_0002, true, [0.15, -0.06, 0.92]);
        let left = row(0xe003_0003, true, [0.15, 0.06, 0.92]);
        let at = |rows: &[ModelRoot]| right_weapon_root(rows, UNIT, &camera).map(|r| r.position);
        assert_eq!(at(&[arms, right, body]), Some(right.root.position));
        assert_eq!(at(&[arms, left, right, body]), Some(right.root.position), "dual wield: the right-hand gun");
        assert_eq!(at(&[arms, body]), None, "no weapon: the camera's grip stands in");
        assert_eq!(at(&[arms, row(0xe002_0002, false, [0.1, 0.0, 1.0])]), None, "a row that stays on the unit");
    }
}
