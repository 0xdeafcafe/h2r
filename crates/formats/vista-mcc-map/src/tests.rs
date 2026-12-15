//! Tests on invented maps: no game data.
use crate::compress::{CHUNK, compress, decompress};
use crate::*;

const MASK: u32 = 0x0140_0000;
const INDEX_SIZE: u32 = 0x1000;

fn put(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn four(s: &str) -> u32 {
    s.parse::<FourCC>().unwrap().as_u32()
}

/// A table of NUL-terminated strings as (index, blob); `None` is `-1`.
fn table(items: &[Option<&str>]) -> (Vec<u8>, Vec<u8>) {
    let (mut index, mut blob) = (Vec::new(), Vec::new());
    for item in items {
        match item {
            Some(s) => {
                index.extend_from_slice(&(blob.len() as u32).to_le_bytes());
                blob.extend_from_slice(s.as_bytes());
                blob.push(0);
            }
            None => index.extend_from_slice(&u32::MAX.to_le_bytes()),
        }
    }
    (index, blob)
}

/// An invented map: two groups, a scenario with `data` as its bytes, an
/// empty slot, and a tag of the shared map in the kind's first shared slot.
fn image(kind: VistaMccKind, data: &[u8]) -> Vec<u8> {
    let f = kind.fields();
    let align = kind.region_align() as usize;
    let shared = kind.shared_base();
    let mut file = vec![0u8; f.size];
    let place = |file: &mut Vec<u8>, bytes: &[u8]| {
        file.resize(file.len().next_multiple_of(align), 0);
        let at = file.len() as u32;
        file.extend_from_slice(bytes);
        at
    };
    let (string_index, string_blob) = table(&[Some(""), Some("default"), None, Some("warthog")]);
    let mut names = vec![None; shared + 1];
    names[0] = Some("scenarios\\multi\\test\\test");
    names[shared] = Some("globals\\globals");
    let (name_index, name_blob) = table(&names);
    let string_index_at = place(&mut file, &string_index);
    let string_data_at = place(&mut file, &string_blob);
    let name_data_at = place(&mut file, &name_blob);
    let name_index_at = place(&mut file, &name_index);

    let slots = shared + 1;
    let tags_at = 0x20 + 2 * 12;
    let index_size = (tags_at + slots * 16).next_multiple_of(INDEX_SIZE as usize);
    let tag_data = data.len().next_multiple_of(0x1000);
    let mut meta = vec![0u8; index_size + tag_data];
    put(&mut meta, 0, 0x20);
    put(&mut meta, 4, 2);
    put(&mut meta, 8, tags_at as u32);
    put(&mut meta, 0xc, 0xe174_0000);
    put(&mut meta, 0x10, 0xe175_0000 | shared as u32);
    put(&mut meta, 0x18, slots as u32);
    meta[0x1c..0x20].copy_from_slice(b"sgat");
    for (i, g) in ["scnr", "matg"].iter().enumerate() {
        put(&mut meta, 0x20 + 12 * i, four(g));
        put(&mut meta, 0x24 + 12 * i, u32::MAX);
        put(&mut meta, 0x28 + 12 * i, u32::MAX);
    }
    meta[tags_at..tags_at + slots * 16].fill(0xff);
    let entry = |meta: &mut [u8], slot: usize, group: &str, id: u32, address: u32, size: u32| {
        let at = tags_at + slot * 16;
        put(meta, at, four(group));
        put(meta, at + 4, id);
        put(meta, at + 8, address);
        put(meta, at + 12, size);
    };
    entry(&mut meta, 0, "scnr", 0xe174_0000, MASK + index_size as u32, data.len() as u32);
    entry(&mut meta, shared, "matg", 0xe175_0000 | shared as u32, 0, 0);
    meta[index_size..index_size + data.len()].copy_from_slice(data);
    file.resize(file.len().next_multiple_of(align), 0);
    let meta_offset = file.len() as u32;
    file.extend_from_slice(&meta);

    let mut header = VistaMccHeader {
        kind,
        file_size: file.len() as u32,
        meta_offset,
        index_size: index_size as u32,
        tag_data_size: tag_data as u32,
        meta_size: meta.len() as u32,
        mask: MASK,
        build: match kind {
            VistaMccKind::Vista => VISTA_BUILDS[1].into(),
            VistaMccKind::Mcc => String::new(),
        },
        cache_type: CacheType::Multiplayer,
        created: 0x01c7_8b4d_1234_5678,
        name: "test".into(),
        scenario_path: "scenarios\\multi\\test\\test".into(),
        tag_names: StringTableLocation {
            count: slots as u32,
            index_offset: name_index_at,
            data_offset: name_data_at,
            data_size: name_blob.len() as u32,
        },
        strings: StringTableLocation {
            count: 4,
            index_offset: string_index_at,
            data_offset: string_data_at,
            data_size: string_blob.len() as u32,
        },
        string_block: f.string_block.map(|_| 0),
        locale: None,
        gestalt: TagId::NULL,
        raw_table: (f.size as u32, 0),
        checksum: 0,
        flags: if kind == VistaMccKind::Mcc { FLAG_TOOL_BUILT } else { 0 },
        stores: 0,
    };
    header.checksum = vista_mcc_xor(&file[f.size..]);
    header.write(&mut file[..f.size]).unwrap();
    file
}

/// An image with the header's compression words zeroed: a compressed file's
/// stay in the image it inflates to.
fn plain(image: &[u8]) -> Vec<u8> {
    let mut out = image.to_vec();
    out[0x308..0x318].fill(0);
    out
}

/// Bytes no deflate stream shrinks.
fn noise(len: usize) -> Vec<u8> {
    let mut x = 0x2545_f491u32;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 24) as u8
        })
        .collect()
}

