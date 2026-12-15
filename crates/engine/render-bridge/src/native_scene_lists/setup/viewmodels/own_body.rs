//! The VR own body: a first-person row of the unit's own render model, the
//! one its third-person biped draws, posed for the headset in the private
//! pose (`hand_pose::body::pose`) before the sections read it
//! (docs/extensions/game/vr-head-look.md, "The own body"). Render only: the
//! rows and pose live in the extract's scratch, never in the game's memory.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;
use native_render::hand_pose::body::Report;

/// A biped's standing camera height (`bipd +0x218`): the first-person
/// camera's height over the unit's origin.
const STANDING_CAMERA_HEIGHT: u32 = 0x218;

/// The own body drawn this extract: its model and the move that took the
/// unit's pose under the headset.
pub(super) struct Drawn {
    pub model: u32,
    /// Its first-person row.
    pub index: u32,
    pub moved: frame_scene::NodeMatrix,
    /// The posed nodes, as written to the private pose.
    pub nodes: Vec<frame_scene::NodeMatrix>,
    /// The parts (section, part) folded away whole: the helmet and the
    /// third-person arms the IK arms replace. The walk skips them.
    pub folded_parts: Vec<(u16, u8)>,
    /// The parts the near clip cut, each with the cells (one triangle a
    /// subpart, `native_first_person_load`) it keeps: the walk draws
    /// those alone (`BodyRig::near_clip`).
    pub clips: Vec<native_render::hand_pose::body::Clip>,
    /// Its shoulder sockets (right, left; world) where it hangs, the
    /// first-person arms' roots (`BodyRig::shoulders`).
    pub shoulders: [Option<[f32; 3]>; 2],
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

/// The own body's row, read but not yet written: the unit's own render
/// model and its world node matrices.
struct Row {
    model: u32,
    /// The unit's world node matrices, `0x34` bytes each.
    bytes: Vec<u8>,
}

/// The most nodes a first-person row holds (`0xd0c` bytes: 12, then
/// `0x34` a node).
const ROW_NODES: u32 = 64;

/// Reads the own body's row: the unit's own render model (its `hlmt`'s
/// `+4`, the model its third-person biped draws) and the unit's world
/// node matrices (body `+0x116`, `+0x114 / 0x34` of them), which pose
/// that model as the sim posed the unit. `None` with no model, no nodes,
/// a node count other than the model's (`mode +0x48`) or more nodes than
/// a row holds.
fn read_row(m: &dyn GuestMemory, tags: u32, unit_body: u32) -> Result<Option<Row>> {
    let hlmt = m.u32(at(tag(m, tags, m.u32(unit_body)?)?, 0x38)?)?;
    if hlmt == NONE {
        return Ok(None);
    }
    let model = m.u32(at(tag(m, tags, hlmt)?, 4)?)?;
    if model == NONE {
        return Ok(None);
    }
    let count = u32::from(m.u16(at(unit_body, 0x114)?)?) / 0x34;
    if count == 0 || count > ROW_NODES || m.u32(at(tag(m, tags, model)?, 0x48)?)? != count {
        return Ok(None);
    }
    let nodes = unit_body.wrapping_add(m.u16(at(unit_body, 0x116)?)? as i16 as i32 as u32);
    let mut bytes = vec![0; count as usize * frame_scene::NODE_MATRIX_SIZE];
    m.read(nodes, &mut bytes)?;
    Ok(Some(Row { model, bytes }))
}

/// Writes `row` as row `index` as retail writes its look-down row (the
/// model, the unit as its owner, flag 0, the nodes), the row count at
/// least past it. `false` with no row left.
fn write_row(scratch: &mut Staged<'_>, row: &Row, owner: u32, index: u32) -> Result<bool> {
    if index >= sections::MODEL_LIMIT {
        return Ok(false);
    }
    let at_row = at(sections::FIRST_PERSON_MODELS, index * sections::FIRST_PERSON_STRIDE)?;
    scratch.set_u32(at_row, row.model)?;
    scratch.set_u32(at(at_row, 4)?, owner)?;
    scratch.set_u32(at(at_row, 8)?, 0)?;
    scratch.write(at(at_row, 0xc)?, &row.bytes)?;
    let count = (scratch.u16(sections::FIRST_PERSON_COUNT)? as i16).max(0) as u32;
    scratch.set_u16(sections::FIRST_PERSON_COUNT, count.max(index + 1) as u16)?;
    Ok(true)
}

/// Poses the own body for this extract: the unit's own render model posed
/// by its world nodes ([`read_row`]), written over retail's look-down row
/// when the guest wrote one (that body, `fp_body`, is the pelvis and legs
/// alone) and after the rows otherwise, moved under the headset and turned
/// to the arms' heading, its head and the arms the IK draws folded away
/// and the whole lowered clear of the eye (`hand_pose::body::pose`), in
/// the private pose. Nothing is written until the pose is made, so a body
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
    let t = vr_tuning::get().own_body;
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
    t: &vr_tuning::OwnBody,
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
    // Over retail's look-down row, else after the rows.
    report.outcome = "no_row";
    let retail = roots.iter().position(|r| !r.moved && r.owner == owner);
    let Some(row) = read_row(m, tags, unit_body)? else { return Ok(None) };
    let index = retail.unwrap_or(roots.len()) as u32;
    let model = row.model;
    report.row = Some(if retail.is_some() { "replaced" } else { "own" });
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
    let mut nodes: Vec<frame_scene::NodeMatrix> = row
        .bytes
        .chunks_exact(frame_scene::NODE_MATRIX_SIZE)
        .take(count)
        .map(|b| {
            let words: [f32; 13] = std::array::from_fn(|i| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap()));
            frame_scene::NodeMatrix::from_words(&words)
        })
        .collect();
    let unit = nodes.clone();
    if nodes.len() != count || nodes.iter().any(|n| !n.is_finite()) {
        report.outcome = "node_count";
        report.detail = Some(format!("the rig has {count} nodes, the unit's pose {} finite ones", nodes.len()));
        crate::gap::once(format_args!("own body: model {model:#x} has {count} nodes, the unit's pose {} finite ones; no body drawn", nodes.len()));
        return Ok(None);
    }
    let facing = m.vec3(at(unit_body, 0x70)?)?;
    let hide_arms = [placement.arm_drawn(false), placement.arm_drawn(true)];
    // The eye's offset from the neck: from the biped's standing camera
    // height (`bipd +0x218`), retail's first-person camera over the
    // unit's origin, else the tuning's.
    let camera = tag(m, tags, m.u32(unit_body)?)
        .and_then(|d| Ok(m.f32(at(d, STANDING_CAMERA_HEIGHT)?)?))
        .ok()
        .filter(|h| h.is_finite() && *h > 0.0 && *h < 4.0);
    let eye = hand_pose::body::eye_from_neck(rig, camera, t);
    let t = &t.with_eye(eye);
    report.camera_height = camera;
    report.eye_from_neck = Some(eye);
    report.neck_pivot = Some(hand_pose::body::neck_pivot(&anchor.head, eye));
    let posed = match hand_pose::body::pose(&mut nodes, rig, facing, &anchor, hide_arms, t) {
        Ok(posed) => posed,
        Err(why) => {
            report.outcome = "not_posed";
            report.detail = Some(format!("{why:?}"));
            hand_pose::body::describe(report, rig, &unit, &unit, &anchor.head, anchor.heading, t.near_eye, &[]);
            crate::gap::once(format_args!("own body: model {model:#x} not posed: {why:?}"));
            return Ok(None);
        }
    };
    report.nearest = Some(posed.nearest);
    report.torso_back = Some(t.torso_back);
    report.torso_down = Some(t.torso_down);
    report.chest_cut = Some(t.chest_cut);
    report.draw_arms_tp = Some(t.draw_arms_tp);
    report.upper_arm = Some(vr_tuning::get().arm_ik.upper_arm);
    report.moved = Some(posed.moved);
    // The near clip: the triangles that reach within `near_eye` of the
    // eye are not drawn; the body stays where the pivot hangs it.
    // And the tuning's live cuts: the chest above `chest_cut` under the
    // neck pivot, the third-person arms.
    let cut = hand_pose::body::Cut::of(t, report.neck_pivot.map(|p| p[2]));
    let clips = rig.near_clip_cut(&nodes, anchor.head.position, t.near_eye, &cut);
    hand_pose::body::describe(report, rig, &unit, &nodes, &anchor.head, anchor.heading, t.near_eye, &clips);
    if !write_row(scratch, &row, owner, index)? {
        report.outcome = "no_row_left";
        return Ok(None);
    }
    let pose = at(at(sections::FIRST_PERSON_MODELS, index * sections::FIRST_PERSON_STRIDE)?, 0xc)?;
    for (i, node) in nodes.iter().enumerate() {
        write_node(scratch, at(pose, i as u32 * MATRIX_SIZE)?, node)?;
    }
    report.outcome = "drawn";
    DRAWN.store(model, Ordering::Relaxed);
    let folded_parts = rig.folded_parts(&nodes);
    let shoulders = rig.shoulders(&nodes);
    Ok(Some(Drawn { model, index, moved: posed.moved, nodes, folded_parts, clips, shoulders }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const TAGS: u32 = 0x0100_0000;
    const OWNER: u32 = 0xe001_0001;
    const UNIT: u32 = 0x0130_0000;
    const UNIT_DEFINITION: u32 = 0xe000_0003;
    const HLMT: u32 = 0xe000_0004;
    const UNIT_MODEL: u32 = 0xe000_0005;
    const FP_BODY: u32 = 0xe000_0006;
    const ARMS: u32 = 0xe000_0007;

    fn put_tag(m: &mut FakeGuest, datum: u32, address: u32) {
        let entry = TAGS + (datum & 0xffff) * 16;
        m.put_u32(entry + 4, datum).put_u32(entry + 8, address).map(address, 0x100);
    }

    /// A unit whose `hlmt` names its render model (two nodes), posed with
    /// two nodes, and retail's rows holding the arms alone.
    fn guest() -> FakeGuest {
        let mut m = FakeGuest::new();
        m.put_u32(UNIT, UNIT_DEFINITION)
            .put_u16(UNIT + 0x114, 2 * 0x34)
            .put_u16(UNIT + 0x116, 0x200)
            .map(sections::FIRST_PERSON_OWNER, 8 + sections::MODEL_LIMIT * sections::FIRST_PERSON_STRIDE)
            .put_u16(sections::FIRST_PERSON_COUNT, 1)
            .put_u32(sections::FIRST_PERSON_MODELS, ARMS);
        let nodes: Vec<u8> = (0..26u32).flat_map(|i| (i as f32).to_le_bytes()).collect();
        m.put(UNIT + 0x200, &nodes);
        put_tag(&mut m, UNIT_DEFINITION, 0x0140_0000);
        m.put_u32(0x0140_0000 + 0x38, HLMT);
        put_tag(&mut m, HLMT, 0x0141_0000);
        m.put_u32(0x0141_0000 + 4, UNIT_MODEL);
        put_tag(&mut m, UNIT_MODEL, 0x0142_0000);
        m.put_u32(0x0142_0000 + 0x48, 2);
        m
    }

    fn row(model: u32) -> Row {
        Row { model, bytes: vec![7; 2 * 0x34] }
    }

    #[test]
    fn the_row_is_the_units_own_render_model_posed_by_its_world_nodes() {
        let m = guest();
        let row = read_row(&m, TAGS, UNIT).unwrap().unwrap();
        assert_eq!(row.model, UNIT_MODEL, "the model the third-person biped draws, not the representation's fp_body");
        let mut unit = vec![0; 2 * 0x34];
        m.read(UNIT + 0x200, &mut unit).unwrap();
        assert_eq!(row.bytes, unit, "the unit's world nodes");
    }

    #[test]
    fn the_row_is_written_after_retails_rows_in_the_scratch_alone() {
        let m = guest();
        let mut scratch = Staged::new(&m);
        let row = read_row(&m, TAGS, UNIT).unwrap().unwrap();
        assert!(write_row(&mut scratch, &row, OWNER, 1).unwrap());
        let at_row = sections::FIRST_PERSON_MODELS + sections::FIRST_PERSON_STRIDE;
        assert_eq!((scratch.u32(at_row).unwrap(), scratch.u32(at_row + 4).unwrap(), scratch.u32(at_row + 8).unwrap()), (UNIT_MODEL, OWNER, 0));
        let mut written = vec![0; 2 * 0x34];
        scratch.read(at_row + 0xc, &mut written).unwrap();
        assert_eq!(written, row.bytes);
        assert_eq!(scratch.u16(sections::FIRST_PERSON_COUNT).unwrap(), 2);
        assert_eq!(m.u16(sections::FIRST_PERSON_COUNT).unwrap(), 1, "the game's rows are untouched");
        assert_eq!(scratch.u32(sections::FIRST_PERSON_MODELS).unwrap(), ARMS, "retail's arms row stays");
    }

    /// Over retail's look-down row (`fp_body`, the pelvis and legs alone),
    /// the row takes the unit's model and the count keeps the rows after it.
    #[test]
    fn the_row_replaces_retails_look_down_row_and_keeps_the_rows_after_it() {
        let mut m = guest();
        let fp = sections::FIRST_PERSON_MODELS + sections::FIRST_PERSON_STRIDE;
        m.put_u32(fp, FP_BODY).put_u32(fp + 4, OWNER).put_u16(sections::FIRST_PERSON_COUNT, 3);
        let mut scratch = Staged::new(&m);
        assert!(write_row(&mut scratch, &row(UNIT_MODEL), OWNER, 1).unwrap());
        assert_eq!(scratch.u32(fp).unwrap(), UNIT_MODEL);
        assert_eq!(scratch.u16(sections::FIRST_PERSON_COUNT).unwrap(), 3, "row 2 still drawn");
    }

    #[test]
    fn no_row_with_no_model_no_nodes_or_more_than_a_row_holds() {
        let none = |m: &FakeGuest| read_row(m, TAGS, UNIT).unwrap().is_none();
        let mut m = guest();
        m.put_u32(0x0140_0000 + 0x38, NONE);
        assert!(none(&m), "no hlmt");
        let mut m = guest();
        m.put_u32(0x0141_0000 + 4, NONE);
        assert!(none(&m), "no render model");
        let mut m = guest();
        m.put_u16(UNIT + 0x114, 0);
        assert!(none(&m), "no nodes");
        let mut m = guest();
        m.put_u32(0x0142_0000 + 0x48, 3);
        assert!(none(&m), "the model's node count is not the unit's");
        let mut m = guest();
        m.put_u16(UNIT + 0x114, 65 * 0x34).put_u32(0x0142_0000 + 0x48, 65);
        assert!(none(&m), "more nodes than a row holds");
        // No row left.
        let m = guest();
        let mut scratch = Staged::new(&m);
        assert!(!write_row(&mut scratch, &row(UNIT_MODEL), OWNER, sections::MODEL_LIMIT).unwrap());
        assert_eq!(scratch.u16(sections::FIRST_PERSON_COUNT).unwrap(), 1);
    }

    /// With the gun away from the hand (no placement) the step still runs:
    /// it reports the model and why no body drew, asks the loader for an
    /// unloaded model, and writes nothing to the scratch.
    #[test]
    fn the_body_is_reported_and_asked_for_with_the_gun_away_from_the_hand() {
        let m = guest();
        let on = vr_tuning::OwnBody { enabled: true, ..Default::default() };
        let run = |set: Option<&NativeSet>, t: &vr_tuning::OwnBody| {
            let mut scratch = Staged::new(&m);
            let mut report = Report::default();
            let drawn = pose_body(&m, &mut scratch, TAGS, OWNER, UNIT, &[], set, None, t, &mut report).unwrap();
            assert!(drawn.is_none());
            assert_eq!(scratch.u16(sections::FIRST_PERSON_COUNT).unwrap(), 1, "no row written");
            report
        };
        let off = run(None, &vr_tuning::OwnBody { enabled: false, ..Default::default() });
        assert_eq!((off.outcome, off.model), ("off", None));
        // No set yet: the model is known.
        let r = run(None, &on);
        assert_eq!((r.outcome, r.row, r.model, r.model_nodes), ("no_set", Some("own"), Some(UNIT_MODEL), Some(2)));
        assert_eq!(r.unit_nodes, Some(2));
        // Not loaded: asked for, so `frame_draw` hands it to the loader.
        let _ = wanted();
        let r = run(Some(&NativeSet::default()), &on);
        assert_eq!((r.outcome, r.model), ("unloaded", Some(UNIT_MODEL)));
        assert_eq!(wanted(), Some(UNIT_MODEL));
        // Loaded: the gun is not at the hand, so nothing is posed.
        let mut set = NativeSet::default();
        set.body_rigs.insert(UNIT_MODEL, std::sync::Arc::new(native_render::hand_pose::body::BodyRig::default()));
        let r = run(Some(&set), &on);
        assert_eq!((r.outcome, r.model, r.eye), ("no_hand", Some(UNIT_MODEL), None));
        assert_eq!(wanted(), None, "a loaded model is not asked for");
    }

    #[test]
    fn a_body_refused_by_a_view_is_not_drawn_again_that_load() {
        DRAWN.store(UNIT_MODEL, Ordering::Relaxed);
        refuse_drawn(7, "a test");
        assert!(refused(7, UNIT_MODEL));
        assert!(!refused(8, UNIT_MODEL), "a new load tries it again");
        // With no body drawn, a failed view refuses nothing.
        refuse_drawn(9, "a test");
        assert!(!refused(9, UNIT_MODEL));
    }

    /// The sternum `vr.body` reports is where the draw puts it: the posed
    /// nodes go through the private pose's bytes (`write_node`, read back
    /// as `palette::matrix` reads them), each times its inverse rest frame
    /// (`palette::compose`, the palette's rows), the vertex skinned by
    /// those rows with its weights, and seen in the head's frame looking
    /// 60 degrees down. Rest frames turned about the vertical and a
    /// blended sternum vertex keep the axes and the weights honest.
    #[test]
    // A four-place test angle (30 degrees), kept as written (not FRAC_PI_6).
    #[allow(clippy::approx_constant)]
    fn the_reported_sternum_is_where_the_palette_rows_draw_it() {
        use frame_scene::NodeMatrix;
        use native_render::hand_pose::body::{self, BodyRig};
        type V = [f32; 3];
        let yaw = |a: f32, position: V| {
            let (s, c) = a.sin_cos();
            NodeMatrix { scale: 1.0, forward: [c, s, 0.0], left: [-s, c, 0.0], up: [0.0, 0.0, 1.0], position }
        };
        let dot = |a: V, b: V| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let cross = |a: V, b: V| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        // Name, parent, rest frame (model space, +x forward, +z up).
        let skeleton: [(&str, i16, NodeMatrix); 5] = [
            ("pelvis", -1, yaw(0.1, [0.0, 0.0, 0.33])),
            ("spine1", 0, yaw(-0.2, [0.0, 0.0, 0.46])),
            ("neck", 1, yaw(0.3, [0.0, 0.0, 0.55])),
            ("head", 2, yaw(0.0, [0.0, 0.0, 0.58])),
            ("l_thigh", 0, yaw(0.05, [0.0, 0.03, 0.31])),
        ];
        let names: Vec<Option<&str>> = skeleton.iter().map(|n| Some(n.0)).collect();
        let parents: Vec<i16> = skeleton.iter().map(|n| n.1).collect();
        let inverse: Vec<NodeMatrix> = skeleton.iter().map(|n| native_render::hand_pose::inverse(&n.2)).collect();
        // The sternum, the chest's front (spine1 0.8, pelvis 0.2); a chest
        // vertex behind it; the belt; a thigh; the helmet.
        const STERNUM: usize = 0;
        let vertices: Vec<(V, [u16; 4], [f32; 4])> = vec![
            ([0.07, 0.0, 0.48], [1, 0, u16::MAX, u16::MAX], [0.8, 0.2, 0.0, 0.0]),
            ([0.03, 0.02, 0.47], [1, u16::MAX, u16::MAX, u16::MAX], [1.0, 0.0, 0.0, 0.0]),
            ([0.05, 0.0, 0.36], [0, 1, u16::MAX, u16::MAX], [0.6, 0.4, 0.0, 0.0]),
            ([0.02, 0.03, 0.2], [4, u16::MAX, u16::MAX, u16::MAX], [1.0, 0.0, 0.0, 0.0]),
            ([0.0, 0.0, 0.62], [3, u16::MAX, u16::MAX, u16::MAX], [1.0, 0.0, 0.0, 0.0]),
        ];
        let mut rig = BodyRig::new(&names, &parents, &inverse, vertices.clone());
        rig.add_part(&inverse, 0, 0, vertices.clone());
        // The unit at (5, 5) facing 30 degrees left of +x, posed at rest.
        let unit_frame = yaw(0.5236, [5.0, 5.0, 0.0]);
        let unit: Vec<NodeMatrix> = skeleton.iter().map(|n| unit_frame.compose(&n.2)).collect();
        let facing = unit_frame.forward;
        // The head 60 degrees down along a heading 100 degrees from +x.
        let (hs, hc) = 100f32.to_radians().sin_cos();
        let heading = [hc, hs, 0.0];
        let (ps, pc) = 60f32.to_radians().sin_cos();
        let forward = [pc * hc, pc * hs, -ps];
        let up = [ps * hc, ps * hs, pc];
        let head = NodeMatrix { scale: 1.0, forward, left: cross(up, forward), up, position: [5.02, 5.04, 0.66] };
        let anchor = native_render::hand_pose::BodyAnchor { head, heading };
        let t = vr_tuning::OwnBody { enabled: true, ..Default::default() };
        let mut nodes = unit.clone();
        body::pose(&mut nodes, &rig, facing, &anchor, [false, false], &t).unwrap();
        let mut report = Report::default();
        body::describe(&mut report, &rig, &unit, &nodes, &anchor.head, anchor.heading, t.near_eye, &[]);
        let (reported, angle) = (report.sternum_eye.unwrap(), report.sternum_angle.unwrap());

        // The draw: the pose through the row's bytes, the palette's rows.
        let m = guest();
        let mut scratch = Staged::new(&m);
        let pose = sections::FIRST_PERSON_MODELS + 0xc;
        let size = frame_scene::NODE_MATRIX_SIZE as u32;
        for (i, node) in nodes.iter().enumerate() {
            write_node(&mut scratch, pose + i as u32 * size, node).unwrap();
        }
        let rows: Vec<[f32; 12]> = (0..nodes.len() as u32)
            .map(|i| palette::compose(palette::matrix(&scratch, pose + i * size, i, false).unwrap(), inverse[i as usize]))
            .collect();
        let (p, indices, weights) = vertices[STERNUM];
        let mut drawn = [0.0f32; 3];
        for (&n, &w) in indices.iter().zip(&weights).filter(|(_, w)| **w > 0.0) {
            let r = &rows[usize::from(n)];
            for axis in 0..3 {
                drawn[axis] += w * (r[axis * 4] * p[0] + r[axis * 4 + 1] * p[1] + r[axis * 4 + 2] * p[2] + r[axis * 4 + 3]);
            }
        }
        let d = [0, 1, 2].map(|k| drawn[k] - head.position[k]);
        let in_eye = [dot(d, head.forward), dot(d, head.left), dot(d, head.up)];
        let drawn_angle = (in_eye[0] / dot(d, d).sqrt()).clamp(-1.0, 1.0).acos().to_degrees();
        assert!(
            reported.iter().zip(&in_eye).all(|(a, b)| (a - b).abs() < 1e-4),
            "reported sternum {reported:?}, drawn {in_eye:?}"
        );
        assert!((angle - drawn_angle).abs() < 0.05, "reported {angle} degrees, drawn {drawn_angle}");
        assert!(in_eye[0] > 0.0, "the sternum is ahead of the eye: {in_eye:?}");
    }
}
