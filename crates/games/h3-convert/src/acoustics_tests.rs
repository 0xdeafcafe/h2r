//! Tests: acoustics palettes on invented entries, the written structure's
//! palettes and cluster entries, and (ignored) Guardian's indoor and
//! outdoor clusters.

use map::FourCC;
use map::build::FixupKind;

use super::*;
use crate::tests::{above_origin, child, guardian, halo2_globals, invented};

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn u16_at(b: &[u8], at: usize) -> i16 {
    i16::from_le_bytes([b[at], b[at + 1]])
}

/// Guardian's two entries, by their fields.
fn outdoor_indoor() -> Vec<Entry> {
    let entry = |name: &str, env: &str, bg: &str| Entry {
        name: name.into(),
        environment: Some(format!("sound\\reverbs\\{env}")),
        environment_fields: [1.0, 0.2],
        background: Some(format!("sound\\levels\\x\\{bg}")),
        inside: None,
        cutoff: 3.0,
        scale_flags: 0,
        scales: [0.0, 0.0, 0.0],
        interpolation_time: 0.5,
    };
    vec![
        entry("outside", "jungle", "outside"),
        entry("inside", "hallway", "inside"),
    ]
}

#[test]
fn each_cluster_names_its_entry_s_background_and_environment_and_a_spill_its_parent_s() {
    let a = convert(&outdoor_indoor(), &[0, 1, -1, 0], &[1], "halo3\\").unwrap();
    assert_eq!(a.clusters, [[0, 0], [1, 1], [-1, -1], [0, 0], [1, 1]]);
    assert_eq!(
        a.census,
        [("outside".to_owned(), 2), ("inside".to_owned(), 1)]
    );
    assert!(a.lost.is_empty());
    assert_eq!(
        a.backgrounds[1].key,
        Some(TagKey::new(FourCC(*b"lsnd"), "halo3\\sound\\levels\\x\\inside"))
    );
    assert_eq!(
        a.environments[0].key,
        Some(TagKey::new(FourCC(*b"snde"), "halo3\\sound\\reverbs\\jungle"))
    );
    let b = &a.backgrounds[0].bytes;
    assert_eq!(b.len(), BACKGROUND_SOUND);
    assert!(b.starts_with(b"outside\0"));
    assert_eq!(f32_at(b, 0x44), 3.0, "cutoff");
    assert_eq!(f32_at(b, 0x58), 0.5, "fade time: Halo 3's interpolation time, seconds");
    let e = &a.environments[1].bytes;
    assert_eq!(e.len(), SOUND_ENVIRONMENT);
    assert!(e.starts_with(b"inside\0"));
    assert_eq!((f32_at(e, 0x28), f32_at(e, 0x2c)), (1.0, 0.2));
}

#[test]
fn an_entry_without_a_background_names_only_its_environment() {
    let mut entries = outdoor_indoor();
    entries[0].background = None;
    let a = convert(&entries, &[0, 1], &[], "halo3\\").unwrap();
    assert_eq!(a.backgrounds.len(), 1);
    assert_eq!(a.clusters, [[-1, 0], [0, 1]]);
}

#[test]
fn an_inside_sound_is_the_background_s_second_reference() {
    let mut entries = outdoor_indoor();
    entries[1].inside = Some("sound\\levels\\x\\in".into());
    entries[0].background = None;
    entries[0].inside = Some("sound\\levels\\x\\birds".into());
    entries[0].interpolation_time = 0.0;
    let a = convert(&entries, &[0, 1], &[], "halo3\\").unwrap();
    assert!(a.lost.is_empty(), "{:?}", a.lost);
    let lsnd = |p: &str| Some(TagKey::new(FourCC(*b"lsnd"), format!("halo3\\sound\\levels\\x\\{p}")));
    // An entry with only an inside sound still has a background element.
    assert_eq!(a.clusters, [[0, 0], [1, 1]]);
    assert_eq!((a.backgrounds[0].key.clone(), a.backgrounds[0].inside.clone()), (None, lsnd("birds")));
    assert_eq!((a.backgrounds[1].key.clone(), a.backgrounds[1].inside.clone()), (lsnd("inside"), lsnd("in")));
    assert_eq!(f32_at(&a.backgrounds[0].bytes, 0x58), MIN_FADE, "no fade: the least time, not Halo 2's 2 s");
    let (n, block) = Acoustics::palette(&a.backgrounds, BACKGROUND_SOUND, |_| TagId(7)).unwrap();
    assert_eq!(n, 2);
    let refs: Vec<u32> = block
        .fixups
        .iter()
        .filter(|f| matches!(f.kind, FixupKind::TagRef(_)))
        .map(|f| f.offset)
        .collect();
    assert_eq!(refs, [0x28, 0x64 + 0x20, 0x64 + 0x28], "the first element's background stays null");
    // Every environment is in the store; of the sounds, only these two.
    let kept = a.keeping(|k| &k.group.0 == b"snde" || k.path.ends_with("in") || k.path.ends_with("inside"));
    assert_eq!(kept.backgrounds.len(), 1, "an element with neither sound kept goes");
    assert_eq!(kept.clusters, [[-1, 0], [0, 1]]);
}

