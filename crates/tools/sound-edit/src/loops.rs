//! Making a clip loop: its tail crossfaded over its head, and the repeated
//! play that previews the loop. Our own equal-power crossfade; it claims
//! nothing about how retail loops were cut.
use std::f64::consts::FRAC_PI_2;

use crate::Wave;

/// The clip made to loop seamlessly: its last `ms` crossfaded (equal power)
/// over its first `ms`, and that tail dropped, so playing the result end to
/// start has no seam. The result is `ms` shorter. A crossfade that rounds
/// to no frames leaves the clip as it is; one over half the clip, or a
/// time that is not zero or more, is refused.
pub fn loop_crossfade(wave: &Wave, ms: f64) -> Result<Wave, String> {
    if !(ms.is_finite() && ms >= 0.0) {
        return Err(format!("ms: {ms} is not a time of zero or more"));
    }
    let ch = usize::from(wave.channels.max(1));
    let frames = wave.frames();
    let n = (ms * f64::from(wave.rate) / 1000.0).round() as usize;
    if n == 0 {
        return Ok(wave.clone());
    }
    // n * 2 > frames, without the overflow of a huge n.
    if n > frames / 2 {
        return Err(format!("a crossfade of {ms} ms is over half the clip"));
    }
    let tail = frames - n;
    let mut pcm = wave.pcm[..tail * ch].to_vec();
    for i in 0..n {
        let t = (i as f64 + 0.5) / n as f64 * FRAC_PI_2;
        let (head_k, tail_k) = (t.sin(), t.cos());
        for c in 0..ch {
            let mixed = f64::from(wave.pcm[i * ch + c]) * head_k
                + f64::from(wave.pcm[(tail + i) * ch + c]) * tail_k;
            pcm[i * ch + c] = mixed.round().clamp(-32768.0, 32767.0) as i16;
        }
    }
    Ok(Wave {
        channels: wave.channels,
        rate: wave.rate,
        pcm,
    })
}

/// One play of `wave` repeated `times` times back to back (the preview of
/// a loop); no frames for zero times.
pub fn repeat(wave: &Wave, times: usize) -> Wave {
    let whole = wave.frames() * usize::from(wave.channels.max(1));
    Wave {
        channels: wave.channels,
        rate: wave.rate,
        pcm: wave.pcm[..whole].repeat(times),
    }
}

#[cfg(test)]
#[path = "loops_tests.rs"]
mod tests;
