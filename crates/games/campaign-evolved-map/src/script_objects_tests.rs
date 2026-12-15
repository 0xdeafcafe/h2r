use super::*;

fn fixture(rows: &[(u32, u32, u64, u64, u64)]) -> Vec<u8> {
    let names = ["/Script/Invented", "Thing", "Default__Thing", "日本"];
    let mut b = (names.len() as u32).to_le_bytes().to_vec();
    let byte_count = names
        .iter()
        .enumerate()
        .map(|(i, s)| {
            if i == 3 {
                s.encode_utf16().count() * 2
            } else {
                s.len()
            }
        })
        .sum::<usize>();
    b.extend((byte_count as u32).to_le_bytes());
    b.extend(0xc164_0000u64.to_le_bytes());
    b.resize(b.len() + names.len() * 8, 0);
    for (i, s) in names.iter().enumerate() {
        let n = if i == 3 {
            s.encode_utf16().count()
        } else {
            s.len()
        };
        let mut header = (n as u16).to_be_bytes();
        if i == 3 {
            header[0] |= 0x80;
        }
        b.extend(header);
    }
    for (i, s) in names.iter().enumerate() {
        if i == 3 {
            for unit in s.encode_utf16() {
                b.extend(unit.to_le_bytes());
            }
        } else {
            b.extend(s.as_bytes());
        }
    }
    b.extend((rows.len() as u32).to_le_bytes());
    for &(name, number, id, outer, class) in rows {
        b.extend((name | 0x8000_0000).to_le_bytes());
        b.extend(number.to_le_bytes());
        b.extend(id.to_le_bytes());
        b.extend(outer.to_le_bytes());
        b.extend(class.to_le_bytes());
    }
    b
}

const PACKAGE: u64 = SCRIPT | 0x12_0000_0001;
const CLASS: u64 = SCRIPT | 0x23_0000_0001;
const CDO: u64 = SCRIPT | 0x34_0000_0001;

#[test]
fn resolves_full_identities_paths_numbers_and_default_classes() {
    let b = fixture(&[
        (0, 0, PACKAGE, NULL, NULL),
        (1, 0, CLASS, PACKAGE, NULL),
        (2, 0, CDO, PACKAGE, CLASS),
    ]);
    let objects = ScriptObjects::read(&b).unwrap();
    assert_eq!(
        objects.class_path(ObjectIndex { raw: CLASS }).unwrap(),
        "/Script/Invented.Thing"
    );
    assert_eq!(
        objects.path_from_payload(CLASS & MASK).unwrap(),
        "/Script/Invented.Thing"
    );
    assert_eq!(
        objects
            .cdo_class(ObjectIndex { raw: CDO })
            .unwrap()
            .as_deref(),
        Some("/Script/Invented.Thing")
    );
    assert_ne!(PACKAGE as u32, 0); // all three IDs share low bits; no u32 lookup is valid
    assert_eq!(objects.len(), 3);
    assert_eq!(
        objects.index_of("/script/invented.thing").unwrap().raw,
        CLASS
    );
    assert!(objects.index_of("/Script/Invented.Missing").is_err());
    let wide = ScriptObjects::read(&fixture(&[
        (0, 0, PACKAGE, NULL, NULL),
        (3, 2, CLASS, PACKAGE, NULL),
    ]))
    .unwrap();
    assert_eq!(
        wide.path(ObjectIndex { raw: CLASS }).unwrap(),
        "/Script/Invented.日本_1"
    );
}

#[test]
fn rejects_truncated_duplicate_missing_and_cyclic_rows() {
    let b = fixture(&[(0, 0, PACKAGE, NULL, NULL), (1, 0, CLASS, PACKAGE, NULL)]);
    for end in 0..b.len() {
        assert!(ScriptObjects::read(&b[..end]).is_err());
    }
    assert!(
        ScriptObjects::read(&fixture(&[
            (0, 0, PACKAGE, NULL, NULL),
            (1, 0, PACKAGE, NULL, NULL)
        ]))
        .is_err()
    );
    assert!(ScriptObjects::read(&fixture(&[(1, 0, CLASS, PACKAGE, NULL)])).is_err());
    assert!(
        ScriptObjects::read(&fixture(&[
            (0, 0, PACKAGE, CLASS, NULL),
            (1, 0, CLASS, PACKAGE, NULL)
        ]))
        .is_err()
    );
    assert!(ScriptObjects::read(&fixture(&[(0, 0, PACKAGE, NULL, CLASS)])).is_err());
}

#[test]
fn accepts_declared_utf16_alignment_padding_without_consuming_object_rows() {
    let mut b = fixture(&[(0, 0, PACKAGE, NULL, NULL), (3, 0, CLASS, PACKAGE, NULL)]);
    let strings = 16 + 4 * 8 + 4 * 2;
    let ascii = "/Script/Invented".len() + "Thing".len() + "Default__Thing".len();
    assert_eq!(ascii % 2, 1);
    b.insert(strings + ascii, 0);
    let declared = u32::from_le_bytes(b[4..8].try_into().unwrap()) + 1;
    b[4..8].copy_from_slice(&declared.to_le_bytes());
    let objects = ScriptObjects::read(&b).unwrap();
    assert_eq!(
        objects.path(ObjectIndex { raw: CLASS }).unwrap(),
        "/Script/Invented.日本"
    );
}

#[test]
fn installed_script_table_resolves_actual_wrapper_and_component_classes() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    let table = ScriptObjects::open(&Path::new(&paks).join("global.utoc")).unwrap();
    assert!(table.len() > 10_000);
    let mut container = Container::open(&Path::new(&paks).join("pakchunk0-Windows.utoc")).unwrap();
    let bytes = container.read_package("Meteorite/Content/Tags/objects/Weapons/rifle/assault_rifle/assault_rifle-weapon.uasset").unwrap();
    let package = crate::ZenPackage::read(&bytes).unwrap();
    assert_eq!(
        table.class_path(package.exports[0].class).unwrap(),
        "/Script/BlamSynchronization.BlamWeaponTagDataAsset"
    );
    assert_eq!(
        table
            .class_path(ObjectIndex {
                raw: 0x5243_1441_e817_de4d
            })
            .unwrap(),
        "/Script/BlamSynchronization.BlamMeshSynchronizationComponent"
    );
}
