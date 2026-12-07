use super::*;

fn near(a: V, b: V, eps: f32) -> bool {
    a.iter().zip(&b).all(|(x, y)| (x - y).abs() < eps)
}

fn at(position: V) -> NodeMatrix {
    NodeMatrix { position, ..NodeMatrix::IDENTITY }
}

/// The nodes of a unit standing at (5, 5) facing +x, world units: name,
/// parent and where it stands. The finger and the ankle have names that
/// say nothing of their limb; the mandible hangs from the head, as an
/// Elite's do.
const SKELETON: [(&str, i16, V); 16] = [
    ("pelvis", -1, [5.0, 5.0, 0.33]),
    ("spine", 0, [5.0, 5.0, 0.38]),
    ("spine1", 1, [5.0, 5.0, 0.46]),
    ("neck", 2, [5.0, 5.0, 0.55]),
    ("head", 3, [5.0, 5.0, 0.58]),
    ("l_mandible", 4, [5.03, 5.01, 0.57]),
    ("r_clavicle", 2, [5.0, 4.97, 0.54]),
    ("r_upperarm", 6, [5.0, 4.93, 0.53]),
    ("r_forearm", 7, [5.0, 4.93, 0.44]),
    ("r_index_low", 8, [5.0, 4.93, 0.36]),
    ("l_clavicle", 2, [5.0, 5.03, 0.54]),
    ("l_upperarm", 10, [5.0, 5.07, 0.53]),
    ("", 11, [5.0, 5.07, 0.44]),
    ("l_thigh", 0, [5.0, 5.03, 0.31]),
    ("l_calf", 13, [5.0, 5.03, 0.17]),
    ("l_ankle", 14, [5.0, 5.03, 0.03]),
];

const PELVIS: usize = 0;
const SPINE1: usize = 2;
const NECK: usize = 3;
const HEAD: usize = 4;
const MANDIBLE: usize = 5;
const R_UPPERARM: usize = 7;
const R_FINGER: usize = 9;
const L_UPPERARM: usize = 11;
const L_UNNAMED: usize = 12;
const L_ANKLE: usize = 15;

/// The tuning with the body hung on the pivot, no `torso_back` or
/// `torso_down`.
fn still() -> OwnBody {
    OwnBody { torso_back: 0.0, torso_down: 0.0, ..OwnBody::default() }
}

fn pose_nodes() -> Vec<NodeMatrix> {
    SKELETON.iter().map(|(_, _, p)| at(*p)).collect()
}

/// The skin: one vertex 1 cm in front of each node, wholly its; a
/// vertex shared half and half by the chest and the neck, the chest and
/// the right upper arm, and the chest and the head; and a collar
/// vertex of the chest's 2 cm above the neck, which hangs nearer the eye
/// than `near_eye` until the body is lowered.
fn skin() -> Vec<(V, [u16; 4], [f32; 4])> {
    let mut v: Vec<(V, [u16; 4], [f32; 4])> = SKELETON
        .iter()
        .enumerate()
        .map(|(i, (_, _, p))| ([p[0] + 0.01, p[1], p[2]], [i as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]))
        .collect();
    for other in [NECK, R_UPPERARM, HEAD] {
        let (a, b) = (SKELETON[SPINE1].2, SKELETON[other].2);
        v.push(([(a[0] + b[0]) / 2.0 + 0.02, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0], [SPINE1 as u16, other as u16, 0, 0], [0.5, 0.5, 0.0, 0.0]));
    }
    let neck = SKELETON[NECK].2;
    v.push(([neck[0], neck[1], neck[2] + 0.02], [SPINE1 as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]));
    v
}

/// The rig of [`SKELETON`] with its rest pose the unit's pose.
fn rig_with(skin: Vec<(V, [u16; 4], [f32; 4])>) -> BodyRig {
    let names: Vec<Option<&str>> = SKELETON.iter().map(|(n, _, _)| (!n.is_empty()).then_some(*n)).collect();
    let parents: Vec<i16> = SKELETON.iter().map(|(_, p, _)| *p).collect();
    let inverse: Vec<NodeMatrix> = SKELETON.iter().map(|(_, _, p)| at([-p[0], -p[1], -p[2]])).collect();
    BodyRig::new(&names, &parents, &inverse, skin)
}

fn rig() -> BodyRig {
    rig_with(skin())
}

/// A headset at (1, 2, 0.62) looking along +y, the heading +y.
fn anchor() -> BodyAnchor {
    let head = NodeMatrix { forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], ..at([1.0, 2.0, 0.62]) };
    BodyAnchor { head, heading: [0.0, 1.0, 0.0] }
}

/// Every vertex of `rig`'s skin as `nodes` draw it.
fn drawn(rig: &BodyRig, nodes: &[NodeMatrix]) -> Vec<V> {
    rig.skin
        .iter()
        .map(|v| {
            let mut p = [0.0; 3];
            for &(node, w, local) in &v.influences[..usize::from(v.count)] {
                let q = nodes[usize::from(node)].point(local);
                for k in 0..3 {
                    p[k] += w * q[k];
                }
            }
            p
        })
        .collect()
}

#[test]
fn node_names_sort_into_head_neck_arms_legs_and_torso() {
    use BodyPart::*;
    let cases = [("head", Head), ("neck", Neck), ("l_upperarm", Arm { left: true }), ("r_forearm", Arm { left: false }),
        ("r_index_low", Arm { left: false }), ("l_clavicle", Torso), ("r_thigh", Leg), ("l_calf", Leg), ("l_toe", Leg),
        ("l_ankle", Leg), ("pelvis", Torso), ("spine1", Torso), ("base", Torso), ("neck1", Neck), ("l_horselink", Leg),
        ("physics_control", Torso)];
    for (name, part) in cases {
        assert_eq!(BodyPart::from_node_name(name), part, "{name}");
    }
}

#[test]
fn biped_spelled_node_names_of_halo_1_models_sort_the_same() {
    use BodyPart::*;
    let cases = [("bip01 head", Head), ("Bip01 Neck", Neck), ("bip01 l upperarm", Arm { left: true }),
        ("bip01 r forearm", Arm { left: false }), ("bip01 l clavicle", Torso), ("bip01 r thigh", Leg),
        ("bip01 l calf", Leg), ("bip01 l foot", Leg), ("bip01 pelvis", Torso), ("bip01 spine1", Torso),
        ("bip01 r hand", Arm { left: false }), ("bip01 l finger0", Arm { left: true })];
    for (name, part) in cases {
        assert_eq!(BodyPart::from_node_name(name), part, "{name}");
    }
}

