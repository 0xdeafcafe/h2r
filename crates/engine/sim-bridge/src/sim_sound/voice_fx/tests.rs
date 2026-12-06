use super::*;
use guest_layout::points::TAG_ENTRIES;
use guest_layout::testing::FakeGuest;
use sim_sound::feed::PlaybackParam;

use crate::sim_sound::playback::{GESTALT, SOUND_GROUP};

const ENTRIES: u32 = 0x0060_0000;
const DEF: u32 = 0x0060_1000;
const GESTALT_AT: u32 = 0x0060_2000;
const BANKS: u32 = 0x0060_3000;
const FILTER: u32 = 0x0060_4000;
const EFFECT: u32 = 0x0060_5000;
const COLL: u32 = 0x0060_5100;
const OWN: u32 = 0x0060_5200;
const CONSTS: u32 = 0x0060_5300;
const DESC: u32 = 0x0060_5400;
const TPL_DEF: u32 = 0x0060_6000;
const PLATFORM: u32 = 0x0060_6100;
const TEMPLATES: u32 = 0x0060_6200;
const COMPONENTS: u32 = 0x0060_6300;
const TAG: u32 = 0xe100_0001;
const TEMPLATE: u32 = 0xe200_0002;

fn put_param(g: &mut FakeGuest, at: u32, p: [f32; 4]) {
    for (i, v) in p.into_iter().enumerate() {
        g.put_f32(at + 4 * i as u32, v);
    }
}

/// `sound\global_fx`'s `radio_default` as the sound's own bank row: filter
/// type "both" (1200 Hz +3 dB, 150 Hz -64 dB, width 1) and the
/// `mono_distortion` template with all seven parameters overridden by
/// constants.
fn radio() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.put_u32(TAG_ENTRIES.base, ENTRIES)
        .put_u32(ENTRIES + 16, SOUND_GROUP)
        .put_u32(ENTRIES + 16 + 8, DEF);
    g.put_u32(ENTRIES + 32, 0x3c66_783e)
        .put_u32(ENTRIES + 32 + 8, TPL_DEF);
    g.put_u8(DEF + 0xd, 0)
        .put_u32(GESTALT, GESTALT_AT)
        .put_u32(GESTALT_AT + 0x34, BANKS);
    g.map(BANKS, 0x34)
        .put_u32(BANKS + 0x14, 1)
        .put_u32(BANKS + 0x18, FILTER);
    g.put_u32(BANKS + 0x2c, 1).put_u32(BANKS + 0x30, EFFECT);
    g.put_u32(FILTER, 2).put_u32(FILTER + 4, 1);
    put_param(&mut g, FILTER + 8, [1200.0, 1200.0, 0.0, 0.0]);
    put_param(&mut g, FILTER + 0x18, [3.0, 3.0, 0.0, 0.0]);
    put_param(&mut g, FILTER + 0x28, [150.0, 150.0, 0.0, 0.0]);
    put_param(&mut g, FILTER + 0x38, [-64.0, -64.0, 0.0, 0.0]);
    g.map(EFFECT, 0x28)
        .put_u32(EFFECT, 0x3c66_783e)
        .put_u32(EFFECT + 4, TEMPLATE);
    g.put_u32(EFFECT + 0x20, 1).put_u32(EFFECT + 0x24, COLL);
    g.put_u32(COLL, 1)
        .put_u32(COLL + 4, OWN)
        .put_u32(COLL + 0x10, 1);
    g.put_u32(OWN + 8, 7)
        .put_u32(OWN + 0xc, CONSTS)
        .put_u32(OWN + 0x10, 7)
        .put_u32(OWN + 0x14, DESC)
        .put_u32(OWN + 0x18, 0x7f);
    for (i, v) in [0.25f32, 120.0, -30.0, 0.5, 80.0, -30.0, 0.5]
        .into_iter()
        .enumerate()
    {
        g.put_f32(CONSTS + 4 * i as u32, v);
        g.put_u8(DESC + i as u32, 2 * i as u8);
    }
    g.map(TPL_DEF, 0x1c)
        .put_u32(TPL_DEF + 0x14, 1)
        .put_u32(TPL_DEF + 0x18, PLATFORM);
    g.put_u32(PLATFORM, 1)
        .put_u32(PLATFORM + 4, TEMPLATES)
        .put_u32(PLATFORM + 8, MONO_DISTORTION);
    g.put_u32(TEMPLATES, MONO_DISTORTION)
        .put_u32(TEMPLATES + 0x10, 7)
        .put_u32(TEMPLATES + 0x14, COMPONENTS);
    // The template's components: type, default, minimum, maximum.
    let defaults = [
        [0.358, 0.0, 1.0],
        [4500.0, 0.0, 20000.0],
        [0.0, -30.0, 30.0],
        [1.0, 0.001, 30.0],
        [4500.0, 0.0, 20000.0],
        [0.0, -30.0, 30.0],
        [1.0, 0.001, 30.0],
    ];
    for (j, [d, lo, hi]) in defaults.into_iter().enumerate() {
        let c = COMPONENTS + 0x10 * j as u32;
        g.put_u32(c, 1)
            .put_f32(c + 4, d)
            .put_f32(c + 8, lo)
            .put_f32(c + 0xc, hi);
    }
    g
}

