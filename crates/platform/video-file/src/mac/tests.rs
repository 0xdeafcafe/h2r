use std::f32::consts::TAU;

use objc2::encode::{Encode, Encoding};

use objc2_core_foundation::CFString;
use objc2_core_media::{
    CMAudioFormatDescriptionGetStreamBasicDescription, CMFormatDescription,
    CMVideoFormatDescriptionGetCleanAperture, kCMFormatDescriptionColorPrimaries_ITU_R_709_2,
    kCMFormatDescriptionExtension_ColorPrimaries, kCMFormatDescriptionExtension_TransferFunction,
    kCMFormatDescriptionExtension_YCbCrMatrix, kCMFormatDescriptionTransferFunction_ITU_R_709_2,
    kCMFormatDescriptionYCbCrMatrix_ITU_R_709_2,
};
use objc2_core_video::{CVPixelBufferGetHeight, CVPixelBufferGetWidth};
use objc2_foundation::NSArray;

use super::*;
use crate::{Encoder, Quality};

#[link(name = "AVFAudio", kind = "framework")]
unsafe extern "C" {
    static AVLinearPCMBitDepthKey: &'static NSString;
    static AVLinearPCMIsFloatKey: &'static NSString;
    static AVLinearPCMIsNonInterleaved: &'static NSString;
}

fn settings(width: u32, height: u32, fps: u32, pixels: Pixels) -> Settings {
    Settings {
        width,
        height,
        fps,
        pixels,
        quality: Quality::Best,
        codec: Codec::H264,
        sound: true,
    }
}

/// Draw saturated non-symmetric colours and a stripe moving from left to right.
fn picture(settings: Settings, frame: u32, frames: u32, pixels: &mut [u8]) {
    let (width, height) = (settings.width as usize, settings.height as usize);
    let colours = |red, green, blue| match settings.pixels {
        Pixels::Rgba => [red, green, blue, 255],
        Pixels::Bgra => [blue, green, red, 255],
    };
    let mut row = vec![0; width * 4];
    let mut background = row.clone();
    for pixel in background.as_chunks_mut::<4>().0 {
        *pixel = colours(30, 65, 165);
    }
    let left = (width / 8) * (1 + 6 * frame as usize / frames as usize);
    let right = (left + width / 8).min(width);
    for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *pixel = if (left..right).contains(&x) {
            colours(220, 40, 35)
        } else {
            colours(30, 65, 165)
        };
    }
    for (y, line) in pixels.chunks_exact_mut(width * 4).enumerate() {
        if y >= height / 3 && y < height * 2 / 3 {
            line.copy_from_slice(&row);
        } else {
            line.copy_from_slice(&background);
        }
    }
}

fn encode(path: &Path, settings: Settings, seconds: u32) -> Result<()> {
    let frames = settings.fps * seconds;
    let mut encoder = Encoder::open(path, settings, Stop::default())?;
    let mut pixels = vec![0; (settings.width * settings.height * 4) as usize];
    let samples_per_frame = settings.samples_per_frame();
    let mut audio = vec![[0.0; 2]; samples_per_frame];
    let mut elapsed = Duration::ZERO;
    for frame in 0..frames {
        picture(settings, frame, frames, &mut pixels);
        for (i, sample) in audio.iter_mut().enumerate() {
            let time = (frame as usize * samples_per_frame + i) as f32 / SAMPLE_RATE as f32;
            *sample = if (0.25..seconds as f32 - 0.25).contains(&time) {
                [
                    (time * 440.0 * TAU).sin() * 0.3,
                    (time * 660.0 * TAU).sin() * 0.15,
                ]
            } else {
                [0.0, 0.0]
            };
        }
        let start = Instant::now();
        encoder.push(&pixels, &audio)?;
        elapsed += start.elapsed();
    }
    assert!(!path.exists());
    let start = Instant::now();
    let bytes = encoder.finish()?;
    elapsed += start.elapsed();
    assert_eq!(path.metadata()?.len(), bytes);
    eprintln!(
        "{}×{} {:?} at {} fps: {:.1} encode fps ({:.3} s for {frames} frames, {bytes} bytes)",
        settings.width,
        settings.height,
        settings.codec,
        settings.fps,
        f64::from(frames) / elapsed.as_secs_f64(),
        elapsed.as_secs_f64()
    );
    Ok(())
}

