//! Tests on invented Zen packages.

use super::testing::build_package;
use super::*;

#[test]
fn reads_an_invented_package() {
    let payload: Vec<u8> = (0..40u8).collect();
    let bytes = build_package("Invented-Package", "the-tag", &payload);
    let package = ZenPackage::read(&bytes).unwrap();

    assert_eq!(package.name, "Invented-Package");
    assert_eq!(package.names, vec!["Invented-Package", "the-tag"]);
    assert_eq!(package.imports.len(), 1);
    assert_eq!(package.imports[0].resolve(), ObjectRef::PackageImport { package: 0, export_hash: 0 });
    assert_eq!(package.export_hashes, vec![0x1122_3344_5566_7788]);
    assert_eq!(package.imported_package_ids, vec![0xABCD_1234_5678_9DEF]);
    assert_eq!(package.exports.len(), 1);
    assert_eq!(package.exports[0].name, "the-tag");
    assert_eq!(package.exports[0].class.resolve(), ObjectRef::ScriptImport(0));
    assert_eq!(package.bundle, vec![(0, 3)]);

    let read_back = package.export_payload(&bytes, 0).unwrap();
    assert_eq!(read_back, &payload[..]);
}

#[test]
fn rejects_short_and_versioned_packages() {
    assert!(matches!(ZenPackage::read(b"short"), Err(Error::Truncated(_))));
    let mut bytes = build_package("P", "t", b"payload");
    bytes[0] = 1; // versioning info present
    assert!(matches!(ZenPackage::read(&bytes), Err(Error::Format(_))));
}

#[test]
fn script_import_keeps_the_complete_identity() {
    let raw = 0x4162_064e_39b7_15c5;
    assert_eq!(ObjectIndex { raw }.resolve(), ObjectRef::ScriptImport(raw & ((1u64 << 62) - 1)));
}

#[test]
fn numbered_export_names_use_unreal_display_number() {
    let mut bytes = build_package("P", "t", b"payload");
    let export = u32::from_le_bytes(bytes[0x20..0x24].try_into().unwrap()) as usize;
    bytes[export + 20..export + 24].copy_from_slice(&3u32.to_le_bytes());
    assert_eq!(ZenPackage::read(&bytes).unwrap().exports[0].name,"t_2");
}
