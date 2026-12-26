use super::*;
use crate::samples;

fn encoder(every: u64) -> Encoder {
    Encoder::with_version(5, every, LIVE_VERSION).unwrap()
}

/// Sends `frames` and checks each arrives as [`quantize`] says; the bytes.
fn round_trip(frames: &[Frame], every: u64) -> usize {
    let (mut e, mut d) = (encoder(every), Decoder::new());
    let mut n = 0;
    for f in frames {
        let (bytes, _) = e.encode(f).unwrap();
        assert_eq!(bytes[0] & 15, LIVE_VERSION);
        assert_eq!(
            d.decode(&bytes).unwrap().frame,
            quantize(f).unwrap(),
            "tick {}",
            f.tick
        );
        n += bytes.len();
    }
    n
}

#[test]
fn every_player_moves_at_thirty_a_second() {
    let mut frames = samples::multiplayer_30hz(40, 0.02);
    assert!(frames[1..].iter().all(|f| f.players.iter().all(|p| p.mid.is_some())));
    round_trip(&frames, 9);
    // Samples come and go, lose their aim, and the list changes under them.
    for (n, f) in frames.iter_mut().enumerate() {
        for p in &mut f.players {
            match (n + p.index as usize) % 5 {
                0 => p.mid = None,
                1 => p.mid.iter_mut().for_each(|m| m.aim = None),
                2 => p.aim = None,
                3 => p.vel = None,
                _ => {}
            }
        }
        if n % 7 == 3 {
            f.players.remove(n % 11);
        }
        if n > 20 {
            f.tick += 2;
        }
    }
    round_trip(&frames, 150);
}

#[test]
fn a_smooth_path_costs_about_a_byte_a_sample() {
    let with = samples::multiplayer_30hz(600, 0.0);
    let mut without = with.clone();
    without
        .iter_mut()
        .flat_map(|f| &mut f.players)
        .for_each(|p| p.mid = None);
    let extra = round_trip(&with, 150) - round_trip(&without, 150);
    let each = extra as f64 / (600 * 16) as f64;
    println!("a player's in-between sample: {each:.3} bytes");
    assert!(each < 2.0, "{each} bytes a sample");
}

#[test]
fn the_guess_is_the_middle_of_the_curve() {
    // Constant acceleration of 30 units a second squared along x, on the
    // grids: at 0, 1 and 2 ticks it is at 0, 1/60 and 4/60 units.
    let pose = |x: f64, v: f64, yaw: i64| Pose {
        index: 0,
        pos: [(x * POS_SCALE).round() as i64, 0, 0],
        vel: Some([(v * VEL_SCALE).round() as i64, 0, 0]),
        yaw,
        aim: Some([100, 200]),
    };
    let (a, b) = (pose(0.0, 0.0, 16380), pose(4.0 / 60.0, 2.0, 4));
    let m = guess(Some(&a), &b);
    assert_eq!(m.pos[0], (POS_SCALE / 60.0).round() as i64);
    assert_eq!(m.yaw, 0, "through north, not round the back");
    // With nothing before it, back along the velocity.
    let m = guess(None, &pose(1.0, 3.0, 7));
    assert_eq!((m.pos[0], m.yaw), ((0.9 * POS_SCALE).round() as i64, 7));
}

#[test]
fn version_eight_streams_still_read_and_leave_the_samples_out() {
    let frames = samples::multiplayer_30hz(6, 0.0);
    let mut old = Encoder::with_version(5, 150, V8).unwrap();
    let mut new = encoder(150);
    let mut d = Decoder::new();
    let mut second = Vec::new();
    for (i, f) in frames.iter().enumerate() {
        let bytes = old.encode(f).unwrap().0;
        assert_eq!(bytes[0] & 15, V8);
        let mut want = quantize(f).unwrap();
        want.players.iter_mut().for_each(|p| (p.mid, p.camo) = (None, None));
        assert_eq!(d.decode(&bytes).unwrap().frame, want);
        let bytes = new.encode(f).unwrap().0;
        if i == 1 {
            second = bytes;
        }
    }
    // A delta is against a stream of its own version.
    let mut d = Decoder::new();
    let mut old = Encoder::with_version(5, 150, V8).unwrap();
    d.decode(&old.encode(&frames[0]).unwrap().0).unwrap();
    assert!(matches!(d.decode(&second), Err(PackError::Gap { .. })));
}

#[test]
fn camouflage_comes_and_goes_on_players_and_actors() {
    let mut frames = samples::campaign(24);
    for (n, f) in frames.iter_mut().enumerate() {
        f.players[0].camo = [None, Some(1), Some(2), Some(3)][n / 2 % 4];
        for (i, a) in f.actors.iter_mut().enumerate() {
            a.camo = (i == 5 && n > 3).then_some(3);
        }
        // The rows move under it.
        if n % 9 == 8 {
            f.actors.remove(2);
        }
    }
    round_trip(&frames, 10);
    // Nobody's changing costs a bit a frame at most.
    let mut held = samples::campaign(300);
    let plain = round_trip(&held, 300);
    held.iter_mut().for_each(|f| f.players[0].camo = Some(3));
    let extra = round_trip(&held, 300) - plain;
    println!("300 frames of held camouflage: {extra} bytes");
    assert!(extra < 60, "{extra} bytes");
    // More than full is refused, by the writer too.
    held[0].actors[1].camo = Some(4);
    assert!(encoder(10).encode(&held[0]).is_err());
}

#[test]
fn a_damaged_section_is_an_error_not_a_guess() {
    let frames = samples::multiplayer_30hz(3, 0.02);
    let mut e = encoder(150);
    let key = e.encode(&frames[1]).unwrap().0;
    for n in 0..key.len() {
        assert!(Decoder::new().decode(&key[..n]).is_err(), "prefix {n}");
    }
    let mut long = key.clone();
    long.push(0);
    assert!(Decoder::new().decode(&long).is_err());

    // A sample that cannot be sent refuses the frame and spoils nothing.
    let mut d = Decoder::new();
    d.decode(&key).unwrap();
    let mut bad = frames[2].clone();
    bad.players[3].mid.as_mut().unwrap().pos[1] = f64::NAN;
    assert!(e.encode(&bad).is_err());
    let next = e.encode(&frames[2]).unwrap();
    assert_eq!(
        d.decode(&next.0).unwrap().frame,
        quantize(&frames[2]).unwrap()
    );
}
