//! Invented faces: a jaw, a lip and a brow on a head, and lines they say.

use super::*;
use h3_map::mouth::{Face, Key};

const NONE: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

fn names(all: &[&str]) -> Vec<String> {
    all.iter().map(|n| (*n).to_owned()).collect()
}

/// A turn about z.
fn turn(angle: f32) -> [f32; 4] {
    let (sin, cos) = (angle / 2.0).sin_cos();
    [0.0, 0.0, sin, cos]
}

fn angle(q: [f32; 4]) -> f32 {
    2.0 * q[2].atan2(q[3])
}

/// A clip that turns each of `turns`, a value a frame.
fn clip(nodes: usize, turns: &[(usize, Vec<[f32; 4]>)]) -> Clip {
    let mut s = Stream { codec: 3, ..Stream::default() };
    for (node, values) in turns {
        s.channels[0].push(*node);
        s.values[0].push(values.clone());
    }
    Clip { frames: turns[0].1.len(), nodes, animated_stream: Some(s), ..Clip::default() }
}

/// On the bones head, jaw, lip and brow. Each phoneme opens the jaw by a
/// tenth more, only the blink moves the brow, and the lip is in the rest
/// alone. Forty frames: the mood after the first is never used.
fn face() -> Faces {
    let jaw = (0..40).map(|f| if (4..20).contains(&f) { turn((f - 4) as f32 * -0.1) } else { turn(9.0) }).collect();
    let brow = (0..40).map(|f| if f == 3 { turn(0.5) } else { NONE }).collect();
    let mut overlay = clip(4, &[(1, jaw), (2, vec![NONE; 40]), (3, brow)]);
    overlay.animated_stream.as_mut().unwrap().values[0][0][0] = NONE;
    let base = clip(4, &[(1, vec![turn(0.2); 4]), (2, vec![turn(0.3); 4]), (3, vec![turn(0.4); 4])]);
    let film = clip(4, &[(1, vec![turn(0.2); 2]), (2, vec![turn(0.3); 2])]);
    Faces::of(names(&["head", "jaw", "lip", "brow"]), Some(base), Some(film), Some(overlay)).unwrap().unwrap()
}

fn bone(name: &str) -> model::Node {
    model::Node {
        name: name.into(),
        parent: -1,
        first_child: -1,
        next_sibling: -1,
        translation: [0.0; 3],
        rotation: NONE,
        distance_from_parent: 0.0,
    }
}

fn graph_node(name: &str) -> GraphNode {
    GraphNode {
        name: name.into(),
        next_sibling: -1,
        first_child: -1,
        parent: -1,
        model_flags: 0,
        joint_flags: 0,
        base_vector: [0.0; 3],
        vector_range: 0.0,
    }
}

/// One second of phoneme 3, whole at once.
fn says(tick: i32) -> Spoken {
    let key = |ms| Key { ms, phonemes: [3, 0, 0], weights: [127, 0, 0] };
    let face = Face { span: [0.0, 1.0], fade: [0.0, 0.0], keys: vec![key(0), key(1000)] };
    Spoken { tick, mouth: Mouth { curve: vec![255; 30], face: Some(face) } }
}

fn jaw_at(clip: &Clip, node: usize, frame: usize) -> f32 {
    angle(clip.value(node, Kind::Rotation, frame).unwrap())
}

#[test]
fn a_speaker_has_halo_2s_two_clips_on_its_own_bones() {
    let nodes = ["root", "brow", "jaw", "lip", "head"].map(graph_node);
    let clips = face().clips(&nodes, 77);
    let [rests, speaks] = &clips[..] else { panic!("{} clips", clips.len()) };
    assert_eq!((rests.name.as_str(), rests.kind, rests.clip.frames), ("mouth_closed", 2, 1));
    assert_eq!((speaks.name.as_str(), speaks.kind, speaks.clip.frames), ("phonemes", 1, 18));
    assert!(clips.iter().all(|a| a.node_list_checksum == 77 && a.clip.nodes == 5));
    assert!((jaw_at(&rests.clip, 2, 0) - 0.2).abs() < 1e-5);
    for phoneme in 0..PHONEMES {
        assert!((jaw_at(&speaks.clip, 2, phoneme) + 0.1 * phoneme as f32).abs() < 1e-5, "{phoneme}");
    }
    assert_eq!(speaks.clip.value(2, Kind::Rotation, 16), Some(NONE));
    assert!((jaw_at(&speaks.clip, 1, 17) - 0.5).abs() < 1e-5, "the 17th frame blinks");
    assert_eq!(speaks.clip.value(3, Kind::Rotation, 0), None, "a channel that changes nothing is left out");
    assert!(face().clips(&[graph_node("root")], 77).is_empty(), "somebody else's bones");
}

