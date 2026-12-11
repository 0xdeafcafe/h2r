//! Guest memory to a view (docs/engine/frame-scene/frame-scene.md, section 4.3):
//! slice 1 extracts the camera, the visible clusters and the world state
//! at a view's base layer 3, and the objects at the object walk, from the
//! same reads the stages made there before; slice 3 the items of the
//! world layers' and the first person's layer draws when each runs
//! ([`layer`]). What extraction cannot read is a remainder: the guest
//! still draws it, and it is not in the scene.

use frame_scene::{
    BuildError, Camera, InstanceInput, InstanceKey, LayerItem, LayerOwner, LayerPass, Owner, PartFlags, Row, SceneBuilder,
    WorldState,
};

use crate::GuestRead;
use crate::layout::aux_depth;
use crate::layout::structure_parameters;
use crate::layout::camera::{self, RENDER_CAMERA};
use crate::layout::layer_inputs;
use crate::layout::object_nodes::{RECORD_KEY, texaccum_bound};
use crate::layout::object_walk::Entry;
use crate::layout::objects::{RECORD_MODEL, RecordOwner, item_key, read_object, record_owner, record_rows};
use crate::layout::skip::{
    CURRENT_LIST, ITEM_SIZE, MAX_ITEMS, RENDER_RECORD_SIZE, RENDER_RECORDS, STENCIL_OFF_FLAGS, is_structure_item,
    structure_part,
};

/// The view's camera: the render camera record, as the world and object
/// stages read it at layer 3.
pub fn camera(mem: &dyn GuestRead) -> Option<Camera> {
    camera::read(mem, RENDER_CAMERA)
}

/// The world state the typed stages read for the view.
pub fn world(mem: &dyn GuestRead) -> WorldState {
    WorldState { texaccum: texaccum_bound(mem) }
}

/// Visibility records produced by the guest's main camera gather. The
/// portal flood writes cluster ordinals at 0x00173130. The structure
/// gather filters those to the IDs consumed by 0x00133390, and the object
/// gather `0x00132220` (with the view's player unit appended by
/// `0x0003f33c`) fills the object list. A light view has separate lists and
/// must never be attributed to the camera. The source is the guest's; the
/// scene step puts the Rust sets in their place whenever the Rust
/// computation holds, keeping these when it declines
/// ([`crate::visibility`]).
pub fn cluster_gather(mem: &dyn GuestRead) -> Option<frame_scene::scene::ClusterGather> {
    use engine::render_loop::occlusion::guest::{LIST_COUNT, LIST_HANDLES, MAIN_VIS, VIS_KIND, VIS_OBJECTS};

    const ACTIVE_VIS: u32 = 0x004c_0b80;
    const CLIP_MODE: u32 = 0x2a7c;
    const STRUCTURE_LIST: u32 = 0xc;
    const REGION_COUNT: u32 = 0xa6c;
    const REGION_IDS: u32 = 0xa6e;
    const REGION_STRIDE: u32 = 0x1a;

    fn ids(count: u32, mut read: impl FnMut(u32) -> Option<u32>) -> Option<Vec<u16>> {
        const MAX_CLUSTERS: u32 = 512;
        if count > MAX_CLUSTERS {
            return None;
        }
        (0..count)
            .map(|i| read(i).filter(|&id| id < MAX_CLUSTERS).map(|id| id as u16))
            .collect()
    }

    let half = |at: u32| mem.read_u32(at & !3).map(|v| (v >> ((at & 2) * 8)) & 0xffff);
    let ptr = |at| mem.read_u32(at).filter(|&p| p != 0);
    if ptr(ACTIVE_VIS)? != MAIN_VIS || mem.read_u32(MAIN_VIS + VIS_KIND)? != 0 {
        return None;
    }
    let mode = mem.read_u32(MAIN_VIS + CLIP_MODE)?;
    if mode > 2 {
        return None;
    }
    let regions = ptr(MAIN_VIS)?;
    let visible = ids(half(regions.checked_add(REGION_COUNT)?)?, |i| {
        half(regions.checked_add(REGION_IDS + REGION_STRIDE * i)?)
    })?;
    let list = ptr(MAIN_VIS + STRUCTURE_LIST)?;
    let count = half(list.checked_add(LIST_COUNT)?)?;
    if count > mem.read_u32(list)? {
        return None;
    }
    let structure = if count == 0 {
        Vec::new()
    } else {
        let handles = ptr(list.checked_add(LIST_HANDLES)?)?;
        ids(count, |i| mem.read_u32(handles.checked_add(4 * i)?))?
    };
    let list = ptr(MAIN_VIS + VIS_OBJECTS)?;
    let count = half(list.checked_add(LIST_COUNT)?)?;
    if count > mem.read_u32(list)? {
        return None;
    }
    let objects = if count == 0 {
        Vec::new()
    } else {
        let handles = ptr(list.checked_add(LIST_HANDLES)?)?;
        (0..count).map(|i| mem.read_u32(handles.checked_add(4 * i)?)).collect::<Option<Vec<u32>>>()?
    };
    Some(frame_scene::scene::ClusterGather {
        mode,
        visible,
        structure,
        objects,
        source: frame_scene::VisibilitySource::Guest,
        start: None, eye_outside: false, total_clusters: 0,
    })
}