#[test]
fn avfoundation_round_trip_wide_and_tall() -> Result<()> {
    let out = tempfile::tempdir()?;
    for (i, settings) in [
        settings(1280, 720, 30, Pixels::Rgba),
        settings(720, 1280, 60, Pixels::Bgra),
        settings(1920, 1080, 60, Pixels::Bgra),
        settings(1080, 1920, 30, Pixels::Rgba),
    ]
    .into_iter()
    .enumerate()
    {
        let path = out.path().join(format!("roundtrip-{i}.mp4"));
        encode(&path, settings, 2)?;
        check(&path, settings, 2)?;
    }
    Ok(())
}

#[test]
fn avfoundation_one_minute_lands_within_a_frame() -> Result<()> {
    let out = tempfile::tempdir()?;
    let path = out.path().join("minute.mp4");
    let settings = settings(63, 47, 30, Pixels::Bgra);
    encode(&path, settings, 60)?;
    check(&path, settings, 60)
}

#[test]
fn stop_and_destination_race_leave_only_the_original_file() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("original.mp4");
    let settings = Settings {
        sound: false,
        ..settings(64, 64, 30, Pixels::Bgra)
    };
    let pixels = vec![127; 64 * 64 * 4];

    let stop = Stop::default();
    let mut encoder = Encoder::open(&path, settings, stop.clone())?;
    encoder.push(&pixels, &[])?;
    assert!(!path.exists());
    assert!(stop.request());
    assert!(encoder.finish().is_err());
    assert_eq!(dir.path().read_dir()?.count(), 0);

    let mut encoder = Encoder::open(&path, settings, Stop::default())?;
    encoder.push(&pixels, &[])?;
    std::fs::write(&path, b"original")?;
    assert!(encoder.finish().is_err());
    assert_eq!(std::fs::read(path)?, b"original");
    assert_eq!(dir.path().read_dir()?.count(), 1);
    Ok(())
}

#[test]
fn encode_throughput() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (i, settings) in [
        settings(1920, 1080, 60, Pixels::Rgba),
        settings(3840, 2160, 60, Pixels::Rgba),
        Settings {
            codec: Codec::Hevc,
            ..settings(3840, 2160, 60, Pixels::Rgba)
        },
    ]
    .into_iter()
    .enumerate()
    {
        let path = dir.path().join(format!("throughput-{i}.mp4"));
        encode(&path, settings, 2)?;
        if settings.codec == Codec::Hevc {
            check_format(&path, settings)?;
        }
    }
    Ok(())
}

fn check_format(path: &Path, settings: Settings) -> Result<()> {
    let avc = u32::from_be_bytes(*b"avc1");
    let hevc = u32::from_be_bytes(*b"hvc1");
    // SAFETY: these are typed AVFoundation constants and the function
    // provides retained samples on the calling thread.
    unsafe {
        read_track(path, AVMediaTypeVideo, None, |sample| {
            let format = sample
                .format_description()
                .context("Missing encoded video format")?;
            assert_eq!(
                format.media_sub_type(),
                if settings.codec == Codec::Hevc {
                    hevc
                } else {
                    avc
                }
            );
            colour(&format)?;
            let (width, height) = settings.encoded_size();
            let aperture = CMVideoFormatDescriptionGetCleanAperture(&format, true);
            assert_eq!(aperture.size.width, f64::from(width));
            assert_eq!(aperture.size.height, f64::from(height));
            Ok(false)
        })?;
        read_track(path, AVMediaTypeAudio, None, |sample| {
            let format = sample
                .format_description()
                .context("Missing encoded audio format")?;
            let pcm = CMAudioFormatDescriptionGetStreamBasicDescription(&format)
                .as_ref()
                .context("Missing AAC audio stream format")?;
            assert_eq!(pcm.mFormatID, kAudioFormatMPEG4AAC);
            assert_eq!(pcm.mSampleRate, f64::from(SAMPLE_RATE));
            assert_eq!(pcm.mChannelsPerFrame, 2);
            Ok(false)
        })?;
    }
    Ok(())
}

