//! The object arm of the shared record writer in the section-emission
//! loop. Resources and node palettes have already been chosen there.

use super::objects::VIEW_KIND;
use super::setup::SceneView;
use super::*;
use native_render::skip::{RENDER_RECORD_SIZE, RENDER_RECORDS};

pub(super) const COUNT: u32 = 0x004c_0b78;
pub(super) const MAIN_COUNT: u32 = 0x004c_0b7c;
pub(super) const CURRENT_VIS: u32 = 0x004c_0b80;
const PIXEL_SIZES: u32 = 0x004c_0b84;
const ATTACHMENTS: u32 = 0x004c_0ed6;
const ATTACHMENT_DATA: u32 = 0x004c_1228;
pub(super) const ATTACHMENT_COUNT: u32 = 0x004c_1528;
pub(super) const GROUP_DATA: u32 = 0x004c_152c;
pub(super) const GROUP_COUNT: u32 = 0x004c_19ac;
/// One group's row in [`GROUP_DATA`], and how many rows there are.
pub(super) const GROUP_ROW: u32 = 0x24;
pub(super) const GROUPS: u32 = 32;
pub(super) const FULL_RECT: u32 = 0x0050_9410;
pub(super) const EMPTY_RECT: u32 = 0x0050_9411;
pub(super) const RECT_MIN: u32 = 0x0044_09d4;
pub(super) const RECT_TINY: u32 = 0x0045_dbdc;
pub(super) const PIXEL_QUANTIZE: u32 = 0x0045_dc20;
pub(super) const SHADE_QUANTIZE: u32 = 0x0045_dd5c;
const RECORD_LIMIT: u32 = 0x352;

pub(super) fn build(m: &dyn GuestMemory, cpu: &CpuAbi, scale: f32) -> (SceneList, Result<Output>) {
    (SceneList::ObjectRecord, append(m, cpu, scale))
}

fn append(m: &dyn GuestMemory, cpu: &CpuAbi, scale: f32) -> Result<Output> {
    fp_supported(cpu)?;
    let mut out = plan_append(
        m,
        cpu.eax,
        cpu.ecx,
        cpu.edx,
        scale,
        |offset| stack(m, cpu, offset),
        None,
        false,
        None,
    )?;
    out.pop = 0x54;
    Ok(out)
}

/// Record fields after the object section walk has selected its palette,
/// overlay group, region and section. The same writer serves the guest
/// append-site fallback.
pub(super) struct ObjectRecord {
    pub section: u32,
    pub selector: u16,
    pub node_count: u8,
    pub flags: u32,
    pub model: u32,
    pub palette: u32,
    pub region: u32,
    pub lighting: u32,
    pub clip_mask: u16,
    pub opacity: u8,
    pub attachment: u32,
    pub pixels: f32,
    pub group: u32,
    pub group_cookie: u32,
    pub clip_flags: u16,
    pub full_rect: bool,
    pub empty_rect: bool,
    pub mirror_mode: bool,
    pub mirror_alpha: f32,
    pub effect_alpha: f32,
    pub group_depth: f32,
    pub sphere: ([f32; 3], f32),
}

/// What the frame path's record writer takes in place of the guest's
/// state (docs/engine/frame-scene/frame-scene.md, "6.1 Object planning on
/// the render thread"): the view's camera and constants for projection
/// and quantization, and the published objects and lightmap group for
/// lighting. A mirror has its own view and shares the main view's objects.
///
/// Its rows are its own. Retail's rows (`0x004ba138`, past the raw end of
/// `.data`, so zero at boot) are written only by the writer `0x0002cbf0`,
/// which keeps the old byte `+0x1b`'s high nibble (`0x0002cc9d`..
/// `0x0002ccb6`) and writes `+0x14` only under flag `0x40` (`0x0002cf76`).
/// No other code writes `+0x1b`, so its high nibble is always 0, and the
/// one reader of `+0x14`, `0x000460d0`, reads it only under flag `0x40`
/// (`0x000460de`). The frame path's row therefore starts zeroed and is
/// never read from the guest. Its view is the main view (`CURRENT_VIS`
/// staged to `MAIN_VIS`), whose kind is 0.
#[derive(Clone, Copy)]
pub(super) struct FramePath<'a> {
    pub view: &'a frame_scene::ViewRecord,
    pub records: &'a frame_scene::ObjectRecords,
}

impl ObjectRecord {
    /// `frame`: the frame path's published state ([`FramePath`]); `None`
    /// reads the guest's.
    pub(super) fn plan(
        &self, m: &dyn GuestMemory, scale: f32, mounted: bool, frame: Option<FramePath<'_>>,
    ) -> Result<Output> {
        let words = [
            self.flags,
            self.model,
            self.palette,
            self.region,
            self.lighting,
            u32::from(self.clip_mask),
            u32::from(self.opacity),
            0, // The object arm always uses its palette.
            self.attachment,
            self.pixels.to_bits(),
            self.group,
            self.group_cookie,
            u32::from(self.full_rect),
            u32::from(self.empty_rect),
            u32::from(self.mirror_mode),
            self.mirror_alpha.to_bits(),
            self.effect_alpha.to_bits(),
            self.group_depth.to_bits(),
            u32::from(self.clip_flags),
        ];
        plan_append(
            m,
            self.section,
            u32::from(self.selector),
            u32::from(self.node_count),
            scale,
            |offset| {
                words
                    .get(offset as usize / 4)
                    .copied()
                    .ok_or(Refusal::Layout)
            },
            Some(self.sphere),
            mounted,
            frame,
        )
    }
}

