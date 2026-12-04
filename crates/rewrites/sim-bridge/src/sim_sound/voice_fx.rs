//! A started sound's custom playback, read from tag data and turned into
//! its voice's effects (docs/platform/audio/dsp-effects.md).
//!
//! | Retail | Here |
//! |---|---|
//! | `0x222770` (rows), `0x2226b0` (the effect's mix bin) | [`playback_fx`] |
//! | `0x2225a0`, `0x2222c0` (the effect template's parameters) | [`effect_params`] |
//! | `0x1914f0` (an input effect's name to its mix bin) | [`effect_bin`] |
//! | `0x219880` (one parameter at the sound's scale) | [`draw`] |
//! | `0x2201f0` (`SetFilter`, `SetLFO`) | [`filter_desc`], [`lfo_descs`], [`voice_fx`] |
//!
//! The playback rows: filter `+0x14` (`0x48` bytes), pitch LFO `+0x1c`
//! (`0x30`), filter LFO `+0x24` (`0x40`), effect `+0x2c` (`0x28`). The tag's
//! own row gives each; the custom row replaces any it has.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_sound::feed::{DspEffectParams, EffectSend, FilterRow, PlaybackFx, PlaybackParam};

use super::playback::{default_row, definition, playback_row};

/// `sfx_mono_distortion`, the template's input DSP effect name.
pub const MONO_DISTORTION: u32 = 0x1300_012d;

/// `0x1914f0`: the mix bin an input DSP effect name reads, `None` for a
/// name with none.
pub fn effect_bin(name: u32) -> Option<u32> {
    match name {
        MONO_DISTORTION => Some(0xd),
        0x1400_0135 => Some(0xe),
        0x1600_013c => Some(0x1b),
        0x1600_013d => Some(0x1c),
        0x1600_013e => Some(0x1d),
        0x1600_013f => Some(0x1e),
        _ => None,
    }
}

/// A block's element: its pointer when its count is at least 1.
fn element(m: &dyn GuestMemory, block: u32) -> Result<Option<u32>, MemFault> {
    if (m.u32(block)? as i32) < 1 {
        return Ok(None);
    }
    Ok(Some(m.u32(block.wrapping_add(4))?).filter(|&p| p != 0))
}

fn param(m: &dyn GuestMemory, at: u32) -> Result<PlaybackParam, MemFault> {
    Ok(PlaybackParam {
        scale: [m.f32(at)?, m.f32(at.wrapping_add(4))?],
        random: [m.f32(at.wrapping_add(8))?, m.f32(at.wrapping_add(0xc))?],
    })
}

fn params<const N: usize>(m: &dyn GuestMemory, at: u32) -> Result<[PlaybackParam; N], MemFault> {
    let mut out = [PlaybackParam::default(); N];
    for (i, p) in out.iter_mut().enumerate() {
        *p = param(m, at.wrapping_add(0x10 * i as u32))?;
    }
    Ok(out)
}

/// The row's effect when it names a template and has a collection
/// (`0x222770`'s test: template `+4` not -1, collection count `+0x20` > 0).
fn row_effect(m: &dyn GuestMemory, row: u32) -> Result<Option<u32>, MemFault> {
    let Some(effect) = element(m, row.wrapping_add(0x2c))? else {
        return Ok(None);
    };
    if m.u32(effect.wrapping_add(4))? == u32::MAX || (m.u32(effect.wrapping_add(0x20))? as i32) <= 0
    {
        return Ok(None);
    }
    Ok(Some(effect))
}

