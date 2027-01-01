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
                facial: vec![],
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

    // A line: its curve and its facial sequence are in one resource.
    let mut line = sound;
    let take = &mut line.ranges[0].permutations[0];
    (take.mouth, take.facial) = (vec![10, 200, 30], vec![1, 2, 3, 4]);
    let raws = set.raw.len();
    payload::place(&line.to_payload(), &mut gestalt, &mut set, &mut snd).unwrap();
    let held = &set.raw[raws].bytes;
    assert_eq!(&held[..4], b"hklb");
    assert_eq!(&held[0x1c..0x24], &[10, 200, 30, 0, 1, 2, 3, 4]);
    let take: Vec<u8> = [0u32, 3, 4, 4].iter().flat_map(|w| w.to_le_bytes()).collect();
    assert!(held.windows(16).any(|w| w == take));
    assert_eq!(gestalt.element(blocks::PERMUTATIONS, 1)[5], 0);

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

/// Two promotions of one rule each whose equal timers lie at one address, as
/// a build that places equal lists once writes them, read as two lists, and
/// the gestalt is written back with a timer each. Lists that share only some
/// of their bytes are refused.
#[test]
fn timers_placed_once_read_as_each_promotions_own() {
    const BASE: u32 = 0x8000_0000;
    let mut bytes = vec![0u8; 0xb4];
    let mut put = |at: usize, v: u32| bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(blocks::PROMOTIONS * 8, 2);
    put(blocks::PROMOTIONS * 8 + 4, BASE + 0x58);
    for (element, rules) in [(0x58, 0x90), (0x74, 0xa0)] {
        put(element, 1);
        put(element + 4, BASE + rules);
        put(element + 8, 1);
        put(element + 0xc, BASE + 0xb0);
    }
    let g = SoundGestalt::decode(&bytes, BASE).unwrap();
    let promotions = &g.nested[blocks::PROMOTIONS];
    assert_eq!(promotions.len(), 2);
    for p in promotions {
        assert_eq!((p.children[1].count, &p.children[1].bytes[..]), (1, &[0u8; 4][..]));
    }
    let root = g.to_block();
    assert_eq!(SoundGestalt::from_block(&root).unwrap(), g);
    fn none_shared(b: &Block) -> bool {
        b.share.is_none()
            && b.fixups.iter().all(|f| match &f.kind {
                map::build::FixupKind::Block { child, .. } => none_shared(child),
                _ => true,
            })
    }
    assert!(none_shared(&root), "each list is placed apart");

    // The second promotion's timer inside the first one's rules.
    bytes[0x80..0x84].copy_from_slice(&(BASE + 0x9c).to_le_bytes());
    let why = SoundGestalt::decode(&bytes, BASE).unwrap_err().to_string();
    assert!(why.contains("overlap at 0x9c"), "{why}");
}
