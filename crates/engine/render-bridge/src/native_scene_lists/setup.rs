//! Whole-call replacement for object render setup. Keep render and object
//! cache writes staged until the last child has been visited.

mod adjust;
mod cache_store;
mod explain;
mod functions;
mod light_pass;
mod lighting;
mod lod_carry;
mod overlay;
mod palette;
mod publish_answers;
mod residency;
mod sections;
mod staged;
mod viewmodels;
mod view;
pub use view::{publish as publish_records, view_record};
pub(super) use view::{active_group, rect_camera};
#[cfg(test)]
pub(super) use view::published_lightmap;
pub(super) use view::SceneView;
pub(crate) use viewmodels::{append as append_viewmodels, own_body_wanted, refuse_own_body, refuse_own_body_model};
pub use viewmodels::{FirstPersonNative, take_first_person_natives};
pub use explain::{NoRecords, ObjectFacts, SCENE_LIGHT_WORDS, object_facts, scene_lights, why_no_records};
pub use light_pass::{SAMPLE_FRAME_DEPTH, sample_first_person, sample_roots};

use frame_types::draw_reach;
use records::ObjectRecord;
use sections::Prepared;
use staged::Staged;

use super::lights::{MIN_DEPTH, PIXEL_SCALE, PROJECTION_DEPTH, SIZE_FACTOR};
use super::objects::{List, MAIN_VIS, VIEW_KIND, VIS_FLAGS};
#[cfg(test)]
use super::objects::LIGHT_VIS;
#[cfg(test)]
use view::LOD_FRACTION_MAX;
use super::*;

const CAMERA: u32 = 0x004b_9da0;
const CAMERA_DISTANCE_SCALE: u32 = CAMERA + 0x2c;
const OBJECT_SIZE_SCALE: u32 = 0x004b_a028;
const FORCE_FULL_LOD: u32 = 0x004b_a019;
const FADE_SPAN_SCALE: u32 = 0x0045_dda8;
const FADE_MIN: u32 = 0x0045_df60;
const DEFAULT_MODEL_DISTANCE: u32 = 0x0044_aed4;
const ONE: u32 = 0x0045_dbc0;
const BYTE_SCALE: u32 = 0x0045_dc38;
const VIEW_CATEGORY: u32 = 0x004b_9ef0;
const VIEW_SKY_DATUM: u32 = 0x004b_9f8c;
const SKY_FADE_FRACTION: u32 = 0x004b_9ffc;
const SKY_FLAT_AMBIENT: u32 = 0x004b_a004;
const DISTANCE_EPSILON: u32 = 0x0045_dbd8;
const MAX_CHILD_DEPTH: usize = 64;
const CAMERA_FORWARD: u32 = CAMERA + 0xc;
const VIS_CAMERA_POSITION: u32 = 0x2a68;

/// The pose gather's distinct, unmounted render models, in row order.
/// This is speculative. Leave invalid rows to the section walk's diagnostics.
pub(crate) fn missing_viewmodels<'a>(
    m: &'a dyn GuestMemory,
    set: &'a crate::native_objects::NativeSet,
) -> impl Iterator<Item = u32> + 'a {
    let count = m.u16(sections::FIRST_PERSON_COUNT).ok().map(u32::from)
        .filter(|&count| count <= sections::MODEL_LIMIT).unwrap_or(0);
    let mut seen = [NONE; sections::MODEL_LIMIT as usize];
    (0..count).filter_map(move |i| {
        let model = m.u32(sections::FIRST_PERSON_MODELS + i * sections::FIRST_PERSON_STRIDE).ok()?;
        if set.node_maps.contains_key(&model) || seen.contains(&model) {
            return None;
        }
        seen[i as usize] = model;
        let table = ptr(m, TAGS).ok()?;
        (publish_answers::tag_group(m, table, model)? == u32::from_be_bytes(*b"mode")).then_some(model)
    })
}

#[derive(Clone, Copy)]
struct Scene<'a, 'v, 'c> {
    tags: u32,
    objects: Pool,
    frame: u32,
    vis: u32,
    kind: u32,
    retry: bool,
    lod: LodDetail,
    private: bool,
    geometry: Option<DisplayGeometry<'a>>,
    /// Where the view globals come from: the published record in the
    /// frame step's extraction, the guest elsewhere.
    view: SceneView<'v>,
    /// The frame path's per-view LOD and permutation rows, carried across
    /// frames ([`lod_carry`]); `None` for the guest's setup, whose record
    /// keeps them, and the display views.
    carry: Option<&'c lod_carry::Carry>,
    /// The records the sim published for the view: the frame path's
    /// answers for each object ([`cache_store`], the geometry answer);
    /// `None` where the setup reads the guest's.
    published: Option<&'v frame_scene::ObjectRecords>,
}

impl<'v> Scene<'_, 'v, '_> {
    /// The record writer's published state on the frame path: the view's
    /// camera and constants, and the objects' lighting records and group.
    fn frame_path(&self) -> Option<records::FramePath<'v>> {
        let SceneView::Record(view) = self.view else { return None };
        Some(records::FramePath { view, records: self.published? })
    }
}

/// The record writer's counts and group rows as the main view's reset
/// `0x0002cb30` leaves them before the setup writes a record: the record
/// counts `0x004c0b78` and `0x004c0b7c`, the attachment count
/// `0x004c1528` and the group count `0x004c19ac` at 0, and each of the 32
/// group rows at `0x004c152c` zeroed (`0x0002cb45`..`0x0002cb9d`). The
/// frame path's walk starts from it on its overlay, so the writer's
/// `max` on the group count and the item build's group scans
/// (`first_person_items::camouflage_entries`, `hologram_entries`) read
/// the walk's own groups, never rows the guest's setup left.
fn reset_records(m: &mut Staged<'_>) -> Result<()> {
    for count in [records::COUNT, records::MAIN_COUNT, records::ATTACHMENT_COUNT, records::GROUP_COUNT] {
        m.set_u32(count, 0)?;
    }
    // The rows in one write: the same zeros the word stores would leave.
    m.write(records::GROUP_DATA, &[0; (records::GROUPS * records::GROUP_ROW) as usize])?;
    Ok(())
}

#[derive(Clone, Copy)]
struct ObjectState {
    centre: [f32; 3],
    radius: f32,
    pixels: f32,
    /// Scaled camera distance, the model chooser's input (`0x0004bcc0`'s
    /// second argument). Children keep their root's, as the guest does.
    distance: f32,
    opacity: u8,
    lock_pose: bool,
    flags: u32,
    mode: u32,
    clip_mask: u16,
    group: u32,
    group_cookie: u32,
    group_counter: u32,
    attachment: u32,
    mirror_alpha: f32,
    effect_alpha: f32,
    group_depth: f32,
    mirror_mode: bool,
}

use engine::render::object_fade::fades;

/// A camera distance as the display passes' object fades see it: the
/// distance over `reach` (1, retail, is the distance itself).
fn reach_distance(distance: f32, reach: f32) -> f32 {
    if reach == 1.0 { distance } else { distance / reach }
}

fn lod_bytes(
    m: &dyn GuestMemory,
    view: SceneView<'_>,
    table: u32,
    handle: u32,
    body: u32,
    distance: f32,
    radius: f32,
) -> Result<(u8, u8)> {
    if view.force_full_lod(m)? != 0 || m.u32(at(body, 4)?)? & (1 << 19) != 0 {
        return Ok((255, 255));
    }
    let object = tag(m, table, m.u32(body)?)?;
    let model = m.u32(at(object, 0x38)?)?;
    if model == NONE {
        return Ok((0, 0));
    }
    let root = lights::root_owner(m, handle)?;
    let model = if root != handle {
        let objects = Pool::read(m, ptr(m, OBJECTS)?, 12)?;
        let root_body = objects.body(m, root)?;
        let root_object = tag(m, table, m.u32(root_body)?)?;
        let root_model = m.u32(at(root_object, 0x38)?)?;
        if root_model == NONE {
            model
        } else {
            root_model
        }
    } else {
        model
    };
    let distances = at(tag(m, table, model)?, 0x28)?;
    let range = (4i32 - i32::from(m.u16(at(distances, 0x24)?)?)).clamp(0, 4);
    let range_end = if range == 0 {
        view.default_distance(m)?
    } else {
        m.f32(at(distances, 0xc + range as u32 * 4)?)?
    };
    let near = m.f32(distances)?;
    let near_start = m.f32(at(distances, 4)?)?;
    let [span_scale, min, scale] = view.fade(m)?;
    let span = radius * span_scale;
    let one = view.one(m)?;
    let inputs = [range_end, near, near_start, span, min, one, scale];
    if !inputs.into_iter().all(f32::is_finite) {
        return Err(Refusal::Unsupported(UnsupportedRefusal::LodInputs {
            values: inputs.map(f32::to_bits),
        }));
    }
    let (visible, detail) = fades(distance, span, range_end, min, near, near_start, one);
    let byte = |v: f32| -> Result<u8> {
        // The CRT helper truncates the x87 product to an integer.
        let scaled = f64::from(v) * f64::from(scale);
        if !(0.0..=255.0).contains(&scaled) {
            return Err(Refusal::Unsupported(UnsupportedRefusal::LodByte {
                bits: v.to_bits(),
            }));
        }
        Ok(scaled as u8)
    };
    Ok((byte(visible)?, byte(detail)?))
}

pub(super) fn section_flags(m: &dyn GuestMemory, view: SceneView<'_>, vis: u32, tags: u32, flags: u16) -> Result<u32> {
    let flags = u32::from(flags);
    let mut section = ((((flags >> 2) & 0x2c00) | (flags & 0x4000)) >> 9) | ((flags & 0x200) << 5);
    if view.vis_flags(m, vis)? as u8 & 0x80 != 0 {
        section |= 1;
    }
    if view.category(m)? == 3 {
        let sky = view.sky(m)?;
        if sky != NONE
            && flags & 0x400 == 0
            && view.sky_fade_fraction(m)? == view.epsilon(m)?
            && m.u8(tag(m, tags, sky)?)? & 2 == 0
        {
            section |= 0x100;
        }
        if view.sky_flat_ambient(m)? == 0 || flags & 0x400 != 0 {
            section |= 0x80;
        }
    }
    Ok(section)
}

pub(super) fn build(m: &dyn GuestMemory, cpu: &CpuAbi, detail: LodDetail) -> (SceneList, Result<Output>) {
    (SceneList::ObjectSetup, setup(m, cpu, detail))
}

/// [`super::residency_request`].
pub(super) fn residency_request(m: &dyn GuestMemory, resource: u32, request: bool) -> ResidencyRequest {
    let mut staged = Staged::new(m);
    match residency::touch(&mut staged, resource, request) {
        Ok(resident) => {
            let writes = staged.finish().writes.into_iter().map(|w| (w.addr, w.bytes.slice().to_vec())).collect();
            ResidencyRequest::Made { resident, writes }
        }
        Err(Refusal::Residency) => ResidencyRequest::NeedsGuestService,
        Err(_) => ResidencyRequest::Unreadable,
    }
}

/// `0x0012de70(resource, 3)`: whether the block is resident, and the
/// cache stamp or miss count the call writes.
pub(super) fn touch_resource(m: &dyn GuestMemory, resource: u32) -> Result<(bool, Output)> {
    let mut staged = Staged::new(m);
    let resident = residency::touch(&mut staged, resource, true)?;
    Ok((resident, staged.finish()))
}

/// The point an object's distance (LOD and fade) is taken from: the
/// headset's eyes (`immersive::gather_origin`), else the retail camera's.
fn eye_origin(camera: [f32; 3], eyes: Option<[f32; 3]>) -> [f32; 3] {
    eyes.filter(|p| p.iter().all(|v| v.is_finite())).unwrap_or(camera)
}

fn projected(m: &dyn GuestMemory, view: SceneView<'_>, body: u32) -> Result<([f32; 3], f32, f32, f32)> {
    let [px, py, pz] = m.vec3(at(body, 0x30)?)?;
    let radius = m.f32(at(body, 0x3c)?)?;
    let projection = view.projection(m)?;
    let [x, y, z, w] = projection.depth_row;
    let depth = (((z * pz + y * py) + x * px) + w).abs();
    let [min_depth, size_factor] = view.projection_scales(m)?;
    let depth = if depth > min_depth { depth } else { min_depth };
    let pixel_size = (((projection.pixel_scale / depth) * radius) * size_factor)
        * projection.object_size_scale;
    let [cx, cy, cz] = eye_origin(projection.camera, native_render::immersive::gather_origin());
    let (dx, dy, dz) = (
        f64::from(px) - f64::from(cx),
        f64::from(py) - f64::from(cy),
        f64::from(pz) - f64::from(cz),
    );
    let distance =
        (((dz * dz + dy * dy) + dx * dx).sqrt() * f64::from(projection.distance_scale)) as f32;
    let values = [px, py, pz, radius, depth, pixel_size, distance];
    if !values.into_iter().all(f32::is_finite) {
        return Err(Refusal::Unsupported(UnsupportedRefusal::Projection {
            values: values.map(f32::to_bits),
        }));
    }

    Ok(([px, py, pz], radius, pixel_size, distance))
}

fn setup(m: &dyn GuestMemory, cpu: &CpuAbi, lod: LodDetail) -> Result<Output> {
    fp_supported(cpu)?;
    if cpu.x87.control != 0x027f || cpu.x87.tag != 0xffff {
        return Err(Refusal::Unsupported(UnsupportedRefusal::X87State {
            control: u32::from(cpu.x87.control),
            tag: u32::from(cpu.x87.tag),
        }));
    }
    let vis = cpu.esi;
    // Any view the guest sets up: the body reads `vis` only through the
    // list pointer (`+0x14`), the flags (`+0x2a60`), the eye (`+0x2a68`)
    // and the kind (`+0x2a78`), and compares the kind only with 0, 1 and 2
    // (`0x001337a1`, `0x00133a47`, `0x00133a64`). The main view is kind 0,
    // the light view 1 or 2 and any other kind, such as the menus' model
    // view, takes none of the three arms.
    let kind = m.u32(at(vis, VIEW_KIND)?)?;
    let list_addr = ptr(m, at(vis, 0x14)?)?;
    let list = List::read(m, list_addr)?;
    let index = u32::from(stack(m, cpu, 4)? as u16);
    if index as usize >= list.count {
        return Err(Refusal::Layout);
    }
    let handle = m.u32(at(list.column(m, 0xc)?, index * 4)?)?;
    let objects = Pool::read(m, ptr(m, OBJECTS)?, 12)?;
    let body = objects.body(m, handle)?;
    let (centre, radius, pixel_size, distance) = projected(m, SceneView::Guest, body)?;

    let tags = ptr(m, TAGS)?;
    let (opacity, _) = lod_bytes(m, SceneView::Guest, tags, handle, body, distance, radius)?;
    let row_flags = m.u16(at(list.column(m, 8)?, index * 2)?)?;
    let flags = section_flags(m, SceneView::Guest, vis, tags, row_flags)?;
    let mask = if row_flags & 0x800 == 0 {
        m.u16(at(list.column(m, 0x14)?, index * 2)?)?
    } else {
        u16::MAX
    };
    let explicit_retry = stack(m, cpu, 8)? as u8 != 0;
    let scene = Scene {
        tags,
        lod,
        private: false,
        geometry: None,
        view: SceneView::Guest,
        carry: None,
        published: None,
        objects,
        frame: m.u32(FRAME)?,
        vis,
        kind,
        retry: kind == 2 || explicit_retry,
    };
    let mode = if mask == u16::MAX { 1 } else { 0x40 };
    let mut state = ObjectState {
        centre,
        radius,
        pixels: pixel_size,
        distance,
        opacity,
        lock_pose: row_flags & 0x200 != 0,
        flags,
        mode: mode | 0x208,
        clip_mask: mask,
        group: stack(m, cpu, 16)?,
        group_cookie: m.u32(cpu.esp.checked_sub(0x20).ok_or(Refusal::Layout)?)?,
        group_counter: stack(m, cpu, 12)?,
        attachment: NONE,
        mirror_alpha: 0.0,
        effect_alpha: 0.0,
        group_depth: 0.0,
        mirror_mode: false,
    };
    let mut staged = Staged::new(m);
    let mut prepared = sections::prepare(&mut staged, scene, handle, state)?;
    if explicit_retry {
        prepared.first_person = false;
        state.flags = (state.flags & !2) | 4;
    } else if prepared.first_person && kind == 1 {
        state.flags &= !4;
    }
    let mut tail_registers = None;
    if opacity == 0 {
        let column = list.column(m, 8)?;
        let address = mark_no_draw(&mut staged, column, index)?;
        tail_registers = Some((address, column));
    } else if prepared.effect_flags & 2 == 0 || kind == 0 {
        let descend = stack(m, cpu, 20)? as u8 != 0;
        Walk {
            scene,
            ancestors: Vec::new(),
            private_groups: 0,
            records: Default::default(),
            overlaid: Default::default(),
        }
        .visit(&mut staged, handle, &prepared, state, descend, false)?;
    }
    let mut out = staged.finish();
    if let Some((ecx, edx)) = tail_registers {
        out.ecx = Some(ecx);
        out.edx = Some(edx);
    }
    out.al = Some(u8::from(prepared.first_person));
    Ok(out)
}

fn mark_no_draw(m: &mut Staged<'_>, column: u32, index: u32) -> Result<u32> {
    let address = at(column, index * 2)?;
    let flags = m.u8(address)?;
    m.set_u8(address, flags | 1)?;
    Ok(address)
}