#[test]
fn a_node_under_a_head_arm_or_leg_is_that_part_whatever_its_name() {
    let rig = rig();
    assert_eq!(rig.nodes[MANDIBLE].part, Some(BodyPart::Head), "an Elite's mandible goes with its head, not an arm");
    assert_eq!(rig.nodes[L_UNNAMED].part, Some(BodyPart::Arm { left: true }), "an unnamed node under the left arm");
    assert_eq!(rig.nodes[R_FINGER].part, Some(BodyPart::Arm { left: false }));
    assert_eq!(rig.nodes[L_ANKLE].part, Some(BodyPart::Leg));
    assert_eq!(rig.nodes[NECK].part, Some(BodyPart::Neck));
    assert_eq!(rig.nodes[SPINE1].part, Some(BodyPart::Torso));
    assert_eq!(rig.nodes[MANDIBLE].parent, Some(HEAD));
    assert_eq!(rig.nodes[PELVIS].parent, None);
}

#[test]
fn the_skin_is_kept_in_each_nodes_rest_frame_and_renormalised() {
    // A third influence names no node and is dropped.
    let rig = rig_with(vec![([5.0, 5.0, 0.5], [SPINE1 as u16, NECK as u16, 99, 0], [0.25, 0.25, 0.5, 0.0])]);
    let v = rig.skin[0];
    assert_eq!(v.count, 2);
    assert!((v.influences[0].1 - 0.5).abs() < 1e-6 && (v.influences[1].1 - 0.5).abs() < 1e-6);
    assert!(near(v.influences[0].2, [0.0, 0.0, 0.04], 1e-5), "{:?}", v.influences[0].2);
    // Skinned by the rest pose, it is back where it was.
    assert!(near(drawn(&rig, &pose_nodes())[0], [5.0, 5.0, 0.5], 1e-5));
}

#[test]
fn the_body_hangs_below_and_behind_the_eye_facing_the_heading() {
    let t = still();
    let rig = rig();
    let mut nodes = pose_nodes();
    let before = nodes.clone();
    let posed = pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &anchor(), [true, true], &t).unwrap();
    let m = posed.moved;
    // The neck lands on the pivot under and behind the level eye.
    let neck = m.point(before[NECK].position);
    assert!(near(neck, [1.0, 2.0 - t.eye_forward, 0.62 - t.eye_above], 1e-5), "{neck:?}");
    // The unit's forward (+x) now points along the heading (+y).
    assert!(near(m.vector([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0], 1e-6));
    // The legs keep the unit's pose relative to the neck and draw.
    let ankle = nodes[L_ANKLE].position;
    assert!(near(ankle, [neck[0] - 0.03, neck[1], neck[2] - 0.52], 1e-5), "{ankle:?}");
    for i in [PELVIS, SPINE1, L_ANKLE] {
        assert_eq!(nodes[i].scale, 1.0, "node {i} draws");
        assert!(near(nodes[i].position, m.point(before[i].position), 1e-5), "node {i} moved rigidly");
    }
}

/// The collar of [`skin`]: the vertices the chest shares with the neck
/// and the head, where they meet, in the unit's pose.
fn collar_point() -> V {
    let v = skin();
    let shared = SKELETON.len();
    let (a, b) = (v[shared].0, v[shared + 2].0);
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0]
}

#[test]
fn the_collar_is_the_middle_of_the_seam_the_neck_shares_with_the_chest() {
    let rig = rig();
    let (node, local) = rig.collar.unwrap();
    assert_eq!(usize::from(node), SPINE1, "the seam hangs on the chest");
    let spine1 = SKELETON[SPINE1].2;
    let c = collar_point();
    assert!(near(local, [c[0] - spine1[0], c[1] - spine1[1], c[2] - spine1[2]], 1e-6), "in the chest's rest frame: {local:?}");
    // No vertex shared by the neck and the torso: no collar.
    let lone = rig_with(vec![(SKELETON[HEAD].2, [HEAD as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0])]);
    assert_eq!(lone.collar, None);
}

#[test]
fn the_head_folds_onto_the_collar_and_the_ik_arms_onto_their_shoulders() {
    let rig = rig();
    let mut nodes = pose_nodes();
    let before = nodes.clone();
    let m = pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &anchor(), [true, true], &still()).unwrap().moved;
    let on = |i: usize, at: V, what: &str| {
        let n = nodes[i];
        assert_eq!((n.scale, n.forward, n.left, n.up), (0.0, [0.0; 3], [0.0; 3], [0.0; 3]), "node {i} has no axes");
        assert!(near(n.position, at, 1e-5), "node {i} on {what}: {:?}", n.position);
    };
    let folded = |i: usize, onto: usize| on(i, m.point(before[onto].position), "its joint");
    // The head, its mandible and the neck: on the collar, so the neck's
    // skin closes over the opening.
    for i in [NECK, HEAD, MANDIBLE] {
        on(i, m.point(collar_point()), "the collar");
    }
    // A rig with no collar folds them onto the neck joint.
    let bare = rig_with(SKELETON.iter().enumerate().map(|(i, (_, _, p))| (*p, [i as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0])).collect());
    let mut bare_nodes = pose_nodes();
    let bm = pose(&mut bare_nodes, &bare, [1.0, 0.0, 0.0], &anchor(), [true, true], &still()).unwrap().moved;
    assert!(near(bare_nodes[HEAD].position, bm.point(before[NECK].position), 1e-5));
    // Each arm, fingers and unnamed nodes too: on its shoulder.
    for i in [R_UPPERARM, R_UPPERARM + 1, R_FINGER] {
        folded(i, R_UPPERARM);
    }
    for i in [L_UPPERARM, L_UNNAMED] {
        folded(i, L_UPPERARM);
    }
}

#[test]
fn skin_shared_with_a_folded_node_tapers_to_its_joint_with_no_spike() {
    let rig = rig();
    let mut nodes = pose_nodes();
    let rest = drawn(&rig, &pose_nodes());
    let m = pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &anchor(), [true, true], &still()).unwrap().moved;
    let now = drawn(&rig, &nodes);
    // The three half-and-half vertices follow the skin list's per-node ones.
    let shared = SKELETON.len();
    for (k, joint) in [(0, None), (1, Some(R_UPPERARM)), (2, None)] {
        let rigid = m.point(rest[shared + k]);
        // The neck's and the head's fold point is the collar.
        let joint = m.point(joint.map_or(collar_point(), |j| SKELETON[j].2));
        let moved = length(sub(now[shared + k], rigid));
        assert!(moved <= length(sub(rigid, joint)) * 0.5 + 1e-5, "vertex {k} moved {moved}, past halfway to its joint");
    }
}

