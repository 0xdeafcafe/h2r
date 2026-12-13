use super::*;
use crate::characters_tests::{Mem, block as source_block, float, read, word};
use tags::repo::TagFormat;

const FIRST: usize = 0x188;
const REGION: usize = FIRST + 0x70;
const PICK: usize = REGION + 0x18;
const STATE: usize = PICK + 2 * 0x24;

fn fixture() -> Mem {
    let mut b = vec![0; STATE + 0x20];
    source_block(&mut b, 0x64, 2, FIRST);
    for (i, at) in [FIRST, FIRST + 0x38].into_iter().enumerate() {
        word(&mut b, at, 1 + i as u32);
        b[at + 4..at + 20].fill(0xff);
        word(&mut b, at + 44, u32::MAX);
    }
    b[FIRST + 4] = 0;
    source_block(&mut b, FIRST + 20, 1, REGION);
    word(&mut b, REGION, 3);
    word(&mut b, REGION + 4, 0x0001_ffff);
    source_block(&mut b, REGION + 8, 2, PICK);
    word(&mut b, PICK + 4, 0xff02_0000);
    float(&mut b, PICK + 8, 1.0);
    source_block(&mut b, PICK + 12, 1, STATE);
    word(&mut b, PICK + 0x24, 4);
    word(&mut b, STATE + 4, 0xff00_0004);
    word(&mut b, STATE + 20, u32::MAX);
    float(&mut b, STATE + 28, 0.75);
    Mem(b)
}

fn fixture_records(mut memory: Mem) -> Result<(Vec<Record>, Vec<String>)> {
    let model = model::Model {
        flags: 0,
        node_list_checksum: 0,
        lod_cutoffs: [0.; 5],
        base_map_scale: [1.; 2],
        markers: vec![],
        nodes: vec![],
        regions: vec![model::Region {
            name: "helmet".into(),
            permutations: vec![model::Permutation {
                name: "on".into(),
                flags: 0,
                lods: [0; 5],
            }],
        }],
        geometries: vec![],
        shaders: vec![],
    };
    records(&read(&mut memory, "hlmt").root, &model, &|sid| {
        ["", "zeta", "alpha", "helmet", "on"]
            .get(sid as usize)
            .map(|s| s.to_string())
    })
}

fn rows<'a>(r: &'a Record, field: &str) -> &'a [Record] {
    let Some(Val::Block(rows)) = r.get(field) else {
        panic!("missing block {field}")
    };
    rows
}

fn round_trip(records: Vec<Record>) -> Record {
    let d = Defs::builtin().group(FourCC(*b"hlmt")).unwrap();
    let mut root = defs::default_record(d);
    root.set("variants", Val::Block(records)).unwrap();
    let built = defs::to_built_as(d, &root, TagFormat::Halo3, &mut |_| None).unwrap();
    defs::from_built(d, &built).unwrap()
}

#[test]
fn retains_indices_null_choices_and_zero_probabilities() {
    let (variants, losses) = fixture_records(fixture()).unwrap();
    assert!(losses.is_empty());
    let root = round_trip(variants);
    let variants = rows(&root, "variants");
    assert_eq!(variants[0].get("name"), Some(&Val::text("zeta")));
    assert_eq!(variants[1].get("name"), Some(&Val::text("alpha")));
    assert!(rows(&variants[1], "regions").is_empty());
    let region = &rows(&variants[0], "regions")[0];
    assert_eq!(region.bytes("@0x5", 1), Some(vec![1]));
    let picks = rows(region, "permutations");
    assert_eq!(picks[0].get("permutation"), Some(&Val::text("")));
    assert_eq!(picks[0].bytes("@0x4", 4), Some(vec![255, 2, 0, 0]));
    let state = &rows(&picks[0], "block_c")[0];
    assert_eq!(state.bytes("@0x4", 4), Some(vec![255, 0, 4, 0]));
    assert_eq!(
        state.bytes("@0x14", 4),
        Some(0.75f32.to_le_bytes().to_vec())
    );
    assert_eq!(picks[1].get("permutation"), Some(&Val::text("on")));
    assert_eq!(picks[1].get("probability"), Some(&Val::Float(0.0)));
}

#[test]
fn unshielded_states_never_replace_the_base_permutation() {
    let mut src = fixture();
    word(&mut src.0, STATE + 4, 0xff04_0000);
    let (variants, losses) = fixture_records(src).unwrap();
    assert_eq!(losses.len(), 1);
    assert!(losses[0].contains("zeta: region helmet unshielded state 0"));
    let root = round_trip(variants);
    let region = &rows(&rows(&root, "variants")[0], "regions")[0];
    let picks = rows(region, "permutations");
    assert_eq!(picks.len(), 2);
    assert!(rows(&picks[0], "block_c").is_empty());
    assert_eq!(picks[1].get("permutation"), Some(&Val::text("on")));
    for state in [0xff04_0005, 0xff84_0000, 0xff08_0000, 0x0204_0000] {
        let mut src = fixture();
        word(&mut src.0, STATE + 4, state);
        assert!(fixture_records(src).is_err(), "{state:#x}");
    }
}