/// Layer-3 section inputs selected on a private overlay of the game's
/// current state. The overlay owns every palette, cache and record write.
pub struct DisplaySection {
    pub section: u16,
    pub implementation: usize,
    /// The record's lightmap placement (`+0xc` bits 18..28, `0x7ff` for
    /// none): a placed record of implementation 1 draws with the streams
    /// its placement gives (`scene_extract::layout::structure_lit`).
    pub placement: u16,
    pub rows: Vec<frame_scene::Row>,
    /// The record's fade byte (`+0x1a`): below `0xff` its draws take the
    /// polygon stipple's pattern for it (docs/engine/native-render/objects/native-objects-fade.md).
    pub fade: u8,
    /// The record's parts and the layers each draws in, in part order,
    /// for [`frame_models`] ([`record_parts`]); empty for
    /// [`display_model`].
    pub parts: Vec<DisplayPart>,
    /// What the item build left out of the record, each with its cause
    /// (the whole record, or one of its parts): for the object ledger.
    pub skipped: Vec<String>,
    /// The record's parts whose material is a native family's (Halo 1's),
    /// which the item build hands over without reading their shader
    /// (`first_person_items::Native`): drawn by the family, not as items.
    pub native: Vec<engine::render::light_gather::first_person_items::Native>,
    /// What the object's PRT entry gives layer 5's draws of the record
    /// (`scene_extract::layout::prt::read_entry`, on the walk's overlay,
    /// where the setup built the entry: `engine::render::prt`).
    pub prt: std::result::Result<scene_extract::layout::prt::EntryRead, frame_scene::LayerObjectRefusal>,
}

/// One part of a [`DisplaySection`], as the main view's item build
/// `0x00041040` makes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayPart {
    pub part: u8,
    /// The shader it draws: the record's override, else its material's.
    pub shader: u32,
    /// The shader's level of detail its layers are of (`0x0001bf50`).
    pub level: u8,
    /// The level's layers: bit `n` draws in world layer `n`, bit 15 in
    /// the sorted list (slot 9).
    pub layers: u32,
    /// With bit 15, the sorted entry's key.
    pub sorted: Option<engine::render::light_gather::first_person_items::SortedKey>,
}

/// The overlay's record table a [`record_parts`] pass hands the record
/// loop: `0x004c8740` holds 32 indices.
const RECORD_TABLE: u32 = 32;

/// Each of the overlay's `count` records' parts, by record. The main
/// view's record walk `0x00044ac0` gives each record's parts to
/// `0x000449e0`, `0x00045ce0`, `0x000460d0` and `0x00041040` (kind 0, the
/// group 31, the and-mask -1, the or-mask 0; `0x00044bb0`..`0x00044c5c`),
/// the same calls as the first person's record loop
/// (`first_person_items::records`, `0x0003fe60`..`0x0003ff93`), which is
/// handed the records [`RECORD_TABLE`] at a time and keeps its own lists
/// (`first_person_items::mounted_records_by`: no read of scene list 0 or
/// the sorted list, whose sorted index starts at 0 each pass). A part that loop skips (kind 0 or 5, no shader, no visible
/// subpart, the bit-21 skip) draws nothing, as in the game.
///
/// The parts are the mounted models' (`parts`): one_frame never fills
/// the guest's geometry cache (section `+0x34`), so a model only the
/// native renderer loaded (a weapon on the ground, a grenade) would read
/// no parts there and draw nothing.
fn record_parts(
    m: &mut Staged<'_>, count: u32, parts: &MountedSections<'_>, view: SceneView<'_>,
) -> Result<RecordParts> {
    use engine::render::light_gather::first_person_items as items;
    let mut out = vec![Vec::new(); count as usize];
    let mut skipped = vec![Vec::new(); count as usize];
    let mut native = vec![Vec::new(); count as usize];
    for first in (0..count).step_by(RECORD_TABLE as usize) {
        let n = (count - first).min(RECORD_TABLE);
        m.set_u32(items::RECORD_COUNT, n)?;
        for i in 0..n {
            m.set_u16(items::RECORDS + 2 * i, (first + i) as u16)?;
        }
        let made = items::mounted_records_by(&*m, 0, parts, view.items()).map_err(|_| Refusal::PartItems)?;
        for s in made.skipped {
            let why = match s.part {
                Some(part) => format!("part {part}: {}", s.why),
                None => s.why,
            };
            skipped.get_mut(usize::from(s.record)).ok_or(Refusal::Layout)?.push(why);
        }
        for p in made.native {
            native.get_mut(usize::from(p.record)).ok_or(Refusal::Layout)?.push(p);
        }
        for p in made.made {
            let parts = out.get_mut(usize::from(p.record)).ok_or(Refusal::Layout)?;
            parts.push(DisplayPart {
                part: u8::try_from(p.part).map_err(|_| Refusal::Layout)?,
                shader: p.shader,
                level: u8::try_from(p.level).map_err(|_| Refusal::Layout)?,
                layers: p.layers,
                sorted: p.key,
            });
        }
    }
    Ok((out, skipped, native))
}

/// [`record_parts`]' answer, by record: the items' parts, what was left
/// out, the native family's parts.
type RecordParts = (
    Vec<Vec<DisplayPart>>,
    Vec<Vec<String>>,
    Vec<Vec<engine::render::light_gather::first_person_items::Native>>,
);

/// Section node remaps from the native renderer's mounted models, so no
/// section reads the guest's geometry resource cache.
#[derive(Clone, Copy)]
pub enum DisplayGeometry<'a> {
    /// One model's remaps; any other model is refused.
    One { model: u32, node_maps: &'a [Vec<u8>] },
    /// Every mounted model's remaps, by model tag.
    Mounted(&'a dyn Fn(u32) -> Option<&'a [Vec<u8>]>),
}

impl<'a> DisplayGeometry<'a> {
    /// `model`'s section remaps, when mounted.
    pub fn node_maps(self, model: u32) -> Option<&'a [Vec<u8>]> {
        match self {
            Self::One { model: m, node_maps } => (m == model).then_some(node_maps),
            Self::Mounted(maps) => maps(model),
        }
    }
}

/// The mounted models' section parts, by model tag: what [`frame_models`]
/// makes each record's items from ([`record_parts`]).
pub type MountedSections<'a> =
    dyn Fn(u32) -> Option<&'a [engine::render::light_gather::first_person_items::SectionParts]> + 'a;

/// A loaded render model's section parts in disc order, undrawn kinds
/// included, as [`MountedSections`] gives them: the fields the item walk
/// reads of each 0x48-byte part. `native` says of a material (by index)
/// whether its shader is a native family's (a Halo 1 group,
/// `tags_material::Drawn::Halo1`): the walk hands those parts over
/// without reading their shader (`ModelPart::native`).
pub fn section_parts(
    geometry: &tags::model::RenderModelGeometry,
    native: &dyn Fn(u16) -> bool,
) -> Vec<engine::render::light_gather::first_person_items::SectionParts> {
    use engine::render::light_gather::first_person_items::{ModelPart, SectionParts};
    geometry
        .sections
        .iter()
        .map(|s| SectionParts {
            has_subparts: !s.geometry.subparts.is_empty(),
            subparts: s.geometry.subparts.iter().map(|p| (p.first_index, p.index_count)).collect(),
            parts: s
                .geometry
                .parts
                .iter()
                .map(|p| ModelPart {
                    kind: p.kind,
                    flags: p.flags,
                    material: p.material,
                    first_subpart: p.first_subpart as i16,
                    subpart_count: p.subpart_count as i16,
                    size: u32::from_le_bytes(p.raw[0x2c..0x30].try_into().expect("a mode part is 0x48 bytes")),
                    native: native(p.material),
                })
                .collect(),
        })
        .collect()
}

/// Produce an ordinary third-person object's records without publishing
/// any renderer, resource, lighting, animation or simulation state.
pub fn display_model(
    m: &dyn GuestMemory, handle: u32, lod: LodDetail, geometry: Option<DisplayGeometry<'_>>,
) -> Option<(frame_scene::ObjectFrame, u32, Vec<DisplaySection>)> {
    display_model_why(m, handle, lod, geometry).ok()
}

/// [`display_model`], with why an object has no single display record.
pub fn display_model_why(
    m: &dyn GuestMemory, handle: u32, lod: LodDetail, geometry: Option<DisplayGeometry<'_>>,
) -> std::result::Result<(frame_scene::ObjectFrame, u32, Vec<DisplaySection>), String> {
    let mut models =
        model_records(m, SceneView::Guest, handle, lod, geometry, None, None).map_err(|why| format!("{why:?}"))?;
    match models.len() {
        1 => Ok(models.pop().unwrap()),
        n => Err(format!("{n} records (suppressed, faded out or no model selected when 0)")),
    }
}

type ModelSections = (frame_scene::ObjectFrame, u32, Vec<DisplaySection>);

/// The root and its drawable attachments, in record order. A suppressed
/// object or one without a selected model contributes no records.
/// The root and its attachments' records for one_frame. Sections remap
/// their nodes from `mounted`, the native renderer's models, and their
/// parts are `parts`' sections of the same models. Both the main view
/// (`records.view`) and the mirror's copy with its first-person owner
/// cleared borrow the same objects from [`publish_records`]. An object
/// absent from `records` is refused (`LightingRefusal::Unpublished`).
pub fn frame_models(
    m: &dyn GuestMemory, records: &frame_scene::ObjectRecords, view: &frame_scene::ViewRecord,
    handle: u32, lod: LodDetail, mounted: DisplayGeometry<'_>, parts: &MountedSections<'_>,
) -> std::result::Result<Vec<ModelSections>, FrameModelsError> {
    let view = SceneView::Record(view);
    model_records(m, view, handle, lod, Some(mounted), Some(parts), Some(records)).map_err(|why| match why {
        // The frame step reads matrices and never builds them
        // (docs/engine/sim-bridge/sim-render-split.md, "2. Node matrices"): a pose
        // no tick has built yet is a named gap, not a refusal to panic on.
        Refusal::Palette(PaletteRefusal::DirtyPose { section }) => FrameModelsError::DirtyPose { section },
        // Retail evaluates the attachment's object function (and animation
        // callbacks) for its alpha; the native stage has no evaluator.
        Refusal::ObjectModel(ObjectModelRefusal::FunctionOverlay { attachment, function, flags }) => {
            FrameModelsError::FunctionOverlay { attachment, function, flags }
        }
        other => FrameModelsError::Refused(format!("{other:?}")),
    })
}

/// Why [`frame_models`] has no records for an object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameModelsError {
    /// The object's node matrices are stale (body flag bit 30) and a drawn
    /// section is pose-dependent: no tick has run its tick-end build since
    /// the pose went dirty (`engine::tick_poses`), and the frame step
    /// cannot evaluate it. The object draws nothing until a tick builds it.
    DirtyPose { section: u8 },
    /// The model's function-overlay attachment `attachment` has an object
    /// function `function` the render cannot answer: an export name (the
    /// built-in names 0, `one` and `zero` are answered) or body `+0xc0`
    /// bit 9 set in `flags` (a scripted override). The object draws
    /// nothing.
    FunctionOverlay { attachment: u32, function: u32, flags: u16 },
    /// Any other refusal, as its text.
    Refused(String),
}

impl std::fmt::Display for FrameModelsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DirtyPose { section } => {
                write!(f, "Palette(dirty pose: section {section} is pose-dependent)")
            }
            Self::FunctionOverlay { attachment, function, flags } => write!(
                f,
                "function overlay: attachment {attachment:#x}, object function {function:#x}, body +0xc0 {flags:#x} (an export function or scripted override; not answered by the render)"
            ),
            Self::Refused(why) => f.write_str(why),
        }
    }
}

/// `parts`: one_frame's walk ([`frame_models`]), with the attachments and
/// each record's parts; `None` for the display views' root alone.
/// `published`: the frame path's records ([`frame_models`]).
fn model_records<'v>(
    m: &dyn GuestMemory, view: SceneView<'v>, handle: u32, lod: LodDetail, geometry: Option<DisplayGeometry<'_>>,
    parts: Option<&MountedSections<'_>>, published: Option<&'v frame_scene::ObjectRecords>,
) -> Result<Vec<ModelSections>> {
    let attachments = parts.is_some();
    let objects = Pool::read(m, ptr(m, OBJECTS)?, 12)?;
    let body = objects.body(m, handle)?;
    if sections::suppressed(m, objects, handle)? {
        return Ok(Vec::new());
    }
    let (centre, radius, pixels, distance) = projected(m, view, body)?;
    // The frame path carries each object's LOD and permutation rows from
    // frame to frame, as retail's lighting record does (`lod_carry`).
    let carry = attachments.then(lod_carry::Carry::shared);
    let scene = Scene {
        tags: ptr(m, TAGS)?, objects, frame: view.frame(m)?, vis: MAIN_VIS,
        kind: 0, retry: false, lod, private: true, geometry, view, carry: carry.as_ref(), published,
    };
    let tags = scene.tags;
    // LOD Distance's reach carries the disappear and fade distances out
    // (`frame_types::draw_reach`); the guest's own setup call above keeps
    // the retail ones.
    let (opacity, _) = lod_bytes(m, view, scene.tags, handle, body, reach_distance(distance, draw_reach::objects()), radius)?;
    // The display gather supplies the object set, without the optional
    // secondary clipping plane, restriction list, or cluster subpart mask.
    if opacity == 0 {
        return Ok(Vec::new());
    }
    let parent = m.u32(at(body, 0x14)?)?;
    let view_flags = view.vis_flags(m, MAIN_VIS)?;
    // A fading object draws (`frame_models`: each record's fade byte
    // masks its draws with the stipple, `DisplaySection::fade`); the
    // display views have no stipple to draw it with.
    if (!attachments && opacity != u8::MAX)
        || (!attachments && parent != NONE)
        || view_flags & 0x201 != 0
    {
        return Err(Refusal::ObjectModel(ObjectModelRefusal::Presentation {
            opacity,
            parent,
            view_flags,
        }));
    }
    let state = ObjectState {
        centre, radius, pixels, distance, opacity, lock_pose: false,
        flags: section_flags(m, view, MAIN_VIS, scene.tags, 0xf000)?, mode: 1 | 0x208, clip_mask: u16::MAX,
        group: 31, group_cookie: NONE, group_counter: 0, attachment: NONE,
        mirror_alpha: 0., effect_alpha: 0., group_depth: 0., mirror_mode: false,
    };
    // The frame path's walk holds its objects' lighting records itself
    // (`cache_store`); the display views read the guest's cache.
    let mut overlay = match published {
        Some(published) => Staged::new(m).holding(cache_store::Records::new(published)),
        None => Staged::new(m),
    };
    overlay.set_u32(palette::PALETTE_CURSOR, 0)?;
    // The view's PRT entries start empty with its palettes
    // (`engine::render::prt`; the walk's own, in the overlay).
    overlay.set_u32(engine::render::prt::ENTRY_COUNT, 0)?;
    let prepared = sections::prepare(&mut overlay, scene, handle, state)?;
    // Function and variant overlays draw in the frame step: `Walk::visit`
    // runs the function overlay's pass (group kind 3, alpha from bab40),
    // each variant overlay's (the shield impact and overshield, the hlmt
    // row's shader on records with bit 15, `0x0004bf8f`..`0x0004c032`) and
    // then the base record (none under a function overlay: the hologram
    // replaces it). First person and camouflage,
    // and any overlay in the display views (no visit), stay named
    // refusals.
    if prepared.first_person || prepared.overlay.is_some()
        || (!attachments && (prepared.function_overlay.is_some()
            || prepared.variant_overlays.iter().any(Option::is_some)))
    {
        return Err(Refusal::ObjectModel(ObjectModelRefusal::RootOverlay {
            first_person: prepared.first_person,
            camo: prepared.overlay.is_some(),
            function: prepared.function_overlay.is_some(),
            variants: prepared.variant_overlays.iter().any(Option::is_some),
        }));
    }
    // These scratch records are private and start where the main view's
    // reset leaves them ([`reset_records`]); a full guest list cannot stop
    // a fresh display record. The palette still respects the live model
    // cache. An overlay record's shader takes a fresh slot of the override
    // table too, or a full guest table would draw it with the base material.
    reset_records(&mut overlay)?;
    overlay.set_u32(records::CURRENT_VIS, MAIN_VIS)?;
    let mut walk = Walk { scene, ancestors: Vec::new(), private_groups: 0, records: Default::default(), overlaid: Default::default() };
    if attachments {
        walk.visit(&mut overlay, handle, &prepared, state, true, false)?;
    } else {
        walk.emit(&mut overlay, &prepared, state, true)?;
    }
    let overlaid = walk.overlaid.take();
    // What the setup chose is what the next frame's hysteresis reads, as
    // in retail, whatever the item build makes of the records.
    if let Some(carry) = &carry {
        carry.keep(&overlay, objects, scene.frame)?;
    }
    let count = overlay.u32(records::COUNT)?;
    // one_frame draws each part in the layers its item names.
    let (mut parts, mut skipped, mut native) = match parts {
        Some(mounted) => record_parts(&mut overlay, count, mounted, view)?,
        None => (Vec::new(), Vec::new(), Vec::new()),
    };
    let read = crate::native_world::Mem(&mut overlay);
    use scene_extract::layout::object_lighting::LightingRead;
    use scene_extract::layout::{object_nodes, object_walk, objects, skip};
    use scene_extract::GuestRead;
    let mut models: Vec<ModelSections> = Vec::new();
    for i in 0..count {
        let addr = skip::RENDER_RECORDS + i * skip::RENDER_RECORD_SIZE;
        let model = read.read_u32(addr + object_nodes::RECORD_MODEL).ok_or(Refusal::Layout)?;
        let lighting = read
            .read_u32(addr + objects::RECORD_LIGHTING)
            .ok_or(Refusal::Lighting(LightingRefusal::RenderRecordPointer {
                record: addr,
            }))?;
        let owner = read.read_u32(lighting).ok_or(Refusal::Lighting(
            LightingRefusal::RenderRecordOwner {
                record: addr,
                lighting,
            },
        ))?;
        // An object's overlay pass and its base records are not adjacent
        // (the pass walks the children between them) and the caller keeps
        // one entry per (object, model), so only an overlaid object's
        // records join its first entry; other objects keep retail's
        // record-order entries (a second record group stays its own).
        let joins = |object: u32| overlaid.contains(&object);
        let found = if joins(owner) {
            models.iter().position(|(object, datum, _)| (object.handle, *datum) == (owner, model))
        } else {
            models.len().checked_sub(1).filter(|&l| (models[l].0.handle, models[l].1) == (owner, model))
        };
        let slot = match found {
            Some(slot) => slot,
            None => {
            // Its lighting is the record the setup lit (the walk's own on
            // the frame path), never the render-state cache's.
            let mut frame = objects::read_object_unlit(&read, owner).ok_or(Refusal::ObjectModel(
                ObjectModelRefusal::OwnerRead { object: owner },
            ))?;
            frame.lighting = Some(frame_scene::Lighting::read(&read, lighting).ok_or(
                Refusal::Lighting(LightingRefusal::LightingRead { lighting, owner }),
            )?);
            models.push((frame, model, Vec::new()));
            models.len() - 1
            }
        };
        let (_, _, sections) = &mut models[slot];
        let word = read.read_u32(addr).ok_or(Refusal::Layout)?;
        if word & (object_walk::RECORD_AUX_STATE | object_walk::RECORD_STENCIL_MARK) != 0 {
            return Err(Refusal::Unsupported(UnsupportedRefusal::RecordWord {
                record: addr,
                word,
            }));
        }
        let key = read.read_u32(addr + object_nodes::RECORD_KEY).ok_or(Refusal::Layout)?;
        sections.push(DisplaySection {
            section: ((key >> 9) & 0x1ff) as u16,
            implementation: object_nodes::record_implementation(word),
            placement: ((key >> 18) & 0x7ff) as u16,
            // The fade byte is the third byte of the word at `+0x18`.
            fade: (read.read_u32(addr + 0x18).ok_or(Refusal::Layout)? >> 16) as u8,
            rows: object_nodes::node_rows(&read, addr)
                .map_err(|_| Refusal::Palette(PaletteRefusal::NodeRows { record: addr }))?,
            parts: parts.get_mut(i as usize).map(std::mem::take).unwrap_or_default(),
            skipped: skipped.get_mut(i as usize).map(std::mem::take).unwrap_or_default(),
            native: native.get_mut(i as usize).map(std::mem::take).unwrap_or_default(),
            prt: scene_extract::layout::prt::read_entry(&read, addr),
        });
    }
    functions::fill(&overlay, tags, published, &mut models);
    Ok(models)
}