#[test]
fn unknown_scale_flags_are_named() {
    let mut entries = outdoor_indoor();
    entries[1].scale_flags = 0x13;
    let a = convert(&entries, &[1], &[], "halo3\\").unwrap();
    assert!(
        a.lost.iter().any(|w| w.contains("scale flags 0x10")),
        "{:?}",
        a.lost
    );
    assert_eq!(
        u32::from_le_bytes(a.backgrounds[1].bytes[0x48..0x4c].try_into().unwrap()),
        3
    );
}

#[test]
fn too_many_entries_or_an_index_past_the_palette_is_refused() {
    let many = vec![outdoor_indoor()[0].clone(); MAX_PALETTE + 1];
    assert!(
        convert(&many, &[0], &[], "halo3\\")
            .unwrap_err()
            .to_string()
            .contains("at most 64")
    );
    let e = convert(&outdoor_indoor(), &[2], &[], "halo3\\")
        .unwrap_err()
        .to_string();
    assert!(e.contains("cluster 0 names acoustics entry 2"), "{e}");
}

#[test]
fn an_element_the_store_lacks_is_left_out_and_its_clusters_name_none() {
    let a = convert(&outdoor_indoor(), &[0, 1, 0], &[], "halo3\\").unwrap();
    let k = a.backgrounds[0].key.clone().unwrap();
    let kept = a.keeping(|key| *key != k);
    assert_eq!(kept.backgrounds.len(), 1);
    assert_eq!(kept.environments.len(), 2);
    assert_eq!(kept.clusters, [[-1, 0], [0, 1], [-1, 0]]);
}

#[test]
fn the_written_structure_holds_the_palettes_and_each_cluster_s_entries() {
    let mut c = invented(above_origin());
    c.acoustics = convert(&outdoor_indoor(), &[1], &[], "halo3\\").unwrap();
    let w = c.written(&halo2_globals()).unwrap();
    for (at, len, n) in [(0xd4, BACKGROUND_SOUND, 2u32), (0xdc, SOUND_ENVIRONMENT, 2)] {
        let f = w
            .root
            .fixups
            .iter()
            .find(|f| f.offset == at)
            .expect("a palette");
        let FixupKind::Block { count, child } = &f.kind else {
            panic!("a block")
        };
        assert_eq!(*count, n);
        assert_eq!(child.bytes.len(), len * n as usize);
        let refs: Vec<u32> = child
            .fixups
            .iter()
            .filter(|f| matches!(f.kind, FixupKind::TagRef(_)))
            .map(|f| f.offset)
            .collect();
        assert_eq!(refs, [0x20, len as u32 + 0x20]);
    }
    let clusters = child(&w.root, 0x9c);
    assert_eq!(
        u16_at(&clusters.bytes, 0x72),
        1,
        "background sound: the inside entry"
    );
    assert_eq!(
        u16_at(&clusters.bytes, 0x74),
        1,
        "sound environment: the inside entry"
    );
    // The keys are the written tag's references.
    let [sbsp, _] = c.to_store(&halo2_globals()).unwrap();
    for k in c.acoustics.keys() {
        assert!(sbsp.tag.references().contains(k), "{k}");
    }
}

/// Guardian's 26 clusters: 11 outdoor (the `gaurdian` entry) and 15 inside
/// (`gaurdian_inside`); its extra clusters take their parents'.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_s_clusters_are_outdoor_or_inside() {
    let Some(c) = guardian() else { return };
    let a = &c.acoustics;
    eprintln!("census {:?}; lost {:?}", a.census, a.lost);
    assert_eq!(
        a.census,
        [
            ("gaurdian".to_owned(), 11),
            ("gaurdian_inside".to_owned(), 15)
        ]
    );
    assert_eq!(a.backgrounds.len(), 2);
    assert_eq!(a.environments.len(), 2);
    assert!(
        a.backgrounds[0]
            .key
            .as_ref()
            .unwrap()
            .path
            .ends_with("gaurdian\\gaurdian\\gaurdian")
    );
    assert!(a.environments[1].key.as_ref().unwrap().path.ends_with("jay_hallway"));
    assert_eq!(a.clusters.len(), c.sections.len());
    for (k, &p) in c.spill_parents.iter().enumerate() {
        assert_eq!(a.clusters[c.source_clusters + k], a.clusters[p as usize]);
    }
    assert!(
        a.clusters
            .iter()
            .all(|&[b, e]| b == e && (b == 0 || b == 1))
    );
}