/// The clusters the current list's `layer` items draw, each once, in the
/// list's order: the clusters the guest found visible for the view.
/// Instanced-geometry placements are not clusters and are left out.
/// `None` when the list does not read.
pub fn layer_clusters(mem: &dyn GuestRead, layer: u32) -> Option<Vec<u16>> {
    let (items, first, end) = current_list(mem)?;
    if layer >= 32 {
        return None;
    }
    let bit = 1u32 << layer;
    let mut out: Vec<u16> = Vec::new();
    for i in first..end {
        let item = items.checked_add(ITEM_SIZE.checked_mul(i)?)?;
        if mem.read_u32(item.checked_add(0x10)?)? & bit == 0 {
            continue;
        }
        if is_structure_item(mem, item) == Some(true)
            && let Some((Owner::Cluster(c), _)) = structure_part(mem, item)
            && let Ok(c) = u16::try_from(c)
            && !out.contains(&c)
        {
            out.push(c);
        }
    }
    Some(out)
}

/// The structure parts the current list's `layer` items draw at a shader
/// level past the first, in the list's order: the item's level byte
/// (`+0x15`), which the part walk takes from the shader's level table by
/// the part's projected size (`0x0001bf50`). `None` when the list does
/// not read.
pub fn layer_levels(mem: &dyn GuestRead, layer: u32) -> Option<Vec<frame_scene::StructureLevel>> {
    let (items, first, end) = current_list(mem)?;
    if layer >= 32 {
        return None;
    }
    let bit = 1u32 << layer;
    let mut out = Vec::new();
    for i in first..end {
        let item = items.checked_add(ITEM_SIZE.checked_mul(i)?)?;
        if mem.read_u32(item.checked_add(0x10)?)? & bit == 0 {
            continue;
        }
        if is_structure_item(mem, item) != Some(true) {
            continue;
        }
        let level = mem.read_u32(item.checked_add(0x14)?)?.to_le_bytes()[1];
        if level == 0 {
            continue;
        }
        if let Some((owner, part)) = structure_part(mem, item) {
            out.push(frame_scene::StructureLevel { owner, part, level });
        }
    }
    Some(out)
}

/// The current list's items: its items' base, the first and the end.
fn current_list(mem: &dyn GuestRead) -> Option<(u32, u32, u32)> {
    let list = mem.read_u32(CURRENT_LIST)?;
    if list == 0 {
        return None;
    }
    let count = mem.read_u32(list.checked_add(4)?)?;
    let first = mem.read_u32(list.checked_add(0xc)?)?;
    let items = mem.read_u32(list.checked_add(0x14)?)?;
    Some((items, first, count.min(first.saturating_add(MAX_ITEMS))))
}

/// What [`layer`] put in the view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layer {
    pub items: u32,
    /// Items left to the guest: another build callback, or a record, an
    /// owner or rows that do not read.
    pub remainder: u32,
}

