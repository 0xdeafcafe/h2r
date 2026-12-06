//! Playback decisions between animation manager callbacks. The engine reads
//! a fresh channel on each resume. Only the decision and its arithmetic
//! effects live here. All SSE exceptions must be masked on entry.

/// A clip reference carries the index in its owning graph and the graph
/// inheritance slot. The two halves may be updated independently by the ABI.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClipRef(pub u32);

impl ClipRef {
    pub const NONE: Self = Self(u32::MAX);

    pub const fn slot(self) -> u16 {
        self.0 as u16
    }

    pub const fn index(self) -> u16 {
        (self.0 >> 16) as u16
    }

    pub const fn is_bound(self) -> bool {
        self.index() != u16::MAX
    }
}

/// Configuration stored in the channel's 16-bit playback field.
#[derive(Clone, Copy, Debug)]
pub struct Playback(pub u16);

impl Playback {
    pub fn playing(self) -> bool {
        self.0 & 1 != 0
    }

    pub fn looping(self) -> bool {
        self.0 & 2 != 0
    }

    pub fn resets_speed(self) -> bool {
        self.0 & 8 != 0
    }

    pub fn selects_loop_variant(self) -> bool {
        self.0 & 0x20 != 0
    }

    pub fn interpolates(self) -> bool {
        self.0 & 0x40 != 0
    }
}

/// The two graph node masks have a fixed precedence when both flags are set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NodeMask {
    None,
    Primary,
    Secondary,
}

impl Playback {
    pub fn node_mask(self) -> NodeMask {
        if self.0 & (1 << 11) != 0 {
            NodeMask::Primary
        } else if self.0 & (1 << 10) != 0 {
            NodeMask::Secondary
        } else {
            NodeMask::None
        }
    }
}

/// A frame event uses one or the other endpoint of its playback interval.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventEndpoints {
    IncludeStart,
    IncludeEnd,
}

impl EventEndpoints {
    pub fn from_current_frame_comparison(flags: u32) -> Self {
        if flags == 0x40 {
            Self::IncludeEnd
        } else {
            Self::IncludeStart
        }
    }

    pub fn past_start(self, frame_vs_start: u32) -> bool {
        frame_vs_start & 1 == 0 && (self == Self::IncludeStart || frame_vs_start == 0)
    }

    pub fn before_end(self, end_vs_frame: u32) -> bool {
        end_vs_frame & 1 == 0 && (self == Self::IncludeEnd || end_vs_frame == 0)
    }
}

/// The event scan runs between the current frame and the direction's
/// endpoint. The endpoint equal to the current frame is excluded.
pub struct EventWindow {
    start: u32,
    end: u32,
    endpoints: EventEndpoints,
}

impl EventWindow {
    pub fn new(current: u32, limit: u32, mxcsr: &mut u32) -> Self {
        let forward = simd::comiss(mxcsr, current, limit).expect("masked SSE") == 0;
        let (start, end) = if forward { (limit, current) } else { (current, limit) };
        let comparison = simd::ucomiss(mxcsr, start, current).expect("masked SSE");
        Self { start, end, endpoints: EventEndpoints::from_current_frame_comparison(comparison) }
    }

    pub fn contains(&self, frame: i16, mxcsr: &mut u32) -> bool {
        let frame = sim_core::det::from_int(i32::from(frame));
        let low = simd::comiss(mxcsr, frame, self.start).expect("masked SSE");
        self.endpoints.past_start(low)
            && self.endpoints.before_end(simd::comiss(mxcsr, self.end, frame).expect("masked SSE"))
    }
}

/// Runtime status, separate from the playback configuration.
#[derive(Clone, Copy, Debug)]
pub struct ChannelStatus(pub u8);

impl ChannelStatus {
    pub fn stopped(self) -> bool {
        self.0 & 9 != 0
    }

    pub fn begin_step(self) -> u8 {
        self.0 & !14
    }

    pub fn reached_end(self, reached: bool) -> u8 {
        (self.0 & !2) | (u8::from(reached) << 1)
    }

    pub fn finish(self) -> u8 {
        self.0 | 8
    }

    pub fn wrap(self) -> u8 {
        self.0 | 4
    }
}

/// Which channel carries the manager's blend playback flags.
#[derive(Clone, Copy)]
pub enum BlendSide {
    Primary,
    Secondary,
}

impl BlendSide {
    /// Weights between the thresholds, and unordered comparisons, retain
    /// the old configuration.
    pub fn for_weight(weight: u32, lower: u32, upper: u32) -> Option<Self> {
        use std::cmp::Ordering::Greater;

        if sim_core::det::comiss(lower, weight) == Some(Greater) {
            Some(Self::Primary)
        } else if sim_core::det::comiss(weight, upper) == Some(Greater) {
            Some(Self::Secondary)
        } else {
            None
        }
    }

