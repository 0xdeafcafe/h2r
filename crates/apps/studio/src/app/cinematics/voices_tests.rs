//! The sounds of a cinematic as they play: made-up ones.

use super::*;

/// A sound that says its own frame number, so where it is shows.
fn count(rate: u32, frames: i16) -> Arc<Clip> {
    Arc::new(Clip { rate, channels: 1, pcm: (0..frames).collect() })
}

fn part(from: f64, to: f64) -> Audible {
    let gain = vec![1.0; (to - from) as usize + 1];
    Audible { clip: 1, sound: "count".into(), from, to, begins: 0.0, speed: 1.0, gain }
}

fn plan(parts: Vec<Audible>, from: u32, to: u32, looping: bool) -> Plan {
    Plan { parts, from, to, looping, speed: 1.0 }
}

/// What `cue` gives, `block` frames at a time, up to `most` of them: the
/// left side as numbers of a [`count`], and the places.
fn given(cue: &mut Cue, block: usize, most: usize) -> (Vec<f32>, Vec<u64>) {
    let (mut left, mut places) = (Vec::new(), Vec::new());
    let mut out = vec![0.0; block * 2];
    while left.len() < most {
        let at = cue.at();
        let frames = cue.pull(&mut out);
        if frames == 0 {
            break;
        }
        for (i, frame) in out[..frames * 2].chunks_exact(2).enumerate() {
            assert_eq!(frame[0], frame[1], "one side is on both");
            left.push(frame[0] * 32768.0);
            places.push(at + i as u64);
        }
    }
    (left, places)
}

fn same(what: &str, got: f32, want: f32) {
    assert!((got - want).abs() < 0.01, "{what}: got {got}, want {want}, limit 0.01");
}

#[test]
fn only_the_sounds_of_the_part_played_are_read_for_it() {
    let played = plan(vec![part(0.0, 2.0), part(2.0, 4.0), part(3.0, 9.0), part(6.0, 7.0)], 2, 6, true);
    let from: Vec<f64> = played.heard().map(|p| p.from).collect();
    assert_eq!(from, [2.0, 3.0]);
}

#[test]
fn a_line_is_heard_where_the_timeline_has_it() {
    let line = part(1.0, 3.0);
    let whole = plan(vec![line.clone()], 0, 4, false);
    let cue = || Cue::new(&whole, vec![(line.clone(), count(RATE, 8000))], 0);
    let (left, places) = given(&mut cue(), 256, usize::MAX);
    assert_eq!(left.len() as u64, 4 * TICK);
    assert_eq!(places[..3], [0, 1, 2]);
    let at = |tick: f64| left[(tick * TICK as f64) as usize];
    same("before it", at(0.99), 0.0);
    same("a tick in", at(2.0), TICK as f32);
    same("its last frame", left[3 * TICK as usize - 1], 2.0 * TICK as f32 - 1.0);
    same("after it", at(3.0), 0.0);
    assert_eq!(given(&mut cue(), 77, usize::MAX).0, left, "in other blocks");
    // From the middle.
    let mut late = Cue::new(&whole, vec![(line.clone(), count(RATE, 8000))], 2);
    assert_eq!(late.at(), 2 * TICK);
    same("where it starts", given(&mut late, 256, 256).0[0], TICK as f32);
}

#[test]
fn a_trim_a_speed_and_a_volume_are_heard() {
    // It starts a tick into the sound, twice as fast, and goes up to full.
    let line = Audible { begins: 1.0, speed: 2.0, gain: vec![0.0, 1.0, 1.0], ..part(0.0, 2.0) };
    let mut cue = Cue::new(&plan(vec![line.clone()], 0, 2, false), vec![(line, count(24_000, 8000))], 0);
    let (left, _) = given(&mut cue, 256, usize::MAX);
    let a_tick = 24_000.0 / 30.0;
    same("half way up", left[TICK as usize / 2], 2.0 * a_tick * 0.5);
    same("all of it", left[TICK as usize], 3.0 * a_tick);
    same("the next frame of it", left[TICK as usize + 1], 3.0 * a_tick + 1.0);
}

#[test]
fn what_repeats_goes_round_with_no_gap() {
    let line = part(0.0, 4.0);
    let mut cue = Cue::new(&plan(vec![line.clone()], 1, 3, true), vec![(line, count(RATE, 8000))], 2);
    let (left, places) = given(&mut cue, 1000, 3 * TICK as usize);
    let turn = places.iter().position(|p| *p == TICK).unwrap();
    assert_eq!(turn as u64, TICK, "a tick on from the second");
    assert_eq!(places[turn - 1], 3 * TICK - 1);
    same("its start again", left[turn], TICK as f32);
}

#[test]
fn a_faster_play_has_more_of_it_a_second() {
    let fast = Plan { speed: 2.0, ..plan(Vec::new(), 0, 1, false) };
    assert_eq!(Cue::new(&fast, Vec::new(), 0).rate(), 2 * RATE);
}