/// The current list's `layer` items into a new layer draw of the open
/// view, in the list's order: each geometry item with its key, owner and
/// model; an object's with its palette rows ([`record_rows`]) and, with
/// `lighting`, its owner's lighting. The draw takes the material inputs
/// that hold at its begin ([`layer_inputs::read`]). `Ok(None)`, nothing
/// written, when the list does not read.
pub fn layer(mem: &dyn GuestRead, layer: u8, lighting: bool, builder: &mut SceneBuilder) -> Result<Option<Layer>, BuildError> {
    let Some((items, first, end)) = current_list(mem) else {
        return Ok(None);
    };
    if layer >= 32 {
        return Ok(None);
    }
    builder.push_layer(LayerPass {
        layer,
        stencil_off: mem.read_u32(STENCIL_OFF_FLAGS).is_some_and(|f| f & 0x00ff_ff00 != 0),
        texaccum: texaccum_bound(mem),
        items: 0..0,
        remainder: 0,
        inputs: layer_inputs::read(mem),
    })?;
    let bit = 1u32 << layer;
    let mut out = Layer::default();
    // Whether the view holds what the auxiliary state toggle sets, once
    // an item toggles it.
    let mut aux = false;
    // Whether the view holds the structure parameters a flagged shader's
    // prologue uploads, once an item uploads them.
    let mut structure: Option<bool> = None;
    for slot in first..end {
        let Some(item) = ITEM_SIZE.checked_mul(slot).and_then(|o| items.checked_add(o)) else {
            break;
        };
        match mem.read_u32(item.saturating_add(0x10)) {
            Some(mask) if mask & bit == 0 => continue,
            Some(_) => {}
            None => {
                out.remainder += 1;
                continue;
            }
        }
        match layer_item(mem, layer, item, slot, lighting) {
            Some((mut entry, rows)) => {
                // A toggling item's draw takes the view's rows and clip
                // on; `layer_part` named a cause when they do not read.
                if !aux && entry.refusal.is_none() && entry.flags.contains(PartFlags::AUX_DEPTH) {
                    if let Some(a) = aux_depth::read(mem) {
                        builder.set_aux_depth(a)?;
                    }
                    aux = true;
                }
                // A flagged shader's prologue uploads the structure's
                // parameter block: the view takes what it sets, once;
                // when that does not compute, such items keep the guest's
                // draw.
                if entry.refusal.is_none() && entry.flags.contains(PartFlags::STRUCTURE_PARAMETERS) {
                    if structure.is_none() {
                        let read = structure_parameters::read(mem);
                        if let Some(p) = read {
                            builder.set_structure_parameters(p)?;
                        }
                        structure = Some(read.is_some());
                    }
                    if structure == Some(false) {
                        entry.refusal = Some(frame_scene::LayerObjectRefusal::ShaderFlag);
                    }
                }
                builder.push_layer_item(entry, &rows)?;
                out.items += 1;
            }
            None => out.remainder += 1,
        }
    }
    builder.add_layer_remainder(out.remainder)?;
    Ok(Some(out))
}

/// One geometry item of a layer list; `None` for another build callback
/// or what does not read. An object item carries what its record makes
/// the draw do, or the named cause the scene cannot reproduce it
/// ([`crate::layout::object_walk::layer_part`]; layer 3's parts are the
/// object walk's).
fn layer_item(mem: &dyn GuestRead, layer: u8, item: u32, slot: u32, lighting: bool) -> Option<(LayerItem, Vec<Row>)> {
    let mut key = item_key(mem, item)?;
    // The part the draw takes is its argument's low byte (`+0xc`): the
    // geometry draw indexes the section's parts by it (`0x0004d1d8`, 0x48
    // bytes a part), as the build `0x0004cbf0` does
    // (`render_bridge::native_world::scene_build`). The record key's bits
    // 0..3 are an argument of their own, not the item's part.
    key.part = mem.read_u32(item + 0xc)? as u8;
    // The pass within the layer (`+0x14`) and the shader level (`+0x15`)
    // the draw sets up (`0x0003bc7b`..`0x0003bc8d` into `0x00016b90`).
    let [pass, level, ..] = mem.read_u32(item + 0x14)?.to_le_bytes();
    let at = RENDER_RECORDS + RENDER_RECORD_SIZE * u32::from(key.record);
    let model = mem.read_u32(at + RECORD_MODEL)?;
    let mut flags = PartFlags::NONE;
    let mut subparts = None;
    let mut refusal = None;
    let mut prt = None;
    let (owner, rows, lit) = match record_owner(mem, key.record)? {
        RecordOwner::World => {
            let packed = mem.read_u32(at + RECORD_KEY)?;
            let owner = if mem.read_u32(at)? & (1 << 12) == 0 {
                LayerOwner::Cluster(((packed >> 9) & 0x1ff) as u16)
            } else {
                LayerOwner::Placement(((packed >> 18) & 0x7ff) as u16)
            };
            (owner, Vec::new(), None)
        }
        RecordOwner::Object(handle) => {
            let rows = record_rows(mem, key.record).ok()?;
            let lit = if lighting { read_object(mem, handle)?.lighting } else { None };
            let part = crate::layout::object_walk::layer_part(mem, layer, item, at, key);
            // Layer 5 adds the model's PRT stream (`layout::prt`); the
            // part's checks first, since the draw takes it only for a
            // shader without flag bit 0 (`0x0004d237`).
            let part = part.and_then(|p| match layer {
                5 if !p.0.contains(PartFlags::SHADER_FLAG) => crate::layout::prt::read(mem, at).map(|s| (p, s)),
                _ => Ok((p, None)),
            });
            match part {
                Ok(((f, s), p)) => (flags, subparts, prt) = (f, s, p),
                Err(why) => refusal = Some(why),
            }
            (LayerOwner::Object(InstanceKey(handle)), rows, lit)
        }
        RecordOwner::Unresolved => return None,
    };
    Some((LayerItem { slot, key, level, pass, owner, model, rows: 0..0, lighting: lit, flags, subparts, refusal, prt }, rows))
}

