use super::*;

/// Two walls facing each other across x, each seeing half the other: the
/// one at x = 0 faces +x, the one at x = 1 faces -x, and a third surfel
/// on the floor that sees both. One page of 2 by 1 texels: texel 0 over
/// the first wall, whose receiver sees half the second wall, texel 1 over
/// the second, whose receiver sees half the first.
fn pair() -> LiveBounce {
    let s = |position, normal| Surfel { position, normal, rho: [0.5; 3], lit: true };
    let surfels = vec![
        s([0.0, 0.0, 0.5], [1.0, 0.0, 0.0]),
        s([1.0, 0.0, 0.5], [-1.0, 0.0, 0.0]),
        s([0.5, 0.0, 0.0], [0.0, 0.0, 1.0]),
    ];
    // 128 of 256 rays: half the lobe.
    let half = link(1, 128);
    LiveBounce {
        state_hash: Sha256([7; 32]),
        to_sun: [1.0, 0.0, 0.0],
        k: [2.0, 1.0, 0.5],
        surfels,
        offsets: vec![0, 1, 2, 4],
        links: vec![half, link(0, 128), link(0, 64), link(1, 64)],
        gathers: vec![0, 1, 2],
        gather_words: vec![tap(1, 0.5), tap(0, 0.5)],
        pages: vec![Page { page: 3, grid: [4, 2], crop: [1, 0, 2, 1], texels: vec![0, 1] }],
    }
}

#[test]
fn the_file_round_trips_and_refuses_a_bad_one() {
    let lb = pair();
    let bytes = lb.to_bytes();
    assert_eq!(LiveBounce::from_bytes(&bytes).unwrap(), lb);
    assert!(matches!(LiveBounce::from_bytes(&bytes[..bytes.len() - 1]), Err(LiveBounceError::Truncated)));
    let mut old = bytes.clone();
    old[4..8].copy_from_slice(&0u32.to_le_bytes());
    assert!(LiveBounce::from_bytes(&old).unwrap_err().to_string().contains("bake the BSP again"));
    let mut wrong = lb.clone();
    wrong.links[0] = link(9, 1);
    assert!(LiveBounce::from_bytes(&wrong.to_bytes()).is_err(), "a sender outside the file");
    let mut crop = lb.clone();
    crop.pages[0].crop = [3, 0, 2, 1];
    assert!(LiveBounce::from_bytes(&crop.to_bytes()).is_err(), "a crop past the grid");
    let mut gather = lb.clone();
    gather.pages[0].texels[1] = 2;
    assert!(LiveBounce::from_bytes(&gather.to_bytes()).is_err(), "a gather outside the file");
    let mut word = lb;
    word.gather_words[0] = tap(9, 0.5);
    assert!(LiveBounce::from_bytes(&word.to_bytes()).is_err(), "a gather word's surfel outside the file");
}

#[test]
fn words_carry_their_surfel_and_weight() {
    let l = link(123_456, 256);
    assert_eq!((surfel_of(l), link_weight(l)), (123_456, 1.0));
    assert_eq!(link_weight(link(0, 1)), 1.0 / 256.0);
    let t = tap(1_000_000, 0.25);
    assert_eq!(surfel_of(t), 1_000_000);
    assert!((tap_weight(t) - 0.25).abs() < 1.0 / 4095.0);
    assert_eq!(tap_weight(tap(5, 2.0)), 1.0, "a weight over 1 is held at 1");
}

#[test]
fn a_bundle_texel_finds_its_grid_texel() {
    let p = &pair().pages[0];
    assert_eq!(p.grid_of(5, 3, [8, 4]), (2, 1), "a 2x bundle page halves to the grid");
    assert_eq!(p.grid_of(2, 0, [4, 2]), (2, 0));
    assert_eq!(p.gather_at(0, 0), None, "left of the crop");
    assert_eq!(p.gather_at(2, 0), Some(1));
    let mut none = p.clone();
    none.texels[0] = NO_GATHER;
    assert_eq!(none.gather_at(1, 0), None, "a texel with no gather");
    assert_eq!(pair().gather(1).iter().map(|&w| surfel_of(w)).collect::<Vec<_>>(), vec![0]);
}