/// `0x222770(tag, custom)` and `0x2226b0`: the rows of a sound's playback.
/// `None` when it has none of them.
pub fn playback_fx(
    m: &dyn GuestMemory,
    tag: u32,
    custom: u32,
    seed: u32,
) -> Result<Option<PlaybackFx>, MemFault> {
    let custom_row = playback_row(m, tag, custom)?;
    let default = default_row(m, tag)?;
    let mut fx = PlaybackFx {
        seed,
        ..PlaybackFx::default()
    };
    let mut has_effect = false;
    for row in [default, custom_row] {
        if row == 0 {
            continue;
        }
        if let Some(p) = element(m, row.wrapping_add(0x14))? {
            fx.filter = Some(FilterRow {
                kind: m.u32(p)?,
                width: m.i32(p.wrapping_add(4))?,
                params: params(m, p.wrapping_add(8))?,
            });
        }
        if let Some(p) = element(m, row.wrapping_add(0x1c))? {
            fx.pitch_lfo = Some(params(m, p)?);
        }
        if let Some(p) = element(m, row.wrapping_add(0x24))? {
            fx.filter_lfo = Some(params(m, p)?);
        }
        has_effect |= row_effect(m, row)?.is_some();
    }
    // 0x222880 takes the effect from the custom row once either row has one.
    if has_effect && custom_row != 0 {
        if let Some(effect) = element(m, custom_row.wrapping_add(0x2c))? {
            // `0x21d19c` reads bit 0 of the selected playback row's flags.
            let radio_3d = m.u32(custom_row.wrapping_add(8))? & 1 != 0;
            fx.effect = effect_send(m, effect, radio_3d)?;
        }
    }
    Ok((!fx.is_empty()).then_some(fx))
}

/// The DSP effect an effect (`0x28` bytes) names: its template's platform
/// collection (`<fx>` `+0x14`), whose input name gives the bin
/// (`0x2226b0`), and the parameters of the template the mixer runs.
fn effect_send(
    m: &dyn GuestMemory,
    effect: u32,
    radio_3d: bool,
) -> Result<Option<EffectSend>, MemFault> {
    let template = m.u32(effect.wrapping_add(4))?;
    if template == u32::MAX {
        return Ok(None);
    }
    let def = definition(m, template)?;
    let Some(platform) = element(m, def.wrapping_add(0x14))? else {
        return Ok(None);
    };
    let input_effect = m.u32(platform.wrapping_add(8))?;
    let Some(bin) = effect_bin(input_effect) else {
        return Ok(None);
    };
    let radio_3d = radio_3d && input_effect == MONO_DISTORTION;
    let collection = element(m, effect.wrapping_add(0x20))?;
    let count = m.u32(platform)? as i32;
    let templates = m.u32(platform.wrapping_add(4))?;
    let mask = match collection {
        Some(c) => m.u32(c.wrapping_add(0x10))?,
        None => 0,
    };
    let mut overridden = 0u32;
    for i in 0..count.max(0) as u32 {
        let t = templates.wrapping_add(0x18 * i);
        let own = if mask & (1 << (i & 31)) != 0 {
            let c = collection.expect("a mask needs the collection");
            let e = m.u32(c.wrapping_add(4))?.wrapping_add(0x1c * overridden);
            overridden += 1;
            Some(e)
        } else {
            None
        };
        if m.u32(t)? == MONO_DISTORTION {
            let Some(values) = effect_params(m, t, own, radio_3d)? else {
                return Ok(None);
            };
            let Ok(params) = <[f32; 7]>::try_from(values.as_slice()) else {
                return Ok(None);
            };
            return Ok(Some(EffectSend {
                bin,
                effect: DspEffectParams::MonoDistortion(params),
                radio_3d,
            }));
        }
    }
    Ok(None)
}