struct Walk<'a, 'v, 'c> {
    scene: Scene<'a, 'v, 'c>,
    ancestors: Vec<u32>,
    /// The group counter of a private walk, which has no guest counter
    /// (`ObjectState::group_counter` is 0): the walk numbers its own groups.
    private_groups: u32,
    /// Each record `emit` wrote, with the object whose cache record its
    /// lighting points into: a private walk's records name no owner the
    /// guest's bodies confirm (`viewmodels::extract`).
    records: std::cell::RefCell<Vec<WrittenRecord>>,
    /// Objects that drew a function overlay pass: their base records come
    /// after the pass's (children between), and join its entry.
    overlaid: std::cell::RefCell<Vec<u32>>,
}

/// A render record `Walk::emit` wrote.
pub(super) struct WrittenRecord {
    pub record: u16,
    pub owner: u32,
    pub lighting: u32,
}

impl Walk<'_, '_, '_> {
    fn visit(
        &mut self,
        m: &mut Staged<'_>,
        handle: u32,
        prepared: &Prepared,
        mut state: ObjectState,
        descend: bool,
        overlay_only: bool,
    ) -> Result<()> {
        let mut emit = true;
        if !prepared.models.is_empty() && !overlay_only {
            let mut group_set = false;
            // Camouflage takes a group from the guest's counter, which a
            // private walk has none of. Variant overlays take no group.
            if self.scene.private && state.group_counter == 0 && prepared.overlay.is_some() {
                return Err(Refusal::Unsupported(UnsupportedRefusal::Overlay {
                    object: handle,
                    camo: prepared.overlay.is_some(),
                    function: prepared.function_overlay.is_some(),
                    variants: prepared.variant_overlays.iter().flatten().count() as u32,
                }));
            }
            // Both overlay groups sort by this object's centre in the same view.
            let group_depth = if prepared.function_overlay.is_some() || prepared.overlay.is_some() {
                Self::depth(state.centre, self.scene.view.eye_forward(m, self.scene.vis)?)?
            } else {
                state.group_depth
            };
            if let Some(overlay) = &prepared.function_overlay {
                self.overlaid.borrow_mut().push(handle);
                // The function overlay is the hologram's (hlmt `+0xf0`, the
                // shader the object's own model has none of: regret_holo
                // names the solid prophet's render model, and Elites, whose
                // `+0xf0` is none, take no function overlay). Its parts take
                // the cookie-3 group's handler (`0x000423c0`), which draws
                // every part with the overlay's shader (`0x00044c90`'s last
                // argument 1), so only that shader's layers (21) draw. The
                // overlay replaces the base records, as camouflage does; a
                // base record kept in group 31 draws the solid model.
                let mut overlay_state = state;
                overlay_state.group_depth = group_depth;
                self.allocate_group(m, &mut overlay_state, 3)?;
                group_set = true;
                state = overlay_state;
                emit = false;
                let pass = ObjectState {
                    flags: overlay_state.mode,
                    mode: 0,
                    attachment: overlay.attachment,
                    effect_alpha: overlay.alpha,
                    ..overlay_state
                };
                self.visit(m, handle, prepared, pass, true, true)?;
            }
            if let Some(overlay) = &prepared.overlay {
                if !group_set {
                    self.allocate_group(m, &mut state, 1)?;
                }
                // Camo draws instead of the base record. Both passes
                // independently traverse attachments.
                let pass = ObjectState {
                    flags: state.mode,
                    mode: 0,
                    attachment: overlay.attachment,
                    mirror_alpha: overlay.alpha,
                    mirror_mode: true,
                    group_depth,
                    ..state
                };
                self.visit(m, handle, prepared, pass, true, true)?;
                emit = false;
            }
            for overlay in prepared.variant_overlays.iter().flatten() {
                let pass = ObjectState {
                    flags: state.flags | 0x8000,
                    attachment: overlay.attachment,
                    effect_alpha: overlay.alpha,
                    ..state
                };
                self.visit(m, handle, prepared, pass, false, true)?;
            }
        }
        if emit {
            self.emit(m, prepared, state, descend)?;
        }
        if !descend || prepared.first_person {
            return Ok(());
        }
        if self.ancestors.len() == MAX_CHILD_DEPTH || self.ancestors.contains(&handle) {
            return Err(Refusal::Layout);
        }
        self.ancestors.push(handle);
        let body = self.scene.objects.body(m, handle)?;
        let mut child = m.u32(at(body, 0x10)?)?;
        for _ in 0..self.scene.objects.end {
            if child == NONE {
                break;
            }
            if self.ancestors.contains(&child) {
                return Err(Refusal::Layout);
            }
            // The first person's owner (the player's unit seated in this
            // vehicle) draws as the first-person models, which the first-
            // person stage mounts: its rows' models (arms, hands) are not
            // in the objects' coverage, so preparing them here refused the
            // whole vehicle's walk ("node maps: model .. is not mounted").
            // A walk on mounted geometry skips it, as the frame step skips it as a root.
            if self.scene.geometry.is_some() && !self.scene.retry && child == self.scene.view.first_person_owner(m)? {
                let body = self.scene.objects.body(m, child)?;
                child = m.u32(at(body, 0xc)?)?;
                continue;
            }
            let mut child_state = ObjectState {
                clip_mask: u16::MAX,
                mode: (state.mode & !0x40) | 1,
                ..state
            };
            self.split_weapon(m, child, &mut child_state)?;
            let child_setup = sections::prepare(m, self.scene, child, child_state)?;
            self.visit(m, child, &child_setup, child_state, true, overlay_only)?;
            let body = self.scene.objects.body(m, child)?;
            child = m.u32(at(body, 0xc)?)?;
        }
        self.ancestors.pop();
        if child != NONE {
            return Err(Refusal::Layout);
        }
        Ok(())
    }

    fn depth(centre: [f32; 3], (eye, forward): ([f32; 3], [f32; 3])) -> Result<f32> {
        let x = (centre[0] - eye[0]) * forward[0];
        let y = (centre[1] - eye[1]) * forward[1];
        let z = (centre[2] - eye[2]) * forward[2];
        let depth = (z + y) + x;
        if depth.is_finite() {
            Ok(depth)
        } else {
            Err(Refusal::ObjectModel(ObjectModelRefusal::Depth {
                bits: depth.to_bits(),
            }))
        }
    }

    /// Retail takes the next group from the counter its caller passes
    /// (`[counter]++`). A private walk is no retail call and passes none: its
    /// records only feed the section and part reads, which ignore the group
    /// number, so it counts its own.
    fn allocate_group(&mut self, m: &mut Staged<'_>, state: &mut ObjectState, cookie: u32) -> Result<()> {
        let next = if self.scene.private && state.group_counter == 0 {
            let next = self.private_groups;
            self.private_groups = next.wrapping_add(1);
            next
        } else {
            let next = m.u32(state.group_counter)?;
            m.set_u32(state.group_counter, next.wrapping_add(1))?;
            next
        };
        state.group = next;
        state.group_cookie = cookie;
        Ok(())
    }

    fn emit(
        &self,
        m: &mut Staged<'_>,
        prepared: &Prepared,
        state: ObjectState,
        descend: bool,
    ) -> Result<()> {
        let mut first_owner = None;
        for model in &prepared.models {
            let mut record_state = state;
            let owner = m.u32(model.lighting)?;
            if !descend && *first_owner.get_or_insert(owner) != owner {
                continue;
            }
            self.split_weapon(m, owner, &mut record_state)?;
            for (region, &section) in model.sections.iter().enumerate() {
                let record = ObjectRecord {
                    section: if section == u8::MAX {
                        NONE
                    } else {
                        u32::from(section)
                    },
                    selector: model.selector,
                    node_count: model.node_count,
                    flags: record_state.flags
                        | record_state.mode
                        | model.draw_flags
                        | (u32::from(prepared.first_person) << 10),
                    model: model.datum,
                    palette: model.palette,
                    region: region as u32,
                    lighting: model.lighting,
                    clip_mask: record_state.clip_mask,
                    opacity: record_state.opacity,
                    attachment: record_state.attachment,
                    pixels: record_state.pixels,
                    group: record_state.group,
                    group_cookie: record_state.group_cookie,
                    clip_flags: model.attributes[region],
                    full_rect: prepared.effect_flags & 0xa == 0xa,
                    empty_rect: prepared.effect_flags & 0x12 == 0x12,
                    mirror_mode: record_state.mirror_mode,
                    mirror_alpha: record_state.mirror_alpha,
                    effect_alpha: record_state.effect_alpha,
                    group_depth: record_state.group_depth,
                    sphere: (record_state.centre, record_state.radius),
                };
                let writes = record.plan(
                    m,
                    self.scene.lod.pixel_multiplier(),
                    self.scene.geometry.is_some(),
                    self.scene.frame_path(),
                )?;
                let before = m.u32(records::COUNT)?;
                m.apply(writes)?;
                if m.u32(records::COUNT)? == before.wrapping_add(1) {
                    self.records.borrow_mut().push(WrittenRecord {
                        record: before as u16,
                        owner: model.owner,
                        lighting: model.lighting,
                    });
                }
            }
        }
        Ok(())
    }

    fn split_weapon(
        &self,
        m: &dyn GuestMemory,
        handle: u32,
        state: &mut ObjectState,
    ) -> Result<()> {
        if state.group_cookie == 1 {
            let body = self.scene.objects.body(m, handle)?;
            if m.u8(at(body, 0xaa)?)? == 2 {
                let def = tag(m, self.scene.tags, m.u32(body)?)?;
                if m.u16(at(def, 0x290)?)? != 0 {
                    state.group = 31;
                    state.group_cookie = NONE;
                    state.attachment = NONE;
                    state.mirror_mode = false;
                    state.mirror_alpha = 0.0;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_objects_distance_is_taken_from_the_headsets_eyes_when_they_are_known() {
        assert_eq!(eye_origin([1.0, 2.0, 3.0], None), [1.0, 2.0, 3.0]);
        assert_eq!(eye_origin([1.0, 2.0, 3.0], Some([4.0, 5.0, 6.0])), [4.0, 5.0, 6.0]);
        assert_eq!(eye_origin([1.0, 2.0, 3.0], Some([f32::NAN, 0.0, 0.0])), [1.0, 2.0, 3.0]);
    }

    /// A reach of 2 puts an object at half its distance for the fades: gone
    /// at 25 at retail (disappear 20), fading at 2x; retail is the distance itself.
    #[test]
    fn the_object_reach_widens_the_disappear_distance() {
        let visible = |distance: f32, reach: f32| fades(reach_distance(distance, reach), 10.0, 50.0, 0.001, 20.0, 10.0, 1.0).0;
        assert_eq!(reach_distance(25.0, 1.0), 25.0);
        assert_eq!(visible(25.0, 1.0), 0.0);
        assert_eq!(visible(25.0, 2.0), 0.75);
        assert_eq!(visible(35.0, 2.0), 0.25);
        assert_eq!(visible(45.0, 2.0), 0.0);
    }

    #[test]
    fn object_setup_lod_uses_both_fade_ranges() {
        let pick = |distance| fades(distance, 10.0, 50.0, 0.001, 20.0, 10.0, 1.0);
        assert_eq!(pick(15.0), (0.5, 1.0));
        assert_eq!(pick(25.0), (0.0, 1.0));
        assert_eq!(pick(55.0), (0.0, 0.5));
        assert_eq!(pick(60.0), (0.0, 0.0));
    }

    /// `0x0004baf0`'s near byte tests the disappear distance (`hlmt +0x28`)
    /// before the begin-fade distance (`+0x2c`): a begin-fade distance above
    /// the disappear distance does not keep the model drawn between them.
    #[test]
    fn the_disappear_distance_wins_over_a_later_begin_fade_distance() {
        // disappear 2, begin fade 3, retail LOD range end 50: at 2.41 the model is gone.
        assert_eq!(fades(2.41, 1.0, 50.0, 0.001, 2.0, 3.0, 1.0).0, 0.0);
        assert_eq!(fades(1.5, 1.0, 50.0, 0.001, 2.0, 3.0, 1.0).0, 1.0);
    }

    /// The needler shard (hlmt disappear 2, begin fade 2, radius 0.5): retail
    /// has it gone at 2.41 and drawn at 1.9; an object far larger than the
    /// distance (radius 50, 2000 px, a 700/650 capital ship) is not faded by
    /// its size or pixels, only by `near` and the range end.
    #[test]
    fn the_near_byte_follows_distance_only() {
        assert_eq!(fades(2.41, 0.5 * 2.0, 200_000.0, 0.01, 2.0, 2.0, 1.0), (0.0, 1.0));
        assert_eq!(fades(1.9, 0.5 * 2.0, 200_000.0, 0.01, 2.0, 2.0, 1.0), (1.0, 1.0));
        assert_eq!(fades(1.2, 50.0 * 2.0, 600.0, 0.01, 700.0, 650.0, 1.0), (1.0, 1.0));
        let half_faded = fades(680.0, 50.0 * 2.0, 600.0, 0.01, 700.0, 650.0, 1.0).0;
        assert!((half_faded - 0.4).abs() < 1e-6);
    }
}

#[cfg(test)]
mod setup_tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use native_render::object_nodes::{BLOCK_MATRICES, MATRIX_STRIDE, NODE_BLOCKS};
    use native_render::skip::{RENDER_RECORD_SIZE, RENDER_RECORDS};

    const LIST: u32 = 0x10000;
    const FLAGS: u32 = 0x10080;
    const OBJECT_POOL: u32 = 0x11000;
    const OBJECT_SLOTS: u32 = 0x11100;
    /// The pool's occupancy bitmap: both slots live.
    const OBJECT_BITMAP: u32 = 0x11200;
    const ROOT: u32 = 0x12000;
    const CHILD: u32 = 0x13000;
    const ROOT_HANDLE: u32 = 0x7100_0000;
    const CHILD_HANDLE: u32 = 0x7100_0001;
    const TAG_TABLE: u32 = 0x14000;
    const DEFINITION: u32 = 0x15000;
    const HLMT: u32 = 0x16000;
    const MODEL: u32 = 0x17000;
    const SECTIONS: u32 = 0x18000;
    const LIGHT_CACHE: u32 = 0x19000;
    const CACHE_ENTRIES: u32 = LIGHT_CACHE + 0x100;
    const RESOURCE_CACHE: u32 = 0x1a000;
    const RESOURCE_POOL: u32 = 0x1a100;
    const RESOURCE_SLOTS: u32 = 0x1a200;
    const STACK: u32 = 0x1b100;
    const CURRENT_VIS: u32 = 0x004c_0b80;
    const RECORD_COUNT: u32 = 0x004c_0b78;
    const MAIN_COUNT: u32 = 0x004c_0b7c;

    fn fixture() -> (FakeGuest, CpuAbi) {
        let mut mem = FakeGuest::new();
        mem.map(LIST, 0xc000)
            .map(0x004c_1000, 0x1000)
            .map(NODE_BLOCKS - 4, 0x400)
            .map(RENDER_RECORDS, 2 * RENDER_RECORD_SIZE)
            .map(0x0045_dc00, 0x100)
            .map(0x004b_9000, 0x1000)
            .put_u32(0x004b_a01c, 5)
            .put_u32(MAIN_VIS + 0x14, LIST)
            .put_u32(MAIN_VIS + VIEW_KIND, 0)
            .put_u32(LIST, 4)
            .put_u16(LIST + 4, 1)
            .put_u32(LIST + 8, FLAGS)
            .put_u32(LIST + 0xc, LIST + 0x90)
            .put_u32(LIST + 0x14, LIST + 0xa0)
            .put_u16(LIST + 0xa0, u16::MAX)
            .put_u32(LIST + 0x90, ROOT_HANDLE)
            .put_u32(OBJECTS, OBJECT_POOL)
            .put_u32(OBJECT_POOL + 0x24, 12)
            .put_u32(OBJECT_POOL + 0x38, 2)
            .put_u32(OBJECT_POOL + 0x44, OBJECT_SLOTS)
            .put_u32(OBJECT_POOL + 0x48, OBJECT_BITMAP)
            .put_u32(OBJECT_BITMAP, 0b11)
            .put_u32(TAGS, TAG_TABLE)
            .put_u32(FRAME, 23)
            .put_f32(PROJECTION_DEPTH[3], 1.0)
            .put_f32(PIXEL_SCALE, 10.0)
            .put_f32(SIZE_FACTOR, 1.0)
            .put_f32(OBJECT_SIZE_SCALE, 1.0)
            .put_f32(CAMERA_DISTANCE_SCALE, 1.0)
            .put_u32(CURRENT_VIS, MAIN_VIS)
            .put_u32(sections::FIRST_PERSON_OWNER, NONE)
            .put_u32(0x004e_0344, 0)
            .put_u32(0x0050_9434, LIGHT_CACHE)
            .put_u32(0x004d_e2f4, 0x19e00)
            .put_u32(LIGHT_CACHE + 0x24, 0x100)
            .put_u32(LIGHT_CACHE + 0x38, 2)
            .put_u32(LIGHT_CACHE + 0x44, CACHE_ENTRIES)
            .put_u32(0x004e_649c, RESOURCE_CACHE)
            .put_u32(0x004e_6494, RESOURCE_CACHE)
            .put_u32(RESOURCE_CACHE + 0x38, 73)
            .put_u32(RESOURCE_CACHE + 0x64, RESOURCE_POOL)
            .put_u32(RESOURCE_POOL + 0x24, 0x18)
            .put_u32(RESOURCE_POOL + 0x38, 2)
            .put_u32(RESOURCE_POOL + 0x44, RESOURCE_SLOTS)
            .put_u32(STACK + 16, NONE)
            .put_u32(STACK + 20, 1);

        let def = 0x4141_0001;
        let hlmt = 0x4141_0002;
        let model = 0x4141_0003;
        for (datum, addr) in [(def, DEFINITION), (hlmt, HLMT), (model, MODEL)] {
            let entry = TAG_TABLE + (datum & 0xffff) * 16;
            mem.put_u32(entry + 4, datum).put_u32(entry + 8, addr);
        }
        mem.put_u32(DEFINITION + 0x38, hlmt)
            .put_u32(HLMT + 4, model)
            .put_u32(HLMT + 0xf4, NONE)
            .put_u32(MODEL + 4, 4)
            .put_u32(MODEL + 0x1c, 1)
            .put_u32(MODEL + 0x20, 0x17500)
            .put_u32(0x17508, 2)
            .put_u32(0x1750c, 0x17510)
            .put_u16(0x17510 + 14, 0)
            .put_u16(0x17520 + 14, 1)
            .put_u32(MODEL + 0x24, 2)
            .put_u32(MODEL + 0x28, SECTIONS)
            .put_u32(MODEL + 0x34, 1)
            .put_u32(MODEL + 0x38, 0x17600)
            .put_u32(MODEL + 0x48, 1)
            .put_u32(MODEL + 0x4c, 0x17700);

        // One part in the sections' shared geometry (`0x000449e0`), of
        // material 0 (`0x00045ce0`), whose shader (class 5, one level of
        // layer 3) the part items read (`0x00041040`, `Lod::read`). The
        // item build's tables sit in pages the walk reads: the sorted
        // list's entries, the screen scale, the view's position and
        // forward vector.
        let (shader, template) = (0x4141_0004, 0x4141_0005);
        for (datum, addr) in [(shader, 0x18800), (template, 0x18a00)] {
            let entry = TAG_TABLE + (datum & 0xffff) * 16;
            mem.put_u32(entry + 4, datum).put_u32(entry + 8, addr);
        }
        // `first_person_items::records` reads the record indices it was
        // handed through the staged overlay, whose reads go to this base
        // first: their table's page (`0x004c8740`) must be mapped here.
        mem.map(0x004c_8000, 0x1000)
            .map(0x004b_6000, 0x1000)
            .map(0x0046_7000, 0x1000)
            .map(0x0048_5000, 0x1000)
            .put_u32(0x18500, 1)
            .put_u32(0x18504, 0x18600)
            .put_u16(0x18600, 1)
            .put_u16(0x18600 + 4, 0)
            .put_f32(0x18600 + 0x2c, 1.0)
            .put_u32(MODEL + 0x64, 0x17800)
            .put_u32(0x17800 + 0xc, shader)
            .put_u16(0x18800 + 0x3c, 5)
            .put_u32(0x18800 + 0x24, 0x18900)
            .put_u32(0x18900, template)
            .put_u32(0x18a00 + 0x5c, 0x18b00)
            .put_u32(0x18b00, 1)
            .put_u32(0x18b04, 0x18c00)
            .put_u32(0x18c00 + 2, 1 << 3);

        let identity = [
            1.0f32, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0,
        ];
        let matrix: Vec<_> = identity.into_iter().flat_map(f32::to_le_bytes).collect();
        mem.put(0x17728, &matrix);
        for (i, (handle, body, first, parent, permutation)) in [
            (ROOT_HANDLE, ROOT, CHILD_HANDLE, NONE, 1u8),
            (CHILD_HANDLE, CHILD, NONE, ROOT_HANDLE, 0u8),
        ]
        .into_iter()
        .enumerate()
        {
            let index = i as u32;
            let slot = OBJECT_SLOTS + 12 * index;
            let entry = CACHE_ENTRIES + 0x100 * index;
            let section = SECTIONS + 0x5c * index;
            mem.put_u16(slot, (handle >> 16) as u16)
                .put_u8(slot + 3, 2)
                .put_u32(slot + 8, body)
                .put_u32(body, def)
                .put_u32(body + 4, (1 << 19) | (1 << 24))
                .put_u32(body + 0xc, NONE)
                .put_u32(body + 0x10, first)
                .put_u32(body + 0x14, parent)
                .put_f32(body + 0x3c, 1.0)
                .put_u8(body + 0xaa, 2)
                .put_u8(body + 0xb1, u8::MAX)
                .put_u32(body + 0xcc, 0x7a00_0000 | index)
                .put_u16(body + 0x112, u16::MAX)
                .put_u16(body + 0x114, 0x34)
                .put_u16(body + 0x116, 0x200)
                .put_u16(body + 0x118, 10)
                .put_u16(body + 0x11a, 0x280)
                .put_u8(body + 0x280, permutation)
                .put(body + 0x200, &matrix)
                .put_u32(entry + 4, handle)
                .put_u32(entry + 0x44, handle)
                .put_u32(entry + 0x4c, NONE)
                .put_u8(entry + 0xbc, u8::MAX)
                .put_u32(section + 0x34, 0x18500)
                .put_u8(section + 0x38 + 0x1e, 1)
                .put_u32(section + 0x38 + 0x20, index);
        }
        let mut cpu = CpuAbi::xbox_thread();
        cpu.esi = MAIN_VIS;
        cpu.esp = STACK;
        (mem, cpu)
    }

    fn publish(mem: &mut FakeGuest, out: Output) {
        for write in out.writes {
            mem.write(write.addr, write.bytes.slice()).unwrap();
        }
    }

    /// The gather-lens fixture reversed (docs/engine/sim-bridge/sim-render-split.md,
    /// "2. Node matrices"). Both objects have a dirty pose and
    /// pose-dependent sections, and the view lists only the root. The
    /// tick-end phase plans both, parent first; once it has built them
    /// (bit 30 cleared, as `0x000bd090` leaves it) the setup draws without
    /// handing the pose to the guest, and writes neither body's flags nor
    /// its node matrices (`+0xcc` is slice 8's render scratch).
    #[test]
    fn after_the_tick_end_build_the_setup_reads_every_pose_and_writes_none() {
        use engine::tick_poses::{self, DIRTY};
        let (mut m, cpu) = fixture();
        m.put_u32(HLMT + 0xc4, 0b11);
        for body in [ROOT, CHILD] {
            m.put_u16(body + 0x112, 0x500).put_u32(body + 4, (1 << 19) | (1 << 24) | DIRTY);
        }
        assert!(
            matches!(
                setup(&m, &cpu, LodDetail::Retail),
                Err(Refusal::Palette(PaletteRefusal::DirtyPose { .. }))
            ),
            "a dirty pose is the guest's"
        );
        assert_eq!(tick_poses::plan(&m), Some(vec![ROOT_HANDLE, CHILD_HANDLE]));

        for body in [ROOT, CHILD] {
            let flags = m.u32(body + 4).unwrap();
            m.put_u32(body + 4, flags & !DIRTY);
        }
        assert_eq!(tick_poses::plan(&m), Some(vec![]));
        // The flags word and the node matrices (`+0x116`, `+0x114` bytes).
        let pose = |m: &FakeGuest, body: u32| (m.u32(body + 4).unwrap(), m.bytes(body + 0x200, 0x34).unwrap());
        let before = [pose(&m, ROOT), pose(&m, CHILD)];
        let out = setup(&m, &cpu, LodDetail::Retail).unwrap();
        let touches = |from: u32, len: u32| {
            out.writes.iter().any(|w| w.addr < from + len && w.addr + w.bytes.slice().len() as u32 > from)
        };
        for body in [ROOT, CHILD] {
            assert!(!touches(body + 4, 4) && !touches(body + 0x200, 0x34), "the frame step builds no pose");
        }
        publish(&mut m, out);
        assert_eq!(m.u32(MAIN_COUNT).unwrap(), 2);
        assert_eq!([pose(&m, ROOT), pose(&m, CHILD)], before);
    }

    /// [`frame_models`] with the view's records taken from `m` as the
    /// publisher takes them after the lighting step.
    fn frame_models_now(
        m: &FakeGuest, handle: u32, lod: LodDetail, mounted: DisplayGeometry<'_>, parts: &MountedSections<'_>,
    ) -> std::result::Result<Vec<ModelSections>, FrameModelsError> {
        let records = view::publish(m, &[handle]).expect("the fixture's records read");
        frame_models(m, &records, &records.view, handle, lod, mounted, parts)
    }

    /// Every model mounted with two empty section remaps.
    static TEST_MAPS: [Vec<u8>; 2] = [Vec::new(), Vec::new()];
    fn test_maps(_: u32) -> Option<&'static [Vec<u8>]> {
        Some(&TEST_MAPS)
    }
    const TEST_MOUNTED: DisplayGeometry<'static> = DisplayGeometry::Mounted(&test_maps);

    /// Every model mounted with the fixture's two sections, each with the
    /// one part its resident geometry (`0x18600`) holds: kind 1,
    /// material 0, size 1.
    static TEST_SECTIONS: std::sync::LazyLock<Vec<engine::render::light_gather::first_person_items::SectionParts>> =
        std::sync::LazyLock::new(|| {
            use engine::render::light_gather::first_person_items::{ModelPart, SectionParts};
            let part = ModelPart { kind: 1, flags: 0, material: 0, first_subpart: 0, subpart_count: 0, size: 1f32.to_bits(), native: false };
            vec![SectionParts { parts: vec![part], has_subparts: false, subparts: Vec::new() }; 2]
        });
    fn test_parts(_: u32) -> Option<&'static [engine::render::light_gather::first_person_items::SectionParts]> {
        Some(TEST_SECTIONS.as_slice())
    }

    /// one_frame never fills the guest's geometry cache: a model only the
    /// native loader read (a weapon on the ground, a grenade) has no
    /// geometry at section `+0x34`. Its records still take their parts,
    /// from the mounted model; a model not mounted takes none, and its
    /// records stay for the caller to name.
    #[test]
    fn frame_models_takes_parts_from_the_mounted_model_not_the_guest_cache() {
        let (mut m, _) = fixture();
        for index in 0..2 {
            m.put_u32(SECTIONS + 0x5c * index + 0x34, 0);
        }
        let frames = frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).unwrap();
        assert_eq!(frames.len(), 2);
        for (_, _, sections) in &frames {
            let parts: Vec<_> = sections.iter().flat_map(|s| s.parts.iter()).collect();
            assert_eq!(parts.len(), 1, "the record's part from the mount");
            assert_eq!((parts[0].part, parts[0].shader, parts[0].layers), (0, 0x4141_0004, 1 << 3));
        }
        let unmounted = |_: u32| -> Option<&'static [engine::render::light_gather::first_person_items::SectionParts]> { None };
        let frames = frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &unmounted).unwrap();
        assert_eq!(frames.len(), 2);
        assert!(frames.iter().flat_map(|(_, _, s)| s).all(|s| s.parts.is_empty()));
    }

    /// The frame step's extraction takes the view's globals from the record
    /// published after the lighting step, not from the arena: the first
    /// person's owner changed in the arena after the record was taken
    /// (which would make the root the first person, a refusal) is not seen.
    #[test]
    fn frame_models_reads_the_views_globals_from_the_record_not_the_arena() {
        let (mut m, _) = fixture();
        let records = view::publish(&m, &[ROOT_HANDLE]).unwrap();
        m.put_u32(sections::FIRST_PERSON_OWNER, ROOT_HANDLE);
        assert!(frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).is_err());
        let frames = frame_models(&m, &records, &records.view, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).unwrap();
        let handles: Vec<_> = frames.iter().map(|(frame, _, _)| frame.handle).collect();
        assert_eq!(handles, [ROOT_HANDLE, CHILD_HANDLE]);
    }

    #[test]
    fn frame_models_shares_the_owners_records_with_the_mirror() {
        let (mut m, _) = fixture();
        m.put_u32(sections::FIRST_PERSON_OWNER, ROOT_HANDLE);
        let records = view::publish(&m, &[ROOT_HANDLE]).unwrap();
        let extract = |view: &frame_scene::ViewRecord| {
            frame_models(&m, &records, view, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts)
        };
        assert!(extract(&records.view).is_err());
        let mirror = frame_scene::ViewRecord { first_person_owner: NONE, ..records.view };
        let reflected = extract(&mirror).unwrap();
        let handles: Vec<_> = reflected.iter().map(|(frame, _, _)| frame.handle).collect();
        assert_eq!(handles, [ROOT_HANDLE, CHILD_HANDLE]);
        assert_eq!(records.view.first_person_owner, ROOT_HANDLE);
        assert!(extract(&records.view).is_err());
    }

    /// The player's unit seated in a vehicle (the vehicle's child) is the
    /// first person's owner: the vehicle's walk skips it, as the frame step
    /// skips it as a root, and draws the vehicle alone. Preparing it took
    /// its first-person rows' models (arms), which the objects' coverage
    /// does not mount: the whole vehicle was refused as "node maps: model
    /// .. is not mounted" and the rider could not see the vehicle.
    #[test]
    fn frame_models_skips_the_first_persons_owner_seated_in_the_vehicle() {
        let (mut m, _) = fixture();
        let first = sections::FIRST_PERSON_MODELS;
        let pose = m.bytes(CHILD + 0x200, 0x34).unwrap();
        m.put_u32(sections::FIRST_PERSON_OWNER, CHILD_HANDLE)
            .put_u16(sections::FIRST_PERSON_COUNT, 1)
            .put_u32(first, 0x4141_0003)
            .put_u32(first + 4, CHILD_HANDLE)
            .put_u32(first + 8, 1)
            .put(first + 0xc, &pose);
        let frames = frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).unwrap();
        let handles: Vec<_> = frames.iter().map(|(frame, _, _)| frame.handle).collect();
        assert_eq!(handles, [ROOT_HANDLE], "the vehicle draws; its rider is the first-person stage's");
        // Not the owner: the child draws with its parent, as before.
        m.put_u32(sections::FIRST_PERSON_OWNER, NONE);
        let frames = frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).unwrap();
        assert_eq!(frames.iter().map(|(f, _, _)| f.handle).collect::<Vec<_>>(), [ROOT_HANDLE, CHILD_HANDLE]);
    }

    #[test]
    fn frame_models_distinguishes_attachments_hidden_objects_and_invalid_models() {
        let (mut m, _) = fixture();
        let frames = frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).unwrap();
        let handles: Vec<_> = frames.iter().map(|(frame, _, _)| frame.handle).collect();
        assert_eq!(handles, [ROOT_HANDLE, CHILD_HANDLE]);
        for (_, _, sections) in &frames {
            let parts: Vec<_> = sections.iter().flat_map(|s| s.parts.iter()).collect();
            assert_eq!(parts.len(), 1);
            let part = parts[0];
            assert_eq!(
                (part.part, part.shader, part.level, part.layers),
                (0, 0x4141_0004, 0, 1 << 3)
            );
        }
        m.put_u8(OBJECT_SLOTS + 2, 0x10);
        assert!(frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).unwrap().is_empty());
        m.put_u8(OBJECT_SLOTS + 2, 0).put_u32(DEFINITION + 0x38, NONE);
        assert!(frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).unwrap().is_empty());
        m.put_u32(DEFINITION + 0x38, 0xdead_beef);
        assert!(frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).is_err());
    }

    /// A pose no tick has built (the first frames of a level) is a named
    /// gap for the frame step, and the same object draws once built.
    #[test]
    fn frame_models_names_a_dirty_pose_and_draws_it_once_built() {
        use engine::tick_poses::DIRTY;
        let (mut m, _) = fixture();
        m.put_u32(HLMT + 0xc4, 0b11);
        m.put_u16(ROOT + 0x112, 0x500).put_u32(ROOT + 4, (1 << 19) | (1 << 24) | DIRTY);
        let Err(err) = frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts) else { panic!("a dirty pose draws nothing") };
        assert!(matches!(err, FrameModelsError::DirtyPose { .. }), "{err}");
        assert!(err.to_string().starts_with("Palette(dirty pose: section "));
        let flags = m.u32(ROOT + 4).unwrap();
        m.put_u32(ROOT + 4, flags & !DIRTY);
        assert!(frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).is_ok());
    }

    /// The intro's Pelicans (03a_oldmombasa): body flags 0x1099b22 (cinematic
    /// LOD bit 19 among them) and header flags 0x47 (active, awake, post,
    /// has attachments) still make records.
    #[test]
    fn a_cinematic_vehicle_with_attachments_flag_makes_records() {
        let (mut m, _) = fixture();
        m.put_u32(ROOT + 4, 0x0109_9b22).put_u8(OBJECT_SLOTS + 2, 0x47);
        let frames = frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).unwrap();
        assert!(frames.iter().any(|(f, _, _)| f.handle == ROOT_HANDLE), "the root has records");
    }

    /// A private walk has no guest group counter (the pointer is 0): a
    /// function overlay's group number comes from the walk's own count, not
    /// from a read at guest address 0 (an unmapped page in the game).
    #[test]
    fn a_private_function_overlay_walk_reads_no_group_counter_at_zero() {
        let (mut m, _) = fixture();
        m.put_u32(HLMT + 0xf4, 0x1234_5678).put_u32(HLMT + 0xf8, 0x0300_05a6);
        m.put_u16(ROOT + 0xc0, 0x140);
        let with = frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).unwrap();
        assert!(!with.is_empty(), "the overlay walk draws");
    }

    /// A model whose hlmt names a function overlay (`+0xf0`, the hologram's
    /// `regret_holo`) draws only the overlay: its parts are in the cookie-3
    /// group, whose handler (`0x000423c0`) draws each with the overlay's
    /// shader, so none keeps its own material and layer (a base record in
    /// group 31 draws the solid model beside the hologram).
    #[test]
    fn a_hologram_overlay_replaces_the_base_parts_with_its_own_shader() {
        let (mut m, _) = fixture();
        m.map(MAIN_VIS + 0x2a68, 16).map(0x0045_db00, 0x100).map(0x0044_09d4, 8).map(0x0044_aed4, 8).map(0x0050_9410, 8).put_f32(0x0045_dbc0, 1.0); let shield = shield_hit(&mut m, 0x88); m.put_f32(ROOT + 0xf4, 0.0);
        m.put_u32(HLMT + 0xf4, shield).put_u32(HLMT + 0xf8, 0x0300_05a6);
        m.put_u16(ROOT + 0xc0, 0x140).put_f32(ONE, 1.0);
        let frames = frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).unwrap();
        let root: Vec<_> = frames.iter().filter(|(f, _, _)| f.handle == ROOT_HANDLE)
            .flat_map(|(_, _, sections)| sections.iter().flat_map(|s| s.parts.iter()))
            .collect();
        let entries = frames.iter().filter(|(f, _, _)| f.handle == ROOT_HANDLE).count();
        assert_eq!(entries, 1, "the overlay pass is one entry per object and model");
        assert!(!root.iter().any(|p| p.shader == 0x4141_0004), "no base part keeps its own material: {root:?}");
        assert!(root.iter().all(|p| p.shader == shield), "every part draws the overlay's shader: {root:?}");
    }

    /// The built-in names 0, `one` and `zero` are answered; other names and
    /// a scripted override (body `+0xc0` bit 9) are named gaps.
    #[test]
    fn frame_models_draws_builtin_function_overlays_and_names_the_rest() {
        let (mut m, _) = fixture();
        m.put_u32(HLMT + 0xf4, 0x1234_5678);
        m.put_u16(ROOT + 0xc0, 0x140);
        for function in [0, 0x0300_05a6, 0x0400_05a7] {
            m.put_u32(HLMT + 0xf8, function);
            assert!(frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).is_ok(), "{function:#x}");
        }
        m.put_u32(HLMT + 0xf8, 0x0300_1234);
        let Err(err) = frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts) else { panic!("an export function is a gap") };
        assert_eq!(
            err,
            FrameModelsError::FunctionOverlay { attachment: 0x1234_5678, function: 0x0300_1234, flags: 0x140 }
        );
        assert!(err.to_string().starts_with("function overlay: attachment 0x12345678"));
        m.put_u32(HLMT + 0xf8, 0).put_u16(ROOT + 0xc0, 0x340);
        assert!(matches!(
            frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts),
            Err(FrameModelsError::FunctionOverlay { .. })
        ));
    }

    /// A player hit on the shield (body `+0xf4` above 0) draws its model a
    /// second time with the hlmt row's third-person impact shader (`+0x88`)
    /// on records with bit 15 (`0x0004bf8f`..`0x0004c032`); that shader's
    /// only layer is 15, so each overlay part takes a sorted entry. The
    /// base parts keep their own shader.
    #[test]
    fn frame_models_draws_a_shield_variant_overlay_in_the_sorted_list() {
        let (mut m, _) = fixture();
        let shield = shield_hit(&mut m, 0x88);
        let frames = frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).unwrap();
        let root: Vec<_> = frames.iter().filter(|(f, _, _)| f.handle == ROOT_HANDLE)
            .flat_map(|(_, _, sections)| sections.iter().flat_map(|s| s.parts.iter()))
            .collect();
        let overlay: Vec<_> = root.iter().filter(|p| p.shader == shield).collect();
        assert_eq!(overlay.len(), 1, "{root:?}");
        assert_eq!(overlay[0].layers, 1 << 15);
        assert!(overlay[0].sorted.is_some(), "a sorted entry");
        assert!(root.iter().any(|p| p.shader == 0x4141_0004 && p.layers == 1 << 3), "the base record");
        // The child has no shield: its records are its base ones alone.
        let child = frames.iter().filter(|(f, _, _)| f.handle == CHILD_HANDLE)
            .flat_map(|(_, _, sections)| sections.iter().flat_map(|s| s.parts.iter()));
        assert!(child.into_iter().all(|p| p.shader != shield));
    }

    /// The root hit on its shield (body `+0xf4` above 0, strength one
    /// half): the hlmt's variant overlay row names, at `field` alone, a
    /// shader whose template has one level of layer 15 only. Its datum.
    fn shield_hit(m: &mut FakeGuest, field: u32) -> u32 {
        let (shield, template) = (0x4141_0006u32, 0x4141_0007u32);
        for (datum, addr) in [(shield, 0x18d00), (template, 0x18e00)] {
            let entry = TAG_TABLE + (datum & 0xffff) * 16;
            m.put_u32(entry + 4, datum).put_u32(entry + 8, addr);
        }
        m.put_u32(TAG_TABLE + 16 * (shield & 0xffff), u32::from_be_bytes(*b"shad"))
            .put_u16(0x18d00 + 0x3c, 5)
            .put_u32(0x18d00 + 0x24, 0x18d80)
            .put_u32(0x18d80, template)
            .put_u32(0x18e00 + 0x5c, 0x18e80)
            .put_u32(0x18e80, 1)
            .put_u32(0x18e84, 0x18f00)
            .put_u32(0x18f00 + 2, 1 << 15)
            .put_u32(HLMT + 0x60, 1)
            .put_u32(HLMT + 0x64, 0x16800)
            .put_f32(ONE, 1.0)
            .put_f32(ROOT + 0xf0, 0.5)
            .put_f32(ROOT + 0xf4, 1.0);
        for f in [0x80, 0x88, 0xec, 0xf4] {
            m.put_u32(0x16800 + f, if f == field { shield } else { NONE });
        }
        shield
    }

    #[test]
    fn builtin_function_names_match_bab40() {
        use super::sections::builtin_function_value;
        assert_eq!(builtin_function_value(0, 1.0), Some(Some(1.0)));
        assert_eq!(builtin_function_value(0x0300_05a6, 1.0), Some(Some(1.0)));
        assert_eq!(builtin_function_value(0x0400_05a7, 1.0), Some(None));
        assert_eq!(builtin_function_value(7, 1.0), None);
    }

    /// An attachment whose function is an export name, or whose body has
    /// the scripted-override bit, takes `bab40`'s evaluator value
    /// (`0x000ba8c0`, `0x0010aac0`) as the overlay's alpha: the built-in
    /// names never reach it, and a decline stays a named refusal.
    #[test]
    fn an_export_function_or_scripted_override_takes_the_evaluators_value() {
        use super::sections::overlay_value;
        let eval = |v: f32| move |_: u32| Ok(v);
        let never = |_: u32| -> Result<f32, &'static str> { panic!("a built-in name asks no evaluator") };
        assert_eq!(overlay_value(0, 0x140, 1.0, never), Ok(1.0));
        assert_eq!(overlay_value(0x0400_05a7, 0x140, 1.0, never), Ok(0.0));
        assert_eq!(overlay_value(0x0300_1234, 0x140, 1.0, eval(0.25)), Ok(0.25));
        assert_eq!(overlay_value(0, 0x340, 1.0, eval(0.5)), Ok(0.5), "bit 9 is asked first");
        assert_eq!(overlay_value(0x0300_1234, 0x140, 1.0, |_| Err("library")), Err("library"));
    }

    #[test]
    fn private_sections_use_the_current_permutation_and_leave_the_record_list_untouched() {
        let (mut m, _) = fixture();
        let (_, _, sections) = display_model(&m, ROOT_HANDLE, LodDetail::Retail, None).unwrap();
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].section, 1);
        assert_eq!(sections[0].rows.len(), 3);
        assert_eq!(sections[0].rows[0], [1., 0., 0., 0.]);
        assert_eq!(m.u32(RECORD_COUNT).unwrap(), 0);
        assert_eq!(m.u32(NODE_BLOCKS - 4).unwrap(), 0);
        assert_eq!(m.u32(CACHE_ENTRIES + 0x4c).unwrap(), NONE);
        m.put_u8(ROOT + 4, 1);
        assert!(display_model(&m, ROOT_HANDLE, LodDetail::Retail, None).is_none());
        m.put_u8(ROOT + 4, 0).put_u8(OBJECT_SLOTS + 2, 0x10);
        assert!(display_model(&m, ROOT_HANDLE, LodDetail::Retail, None).is_none());
    }

    #[test]
    fn a_fading_object_draws_with_its_records_fade_byte_in_frame_models_only() {
        let (mut m, _) = fixture();
        // Half way between the model's near distances: the visible byte
        // is half of one (`lod_bytes`), which the record keeps as its fade.
        // The fixture's bodies carry the force-full-LOD bit (1 << 19), which
        // skips the fade; the root clears it.
        m.put_u32(ROOT + 4, 1 << 24)
            .put_f32(ROOT + 0x30, 100_000.0)
            .put_f32(ONE, 1.0)
            .put_f32(FADE_SPAN_SCALE, 2.0)
            .put_f32(FADE_MIN, 0.01)
            .put_f32(0x0044_ae88, 0.2) // the keep-coarser hysteresis the LOD pick reads
            .put_f32(LOD_FRACTION_MAX, 1.0)
            .put_f32(BYTE_SCALE, 255.0)
            .put_f32(HLMT + 0x28, 200_000.0)
            .put_f32(HLMT + 0x2c, 0.0);
        let frames = frame_models_now(&m, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).unwrap();
        let root: Vec<_> = frames.iter().filter(|(f, _, _)| f.handle == ROOT_HANDLE).collect();
        assert!(root.iter().flat_map(|(_, _, s)| s).all(|s| s.fade == 127));
        assert!(!root.is_empty());
        assert!(display_model(&m, ROOT_HANDLE, LodDetail::Retail, None).is_none());
    }

    /// An ordinary (unflagged) root past every detail threshold, still
    /// visible: the chooser would pick the coarsest tier.
    fn far_unflagged(m: &mut FakeGuest) {
        m.put_u32(ROOT + 4, 1 << 24)
            .put_f32(ROOT + 0x30, 100_000.0)
            .put_f32(DEFAULT_MODEL_DISTANCE, 200_000.0)
            .put_f32(ONE, 1.0)
            .put_f32(FADE_SPAN_SCALE, 2.0)
            .put_f32(FADE_MIN, 0.01)
            .put_f32(0x0044_ae88, 0.2)
            .put_f32(0x0045_dc5c, 0.8)
            .put_f32(BYTE_SCALE, 255.0)
            .put_f32(LOD_FRACTION_MAX, 1.0)
            .put_u16(0x17520 + 4, 0)
            .put_u32(HLMT + 0xc4, 1 << 1);
        for (i, threshold) in [100., 80., 60., 40., 20., 0.].into_iter().enumerate() {
            m.put_f32(HLMT + 0x34 + i as u32 * 4, threshold);
        }
    }

    /// [`far_unflagged`] at `distance` from the camera, under retail's
    /// hysteresis constants (`[0x0044ae88]` 0.8 keeps a finer saved tier,
    /// `[0x0045dc5c]` 0.2 a coarser one, read from the XBE): tiers 0 to 4
    /// draw section 0, tier 5 section 1.
    fn on_the_frame_path(m: &mut FakeGuest, handle: u32, distance: f32) -> (u16, Option<u8>) {
        m.put_f32(ROOT + 0x30, distance).put_f32(0x0044_ae88, 0.8).put_f32(0x0045_dc5c, 0.2);
        let frames = frame_models_now(m, handle, LodDetail::Retail, TEST_MOUNTED, &test_parts).unwrap();
        let (_, _, sections) = frames.iter().find(|(object, _, _)| object.handle == handle).expect("the root draws");
        assert_eq!(sections.len(), 1);
        (sections[0].section, lod_carry::carried(handle, 0).map(|row| row.lod))
    }

    /// Retail keeps each object's tier per view in its lighting record
    /// (`+0xbc + view`, `0x0004c640`) and the chooser's hysteresis reads it
    /// back (`0x0004c5a6..0x0004c62e`). The frame path's overlay is
    /// dropped each frame, so the tier is carried render-side: a root that
    /// drew tier 5 and moves back and forth in tier 4's band, short of 80 %
    /// of the way to the finer cut, keeps tier 5 and stays drawn. With
    /// nothing carried the same distance draws tier 4.
    #[test]
    fn a_root_moving_back_and_forth_keeps_its_carried_tier_and_stays_drawn() {
        lod_carry::forget();
        let (mut m, _) = fixture();
        far_unflagged(&mut m);
        assert_eq!(on_the_frame_path(&mut m, ROOT_HANDLE, 10.0), (1, Some(5)));
        for step in 0..8 {
            let distance = if step % 2 == 0 { 28.0 } else { 32.0 };
            m.put_u32(FRAME, 24 + step);
            assert_eq!(on_the_frame_path(&mut m, ROOT_HANDLE, distance), (1, Some(5)), "at {distance}");
        }
        // Within the last fifth of the band the chooser's tier wins
        // (fraction (40 - 22) / 20 = 0.9).
        assert_eq!(on_the_frame_path(&mut m, ROOT_HANDLE, 22.0), (0, Some(4)));

        lod_carry::forget();
        assert_eq!(on_the_frame_path(&mut m, ROOT_HANDLE, 30.0), (0, Some(4)), "nothing carried");
    }

    /// A deleted object's handle reused under a new salt names another
    /// object: it starts from its record's own bytes, as a new lighting
    /// record does (`0x0003ddd0` sets `+0xbc` to `0xff`), and the old
    /// handle's row goes at the next frame.
    #[test]
    fn a_reused_handle_starts_fresh_and_the_dead_ones_row_is_dropped() {
        lod_carry::forget();
        let (mut m, _) = fixture();
        far_unflagged(&mut m);
        assert_eq!(on_the_frame_path(&mut m, ROOT_HANDLE, 10.0), (1, Some(5)));
        m.put_u32(FRAME, 24);
        assert_eq!(on_the_frame_path(&mut m, ROOT_HANDLE, 30.0), (1, Some(5)));

        let reused = (ROOT_HANDLE & 0xffff) | 0x7200_0000;
        m.put_u16(OBJECT_SLOTS, (reused >> 16) as u16)
            .put_u32(CACHE_ENTRIES + 4, reused)
            .put_u32(CACHE_ENTRIES + 0x44, reused)
            .put_u32(CHILD + 0x14, reused)
            .put_u32(FRAME, 25);
        assert_eq!(on_the_frame_path(&mut m, reused, 30.0), (0, Some(4)));
        assert_eq!(lod_carry::carried(ROOT_HANDLE, 0), None, "the deleted handle's row is dropped");
    }

    /// Each object's lighting words and drawn sections, as [`frame_models`]
    /// gives them for `records`.
    fn lit_sections(m: &FakeGuest, records: &frame_scene::ObjectRecords) -> Vec<(u32, [u32; frame_scene::LIGHTING_WORDS], Vec<u16>)> {
        lod_carry::forget();
        frame_models(m, records, &records.view, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts)
            .unwrap()
            .into_iter()
            .map(|(frame, _, sections)| {
                let words = frame.lighting.expect("each object is lit").words;
                (frame.handle, words, sections.iter().map(|s| s.section).collect())
            })
            .collect()
    }

    /// The frame path keeps its objects' lighting records itself
    /// (`cache_store`), from the records the sim published: with the
    /// arena's cache gone and its records overwritten after the publish,
    /// the walk draws and lights each object as before.
    #[test]
    fn the_frame_path_reads_no_lighting_record_from_the_arena() {
        let (mut m, _) = fixture();
        let records = view::publish(&m, &[ROOT_HANDLE]).unwrap();
        let before = lit_sections(&m, &records);
        assert_eq!(before.iter().map(|(h, _, _)| *h).collect::<Vec<_>>(), [ROOT_HANDLE, CHILD_HANDLE]);
        m.put(CACHE_ENTRIES, &[0xee; 0x200]).put_u32(0x0050_9434, 0);
        assert_eq!(lit_sections(&m, &records), before);
    }

    /// The fixture's objects are scene-lit (body `+7` bit 0): the frame
    /// path's refresh copies the light the sim published with them, not
    /// the scene lighting's bytes in the arena.
    #[test]
    fn the_frame_paths_refresh_copies_the_published_scene_light_not_the_arenas() {
        let (mut m, _) = fixture();
        let records = view::publish(&m, &[ROOT_HANDLE]).unwrap();
        assert!(records.get(ROOT_HANDLE).unwrap().light.is_some());
        let before = lit_sections(&m, &records);
        m.put(0x19e00 + 0x1c, &[0xee; 0x54]);
        assert_eq!(lit_sections(&m, &records), before);
        let republished = view::publish(&m, &[ROOT_HANDLE]).unwrap();
        assert_ne!(lit_sections(&m, &republished), before, "the light the sim publishes is the arena's");
    }

    /// An object the sim published without a record of its own (its body
    /// names none) gets a new one in the walk, as `0x0003ddd0` makes it:
    /// its owner and the lighting payload's callback (`+0x48`). The
    /// arena's record, which another object's walk could take over, is
    /// not read, and the body is not given one.
    #[test]
    fn an_object_published_without_a_record_gets_a_new_one_in_the_walk() {
        let (mut m, _) = fixture();
        // The default light's constants (`object_lighting::default_light`).
        m.map(0x0045_d000, 0x1000).put_u32(CHILD + 0xcc, NONE);
        let records = view::publish(&m, &[ROOT_HANDLE]).unwrap();
        assert_eq!(records.get(CHILD_HANDLE).unwrap().cache, None);
        let lit = lit_sections(&m, &records);
        let (_, child, _) = lit.iter().find(|(h, _, _)| *h == CHILD_HANDLE).expect("the child draws");
        assert_eq!((child[0], child[1]), (CHILD_HANDLE, 0x000b_e8b0));
        let (_, root, _) = lit.iter().find(|(h, _, _)| *h == ROOT_HANDLE).unwrap();
        assert_eq!(root[1], 0, "the root keeps its published record");
        assert_eq!(m.u32(CHILD + 0xcc).unwrap(), NONE);
    }

    /// An object the walk reaches that the sim did not publish has no
    /// record to read: the walk stops by name, it reads no arena record.
    #[test]
    fn an_unpublished_object_is_a_named_refusal() {
        let (m, _) = fixture();
        let records = frame_scene::ObjectRecords::new(view::view_record(&m).unwrap(), Vec::new());
        let Err(err) = frame_models(&m, &records, &records.view, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts) else {
            panic!("an unpublished object draws nothing")
        };
        assert!(err.to_string().contains("unpublished"), "{err}");
    }

    /// The root's model with a resident extra geometry resource (model
    /// `+0x74`, `+0x78` `+0x34`), and the address of its resident byte.
    fn extra_resource(m: &mut FakeGuest) -> u32 {
        use engine::render::prt::{ENTRIES, ENTRY_SIZE};
        const EXTRA: u32 = 0x17f00;
        const LEVEL: u32 = 0x1c000;
        const PAIRS: u32 = 0x1c020;
        const BASIS: u32 = 0x1c100;
        // One order-3 cluster, RGB means only. Both sections share the
        // level. The fixture has no lightmap so the build projects a
        // white directional light onto the model's constant basis.
        m.put_u32(MODEL + 0x74, 1).put_u32(MODEL + 0x78, EXTRA)
            .put_u16(EXTRA, 3).put_u16(EXTRA + 2, 1).put_u16(EXTRA + 4, 0)
            .put_u32(EXTRA + 0x14, 1).put_u32(EXTRA + 0x18, LEVEL)
            .put_u32(EXTRA + 0x1c, 27).put_u32(EXTRA + 0x20, BASIS)
            .put_u32(LEVEL, 0).put_u32(LEVEL + 4, 2).put_u32(LEVEL + 8, PAIRS)
            .put_u32(PAIRS, 0).put_u32(PAIRS + 4, 0)
            .put_u32(PAIRS + 8, 1).put_u32(PAIRS + 12, 5)
            .put_u8(EXTRA + 0x34 + 0x1e, 1).put_u16(EXTRA + 0x34 + 0x20, 0)
            .map(ENTRIES, 2 * ENTRY_SIZE)
            .put_f32(0x0045_dbcc, -1.0).put_f32(0x0045_dbbc, 0.5)
            .put_f32(0x0045_e070, 1.0).put_f32(0x0045_dca0, 1.0);
        for channel in 0..3 {
            m.put_f32(BASIS + channel * 9 * 4, 1.0);
        }
        for (addr, value) in [(0x0045_dee8, std::f64::consts::PI), (0x0045_dee0, 3.0),
                              (0x0045_dec0, 15.0), (0x0045_dec8, 5.0)] {
            m.put(addr, &value.to_le_bytes());
        }
        EXTRA + 0x34 + 0x1e
    }

    /// The frame path takes the extra resource's answer the sim published
    /// (`ObjectRecord::extra_resident`): a resident one caps the tier at 4
    /// (`0x0004be5f`), whatever the arena's lookup answers by the time the
    /// walk runs.
    #[test]
    fn the_extra_resources_answer_is_the_published_one() {
        let (mut m, _) = fixture();
        far_unflagged(&mut m);
        m.put_f32(ROOT + 0x30, 10.0).put_f32(0x0044_ae88, 0.8).put_f32(0x0045_dc5c, 0.2);
        let resident = extra_resource(&mut m);
        let capped = view::publish(&m, &[ROOT_HANDLE]).unwrap();
        assert_eq!(capped.get(ROOT_HANDLE).unwrap().extra_resident, Some(true));
        m.put_u8(resident, 0);
        let section = |records: &frame_scene::ObjectRecords| {
            // Guest-resident section geometry selects the published
            // residency branch. Mounted PRT streams are always resident.
            lod_carry::forget();
            let models = model_records(&m, SceneView::Record(&records.view), ROOT_HANDLE,
                LodDetail::Retail, None, Some(&test_parts), Some(records)).unwrap();
            let (_, _, sections) = models.iter().find(|(f, _, _)| f.handle == ROOT_HANDLE).unwrap();
            sections.iter().map(|s| s.section).collect::<Vec<_>>()
        };
        assert_eq!(section(&capped), [0], "tier 4: the published answer");
        let uncapped = view::publish(&m, &[ROOT_HANDLE]).unwrap();
        assert_eq!(uncapped.get(ROOT_HANDLE).unwrap().extra_resident, Some(false));
        assert_eq!(section(&uncapped), [1], "tier 5");
        lod_carry::forget();
        let mounted = frame_models(&m, &uncapped, &uncapped.view, ROOT_HANDLE,
            LodDetail::Retail, TEST_MOUNTED, &test_parts).unwrap();
        let (_, _, sections) = mounted.iter().find(|(f, _, _)| f.handle == ROOT_HANDLE).unwrap();
        assert_eq!(sections[0].section, 0, "mounted PRT still caps the tier");
        assert!(matches!(&sections[0].prt, Ok(scene_extract::layout::prt::EntryRead::Entry(_))));
    }

    #[test]
    fn frame_models_keeps_the_published_projection_fade_and_tier_constants() {
        let (mut m, _) = fixture();
        far_unflagged(&mut m);
        let records = view::publish(&m, &[ROOT_HANDLE]).unwrap();
        let before = lit_sections(&m, &records);
        assert!(before.iter().any(|(handle, _, _)| *handle == ROOT_HANDLE));
        for addr in [SIZE_FACTOR, FADE_SPAN_SCALE, BYTE_SCALE, LOD_FRACTION_MAX, records::PIXEL_QUANTIZE] {
            let old = m.f32(addr).unwrap();
            m.put_f32(addr, f32::NAN);
            assert_eq!(lit_sections(&m, &records), before, "changed {addr:#x} after publish");
            let next = view::publish(&m, &[ROOT_HANDLE]).unwrap();
            assert!(frame_models(&m, &next, &next.view, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).is_err());
            m.put_f32(addr, old);
        }
    }

    /// The tier limit (`0x004ba01c`) is the view record's: a limit changed
    /// in the arena after the publish is not seen.
    #[test]
    fn the_tier_limit_is_the_view_records() {
        let (mut m, _) = fixture();
        far_unflagged(&mut m);
        m.put_f32(ROOT + 0x30, 10.0).put_f32(0x0044_ae88, 0.8).put_f32(0x0045_dc5c, 0.2);
        let records = view::publish(&m, &[ROOT_HANDLE]).unwrap();
        assert_eq!(records.view.lod_limit, 5);
        m.put_u32(view::LOD_LIMIT, 4);
        let section = |records: &frame_scene::ObjectRecords| {
            lit_sections(&m, records).into_iter().find(|(h, _, _)| *h == ROOT_HANDLE).unwrap().2
        };
        assert_eq!(section(&records), [1], "tier 5 under the published limit");
        assert_eq!(section(&view::publish(&m, &[ROOT_HANDLE]).unwrap()), [0], "tier 4 once published");
    }

    /// The frame path fades an object at its distance over LOD Distance's
    /// reach (`model_records`); the light pass before it takes the same
    /// distance, so an object drawn past retail's disappear distance is
    /// sampled and stamped. Taken at retail's distance, it was left
    /// unsampled there, its refresh found the sample due and it was not
    /// drawn: it popped out at the disappear distance and back in inside.
    #[test]
    fn the_light_pass_draws_what_the_frame_path_draws_at_the_reach_distance() {
        let (mut m, _) = fixture();
        far_unflagged(&mut m);
        // Disappear at 50, begin fading at 40; the root at 60.
        m.put_f32(HLMT + 0x28, 50.0).put_f32(HLMT + 0x2c, 40.0).put_f32(ROOT + 0x30, 60.0);
        let drawn = |m: &FakeGuest, reach| light_pass::sample_targets(m, &[ROOT_HANDLE], reach).unwrap().2;
        assert_eq!(drawn(&m, 1.0), Vec::<u32>::new(), "retail: past the disappear distance");
        assert_eq!(drawn(&m, 2.0), vec![ROOT_HANDLE], "at 2x it is at 30, short of the fade");
        // Between them the two agree on a fading object too.
        m.put_f32(ROOT + 0x30, 45.0);
        assert_eq!(drawn(&m, 1.0), vec![ROOT_HANDLE]);
    }

    #[test]
    fn highest_selects_the_finest_section_at_long_range_on_a_private_overlay() {
        let (mut m, _) = fixture();
        // Keep the object visible while putting it beyond every detail
        // threshold. The active permutation has distinct far and near meshes.
        m.put_u32(ROOT + 4, 1 << 24)
            .put_f32(ROOT + 0x30, 100_000.0)
            .put_f32(DEFAULT_MODEL_DISTANCE, 200_000.0)
            .put_f32(ONE, 1.0)
            .put_f32(FADE_SPAN_SCALE, 2.0)
            .put_f32(FADE_MIN, 0.01)
            .put_f32(0x0044_ae88, 0.2)
            .put_f32(0x0045_dc5c, 0.8)
            .put_f32(BYTE_SCALE, 255.0)
            .put_u32(0x004b_a01c, 5)
            .put_f32(LOD_FRACTION_MAX, 1.0)
            .put_u16(0x17520 + 4, 0)
            .put_u32(HLMT + 0xc4, 1 << 1);
        for (i, threshold) in [100., 80., 60., 40., 20., 0.].into_iter().enumerate() {
            m.put_f32(HLMT + 0x34 + i as u32 * 4, threshold);
        }
        let before = m.clone();
        let (_, _, retail) = display_model(&m, ROOT_HANDLE, LodDetail::Retail, None).unwrap();
        let (_, _, highest) = display_model(&m, ROOT_HANDLE, LodDetail::Highest, None).unwrap();
        assert_eq!(retail[0].section, 0);
        assert_eq!(highest[0].section, 1);
        for (base, len) in [(ROOT, 0x300), (CACHE_ENTRIES, 0x100), (RENDER_RECORDS, RENDER_RECORD_SIZE as usize)] {
            assert_eq!(m.bytes(base, len).unwrap(), before.bytes(base, len).unwrap());
        }
    }

    #[test]
    fn native_display_uses_mounted_sections_without_requesting_guest_resources() {
        let (mut m, _) = fixture();
        let resource = SECTIONS + 0x5c;
        m.put_u32(resource + 0x34, 0)
            .put_u8(resource + 0x38 + 0x1e, 0)
            .put_u32(resource + 0x38 + 8, 128)
            .put_u32(resource + 0x38 + 0x20, NONE);
        let mounted = DisplayGeometry::One {
            model: 0x4141_0003,
            node_maps: &[Vec::new(), Vec::new()],
        };
        let (_, _, highest) = display_model(&m, ROOT_HANDLE, LodDetail::Highest, Some(mounted)).unwrap();
        assert_eq!(highest[0].section, 1);
        assert_eq!(m.u8(resource + 0x38 + 0x1e).unwrap(), 0);
        assert_eq!(m.u32(resource + 0x38 + 0x20).unwrap(), NONE);
    }

    /// Retail caps every pick at the render's tier limit (`[0x004ba01c]`,
    /// 4 by default): tier 5 is the cutscene tier. Highest is the finest
    /// tier at or under it, not tier 5.
    #[test]
    fn highest_stops_at_the_render_tier_limit() {
        let (mut m, _) = fixture();
        far_unflagged(&mut m);
        m.put_u32(0x004b_a01c, 4).put_u16(0x17520 + 14, 1).put_u16(0x17520 + 12, 0);
        let (_, _, capped) = display_model(&m, ROOT_HANDLE, LodDetail::Highest, None).unwrap();
        assert_eq!(capped[0].section, 0, "tier 4's section, not tier 5's");
        m.put_u32(0x004b_a01c, 5);
        let (_, _, open) = display_model(&m, ROOT_HANDLE, LodDetail::Highest, None).unwrap();
        assert_eq!(open[0].section, 1);
    }

    /// `object_cinematic_lod` (`0x002a2140`, `0x000bbf40`) sets body flag
    /// bit 19; retail's `0x0004bcc0` then stores tier 5 without the
    /// chooser or the tier-limit cap (`0x0004be21` to `0x0004becb`). The
    /// display path's Highest keeps that tier too.
    #[test]
    fn the_cinematic_lod_flag_draws_tier_5_past_the_tier_limit_under_highest() {
        let (mut m, _) = fixture();
        far_unflagged(&mut m);
        m.put_u32(0x004b_a01c, 4).put_u16(0x17520 + 14, 1).put_u16(0x17520 + 12, 0);
        let (_, _, plain) = display_model_why(&m, ROOT_HANDLE, LodDetail::Highest, None).unwrap();
        assert_eq!(plain[0].section, 0, "an ordinary object stops at the limit");
        let flags = m.u32(ROOT + 4).unwrap();
        m.put_u32(ROOT + 4, flags | (1 << 19));
        let (_, _, flagged) = display_model_why(&m, ROOT_HANDLE, LodDetail::Highest, None).unwrap();
        assert_eq!(flagged[0].section, 1, "tier 5's section, not the capped tier 4's");
    }

    #[test]
    fn highest_uses_the_next_authored_tier_when_the_finest_is_absent() {
        let (mut m, _) = fixture();
        far_unflagged(&mut m);
        m.put_u16(0x17520 + 14, u16::MAX)
            .put_u16(0x17520 + 12, 1);
        let (_, _, highest) = display_model(&m, ROOT_HANDLE, LodDetail::Highest, None).unwrap();
        assert_eq!(highest[0].section, 1);
    }

    #[test]
    fn both_arm_sections_use_their_own_pose_or_return_the_whole_setup_to_the_guest() {
        let (mut m, cpu) = fixture();
        let identity = m.bytes(ROOT + 0x200, 0x34).unwrap();
        let regions = 0x17200;
        let permutations = 0x17300;
        let actor = ROOT + 0x600;
        let animation = ROOT + 0x700;
        m.put_u32(ROOT + 0x10, NONE)
            .put_u32(MODEL + 4, 0)
            .put_u32(MODEL + 0x1c, 2)
            .put_u32(MODEL + 0x20, regions)
            .put_u32(MODEL + 0x48, 2)
            .put(0x17728 + 0x60, &identity)
            .put_u16(ROOT + 0x114, 2 * 0x34)
            .put(ROOT + 0x234, &identity)
            .put_u16(ROOT + 0x118, 20)
            .put_u16(ROOT + 0x280, 0)
            .put_u8(OBJECT_SLOTS + 3, 0)
            .put_u16(ROOT + 0x112, 0x500)
            .put_u16(ROOT + 0x33e, 0x600)
            .put_u16(actor + 0x36, u16::MAX)
            .put_u16(actor + 0x5e, u16::MAX)
            .put_u16(ROOT + 0x12a, 0x700)
            .put_u32(animation, 1)
            .put_u32(animation + 0x68, 1)
            .put_u16(ROOT + 0x148, 0x8000)
            .put_u16(ROOT + 0x1f6, 0x0100)
            .put_u8(palette::UNIT_NODE_ADJUSTMENTS_ENABLED, 0);
        for (i, x) in [(0, -3.0), (1, 5.0)] {
            let region = regions + i * 16;
            let perm = permutations + i * 16;
            let section = SECTIONS + i * 0x5c;
            m.put_u32(region + 8, 1)
                .put_u32(region + 12, perm)
                .put_u16(perm + 14, i as u16)
                .put_u16(section + 0x18, 1)
                .put_u16(section + 0x2c, i as u16)
                .put_f32(ROOT + 0x200 + i * 0x34 + 40, x);
        }
        let (_, _, sections) = display_model(&m, ROOT_HANDLE, LodDetail::Retail, None).unwrap();
        assert_eq!(sections.len(), 2);
        for (section, (index, x)) in sections.iter().zip([(0, -3.), (1, 5.)]) {
            assert_eq!(section.section, index);
            assert_eq!(section.rows, [[1., 0., 0., x], [0., 1., 0., 0.], [0., 0., 1., 0.]]);
        }

        let mut submitted = m.clone();
        let out = setup(&submitted, &cpu, LodDetail::Retail).unwrap();
        publish(&mut submitted, out);
        assert_eq!(submitted.u32(MAIN_COUNT).unwrap(), 2);
        let read = crate::native_world::Mem(&mut submitted);
        for (i, section) in sections.iter().enumerate() {
            let record = RENDER_RECORDS + i as u32 * RENDER_RECORD_SIZE;
            assert_eq!(native_render::object_nodes::node_rows(&read, record).unwrap(), section.rows);
        }

        // The pose tail's predicate holds (`0x113260`) and the unit names
        // nodes 0 and 1 (`+0x1f6`, `+0x1f7`), but the body holds no node
        // block (`+0x110` is 0), so `setup::adjust` finds nothing to turn:
        // the draw is the sim's pose, as with the tail off.
        m.put_u8(palette::UNIT_NODE_ADJUSTMENTS_ENABLED, 1);
        let (_, _, adjusted) = display_model(&m, ROOT_HANDLE, LodDetail::Retail, None).unwrap();
        assert_eq!(adjusted.len(), 2);
        for (adjusted, plain) in adjusted.iter().zip(&sections) {
            assert_eq!(adjusted.rows, plain.rows);
        }

        // A speaking unit: `0x10db60` holds, so retail draws a copy of the
        // pose with its overlays blended over it (`setup::overlay`). With no
        // graph on the manager nothing blends, so the copy is the pose.
        m.put_u8(palette::UNIT_NODE_ADJUSTMENTS_ENABLED, 0)
            .put_f32(0x0045_dbdc, 1e-4)
            .put_f32(ONE, 1.0)
            .put_u32(animation + 0x68, NONE)
            .put_u16(ROOT + 0x110, 2 * 32)
            .put(HLMT + 0xa4, &[0; 32])
            .map(0x0045_3750, 16)
            .map(0x0055_ebb0, 8)
            .map(overlay::RECORDS, 0x100)
            .map(overlay::MATRICES, 0x100)
            .put_u16(actor + 0x36, 3)
            .put_f32(actor + 0x40, 0.5);
        let pose = m.bytes(ROOT + 0x200, 2 * 0x34).unwrap();
        let drawn = |m: &FakeGuest| {
            let mut submitted = m.clone();
            let out = setup(&submitted, &cpu, LodDetail::Retail).unwrap();
            publish(&mut submitted, out);
            let read = crate::native_world::Mem(&mut submitted);
            for (i, section) in sections.iter().enumerate() {
                let record = RENDER_RECORDS + i as u32 * RENDER_RECORD_SIZE;
                assert_eq!(
                    native_render::object_nodes::node_rows(&read, record).unwrap(),
                    section.rows
                );
            }
            submitted.bytes(overlay::MATRICES, 2 * 0x34).unwrap()
        };
        assert_eq!(drawn(&m), pose);
        // The sim publishes the same copy for the frame path's walk.
        let objects = Pool::read(&m, OBJECT_POOL, 12).unwrap();
        let published = |m: &FakeGuest| publish_answers::pose(m, TAG_TABLE, objects, ROOT_HANDLE);
        assert_eq!(published(&m), Some(frame_scene::DrawnPose::Matrices(pose.clone())));
        // Faded out and not in a phase 1 to 6: the pose itself is drawn.
        m.put_f32(actor + 0x40, 0.0);
        assert_eq!(drawn(&m), vec![0; 2 * 0x34]);
        assert_eq!(published(&m), None, "the sim's pose: nothing published");
        // `0x10edd0`: a clip at `+0x5c` with one of its 13 channels on.
        m.put_u16(actor + 0x36, u16::MAX).put_u16(actor + 0x5e, 7);
        assert_eq!(drawn(&m), vec![0; 2 * 0x34], "every channel off");
        m.put_u8(actor + 0x6e + 12, 1);
        assert_eq!(drawn(&m), pose);
        assert_eq!(published(&m), Some(frame_scene::DrawnPose::Matrices(pose.clone())));
    }

    /// The walk's records start as the main view's reset `0x0002cb30`
    /// leaves them, whatever the guest's setup left: the counts and the
    /// group count at 0, every group row zeroed.
    #[test]
    fn the_walks_records_start_from_the_main_views_reset_not_the_guests_rows() {
        let mut m = FakeGuest::new();
        for count in [records::COUNT, records::MAIN_COUNT, records::ATTACHMENT_COUNT, records::GROUP_COUNT] {
            m.put_u32(count, 9);
        }
        for word in 0..records::GROUPS * records::GROUP_ROW / 4 {
            m.put_u32(records::GROUP_DATA + word * 4, 0x0300_0000 | word);
        }
        let mut staged = Staged::new(&m);
        reset_records(&mut staged).unwrap();
        for count in [records::COUNT, records::MAIN_COUNT, records::ATTACHMENT_COUNT, records::GROUP_COUNT] {
            assert_eq!(staged.u32(count).unwrap(), 0, "{count:#x}");
        }
        for word in 0..records::GROUPS * records::GROUP_ROW / 4 {
            assert_eq!(staged.u32(records::GROUP_DATA + word * 4).unwrap(), 0);
        }
        assert_eq!(m.u32(records::GROUP_COUNT).unwrap(), 9, "the guest's own are not written");
    }

    /// The frame path's walk draws the pose the sim published (a speaking
    /// copy or the look adjust's) straight from the record. A
    /// refused one is a named refusal; none published is the sim's pose.
    #[test]
    fn the_frame_paths_pose_is_the_published_drawn_copy() {
        let (mut m, _) = fixture();
        m.put_u32(MODEL + 0x48, 2).put_u16(ROOT + 0x114, 2 * 0x34).put_u16(ROOT + 0x116, 0x200);
        m.put_u16(ROOT + 0x112, u16::MAX);
        let records = |pose: Option<frame_scene::DrawnPose>| {
            frame_scene::ObjectRecords::new(frame_scene::ViewRecord::default(), Vec::new())
                .with_poses(pose.map(|p| (ROOT_HANDLE, p)).into_iter().collect())
        };
        fn pose_of<'a>(m: &FakeGuest, records: &'a frame_scene::ObjectRecords) -> Result<palette::Pose<'a>> {
            let objects = Pool::read(m, OBJECT_POOL, 12)?;
            let mut staged = Staged::new(m);
            let pose = palette::object_pose(
                &mut staged, TAG_TABLE, objects, ROOT_HANDLE, MODEL, ROOT, DEFINITION, HLMT, &[], Some(records),
            );
            assert!(staged.finish().writes.is_empty());
            pose
        }
        assert_eq!(pose_of(&m, &records(None)), Ok(palette::Pose::Address(ROOT + 0x200)));
        let copy = vec![7u8; 2 * 0x34];
        let address = copy.as_ptr();
        let drawn = records(Some(frame_scene::DrawnPose::Matrices(copy)));
        // The next tick invalidated the source block. Only an object
        // still drawing the sim's pose depends on it.
        m.put_u16(ROOT + 0x116, u16::MAX);
        let palette::Pose::Published(bytes) = pose_of(&m, &drawn).unwrap() else { panic!("no drawn copy") };
        assert_eq!(bytes.as_ptr(), address);
        assert!(matches!(pose_of(&m, &records(None)), Err(Refusal::Palette(PaletteRefusal::PoseBlock { .. }))));
        let refused = records(Some(frame_scene::DrawnPose::Refused("clip".to_owned())));
        assert_eq!(
            pose_of(&m, &refused),
            Err(Refusal::Palette(PaletteRefusal::PublishedPose { object: ROOT_HANDLE }))
        );
    }

    #[test]
    fn setup_emits_parent_then_child_and_publishes_palette_and_cache() {
        let (mut mem, cpu) = fixture();
        let out = setup(&mem, &cpu, LodDetail::Retail).unwrap();
        assert_eq!(out.al, Some(0));
        assert_eq!(mem.u32(RECORD_COUNT).unwrap(), 0);
        publish(&mut mem, out);
        assert_eq!(mem.u32(RECORD_COUNT).unwrap(), 2);
        assert_eq!(mem.u32(MAIN_COUNT).unwrap(), 2);
        let record = |index: u32| RENDER_RECORDS + index * RENDER_RECORD_SIZE;
        let section = |index| (mem.u32(record(index) + 0xc).unwrap() >> 9) & 0x1ff;
        assert_eq!([section(0), section(1)], [1, 0]);
        let bytes = BLOCK_MATRICES + MATRIX_STRIDE;
        assert_eq!(mem.u32(NODE_BLOCKS - 4).unwrap(), 2 * bytes);
        assert_eq!(mem.u32(record(0) + 8).unwrap(), 0);
        assert_eq!(mem.u32(record(1) + 8).unwrap(), bytes);
        assert_eq!(mem.u16(NODE_BLOCKS).unwrap(), 1);
        assert_eq!(mem.f32(NODE_BLOCKS + BLOCK_MATRICES).unwrap(), 1.0);
        for i in 0..2 {
            let entry = CACHE_ENTRIES + i * 0x100;
            assert_eq!(mem.u32(entry + 0xc).unwrap(), 23);
            assert_eq!(mem.u8(entry + 0xbc).unwrap(), 5);
            assert_eq!(mem.u8(entry + 0xc0).unwrap(), (1 - i) as u8);
            assert_eq!(mem.u32(RESOURCE_SLOTS + i * 0x18 + 0x14).unwrap(), 73);
        }
    }

    #[test]
    fn object_and_child_choose_detail_by_distance_at_output_resolution() {
        let run = |scale, pose_mask| {
            let (mut mem, cpu) = fixture();
            mem.put_u32(ROOT + 4, 1 << 24)
                .put_u32(CHILD + 4, 1 << 24)
                .put_u32(HLMT + 0xc4, pose_mask)
                .put_u8(FORCE_FULL_LOD, 1)
                .put_f32(0x0044_ae90, 1.0) // override's local LOD multiplier
                .put_f32(0x0044_ae88, 0.1) // hysteresis
                .put_f32(0x0045_dc78, 1.0)
                .put_u32(0x004b_a01c, 5)
                .put_f32(records::PIXEL_QUANTIZE, 0.5)
                .put_f32(CAMERA, -100.0);
            for (i, threshold) in [55.0, 35.0, 20.0, 15.0, 5.0, 0.0].into_iter().enumerate() {
                mem.put_f32(HLMT + 0x34 + 4 * i as u32, threshold);
            }
            let lod = if scale == 1.0 { LodDetail::Retail } else { LodDetail::Scaled(scale) };
            let output = setup(&mem, &cpu, lod).unwrap();
            publish(&mut mem, output);
            assert_eq!(mem.u32(RECORD_COUNT).unwrap(), 2);
            let lods = [0, 1].map(|i| mem.u8(CACHE_ENTRIES + 0x100 * i + 0xbc).unwrap());
            let bytes = [0, 1].map(|i| mem.u8(0x004c_0b84 + i).unwrap());
            (lods, bytes)
        };
        assert_eq!(run(1.0, 0), ([0; 2], [5; 2]));
        assert_eq!(run(4.0, 0), ([2; 2], [20; 2]));
        assert_eq!(run(4.0 * 1.5, 0), ([3; 2], [30; 2]));
        assert_eq!(run(4.0, 1), ([0; 2], [20; 2]));
    }

    #[test]
    fn setup_retries_the_prior_lod_when_the_requested_section_is_unavailable() {
        let (mut mem, cpu) = fixture();
        let resource = SECTIONS + 0x5c + 0x38;
        mem.put_u8(resource + 0x1e, 0)
            .put_u32(resource + 8, 0)
            .put_u8(CACHE_ENTRIES + 0xbc, 4)
            .put_u8(CACHE_ENTRIES + 0xc0, 1);
        let out = setup(&mem, &cpu, LodDetail::Retail).unwrap();
        publish(&mut mem, out);
        assert_eq!(mem.u32(RECORD_COUNT).unwrap(), 2);
        assert_eq!((mem.u32(RENDER_RECORDS + 0xc).unwrap() >> 9) & 0x1ff, 0);
        assert_eq!(mem.u8(CACHE_ENTRIES + 0xbc).unwrap(), 4);
        assert_eq!(mem.u32(CACHE_ENTRIES + 0x4c).unwrap(), NONE);
        assert_eq!(mem.u32(CACHE_ENTRIES + 0xc).unwrap(), 23);
    }

    #[test]
    fn incomplete_child_discards_the_parent_plan() {
        let (mut mem, cpu) = fixture();
        let child_resource = SECTIONS + 0x38;
        mem.put_u8(child_resource + 0x1e, 0)
            .put_u32(child_resource + 8, 16)
            .put_u32(child_resource + 0x20, NONE);
        assert!(matches!(setup(&mem, &cpu, LodDetail::Retail), Err(Refusal::Residency)));
        assert_eq!(mem.u32(RECORD_COUNT).unwrap(), 0);
        assert_eq!(mem.u32(NODE_BLOCKS - 4).unwrap(), 0);
        assert_eq!(mem.u32(CACHE_ENTRIES + 0xc).unwrap(), 0);
    }

    #[test]
    fn first_person_emits_its_slot_and_leaves_the_caller_a_retry() {
        let (mut mem, mut cpu) = fixture();
        let first = sections::FIRST_PERSON_MODELS;
        let pose = mem.bytes(ROOT + 0x200, 0x34).unwrap();
        mem.put_u32(sections::FIRST_PERSON_OWNER, ROOT_HANDLE)
            .put_u16(sections::FIRST_PERSON_COUNT, 1)
            .put_u32(first, 0x4141_0003)
            .put_u32(first + 4, ROOT_HANDLE)
            .put_u32(first + 8, 1)
            .put(first + 0xc, &pose)
            .put_u32(0x004b_9ed8, NONE)
            .put_u32(LIGHT_VIS + 0x14, LIST)
            .put_u32(LIGHT_VIS + VIEW_KIND, 1)
            .put_u32(CURRENT_VIS, LIGHT_VIS);
        cpu.esi = LIGHT_VIS;
        // A cached white slot on a static tag, but a red tint on the
        // owner's live body. A colour is a pair of 12-byte RGB vectors.
        mem.put_f32(BYTE_SCALE, 255.0)
            .put_u16(ROOT + 0x124, 24)
            .put_u16(ROOT + 0x126, 0x290)
            .put_f32(ROOT + 0x29c, 1.0)
            .put_u32(CACHE_ENTRIES + 0xa8, 0x00ff_ffff)
            .put_u8(CACHE_ENTRIES + 0xb8, 1)
            .put_u8(CACHE_ENTRIES + 0xbc, 0)
            .put_u32(CACHE_ENTRIES + 0x4c, 0)
            .put_u32(CACHE_ENTRIES + 0x50, 23)
            .put_u16(0x17510 + 4, 1);
        let out = setup(&mem, &cpu, LodDetail::Highest).unwrap();
        assert_eq!(out.al, Some(1));
        publish(&mut mem, out);
        assert_eq!(mem.u32(RECORD_COUNT).unwrap(), 1);
        assert_eq!(mem.u32(MAIN_COUNT).unwrap(), 0);
        assert_eq!(mem.u32(CACHE_ENTRIES + 0xa8).unwrap(), 0x00ff_0000);
        assert_eq!(mem.u32(RENDER_RECORDS).unwrap() & 0xc00, 0xc00);
        assert_eq!((mem.u32(RENDER_RECORDS + 0xc).unwrap() >> 9) & 0x1ff, 0);

        mem.put_u32(STACK + 8, 1);
        let retry = setup(&mem, &cpu, LodDetail::Retail).unwrap();
        assert_eq!(retry.al, Some(0));
        publish(&mut mem, retry);
        assert_eq!(mem.u32(RECORD_COUNT).unwrap(), 3);
        assert_eq!(
            mem.u32(RENDER_RECORDS + RENDER_RECORD_SIZE).unwrap() & 0xc06,
            4
        );
    }

    /// The first person's arms and weapon are drawn by their own walk
    /// (`viewmodels::extract`, run with no published records), never by
    /// the frame path's: the objects stage leaves the owner out, the frame
    /// path's records answer none of its rows, and a view whose sim
    /// published records for its world objects still draws the arms.
    #[test]
    fn the_first_persons_arms_draw_by_their_own_walk_beside_the_published_world() {
        use engine::render::light_gather::first_person_items::{ModelPart, MountedParts, SectionParts};
        use frame_scene::{Camera, SceneBuilder, SceneId, ViewKey, ViewKind};
        let (mut mem, _) = fixture();
        let model = 0x4141_0003;
        let row = sections::FIRST_PERSON_MODELS;
        let pose = mem.bytes(ROOT + 0x200, 0x34).unwrap();
        mem.put_u32(sections::FIRST_PERSON_OWNER, ROOT_HANDLE)
            .put_u32(sections::FIRST_PERSON_COUNT, 1)
            .put_u32(row, model)
            .put_u32(row + 4, ROOT_HANDLE)
            .put_u32(row + 8, 0)
            .put(row + 0xc, &pose)
            .put_u32(0x004b_9ed8, NONE)
            .put_u32(TAG_TABLE + 0x40, u32::from_be_bytes(*b"shad"))
            .put_f32(MIN_DEPTH, 0.125)
            .put_u32(SECTIONS + 0x34, 0);
        // The frame path draws no first person, whatever was published.
        let records = view::publish(&mem, &[ROOT_HANDLE]).unwrap();
        assert_eq!(records.view.first_person_owner, ROOT_HANDLE);
        assert!(frame_models(&mem, &records, &records.view, ROOT_HANDLE, LodDetail::Retail, TEST_MOUNTED, &test_parts).is_err());
        let part = ModelPart {
            kind: 0, flags: 0, material: 0, first_subpart: 0, subpart_count: 0, size: 1f32.to_bits(), native: false,
        };
        let parts = MountedParts::from([(model, vec![SectionParts {
            parts: vec![part, ModelPart { kind: 1, flags: 8, ..part }],
            has_subparts: false,
            subparts: Vec::new(),
        }])]);
        let camera = Camera {
            position: [-1., 0., 1.], forward: [1., 0., 0.], up: [0., 0., 1.],
            fov: 1., projection_xy: None, viewport: [0, 0, 480, 640], near: 0.125, far: 512.,
        };
        let mut builder = SceneBuilder::default();
        builder.begin(SceneId::default());
        builder.open_view(ViewKey { player: 0, view: 0, kind: ViewKind::FirstPerson }, camera).unwrap();
        append_viewmodels(&mem, camera, TEST_MOUNTED, &parts, None, &|_, _, _, _, _, _| None, &mut builder)
            .expect("the first person's walk refuses nothing");
        let (scene, view) = builder.open().unwrap();
        let instances = scene.instances_of(view);
        assert_eq!(instances.len(), 1);
        assert_eq!(instances[0].model, model);
        assert_eq!(scene.parts_of(&instances[0]).len(), 1);
    }

    /// The look-down body row at 0x16621f has the unit as its owner and
    /// flag 0. Its geometry lives in the native mount, including the
    /// part numbering, the material, and the strip/list bit.
    #[test]
    fn the_look_down_body_draws_from_its_mounted_section() {
        use engine::render::light_gather::first_person_items::{ModelPart, MountedParts, SectionParts};
        use frame_scene::{Camera, PartFlags, SceneBuilder, SceneId, ViewKey, ViewKind};
        let (mut mem, _) = fixture();
        let model = 0x4141_0003;
        let shader = 0x4141_0004;
        let row = sections::FIRST_PERSON_MODELS;
        let pose = mem.bytes(ROOT + 0x200, 0x34).unwrap();
        mem.put_u32(sections::FIRST_PERSON_OWNER, ROOT_HANDLE)
            .put_u32(sections::FIRST_PERSON_COUNT, 1)
            .put_u32(row, model)
            .put_u32(row + 4, ROOT_HANDLE)
            .put_u32(row + 8, 0)
            .put(row + 0xc, &pose)
            .put_u32(0x004b_9ed8, NONE)
            .put_u32(TAG_TABLE + 0x40, u32::from_be_bytes(*b"shad"))
            .put_f32(MIN_DEPTH, 0.125)
            .put_u32(SECTIONS + 0x34, 0);
        let part = ModelPart {
            kind: 0, flags: 0, material: 0, first_subpart: 0, subpart_count: 0, size: 1f32.to_bits(), native: false,
        };
        let parts = MountedParts::from([(model, vec![SectionParts {
            parts: vec![part, ModelPart { kind: 1, flags: 8, ..part }],
            has_subparts: false,
            subparts: Vec::new(),
        }])]);
        let camera = Camera {
            position: [-1., 0., 1.], forward: [1., 0., 0.], up: [0., 0., 1.],
            fov: 1., projection_xy: None, viewport: [0, 0, 480, 640], near: 0.125, far: 512.,
        };
        let mut builder = SceneBuilder::default();
        builder.begin(SceneId::default());
        builder.open_view(ViewKey { player: 0, view: 0, kind: ViewKind::FirstPerson }, camera).unwrap();
        append_viewmodels(&mem, camera, TEST_MOUNTED, &parts, None, &|_, _, _, _, _, _| None, &mut builder).unwrap();
        let (scene, view) = builder.open().unwrap();
        let instances = scene.instances_of(view);
        assert_eq!(instances.len(), 1);
        assert_eq!(instances[0].model, model);
        let drawn = scene.parts_of(&instances[0]);
        assert_eq!(drawn.len(), 1);
        assert_eq!((drawn[0].key.part, drawn[0].key.shader, drawn[0].layer), (1, shader, 3));
        assert!(!drawn[0].flags.contains(PartFlags::STRIP));

        // A released hand keeps the mounted gun's exact retail rows despite its measured grip.
        use scene_extract::layout::aux_depth as aux;
        let mut equipped = mem.clone();
        equipped.put_f32(aux::AUX_SCALE, 0.125).put_f32(aux::ONE, 1.)
            .put_f32(aux::CLIP_NEAR, 0.1).put_f32(aux::CLIP_FAR, 1000.)
            .put_f32(aux::SCALE_NUMERATOR, 1.).put_f32(aux::SCALE_DENOMINATOR, 1.);
        let toggle = aux::read(&crate::native_world::Mem(&mut equipped)).unwrap();
        equipped.put_u32(row + 4, CHILD_HANDLE).put_u32(row + 8, 1)
            .put_u8(ROOT + 0x212, 3).put_u32(ROOT + 0x218 + 12, CHILD_HANDLE);
        let mut measured = crate::native_objects::NativeSet::default();
        measured.weapon_grips.insert(equipped.u32(CHILD).unwrap() as u16,
            native_render::hand_pose::measured_grip(r"objects\weapons\rifle\shotgun\shotgun").unwrap());
        let extract_rows = |set: Option<&crate::native_objects::NativeSet>| {
            let mut builder = SceneBuilder::default();
            builder.begin(SceneId::default());
            builder.open_view(view.key, camera).unwrap();
            builder.set_aux_depth(toggle).unwrap();
            append_viewmodels(&equipped, camera, TEST_MOUNTED, &parts, set, &|_, _, _, _, _, _| None, &mut builder).unwrap();
            let (s, v) = builder.open().unwrap();
            assert_eq!(v.aux_depth, Some(toggle));
            assert_eq!(s.instances_of(v)[0].key, frame_scene::InstanceKey(CHILD_HANDLE));
            assert!(!s.rows.is_empty());
            s.rows.iter().map(|r| r.map(f32::to_bits)).collect::<Vec<_>>()
        };
        assert_eq!(extract_rows(None), extract_rows(Some(&measured)));

        // The live grip edit (`vr.grip.set`) is pinned at this extract, for
        // its map, load and weapon datum alone; reset draws the stock grip.
        {
            use native_render::hand_pose::{self, GunHand, Request};
            let shotgun = r"objects\weapons\rifle\shotgun\shotgun";
            let datum = equipped.u32(CHILD).unwrap() as u16;
            let mut here = measured.clone();
            (here.map, here.generation) = ("a30".into(), 7);
            hand_pose::publish_weapons("a30", 7, [(shotgun.to_owned(), datum)]);
            hand_pose::set_gun_hand(Some(GunHand { offset: [0.1, -0.05, 0.0], forward: [1., 0., 0.], up: [0., 0., 1.] }));
            // The placed gun sets the part's `at_hand` flag, which the retail-rows check above rules out.
            let rows_at = |set: Option<&crate::native_objects::NativeSet>| {
                let mut builder = SceneBuilder::default();
                builder.begin(SceneId::default());
                builder.open_view(view.key, camera).unwrap();
                builder.set_aux_depth(toggle).unwrap();
                append_viewmodels(&equipped, camera, TEST_MOUNTED, &parts, set, &|_, _, _, _, _, _| None, &mut builder).unwrap();
                let (s, _) = builder.open().unwrap();
                s.rows.iter().map(|r| r.map(f32::to_bits)).collect::<Vec<_>>()
            };
            let request = Request { map: "a30", weapon: shotgun, datum: None, base: None };
            let stock = rows_at(Some(&here));
            let applied = hand_pose::set_grip(&request, [-0.2, -0.01, -0.05]).unwrap();
            let moved = rows_at(Some(&here));
            assert_ne!(moved, stock, "the pinned contact moves the placed gun");
            assert_eq!(hand_pose::grip_applied(), applied.generation, "the extract drew the generation set");
            let mut other_load = here.clone();
            other_load.generation = 8;
            assert_eq!(rows_at(Some(&other_load)), stock, "another load draws the measured grip");
            let mut other_map = here.clone();
            other_map.map = "b30".into();
            assert_eq!(rows_at(Some(&other_map)), stock, "another map draws the measured grip");
            hand_pose::reset_grip(&request).unwrap();
            assert_eq!(rows_at(Some(&here)), stock, "reset restores the stock rows bit for bit");
            hand_pose::set_gun_hand(None);
        }

        // Hit on the shield, the arms draw again with the row's first-person
        // impact shader (`+0x80`), in layer 15 at level 0 alone: an item of
        // the view's last layer pass, the base part still in layer 3.
        let shield = shield_hit(&mut mem, 0x80);
        let mut builder = SceneBuilder::default();
        builder.begin(SceneId::default());
        builder.open_view(ViewKey { player: 0, view: 0, kind: ViewKind::FirstPerson }, camera).unwrap();
        append_viewmodels(&mem, camera, TEST_MOUNTED, &parts, None, &|_, _, _, _, _, _| None, &mut builder).unwrap();
        let (scene, view) = builder.open().unwrap();
        let drawn = scene.parts_of(&scene.instances_of(view)[0]);
        assert_eq!(drawn.len(), 1, "the overlay takes no layer-3 part");
        assert_eq!(drawn[0].key.shader, shader);
        let passes = scene.layers_of(view);
        assert_eq!(passes.iter().map(|p| p.layer).collect::<Vec<_>>(), [15]);
        let items = scene.items_of(&passes[0]);
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].key.shader, items[0].key.part, items[0].level), (shield, 1, 0));
    }

    /// A view model's record names its owner from the walk that wrote it, not
    /// from the cache the guest reads back: a cache whose high-water mark does
    /// not reach the record's index (`objects::cache_owner` answers `None`,
    /// the log's "render record 0 has no object owner") still draws the arms.
    #[test]
    fn a_view_model_record_takes_its_owner_from_its_walk() {
        use engine::render::light_gather::first_person_items::{ModelPart, MountedParts, SectionParts};
        use frame_scene::{Camera, SceneBuilder, SceneId, ViewKey, ViewKind};
        let (mut mem, _) = fixture();
        let model = 0x4141_0003;
        let shader = 0x4141_0004;
        let row = sections::FIRST_PERSON_MODELS;
        let pose = mem.bytes(ROOT + 0x200, 0x34).unwrap();
        mem.put_u32(sections::FIRST_PERSON_OWNER, ROOT_HANDLE)
            .put_u32(sections::FIRST_PERSON_COUNT, 1)
            .put_u32(row, model)
            .put_u32(row + 4, ROOT_HANDLE)
            .put_u32(row + 8, 0)
            .put(row + 0xc, &pose)
            .put_u32(0x004b_9ed8, NONE)
            .put_u32(TAG_TABLE + 0x40, u32::from_be_bytes(*b"shad"))
            .put_f32(MIN_DEPTH, 0.125)
            .put_u32(SECTIONS + 0x34, 0);
        let part = ModelPart {
            kind: 0, flags: 0, material: 0, first_subpart: 0, subpart_count: 0, size: 1f32.to_bits(), native: false,
        };
        let parts = MountedParts::from([(model, vec![SectionParts {
            parts: vec![part, ModelPart { kind: 1, flags: 8, ..part }],
            has_subparts: false,
            subparts: Vec::new(),
        }])]);
        let camera = Camera {
            position: [-1., 0., 1.], forward: [1., 0., 0.], up: [0., 0., 1.],
            fov: 1., projection_xy: None, viewport: [0, 0, 480, 640], near: 0.125, far: 512.,
        };
        let _ = shader;
        mem.put_u32(LIGHT_CACHE + 0x38, 0);
        let mut builder = SceneBuilder::default();
        builder.begin(SceneId::default());
        builder.open_view(ViewKey { player: 0, view: 0, kind: ViewKind::FirstPerson }, camera).unwrap();
        append_viewmodels(&mem, camera, TEST_MOUNTED, &parts, None, &|_, _, _, _, _, _| None, &mut builder).unwrap();
        let (scene, view) = builder.open().unwrap();
        assert_eq!(scene.instances_of(view).len(), 1);
    }

    /// A menu model view's object: `sample_roots` runs over it before the
    /// host plans it (`native_hud::sample_model_views`), so the setup finds
    /// the pass's result for the frame and no longer refuses the due
    /// sample.
    #[test]
    fn a_model_view_object_whose_sample_was_taken_is_not_refused_as_due() {
        let (mut mem, cpu) = fixture();
        let first = sections::FIRST_PERSON_MODELS;
        let pose = mem.bytes(ROOT + 0x200, 0x34).unwrap();
        mem.put_u32(sections::FIRST_PERSON_OWNER, ROOT_HANDLE)
            .put_u16(sections::FIRST_PERSON_COUNT, 1)
            .put_u32(first, 0x4141_0003)
            .put_u32(first + 4, ROOT_HANDLE)
            .put_u32(first + 8, 1)
            .put(first + 0xc, &pose)
            .put_u32(0x004b_9ed8, NONE)
            .put_u16(0x17510 + 4, 1)
            .put_u32(ROOT + 4, 1 << 19)
            .put_u16(ROOT + 0xd0, u16::MAX)
            .put_u32(CACHE_ENTRIES + 8, NONE)
            // A frame no other test samples on: the pass is process-wide.
            .put_u32(FRAME, 4141);
        mem.map(0x0044_5000, 0x1000).map(0x0045_e000, 0x1000);
        let due = |mem: &FakeGuest| matches!(setup(mem, &cpu, LodDetail::Highest).map(|o| o.al), Err(Refusal::Lighting(LightingRefusal::SampleDue { .. })));
        assert!(due(&mem), "no pass ran: the sample is due");
        light_pass::record_pass(4141, ROOT_HANDLE, frame_scene::LightPass::Refreshed);
        assert!(!due(&mem), "the pass sampled the object this frame");
    }

    /// A call the setup cannot build is the guest's, never the "not drawn"
    /// exit: the first person's arms whose light sample is due (the guest
    /// samples it, and the weapon copies it), and a model in a menu's view
    /// (Choose Profile's Spartan). Taking the exit for them lost the arms,
    /// left the weapon black on a light never sampled, and lost the
    /// Spartan.
    #[test]
    fn a_setup_the_build_refuses_runs_the_guest_body_and_is_not_dropped() {
        let (mut mem, mut cpu) = fixture();
        let first = sections::FIRST_PERSON_MODELS;
        let pose = mem.bytes(ROOT + 0x200, 0x34).unwrap();
        mem.put_u32(sections::FIRST_PERSON_OWNER, ROOT_HANDLE)
            .put_u16(sections::FIRST_PERSON_COUNT, 1)
            .put_u32(first, 0x4141_0003)
            .put_u32(first + 4, ROOT_HANDLE)
            .put_u32(first + 8, 1)
            .put(first + 0xc, &pose)
            .put_u32(0x004b_9ed8, NONE)
            .put_u16(0x17510 + 4, 1)
            // The arms' owner is the root and takes its own sample, which
            // it has never taken (not the default lighting, no BSP light).
            .put_u32(ROOT + 4, 1 << 19)
            .put_u16(ROOT + 0xd0, u16::MAX)
            .put_u32(CACHE_ENTRIES + 8, NONE);
        // The sample period's pixel thresholds.
        mem.map(0x0044_5000, 0x1000).map(0x0045_e000, 0x1000);
        let flags = mem.u16(FLAGS).unwrap();
        let built = setup(&mem, &cpu, LodDetail::Highest).map(|o| o.al);
        assert!(
            matches!(
                built,
                Err(Refusal::Lighting(LightingRefusal::SampleDue {
                    object: ROOT_HANDLE,
                    last: NONE,
                    frame: 23,
                    ..
                }))
            ),
            "{built:?}"
        );
        let (_, call) = super::super::setup_call(&mem, &cpu, LodDetail::Highest);
        assert!(
            matches!(
                call,
                Err(Refusal::Lighting(LightingRefusal::SampleDue { .. }))
            ),
            "the guest samples the light and builds the records"
        );

        // A menu's model view is a view the build takes: kind 3 is none of
        // the main (0) and light (1, 2) arms.
        let ui_view = 0x0004_2000;
        mem.map(ui_view, 0x3000)
            .put_u32(ui_view + 0x14, LIST)
            .put_u32(ui_view + VIEW_KIND, 3)
            .put_u32(sections::FIRST_PERSON_OWNER, NONE);
        cpu.esi = ui_view;
        let (_, call) = super::super::setup_call(&mem, &cpu, LodDetail::Retail);
        assert!(
            !matches!(call, Err(Refusal::Unsupported(UnsupportedRefusal::View { .. }))),
            "a menu's model view is built, not refused by its kind"
        );
        assert_eq!(mem.u16(FLAGS).unwrap(), flags, "no row is marked not drawn");
    }

    #[test]
    fn zero_opacity_marks_only_the_low_visibility_byte_and_returns_retry() {
        let (mut mem, mut cpu) = fixture();
        mem.put_u32(ROOT + 4, 0)
            .put_u32(DEFINITION + 0x38, NONE)
            .put_u32(sections::FIRST_PERSON_OWNER, ROOT_HANDLE)
            .put_u16(FLAGS, 0x84a0)
            .put_u32(LIGHT_VIS + 0x14, LIST)
            .put_u32(LIGHT_VIS + VIEW_KIND, 1);
        cpu.esi = LIGHT_VIS;
        let out = setup(&mem, &cpu, LodDetail::Retail).unwrap();
        assert_eq!(out.al, Some(1));
        assert_eq!((out.ecx, out.edx), (Some(FLAGS), Some(FLAGS)));
        assert_eq!(mem.u16(FLAGS).unwrap(), 0x84a0);
        publish(&mut mem, out);
        assert_eq!(mem.u16(FLAGS).unwrap(), 0x84a1);

        mem.put_u32(STACK + 8, 1);
        assert_eq!(setup(&mem, &cpu, LodDetail::Retail).unwrap().al, Some(0));
    }
}
