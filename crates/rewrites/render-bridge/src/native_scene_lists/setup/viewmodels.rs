//! Build the per-seat arms, weapon and look-down body sections in private record scratch.
use super::*;
use engine::render::light_gather::first_person_items as items;
use frame_scene::{InstanceInput, InstanceKey, ItemKey, SceneBuilder};
use native_render::{object_nodes, objects, object_walk, skip};
use scene_extract::GuestRead;

/// `mounted` holds the first-person models' section node maps: one_frame
/// never fills the guest's geometry cache.
pub(crate) fn append(
    m: &dyn GuestMemory,
    camera: frame_scene::Camera,
    mounted: DisplayGeometry<'_>,
    parts: &items::MountedParts,
    builder: &mut SceneBuilder,
) -> std::result::Result<(), String> {
    extract(m, camera, mounted, parts, builder).map_err(|why| format!("{why:?}"))
}

fn extract(
    m: &dyn GuestMemory,
    camera: frame_scene::Camera,
    mounted: DisplayGeometry<'_>,
    parts: &items::MountedParts,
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
    scratch.set_u32(records::CURRENT_VIS, MAIN_VIS)?;
    Walk { scene, ancestors: Vec::new() }.emit(&mut scratch, &prepared, state, true)?;
    let count = scratch.u32(records::COUNT)?.min(32);
    scratch.set_u32(items::RECORD_COUNT, count)?;
    for i in 0..count {
        scratch.set_u16(items::RECORDS + 2 * i, i as u16)?;
    }
    let selected = items::mounted_records(&scratch, 0, parts)
        .map_err(|_| Refusal::ObjectModel(ObjectModelRefusal::FirstPersonItems))?;
    let mem = crate::native_world::Mem(&mut scratch);
    let mut last = None;
    for (slot, part) in selected.made.into_iter().enumerate() {
        if part.layers & (1 << 3) == 0 {
            crate::gap::once(format_args!(
                "first-person: shader {:#x} layers {:#x} has no layer-3 pass; the part draws nothing",
                part.shader, part.layers
            ));
            continue;
        }
        let address = skip::RENDER_RECORDS + u32::from(part.record) * skip::RENDER_RECORD_SIZE;
        let model = mem.read_u32(address + object_nodes::RECORD_MODEL).ok_or(Refusal::Layout)?;
        let Some(objects::RecordOwner::Object(handle)) = objects::record_owner(&mem, part.record) else {
            return Err(Refusal::Lighting(LightingRefusal::FirstPersonOwner {
                record: part.record,
            }));
        };
        let instance = match last {
            Some((previous, id)) if previous == (model, handle) => id,
            _ => {
                let object = objects::read_object(&mem, handle).ok_or(Refusal::ObjectModel(
                    ObjectModelRefusal::OwnerRead { object: handle },
                ))?;
                let id = builder.push_instance(InstanceInput {
                    key: InstanceKey(handle), model, definition: object.definition,
                    nodes: &object.nodes, sphere: object.sphere, lighting: object.lighting, defaults: object.defaults,
                }).map_err(|_| Refusal::Layout)?;
                last = Some(((model, handle), id));
                id
            }
        };
        let flags = mem.read_u32(address).ok_or(Refusal::Layout)?;
        let key = ItemKey { record: part.record, shader: part.shader,
            section: ((mem.read_u32(address + object_nodes::RECORD_KEY).ok_or(Refusal::Layout)? >> 9) & 0x1ff) as u16,
            part: u8::try_from(part.part).map_err(|_| Refusal::Layout)?, implementation: object_nodes::record_implementation(flags) };
        let section = parts.get(&model).and_then(|sections| sections.get(usize::from(key.section)))
            .ok_or(Refusal::ObjectModel(ObjectModelRefusal::FirstPersonItems))?;
        let (flags, subparts) = object_walk::mounted_layer_part(&mem, 3, address, key, section).map_err(|_| {
            Refusal::ObjectModel(ObjectModelRefusal::FirstPersonLayer {
                record: part.record.into(),
            })
        })?;
        let rows = object_nodes::node_rows(&mem, address)
            .map_err(|_| Refusal::Palette(PaletteRefusal::NodeRows { record: address }))?;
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
    Ok(())
}
