//! Build the per-seat arms, weapon and look-down body sections in private record scratch.
use super::*;
use engine::render::light_gather::first_person_items as items;
use frame_scene::{InstanceInput, InstanceKey, ItemKey, LayerItem, LayerOwner, LayerPass, PartFlags, SceneBuilder};
use scene_extract::layout::{object_nodes, objects, object_walk, skip};
use scene_extract::GuestRead;
use native_render::hand_pose::{self, Kind};
use crate::native_objects::NativeSet;

mod own_body;
pub(crate) use own_body::{refuse_drawn as refuse_own_body, refuse_model as refuse_own_body_model, wanted as own_body_wanted};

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

/// One first-person model row (`sections::FIRST_PERSON_MODELS`) as the
/// gun's grip needs it: its owner, whether it moves with the gun (byte `+8`
/// bit 0, the records' bit 11) and its node 0 as the guest posed it, in the
/// world (`+0xc`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ModelRoot {
    pub owner: u32,
    pub moved: bool,
    pub model: u32,
    pub pose: u32,
    pub root: frame_scene::NodeMatrix,
}

/// The first person's model rows, up to `sections::MODEL_LIMIT`.
fn model_roots(m: &dyn GuestMemory) -> Result<Vec<ModelRoot>> {
    let count = (m.u16(sections::FIRST_PERSON_COUNT)? as i16).max(0) as u32;
    (0..count.min(sections::MODEL_LIMIT))
        .map(|i| {
            let row = at(sections::FIRST_PERSON_MODELS, i * sections::FIRST_PERSON_STRIDE)?;
            let pose = at(row, 0xc)?;
            let mut bytes = [0; frame_scene::NODE_MATRIX_SIZE];
            m.read(pose, &mut bytes)?;
            let words = std::array::from_fn(|i| f32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap()));
            Ok(ModelRoot {
                model: m.u32(row)?,
                pose,
                owner: m.u32(at(row, 4)?)?,
                moved: m.u8(at(row, 8)?)? & 1 != 0,
                root: frame_scene::NodeMatrix::from_words(&words),
            })
        })
        .collect()
}

/// Retail's slot 0 holds an index into the unit's four inventory handles.
fn right_weapon(m: &dyn GuestMemory, unit_body: u32) -> Option<u32> {
    guest_layout::Unit::at(unit_body).held_weapon(m).ok().flatten().map(|d| d.0)
}

fn right_weapon_root(rows: &[ModelRoot], unit: u32, right: Option<u32>) -> Option<frame_scene::NodeMatrix> {
    rows.iter().find(|r| Kind::from_owner(r.moved, r.owner, unit, right) == Kind::RightWeapon
        && r.root.is_finite()).map(|r| r.root)
}

/// The dual-wielded left gun's row: the slot 1 weapon object, found by
/// its identity (not by which side it is drawn on), so crossed hands keep
/// each gun's own hand. Needs the right weapon, or it is no dual wield.
fn left_weapon_row(rows: &[ModelRoot], unit: u32, right: Option<u32>) -> Option<&ModelRoot> {
    right?;
    rows.iter().find(|r| Kind::from_owner(r.moved, r.owner, unit, right) == Kind::LeftWeapon && r.root.is_finite())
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
    set: Option<&NativeSet>,
    passes: LayerPassCount<'_>,
    builder: &mut SceneBuilder,
) -> std::result::Result<(), String> {
    NATIVES.with(|n| n.borrow_mut().clear());
    extract(m, camera, mounted, parts, set, passes, builder).map_err(|why| format!("{why:?}"))
}

/// A first-person part whose material is a native family's
/// (`first_person_items::Native`), as the extract leaves it for the
/// family's pass: its model, section and part, its record's palette rows
/// (moved with the gun as the items' are), the owner's centre, where
/// the family lights it from, and the change colours of the record's
/// lighting owner (the unit for the arms, as Halo 2's own first-person
/// shaders read them; docs/games/h3/materials.md, "Change colours").
#[derive(Clone, Debug, PartialEq)]
pub struct FirstPersonNative {
    /// Render-record identity for the same first-person diagnostic that
    /// reports the layer list's instances. Missing metadata never drops a draw.
    pub owner: u32,
    pub definition: u32,
    pub nodes: u32,
    pub shader: u32,
    pub model: u32,
    pub section: u16,
    pub part: u8,
    /// The same auxiliary depth toggle the translated material passes use.
    pub flags: PartFlags,
    pub rows: Vec<frame_scene::Row>,
    /// Where [`Self::rows`] sit in the scene's rows
    /// (`FrameScene::native_parts`): a display frame's blended pose
    /// replaces them there.
    pub scene_rows: std::ops::Range<u32>,
    pub centre: [f32; 3],
    /// Radius of the same owner bounds used for world lighting.
    pub radius: f32,
    /// The lighting owned by this private render record.
    pub lighting: Option<frame_scene::Lighting>,
    pub change_colours: [[f32; 3]; 4],
    /// The record owner's weapon function values when it is a weapon
    /// ([`super::functions::weapon`]): the assault rifle's counter
    /// digits and the Covenant gauges follow them.
    pub functions: frame_scene::FunctionValues,
}

