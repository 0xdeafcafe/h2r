use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr::NonNull;

use objc2::msg_send;
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Bool};
use objc2_core_foundation::{CFRetained, CGAffineTransform};
use objc2_core_media::CMSampleBuffer;
use objc2_foundation::{NSArray, NSError, NSURL};

use crate::Result;
use crate::face::{Event, Queue};

use super::super::picture::Orientation;
use super::super::vision::video_settings;
use super::super::{class, describe, string_symbol};
use super::{audio, vision::Tracker};

pub fn run(path: &Path, queue: &Queue) -> Result<()> {
    let path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| "The video path contains a zero byte.")?;
    // SAFETY: the asset and both reader outputs stay on this worker.
    unsafe {
        let url = NSURL::fileURLWithFileSystemRepresentation_isDirectory_relativeToURL(
            NonNull::new(path.as_ptr().cast_mut()).expect("CString has storage"),
            false,
            None,
        );
        let asset: Retained<AnyObject> = msg_send![
            class(c"AVURLAsset"), URLAssetWithURL: &*url, options: Option::<&AnyObject>::None
        ];
        let video = track(&asset, c"AVMediaTypeVideo")?.ok_or("The file has no video track.")?;
        let audio = track(&asset, c"AVMediaTypeAudio")?;
        let transform: CGAffineTransform = msg_send![&*video, preferredTransform];
        let mut tracker = Tracker::new(Orientation::from_transform(transform)?)?;
        let reader: Allocated<AnyObject> = msg_send![class(c"AVAssetReader"), alloc];
        let reader: std::result::Result<Retained<AnyObject>, Retained<NSError>> =
            msg_send![reader, initWithAsset: &*asset, error: _];
        let reader =
            reader.map_err(|error| describe(Some(&error), "The video could not be opened."))?;
        let picture_out = output(&reader, &video, &video_settings())?;
        let sound_out = audio
            .map(|track| {
                let settings = audio::settings()?;
                output(&reader, &track, &settings)
            })
            .transpose()?;
        let started: Bool = msg_send![&*reader, startReading];
        if !started.as_bool() {
            return Err(reader_error(&reader, "The video reader could not start."));
        }
        let result = read(
            &reader,
            &picture_out,
            sound_out.as_deref(),
            &mut tracker,
            queue,
        );
        let () = msg_send![&*reader, cancelReading];
        result
    }
}

fn track(asset: &AnyObject, media: &std::ffi::CStr) -> Result<Option<Retained<AnyObject>>> {
    let media = string_symbol(media).ok_or("The Mac could not identify the media track.")?;
    // SAFETY: the asset owns the AVAssetTrack objects.
    let tracks: Retained<NSArray<AnyObject>> =
        unsafe { msg_send![asset, tracksWithMediaType: media] };
    Ok(tracks.firstObject())
}

fn output(
    reader: &AnyObject,
    track: &AnyObject,
    config: &AnyObject,
) -> Result<Retained<AnyObject>> {
    // SAFETY: the track and settings belong to this sample reader.
    unsafe {
        let output: Allocated<AnyObject> = msg_send![class(c"AVAssetReaderTrackOutput"), alloc];
        let output: Retained<AnyObject> =
            msg_send![output, initWithTrack: track, outputSettings: config];
        let () = msg_send![&*output, setAlwaysCopiesSampleData: Bool::NO];
        let can_add: Bool = msg_send![reader, canAddOutput: &*output];
        if !can_add.as_bool() {
            return Err("The file's audio or picture format cannot be decoded.".into());
        }
        let () = msg_send![reader, addOutput: &*output];
        Ok(output)
    }
}

fn sample(output: &AnyObject) -> Option<CFRetained<CMSampleBuffer>> {
    // SAFETY: copyNextSampleBuffer gives one retain or nil.
    let buffer: *mut CMSampleBuffer = unsafe { msg_send![output, copyNextSampleBuffer] };
    NonNull::new(buffer).map(|p| unsafe { CFRetained::from_raw(p) })
}

fn read(
    reader: &AnyObject,
    picture_out: &AnyObject,
    sound_out: Option<&AnyObject>,
    tracker: &mut Tracker,
    queue: &Queue,
) -> Result<()> {
    let mut picture = sample(picture_out);
    let mut sound = sound_out.and_then(sample);
    while !queue.closed() {
        let event = autoreleasepool(|_| -> Result<Option<Event>> {
            let read_sound = match (&picture, &sound) {
                (Some(picture), Some(sound)) => {
                    // SAFETY: these buffers came from the same asset reader.
                    unsafe {
                        sound.presentation_time_stamp().seconds()
                            <= picture.presentation_time_stamp().seconds()
                    }
                }
                (None, Some(_)) => true,
                _ => false,
            };
            if read_sound {
                let event = audio::read(sound.as_deref().expect("pending audio")).map(Event::Audio);
                sound = sound_out.and_then(sample);
                event.map(Some)
            } else if let Some(buffer) = picture.take() {
                let event = tracker.read(&buffer);
                picture = sample(picture_out);
                event.map(Some)
            } else {
                Ok(None)
            }
        })?;
        let Some(event) = event else {
            // SAFETY: the AVAssetReader stays on this thread.
            let status: isize = unsafe { msg_send![reader, status] };
            return if status == 2 {
                Ok(())
            } else {
                Err(reader_error(
                    reader,
                    "The video ended before it could be read.",
                ))
            };
        };
        if !queue.publish(event) {
            break;
        }
    }
    Ok(())
}

fn reader_error(reader: &AnyObject, otherwise: &str) -> String {
    // SAFETY: AVAssetReader.error returns NSError or nil.
    let error: Option<Retained<NSError>> = unsafe { msg_send![reader, error] };
    describe(error.as_deref(), otherwise)
}
