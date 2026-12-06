//! Tests: sound scenery on an invented Halo 3 `ssce`, and (ignored)
//! Valhalla's (`$H3_ISO`).

use map::FourCC;
use map::build::FixupKind;
use tags::repo::TagKey;

use super::*;

const CREEK: &str = "sound\\levels\\riverworld\\water_creek\\water_creek";

fn creek() -> Source {
    Source {
        key: TagKey::new(FourCC(*b"ssce"), format!("halo3\\{CREEK}")),
        bounding_radius: 0.5,
        bounding_offset: [0.0, 0.0, 0.25],
        distance: [2.0, 9.0],
        cone: [std::f32::consts::PI; 2],
        attachments: vec![Attachment {
            group: "lsnd".into(),
            path: CREEK.into(),
            marker: String::new(),
            scales: Default::default(),
        }],
        model: false,
    }
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

#[test]
fn a_sound_scenery_attaches_its_converted_looping_sound() {
    let c = convert(&creek(), "halo3\\", &|_| true).unwrap();
    assert!(c.losses.is_empty(), "{:?}", c.losses);
    let root = &c.out.root;
    assert_eq!(root.bytes.len(), 0xcc, "Halo 2's ssce");
    assert_eq!(u16::from_le_bytes([root.bytes[0], root.bytes[1]]), 10, "object type: sound scenery");
    assert_eq!(f32_at(&root.bytes, 4), 0.5);
    assert_eq!([f32_at(&root.bytes, DISTANCE), f32_at(&root.bytes, DISTANCE + 4)], [2.0, 9.0]);
    assert_eq!(f32_at(&root.bytes, CONE), std::f32::consts::PI);
    assert_eq!(c.out.key, TagKey::new(FourCC(*b"ssce"), format!("halo3\\{CREEK}")));
    // The attachments block (obje +0x94): one element naming the lsnd.
    let lsnd = TagKey::new(FourCC(*b"lsnd"), format!("halo3\\{CREEK}"));
    let (count, child) = root
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { count, child } if f.offset == 0x94 => Some((*count, child)),
            _ => None,
        })
        .expect("an attachments block");
    assert_eq!(count, 1);
    let named: Vec<_> = child
        .fixups
        .iter()
        .filter_map(|f| match f.kind {
            FixupKind::TagRef(id) if f.offset == 0 => c.out.refs.key(id).cloned(),
            _ => None,
        })
        .collect();
    assert_eq!(named, [lsnd]);
    assert_eq!(i16::from_le_bytes([child.bytes[0xc], child.bytes[0xd]]), -1, "no change colour");
    assert_eq!(&child.bytes[0x10..0x18], &[0; 8], "no scale functions: always on");
}

#[test]
fn a_looping_sound_that_did_not_convert_is_named_and_none_left_is_refused() {
    let mut s = creek();
    s.attachments.push(Attachment { group: "lsnd".into(), path: "sound\\other".into(), marker: String::new(), scales: Default::default() });
    s.attachments.push(Attachment { group: "effe".into(), path: "fx\\spray".into(), marker: String::new(), scales: Default::default() });
    let c = convert(&s, "halo3\\", &|k| k.path.ends_with("water_creek")).unwrap();
    let lines = c.losses.join("\n");
    assert!(lines.contains("halo3\\sound\\other.lsnd: did not convert"), "{lines}");
    assert!(lines.contains("attachment effe fx\\spray"), "{lines}");
    let e = convert(&creek(), "halo3\\", &|_| false).unwrap_err().to_string();
    assert!(e.contains("would play nothing"), "{e}");
}

/// Valhalla's sound scenery: 77 placements on 12 `ssce`, each with one
/// `lsnd` of its own path and no model (2026-12-06 survey, docs/games/h3/notes/2026-12-06-sound-scenery-evidence.md).
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_valhalla_s_sound_scenery_each_attach_their_looping_sound() {
    let Some(iso) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&iso).map(std::io::BufReader::new), "riverworld").unwrap();
    let id = set.main.singleton(h3_map::FourCc::new("scnr").unwrap()).unwrap();
    let path = set.main.tag_name(id).unwrap().to_owned();
    let scnr = set.main.read_typed(id).unwrap();
    let src = crate::scenario::read(&set.main, &scnr.root, &path).unwrap();
    let placed: Vec<_> = src.placements.iter().filter(|p| p.block == "sound_scenery").collect();
    assert_eq!(placed.len(), 77);
    let creeks = placed.iter().filter(|p| p.object.as_ref().unwrap().name() == "water_creek").count();
    assert_eq!(creeks, 27);
    assert!(placed.iter().all(|p| p.sound.is_some()));
    let palette: std::collections::BTreeSet<_> = placed.iter().filter_map(|p| p.object.clone()).collect();
    assert_eq!(palette.len(), 12);
    for o in palette {
        let id = set.main.find_tag(&o.path, h3_map::FourCc::new("ssce").unwrap()).unwrap();
        let s = read(&mut set.main, id, "halo3\\").unwrap();
        assert!(!s.model, "{}", o.path);
        assert_eq!(s.looping_sounds().collect::<Vec<_>>(), [o.path.as_str()], "{}", o.path);
        assert!(s.distance[1] >= s.distance[0], "{}: {:?}", o.path, s.distance);
        let c = convert(&s, "halo3\\", &|_| true).unwrap();
        assert!(c.losses.is_empty(), "{}: {:?}", o.path, c.losses);
    }
}
