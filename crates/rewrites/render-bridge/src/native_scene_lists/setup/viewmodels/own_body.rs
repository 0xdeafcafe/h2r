//! The VR own body: retail's look-down body row, posed for the headset in
//! the private pose (`hand_pose::body::pose`) before the sections read it
//! (docs/extensions/game/vr-head-look.md, "The own body"). Render only: the
//! rows and pose live in the extract's scratch, never in the game's memory.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;
use native_render::hand_pose::body::{BodyPart, Report};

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

/// The body model the newest extract wanted and the set had not loaded:
/// `native_first_person::frame_draw` asks the loader for it, so the row is
/// written only once its model can draw and the view never waits on it.
static WANTED: AtomicU32 = AtomicU32::new(NONE);
/// The body model the newest extract drew, `NONE` for none.
static DRAWN: AtomicU32 = AtomicU32::new(NONE);
/// Bodies (set generation, model) a first-person view failed with: not
/// drawn again for that load ([`refuse_drawn`]).
static REFUSED: Mutex<Vec<(u64, u32)>> = Mutex::new(Vec::new());

/// The body model to ask the loader for, once.
pub(crate) fn wanted() -> Option<u32> {
    Some(WANTED.swap(NONE, Ordering::Relaxed)).filter(|&m| m != NONE)
}

/// The view's extract failed, no model missing, while the newest extract
/// drew a body: that body is not drawn again for set `generation`, so a
/// body the view cannot draw costs one frame of the first person, not
/// every frame.
pub(crate) fn refuse_drawn(generation: u64, why: &str) {
    let model = DRAWN.swap(NONE, Ordering::Relaxed);
    if model == NONE {
        return;
    }
    crate::gap::once(format_args!("own body: model {model:#x} failed the first-person view ({why}); not drawn again this load"));
    REFUSED.lock().unwrap_or_else(|e| e.into_inner()).push((generation, model));
}

/// Refuses `model` for the load `generation` when the first-person loader
/// could not build it, so the draw stops asking: `Host::want` treats an
/// ask for a failed model as a fault.
pub(crate) fn refuse_model(generation: u64, model: u32, why: &str) {
    let mut refused = REFUSED.lock().unwrap_or_else(|e| e.into_inner());
    if refused.contains(&(generation, model)) {
        return;
    }
    crate::gap::once(format_args!("own body: model {model:#x} failed to load ({why}); not asked again this load"));
    refused.push((generation, model));
}

fn refused(generation: u64, model: u32) -> bool {
    REFUSED.lock().unwrap_or_else(|e| e.into_inner()).contains(&(generation, model))
}

/// A look-down body row as retail writes it, read but not yet written.
struct Row {
    model: u32,
    /// The unit's world node matrices, `0x34` bytes each.
    bytes: Vec<u8>,
}

/// Reads the look-down body row as `0x00166198`..`0x0016621f` writes it,
/// minus its camera-pitch test (`mode +0x70` against the render camera's
/// forward z, which in VR is the gun's aim, not the head's): the user's
/// representation's body model and the unit's world node matrices. `None`
/// where retail would write none (no representation, no body model, a
/// body whose node count or checksum differs from the unit's model, no
/// nodes).
fn read_row(m: &dyn GuestMemory, tags: u32, unit_body: u32) -> Result<Option<Row>> {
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
    Ok(Some(Row { model: body_model, bytes }))
}

/// Writes `row` as row `index` as retail writes it (the model, the unit as
/// its owner, flag 0, the nodes) and the row count past it. `false` with
/// no row left.
fn write_row(scratch: &mut Staged<'_>, row: &Row, owner: u32, index: u32) -> Result<bool> {
    if index >= sections::MODEL_LIMIT {
        return Ok(false);
    }
    let at_row = at(sections::FIRST_PERSON_MODELS, index * sections::FIRST_PERSON_STRIDE)?;
    scratch.set_u32(at_row, row.model)?;
    scratch.set_u32(at(at_row, 4)?, owner)?;
    scratch.set_u32(at(at_row, 8)?, 0)?;
    scratch.write(at(at_row, 0xc)?, &row.bytes)?;
    scratch.set_u16(sections::FIRST_PERSON_COUNT, (index + 1) as u16)?;
    Ok(true)
}

