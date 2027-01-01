use super::*;
use std::io::Cursor;

const INDEX: usize = 0x1000;
const TAGS: usize = INDEX + 32 + 5 * 12;
const META: u32 = 0x9000_0000;
const BSP: u32 = 0x8001_0000;
fn put(b: &mut [u8], at: usize, value: u32) {
    b[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
fn id(slot: u32) -> TagId {
    TagId(0xa000_0000 | slot)
}

// Entirely invented layout and strings; no fixture comes from a game file.
fn fixture() -> Vec<u8> {
    let mut b = vec![0; 0x2000];
    b[..4].copy_from_slice(b"daeh");
    b[0x7fc..0x800].copy_from_slice(b"toof");
    for (o, v) in [
        (4, 8),
        (8, 0x2000),
        (16, 0x1000),
        (20, 0x200),
        (24, 0x600),
        (28, 0x800),
    ] {
        put(&mut b, o, v);
    }
    b[0x120..0x12e].copy_from_slice(b"02.09.27.09809");
    b[0x198..0x19c].copy_from_slice(b"test");
    // Two indexed strings plus a missing entry. Index order differs from blob order.
    put(&mut b, 0x164, 3);
    put(&mut b, 0x168, 12);
    put(&mut b, 0x16c, 0x820);
    put(&mut b, 0x170, 0x800);
    b[0x800..0x80c].copy_from_slice(b"alpha\0bravo\0");
    put(&mut b, 0x820, 6);
    put(&mut b, 0x824, 0);
    put(&mut b, 0x828, u32::MAX);
    // Deliberately share a name between classes.
    let names = b"same\0scene\0terrain\0light\0";
    b[0x900..0x900 + names.len()].copy_from_slice(names);
    put(&mut b, 0x2c0, 6);
    put(&mut b, 0x2c4, 0x900);
    put(&mut b, 0x2c8, names.len() as u32);
    put(&mut b, 0x2cc, 0x880);
    for (i, v) in [0, 5, 11, 19, 0, u32::MAX].into_iter().enumerate() {
        put(&mut b, 0x880 + i * 4, v);
    }
    let classes = [*b"matg", *b"scnr", *b"sbsp", *b"ltmp", *b"bitm"];
    for (i, c) in classes.into_iter().enumerate() {
        let at = INDEX + 32 + i * 12;
        put(&mut b, at, FourCC(c).as_u32());
        put(&mut b, at + 4, u32::MAX);
        put(&mut b, at + 8, u32::MAX);
        let t = TAGS + i * 16;
        put(&mut b, t, FourCC(c).as_u32());
        put(&mut b, t + 4, id(i as u32).0);
    }
    for (o, v) in [
        (0, 0x8000_0020),
        (4, 5),
        (8, 0x8000_005c),
        (12, id(1).0),
        (16, id(0).0),
        (24, 6),
        (28, FourCC(*b"tags").as_u32()),
    ] {
        put(&mut b, INDEX + o, v);
    }
    put(&mut b, TAGS + 8, META);
    put(&mut b, TAGS + 12, 16);
    put(&mut b, TAGS + 16 + 8, META + 0x20);
    put(&mut b, TAGS + 16 + 12, 0x300);
    put(&mut b, TAGS + 64 + 8, META + 0x500);
    put(&mut b, TAGS + 64 + 12, 16);
    b[TAGS + 80..TAGS + 96].fill(0xff);
    b[0x1200..0x1210].fill(0x42);
    put(&mut b, 0x1220 + 0x210, 1);
    put(&mut b, 0x1220 + 0x214, META + 0x400);
    for (o, v) in [
        (0, 0xa00),
        (4, 0x80),
        (8, BSP),
        (0x14, id(2).0),
        (0x1c, id(3).0),
    ] {
        put(&mut b, 0x1600 + o, v);
    }
    for (o, v) in [
        (0, 0x40),
        (4, BSP + 16),
        (8, BSP + 32),
        (12, FourCC(*b"sbsp").as_u32()),
    ] {
        put(&mut b, 0xa00 + o, v);
    }
    b[0xa10..0xa20].fill(0x55);
    b[0xa20..0xa40].fill(0x66);
    b
}
fn parse(b: Vec<u8>) -> Result<Map<Cursor<Vec<u8>>>> {
    Map::from_reader(Cursor::new(b))
}

#[test]
fn header_tables_identity_and_payloads() {
    let mut m = parse(fixture()).unwrap();
    assert_eq!(m.header().name, "test");
    assert_eq!(m.index_slots(), 6);
    assert_eq!(m.tags().len(), 5);
    assert_eq!(
        m.strings(),
        &[Some("bravo".into()), Some("alpha".into()), None]
    );
    assert_eq!(m.scenario().unwrap().id, id(1));
    assert_eq!(m.globals().unwrap().id, id(0));
    assert_eq!(m.tag("scene").unwrap().group, FourCC(*b"scnr"));
    assert!(matches!(m.tag("same"), Err(Error::AmbiguousName)));
    assert_eq!(
        m.tag(TagQuery::NameInGroup("same", FourCC(*b"bitm")))
            .unwrap()
            .id,
        id(4)
    );
    assert!(matches!(m.tag(0xb000_0000), Err(Error::TagNotFound))); // same slot, stale salt
    assert!(matches!(m.tag(TagId::NULL), Err(Error::TagNotFound)));
    assert_eq!(m.read_tag_bytes(id(0)).unwrap(), vec![0x42; 16]);
    assert_eq!(m.index_space().translate(0x8000_0020, 12).unwrap(), 0x1020);
    assert_eq!(m.file_offset(META + 0x20, 0x300).unwrap(), 0x1220);
}
#[test]
fn bsp_and_lightmap_use_their_own_address_space() {
    let mut m = parse(fixture()).unwrap();
    assert_eq!(m.tag(id(2)).unwrap().index_address, 0);
    assert_eq!(m.read_tag_bytes(id(2)).unwrap(), vec![0x55; 16]);
    assert_eq!(m.read_tag_bytes(id(3)).unwrap(), vec![0x66; 32]);
    assert!(m.file_offset(BSP + 16, 1).is_err());
    assert!(
        m.tag(id(2))
            .unwrap()
            .location
            .unwrap()
            .space
            .translate(BSP + 0x7f, 2)
            .is_err()
    );
}
#[test]
fn shared_cache_empty_bsp_is_not_an_empty_payload() {
    let mut b = fixture();
    put(&mut b, 0x1600, 0);
    let mut m = parse(b).unwrap();
    assert!(matches!(m.read_tag_bytes(id(2)), Err(Error::NoTagData)));
}
#[test]
fn regions_cannot_read_the_next_container_entry() {
    let mut b = vec![0xcc; 73];
    b.extend(fixture());
    b.extend(vec![0; 0x3000]);
    let m = Map::from_region(Cursor::new(b.clone()), 73, 0x2000).unwrap();
    assert_eq!(m.file_offset(META, 16).unwrap(), 0x1200);
    put(&mut b, 73 + 8, 0x3000);
    assert!(Map::from_region(Cursor::new(b), 73, 0x2000).is_err());
    assert!(Map::from_region(Cursor::new(fixture()), u64::MAX, 1).is_err());
}
#[test]
fn rejects_truncation_and_wrong_platform() {
    for len in [0, 4, 0x7ff, 0x1000, 0x1fff] {
        assert!(parse(fixture()[..len].to_vec()).is_err());
    }
    for at in [0, 0x7fc, INDEX + 28] {
        let mut b = fixture();
        b[at] ^= 1;
        assert!(parse(b).is_err());
    }
    let mut b = fixture();
    put(&mut b, 4, 7);
    assert!(matches!(parse(b), Err(Error::Unsupported(_))));
    let mut b = fixture();
    b[0x120] = b'1';
    assert!(matches!(parse(b), Err(Error::Unsupported(_))));
}
#[test]
fn rejects_corrupt_counts_pointers_names_and_salts() {
    for (at, v) in [
        (0x164, u32::MAX),
        (INDEX + 24, 65537),
        (INDEX + 8, 0x7fff_ffff),
        (0x820, 12),
        (0x820, u32::MAX - 1),
        (TAGS + 4, 0xa000_0007),
        (TAGS + 64 + 8, META + 0x600),
        (TAGS + 64 + 12, u32::MAX),
        (0x2c0, 5),
        (0x1600 + 0x14, 0xb000_0002),
        (0xa00 + 8, BSP - 1),
        (0xa00, 0x81),
    ] {
        let mut b = fixture();
        put(&mut b, at, v);
        assert!(parse(b).is_err(), "accepted mutation at {at:#x}");
    }
    let mut b = fixture();
    b[0x80b] = b'x';
    assert!(parse(b).is_err());
    let mut b = fixture();
    b[0x800] = 0xff;
    assert!(matches!(parse(b), Err(Error::Encoding(_))));
}
#[test]
fn supports_missing_names_and_empty_index() {
    let mut b = fixture();
    put(&mut b, 0x2c0, 0);
    let m = parse(b).unwrap();
    assert!(m.tags().iter().all(|t| t.name.is_none()));
    let mut b = fixture();
    put(&mut b, INDEX + 24, 0);
    put(&mut b, 0x2c0, 0);
    put(&mut b, INDEX + 12, u32::MAX);
    put(&mut b, INDEX + 16, u32::MAX);
    let m = parse(b).unwrap();
    assert!(m.tags().is_empty());
    assert!(m.metadata_space().is_none());
}
#[test]
fn raw_selectors_fourcc_and_nulls() {
    for (i, file) in [
        ResourceFile::Local,
        ResourceFile::MainMenu,
        ResourceFile::Shared,
        ResourceFile::SinglePlayerShared,
    ]
    .into_iter()
    .enumerate()
    {
        let p = RawPointer {
            file,
            offset: 0x1234,
        };
        assert_eq!(RawPointer::decode((i as u32) << 30 | 0x1234), Some(p));
        assert_eq!(p.encode(), (i as u32) << 30 | 0x1234);
    }
    assert_eq!(RawPointer::decode(u32::MAX), None);
    assert_eq!(
        FourCC::from_u32(u32::from_le_bytes(*b"!dns")).to_string(),
        "snd!"
    );
    assert_eq!("snd!".parse::<FourCC>().unwrap(), FourCC(*b"snd!"));
    assert!("abcdx".parse::<FourCC>().is_err());
}

#[test]
fn bsp_without_a_lightmap_uses_the_remaining_region() {
    let mut b = fixture();
    put(&mut b, 0x1600 + 0x1c, u32::MAX);
    put(&mut b, 0xa00 + 8, 0);
    let mut m = parse(b).unwrap();
    let bytes = m.read_tag_bytes(id(2)).unwrap();
    assert_eq!(bytes.len(), 0x30);
    assert_eq!(&bytes[..16], &[0x55; 16]);
    assert!(matches!(m.read_tag_bytes(id(3)), Err(Error::NoTagData)));
}

#[test]
fn bsps_can_reuse_virtual_addresses_without_aliasing_file_data() {
    let mut b = fixture();
    put(&mut b, INDEX + 24, 8);
    put(&mut b, 0x2c0, 0);
    put(&mut b, 0x1220 + 0x210, 2);
    let descriptor = b[0x1600..0x1644].to_vec();
    b[0x1644..0x1688].copy_from_slice(&descriptor);
    put(&mut b, 0x1644, 0xb00);
    put(&mut b, 0x1644 + 0x14, id(6).0);
    put(&mut b, 0x1644 + 0x1c, id(7).0);
    let header = b[0xa00..0xa10].to_vec();
    b[0xb00..0xb10].copy_from_slice(&header);
    b[0xb10..0xb20].fill(0x77);
    for (slot, class) in [(6, *b"sbsp"), (7, *b"ltmp")] {
        put(&mut b, TAGS + slot * 16, FourCC(class).as_u32());
        put(&mut b, TAGS + slot * 16 + 4, id(slot as u32).0);
    }
    let mut m = parse(b).unwrap();
    assert_eq!(m.read_tag_bytes(id(2)).unwrap(), vec![0x55; 16]);
    assert_eq!(m.read_tag_bytes(id(6)).unwrap(), vec![0x77; 16]);
    assert_eq!(
        m.tag(id(6))
            .unwrap()
            .location
            .unwrap()
            .file_offset()
            .unwrap(),
        0xb10
    );
}

#[test]
fn bsp_edits_are_bounded_to_a_resolved_region() {
    let mut m = parse(fixture()).unwrap();
    let loc = m.tag(id(2)).unwrap().location.unwrap();
    let mut editor = m.edit();
    let unknown = AddressSpace {
        file_offset: loc.space.file_offset + 1,
        ..loc.space
    };
    assert!(editor.patch_bsp(unknown, loc.address, &[1]).is_err());
    assert!(
        editor
            .patch_bsp(loc.space, loc.space.virtual_base, &[1])
            .is_err()
    );
    assert!(editor.patch_bsp(loc.space, BSP + 0x7f, &[1, 2]).is_err());
    editor.patch_bsp(loc.space, loc.address, &[0xab]).unwrap();
    assert!(editor.patch_bsp(loc.space, loc.address, &[0xcd]).is_err());

    let mut out = Cursor::new(Vec::new());
    editor.write_to(&mut out).unwrap();
    let mut saved = parse(out.into_inner()).unwrap();
    assert_eq!(saved.read_tag_bytes(id(2)).unwrap()[0], 0xab);
    assert_eq!(saved.read_tag_bytes(id(3)).unwrap(), vec![0x66; 32]);
}

#[test]
fn public_file_ranges_obey_declared_map_bounds_and_read_budget() {
    let raw = fixture();
    let mut container = vec![0xaa; 37];
    container.extend(&raw);
    container.extend([0xbb; 32]);
    let mut map = Map::from_region(Cursor::new(container), 37, raw.len() as u64 + 32).unwrap();
    assert_eq!(map.read_file_range(0x800, 5).unwrap(), b"alpha");
    assert!(map.read_file_range(0x1fff, 2).is_err());
    assert!(map.read_file_range(u64::MAX, 1).is_err());
    assert!(matches!(
        map.read_file_range(0, 64 * 1024 * 1024 + 1),
        Err(Error::Limit)
    ));
    assert!(map.read_file_range(0x2000, 0).unwrap().is_empty());
}

#[test]
fn lossless_writer_preserves_unknown_bytes_padding_and_container_bounds() {
    let mut bytes = fixture();
    bytes[0x300..0x700].fill(0x95); // uninterpreted header, not disposable padding
    bytes[0x1900..].fill(0x7b); // opaque raw/padding
    bytes.extend([0x56; 29]); // physical storage tail, beyond declared size
    let mut container = vec![0xcc; 37];
    container.extend(&bytes);
    container.extend([0xee; 100]);
    let mut map = Map::from_region(Cursor::new(container), 37, bytes.len() as u64).unwrap();
    let mut output = Vec::new();
    assert_eq!(map.write_to(&mut output).unwrap(), bytes.len() as u64);
    assert_eq!(output, bytes);
    let mut editor_output = Cursor::new(Vec::new());
    map.edit().write_to(&mut editor_output).unwrap();
    assert_eq!(editor_output.into_inner(), bytes);
}

#[test]
fn edits_rebuild_name_offsets_preserve_payloads_and_checksum_physical_tail() {
    let mut bytes = fixture();
    bytes.extend([0x89; 24]);
    let mut map = parse(bytes.clone()).unwrap();
    let mut edit = map.edit();
    edit.rename_tag(id(4), "new\\longer\\name").unwrap();
    edit.patch_tag(id(0), 3, &[7, 8, 9, 10]).unwrap();
    edit.patch_tag(id(2), 0, &[0xab]).unwrap(); // BSP-specific address space
    let mut output = Cursor::new(vec![0xcc; 37]);
    output.set_position(37);
    let size = edit.write_to(&mut output).unwrap();
    assert_eq!(output.position(), 37 + size);
    let result = &output.get_ref()[37..];
    let mut reread = Map::from_reader(Cursor::new(result)).unwrap();
    reread.validate_checksum().unwrap();
    assert_eq!(
        reread.tag(id(4)).unwrap().name.as_deref(),
        Some("new\\longer\\name")
    );
    assert_eq!(reread.strings(), map.strings());
    assert_eq!(
        reread.tag(id(0)).unwrap().name,
        map.tag(id(0)).unwrap().name
    );
    assert_eq!(reread.tag(id(0)).unwrap().index_address, META);
    assert_eq!(&reread.read_tag_bytes(id(0)).unwrap()[3..7], &[7, 8, 9, 10]);
    assert_eq!(reread.read_tag_bytes(id(2)).unwrap()[0], 0xab);
    assert_eq!(&result[INDEX..INDEX + 0x200], &bytes[INDEX..INDEX + 0x200]);
    assert_eq!(&result[0x2000..0x2018], &bytes[0x2000..]);
    assert!(reread.header().tag_names.data_offset as usize >= bytes.len());
    assert_eq!(reread.header().tag_names.index_offset % 512, 0);
    assert_eq!(size % 512, 0);
    assert_eq!(reread.header().tag_names.data_offset % 512, 0);
    // Only explicit patches and the documented header fields change in the old file.
    let allowed = [8..12, 0x2c0..0x2d4, 0x1203..0x1207, 0xa10..0xa11];
    for i in 0..bytes.len() {
        if !allowed.iter().any(|r| r.contains(&i)) {
            assert_eq!(result[i], bytes[i], "offset {i:#x}");
        }
    }
}

/// Added string IDs follow the map's own: the tables are rewritten (at the
/// end of this file, which takes no raw data) with every old entry first,
/// the old bytes stay, and the values encode index and length.
#[test]
fn added_string_ids_follow_the_maps_own() {
    let bytes = fixture();
    let mut map = parse(bytes.clone()).unwrap();
    let old = map.strings().to_vec();
    let mut edit = map.edit();
    let first = old.iter().flatten().next().unwrap().clone();
    assert!(edit.add_string(&first).is_err(), "already there");
    assert!(edit.add_string("").is_err());
    assert!(edit.add_string("a\0b").is_err());
    assert!(edit.add_string(&"x".repeat(0x80)).is_err());
    let a = edit.add_string("brand_new").unwrap();
    assert!(edit.add_string("brand_new").is_err(), "already added");
    let b = edit.add_string("second").unwrap();
    assert_eq!(a, 9 << 24 | old.len() as u32);
    assert_eq!(b, 6 << 24 | (old.len() + 1) as u32);
    edit.rename_tag(id(4), "renamed").unwrap();
    let mut out = Cursor::new(Vec::new());
    edit.write_to(&mut out).unwrap();
    let out = out.into_inner();
    let mut reread = Map::from_reader(Cursor::new(out.clone())).unwrap();
    reread.validate_checksum().unwrap();
    let mut want = old.clone();
    want.extend([Some("brand_new".to_owned()), Some("second".to_owned())]);
    assert_eq!(reread.strings(), &want[..]);
    assert_eq!(reread.tag(id(4)).unwrap().name.as_deref(), Some("renamed"));
    let h = reread.header();
    assert!(h.strings.index_offset as usize >= bytes.len());
    assert_eq!(h.fixed_strings_offset % 512, 0);
    let slot = h.fixed_strings_offset as usize + old.len() * 0x80;
    assert_eq!(&out[slot..slot + 10], b"brand_new\0");
    // The old file's bytes change only in the header's table fields.
    let allowed = [8..12, 0x160..0x174, 0x2c0..0x2d4];
    for i in 0..bytes.len() {
        if !allowed.iter().any(|r| r.contains(&i)) {
            assert_eq!(out[i], bytes[i], "offset {i:#x}");
        }
    }
}

#[test]
fn edits_reject_stale_handles_bounds_overlaps_and_nuls() {
    let mut map = parse(fixture()).unwrap();
    let mut edit = map.edit();
    assert!(edit.patch_tag(TagId(0xb0000000), 0, &[1]).is_err());
    assert!(edit.patch_tag(id(0), u32::MAX, &[1]).is_err());
    assert!(edit.patch_tag(id(0), 15, &[1, 2]).is_err());
    assert!(edit.rename_tag(id(0), "bad\0name").is_err());
    edit.patch_tag(id(0), 3, &[1, 2, 3]).unwrap();
    assert!(edit.patch_tag(id(0), 4, &[4]).is_err());
    assert!(edit.patch_tag(id(0), 2, &[4, 5]).is_err());
    edit.patch_tag(id(0), 6, &[4]).unwrap();
}

#[test]
fn renamed_sparse_and_stripped_tables_keep_missing_distinct_from_empty() {
    for stripped in [false, true] {
        let mut bytes = fixture();
        if stripped {
            put(&mut bytes, 0x2c0, 0);
        }
        let mut map = parse(bytes).unwrap();
        let mut edit = map.edit();
        edit.rename_tag(id(0), "").unwrap();
        let mut output = Cursor::new(Vec::new());
        edit.write_to(&mut output).unwrap();
        let mut result = Map::from_reader(output).unwrap();
        assert_eq!(result.tag(id(0)).unwrap().name.as_deref(), Some(""));
        assert_eq!(result.index_slots(), 6);
        if stripped {
            assert!(result.tag(id(1)).unwrap().name.is_none());
        }
        let table = result.header().tag_names;
        let last = result
            .read_file_range(u64::from(table.index_offset) + 20, 4)
            .unwrap();
        assert_eq!(last, u32::MAX.to_le_bytes());
        result.validate_checksum().unwrap();
    }
}

#[test]
fn checksum_detects_raw_mutation_and_includes_storage_padding() {
    let mut bytes = fixture();
    bytes.extend([0x12; 8]);
    let expected = checksum::engine_xor(&bytes[0x800..]);
    put(&mut bytes, 0x2d0, expected);
    parse(bytes.clone()).unwrap().validate_checksum().unwrap();
    bytes[0x1900] ^= 1;
    assert!(parse(bytes.clone()).unwrap().validate_checksum().is_err());
    bytes[0x1900] ^= 1;
    bytes[0x2000] ^= 1;
    assert!(parse(bytes).unwrap().validate_checksum().is_err());
}

#[test]
fn patch_crossing_stream_chunks_and_writes_report_io_failure() {
    let mut bytes = fixture();
    bytes.resize(0x110000, 0);
    put(&mut bytes, 8, 0x110000);
    put(&mut bytes, 0x18, 0x110000 - 0x1200);
    // Make the last ordinary tag straddle the writer's first body chunk.
    put(&mut bytes, TAGS + 64 + 8, META + 0x1007fc - 0x1200);
    let mut map = parse(bytes.clone()).unwrap();
    let mut edit = map.edit();
    edit.patch_tag(id(4), 0, &[0x57; 16]).unwrap();
    let mut output = Cursor::new(Vec::new());
    edit.write_to(&mut output).unwrap();
    assert_eq!(&output.get_ref()[0x1007fc..0x10080c], &[0x57; 16]);
    let mut reread = Map::from_reader(output).unwrap();
    reread.validate_checksum().unwrap();
    let mut short = [0; 8];
    assert!(map.write_to(&mut short.as_mut_slice()).is_err());
}

#[test]
fn name_rebuild_preserves_names_even_for_null_index_slots() {
    let mut bytes = fixture();
    put(&mut bytes, 0x880 + 5 * 4, 0); // null slot with an existing name
    let mut map = parse(bytes).unwrap();
    let mut edit = map.edit();
    edit.rename_tag(id(1), "different").unwrap();
    let mut out = Cursor::new(Vec::new());
    edit.write_to(&mut out).unwrap();
    let mut map = Map::from_reader(out).unwrap();
    let table = map.header().tag_names;
    let index = map.read_file_range(table.index_offset.into(), 24).unwrap();
    let offset = u32::from_le_bytes(index[20..24].try_into().unwrap());
    let value = map
        .read_file_range(u64::from(table.data_offset) + u64::from(offset), 5)
        .unwrap();
    assert_eq!(value, b"same\0");
}

#[test]
fn hostile_tables_are_rejected_before_writing_an_unreadable_map() {
    // (string index offset, string data offset): tables crossing the header
    // (rewritten on write) must be rejected, not silently corrupted.
    for (index, data) in [(0x2d2, 0x800), (0x820, 0x2cb)] {
        let mut bytes = fixture();
        put(&mut bytes, 0x16c, index);
        put(&mut bytes, 0x170, data);
        let mut map = parse(bytes).unwrap();
        let mut edit = map.edit();
        edit.rename_tag(id(0), "x").unwrap();
        assert!(edit.write_to(&mut Cursor::new(Vec::new())).is_err());
        let mut edit = map.edit();
        edit.patch_tag(id(0), 0, &[1]).unwrap();
        assert!(edit.write_to(&mut Cursor::new(Vec::new())).is_err());
    }
}

#[test]
fn patches_over_the_index_or_tables_are_rejected() {
    // String index at 0x1215..0x1221 overlaps the first byte of tag 1's payload.
    let mut bytes = fixture();
    put(&mut bytes, 0x16c, 0x1215);
    bytes[0x1215..0x1221].fill(0xff);
    let mut map = parse(bytes).unwrap();
    let mut edit = map.edit();
    assert!(edit.patch_tag(id(1), 0, &[1]).is_err());
    edit.patch_tag(id(0), 0, &[1]).unwrap();
}

#[test]
fn low_offset_patch_is_rejected_by_the_header_guard() {
    let mut bytes = fixture();
    put(&mut bytes, 0x1600, 0x400); // BSP payload now starts inside the header
    let moved = bytes[0xa00..0xa40].to_vec();
    bytes[0x400..0x440].copy_from_slice(&moved);
    let mut map = parse(bytes).unwrap();
    let mut edit = map.edit();
    assert!(edit.patch_tag(id(2), 0, &[1]).is_err());
}

fn sized_multiplayer(len: usize) -> Map<Cursor<Vec<u8>>> {
    let mut bytes = fixture();
    bytes.resize(len, 0);
    put(&mut bytes, 8, len as u32);
    put(&mut bytes, 0x140, 1);
    parse(bytes).unwrap()
}

#[test]
fn multiplayer_and_the_menu_have_the_native_limits() {
    use crate::writer::{
        NATIVE_CAMPAIGN_FILE_LIMIT, NATIVE_MAINMENU_FILE_LIMIT, NATIVE_MULTIPLAYER_FILE_LIMIT,
        cache_size_limit,
    };
    assert_eq!(NATIVE_MULTIPLAYER_FILE_LIMIT, 200 << 20);
    assert_eq!(
        cache_size_limit(CacheType::Multiplayer).unwrap(),
        u64::from(NATIVE_MULTIPLAYER_FILE_LIMIT)
    );
    assert_eq!(
        cache_size_limit(CacheType::MainMenu).unwrap(),
        u64::from(NATIVE_MAINMENU_FILE_LIMIT)
    );
    assert_eq!(cache_size_limit(CacheType::Campaign).unwrap(), 0x1180_0000);
    assert_eq!(cache_size_limit(CacheType::Shared).unwrap(), 0x0b40_0000);
    assert_eq!(NATIVE_CAMPAIGN_FILE_LIMIT, 520 << 20);
    assert_eq!(crate::writer::NATIVE_STORE_CAMPAIGN_FILE_LIMIT, 640 << 20);
    // A store campaign reaches 1,000 MiB only through a slot view.
    assert_eq!(crate::writer::store_campaign_file_limit(true), 1000 << 20);
    assert_eq!(
        crate::writer::store_campaign_file_limit(false),
        crate::writer::NATIVE_STORE_CAMPAIGN_FILE_LIMIT
    );
    // Under the validator's absolute bound (0x12289b).
    assert!(NATIVE_MULTIPLAYER_FILE_LIMIT < NATIVE_CAMPAIGN_FILE_LIMIT);
    // A store multiplayer level's slot reaches the bound, no further.
    assert_eq!(crate::writer::NATIVE_STORE_MULTIPLAYER_FILE_LIMIT, NATIVE_CAMPAIGN_FILE_LIMIT);
    // Tag memory follows the arena's growth; the file limits do not. At
    // today's growth and at the raised one, every type's metadata bound
    // fits in its file, and multiplayer takes the campaign's.
    use crate::arena::{GROWTH, RAISED_GROWTH};
    use crate::writer::{MULTIPLAYER_METADATA_BOUND, max_metadata_size, max_metadata_size_for};
    assert_eq!(max_metadata_size(CacheType::Multiplayer).unwrap(), MULTIPLAYER_METADATA_BOUND);
    for growth in [GROWTH, RAISED_GROWTH] {
        let campaign = max_metadata_size_for(CacheType::Campaign, growth).unwrap();
        assert_eq!(max_metadata_size_for(CacheType::Multiplayer, growth).unwrap(), campaign);
        for t in [CacheType::Campaign, CacheType::Multiplayer, CacheType::MainMenu, CacheType::Shared] {
            let memory = u64::from(max_metadata_size_for(t, growth).unwrap());
            assert!(memory < cache_size_limit(t).unwrap(), "{t:?} at {growth:#x}");
        }
    }
    assert_eq!(
        max_metadata_size_for(CacheType::Campaign, RAISED_GROWTH).unwrap(),
        max_metadata_size(CacheType::Campaign).unwrap() + (RAISED_GROWTH - GROWTH)
    );
    assert!(max_metadata_size_for(CacheType::Campaign, GROWTH + 0x1000).is_err());
}

#[test]
fn engine_size_limits_apply_to_source_and_edited_output() {
    const LIMIT: usize = crate::writer::NATIVE_MULTIPLAYER_FILE_LIMIT as usize;
    // Source over the limit.
    let mut map = sized_multiplayer(LIMIT + 512);
    let mut edit = map.edit();
    edit.patch_tag(id(0), 0, &[1]).unwrap();
    assert!(edit.write_to(&mut Cursor::new(Vec::new())).is_err());
    // Exactly at the limit: a patch fits, a rename (appends) does not.
    let mut map = sized_multiplayer(LIMIT);
    let mut edit = map.edit();
    edit.patch_tag(id(0), 0, &[1]).unwrap();
    assert_eq!(
        edit.write_to(&mut Cursor::new(Vec::new())).unwrap(),
        LIMIT as u64
    );
    let mut edit = map.edit();
    edit.rename_tag(id(0), "x").unwrap();
    assert!(edit.write_to(&mut Cursor::new(Vec::new())).is_err());
}

/// New strings on a map whose metadata ends the file: their tables go
/// before the index, so the metadata still ends it and the result takes
/// another edit.
#[test]
fn a_map_with_new_strings_can_still_grow() {
    let mut map = parse(fixture_at_end()).unwrap();
    let old = map.strings().to_vec();
    let mut edit = map.edit();
    edit.add_string("brand_new").unwrap();
    assert_eq!(edit.append_metadata(&[1; 5], 16).unwrap(), META + 0x600);
    edit.patch_metadata(META + 0x20, &[9]).unwrap();
    let mut out = Cursor::new(Vec::new());
    edit.write_to(&mut out).unwrap();
    let mut reread = parse(out.into_inner()).unwrap();
    reread.validate_checksum().unwrap();
    assert_eq!(reread.raw_append_refusal(), None);
    let mut want = old.clone();
    want.push(Some("brand_new".to_owned()));
    assert_eq!(reread.strings(), &want[..]);
    let at = reread.file_offset(META + 0x600, 5).unwrap();
    assert_eq!(reread.read_file_range(at, 5).unwrap(), [1; 5]);
    assert_eq!(reread.read_tag_bytes(id(1)).unwrap()[0], 9);
    for (a, b) in reread.tags().iter().zip(map.tags()) {
        assert_eq!((a.index_address, &a.name), (b.index_address, &b.name));
    }

    let mut edit = reread.edit();
    edit.add_string("another").unwrap();
    let at = edit.append_metadata(&[2; 3], 16).unwrap();
    let mut out = Cursor::new(Vec::new());
    edit.write_to(&mut out).unwrap();
    let mut again = parse(out.into_inner()).unwrap();
    want.push(Some("another".to_owned()));
    assert_eq!(again.strings(), &want[..]);
    let at = again.file_offset(at, 3).unwrap();
    assert_eq!(again.read_file_range(at, 3).unwrap(), [2; 3]);
}

/// The fixture with its ordinary metadata ending the file, as in retail maps.
fn fixture_at_end() -> Vec<u8> {
    let mut b = fixture();
    b.truncate(0x1800);
    put(&mut b, 8, 0x1800);
    b
}

#[test]
fn appended_metadata_grows_the_region_and_moves_nothing() {
    let bytes = fixture_at_end();
    let mut map = parse(bytes.clone()).unwrap();
    let mut edit = map.edit();
    assert_eq!(edit.append_metadata(&[1; 5], 4).unwrap(), META + 0x600);
    assert_eq!(edit.append_metadata(&[2; 3], 16).unwrap(), META + 0x610);
    assert_eq!(edit.appended_len(), 0x13);
    // A patch by address, inside a tag and between tags.
    edit.patch_metadata(META + 0x20, &[9]).unwrap();
    edit.patch_metadata(META + 0x10, &[8, 8]).unwrap();
    edit.rename_tag(id(4), "renamed").unwrap();
    let mut out = Cursor::new(Vec::new());
    let n = edit.write_to(&mut out).unwrap();
    let result = out.into_inner();
    assert_eq!(n as usize, result.len());
    let word = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    assert_eq!(word(&result, 0x18), 0x1600);
    assert_eq!(word(&result, 0x1c), 0x1800);
    // The renamed tables follow the appended page.
    assert_eq!(word(&result, 0x2c4), 0x2800);
    assert_eq!(word(&result, 8) as usize, result.len());
    let allowed = [
        8..12,
        0x18..0x20,
        0x2c0..0x2d4,
        0x1210..0x1212,
        0x1220..0x1221,
    ];
    for i in 0..bytes.len() {
        if !allowed.iter().any(|r| r.contains(&i)) {
            assert_eq!(result[i], bytes[i], "offset {i:#x}");
        }
    }
    assert_eq!(&result[0x1800..0x1805], &[1; 5]);
    assert_eq!(&result[0x1805..0x1810], &[0; 11]);
    assert_eq!(&result[0x1810..0x1813], &[2; 3]);
    assert!(result[0x1813..0x2800].iter().all(|&b| b == 0));
    let mut reread = parse(result).unwrap();
    reread.validate_checksum().unwrap();
    let space = reread.metadata_space().unwrap();
    assert_eq!((space.virtual_base, space.size), (META, 0x1600));
    let at = reread.file_offset(META + 0x610, 3).unwrap();
    assert_eq!(reread.read_file_range(at, 3).unwrap(), [2; 3]);
    assert_eq!(reread.read_tag_bytes(id(1)).unwrap()[0], 9);
    assert_eq!(reread.tag(id(4)).unwrap().name.as_deref(), Some("renamed"));
    // Existing tags keep their addresses.
    for (a, b) in reread.tags().iter().zip(map.tags()) {
        assert_eq!(a.index_address, b.index_address);
    }
}

#[test]
fn a_moved_tag_reads_from_its_new_copy_and_nothing_else_changes() {
    let bytes = fixture_at_end();
    let mut map = parse(bytes.clone()).unwrap();
    let mut edit = map.edit();
    // The bitmap (slot 4, 16 bytes at META + 0x500) grows to 0x30 bytes.
    let copy: Vec<u8> = (0u8..0x30).collect();
    let at = edit.next_metadata_address(16).unwrap();
    assert_eq!(at, META + 0x600);
    // Not appended yet: the range is refused.
    assert!(edit.move_tag(id(4), at, 0x30).is_err());
    assert_eq!(edit.append_metadata(&copy, 16).unwrap(), at);
    // Past the appended bytes, the first slot and a BSP are refused.
    assert!(edit.move_tag(id(4), at, 0x31).is_err());
    assert!(edit.move_tag(id(0), at, 0x30).is_err());
    assert!(edit.move_tag(id(2), at, 0x30).is_err());
    edit.move_tag(id(4), at, 0x30).unwrap();
    // The entry is patched once.
    assert!(edit.move_tag(id(4), at, 0x30).is_err());
    let mut out = Cursor::new(Vec::new());
    edit.write_to(&mut out).unwrap();
    let result = out.into_inner();
    let mut reread = parse(result.clone()).unwrap();
    reread.validate_checksum().unwrap();
    let t = reread.tag(id(4)).unwrap().clone();
    assert_eq!((t.index_address, t.index_size), (META + 0x600, 0x30));
    assert_eq!(reread.read_tag_bytes(id(4)).unwrap(), copy);
    // Only the header sizes and the entry's address and size changed; the
    // old copy stays as it was.
    let entry = TAGS + 64 + 8;
    let allowed = [8..12, 0x18..0x20, 0x2d0..0x2d4, entry..entry + 8];
    for i in 0..bytes.len() {
        if !allowed.iter().any(|r| r.contains(&i)) {
            assert_eq!(result[i], bytes[i], "offset {i:#x}");
        }
    }
    for (a, b) in reread.tags().iter().zip(map.tags()).filter(|(a, _)| a.id != id(4)) {
        assert_eq!((a.index_address, a.index_size), (b.index_address, b.index_size));
    }
}

#[test]
fn a_moved_tag_laid_over_the_source_reads_as_the_written_one() {
    let bytes = fixture_at_end();
    let copy: Vec<u8> = (0u8..0x30).collect();
    let moved = |map: &mut Map<Cursor<Vec<u8>>>, write: bool| {
        let mut edit = map.edit();
        let at = edit.append_metadata(&copy, 16).unwrap();
        edit.move_tag(id(4), at, 0x30).unwrap();
        if write {
            let mut out = Cursor::new(Vec::new());
            edit.write_to(&mut out).unwrap();
            return out.into_inner();
        }
        let mut over = bytes.clone();
        for (at, run) in edit.over_source().unwrap() {
            let at = at as usize;
            over.resize(over.len().max(at + run.len()), 0);
            over[at..at + run.len()].copy_from_slice(&run);
        }
        over
    };
    let (mut written, mut over) = (moved(&mut parse(bytes.clone()).unwrap(), true), moved(&mut parse(bytes.clone()).unwrap(), false));
    assert_eq!(parse(over.clone()).unwrap().read_tag_bytes(id(4)).unwrap(), copy);
    // The checksum alone is not made again.
    for whole in [&mut written, &mut over] {
        whole[0x2d0..0x2d4].fill(0);
    }
    assert!(written == over);
    let mut map = parse(bytes).unwrap();
    let mut edit = map.edit();
    edit.append_raw(&[1; 4], 4).unwrap();
    assert!(edit.over_source().is_err());
}

/// Where the ordinary metadata loads when it follows the index, as the
/// header of a retail map has it.
const NEAR: u32 = 0x8000_0200;

/// [`fixture_at_end`] with its metadata at [`NEAR`], where the reader looks
/// for a table that left the index.
fn fixture_near() -> Vec<u8> {
    let mut b = fixture_at_end();
    for (at, offset) in [(TAGS + 8, 0), (TAGS + 16 + 8, 0x20), (TAGS + 64 + 8, 0x500), (0x1220 + 0x214, 0x400)] {
        put(&mut b, at, NEAR + offset);
    }
    b
}

/// Two tags added to a map: the second names the first, a string the map
/// has and one it lacks, and holds a block.
#[test]
fn added_tags_take_new_slots_and_move_the_entry_table() {
    use crate::build::{Block, new_tag_id};
    let mut map = parse(fixture_near()).unwrap();
    let mut edit = map.edit();
    let bitm = FourCC(*b"bitm");
    let ltmp = FourCC(*b"ltmp");
    // A moved tag's entry goes with the table.
    let copy = [7u8; 0x20];
    let at = edit.append_metadata(&copy, 16).unwrap();
    edit.move_tag(id(4), at, 0x20).unwrap();

    let first = edit.add_tag(bitm, "new\\first", &Block::new(vec![1; 8])).unwrap();
    assert_eq!(first, new_tag_id(6).unwrap());
    let mut child = Block::new(vec![0; 8]);
    child.string_id(4, "charlie");
    let mut second = Block::new(vec![0; 0x20]);
    second.tag_ref(0, first).tag_id(8, id(1)).string_id(0xc, "alpha").block(0x10, 2, child).put_u32(0x18, 9);
    let second = edit.add_tag(ltmp, "new\\second", &second).unwrap();
    assert_eq!(second, new_tag_id(7).unwrap());
    // Its name in its group, a group the map lacks, and a tag it lacks.
    assert!(edit.add_tag(bitm, "new\\first", &Block::new(vec![1])).is_err());
    assert!(edit.add_tag(FourCC(*b"matg"), "same", &Block::new(vec![1])).is_err());
    assert!(edit.add_tag(FourCC(*b"weap"), "new\\third", &Block::new(vec![1])).is_err());
    let mut astray = Block::new(vec![0; 8]);
    astray.tag_ref(0, TagId(0x1234_0099));
    assert!(edit.add_tag(bitm, "new\\third", &astray).is_err());

    let mut out = Cursor::new(Vec::new());
    edit.write_to(&mut out).unwrap();
    let mut reread = parse(out.into_inner()).unwrap();
    reread.validate_checksum().unwrap();
    assert_eq!(reread.index_slots(), 8);
    assert_eq!(reread.read_tag_bytes(id(4)).unwrap(), copy);
    assert_eq!(reread.read_tag_bytes(first).unwrap(), [1; 8]);
    let t = reread.tag(TagQuery::NameInGroup("new\\second", ltmp)).unwrap().clone();
    assert_eq!((t.id, t.index_size), (second, 0x28));
    let got = reread.read_tag_bytes(second).unwrap();
    let word = |o: usize| u32::from_le_bytes(got[o..o + 4].try_into().unwrap());
    assert_eq!([word(0), word(4), word(8)], [bitm.as_u32(), first.0, id(1).0]);
    // "alpha" is the map's string 1; "charlie" is new, after its three.
    assert_eq!(word(0xc), 5 << 24 | 1);
    assert_eq!([word(0x10), word(0x14), word(0x18)], [2, t.index_address + 0x20, 9]);
    assert_eq!(word(0x24), 7 << 24 | 3);
    assert_eq!(reread.strings().last().unwrap().as_deref(), Some("charlie"));
    // The map's own tags are where they were, under their names.
    for (a, b) in reread.tags().iter().zip(map.tags()).filter(|(a, _)| a.id != id(4)) {
        assert_eq!((a.id, a.group, a.index_address, &a.name), (b.id, b.group, b.index_address, &b.name));
    }
    // A map a tag was added to takes another.
    let mut edit = reread.edit();
    let third = edit.add_tag(bitm, "new\\third", &Block::new(vec![3; 4])).unwrap();
    let mut out = Cursor::new(Vec::new());
    edit.write_to(&mut out).unwrap();
    let mut again = parse(out.into_inner()).unwrap();
    assert_eq!(again.read_tag_bytes(third).unwrap(), [3; 4]);
    assert_eq!(again.read_tag_bytes(first).unwrap(), [1; 8]);
}

/// A map whose group table an earlier build put in the metadata, its
/// entries right after the index header.
#[test]
fn a_group_table_in_the_metadata_goes_back_when_a_tag_is_added() {
    use crate::build::Block;
    let mut b = fixture_near();
    let groups = b[INDEX + 32..INDEX + 32 + 60].to_vec();
    let entries = b[TAGS..TAGS + 96].to_vec();
    b[INDEX + 32..INDEX + 32 + 96].copy_from_slice(&entries);
    b[0x1700..0x1700 + 60].copy_from_slice(&groups);
    put(&mut b, INDEX, NEAR + 0x500);
    put(&mut b, INDEX + 8, 0x8000_0020);
    let mut map = parse(b).unwrap();
    let mut edit = map.edit();
    let new = edit.add_tag(FourCC(*b"bitm"), "new", &Block::new(vec![5; 4])).unwrap();
    let mut out = Cursor::new(Vec::new());
    edit.write_to(&mut out).unwrap();
    let mut reread = parse(out.into_inner()).unwrap();
    assert_eq!(reread.groups(), map.groups());
    assert_eq!(reread.read_tag_bytes(new).unwrap(), [5; 4]);
    assert_eq!(reread.scenario().unwrap().id, id(1));
}

#[test]
fn appending_metadata_is_refused_outside_its_bounds() {
    // The metadata does not end the file.
    let mut map = parse(fixture()).unwrap();
    assert!(map.edit().append_metadata(&[1], 4).is_err());
    // Physical bytes past the declared length.
    let mut b = fixture_at_end();
    b.extend([0; 512]);
    let mut map = parse(b).unwrap();
    assert!(map.edit().append_metadata(&[1], 4).is_err());
    let mut map = parse(fixture_at_end()).unwrap();
    let mut edit = map.edit();
    assert!(edit.append_metadata(&[1], 3).is_err());
    assert!(edit.append_metadata(&[1], 0x2000).is_err());
    // Patches by address stay inside the source region.
    assert!(edit.patch_metadata(META + 0x5ff, &[1, 2]).is_err());
    assert!(edit.patch_metadata(META - 1, &[1]).is_err());
    assert!(edit.patch_metadata(META + 0x5ff, &[1]).is_ok());
    assert!(edit.patch_metadata(META + 0x5ff, &[1]).is_err());
    // A BSP whose own space sits where the region would grow.
    let mut b = fixture_at_end();
    let bsp = META + 0x800;
    put(&mut b, 0x1600 + 8, bsp);
    put(&mut b, 0xa00 + 4, bsp + 16);
    put(&mut b, 0xa00 + 8, bsp + 32);
    let mut map = parse(b).unwrap();
    assert!(map.edit().append_metadata(&[1], 4).is_err());
    // The total metadata size may not pass the engine bound for the type.
    let limit = writer::max_metadata_size(CacheType::Campaign).unwrap();
    let mut b = fixture_at_end();
    put(&mut b, 0x1c, limit - 0x1000);
    let mut map = parse(b).unwrap();
    let mut edit = map.edit();
    assert_eq!(edit.append_metadata(&[1; 0x1000], 4).unwrap(), META + 0x600);
    assert!(edit.append_metadata(&[1], 4).is_err());
    assert_eq!(edit.appended_len(), 0x1000);
    let mut out = Cursor::new(Vec::new());
    edit.write_to(&mut out).unwrap();
    assert_eq!(parse(out.into_inner()).unwrap().header().meta_size, limit);
}

/// `fixture_at_end` with `+0x18` and `+0x1c` overstated past the end of
/// the file, as a metadata-injecting modding tool leaves them: every tag
/// still lies inside the file.
fn overstated_at_end() -> Vec<u8> {
    let mut b = fixture_at_end();
    put(&mut b, 0x18, 0x600 + 0x3a4);
    put(&mut b, 0x1c, 0x800 + 0x3a4);
    b
}

#[test]
fn a_metadata_region_declared_past_the_file_is_read_up_to_its_end() {
    let mut exact = parse(fixture_at_end()).unwrap();
    let mut map = parse(overstated_at_end()).unwrap();
    assert_eq!(map.header().tag_data_size, 0x9a4);
    assert_eq!(map.metadata_size(), 0x600);
    assert_eq!(map.metadata_space(), exact.metadata_space());
    assert_eq!(map.tags().len(), exact.tags().len());
    for i in 0..5 {
        assert_eq!(
            map.read_tag_bytes(id(i)).ok(),
            exact.read_tag_bytes(id(i)).ok(),
            "tag {i}"
        );
    }
    assert_eq!(map.scenario().unwrap().id, id(1));
    // Growing it starts at the end of the file and writes a consistent
    // header: `+0x18` is the region the file holds plus the growth.
    let mut edit = map.edit();
    assert_eq!(edit.append_metadata(&[1; 5], 4).unwrap(), META + 0x600);
    let mut out = Cursor::new(Vec::new());
    edit.write_to(&mut out).unwrap();
    let result = out.into_inner();
    let word = |o: usize| u32::from_le_bytes(result[o..o + 4].try_into().unwrap());
    assert_eq!((word(8), word(0x18), word(0x1c)), (0x2800, 0x1600, 0x1ba4));
    assert_eq!(&result[0x1800..0x1805], &[1; 5]);
    let reread = parse(result).unwrap();
    assert_eq!(reread.metadata_size(), reread.header().tag_data_size);
}

#[test]
fn a_tag_past_the_end_of_the_file_is_refused_even_inside_the_declared_region() {
    // The last tag (META + 0x500) ends inside the declared region (0x9a4)
    // but past the file's end (0x600 into the region).
    let mut b = overstated_at_end();
    put(&mut b, TAGS + 64 + 12, 0x200);
    assert!(matches!(parse(b), Err(Error::Bounds { .. })));
}

#[test]
fn raw_patches_stay_inside_a_local_block_outside_every_table() {
    let source = fixture();
    let mut m = parse(source.clone()).unwrap();
    let local = |offset| RawPointer {
        file: ResourceFile::Local,
        offset,
    };
    let mut edit = m.edit();
    edit.patch_raw(local(0xc00), 0x100, 0x10, &[1, 2, 3])
        .unwrap();
    // Past the block, a shared cache, the header, the BSP region, the
    // index and the metadata are all refused.
    assert!(edit.patch_raw(local(0xc00), 0x100, 0xff, &[1, 2]).is_err());
    let shared = RawPointer {
        file: ResourceFile::Shared,
        offset: 0xc00,
    };
    assert!(edit.patch_raw(shared, 0x100, 0x20, &[1]).is_err());
    assert!(edit.patch_raw(local(0x700), 0x100, 0, &[1]).is_err());
    assert!(edit.patch_raw(local(0xa00), 0x80, 0x10, &[1]).is_err());
    assert!(edit.patch_raw(local(0x1000), 0x10, 0, &[1]).is_err());
    assert!(edit.patch_raw(local(0x1200), 0x10, 0, &[1]).is_err());
    assert!(edit.patch_raw(local(0x1ff0), 0x100, 0, &[1]).is_err());
    // A second patch over the first is an overlap.
    assert!(edit.patch_raw(local(0xc00), 0x100, 0x12, &[9]).is_err());
    let mut out = Cursor::new(Vec::new());
    edit.write_to(&mut out).unwrap();
    let saved = out.into_inner();
    assert_eq!(saved.len(), source.len());
    let changed: Vec<usize> = (0..saved.len())
        .filter(|&i| saved[i] != source[i])
        .collect();
    assert!(
        changed
            .iter()
            .all(|&i| (0xc10..0xc13).contains(&i) || (0x2d0..0x2d4).contains(&i)),
        "{changed:x?}"
    );
    assert_eq!(&saved[0xc10..0xc13], &[1, 2, 3]);
}

#[test]
fn appended_raw_goes_before_the_index_and_moves_only_the_index_and_metadata() {
    let source = fixture_at_end();
    let mut map = parse(source.clone()).unwrap();
    let local = |offset| RawPointer {
        file: ResourceFile::Local,
        offset,
    };
    let mut edit = map.edit();
    assert_eq!(edit.append_raw(&[7; 5], 0x10).unwrap(), local(0x1000));
    assert_eq!(edit.append_raw(&[8; 3], 0x200).unwrap(), local(0x1200));
    assert_eq!(edit.appended_raw_len(), 0x203);
    // A patch past the index moves with it; one before it does not.
    edit.patch_metadata(META + 0x20, &[9]).unwrap();
    edit.patch_raw(local(0xc00), 0x100, 0, &[4]).unwrap();
    // The metadata still ends the file, so it can grow in the same edit.
    assert_eq!(edit.append_metadata(&[1; 5], 4).unwrap(), META + 0x600);
    let mut out = Cursor::new(Vec::new());
    let n = edit.write_to(&mut out).unwrap();
    let result = out.into_inner();
    assert_eq!(n as usize, result.len());
    let word = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    assert_eq!(word(&result, 0x10), 0x2000);
    assert_eq!(word(&result, 8) as usize, result.len());
    assert_eq!(result.len(), 0x3800);
    assert_eq!((word(&result, 0x18), word(&result, 0x1c)), (0x1600, 0x1800));
    // Before the index: the source, but for the header sizes, the raw
    // patch and the checksum.
    let header = [8..12, 0x10..0x14, 0x18..0x20, 0x2d0..0x2d4, 0xc00..0xc01];
    for i in 0..0x1000 {
        if !header.iter().any(|r| r.contains(&i)) {
            assert_eq!(result[i], source[i], "offset {i:#x}");
        }
    }
    assert_eq!(result[0xc00], 4);
    // The new raw data, zero padded to a page.
    assert_eq!(&result[0x1000..0x1005], &[7; 5]);
    assert_eq!(&result[0x1200..0x1203], &[8; 3]);
    let zero = |r: std::ops::Range<usize>| result[r].iter().all(|&b| b == 0);
    assert!(zero(0x1005..0x1200) && zero(0x1203..0x2000));
    // The index and metadata, moved down by that page.
    for i in 0x1000..0x1800 {
        let want = if i == 0x1220 { 9 } else { source[i] };
        assert_eq!(result[i + 0x1000], want, "offset {i:#x}");
    }
    assert_eq!(&result[0x2800..0x2805], &[1; 5]);
    let mut reread = parse(result.clone()).unwrap();
    reread.validate_checksum().unwrap();
    let space = reread.metadata_space().unwrap();
    assert_eq!((space.virtual_base, space.size), (META, 0x1600));
    assert_eq!(reread.read_tag_bytes(id(1)).unwrap()[0], 9);
    // BSP regions sit before the index and keep their file offsets.
    assert_eq!(
        reread.read_tag_bytes(id(2)).unwrap(),
        map.read_tag_bytes(id(2)).unwrap()
    );
    for (a, b) in reread.tags().iter().zip(map.tags()) {
        assert_eq!(a.index_address, b.index_address);
    }
    // The result takes both kinds of growth again.
    let mut edit = reread.edit();
    assert_eq!(edit.append_metadata(&[2; 3], 4).unwrap(), META + 0x1600);
    assert_eq!(edit.append_raw(&[3; 2], 4).unwrap(), local(0x2000));
    let mut out = Cursor::new(Vec::new());
    edit.write_to(&mut out).unwrap();
    parse(out.into_inner()).unwrap().validate_checksum().unwrap();
}

#[test]
fn appending_raw_is_refused_where_something_would_move() {
    // The metadata does not end the file.
    let mut map = parse(fixture()).unwrap();
    assert!(map.raw_append_refusal().is_some());
    assert!(map.edit().append_raw(&[1], 4).is_err());
    let mut map = parse(fixture_at_end()).unwrap();
    assert_eq!(map.raw_append_refusal(), None);
    let mut edit = map.edit();
    assert!(edit.append_raw(&[1], 3).is_err());
    assert!(edit.append_raw(&[1], 0x2000).is_err());
    assert!(edit.append_raw(&[], 4).is_err());
    assert_eq!(edit.appended_raw_len(), 0);
    // A string table past the index would have to move.
    let mut b = fixture_at_end();
    put(&mut b, 0x170, 0x1700);
    let mut map = parse(b).unwrap();
    assert!(map.edit().append_raw(&[1], 4).is_err());
    // Physical bytes past the declared length.
    let mut b = fixture_at_end();
    b.extend([0; 512]);
    let mut map = parse(b).unwrap();
    assert!(map.edit().append_raw(&[1], 4).is_err());
}

#[test]
fn a_map_grows_to_the_raised_bound_only_when_built_for_it() {
    use crate::arena::{GROWTH, RAISED_GROWTH};
    let raised = writer::max_metadata_size_for(CacheType::Campaign, RAISED_GROWTH).unwrap();
    assert!(raised > writer::max_metadata_size(CacheType::Campaign).unwrap());
    let mut b = fixture_at_end();
    put(&mut b, 0x1c, raised - 0x1000);
    let mut map = parse(b).unwrap();
    // Today's arena refuses it: the map would not load.
    assert!(map.edit().append_metadata(&[1; 0x1000], 4).is_err());
    // A growth off the step is refused, never taken.
    assert!(map.edit().for_arena_growth(GROWTH + 0x1000).is_err());
    let mut edit = map.edit().for_arena_growth(RAISED_GROWTH).unwrap();
    assert_eq!(edit.append_metadata(&[1; 0x1000], 4).unwrap(), META + 0x600);
    assert!(edit.append_metadata(&[1], 4).is_err());
    let mut out = Cursor::new(Vec::new());
    edit.write_to(&mut out).unwrap();
    assert_eq!(parse(out.into_inner()).unwrap().header().meta_size, raised);
}
