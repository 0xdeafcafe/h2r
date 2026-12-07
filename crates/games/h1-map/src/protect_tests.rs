//! Protected maps (`protect`): invented Custom Edition maps rewritten the
//! way a protection tool rewrites one (Yoyorast Island V2's `ztpt` groups,
//! shared and out-of-range names, references with stale name addresses).

use crate::protect::{Evidence, made_up_name};
use crate::testing::*;
use crate::*;

const ZTPT: &[u8; 4] = b"ztpt";
const WEAP: usize = 6;
const SOSO: usize = 7;
const COLL: usize = 8;
const ITMC: usize = 9;
const JUNK: usize = 10;

fn id(i: usize) -> u32 {
    SCNR_ID + i as u32
}

/// A reference field: group, a name address that is not the target's, no
/// name length, the target's ID.
fn reference(g: &[u8; 4], target: usize) -> Vec<u8> {
    let mut r = vec![0u8; TAG_REF_LEN];
    put(&mut r, 0, group(g));
    put(&mut r, 4, 0x4044_1234);
    put(&mut r, 0xc, id(target));
    r
}

fn object(kind: u16) -> Vec<u8> {
    let mut d = vec![0u8; 0x40];
    d[0..2].copy_from_slice(&kind.to_le_bytes());
    d
}

fn shader(kind: u16) -> Vec<u8> {
    let mut d = vec![0u8; 0x40];
    d[0x24..0x26].copy_from_slice(&kind.to_le_bytes());
    d
}

/// The CE fixture with a weapon (object type 2), a model shader (shader
/// type 4), a collision model, an item collection whose data is `refs`,
/// and a tag nothing references.
fn map_with(refs: &[(&[u8; 4], usize)], weapon_type: u16) -> Built {
    let refs: Vec<u8> = refs.iter().flat_map(|&(g, t)| reference(g, t)).collect();
    build_with_extra_tags(
        &Opts {
            ce: true,
            ..Default::default()
        },
        vec![
            Spec {
                group: b"weap",
                parent: Some(b"item"),
                name: "weapons\\rifle\\rifle",
                data: Some(object(weapon_type)),
            },
            Spec {
                group: b"soso",
                parent: Some(b"shdr"),
                name: "weapons\\rifle\\shaders\\rifle",
                data: Some(shader(4)),
            },
            Spec {
                group: b"coll",
                parent: None,
                name: "weapons\\rifle\\rifle",
                data: Some(vec![7; 0x10]),
            },
            Spec {
                group: b"itmc",
                parent: None,
                name: "weapons\\rifle\\rifles",
                data: Some(refs),
            },
            Spec {
                group: b"coll",
                parent: None,
                name: "junk",
                data: Some(vec![9; 0x10]),
            },
        ],
    )
}

fn entry(i: usize) -> usize {
    HEADER_LEN + 0x28 + i * TAG_ENTRY_LEN
}