fn plan_append(
    m: &dyn GuestMemory,
    section: u32,
    selector: u32,
    lod: u32,
    scale: f32,
    args: impl Fn(u32) -> Result<u32>,
    sphere: Option<([f32; 3], f32)>,
    mounted: bool,
    frame: Option<FramePath<'_>>,
) -> Result<Output> {
    let view = frame.map_or(SceneView::Guest, |f| SceneView::Record(f.view));
    let count = m.i32(COUNT)?;
    let count = u32::try_from(count).map_err(|_| Refusal::Layout)?;
    let mut out = Output::default();
    if count >= RECORD_LIMIT || section == NONE {
        out.eax = Some(NONE);
        return Ok(out);
    }

    let model = args(4)?;
    if model == NONE || args(0)? & (1 << 12) != 0 {
        return Err(Refusal::Unsupported(UnsupportedRefusal::RecordModel {
            model,
            flags: args(0)?,
        }));
    }
    let model_data = tag(m, ptr(m, TAGS)?, model)?;
    let section_index = section & 0x1ff;
    if section_index >= m.u32(at(model_data, 0x24)?)? {
        return Err(Refusal::Layout);
    }
    let section = at(ptr(m, at(model_data, 0x28)?)?, section_index * 0x5c)?;
    // The failed-geometry exit leaves a partly initialized scratch row.
    // Keep the guest writer for this path.
    if !mounted {
        let _geometry = ptr(m, at(section, 0x34)?)?;
    }
    let lighting = args(0x10)?;
    let placement = selector & 0x7ff;
    let light_class = light_class(m, &mut out, model, placement, lighting, mounted, frame.map(|f| f.records))?;
    // The writer tests the kind against 0 only (`0x0002cf64`): the main
    // count advances for the main view, and a light's or a menu model
    // view's records are the cursor's alone. The frame path writes the
    // main view's records.
    let (vis, kind) = match frame {
        Some(_) => (objects::MAIN_VIS, 0),
        None => {
            let vis = ptr(m, CURRENT_VIS)?;
            (vis, m.u32(at(vis, VIEW_KIND)?)?)
        }
    };

    let address = at(RENDER_RECORDS, count * RENDER_RECORD_SIZE)?;
    let mut row = [0u8; 0x20];
    if frame.is_none() {
        m.read(address, &mut row)?;
    }
    let mut flags = (args(0)? & 0x1f_ffff) | ((lod & 0xff) << 21) | (light_class << 29);
    let group = args(0x28)? & 0x1f;
    let packed = (args(0xc)? & 0xf)
        | (group << 4)
        | (section_index << 9)
        | (placement << 18)
        | (u32::from(m.u16(at(section, 0x18)?)?) << 29);
    let attachment = args(0x20)?;
    if group != 0x1f {
        group_data(m, &mut out, &args, group, attachment, sphere, view)?;
    }
    let attachment_index = if attachment != NONE {
        let end = m.u32(ATTACHMENT_COUNT)?;
        if end > 0xc0 {
            return Err(Refusal::Layout);
        }
        if end < 0xc0 {
            out.word(at(ATTACHMENT_DATA, end * 4)?, attachment);
            out.word(ATTACHMENT_COUNT, end + 1);
            end as u8
        } else {
            u8::MAX
        }
    } else {
        u8::MAX
    };
    out.byte(at(ATTACHMENTS, count)?, attachment_index);
    let unit = view.constant(|c| c.pixel_quantize, || m.f32(PIXEL_QUANTIZE))?;
    let size = object_lod::record_pixels(f32::from_bits(args(0x24)?), scale, unit) * unit;
    out.byte(at(PIXEL_SIZES, count)?, quantize(size, f32::floor)?);
    if lighting != 0 && attachment != NONE {
        let mirror = args(0x38)? as u8 != 0;
        let at_byte = if mirror { 0x76 } else { 0x77 };
        let value = f32::from_bits(args(if mirror { 0x3c } else { 0x40 })?)
            * view.constant(|c| c.shade_quantize, || m.f32(SHADE_QUANTIZE))?;
        out.byte(at(lighting, at_byte)?, quantize(value, f32::trunc)?);
    }

    // The subpart mask comes from the view's pool (`0x001332b0`). The
    // frame path's records never take one: its walk's modes are
    // `1 | 0x208`, a child's clears `0x40`, and no section or draw flag
    // sets it (`setup::model_records`). One that did would read the main
    // view's pool, so it is a named refusal, never a guest read.
    if flags & 0x40 != 0 && frame.is_some() {
        return Err(Refusal::Unsupported(UnsupportedRefusal::SubpartMask { flags }));
    }
    let eax_high = if flags & 0x40 != 0 {
        let words = u32::from(m.u16(at(section, 0x28)?)?).div_ceil(32);
        let mut mask = 0;
        if words != 0 {
            let used_addr = at(vis, 0xa5c)?;
            let used = u32::from(m.u16(used_addr)?);
            if used > 512 {
                return Err(Refusal::Layout);
            }
            mask = at(vis, 0x25c)?;
            if used + words < 512 {
                mask = at(mask, used * 4)?;
                out.half(used_addr, (used + words) as u16);
            }
        }
        put(&mut row, 0x14, mask);
        if mask == 0 {
            flags = (flags & !0x40) | 1;
        }
        mask
    } else {
        flags
    };
    put(&mut row, 0, flags);
    put(&mut row, 4, model);
    put(&mut row, 8, args(8)?);
    put(&mut row, 0xc, packed);
    put(&mut row, 0x10, lighting);
    row[0x18..0x1a].copy_from_slice(&(args(0x14)? as u16).to_le_bytes());
    row[0x1a] = args(0x18)? as u8;
    row[0x1b] = (row[0x1b] & 0xf0) | (args(0x48)? as u8 & 0xf);
    put(&mut row, 0x1c, args(0x1c)?);
    out.array(address, row.to_vec());
    out.word(COUNT, count + 1);
    if kind == 0 {
        out.word(MAIN_COUNT, m.u32(MAIN_COUNT)?.wrapping_add(1));
    }
    out.eax = Some((eax_high & 0xffff_0000) | count);
    Ok(out)
}