#[test]
fn an_arm_the_ik_does_not_draw_is_the_bodys() {
    let rig = rig();
    let mut nodes = pose_nodes();
    pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &anchor(), [true, false], &still()).unwrap();
    assert_eq!((nodes[R_UPPERARM].scale, nodes[L_UPPERARM].scale, nodes[L_UNNAMED].scale), (0.0, 1.0, 1.0), "right folded, left drawn");
}

/// The near clip: the body stays where the pivot hangs it, and the cells
/// (one triangle each) with a vertex within `near_eye` of the eye are not
/// drawn, the rest are. A folded part, one with no cells and one that
/// loses none are not listed. `vr.body` counts what it cut, and its
/// `nearest_drawn` is never within `near_eye`.
#[test]
fn the_near_clip_cuts_the_triangles_that_reach_the_eye_and_moves_nothing() {
    // The neck on the eye: the clavicles' vertices are 3 cm from it.
    let t = OwnBody { eye_above: 0.0, eye_forward: 0.0, ..still() };
    let mut rig = rig_with_parts();
    let inverse: Vec<NodeMatrix> = SKELETON.iter().map(|(_, _, p)| at([-p[0], -p[1], -p[2]])).collect();
    let one = |i: usize| -> (V, [u16; 4], [f32; 4]) {
        let p = SKELETON[i].2;
        ([p[0] + 0.01, p[1], p[2]], [i as u16, u16::MAX, u16::MAX, u16::MAX], [1.0, 0.0, 0.0, 0.0])
    };
    for _ in 0..2 {
        rig.add_section_skin(&inverse, (0..SKELETON.len()).map(one));
    }
    let c = |a: usize, b: usize, d: usize| [a as u16, b as u16, d as u16];
    // The collar's (the chest and both clavicles), the leg's, the spine's.
    rig.set_cells(0, 0, vec![c(SPINE1, 6, 10), c(13, 14, L_ANKLE), c(PELVIS, 1, SPINE1)]);
    // The helmet folds: never clipped.
    rig.set_cells(1, 0, vec![c(HEAD, MANDIBLE, HEAD)]);
    let mut nodes = pose_nodes();
    let before = nodes.clone();
    let posed = pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &anchor(), [true, true], &t).unwrap();
    assert!(near(posed.moved.point(before[NECK].position), posed.pivot, 1e-6), "nothing lowered");
    assert!(near(posed.pivot, anchor().head.position, 1e-6));
    let eye = anchor().head.position;
    let clips = rig.near_clip(&nodes, eye, t.near_eye);
    assert_eq!(clips, vec![Clip { section: 0, part: 0, count: 3, visible: vec![1, 2], clipped: 1 }]);
    // Far enough, nothing is cut.
    assert_eq!(rig.near_clip(&nodes, eye, 0.01), Vec::new());
    let mut r = Report::default();
    describe(&mut r, &rig, &pose_nodes(), &nodes, &anchor().head, anchor().heading, t.near_eye, &clips);
    assert_eq!((r.clipped, r.parts[0].clipped, r.parts[1].clipped), (1, 1, 0));
    assert!(r.nearest_drawn.is_some_and(|n| n >= t.near_eye), "{:?}", r.nearest_drawn);
}

/// Skin standing above the head node in the rest pose rises beside the
/// head, above the eye: the loader drops it with the head. A part's
/// skin is what its triangles draw once its cells are set.
#[test]
fn skin_above_the_head_node_rises_and_a_parts_skin_is_what_it_draws() {
    let mut rig = rig_with_parts();
    assert_eq!(rig.ceiling, Some(SKELETON[HEAD].2[2]));
    assert!(rig.rises([5.0, 5.1, 0.59]));
    assert!(!rig.rises([5.0, 5.1, 0.57]));
    assert!(!BodyRig::default().rises([0.0, 0.0, 9.0]), "no head node, no ceiling");
    let inverse: Vec<NodeMatrix> = SKELETON.iter().map(|(_, _, p)| at([-p[0], -p[1], -p[2]])).collect();
    let one = |i: usize| -> (V, [u16; 4], [f32; 4]) {
        let p = SKELETON[i].2;
        ([p[0] + 0.01, p[1], p[2]], [i as u16, u16::MAX, u16::MAX, u16::MAX], [1.0, 0.0, 0.0, 0.0])
    };
    rig.add_section_skin(&inverse, (0..SKELETON.len()).map(one));
    // The torso and leg part draws only the pelvis, thigh and calf.
    rig.set_cells(0, 0, vec![[PELVIS as u16, 13, 14]]);
    let part = &rig.parts[0];
    assert_eq!(part.skin.len(), 3);
    for (v, node) in part.skin.iter().zip([PELVIS, 13, 14]) {
        assert_eq!(v.influences[0].0, node as u16);
    }
    // Cells naming no skin leave the part's own.
    rig.set_cells(0, 1, Vec::new());
    assert_eq!(rig.parts[2].skin.len(), 3);
}

/// The tuning's `torso_back` hangs the whole body that far behind the
/// neck pivot along the heading and `torso_down` that far below it,
/// turned only by the body's yaw; 0 and 0 leave the neck on the pivot.
#[test]
fn torso_back_and_down_hang_the_body_behind_and_below_the_pivot() {
    let rig = rig();
    let a = anchor();
    let neck = SKELETON[NECK].2;
    for (back, down) in [(0.0, 0.0), (0.03, 0.0), (0.0, 0.02), (0.04, -0.01)] {
        let t = OwnBody { torso_back: back, torso_down: down, ..still() };
        let mut nodes = pose_nodes();
        let posed = pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &a, [true, true], &t).unwrap();
        // The heading is +y.
        let want = [posed.pivot[0], posed.pivot[1] - back, posed.pivot[2] - down];
        assert!(near(posed.moved.point(neck), want, 1e-5), "{back} {down}: {:?} {want:?}", posed.moved.point(neck));
        assert!(near(posed.moved.up, [0.0, 0.0, 1.0], 1e-6), "upright");
    }
}

