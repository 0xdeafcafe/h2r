//! The animation decode on invented big-endian members, the Halo 2 blob it
//! writes read back through `tags::anim_sample`, and the disc tier on the
//! Spartan graph and render model (docs/tools/h3/animation.md).

use tags::StringId;
use tags::anim::{Animation as H2Animation, AnimationType, DataSizes};
use tags::anim_keys::Kind;
use tags::anim_sample::{AnimationClip, flag_array_bytes};

use super::animation::*;
use crate::tests::iso_path;

fn put16(b: &mut Vec<u8>, v: i16) {
    b.extend(v.to_be_bytes());
}
fn put32(b: &mut Vec<u8>, v: u32) {
    b.extend(v.to_be_bytes());
}
fn putf(b: &mut Vec<u8>, v: f32) {
    b.extend(v.to_bits().to_be_bytes());
}
fn set32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_be_bytes());
}

fn close(a: [f32; 4], b: [f32; 4], tol: f32) -> bool {
    a.iter().zip(&b).all(|(x, y)| (x - y).abs() <= tol)
}

const H: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Two nodes, three frames: a static stream (node 1's rotation, node 0's
/// translation), a codec 3 stream (node 0's rotation turning 180 degrees
/// about z) and dx dy movement.
fn invented_member() -> (Vec<u8>, Vec<u8>) {
    let mut st = vec![0u8; 0x20];
    st[..4].copy_from_slice(&[1, 1, 1, 0]);
    set32(&mut st, 0xc, 0x28);
    set32(&mut st, 0x10, 0x34);
    for v in [0, 0, 0, 32767] {
        put16(&mut st, v);
    }
    for v in [1.0, 2.0, 3.0] {
        putf(&mut st, v);
    }
    let mut an = vec![0u8; 0x20];
    an[..4].copy_from_slice(&[3, 1, 0, 0]);
    set32(&mut an, 0xc, 0x38);
    set32(&mut an, 0x10, 0x38);
    set32(&mut an, 0x14, 24);
    set32(&mut an, 0x18, 36);
    set32(&mut an, 0x1c, 12);
    for q in [[0, 0, 0, 32767], [0, 0, 23170, 23170], [0, 0, 32767, 0]] {
        for v in q {
            put16(&mut an, v);
        }
    }
    let mut blob = st.clone();
    blob.extend(&an);
    for w in [2, 1, 0, 1, 0, 0] {
        put32(&mut blob, w);
    }
    for f in 0..3 {
        putf(&mut blob, 0.25 * f as f32);
        putf(&mut blob, -0.5);
    }
    let mut header = vec![0u8; MEMBER_LEN as usize];
    header[8..10].copy_from_slice(&3i16.to_be_bytes());
    header[0xa] = 2;
    header[0xc] = 12;
    header[0xd] = 12;
    header[0xe..0x10].copy_from_slice(&24u16.to_be_bytes());
    header[0x12..0x14].copy_from_slice(&(st.len() as u16).to_be_bytes());
    set32(&mut header, 0x18, an.len() as u32);
    set32(&mut header, 0x1c, blob.len() as u32);
    (header, blob)
}

#[test]
fn flag_words_are_big_endian_node_bits() {
    let a = flag_array_bytes(40);
    let mut flags = vec![0u8; 3 * a];
    set32(&mut flags, 0, 1 << 3 | 1 << 31);
    set32(&mut flags, 4, 1 << 2);
    set32(&mut flags, a, 1);
    let ch = channels(&flags, 40);
    assert_eq!(ch, [vec![3, 31, 34], vec![0], vec![]]);
}

#[test]
fn invented_member_decodes() {
    let (header, blob) = invented_member();
    let clip = decode_member(&header, &blob, 2, 3, "invented").unwrap();
    assert_eq!(clip.static_stream.as_ref().unwrap().codec, 1);
    assert_eq!(clip.animated_stream.as_ref().unwrap().codec, 3);
    assert_eq!(clip.value(0, Kind::Translation, 2), Some([1.0, 2.0, 3.0, 0.0]));
    assert_eq!(clip.value(1, Kind::Rotation, 1), Some([0.0, 0.0, 0.0, 1.0]));
    assert!(close(clip.value(0, Kind::Rotation, 1).unwrap(), [0.0, 0.0, H, H], 1e-6));
    assert_eq!(clip.value(1, Kind::Translation, 0), None);
    assert_eq!(clip.movement.len(), 24);
    assert_eq!(f32::from_le_bytes(clip.movement[8..12].try_into().unwrap()), 0.25);
}

#[test]
fn a_member_shorter_than_its_sizes_is_refused() {
    let (header, mut blob) = invented_member();
    blob.truncate(blob.len() - 4);
    assert!(decode_member(&header, &blob, 2, 3, "invented").is_err());
}

/// Keyframe codec 4: two keys at frames 0 and 4, blended between, held at
/// the last.
#[test]
fn byte_keyframes_blend_between_keys() {
    let mut s = vec![0u8; 0x30];
    s[..4].copy_from_slice(&[4, 1, 0, 0]);
    put32(&mut s, 2);
    s.extend([0, 4, 0, 0]);
    for q in [[0, 0, 0, 32767], [0, 0, 32767, 0]] {
        for v in q {
            put16(&mut s, v);
        }
    }
    let end = s.len() as u32;
    set32(&mut s, 0x14, 0x34);
    set32(&mut s, 0x20, 0x38);
    for h in [0xc, 0x10, 0x18, 0x1c, 0x24, 0x28] {
        set32(&mut s, h, end);
    }
    let mut flags = vec![0u8; 12];
    set32(&mut flags, 0, 1);
    let st = decode_stream(&s, &flags, 1, 5, "invented").unwrap();
    let at = |f| st.value(0, Kind::Rotation, f).unwrap();
    assert!(close(at(0), [0.0, 0.0, 0.0, 1.0], 1e-6));
    assert!(close(at(2), [0.0, 0.0, H, H], 1e-6));
    let t = 10f32.sqrt();
    assert!(close(at(3), [0.0, 0.0, 3.0 / t, 1.0 / t], 1e-6));
    assert!(close(at(4), [0.0, 0.0, 1.0, 0.0], 1e-6));
}

/// The Halo 2 record a converted blob is read with (the fields
/// `convert` writes).
fn h2_record(nodes: usize, frames: usize, kind: AnimationType, static_size: usize, animated_size: usize) -> H2Animation {
    let a = flag_array_bytes(nodes) as u8;
    H2Animation {
        name: StringId(0),
        node_list_checksum: 0,
        checksums: [0; 2],
        anim_type: kind,
        frame_info_type: 1,
        unknown_12: 0xff,
        node_count: nodes as u8,
        frame_count: frames as i16,
        flags: H2Animation::FLAG_IN_RESOURCE,
        unknown_18: [0; 8],
        unknown_20: 0,
        resource_index: 0,
        data_offset: 0,
        static_pose: -1,
        unknown_2e: 0,
        link_a: -1,
        link_b: -1,
        inline_size: 0,
        inline_address: 0,
        sizes: DataSizes {
            static_flags: 3 * a,
            animated_flags: 3 * a,
            unknown: [0; 2],
            unknown_4: 0,
            static_size: static_size as u16,
            unknown_8: 0,
            animated_size: animated_size as u32,
        },
        frame_events: Vec::new(),
        sound_events: Vec::new(),
        effect_events: Vec::new(),
        extra_block_count: 0,
    }
}

/// The written Halo 2 blob reads back through the game's sampler as the
/// member decoded: codec 1 then codec 3, the same channels and values.
#[test]
fn written_blob_reads_back_through_the_halo2_sampler() {
    let (header, blob) = invented_member();
    let clip = decode_member(&header, &blob, 2, 3, "invented").unwrap();
    let (out, static_size, animated_size) = encode(&clip, false, "invented").unwrap();
    let record = h2_record(2, 3, AnimationType::Base, static_size, animated_size);
    let h2 = AnimationClip::new(&record, out).unwrap();
    assert_eq!(h2.codecs().map(|c| c.map(|c| c as u8)), [Some(1), Some(3)]);
    for f in 0..3 {
        let pose = h2.sample_frame(f).unwrap();
        let want = clip.value(0, Kind::Rotation, f).unwrap();
        assert!(close(pose.nodes[0].rotation, want, 1e-4), "frame {f}");
        assert_eq!(pose.nodes[0].translation, [1.0, 2.0, 3.0]);
        assert!(close(pose.nodes[1].rotation, [0.0, 0.0, 0.0, 1.0], 1e-6));
        assert!(!pose.nodes[1].has_translation);
    }
}

/// An animation that names a blend screen is written with codec 8 (float
/// rotations), its static stream padded to 16 bytes.
#[test]
fn a_screen_animation_takes_codec_8() {
    let (header, blob) = invented_member();
    let clip = decode_member(&header, &blob, 2, 3, "invented").unwrap();
    let (out, static_size, animated_size) = encode(&clip, true, "invented").unwrap();
    assert_eq!(static_size % 16, 0);
    assert_eq!(out[static_size], 8);
    let record = h2_record(2, 3, AnimationType::Base, static_size, animated_size);
    let h2 = AnimationClip::new(&record, out).unwrap();
    let pose = h2.sample_frame(1).unwrap();
    assert!(close(pose.nodes[0].rotation, [0.0, 0.0, H, H], 1e-6));
}

// ---------------------------------------------------------------------------
// The disc.

fn guardian_set() -> Option<h3map::resource::MapSet<impl std::io::Read + std::io::Seek>> {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return None;
    };
    Some(h3map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap())
}

