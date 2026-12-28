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

use super::picture::Orientation;
use super::vision::{Tracker, video_settings};
use super::{class, describe, string_symbol};
use crate::Result;
use crate::queue::Queue;

const READER_COMPLETED: isize = 2;

pub(super) fn run(path: &Path, queue: &Queue) -> Result<()> {
    let path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| "The video path contains a zero byte.")?;
    let video_type = string_symbol(c"AVMediaTypeVideo").ok_or("Video input is unavailable.")?;
    let settings = video_settings();
    // SAFETY: all AVFoundation objects stay on this worker. The file-system
    // path is NUL-terminated and supports non-UTF-8 paths.
    let (reader, output, orientation) = unsafe {
        let url = NSURL::fileURLWithFileSystemRepresentation_isDirectory_relativeToURL(
            NonNull::new(path.as_ptr().cast_mut()).expect("CString has storage"),
            false,
            None,
        );
        let options: *const AnyObject = std::ptr::null();
        let asset: Retained<AnyObject> = msg_send![
            class(c"AVURLAsset"), URLAssetWithURL: &*url, options: options
        ];
        let tracks: Retained<NSArray<AnyObject>> =
            msg_send![&*asset, tracksWithMediaType: video_type];
        let track = tracks
            .firstObject()
            .ok_or("The file has no readable video track.")?;
        let transform: CGAffineTransform = msg_send![&*track, preferredTransform];
        let orientation = Orientation::from_transform(transform)?;

        let reader: Allocated<AnyObject> = msg_send![class(c"AVAssetReader"), alloc];
        let reader: std::result::Result<Retained<AnyObject>, Retained<NSError>> =
            msg_send![reader, initWithAsset: &*asset, error: _];
        let reader = reader.map_err(|error| {
            format!(
                "The file could not be opened for video reading. {}",
                describe(Some(&error), "")
            )
        })?;
        let output: Allocated<AnyObject> = msg_send![class(c"AVAssetReaderTrackOutput"), alloc];
        let output: Retained<AnyObject> =
            msg_send![output, initWithTrack: &*track, outputSettings: &*settings];
        let () = msg_send![&*output, setAlwaysCopiesSampleData: Bool::NO];
        let can_add: Bool = msg_send![&*reader, canAddOutput: &*output];
        if !can_add.as_bool() {
            return Err("The file's video format cannot be decoded.".into());
        }
        let () = msg_send![&*reader, addOutput: &*output];
        (reader, output, orientation)
    };
    let mut tracker = Tracker::new(orientation)?;
    // SAFETY: the reader is configured, and no other thread uses it.
    let started: Bool = unsafe { msg_send![&*reader, startReading] };
    if !started.as_bool() {
        return Err(reader_error(&reader, "The video reader could not start."));
    }
    let result = read_samples(&reader, &output, &mut tracker, queue);
    // SAFETY: the read loop has stopped using the reader. A completed
    // reader ignores cancelReading.
    unsafe {
        let () = msg_send![&*reader, cancelReading];
    }
    result
}

fn read_samples(
    reader: &AnyObject,
    output: &AnyObject,
    tracker: &mut Tracker,
    queue: &Queue,
) -> Result<()> {
    while !queue.closed() {
        let next = autoreleasepool(|_| -> Result<Option<_>> {
            // SAFETY: AVAssetReaderTrackOutput returns nil or a retained
            // CMSampleBuffer. CFRetained consumes that +1 retain.
            let buffer: *mut CMSampleBuffer = unsafe { msg_send![output, copyNextSampleBuffer] };
            let Some(buffer) = NonNull::new(buffer) else {
                return Ok(None);
            };
            let buffer = unsafe { CFRetained::from_raw(buffer) };
            tracker.track(&buffer).map(Some)
        })?;
        let Some(next) = next else {
            // SAFETY: this is the current state of AVAssetReader.
            let status: isize = unsafe { msg_send![reader, status] };
            return if status == READER_COMPLETED {
                Ok(())
            } else {
                Err(reader_error(
                    reader,
                    "The video ended before it could be read.",
                ))
            };
        };
        if !queue.send(next) {
            break;
        }
    }
    Ok(())
}

fn reader_error(reader: &AnyObject, message: &str) -> String {
    // SAFETY: AVAssetReader's error is an NSError or nil.
    let error: Option<Retained<NSError>> = unsafe { msg_send![reader, error] };
    describe(error.as_deref(), message)
}
