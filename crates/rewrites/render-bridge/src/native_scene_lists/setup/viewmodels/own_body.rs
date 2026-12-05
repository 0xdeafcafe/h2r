//! The VR own body: retail's look-down body row, posed for the headset in
//! the private pose (`hand_pose::body::pose`) before the sections read it
//! (docs/extensions/game/vr-head-look.md, "The own body"). Render only: the
//! rows and pose live in the extract's scratch, never in the game's memory.

use super::*;

/// The view's user (`[0x004b9ed8]`), as the pose gather reads it.
const USER: u32 = 0x004b_9ed8;
/// The users' first-person blocks (`[0x004e9bc8]`, `0x20cc` each): `+8`
/// is the user's representation index.
const BLOCKS: u32 = 0x004e_9bc8;
const BLOCK_SIZE: u32 = 0x20cc;
/// The `matg` globals' data (`[0x004e034c]`): the player representations
/// at `+0x138` (count) and `+0x13c` (elements, `0xbc` each, the
/// first-person body's model datum at `+0xc`).
const GLOBALS: u32 = 0x004e_034c;
const REPRESENTATION_SIZE: u32 = 0xbc;

/// The own body drawn this extract: its model and the move that took the
/// unit's pose under the headset.
pub(super) struct Drawn {
    pub model: u32,
    pub moved: frame_scene::NodeMatrix,
    /// The posed nodes, as written to the private pose.
    pub nodes: Vec<frame_scene::NodeMatrix>,
}

/// Writes the look-down body row as `0x00166198`..`0x0016621f` does, minus
/// its camera-pitch test (`mode +0x70` against the render camera's forward
/// z, which in VR is the gun's aim, not the head's), as row `index`: the
/// user's representation's body model, the unit as its owner, flag 0, and
/// the unit's world node matrices. `None` where retail would write none (no
/// representation, no body model, a body whose node count or checksum
/// differs from the unit's model, no nodes, no row left).
fn write_row(m: &dyn GuestMemory, scratch: &mut Staged<'_>, tags: u32, owner: u32, unit_body: u32, index: u32) -> Result<Option<u32>> {
    if index >= sections::MODEL_LIMIT {
        return Ok(None);
    }
    let user = m.u32(USER)?;
    if user == NONE {
        return Ok(None);
    }
    let block = at(ptr(m, BLOCKS)?, user.checked_mul(BLOCK_SIZE).ok_or(Refusal::Layout)?)?;
    let representation = m.i32(at(block, 8)?)?;
    let globals = ptr(m, GLOBALS)?;
    if representation < 0 || representation >= m.i32(at(globals, 0x138)?)? {
        return Ok(None);
    }
    let entry = at(ptr(m, at(globals, 0x13c)?)?, representation as u32 * REPRESENTATION_SIZE)?;
    let body_model = m.u32(at(entry, 0xc)?)?;
    let hlmt = m.u32(at(tag(m, tags, m.u32(unit_body)?)?, 0x38)?)?;
    if body_model == NONE || hlmt == NONE {
        return Ok(None);
    }
    let unit_model = m.u32(at(tag(m, tags, hlmt)?, 4)?)?;
    if unit_model == NONE {
        return Ok(None);
    }
    let (body_tag, unit_tag) = (tag(m, tags, body_model)?, tag(m, tags, unit_model)?);
    for field in [0x48, 0x44] {
        if m.u32(at(body_tag, field)?)? != m.u32(at(unit_tag, field)?)? {
            return Ok(None);
        }
    }
    let count = (u32::from(m.u16(at(unit_body, 0x114)?)?) / 0x34).min(64);
    if count == 0 {
        return Ok(None);
    }
    let nodes = unit_body.wrapping_add(m.u16(at(unit_body, 0x116)?)? as i16 as i32 as u32);
    let mut bytes = vec![0; count as usize * frame_scene::NODE_MATRIX_SIZE];
    m.read(nodes, &mut bytes)?;
    let row = at(sections::FIRST_PERSON_MODELS, index * sections::FIRST_PERSON_STRIDE)?;
    scratch.set_u32(row, body_model)?;
    scratch.set_u32(at(row, 4)?, owner)?;
    scratch.set_u32(at(row, 8)?, 0)?;
    scratch.write(at(row, 0xc)?, &bytes)?;
    scratch.set_u16(sections::FIRST_PERSON_COUNT, (index + 1) as u16)?;
    Ok(Some(body_model))
}

/// Poses the own body for this extract: retail's body row, or one written
/// as retail writes it ([`write_row`]), moved under the headset and turned
/// to the arms' heading, its head, the arms the IK draws and anything near
/// the eye collapsed (`hand_pose::body::pose`), in the private pose.
/// `None` draws no body: the tuning turns it off, no extract posed a
/// heading, or the model is not loaded yet (its row is then still
/// written, so the sections ask for it).
pub(super) fn prepare(
    m: &dyn GuestMemory,
    scratch: &mut Staged<'_>,
    tags: u32,
    owner: u32,
    unit_body: u32,
    roots: &[ModelRoot],
    set: &NativeSet,
    placement: &hand_pose::Placement,
) -> Result<Option<Drawn>> {
    let t = frame_types::vr_tuning::get().own_body;
    let Some(anchor) = hand_pose::body_anchor().filter(|_| t.enabled) else { return Ok(None) };
    let (index, model) = match roots.iter().position(|r| !r.moved && r.owner == owner) {
        Some(i) => (i as u32, roots[i].model),
        None => match write_row(m, scratch, tags, owner, unit_body, roots.len() as u32)? {
            Some(model) => (roots.len() as u32, model),
            None => return Ok(None),
        },
    };
    let Some(parts) = set.body_parts.get(&model) else { return Ok(None) };
    let pose = at(at(sections::FIRST_PERSON_MODELS, index * sections::FIRST_PERSON_STRIDE)?, 0xc)?;
    const MATRIX_SIZE: u32 = frame_scene::NODE_MATRIX_SIZE as u32;
    let count = parts.len().min(64) as u32;
    let mem: &Staged<'_> = scratch;
    let mut nodes = (0..count).map(|i| palette::matrix(mem, at(pose, i * MATRIX_SIZE)?, i, false)).collect::<Result<Vec<_>>>()?;
    let facing = m.vec3(at(unit_body, 0x70)?)?;
    let hide_arms = [placement.arm_drawn(false), placement.arm_drawn(true)];
    let Some(moved) = hand_pose::body::pose(&mut nodes, parts, facing, &anchor, hide_arms, &t) else { return Ok(None) };
    for (i, node) in nodes.iter().enumerate() {
        write_node(scratch, at(pose, i as u32 * MATRIX_SIZE)?, node)?;
    }
    Ok(Some(Drawn { model, moved, nodes }))
}
