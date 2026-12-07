//! What the in-process VideoToolbox encoder (`vt`) hands the stream,
//! free of the platform: the session's settings as data, and the
//! framing of a VideoToolbox sample (length-prefixed NAL units, the
//! parameter sets in its format description) as the Annex-B access unit
//! the ring, the render record's SEI and the headset's splitter read
//! (docs/extensions/game/vr-head-look.md, "The in-process encoder").

/// A session property's value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    /// A colour tag the stream means (BT.709 matrix and primaries, the
    /// sRGB transfer).
    Colour(Colour),
    /// HEVC Main10 profile, the encoder picking the level.
    Main10AutoLevel,
    /// HEVC Main profile, the encoder picking the level.
    MainAutoLevel,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Colour {
    Primaries709,
    TransferSrgb,
    Matrix709,
}

/// The VideoToolbox compression properties the immersive session sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    RealTime,
    AllowFrameReordering,
    MaxFrameDelayCount,
    AverageBitRate,
    ExpectedFrameRate,
    MaxKeyFrameInterval,
    ProfileLevel,
    ColorPrimaries,
    TransferFunction,
    YCbCrMatrix,
    /// Long-term references (`kVTCompressionPropertyKey_EnableLTR`): a
    /// lost frame is recovered by a refresh P frame from an acknowledged
    /// LTR instead of a key picture (the eye wire's `RECOVER`).
    EnableLtr,
}

/// The stream's frame rate, and the key interval in frames: 0, the
/// encoder's choice, which under low-latency rate control is an infinite
/// GOP. Keys come only when a client joins or a recovery needs one (the
/// eye wire, docs/extensions/game/notes/2026-12-07-eye-wire-protocol.md):
/// a key a second was a 1 to 2 MB burst on the link every 72 frames.
pub const FRAME_RATE: i32 = 72;
pub const KEY_INTERVAL: i64 = 0;

/// The session's settings for a stream of `mbps`: real-time, no frame
/// reordering, one frame of encoder delay, the bitrate, no periodic key,
/// Main profile, the stream's colour and long-term references. The third field is
/// whether the session cannot run without the property; a refused
/// optional one (the encoder answers -12900 for a property it does not
/// have, as for the frame delay) is logged once and the session carries on. The encoder
/// specification (hardware, low-latency rate control) is fixed where the
/// session is made (`vt`).
pub fn properties(mbps: u32, ten_bit: bool) -> Vec<(Key, Value, bool)> {
    vec![
        (Key::RealTime, Value::Bool(true), true),
        (Key::AllowFrameReordering, Value::Bool(false), true),
        (Key::MaxFrameDelayCount, Value::Int(0), false),
        (Key::AverageBitRate, Value::Int(i64::from(mbps) * 1_000_000), true),
        (Key::ExpectedFrameRate, Value::Int(i64::from(FRAME_RATE)), false),
        (Key::MaxKeyFrameInterval, Value::Int(KEY_INTERVAL), true),
        (Key::ProfileLevel, if ten_bit { Value::Main10AutoLevel } else { Value::MainAutoLevel }, true),
        (Key::ColorPrimaries, Value::Colour(Colour::Primaries709), false),
        (Key::TransferFunction, Value::Colour(Colour::TransferSrgb), false),
        (Key::YCbCrMatrix, Value::Colour(Colour::Matrix709), false),
        (Key::EnableLtr, Value::Bool(true), false),
    ]
}

/// The depth the stream is read and encoded at: ten bits (P010 into a
/// Main10 session) when the VR tuning asks (`stream.ten_bit`), the
/// in-process encoder is the one running (the ffmpeg sidecar takes NV12)
/// and VideoToolbox has not refused Main10 on this Mac; else eight.
pub fn stream_depth(tuning_ten_bit: bool, in_process: bool, main10_refused: bool) -> gfx::nv12::Depth {
    if tuning_ten_bit && in_process && !main10_refused { gfx::nv12::Depth::Ten } else { gfx::nv12::Depth::Eight }
}

/// Frames inside the encoder at once. Two overlap one frame's encode
/// with the next one's submit (the hardware's per-frame latency, about
/// 30 ms at the stream's size, then bounds the rate by half, not whole);
/// more would only queue frames the inbox's newest-wins slot would
/// otherwise have replaced.
#[cfg(test)]
pub const MAX_IN_FLIGHT: u32 = 2;

/// How long [`InFlight::begin`] waits for a frame to leave before it
/// takes the encoder to have lost one (a frame the encoder dropped
/// still calls the output callback, so this is a safety net only).
#[cfg(test)]
pub const STALL: std::time::Duration = std::time::Duration::from_millis(250);