#[test]
fn the_radio_reads_its_filter_and_its_distortion() {
    let g = radio();
    let fx = playback_fx(&g, TAG, u32::MAX, 7)
        .unwrap()
        .expect("a playback");
    assert_eq!(fx.seed, 7);
    let row = fx.filter.expect("a filter");
    assert_eq!((row.kind, row.width), (2, 1));
    assert_eq!(fx.pitch_lfo, None);
    let send = fx.effect.expect("an effect");
    assert_eq!(send.bin, 0xd, "sfx_mono_distortion's input bin (0x1914f0)");
    assert!(!send.radio_3d);
    assert_eq!(
        send.effect,
        DspEffectParams::MonoDistortion([0.25, 120.0, -30.0, 0.5, 80.0, -30.0, 0.5])
    );
}

#[test]
fn positioned_radio_keeps_distortion_with_a_rolloff_curve() {
    use tags::effects::function::FunctionType;

    const CURVE: u32 = 0x0060_5500;
    const DATA: u32 = 0x0060_5600;
    let mut g = radio();
    let size = FunctionType::Spline.blob_len().unwrap() as u32;
    g.put_u32(BANKS + 8, 1)
        .put_u32(OWN, 1)
        .put_u32(OWN + 4, CURVE)
        .put_u8(DESC, 1)
        .put_u16(CURVE, 3)
        .put_u32(CURVE + 4, size)
        .put_u32(CURVE + 8, DATA);
    g.map(DATA, size)
        .put_u8(DATA, FunctionType::Spline.to_byte())
        .put_f32(DATA + 8, 0.25)
        .put_f32(DATA + 0x14 + 4 * 11, 0.8);

    let fx = playback_fx(&g, TAG, u32::MAX, 7).unwrap().unwrap();
    let effect = fx.effect.unwrap();
    assert!(effect.radio_3d);
    let DspEffectParams::MonoDistortion(params) = effect.effect;
    assert_eq!(params, [0.2, 120.0, -30.0, 0.5, 80.0, -30.0, 0.5]);
    // The effect needs both the radio flag and the expected input.
    g.put_u32(BANKS + 8, 0);
    assert!(playback_fx(&g, TAG, u32::MAX, 7).unwrap().unwrap().effect.is_none());
    g.put_u32(BANKS + 8, 1).put_u16(CURVE, 2);
    assert!(playback_fx(&g, TAG, u32::MAX, 7).unwrap().unwrap().effect.is_none());
}

#[test]
fn the_template_defaults_stand_where_nothing_overrides_and_values_are_limited() {
    let mut g = radio();
    // Override only the level and the post Q, the Q past its maximum.
    g.put_u32(OWN + 0x18, 0b100_0001)
        .put_u8(DESC, 0)
        .put_u8(DESC + 1, 2);
    g.put_f32(CONSTS, 0.9).put_f32(CONSTS + 4, 99.0);
    let fx = playback_fx(&g, TAG, u32::MAX, 0).unwrap().unwrap();
    assert_eq!(
        fx.effect.unwrap().effect,
        DspEffectParams::MonoDistortion([0.9, 4500.0, 0.0, 1.0, 4500.0, 0.0, 30.0])
    );
    // A function override is not read: no effect, the filter stays.
    g.put_u8(DESC, 1);
    let fx = playback_fx(&g, TAG, u32::MAX, 0).unwrap().unwrap();
    assert_eq!(fx.effect, None);
    assert!(fx.filter.is_some());
}

#[test]
fn a_sound_with_no_rows_has_no_playback() {
    let mut g = radio();
    g.put_u32(BANKS + 0x14, 0).put_u32(BANKS + 0x2c, 0);
    assert_eq!(playback_fx(&g, TAG, u32::MAX, 0), Ok(None));
    g.put_u8(DEF + 0xd, 0xff);
    assert_eq!(playback_fx(&g, TAG, u32::MAX, 0), Ok(None));
}