/// Poses the own body for this extract: retail's body row, or one read as
/// retail writes it ([`read_row`]), moved under the headset and turned to
/// the arms' heading, its head and the arms the IK draws folded away and
/// the whole lowered clear of the eye (`hand_pose::body::pose`), in the
/// private pose. Nothing is written until the pose is made, so a body
/// that does not pose leaves the scratch as it was. `None` draws no body:
/// the tuning turns it off, the model is not loaded yet (it is asked for,
/// [`wanted`]), is no body, failed a view ([`refuse_drawn`]), the gun is
/// not at the hand (`placement` `None`), no extract posed a heading or the
/// body does not pose (a gap, logged once).
///
/// Every first-person extract runs it and publishes its report
/// (`vr.body`), the gun at the hand or not: with the hand away it still
/// reads the row, reports the model and asks the loader for it, so the
/// model is loaded before the hand comes up. A guest read that fails with
/// the hand away is reported and leaves the view as it was; with the gun
/// at the hand it fails the view.
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare(
    m: &dyn GuestMemory,
    scratch: &mut Staged<'_>,
    tags: u32,
    owner: u32,
    unit_body: u32,
    roots: &[ModelRoot],
    set: Option<&NativeSet>,
    placement: Option<&hand_pose::Placement>,
) -> Result<Option<Drawn>> {
    DRAWN.store(NONE, Ordering::Relaxed);
    let mut report = Report::default();
    let t = frame_types::vr_tuning::get().own_body;
    let drawn = pose_body(m, scratch, tags, owner, unit_body, roots, set, placement, &t, &mut report);
    if let Err(why) = &drawn {
        report.outcome = "error";
        report.detail = Some(format!("{why:?}"));
    }
    hand_pose::body::publish(report);
    match drawn {
        Err(_) if placement.is_none() => Ok(None),
        drawn => drawn,
    }
}