/// Each part's `why`: none drawn, folded, the walk's own reason for the
/// part or its record, a record walked with no item, or no record.
#[test]
fn a_part_not_drawn_says_why() {
    let why = DrawWhy {
        sections: vec![(17, None), (19, Some("record fade byte is 0".into()))],
        parts: vec![((17, 2), "the part's kind is 0 or 5".into())],
        records: (12, 12),
    };
    assert_eq!(part_why(17, 0, true, false, &why), None);
    assert!(part_why(17, 1, false, true, &why).unwrap().starts_with("folded"));
    assert_eq!(part_why(17, 2, false, false, &why).as_deref(), Some("the part's kind is 0 or 5"));
    assert_eq!(part_why(17, 3, false, false, &why).as_deref(), Some("its record was walked and made no item of it"));
    assert!(part_why(19, 0, false, false, &why).unwrap().contains("record fade byte is 0"));
    assert!(part_why(4, 0, false, false, &why).unwrap().starts_with("its section has no record"));
    let capped = DrawWhy { records: (40, 32), ..why };
    assert!(part_why(4, 0, false, false, &capped).unwrap().contains("wrote 40 records and 32 are read"));
}

/// The shoulder sockets are each side's upper arm as posed: the
/// clavicle is the torso's, and the socket hangs with the body's
/// `torso_back`.
#[test]
fn the_shoulder_sockets_are_the_upper_arms_where_the_body_hangs() {
    let rig = rig();
    let unit = pose_nodes();
    assert_eq!(rig.shoulders(&unit), [Some(SKELETON[R_UPPERARM].2), Some(SKELETON[L_UPPERARM].2)]);
    let mut nodes = pose_nodes();
    let t = OwnBody { torso_back: 0.1, torso_down: 0.0, ..still() };
    let posed = pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &anchor(), [true, true], &t).unwrap();
    let [r, l] = rig.shoulders(&nodes);
    assert!(near(r.unwrap(), posed.moved.point(SKELETON[R_UPPERARM].2), 1e-5));
    assert!(near(l.unwrap(), posed.moved.point(SKELETON[L_UPPERARM].2), 1e-5));
    let bare = BodyRig::new(&[Some("pelvis"), Some("neck")], &[-1, 0], &[NodeMatrix::IDENTITY; 2], []);
    assert_eq!(bare.shoulders(&[NodeMatrix::IDENTITY; 2]), [None, None]);
}

#[test]
fn follow_height_zero_keeps_the_body_on_the_sims_feet() {
    // A body with no skin near the eye: only the ankle's vertex.
    let rig = rig_with(vec![(SKELETON[L_ANKLE].2, [L_ANKLE as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0])]);
    let t = OwnBody { follow_height: 0.0, ..still() };
    let mut nodes = pose_nodes();
    let before = nodes.clone();
    let posed = pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &anchor(), [true, true], &t).unwrap();
    assert!((posed.moved.point(before[L_ANKLE].position)[2] - before[L_ANKLE].position[2]).abs() < 1e-6, "the foot keeps its height");
}

#[test]
fn a_body_with_no_neck_or_head_or_another_node_count_is_left_alone() {
    let mut nodes = vec![at([0.0; 3]); 2];
    let before = nodes.clone();
    let rig = BodyRig::new(&[Some("pelvis"), Some("l_thigh")], &[-1, 0], &[NodeMatrix::IDENTITY; 2], []);
    assert_eq!(pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &anchor(), [true, true], &still()), Err(NotPosed::NoNeck));
    assert_eq!(nodes, before);
    let mut nodes = vec![at([0.0; 3]); 3];
    assert_eq!(pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &anchor(), [true, true], &still()), Err(NotPosed::NoNeck));
}

#[test]
fn the_report_names_each_nodes_part_fold_and_positions_and_bounds_the_skin() {
    let rig = rig();
    let unit = pose_nodes();
    let mut nodes = unit.clone();
    let a = anchor();
    pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &a, [true, true], &still()).unwrap();
    let mut r = Report { outcome: "drawn", ..Report::default() };
    describe(&mut r, &rig, &unit, &nodes, &a.head, a.heading, still().near_eye, &[]);
    assert_eq!(r.nodes.len(), SKELETON.len());
    assert_eq!((r.nodes[HEAD].part, r.nodes[HEAD].folded), (Some(BodyPart::Head), true));
    assert_eq!((r.nodes[PELVIS].part, r.nodes[PELVIS].folded, r.nodes[PELVIS].parent), (Some(BodyPart::Torso), false, None));
    assert_eq!((r.nodes[L_ANKLE].unit, r.nodes[L_ANKLE].drawn), (unit[L_ANKLE].position, nodes[L_ANKLE].position));
    let (lo, hi) = (r.skin_min.unwrap(), r.skin_max.unwrap());
    assert_eq!(r.skin_count, rig.skin.len());
    // The skin hangs below the eye, the ankle's vertex lowest.
    assert!(hi[2] < 0.0 && lo[2] < -0.5, "{lo:?} {hi:?}");
    let low = drawn(&rig, &nodes).iter().map(|p| p[2] - a.head.position[2]).fold(f32::INFINITY, f32::min);
    assert!((lo[2] - low).abs() < 1e-6);
    // Published, then the walk's draw added, read back whole.
    publish(r.clone());
    publish_draw(vec![(3, 1)], Some(true), &DrawWhy::default());
    let back = report().unwrap();
    assert_eq!((back.drawn_parts, back.instance_posed, back.nodes), (vec![(3, 1)], Some(true), r.nodes.clone()));
    // The loader's state rides on the report, and the next extract for the
    // same model keeps it until the draw publishes a newer one; another
    // model's extract drops it.
    let load = ModelLoad { asked: true, tried: true, sends: 1, worker: true, phase: "lane".into(), ..ModelLoad::default() };
    publish(Report { model: Some(0xe000_0002), ..r.clone() });
    assert_eq!(report_model(), Some(0xe000_0002));
    publish_load(Some(load.clone()));
    publish(Report { model: Some(0xe000_0002), ..r.clone() });
    assert_eq!(report().unwrap().load, Some(load));
    publish(Report { model: Some(0xe000_0003), ..r });
    assert_eq!(report().unwrap().load, None);
}