    pub fn flags(self, manager: u8, primary: u16, secondary: u16) -> (u8, u16, u16) {
        const BLEND_MASK: u16 = 0x380;
        match self {
            Self::Primary => (manager & !0x20, primary & !BLEND_MASK, secondary | BLEND_MASK),
            Self::Secondary => (manager | 0x20, primary | BLEND_MASK, secondary & !BLEND_MASK),
        }
    }
}

/// The animation interpolator stores its elapsed time and duration as
/// signed bytes. Increment/decrement wraps before the boundary comparison.
#[derive(Clone, Copy, Debug)]
pub struct BlendTimer {
    pub duration: u8,
    pub flags: u8,
}

impl BlendTimer {
    pub fn active(self) -> bool {
        self.duration != 0 && self.flags & 2 == 0
    }

    pub fn increasing(self) -> bool {
        self.flags & 1 != 0
    }

    pub fn step(self, elapsed: u8) -> TimerStep {
        let (elapsed, limit, finished) = if self.increasing() {
            let elapsed = elapsed.wrapping_add(1);
            (elapsed, self.duration, elapsed as i8 >= self.duration as i8)
        } else {
            let elapsed = elapsed.wrapping_sub(1);
            (elapsed, 0, elapsed as i8 <= 0)
        };
        TimerStep {
            elapsed,
            stop_at: finished.then_some(limit),
        }
    }
}

pub struct TimerStep {
    pub elapsed: u8,
    pub stop_at: Option<u8>,
}

/// Convert a clip's signed frame count to the channel duration, keeping the
/// upper lanes of the caller's scalar destination.
pub fn clip_duration(
    frames: i16,
    seconds_per_frame: u32,
    destination: u128,
    mxcsr: &mut u32,
) -> Result<u128, simd::Xm> {
    let count = simd::cvtsi2ss(mxcsr, destination, frames as u32)?;
    simd::mulss(mxcsr, count, seconds_per_frame)
}

/// The interval to dispatch when advancing a looping clip past its end.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WrappedInterval {
    pub start: u32,
    pub end: u32,
}