/// [`prepare`] with the tuning `t`, telling `report` what it read and did
/// (`vr.body`).
#[allow(clippy::too_many_arguments)]
fn pose_body(
    m: &dyn GuestMemory,
    scratch: &mut Staged<'_>,
    tags: u32,
    owner: u32,
    unit_body: u32,
    roots: &[ModelRoot],
    set: Option<&NativeSet>,
    placement: Option<&hand_pose::Placement>,
    t: &frame_types::vr_tuning::OwnBody,
    report: &mut Report,
) -> Result<Option<Drawn>> {
    report.outcome = "off";
    if !t.enabled {
        return Ok(None);
    }
    report.unit_nodes = Some(u32::from(m.u16(at(unit_body, 0x114)?)?) / 0x34);
    report.unit_flags = Some(m.u32(at(unit_body, 4)?)?);
    report.facing = Some(m.vec3(at(unit_body, 0x70)?)?);
    const MATRIX_SIZE: u32 = frame_scene::NODE_MATRIX_SIZE as u32;
    // Retail's own row, else one read as retail writes it.
    report.outcome = "no_row";
    let (index, model, new_row) = match roots.iter().position(|r| !r.moved && r.owner == owner) {
        Some(i) => (i as u32, roots[i].model, None),
        None => match read_row(m, tags, unit_body)? {
            Some(row) => (roots.len() as u32, row.model, Some(row)),
            None => return Ok(None),
        },
    };
    report.row = Some(if new_row.is_some() { "own" } else { "retail" });
    report.row_index = Some(index);
    report.model = Some(model);
    report.model_nodes = tag(m, tags, model).and_then(|t| Ok(m.u32(at(t, 0x48)?)?)).ok();
    report.outcome = "no_set";
    let Some(set) = set else { return Ok(None) };
    report.outcome = "refused";
    if refused(set.generation, model) {
        return Ok(None);
    }
    let Some(rig) = set.body_rigs.get(&model) else {
        if set.definitions.contains_key(&(model as u16)) {
            report.outcome = "no_rig";
            crate::gap::once(format_args!("own body: model {model:#x} has no head or neck node; no body drawn"));
        } else {
            report.outcome = "unloaded";
            WANTED.store(model, Ordering::Relaxed);
        }
        return Ok(None);
    };
    let count = rig.nodes.len();
    report.rig_nodes = count;
    report.outcome = "no_hand";
    let Some(placement) = placement else { return Ok(None) };
    report.outcome = "no_anchor";
    let Some(anchor) = hand_pose::body_anchor() else { return Ok(None) };
    report.eye = Some(anchor.head.position);
    report.heading = Some(anchor.heading);
    let mut nodes = match &new_row {
        Some(row) => row
            .bytes
            .chunks_exact(frame_scene::NODE_MATRIX_SIZE)
            .take(count)
            .map(|b| {
                let words: [f32; 13] = std::array::from_fn(|i| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap()));
                frame_scene::NodeMatrix::from_words(&words)
            })
            .collect::<Vec<_>>(),
        None => {
            let pose = at(at(sections::FIRST_PERSON_MODELS, index * sections::FIRST_PERSON_STRIDE)?, 0xc)?;
            let mem: &Staged<'_> = scratch;
            (0..count.min(64) as u32).map(|i| palette::matrix(mem, at(pose, i * MATRIX_SIZE)?, i, false)).collect::<Result<Vec<_>>>()?
        }
    };
    let unit = nodes.clone();
    if nodes.len() != count || nodes.iter().any(|n| !n.is_finite()) {
        report.outcome = "node_count";
        report.detail = Some(format!("the rig has {count} nodes, the unit's pose {} finite ones", nodes.len()));
        crate::gap::once(format_args!("own body: model {model:#x} has {count} nodes, the unit's pose {} finite ones; no body drawn", nodes.len()));
        return Ok(None);
    }
    let facing = m.vec3(at(unit_body, 0x70)?)?;
    let hide_arms = [placement.arm_drawn(false), placement.arm_drawn(true)];
    let neck = rig.nodes.iter().position(|n| n.part == Some(BodyPart::Neck))
        .or_else(|| rig.nodes.iter().position(|n| n.part == Some(BodyPart::Head)));
    report.neck_target = neck.map(|neck| hand_pose::body::neck_target(nodes[neck].position, &anchor, t));
    let posed = match hand_pose::body::pose(&mut nodes, rig, facing, &anchor, hide_arms, t) {
        Ok(posed) => posed,
        Err(why) => {
            report.outcome = "not_posed";
            report.detail = Some(format!("{why:?}"));
            hand_pose::body::describe(report, rig, &unit, &unit, anchor.head.position);
            crate::gap::once(format_args!("own body: model {model:#x} not posed: {why:?}"));
            return Ok(None);
        }
    };
    report.drop = Some(posed.drop);
    report.nearest = Some(posed.nearest);
    report.moved = Some(posed.moved);
    hand_pose::body::describe(report, rig, &unit, &nodes, anchor.head.position);
    if let Some(row) = &new_row
        && !write_row(scratch, row, owner, index)?
    {
        report.outcome = "no_row_left";
        return Ok(None);
    }
    let pose = at(at(sections::FIRST_PERSON_MODELS, index * sections::FIRST_PERSON_STRIDE)?, 0xc)?;
    for (i, node) in nodes.iter().enumerate() {
        write_node(scratch, at(pose, i as u32 * MATRIX_SIZE)?, node)?;
    }
    report.outcome = "drawn";
    DRAWN.store(model, Ordering::Relaxed);
    Ok(Some(Drawn { model, moved: posed.moved, nodes }))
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
        let row = read_row(&m, TAGS, UNIT).unwrap().unwrap();
        assert_eq!(row.model, BODY_MODEL);
        assert!(write_row(&mut scratch, &row, OWNER, 1).unwrap());
        let at_row = sections::FIRST_PERSON_MODELS + sections::FIRST_PERSON_STRIDE;
        assert_eq!((scratch.u32(at_row).unwrap(), scratch.u32(at_row + 4).unwrap(), scratch.u32(at_row + 8).unwrap()), (BODY_MODEL, OWNER, 0));
        let mut written = vec![0; 2 * 0x34];
        scratch.read(at_row + 0xc, &mut written).unwrap();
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
        assert!(read_row(&m, TAGS, UNIT).unwrap().is_none());
        // No representation body.
        let mut m = guest();
        m.put_u32(0x0122_0000 + 0xc, NONE);
        assert!(read_row(&m, TAGS, UNIT).unwrap().is_none());
        // A representation index out of range.
        let mut m = guest();
        m.put_u32(0x0120_0000 + 8, 1);
        assert!(read_row(&m, TAGS, UNIT).unwrap().is_none());
        // No row left.
        let m = guest();
        let row = read_row(&m, TAGS, UNIT).unwrap().unwrap();
        let mut scratch = Staged::new(&m);
        assert!(!write_row(&mut scratch, &row, OWNER, sections::MODEL_LIMIT).unwrap());
        assert_eq!(scratch.u16(sections::FIRST_PERSON_COUNT).unwrap(), 1);
    }

    /// With the gun away from the hand (no placement) the step still runs:
    /// it reports the model and why no body drew, asks the loader for an
    /// unloaded model, and writes nothing to the scratch.
    #[test]
    fn the_body_is_reported_and_asked_for_with_the_gun_away_from_the_hand() {
        let m = guest();
        let on = frame_types::vr_tuning::OwnBody { enabled: true, ..Default::default() };
        let run = |set: Option<&NativeSet>, t: &frame_types::vr_tuning::OwnBody| {
            let mut scratch = Staged::new(&m);
            let mut report = Report::default();
            let drawn = pose_body(&m, &mut scratch, TAGS, OWNER, UNIT, &[], set, None, t, &mut report).unwrap();
            assert!(drawn.is_none());
            assert_eq!(scratch.u16(sections::FIRST_PERSON_COUNT).unwrap(), 1, "no row written");
            report
        };
        let off = run(None, &frame_types::vr_tuning::OwnBody { enabled: false, ..Default::default() });
        assert_eq!((off.outcome, off.model), ("off", None));
        // No set yet: the model is known.
        let r = run(None, &on);
        assert_eq!((r.outcome, r.row, r.model, r.model_nodes), ("no_set", Some("own"), Some(BODY_MODEL), Some(33)));
        assert_eq!(r.unit_nodes, Some(2));
        // Not loaded: asked for, so `frame_draw` hands it to the loader.
        let _ = wanted();
        let r = run(Some(&NativeSet::default()), &on);
        assert_eq!((r.outcome, r.model), ("unloaded", Some(BODY_MODEL)));
        assert_eq!(wanted(), Some(BODY_MODEL));
        // Loaded: the gun is not at the hand, so nothing is posed.
        let mut set = NativeSet::default();
        set.body_rigs.insert(BODY_MODEL, std::sync::Arc::new(native_render::hand_pose::body::BodyRig::default()));
        let r = run(Some(&set), &on);
        assert_eq!((r.outcome, r.model, r.eye), ("no_hand", Some(BODY_MODEL), None));
        assert_eq!(wanted(), None, "a loaded model is not asked for");
    }

    #[test]
    fn a_body_refused_by_a_view_is_not_drawn_again_that_load() {
        DRAWN.store(BODY_MODEL, Ordering::Relaxed);
        refuse_drawn(7, "a test");
        assert!(refused(7, BODY_MODEL));
        assert!(!refused(8, BODY_MODEL), "a new load tries it again");
        // With no body drawn, a failed view refuses nothing.
        refuse_drawn(9, "a test");
        assert!(!refused(9, BODY_MODEL));
    }
}