/// `0x2222c0`: a platform template's parameter values. Each is the
/// component's default (`+4`) unless the collection effect `own` overrides
/// it (`+0x18` mask, one descriptor byte each at `+0x14`): an even byte
/// names a constant (`+0xc`, index `byte >> 1`), an odd one a function.
/// Then limited to the component's minimum (`+8`) and maximum (`+0xc`).
///
/// The positioned radios use a rolloff curve for the distortion level.
/// Read its remote endpoint for the listener-relative radio send. Other
/// function-driven effects need a live input and are unsupported.
pub fn effect_params(
    m: &dyn GuestMemory,
    template: u32,
    own: Option<u32>,
    radio_3d: bool,
) -> Result<Option<Vec<f32>>, MemFault> {
    let count = m.u32(template.wrapping_add(0x10))? as i32;
    let components = m.u32(template.wrapping_add(0x14))?;
    let mut out = Vec::with_capacity(count.max(0) as usize);
    let mut n = 0u32;
    for j in 0..count.max(0) as u32 {
        let c = components.wrapping_add(0x10 * j);
        let mut v = m.f32(c.wrapping_add(4))?;
        if let Some(e) = own {
            if m.u32(e.wrapping_add(0x18))? & (1 << (j & 31)) != 0 {
                let byte = m.u8(m.u32(e.wrapping_add(0x14))?.wrapping_add(n))? as i8;
                n += 1;
                if byte & 1 != 0 {
                    if !radio_3d || j != 0 {
                        return Ok(None);
                    }
                    let Ok(index) = u32::try_from(byte >> 1) else {
                        return Ok(None);
                    };
                    let Some(level) = radio_level(m, e, index)? else {
                        return Ok(None);
                    };
                    v = level;
                } else {
                    let constants = m.u32(e.wrapping_add(0xc))?;
                    v = m.f32(constants.wrapping_add((i32::from(byte >> 1) * 4) as u32))?;
                }
            }
        }
        let (min, max) = (m.f32(c.wrapping_add(8))?, m.f32(c.wrapping_add(0xc))?);
        if min > v {
            v = min;
        } else if v > max {
            v = max;
        }
        out.push(v);
    }
    Ok(Some(out))
}

/// The remote end of the preset's rolloff curve supplies the radio level.
fn radio_level(m: &dyn GuestMemory, own: u32, index: u32) -> Result<Option<f32>, MemFault> {
    use tags::effects::function::{Function, FunctionType};

    if index >= m.u32(own)? {
        return Ok(None);
    }
    let row = m.u32(own.wrapping_add(4))?.wrapping_add(0x10 * index);
    let size = m.u32(row.wrapping_add(4))? as usize;
    if m.u16(row)? != 3 || Some(size) != FunctionType::Spline.blob_len() {
        return Ok(None);
    }
    let data = m.bytes(m.u32(row.wrapping_add(8))?, size)?;
    let Ok(curve) = Function::parse(&data) else {
        return Ok(None);
    };
    if curve.kind != FunctionType::Spline || curve.is_ranged() || curve.is_raw_output() {
        return Ok(None);
    }
    let [lo, hi] = curve.range;
    let level = lo + (hi - lo) * curve.evaluate(0.0, 0.0);
    Ok(level.is_finite().then_some(level))
}

/// `0x219880`: a parameter at `scale`, drawing its variance from `seed`
/// (`seed = seed * 0x19660d + 0x3c6ef35f`, the draw its top 16 bits).
pub fn draw(p: &PlaybackParam, scale: f32, seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    let r = f64::from(*seed >> 16) * f64::from(f32::from_bits(0x3780_0080));
    let at = (p.scale[1] - p.scale[0]) * scale + p.scale[0];
    let variance = f64::from(p.random[1]);
    (2.0 * variance * r - variance + f64::from(p.random[0]) + f64::from(at)) as f32
}

/// A `DSFILTERDESC`: mode, Q index, four coefficient words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterDesc {
    pub mode: u32,
    pub q: u32,
    pub c: [u32; 4],
}

/// `0x2201f0`'s filter: the row's four parameters drawn at `scale`, then
/// by its type: 0 parametric EQ (mode 2, Q the width), 1 DLS2 (mode 1),
/// 2 both (mode 3, Q the width, mono voices only). The draws are made
/// whatever the type.
pub fn filter_desc(row: &FilterRow, scale: f32, seed: &mut u32, mono: bool) -> Option<FilterDesc> {
    use audio::fx::{db_to_damping_word, db_to_gain_word, hz_to_coeff};
    let v = row.params.map(|p| draw(&p, scale, seed));
    let width = || row.width.clamp(0, 7) as u32;
    match row.kind {
        0 => Some(FilterDesc {
            mode: 2,
            q: width(),
            c: [
                hz_to_coeff(v[0]),
                db_to_gain_word(v[1]),
                hz_to_coeff(v[2]),
                db_to_gain_word(v[3]),
            ],
        }),
        1 => Some(FilterDesc {
            mode: 1,
            q: 0,
            c: [
                hz_to_coeff(v[0]),
                db_to_damping_word(v[1]),
                hz_to_coeff(v[2]),
                db_to_damping_word(v[3]),
            ],
        }),
        2 if mono => Some(FilterDesc {
            mode: 3,
            q: width(),
            c: [
                hz_to_coeff(v[0]),
                db_to_damping_word(v[1]),
                hz_to_coeff(v[2]),
                db_to_gain_word(v[3]),
            ],
        }),
        _ => None,
    }
}

