//! Weight operations on tubes: `fixtures::cylinder(segments, rows, ...)`
//! has vertex `(ring, side)` at id `ring * segments + side`.

use crate::fixtures::{Caps, cylinder};
use crate::{
    Bind, BoneLine, Falloff, Mesh, MeshError, MeshOp, Poly, Skin, VertId, WeightBrush, WeightStroke, WeightsOn,
};

const SIDES: usize = 8;

/// A limb along +z, 10 long and 1 round, in ten rings.
fn limb() -> Mesh {
    cylinder(SIDES, 10, 0.5, 10.0, Caps::Fan)
}

fn line(node: u8, from: f32, to: f32) -> BoneLine {
    BoneLine { node, from: [0.0, 0.0, from], to: [0.0, 0.0, to] }
}

fn bind(bones: Vec<BoneLine>) -> MeshOp {
    MeshOp::BindWeights(Bind { bones, sharpness: 4.0, influences: 4, on: WeightsOn::All })
}

fn at(m: &Mesh, ring: usize, node: u8) -> u8 {
    m.skin(VertId((ring * SIDES) as u32)).unwrap().weight(node)
}

fn dab(node: u8, brush: WeightBrush, z: f32, radius: f32, strength: f32) -> WeightStroke {
    WeightStroke {
        node,
        brush,
        points: vec![[0.5, 0.0, z]],
        radius,
        strength,
        falloff: Falloff::Constant,
        rest: None,
        through: false,
        on: WeightsOn::All,
    }
}

fn whole(m: &Mesh) {
    for v in m.vert_ids() {
        let skin = m.skin(v).expect("weighted");
        assert_eq!(skin.total(), 255, "{v:?}: {skin:?}");
    }
}

#[test]
fn two_bones_meet_at_the_joint_and_hold_their_own_ends() {
    let mut m = limb();
    let moved = m.clone();
    m.apply(&bind(vec![line(3, 0.0, 5.0), line(7, 5.0, 10.0)])).unwrap();
    whole(&m);
    assert_eq!((at(&m, 1, 3), at(&m, 9, 7)), (255, 255));
    let joint = at(&m, 5, 3);
    assert!((90..=165).contains(&joint), "the joint is shared: {joint}");
    for ring in 1..9 {
        assert!(at(&m, ring, 3) >= at(&m, ring + 1, 3), "the first bone lets go along the limb");
    }
    for v in m.vert_ids() {
        assert_eq!(m.position(v), moved.position(v));
    }
}

/// Two limbs side by side, nearly touching: each follows the bone inside
/// it though the other's is about as near through the air.
#[test]
fn a_limb_beside_another_does_not_follow_it() {
    let mut m = limb();
    let count = m.id_marks().0;
    let other = limb();
    for v in other.vert_ids() {
        let [x, y, z] = other.position(v);
        m.add_vert([x + 1.02, y, z], None);
    }
    for f in other.face_ids() {
        let mut p: Poly = other.face_poly(f);
        p.verts.iter_mut().for_each(|v| v.0 += count);
        m.add_face(&p).unwrap();
    }
    let second = BoneLine { node: 2, from: [1.02, 0.0, 0.0], to: [1.02, 0.0, 10.0] };
    m.apply(&bind(vec![line(1, 0.0, 10.0), second])).unwrap();
    for v in m.vert_ids() {
        let own = if v.0 < count { 1 } else { 2 };
        assert_eq!(m.skin(v), Some(Skin::rigid(own)), "{v:?}");
    }
    // A brush over the gap paints the limb under it, unless told through.
    let mut stroke = dab(9, WeightBrush::Set, 5.0, 0.3, 1.0);
    let painted = |m: &Mesh| m.vert_ids().filter(|&v| m.skin(v).unwrap().weight(9) == 255).count();
    let mut one = m.clone();
    one.apply(&MeshOp::PaintWeights(stroke.clone())).unwrap();
    assert_eq!(painted(&one), 1);
    stroke.through = true;
    m.apply(&MeshOp::PaintWeights(stroke)).unwrap();
    assert_eq!(painted(&m), 2);
}

/// A piece with no bone behind any of its surface still follows one.
#[test]
fn a_loose_piece_follows_the_nearest_bone() {
    let mut m = crate::fixtures::grid(2, 2, 1.0);
    let above = BoneLine { node: 4, from: [0.0, 0.0, 3.0], to: [0.0, 0.0, 3.0] };
    m.apply(&bind(vec![above, BoneLine { node: 5, from: [0.0, 0.0, 9.0], to: [0.0, 0.0, 9.0] }])).unwrap();
    assert!(m.vert_ids().all(|v| m.skin(v) == Some(Skin::rigid(4))));
}