fn get(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// Rewrites tag `i` as a protector does: group `ztpt`, parents dropped.
fn strip_group(b: &mut Built, i: usize) {
    put(&mut b.file, entry(i), group(ZTPT));
    put(&mut b.file, entry(i) + 4, u32::MAX);
    put(&mut b.file, entry(i) + 8, u32::MAX);
}

fn name_address(b: &Built, i: usize) -> u32 {
    get(&b.file, entry(i) + 0x10)
}

fn set_name_address(b: &mut Built, i: usize, address: u32) {
    put(&mut b.file, entry(i) + 0x10, address);
}

/// The address just past the tag data.
fn end_address(b: &Built) -> u32 {
    CE_METADATA_BASE + get(&b.file, 0x14)
}

/// The fixture protected: the scenario, the weapon, the shader, the
/// collision model and the junk tag lose their groups; the weapon, shader
/// and collision model share one name; the junk tag's name is past the end
/// of the tag data, as Yoyorast Island V2's tag 1386 is.
fn protected(refs: &[(&[u8; 4], usize)], weapon_type: u16) -> Built {
    let mut b = map_with(refs, weapon_type);
    for i in [0, WEAP, SOSO, COLL, JUNK] {
        strip_group(&mut b, i);
    }
    let shared = name_address(&b, WEAP);
    for i in [SOSO, COLL] {
        set_name_address(&mut b, i, shared);
    }
    let end = end_address(&b);
    set_name_address(&mut b, JUNK, end);
    b
}

const REFS: [(&[u8; 4], usize); 3] = [(b"obje", WEAP), (b"shdr", SOSO), (b"coll", COLL)];

fn open(b: &Built) -> Result<H1Map> {
    H1Map::from_bytes(&b.file)
}

#[test]
fn a_protected_map_gets_its_groups_back_from_references_type_fields_and_the_scenario() {
    let m = open(&protected(&REFS, 2)).unwrap();
    let t = m.tags();
    assert_eq!(t[0].group, Group::SCENARIO);
    assert_eq!(t[WEAP].group, Group::new(b"weap"));
    assert_eq!(
        (t[WEAP].parent, t[WEAP].grandparent),
        (Group::new(b"item"), Group::new(b"obje"))
    );
    assert_eq!(t[SOSO].group, Group::new(b"soso"));
    assert_eq!(t[SOSO].parent, Group::new(b"shdr"));
    assert_eq!(t[COLL].group, Group::new(b"coll"));
    assert_eq!(t[COLL].parent, Group::NONE);
    let p = m.protection().expect("protected");
    let ids: Vec<usize> = p.regrouped.iter().map(|r| r.id.index() as usize).collect();
    assert_eq!(ids, [0, WEAP, SOSO, COLL]);
    let evidence: Vec<Evidence> = p.regrouped.iter().map(|r| r.by).collect();
    assert_eq!(
        evidence,
        [
            Evidence::Scenario,
            Evidence::TypeField,
            Evidence::TypeField,
            Evidence::Reference
        ]
    );
    assert!(p.regrouped.iter().all(|r| r.stored == Group::new(ZTPT)));
    // The scenario reads as one again: its structure BSPs are found.
    assert_eq!(m.structure_bsps().unwrap().len(), 2);
    assert!(p.line().starts_with(
        "protected map: 4 group(s) put back (1 by the scenario, 1 by references, 2 by type fields)"
    ));
}

#[test]
fn a_tag_nothing_references_keeps_its_stored_group_and_is_listed() {
    let m = open(&protected(&REFS, 2)).unwrap();
    let p = m.protection().unwrap();
    assert_eq!(p.unknown, [TagId(id(JUNK))]);
    assert_eq!(m.tags()[JUNK].group, Group::new(ZTPT));
    assert!(
        p.line()
            .contains("1 unreferenced tag(s) left with no Halo 1 group")
    );
}

#[test]
fn stripped_names_are_made_up_and_listed_and_real_ones_kept() {
    let m = open(&protected(&REFS, 2)).unwrap();
    let t = m.tags();
    assert_eq!(t[WEAP].name, r"protected\tiny\weap\0006");
    assert_eq!(t[SOSO].name, r"protected\tiny\soso\0007");
    assert_eq!(t[COLL].name, r"protected\tiny\coll\0008");
    // Past the end of the tag data, as Yoyorast Island V2's tag 1386.
    assert_eq!(t[JUNK].name, r"protected\tiny\ztpt\0010");
    assert_eq!(t[ITMC].name, r"weapons\rifle\rifles");
    assert_eq!(t[1].name, r"levels\test\tiny\tiny_a");
    let p = m.protection().unwrap();
    let renamed: Vec<usize> = p
        .renamed
        .iter()
        .map(|(id, _)| id.index() as usize)
        .collect();
    assert_eq!(renamed, [WEAP, SOSO, COLL, JUNK]);
    assert!(p.line().ends_with("4 stripped name(s) made up"));
}

#[test]
fn a_made_up_name_is_a_plain_path_under_the_map_name() {
    assert_eq!(
        made_up_name("Yoyorast Island V2", Group::new(b"hmt "), 3),
        r"protected\yoyorast island v2\hmt\0003"
    );
    assert_eq!(
        made_up_name(" a/b\\c ", Group::new(b"snd!"), 12),
        r"protected\a_b_c\snd!\0012"
    );
    assert_eq!(
        made_up_name("", Group::new(b"weap"), 1),
        r"protected\unnamed\weap\0001"
    );
}

#[test]
fn a_reference_in_a_structure_bsp_region_counts() {
    let mut b = protected(&REFS, 2);
    let (at, _) = b.bsps[0];
    b.file[at..at + TAG_REF_LEN].copy_from_slice(&reference(b"wind", JUNK));
    let m = open(&b).unwrap();
    assert_eq!(m.tags()[JUNK].group, Group::new(b"wind"));
    assert!(m.protection().unwrap().unknown.is_empty());
}

#[test]
fn an_object_reference_is_checked_against_the_type_field() {
    // A reference names the weapon as scenery; its type field says weapon.
    let refs = [(b"scen", WEAP), (b"shdr", SOSO), (b"coll", COLL)];
    let e = open(&protected(&refs, 2)).unwrap_err().to_string();
    assert!(
        e.contains(&format!(
            "tag {:08x} (stored group ztpt) is read as scen, weap",
            id(WEAP)
        )),
        "{e}"
    );
}

#[test]
fn two_groups_for_one_tag_are_refused_by_name() {
    let refs = [
        (b"obje", WEAP),
        (b"shdr", SOSO),
        (b"coll", COLL),
        (b"antr", COLL),
    ];
    let e = open(&protected(&refs, 2)).unwrap_err().to_string();
    assert!(e.contains("is read as antr, coll"), "{e}");
}

#[test]
fn an_object_type_no_group_has_is_refused_by_name() {
    let e = open(&protected(&REFS, 40)).unwrap_err().to_string();
    assert!(e.contains("has object type 40, which no group has"), "{e}");
}

#[test]
fn a_shader_reference_to_an_object_is_refused() {
    // Read as a shader by a `shdr` reference and as a weapon by an `obje` one.
    let refs = [
        (b"obje", WEAP),
        (b"shdr", WEAP),
        (b"shdr", SOSO),
        (b"coll", COLL),
    ];
    assert!(open(&protected(&refs, 2)).is_err());
}

#[test]
fn an_unprotected_map_with_a_name_past_the_tag_data_is_still_refused() {
    // Every group is a Halo 1 group, so the map is read as it is.
    let mut b = map_with(&REFS, 2);
    let end = end_address(&b);
    set_name_address(&mut b, ITMC, end);
    let e = open(&b).unwrap_err().to_string();
    assert_eq!(
        e,
        format!("tag data address range {end:#x}+0x1 exceeds {end:#x}")
    );
}

#[test]
fn an_unprotected_map_has_no_protection_report() {
    let m = open(&map_with(&REFS, 2)).unwrap();
    assert!(m.protection().is_none());
    assert_eq!(m.tags()[WEAP].name, r"weapons\rifle\rifle");
}
