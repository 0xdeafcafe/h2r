//! Invented UE5 texture records, with deliberately distinctive border blocks.
use super::*;

fn u32s(b: &mut Vec<u8>, values: &[u32]) {
    for value in values {
        b.extend(value.to_le_bytes());
    }
}
fn array(b: &mut Vec<u8>, values: &[u32]) {
    u32s(b, &[values.len() as u32]);
    u32s(b, values);
}
fn string(b: &mut Vec<u8>, text: &str) {
    u32s(b, &[text.len() as u32 + 1]);
    b.extend(text.as_bytes());
    b.push(0);
}
fn package(native: &[u8], bulk_size: u64) -> (ZenPackage, Vec<u8>) {
    let names = ["None", "PF_DXT1", "InventedTexture"];
    let mut b = vec![0; 0x34];
    let strings = names.iter().map(|n| n.len()).sum::<usize>();
    u32s(&mut b, &[names.len() as u32, strings as u32]);
    b.extend(0u64.to_le_bytes());
    b.extend([0; 24]);
    for name in names {
        b.extend([0, name.len() as u8]);
    }
    for name in names {
        b.extend(name.as_bytes());
    }
    let pad = (8 - (b.len() + 8) % 8) % 8;
    b.extend((pad as u64).to_le_bytes());
    b.extend(vec![0; pad]);
    b.extend(32u64.to_le_bytes());
    b.extend(5u64.to_le_bytes()); // Not at bulk offset zero.
    b.extend(u64::MAX.to_le_bytes());
    b.extend(bulk_size.to_le_bytes());
    u32s(&mut b, &[0x10501, 0]);
    let hashes = b.len();
    let exports = hashes;
    let mut export = vec![0; 72];
    export[16..20].copy_from_slice(&2u32.to_le_bytes());
    let mut payload = vec![0xd3; 13]; // Variable, opaque property serialization.
    u32s(&mut payload, &[1, 0]); // Format FName.
    payload.extend(((native.len() + 8) as u64).to_le_bytes());
    payload.extend(native);
    u32s(&mut payload, &[0, 0]); // None FName.
    export[8..16].copy_from_slice(&(payload.len() as u64).to_le_bytes());
    b.extend(export);
    let bundles = b.len();
    u32s(&mut b, &[0, 1]);
    let graph = b.len();
    u32s(&mut b, &[0]);
    let header = b.len();
    for (offset, value) in [
        (4, header),
        (8, 2),
        (0x18, hashes),
        (0x1c, hashes),
        (0x20, exports),
        (0x24, bundles),
        (0x28, graph),
        (0x2c, graph),
        (0x30, graph),
    ] {
        b[offset..offset + 4].copy_from_slice(&(value as u32).to_le_bytes());
    }
    b.extend(payload);
    (ZenPackage::read(&b).unwrap(), b)
}
fn platform(size: [u32; 2], linear_count: u32) -> Vec<u8> {
    let mut b = vec![0; 16];
    u32s(&mut b, &[size[0], size[1], 1]);
    string(&mut b, "PF_DXT1");
    u32s(&mut b, &[0, linear_count]);
    b
}
fn virtual_fixture() -> (Vec<u8>, Vec<u8>) {
    let mut b = platform([8, 8], 0);
    u32s(&mut b, &[1]); // bIsVirtual.
    u32s(&mut b, &[1, 1, 1, 1, 4, 4]); // cooked, layers, blocks, tile, border.
    array(&mut b, &[72]); // One layer, 3×3 BC1 blocks per bordered tile.
    u32s(&mut b, &[1, 8, 8]); // One mip, dimensions.
    array(&mut b, &[0]); // Chunk index per mip.
    array(&mut b, &[4]); // Skip the original codec payload.
    u32s(&mut b, &[1, 2, 2, 4]); // Offset table count, grid, max Morton address.
    array(&mut b, &[0]);
    array(&mut b, &[0]);
    for _ in 0..3 {
        array(&mut b, &[]);
    }
    string(&mut b, "PF_DXT1");
    b.extend([0; 16]); // Fallback color is not a fabricated missing tile.
    u32s(&mut b, &[1]); // One chunk.
    b.extend([0; 20]); // SHA hash.
    u32s(&mut b, &[292, 4]);
    b.push(4); // RawGPU codec.
    u32s(&mut b, &[4, 0]); // Codec offset, Zen bulk index.
    let mut bulk = vec![0xee; 5];
    bulk.extend([0xcc; 4]);
    for tile in 0..4 {
        let mut blocks = [0xaa; 72];
        blocks[32..40].fill(10 + tile);
        bulk.extend(blocks);
    }
    (b, bulk)
}

#[test]
fn reads_virtual_metadata_and_copies_source_blocks_without_borders() {
    let (native, bulk) = virtual_fixture();
    let (zen, bytes) = package(&native, 292);
    let texture = CookedTexture::read(&zen, &bytes, 0).unwrap();
    assert_eq!(texture.size, [8, 8]);
    assert_eq!(texture.platform_offset, 13);
    assert_eq!(texture.format, PixelFormat::Bc1);
    assert_eq!(texture.mip_count, 1);
    let TextureStorage::Virtual(vt) = &texture.storage else {
        panic!("expected virtual")
    };
    assert_eq!(vt.tile_size, 4);
    assert_eq!(vt.border, 4);
    assert_eq!(vt.chunks[0].bulk.offset, 5);
    let pixels = texture.mip_bytes(0, 0, &bulk).unwrap();
    assert_eq!(
        pixels,
        [vec![10; 8], vec![11; 8], vec![12; 8], vec![13; 8]].concat()
    );
    assert!(texture.mip_bytes(1, 0, &bulk).is_err());
    assert!(texture.mip_bytes(0, 1, &bulk).is_err());
    assert!(texture.mip_bytes(0, 0, &bulk[..bulk.len() - 1]).is_err());
}

