use super::*;

fn blob(a: f32, b: f32) -> Vec<u8> {
    let mut v = vec![1u8, 0x35, 0, 0];
    v.extend(a.to_be_bytes());
    v.extend(b.to_be_bytes());
    v.resize(32, 0);
    v
}

/// The assault rifle's flash lifespan, `0x35 .. 0.1 0.115`, reads as its
/// two floats, in either order; short or non-number bytes give none.
#[test]
fn a_function_s_range_is_its_two_words() {
    assert_eq!(range(&blob(0.1, 0.115)), Some([0.1, 0.115]));
    assert_eq!(range(&blob(0.115, 0.1)), Some([0.1, 0.115]));
    assert_eq!(range(&[1, 0x35, 0, 0]), None);
    assert_eq!(range(&blob(f32::NAN, 1.0)), None);
}

/// The flash's emission rate holds 14.7 to 15 at `+0x10`, its output words
/// zero; a rate with output words keeps them.
#[test]
fn a_rate_falls_back_to_the_input_range() {
    let mut v = vec![1u8, 0x34, 0, 0];
    v.extend([0u8; 12]);
    v.extend(14.7f32.to_be_bytes());
    v.extend(15.0f32.to_be_bytes());
    assert_eq!(rate_range(&v), Some([14.7, 15.0]));
    assert_eq!(rate_range(&blob(2.0, 4.0)), Some([2.0, 4.0]));
}

#[test]
fn additive_blends_pick_the_additive_stem() {
    assert_eq!(blend_code("add_src_times_srcalpha"), 3);
    assert_eq!(blend_code("additive"), 3);
    assert_eq!(blend_code("alpha_blend"), 0);
    assert_eq!(blend_code("pre_multiplied_alpha"), 0);
    assert_eq!(blend_code("multiply"), 0);
}

fn flash() -> Emitter {
    Emitter {
        start: [1.0, 1.0],
        rate: [14.7, 15.0],
        lifespan: [0.1, 0.115],
        velocity: [0.0, 0.0],
        size: [0.0625, 0.05],
        scale: [1.0, 1.0],
        alpha: 1.0,
        ..Default::default()
    }
}

/// The flash: one starting particle and a rate over one tick is one
/// particle; the size is the middle of its range times the scales; the
/// lifespan carries.
#[test]
fn the_muzzle_flash_is_one_particle_of_its_size_and_life() {
    let key = TagKey::new(FourCC(*b"prt3"), "halo3\\fx\\flash");
    let s = spec(&flash(), &key, 3, 1.0 / 30.0, 0).unwrap();
    assert_eq!(s.prt3, key);
    assert_eq!(s.effect.count, [1, 1]);
    assert!((s.effect.radius[0] - 0.05625).abs() < 1e-6);
    assert_eq!(s.part.lifespan, [0.1, 0.115]);
    assert_eq!(s.part.blend, 3);
    assert_eq!(s.effect.tint[0][0], 1.0);
}

/// A longer event spawns its rate over its length; a system that emits
/// nothing or has no size is left out with its reason.
#[test]
fn rate_over_the_event_and_empty_systems() {
    let key = TagKey::new(FourCC(*b"prt3"), "p");
    let mut e = flash();
    e.start = [0.0; 2];
    e.rate = [30.0, 30.0];
    assert_eq!(spec(&e, &key, 0, 1.0, 2).unwrap().effect.count, [30, 30]);
    assert_eq!(spec(&e, &key, 0, 1.0, 2).unwrap().effect.location, 2);
    e.rate = [0.0; 2];
    assert!(spec(&e, &key, 0, 1.0, 0).unwrap_err().contains("no particles"));
    let mut e = flash();
    e.size = [0.0; 2];
    assert!(spec(&e, &key, 0, 1.0, 0).unwrap_err().contains("size"));
}

/// A sheet of two frames shows its first; one picture shows whole.
#[test]
fn a_sheet_shows_its_first_frame() {
    let sheet = [[2.0, 0.0, 0.0, 0.0], [0.5, 0.0, 0.5, 1.0], [0.0, 0.0, 0.5, 1.0]];
    assert_eq!(first_frame(&sheet), Some([0.5, 1.0, 0.0, 1.0]));
    assert_eq!(first_frame(&[[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 1.0]]), None);
    assert_eq!(first_frame(&[]), None);
}

