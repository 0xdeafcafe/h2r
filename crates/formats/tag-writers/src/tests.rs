//! Exercise the same stored payloads as a map build, without a source-game reader.

use crate::locales::{self, Locales, UNIC_SIZE};
use crate::sky;
use crate::sounds::convert::{ConvertedSound, PermutationOut, RangeOut, snd};
use crate::sounds::gestalt::{SoundGestalt, blocks};
use crate::sounds::payload;
use map::CacheType;
use map::build::{Block, TagSet};

#[test]
fn placing_stored_assets_preserves_existing_rows_and_trailing_fields() {
    let mut set = TagSet::new(CacheType::Multiplayer, "fixture", "fixture");
    let mut locales = Locales::new();
    locales.add(&mut set, "first", "one").unwrap();
    let rows = locales::rows_payload(&[("second".into(), "two".into())]);
    let mut unic = Block::new(vec![0xcc; UNIC_SIZE + 1]);
    locales::place(
        &locales::rows_of(&rows).unwrap(),
        &mut locales,
        &mut set,
        &mut unic,
    )
    .unwrap();
    assert_eq!(locales.blob(), b"one\0two\0");
    assert_eq!(&unic.bytes[0x10..0x14], &[1, 0, 1, 0]);
    assert_eq!(unic.bytes[UNIC_SIZE], 0xcc);

    let mut gestalt = SoundGestalt::default();
    gestalt.push(blocks::PITCH_RANGES, &[7; 12], false);
    let mut header = [0; snd::LEN];
    header[snd::PITCH_RANGE_COUNT] = 1;
    let sound = ConvertedSound {
        header,
        playback: [0; 0x38],
        scale: [0; 0x14],
        ranges: vec![RangeOut {
            name: "range".into(),
            parameters: [0; 10],
            permutations: vec![PermutationOut {
                name: "permutation".into(),
                skip_fraction: 0,
                gain: 0,
                time_ms: 10,
                mouth: vec![],
                chunks: vec![vec![9; 36]],
            }],
        }],
        promotion: None,
    };
    let mut snd = Block::new(vec![0xcc; snd::LEN + 4]);
    payload::place(&sound.to_payload(), &mut gestalt, &mut set, &mut snd).unwrap();
    assert_eq!(
        &snd.bytes[snd::FIRST_PITCH_RANGE..snd::PITCH_RANGE_COUNT],
        &[1, 0]
    );
    assert_eq!(&snd.bytes[snd::LEN..], &[0xcc; 4]);
    assert_eq!(gestalt.element(blocks::PITCH_RANGES, 0), &[7; 12]);
    assert_eq!(gestalt.chunks[0].size, 36);

    let mut sky = Block::new(vec![0xcc; 0x19]);
    sky::place(&sky::nearest_payload(Some(10.0)), 25.0, &mut sky).unwrap();
    assert_eq!(&sky.bytes[0x14..0x18], &2.5f32.to_le_bytes());
    assert_eq!(sky.bytes[0x18], 0xcc);
}

#[test]
fn invalid_payloads_and_short_tags_are_refused() {
    let mut set = TagSet::new(CacheType::Multiplayer, "fixture", "fixture");
    let mut gestalt = SoundGestalt::default();
    let mut block = Block::zeroed(8);
    assert!(payload::place(b"H1SD", &mut gestalt, &mut set, &mut block).is_err());
    assert!(gestalt.chunks.is_empty());
    assert!(locales::rows_of(b"H1TX").is_none());
    assert!(locales::place(&[], &mut Locales::new(), &mut set, &mut block).is_err());
    assert!(sky::place(&sky::nearest_payload(None), 25.0, &mut block).is_none());
    assert_eq!(block.bytes, vec![0; 8]);
}