/// The rig of [`SKELETON`] with three parts in two sections: a torso and
/// leg part (pelvis, thigh, calf, ankle), a helmet rigid on the head, and
/// the right arm (upper arm, forearm, finger).
fn rig_with_parts() -> BodyRig {
    let mut rig = rig();
    let inverse: Vec<NodeMatrix> = SKELETON.iter().map(|(_, _, p)| at([-p[0], -p[1], -p[2]])).collect();
    let one = |i: usize| -> (V, [u16; 4], [f32; 4]) {
        let p = SKELETON[i].2;
        ([p[0] + 0.01, p[1], p[2]], [i as u16, u16::MAX, u16::MAX, u16::MAX], [1.0, 0.0, 0.0, 0.0])
    };
    rig.sections = vec!["body/base/4".into(), "helmet/base/4;helmet/base/5".into()];
    rig.add_part(&inverse, 0, 0, [PELVIS, SPINE1, 13, 14, L_ANKLE].map(one));
    rig.add_part(&inverse, 1, 0, [HEAD, MANDIBLE].map(one));
    rig.add_part(&inverse, 0, 1, [R_UPPERARM, 8, R_FINGER].map(one));
    rig
}

#[test]
fn the_parts_wholly_on_folded_nodes_are_the_helmet_and_the_arms_the_ik_draws() {
    let rig = rig_with_parts();
    let mut nodes = pose_nodes();
    pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &anchor(), [true, true], &still()).unwrap();
    assert_eq!(rig.folded_parts(&nodes), vec![(1, 0), (0, 1)], "the helmet and the right arm");
    // With the right arm not drawn by the IK, only the helmet folds.
    let mut nodes = pose_nodes();
    pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &anchor(), [false, true], &still()).unwrap();
    assert_eq!(rig.folded_parts(&nodes), vec![(1, 0)]);
    // A part with no skin read is never folded.
    let mut empty = rig.clone();
    empty.add_part(&[], 2, 0, []);
    assert!(!empty.folded_parts(&nodes).contains(&(2, 0)));
    // A part mostly on the chest draws, its arm vertex tapering to the
    // shoulder; a strap mostly on the arms folds with them.
    let inverse: Vec<NodeMatrix> = SKELETON.iter().map(|(_, _, p)| at([-p[0], -p[1], -p[2]])).collect();
    let v = |i: usize, j: usize, w: f32| -> (V, [u16; 4], [f32; 4]) {
        (SKELETON[i].2, [i as u16, j as u16, u16::MAX, u16::MAX], [w, 1.0 - w, 0.0, 0.0])
    };
    let mut mixed = rig_with_parts();
    mixed.add_part(&inverse, 3, 0, [v(SPINE1, SPINE1, 1.0), v(SPINE1, SPINE1, 1.0), v(PELVIS, PELVIS, 1.0), v(R_UPPERARM, R_UPPERARM, 1.0)]);
    mixed.add_part(&inverse, 3, 1, [v(R_UPPERARM, SPINE1, 0.8), v(R_UPPERARM, SPINE1, 0.6)]);
    let mut nodes = pose_nodes();
    pose(&mut nodes, &mixed, [1.0, 0.0, 0.0], &anchor(), [true, true], &still()).unwrap();
    let folded = mixed.folded_parts(&nodes);
    assert!(!folded.contains(&(3, 0)) && folded.contains(&(3, 1)), "{folded:?}");
    // A chest-weighted part of a section only the head region uses (the
    // Elite's collar ring) folds; one the body region shares draws.
    mixed.sections = vec![String::new(), String::new(), String::new(), "head/base/0;helmet/base/0".into()];
    assert!(mixed.folded_parts(&nodes).contains(&(3, 0)));
    mixed.sections[3] = "head/base/0;body/base/0".into();
    assert!(!mixed.folded_parts(&nodes).contains(&(3, 0)));
}

#[test]
fn a_part_keeps_its_own_skin_and_drops_influences_naming_no_node() {
    let rig = rig_with_parts();
    assert_eq!(rig.parts.iter().map(|p| (p.section, p.part, p.skin.len())).collect::<Vec<_>>(), vec![(0, 0, 5), (1, 0, 2), (0, 1, 3)]);
    // The `u16::MAX` influences named no node and were dropped.
    assert!(rig.parts.iter().flat_map(|p| &p.skin).all(|v| v.count == 1 && v.influences[0].1 == 1.0));
    let mut r = rig.clone();
    r.add_part(&[NodeMatrix::IDENTITY], 3, 0, [([0.0; 3], [u16::MAX; 4], [0.0; 4])]);
    assert!(r.parts.last().unwrap().skin.is_empty(), "a vertex with no node is no skin");
}

/// Each part's bounds are in eye space: along the headset's forward, left
/// and up. The headset looks along +y from (1, 2, 0.62) and the body stands
/// under it facing +y, so the legs lie below the eye (up negative) and the
/// part's region and permutation are its section's first use.
#[test]
fn the_report_names_each_parts_region_and_bounds_it_in_eye_space() {
    let rig = rig_with_parts();
    let unit = pose_nodes();
    let mut nodes = unit.clone();
    let a = anchor();
    pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &a, [true, true], &still()).unwrap();
    let mut r = Report { outcome: "drawn", ..Report::default() };
    describe(&mut r, &rig, &unit, &nodes, &a.head, a.heading, still().near_eye, &[]);
    let legs = &r.parts[0];
    assert_eq!((legs.region.as_str(), legs.permutation.as_str(), legs.folded, legs.drawn, legs.vertices), ("body", "base", false, false, 5));
    let (lo, hi) = (legs.eye_min.unwrap(), legs.eye_max.unwrap());
    assert!(hi[2] < 0.0 && lo[2] < -0.5, "below the eye: {lo:?} {hi:?}");
    // In eye space: the ankle's vertex, lowest, against the world bound.
    let p = super::skin_points(&rig.parts[0].skin, &nodes);
    let low = p.iter().map(|q| q[2] - a.head.position[2]).fold(f32::INFINITY, f32::min);
    assert!((lo[2] - low).abs() < 1e-6);
    // The vertices 1 cm in front of their nodes along the unit's +x turn
    // with the body to the heading +y: the eye's forward.
    let ahead = p.iter().map(|q| q[1] - a.head.position[1]);
    let (f_lo, f_hi) = ahead.fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), x| (l.min(x), h.max(x)));
    assert!((lo[0] - f_lo).abs() < 1e-6 && (hi[0] - f_hi).abs() < 1e-6, "forward is world +y: {lo:?} {hi:?}");
    let helmet = &r.parts[1];
    assert_eq!((helmet.region.as_str(), helmet.permutation.as_str(), helmet.folded), ("helmet", "base", true));
    assert!(r.parts[2].folded, "the right arm");
    // The walk's draw marks the parts it drew.
    publish(r);
    publish_draw(vec![(0, 0)], Some(true), &DrawWhy::default());
    let back = report().unwrap();
    assert_eq!(back.parts.iter().map(|p| p.drawn).collect::<Vec<_>>(), vec![true, false, false]);
}

