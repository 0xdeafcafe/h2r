//! The GP DSP effects Halo 2's sound tags choose, run natively.
//!
//! On an Xbox these were programs in the title's DSP image (`DSPImage`
//! section, effect indices 0..15); a sound's tag names one through its
//! effect template (`<fx>`), and the game writes its parameters into the
//! effect's state with `XAudioSetEffectData` or `SetEffectData`
//! (docs/platform/audio/dsp-effects.md). The campaign uses one:
//! `sfx_mono_distortion` (DSP effect 1, input mix bin 13), the radio.
//!
//! Where retail's data ends: the parameters come from the tags, and the
//! words the DSP reads are computed exactly as `XAudioSetEffectData` type 4
//! computes them (`0x37bbea`: the level through `0x379fc4`, two peaking
//! sections through `0x37a032`). The DSP program that reads those words is
//! encrypted in the image and not reproduced: the section order (pre
//! section, clip, post section) and the symmetric clip at the level are
//! this module's reading of the parameter layout, not retail code.

/// The rate the DSP ran at, and the rate its coefficients are built for.
pub const DSP_RATE: f64 = 48_000.0;

/// `0x379fc4(double) -> u32`: a fraction as a 24-bit two's-complement DSP
/// word. 1.0 and above give `0x7fffff`, -1.0 and below `0x800000`; a
/// non-negative value truncates `v * 2^23`, a negative one is
/// `0xffffff - trunc(v * -2^23)`.
pub fn dsp_word(v: f64) -> u32 {
    if v >= 1.0 {
        return 0x7f_ffff;
    }
    if v <= -1.0 {
        return 0x80_0000;
    }
    if v >= 0.0 {
        ((v * 8_388_608.0) as i64 as u32) & 0xff_ffff
    } else {
        0xff_ffff - ((v * -8_388_608.0) as i64 as u32)
    }
}

/// A 24-bit DSP word as a fraction in `-1..1`.
pub fn word_value(w: u32) -> f64 {
    let w = w & 0xff_ffff;
    let signed = if w & 0x80_0000 != 0 {
        w as i64 - 0x100_0000
    } else {
        w as i64
    };
    signed as f64 / 8_388_608.0
}

/// `0x37a032(freq, gain_db, q)`: one peaking section as the DSP's five words,
/// `b0/2, b1/2, b2/2, -a1/2, -a2/2` normalised by `a0`, with
/// `A = 10^(gain/40)`, `w0 = 2 pi f / 48000` and
/// `alpha = sin(w0) * sinh(1 / (2 q))`.
pub fn peaking_words(freq: f32, gain_db: f32, q: f32, rate: f64) -> [u32; 5] {
    let a = 10f64.powf(f64::from(gain_db) * 0.025);
    let w0 = f64::from(freq) * (1.0 / rate) * std::f64::consts::TAU;
    let alpha = (1.0 / (f64::from(q) + f64::from(q))).sinh() * w0.sin();
    let cos = w0.cos() * -2.0;
    let alpha_over_a = alpha / a;
    let k = 0.5 / (alpha_over_a + 1.0);
    let alpha_a = alpha * a;
    let b1 = k * cos;
    [
        dsp_word((alpha_a + 1.0) * k),
        dsp_word(b1),
        dsp_word((1.0 - alpha_a) * k),
        dsp_word(-b1),
        dsp_word(-((1.0 - alpha_over_a) * k)),
    ]
}

/// `XAudioSetEffectData` type 4's eleven words (`0x37bbea`): the level, then
/// the pre and post sections. `params` is the template's seven parameters in
/// order: level, pre frequency, pre gain dB, pre Q, post frequency, post gain
/// dB, post Q (`sound\dsp_effects\sound_effect_templates\mono_distortion`).
pub fn distortion_words(params: [f32; 7], rate: f64) -> [u32; 11] {
    let mut w = [0u32; 11];
    w[0] = dsp_word(f64::from(params[0]));
    w[1..6].copy_from_slice(&peaking_words(params[1], params[2], params[3], rate));
    w[6..11].copy_from_slice(&peaking_words(params[4], params[5], params[6], rate));
    w
}

/// A DSP effect a voice or a mix-in runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DspEffect {
    /// `sfx_mono_distortion`, from its seven template parameters.
    MonoDistortion { params: [f32; 7] },
}

/// One section's state: two inputs and two outputs back.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Section {
    x: [f64; 2],
    y: [f64; 2],
}