#[test]
fn missing_tiles_and_non_raw_codecs_are_refused_instead_of_filled() {
    let (native, bulk) = virtual_fixture();
    let (zen, bytes) = package(&native, 292);
    let mut texture = CookedTexture::read(&zen, &bytes, 0).unwrap();
    let TextureStorage::Virtual(vt) = &mut texture.storage else {
        panic!("expected virtual")
    };
    vt.offsets[0].offsets[0] = u32::MAX;
    assert!(
        texture
            .mip_bytes(0, 0, &bulk)
            .unwrap_err()
            .to_string()
            .contains("missing source tile")
    );
    let TextureStorage::Virtual(vt) = &mut texture.storage else {
        unreachable!()
    };
    vt.offsets[0].offsets[0] = 0;
    vt.chunks[0].codecs[0] = 5;
    assert!(
        texture
            .mip_bytes(0, 0, &bulk)
            .unwrap_err()
            .to_string()
            .contains("not RawGPU")
    );
}

#[test]
fn reads_an_ordinary_bulk_mip_and_validates_its_size() {
    let mut native = platform([8, 8], 1);
    u32s(&mut native, &[0, 8, 8, 1, 0]); // Bulk index, dimensions, not virtual.
    let (zen, bytes) = package(&native, 32);
    let texture = CookedTexture::read(&zen, &bytes, 0).unwrap();
    let bulk: Vec<u8> = (0..37).collect();
    assert_eq!(texture.mip_bytes(0, 0, &bulk).unwrap(), &bulk[5..]);
    let (zen, bytes) = package(&native, 31);
    assert!(CookedTexture::read(&zen, &bytes, 0).is_err());
}

#[test]
fn refuses_incomplete_framing_and_opaque_properties_that_resemble_a_format() {
    let (native, _) = virtual_fixture();
    let (zen, mut bytes) = package(&native, 292);
    for length in 0..bytes.len() {
        assert!(CookedTexture::read(&zen, &bytes[..length], 0).is_err());
    }
    // The FName remains intact, but the skip pointer no longer identifies
    // the exact terminal None at the end of the selected export.
    bytes[zen.header_size as usize + 13 + 8] ^= 1;
    assert!(CookedTexture::read(&zen, &bytes, 0).is_err());
    assert!(CookedTexture::read(&zen, &bytes, 1).is_err());
}

#[test]
fn alternate_bulk_streams_and_compressed_payloads_are_explicit_refusals() {
    let mut region = BulkRegion {
        offset: 0,
        size: 8,
        flags: 0x10501,
        cooked_index: 0,
    };
    assert_eq!(region.bytes(&[1; 8]).unwrap(), &[1; 8]);
    region.cooked_index = 1;
    assert!(region.bytes(&[1; 8]).is_err());
    region.cooked_index = 0;
    for flag in [2, 0x10, 0x800, 0x20000] {
        region.flags = 0x10501 | flag;
        assert!(region.bytes(&[1; 8]).is_err());
    }
}

#[test]
fn morton_order_interleaves_xy_bits() {
    assert_eq!(
        (morton(0, 0), morton(1, 0), morton(0, 1), morton(1, 1)),
        (0, 1, 2, 3)
    );
    assert_eq!(morton(4, 2), 24);
    assert_eq!(PixelFormat::Bc5.block_bytes(), 16);
    assert_eq!(PixelFormat::Bc4.block_bytes(), 8);
}

/// Opt-in proof over already extracted owner files, without embedding retail
/// bytes or relying on a particular texture's name or native record offset.
#[test]
fn owner_texture_reassembles_every_source_mip() {
    let Some(asset) = std::env::var_os("CAMPAIGN_EVOLVED_TEXTURE_ASSET") else {
        return;
    };
    let bulk = std::env::var_os("CAMPAIGN_EVOLVED_TEXTURE_BULK")
        .expect("CAMPAIGN_EVOLVED_TEXTURE_ASSET requires CAMPAIGN_EVOLVED_TEXTURE_BULK");
    let bytes = std::fs::read(asset).unwrap();
    let bulk = std::fs::read(bulk).unwrap();
    let zen = ZenPackage::read(&bytes).unwrap();
    let textures: Vec<_> = (0..zen.exports.len())
        .filter_map(|index| CookedTexture::read(&zen, &bytes, index).ok())
        .collect();
    assert_eq!(
        textures.len(),
        1,
        "expected one fully validated texture export"
    );
    let texture = &textures[0];
    let formats = match &texture.storage {
        TextureStorage::Virtual(vt) => vt.formats.clone(),
        TextureStorage::Linear(_) => vec![texture.format],
    };
    for (layer, format) in formats.into_iter().enumerate() {
        for level in 0..texture.mip_count {
            let pixels = texture.mip_bytes(level, layer, &bulk).unwrap();
            assert_eq!(
                pixels.len(),
                image_bytes(mip_size(texture.size, level), format).unwrap()
            );
            eprintln!(
                "source mip {level} layer {layer}: {:?} {format:?}, {} original BC bytes",
                mip_size(texture.size, level),
                pixels.len()
            );
        }
    }
}