/// The frames submitted to the session and not yet answered by its
/// output callback. The encoder thread [`begin`](Self::begin)s a frame
/// before submitting it, which blocks while [`MAX_IN_FLIGHT`] are inside;
/// the callback [`end`](Self::end)s each, a dropped one too.
#[cfg(test)]
pub struct InFlight {
    max: u32,
    inside: std::sync::Mutex<u32>,
    left: std::sync::Condvar,
    stalls: std::sync::atomic::AtomicU64,
}

#[cfg(test)]
impl InFlight {
    pub fn new(max: u32) -> Self {
        Self { max: max.max(1), inside: std::sync::Mutex::new(0), left: std::sync::Condvar::new(), stalls: 0.into() }
    }

    /// Takes a place for one frame, waiting up to `stall` for one to
    /// leave when `max` are inside. After `stall` the count is reset (a
    /// callback was lost) and the frame goes in. `true` when it did not
    /// have to wait.
    pub fn begin(&self, stall: std::time::Duration) -> bool {
        let mut inside = self.inside.lock().unwrap_or_else(|e| e.into_inner());
        let mut free = *inside < self.max;
        if !free {
            let (guard, timeout) = self
                .left
                .wait_timeout_while(inside, stall, |n| *n >= self.max)
                .unwrap_or_else(|e| e.into_inner());
            inside = guard;
            if timeout.timed_out() {
                *inside = 0;
                self.stalls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            free = false;
        }
        *inside += 1;
        free
    }

    /// A frame has left (its output callback ran, or its submit failed).
    pub fn end(&self) {
        let mut inside = self.inside.lock().unwrap_or_else(|e| e.into_inner());
        *inside = inside.saturating_sub(1);
        self.left.notify_one();
    }

    /// Frames inside now.
    #[cfg(test)]
    pub fn len(&self) -> u32 {
        *self.inside.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Times [`begin`](Self::begin) gave up waiting.
    pub fn stalls(&self) -> u64 {
        self.stalls.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// The HEVC access-unit delimiter, `pic_type` 2 (any slice type): the NAL
/// ffmpeg's `hevc_metadata=aud=insert` put ahead of every frame.
pub const AUD: [u8; 7] = [0, 0, 0, 1, 0x46, 0x01, 0x50];

const START: [u8; 4] = [0, 0, 0, 1];

/// One Annex-B access unit from a VideoToolbox sample: the delimiter,
/// then (on a key picture) the parameter sets the format description
/// holds (VPS, SPS, PPS), then each of the sample's `nal_len`-byte
/// length-prefixed NAL units behind a four-byte start code.
pub fn annexb_unit(
    sample: &[u8],
    nal_len: usize,
    params: &[&[u8]],
    key: bool,
) -> Result<Vec<u8>, String> {
    if !(1..=4).contains(&nal_len) {
        return Err(format!("a NAL length field of {nal_len} bytes"));
    }
    let mut out = Vec::with_capacity(sample.len() + 64);
    out.extend_from_slice(&AUD);
    if key {
        for set in params {
            out.extend_from_slice(&START);
            out.extend_from_slice(set);
        }
    }
    let mut at = 0;
    while at < sample.len() {
        let field = sample
            .get(at..at + nal_len)
            .ok_or_else(|| "a sample ends inside a NAL length".to_owned())?;
        let len = field.iter().fold(0usize, |len, &b| len << 8 | usize::from(b));
        at += nal_len;
        let nal = sample
            .get(at..at + len)
            .filter(|nal| !nal.is_empty())
            .ok_or_else(|| format!("a NAL of {len} bytes overruns its sample"))?;
        out.extend_from_slice(&START);
        out.extend_from_slice(nal);
        at += len;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render_record::Codec;

    #[test]
    fn the_stream_is_ten_bit_only_when_asked_in_process_and_not_refused() {
        use gfx::nv12::Depth::{Eight, Ten};
        // (tuning, in-process encoder, Main10 refused) -> depth
        for (tuning, direct, refused, want) in [
            (true, true, false, Ten),
            (false, true, false, Eight),
            (true, false, false, Eight),
            (true, true, true, Eight),
            (false, false, true, Eight),
        ] {
            assert_eq!(stream_depth(tuning, direct, refused), want, "tuning {tuning}, in-process {direct}, refused {refused}");
        }
    }

    #[test]
    fn the_session_asks_for_the_sidecars_stream() {
        let props = properties(60, false);
        let get = |key| props.iter().find(|p| p.0 == key).map(|p| p.1).expect("a property");
        assert_eq!(get(Key::RealTime), Value::Bool(true));
        assert_eq!(get(Key::AllowFrameReordering), Value::Bool(false));
        assert_eq!(get(Key::MaxFrameDelayCount), Value::Int(0));
        assert_eq!(get(Key::AverageBitRate), Value::Int(60_000_000));
        assert_eq!(get(Key::MaxKeyFrameInterval), Value::Int(0));
        assert_eq!(get(Key::EnableLtr), Value::Bool(true));
        assert_eq!(get(Key::ProfileLevel), Value::MainAutoLevel);
        let ten = properties(60, true);
        assert_eq!(ten.iter().find(|p| p.0 == Key::ProfileLevel).unwrap().1, Value::Main10AutoLevel);
        assert_eq!(get(Key::TransferFunction), Value::Colour(Colour::TransferSrgb));
        let adaptive = properties(45, false);
        assert_eq!(adaptive.iter().find(|p| p.0 == Key::AverageBitRate).unwrap().1, Value::Int(45_000_000));
        // Only the options a decoder does not depend on may be refused.
        for (key, _, essential) in &props {
            let optional = matches!(
                key,
                Key::ExpectedFrameRate
                    | Key::MaxFrameDelayCount
                    | Key::ColorPrimaries
                    | Key::TransferFunction
                    | Key::YCbCrMatrix
                    | Key::EnableLtr
            );
            assert_eq!(*essential, !optional, "{key:?}");
        }
    }

    #[test]
    fn two_frames_are_inside_the_encoder_and_a_third_waits_for_one_to_leave() {
        use std::sync::Arc;
        use std::time::Duration;
        let gate = Arc::new(InFlight::new(MAX_IN_FLIGHT));
        assert!(gate.begin(STALL));
        assert!(gate.begin(STALL), "the second goes in beside the first");
        assert_eq!(gate.len(), 2);
        let leaver = {
            let gate = gate.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                gate.end();
            })
        };
        assert!(!gate.begin(Duration::from_secs(5)), "the third had to wait");
        leaver.join().unwrap();
        assert_eq!((gate.len(), gate.stalls()), (2, 0));
    }

    #[test]
    fn a_lost_callback_stalls_the_gate_once_and_frames_go_on() {
        let gate = InFlight::new(1);
        assert!(gate.begin(STALL));
        assert!(!gate.begin(std::time::Duration::from_millis(5)));
        assert_eq!((gate.len(), gate.stalls()), (1, 1), "the lost frame is forgotten, the new one counted");
        gate.end();
        gate.end();
        assert_eq!(gate.len(), 0, "never below zero");
    }

    #[test]
    fn a_key_sample_is_a_delimiter_the_parameter_sets_and_its_slices() {
        let sample = [0, 0, 0, 3, 0x26, 1, 0xaa, 0, 0, 0, 2, 0x26, 0xbb];
        let params: [&[u8]; 3] = [&[0x40, 1, 9], &[0x42, 1, 8], &[0x44, 1, 7]];
        let unit = annexb_unit(&sample, 4, &params, true).unwrap();
        let mut want = AUD.to_vec();
        for set in params {
            want.extend([0, 0, 0, 1]);
            want.extend(set);
        }
        want.extend([0, 0, 0, 1, 0x26, 1, 0xaa, 0, 0, 0, 1, 0x26, 0xbb]);
        assert_eq!(unit, want);
        // The ring's own reading of it: a key unit whose slice is an IDR.
        assert!(crate::head_eyes::carries_key(&unit, Codec::Hevc));
        assert!(crate::head_eyes::has_slice(&unit, Codec::Hevc));
        assert_eq!(Codec::Hevc.nal_type(unit[4]), 35, "the delimiter leads");
    }

    #[test]
    fn a_delta_sample_leaves_the_parameter_sets_out() {
        let sample = [0, 0, 0, 2, 0x02, 1];
        let unit = annexb_unit(&sample, 4, &[&[0x40, 1]], false).unwrap();
        assert_eq!(unit, [AUD.as_slice(), &[0, 0, 0, 1, 0x02, 1]].concat());
        assert!(!crate::head_eyes::carries_key(&unit, Codec::Hevc));
    }

    #[test]
    fn a_short_length_field_works_and_a_broken_sample_is_refused() {
        assert_eq!(annexb_unit(&[2, 0x02, 1], 1, &[], false).unwrap()[AUD.len()..], [0, 0, 0, 1, 0x02, 1]);
        assert!(annexb_unit(&[0, 0, 0, 9, 1], 4, &[], false).is_err(), "overruns");
        assert!(annexb_unit(&[0, 0], 4, &[], false).is_err(), "ends in a length");
        assert!(annexb_unit(&[0, 0, 0, 0], 4, &[], false).is_err(), "empty NAL");
        assert!(annexb_unit(&[1, 2], 5, &[], false).is_err(), "bad field size");
    }
}