/// A neck skinned to the neck alone, as the Chief's is, shares no vertex
/// with the chest: the collar comes from the mesh's seam, the torso-side
/// vertices of the triangles that join the neck to the chest.
#[test]
fn a_neck_with_no_shared_skin_takes_its_collar_from_the_seam() {
    let one = |i: usize, dz: f32| -> (V, [u16; 4], [f32; 4]) {
        let p = SKELETON[i].2;
        ([p[0], p[1], p[2] + dz], [i as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0])
    };
    let mut rig = rig_with(vec![one(NECK, 0.01), one(SPINE1, 0.0), one(PELVIS, 0.0)]);
    assert_eq!(rig.collar, None, "no vertex is shared");
    assert!(rig.on_head([NECK as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]) && !rig.on_head([SPINE1 as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]));
    let inverse: Vec<NodeMatrix> = SKELETON.iter().map(|(_, _, p)| at([-p[0], -p[1], -p[2]])).collect();
    let neck = SKELETON[NECK].2;
    let ring = [[neck[0] + 0.02, neck[1], neck[2] - 0.01], [neck[0] - 0.02, neck[1], neck[2] - 0.01]];
    rig.seam_collar(&inverse, ring.map(|p| (p, [SPINE1 as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0])));
    let (node, local) = rig.collar.unwrap();
    let spine1 = SKELETON[SPINE1].2;
    assert_eq!(usize::from(node), SPINE1);
    assert!(near(local, [neck[0] - spine1[0], neck[1] - spine1[1], neck[2] - 0.01 - spine1[2]], 1e-6), "{local:?}");
    // An empty seam leaves the collar alone.
    let before = rig.collar;
    rig.seam_collar(&inverse, []);
    assert_eq!(rig.collar, before);
}

/// A vertex more than half on the head and neck is dropped with its
/// triangles; outside an arm's own part, its weight on the arms counts
/// too, so a chest strap's vertex on a folded arm is dropped but the arm
/// part the IK leaves to the third-person arm keeps its own. Exactly half
/// draws, and an influence naming no node weighs nothing.
#[test]
fn a_vertex_mostly_on_the_head_neck_or_arms_outside_an_arm_part_is_dropped() {
    let rig = rig_with_parts();
    let none = u16::MAX;
    let n = |a: usize, b: usize, c: usize| [a as u16, b as u16, c as u16, none];
    assert!(rig.drops(n(HEAD, 0, 0), [1.0, 0.0, 0.0, 0.0], false));
    assert!(rig.drops(n(MANDIBLE, 0, 0), [1.0, 0.0, 0.0, 0.0], true), "under the head, in an arm part too");
    assert!(!rig.drops(n(SPINE1, NECK, 0), [0.5, 0.5, 0.0, 0.0], false), "exactly half draws");
    assert!(rig.drops(n(SPINE1, NECK, 0), [0.4, 0.6, 0.0, 0.0], false));
    assert!(rig.drops(n(R_UPPERARM, 0, 0), [1.0, 0.0, 0.0, 0.0], false), "an arm's vertex in a chest part");
    assert!(!rig.drops(n(R_UPPERARM, 0, 0), [1.0, 0.0, 0.0, 0.0], true), "in its own arm part");
    assert!(rig.drops(n(SPINE1, R_UPPERARM, NECK), [0.4, 0.3, 0.3, 0.0], false), "the arm and neck together");
    assert!(!rig.drops(n(SPINE1, R_UPPERARM, NECK), [0.4, 0.3, 0.3, 0.0], true));
    assert!(!rig.drops([99, SPINE1 as u16, none, none], [0.9, 0.1, 0.0, 0.0], false), "no node, no weight");
    assert!(!rig.drops([none; 4], [0.0; 4], false), "a vertex on no node");
    // The arm part is the right arm's; the body and the helmet are not.
    assert!(rig.arm_part(0, 1));
    assert!(!rig.arm_part(0, 0) && !rig.arm_part(1, 0) && !rig.arm_part(5, 0));
}

/// Only vertices that draw are the nearest: the head's skin, folded onto
/// the neck joint (this skin shares none with the chest, so no collar),
/// sits within `near_eye` of the eye, and neither the pose's `nearest`
/// nor `vr.body`'s `nearest_drawn` is it.
#[test]
fn the_skin_of_folded_nodes_is_not_the_nearest_drawn() {
    let one = |i: usize| -> (V, [u16; 4], [f32; 4]) { (SKELETON[i].2, [i as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]) };
    let rig = rig_with(vec![one(PELVIS), one(L_ANKLE), one(HEAD)]);
    assert_eq!(rig.collar, None);
    let t = OwnBody { eye_above: 0.03, eye_forward: 0.0, ..still() };
    let mut nodes = pose_nodes();
    let posed = pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &anchor(), [true, true], &t).unwrap();
    assert!(posed.nearest > t.near_eye);
    let eye = anchor().head.position;
    assert!(length(sub(nodes[HEAD].position, eye)) < t.near_eye, "the folded head is near the eye");
    let mut with_parts = rig.clone();
    let inverse: Vec<NodeMatrix> = SKELETON.iter().map(|(_, _, p)| at([-p[0], -p[1], -p[2]])).collect();
    with_parts.add_part(&inverse, 0, 0, [one(PELVIS), one(L_ANKLE), one(HEAD)]);
    with_parts.sections = vec!["body/base/4".into()];
    let mut report = Report::default();
    describe(&mut report, &with_parts, &pose_nodes(), &nodes, &anchor().head, anchor().heading, t.near_eye, &[]);
    assert!((report.nearest_drawn.unwrap() - posed.nearest).abs() < 1e-5, "{:?} {}", report.nearest_drawn, posed.nearest);
    assert_eq!(report.parts[0].vertices, 2, "the head's vertex is not drawn");
}

/// The headset at (1, 2, 0.62) facing +y, pitched `down` degrees.
fn looking_down(down: f32) -> BodyAnchor {
    let (s, c) = down.to_radians().sin_cos();
    let head = NodeMatrix { forward: [0.0, c, -s], left: [-1.0, 0.0, 0.0], up: [0.0, s, c], ..at([1.0, 2.0, 0.62]) };
    BodyAnchor { head, heading: [0.0, 1.0, 0.0] }
}

