//! A stream's packet rate from its bandwidth (`0x78090`) and the bandwidth
//! a rate takes (`0x78150`). The ladder and the two target payloads are the
//! stream configuration's (`config + 0x9c` count, `+ 0xa0` shares, `+ 0x108`
//! and `+ 0x10c` bytes), passed in.

use crate::tuning::RateTuning;

/// A stream's configuration as the rate reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreamRates<'a> {
    /// Shares of the tick rate, highest first; retail's are
    /// 1, 2/3, 1/2, 1/3, 1/4, 1/5, 1/10 (docs/live/notes/2026-11-29-netcode-map.md).
    pub ladder: &'a [f32],
    /// Target payload bytes: small, then large.
    pub payload: [i32; 2],
}

/// The tick rate `[0x485ac0]` (the video refresh, 0 when unknown) selects.
pub fn tick_hz(t: &RateTuning, video_hz: i16) -> f32 {
    if video_hz > 0 && video_hz == 50 { t.tick_hz_50 } else { t.tick_hz }
}

fn packet_bits(t: &RateTuning, s: &StreamRates<'_>, large: bool) -> i32 {
    s.payload[usize::from(large)] * 8 + t.header_bits
}

/// `0x78090`: the highest ladder step whose rate a target-sized packet
/// fills within `bits_per_second`; under `capped`, at most the capped share
/// of the tick rate.
pub fn packet_rate(t: &RateTuning, s: &StreamRates<'_>, video_hz: i16, bits_per_second: i32, large: bool, capped: bool) -> f32 {
    assert!(!s.ladder.is_empty(), "sim-net: a stream's rate ladder is empty");
    let tick = tick_hz(t, video_hz);
    let want = bits_per_second as f32 / packet_bits(t, s, large) as f32;
    let last = s.ladder[s.ladder.len() - 1] * tick;
    let mut rate = last;
    for &share in &s.ladder[..s.ladder.len() - 1] {
        let r = share * tick;
        if want >= r {
            rate = if r != 0.0 { r } else { last };
            break;
        }
    }
    let cap = tick * t.capped_share;
    if capped && rate > cap { cap } else { rate }
}

/// `0x78150`: the bits a second `rate` packets of the target size take,
/// rounded as `fistp` rounds (to nearest, ties to even).
pub fn rate_bits(t: &RateTuning, s: &StreamRates<'_>, large: bool, rate: f32) -> i32 {
    (packet_bits(t, s, large) as f32 * rate).round_ties_even() as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tuning::NetTuning;

    const LADDER: [f32; 7] = [1.0, 2.0 / 3.0, 0.5, 1.0 / 3.0, 0.25, 0.2, 0.1];
    const S: StreamRates<'static> = StreamRates { ladder: &LADDER, payload: [64, 96] };
    const T: RateTuning = NetTuning::RETAIL.rate;

    #[test]
    fn the_rate_climbs_the_ladder_with_bandwidth() {
        // A small packet is 64 * 8 + 360 = 872 bits.
        assert_eq!(packet_rate(&T, &S, 60, 872 * 30, false, false), 30.0);
        assert_eq!(packet_rate(&T, &S, 60, 872 * 30 - 1, false, false), 20.0);
        assert_eq!(packet_rate(&T, &S, 60, 872 * 15, false, false), 15.0);
        assert_eq!(packet_rate(&T, &S, 60, 0, false, false), 3.0);
        assert_eq!(packet_rate(&T, &S, 50, 872 * 30, false, false), 25.0);
        assert_eq!(packet_rate(&T, &S, 60, 872 * 30, false, true), 15.0);
    }

    #[test]
    fn a_rate_costs_its_packets_and_their_headers() {
        assert_eq!(rate_bits(&T, &S, false, 30.0), 26_160);
        assert_eq!(rate_bits(&T, &S, true, 7.5), 8_460);
    }
}