/// An emitter's cone is the spec's velocity cone in radians; no cone is
/// none (not the old fixed 0.1).
#[test]
fn the_emission_cone_carries() {
    let key = TagKey::new(FourCC(*b"prt3"), "p");
    let mut e = flash();
    e.cone = 45.0;
    let s = spec(&e, &key, 0, 1.0, 0).unwrap();
    assert!((s.effect.velocity_cone - 45.0f32.to_radians()).abs() < 1e-6);
    e.cone = 0.0;
    assert_eq!(spec(&e, &key, 0, 1.0, 0).unwrap().effect.velocity_cone, 0.0);
}

/// Physics ride on the spec; the caller names the `pmov` it wrote.
#[test]
fn physics_ride_on_the_spec() {
    let key = TagKey::new(FourCC(*b"prt3"), "p");
    let mut e = flash();
    assert_eq!(spec(&e, &key, 0, 1.0, 0).unwrap().physics, None);
    e.physics = Some([1.0, 2.0, 0.0]);
    let s = spec(&e, &key, 0, 1.0, 0).unwrap();
    assert_eq!(s.physics, Some([1.0, 2.0, 0.0]));
    assert_eq!(s.movement, None);
}

/// The palette's tint is the colour of the gradient's far half at full
/// strength; a black gradient has none; a tint keeps the emitter's alpha.
#[test]
fn a_gradient_tints_with_its_bright_end() {
    // 4 by 1: black, dark red, then two orange texels (200, 100, 0).
    let px = [0, 0, 0, 255, 50, 0, 0, 255, 200, 100, 0, 255, 200, 100, 0, 255];
    let t = gradient_tint(4, 1, &px).unwrap();
    assert!((t[0] - 1.0).abs() < 1e-6 && (t[1] - 0.5).abs() < 1e-6 && t[2] == 0.0, "{t:?}");
    assert_eq!(gradient_tint(2, 1, &[0; 8]), None);
    assert_eq!(gradient_tint(2, 2, &[0; 4]), None);
    let key = TagKey::new(FourCC(*b"prt3"), "p");
    let mut e = flash();
    e.alpha = 0.5;
    let s = spec(&e, &key, 0, 1.0, 0).unwrap().tinted(t);
    assert!(s.effect.tint[0].iter().zip([0.5, 1.0, 0.5, 0.0]).all(|(a, b)| (a - b).abs() < 1e-6), "{:?}", s.effect.tint);
}

/// A movement tag is one kind 0 stage of three constants, named by its
/// values.
#[test]
fn a_movement_tag_is_one_physics_stage() {
    let (key, root) = movement_tag("halo3\\", [1.0, 2.0, -0.15]).unwrap();
    assert_eq!(key.group, FourCC(*b"pmov"));
    assert_eq!(key.path, "halo3\\particle_physics\\g100_d200_tn15");
    let d = Defs::builtin().group(FourCC(*b"pmov")).unwrap();
    let r = defs::from_built(d, &root).unwrap();
    assert_eq!(r.at("movements[0].kind"), Some(&Val::Int(0)));
}

fn be(v: f32) -> [u8; 4] {
    v.to_be_bytes()
}

/// A Halo 3 curve function: the output range, then one set of pieces (type,
/// end, coefficients) per set.
fn curve(range: [f32; 2], flags: u8, sets: &[&[(u8, f32, &[f32])]]) -> Vec<u8> {
    let mut b = vec![8, flags, 0, 0];
    b.extend(be(range[0]));
    b.extend(be(range[1]));
    b.resize(0x20, 0);
    for set in sets {
        b.extend((set.len() as u32).to_be_bytes());
        for (kind, end, coefficients) in *set {
            b.extend([*kind, 0, 0, 0xcd]);
            b.extend(be(*end));
            for c in *coefficients {
                b.extend(be(*c));
            }
        }
    }
    b
}

