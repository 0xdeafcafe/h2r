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

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const TAGS: u32 = 0x0100_0000;
    const OWNER: u32 = 0xe001_0001;
    const UNIT: u32 = 0x0130_0000;
    const BODY_MODEL: u32 = 0xe000_0002;
    const UNIT_DEFINITION: u32 = 0xe000_0003;
    const HLMT: u32 = 0xe000_0004;
    const UNIT_MODEL: u32 = 0xe000_0005;

    fn put_tag(m: &mut FakeGuest, datum: u32, address: u32) {
        let entry = TAGS + (datum & 0xffff) * 16;
        m.put_u32(entry + 4, datum).put_u32(entry + 8, address).map(address, 0x100);
    }

    /// User 0 on representation 0, whose body model matches the unit's
    /// (33 nodes, one checksum), the unit posed with two nodes, and retail's
    /// rows holding the arms alone.
    fn guest() -> FakeGuest {
        let mut m = FakeGuest::new();
        m.put_u32(USER, 0)
            .put_u32(BLOCKS, 0x0120_0000)
            .put_u32(0x0120_0000 + 8, 0)
            .put_u32(GLOBALS, 0x0121_0000)
            .put_u32(0x0121_0000 + 0x138, 1)
            .put_u32(0x0121_0000 + 0x13c, 0x0122_0000)
            .put_u32(0x0122_0000 + 0xc, BODY_MODEL)
            .put_u32(UNIT, UNIT_DEFINITION)
            .put_u16(UNIT + 0x114, 2 * 0x34)
            .put_u16(UNIT + 0x116, 0x200)
            .map(sections::FIRST_PERSON_OWNER, 8 + sections::MODEL_LIMIT * sections::FIRST_PERSON_STRIDE)
            .put_u16(sections::FIRST_PERSON_COUNT, 1);
        let nodes: Vec<u8> = (0..26u32).flat_map(|i| (i as f32).to_le_bytes()).collect();
        m.put(UNIT + 0x200, &nodes);
        put_tag(&mut m, UNIT_DEFINITION, 0x0140_0000);
        m.put_u32(0x0140_0000 + 0x38, HLMT);
        put_tag(&mut m, HLMT, 0x0141_0000);
        m.put_u32(0x0141_0000 + 4, UNIT_MODEL);
        for (datum, address) in [(UNIT_MODEL, 0x0142_0000), (BODY_MODEL, 0x0143_0000)] {
            put_tag(&mut m, datum, address);
            m.put_u32(address + 0x48, 33).put_u32(address + 0x44, 0x1234);
        }
        m
    }

    #[test]
    fn the_body_row_is_written_as_retail_writes_it_in_the_scratch_alone() {
        let m = guest();
        let mut scratch = Staged::new(&m);
        assert_eq!(write_row(&m, &mut scratch, TAGS, OWNER, UNIT, 1).unwrap(), Some(BODY_MODEL));
        let row = sections::FIRST_PERSON_MODELS + sections::FIRST_PERSON_STRIDE;
        assert_eq!((scratch.u32(row).unwrap(), scratch.u32(row + 4).unwrap(), scratch.u32(row + 8).unwrap()), (BODY_MODEL, OWNER, 0));
        let mut written = vec![0; 2 * 0x34];
        scratch.read(row + 0xc, &mut written).unwrap();
        let mut unit = vec![0; 2 * 0x34];
        m.read(UNIT + 0x200, &mut unit).unwrap();
        assert_eq!(written, unit, "the unit's world nodes");
        assert_eq!(scratch.u16(sections::FIRST_PERSON_COUNT).unwrap(), 2);
        assert_eq!(m.u16(sections::FIRST_PERSON_COUNT).unwrap(), 1, "the game's rows are untouched");
    }

    #[test]
    fn no_row_where_retail_would_write_none() {
        // The body's checksum differs from the unit's model.
        let mut m = guest();
        m.put_u32(0x0143_0000 + 0x44, 0x9999);
        assert_eq!(write_row(&m, &mut Staged::new(&m), TAGS, OWNER, UNIT, 1).unwrap(), None);
        // No representation body.
        let mut m = guest();
        m.put_u32(0x0122_0000 + 0xc, NONE);
        assert_eq!(write_row(&m, &mut Staged::new(&m), TAGS, OWNER, UNIT, 1).unwrap(), None);
        // A representation index out of range.
        let mut m = guest();
        m.put_u32(0x0120_0000 + 8, 1);
        assert_eq!(write_row(&m, &mut Staged::new(&m), TAGS, OWNER, UNIT, 1).unwrap(), None);
        // No row left.
        let m = guest();
        assert_eq!(write_row(&m, &mut Staged::new(&m), TAGS, OWNER, UNIT, sections::MODEL_LIMIT).unwrap(), None);
    }
}