/// What [`objects`] put in the view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Objects {
    pub instances: u32,
    pub parts: u32,
    /// Object items left to the guest: no part the walk can draw, an
    /// object that does not read, or rows that do not read.
    pub remainder: u32,
}

/// The objects of a sorted layer-3 walk (`entries`, indexed by slot) into
/// the builder's open view: one instance per object that reads, in the
/// order its first item comes, with its parts in slot order and each
/// part's palette rows. The model is the first part's render model. At
/// the first part with [`PartFlags::AUX_DEPTH`] the view takes what the
/// auxiliary state toggle sets ([`aux_depth::read`]); when that does not
/// read, such parts are a remainder.
pub fn objects(mem: &dyn GuestRead, entries: &[Entry], builder: &mut SceneBuilder) -> Result<Objects, BuildError> {
    // Objects in first-item order, each with its items' slots.
    let mut order: Vec<(u32, Vec<usize>)> = Vec::new();
    for (slot, e) in entries.iter().enumerate() {
        if let Entry::Object { handle, .. } = *e {
            match order.iter_mut().find(|(h, _)| *h == handle) {
                Some((_, slots)) => slots.push(slot),
                None => order.push((handle, vec![slot])),
            }
        }
    }
    let mut out = Objects::default();
    // Whether the view's auxiliary depth is set, once asked.
    let mut aux = None;
    // Whether the view's structure parameters are set, once asked.
    let mut structure = None;
    for (handle, slots) in order {
        let Some(frame) = read_object(mem, handle) else {
            out.remainder += slots.len() as u32;
            continue;
        };
        let model = slots
            .iter()
            .find_map(|&s| match &entries[s] {
                Entry::Object { part: Some(p), .. } => Some(p.mode),
                _ => None,
            })
            .unwrap_or(u32::MAX);
        let instance = builder.push_instance(InstanceInput {
            key: InstanceKey(handle),
            definition: frame.definition,
            model,
            nodes: &frame.nodes,
            sphere: frame.sphere,
            lighting: frame.lighting,
            defaults: frame.defaults,
        })?;
        out.instances += 1;
        for slot in slots {
            let Entry::Object { part: Some(part), .. } = &entries[slot] else {
                out.remainder += 1;
                continue;
            };
            let Some(rows) = part.rows(mem) else {
                out.remainder += 1;
                continue;
            };
            if part.flags.contains(PartFlags::AUX_DEPTH) {
                if aux.is_none() {
                    let read = aux_depth::read(mem);
                    if let Some(a) = read {
                        builder.set_aux_depth(a)?;
                    }
                    aux = Some(read.is_some());
                }
                if aux == Some(false) {
                    out.remainder += 1;
                    continue;
                }
            }
            if part.flags.contains(PartFlags::STRUCTURE_PARAMETERS) {
                if structure.is_none() {
                    let read = structure_parameters::read(mem);
                    if let Some(p) = read {
                        builder.set_structure_parameters(p)?;
                    }
                    structure = Some(read.is_some());
                }
                if structure == Some(false) {
                    out.remainder += 1;
                    continue;
                }
            }
            builder.push_part_emitted(instance, slot as u32, part.key, 3, part.flags, part.subparts.clone(), part.emissions.clone(), &rows)?;
            out.parts += 1;
        }
    }
    builder.add_remainder(out.remainder)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use frame_scene::{ItemKey, NODE_MATRIX_SIZE, PartFlags, SceneId, Stamp, Subparts, ViewKey, ViewKind};

    use super::*;
    use crate::layout::object_nodes::{RECORD_MATRIX, RECORD_NODES};
    use crate::layout::object_walk::Part;
    use crate::layout::skip::{GEOMETRY_BUILD, RENDER_RECORD_SIZE, RENDER_RECORDS};
    use crate::testing::{Mem, camera_record, lighting, object, record};

    const LIST: u32 = 0x004c_1a48;
    const ITEMS: u32 = 0x0060_0000;
    const MATRIX: u32 = 0x0068_0000;

    fn key(record: u16, part: u8) -> ItemKey {
        ItemKey { record, shader: 0xe000_0010, section: 0, part, implementation: 0 }
    }

    fn part(record: u16, slot: u8) -> Part {
        Part {
            key: key(record, slot),
            mode: 0xe100_0000 | u32::from(record),
            program: 0,
            vertex_shader: 0,
            geometry_class: 0,
            node_influences: 0,
            triangle_list: true,
            first_index: 0,
            index_count: 3,
            flags: PartFlags::NONE,
            subparts: None,
            emissions: None,
        }
    }

    /// Render record `record` lit by `lighting` whose draw uploads its
    /// single matrix, the 13 words of a node matrix (scale, then forward,
    /// left, up, position): `x, x+1, …`.
    fn object_record(m: &mut Mem, record: u32, lighting: Option<u32>, x: f32) {
        crate::testing::record(m, record, lighting);
        let at = RENDER_RECORDS + RENDER_RECORD_SIZE * record;
        let matrix = MATRIX + 0x40 * record;
        m.w(at + RECORD_MATRIX, matrix);
        m.w(at + RECORD_NODES, u32::MAX);
        for i in 0..NODE_MATRIX_SIZE as u32 / 4 {
            m.f(matrix + 4 * i, x + i as f32);
        }
    }

    fn view(b: &mut SceneBuilder, m: &Mem) {
        b.begin(SceneId::default());
        b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera(m).unwrap()).unwrap();
    }

    #[test]
    fn main_gather_preserves_cluster_ids_before_structure_and_layer_selection() {
        use engine::render_loop::occlusion::guest::{MAIN_VIS, VIS_KIND};
        let mut m = Mem::default();
        let (regions, list, handles) = (0x1000, 0x3000, 0x3400);
        m.w(0x004c_0b80, MAIN_VIS);
        m.w(MAIN_VIS + VIS_KIND, 0);
        m.w(MAIN_VIS + 0x2a7c, 0);
        m.w(MAIN_VIS, regions);
        // The first ID is packed in the high half next to the count;
        // the next is aligned because the visible row stride is 26 bytes.
        m.w(regions + 0xa6c, (103 << 16) | 2);
        m.w(regions + 0xa88, 9);
        m.w(MAIN_VIS + 0xc, list);
        m.w(list, 512);
        m.w(list + 4, 1);
        m.w(list + 0xc, handles);
        m.w(handles, 9);
        let (objects, object_handles) = (0x3800, 0x3c00);
        m.w(MAIN_VIS + 0x14, objects);
        m.w(objects, 64);
        m.w(objects + 4, 2);
        m.w(objects + 0xc, object_handles);
        m.w(object_handles, 0x0005_0002);
        m.w(object_handles + 4, 0x0006_0001);
        let gather = cluster_gather(&m).unwrap();
        assert_eq!(gather.visible, [103, 9]);
        assert_eq!(gather.structure, [9]);
        assert_eq!(gather.objects, [0x0005_0002, 0x0006_0001]);
        assert_eq!(gather.source, frame_scene::VisibilitySource::Guest);

        m.w(list + 4, 0);
        assert!(cluster_gather(&m).unwrap().structure.is_empty());
        m.w(list + 4, 513);
        assert!(cluster_gather(&m).is_none());
        m.w(list + 4, 1);
        m.w(0x004c_0b80, MAIN_VIS + 8);
        assert!(cluster_gather(&m).is_none(), "another view owns the active gather");
    }

    #[test]
    fn a_synthetic_view_extracts_its_camera_instances_parts_and_rows() {
        let mut m = Mem::default();
        camera_record(&mut m, RENDER_CAMERA);
        let a = object(&mut m, 1, 0xe000_0100, 3);
        let c = object(&mut m, 2, 0xe000_0200, 1);
        object_record(&mut m, 4, Some(lighting(8)), 10.0);
        object_record(&mut m, 5, Some(lighting(8)), 20.0);
        object_record(&mut m, 6, Some(lighting(9)), 30.0);
        // Slots: A, other, B, A (A's parts not next to each other).
        let entries = [
            Entry::Object { handle: a, part: Some(part(4, 0)) },
            Entry::Other,
            Entry::Object { handle: c, part: Some(part(6, 2)) },
            Entry::Object { handle: a, part: Some(part(5, 3)) },
            Entry::Excluded,
        ];
        let mut b = SceneBuilder::default();
        view(&mut b, &m);
        let got = objects(&m, &entries, &mut b).unwrap();
        assert_eq!(got, Objects { instances: 2, parts: 3, remainder: 0 });
        let s = b.seal(Stamp::default()).unwrap();
        s.check().unwrap();
        let v = &s.views[0];
        assert_eq!(v.camera.position, [1.0, 2.0, 3.0]);
        let instances = s.instances_of(v);
        assert_eq!(instances.iter().map(|i| i.key).collect::<Vec<_>>(), [InstanceKey(a), InstanceKey(c)]);
        assert_eq!(instances[0].definition, 0xe000_0100);
        assert_eq!(instances[0].model, 0xe100_0004, "the first part's render model");
        assert_eq!(s.nodes_of(&instances[0]).len(), 3);
        assert_eq!(s.nodes_of(&instances[0])[2].position, [2.0, 0.0, 0.0]);
        assert!(instances[0].defaults.is_none(), "no defaults in this memory");
        let slots: Vec<u32> = s.parts_of(&instances[0]).iter().map(|p| p.slot).collect();
        assert_eq!(slots, [0, 3]);
        let (owner, p) = s.part_at(v, 3).unwrap();
        assert_eq!(owner.key, InstanceKey(a));
        assert_eq!(p.key, key(5, 3));
        // The single matrix transposed into three rows, without its scale.
        let rows = s.rows_of(p);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0][3], 20.0 + 10.0, "row 0 ends with the position's x");
        let (owner, p) = s.part_at(v, 2).unwrap();
        assert_eq!((owner.key, p.key.part), (InstanceKey(c), 2));
        assert!(s.part_at(v, 1).is_none() && s.part_at(v, 4).is_none());
    }

    #[test]
    fn a_marked_or_strip_part_is_in_the_scene_with_its_flags() {
        let mut m = Mem::default();
        camera_record(&mut m, RENDER_CAMERA);
        let a = object(&mut m, 1, 0xe000_0100, 1);
        object_record(&mut m, 4, Some(lighting(8)), 10.0);
        object_record(&mut m, 5, Some(lighting(8)), 20.0);
        let marked = Part { flags: PartFlags::STENCIL_MARK, ..part(4, 0) };
        let strip = Part { flags: PartFlags::STRIP, triangle_list: false, ..part(5, 1) };
        let entries = [
            Entry::Object { handle: a, part: Some(marked) },
            Entry::Object { handle: a, part: Some(strip) },
        ];
        let mut b = SceneBuilder::default();
        view(&mut b, &m);
        let got = objects(&m, &entries, &mut b).unwrap();
        assert_eq!(got, Objects { instances: 1, parts: 2, remainder: 0 });
        let s = b.seal(Stamp::default()).unwrap();
        let v = &s.views[0];
        assert_eq!(s.part_at(v, 0).unwrap().1.flags, PartFlags::STENCIL_MARK);
        assert_eq!(s.part_at(v, 1).unwrap().1.flags, PartFlags::STRIP);
        assert_eq!(v.remainder, 0, "neither is left to the guest");
    }

    #[test]
    fn an_auxiliary_depth_part_is_in_the_scene_and_its_view_has_what_the_toggle_sets() {
        use crate::layout::aux_depth::{AUX_SCALE, CLIP_FAR, CLIP_NEAR, ONE, SCALE_DENOMINATOR, SCALE_NUMERATOR, VIEW};
        let mut m = Mem::default();
        camera_record(&mut m, RENDER_CAMERA);
        let a = object(&mut m, 1, 0xe000_0100, 1);
        object_record(&mut m, 4, Some(lighting(8)), 10.0);
        object_record(&mut m, 5, Some(lighting(8)), 20.0);
        let aux = Part { flags: PartFlags::AUX_DEPTH, ..part(4, 0) };
        let plain = part(5, 1);
        let entries = [Entry::Object { handle: a, part: Some(aux) }, Entry::Object { handle: a, part: Some(plain) }];
        // What the toggle reads does not read: the part is left to the guest.
        let mut b = SceneBuilder::default();
        view(&mut b, &m);
        assert_eq!(objects(&m, &entries, &mut b).unwrap(), Objects { instances: 1, parts: 1, remainder: 1 });
        assert_eq!(b.seal(Stamp::default()).unwrap().views[0].aux_depth, None);
        for (at, x) in [(AUX_SCALE, 0.5), (ONE, 1.0), (CLIP_NEAR, 2.0), (CLIP_FAR, 900.0), (SCALE_NUMERATOR, 1.0), (SCALE_DENOMINATOR, 1.0)] {
            m.f(at, x);
        }
        for k in 0..12 {
            m.f(VIEW + 4 + 4 * k, 1.0);
        }
        for k in 0..16 {
            m.f(VIEW + 0x78 + 4 * k, 1.0);
        }
        let mut b = SceneBuilder::default();
        view(&mut b, &m);
        assert_eq!(objects(&m, &entries, &mut b).unwrap(), Objects { instances: 1, parts: 2, remainder: 0 });
        let s = b.seal(Stamp::default()).unwrap();
        let v = &s.views[0];
        assert_eq!(s.part_at(v, 0).unwrap().1.flags, PartFlags::AUX_DEPTH);
        let got = v.aux_depth.unwrap();
        assert_eq!((got.scale, got.clip, got.rest_clip), (0.5, [1.0, 900.0], [2.0, 900.0]));
        assert_eq!(got.rows, got.rest_rows.map(|r| r.map(|x| x * 0.5)));
    }

    #[test]
    fn a_part_drawing_chosen_subparts_is_in_the_scene_with_its_mask() {
        let mut m = Mem::default();
        camera_record(&mut m, RENDER_CAMERA);
        let a = object(&mut m, 1, 0xe000_0100, 1);
        object_record(&mut m, 4, Some(lighting(8)), 10.0);
        object_record(&mut m, 5, Some(lighting(8)), 20.0);
        let visible = Subparts { first: 2, count: 3, visible: vec![0b101] };
        // A part of 100 subparts keeps every one it chose, past the first 64.
        let many = Subparts::of(0, 100, [1, 63, 64, 99]);
        let chosen = Part { flags: PartFlags::SUBPARTS, subparts: Some(visible.clone()), ..part(4, 0) };
        let wide = Part { flags: PartFlags::SUBPARTS, subparts: Some(many.clone()), ..part(5, 1) };
        let entries = [Entry::Object { handle: a, part: Some(chosen) }, Entry::Object { handle: a, part: Some(wide) }];
        let mut b = SceneBuilder::default();
        view(&mut b, &m);
        let got = objects(&m, &entries, &mut b).unwrap();
        assert_eq!(got, Objects { instances: 1, parts: 2, remainder: 0 });
        let s = b.seal(Stamp::default()).unwrap();
        let (_, p) = s.part_at(&s.views[0], 0).unwrap();
        assert_eq!((p.flags, p.subparts.as_ref()), (PartFlags::SUBPARTS, Some(&visible)));
        let (_, p) = s.part_at(&s.views[0], 1).unwrap();
        assert_eq!(p.subparts.as_ref(), Some(&many));
        assert_eq!(p.subparts.as_ref().unwrap().drawn().collect::<Vec<_>>(), [1, 63, 64, 99]);
    }

    #[test]
    fn what_extraction_cannot_read_is_a_remainder_not_a_part() {
        let mut m = Mem::default();
        camera_record(&mut m, RENDER_CAMERA);
        let a = object(&mut m, 1, 0xe000_0100, 1);
        object_record(&mut m, 4, Some(lighting(8)), 10.0);
        // Record 5's rows do not read; object 0x9999 does not exist.
        record(&mut m, 5, Some(lighting(8)));
        let entries = [
            Entry::Object { handle: a, part: Some(part(4, 0)) },
            Entry::Object { handle: a, part: None },
            Entry::Object { handle: a, part: Some(part(5, 1)) },
            Entry::Object { handle: 0x9999_0009, part: Some(part(4, 2)) },
        ];
        let mut b = SceneBuilder::default();
        view(&mut b, &m);
        let got = objects(&m, &entries, &mut b).unwrap();
        assert_eq!(got, Objects { instances: 1, parts: 1, remainder: 3 });
        let s = b.seal(Stamp::default()).unwrap();
        s.check().unwrap();
        let v = &s.views[0];
        assert_eq!(v.remainder, 3);
        assert!(s.part_at(v, 0).is_some());
        for slot in 1..4 {
            assert!(s.part_at(v, slot).is_none(), "slot {slot} is the guest's");
        }
    }

    #[test]
    fn objects_need_an_open_view() {
        let m = Mem::default();
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        assert_eq!(objects(&m, &[], &mut b).unwrap_err(), BuildError::NoView);
    }

    #[test]
    fn the_clusters_are_the_layers_structure_items_once_each() {
        let mut m = Mem::default();
        m.w(CURRENT_LIST, LIST);
        m.w(LIST + 4, 5);
        m.w(LIST + 0xc, 0);
        m.w(LIST + 0x14, ITEMS);
        // Structure records: 1 and 2 cluster 7, 3 cluster 2, 4 a placement.
        let bsp = |m: &mut Mem, record: u32, key: u32, flags: u32| {
            crate::testing::record(m, record, None);
            let at = RENDER_RECORDS + RENDER_RECORD_SIZE * record;
            m.w(at, flags);
            m.w(at + 0xc, key);
        };
        bsp(&mut m, 1, 7 << 9, 0);
        bsp(&mut m, 2, 7 << 9, 0);
        bsp(&mut m, 3, 2 << 9, 0);
        bsp(&mut m, 4, 1 << 18, 1 << 12);
        for (i, (record, mask)) in [(1u32, 0b1000u32), (3, 0b0010), (2, 0b1000), (4, 0b1000), (3, 0b1000)].into_iter().enumerate() {
            let at = ITEMS + ITEM_SIZE * i as u32;
            m.w(at, GEOMETRY_BUILD);
            m.w(at + 0xc, record << 8);
            m.w(at + 0x10, mask);
        }
        assert_eq!(layer_clusters(&m, 3), Some(vec![7, 2]));
        assert_eq!(layer_clusters(&m, 1), Some(vec![2]));
        m.w(CURRENT_LIST, 0);
        assert_eq!(layer_clusters(&m, 3), None);
    }

    #[test]
    fn a_layers_items_are_in_the_scene_with_their_owners_and_the_rest_a_remainder() {
        let mut m = Mem::default();
        camera_record(&mut m, RENDER_CAMERA);
        let a = object(&mut m, 1, 0xe000_0100, 1);
        // Record 1 a cluster's section 5, record 2 placement 9, record 4
        // the object's.
        record(&mut m, 1, None);
        m.w(RENDER_RECORDS + RENDER_RECORD_SIZE + RECORD_KEY, 5 << 9);
        record(&mut m, 2, None);
        m.w(RENDER_RECORDS + 2 * RENDER_RECORD_SIZE, 1 << 12);
        m.w(RENDER_RECORDS + 2 * RENDER_RECORD_SIZE + RECORD_KEY, 9 << 18);
        object_record(&mut m, 4, Some(lighting(8)), 10.0);
        m.w(CURRENT_LIST, LIST);
        m.w(LIST + 4, 6);
        m.w(LIST + 0xc, 1);
        m.w(LIST + 0x14, ITEMS);
        let seven = 1u32 << 7;
        // Slot 0 is before the list's first; slot 4 is another callback;
        // slot 5 is not in layer 7.
        for (slot, build, record, mask) in [
            (0, GEOMETRY_BUILD, 1, seven),
            (1, GEOMETRY_BUILD, 1, seven),
            (2, GEOMETRY_BUILD, 4, seven | 1 << 3 | 1 << 2),
            (3, GEOMETRY_BUILD, 2, seven),
            (4, 0x0001_2340, 1, seven | 1 << 2),
            (5, GEOMETRY_BUILD, 2, 1 << 5),
        ] {
            let at = ITEMS + ITEM_SIZE * slot;
            m.w(at, build);
            m.w(at + 8, 0xe000_0010);
            m.w(at + 0xc, record << 8);
            m.w(at + 0x10, mask);
            // The pass (low byte) and the shader level the draw sets up.
            m.w(at + 0x14, if slot == 2 { 0x0103 } else { 0 });
        }
        let mut b = SceneBuilder::default();
        view(&mut b, &m);
        let got = layer(&m, 7, false, &mut b).unwrap().unwrap();
        assert_eq!(got, Layer { items: 3, remainder: 1 });
        // The first person's items carry their owner's lighting.
        let first_person = layer(&m, 7, true, &mut b).unwrap().unwrap();
        assert_eq!(first_person, got);
        b.open_view(ViewKey { kind: ViewKind::Alternate, player: 0, view: 0 }, camera(&m).unwrap()).unwrap();
        let overlay = layer(&m, 2, true, &mut b).unwrap().unwrap();
        assert_eq!(overlay, Layer { items: 1, remainder: 1 });
        let s = b.seal(Stamp::default()).unwrap();
        s.check().unwrap();
        let v = &s.views[0];
        let passes = s.layers_of(v);
        assert_eq!(passes.len(), 2);
        assert_eq!((passes[0].layer, passes[0].remainder), (7, 1));
        assert_eq!(passes[0].inputs, crate::layout::layer_inputs::read(&m), "the draw's material inputs");
        let items = s.items_of(&passes[0]);
        assert_eq!(items.iter().map(|i| i.slot).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(items[0].owner, LayerOwner::Cluster(5));
        assert_eq!((items[0].pass, items[0].level), (0, 0));
        assert_eq!((items[1].pass, items[1].level), (3, 1), "the item's +0x14 and +0x15");
        assert_eq!(items[0].model, u32::MAX);
        assert!(items[0].rows.is_empty() && items[0].lighting.is_none());
        assert_eq!(items[1].owner, LayerOwner::Object(InstanceKey(a)));
        assert_eq!((items[1].key.record, items[1].model), (4, 0xe100_0004));
        assert_eq!(s.rows.get(items[1].rows.start as usize..items[1].rows.end as usize).unwrap().len(), 3);
        assert!(items[1].lighting.is_none(), "not asked for");
        assert_eq!(items[2].owner, LayerOwner::Placement(9));
        let lit = &s.items_of(&passes[1])[1];
        assert_eq!(lit.lighting, read_object(&m, a).unwrap().lighting);
        assert_eq!(s.counts(v).layers, [(7, 3, 1), (7, 3, 1)]);
        let alternate = &s.views[1];
        assert_eq!(s.counts(alternate).layers, [(2, 1, 1)]);
        assert_eq!(s.items_of(&s.layers_of(alternate)[0])[0].owner, LayerOwner::Object(InstanceKey(a)));
        m.w(CURRENT_LIST, 0);
        let mut b = SceneBuilder::default();
        view(&mut b, &m);
        assert_eq!(layer(&m, 7, false, &mut b), Ok(None), "an unreadable list writes nothing");
        assert!(b.view().unwrap().layers.is_empty());
    }
}