impl WrappedInterval {
    /// Advance from the loop frame by the excess over the outgoing clip's
    /// end. Each scalar operation observes the guest rounding mode.
    pub fn new(target: u32, clip_end: u32, loop_frame: i16, mxcsr: &mut u32) -> Self {
        let excess = simd::subss(mxcsr, target.into(), clip_end).expect("masked SSE");
        // Every signed 16-bit frame is exactly representable.
        let start = sim_core::det::from_int(i32::from(loop_frame));
        let end = simd::addss(mxcsr, excess, start).expect("masked SSE") as u32;
        Self { start, end }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mix {
    Primary,
    Secondary,
    Both,
}

#[derive(Clone, Copy)]
pub enum PoseChannel {
    Override,
    Secondary,
    Primary,
}

/// Choose the first bound pose channel that can supply a full pose.
pub fn select_pose_clip<E>(
    mut available: impl FnMut(PoseChannel) -> Result<bool, E>,
) -> Result<Option<PoseChannel>, E> {
    for channel in [PoseChannel::Override, PoseChannel::Secondary, PoseChannel::Primary] {
        if available(channel)? {
            return Ok(Some(channel));
        }
    }
    Ok(None)
}

/// A mixed pose samples the secondary before the primary.
pub enum PoseSelection {
    Sample(PoseChannel),
    Mix,
}

impl PoseSelection {
    pub fn for_sampling<E>(
        override_bound: bool,
        secondary: impl FnOnce() -> Result<Mix, E>,
    ) -> Result<Self, E> {
        if override_bound {
            return Ok(Self::Sample(PoseChannel::Override));
        }
        Ok(match secondary()? {
            Mix::Primary => Self::Sample(PoseChannel::Primary),
            Mix::Secondary => Self::Sample(PoseChannel::Secondary),
            Mix::Both => Self::Mix,
        })
    }
}

/// Selection for a bound secondary channel. The final comparison's
/// left operand and result survive into the next sampling or motion call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChannelMix {
    pub channels: Mix,
    pub compared: u32,
    pub flags: u32,
}

impl ChannelMix {
    /// Read the lower threshold only for a weight below full or unordered.
    /// Unordered comparisons set carry at each branch and select both channels.
    pub fn select<E>(
        weight: u32,
        full: u32,
        lower_bound: impl FnOnce() -> Result<u32, E>,
        mxcsr: &mut u32,
    ) -> Result<Self, E> {
        let high = simd::comiss(mxcsr, weight, full).expect("masked SSE");
        if high & 1 == 0 {
            return Ok(Self {
                channels: Mix::Secondary,
                compared: weight,
                flags: high,
            });
        }
        let small = lower_bound()?;
        let low = simd::comiss(mxcsr, small, weight).expect("masked SSE");
        if low & 1 == 0 {
            return Ok(Self {
                channels: Mix::Primary,
                compared: small,
                flags: low,
            });
        }
        // The loop tests weight against full again. Its flags and operands
        // are identical to the first comparison. Both sticky effects stand.
        Ok(Self {
            channels: Mix::Both,
            compared: weight,
            flags: high,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlaybackRate {
    Stopped,
    Unit,
    Other,
}

/// The base-pose sampler preserves its requested interpolation for a stopped
/// channel, checks the game clock at unit speed, and forces interpolation
/// otherwise. Return the final UCOMISS flags for its LAHF/TEST sequence.
pub fn playback_rate<E>(
    speed: u32,
    zero: u32,
    unit: impl FnOnce() -> Result<u32, E>,
    mxcsr: &mut u32,
) -> Result<(PlaybackRate, u32), E> {
    let stopped = simd::ucomiss(mxcsr, speed, zero).expect("masked SSE");
    if stopped == 0x40 {
        return Ok((PlaybackRate::Stopped, stopped));
    }
    let normal = simd::ucomiss(mxcsr, speed, unit()?).expect("masked SSE");
    Ok((
        if normal == 0x40 {
            PlaybackRate::Unit
        } else {
            PlaybackRate::Other
        },
        normal,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secondary_mix_matches_the_three_guest_comparisons() {
        let weights = [
            0.0f32.to_bits(),
            (-0.0f32).to_bits(),
            0.25f32.to_bits(),
            0.5f32.to_bits(),
            0.75f32.to_bits(),
            1.0f32.to_bits(),
            1,
            f32::INFINITY.to_bits(),
            f32::NAN.to_bits(),
            0x7f80_0011,
        ];
        for weight in weights {
            for full in [0.75f32.to_bits(), f32::NAN.to_bits()] {
                for small in [0.25f32.to_bits(), f32::NAN.to_bits()] {
                    let mut reference = 0x1f80;
                    let mut flags = simd::comiss(&mut reference, weight, full).unwrap();
                    let mut compared = weight;
                    let mut consulted_small = false;
                    let channels = if flags & 1 == 0 {
                        Mix::Secondary
                    } else {
                        consulted_small = true;
                        compared = small;
                        flags = simd::comiss(&mut reference, small, weight).unwrap();
                        if flags & 1 == 0 {
                            Mix::Primary
                        } else {
                            compared = weight;
                            flags = simd::comiss(&mut reference, weight, full).unwrap();
                            if flags & 1 != 0 {
                                Mix::Both
                            } else {
                                Mix::Primary
                            }
                        }
                    };
                    let mut actual = 0x1f80;
                    let mut read_small = false;
                    let mix = ChannelMix::select(
                        weight,
                        full,
                        || {
                            read_small = true;
                            Ok::<_, ()>(small)
                        },
                        &mut actual,
                    )
                    .unwrap();
                    assert_eq!(
                        mix,
                        ChannelMix {
                            channels,
                            compared,
                            flags
                        }
                    );
                    assert_eq!((read_small, actual), (consulted_small, reference));
                }
            }
        }
    }

    #[test]
    fn rate_preserves_signed_zero_and_nan_comparison_effects() {
        for (speed, mode, flags, invalid) in [
            ((-0.0f32).to_bits(), PlaybackRate::Stopped, 0x40, 0),
            (1.0f32.to_bits(), PlaybackRate::Unit, 0x40, 0),
            (0.75f32.to_bits(), PlaybackRate::Other, 1, 0),
            (f32::NAN.to_bits(), PlaybackRate::Other, 0x45, 0),
            (0x7f80_0011, PlaybackRate::Other, 0x45, 1),
        ] {
            let mut mxcsr = 0x1f80;
            let result = playback_rate(
                speed,
                0,
                || {
                    assert_ne!(mode, PlaybackRate::Stopped);
                    Ok::<_, ()>(1.0f32.to_bits())
                },
                &mut mxcsr,
            )
            .unwrap();
            assert_eq!(result, (mode, flags));
            assert_eq!(mxcsr & 1, invalid);
        }
    }

    #[test]
    fn wrapped_interval_preserves_rounding_and_signed_loop_frame() {
        for round in [0, 1, 2, 3] {
            let mut mxcsr = 0x1f80 | (round << 13);
            let mut reference = mxcsr;
            let target = 13.25f32.to_bits();
            let end = 1.0e-8f32.to_bits();
            let expected_start = simd::cvtsi2ss(&mut reference, 0, (-7i32) as u32).unwrap() as u32;
            let excess = simd::subss(&mut reference, target.into(), end).unwrap();
            let expected_end = simd::addss(&mut reference, excess, expected_start).unwrap() as u32;
            let interval = WrappedInterval::new(target, end, -7, &mut mxcsr);
            assert_eq!(
                (interval.start, interval.end, mxcsr),
                (expected_start, expected_end, reference)
            );
        }
    }
}
