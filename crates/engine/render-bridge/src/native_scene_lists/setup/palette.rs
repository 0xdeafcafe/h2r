//! The render palette at 0x00487b1c, filled in the guest's register-row
//! order. A pose update or a cache relocation needs the original setup.

use native_render::model::{NODE_MATRIX_SIZE, NodeMatrix};
use native_render::object_nodes::{BLOCK_MATRICES, MATRIX_STRIDE, NODE_BLOCKS};

use super::adjust;
use super::overlay;
use super::residency;
use super::staged::Staged;
use super::*;

pub(in crate::native_scene_lists) const PALETTE_CURSOR: u32 = NODE_BLOCKS - 4;
pub(in crate::native_scene_lists) const PALETTE_LIMIT: u32 = 0x27000;
/// The most nodes a model draws with: a section's node map has a byte for
/// each. Retail's own models stop at 127; a Halo 3 face takes more.
pub(in crate::native_scene_lists) const NODES_MAX: u32 = 255;
type Matrix = [f32; 12];

fn refuse<T>(why: PaletteRefusal) -> Result<T> {
    Err(Refusal::Palette(why))
}

pub(super) fn size(m: &dyn GuestMemory, model: u32, lod: u8, sections: &[u8]) -> Result<u32> {
    let base = if single(m, model)? {
        1
    } else {
        let nodes = m.u32(at(model, 0x48)?)?;
        let weights = blend_group(m, model, lod)?.0;
        if nodes > NODES_MAX || weights > 255 {
            return refuse(PaletteRefusal::Size {
                nodes,
                weights,
                lod,
            });
        }
        nodes + weights
    };
    let total = sections
        .iter()
        .try_fold(base, |count, &index| -> Result<u32> {
            if index == u8::MAX {
                return Ok(count);
            }
            let section = section_addr(m, model, u32::from(index))?;
            Ok(count + u32::from(m.u8(at(section, 0x25)?)?))
        })?;
    if total == 0 || total > u32::from(u16::MAX) {
        return refuse(PaletteRefusal::Total { total });
    }
    Ok(total)
}

pub(super) fn reserve(m: &mut Staged<'_>, count: u32) -> Result<Option<u32>> {
    let start = m.u32(PALETTE_CURSOR)?;
    let bytes = count * MATRIX_STRIDE + BLOCK_MATRICES;
    let end = at(start, bytes.next_multiple_of(4))?;
    if end > PALETTE_LIMIT {
        return Ok(None);
    }
    m.set_u32(PALETTE_CURSOR, end)?;
    Ok(Some(start))
}

pub(super) fn section_addr(m: &dyn GuestMemory, model: u32, index: u32) -> Result<u32> {
    let count = m.u32(at(model, 0x24)?)?;
    if index >= count {
        return Err(Refusal::ObjectModel(ObjectModelRefusal::SectionIndex {
            index,
            count,
        }));
    }
    at(ptr(m, at(model, 0x28)?)?, index * 0x5c)
}

fn single(m: &dyn GuestMemory, model: u32) -> Result<bool> {
    Ok(m.u8(at(model, 4)?)? & 4 != 0)
}

pub(in crate::native_scene_lists) fn blend_group(
    m: &dyn GuestMemory,
    model: u32,
    lod: u8,
) -> Result<(u32, u32)> {
    if lod > 5 {
        return Err(Refusal::ObjectModel(ObjectModelRefusal::BlendLod { lod }));
    }
    let index = m.u8(at(model, 0x3c + u32::from(lod))?)?;
    let count = m.u32(at(model, 0x34)?)?;
    if index > i8::MAX as u8 || u32::from(index) >= count {
        return Err(Refusal::ObjectModel(ObjectModelRefusal::BlendGroup {
            index,
            count,
        }));
    }
    let group = at(ptr(m, at(model, 0x38)?)?, u32::from(index) * 12)?;
    Ok((m.u32(at(group, 4)?)?, m.u32(at(group, 8)?)?))
}