/// The head turns on the neck: the pivot is the eye less the eye's offset
/// (forward, up) turned with the head, so looking down carries the eye
/// forward and down from it. The body hangs its neck from the pivot,
/// upright and turned to the heading alone, at every pitch; the pivot is
/// always behind the eye along the view.
#[test]
fn the_body_hangs_upright_from_the_neck_the_head_pivots_on() {
    // A skin far below the eye.
    let rig = rig_with(vec![(SKELETON[L_ANKLE].2, [L_ANKLE as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0])]);
    let t = still().with_eye([0.03, 0.036]);
    let mut previous: Option<V> = None;
    for down in [0.0f32, 60.0, 80.0] {
        let a = looking_down(down);
        let (s, c) = down.to_radians().sin_cos();
        let pivot = neck_pivot(&a.head, [0.03, 0.036]);
        let want = [1.0, 2.0 - 0.03 * c - 0.036 * s, 0.62 + 0.03 * s - 0.036 * c];
        assert!(near(pivot, want, 1e-6), "{down}: {pivot:?} {want:?}");
        let back = sub(pivot, a.head.position);
        assert!(dot(back, a.head.forward) < 0.0, "{down}: the pivot is behind the eye along the view");
        let mut nodes = pose_nodes();
        let before = nodes.clone();
        let posed = pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &a, [true, true], &t).unwrap();
        assert!(near(posed.pivot, pivot, 1e-6));
        assert!(near(posed.moved.point(before[NECK].position), pivot, 1e-5), "{down}: the neck on the pivot");
        assert!(near(posed.moved.up, [0.0, 0.0, 1.0], 1e-6) && near(posed.moved.forward, [0.0, 1.0, 0.0], 1e-6), "{down}: upright, facing the heading");
        // Looking further down, the eye drops about the pivot: the pivot
        // rises relative to the eye, and from 0 the eye moves forward.
        if let Some(p) = previous {
            assert!(back[2] > p[2] && back[1] < -0.03, "{down}: {back:?} after {p:?}");
        }
        previous = Some(back);
    }
}

/// The eye's offset from the neck node comes from the unit's first-person
/// camera, its standing camera height over the origin on the vertical
/// axis: up, that height over the neck node; forward, the axis ahead of
/// the neck node (none here: the skeleton stands at +x 5). A camera not
/// above the neck, or none, gives the tuning's.
#[test]
fn the_eye_sits_at_the_units_camera_height_over_the_neck() {
    let rig = rig();
    assert!(near(rig.neck_rest.unwrap(), SKELETON[NECK].2, 1e-6));
    let t = still();
    let [forward, up] = eye_from_neck(&rig, Some(0.64), &t);
    assert!(forward == 0.0 && (up - 0.09).abs() < 1e-5, "{forward} {up}");
    assert_eq!(eye_from_neck(&rig, Some(0.5), &t), [t.eye_forward, t.eye_above]);
    assert_eq!(eye_from_neck(&rig, None, &t), [t.eye_forward, t.eye_above]);
    // A neck behind the origin's axis puts the eye ahead of it.
    let mut behind = rig.clone();
    behind.neck_rest = Some([-0.02, 0.0, 0.55]);
    let [forward, _] = behind.eye_from_camera(0.64).unwrap();
    assert!((forward - 0.02).abs() < 1e-6);
}

fn one_of(i: usize) -> (V, [u16; 4], [f32; 4]) {
    (SKELETON[i].2, [i as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0])
}

