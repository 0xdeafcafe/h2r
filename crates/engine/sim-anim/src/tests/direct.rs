//! The direct test and mode 4 (`crate::direct`), over `twelve()`: rotations
//! on nodes 1, 9 and 10, translations on 3 and 9, a scale on 11.
use super::*;
use crate::direct::{Constants, Direct, Entry};

const IDENTITY: Record = [0, 0, 0, ONE, 0, 0, 0, ONE];

fn constants() -> Constants {
    Constants {
        one: ONE,
        two: b(2.0),
        negative: b(-1.0),
        zero_scale: b(1.0e30),
    }
}

fn entry(chain: &[usize], children: &[usize], flags: u8, t: [f32; 3], s: f32) -> Entry {
    Entry {
        chain: chain.to_vec(),
        children: children.to_vec(),
        quaternion: [0, 0, 0, 100],
        translation: t.map(b),
        scale: b(s),
        flags,
    }
}

/// `twelve()` sampled as mode 0, or as mode 4 with `entries`.
fn run(entries: Option<Vec<Entry>>, records: &mut [Record]) -> Result<(), Refusal> {
    let c = twelve();
    let direct = entries.map(|entries| Direct {
        constants: constants(),
        entries,
    });
    let mut req = request(Mode::Replace, [None, Some(RAW)]);
    req.count = 12;
    req.direct = direct.as_ref();
    let mut written = vec![0u8; records.len()];
    sample(&req, &c, records, &mut written).map(|_| ())
}

fn plain() -> Vec<Record> {
    let mut recs = vec![IDENTITY; 12];
    run(None, &mut recs).unwrap();
    recs
}

fn f(x: u32) -> f32 {
    f32::from_bits(x)
}

#[test]
fn the_children_take_the_override_in_mode_4() {
    let plain = plain();
    let mut recs = vec![IDENTITY; 12];
    let e = entry(&[0], &[1, 3, 11], 7, [1.0, 2.0, 3.0], 2.0);
    run(Some(vec![e]), &mut recs).unwrap();
    // The local record is the inverse of the world (identity: w negated)
    // composed with the pose: rotation (0, 0, 0, -1), translation
    // (1, 2, 3), scale 2.
    assert_eq!(recs[3][4], b(7.0), "1 + 1, + 2, + 3 into x alone");
    assert_eq!(recs[3][5..7], plain[3][5..7], "y and z stay the sample's");
    assert_eq!(recs[11][7], b(4.0), "2 * 2");
    // The rotation (1, 0, 0, 1) times (0, 0, 0, -w), w within the
    // reciprocal square root's error of 1.
    let r: Vec<f32> = recs[1][0..4].iter().map(|&x| f(x)).collect();
    assert!((r[0] + 1.0).abs() < 1e-3 && (r[3] + 1.0).abs() < 1e-3, "{r:?}");
    assert!(r[1].abs() < 1e-6 && r[2].abs() < 1e-6, "{r:?}");
    // Nodes that are not its children are the sample.
    for node in [9, 10] {
        assert_eq!(recs[node], plain[node], "{node}");
    }
}

#[test]
fn flags_pick_the_channels_and_the_last_entry_wins() {
    let plain = plain();
    let mut recs = vec![IDENTITY; 12];
    let only_translation = entry(&[0], &[1, 3, 11], 2, [1.0, 2.0, 3.0], 2.0);
    run(Some(vec![only_translation]), &mut recs).unwrap();
    assert_eq!(recs[1], plain[1]);
    assert_eq!(recs[3][4], b(7.0));
    assert_eq!(recs[11], plain[11]);

    // A later entry for the same children replaces the record and the
    // channels: scale only, 5.
    let mut recs = vec![IDENTITY; 12];
    let entries = vec![
        entry(&[0], &[1, 3, 11], 7, [1.0, 2.0, 3.0], 2.0),
        entry(&[0], &[3, 11], 4, [0.0, 0.0, 0.0], 5.0),
    ];
    run(Some(entries), &mut recs).unwrap();
    assert_eq!(recs[3][4..7], plain[3][4..7], "translation off again");
    assert_eq!(recs[11][7], b(10.0), "2 * 5");
    assert_ne!(recs[1], plain[1], "node 1 keeps the first entry");
}

#[test]
fn the_chain_composes_to_the_world() {
    // Node 0's world is its parent's (5, 0, 0) under its own (1, 0, 0): 6.
    // The pose asks for 10, so its children's local translation is 4.
    let mut recs = vec![IDENTITY; 12];
    recs[2][4] = b(5.0);
    recs[0][4] = b(1.0);
    let e = entry(&[0, 2], &[3], 2, [10.0, 0.0, 0.0], 1.0);
    run(Some(vec![e]), &mut recs).unwrap();
    assert_eq!(recs[3][4], b(1.0 + 4.0), "the sample 1 and the local 4");
}

#[test]
fn a_chain_past_the_records_declines() {
    let mut recs = vec![IDENTITY; 12];
    let e = entry(&[0, 12], &[3], 7, [0.0; 3], 1.0);
    assert_eq!(run(Some(vec![e]), &mut recs), Err(Refusal::Records));
}