/// An alpha that holds at 1 until 0.8 of the life and falls to 0 by its
/// end (two lines, each given as slope and intercept of the age): sampled
/// at 0, 1/3, 2/3 and 1.
#[test]
fn an_alpha_curve_over_the_age_is_sampled() {
    let blob = curve([0.0, 1.0], 0x34, &[&[(4, 0.8, &[0.0, 1.0]), (4, f32::MAX, &[-5.0, 5.0])]]);
    let s = age_samples(&blob).expect("a curve");
    assert!((s[0] - 1.0).abs() < 1e-5 && (s[1] - 1.0).abs() < 1e-5 && (s[2] - 1.0).abs() < 1e-5, "{s:?}");
    assert!(s[3].abs() < 1e-5, "{s:?}");
}

/// A cubic piece, the output range as the curve's limits (`0.5..1`, the
/// sample a fraction of the larger), a ranged function's two sets as their
/// mean.
#[test]
fn a_cubic_curve_maps_onto_its_range_and_a_ranged_one_is_the_mean() {
    // 0.2 + 0.8 x: from 0.6 of the largest to 1.
    let blob = curve([0.5, 1.0], 0x34, &[&[(7, f32::MAX, &[0.0, 0.0, 0.8, 0.2])]]);
    let s = age_samples(&blob).unwrap();
    assert!((s[0] - 0.6).abs() < 1e-5 && (s[3] - 1.0).abs() < 1e-5, "{s:?}");
    // Two sets, x and 1 - x: the mean is a flat 0.5 of the range.
    let ranged = curve([0.0, 1.0], 0x35, &[&[(4, f32::MAX, &[1.0, 0.0])], &[(4, f32::MAX, &[-1.0, 1.0])]]);
    let m = age_samples(&ranged).unwrap();
    assert!(m.iter().all(|v| (v - 0.5).abs() < 1e-5), "{m:?}");
}

/// A constant, a curve that stays at its maximum and a piece of another
/// type are not age curves.
#[test]
fn only_a_readable_changing_curve_is_an_age_curve() {
    let constant = {
        let mut b = vec![1, 0x35, 0, 0];
        b.extend(be(1.0));
        b.extend(be(1.0));
        b.resize(32, 0);
        b
    };
    assert_eq!(age_samples(&constant), None);
    assert_eq!(age_samples(&curve([0.0, 1.0], 0x34, &[&[(4, f32::MAX, &[0.0, 1.0])]])), None);
    assert_eq!(age_samples(&curve([0.0, 1.0], 0x34, &[&[(5, f32::MAX, &[0.0; 7])]])), None);
}

/// A spline 2 piece (type `0xa`: a cubic, then its start, span and
/// exponent): the cubic is of the piece's own age raised to the exponent.
/// The piece is a plateau-then-fade alpha read off the disc (a line holding
/// 1 to 0.61, then the cubic `-1.32452 t^3 + 0.760141 t^2 - 0.435625 t + 1`
/// over 0.61..1 with exponent 0.628303).
#[test]
fn a_spline_2_piece_raises_its_own_age_to_its_exponent() {
    let piece = [-1.32452, 0.760141, -0.435625, 1.0, 0.61, 0.39, 0.628303];
    let blob = curve([0.0, 1.0], 0x34, &[&[(4, 0.61, &[0.0, 1.0]), (0xa, f32::MAX, &piece)]]);
    assert!(curve_readable(&blob));
    let s = age_samples(&blob).expect("a curve");
    // Ages 0 and 1/3 are the plateau; 2/3 and 1 are in the piece.
    assert!((s[0] - 1.0).abs() < 1e-5 && (s[1] - 1.0).abs() < 1e-5, "{s:?}");
    let want = |age: f32| {
        let t = ((age - 0.61) / 0.39f32).powf(0.628303);
        (-1.32452 * t * t * t + 0.760141 * t * t - 0.435625 * t + 1.0f32).clamp(0.0, 1.0)
    };
    assert!((s[2] - want(2.0 / 3.0)).abs() < 1e-4, "{s:?}");
    assert!(s[3].abs() < 1e-4, "{s:?}");
    // Without the exponent (1) the same age lands elsewhere.
    let plain = [-1.32452, 0.760141, -0.435625, 1.0, 0.61, 0.39, 1.0];
    let blob = curve([0.0, 1.0], 0x34, &[&[(4, 0.61, &[0.0, 1.0]), (0xa, f32::MAX, &plain)]]);
    assert!((age_samples(&blob).expect("a curve")[2] - s[2]).abs() > 0.01);
}

