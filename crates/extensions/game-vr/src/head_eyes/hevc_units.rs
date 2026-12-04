//! What the in-process VideoToolbox encoder (`vt`) hands the stream,
//! free of the platform: the session's settings as data, and the
//! framing of a VideoToolbox sample (length-prefixed NAL units, the
//! parameter sets in its format description) as the Annex-B access unit
//! the ring, the render record's SEI and the headset's splitter read
//! (docs/extensions/game/vr-head-look.md, "The immersive encoder").

/// A session property's value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    /// A colour tag the stream means (BT.709 matrix and primaries, the
    /// sRGB transfer).
    Colour(Colour),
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
    /// One reference frame (the sidecar's `-max_ref_frames 1`); set when
    /// the OS has the property.
    ReferenceBufferCount,
    /// `PrioritizeEncodingSpeedOverQuality` (macOS 13): the encoder's
    /// speed hint, the sidecar's `-prio_speed 1`.
    PrioritizeSpeed,
}

/// The stream's frame rate, and the key interval in frames: one a second
/// at the headset's rate (the sidecar's `-g 72`).
pub const FRAME_RATE: i32 = 72;
pub const KEY_INTERVAL: i64 = 72;

/// The session's settings for a stream of `mbps`: real-time, no frame
/// reordering, one frame of encoder delay, the sidecar's bitrate and key
/// interval, Main profile and the stream's colour. The third field is
/// whether the session cannot run without the property; a refused
/// optional one (the encoder answers -12900 for a property it does not
/// have, as for the frame delay) is logged once and the session carries on. The encoder
/// specification (hardware, low-latency rate control) is fixed where the
/// session is made (`vt`).
pub fn properties(mbps: u32) -> Vec<(Key, Value, bool)> {
    vec![
        (Key::RealTime, Value::Bool(true), true),
        (Key::AllowFrameReordering, Value::Bool(false), true),
        (Key::MaxFrameDelayCount, Value::Int(1), false),
        (Key::AverageBitRate, Value::Int(i64::from(mbps) * 1_000_000), true),
        (Key::ExpectedFrameRate, Value::Int(i64::from(FRAME_RATE)), false),
        (Key::MaxKeyFrameInterval, Value::Int(KEY_INTERVAL), true),
        (Key::ProfileLevel, Value::MainAutoLevel, true),
        (Key::ColorPrimaries, Value::Colour(Colour::Primaries709), false),
        (Key::TransferFunction, Value::Colour(Colour::TransferSrgb), false),
        (Key::YCbCrMatrix, Value::Colour(Colour::Matrix709), false),
        (Key::ReferenceBufferCount, Value::Int(1), false),
        (Key::PrioritizeSpeed, Value::Bool(true), false),
    ]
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
    fn the_session_asks_for_the_sidecars_stream() {
        let props = properties(60);
        let get = |key| props.iter().find(|p| p.0 == key).map(|p| p.1).expect("a property");
        assert_eq!(get(Key::RealTime), Value::Bool(true));
        assert_eq!(get(Key::PrioritizeSpeed), Value::Bool(true));
        assert_eq!(get(Key::AllowFrameReordering), Value::Bool(false));
        assert_eq!(get(Key::MaxFrameDelayCount), Value::Int(1));
        assert_eq!(get(Key::AverageBitRate), Value::Int(60_000_000));
        assert_eq!(get(Key::MaxKeyFrameInterval), Value::Int(72));
        assert_eq!(get(Key::ProfileLevel), Value::MainAutoLevel);
        assert_eq!(get(Key::TransferFunction), Value::Colour(Colour::TransferSrgb));
        let adaptive = properties(45);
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
                    | Key::ReferenceBufferCount
                    | Key::PrioritizeSpeed
            );
            assert_eq!(*essential, !optional, "{key:?}");
        }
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