fn put(row: &mut [u8], off: usize, value: u32) {
    row[off..off + 4].copy_from_slice(&value.to_le_bytes());
}

fn quantize(value: f32, integer: impl FnOnce(f32) -> f32) -> Result<u8> {
    if !value.is_finite() || value >= i32::MAX as f32 || value < i32::MIN as f32 {
        return Err(Refusal::Unsupported(UnsupportedRefusal::Quantize {
            bits: value.to_bits(),
        }));
    }
    Ok(integer(value).clamp(0.0, 255.0) as u8)
}

/// The lightmap group's placement rows and the resource blocks they name
/// (`0x0002d000`'s `edx != -1` arm).
pub(super) const GROUP_BLOCKS: u32 = 0x44;
pub(super) const GROUP_PLACEMENTS: u32 = 0x5c;
pub(super) const GROUP_BLOCK_MAP: u32 = 0x64;
/// The size of a placement row and of a block.
pub(super) const PLACEMENT_ROW: u32 = 12;
pub(super) const BLOCK_SIZE: u32 = 0x38;

/// The record's lighting class (`0x0002d000`): 1 for a model lit by its
/// own lightmap placement, 2 for the structure's lightmap instance or an
/// object with the default lighting, 3 for everything else. The placed
/// arm is the lightmap group's row for the placement: it lights the model
/// when the row names this model's tag identity (`+8` of the tag data)
/// and the block it maps to is resident (`0x0012de70(block + 0xc, 3)`,
/// whose stamp joins `out`); any other row is lit like an unplaced one.
///
/// With `mounted` geometry nothing services the guest's resource queue
/// (one_frame submits no request), so a block whose lookup needs a new
/// queue entry, a priority raise or a stall is not resident: the
/// nonblocking lookup returns 0 and the record is class 3 (`0x0002d000`),
/// as for a block that is simply not loaded.
///
/// `published`: the frame path reads the placement and the lighting
/// owner's default-light flag from the same publication.
fn light_class(
    m: &dyn GuestMemory,
    out: &mut Output,
    model: u32,
    placement: u32,
    lighting: u32,
    mounted: bool,
    published: Option<&frame_scene::ObjectRecords>,
) -> Result<u32> {
    let identity = || -> Result<u32> { Ok(m.u32(at(tag(m, ptr(m, TAGS)?, model)?, 8)?)?) };
    let placed = match published {
        Some(records) => published_class(&records.lightmap, identity, placement)?,
        // The placed arm where the guest keeps the group.
        None => match setup::active_group(m)? {
            None => None,
            Some(_) if placement == 0x7ff => Some(2),
            Some(group) => {
                let row = at(ptr(m, at(group, GROUP_PLACEMENTS)?)?, placement * PLACEMENT_ROW)?;
                if identity()? != m.u32(at(row, 8)?)? {
                    Some(3)
                } else {
                    let map = at(ptr(m, at(group, GROUP_BLOCK_MAP)?)?, placement * PLACEMENT_ROW)?;
                    let block = u32::from(m.u16(at(map, 2)?)?);
                    let block = at(ptr(m, at(group, GROUP_BLOCKS)?)?, block * BLOCK_SIZE + 0xc)?;
                    match setup::touch_resource(m, block) {
                        Ok((resident, writes)) => {
                            out.writes.extend(writes.writes);
                            Some(if resident { 1 } else { 3 })
                        }
                        Err(Refusal::Residency) if mounted => Some(3),
                        Err(e) => return Err(e),
                    }
                }
            }
        },
    };
    if let Some(class) = placed {
        return Ok(class);
    }
    // A level can provide the body's light without a native lightmap
    // group. The frame path must select the same record-reading program
    // as an unplaced model under an active group. Class 3 can bind the
    // same vertex shader but no object lighting inputs at all.
    let owner = if lighting == 0 { NONE } else { m.u32(lighting)? };
    let level_lit = published.is_some() && owner != NONE && engine::render::level_light::claimed().is_some();
    unplaced_class(owner, level_lit, |owner| {
        if let Some(records) = published {
            // `setup::view::object_record` tests body +7 bit 0 first.
            let record = records.get(owner)
                .ok_or(Refusal::Lighting(LightingRefusal::Unpublished { object: owner }))?;
            return Ok(record.class == frame_scene::LightClass::Scene);
        }
        let body = Pool::read(m, ptr(m, OBJECTS)?, 12)?.body(m, owner)?;
        Ok(m.u8(at(body, 7)?)? & 1 != 0)
    })
}