/// Node `node`'s pose matrix, or (`rest`) its inverse rest matrix.
pub(super) fn matrix(m: &dyn GuestMemory, address: u32, node: u32, rest: bool) -> Result<NodeMatrix> {
    let mut bytes = [0u8; NODE_MATRIX_SIZE];
    m.read(address, &mut bytes)?;
    decode_matrix(&bytes, node, rest)
}

fn decode_matrix(bytes: &[u8; NODE_MATRIX_SIZE], node: u32, rest: bool) -> Result<NodeMatrix> {
    let values =
        std::array::from_fn(|i| f32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap()));
    let matrix = NodeMatrix::from_words(&values);
    if !matrix.is_finite() {
        return refuse(PaletteRefusal::Matrix { node, rest });
    }
    Ok(matrix)
}

/// Node `pose` (the private pose's matrix) times its inverse rest frame
/// `rest`: the palette row a vertex skinned on that node is drawn with
/// (rows of `[forward, left, up, position]`, one an axis).
pub(super) fn compose(pose: NodeMatrix, rest: NodeMatrix) -> [f32; 12] {
    let scale = pose.scale * rest.scale;
    let rotate = |[x, y, z]: [f32; 3], axis| {
        x * pose.forward[axis] + (y * pose.left[axis] + z * pose.up[axis])
    };
    std::array::from_fn(|i| {
        let axis = i / 4;
        match i % 4 {
            0 => rotate(rest.forward, axis) * scale,
            1 => rotate(rest.left, axis) * scale,
            2 => rotate(rest.up, axis) * scale,
            _ => {
                let [x, y, z] = rest.position;
                let local = (x * pose.forward[axis] + y * pose.left[axis]) + z * pose.up[axis];
                local * pose.scale + pose.position[axis]
            }
        }
    })
}

fn blend(m: &Staged<'_>, view: SceneView<'_>, matrix_rows: &[Matrix], blend: u32, entry: u32) -> Result<Matrix> {
    let mut result = [0.0; 12];
    let mut sum = 0.0;
    for i in 0..4 {
        let index = m.u8(at(entry, i)?)?;
        if index == u8::MAX {
            break;
        }
        let row =
            matrix_rows
                .get(index as usize)
                .ok_or(Refusal::Palette(PaletteRefusal::BlendRow {
                    blend,
                    slot: i,
                    index,
                    rows: matrix_rows.len() as u32,
                }))?;
        let scale = if i == 3 {
            view.one(m)? - sum
        } else {
            m.f32(at(entry, 4 + i * 4)?)?
        };
        if !scale.is_finite() {
            return refuse(PaletteRefusal::BlendWeight {
                blend,
                slot: i,
                bits: scale.to_bits(),
            });
        }
        for (value, component) in result.iter_mut().zip(row) {
            *value += *component * scale;
        }
        sum += scale;
    }
    Ok(result)
}

/// A published pose is already a private, validated copy. Borrow it
/// directly instead of staging it at the guest overlay's scratch address.
#[derive(Debug, PartialEq)]
pub(super) enum Pose<'a> {
    Address(u32),
    Published(&'a [u8]),
}

impl Pose<'_> {
    fn node(&self, m: &Staged<'_>, index: u32) -> Result<NodeMatrix> {
        let offset = index as usize * NODE_MATRIX_SIZE;
        match self {
            Self::Address(base) => matrix(m, at(*base, offset as u32)?, index, false),
            Self::Published(bytes) => {
                let bytes = bytes.get(offset..offset + NODE_MATRIX_SIZE).ok_or(Refusal::Memory)?;
                decode_matrix(bytes.try_into().unwrap(), index, false)
            }
        }
    }
}