/// A curve of one spline 2 piece from age 0 (a size, `-2 t^2 ... ` read off
/// the disc) is carried whole.
#[test]
fn a_spline_2_curve_from_age_zero_is_carried() {
    let piece = [-2.0, 3.0, 0.0, 0.0, 0.0, 1.0, 0.266667];
    let blob = curve([0.25, 1.25], 0x34, &[&[(0xa, f32::MAX, &piece)]]);
    assert!(curve_readable(&blob));
    let s = age_samples(&blob).expect("a curve");
    // Limits 0.25..1.25 as a fraction of 1.25: 0.2 at age 0, 1 at age 1.
    assert!((s[3] - 1.0).abs() < 1e-5 && (s[0] - 0.2).abs() < 1e-5, "{s:?}");
}

/// The curves land on the `prt3`'s size and alpha properties as a linear
/// key function over the age (input 0), and a variant has its own key.
#[test]
fn the_curves_are_written_to_the_size_and_alpha_properties() {
    let d = Defs::builtin().group(FourCC(*b"prt3")).unwrap();
    let root = defs::to_built(d, &defs::default_record(d), &mut |_| None).unwrap();
    let alpha = [1.0, 1.0, 0.5, 0.0];
    let made = with_curves(&root, None, Some(alpha)).unwrap();
    let r = defs::from_built(d, &made).unwrap();
    assert_eq!(r.at("alpha.input"), Some(&Val::Int(0)));
    let Some(Val::Data(bytes)) = r.at("alpha.function") else { panic!("alpha function") };
    let f = Function::parse(bytes).unwrap();
    assert_eq!(f.kind, FunctionType::LinearKey);
    for (i, want) in alpha.iter().enumerate() {
        let got = f.evaluate(i as f32 / 3.0, 0.0);
        // The samples are stored in 255ths (one key, one content).
        assert!((got - want).abs() <= 0.5 / 255.0 + 1e-6, "key {i}: {got} for {want}");
    }
    let base = TagKey::new(FourCC(*b"prt3"), "halo3\\fx\\smoke");
    let a = curve_key(&base, None, Some(alpha));
    assert_ne!(a, base);
    assert_ne!(a, curve_key(&base, Some(alpha), None));
    assert_eq!(a, curve_key(&base, None, Some(alpha)));
}

/// Two curves of one key (the same 255ths) make one tag, and two physics of
/// one name make one tag: a key never names two contents.
#[test]
fn one_key_is_one_content() {
    let d = Defs::builtin().group(FourCC(*b"prt3")).unwrap();
    let root = defs::to_built(d, &defs::default_record(d), &mut |_| None).unwrap();
    let (a, b) = ([1.0, 0.6001, 0.31, 0.0], [1.0, 0.5999, 0.3101, 0.0]);
    let base = TagKey::new(FourCC(*b"prt3"), "halo3\\fx\\smoke");
    assert_eq!(curve_key(&base, None, Some(a)), curve_key(&base, None, Some(b)));
    assert_eq!(with_curves(&root, None, Some(a)).unwrap(), with_curves(&root, None, Some(b)).unwrap());

    let (k1, t1) = movement_tag("halo3\\", [1.0, 0.5, 1.5]).unwrap();
    let (k2, _) = movement_tag("halo3\\", [1.0, 0.5, 1.5001]).unwrap();
    assert_ne!(k1, k2, "a value off the hundredths has its own name");
    assert!(k2.path.ends_with(&format!("_tx{:08x}", 1.5001f32.to_bits())), "{}", k2.path);
    assert_eq!(movement_tag("halo3\\", [1.0, 0.5, 1.5]).unwrap().1, t1);
}