/// Only an owned record without a level probe needs the body's default-light flag.
fn unplaced_class(owner: u32, level_lit: bool, default_light: impl FnOnce(u32) -> Result<bool>) -> Result<u32> {
    if owner == NONE {
        return Ok(3);
    }
    Ok(if level_lit || default_light(owner)? { 2 } else { 3 })
}

/// The placed arm from the published group (`identity`: the model's tag
/// identity, `+8` of its tag data): `None` when the group does not light
/// this structure, so the record takes the unplaced arm. A placement the
/// sim did not publish is a named refusal; a row or block that did not
/// read is a memory refusal, as the guest's read faults.
fn published_class(
    lightmap: &frame_scene::StructureLightmap,
    identity: impl FnOnce() -> Result<u32>,
    placement: u32,
) -> Result<Option<u32>> {
    if !lightmap.active {
        return Ok(None);
    }
    if placement == 0x7ff {
        return Ok(Some(2));
    }
    let row = u16::try_from(placement)
        .ok()
        .and_then(|index| lightmap.get(index))
        .ok_or(Refusal::Lighting(LightingRefusal::Placement { placement }))?;
    if identity()? != row.identity.ok_or(Refusal::Memory)? {
        return Ok(Some(3));
    }
    Ok(Some(if row.resident.ok_or(Refusal::Memory)? { 1 } else { 3 }))
}

fn group_data(
    m: &dyn GuestMemory,
    out: &mut Output,
    args: &impl Fn(u32) -> Result<u32>,
    group: u32,
    attachment: u32,
    sphere: Option<([f32; 3], f32)>,
    view: SceneView<'_>,
) -> Result<()> {
    let address = at(GROUP_DATA, group * 0x24)?;
    out.word(GROUP_COUNT, m.u32(GROUP_COUNT)?.max(group + 1));
    let value = args(0x2c)?;
    out.word(at(address, 0x20)?, value);
    if attachment == NONE {
        return Ok(());
    }
    let (centre, radius) = match sphere {
        Some(sphere) => sphere,
        None => (m.vec3(args(0x4c)?)?, f32::from_bits(args(0x50)?)),
    };
    let min = view.constant(|c| c.rect_min, || m.f32(RECT_MIN))?;
    let max = view.default_distance(m)?;
    let camera = view.rect();
    let full = || -> Result<u8> { Ok(camera.map_or_else(|| m.u8(FULL_RECT), |c| Ok(c.full_rect))?) };
    let empty = || -> Result<u8> { Ok(camera.map_or_else(|| m.u8(EMPTY_RECT), |c| Ok(c.empty_rect))?) };
    let limits = if args(0x30)? as u8 != 0 || full()? != 0 {
        [min, max, min, max]
    } else if args(0x34)? as u8 != 0 || empty()? != 0 {
        [max, min, max, min]
    } else {
        let camera = match camera {
            Some(camera) => *camera,
            None => setup::rect_camera(m)?,
        };
        let one = view.one(m)?;
        let projection = view.rect_projection(m)?;
        projected_rect(&camera, centre, radius, min, max, one, projection, || {
            view.constant(|c| c.rect_tiny, || m.f32(RECT_TINY))
        })?
    };
    for (axis, coordinate) in centre.into_iter().enumerate() {
        out.word(at(address, 4 + axis as u32 * 4)?, coordinate.to_bits());
    }
    out.word(address, args(0x44)?);
    for (i, limit) in limits.into_iter().enumerate() {
        out.word(at(address, 0x10 + i as u32 * 4)?, limit.to_bits());
    }
    Ok(())
}

