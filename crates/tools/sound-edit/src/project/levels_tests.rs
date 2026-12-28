//! A loud start and a quiet end, evened out and then cut up.
use super::*;
use crate::Wave;
use crate::project::{Change, Ripple, Selection};

const HALF: u64 = 400;

fn shot() -> (Project, Pool, u64, u64) {
    let mut p = Project::new(8_000);
    let pcm = (0..2 * HALF).map(|i| if i < HALF { 8_000 } else { 80 }).collect();
    let mut pool = Pool::new();
    pool.add(&mut p, "a", "a.wav", &Wave { channels: 1, rate: 8_000, pcm }, &[]).unwrap();
    let track = p.add_track("one");
    let clip = p.insert_clip(track, "a", 0).unwrap();
    p.change(&On::Clips(vec![clip]), Change::Level { dbfs: 0.0 }).unwrap();
    (p, pool, track, clip)
}

/// How much its effects turn a clip up.
fn gain(p: &Project, id: u64) -> Option<f64> {
    match p.clip(id).unwrap().effects.slots.as_slice() {
        [Slot { on: true, effect: Effect::Gain { db } }] => Some(*db),
        _ => None,
    }
}

#[test]
fn the_pieces_of_a_clip_that_was_evened_out_stay_as_loud_as_they_were() {
    let (was, pool, _, clip) = shot();
    let want = 20.0 * (32_768.0f64 / 8_000.0).log10();
    let mut p = was.clone();
    let end = p.split(clip, HALF).unwrap();
    p.keep_levels(&was, &pool, &[]).unwrap();
    for id in [clip, end] {
        let db = gain(&p, id).unwrap();
        assert!((db - want).abs() < 0.01, "{db}");
    }
    p.check().unwrap();

    // A clip that is whole goes on being brought to its level.
    let mut same = was.clone();
    same.keep_levels(&was, &pool, &[]).unwrap();
    assert_eq!(same, was);

    // A piece that is evened out by itself is left to be.
    let mut one = was.clone();
    let end = one.split(clip, HALF).unwrap();
    one.keep_levels(&was, &pool, &[end]).unwrap();
    assert_eq!((gain(&one, clip).is_some(), gain(&one, end)), (true, None));
}

#[test]
fn a_part_that_is_copied_is_as_loud_as_it_was_there() {
    let (mut p, pool, track, _) = shot();
    let sel = Selection { from: HALF, to: 2 * HALF, tracks: vec![track] };
    let held = p.copy_level(&On::Range(sel), &pool).unwrap();
    let ids = p.paste(&held, 2 * HALF, Some(track), Ripple::Off).unwrap();
    let db = gain(&p, ids[0]).unwrap();
    assert!((db - 20.0 * (32_768.0f64 / 8_000.0).log10()).abs() < 0.01, "{db}");
}