fn check(path: &Path, settings: Settings, seconds: u32) -> Result<()> {
    check_format(path, settings)?;
    let interval = 1.0 / f64::from(settings.fps);
    let frame_count = seconds * settings.fps;
    let mut count = 0;
    let (width, height) = settings.encoded_size();
    let mut audio_end = 0.0;
    let mut first_tone = None;
    let mut last_tone = None;
    let video_end = autoreleasepool(|_| -> Result<f64> {
        // SAFETY: AVAssetReader supplies samples with the requested packed
        // layouts, checked below before accessing decoded memory.
        unsafe {
            let bgra = Dict::from_slices::<NSString>(
                &[kCVPixelBufferPixelFormatTypeKey.as_ref()],
                &[&*NSNumber::new_u32(kCVPixelFormatType_32BGRA)],
            );
            let video_end = read_track(path, AVMediaTypeVideo, Some(&bgra), |sample| {
                let time = sample.presentation_time_stamp().seconds();
                assert!((time - f64::from(count) * interval).abs() < 0.001);
                let pixel = sample.image_buffer().context("Missing decoded picture")?;
                let decoded = (
                    CVPixelBufferGetWidth(&pixel) as u32,
                    CVPixelBufferGetHeight(&pixel) as u32,
                );
                assert!(decoded == (width, height) || decoded == storage_size(settings));
                if count == 0 || count == frame_count - 1 {
                    let step = settings.width / 8;
                    let x = if count == 0 { step } else { step * 6 } + step / 2;
                    let x = x + (decoded.0 - width) / 2;
                    let at = decoded.1 as usize / 2 * CVPixelBufferGetBytesPerRow(&pixel)
                        + x as usize * 4;
                    assert_eq!(
                        CVPixelBufferLockBaseAddress(&pixel, CVPixelBufferLockFlags::ReadOnly),
                        0
                    );
                    assert!(at + 4 <= CVPixelBufferGetDataSize(&pixel));
                    let base = CVPixelBufferGetBaseAddress(&pixel).cast::<u8>();
                    assert!(!base.is_null());
                    let stripe = std::slice::from_raw_parts(base.add(at), 4);
                    let is_red = stripe[2] > 170 && stripe[0] < 70;
                    CVPixelBufferUnlockBaseAddress(&pixel, CVPixelBufferLockFlags::ReadOnly);
                    assert!(is_red, "unexpected moving stripe colour {x}, frame {count}");
                }
                count += 1;
                Ok(true)
            })?;

            let pcm = Dict::from_slices(
                &[
                    AVFormatIDKey,
                    AVLinearPCMBitDepthKey,
                    AVLinearPCMIsFloatKey,
                    AVLinearPCMIsNonInterleaved,
                ],
                &[
                    &*NSNumber::new_u32(kAudioFormatLinearPCM),
                    &*NSNumber::new_u32(32),
                    &*NSNumber::new_bool(true),
                    &*NSNumber::new_bool(false),
                ],
            );
            read_track(path, AVMediaTypeAudio, Some(&pcm), |sample| {
                let time = sample.output_presentation_time_stamp().seconds();
                let duration = sample.output_duration().seconds();
                assert!(
                    (time - audio_end).abs() < interval,
                    "sound has a discontinuity at {time}"
                );
                audio_end = time + duration;
                let data = sample.data_buffer().context("Missing decoded sound")?;
                let frames = sample.num_samples() as usize;
                let mut sound = vec![[0.0_f32; 2]; frames];
                assert_eq!(size_of_val(sound.as_slice()), data.data_length());
                assert_eq!(
                    data.copy_data_bytes(
                        0,
                        data.data_length(),
                        NonNull::from(sound.as_mut_slice()).cast()
                    ),
                    0
                );
                for (i, [left, right]) in sound.into_iter().enumerate() {
                    if left.abs() > 0.15 && right.abs() > 0.07 {
                        let time = time + i as f64 / f64::from(SAMPLE_RATE);
                        first_tone.get_or_insert(time);
                        last_tone = Some(time);
                    }
                }
                Ok(true)
            })?;
            Ok(video_end)
        }
    })?;
    assert_eq!(count, frame_count);
    assert!(
        (video_end - f64::from(seconds)).abs() <= interval,
        "picture ended at {video_end}, sound at {audio_end}, expected {seconds}"
    );
    assert!(
        (audio_end - video_end).abs() <= interval,
        "sound ended at {audio_end}, picture at {video_end}"
    );
    assert!((first_tone.context("No tone heard")? - 0.25).abs() <= interval);
    assert!((last_tone.context("No tone heard")? - (f64::from(seconds) - 0.25)).abs() <= interval);
    Ok(())
}

fn colour(format: &CMFormatDescription) -> Result<()> {
    // SAFETY: these constants are CoreMedia's typed keys and Rec.709 values.
    unsafe {
        for (key, expected) in [
            (
                kCMFormatDescriptionExtension_ColorPrimaries,
                kCMFormatDescriptionColorPrimaries_ITU_R_709_2,
            ),
            (
                kCMFormatDescriptionExtension_TransferFunction,
                kCMFormatDescriptionTransferFunction_ITU_R_709_2,
            ),
            (
                kCMFormatDescriptionExtension_YCbCrMatrix,
                kCMFormatDescriptionYCbCrMatrix_ITU_R_709_2,
            ),
        ] {
            let tag = format.extension(key).context("Missing Rec.709 tag")?;
            assert_eq!(tag.downcast::<CFString>().ok().as_deref(), Some(expected));
        }
    }
    Ok(())
}