// The guest's sphere rectangle uses tangent points in the X/depth and
// Y/depth planes. Its pixel bounds are not clipped to the viewport.
fn projected_rect(
    view: &frame_scene::RectCamera,
    centre: [f32; 3],
    radius: f32,
    min: f32,
    max: f32,
    one: f32,
    [half, depth_scale, near]: [f32; 3],
    tiny: impl FnOnce() -> Result<f32>,
) -> Result<[f32; 4]> {
    let camera = view.position;
    let scale = view.scale;
    let [x, y, z] = std::array::from_fn(|i| {
        let d = centre[i] - camera[i];
        if scale == one { d } else { scale * d }
    });
    let project = |row: usize| -> f32 {
        let ax = view.rows[row];
        let ay = view.rows[3 + row];
        let az = view.rows[6 + row];
        (az * z + ay * y) + ax * x
    };
    let depth = project(2) * depth_scale;
    if radius < 0.0 || ![radius, depth, near].into_iter().all(f32::is_finite) {
        return Err(Refusal::Unsupported(UnsupportedRefusal::Rect {
            values: [radius.to_bits(), depth.to_bits(), near.to_bits()],
        }));
    }
    if depth + radius <= near {
        return Ok([max, min, max, min]);
    }
    let tiny = tiny()?;
    let bound =
        |row: usize, projection_scale: f32, projection_bias: f32, edges: [i16; 2]| -> Result<[f32; 2]> {
            let coordinate = project(row);
            let length_squared = coordinate * coordinate + depth * depth;
            let discriminant = length_squared - radius * radius;
            if discriminant <= tiny {
                return Ok([min, max]);
            }
            let lo = f32::from(edges[0]) * half;
            let hi = f32::from(edges[1]) * half;
            let tangent = discriminant.sqrt();
            let factor = radius / length_squared;
            let depth_radius = depth * radius;
            let side_radius = coordinate * radius;
            let side_tangent = coordinate * tangent;
            let depth_tangent = depth * tangent;
            let project = |along: f32, forward: f32, default| {
                if forward <= near {
                    default
                } else {
                    let value = (along / forward) * projection_scale + projection_bias;
                    (one - value) * lo + (value + one) * hi
                }
            };
            Ok([
                project(
                    coordinate - (side_radius + depth_tangent) * factor,
                    depth - (depth_radius + side_tangent) * factor,
                    min,
                ),
                project(
                    coordinate - (side_radius - depth_tangent) * factor,
                    depth - (depth_radius - side_tangent) * factor,
                    max,
                ),
            ])
        };
    // The viewport's left and right (camera `+0x32`, `+0x36`), top and
    // bottom (`+0x30`, `+0x34`).
    let [left, right] = bound(0, view.x_scale, view.x_bias, [view.viewport[1], view.viewport[3]])?;
    let [top, bottom] = bound(1, view.y_scale, view.y_bias, [view.viewport[0], view.viewport[2]])?;
    let limits = [left, right, top, bottom];
    if limits.into_iter().all(f32::is_finite) {
        Ok(limits)
    } else {
        Err(Refusal::Unsupported(UnsupportedRefusal::RectLimits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_record_quantization_uses_guest_bounds() {
        assert_eq!(quantize(34.8, f32::floor), Ok(34));
        assert_eq!(quantize(-1.0, f32::trunc), Ok(0));
        assert_eq!(quantize(256.0, f32::floor), Ok(255));
        assert_eq!(
            quantize(f32::NAN, f32::floor),
            Err(Refusal::Unsupported(UnsupportedRefusal::Quantize {
                bits: f32::NAN.to_bits()
            }))
        );
    }
    use super::super::objects::ACTIVE_BSP;
    use guest_layout::testing::FakeGuest;
    const LIGHTMAP: u32 = 0x004e_0344;

    /// A lightmap group at `GROUP` that matches the active structure, one
    /// placed model (`PLACEMENT`, tag `MODEL`) and a resident block.
    fn placed() -> FakeGuest {
        const TABLE: u32 = 0x10000;
        const DATA: u32 = 0x10800;
        const LIGHTMAP_AT: u32 = 0x11000;
        const GROUP: u32 = 0x11100;
        const BSP: u32 = 0x11200;
        const ROWS: u32 = 0x11300;
        const MAP: u32 = 0x11400;
        const BLOCKS: u32 = 0x11500;
        const CACHE: u32 = 0x12000;
        const POOL: u32 = 0x12100;
        const SLOTS: u32 = 0x12200;
        let block = BLOCKS + 2 * BLOCK_SIZE;
        let resource = block + 0xc;
        let mut mem = FakeGuest::new();
        mem.put_u32(TAGS, TABLE)
            .put_u32(TABLE + 0x30 * 16 + 4, 0x0030_0000 | 0x30)
            .put_u32(TABLE + 0x30 * 16 + 8, DATA)
            .put_u32(DATA + 8, 0xabcd)
            .put_u32(LIGHTMAP, LIGHTMAP_AT)
            .put_u32(LIGHTMAP_AT + 0x80, 1)
            .put_u32(LIGHTMAP_AT + 0x84, GROUP)
            .put_u32(ACTIVE_BSP, BSP)
            .put_u32(BSP + 8, 7)
            .put_u32(GROUP + 4, 7)
            .put_u32(GROUP + 0x1c, 0)
            .put_u32(GROUP + GROUP_PLACEMENTS, ROWS)
            .put_u32(ROWS + 3 * PLACEMENT_ROW + 8, 0xabcd)
            .put_u32(GROUP + GROUP_BLOCK_MAP, MAP)
            .put_u16(MAP + 3 * PLACEMENT_ROW + 2, 2)
            .put_u32(GROUP + GROUP_BLOCKS, BLOCKS)
            .put_u8(resource + 0x1e, 1)
            .put_u16(resource + 0x20, 1)
            .put_u32(0x004e_649c, CACHE)
            .put_u32(CACHE + 0x64, POOL)
            .put_u32(CACHE + 0x38, 324)
            .put_u32(POOL + 0x24, 0x18)
            .put_u32(POOL + 0x38, 2)
            .put_u32(POOL + 0x44, SLOTS);
        mem
    }

    const PLACED_MODEL: u32 = 0x0030_0030;

    #[test]
    fn a_level_probe_selects_the_lit_model_program_without_a_native_group() {
        let owner = 0xe305_0000;
        let no_read = |_| -> Result<bool> { panic!("unexpected body lookup") };
        assert_eq!(unplaced_class(owner, true, no_read), Ok(2));
        assert_eq!(unplaced_class(NONE, true, no_read), Ok(3));
        assert_eq!(unplaced_class(NONE, false, no_read), Ok(3));
        assert_eq!(unplaced_class(owner, false, |_| Ok(false)), Ok(3));
        assert_eq!(unplaced_class(owner, false, |id| Ok(id == owner)), Ok(2));
        assert_eq!(unplaced_class(owner, false, |_| Err(Refusal::Layout)), Err(Refusal::Layout));
    }

    #[test]
    fn a_model_in_its_placements_resident_block_is_lightmapped() {
        let mem = placed();
        let mut out = Output::default();
        assert_eq!(light_class(&mem, &mut out, PLACED_MODEL, 3, 0, false, None), Ok(1));
        assert!(!out.writes.is_empty(), "the block's cache stamp is written");
    }

    #[test]
    fn a_placement_without_the_model_or_a_resident_block_is_lit_dynamically() {
        let mut out = Output::default();
        let mut other = placed();
        other.put_u32(0x11300 + 3 * PLACEMENT_ROW + 8, 0x1234);
        assert_eq!(light_class(&other, &mut out, PLACED_MODEL, 3, 0, false, None), Ok(3));
        let mut unloaded = placed();
        let resource = 0x11500 + 2 * BLOCK_SIZE + 0xc;
        unloaded.put_u8(resource + 0x1e, 0);
        assert_eq!(light_class(&unloaded, &mut out, PLACED_MODEL, 3, 0, false, None), Ok(3));
        assert!(out.writes.is_empty());
    }

    #[test]
    fn a_block_needing_a_queue_entry_is_class_three_with_mounted_geometry_only() {
        // Not loaded and no queue entry: the guest's lookup submits storage
        // I/O, which a frame with mounted geometry never services.
        let mut queued = placed();
        let resource = 0x11500 + 2 * BLOCK_SIZE + 0xc;
        queued.put_u8(resource + 0x1e, 0).put_u32(resource + 8, 12).put_u32(resource + 0x20, NONE);
        let mut out = Output::default();
        assert_eq!(light_class(&queued, &mut out, PLACED_MODEL, 3, 0, true, None), Ok(3));
        assert!(out.writes.is_empty());
        assert_eq!(
            light_class(&queued, &mut out, PLACED_MODEL, 3, 0, false, None),
            Err(Refusal::Residency)
        );
    }

    #[test]
    fn the_structures_own_instance_is_class_two() {
        let mut out = Output::default();
        assert_eq!(
            light_class(&placed(), &mut out, PLACED_MODEL, 0x7ff, 0, false, None),
            Ok(2)
        );
    }


    /// The published group holds whether it lights the active structure
    /// and each named placement's row: its identity and its block's
    /// residency. The structure's own instance (`0x7ff`) has no row.
    #[test]
    fn the_published_lightmap_holds_the_group_and_each_placements_row() {
        let group = setup::published_lightmap(&placed(), &[3, 0x7ff]).unwrap();
        assert!(group.active);
        assert_eq!(group.len(), 1);
        assert_eq!(
            group.get(3),
            Some(&frame_scene::Placement { index: 3, identity: Some(0xabcd), resident: Some(true) })
        );
        let mut unloaded = placed();
        unloaded.put_u8(0x11500 + 2 * BLOCK_SIZE + 0xc + 0x1e, 0);
        assert_eq!(setup::published_lightmap(&unloaded, &[3]).unwrap().get(3).and_then(|p| p.resident), Some(false));
    }

    /// A block whose lookup needs the guest's queue is not resident, as
    /// the mounted frame path's lookup answers it.
    #[test]
    fn a_published_block_needing_a_queue_entry_is_not_resident() {
        let mut queued = placed();
        let resource = 0x11500 + 2 * BLOCK_SIZE + 0xc;
        queued.put_u8(resource + 0x1e, 0).put_u32(resource + 8, 12).put_u32(resource + 0x20, NONE);
        assert_eq!(setup::published_lightmap(&queued, &[3]).unwrap().get(3).and_then(|p| p.resident), Some(false));
    }

    #[test]
    fn a_group_of_another_structure_publishes_no_rows() {
        let mut other = placed();
        other.put_u32(0x11100 + 4, 8);
        let group = setup::published_lightmap(&other, &[3]).unwrap();
        assert!(!group.active);
        assert!(group.is_empty());
    }

    fn published_group(group: frame_scene::StructureLightmap) -> frame_scene::ObjectRecords {
        let mut view = frame_scene::ViewRecord::default();
        view.constants.pixel_quantize = Some(1.0);
        frame_scene::ObjectRecords::new(view, Vec::new()).with_lightmap(group)
    }

    /// The frame path's light class reads the group and the row from the
    /// published lightmap: the same classes as the guest's group, with
    /// no lightmap, structure or resource cache in the arena.
    #[test]
    fn the_frame_paths_light_class_reads_the_published_rows_not_the_arena() {
        let published = published_group(setup::published_lightmap(&placed(), &[3]).unwrap());
        // The placed model's tag, with no lightmap, structure or resource
        // cache where the guest keeps them.
        let mut mem = placed();
        mem.put_u32(0x004e_0344, 0).put_u32(ACTIVE_BSP, 0).put_u32(0x004e_649c, 0);
        let mut out = Output::default();
        assert_eq!(light_class(&mem, &mut out, PLACED_MODEL, 3, 0, true, Some(&published)), Ok(1));
        assert_eq!(light_class(&mem, &mut out, PLACED_MODEL, 0x7ff, 0, true, Some(&published)), Ok(2));
        assert!(out.writes.is_empty(), "the frame path stamps no guest cache");
        let other = published_group(frame_scene::StructureLightmap::new(
            true,
            vec![frame_scene::Placement { index: 3, identity: Some(0x1234), resident: Some(true) }],
        ));
        assert_eq!(light_class(&mem, &mut out, PLACED_MODEL, 3, 0, true, Some(&other)), Ok(3));
        let unloaded = published_group(frame_scene::StructureLightmap::new(
            true,
            vec![frame_scene::Placement { index: 3, identity: Some(0xabcd), resident: Some(false) }],
        ));
        assert_eq!(light_class(&mem, &mut out, PLACED_MODEL, 3, 0, true, Some(&unloaded)), Ok(3));
        // An inactive group: the unplaced arm, without lighting class 3.
        let inactive = published_group(frame_scene::StructureLightmap::default());
        assert_eq!(light_class(&mem, &mut out, PLACED_MODEL, 3, 0, true, Some(&inactive)), Ok(3));
    }

    #[test]
    fn a_placement_the_sim_did_not_publish_is_a_named_refusal() {
        let published = published_group(setup::published_lightmap(&placed(), &[3]).unwrap());
        let mut out = Output::default();
        assert_eq!(
            light_class(&placed(), &mut out, PLACED_MODEL, 5, 0, true, Some(&published)),
            Err(Refusal::Lighting(LightingRefusal::Placement { placement: 5 }))
        );
    }

    const WRITER_MODEL: u32 = 0x0031_0031;

    #[test]
    fn unplaced_lighting_uses_the_published_owner_without_an_object_pool() {
        const OWNER: u32 = 0x1234_0002;
        const LIGHT: u32 = 0x12000;
        let mut mem = FakeGuest::new();
        mem.put_u32(LIGHT, OWNER);
        let classify = |handle, class| {
            let records = frame_scene::ObjectRecords::new(Default::default(), vec![frame_scene::ObjectRecord {
                handle, class, parent: NONE, cache: None, extra_resident: None,
                light: None, pass: None, functions: Default::default(),
            }]);
            light_class(&mem, &mut Output::default(), WRITER_MODEL, 0x7ff, LIGHT, true, Some(&records))
        };
        assert_eq!(classify(OWNER, frame_scene::LightClass::Scene), Ok(2));
        assert_eq!(classify(OWNER, frame_scene::LightClass::Own), Ok(3));
        assert_eq!(classify(OWNER, frame_scene::LightClass::Structure(1)), Ok(3));
        assert_eq!(
            classify(OWNER + 0x10000, frame_scene::LightClass::Scene),
            Err(Refusal::Lighting(LightingRefusal::Unpublished { object: OWNER }))
        );
    }

    /// A model of one section and the writer's counts at 0. No current
    /// view or pixel scale is mapped. The guest left a row at index 0
    /// with `+0x14` and the high nibble of `+0x1b` set.
    fn writer() -> FakeGuest {
        const TABLE: u32 = 0x10000;
        const DATA: u32 = 0x10800;
        const SECTIONS: u32 = 0x10900;
        let mut mem = FakeGuest::new();
        mem.put_u32(TAGS, TABLE)
            .put_u32(TABLE + 0x31 * 16 + 4, WRITER_MODEL)
            .put_u32(TABLE + 0x31 * 16 + 8, DATA)
            .put_u32(DATA + 0x24, 1)
            .put_u32(DATA + 0x28, SECTIONS)
            .put_u16(SECTIONS + 0x18, 0)
            .put_u32(COUNT, 0)
            .put_u32(MAIN_COUNT, 0)
            .put_u32(ATTACHMENT_COUNT, 0)
            .put_u32(RENDER_RECORDS + 0x14, 0xdead_beef)
            .put_u8(RENDER_RECORDS + 0x1b, 0xa0);
        mem
    }

    fn record(flags: u32) -> ObjectRecord {
        ObjectRecord {
            section: 0, selector: 0x7ff, node_count: 1, flags, model: WRITER_MODEL, palette: 0, region: 0,
            lighting: 0, clip_mask: u16::MAX, opacity: 0xff, attachment: NONE, pixels: 4.0, group: 31,
            group_cookie: NONE, clip_flags: 0, full_rect: false, empty_rect: false, mirror_mode: false,
            mirror_alpha: 0.0, effect_alpha: 0.0, group_depth: 0.0, sphere: ([0.0; 3], 1.0),
        }
    }

    #[test]
    fn attachment_bounds_and_alpha_use_only_the_requested_view_constants() {
        const LIGHT: u32 = 0x12000;
        let mut m = writer();
        m.put_u32(GROUP_COUNT, 0).put_u32(LIGHT, NONE);
        let records = published_group(Default::default());
        let mut view = records.view;
        view.constants.rect_min = Some(-100.0);
        view.constants.default_distance = Some(100.0);
        view.constants.shade_quantize = Some(255.0);
        let mut row = record(0x209);
        row.attachment = 1;
        row.group = 0;
        row.lighting = LIGHT;
        row.effect_alpha = 0.5;
        let plan = |view: &frame_scene::ViewRecord| {
            row.plan(&m, 1.0, true, Some(FramePath { view, records: &records }))
        };
        let left = |out: &Output| {
            let word = out.writes.iter().find(|w| w.addr == GROUP_DATA + 0x10).unwrap();
            f32::from_le_bytes(word.bytes.slice().try_into().unwrap())
        };
        view.rect.full_rect = 1;
        let out = plan(&view).unwrap();
        assert_eq!(left(&out), -100.0);
        assert_eq!(out.writes.iter().find(|w| w.addr == LIGHT + 0x77).unwrap().bytes.slice(), [127]);
        view.rect.full_rect = 0;
        assert!(matches!(plan(&view), Err(Refusal::Memory)));
        view.constants.one = Some(1.0);
        view.constants.rect_projection = Some([0.5, -1.0, 2.0]);
        assert_eq!(left(&plan(&view).unwrap()), 100.0, "behind the near plane");
        view.constants.rect_projection = Some([0.5, -1.0, 0.1]);
        assert!(matches!(plan(&view), Err(Refusal::Memory)), "a tangent needs the threshold");
        view.constants.rect_tiny = Some(0.0001);
        assert_eq!(left(&plan(&view).unwrap()), -100.0);
        view.constants.shade_quantize = None;
        assert!(matches!(plan(&view), Err(Refusal::Memory)));
    }

    /// The frame path writes its row from zero, as retail's rows hold
    /// (`0x004ba138` lies past `.data`'s raw end; the writer keeps `+0x1b`'s
    /// high nibble and leaves `+0x14` without flag `0x40`, and nothing else
    /// writes them): the guest's row and the current view's kind are not
    /// read. The view is the main view, so the main count advances.
    #[test]
    fn the_frame_paths_record_starts_from_a_zeroed_row_of_the_main_view() {
        let records = published_group(Default::default());
        let frame = FramePath { view: &records.view, records: &records };
        let out = record(0x209).plan(&writer(), 1.0, true, Some(frame)).unwrap_or_else(|_| panic!("the record plans"));
        let row = out
            .writes
            .iter()
            .find(|w| w.addr == RENDER_RECORDS)
            .map(|w| w.bytes.slice().to_vec())
            .expect("the row is written");
        assert_eq!(row[0x14..0x18], [0; 4], "+0x14 is not the guest's");
        assert_eq!(row[0x1b] & 0xf0, 0, "+0x1b's high nibble is not the guest's");
        let main = out.writes.iter().find(|w| w.addr == MAIN_COUNT).map(|w| w.bytes.slice().to_vec());
        assert_eq!(main, Some(1u32.to_le_bytes().to_vec()));
        // The guest's arm reads the guest's state (the lightmap group, the
        // current view's kind), which this memory does not hold.
        assert!(record(0x209).plan(&writer(), 1.0, true, None).is_err());
    }

    /// A frame path record that asks for a subpart mask (flag `0x40`) is a
    /// named refusal, never a read of the view's mask pool.
    #[test]
    fn a_frame_path_record_asking_for_a_subpart_mask_is_a_named_refusal() {
        let records = published_group(Default::default());
        let frame = FramePath { view: &records.view, records: &records };
        let planned = record(0x249).plan(&writer(), 1.0, true, Some(frame));
        assert!(matches!(planned, Err(Refusal::Unsupported(UnsupportedRefusal::SubpartMask { flags })) if flags & 0x40 != 0));
    }
}