/// The pose the setup draws for `handle`: the sim's node matrices (body
/// `+i16 [+0x116]`), or the drawn copy a speaking unit or the look adjust
/// makes (`0x000bd7ca`..`0x000bd934`). `published`: the frame path takes
/// the drawn copy the sim published ([`drawn_pose`]) and makes none
/// itself; the dirty-pose check stays the walk's.
pub(super) fn object_pose<'a>(
    m: &mut Staged<'_>,
    tags: u32,
    objects: Pool,
    handle: u32,
    model: u32,
    body: u32,
    definition: u32,
    hlmt: u32,
    sections: &[u8],
    published: Option<&'a frame_scene::ObjectRecords>,
) -> Result<Pose<'a>> {
    if m.u16(at(body, 0x112)?)? != u16::MAX && m.u8(at(body, 0xb3)?)? == 0 {
        // The animation helper can clear the dirty bit and evaluate a pose.
        // Otherwise it returns the node pointer it was passed. A biped
        // whose `+0x34b` is set is never evaluated (`0x000bd71d`).
        let flags = m.u32(at(body, 4)?)?;
        if flags & (1 << 30) != 0
            && flags & (1 << 29) == 0
            && !(m.u8(definition)? & 31 == 0 && m.u8(at(body, 0x34b)?)? != 0)
        {
            for &section in sections.iter().filter(|&&index| index != u8::MAX) {
                let index = u32::from(section);
                if m.u32(at(hlmt, 0xc4 + (index / 32) * 4)?)? & (1 << (index % 32)) != 0 {
                    engine::render_census::setup_pose_refusal();
                    return refuse(PaletteRefusal::DirtyPose { section });
                }
            }
        }
    }
    let Some(published) = published else {
        let (speaks, adjusts) = drawn_copy(m, body, objects.slot(m, handle)?, definition)?;
        return pose_of(m, tags, objects, handle, model, body, hlmt, speaks, adjusts).map(Pose::Address);
    };
    match published.pose(handle) {
        None => Ok(Pose::Address(sim_pose(m, model, body)?.0)),
        // `pose_of` checked the source block at publication.
        Some(frame_scene::DrawnPose::Matrices(bytes)) => Ok(Pose::Published(bytes)),
        Some(frame_scene::DrawnPose::Refused(why)) => {
            if logging::once::first(format_args!("drawn pose refused\0{handle:#x}")) {
                logging::warn!(target: "object_setup", "{handle:#010x}: its drawn pose did not build at publish: {why}");
            }
            refuse(PaletteRefusal::PublishedPose { object: handle })
        }
    }
}

/// Whether the unit at `body` draws a speaking copy and turns its nodes
/// (`0x000bd7ca`, `0x00113260`): bipeds and vehicles whose animation
/// state is set and not locked (`+0x112`, `+0xb3`).
fn drawn_copy(m: &Staged<'_>, body: u32, slot: u32, definition: u32) -> Result<(bool, bool)> {
    if m.u16(at(body, 0x112)?)? == u16::MAX || m.u8(at(body, 0xb3)?)? != 0 || m.u8(at(slot, 3)?)? > 1 {
        return Ok((false, false));
    }
    // `render.toggle pass.speaking_overlay off` draws the sim's pose
    // instead (native_render::passes).
    let speaks = speaking(m, body)? && native_render::passes::drawn(native_render::passes::Pass::SpeakingOverlay);
    Ok((speaks, adjusts_unit_nodes(m, body, definition)?))
}

/// The sim's pose (body `+i16 [+0x116]`) and the model's node count, or
/// the refusal when the block cannot hold the model's nodes.
fn sim_pose(m: &Staged<'_>, model: u32, body: u32) -> Result<(u32, u32)> {
    let nodes = m.u32(at(model, 0x48)?)?;
    let position = m.u16(at(body, 0x116)?)? as i16;
    let size = m.u16(at(body, 0x114)?)? as i16;
    if position < 0
        || size < 0
        || nodes == 0
        || nodes > NODES_MAX
        || nodes * NODE_MATRIX_SIZE as u32 > size as u32
    {
        return refuse(PaletteRefusal::PoseBlock {
            position,
            size,
            nodes,
        });
    }
    Ok((at(body, position as u32)?, nodes))
}