const SPARTAN_GRAPH: &str = "objects\\characters\\masterchief\\masterchief";
const SPARTAN_MODEL: &str = "objects\\characters\\masterchief\\mp_masterchief\\mp_masterchief";

/// The Spartan graph: 51 nodes, 694 animations all decoded, and
/// `combat:any:landing_dead`'s pelvis at frame 0 as decoded from the retail
/// member apart from this code (a codec 3 stream; docs/tools/h3/animation.md,
/// "Checking the decode"). The written Halo 2 blob reads back the same.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_spartan_landing_dead_matches_the_retail_decode() {
    let Some(mut set) = guardian_set() else { return };
    let id = set.main.find_tag(SPARTAN_GRAPH, h3map::FourCc::new("jmad").unwrap()).unwrap();
    let g = read(&mut set, id).unwrap();
    assert_eq!(g.nodes.len(), 51);
    assert_eq!(g.animations.len(), 694);
    let pelvis = g.nodes.iter().position(|n| n.name == "pelvis").unwrap();
    let a = g.animations.iter().find(|a| a.name == "combat:any:landing_dead").unwrap();
    assert_eq!(a.clip.frames, 42);
    assert_eq!(a.clip.animated_stream.as_ref().unwrap().codec, 3);
    let r0 = a.clip.value(pelvis, Kind::Rotation, 0).unwrap();
    assert!(close(r0, [-0.610238, 0.703384, -0.361626, -0.045688], 1e-5), "{r0:?}");
    let rl = a.clip.value(pelvis, Kind::Rotation, 41).unwrap();
    assert!(close(rl, [0.110999, -0.41726, 0.886617, -0.165781], 1e-5), "{rl:?}");
    let t0 = a.clip.value(pelvis, Kind::Translation, 0).unwrap();
    assert!(close(t0, [-1.6e-05, 0.002734, 0.074228, 0.0], 1e-6), "{t0:?}");

    let (out, static_size, animated_size) = encode(&a.clip, a.screen.is_some(), "landing_dead").unwrap();
    let record = h2_record(51, 42, AnimationType::Base, static_size, animated_size);
    let h2 = AnimationClip::new(&record, out).unwrap();
    let pose = h2.sample_frame(0).unwrap();
    assert!(close(pose.nodes[pelvis].rotation, r0, 1e-4));
    assert_eq!(pose.nodes[pelvis].translation, [t0[0], t0[1], t0[2]]);

    // Every animation writes and reads back at its first and last frames.
    for a in &g.animations {
        let (out, s, n) = encode(&a.clip, a.screen.is_some(), &a.name).unwrap();
        let kind = [AnimationType::Base, AnimationType::Overlay, AnimationType::Replacement][usize::from(a.kind)];
        let mut record = h2_record(51, a.clip.frames, kind, s, n);
        record.frame_info_type = a.frame_info;
        AnimationClip::new(&record, out).unwrap_or_else(|e| panic!("{}: {e}", a.name));
    }
    let (root, raw) = convert(&g).unwrap();
    assert_eq!(raw.len(), 1);
    assert!(root.bytes.len() == 0xbc);
    eprintln!("losses: {:?}", g.losses);
}

/// The Spartan's render model: 51 nodes, skinned meshes whose every
/// vertex's weights sum to 1 over nodes of the model.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_spartan_model_skin_weights_sum_to_one() {
    let Some(mut set) = guardian_set() else { return };
    let id = set.main.find_tag(SPARTAN_MODEL, h3map::FourCc::new("mode").unwrap()).unwrap();
    let m = crate::model::read(&mut set, id, "halo3\\").unwrap();
    assert_eq!(m.nodes.len(), 51);
    let mut skinned = 0;
    for mesh in &m.meshes {
        for v in &mesh.mesh.vertices {
            let Some(s) = v.skin else { continue };
            skinned += 1;
            let sum: f32 = s.weights.iter().sum();
            assert!((sum - 1.0).abs() < 1e-5, "{sum}");
            for (n, w) in s.nodes.iter().zip(s.weights) {
                assert!(w == 0.0 || usize::from(*n) < 51);
            }
        }
    }
    assert_eq!(skinned, 17_857);
}