#[test]
fn both_kinds_read_their_index_names_and_strings() {
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let map = VistaMccMap::parse(image(kind, b"scenario data")).unwrap();
        assert_eq!(map.kind(), kind);
        assert!(!map.was_compressed());
        let h = map.header();
        assert_eq!((h.name.as_str(), h.cache_type), ("test", CacheType::Multiplayer));
        assert_eq!(h.created, 0x01c7_8b4d_1234_5678);
        assert_eq!(map.groups().len(), 2);
        assert_eq!(map.groups()[1].class.to_string(), "matg");
        assert_eq!(map.groups()[1].parent, None);
        assert_eq!(map.slots().len(), kind.shared_base() + 1);
        assert_eq!(map.tags().count(), 2);
        assert_eq!(map.name(0), Some("scenarios\\multi\\test\\test"));
        assert_eq!(map.name(1), None);
        assert_eq!(map.name(kind.shared_base()), Some("globals\\globals"));
        assert_eq!((map.string(1), map.string(2), map.string(3)), (Some("default"), None, Some("warthog")));
        assert_eq!(map.string_count(), 4);
        let scenario = *map.tag(map.scenario()).unwrap();
        assert_eq!(scenario.group.to_string(), "scnr");
        assert_eq!(map.tag_bytes(&scenario).unwrap(), Some(&b"scenario data"[..]));
        // A datum whose salt is another's names nothing.
        assert!(map.tag(TagId(0xe175_0000)).is_none());
        map.validate_checksum().unwrap();
    }
}

#[test]
fn a_tag_of_the_shared_map_has_no_data_here() {
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let map = VistaMccMap::parse(image(kind, b"x")).unwrap();
        let globals = *map.tag(map.globals()).unwrap();
        assert!(map.is_shared(&globals));
        assert_eq!(map.tag_bytes(&globals).unwrap(), None);
        assert!(!map.is_shared(map.tag(map.scenario()).unwrap()));
    }
}

#[test]
fn tag_memory_is_the_meta_offset_plus_the_address_less_the_mask() {
    let map = VistaMccMap::parse(image(VistaMccKind::Vista, &[7; 0x40])).unwrap();
    let h = map.header().clone();
    let first = MASK + h.index_size;
    assert_eq!(map.offset_of(first, 0x40).unwrap(), (h.meta_offset + h.index_size) as usize);
    assert_eq!(map.address_of((h.meta_offset + h.index_size) as usize), Some(first));
    assert_eq!(map.offset_of(MASK, 0x20).unwrap(), h.meta_offset as usize);
    assert_eq!(map.memory(first + 0x10, 4).unwrap(), &[7; 4]);
    // Below the mask is the shared map's memory; past the metadata is nothing.
    assert!(matches!(map.offset_of(MASK - 4, 4), Err(Error::Bounds { .. })));
    assert!(matches!(map.offset_of(MASK + h.meta_size - 2, 4), Err(Error::Bounds { .. })));
    assert_eq!(map.address_of(h.meta_offset as usize - 1), None);
    assert_eq!(map.address_of((h.meta_offset + h.meta_size) as usize), None);
}

#[test]
fn the_checksum_is_the_xor_of_the_dwords_after_the_header() {
    assert_eq!(vista_mcc_xor(&[1, 0, 0, 0, 3, 0, 0, 0x80, 9, 9]), 0x8000_0002);
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let mut file = image(kind, b"abcd");
        VistaMccMap::parse(file.clone()).unwrap().validate_checksum().unwrap();
        let last = file.len() - 8;
        file[last] ^= 1;
        let map = VistaMccMap::parse(file).unwrap();
        assert!(matches!(map.validate_checksum(), Err(Error::Invalid(_))));
    }
}

#[test]
fn the_header_writes_back_what_it_read() {
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let file = image(kind, b"abcd");
        let size = kind.fields().size;
        let header = VistaMccHeader::read(&file).unwrap();
        let mut again = vec![0u8; size];
        header.write(&mut again).unwrap();
        assert_eq!(again, &file[..size]);
        assert_eq!(VistaMccHeader::read(&again).unwrap(), header);
    }
}