/// The pose drawn for `handle` given whether it `speaks` and `adjusts`:
/// the sim's, or the copy at [`overlay::MATRICES`] on `m`.
#[allow(clippy::too_many_arguments)]
fn pose_of(
    m: &mut Staged<'_>,
    tags: u32,
    objects: Pool,
    handle: u32,
    model: u32,
    body: u32,
    hlmt: u32,
    speaks: bool,
    adjusts: bool,
) -> Result<u32> {
    let (mut pose, nodes) = sim_pose(m, model, body)?;
    if speaks {
        // Display only: the copy is drawn, the sim's pose is not written.
        pose = overlay::apply(m, &mut overlay::Kernel, body, model, hlmt, pose)?;
    }
    if adjusts {
        // The pose tail, after the overlay (`0x000bd934`): display only too.
        pose = adjust::apply(m, tags, objects, handle, body, hlmt, nodes, pose)?;
    }
    Ok(pose)
}

/// The drawn copy of `handle`'s pose (its render model hlmt `+4`): `None`
/// when it draws the sim's, else the model's `nodes` matrices as
/// [`object_pose`] makes them on `m`, which the caller drops
/// (`publish_answers::pose`).
pub(super) fn drawn_pose(m: &mut Staged<'_>, tags: u32, objects: Pool, handle: u32) -> Result<Option<Vec<u8>>> {
    let body = objects.body(m, handle)?;
    let definition = tag(m, tags, m.u32(body)?)?;
    let (speaks, adjusts) = drawn_copy(m, body, objects.slot(m, handle)?, definition)?;
    if !speaks && !adjusts {
        return Ok(None);
    }
    let hlmt = tag(m, tags, m.u32(at(definition, 0x38)?)?)?;
    let model = tag(m, tags, m.u32(at(hlmt, 4)?)?)?;
    let pose = pose_of(m, tags, objects, handle, model, body, hlmt, speaks, adjusts)?;
    let nodes = m.u32(at(model, 0x48)?)?;
    Ok(Some(m.bytes(pose, nodes as usize * NODE_MATRIX_SIZE)?))
}

/// The unit state block at body `+i16 [body + field]`.
pub(super) fn state_block(m: &dyn GuestMemory, body: u32, field: u16) -> Result<u32> {
    let offset = m.u16(at(body, u32::from(field))?)? as i16;
    if offset < 0 {
        return refuse(PaletteRefusal::StateOffset { field, offset });
    }
    at(body, offset as u32)
}

// After the unit overlays, the unit pose tail (0x000bd934, `adjust`) can
// still turn two individual matrices. Its predicate is 0x00113260.
pub(super) const UNIT_NODE_ADJUSTMENTS_ENABLED: u32 = 0x0046_86a4;

fn adjusts_unit_nodes(m: &Staged<'_>, body: u32, definition: u32) -> Result<bool> {
    if m.u32(at(definition, 0xbc)?)? & (1 << 11) != 0
        || m.u16(at(body, 0x1f6)?)? == u16::MAX
        || (m.u16(at(body, 0x148)?)? & 0x8000 == 0 && m.u8(at(body, 0x137)?)? & 1 == 0)
        || m.u8(UNIT_NODE_ADJUSTMENTS_ENABLED)? == 0
    {
        return Ok(false);
    }
    let animation = state_block(m, body, 0x12a)?;
    Ok(m.u32(at(animation, 0x68)?)? != NONE
        && m.u32(animation)? != NONE
        && m.u16(at(animation, 6)?)? != u16::MAX)
}

/// `0x0010db60 || 0x0010edd0`: the unit's dialogue state (body
/// `+i16 [+0x33e]`) has a facial sequence on (`+0x36`) in phase `+2` 1 to
/// 6 or faded in (`+0x40` at least `[0x45dbdc]`), or a clip at `+0x5c`
/// with one of the 13 channels at `+0x6e` live. Retail then draws a copy
/// of the pose with both blended over it ([`overlay::apply`]).
fn speaking(m: &Staged<'_>, body: u32) -> Result<bool> {
    let state = state_block(m, body, 0x33e)?;
    let sequence = m.u16(at(state, 0x36)?)?;
    let phase = m.u8(at(state, 2)?)?;
    let fade = m.f32(at(state, 0x40)?)?;
    if sequence != u16::MAX && ((1..7).contains(&phase) || fade >= m.f32(0x0045_dbdc)?) {
        return Ok(true);
    }
    Ok(m.u16(at(state, 0x5e)?)? != u16::MAX
        && m.bytes(at(state, 0x6e)?, 13)?
            .into_iter()
            .any(|channel| channel != 0))
}

