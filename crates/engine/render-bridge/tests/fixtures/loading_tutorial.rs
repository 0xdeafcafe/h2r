//! The five rasterizer references of 01a_tutorial, read from the owner's disc.
use std::{fs::File, io::BufReader, path::PathBuf};

use map::{Map, TagId};
use render_bridge::native_hud::loading::{Art, Bitmaps};

pub fn bitmaps() -> Bitmaps {
    let path = std::env::var_os("H2_DISC")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso")
        });
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&path).unwrap())).unwrap();
    let entry = iso.find("/maps/01a_tutorial.map").unwrap();
    let base = iso.partition_offset() + u64::from(entry.sector) * xiso::SECTOR;
    let mut map = Map::from_region(
        BufReader::new(File::open(&path).unwrap()),
        base,
        entry.size.into(),
    )
    .unwrap();
    let globals = map.globals().unwrap().id;
    let matg = map.read_tag_bytes(globals).unwrap();
    let word = |bytes: &[u8], at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    assert!(word(&matg, 0x108) > 0);
    let offset = map.file_offset(word(&matg, 0x10c), 0x48).unwrap();
    let rasterizer = map.read_file_range(offset, 0x48).unwrap();
    let mut bitmap = |at, name| {
        let tag = TagId(word(&rasterizer, at));
        let expected = format!(r"globals\loading_screen\{name}");
        assert_eq!(
            map.tag(tag).unwrap().name.as_deref(),
            Some(expected.as_str())
        );
        let tags::TagData::Bitmap(bitmap) = tags::DecodedTag::read(&mut map, tag).unwrap().data
        else {
            panic!("expected {expected} to be a bitmap");
        };
        let images = bitmap
            .images
            .iter()
            .map(|image| {
                let [w, h, _] = image.dimensions;
                [f32::from(w), f32::from(h)]
            })
            .collect();
        Some(Art { tag: tag.0, images })
    };
    Bitmaps {
        background: bitmap(0x1c, "loading_screen"),
        sweep: bitmap(0x24, "loading_screen_sweep"),
        rings: bitmap(0x2c, "loading_screen_spinners"),
        logo: bitmap(0x3c, "loading_screen_logos"),
        strips: bitmap(0x44, "loading_screen_tickers"),
    }
}