/// A flat curve is readable (it carries as a constant); a piece of another
/// type is not, and is the loss [`not_carried`] names.
#[test]
fn a_curve_is_readable_when_every_piece_is_a_line_or_a_cubic() {
    assert!(curve_readable(&curve([0.0, 1.0], 0x34, &[&[(4, f32::MAX, &[0.0, 1.0])]])));
    assert!(curve_readable(&curve([0.0, 1.0], 0x35, &[&[(7, f32::MAX, &[0.0, 0.0, 0.8, 0.2])], &[(4, f32::MAX, &[-1.0, 1.0])]])));
    assert!(curve_readable(&curve([0.0, 1.0], 0x34, &[&[(0xa, f32::MAX, &[0.0; 7])]])));
    assert!(!curve_readable(&curve([0.0, 1.0], 0x34, &[&[(5, f32::MAX, &[0.0; 7])]])));
    assert!(!curve_readable(&[8]));
}

/// The effect names what its systems did not carry once, in the order met,
/// and nothing when every system carried all it had.
#[test]
fn the_effect_names_what_its_systems_lost_once() {
    assert_eq!(losses_of(&[vec![], vec![]]), None);
    let a = vec![PALETTE_LOSS.to_owned(), "the swarm movement".to_owned()];
    let b = vec!["the swarm movement".to_owned(), "the wind movement".to_owned()];
    let l = losses_of(&[a, b]).unwrap();
    assert_eq!(l.matches("the swarm movement").count(), 1, "{l}");
    assert_eq!(l, format!("particle systems: {PALETTE_LOSS}, the swarm movement, the wind movement not carried"));
}

/// Halo 3's input variables map onto Halo 2's particle inputs where Halo 2
/// has one (the age 0, the system age 4, the phase 11); the rest have none.
#[test]
fn halo_3_inputs_map_onto_halo_2_s() {
    assert_eq!(h2_input(0), Some(0));
    assert_eq!(h2_input(1), Some(4));
    assert_eq!(h2_input(15), Some(11));
    assert_eq!(h2_input(3), None, "the system random");
    assert_eq!(h2_input(17), None, "the distance from the emitter");
}

/// The size scale curves multiply when they read one feed; two feeds keep
/// the first and say so; a curve and a flat function is the curve.
#[test]
fn two_size_curves_multiply_on_one_feed_and_mix_on_two() {
    let age = Feed::default();
    let phase = Feed { input: 11, modifier: None };
    let a = Curved::Carried([1.0, 0.5, 0.5, 0.0], age);
    let b = Curved::Carried([0.5, 0.5, 1.0, 1.0], age);
    assert_eq!(size_curve(a, b), (Some(([0.5, 0.25, 0.5, 0.0], age)), false));
    let c = Curved::Carried([0.5, 0.5, 1.0, 1.0], phase);
    assert_eq!(size_curve(a, c), (Some(([1.0, 0.5, 0.5, 0.0], age)), true));
    assert_eq!(size_curve(Curved::Flat, c), (Some(([0.5, 0.5, 1.0, 1.0], phase)), false));
    assert_eq!(size_curve(Curved::Flat, Curved::Piece), (None, false));
}

/// A gradient's four stops are its colour at 0, 1/3, 2/3 and 1 of its long
/// axis; a black one has none.
#[test]
fn a_gradient_has_four_stops_along_its_long_axis() {
    // 8 by 1: black, then red, green, blue in pairs.
    let mut px = Vec::new();
    for c in [[0, 0, 0], [0, 0, 0], [255, 0, 0], [255, 0, 0], [0, 255, 0], [0, 255, 0], [0, 0, 255], [0, 0, 255]] {
        px.extend([c[0], c[1], c[2], 255]);
    }
    let s = gradient_stops(8, 1, &px).unwrap();
    assert_eq!(s[0], 0xff00_0000, "{s:x?}");
    assert_eq!(s[3], 0xff00_00ff, "{s:x?}");
    // A column reads down its height.
    assert_eq!(gradient_stops(1, 8, &px).unwrap(), s);
    assert_eq!(gradient_stops(4, 1, &[0; 16]), None);
    assert_eq!(gradient_stops(0, 0, &[]), None);
}

/// The colour function blends its stops over its input: Halo 2's own
/// evaluator (`Function::output_colour`) gives each stop at its place.
#[test]
fn the_colour_function_hits_each_stop() {
    let stops = [0xffff_0000, 0xff00_ff00, 0xff00_00ff, 0xffff_ffff];
    let f = Function::parse(&colour_function(stops)).unwrap();
    for (i, want) in stops.iter().enumerate() {
        assert_eq!(f.output_colour(i as f32 / 3.0), *want, "stop {i}");
    }
    let mid = f.output_colour(1.0 / 6.0);
    assert_eq!(mid >> 24, 0xff);
    assert!(((mid >> 16) & 255) > 100 && ((mid >> 8) & 255) > 100, "{mid:x}");
}