// The C ABI of the CMTimeRange returned by AVAssetTrack::timeRange.
#[repr(C)]
struct TrackRange {
    start: CMTime,
    duration: CMTime,
}

// SAFETY: CMTimeRange is exactly two consecutive CMTime values.
unsafe impl Encode for TrackRange {
    const ENCODING: Encoding = Encoding::Struct("?", &[CMTime::ENCODING, CMTime::ENCODING]);
}

fn read_track(
    path: &Path,
    media: &NSString,
    output: Option<&Dict>,
    mut visit: impl FnMut(&CMSampleBuffer) -> Result<bool>,
) -> Result<f64> {
    autoreleasepool(|_| {
        let url = file_url(path)?;
        // SAFETY: the asset and readers are owned by this test thread. The
        // copy selector returns a +1 CMSampleBuffer or null at end of track.
        let end = unsafe {
            let asset: Retained<AnyObject> = msg_send![
                class(c"AVURLAsset"), URLAssetWithURL: &*url, options: null::<AnyObject>()
            ];
            let tracks: Retained<NSArray<AnyObject>> =
                msg_send![&*asset, tracksWithMediaType: media];
            let track = tracks
                .firstObject()
                .context("The saved MP4 is missing a track")?;
            // Use the container timing because decoded frames can omit their duration.
            let range: TrackRange = msg_send![&*track, timeRange];
            let reader: Allocated<AnyObject> = msg_send![class(c"AVAssetReader"), alloc];
            let reader: std::result::Result<Retained<AnyObject>, Retained<NSError>> =
                msg_send![reader, initWithAsset: &*asset, error: _];
            let reader =
                reader.map_err(|error| anyhow::anyhow!("{}", error.localizedDescription()))?;
            let allocation: Allocated<AnyObject> =
                msg_send![class(c"AVAssetReaderTrackOutput"), alloc];
            let output: Retained<AnyObject> = msg_send![
                allocation, initWithTrack: &*track, outputSettings: output
            ];
            let allowed: Bool = msg_send![&*reader, canAddOutput: &*output];
            assert!(allowed.as_bool());
            let () = msg_send![&*reader, addOutput: &*output];
            let started: Bool = msg_send![&*reader, startReading];
            assert!(started.as_bool());
            let mut saw_sample = false;
            loop {
                let visit = autoreleasepool(|_| -> Result<Option<bool>> {
                    let ptr: *mut CMSampleBuffer = msg_send![&*output, copyNextSampleBuffer];
                    let Some(ptr) = NonNull::new(ptr) else {
                        return Ok(None);
                    };
                    let sample = CFRetained::from_raw(ptr);
                    if sample.num_samples() == 0 {
                        return Ok(Some(true));
                    }
                    saw_sample = true;
                    visit(&sample).map(Some)
                })?;
                let Some(visit) = visit else {
                    let status: isize = msg_send![&*reader, status];
                    assert_eq!(
                        status,
                        COMPLETED,
                        "{}",
                        writer_error(&reader, "Could not read the file.")
                    );
                    break;
                };
                if !visit {
                    let () = msg_send![&*reader, cancelReading];
                    break;
                }
            }
            assert!(saw_sample, "The saved track is empty");
            range.start.seconds() + range.duration.seconds()
        };
        Ok(end)
    })
}

#[test]
fn tiny_input_has_its_even_playback_aperture() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("tiny.mp4");
    let settings = Settings {
        sound: false,
        ..settings(1, 7, 30, Pixels::Rgba)
    };
    let mut encoder = Encoder::open(&path, settings, Stop::default())?;
    for _ in 0..3 {
        encoder.push(&[127; 28], &[])?;
    }
    encoder.finish()?;
    // SAFETY: this is the video track's CoreMedia format description.
    unsafe {
        read_track(&path, AVMediaTypeVideo, None, |sample| {
            let format = sample
                .format_description()
                .context("Missing tiny picture format")?;
            let display = CMVideoFormatDescriptionGetCleanAperture(&format, true);
            assert_eq!(display.size.width, 2.0);
            assert_eq!(display.size.height, 8.0);
            Ok(false)
        })
        .map(|_| ())
    }
}