/// A `DSLFODESC` after `dwLFO`: delay, delta, pitch, filter, amplitude.
pub type LfoDesc = (u32, u32, i32, i32, i32);

fn clamp_trunc(v: f32, lo: i32, hi: i32) -> i32 {
    (v as i32).clamp(lo, hi)
}

/// `0x2201f0`'s LFOs, drawn after the filter at a voice's start: index 1 the
/// pitch LFO (delay `* 1500`, frequency `* 43.69067`, pitch `* 128`), index
/// 0 the filter LFO (cutoff and gain `* 16`).
pub fn lfo_descs(fx: &PlaybackFx, scale: f32, seed: &mut u32) -> [Option<LfoDesc>; 2] {
    let timing = |delay: f32, freq: f32| {
        let delay = clamp_trunc((f64::from(delay) * 1500.0) as f32, 0, 0xffff) as u32;
        let delta = clamp_trunc(freq * f32::from_bits(0x422e_c33e), 0, 0x3ff) as u32;
        (delay, delta)
    };
    let pitch = fx.pitch_lfo.map(|p| {
        let v = p.map(|p| draw(&p, scale, seed));
        let (delay, delta) = timing(v[0], v[1]);
        (delay, delta, clamp_trunc(v[2] * 128.0, -128, 127), 0, 0)
    });
    let filter = fx.filter_lfo.map(|p| {
        let v = p.map(|p| draw(&p, scale, seed));
        let (delay, delta) = timing(v[0], v[1]);
        (
            delay,
            delta,
            0,
            clamp_trunc(v[2] * 16.0, -128, 127),
            clamp_trunc(v[3] * 16.0, -128, 128),
        )
    });
    [filter, pitch]
}

/// The filter a voice of `channels` channels has at `scale`, drawn from the
/// sound's seed as `0x2201f0` draws it on every scale change.
pub fn filter_at(fx: &PlaybackFx, scale: f32, channels: u16) -> audio::fx::FilterSpec {
    let mut seed = fx.seed;
    fx.filter
        .and_then(|row| filter_desc(&row, scale, &mut seed, channels <= 1))
        .map_or_else(audio::fx::FilterSpec::default, |d| {
            audio::fx::FilterSpec::from_dsfilter(d.mode, d.q, d.c)
        })
}

/// A voice's effects at its start: the filter at `scale`, then the LFOs
/// from the draws that follow.
pub fn voice_fx(fx: &PlaybackFx, scale: f32, channels: u16) -> audio::fx::VoiceFx {
    let mut seed = fx.seed;
    let filter = fx
        .filter
        .and_then(|row| filter_desc(&row, scale, &mut seed, channels <= 1));
    let lfo = lfo_descs(fx, scale, &mut seed);
    audio::fx::VoiceFx {
        filter: filter.map_or_else(audio::fx::FilterSpec::default, |d| {
            audio::fx::FilterSpec::from_dsfilter(d.mode, d.q, d.c)
        }),
        lfo: lfo.map(|l| {
            l.map(|(delay, delta, pitch, filter, amp)| {
                audio::fx::LfoSpec::from_dslfo(delay, delta, pitch, filter, amp)
            })
        }),
        ..audio::fx::VoiceFx::default()
    }
}

/// The mixer's form of a tag's DSP effect.
pub fn dsp_effect(e: &DspEffectParams) -> audio::dspfx::DspEffect {
    match *e {
        DspEffectParams::MonoDistortion(params) => {
            audio::dspfx::DspEffect::MonoDistortion { params }
        }
    }
}

#[cfg(test)]
mod tests;