/// The colour lands on the `prt3`'s colour property over the age.
#[test]
fn the_palette_is_the_prt3_s_colour_over_the_age() {
    let d = Defs::builtin().group(FourCC(*b"prt3")).unwrap();
    let root = defs::to_built(d, &defs::default_record(d), &mut |_| None).unwrap();
    let stops = [0xffff_ff00, 0xffff_8000, 0xffff_0000, 0xff00_0000];
    let made = with_colour(&root, stops).unwrap();
    let r = defs::from_built(d, &made).unwrap();
    assert_eq!(r.at("color.input"), Some(&Val::Int(0)));
    let Some(Val::Data(bytes)) = r.at("color.function") else { panic!("colour function") };
    assert_eq!(Function::parse(bytes).unwrap().output_colour(0.0), stops[0]);
    assert_eq!(Function::parse(bytes).unwrap().output_colour(1.0), stops[3]);
}

#[test]
fn rotating_particle_variants_keep_the_stems_inputs_and_request_spin() {
    let d = Defs::builtin().group(FourCC(*b"prt3")).unwrap();
    for stem in [1, 5] {
        let mut record = defs::default_record(d);
        record.set("input_mask", Val::Int(stem)).unwrap();
        let root = defs::to_built(d, &record, &mut |_| None).unwrap();
        // Sierra's rotating insect uses the default alpha feed and the phase.
        let mut look = Look { alpha: Some(([0., 1., 1., 0.], Feed::default())), rotates: true, ..Look::default() };
        let mask = |look: &Look| {
            let variant = with_look(&root, look).unwrap();
            defs::from_built(d, &variant).unwrap().at("input_mask").cloned()
        };
        assert_eq!(mask(&look), Some(Val::Int(stem | (1 << 11))));
        look.rotates = false;
        assert_eq!(mask(&look), Some(Val::Int(stem)));
        look.size = Some(([1., 1., 0., 0.], Feed { input: 14, modifier: Some((2, 15)) }));
        assert_eq!(mask(&look), Some(Val::Int(stem | (1 << 14) | (1 << 15))));
        look.size = Some(([1.; CURVE_KEYS], Feed { input: -1, modifier: None }));
        assert!(with_look(&root, &look).is_err());
    }
}

/// A curve of another input keeps its feed on the property, and a rotation is
/// the particle's phase; each variant has its own key.
#[test]
fn a_feed_and_a_rotation_land_on_the_prt3() {
    let d = Defs::builtin().group(FourCC(*b"prt3")).unwrap();
    let root = defs::to_built(d, &defs::default_record(d), &mut |_| None).unwrap();
    let feed = Feed { input: 4, modifier: Some((2, 9)) };
    let look = Look { size: None, alpha: Some(([1.0, 1.0, 0.5, 0.0], feed)), rotates: true };
    let r = defs::from_built(d, &with_look(&root, &look).unwrap()).unwrap();
    assert_eq!(r.at("alpha.input"), Some(&Val::Int(4)));
    assert_eq!(r.at("alpha.output_modifier"), Some(&Val::Int(2)));
    assert_eq!(r.at("alpha.modifier_input"), Some(&Val::Int(9)));
    assert_eq!(r.at("rotation.input"), Some(&Val::Int(11)));
    assert_eq!(r.at("input_mask"), Some(&Val::Int((1 << 4) | (1 << 9) | (1 << 11))));
    let base = TagKey::new(FourCC(*b"prt3"), "halo3\\fx\\smoke");
    let plain = Look { alpha: look.alpha.map(|(s, _)| (s, Feed::default())), ..look };
    assert_ne!(look_key(&base, &look), look_key(&base, &plain));
    assert_ne!(look_key(&base, &plain), curve_key(&base, None, Some([1.0, 1.0, 0.5, 0.0])), "a rotation has its own key");
    assert!(Look::default().is_plain() && !look.is_plain());
}