#[test]
fn an_instance_group_loss_keeps_the_underlying_region_and_rejects_dangling_links() {
    let mut src = fixture();
    let at = src.0.len();
    src.0.resize(at + 0x18, 0);
    source_block(&mut src.0, 0x70, 1, at);
    word(&mut src.0, at, 3);
    word(&mut src.0, FIRST + 44, 0);
    let (variants, losses) = fixture_records(src).unwrap();
    assert_eq!(losses.len(), 1);
    assert!(losses[0].contains("zeta: instance group 0 (helmet)"));
    assert_eq!(rows(&variants[0], "regions").len(), 1);
    for dangling in [0, u32::MAX - 1] {
        let mut src = fixture();
        word(&mut src.0, FIRST + 44, dangling);
        assert!(fixture_records(src).is_err());
    }
}

#[test]
fn rejects_corrupt_variant_links_or_weights() {
    for (at, byte) in [
        (FIRST + 4, 1),
        (REGION + 4, 1),
        (PICK + 4, 0),
        (PICK + 0x24 + 4, 2),
    ] {
        let mut src = fixture();
        src.0[at] = byte;
        assert!(fixture_records(src).is_err(), "offset {at:#x}");
    }
    let mut src = fixture();
    float(&mut src.0, PICK + 8, f32::NAN);
    assert!(fixture_records(src).is_err());
}

#[test]
#[ignore = "reads the Sierra 117 actor models ($H3_ISO)"]
fn disc_sierra_actor_variant_indices() {
    let path = crate::tests::iso_path().expect("set H3_ISO");
    let mut set = h3_map::disc::open_set(
        || std::fs::File::open(&path).map(std::io::BufReader::new),
        "010_jungle",
    )
    .unwrap();
    let checks: &[(&str, usize, &[(usize, &str)], usize)] = &[
        (
            r"marine\marine",
            36,
            &[(14, "ma1"), (10, "ma2"), (11, "sg1"), (4, "johnson_combat")],
            2,
        ),
        (r"marine\marine_female\marine_female", 11, &[(0, "fem1")], 0),
        (
            r"elite\elite",
            12,
            &[
                (0, "minor_scl"),
                (1, "minor_dog"),
                (2, "major_scl"),
                (3, "major_dog"),
            ],
            0,
        ),
        (r"dervish\dervish_ai", 3, &[(0, "default_arb")], 4),
        (r"grunt\grunt", 5, &[(0, "minor"), (4, "heavy")], 0),
        (
            r"jackal\jackal",
            4,
            &[(0, "minor"), (1, "shieldless"), (2, "sniper"), (3, "major")],
            4,
        ),
        (r"brute\brute", 12, &[(7, "major"), (11, "captain_major")], 12),
    ];
    for &(name, count, expected, lost) in checks {
        let path = format!(r"objects\characters\{name}");
        let hlmt = super::super::find(&set, "hlmt", &path).unwrap();
        let source = set.main.read_typed(hlmt).unwrap();
        let mode = source.root.tag_ref("render_model").unwrap().datum;
        let m = crate::model::read(&mut set, mode, "halo3\\").unwrap();
        let (model, _) = crate::model::to_halo1_skinned(&m, false).unwrap();
        let (variants, losses) = convert(&mut set.main, hlmt, &model).unwrap();
        assert_eq!(losses.len(), lost, "{name}: {losses:?}");
        let root = round_trip(variants);
        let variants = rows(&root, "variants");
        assert_eq!(variants.len(), count);
        if name == r"jackal\jackal" {
            for (index, base) in [(0, "active"), (3, "major")] {
                let shield = &rows(&variants[index], "regions")[0];
                let pick = &rows(shield, "permutations")[0];
                assert_eq!(pick.get("permutation"), Some(&Val::text(base)));
                assert!(rows(pick, "block_c").is_empty());
                assert!(losses.iter().any(|loss| loss.contains(&format!(
                    "variant {}: region shield unshielded state 0 (inactive)", expected[index].1
                ))));
            }
        }
        for &(index, variant) in expected {
            assert_eq!(
                variants[index].get("name"),
                Some(&Val::text(variant)),
                "{name} variant {index}"
            );
        }
        for (src, dest) in source.root.block("variants").unwrap().iter().zip(variants) {
            let sid = src.int("name").unwrap() as u32;
            assert_eq!(
                dest.get("name"),
                Some(&Val::text(set.main.string_id(sid).unwrap()))
            );
            assert_eq!(
                rows(dest, "regions").len(),
                src.block("regions").unwrap().len()
            );
        }
    }
}
