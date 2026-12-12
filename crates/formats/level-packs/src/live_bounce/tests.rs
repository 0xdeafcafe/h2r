use super::*;

/// Two walls facing each other across x, each seeing half the other: the
/// one at x = 0 faces +x, the one at x = 1 faces -x, and a third surfel
/// on the floor that sees both. One page of 2 by 1 texels: texel 0 over
/// the first wall, whose receiver sees half the second wall, texel 1 over
/// the second, whose receiver sees half the first.
fn pair() -> LiveBounce {
    let s = |position, normal| Surfel { position, normal, rho: [0.5; 3], lit: true, cluster: 0, sky: 0, glow: [0.0; 3] };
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
        lamps: Vec::new(),
        lamp_rows: vec![0; 4],
        lamp_words: Vec::new(),
        tap_rows: vec![0; 3],
        tap_words: Vec::new(),
        texel_sky: vec![0; 2],
        texel_cluster: vec![0; 2],
        texel_fill: vec![[0.0; 3]; 2],
        texel_normal: vec![normal_word([1.0, 0.0, 0.0]), normal_word([-1.0, 0.0, 0.0])],
        clusters: vec![ClusterLight { sky: [0.2, 0.3, 0.5], key: 1.0 }],
        water: Vec::new(),
        water_rows: Vec::new(),
        water_words: Vec::new(),
        water_dirs: Vec::new(),
        tint: [0.4, 0.6, 1.0],
        meter_ref: 0.0,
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

/// A page the grid's size reads each texel's own gather; a page twice the
/// grid's blends the four gathers about the texel's centre, so the live
/// light ramps across a level-1 grid instead of stepping every two texels;
/// a tap with no gather drops out and the rest carry the whole.
#[test]
fn a_bundle_texel_blends_the_grid_texels_about_it() {
    let p = Page { page: 0, grid: [2, 1], crop: [0, 0, 2, 1], texels: vec![0, 1] };
    assert_eq!(p.grid_taps(1, 0, [2, 1]), Some(vec![(1, 1.0)]), "the grid's own size: its own texel");
    // Page texel 1 of 4 sits at grid x 0.25 between the centres 0 and 1.
    let taps = p.grid_taps(1, 0, [4, 1]).unwrap();
    assert_eq!(taps.len(), 2);
    assert!((taps[0].1 - 0.75).abs() < 1e-6 && taps[0].0 == 0 && (taps[1].1 - 0.25).abs() < 1e-6 && taps[1].0 == 1, "{taps:?}");
    // Page texel 0 sits at grid x -0.25: the only tap on the grid is gather 0.
    assert_eq!(p.grid_taps(0, 0, [4, 1]), Some(vec![(0, 1.0)]));
    let holed = Page { page: 0, grid: [2, 1], crop: [0, 0, 2, 1], texels: vec![0, NO_GATHER] };
    assert_eq!(holed.grid_taps(1, 0, [4, 1]), Some(vec![(0, 1.0)]), "the tap with no gather drops out");
    let none = Page { page: 0, grid: [2, 1], crop: [0, 0, 2, 1], texels: vec![NO_GATHER; 2] };
    assert_eq!(none.grid_taps(1, 0, [4, 1]), None);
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
    assert_eq!((w.sun_map, w.bounce, w.receive), (None, Some((1, 0)), Some((RECEIVE_SLICES, 1))), "every surfel bounces each frame");
    for _ in 2..SETTLE_FRAMES - 1 {
        assert_eq!(s.next(baked, live, 1.0, Mode::Drawn).receive.map(|r| r.0), Some(RECEIVE_SLICES));
    }
    let w = s.next(baked, live, 1.0, Mode::Drawn);
    assert_eq!(w.receive, Some((1, 0)), "the frame it settles on receives every page");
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

/// [`pair`] with Bright Dynamic's sources: the floor surfel open to half
/// the sky and glowing, the second wall under a lamp, texel 0 open to a
/// quarter of the sky, texel 1 under the lamp and holding a fill.
fn lit_pair() -> LiveBounce {
    let mut lb = pair();
    lb.surfels[2].sky = sky_word([0.0, 0.0, 1.0], 0.5);
    lb.surfels[2].glow = [0.1, 0.0, 0.0];
    lb.lamps = vec![[0.0, 0.0, 2.0]];
    lb.lamp_rows = vec![0, 0, 1, 1];
    lb.lamp_words = vec![lamp(0, 0.5)];
    lb.tap_rows = vec![0, 0, 1];
    lb.tap_words = vec![lamp(0, 0.25)];
    lb.texel_sky = vec![sky_word([0.0, 0.0, 1.0], 0.25), 0];
    lb.texel_fill = vec![[0.0; 3], [0.05; 3]];
    lb
}

#[test]
fn the_bright_fields_round_trip_and_a_bad_lamp_or_cluster_is_refused() {
    let lb = lit_pair();
    assert_eq!(LiveBounce::from_bytes(&lb.to_bytes()).unwrap(), lb);
    let mut light = lb.clone();
    light.tap_words[0] = lamp(3, 0.5);
    assert!(LiveBounce::from_bytes(&light.to_bytes()).is_err(), "a tap names a light outside the file");
    let mut rows = lb.clone();
    rows.lamp_rows = vec![0, 1];
    assert!(LiveBounce::from_bytes(&rows.to_bytes()).is_err(), "lamp rows not one a surfel");
    let mut cluster = lb.clone();
    cluster.texel_cluster[1] = 4;
    assert!(LiveBounce::from_bytes(&cluster.to_bytes()).is_err(), "a cluster outside the file");
    let mut fill = lb.clone();
    fill.texel_fill.pop();
    assert!(LiveBounce::from_bytes(&fill.to_bytes()).is_err(), "a fill a gather");
    let mut normal = lb;
    normal.texel_normal.pop();
    assert!(LiveBounce::from_bytes(&normal.to_bytes()).is_err(), "a normal a gather");
}

/// A normal word reads back as its unit vector, a texel of it as
/// `Rgba8Snorm` reads `(n, 1)`, and the zero vector is the zero word: a
/// texel with no normal, which the arm lights on the geometric one.
#[test]
fn normal_words_carry_a_unit_vector_and_none_is_zero() {
    let n = normal_of(normal_word([0.0, 0.6, 0.8])).unwrap();
    assert!(n[0].abs() < 1e-6 && (n[1] - 0.6).abs() < 1.0 / 127.0 && (n[2] - 0.8).abs() < 1.0 / 127.0, "{n:?}");
    let long = normal_of(normal_word([0.0, 0.0, 5.0])).unwrap();
    assert!((long[2] - 1.0).abs() < 1e-6, "stored unit: {long:?}");
    let w = normal_word([1.0, 0.0, 0.0]);
    assert_eq!((w >> 24) as u8 as i8, 127, "the snorm alpha reads 1");
    assert_eq!(normal_word([0.0; 3]), 0);
    assert_eq!(normal_word([f32::NAN, 0.0, 0.0]), 0);
    assert_eq!(normal_of(0), None);
}

#[test]
fn sky_and_lamp_words_carry_their_values() {
    let w = sky_word([0.6, 0.0, 0.8], 0.5);
    // 127.5 rounds to 128: half a step off, which f32 puts a hair over.
    assert!((openness(w) - 0.5).abs() <= 0.5 / 255.0 + 1e-6);
    let b = bent(w);
    assert!((b[0] - 0.6).abs() < 1.0 / 127.0 && b[1] == 0.0 && (b[2] - 0.8).abs() < 1.0 / 127.0, "{b:?}");
    assert_eq!(openness(sky_word([0.0; 3], 2.0)), 1.0, "held at 1");
    let l = lamp(65_535, 0.25);
    assert_eq!(lamp_of(l), 65_535);
    assert!((lamp_share(l) - 0.25).abs() < 1.0 / 65535.0);
}

/// Under Live a change bursts `gi.bounces` frames, each bouncing every
/// surfel and receiving every page, then trickles in slices and settles;
/// a dial's change starts it again, and under Drawn the dials change
/// nothing.
#[test]
fn live_bursts_then_trickles_then_settles_and_a_dial_restarts_it() {
    let baked = [1.0, 0.0, 0.0];
    let mut s = Schedule::new();
    while !s.live() {
        assert_eq!(s.stage(), Stage::Reference);
        let w = s.next(baked, baked, 1.0, Mode::Live);
        assert_eq!(w.sources(), Mode::Drawn, "the reference is the sun's alone");
    }
    let knobs = Knobs::default();
    for f in 0..knobs.bounces {
        let w = s.next_with(baked, baked, 1.0, Mode::Live, knobs);
        assert_eq!((w.bounce, w.receive), (Some((1, 0)), Some((1, 0))), "burst frame {f}");
        assert_eq!(w.sources(), Mode::Live);
    }
    assert_eq!(s.stage(), Stage::Trickle);
    let w = s.next_with(baked, baked, 1.0, Mode::Live, knobs);
    assert_eq!(w.bounce.map(|b| b.0), Some(BOUNCE_SLICES));
    assert_eq!(w.receive.map(|r| r.0), Some(RECEIVE_SLICES));
    for _ in 1..TRICKLE_FRAMES {
        assert!(!s.next_with(baked, baked, 1.0, Mode::Live, knobs).is_idle());
    }
    assert!(s.next_with(baked, baked, 1.0, Mode::Live, knobs).is_idle());
    assert_eq!(s.stage(), Stage::Settled);
    let brighter = Knobs { sky: 2.0, ..knobs };
    let w = s.next_with(baked, baked, 1.0, Mode::Live, brighter);
    assert_eq!(w.receive, Some((1, 0)), "a dial starts a burst");
    let mut d = Schedule::new();
    while !d.live() {
        d.next(baked, baked, 1.0, Mode::Drawn);
    }
    for _ in 0..SETTLE_FRAMES {
        d.next_with(baked, baked, 1.0, Mode::Drawn, knobs);
    }
    assert!(d.next_with(baked, baked, 1.0, Mode::Drawn, brighter).is_idle(), "Drawn reads no dial");
}

/// A texel's live light is its sky through its openness, the gather of
/// surfels lit by sun, sky, lamps and glow, its lamp taps and its fill,
/// times its key; one term alone under `gi.view`; the floor under it.
#[test]
fn a_live_texel_sums_its_terms_over_the_floor() {
    let lb = lit_pair();
    let radiance = [[0.0; 3], [0.2, 0.2, 0.2], [0.0; 3]];
    let k = Knobs::default();
    let t = terms(&lb, 0, &radiance, &k);
    let sky = lb.clusters[0].sky.map(|c| k.sky * c * openness(lb.texel_sky[0]));
    for c in 0..3 {
        assert!((t.sky[c] - sky[c]).abs() < 1e-6);
        assert!((t.bounce[c] - 0.5 * 0.2).abs() < 1e-3, "half of the second wall");
    }
    assert_eq!((t.lamps, t.fill), ([0.0; 3], [0.0; 3]));
    let t1 = terms(&lb, 1, &radiance, &k);
    assert!((t1.lamps[2] - k.lamps * 0.25 * 2.0).abs() < 1e-4 && t1.lamps[0] == 0.0);
    assert_eq!(t1.fill, [0.05; 3], "a closed texel keeps its fill");
    let drawn = live_texel(&lb, Some(0), &radiance, &k, 1.0);
    for c in 0..3 {
        assert!((drawn[c] - t.sum()[c]).abs() < 1e-6);
    }
    assert_eq!(live_texel(&lb, Some(0), &radiance, &Knobs { view: 1, ..k }, 2.0), t.sky.map(|x| 2.0 * x), "the sky alone, exposed");
    let dark = live_texel(&lb, Some(0), &[[0.0; 3]; 3], &Knobs { sky: 0.0, ..k }, 1.0);
    assert_eq!(dark, lb.tint.map(|x| x * k.floor), "nothing lit: the floor, in the sky's tint");
    assert_eq!(live_texel(&lb, None, &radiance, &k, 1.0), dark, "no gather: the floor");
}

/// Under Live the floor surfel takes the sky through its openness, the
/// second wall its lamp, the floor its glow; the bounce colour follows
/// `gi.bounce.gain` under its ceiling. Drawn lights by the sun alone.
#[test]
fn live_lighting_adds_sky_lamps_and_glow_to_the_sun() {
    let lb = lit_pair();
    let k = Knobs::default();
    let l = lighting(&lb, [0.0, 0.0, -1.0], 1.0, &[1.0; 3], Mode::Live, &k);
    let o = openness(lb.surfels[2].sky);
    for c in 0..3 {
        assert!((l.direct[2][c] - k.sky * o * lb.clusters[0].sky[c]).abs() < 1e-6, "the floor's sky: {:?}", l.direct[2]);
    }
    // The lamp alone: with no sky, an occluded wall still takes some.
    let lamp = lighting(&lb, [0.0, 0.0, -1.0], 1.0, &[1.0; 3], Mode::Live, &Knobs { sky: 0.0, ..k });
    assert!((lamp.direct[1][2] - k.lamps * 0.5 * 2.0).abs() < 1e-4, "the wall's lamp: {:?}", lamp.direct[1]);
    assert_eq!(l.emit[2], [0.1 * k.glow, 0.0, 0.0]);
    let strong = lighting(&lb, [0.0, 0.0, -1.0], 1.0, &[1.0; 3], Mode::Live, &Knobs { gain: 4.0, ..k });
    assert_eq!(strong.rho[0], [MAX_RHO; 3], "held under the ceiling");
    let sun = lighting(&lb, [0.0, 0.0, -1.0], 1.0, &[1.0; 3], Mode::Drawn, &k);
    assert_eq!(sun.direct, vec![[0.0; 3]; 3], "Drawn: the sun alone, and it is below");
    assert_eq!(sun.emit, vec![[0.0; 3]; 3]);
}

/// The CPU solver under Live: at the authored state the meter is the
/// bake's and auto is 1; a dim sun turned away darkens the meter and auto
/// rises within its range; no texel is black.
#[test]
fn auto_exposure_holds_the_meter_to_the_bakes() {
    let mut lb = lit_pair();
    let (_, e) = converge(&lb, lb.to_sun, &[1.0; 3], &Knobs::default(), 24);
    lb.meter_ref = meter(&e);
    let mut s = Solver::new(&lb);
    let mut visible = |_: [f32; 3]| vec![1.0f32; 3];
    let ambient = |_: u32, _: u32, _: u32| [0.0; 3];
    for _ in 0..(REFERENCE_PASSES / REFERENCE_PER_FRAME + 64) {
        s.step(lb.to_sun, 1.0, Mode::Live, &mut visible, &ambient);
    }
    assert!((s.auto - 1.0).abs() < 1e-3, "authored: {}", s.auto);
    for _ in 0..64 {
        s.step([-1.0, 0.0, 0.0], 0.1, Mode::Live, &mut visible, &ambient);
    }
    assert!(s.auto > 1.0 && s.auto <= AUTO_RANGE.1, "a dim sun: {}", s.auto);
    assert!(s.schedule.settled());
    let (mode, texels) = s.received[0].clone().unwrap();
    assert_eq!(mode, Mode::Live);
    assert!(texels.iter().all(|t| t.iter().all(|&c| c > 0.0)), "no texel is black: {texels:?}");
    s.knobs.auto = false;
    s.step([-1.0, 0.0, 0.0], 0.1, Mode::Live, &mut visible, &ambient);
    assert_eq!(s.auto, 1.0);
}

/// [`pair`] with a sheet of water below its middle: one patch facing up,
/// seen by surfel 0 (row 0) and by gather 1 (row 4, after the three
/// surfels and gather 0), each along the mirror direction of a sun at 45
/// degrees towards +x.
fn wet_pair() -> LiveBounce {
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let mut lb = pair();
    lb.water = vec![WaterPatch { position: [1.0, 0.0, 0.0], normal: [0.0, 0.0, 1.0], lit: true, cluster: 0 }];
    lb.water_rows = vec![0, 1, 1, 1, 1, 2];
    lb.water_words = vec![lamp(0, 0.25), lamp(0, 0.5)];
    lb.water_dirs = vec![sky_word([-h, 0.0, h], 1.0); 2];
    lb
}

#[test]
fn water_round_trips_and_a_bad_patch_or_row_is_refused() {
    let lb = wet_pair();
    assert_eq!(LiveBounce::from_bytes(&lb.to_bytes()).unwrap(), lb);
    assert_eq!(lb.water_taps(0).0.len(), 1);
    assert_eq!(lb.water_taps(1).0.len(), 0);
    assert_eq!(lb.water_taps(4).0.len(), 1);
    assert!(pair().water_taps(0).0.is_empty(), "a file with no water has no taps");
    let mut patch = lb.clone();
    patch.water_words[0] = lamp(1, 0.5);
    assert!(LiveBounce::from_bytes(&patch.to_bytes()).is_err(), "a tap names a patch outside the file");
    let mut rows = lb.clone();
    rows.water_rows.pop();
    assert!(LiveBounce::from_bytes(&rows.to_bytes()).is_err(), "rows not one a surfel and a gather");
    let mut dirs = lb.clone();
    dirs.water_dirs.pop();
    assert!(LiveBounce::from_bytes(&dirs.to_bytes()).is_err(), "a direction a tap");
    let mut cluster = lb;
    cluster.water[0].cluster = 5;
    assert!(LiveBounce::from_bytes(&cluster.to_bytes()).is_err(), "a patch's cluster outside the file");
}

#[test]
fn water_reflects_more_at_grazing_and_sends_the_sun_along_the_mirror_direction() {
    assert!((water_fresnel(1.0) - WATER_F0).abs() < 1e-6);
    assert!((water_fresnel(0.0) - 1.0).abs() < 1e-6);
    assert!(water_fresnel(0.2) > water_fresnel(0.8));
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let patch = WaterPatch { position: [1.0, 0.0, 0.0], normal: [0.0, 0.0, 1.0], lit: true, cluster: 0 };
    let sun = [h, 0.0, h];
    let along = water_radiance(&patch, sun, [1.0; 3], None, [-h, 0.0, h]);
    let off = water_radiance(&patch, sun, [1.0; 3], None, [0.0, 0.0, 1.0]);
    assert!(along[0] > 0.3, "the glint is {}", along[0]);
    assert!(off[0] < 0.01, "away from the mirror direction it is {}", off[0]);
    let shaded = water_radiance(&WaterPatch { lit: false, ..patch }, sun, [1.0; 3], None, [-h, 0.0, h]);
    assert_eq!(shaded, [0.0; 3], "a patch the sun does not light glints nothing");
    let sky = water_radiance(&WaterPatch { lit: false, ..patch }, sun, [1.0; 3], Some([0.2, 0.3, 0.5]), [0.0, 0.0, 1.0]);
    assert!((sky[2] - 0.5 * WATER_F0).abs() < 1e-5, "the sky's mirror image head on is {}", sky[2]);
}

#[test]
fn water_lights_what_sees_it_and_the_dial_and_the_shadow_turn_it_off() {
    let lb = wet_pair();
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let sun = [h, 0.0, h];
    let knobs = Knobs::default();
    let sunlit = [1.0; 4];
    let l = lighting(&lb, sun, 1.0, &sunlit, Mode::Drawn, &knobs);
    // The share 0.25 of the glint (0.383) at k.x = 2.
    assert!((l.water[0][0] - 0.25 * 2.0 * 0.383).abs() < 0.02, "surfel 0 gets {:?}", l.water[0]);
    assert_eq!(l.water[1], [0.0; 3], "a surfel with no tap gets none");
    let off = lighting(&lb, sun, 1.0, &sunlit, Mode::Drawn, &Knobs { water: 0.0, ..knobs });
    assert!(off.water.is_empty(), "gi.water 0 draws no water");
    let shadow = lighting(&lb, sun, 1.0, &[1.0, 1.0, 1.0, 0.0], Mode::Drawn, &knobs);
    assert_eq!(shadow.water[0], [0.0; 3], "a patch in shadow glints nothing");
    let dark = lighting(&lb, sun, 1.0, &sunlit[..3], Mode::Drawn, &knobs);
    assert!(dark.water[0][0] > 0.0, "a patch past the visibility is lit");
    // A gather's row follows the surfels'.
    let g = water_in(&lb, lb.surfels.len() + 1, sun, 1.0, &sunlit[3..], false, &knobs);
    assert!((g[0] - 0.5 * 2.0 * 0.383).abs() < 0.04, "gather 1 gets {g:?}");
}

/// An attached light's change stirs a settled live phase into a trickle
/// of `TRICKLE_FRAMES`, with no burst; the reference and a burst are left
/// as they are.
#[test]
fn a_stir_trickles_a_settled_live_phase_without_a_burst() {
    let baked = [1.0, 0.0, 0.0];
    let knobs = Knobs::default();
    let mut s = Schedule::new();
    s.stir();
    assert_eq!(s.stage(), Stage::Reference, "the reference is not stirred");
    while !s.live() {
        s.next(baked, baked, 1.0, Mode::Live);
    }
    let w = s.next_with(baked, baked, 1.0, Mode::Live, knobs);
    assert_eq!(w.bounce, Some((1, 0)));
    s.stir();
    assert_eq!(s.stage(), Stage::Burst, "a burst runs on");
    while !s.next_with(baked, baked, 1.0, Mode::Live, knobs).is_idle() {}
    assert_eq!(s.stage(), Stage::Settled);
    s.stir();
    assert_eq!(s.stage(), Stage::Trickle);
    let w = s.next_with(baked, baked, 1.0, Mode::Live, knobs);
    assert_eq!(w.receive.map(|r| r.0), Some(RECEIVE_SLICES), "a trickle, not a burst");
    for _ in 1..TRICKLE_FRAMES {
        assert!(!s.next_with(baked, baked, 1.0, Mode::Live, knobs).is_idle());
    }
    assert!(s.next_with(baked, baked, 1.0, Mode::Live, knobs).is_idle(), "settled again after the trickle");
}

/// The SH of a sky whose radiance at `d` is `f(d)` over the upper
/// hemisphere and nothing below, projected numerically, as
/// `native_render::atmosphere` projects the model.
fn hemisphere_sh(f: impl Fn([f32; 3]) -> [f32; 3]) -> [[f32; 3]; 9] {
    let (nz, nphi) = (32, 64);
    let mut sh = [[0.0f32; 3]; 9];
    let dw = 2.0 * std::f32::consts::PI / (nz * nphi) as f32;
    for i in 0..nz {
        let z = (i as f32 + 0.5) / nz as f32;
        let r = (1.0 - z * z).sqrt();
        for j in 0..nphi {
            let phi = 2.0 * std::f32::consts::PI * (j as f32 + 0.5) / nphi as f32;
            let d = [r * phi.cos(), r * phi.sin(), z];
            let (y, v) = (sh9(d), f(d));
            for k in 0..9 {
                for c in 0..3 {
                    sh[k][c] += v[c] * y[k] * dw;
                }
            }
        }
    }
    sh
}

/// Slice 2's sky shape: the flat shape draws as slice 1 at every texel;
/// an open floor under the authored sky gathers the fitted sky exactly; a
/// narrow cone overhead sees more of a sky bright at the zenith than one
/// towards the horizon; the clouds dim it; no shape is slice 1.
#[test]
fn the_sky_shape_keeps_the_authored_floor_and_moves_the_rest() {
    let flat = SkyShape::flat();
    for word in [sky_word([0.0, 0.0, 1.0], 1.0), sky_word([1.0, 0.0, 0.0], 0.4), sky_word([0.0; 3], 0.0)] {
        let s = sky_scale(Some(&flat), word);
        assert!(s.iter().all(|v| (v - 1.0).abs() < 1e-3), "flat: {s:?} for {word:#x}");
    }
    assert_eq!(sky_scale(None, sky_word([1.0, 0.0, 0.0], 0.4)), [1.0; 3], "no shape: slice 1");
    let blue = [0.2, 0.4, 0.8];
    let sh = hemisphere_sh(|_| blue);
    let reference = cone_mean(&sh, [0.0, 0.0, 1.0], 0.0);
    for c in 0..3 {
        assert!((reference[c] - blue[c]).abs() < 0.15 * blue[c], "the open mean is near the sky's radiance (order 2 of a hemisphere step): {reference:?}");
    }
    let authored = SkyShape { sh, reference, cloud: 0.0, sun: [1.0; 3] };
    let floor = sky_scale(Some(&authored), sky_word([0.0, 0.0, 1.0], 1.0));
    assert!(floor.iter().all(|v| (v - 1.0).abs() < 1e-4), "the open floor at the authored sun: {floor:?}");
    let zenith = hemisphere_sh(|d| [0.2 + 0.4 * d[2]; 3]);
    let shaped = SkyShape { sh: zenith, reference: cone_mean(&zenith, [0.0, 0.0, 1.0], 0.0), cloud: 0.0, sun: [1.0; 3] };
    let up = sky_scale(Some(&shaped), sky_word([0.0, 0.0, 1.0], 0.3));
    let side = sky_scale(Some(&shaped), sky_word([1.0, 0.0, 0.0], 0.3));
    assert!(up[1] > 1.0 && side[1] < up[1], "overhead sees the bright zenith, the wall the horizon: {up:?} {side:?}");
    let cloudy = SkyShape { cloud: 0.5, ..authored };
    let dim = sky_scale(Some(&cloudy), sky_word([0.0, 0.0, 1.0], 1.0));
    assert!(dim.iter().all(|v| (v - 0.5).abs() < 1e-3), "half cover halves an open floor's sky: {dim:?}");
    assert!((open_sky(Some(&cloudy)) - 0.5).abs() < 1e-3);
    let lb = lit_pair();
    let radiance = [[0.0; 3]; 3];
    let slice1 = terms(&lb, 0, &radiance, &Knobs::default());
    let slice2 = terms(&lb, 0, &radiance, &Knobs { shape: Some(flat), ..Knobs::default() });
    for c in 0..3 {
        assert!((slice1.sky[c] - slice2.sky[c]).abs() < 1e-4 && (slice1.fill[c] - slice2.fill[c]).abs() < 1e-4, "flat equals slice 1");
    }
}

/// The sun's colour change (`k' / k`) scales the sun on the surfels
/// under Live; Drawn keeps the fitted sun.
#[test]
fn the_shapes_sun_tints_the_live_sun_only() {
    let lb = lit_pair();
    let up = [0.0, 0.0, 1.0];
    let plain = Knobs { sky: 0.0, lamps: 0.0, ..Knobs::default() };
    let tinted = Knobs { shape: Some(SkyShape { sun: [1.0, 0.5, 0.25], ..SkyShape::flat() }), ..plain };
    let a = lighting(&lb, up, 1.0, &[1.0; 3], Mode::Live, &plain);
    let b = lighting(&lb, up, 1.0, &[1.0; 3], Mode::Live, &tinted);
    for i in 0..3 {
        for (c, t) in [1.0f32, 0.5, 0.25].iter().enumerate() {
            assert!((b.direct[i][c] - a.direct[i][c] * t).abs() < 1e-6);
        }
    }
    let drawn = lighting(&lb, up, 1.0, &[1.0; 3], Mode::Drawn, &tinted);
    assert_eq!(drawn.direct, direct(&lb, up, 1.0, &[1.0; 3]));
}

/// Drifting clouds hold a Live solve in its trickle without a new burst;
/// a restart bursts again.
#[test]
fn drifting_clouds_keep_the_trickle_and_a_restart_bursts() {
    let baked = [1.0, 0.0, 0.0];
    let mut s = Schedule::new();
    while !s.live() {
        s.next(baked, baked, 1.0, Mode::Live);
    }
    let k = Knobs::default();
    for _ in 0..(k.bounces + TRICKLE_FRAMES + 1) {
        s.next_with(baked, baked, 1.0, Mode::Live, k);
    }
    assert_eq!(s.stage(), Stage::Settled);
    s.keep_trickling();
    let w = s.next_with(baked, baked, 1.0, Mode::Live, k);
    assert_eq!(w.receive.map(|r| r.0), Some(RECEIVE_SLICES), "a trickle, not a burst");
    for _ in 0..200 {
        s.keep_trickling();
        assert!(!s.next_with(baked, baked, 1.0, Mode::Live, k).is_idle(), "it never settles while the clouds drift");
    }
    s.restart();
    assert_eq!(s.next_with(baked, baked, 1.0, Mode::Live, k).receive, Some((1, 0)), "a restart bursts");
}

#[test]
fn a_repacked_page_reads_each_texel_from_its_charts_retail_point() {
    use crate::lightmap_bundle::ChartRemap;
    // An 8 by 4 grid on an 8 by 4 retail page, gather y * 8 + x; the
    // bundle page is 16 by 8 and retail texels 0..2 by 0..2 are drawn
    // doubled at (10, 4): grid texels 5..7 by 2..4.
    let page = Page { page: 2, grid: [8, 4], crop: [0, 0, 8, 4], texels: (0..32).collect() };
    let chart = ChartRemap { page: 2, rect: [0, 0, 2, 2], at: [10, 4], scale: 2.0 };
    let out = page.repacked(&[chart], [8, 4], [16, 8]);
    assert_eq!(out.grid, [8, 4]);
    assert_eq!(out.gather_at(5, 2), Some(0));
    assert_eq!(out.gather_at(6, 2), Some(1));
    assert_eq!(out.gather_at(5, 3), Some(8));
    assert_eq!(out.gather_at(6, 3), Some(9));
    // The gutter beside the chart takes its edge; far from it, nothing.
    assert_eq!(out.gather_at(4, 2), Some(0));
    assert_eq!(out.gather_at(0, 0), None);
    assert_eq!(page.repacked(&[], [8, 4], [16, 8]), page, "no charts: as it is");
}

/// [`pair`] with two texels that gather nothing (no surfel meets their rays,
/// the dead surfels of a cell under the surface), no lamp, no fill and no
/// sun: texel 0 open to the sky, texel 1 under an overhang with sky
/// visibility 0. Only the sky term can light them.
fn overhang() -> LiveBounce {
    let mut lb = pair();
    lb.gathers = vec![0, 0, 0];
    lb.gather_words = Vec::new();
    lb.texel_sky = vec![sky_word([0.0, 0.0, 1.0], 1.0), sky_word([0.0; 3], 0.0)];
    lb
}

/// Under an overhang (sky visibility 0, no gather) a texel still takes the
/// sky's occluded share and is not black, as Retail's lit rock there; a
/// sealed cluster (black sky) stays dark.
#[test]
fn a_texel_under_an_overhang_with_no_sky_visibility_still_takes_light() {
    let lb = overhang();
    let k = Knobs::default();
    let radiance = [[0.0; 3]; 3];
    let open = live_texel(&lb, Some(0), &radiance, &k, 1.0);
    let shut = live_texel(&lb, Some(1), &radiance, &k, 1.0);
    for c in 0..3 {
        let share = shut[c] / open[c];
        assert!(shut[c] > 0.0 && (share - SKY_OCCLUDED).abs() < 0.02, "channel {c}: the overhang takes {share} of the open texel's light, not 0");
    }
    // Under a flat shape the same; the surfel side agrees.
    let shaped = Knobs { shape: Some(SkyShape::flat()), ..k };
    let s = live_texel(&lb, Some(1), &radiance, &shaped, 1.0);
    for c in 0..3 {
        assert!((s[c] - shut[c]).abs() < 5e-3 * shut[c]);
    }
    let l = lighting(&lb, [0.0, 0.0, -1.0], 1.0, &[1.0; 3], Mode::Live, &k);
    assert!(l.direct[0].iter().all(|&v| v > 0.0), "a surfel with sky 0 takes the occluded share: {:?}", l.direct[0]);
    let mut sealed = lb;
    sealed.clusters[0].sky = [0.0; 3];
    let dark = live_texel(&sealed, Some(1), &radiance, &k, 1.0);
    assert!(dark.iter().zip(sealed.tint).all(|(d, t)| (d - t * k.floor).abs() < 1e-6), "no sky, no light: the floor: {dark:?}");
}

/// The solved colour at the authored sun follows the retail page's hue: a
/// cluster fitted with a blue sky over texels whose retail light is warm
/// red-brown draws blue by the key alone, and warm after [`fit_hue`], at
/// the luminance the key wants.
#[test]
fn the_solved_hue_follows_the_retail_page() {
    let mut lb = overhang();
    lb.clusters[0].sky = [0.2, 0.3, 0.5];
    let k = Knobs { water: 0.0, ..Knobs::default() };
    let visible = [1.0f32; 3];
    // Retail's light there: red rock in shade, and under its overhang.
    let targets = [Some([0.30, 0.16, 0.10]), Some([0.12, 0.065, 0.04])];
    let chroma = |v: [f32; 3]| {
        let s: f32 = v.iter().sum();
        v.map(|x| x / s)
    };
    let draw = |lb: &LiveBounce| {
        let (radiance, _) = converge(lb, lb.to_sun, &visible, &k, 8);
        [0, 1].map(|g| live_texel(lb, Some(g), &radiance, &k, 1.0))
    };
    let before = draw(&lb);
    let want = chroma(targets[0].unwrap());
    let err = chroma(before[0]).iter().zip(want).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(err > 0.15, "the blue sky draws the wrong hue before the fit: {:?}", chroma(before[0]));
    let to_sun = lb.to_sun;
    fit_hue(&mut lb, to_sun, &visible, &k, &targets);
    let after = draw(&lb);
    for (g, t) in targets.iter().enumerate() {
        let (c, w) = (chroma(after[g]), chroma(t.unwrap()));
        for i in 0..3 {
            assert!((c[i] - w[i]).abs() < 0.03, "texel {g} channel {i}: hue {c:?} against retail's {w:?}");
        }
    }
    let (a, b) = (luminance(before[0]), luminance(after[0]));
    assert!((b / a - 1.0).abs() < 0.1, "the fit moves the colour, not the brightness: {a} to {b}");
}