impl Section {
    /// The DSP's direct form I over halved words: the sum is doubled.
    fn tick(&mut self, w: &[u32], x: f64) -> f64 {
        let [b0, b1, b2, na1, na2] = [0, 1, 2, 3, 4].map(|i| word_value(w[i]));
        let y =
            2.0 * (b0 * x + b1 * self.x[0] + b2 * self.x[1] + na1 * self.y[0] + na2 * self.y[1]);
        let y = if y.abs() < 1e-30 { 0.0 } else { y };
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// A running DSP effect: the words for the host rate and each channel's
/// sections.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DspState {
    built: Option<(DspEffect, u32)>,
    words: [u32; 11],
    pre: [Section; 2],
    post: [Section; 2],
}

impl DspState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Runs `effect` over interleaved stereo `buf`, each channel on its own.
    pub fn process(&mut self, effect: &DspEffect, buf: &mut [f32], rate: u32) {
        if self.built != Some((*effect, rate)) {
            let DspEffect::MonoDistortion { params } = *effect;
            self.words = distortion_words(params, f64::from(rate));
            self.built = Some((*effect, rate));
        }
        let level = word_value(self.words[0]);
        for frame in buf.as_chunks_mut::<2>().0 {
            for (ch, s) in frame.iter_mut().enumerate() {
                let x = self.pre[ch].tick(&self.words[1..6], f64::from(*s));
                let x = x.clamp(-level, level);
                *s = self.post[ch].tick(&self.words[6..11], x) as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dsp_words_saturate_and_truncate_like_0x379fc4() {
        assert_eq!(dsp_word(1.0), 0x7f_ffff);
        assert_eq!(dsp_word(2.0), 0x7f_ffff);
        assert_eq!(dsp_word(-1.0), 0x80_0000);
        assert_eq!(dsp_word(-3.0), 0x80_0000);
        assert_eq!(dsp_word(0.0), 0);
        assert_eq!(dsp_word(0.25), 0x20_0000);
        assert_eq!(dsp_word(-0.25), 0xff_ffff - 0x20_0000);
        assert!((word_value(dsp_word(0.358)) - 0.358).abs() < 1e-6);
        assert!((word_value(dsp_word(-0.5)) + 0.5).abs() < 1e-6);
    }

    /// The magnitude of a section's response at `f`.
    fn response(w: &[u32], f: f64) -> f64 {
        let [b0, b1, b2, na1, na2] = [0, 1, 2, 3, 4].map(|i| 2.0 * word_value(w[i]));
        let z = |k: f64| {
            let t = -std::f64::consts::TAU * f * k / DSP_RATE;
            (t.cos(), t.sin())
        };
        let (c1, s1) = z(1.0);
        let (c2, s2) = z(2.0);
        let num = (b0 + b1 * c1 + b2 * c2, b1 * s1 + b2 * s2);
        let den = (1.0 - na1 * c1 - na2 * c2, -na1 * s1 - na2 * s2);
        ((num.0 * num.0 + num.1 * num.1) / (den.0 * den.0 + den.1 * den.1)).sqrt()
    }

    #[test]
    fn a_peaking_section_has_its_gain_at_its_frequency_and_unity_far_away() {
        for (f, g) in [(4500.0, 6.0), (1000.0, -12.0), (120.0, -30.0)] {
            let w = peaking_words(f, g, 1.0, DSP_RATE);
            let at = 20.0 * response(&w, f64::from(f)).log10();
            assert!((at - f64::from(g)).abs() < 0.3, "{f} Hz {g} dB: {at}");
            let far = 20.0 * response(&w, if f > 2000.0 { 50.0 } else { 15_000.0 }).log10();
            assert!(far.abs() < 1.5, "{f} Hz far away: {far}");
        }
        // 0 dB is a wire.
        let flat = peaking_words(4500.0, 0.0, 1.0, DSP_RATE);
        assert_eq!(flat[0], 0x40_0000, "b0 / 2 = 0.5");
        assert!(
            (word_value(flat[2]) + word_value(flat[4])).abs() < 1e-6,
            "b2 = a2 at unity gain"
        );
    }

    #[test]
    fn the_radio_cuts_the_lows_before_and_after_the_clip() {
        // radio_default's constants (sound\global_fx, effect 0): level 0.25,
        // pre 120 Hz -30 dB Q 0.5, post 80 Hz -30 dB Q 0.5.
        let params = [0.25, 120.0, -30.0, 0.5, 80.0, -30.0, 0.5];
        let w = distortion_words(params, DSP_RATE);
        assert_eq!(w[0], 0x20_0000);
        let low = 20.0 * response(&w[1..6], 100.0).log10();
        let voice = 20.0 * response(&w[1..6], 2000.0).log10();
        assert!(low < -20.0 && voice > -3.0, "low {low} voice {voice}");
    }

    #[test]
    fn the_clip_holds_a_loud_tone_at_the_level() {
        let effect = DspEffect::MonoDistortion {
            params: [0.25, 4500.0, 0.0, 1.0, 4500.0, 0.0, 1.0],
        };
        let mut s = DspState::default();
        let mut buf: Vec<f32> = (0..9600)
            .flat_map(|i| {
                let v = (std::f64::consts::TAU * 1000.0 * i as f64 / DSP_RATE).sin() as f32 * 0.9;
                [v, v]
            })
            .collect();
        s.process(&effect, &mut buf, 48_000);
        let peak = buf[4800..].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.25).abs() < 0.03, "{peak}");
        // A quiet tone passes untouched by the clip.
        let mut quiet: Vec<f32> = (0..9600)
            .flat_map(|i| {
                let v = (std::f64::consts::TAU * 1000.0 * i as f64 / DSP_RATE).sin() as f32 * 0.1;
                [v, v]
            })
            .collect();
        let before = quiet.clone();
        DspState::default().process(&effect, &mut quiet, 48_000);
        let err = quiet[4800..]
            .iter()
            .zip(&before[4800..])
            .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(err < 1e-3, "{err}");
    }
}