#[test]
fn a_compressed_mcc_map_reads_as_its_image() {
    // Text that shrinks, noise long enough to fill a whole chunk, which
    // does not, and a short tail.
    let mut data = vec![b'a'; CHUNK];
    data.extend(noise(3 * CHUNK));
    data.extend(b"tail");
    let image = image(VistaMccKind::Mcc, &data);
    let file = compress(&image).unwrap();
    assert!(file.len() < image.len());
    assert!(VistaMccHeader::read(&file).unwrap().compressed());
    assert_eq!(plain(&decompress(&file).unwrap()), image);
    // A chunk that did not shrink is stored raw, its size negative.
    let table = u32::from_le_bytes(file[0x310..0x314].try_into().unwrap()) as usize;
    let count = u32::from_le_bytes(file[0x314..0x318].try_into().unwrap()) as usize;
    let sizes: Vec<i32> =
        (0..count).map(|i| i32::from_le_bytes(file[table + 8 * i..table + 8 * i + 4].try_into().unwrap())).collect();
    assert!(sizes.iter().any(|s| *s == -(CHUNK as i32)), "{sizes:?}");
    assert!(sizes.iter().any(|s| *s > 0));

    let map = VistaMccMap::parse(file.clone()).unwrap();
    assert!(map.was_compressed());
    assert!(!map.header().compressed());
    assert_eq!(plain(map.bytes()), image);
    map.validate_checksum().unwrap();
    assert_eq!(plain(&decompress(&map.to_file(true).unwrap()).unwrap()), image);
}

#[test]
fn a_chunk_without_its_zlib_trailer_still_reads() {
    let image = image(VistaMccKind::Mcc, &[b'z'; 0x800]);
    let mut file = compress(&image).unwrap();
    let table = u32::from_le_bytes(file[0x310..0x314].try_into().unwrap()) as usize;
    let size = i32::from_le_bytes(file[table..table + 4].try_into().unwrap());
    assert!(size > 6);
    let at = u32::from_le_bytes(file[table + 4..table + 8].try_into().unwrap()) as usize;
    // Drop the Adler-32: shorten the chunk by four bytes and zero them.
    file[at + size as usize - 4..at + size as usize].fill(0);
    file[table..table + 4].copy_from_slice(&(size - 4).to_le_bytes());
    assert_eq!(plain(&decompress(&file).unwrap()), image);
}

#[test]
fn a_damaged_compressed_file_is_refused_not_read_short() {
    let image = image(VistaMccKind::Mcc, &[b'z'; 0x800]);
    let file = compress(&image).unwrap();
    let mut short = file.clone();
    put(&mut short, 0x314, 0);
    assert!(decompress(&short).is_err());
    let mut wild = file.clone();
    put(&mut wild, 0x310, file.len() as u32);
    assert!(decompress(&wild).is_err());
    let table = u32::from_le_bytes(file[0x310..0x314].try_into().unwrap()) as usize;
    let mut garbage = file;
    let at = u32::from_le_bytes(garbage[table + 4..table + 8].try_into().unwrap()) as usize;
    garbage[at + 2..at + 10].fill(0xff);
    assert!(decompress(&garbage).is_err());
}

#[test]
fn other_caches_are_refused_by_name() {
    let vista = image(VistaMccKind::Vista, b"x");
    // An Xbox map: version 8 with its build string at +0x120.
    let mut xbox = vec![0u8; 0x800];
    xbox[..4].copy_from_slice(b"daeh");
    put(&mut xbox, 4, 8);
    xbox[0x120..0x12e].copy_from_slice(b"02.09.27.09809");
    xbox[0x7fc..].copy_from_slice(b"toof");
    let e = VistaMccMap::parse(xbox).unwrap_err();
    assert!(matches!(&e, Error::Unsupported(s) if s.contains("Xbox")), "{e}");
    let mut old = vista.clone();
    put(&mut old, 4, 10);
    let e = VistaMccMap::parse(old).unwrap_err();
    assert!(matches!(&e, Error::Unsupported(s) if s.contains("version 10")), "{e}");
    let mut unsigned = vista.clone();
    unsigned[0x7fc] = 0;
    assert!(matches!(VistaMccMap::parse(unsigned), Err(Error::Invalid(_))));
    let mut no_index = vista;
    let meta = VistaMccHeader::read(&no_index).unwrap().meta_offset as usize;
    no_index[meta + 0x1c] = 0;
    assert!(matches!(VistaMccMap::parse(no_index), Err(Error::Invalid("tag index signature"))));
    assert!(matches!(VistaMccMap::parse(b"daeh".to_vec()), Err(Error::Invalid(_))));
}
