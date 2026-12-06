//! The source-format marker: the header's flags, the store, the labels.
use super::format::{HEADER_LEN, decode, encode, peek};
use super::*;

fn bipd(format: TagFormat, region: Region) -> LooseTag {
    LooseTag {
        key: TagKey::new(FourCC(*b"bipd"), "halo3\\objects\\characters\\elite\\mp_elite\\mp_elite"),
        body: Body::Tree(Tree {
            region,
            format,
            nodes: vec![Node {
                bytes: vec![7; 8],
                count: 1,
                size: 8,
                align: 4,
                fields: Vec::new(),
            }],
            raws: Vec::new(),
            losses: vec!["a loss".into()],
        }),
    }
}

/// Every format round-trips through the file in both regions, and the
/// header alone says which it is.
#[test]
fn the_header_round_trips_each_format() {
    for format in TagFormat::ALL {
        for region in [Region::Metadata, Region::Bsp] {
            let tag = bipd(format, region);
            let bytes = encode(&tag);
            let back = decode(&bytes).unwrap();
            assert_eq!(back, tag, "{format} {region:?}");
            assert_eq!(back.format(), format);
            assert_eq!(peek(&bytes).unwrap(), (FourCC(*b"bipd"), format));
            assert_eq!(peek(&bytes[..HEADER_LEN]).unwrap(), (FourCC(*b"bipd"), format), "the header is enough");
            let flags = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
            assert_eq!(flags, u32::from(region == Region::Bsp) | u32::from(format.code()) << 8);
        }
    }
    // A Halo 2 tag's header is the one written before the marker.
    let h2 = encode(&bipd(TagFormat::Halo2, Region::Metadata));
    assert_eq!(&h2[12..16], &[0, 0, 0, 0]);
}

/// A code no format has, and a flag bit no field names, are refused.
#[test]
fn unknown_formats_and_flags_are_refused() {
    let mut bytes = encode(&bipd(TagFormat::Halo3, Region::Metadata));
    bytes[13] = 3;
    assert!(decode(&bytes).unwrap_err().to_string().contains("source format 3"));
    assert!(peek(&bytes).is_err());
    let mut bytes = encode(&bipd(TagFormat::Halo2, Region::Metadata));
    bytes[12] = 2;
    assert!(decode(&bytes).unwrap_err().to_string().contains("flags"));
    assert!(peek(&bytes[..HEADER_LEN - 1]).is_err(), "a short header");
}

/// The codes, words and labels.
#[test]
fn formats_name_themselves() {
    for f in TagFormat::ALL {
        assert_eq!(TagFormat::from_code(f.code()), Some(f));
        assert_eq!(TagFormat::from_word(f.word()), Some(f));
        assert_eq!(TagFormat::from_word(&f.word().to_uppercase()), Some(f));
    }
    assert_eq!(TagFormat::from_code(3), None);
    assert_eq!(TagFormat::from_word("halo4"), None);
    assert_eq!(TagFormat::default(), TagFormat::Halo2);
    let g = FourCC(*b"bipd");
    assert_eq!(TagFormat::Halo2.label(g), "bipd");
    assert_eq!(TagFormat::Halo1.label(g), "bipd\u{b7}h1");
    assert_eq!(TagFormat::Halo3.label(g), "bipd\u{b7}h3");
    assert_eq!(bipd(TagFormat::Halo3, Region::Metadata).group_label(), "bipd\u{b7}h3");
    // An alias has no marker of its own.
    let alias = LooseTag {
        key: TagKey::new(g, "a"),
        body: Body::Alias { owner: TagKey::new(g, "b"), offset: 0 },
    };
    assert_eq!(alias.format(), TagFormat::Halo2);
    assert_eq!(peek(&encode(&alias)).unwrap(), (g, TagFormat::Halo2));
}

/// A store keeps the marker through put and read, and reads it back from
/// the header alone; a key with no file has none.
#[test]
fn the_store_keeps_the_marker() {
    let dir = std::env::temp_dir().join(format!("h2-tagrepo-format-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    {
        let mut repo = TagRepo::create(&dir).unwrap();
        let h3 = bipd(TagFormat::Halo3, Region::Metadata);
        assert!(matches!(repo.put(&h3).unwrap(), store::Stored::New));
        assert!(matches!(repo.put(&h3).unwrap(), store::Stored::Same));
        assert_eq!(repo.read(&h3.key).unwrap(), Some(h3.clone()));
        assert_eq!(repo.format_of(&h3.key).unwrap(), Some(TagFormat::Halo3));
        assert_eq!(repo.group_label(&h3.key), "bipd\u{b7}h3");
        // The same tree as Halo 2's is other content: a variant.
        let h2 = bipd(TagFormat::Halo2, Region::Metadata);
        assert!(matches!(repo.put(&h2).unwrap(), store::Stored::Variant(_)));
        let none = TagKey::new(FourCC(*b"bipd"), "no\\such");
        assert_eq!(repo.format_of(&none).unwrap(), None);
        assert_eq!(repo.group_label(&none), "bipd");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
