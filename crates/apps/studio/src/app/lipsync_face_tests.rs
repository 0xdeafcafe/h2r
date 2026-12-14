use super::*;

fn actor(id: u32, name: &str, character: Option<&str>) -> Actor {
    Actor {
        tag: TagId(id),
        name: name.into(),
        character: character.map(Into::into),
    }
}

fn names(list: &[&str]) -> Vec<Option<String>> {
    list.iter().map(|n| Some((*n).to_owned())).collect()
}

/// A sound's path names its speaker: the biped's own word, or another
/// name it goes by (the Arbiter is `dervish` on disc).
#[test]
fn the_path_names_the_speaker() {
    let actors = vec![
        actor(1, r"objects\characters\dervish\dervish", None),
        actor(2, r"objects\characters\elite\elite", None),
        actor(3, r"objects\characters\marine\marine", None),
        actor(4, r"objects\characters\masterchief\masterchief", None),
        actor(5, r"objects\characters\marine\marine", Some(r"objects\characters\marine\marine_johnson")),
    ];
    let who = |path: &str| speaker_from_path(path, &actors).map(|i| actors[i].tag.0);
    assert_eq!(who(r"sound\dialog\combat\arbiter\pain"), Some(1));
    assert_eq!(who(r"sound\dialog\combat\elite_major\seefoe"), Some(2));
    assert_eq!(who(r"sound\dialog\combat\marine_male1\seefoe"), Some(3));
    assert_eq!(who(r"sound\dialog\cinematics\chief_line_01"), Some(4));
    assert_eq!(who(r"sound\dialog\cinematics\johnson_line"), Some(5));
    // Words that name no one name no one.
    assert_eq!(who(r"sound\dialog\combat\shared\test"), None);
}

#[test]
fn the_head_is_the_node_named_head() {
    assert_eq!(head_node(&names(&["pelvis", "spine", "head", "headlight"])), Some(2));
    assert_eq!(head_node(&names(&["bip01 pelvis", "bip01 head"])), Some(1));
    assert_eq!(head_node(&names(&["frame_headpiece"])), Some(0));
    assert_eq!(head_node(&names(&["body", "arm"])), None);
}

#[test]
fn a_subtree_holds_the_root_and_what_hangs_from_it() {
    // 0 pelvis, 1 spine, 2 head, 3 jaw (under head), 4 arm (under spine).
    let parents = [-1, 0, 1, 2, 1];
    assert_eq!(subtree(&parents, 2), [false, false, true, true, false]);
    // A loop in the parents does not hang.
    assert_eq!(subtree(&[1, 0], 5), [false, false]);
}

/// The framing is the head's own vertices, else a box about the head
/// node, else the top of the model.
#[test]
fn the_camera_frames_the_head() {
    let parents = [-1, 0];
    let nodes = vec![Matrix::IDENTITY; 2];
    let world = [[0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.1, 0.1, 1.8], [-0.1, -0.1, 2.0]];
    let dominant = [Some(0), Some(0), Some(1), Some(1)];
    let (b, f) = head_frame(&names(&["body", "head"]), &parents, &nodes, &world, &dominant);
    assert_eq!(f, Framing::HeadVertices("head".into()));
    assert!(b.0[2] < 1.8 && b.0[2] > 1.7, "{b:?}");
    assert!(b.1[2] > 2.0 && b.1[2] < 2.1, "{b:?}");
    // No vertex on the head: a box about the node.
    let body_only = [Some(0); 4];
    let (_, f) = head_frame(&names(&["body", "head"]), &parents, &nodes, &world, &body_only);
    assert_eq!(f.kind(), "head_node");
    // No head: the top fifth.
    let (b, f) = head_frame(&names(&["body", "arm"]), &parents, &nodes, &world, &dominant);
    assert_eq!(f, Framing::Top);
    assert!((b.0[2] - 1.6).abs() < 1e-4, "{b:?}");
}

/// A square facing the eye is lit where it is drawn and nowhere else; the
/// grey picture shades it and leaves the clear around it.
#[test]
fn the_light_covers_what_is_drawn() {
    let bounds = ([-0.5, -0.5, -0.5], [0.5, 0.5, 0.5]);
    let view = FaceView { yaw: 0.0, pitch: 0.0, zoom: 1.0 };
    let camera = face_camera(bounds, &view, [32, 32]);
    // A square in the x = 0 plane, seen from +x.
    let world = [[0.0, -0.3, -0.3], [0.0, 0.3, -0.3], [0.0, 0.3, 0.3], [0.0, -0.3, 0.3]];
    let indices = [0, 1, 2, 0, 2, 3];
    let light = light_buffer(&indices, &world, &[[0.0; 3]; 4], &camera, [32, 32]);
    let lit = light.iter().filter(|&&l| l > 0.0).count();
    assert!(lit > 100 && lit < 32 * 32, "{lit} lit");
    assert_eq!(light[0], 0.0, "the corner is clear");
    assert!(light[16 * 32 + 16] > 0.3, "the middle is lit");
    let rgba = grey(&light);
    assert_eq!(preview::covered(&rgba, BACKGROUND), lit);
}

#[test]
fn downsampling_averages_each_block() {
    // 4x2 to 2x1: each 2x2 block's mean.
    let px = |v: u8| [v, v, v, 255];
    let rgba: Vec<u8> = [px(0), px(100), px(200), px(200), px(0), px(100), px(200), px(0)].concat();
    let (out, w, h) = downsample(&rgba, [4, 2], 2);
    assert_eq!((w, h), (2, 1));
    assert_eq!(&out[..4], &[50, 50, 50, 255]);
    assert_eq!(&out[4..], &[150, 150, 150, 255]);
}

#[test]
fn the_drawn_size_is_twice_the_asked_and_bounded() {
    assert_eq!(sizes([300, 200]), ([300, 200], [600, 400]));
    assert_eq!(sizes([9000, 10]).1, [MAX_DRAWN, 20]);
}

#[test]
fn default_portrait_is_front_on_and_export_is_supersampled() {
    let v = FaceView::default();
    assert_eq!((v.yaw, v.pitch, v.zoom), (0.0, 0.0, 1.0));
    assert_eq!(sizes([PORTRAIT_PX; 2]), ([1080; 2], [2160; 2]));
}

/// The schematic jaw: the node named `jaw`, turned about its y axis.
#[test]
fn the_jaw_drive_turns_the_jaw_alone() {
    use crate::app::anim::face::{JAW_OPEN, jaw_node, jaw_overlay};
    assert_eq!(jaw_node(&names(&["head", "lower_jaw", "jaw"])), Some(2));
    assert_eq!(jaw_node(&names(&["head", "Lower_Jaw"])), Some(1));
    assert_eq!(jaw_node(&names(&["head"])), None);
    let o = jaw_overlay(3, 1);
    assert!(!o.nodes[0].has_rotation && !o.nodes[2].has_rotation);
    let q = o.nodes[1].rotation;
    assert!((q[1] - (JAW_OPEN * 0.5).sin()).abs() < 1e-6 && q[0] == 0.0 && q[2] == 0.0);
    // Past the nodes: an overlay that moves nothing.
    assert!(jaw_overlay(3, 9).nodes.iter().all(|n| !n.has_rotation));
}
