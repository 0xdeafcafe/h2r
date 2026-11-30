//! Xbox mix bins folded down to stereo.
//!
//! An Xbox voice does not have a pan: it has up to eight `(mix bin, volume)`
//! pairs (`DSMIXBINS`). The MCPX summed every voice into 32 mono bins: six
//! speaker bins, four crosstalk bins that the DSP's 3D (HRTF) output used, a
//! reverb send and twenty FX sends that mix-in buffers and DSP effects read.
//! The bin numbers are the XDK's `DSMIXBIN_*` values; Halo 2's own tables
//! agree (default 3D routing `{6, 8, 7, 9, 10}`, mix-in input bins `0x17..`,
//! see `docs/platform/dsound/dsound.md`).
//!
//! This model keeps the routing and folds the result to stereo (the
//! speaker bins by the ITU-R BS.775 downmix):
//!
//! | bins | name | goes to |
//! |---|---|---|
//! | 0 / 1 | front left / right | left / right |
//! | 2 | centre | both, at -3 dB |
//! | 4 / 5 | back left / right | left / right, at -3 dB |
//! | 3 | LFE | dropped |
//! | 6, 8 | crosstalk front/back left | left; a 3D voice is panned and split front/back |
//! | 7, 9 | crosstalk front/back right | right; likewise |
//! | 10 | I3DL2 reverb send | the mixer's [`Reverb`](crate::reverb::Reverb) when an environment has been set; otherwise dropped |
//! | 11..=30 | FX sends 0..19 | every playing [`MixIn`](crate::dsound::MixIn) whose input bin it is; otherwise dropped (DSP effects) |
//! | 31 | [`SUBMIX`] | dropped: a voice's own submix reaches the mixer as a host bin |
//! | `0x100` up | host submix bins | the one submix ([`crate::Mixer::add_submix`]) that owns the bin |
//!
//! A `DSBCAPS_MIXIN` buffer is a submix. The library gives every one of
//! them the same input bin, [`SUBMIX`] (`0x37cf36`), and a voice whose
//! output buffer is a submix lists that bin (`SetOutputBuffer`, `0x37bd54`):
//! it means "my output buffer", not a shared bus. So the guest shim hands the
//! mixer each submix's own host bin in its place, and only the voices routed
//! to that submix reach it.
//!
//! Channels: the pairs of a mono voice all carry its one channel. For a
//! multichannel voice, pair `i` carries channel `i % channels` (stereo: even
//! pairs left, odd pairs right), which is how the default routings line up
//! (`{0, 1}` stereo, `{0, 1, 4, 5}` and `{0..5}` for 4 and 6 channels).
//! Above two channels only the first two are kept, as the mixer's voices
//! are stereo.

/// `DSMIXBIN_FRONT_LEFT`.
pub const FRONT_LEFT: u32 = 0;
pub const FRONT_RIGHT: u32 = 1;
pub const FRONT_CENTER: u32 = 2;
pub const LOW_FREQUENCY: u32 = 3;
pub const BACK_LEFT: u32 = 4;
pub const BACK_RIGHT: u32 = 5;
pub const XTLK_FRONT_LEFT: u32 = 6;
pub const XTLK_FRONT_RIGHT: u32 = 7;
pub const XTLK_BACK_LEFT: u32 = 8;
pub const XTLK_BACK_RIGHT: u32 = 9;
pub const I3DL2: u32 = 10;
/// `DSMIXBIN_FXSEND_0`; the sends run to `FXSEND_LAST`.
pub const FXSEND_FIRST: u32 = 11;
pub const FXSEND_LAST: u32 = 30;
/// `DSMIXBIN_SUBMIX`: the input bin the library gives every `DSBCAPS_MIXIN`
/// buffer (`0x37cf1b`..`0x37cf36`; Halo 2 records the same `0x1f` for its
/// submixes at `0x220b33`). Meaningful only with the voice's output buffer.
pub const SUBMIX: u32 = 31;
/// The first host submix bin ([`crate::Mixer::add_submix`]). The MCPX has 32
/// bins, so no guest bin is this large.
pub const HOST_SUBMIX_FIRST: u32 = 0x100;

/// Centre bin level in each output channel (-3 dB).
pub const CENTER_GAIN: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Back (surround) bin level in its side's channel (-3 dB). With the
/// centre's -3 dB and the LFE dropped this is the ITU-R BS.775 stereo
/// downmix: `L = FL + 0.707 C + 0.707 BL`, `R = FR + 0.707 C + 0.707 BR`.
pub const SURROUND_GAIN: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Where one mix bin's signal ends up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dest {
    /// Straight to the stereo output with these channel weights.
    Out { left: f32, right: f32 },
    /// A crosstalk bin: `left` side or not, and front or back.
    Crosstalk { left: bool, front: bool },
    /// An FX send, read by mix-ins with this input bin.
    Send(u32),
    /// The I3DL2 reverb send.
    Reverb,
    /// Not modelled (LFE, unknown).
    Dropped,
}

/// The destination of `bin`, per the table in the module docs.
pub fn dest(bin: u32) -> Dest {
    match bin {
        FRONT_LEFT => Dest::Out { left: 1.0, right: 0.0 },
        FRONT_RIGHT => Dest::Out { left: 0.0, right: 1.0 },
        BACK_LEFT => Dest::Out { left: SURROUND_GAIN, right: 0.0 },
        BACK_RIGHT => Dest::Out { left: 0.0, right: SURROUND_GAIN },
        FRONT_CENTER => Dest::Out { left: CENTER_GAIN, right: CENTER_GAIN },
        XTLK_FRONT_LEFT => Dest::Crosstalk { left: true, front: true },
        XTLK_FRONT_RIGHT => Dest::Crosstalk { left: false, front: true },
        XTLK_BACK_LEFT => Dest::Crosstalk { left: true, front: false },
        XTLK_BACK_RIGHT => Dest::Crosstalk { left: false, front: false },
        I3DL2 => Dest::Reverb,
        FXSEND_FIRST..=FXSEND_LAST => Dest::Send(bin),
        HOST_SUBMIX_FIRST.. => Dest::Send(bin),
        _ => Dest::Dropped,
    }
}

/// The voice channel (0 left, 1 right of the rendered stereo frame) that mix
/// bin pair `index` carries for a voice with `channels` channels.
pub fn channel_of(index: usize, channels: usize) -> usize {
    if channels <= 1 { 0 } else { index % channels.min(2) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bins_fold_to_stereo() {
        assert_eq!(dest(0), Dest::Out { left: 1.0, right: 0.0 });
        assert_eq!(dest(1), Dest::Out { left: 0.0, right: 1.0 });
        assert_eq!(dest(4), Dest::Out { left: SURROUND_GAIN, right: 0.0 });
        assert_eq!(dest(5), Dest::Out { left: 0.0, right: SURROUND_GAIN });
        assert_eq!(dest(2), Dest::Out { left: CENTER_GAIN, right: CENTER_GAIN });
        assert_eq!(dest(3), Dest::Dropped);
        assert_eq!(dest(8), Dest::Crosstalk { left: true, front: false });
        assert_eq!(dest(10), Dest::Reverb);
        assert_eq!(dest(0x17), Dest::Send(0x17));
        assert_eq!(dest(SUBMIX), Dest::Dropped);
        assert_eq!(dest(HOST_SUBMIX_FIRST + 3), Dest::Send(HOST_SUBMIX_FIRST + 3));
        assert_eq!((channel_of(3, 1), channel_of(3, 2), channel_of(5, 6)), (0, 1, 1));
    }
}
