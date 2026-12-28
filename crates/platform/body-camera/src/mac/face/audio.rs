use std::ffi::c_void;
use std::ptr::NonNull;

use mocap::face::Audio;
use objc2_core_media::{CMFormatDescription, CMSampleBuffer};
use objc2_foundation::{NSDictionary, NSNumber, NSString};

use crate::Result;

use super::super::string_symbol;

const LINEAR_PCM: u32 = u32::from_be_bytes(*b"lpcm");

pub fn settings() -> Result<objc2::rc::Retained<NSDictionary<NSString, NSNumber>>> {
    let names = [
        c"AVFormatIDKey",
        c"AVSampleRateKey",
        c"AVNumberOfChannelsKey",
        c"AVLinearPCMBitDepthKey",
        c"AVLinearPCMIsFloatKey",
        c"AVLinearPCMIsBigEndianKey",
        c"AVLinearPCMIsNonInterleaved",
    ];
    let keys = names.map(string_symbol);
    let [
        Some(format),
        Some(rate),
        Some(channels),
        Some(depth),
        Some(float),
        Some(big),
        Some(planar),
    ] = keys
    else {
        return Err("The Mac did not provide the PCM recording settings.".into());
    };
    let values = [LINEAR_PCM, 48_000, 1, 16, 0, 0, 0].map(NSNumber::numberWithUnsignedInt);
    Ok(NSDictionary::from_slices(
        &[format, rate, channels, depth, float, big, planar],
        &values.each_ref().map(|value| &**value),
    ))
}

/// AudioStreamBasicDescription from CoreAudioTypes.
#[repr(C)]
struct Description {
    rate: f64,
    format: u32,
    flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels: u32,
    bits_per_channel: u32,
    reserved: u32,
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMAudioFormatDescriptionGetStreamBasicDescription(
        description: &CMFormatDescription,
    ) -> *const Description;
}

pub fn read(sample: &CMSampleBuffer) -> Result<Audio> {
    // SAFETY: this is an audio sample from an output configured for linear PCM.
    unsafe {
        let time = sample.presentation_time_stamp().seconds();
        let description = sample
            .format_description()
            .ok_or("The voice has no format.")?;
        let description = CMAudioFormatDescriptionGetStreamBasicDescription(&description)
            .as_ref()
            .ok_or("The voice is not PCM.")?;
        let rate = description.rate;
        const FLOAT_OR_BIG_ENDIAN: u32 = 1 | 2;
        const SIGNED_INTEGER: u32 = 4;
        if !time.is_finite()
            || !(1.0..=192_000.0).contains(&rate)
            || description.format != LINEAR_PCM
            || description.flags & (FLOAT_OR_BIG_ENDIAN | SIGNED_INTEGER) != SIGNED_INTEGER
            || description.channels != 1
            || description.bits_per_channel != 16
            || description.bytes_per_frame != 2
        {
            return Err("The voice needs timestamped 16-bit mono PCM.".into());
        }
        let count = usize::try_from(sample.num_samples())
            .map_err(|_| "The voice sample count is invalid.")?;
        let mut pcm = vec![0i16; count];
        if count > 0 {
            let buffer = sample.data_buffer().ok_or("The voice has no samples.")?;
            let bytes = std::mem::size_of_val(pcm.as_slice());
            if buffer.data_length() != bytes {
                return Err("The voice sample size does not match the PCM format.".into());
            }
            let ptr = NonNull::new(pcm.as_mut_ptr().cast::<c_void>()).expect("non-empty PCM");
            if buffer.copy_data_bytes(0, bytes, ptr) != 0 {
                return Err("The voice samples could not be copied.".into());
            }
        }
        Ok(Audio {
            time,
            rate: rate.round() as u32,
            pcm,
        })
    }
}