/// `vr.body` reports the pivot and the sternum in eye space: the pivot
/// behind and below a level eye, and the sternum the drawn torso vertex
/// farthest along the heading above mid-torso (not the pelvis's, below
/// it), with the angle from the view to it.
#[test]
fn the_report_gives_the_pivot_and_the_sternum_in_eye_space() {
    let neck = SKELETON[NECK].2;
    let chest = ([neck[0] + 0.04, neck[1], neck[2] - 0.06], [SPINE1 as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    let belly = ([neck[0] + 0.06, neck[1], SKELETON[PELVIS].2[2]], [PELVIS as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    let vertices = vec![one_of(PELVIS), one_of(L_ANKLE), chest, belly, one_of(SPINE1)];
    let mut rig = rig_with(vertices.clone());
    let t = still().with_eye([0.03, 0.036]);
    let inverse: Vec<NodeMatrix> = SKELETON.iter().map(|(_, _, p)| at([-p[0], -p[1], -p[2]])).collect();
    rig.add_part(&inverse, 0, 0, vertices);
    rig.sections = vec!["body/base/4".into()];
    for down in [0.0f32, 80.0] {
        let a = looking_down(down);
        let mut nodes = pose_nodes();
        let posed = pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &a, [true, true], &t).unwrap();
        let mut r = Report { neck_pivot: Some(posed.pivot), ..Report::default() };
        describe(&mut r, &rig, &pose_nodes(), &nodes, &a.head, a.heading, still().near_eye, &[]);
        let p = r.neck_pivot_eye.unwrap();
        assert!(near(p, [-0.03, 0.0, -0.036], 1e-5), "{down}: the pivot in eye space {p:?}");
        // The chest vertex, 4 cm ahead of the neck, not the belly's 6 cm
        // (below mid-torso).
        let m = posed.moved;
        let want = m.point(chest.0);
        let e = a.head;
        let d = sub(want, e.position);
        let in_eye = [dot(d, e.forward), dot(d, e.left), dot(d, e.up)];
        assert!(near(r.sternum_eye.unwrap(), in_eye, 1e-5), "{down}: {:?} {in_eye:?}", r.sternum_eye);
        let angle = (in_eye[0] / length(in_eye)).acos().to_degrees();
        assert!((r.sternum_angle.unwrap() - angle).abs() < 1e-3);
    }
}

#[test]
fn the_sternum_and_the_nearest_vertex_are_of_the_level_of_detail_the_draw_draws() {
    // Each level is a whole body: the coarse level's chest stands 10 cm
    // ahead of the neck, the drawn (finest) level's 4 cm. The world draw
    // draws only the finest level every region has (`finest_lod`).
    let neck = SKELETON[NECK].2;
    let chest = |ahead: f32| ([neck[0] + ahead, neck[1], neck[2] - 0.06], [SPINE1 as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    let mut rig = rig_with(vec![one_of(PELVIS), one_of(L_ANKLE), chest(0.10), chest(0.04)]);
    let inverse: Vec<NodeMatrix> = SKELETON.iter().map(|(_, _, p)| at([-p[0], -p[1], -p[2]])).collect();
    rig.add_part(&inverse, 0, 0, vec![chest(0.10)]);
    rig.add_part(&inverse, 1, 0, vec![chest(0.04)]);
    rig.sections = vec!["body/base/0".into(), "body/base/4;body/base/5".into()];
    assert!(!rig.drawn_section(0) && rig.drawn_section(1));
    let a = looking_down(80.0);
    let mut nodes = pose_nodes();
    let posed = pose(&mut nodes, &rig, [1.0, 0.0, 0.0], &a, [true, true], &still()).unwrap();
    let mut r = Report::default();
    describe(&mut r, &rig, &pose_nodes(), &nodes, &a.head, a.heading, 0.0, &[]);
    let e = a.head;
    let d = sub(posed.moved.point(chest(0.04).0), e.position);
    let in_eye = [dot(d, e.forward), dot(d, e.left), dot(d, e.up)];
    assert!(near(r.sternum_eye.unwrap(), in_eye, 1e-5), "the drawn level's chest: {:?} {in_eye:?}", r.sternum_eye);
    assert!((r.nearest_drawn.unwrap() - length(d)).abs() < 1e-5, "the drawn level's chest is the nearest: {:?} {}", r.nearest_drawn, length(d));
    // A region with no finer level holds the draw to the coarser level
    // all regions share; with no label read every section draws.
    rig.sections.push("helmet/base/0;helmet/base/4".into());
    assert!(rig.drawn_section(1) && rig.drawn_section(2) && !rig.drawn_section(0));
    rig.sections[2] = "helmet/base/0".into();
    assert!(rig.drawn_section(0) && rig.drawn_section(2) && !rig.drawn_section(1));
    rig.sections.clear();
    assert!(rig.drawn_section(0) && rig.drawn_section(1));
}

/// [`rig_with_parts`] with each section's skin and cells set: the body
/// part's three triangles (chest, leg, belt), and the arm part's one.
fn rig_with_cells() -> BodyRig {
    let mut rig = rig_with_parts();
    let inverse: Vec<NodeMatrix> = SKELETON.iter().map(|(_, _, p)| at([-p[0], -p[1], -p[2]])).collect();
    let one = |i: usize| -> (V, [u16; 4], [f32; 4]) {
        let p = SKELETON[i].2;
        ([p[0] + 0.01, p[1], p[2]], [i as u16, u16::MAX, u16::MAX, u16::MAX], [1.0, 0.0, 0.0, 0.0])
    };
    for _ in 0..2 {
        rig.add_section_skin(&inverse, (0..SKELETON.len()).map(one));
    }
    let c = |a: usize, b: usize, d: usize| [a as u16, b as u16, d as u16];
    rig.set_cells(0, 0, vec![c(SPINE1, 6, 10), c(13, 14, L_ANKLE), c(PELVIS, 1, SPINE1)]);
    rig.set_cells(0, 1, vec![c(R_UPPERARM, 8, R_FINGER)]);
    rig
}

/// `chest_cut` drops the cells all of whose vertices stand higher than it
/// under the neck pivot, and only those; 0 cuts nothing.
#[test]
fn the_chest_cut_drops_the_cells_wholly_above_its_height() {
    let rig = rig_with_cells();
    let nodes = pose_nodes();
    let far = [100.0, 100.0, 100.0];
    let clip = |t: &OwnBody, pivot: f32| rig.near_clip_cut(&nodes, far, 0.01, &Cut::of(t, Some(pivot)));
    assert_eq!(clip(&OwnBody::default(), 0.5), Vec::new(), "off by default");
    // Pivot 0.5, cut 0.1: nothing above 0.4 stays. The chest cell (0.46
    // to 0.54) goes; the belt cell reaches 0.33 and stays, as do the leg
    // and the arm part's cell, which reaches 0.36.
    let t = OwnBody { chest_cut: 0.1, ..OwnBody::default() };
    assert_eq!(clip(&t, 0.5), vec![Clip { section: 0, part: 0, count: 3, visible: vec![1, 2], clipped: 1 }]);
    // A big cut (above 0.2) leaves the leg's cell alone.
    let t = OwnBody { chest_cut: 0.3, ..OwnBody::default() };
    assert_eq!(
        clip(&t, 0.5),
        vec![Clip { section: 0, part: 0, count: 3, visible: vec![1], clipped: 2 }, Clip { section: 0, part: 1, count: 1, visible: vec![], clipped: 1 }]
    );
    assert_eq!(Cut::of(&t, None).above, None, "no pivot, no cut");
    assert!(Cut::of(&t, Some(0.5)).above.is_some_and(|a| (a - 0.2).abs() < 1e-6));
}

/// `draw_arms_tp: false` draws no cell of an arm part, and nothing else.
#[test]
fn no_third_person_arms_hides_the_arm_parts_alone() {
    let rig = rig_with_cells();
    let nodes = pose_nodes();
    let far = [100.0, 100.0, 100.0];
    assert!(rig.arm_part(0, 1));
    assert_eq!(rig.near_clip_cut(&nodes, far, 0.01, &Cut::of(&OwnBody::default(), Some(0.5))), Vec::new());
    let t = OwnBody { draw_arms_tp: false, ..OwnBody::default() };
    assert_eq!(
        rig.near_clip_cut(&nodes, far, 0.01, &Cut::of(&t, Some(0.5))),
        vec![Clip { section: 0, part: 1, count: 1, visible: vec![], clipped: 1 }]
    );
}

/// A closed shell with outward faces: from inside no face points at the
/// eye (the draw sees every one from its back), from outside the ones
/// turned to it do; a cell with a vertex not skinned does not count.
#[test]
fn facing_cells_tell_an_eye_inside_a_shell_from_one_outside() {
    let points = [Some([0.0, 0.0, 0.0]), Some([1.0, 0.0, 0.0]), Some([0.0, 1.0, 0.0]), Some([0.0, 0.0, 1.0]), None];
    // A tetrahedron, each face wound so (b - a) x (c - a) points out.
    let shell = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
    assert_eq!(facing_cells(&shell, &points, [0.1, 0.1, 0.1]), 0, "inside: all back faces");
    assert_eq!(facing_cells(&shell, &points, [-1.0, 0.2, 0.2]), 1, "outside the -x face: it alone");
    assert_eq!(facing_cells(&shell, &points, [1.0, 1.0, 1.0]), 1, "outside the slanted face");
    assert_eq!(facing_cells(&[[0, 2, 4]], &points, [0.0, 0.0, -1.0]), 0, "a vertex not skinned");
}
