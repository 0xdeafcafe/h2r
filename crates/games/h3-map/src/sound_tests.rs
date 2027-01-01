//! Tests: the pitch range word, permutation bytes cut from a resource, and
//! (ignored) Guardian's two background sounds read through the gestalt.

use crate::sound::{
    Chunk, Codec, Gestalt, Permutation, Sound, XMA2, resource_bytes, split_pitch_range_word,
};
use crate::tests::iso_path;
use crate::{Error, FourCc, disc};

#[test]
fn the_pitch_range_word_is_20_6_and_6_bits() {
    // First permutation 0x12345, 6 permutations, 1 required.
    let word = 0x12345 | (6 << 20) | (1 << 26);
    assert_eq!(split_pitch_range_word(word), (0x12345, 6, 1));
    // A first permutation past 16 bits is kept whole.
    assert_eq!(
        split_pitch_range_word(0xf_ffff | (63 << 20) | (63 << 26)),
        (0xf_ffff, 63, 63)
    );
}

#[test]
fn codecs_name_their_rate_and_channels() {
    let c = Codec {
        sample_rate: 3,
        encoding: 2,
        compression: XMA2,
    };
    assert_eq!(c.hz().unwrap(), 48_000);
    assert_eq!(c.channels().unwrap(), 4);
    assert!(
        Codec {
            sample_rate: 4,
            ..c
        }
        .hz()
        .is_err()
    );
    assert!(Codec { encoding: 4, ..c }.channels().is_err());
}

fn chunk(offset: u32, size: u32) -> Chunk {
    Chunk {
        offset,
        size,
        flags: 0,
        buffer_start: 0,
        buffer_end: 0,
    }
}

fn sound() -> Sound {
    Sound {
        name: "invented".into(),
        flags: 0,
        class: 0,
        codec: Codec {
            sample_rate: 1,
            encoding: 1,
            compression: XMA2,
        },
        playback: None,
        scale: None,
        max_play_time: 0,
        resource: 0,
        ranges: Vec::new(),
    }
}

#[test]
fn a_permutation_is_its_chunks_joined_and_a_chunk_past_the_resource_is_refused() {
    let resource: Vec<u8> = (0..100).collect();
    let p = Permutation {
        name: "p".into(),
        skip_fraction: 0,
        gain: 0,
        sample_size: 0,
        chunks: vec![chunk(10, 3), chunk(50, 2)],
        mouth: Default::default(),
    };
    assert_eq!(
        sound().permutation_bytes(&resource, &p).unwrap(),
        [10, 11, 12, 50, 51]
    );
    let past = Permutation {
        chunks: vec![chunk(98, 4)],
        ..p
    };
    assert!(matches!(
        sound().permutation_bytes(&resource, &past),
        Err(Error::Bounds {
            what: "sound chunk",
            ..
        })
    ));
}

/// Guardian's two background looping sounds' loop sounds.
const LOOPS: [&str; 2] = [
    "sound\\levels\\gaurdian\\gaurdian\\front_speakers\\loop",
    "sound\\levels\\gaurdian\\gaurdian_half_inside\\front_speakers\\loop",
];

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_s_background_loops_read_through_the_gestalt() {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set = disc::open_set(
        || std::fs::File::open(&path).map(std::io::BufReader::new),
        "guardian",
    )
    .unwrap();
    let zone = set.main.zone().unwrap();
    let play = set.main.play().unwrap();
    let g = Gestalt::read(&mut set.main).unwrap();
    for name in LOOPS {
        let id = set
            .main
            .find_tag(name, FourCc::new("snd!").unwrap())
            .unwrap_or_else(|| panic!("{name}"));
        let tag = set.main.read_typed(id).unwrap();
        let s = g.sound(&set.main, &tag, name).unwrap();
        assert_eq!(s.codec.compression, XMA2, "{name}");
        assert_eq!(s.codec.hz().unwrap(), 44_100, "{name}");
        assert_eq!(s.codec.channels().unwrap(), 2, "{name}");
        assert_eq!(s.ranges.len(), 1, "{name}");
        let bytes = resource_bytes(&mut set, &zone, &play, id, s.resource).unwrap();
        for p in &s.ranges[0].permutations {
            let b = s.permutation_bytes(&bytes, p).unwrap();
            // Loop sounds are fit to whole 64-frame blocks; XMA packets
            // are 2048 bytes.
            assert_eq!(p.sample_size % 64, 0, "{name} {}", p.name);
            assert_eq!(b.len() % 2048, 0, "{name} {}", p.name);
            eprintln!(
                "{name} {}: {} bytes, {} samples, {} chunks",
                p.name,
                b.len(),
                p.sample_size,
                p.chunks.len()
            );
        }
    }
}