/// The shape, its radius and the spin land on the emitter's properties.
#[test]
fn the_shape_the_radius_and_the_spin_land_on_the_emitter() {
    let key = TagKey::new(FourCC(*b"prt3"), "p");
    let mut e = flash();
    e.shape = 4;
    e.radius = 0.05;
    e.spin = 90.0;
    let s = spec(&e, &key, 0, 1.0, 0).unwrap();
    let r = system_record(&s, map::TagId(0x1234_0000), None, 1.0).unwrap();
    assert_eq!(r.at("emitters[0].emission_shape"), Some(&Val::Int(4)));
    let Some(Val::Data(radius)) = r.at("emitters[0].shape_input.function") else { panic!("radius") };
    assert_eq!(radius[4..8], 0.05f32.to_le_bytes());
    let Some(Val::Data(spin)) = r.at("emitters[0].spin_rate.function") else { panic!("spin") };
    assert_eq!(spin[4..8], 90.0f32.to_le_bytes());
    // The sprayer without spin or radius writes shape 0 and leaves the rest.
    let s = spec(&flash(), &key, 0, 1.0, 0).unwrap();
    let r = system_record(&s, map::TagId(0x1234_0000), None, 1.0).unwrap();
    assert_eq!(r.at("emitters[0].emission_shape"), Some(&Val::Int(0)));
}

/// A collider, a swarm and a wind stage are `pmov` stages of their kinds with
/// their flags and words; the physics alone keeps its own name.
#[test]
fn movement_stages_are_pmov_stages_of_the_same_kinds() {
    let mut m = Movement::physics([1.0, 2.0, 0.0]);
    assert_eq!(movement_tag_of("halo3\\", &m).unwrap().0, movement_tag("halo3\\", [1.0, 2.0, 0.0]).unwrap().0);
    let mut collider = [None; STAGE_IDS];
    collider[0] = Some(0.5);
    collider[1] = Some(0.25);
    m.stages[1] = Some(collider);
    m.stages[3] = Some([Some(0.1), None, None, None, None, None, None, None, None]);
    m.flags |= 0x02 | 0x80;
    let (key, root) = movement_tag_of("halo3\\", &m).unwrap();
    assert!(key.path.starts_with("halo3\\particle_movement\\f83_k0_"), "{}", key.path);
    let d = Defs::builtin().group(FourCC(*b"pmov")).unwrap();
    let r = defs::from_built(d, &root).unwrap();
    assert_eq!(r.at("flags"), Some(&Val::Flags(0x83)));
    assert_eq!(r.at("movements[0].kind"), Some(&Val::Int(0)));
    assert_eq!(r.at("movements[1].kind"), Some(&Val::Int(1)));
    assert_eq!(r.at("movements[2].kind"), Some(&Val::Int(3)));
    let Some(Val::Block(ps)) = r.at("movements[1].parameters") else { panic!("collider parameters") };
    assert_eq!(ps.len(), 2, "kind 1 has ids 0 and 1");
    assert_eq!(ps[1].at("id"), Some(&Val::Int(1)));
    assert_eq!(stage_ids(1), 2);
    assert_eq!(stage_ids(2), 9);
}

/// The differences by design are their own line, which says so; the real
/// losses stay in theirs.
#[test]
fn by_design_losses_are_their_own_line() {
    let design = format!("{BY_DESIGN}the particle's starting angle (Halo 2 starts every particle at a random phase of its spin)");
    let design_2 = format!("{BY_DESIGN}the breakable_surface emission shape (Halo 2's shapes end at the line)");
    let real = "a size or alpha curve with a piece beyond lines and cubics".to_owned();
    let lost = [vec![design.clone(), real.clone()], vec![design.clone(), design_2]];
    let l = losses_of(&lost).unwrap();
    assert_eq!(l, format!("particle systems: {real} not carried"));
    let d = design_losses_of(&lost).unwrap();
    assert!(d.starts_with("particle systems (by design: the particle's starting angle") && d.contains("; the breakable_surface"), "{d}");
    assert_eq!(d.matches("starting angle").count(), 1, "{d}");
    assert!(d.ends_with(") not carried"), "{d}");
    assert_eq!(design_losses_of(&[vec![real]]), None);
    assert_eq!(losses_of(&[vec![design]]), None);
}