#[test]
fn the_schedule_solves_the_reference_then_works_until_the_sun_settles() {
    let baked = [1.0, 0.0, 0.0];
    let mut s = Schedule::new();
    let first = s.next(baked, [0.0, 1.0, 0.0], 1.0, Mode::Drawn);
    assert_eq!((first.sun_map, first.to_sun, first.full_passes), (Some(baked), baked, REFERENCE_PER_FRAME));
    let mut passes = first.full_passes;
    while !s.live() {
        let w = s.next(baked, [0.0, 1.0, 0.0], 1.0, Mode::Drawn);
        assert_eq!(w.sun_map, None, "the map is drawn once for the reference");
        passes += w.full_passes;
        assert_eq!(w.keep_reference, s.live());
    }
    assert_eq!(passes, REFERENCE_PASSES);
    let live = [0.0, 1.0, 0.0];
    let w = s.next(baked, live, 1.0, Mode::Drawn);
    assert_eq!((w.sun_map, w.bounce, w.receive), (Some(live), Some((BOUNCE_SLICES, 0)), Some((RECEIVE_SLICES, 0))));
    let w = s.next(baked, live, 1.0, Mode::Drawn);
    assert_eq!((w.sun_map, w.bounce, w.receive), (None, Some((BOUNCE_SLICES, 1)), Some((RECEIVE_SLICES, 1))));
    for _ in 2..SETTLE_FRAMES {
        assert!(!s.next(baked, live, 1.0, Mode::Drawn).is_idle());
    }
    assert!(s.next(baked, live, 1.0, Mode::Drawn).is_idle(), "a still sun stops the passes");
    assert!(s.settled());
    // A change of strength starts them again, with no new map.
    let w = s.next(baked, live, 0.5, Mode::Drawn);
    assert_eq!((w.sun_map, w.scale, w.bounce.is_some()), (None, 0.5, true));
}

#[test]
fn off_sweeps_the_pages_once_and_ignores_the_sun() {
    let mut s = Schedule::new();
    while !s.live() {
        s.next([0.0, 0.0, 1.0], [0.0, 0.0, 1.0], 1.0, Mode::Drawn);
    }
    let mut slices = Vec::new();
    for k in 0..RECEIVE_SLICES {
        // The sun moves every frame: off draws none of it.
        let w = s.next([0.0, 0.0, 1.0], [k as f32, 1.0, 0.0], 1.0, Mode::Off);
        assert_eq!((w.sun_map, w.bounce), (None, None));
        slices.push(w.receive.unwrap().1);
    }
    slices.sort_unstable();
    assert_eq!(slices, (0..RECEIVE_SLICES).collect::<Vec<_>>(), "every page once");
    assert!(s.next([0.0, 0.0, 1.0], [9.0, 1.0, 0.0], 1.0, Mode::Off).is_idle());
}

/// The CPU reference on two walls: at the baked sun the drawn texels are
/// the bundle's; the sun turned to the other wall moves the bounce there,
/// and off is the bundle's again.
#[test]
fn the_reference_draws_the_bundle_at_the_baked_sun_and_moves_with_the_sun() {
    fn ambient(_: u32, x: u32, _: u32) -> [f32; 3] {
        [0.1 * x as f32; 3]
    }
    /// Runs the reference and the live sun `to_sun` until it settles, full
    /// sun on whatever faces it.
    fn settle(s: &mut Solver<'_>, to_sun: [f32; 3]) {
        let mut visible = |_: [f32; 3]| vec![1.0f32; 3];
        for _ in 0..(REFERENCE_PASSES / REFERENCE_PER_FRAME + SETTLE_FRAMES + 1) {
            s.step(to_sun, 1.0, Mode::Drawn, &mut visible, &ambient);
        }
    }
    let lb = pair();
    let mut s = Solver::new(&lb);
    settle(&mut s, lb.to_sun);
    // The wall at x = 0 faces the baked sun: lit. The one at x = 1 is lit
    // only by its bounce.
    assert!(s.reference[1][0] > 0.0 && s.reference[0][0] > 0.0);
    for gx in [1, 2] {
        let t = s.texel(0, gx, 0, ambient(3, gx, 0), Mode::Drawn);
        assert!((t[0] - ambient(3, gx, 0)[0]).abs() < 1e-5, "baked sun: the bundle's texel {gx}: {t:?}");
    }
    // Turned half way round: the sun lights the wall at x = 1 now, which
    // bounces onto the wall at x = 0.
    settle(&mut s, [-1.0, 0.0, 0.0]);
    assert!(s.indirect[0][0] > s.reference[0][0], "the old lit wall now takes the bounce");
    assert!(s.indirect[1][0] < s.reference[1][0], "the newly lit wall loses it");
    // Texel 1 is over the first wall and gathers the second, now lit.
    assert!(s.change(0, 1, 0)[0] > 0.0 && s.change(0, 2, 0)[0] < 0.0);
    let alone = s.texel(0, 1, 0, [9.0; 3], Mode::Alone);
    let w = tap_weight(tap(1, 0.5));
    for c in 0..3 {
        assert!((alone[c] - w * s.radiance[1][c]).abs() < 1e-6, "the bounce alone is the texel's gather, not the bundle: {alone:?}");
    }
    assert_eq!(s.texel(0, 1, 0, [9.0; 3], Mode::Off), [9.0; 3]);
    let (_, texels) = s.received[0].clone().unwrap();
    assert_eq!(texels.len(), 2);
}
