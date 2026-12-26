//! Bones as lines. The session's edits run on a built model in Studio's
//! tests (crates/apps/studio/src/api/anim/rig_tests.rs).
use super::*;

fn bone(parent: Option<u8>, at: [f32; 3]) -> Bone {
    let mut rest = [[0.0; 4]; 4];
    (0..4).for_each(|k| rest[k][k] = 1.0);
    rest[3][..3].copy_from_slice(&at);
    Bone { name: None, parent, rest }
}

#[test]
fn a_bone_runs_to_each_joint_after_it() {
    // A trunk that parts into two, one of them with a joint on top of its
    // parent's (a helper), the other a limb's end.
    let skeleton = [
        bone(None, [0.0; 3]),
        bone(Some(0), [0.0, 2.0, 0.0]),
        bone(Some(0), [2.0, 0.0, 0.0]),
        bone(Some(2), [2.0, 0.0, 0.0]),
    ];
    let line = |node, from, to| BoneLine { node, from, to };
    assert_eq!(
        lines(&skeleton, &[(0, 5), (1, 6), (2, 7)]),
        [
            line(5, [0.0; 3], [0.0, 2.0, 0.0]),
            line(5, [0.0; 3], [2.0, 0.0, 0.0]),
            line(6, [0.0, 2.0, 0.0], [0.0, 3.0, 0.0]),
            line(7, [2.0, 0.0, 0.0], [3.0, 0.0, 0.0]),
        ]
    );
    // A bone the model lacks is left out.
    assert!(lines(&skeleton, &[(9, 0)]).is_empty());
}
