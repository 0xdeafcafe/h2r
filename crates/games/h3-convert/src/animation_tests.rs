//! The animation decode on invented big-endian members, the Halo 2 blob it
//! writes read back through `tags::anim_sample`, and the disc tier on the
//! Spartan graph and render model (docs/games/h3/animation.md).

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

fn child(b: &map::build::Block, at: u32) -> (u32, &map::build::Block) {
    b.fixups
        .iter()
        .find_map(|f| match &f.kind {
            map::build::FixupKind::Block { count, child } if f.offset == at => Some((*count, child)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no block at {at:#x}"))
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// A graph's keys go into retail-sized resources, never one the guest's
/// animation cache cannot hold: the Spartan's 694 animations written as one
/// 4.2 MB resource overran the 4 MiB cache, and the load wrote to an
/// unmapped address (docs/games/h3/animation.md, "Resources"). Each record
/// names the resource and offset that hold its blob, and each resource
/// entry its own raw resource and length.
#[test]
fn a_large_graph_is_split_into_resources_the_animation_cache_holds() {
    let (header, member) = invented_member();
    let clip = decode_member(&header, &member, 2, 3, "invented").unwrap();
    let (blob, _, _) = encode(&clip, false, "invented").unwrap();
    let count = 3 * RESOURCE_TARGET / blob.len().next_multiple_of(16) + 1;
    let node = |name: &str, parent: i16| GraphNode {
        name: name.into(),
        next_sibling: -1,
        first_child: if parent < 0 { 1 } else { -1 },
        parent,
        model_flags: 0,
        joint_flags: 0,
        base_vector: [0.0; 3],
        vector_range: 0.0,
    };
    let animation = Animation {
        name: "invented".into(),
        weight: 1.0,
        loop_frame: 0,
        playback: 0,
        screen: None,
        kind: 0,
        frame_info: 0,
        node_list_checksum: 0,
        parent: -1,
        next: -1,
        frame_events: Vec::new(),
        sound_events: Vec::new(),
        clip,
    };
    let g = Graph {
        path: "invented".into(),
        nodes: vec![node("root", -1), node("child", 0)],
        screens: Vec::new(),
        sounds: Vec::new(),
        animations: vec![animation; count],
        modes: Vec::new(),
        weapons: Vec::new(),
        left_arm: Vec::new(),
        suspension: Vec::new(),
        object_overlays: Vec::new(),
        losses: Vec::new(),
    };
    let (root, raw) = convert(&g).unwrap();
    assert!(raw.len() >= 3, "{} resources for {count} animations", raw.len());
    for (bytes, align) in &raw {
        assert!(bytes.len() <= RESOURCE_TARGET, "{:#x}", bytes.len());
        assert_eq!(*align, 0x200);
    }
    let (n, resources) = child(&root, 0xac);
    assert_eq!(n as usize, raw.len());
    for (k, (bytes, _)) in raw.iter().enumerate() {
        assert_eq!(u32_at(&resources.bytes, k * 0x14 + 4) as usize, bytes.len());
        let pointer = resources.fixups.iter().find(|f| f.offset as usize == k * 0x14 + 8).unwrap();
        assert!(matches!(pointer.kind, map::build::FixupKind::Raw(map::build::RawRef::Local(map::build::RawId(i))) if i == k));
    }
    let (n, records) = child(&root, 0x2c);
    assert_eq!(n as usize, count);
    for i in 0..count {
        let r = &records.bytes[i * 0x6c..(i + 1) * 0x6c];
        let (index, offset) = (u32_at(r, 0x24) as usize, u32_at(r, 0x28) as usize);
        assert_eq!(offset % 16, 0);
        assert_eq!(raw[index].0[offset..offset + blob.len()], blob[..], "animation {i}");
    }
}

// ---------------------------------------------------------------------------
// The disc.

fn guardian_set() -> Option<h3_map::resource::MapSet<impl std::io::Read + std::io::Seek>> {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return None;
    };
    Some(h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap())
}

const SPARTAN_GRAPH: &str = "objects\\characters\\masterchief\\masterchief";
const SPARTAN_MODEL: &str = "objects\\characters\\masterchief\\mp_masterchief\\mp_masterchief";

/// The Spartan graph: 51 nodes, 694 animations all decoded, and
/// `combat:any:landing_dead`'s pelvis at frame 0 as decoded from the retail
/// member apart from this code (a codec 3 stream; docs/games/h3/animation.md,
/// "Checking the decode"). The written Halo 2 blob reads back the same.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_spartan_landing_dead_matches_the_retail_decode() {
    let Some(mut set) = guardian_set() else { return };
    let id = set.main.find_tag(SPARTAN_GRAPH, h3_map::FourCc::new("jmad").unwrap()).unwrap();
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
    // Retail-sized resources: one 4.2 MB resource overran the guest's
    // 4 MiB animation cache before it fitted itself to the map.
    assert!(raw.len() > 1, "{} resource(s)", raw.len());
    assert!(raw.iter().all(|(r, _)| r.len() <= ANIMATION_BLOB_MAX));
    // A blob no cache can hold is refused, naming the animation and the bound.
    assert!(check_blob(ANIMATION_BLOB_MAX, "g: a").is_ok());
    let refused = check_blob(ANIMATION_BLOB_MAX + 1, "g: huge").unwrap_err().to_string();
    assert!(refused.contains("g: huge") && refused.contains(&format!("{ANIMATION_BLOB_MAX:#x}")), "{refused}");
    assert!(root.bytes.len() == 0xbc);
    eprintln!("losses: {:?}", g.losses);
}

/// The Spartan's render model: 51 nodes, skinned meshes whose every
/// vertex's weights sum to 1 over nodes of the model.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_spartan_model_skin_weights_sum_to_one() {
    let Some(mut set) = guardian_set() else { return };
    let id = set.main.find_tag(SPARTAN_MODEL, h3_map::FourCc::new("mode").unwrap()).unwrap();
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

/// A vehicle graph's suspension entries and object overlays are written at
/// `+0x3c` and `+0x44` (the layouts Halo 3 and Halo 2 share), and the
/// overlays name the object functions the vehicle must carry.
#[test]
fn a_vehicle_graphs_suspension_and_object_overlays_are_written() {
    let (header, member) = invented_member();
    let clip = decode_member(&header, &member, 2, 3, "invented").unwrap();
    let node = |name: &str, parent: i16| GraphNode {
        name: name.into(),
        next_sibling: -1,
        first_child: if parent < 0 { 1 } else { -1 },
        parent,
        model_flags: 0,
        joint_flags: 0,
        base_vector: [0.0; 3],
        vector_range: 0.0,
    };
    let animation = Animation {
        name: "spin".into(),
        weight: 1.0,
        loop_frame: 0,
        playback: 0,
        screen: None,
        kind: 0,
        frame_info: 0,
        node_list_checksum: 0,
        parent: -1,
        next: -1,
        frame_events: Vec::new(),
        sound_events: Vec::new(),
        clip,
    };
    let overlay = |label: &str, function: &str, controls: u16| ObjectOverlay {
        label: label.into(),
        graph: -1,
        animation: 0,
        unknown_8: 0,
        controls,
        function: function.into(),
        unknown_10: 0,
    };
    let g = Graph {
        path: "invented".into(),
        nodes: vec![node("root", -1), node("child", 0)],
        screens: Vec::new(),
        sounds: Vec::new(),
        animations: vec![animation],
        modes: Vec::new(),
        weapons: Vec::new(),
        left_arm: Vec::new(),
        suspension: vec![Suspension {
            label: "left_front".into(),
            graph: -1,
            animation: 0,
            marker: "left_front_tire".into(),
            mass_point_offset: 0.1,
            full_extension: 0.5,
            full_compression: 0.25,
            region: String::new(),
            destroyed_offset: 0.0,
            destroyed_extension: 0.5,
            destroyed_compression: 0.25,
        }],
        object_overlays: vec![overlay("wheel", "wheel_fl", 1), overlay("wheel_again", "wheel_fl", 0), overlay("barrel", "barrel_spin", 0)],
        losses: Vec::new(),
    };
    assert_eq!(g.overlay_functions(), ["wheel_fl", "barrel_spin"]);
    let (root, _) = convert(&g).unwrap();
    let (n, s) = child(&root, 0x3c);
    assert_eq!(n, 1);
    assert_eq!(s.bytes.len(), 0x28);
    assert_eq!(&s.bytes[4..8], &[0xff, 0xff, 0, 0], "this graph, animation 0");
    assert_eq!(f32::from_le_bytes(s.bytes[0x10..0x14].try_into().unwrap()), 0.5);
    assert_eq!(f32::from_le_bytes(s.bytes[0x14..0x18].try_into().unwrap()), 0.25);
    let (n, o) = child(&root, 0x44);
    assert_eq!(n, 3);
    assert_eq!(o.bytes.len(), 3 * 0x14);
    assert_eq!(&o.bytes[4..8], &[0xff, 0xff, 0, 0]);
    assert_eq!(&o.bytes[0xa..0xc], &[1, 0], "scale controls");
    assert_eq!(&o.bytes[0x14 + 0xa..0x14 + 0xc], &[0, 0], "frame controls");
}

#[test]
fn an_entry_into_another_graph_is_not_kept() {
    assert!(own_animation(-1, 0, 1));
    assert!(own_animation(0, 2, 3));
    assert!(!own_animation(1, 0, 3), "an inherited graph's");
    assert!(!own_animation(-1, 3, 3), "past the animations");
    assert!(!own_animation(-1, -1, 3));
}

#[test]
fn a_mode_tree_entry_into_an_inherited_graph_is_not_written_as_a_slot() {
    // Halo 2 resolves graph k through the inheritance list (`1dafc0`); the
    // written graph has none, so such an entry would read a missing graph.
    assert_eq!(own_ref(-1, 4, 2), Some((-1, 4)));
    assert_eq!(own_ref(0, 4, 0), Some((-1, 4)), "no list: this graph");
    assert_eq!(own_ref(0, 4, 2), None, "slot 0 of a list");
    assert_eq!(own_ref(3, 4, 5), None);
}

/// The Spartan's walk carries root movement: `combat:rifle:move_front`
/// has a frame info type that moves and movement bytes, which the biped
/// step's speed is read from (docs/games/h3/bipeds.md, root motion).
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_spartan_walk_has_root_movement() {
    let Some(mut set) = guardian_set() else { return };
    let id = set.main.find_tag(SPARTAN_GRAPH, h3_map::FourCc::new("jmad").unwrap()).unwrap();
    let g = read(&mut set, id).unwrap();
    let walk = g.animations.iter().find(|a| a.name == "combat:rifle:move_front").unwrap();
    assert_eq!((walk.frame_info, walk.clip.frames, walk.clip.movement.len()), (1, 20, 160));
    // The first frame's forward step, about 2.3 world units a second.
    let dx = f32::from_le_bytes(walk.clip.movement[0..4].try_into().unwrap());
    assert!((dx * 30.0 - 2.31).abs() < 0.05, "{dx}");
    let idle = g.animations.iter().find(|a| a.name == "combat:rifle:idle").unwrap();
    assert!(idle.clip.movement.is_empty(), "an idle carries no travel");
}

/// A converted clip's root movement is where the guest reads it. `20aa70`
/// reads a frame's dx dy (frame info 1, 8 bytes a frame) at the clip's
/// data, plus the two flag-set sizes (`+0x3c`, `+0x3d`, signed bytes), the
/// static size (`+0x42`, a signed word) and the animated size (`+0x48`),
/// plus the frame times the stride (`1ddb40` copies the record's `+0x11` as
/// the frame info and `+0x3c` as the header). A clip whose record put the
/// movement anywhere else sampled as another clip's data or as pose bytes.
#[test]
fn a_converted_clips_movement_is_where_the_guests_root_motion_reads_it() {
    let (header, member) = invented_member();
    let clip = decode_member(&header, &member, 2, 3, "invented").unwrap();
    assert_eq!(clip.movement.len(), 24, "three frames of dx dy");
    let node = |name: &str, parent: i16| GraphNode {
        name: name.into(),
        next_sibling: -1,
        first_child: if parent < 0 { 1 } else { -1 },
        parent,
        model_flags: 0,
        joint_flags: 0,
        base_vector: [0.0; 3],
        vector_range: 0.0,
    };
    let animation = Animation {
        name: "invented".into(),
        weight: 1.0,
        loop_frame: 0,
        playback: 0,
        screen: None,
        kind: 0,
        frame_info: 1,
        node_list_checksum: 0,
        parent: -1,
        next: -1,
        frame_events: Vec::new(),
        sound_events: Vec::new(),
        clip: clip.clone(),
    };
    let g = Graph {
        path: "invented".into(),
        nodes: vec![node("root", -1), node("child", 0)],
        screens: Vec::new(),
        sounds: Vec::new(),
        animations: vec![animation],
        modes: Vec::new(),
        weapons: Vec::new(),
        left_arm: Vec::new(),
        suspension: Vec::new(),
        object_overlays: Vec::new(),
        losses: Vec::new(),
    };
    let (root, raw) = convert(&g).unwrap();
    let (_, records) = child(&root, 0x2c);
    let r = &records.bytes[..0x6c];
    assert_eq!(r[0x11], 1, "the record's frame info, which picks the 8-byte stride");
    let (index, offset) = (u32_at(r, 0x24) as usize, u32_at(r, 0x28) as usize);
    let before = r[0x3c] as i8 as usize
        + r[0x3d] as i8 as usize
        + i16::from_le_bytes([r[0x42], r[0x43]]) as usize
        + u32_at(r, 0x48) as usize;
    let data = &raw[index].0[offset + before..];
    for frame in 0..3 {
        assert_eq!(data[frame * 8..frame * 8 + 8], clip.movement[frame * 8..frame * 8 + 8], "frame {frame}");
    }
    assert_eq!(u16::from_le_bytes([r[0x3e], r[0x3f]]) as usize, clip.movement.len());
}

// ---------------------------------------------------------------------------
// Inheritance, flattened.

fn flat_node(name: &str) -> GraphNode {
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

/// A clip of two frames whose animated stream turns every node of `nodes`
/// about z by an amount that names the node (`node + 1` tenths of a radian).
fn turning(nodes: &[usize], count: usize) -> Clip {
    let mut s = Stream { codec: 3, ..Stream::default() };
    s.channels[0] = nodes.to_vec();
    s.values[0] = nodes
        .iter()
        .map(|&n| {
            let h = (n as f32 + 1.0) * 0.1;
            vec![[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, h.sin(), h.cos()]]
        })
        .collect();
    Clip { frames: 2, nodes: count, static_stream: None, animated_stream: Some(s), movement: Vec::new() }
}

fn flat_animation(name: &str, clip: Clip, next: i16) -> Animation {
    Animation {
        name: name.into(),
        weight: 1.0,
        loop_frame: 0,
        playback: 0,
        screen: None,
        kind: 0,
        frame_info: 0,
        node_list_checksum: 0,
        parent: -1,
        next,
        frame_events: Vec::new(),
        sound_events: Vec::new(),
        clip,
    }
}

fn entry(graph: i16, animation: i16) -> Action {
    Action { label: "idle".into(), graph, animation }
}

fn mode_of(actions: Vec<Action>) -> Mode {
    Mode {
        label: "combat".into(),
        classes: vec![WeaponClass {
            label: "rifle".into(),
            types: vec![WeaponType {
                label: "any".into(),
                actions,
                overlays: Vec::new(),
                damage: Vec::new(),
                transitions: Vec::new(),
            }],
            ik: Vec::new(),
        }],
        ik: Vec::new(),
    }
}

/// The parent has nodes `root a b`.
fn parent_graph() -> Graph {
    Graph {
        path: "parent".into(),
        nodes: vec![flat_node("root"), flat_node("a"), flat_node("b")],
        animations: vec![
            flat_animation("p0", turning(&[0, 1, 2], 3), -1),
            flat_animation("p1", turning(&[0, 1, 2], 3), 0),
            flat_animation("p2", turning(&[0], 3), -1),
        ],
        ..Graph::default()
    }
}

/// The child has nodes `root b c`.
fn child_graph(actions: Vec<Action>) -> Graph {
    Graph {
        path: "child".into(),
        nodes: vec![flat_node("root"), flat_node("b"), flat_node("c")],
        animations: vec![flat_animation("own", turning(&[0], 3), -1)],
        modes: vec![mode_of(actions)],
        ..Graph::default()
    }
}

type Loader<'a> = &'a mut dyn FnMut(h3_map::TagId, &mut Vec<h3_map::TagId>) -> crate::Result<Graph>;

fn flatten_with(g: &mut Graph, entries: Vec<Inherit>, load: Loader<'_>) -> Vec<String> {
    let mut lost: Vec<String> = Vec::new();
    flatten(load, g, entries, &mut vec![h3_map::TagId(0)], &mut |what, n| {
        if n > 0 {
            lost.push(format!("{n} {what}"));
        }
    })
    .unwrap();
    lost
}

fn idles(g: &Graph) -> Vec<(i16, i16)> {
    g.modes[0].classes[0].types[0].actions.iter().map(|a| (a.graph, a.animation)).collect()
}

#[test]
fn ai_rig_requires_matching_nodes_and_an_idle_that_drives_the_model() {
    use crate::characters::check_ai_graph;
    use crate::model::{Node, RenderModel};

    let mut g = child_graph(vec![entry(-1, 0)]);
    let mut m = RenderModel::default();
    m.nodes = g.nodes.iter().map(|n| Node {
        name: n.name.clone(),
        parent: n.parent,
        first_child: n.first_child,
        next_sibling: n.next_sibling,
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        distance_from_parent: 0.0,
    }).collect();
    check_ai_graph(&m, &g).unwrap();
    m.nodes.swap(1, 2);
    assert!(check_ai_graph(&m, &g).is_err());
    m.nodes.swap(1, 2);
    m.nodes[1].parent = 0;
    assert!(check_ai_graph(&m, &g).is_err());
    m.nodes[1].parent = g.nodes[1].parent;
    for bad in [entry(0, 0), entry(-1, -1), entry(-1, 1)] {
        g.modes = vec![mode_of(vec![bad])];
        assert!(check_ai_graph(&m, &g).is_err());
    }
    g.modes = vec![mode_of(vec![entry(-1, 0)])];
    g.modes[0].label = "any".into();
    check_ai_graph(&m, &g).unwrap();
    g.animations[0].clip = Clip::rest(2, m.nodes.len());
    assert!(check_ai_graph(&m, &g).is_err());
}

#[test]
fn an_inherited_entry_resolves_to_an_appended_clip_with_nodes_remapped_by_name() {
    let mut g = child_graph(vec![entry(-1, 0), entry(0, 1), entry(0, 1), entry(0, 2)]);
    let id = h3_map::TagId(1);
    let mut loads = 0;
    let lost = flatten_with(&mut g, vec![Inherit { id: Some(id), map: Vec::new() }], &mut |got, _| {
        assert_eq!(got, id);
        loads += 1;
        Ok(parent_graph())
    });
    assert_eq!(loads, 1, "the parent is read once");
    // p1 and the p0 it links to were appended, then p2; p1 once for two entries.
    let names: Vec<&str> = g.animations.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["own", "p1", "p0", "p2"]);
    assert_eq!(idles(&g), [(-1, 0), (-1, 1), (-1, 1), (-1, 3)], "every entry is this graph's now");
    assert_eq!(g.animations[1].next, 2, "p1's link to p0 follows the appended copy");
    // p1 drove root, a, b; the child has root (0) and b (1), and no a.
    let p1 = &g.animations[1].clip;
    assert_eq!(p1.nodes, 3);
    assert_eq!(p1.animated_stream.as_ref().unwrap().channels[0], [0, 1]);
    let turn = |node: usize| p1.value(node, Kind::Rotation, 1).unwrap();
    assert!(close(turn(0), [0.0, 0.0, 0.1f32.sin(), 0.1f32.cos()], 1e-6), "root stays root");
    assert!(close(turn(1), [0.0, 0.0, 0.3f32.sin(), 0.3f32.cos()], 1e-6), "the parent's b is the child's b");
    assert!(p1.value(2, Kind::Rotation, 1).is_none(), "c is at rest: the parent has none");
    // `a` is lost from p1 and from p0, named.
    let dropped = lost.iter().filter(|l| l.contains("channels on nodes the child lacks")).count();
    assert_eq!(dropped, 2, "{lost:?}");
    // The appended clips write.
    convert(&g).unwrap();
}

#[test]
fn an_entry_into_a_graph_that_cannot_be_read_is_no_animation_and_counted() {
    let mut g = child_graph(vec![entry(0, 1), entry(1, 0), entry(0, -1)]);
    let lost = flatten_with(&mut g, vec![Inherit { id: Some(h3_map::TagId(1)), map: Vec::new() }], &mut |_, _| {
        Err(crate::invalid("gone"))
    });
    assert_eq!(idles(&g), [(-1, -1); 3]);
    assert_eq!(g.animations.len(), 1);
    assert!(lost.iter().any(|l| l.contains("could not be read")), "{lost:?}");
    assert!(lost.iter().any(|l| l.contains("mode tree entries of an inherited graph")), "{lost:?}");
}

/// A parent that inherits the graph being read is refused where the loop
/// closes, and the graph still gets the parent's clips.
#[test]
fn an_inheritance_cycle_is_guarded() {
    let mut g = child_graph(vec![entry(0, 0)]);
    let (me, other) = (h3_map::TagId(0), h3_map::TagId(1));
    let mut inner_lost: Vec<String> = Vec::new();
    let mut inner_loads = 0;
    flatten_with(&mut g, vec![Inherit { id: Some(other), map: Vec::new() }], &mut |got, stack| {
        assert_eq!(got, other);
        // The parent is read as `read_in` does: on the stack, then its own list.
        stack.push(got);
        let mut p = parent_graph();
        p.modes = vec![mode_of(vec![entry(0, 0)])];
        flatten(
            &mut |_, _| {
                inner_loads += 1;
                Ok(Graph::default())
            },
            &mut p,
            vec![Inherit { id: Some(me), map: Vec::new() }],
            stack,
            &mut |what, n| inner_lost.push(format!("{n} {what}")),
        )
        .unwrap();
        stack.pop();
        Ok(p)
    });
    assert_eq!(inner_loads, 0, "the graph being read is not read again");
    assert_eq!(inner_lost.iter().filter(|l| l.contains("inheritance cycles")).count(), 1, "{inner_lost:?}");
    assert_eq!(idles(&g), [(-1, 1)], "the child still got the parent's clip");
}

/// The entry's node map names a node the names do not.
#[test]
fn a_node_the_names_miss_goes_where_the_entry_map_puts_it() {
    let mut g = child_graph(vec![entry(0, 2)]);
    let mut p = parent_graph();
    p.nodes[0].name = "pelvis".into();
    flatten_with(&mut g, vec![Inherit { id: Some(h3_map::TagId(1)), map: vec![2, -1, -1] }], &mut |_, _| Ok(p.clone()));
    let clip = &g.animations[1].clip;
    assert_eq!(clip.animated_stream.as_ref().unwrap().channels[0], [2], "pelvis -> child node 2");
}

/// Every byte a clip's header promises is in its written blob: the sizes
/// add up, each stream's channel counts are the bits of its flag arrays and
/// size the stream's data, and Halo 2's sampler reads every frame.
fn assert_blob_holds_its_header(clip: &Clip, screen: bool, kind: AnimationType, what: &str) {
    let (blob, s, n) = encode(clip, screen, what).unwrap_or_else(|e| panic!("{what}: {e}"));
    let a = flag_array_bytes(clip.nodes);
    assert_eq!(blob.len(), s + n + 6 * a + clip.movement.len(), "{what}: sizes");
    let bits = |at: usize, k: usize| blob[at + k * a..at + (k + 1) * a].iter().map(|b| b.count_ones() as usize).sum::<usize>();
    let u32_at = |at: usize| u32::from_le_bytes(blob[at..at + 4].try_into().unwrap()) as usize;
    for (stream, len, flags, frames) in [(0, s, s + n, 1), (s, n, s + n + 3 * a, clip.frames)] {
        if len == 0 {
            assert_eq!(bits(flags, 0) + bits(flags, 1) + bits(flags, 2), 0, "{what}: flags without a stream");
            continue;
        }
        let counts = [blob[stream + 1] as usize, blob[stream + 2] as usize, blob[stream + 3] as usize];
        for k in 0..3 {
            assert_eq!(counts[k], bits(flags, k), "{what}: stream at {stream} channel {k} count vs flags");
        }
        let rot = if frames > 1 && screen { 16 } else { 8 };
        let want = 0x20 + counts[0] * rot * frames + counts[1] * 12 * frames + counts[2] * 4 * frames;
        assert!(len >= want, "{what}: stream at {stream} is {len} bytes, its header promises {want}");
        assert!(u32_at(stream + 0xc) <= len && u32_at(stream + 0x10) <= len, "{what}: channel offsets");
    }
    let r = h2_record(clip.nodes, clip.frames, kind, s, n);
    let h2 = AnimationClip::new(&r, blob).unwrap_or_else(|e| panic!("{what}: {e}"));
    for f in 0..clip.frames {
        h2.sample_frame(f).unwrap_or_else(|e| panic!("{what} frame {f}: {e}"));
    }
}

/// A clip of a codec not carried is left as a rest-pose clip that still
/// writes a header and data that agree (a static stream of no channels).
#[test]
fn a_clip_left_at_the_rest_pose_writes_a_valid_blob() {
    let (mut header, blob) = invented_member();
    header[0x14..0x18].copy_from_slice(&16u32.to_be_bytes());
    assert!(matches!(decode_member(&header, &blob, 2, 3, "pill"), Err(crate::Error::Unsupported(_))));
    let rest = Clip::rest(3, 2);
    assert_blob_holds_its_header(&rest, false, AnimationType::Base, "rest");
    assert_blob_holds_its_header(&rest, true, AnimationType::Base, "rest screen");
    let (_, s, n) = encode(&rest, false, "rest").unwrap();
    assert_eq!((s, n), (0x20, 0));
}

/// A stream past its clip's nodes or the header's byte counts is refused,
/// not written as flags and counts that disagree.
#[test]
fn a_stream_the_header_cannot_describe_is_refused() {
    let mut clip = turning(&[0, 3], 3);
    assert!(encode(&clip, false, "node past the count").is_err());
    clip = turning(&(0..256).collect::<Vec<_>>(), 256);
    assert!(encode(&clip, false, "256 channels").is_err());
}

/// A graph with a rest-pose clip and an inherited parent: every clip, own
/// and appended, writes a blob that holds its header.
#[test]
fn an_inherited_graph_with_a_rest_clip_writes_whole_blobs() {
    let mut parent = parent_graph();
    let mut still = Stream { codec: 1, ..Stream::default() };
    still.channels[0] = vec![0, 2];
    still.values[0] = vec![vec![[0.0, 0.0, 0.0, 1.0]]; 2];
    parent.animations[2].clip = Clip { frames: 3, nodes: 3, static_stream: Some(still), animated_stream: None, movement: Vec::new() };
    parent.animations[0].clip = Clip::rest(2, 3);
    let mut g = child_graph(vec![entry(0, 0), entry(0, 1), entry(0, 2)]);
    g.animations[0].clip = Clip::rest(3, 3);
    flatten_with(&mut g, vec![Inherit { id: Some(h3_map::TagId(1)), map: Vec::new() }], &mut |_, _| Ok(parent.clone()));
    assert_eq!(g.animations.len(), 4);
    for a in &g.animations {
        assert_eq!(a.clip.nodes, g.nodes.len(), "{}", a.name);
        for s in [&a.clip.static_stream, &a.clip.animated_stream].into_iter().flatten() {
            assert!(s.channels.iter().flatten().all(|&n| n < g.nodes.len()), "{}", a.name);
        }
        assert_blob_holds_its_header(&a.clip, a.screen.is_some(), AnimationType::Base, &a.name);
    }
    convert(&g).unwrap();
}

/// The elite's and the Spartan's graphs (the elite inherits weapon clips):
/// every clip writes a blob that holds its header.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_graph_blobs_hold_their_headers() {
    let Some(mut set) = guardian_set() else { return };
    for path in [ELITE_GRAPH, SPARTAN_GRAPH] {
        let id = set.main.find_tag(path, h3_map::FourCc::new("jmad").unwrap()).unwrap();
        let g = read(&mut set, id).unwrap();
        for a in &g.animations {
            assert_eq!(a.clip.nodes, g.nodes.len(), "{path}: {}", a.name);
            let kind = [AnimationType::Base, AnimationType::Overlay, AnimationType::Replacement][usize::from(a.kind)];
            assert_blob_holds_its_header(&a.clip, a.screen.is_some(), kind, &format!("{path}: {}", a.name));
        }
        eprintln!("{path}: {} animations, losses: {:?}", g.animations.len(), g.losses);
        convert(&g).unwrap();
    }
}

const ELITE_GRAPH: &str = "objects\\characters\\dervish\\dervish";

/// The player's Elite takes a weapon only if its graph has an `idle` for
/// the weapon's class: Halo 3's `dervish` inherits those clips, which are
/// appended at conversion.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_elite_graph_has_its_rifle_idle() {
    let Some(mut set) = guardian_set() else { return };
    let id = set.main.find_tag(ELITE_GRAPH, h3_map::FourCc::new("jmad").unwrap()).unwrap();
    let g = read(&mut set, id).unwrap();
    eprintln!("{} animations, losses: {:?}", g.animations.len(), g.losses);
    let mut seen = 0;
    for class in g.modes.iter().filter(|m| m.label == "combat").flat_map(|m| m.classes.iter()) {
        for ty in &class.types {
            for a in ty.actions.iter().filter(|a| a.label == "idle") {
                assert_eq!(a.graph, -1, "{}:{}", class.label, ty.label);
                assert!(a.animation >= 0 && (a.animation as usize) < g.animations.len(), "{}:{} idle", class.label, ty.label);
                seen += 1;
            }
        }
    }
    assert!(seen > 0, "no combat idle at all");
    let rifle = g.modes.iter().find(|m| m.label == "combat").and_then(|m| m.classes.iter().find(|c| c.label == "rifle")).unwrap();
    assert!(rifle.types.iter().flat_map(|t| &t.actions).any(|a| a.label == "idle" && a.animation >= 0));
    assert!(!g.losses.iter().any(|l| l.contains("mode tree entries of an inherited graph")), "{:?}", g.losses);
    convert(&g).unwrap();
}

// ---------------------------------------------------------------------------
// Sounds.

fn heard(index: i16, frame: i16, marker: &str) -> SoundEvent {
    SoundEvent { index, frame, marker: marker.into() }
}

fn sound_ref(n: u32, flags: u16) -> SoundRef {
    SoundRef { sound: Some(h3_map::TagId(n)), flags }
}

/// The sound events record `i` of the written graph holds: `(reference, frame)`.
fn events_of(root: &map::build::Block, i: usize) -> Vec<(u16, u16)> {
    let (_, records) = child(root, 0x2c);
    records
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            map::build::FixupKind::Block { count, child } if f.offset == (i * 0x6c + 0x54) as u32 => Some((*count, child)),
            _ => None,
        })
        .map(|(count, b)| {
            (0..count as usize)
                .map(|k| {
                    let e = &b.bytes[k * 8..];
                    (u16::from_le_bytes([e[0], e[1]]), u16::from_le_bytes([e[2], e[3]]))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A graph's sound references are written with their flags, the events of
/// a sound that has no stored tag are left out, and the rest index the
/// references that are kept.
#[test]
fn sound_events_keep_the_stored_references_and_drop_the_rest() {
    let mut g = child_graph(Vec::new());
    g.sounds = vec![sound_ref(1, 0b1001), sound_ref(2, 0), sound_ref(3, 0b10)];
    g.animations[0].sound_events = vec![heard(0, 4, ""), heard(1, 5, ""), heard(2, 6, "right_hand")];
    let ids = [Some(map::TagId(0xfc00_0000)), None, Some(map::TagId(0xfc00_0001))];
    let (root, _) = convert_with(&g, &ids).unwrap();
    let (n, refs) = child(&root, 0x14);
    assert_eq!(n, 2, "the sound with no stored tag has no reference");
    assert_eq!(u16::from_le_bytes([refs.bytes[8], refs.bytes[9]]), 0b1001, "the flags carry over");
    assert_eq!(u16::from_le_bytes([refs.bytes[0xc + 8], refs.bytes[0xc + 9]]), 0b10);
    let written: Vec<_> = refs
        .fixups
        .iter()
        .filter_map(|f| match f.kind {
            map::build::FixupKind::TagRef(id) => Some((f.offset, id)),
            _ => None,
        })
        .collect();
    assert_eq!(written, [(0, map::TagId(0xfc00_0000)), (0xc, map::TagId(0xfc00_0001))]);
    assert_eq!(events_of(&root, 0), [(0, 4), (1, 6)], "the third reference is the written second");
}

/// With no stored sounds the graph writes none (what `convert` does).
#[test]
fn a_graph_with_no_stored_sounds_writes_no_sound_blocks() {
    let mut g = child_graph(Vec::new());
    g.sounds = vec![sound_ref(1, 0)];
    g.animations[0].sound_events = vec![heard(0, 1, "")];
    let (root, _) = convert(&g).unwrap();
    assert!(root.fixups.iter().all(|f| f.offset != 0x14), "no sound references");
    assert!(events_of(&root, 0).is_empty());
}

/// An inherited animation's events index this graph's references: the
/// parent's are carried over, once each.
#[test]
fn an_inherited_animation_brings_its_sounds_along() {
    let mut g = child_graph(vec![entry(0, 1), entry(0, 0)]);
    g.sounds = vec![sound_ref(7, 0)];
    let mut parent = parent_graph();
    parent.sounds = vec![sound_ref(8, 1), sound_ref(7, 0)];
    parent.animations[0].sound_events = vec![heard(1, 2, "")];
    parent.animations[1].sound_events = vec![heard(0, 3, ""), heard(1, 4, "")];
    flatten_with(&mut g, vec![Inherit { id: Some(h3_map::TagId(1)), map: Vec::new() }], &mut |_, _| Ok(parent.clone()));
    let at = |name: &str| g.animations.iter().find(|a| a.name == name).unwrap();
    assert_eq!(g.sounds, [sound_ref(7, 0), sound_ref(8, 1)], "the parent's 7 is the child's 7");
    let idx = |name: &str| at(name).sound_events.iter().map(|e| (e.index, e.frame)).collect::<Vec<_>>();
    assert_eq!(idx("p1"), [(1, 3), (0, 4)]);
    assert_eq!(idx("p0"), [(0, 2)]);
}

/// A sound event whose index is -1 has no sound set and plays nothing in
/// Halo 3: it is not a loss. An index past the references still is.
#[test]
fn a_sound_event_with_no_sound_is_not_a_loss() {
    use SoundEventKind::*;
    assert_eq!(sound_event_kind(-1, 3), NoSound);
    assert_eq!(sound_event_kind(-1, 0), NoSound);
    assert_eq!(sound_event_kind(0, 3), Plays);
    assert_eq!(sound_event_kind(2, 3), Plays);
    assert_eq!(sound_event_kind(3, 3), PastReferences);
    assert_eq!(sound_event_kind(-2, 3), PastReferences);
    assert_eq!(sound_event_kind(0, 0), PastReferences);
}

#[test]
#[ignore = "reads graph members from the Halo 3 disc ($H3_ISO)"]
fn disc_chill_stripped_graph_matches_guardian_clips() {
    let Some(path) = iso_path() else { return };
    let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let mut set = h3_map::disc::open_set(open, "chill").unwrap();
    let name = r"objects\vehicles\shade\shade";
    let graph = h3_map::FourCc::new("jmad").unwrap();
    let id = set.main.find_tag(name, graph).unwrap();
    assert!(read(&mut set, id).is_err());
    let index = h3_map::disc::resource_index(open, |e| eprintln!("{e}")).unwrap();
    let mut tag = set.main.read_typed(id).unwrap();
    let mut rows = index.animation_group(name, &tag, 0).unwrap();
    assert_eq!(rows.len(), 5);
    let i = tag.root.def.index("animations").unwrap();
    let h3_map::Value::Block(clips) = &mut tag.root.values[i] else { panic!() };
    let clip = &mut clips.elements[0];
    clip.values[clip.def.index("production_checksum").unwrap()] = h3_map::Value::Int(1);
    assert!(index.animation_group(name, &tag, 0).unwrap().is_empty());
    assert!(indexed_group(name, 0, &[]).is_err());
    let bytes = &mut rows[1].1.primary.as_mut().unwrap().0;
    std::sync::Arc::make_mut(bytes)[0] ^= 1;
    assert!(indexed_group(name, 0, &rows).unwrap_err().to_string().contains("disagree"));

    set.resources = Some(std::sync::Arc::new(index));
    let got = read(&mut set, id).unwrap();
    let mut other = h3_map::disc::open_set(open, "guardian").unwrap();
    let original = other.main.find_tag(name, graph).unwrap();
    let expected = read(&mut other, original).unwrap();
    assert_eq!(got.animations.len(), 5);
    assert_eq!(got.animations.len(), expected.animations.len());
    for (local, reference) in got.animations.iter().zip(&expected.animations) {
        assert_eq!(local.name, reference.name);
        assert_eq!(local.clip, reference.clip);
    }
    assert_eq!(got.losses.iter().filter(|s| s.starts_with("empty animation resource")).count(), 4);
    convert(&got).unwrap();
}