#[test]
fn the_both_filter_is_the_low_pass_then_the_band_and_mono_only() {
    let g = radio();
    let fx = playback_fx(&g, TAG, u32::MAX, 0).unwrap().unwrap();
    let mut seed = 0;
    let d = filter_desc(&fx.filter.unwrap(), 0.0, &mut seed, true).unwrap();
    use audio::fx::{db_to_damping_word, db_to_gain_word, hz_to_coeff};
    assert_eq!(
        d,
        FilterDesc {
            mode: 3,
            q: 1,
            c: [
                hz_to_coeff(1200.0),
                db_to_damping_word(3.0),
                hz_to_coeff(150.0),
                db_to_gain_word(-64.0)
            ],
        }
    );
    let four = (0..4).fold(0u32, |s, _| {
        s.wrapping_mul(0x19660d).wrapping_add(0x3c6ef35f)
    });
    assert_eq!(seed, four, "four draws, whatever the type");
    let mut seed = 0;
    assert_eq!(
        filter_desc(&fx.filter.unwrap(), 0.0, &mut seed, false),
        None,
        "type 2 is for mono voices"
    );
    let spec = filter_at(&fx, 0.0, 1);
    assert_eq!(spec, voice_fx(&fx, 0.0, 1).filter);
    assert!(filter_at(&fx, 0.0, 2).is_bypass());
}

#[test]
fn the_filter_types_choose_the_mode_and_the_converters() {
    use audio::fx::{db_to_damping_word, db_to_gain_word, hz_to_coeff};
    let p = |v: f32| PlaybackParam {
        scale: [v, v],
        random: [0.0, 0.0],
    };
    let row = |kind, width| FilterRow {
        kind,
        width,
        params: [p(800.0), p(-12.0), p(8000.0), p(0.0)],
    };
    let at = |r: &FilterRow| filter_desc(r, 0.5, &mut 0, false);
    assert_eq!(
        at(&row(0, 9)),
        Some(FilterDesc {
            mode: 2,
            q: 7,
            c: [
                hz_to_coeff(800.0),
                db_to_gain_word(-12.0),
                hz_to_coeff(8000.0),
                db_to_gain_word(0.0)
            ]
        })
    );
    assert_eq!(at(&row(0, -1)).unwrap().q, 0);
    assert_eq!(
        at(&row(1, 5)),
        Some(FilterDesc {
            mode: 1,
            q: 0,
            c: [
                hz_to_coeff(800.0),
                db_to_damping_word(-12.0),
                hz_to_coeff(8000.0),
                db_to_damping_word(0.0)
            ]
        })
    );
    assert_eq!(at(&row(3, 0)), None);
}

#[test]
fn a_parameter_follows_the_scale_and_draws_its_variance_from_the_seed() {
    let p = PlaybackParam {
        scale: [800.0, 8000.0],
        random: [0.0, 0.0],
    };
    assert_eq!(draw(&p, 0.0, &mut 1), 800.0);
    assert_eq!(draw(&p, 1.0, &mut 1), 8000.0);
    assert_eq!(draw(&p, 0.5, &mut 1), 4400.0);
    let p = PlaybackParam {
        scale: [0.0, 10.0],
        random: [1.0, 2.0],
    };
    let mut seed = 12345u32;
    let next = 12345u32.wrapping_mul(0x19660d).wrapping_add(0x3c6ef35f);
    let r = f64::from(next >> 16) * f64::from(f32::from_bits(0x3780_0080));
    let want = (5.0 + 1.0 + 2.0 * (2.0 * r - 1.0)) as f32;
    assert!((draw(&p, 0.5, &mut seed) - want).abs() < 1e-5);
    assert_eq!(seed, next);
}

#[test]
fn the_lfos_take_retail_scales_and_limits() {
    let p = |v: f32| PlaybackParam {
        scale: [v, v],
        random: [0.0, 0.0],
    };
    let fx = PlaybackFx {
        pitch_lfo: Some([p(0.1), p(5.0), p(0.03)]),
        filter_lfo: Some([p(0.0), p(2.0), p(20.0), p(-3.0)]),
        ..PlaybackFx::default()
    };
    let [filter, pitch] = lfo_descs(&fx, 0.0, &mut 0);
    assert_eq!(pitch, Some((150, 218, 3, 0, 0)));
    assert_eq!(filter, Some((0, 87, 0, 127, -48)), "cutoff limited to 127");
    let v = voice_fx(&fx, 0.0, 2);
    assert!(v.filter.is_bypass());
    let pitch = v.lfo[1].unwrap();
    assert!((pitch.rate_hz - 218.0 * 1500.0 / 65536.0).abs() < 1e-4);
    assert!((pitch.pitch_oct - 3.0 / 128.0).abs() < 1e-6);
    assert!((v.lfo[0].unwrap().amp_db + 3.0).abs() < 1e-6);
}

#[test]
fn the_input_effect_names_give_their_bins() {
    assert_eq!(effect_bin(MONO_DISTORTION), Some(0xd));
    assert_eq!(effect_bin(0x1400_0135), Some(0xe));
    assert_eq!(
        (0x1600_013c..=0x1600_013f)
            .map(effect_bin)
            .collect::<Vec<_>>(),
        [Some(0x1b), Some(0x1c), Some(0x1d), Some(0x1e)]
    );
    assert_eq!(effect_bin(0x1100_0138), None);
}