thread_local! {
    /// The last [`append`]'s native parts, taken by the first person's
    /// draw of the same view ([`take_first_person_natives`]).
    static NATIVES: std::cell::RefCell<Vec<FirstPersonNative>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The native family parts of the first-person view this thread last
/// appended (docs/games/h3/materials.md, "Object materials"), once.
pub fn take_first_person_natives() -> Vec<FirstPersonNative> {
    NATIVES.with(|n| std::mem::take(&mut *n.borrow_mut()))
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
/// A record's bit 6: its subpart mask (`+0x14`) chooses the subparts
/// its parts draw, and a part with none chosen is not walked.
const OWN_BODY_MASKED: u32 = 0x40;

fn private_owner(written: &[WrittenRecord], record: u16) -> Option<(u32, u32)> {
    written.iter().find(|w| w.record == record).map(|w| (w.owner, w.lighting))
}

/// The palette applies the right gun's placement after blending. This delta
/// puts the left nodes in the right gun's frame before inverse bind and blend.
fn move_left_arm(nodes: &mut [frame_scene::NodeMatrix], sides: &[Option<hand_pose::Side>],
                 delta: &frame_scene::NodeMatrix) {
    for (node, side) in nodes.iter_mut().zip(sides) {
        if side.is_some_and(hand_pose::Side::is_left) {
            *node = delta.compose(node);
        }
    }
}

fn split_arm_pose(scratch: &mut Staged<'_>, pose: u32, sides: &[Option<hand_pose::Side>],
                  delta: &frame_scene::NodeMatrix) -> Result<()> {
    if sides.len() > 64 { return Err(Refusal::Layout) }
    const MATRIX_SIZE: u32 = frame_scene::NODE_MATRIX_SIZE as u32;
    for (i, &side) in sides.iter().enumerate() {
        if !side.is_some_and(hand_pose::Side::is_left) { continue }
        let address = at(pose, i as u32 * MATRIX_SIZE)?;
        let node = delta.compose(&palette::matrix(scratch, address, i as u32, false)?);
        write_node(scratch, address, &node)?;
    }
    Ok(())
}

fn write_node(scratch: &mut Staged<'_>, address: u32, node: &frame_scene::NodeMatrix) -> Result<()> {
    let mut bytes = [0; frame_scene::NODE_MATRIX_SIZE];
    let values = [node.scale].into_iter().chain(node.forward).chain(node.left).chain(node.up).chain(node.position);
    for (dst, value) in bytes.chunks_exact_mut(4).zip(values) {
        dst.copy_from_slice(&value.to_le_bytes());
    }
    scratch.write(address, &bytes)?;
    Ok(())
}

/// Poses the private arms pose from the tracked hands and head
/// (`hand_pose::pose_arms`), writing the nodes it moved, and marks
/// `placement`'s posed sides. The whole pose when an arm was posed.
fn pose_arms(scratch: &mut Staged<'_>, camera: &frame_scene::Camera, pose: u32, sides: &[Option<hand_pose::Side>],
             bones: &[Option<hand_pose::FingerBone>], placement: &mut hand_pose::Placement, dual: bool, shoulders: [Option<[f32; 3]>; 2]) -> Result<Option<Vec<frame_scene::NodeMatrix>>> {
    if sides.len() > 64 { return Err(Refusal::Layout) }
    const MATRIX_SIZE: u32 = frame_scene::NODE_MATRIX_SIZE as u32;
    let mem: &Staged<'_> = scratch;
    let read = (0..sides.len() as u32).map(|i| palette::matrix(mem, at(pose, i * MATRIX_SIZE)?, i, false))
        .collect::<Result<Vec<_>>>()?;
    let mut nodes = read.clone();
    let posed = hand_pose::pose_arms(camera, placement, &mut nodes, sides, bones, dual, shoulders);
    hand_pose::body::publish_shoulders(posed.shoulders, posed.from_body);
    if !(posed.left || posed.right) {
        return Ok(None);
    }
    for (i, (node, old)) in nodes.iter().zip(&read).enumerate() {
        if node != old {
            write_node(scratch, at(pose, i as u32 * MATRIX_SIZE)?, node)?;
        }
    }
    Ok(Some(nodes))
}

/// Collapse hidden nodes before inverse bind, weighted blends and section remaps.
fn mask_arm_pose(scratch: &mut Staged<'_>, pose: u32, sides: &[Option<hand_pose::Side>], placement: &hand_pose::Placement) -> Result<()> {
    if sides.len() > 64 { return Err(Refusal::Layout) }
    // Direct-matrix draws read the axes without multiplying by scale.
    let mut collapsed = [0; frame_scene::NODE_MATRIX_SIZE];
    for (bytes, value) in collapsed[0x28..].chunks_exact_mut(4).zip(placement.retail_grip.position) {
        bytes.copy_from_slice(&value.to_le_bytes());
    }
    for (i, &side) in sides.iter().enumerate() {
        if placement.hides_arm_node(side) {
            scratch.write(at(pose, i as u32 * 0x34)?, &collapsed)?;
        }
    }
    Ok(())
}

fn extract(
    m: &dyn GuestMemory,
    camera: frame_scene::Camera,
    mounted: DisplayGeometry<'_>,
    parts: &items::MountedParts,
    set: Option<&NativeSet>,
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
        kind: 0, retry: false, lod: LodDetail::Highest, private: true, geometry: Some(mounted), view: SceneView::Guest, carry: None, published: None };
    let state = ObjectState {
        centre, radius, pixels, distance: depth, opacity: u8::MAX, lock_pose: false,
        flags: section_flags(m, SceneView::Guest, MAIN_VIS, scene.tags, 0xf000)?, mode: 1 | 0x208, clip_mask: u16::MAX,
        group: 31, group_cookie: NONE, group_counter: 0, attachment: NONE,
        mirror_alpha: 0., effect_alpha: 0., group_depth: 0., mirror_mode: false,
    };
    let mut scratch = Staged::new(m);
    scratch.set_u32(palette::PALETTE_CURSOR, 0)?;
    let roots = model_roots(m)?;
    let right = right_weapon(m, body);
    let weapon_root = right_weapon_root(&roots, owner, right);
    let measured = |handle: Option<u32>| {
        handle.and_then(|h| objects.body(m, h).ok())
            .and_then(|b| m.u32(b).ok())
            .and_then(|def| set?.weapon_grips.get(&(def as u16)).copied())
    };
    let held = right.and_then(|h| objects.body(m, h).ok())
        .and_then(|b| m.u32(b).ok())
        .map(|def| def as u16)
        .filter(|_| weapon_root.is_some());
    let stock = held.and_then(|def| set?.weapon_grips.get(&def));
    // The live edit (`vr.grip.set`) is pinned here, once for the frame's
    // scene: both eyes walk the rows this extract makes.
    let grip = match set {
        Some(set) => hand_pose::pin_grip(&set.map, set.generation, held, stock),
        None => stock.copied().unwrap_or_default(),
    };
    let mut gun = hand_pose::current_grip(&camera, weapon_root.as_ref(), &grip);
    // Slot 1 follows the left controller with its own mirrored grip while the
    // left hand is tracked; otherwise it keeps the right gun's transform.
    // The Jackal shield's state, once for the frame's scene: both eyes walk
    // the rows this extract makes, so both draw the one pose, charge and flash.
    let shield_state = hand_pose::shield::state();
    let shield = shield_state.draw();
    let left_gun = left_weapon_row(&roots, owner, right).zip(gun.as_ref()).and_then(|(row, _)| {
        let grip = measured(Some(row.owner)).unwrap_or_default();
        // A held Jackal shield rides the left controller whatever its grip asks.
        if shield_state.held {
            hand_pose::current_shield_grip(&camera, Some(&row.root), &grip)
        } else {
            hand_pose::current_left_grip(&camera, Some(&row.root), &grip)
        }
    });
    let left_arm_delta = gun.as_ref().zip(left_gun.as_ref())
        .map(|(right, left)| hand_pose::inverse(&right.x).compose(&left.x));
    if let Some(mut aux) = builder.open().and_then(|(_, view)| view.aux_depth) {
        aux.at_hand = gun.is_some();
        builder.set_aux_depth(aux).map_err(|_| Refusal::Layout)?;
    }
    // The VR own body (`own_body::prepare`): with the gun at the hand,
    // the unit's own render model stands under the headset, posed by the sim.
    // It runs every extract, so `vr.body` reports the model and its load
    // with the hand away too (outcome `no_hand`). It hangs before the arms
    // pose: they root at its shoulder sockets.
    let own_body = own_body::prepare(m, &mut scratch, scene.tags, owner, body, &roots, set, gun.as_ref())?;
    // The arms posed from the tracked hands and head (`hand_pose::pose_arms`),
    // in retail space: the private pose feeds the inverse bind, blends and
    // section remaps, and the arms instance's nodes below take the same pose.
    let mut posed_arms: Vec<(u32, Vec<frame_scene::NodeMatrix>)> = Vec::new();
    // The arms root at the own body's shoulder sockets; with no body,
    // the head's rule.
    let shoulders = own_body.as_ref().map_or([None; 2], |b| b.shoulders);
    if let (Some(placement), Some(set)) = (gun.as_mut(), set) {
        for arms in roots.iter().filter(|row| row.moved && row.owner == owner) {
            if let Some(sides) = set.arm_sides.get(&arms.model) {
                let bones = set.arm_fingers.get(&arms.model).map_or(&[][..], Vec::as_slice);
                if let Some(delta) = &left_arm_delta {
                    split_arm_pose(&mut scratch, arms.pose, sides, delta)?;
                }
                if let Some(nodes) = pose_arms(&mut scratch, &camera, arms.pose, sides, bones, placement, left_arm_delta.is_some(), shoulders)? {
                    posed_arms.push((arms.model, nodes));
                }
                mask_arm_pose(&mut scratch, arms.pose, sides, placement)?;
            }
        }
    }
    // The body is never moved with the gun: its rows are the world's.
    let placement_of = |kind: Kind| match kind {
        Kind::LeftWeapon => left_gun.as_ref().or(gun.as_ref()),
        Kind::Body => None,
        _ => gun.as_ref(),
    };
    let prepared = sections::prepare_with_own_body(&mut scratch, scene, owner, state, own_body.as_ref().map(|b| b.index))?;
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
    let written_count = scratch.u32(records::COUNT)?;
    let count = written_count.min(32);
    scratch.set_u32(items::RECORD_COUNT, count)?;
    for i in 0..count {
        scratch.set_u16(items::RECORDS + 2 * i, i as u16)?;
    }
    // The own body's records draw every part: the subpart mask a record
    // with bit 6 carries is the guest's choice for the unit's own pose
    // and camera, not for the body hung under the headset, and a part
    // with no subpart in it is never walked. The near clip chooses the
    // own body's triangles instead.
    if let Some(own) = own_body.as_ref() {
        for i in 0..count {
            let address = skip::RENDER_RECORDS + i * skip::RENDER_RECORD_SIZE;
            if scratch.u32(address + object_nodes::RECORD_MODEL)? == own.model {
                let flags = scratch.u32(address)?;
                if flags & OWN_BODY_MASKED != 0 {
                    scratch.set_u32(address, flags & !OWN_BODY_MASKED)?;
                }
            }
        }
    }
    let selected = items::mounted_records(&scratch, 0, parts)
        .map_err(|_| Refusal::ObjectModel(ObjectModelRefusal::FirstPersonItems))?;
    let mem = crate::native_world::Mem(&mut scratch);
    // A native family's part left the walk unread
    // (`first_person_items::Native`): its record's rows, moved with the
    // gun, for the family's pass ([`take_first_person_natives`]).
    let mut natives: Vec<FirstPersonNative> = Vec::new();
    for part in &selected.native {
        let address = skip::RENDER_RECORDS + u32::from(part.record) * skip::RENDER_RECORD_SIZE;
        // `Some(None)`: the part reads and its kind is not drawn this view.
        let mut read = || -> Option<Option<FirstPersonNative>> {
            let model = mem.read_u32(address + object_nodes::RECORD_MODEL)?;
            let section = ((mem.read_u32(address + object_nodes::RECORD_KEY)? >> 9) & 0x1ff) as u16;
            let flags = mem.read_u32(address)?;
            let (handle, record_lighting) = private_owner(&written, part.record)?;
            let kind = Kind::from_owner(flags & MOVED_WITH_GUN != 0, handle, owner, right);
            if !kind.drawn(gun.as_ref()) {
                return Some(None);
            }
            let mut rows = object_nodes::node_rows(&mem, address).ok()?;
            if let Some(placement) = placement_of(kind) {
                hand_pose::apply_rows(&placement.x, &mut rows);
            }
            // The private record's lighting (its colour slots are the
            // owner's change colours, `colours_at`), as the items' draw
            // reads it.
            use scene_extract::layout::object_lighting::{self as lit, DefaultsRead, LightingRead};
            let lighting = <frame_scene::Lighting as LightingRead>::read(&mem, record_lighting);
            let defaults = <frame_scene::Defaults as DefaultsRead>::read(&mem)?;
            let change_colours = lit::change_colours(lighting.as_ref(), &defaults);
            let functions = super::view::object_functions(m, handle);
            let part_index = u8::try_from(part.part).ok()?;
            // The rows go into the scene too, for the display loop's blend.
            let flags = if flags & MOVED_WITH_GUN != 0 { PartFlags::AUX_DEPTH } else { PartFlags::NONE };
            let scene_rows = builder
                .push_native_part(InstanceKey(handle), model, section, part_index, flags, &rows)
                .ok()?;
            let previous = natives.last().filter(|p| p.owner == handle && p.model == model);
            Some(Some(FirstPersonNative {
                owner: handle,
                definition: previous.map(|p| p.definition)
                    .or_else(|| objects::definition(&mem, handle)).unwrap_or(u32::MAX),
                nodes: previous.map(|p| p.nodes)
                    .or_else(|| set?.node_count(model).map(|n| n as u32)).unwrap_or(0),
                shader: part.shader,
                model, section, part: part_index, flags, rows, scene_rows, centre, radius, lighting, change_colours, functions,
            }))
        };
        match read() {
            Some(Some(n)) => natives.push(n),
            Some(None) => {}
            None => {
                crate::gap::once(format_args!(
                    "first-person: native part {} of record {} (shader {:#x}) does not read: it draws nothing",
                    part.part, part.record, part.shader
                ));
            }
        }
    }
    NATIVES.with(|n| *n.borrow_mut() = natives);
    let mut last = None;
    // `vr.rig {bones: true}` asked for these instances (`native_render::rig_probe`).
    let probing = native_render::rig_probe::armed();
    let mut probe = Vec::new();
    let mut candidates = Vec::new();
    // What the walk drew of the own body (`vr.body`).
    let mut body_parts: Vec<(u16, u8)> = Vec::new();
    let mut body_instance_posed = None;
    // Why each of its parts did not draw: its records' sections and what
    // the item walk left out of them.
    let mut body_why = hand_pose::body::DrawWhy { records: (written_count, count), ..Default::default() };
    if let Some(own) = own_body.as_ref() {
        let record_at = |record: u32| -> Option<(u32, u16)> {
            let address = skip::RENDER_RECORDS + record * skip::RENDER_RECORD_SIZE;
            let model = mem.read_u32(address + object_nodes::RECORD_MODEL)?;
            let key = mem.read_u32(address + object_nodes::RECORD_KEY)?;
            Some((model, ((key >> 9) & 0x1ff) as u16))
        };
        for record in 0..count {
            if let Some((_, section)) = record_at(record).filter(|(model, _)| *model == own.model) {
                let left = selected.skipped.iter().find(|k| u32::from(k.record) == record && k.part.is_none()).map(|k| k.why.clone());
                body_why.sections.push((section, left));
            }
        }
        for k in &selected.skipped {
            let (Some(part), Some((model, section))) = (k.part, record_at(u32::from(k.record))) else { continue };
            if model == own.model && let Ok(part) = u8::try_from(part) {
                body_why.parts.push(((section, part), k.why.clone()));
            }
        }
    }
    // The shaders each object's parts draw with: the names their animated
    // properties read are the object's function values
    // (`functions::give`).
    let body_only = vr_tuning::get().own_body.only;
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
            if let Some(own) = own_body.as_ref() {
                let address = skip::RENDER_RECORDS + u32::from(part.record) * skip::RENDER_RECORD_SIZE;
                if mem.read_u32(address + object_nodes::RECORD_MODEL) == Some(own.model)
                    && let (Some(key), Ok(p)) = (mem.read_u32(address + object_nodes::RECORD_KEY), u8::try_from(part.part))
                {
                    body_why.parts.push(((((key >> 9) & 0x1ff) as u16, p), format!("its shader {:#x} compiled no layer-3 or item pass (layers {:#x})", part.shader, part.layers)));
                }
            }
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
        let kind = Kind::from_owner(flags & MOVED_WITH_GUN != 0, handle, owner, right);
        let own = own_body.as_ref().filter(|b| kind == Kind::Body && b.model == model);
        if !kind.drawn(gun.as_ref()) && own.is_none() {
            continue;
        }
        // `own_body.only` (debug): the own body alone, without the
        // first-person arms and gun, so a capture shows what it draws.
        if body_only && own.is_none() {
            continue;
        }
        // The own body's parts folded away whole (its helmet, the
        // third-person arms the IK arms replace) are not drawn.
        if let Some(own) = own {
            let section = ((mem.read_u32(address + object_nodes::RECORD_KEY).ok_or(Refusal::Layout)? >> 9) & 0x1ff) as u16;
            if own.folded_parts.iter().any(|&(s, p)| s == section && u32::from(p) == part.part) {
                continue;
            }
        }
        // The left slot's shield is hidden while its field is down.
        if kind == Kind::LeftWeapon && shield_state.held && shield.is_none() {
            continue;
        }
        let sides = set.and_then(|s| s.arm_sides.get(&model)).map_or(&[][..], Vec::as_slice);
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
                    let wanted = super::functions::give(m, scene.tags, of, lighting);
                    if let (Kind::LeftWeapon, Some(draw)) = (kind, shield) {
                        super::functions::drive(&wanted, lighting, draw.parameter());
                    }
                }
                if let Some(own) = own {
                    body_instance_posed = Some(own.nodes.len() == object.nodes.len());
                }
                if let Some(own) = own.filter(|own| own.nodes.len() == object.nodes.len()) {
                    object.nodes.copy_from_slice(&own.nodes);
                    object.sphere.0 = own.moved.point(object.sphere.0);
                }
                if let Some(placement) = placement_of(kind) {
                    if let Some(row) = roots.iter().find(|r| r.owner == handle && r.model == model && r.moved)
                        && let Some(n) = set.and_then(|s| s.node_count(model))
                    {
                        if n > 64 { return Err(Refusal::Layout) }
                        object.nodes = (0..n as u32).map(|i| palette::matrix(m, at(row.pose, i * 0x34)?, i, false))
                            .collect::<Result<_>>()?;
                    }
                    let posed = posed_arms.iter().find(|(id, _)| *id == model).map(|(_, nodes)| nodes)
                        .filter(|nodes| nodes.len() == object.nodes.len());
                    if kind == Kind::Arms && let Some(posed) = posed {
                        // The IK pose (the dual wield's split in it): the
                        // sphere grows by the farthest node it moved.
                        let grown = object.nodes.iter().zip(posed)
                            .map(|(a, b)| (0..3).map(|i| (a.position[i] - b.position[i]).powi(2)).sum::<f32>().sqrt())
                            .fold(0.0, f32::max);
                        object.nodes.copy_from_slice(posed);
                        object.sphere.1 += grown;
                    } else if kind == Kind::Arms && let Some(delta) = &left_arm_delta {
                        move_left_arm(&mut object.nodes, sides, delta);
                        let a = object.sphere.0;
                        let b = delta.point(a);
                        let distance = (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt();
                        object.sphere.1 += distance;
                    }
                    placement.move_nodes(kind, &mut object.nodes, sides);
                    object.sphere.0 = placement.x.point(object.sphere.0);
                }
                if probing {
                    probe.push(native_render::rig_probe::Instance {
                        object: handle,
                        definition: object.definition,
                        at_hand: gun.is_some(),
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
        if own.is_some() {
            body_parts.push((key.section, key.part));
        }
        // The own body's parts draw their cells (one triangle a subpart,
        // `native_first_person_load::BodyDrops`) the near clip keeps, and
        // the whole part when it cut none: never a record's own choice.
        let clip = own.and_then(|o| o.clips.iter().find(|c| c.section == key.section && c.part == key.part))
            .map(|c| frame_scene::Subparts::of(0, c.count, c.visible.iter().copied()));
        let section = parts.get(&model).and_then(|sections| sections.get(usize::from(key.section)))
            .ok_or(Refusal::ObjectModel(ObjectModelRefusal::FirstPersonItems))?;
        let mut rows = object_nodes::node_rows(&mem, address)
            .map_err(|_| Refusal::Palette(PaletteRefusal::NodeRows { record: address }))?;
        if let Some(placement) = placement_of(kind) {
            // These are the final draw rows. The private pose already went through
            // side hiding, inverse bind, blends, remaps and rigid section selection.
            hand_pose::apply_rows(&placement.x, &mut rows);
        }
        if part.layers & (1 << 3) != 0 {
            let (flags, subparts) = object_walk::mounted_layer_part(&mem, 3, address, key, section).map_err(|_| {
                Refusal::ObjectModel(ObjectModelRefusal::FirstPersonLayer {
                    record: part.record.into(),
                })
            })?;
            let subparts = if own.is_some() { clip.clone() } else { subparts };
            let emissions = match &subparts {
                _ if own.is_some() => None,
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
            let subparts = if own.is_some() { clip.clone() } else { subparts };
            let level = if layer == SORTED_LAYER { 0 } else { u8::try_from(part.level).map_err(|_| Refusal::Layout)? };
            candidates.push(Candidate { layer, handle, model, key, level, lighting, flags, subparts, rows: rows.clone() });
        }
    }
    if probing {
        native_render::rig_probe::fill(probe);
    }
    if own_body.is_some() {
        hand_pose::body::publish_draw(body_parts, body_instance_posed, &body_why);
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

    fn row(owner: u32, moved: bool, position: [f32; 3]) -> ModelRoot {
        ModelRoot { owner, moved, model: 0, pose: 0, root: frame_scene::NodeMatrix { position, ..frame_scene::NodeMatrix::IDENTITY } }
    }

    #[test]
    fn masking_left_arm_nodes_changes_only_the_private_pose() {
        use hand_pose::{Anchors, ArmPolicy, Grip, GunHand, Side};
        let root = frame_scene::NodeMatrix::IDENTITY;
        let camera = frame_scene::Camera { position: [1., 2., 3.], forward: root.forward, up: root.up,
            fov: 1., projection_xy: None, near: 0.1, far: 100., viewport: [0, 0, 480, 640] };
        let hand = GunHand { forward: root.forward, up: root.up, offset: [0.2, 0., -0.1] };
        let grip = Grip { point: [0.1, 0.02, -0.03], left_arm: ArmPolicy::HideUntracked, ..Grip::default() };
        let p = hand_pose::place(&camera, Anchors::root(Some(&root)), Some(&hand), false, &grip).unwrap();
        let base = 0x1000;
        let mut original = guest_layout::memory::FlatMemory::new(base, 0x68);
        original.bytes.fill(0x3f);
        let mut scratch = Staged::new(&original);
        mask_arm_pose(&mut scratch, base, &[Some(Side::Right), Some(Side::Left)], &p).unwrap();
        assert_eq!(scratch.bytes(base, 0x34).unwrap(), original.bytes[..0x34]);
        let left = palette::matrix(&scratch, base + 0x34, 1, false).unwrap();
        assert_eq!((left.scale, left.forward, left.left, left.up), (0., [0.; 3], [0.; 3], [0.; 3]));
        assert_eq!(left.position, p.retail_grip.position);
        assert!(original.bytes.iter().all(|&b| b == 0x3f));
    }

    /// A dual wield frame: the left gun's root mirrored at the left hand.
    fn dual_setup() -> (frame_scene::Camera, ModelRoot, ModelRoot, ModelRoot) {
        let camera = frame_scene::Camera { position: [1., 2., 3.], forward: [1., 0., 0.], up: [0., 0., 1.],
            fov: 1., projection_xy: None, near: 0.1, far: 100., viewport: [0, 0, 480, 640] };
        const UNIT: u32 = 0xe001_0001;
        (camera, row(UNIT, true, [0., 0., 0.9]), row(0xe002_0002, true, [0.15, -0.06, 0.92]), row(0xe003_0003, true, [0.15, 0.06, 0.92]))
    }

    #[test]
    fn crossed_hands_split_only_left_arm() {
        use hand_pose::{Anchors, Grip, GunHand, Side};
        let (camera, _, right, left) = dual_setup();
        let at = |y| GunHand { offset: [0.3, y, -0.2], forward: [1., 0., 0.], up: [0., 0., 1.] };
        let grip = Grip::default();
        let r = hand_pose::place(&camera, Anchors::root(Some(&right.root)), Some(&at(0.25)), true, &grip).unwrap();
        let angled = GunHand { forward: [0., 1., 0.], ..at(-0.25) };
        let l = hand_pose::place(&camera, Anchors::root(Some(&left.root)), Some(&angled), true, &grip.mirrored()).unwrap();
        let original = [frame_scene::NodeMatrix::IDENTITY; 3];
        let sides = [Some(Side::Right), Some(Side::Left), None];
        let mut nodes = original;
        let delta = hand_pose::inverse(&r.x).compose(&l.x);
        move_left_arm(&mut nodes, &sides, &delta);
        hand_pose::apply_nodes(&r.x, &mut nodes);
        assert_eq!(nodes[0], r.x.compose(&original[0]));
        assert_eq!(nodes[2], r.x.compose(&original[2]));
        let expected = l.x.compose(&original[1]);
        assert!(nodes[1].position.iter().zip(expected.position).all(|(a, b)| (a - b).abs() < 1e-5));
        assert!(nodes[1].forward.iter().zip(expected.forward).all(|(a, b)| (a - b).abs() < 1e-5));
    }

    #[test]
    fn the_left_gun_follows_the_left_hand_and_the_right_gun_the_right() {
        use hand_pose::{Anchors, Grip, GunHand};
        let (camera, _, right, left) = dual_setup();
        let at = |y: f32| GunHand { offset: [0.3, y, -0.2], forward: [1., 0., 0.], up: [0., 0., 1.] };
        let grip = Grip { point: [0.01, -0.02, 0.], ..Grip::default() };
        let place = |root: &ModelRoot, hand: &GunHand, grip: &Grip| hand_pose::place(&camera, Anchors::root(Some(&root.root)), Some(hand), true, grip).unwrap();
        let (r, l) = (place(&right, &at(-0.25), &grip), place(&left, &at(0.25), &grip.mirrored()));
        let world = |p: &hand_pose::Placement, root: &ModelRoot, g: &Grip| p.x.point(root.root.point(g.point));
        assert!(world(&r, &right, &grip).iter().zip([1.3, 1.75, 2.8]).all(|(a, b)| (a - b).abs() < 1e-5), "right gun at the right hand");
        let m = grip.mirrored();
        assert!(world(&l, &left, &m).iter().zip([1.3, 2.25, 2.8]).all(|(a, b)| (a - b).abs() < 1e-5), "left gun at the left hand, own X");
        assert_eq!(m.point, [0.01, 0.02, 0.], "the contact mirrors across the gun's left axis");
        assert!(l.x != r.x, "two guns, two transforms");
        // Moving only the right hand leaves the left gun's X bit for bit.
        let _ = place(&right, &at(-0.5), &grip);
        assert_eq!(l.x, place(&left, &at(0.25), &grip.mirrored()).x);
    }

    #[test]
    fn a_held_shield_follows_the_left_grip_whatever_its_grip_asks() {
        use hand_pose::{DrawHands, Grip, GunHand, LeftGun};
        let (camera, _, _, left) = dual_setup();
        let hand = |y: f32| GunHand { offset: [0.3, y, -0.2], forward: [1., 0., 0.], up: [0., 0., 1.] };
        hand_pose::set_gun_hand(Some(hand(-0.25)));
        hand_pose::set_provider(Some(|| Some(DrawHands {
            right: Some(GunHand { offset: [0.3, -0.25, -0.2], forward: [1., 0., 0.], up: [0., 0., 1.] }),
            left: Some(GunHand { offset: [0.3, 0.25, -0.2], forward: [1., 0., 0.], up: [0., 0., 1.] }),
            head: None,
            support_engaged: false,
            support_blocked: false,
        })));
        let _ = hand_pose::current_grip(&camera, None, &Grip::default());
        let with_right = Grip { left_gun: LeftGun::WithRight, ..Grip::default() };
        assert!(hand_pose::current_left_grip(&camera, Some(&left.root), &with_right).is_none());
        let shield = hand_pose::current_shield_grip(&camera, Some(&left.root), &with_right).unwrap();
        let gun = hand_pose::current_left_grip(&camera, Some(&left.root), &Grip::default()).unwrap();
        assert_eq!(shield.x, gun.x, "the left controller's pose, the one both eyes draw");
        hand_pose::set_provider(None);
        hand_pose::set_gun_hand(None);
    }

    #[test]
    fn crossed_hands_keep_each_guns_identity() {
        const UNIT: u32 = 0xe001_0001;
        let (_, arms, right, left) = dual_setup();
        // The left gun's row sits right of the right gun's; identity is the object, not the side.
        let rows = [arms, row(left.owner, true, [0.15, -0.3, 0.92]), row(right.owner, true, [0.15, 0.3, 0.92])];
        assert_eq!(left_weapon_row(&rows, UNIT, Some(right.owner)).unwrap().owner, left.owner);
        assert_eq!(right_weapon_root(&rows, UNIT, Some(right.owner)).unwrap().position, [0.15, 0.3, 0.92]);
        assert!(left_weapon_row(&rows, UNIT, None).is_none(), "no right weapon: no dual wield");
        assert!(left_weapon_row(&[arms, right], UNIT, Some(right.owner)).is_none(), "a single weapon has no left gun");
    }

    #[test]
    fn a_lost_left_hand_falls_back_to_the_right_transform() {
        use hand_pose::{DrawHands, Grip, GunHand, LeftGun};
        let (camera, _, _, left) = dual_setup();
        let hand = |y: f32| GunHand { offset: [0.3, y, -0.2], forward: [1., 0., 0.], up: [0., 0., 1.] };
        let published = hand(-0.25);
        hand_pose::set_gun_hand(None);
        assert!(hand_pose::current_left_grip(&camera, Some(&left.root), &Grip::default()).is_none());
        hand_pose::set_gun_hand(Some(published));
        hand_pose::set_provider(Some(|| Some(DrawHands { right: Some(GunHand { offset: [0.3, -0.25, -0.2], forward: [1., 0., 0.], up: [0., 0., 1.] }), left: None, head: None, support_engaged: false, support_blocked: false })));
        let _ = hand_pose::current_grip(&camera, None, &Grip::default());
        assert!(hand_pose::current_left_grip(&camera, Some(&left.root), &Grip::default()).is_none(), "left lost: With right");
        hand_pose::set_provider(Some(|| Some(DrawHands {
            right: Some(GunHand { offset: [0.3, -0.25, -0.2], forward: [1., 0., 0.], up: [0., 0., 1.] }),
            left: Some(GunHand { offset: [0.3, 0.25, -0.2], forward: [1., 0., 0.], up: [0., 0., 1.] }),
            head: None,
            support_engaged: false,
            support_blocked: false,
        })));
        let _ = hand_pose::current_grip(&camera, None, &Grip::default());
        assert!(hand_pose::current_left_grip(&camera, Some(&left.root), &Grip::default()).is_some(), "left tracked: its own hand");
        let with_right = Grip { left_gun: LeftGun::WithRight, ..Grip::default() };
        assert!(hand_pose::current_left_grip(&camera, Some(&left.root), &with_right).is_none(), "With right asks for no left placement");
        hand_pose::set_provider(None);
        hand_pose::set_gun_hand(None);
    }

    #[test]
    fn the_grip_is_the_right_weapons_root_not_the_arms_or_body() {
        const UNIT: u32 = 0xe001_0001;
        let arms = row(UNIT, true, [0.0, 0.0, 0.9]);
        let body = row(UNIT, false, [0.0, 0.0, 0.5]);
        let right = row(0xe002_0002, true, [0.15, 0.12, 0.92]);
        let left = row(0xe003_0003, true, [0.15, 0.06, 0.92]);
        let mut mem = guest_layout::memory::FlatMemory::new(0x1000, 0x300);
        mem.set_u8(0x1212, 3).unwrap();
        mem.set_u8(0x1213, 1).unwrap();
        mem.set_u32(0x1218 + 4, left.owner).unwrap();
        mem.set_u32(0x1218 + 12, right.owner).unwrap();
        let held = right_weapon(&mem, 0x1000);
        assert_eq!(held, Some(right.owner));
        mem.set_u8(0x1212, 0xff).unwrap();
        assert_eq!(right_weapon(&mem, 0x1000), None);
        let at = |rows: &[ModelRoot]| right_weapon_root(rows, UNIT, held).map(|r| r.position);
        assert_eq!(at(&[arms, right, body]), Some(right.root.position));
        assert_eq!(at(&[arms, left, right, body]), Some(right.root.position), "dual wield: the right-hand gun");
        assert_eq!(at(&[arms, body]), None, "no weapon: the camera's grip stands in");
        assert_eq!(at(&[arms, row(0xe002_0002, false, [0.1, 0.0, 1.0])]), None, "a row that stays on the unit");
    }
}
