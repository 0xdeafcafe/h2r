//! The bandwidth budget: how the host's upstream is split over the machines
//! it streams to (`0x78e60`, called from the per-machine pass `0x78ac0`
//! every two seconds). Each machine's stream then takes a packet rate from
//! its share ([`crate::rate`]). The names are ours; the offsets are
//! retail's, read from the image.
//!
//! ```text
//!   ceiling = min(upstream * 3/4 (large) or upstream / 2, cap)
//!   within the grace window the ceiling is at least (n + 1) * per_machine
//!   if base + sum(measured) <= ceiling: nobody is cut
//!   else  scale = (max(sum, ceiling) - max(max(sum, ceiling) / (n + 1), floor)) / sum
//!         each stream: (first * scale, second * scale), floored
//! ```

/// The configuration words the split reads (`config + ..`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// `+0x158`: the host's own share, added to the machines' sum.
    pub base: i32,
    /// `+0x15c`: the ceiling when the link is not large.
    pub cap: i32,
    /// `+0x160`: the ceiling when it is.
    pub cap_large: i32,
    /// `+0x164`: the least a machine's share may be inside the grace window.
    pub per_machine: i32,
    /// `+0x154`: the grace window after the budget was last reset, ms.
    pub grace_ms: i32,
    /// `+0x14c`: the floor of a share and of the even split.
    pub floor: i32,
    /// `+0xe0`: the floor of a stream's second value.
    pub second_floor: i32,
}

/// What the host knows of its link (`session + 0x4e01`, `0x4e04`, `0x4f2c`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub large: bool,
    /// The measured upstream in bits per second.
    pub upstream: i32,
    /// Milliseconds since the budget was last reset.
    pub since_reset: i32,
}

/// One machine's stream (a `0x528`-byte record in retail).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stream {
    /// Counted: the machine is connected and its stream open.
    pub active: bool,
    /// The measured rate (`+0`) and the second figure (`+4`).
    pub measured: [i32; 2],
}

/// One stream's share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Share {
    pub machine: usize,
    pub first: i32,
    pub second: i32,
}

/// `0x78e60`'s division of the ceiling. Empty when the sum fits the
/// ceiling or there is nothing to split (retail leaves the streams as
/// they are).
pub fn split(cfg: &Config, link: &Link, streams: &[Stream]) -> Vec<Share> {
    let mut count = 0i32;
    let mut sum = 0i32;
    for s in streams.iter().filter(|s| s.active) {
        count += 1;
        sum = sum.wrapping_add(s.measured[0]);
    }
    let total = cfg.base.wrapping_add(sum);
    let ceiling = if link.large {
        link.upstream.wrapping_mul(3) / 4
    } else {
        link.upstream / 2
    };
    let mut ceiling = ceiling.min(if link.large { cfg.cap_large } else { cfg.cap });
    if link.since_reset <= cfg.grace_ms {
        ceiling = ceiling.max(count.wrapping_add(1).wrapping_mul(cfg.per_machine));
    }
    if total <= ceiling {
        return Vec::new();
    }
    let basis = if sum <= ceiling { ceiling } else { sum };
    let even = (basis / (count + 1)).max(cfg.floor);
    if count <= 0 || (sum as f32) <= 0.0 {
        return Vec::new();
    }
    let scale = (basis.wrapping_sub(even)) as f32 / sum as f32;
    streams
        .iter()
        .enumerate()
        .filter(|(_, s)| s.active)
        .map(|(machine, s)| Share {
            machine,
            first: ((s.measured[0] as f32 * scale).round_ties_even() as i32).max(cfg.floor),
            second: ((s.measured[1] as f32 * scale).round_ties_even() as i32).max(cfg.second_floor),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CFG: Config = Config { base: 10_000, cap: 120_000, cap_large: 500_000, per_machine: 4_000, grace_ms: 5_000, floor: 4_000, second_floor: 2_000 };

    fn streams(rates: &[i32]) -> Vec<Stream> {
        rates.iter().map(|&r| Stream { active: true, measured: [r, r / 2] }).collect()
    }

    #[test]
    fn a_sum_inside_the_ceiling_cuts_nobody() {
        let link = Link { large: false, upstream: 400_000, since_reset: 9_000 };
        assert!(split(&CFG, &link, &streams(&[30_000, 30_000])).is_empty());
    }

    #[test]
    fn a_sum_over_the_ceiling_scales_each_stream_and_floors_it() {
        let link = Link { large: false, upstream: 100_000, since_reset: 9_000 };
        let got = split(&CFG, &link, &streams(&[60_000, 20_000, 4_100]));
        assert_eq!(got.len(), 3);
        assert!(got[0].first > got[1].first);
        assert!(got.iter().all(|s| s.first >= 4_000 && s.second >= 2_000));
    }

    #[test]
    fn the_grace_window_lifts_the_ceiling_to_a_share_each() {
        let link = Link { large: false, upstream: 20_000, since_reset: 1_000 };
        // Ceiling 10_000 lifts to 3 * 4_000 = 12_000 for two machines; the
        // sum 10_000 + 2_000 fits it.
        assert!(split(&CFG, &link, &streams(&[1_000, 1_000])).is_empty());
    }

    #[test]
    fn an_inactive_stream_is_not_counted_or_split() {
        let link = Link { large: true, upstream: 100_000, since_reset: 9_000 };
        let mut s = streams(&[90_000, 90_000]);
        s[1].active = false;
        let got = split(&CFG, &link, &s);
        assert!(got.iter().all(|x| x.machine == 0));
    }
}