pub(super) fn fill(
    m: &mut Staged<'_>,
    view: SceneView<'_>,
    model: u32,
    lod: u8,
    sections: &[u8],
    pose: Pose<'_>,
    offset: u32,
    reserved: u32,
    node_maps: Option<&[Vec<u8>]>,
) -> Result<()> {
    let nodes = m.u32(at(model, 0x48)?)?;
    if nodes == 0 || nodes > NODES_MAX {
        return refuse(PaletteRefusal::Nodes { nodes });
    }
    let rest = ptr(m, at(model, 0x4c)?)?;
    let (blends, blends_addr) = blend_group(m, model, lod)?;
    if blends > 255 || (blends != 0 && blends_addr == 0) {
        return refuse(PaletteRefusal::Blends {
            blends,
            table: blends_addr,
        });
    }
    let mut rows = Vec::with_capacity((nodes + blends) as usize);
    for i in 0..nodes {
        let pose_node = pose.node(m, i)?;
        let rest_node = matrix(m, at(rest, i * 0x60 + 0x28)?, i, true)?;
        rows.push(compose(pose_node, rest_node));
    }
    for i in 0..blends {
        rows.push(blend(m, view, &rows, i, at(blends_addr, i * 16)?)?);
    }

    // A single-row model still remaps from the full palette. Other
    // models remap from the growing output, including earlier remaps.
    let (mut final_rows, source_rows) = if single(m, model)? {
        (rows[..1].to_vec(), Some(rows))
    } else {
        (rows, None)
    };
    let addr = at(NODE_BLOCKS, offset)?;
    m.set_u16(addr, final_rows.len() as u16)?;
    m.set_u16(at(addr, 2)?, sections.len() as u16)?;
    for (region, &index) in sections.iter().enumerate() {
        let pair = at(addr, 4 + region as u32 * 4)?;
        if index == u8::MAX {
            m.set_u32(pair, 0)?;
            continue;
        }
        let section = section_addr(m, model, u32::from(index))?;
        let guest_map;
        let remap = if let Some(maps) = node_maps {
            maps.get(usize::from(index))
                .ok_or(Refusal::Palette(PaletteRefusal::NodeMap {
                    section: index,
                    maps: maps.len() as u32,
                }))?
                .as_slice()
        } else {
            if residency::resource_cache_in_use(m)?
                && !residency::touch(m, at(section, 0x38)?, false)?
            {
                return Err(Refusal::Residency);
            }
            let geometry = ptr(m, at(section, 0x34)?)?;
            let count = m.i32(at(geometry, 0x64)?)?.max(0) as usize;
            if count > 0 {
                if final_rows.len() + count > reserved as usize {
                    return refuse(PaletteRefusal::Reserved {
                        section: index,
                        rows: final_rows.len() as u32,
                        remap: count as u32,
                        reserved,
                    });
                }
                guest_map = m.bytes(ptr(m, at(geometry, 0x68)?)?, count)?;
                guest_map.as_slice()
            } else {
                &[]
            }
        };
        if !remap.is_empty() {
            if final_rows.len() + remap.len() > reserved as usize {
                return refuse(PaletteRefusal::Reserved {
                    section: index,
                    rows: final_rows.len() as u32,
                    remap: remap.len() as u32,
                    reserved,
                });
            }
            m.set_u16(pair, final_rows.len() as u16)?;
            m.set_u16(at(pair, 2)?, remap.len() as u16)?;
            for &node in remap {
                let source = source_rows.as_ref().unwrap_or(&final_rows);
                let row = *source.get(usize::from(node)).ok_or(Refusal::Palette(
                    PaletteRefusal::RemapRow {
                        section: index,
                        index: node,
                        rows: source.len() as u32,
                    },
                ))?;
                final_rows.push(row);
            }
        } else {
            let count = m.u8(at(section, 0x24)?)?;
            m.set_u16(pair, 0)?;
            m.set_u16(
                at(pair, 2)?,
                if count == 0 {
                    nodes.min(40) as u16
                } else {
                    u16::from(count)
                },
            )?;
        }
    }
    if final_rows.len() > reserved as usize {
        return refuse(PaletteRefusal::Reserved {
            section: u8::MAX,
            rows: final_rows.len() as u32,
            remap: 0,
            reserved,
        });
    }
    if let Some(row) = final_rows
        .iter()
        .position(|row| row.iter().any(|v| !v.is_finite()))
    {
        return refuse(PaletteRefusal::Row { row: row as u32 });
    }
    let bytes: Vec<_> = final_rows
        .into_iter()
        .flatten()
        .flat_map(f32::to_le_bytes)
        .collect();
    m.write(at(addr, BLOCK_MATRICES)?, &bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn published_nodes_decode_the_same_rows_without_reading_the_overlay() {
        let mut m = FakeGuest::new();
        let mut bytes = vec![0; NODE_MATRIX_SIZE * 2];
        for (i, word) in bytes.chunks_exact_mut(4).enumerate() {
            word.copy_from_slice(&(i as f32 * 0.125).to_le_bytes());
        }
        m.put(0x1000, &bytes);
        let staged = Staged::new(&m);
        let source = Pose::Address(0x1000);
        for i in 0..2 {
            assert_eq!(Pose::Published(&bytes).node(&staged, i), source.node(&staged, i));
        }
        assert_eq!(Pose::Published(&bytes).node(&staged, 2), Err(Refusal::Memory));
        bytes[NODE_MATRIX_SIZE..NODE_MATRIX_SIZE + 4].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(
            Pose::Published(&bytes).node(&staged, 1),
            Err(Refusal::Palette(PaletteRefusal::Matrix { node: 1, rest: false }))
        );
    }

    #[test]
    fn the_fourth_weight_uses_the_published_unit_only_when_present() {
        let mut m = FakeGuest::new();
        m.put(0x1000, &[0, 0, 0, 1])
            .put_f32(0x1004, 0.25).put_f32(0x1008, 0.125).put_f32(0x100c, 0.125)
            .put_f32(ONE, 2.0);
        let rows = [[0.0; 12], [1.0; 12]];
        let mut view = frame_scene::ViewRecord::default();
        let staged = Staged::new(&m);
        assert_eq!(blend(&staged, SceneView::Guest, &rows, 0, 0x1000), Ok([1.5; 12]));
        assert_eq!(blend(&staged, SceneView::Record(&view), &rows, 0, 0x1000), Err(Refusal::Memory));
        view.constants.one = Some(1.0);
        assert_eq!(blend(&staged, SceneView::Record(&view), &rows, 0, 0x1000), Ok([0.5; 12]));
        m.put_u8(0x1003, u8::MAX);
        view.constants.one = None;
        assert_eq!(blend(&Staged::new(&m), SceneView::Record(&view), &rows, 0, 0x1000), Ok([0.0; 12]));
    }

    #[test]
    fn palette_composes_the_inverse_bind_in_register_row_order() {
        let pose = NodeMatrix {
            scale: 2.0,
            position: [5.0, 6.0, 7.0],
            ..NodeMatrix::IDENTITY
        };
        let inverse = NodeMatrix {
            scale: 0.5,
            position: [-1.0, 2.0, 3.0],
            ..NodeMatrix::IDENTITY
        };
        assert_eq!(
            compose(pose, inverse),
            [1.0, 0.0, 0.0, 3.0, 0.0, 1.0, 0.0, 10.0, 0.0, 0.0, 1.0, 13.0]
        );
    }
}