#[test]
fn a_face_without_its_poses_is_none_and_one_short_of_them_is_refused() {
    let rest = || clip(1, &[(0, vec![NONE])]);
    assert_eq!(Faces::of(names(&["jaw"]), Some(rest()), None, None).unwrap(), None);
    assert!(Faces::of(names(&["jaw"]), Some(rest()), None, Some(rest())).is_err());
}

#[test]
fn words_are_laid_over_a_film_clip_while_they_last() {
    let bones = ["jaw", "lip", "brow"].map(bone);
    let was = clip(3, &[(0, vec![turn(0.05); 60]), (1, vec![turn(0.6); 60]), (2, vec![turn(0.7); 60])]);
    let mut now = was.clone();
    speak(Some(&face()), &mut now, &bones, &[says(20)]).unwrap();
    for frame in [0, 19, 52] {
        assert!((jaw_at(&now, 0, frame) - 0.05).abs() < 1e-4, "{frame}");
        assert!((jaw_at(&now, 1, frame) - 0.6).abs() < 1e-4, "{frame}");
    }
    for frame in [20, 35, 50] {
        assert!((jaw_at(&now, 0, frame) - (0.2 - 0.3)).abs() < 1e-3, "{frame}: {}", jaw_at(&now, 0, frame));
        assert!((jaw_at(&now, 1, frame) - 0.3).abs() < 1e-3, "{frame}: the lip rests");
    }
    let brow = |c: &Clip| c.animated_stream.as_ref().unwrap().values[0][2].clone();
    assert_eq!(brow(&now), brow(&was), "the film moves the brow");
}

#[test]
fn a_line_an_earlier_shot_began_is_heard_from_its_middle() {
    let bones = ["jaw"].map(bone);
    let mut now = Clip::rest(40, 1);
    speak(Some(&face()), &mut now, &bones, &[says(-20)]).unwrap();
    assert!((jaw_at(&now, 0, 5) + 0.1).abs() < 1e-3);
    assert!(jaw_at(&now, 0, 15).abs() < 1e-3, "it is over, and the bone it had no channel for is at rest");
}

#[test]
fn a_channel_that_stood_still_moves_from_one_stream_alone() {
    let mut still = clip(1, &[(0, vec![turn(0.05)])]);
    still.static_stream = still.animated_stream.take();
    still.frames = 30;
    speak(Some(&face()), &mut still, &["jaw"].map(bone), &[says(0)]).unwrap();
    assert!(still.static_stream.as_ref().unwrap().channels[0].is_empty());
    assert_eq!(still.animated_stream.as_ref().unwrap().values[0][0].len(), 30);
}

#[test]
fn without_poses_the_jaw_opens_by_the_curve() {
    let bones = ["lip", "jaw"].map(bone);
    let mut now = clip(2, &[(0, vec![NONE; 4]), (1, vec![turn(0.1); 4])]);
    let line = Spoken { tick: 0, mouth: Mouth { curve: vec![0, 255, 51], face: None } };
    speak(None, &mut now, &bones, &[line]).unwrap();
    let want = [0.1, 0.1 - JAW_OPEN, 0.1 - JAW_OPEN * 0.2, 0.1];
    for (frame, want) in want.into_iter().enumerate() {
        assert!((jaw_at(&now, 1, frame) - want).abs() < 2e-3, "{frame}: {}", jaw_at(&now, 1, frame));
    }
    let mut mute = clip(1, &[(0, vec![NONE; 4])]);
    let before = mute.clone();
    speak(None, &mut mute, &["visor"].map(bone), &[says(0)]).unwrap();
    assert_eq!(mute, before);
}