#[test]
fn painting_shares_out_the_rest() {
    let mut m = limb();
    let set = |weights: Vec<(u8, f32)>| MeshOp::SetWeights { weights, on: WeightsOn::All };
    m.apply(&set(vec![(1, 0.6), (2, 0.2), (3, 0.2)])).unwrap();
    m.apply(&MeshOp::PaintWeights(dab(1, WeightBrush::Set, 5.0, 0.2, 0.0))).unwrap();
    whole(&m);
    assert_eq!((at(&m, 5, 1), at(&m, 5, 2), at(&m, 5, 3)), (0, 128, 127));
    assert_eq!(at(&m, 4, 1), 153, "the next ring is outside the brush");
    m.apply(&MeshOp::PaintWeights(dab(8, WeightBrush::Add, 5.0, 0.2, 0.2))).unwrap();
    assert_eq!((at(&m, 5, 8), m.skin(VertId(40)).unwrap().total()), (51, 255));

    // A fifth bone: the weakest makes room.
    m.apply(&set(vec![(1, 0.4), (2, 0.3), (3, 0.2), (4, 0.1)])).unwrap();
    m.apply(&MeshOp::PaintWeights(dab(5, WeightBrush::Add, 5.0, 0.2, 0.5))).unwrap();
    whole(&m);
    assert_eq!((at(&m, 5, 4), at(&m, 5, 5)), (0, 128));
}

#[test]
fn what_a_lone_bone_loses_needs_somewhere_to_go() {
    let mut m = limb();
    m.apply(&MeshOp::SetWeights { weights: vec![(1, 1.0)], on: WeightsOn::Unweighted }).unwrap();
    let mut take = dab(1, WeightBrush::Take, 5.0, 0.2, 1.0);
    let before = m.clone();
    let e = m.apply(&MeshOp::PaintWeights(take.clone())).unwrap_err();
    assert_eq!(e, MeshError::Weights("the take stroke changes no vertex".into()));
    assert_eq!(m, before);
    take.rest = Some(2);
    m.apply(&MeshOp::PaintWeights(take)).unwrap();
    assert_eq!((at(&m, 5, 1), at(&m, 5, 2)), (0, 255));
    // Smoothing brings the ring back toward its neighbours.
    m.apply(&MeshOp::PaintWeights(dab(1, WeightBrush::Smooth, 5.0, 0.2, 1.0))).unwrap();
    assert!(at(&m, 5, 1) > 200);
    whole(&m);
}

#[test]
fn weights_that_make_no_sense_are_refused() {
    let mut m = limb();
    let far = m.apply(&MeshOp::PaintWeights(dab(1, WeightBrush::Add, 50.0, 0.2, 0.5))).unwrap_err();
    assert!(far.to_string().contains("the nearest is 40.0"), "{far}");
    let five = (0..5).map(|n| (n, 0.2)).collect();
    for op in [
        bind(Vec::new()),
        MeshOp::SetWeights { weights: five, on: WeightsOn::All },
        MeshOp::SetWeights { weights: vec![(1, 0.0)], on: WeightsOn::All },
        MeshOp::SetWeights { weights: vec![(1, 0.5), (1, 0.5)], on: WeightsOn::All },
    ] {
        assert!(matches!(m.apply(&op), Err(MeshError::Weights(_))), "{op:?}");
    }
    assert_eq!(m, limb());
    let on = WeightsOn::Selected;
    let none = m.apply(&MeshOp::SetWeights { weights: vec![(1, 1.0)], on }).unwrap_err();
    assert_eq!(none, MeshError::NothingSelected);
}

#[test]
fn a_weight_op_is_a_value() {
    let op: MeshOp = serde_json::from_str(
        r#"{"op":"paint_weights","node":2,"brush":"add","points":[[0,0,1]],"radius":0.5,"on":{"verts":[3]}}"#,
    )
    .unwrap();
    let MeshOp::PaintWeights(s) = &op else { panic!("{op:?}") };
    assert_eq!((s.strength, &s.on, s.rest), (0.5, &WeightsOn::Verts(vec![3]), None));
    assert_eq!(serde_json::from_value::<MeshOp>(serde_json::to_value(&op).unwrap()).unwrap(), op);
}
