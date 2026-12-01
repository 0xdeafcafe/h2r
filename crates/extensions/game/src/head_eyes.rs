//! The eye stream: the presented frame as Annex-B H.264 for a headset's
//! page (docs/extensions/game/vr-head-look.md, "The eye stream").
//!
//! [`crate::frame_writer`]'s readback is the tap: at each sealed frame
//! whose present a `/eyes` client waits on ([`wants`], the pose
//! server's client count), the same readback that serves a capture and
//! `H2_BOOT_GFX` hands the presented frame here too ([`frame`]), and
//! the encoder turns its RGBA rows into H.264. Encoded bytes collect
//! in a ring ([`drain`]) capped at [`CAP`], oldest dropped first, and
//! [`crate::head_pose_server`] writes the ring out as HTTP chunks.
//!
//! The ring, the client count and the Annex-B conversion are plain
//! code on every platform. The encoder is macOS VideoToolbox behind
//! the `head-eyes` feature (on with `gpu`); without it [`frame`] is a
//! no-op, [`available`] is false, and the route answers 501.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// The answer a readback carries for one presented frame: its size and
/// the tightly packed RGBA8 rows, top row first (the shape of
/// `native_render::ReadbackResult`, spelled here so this module
/// compiles without the renderer).
pub type ReadbackResult = Result<((u32, u32), Vec<u8>), String>;

/// One encoded frame in the ring: the entry's place in the stream, and
/// its Annex-B bytes. `seq` counts pushes, so a client can note the
/// entries a full ring dropped before it connected.
#[derive(Debug)]
pub struct Entry {
    pub seq: u64,
    pub bytes: Vec<u8>,
}

/// The ring's ceiling, in encoded bytes. A client slower than the
/// encoder loses the front: a live stream is worth fresh over whole.
const CAP: usize = 8 * 1024 * 1024;

/// The ring, and how many encoded bytes it holds.
#[derive(Default)]
struct Ring {
    queue: VecDeque<Entry>,
    bytes: usize,
}

static RING: Mutex<Ring> = Mutex::new(Ring {
    queue: VecDeque::new(),
    bytes: 0,
});
static RING_ADDED: Condvar = Condvar::new();
/// The next entry's `seq`.
static SEQ: AtomicU64 = AtomicU64::new(1);
/// The `/eyes` connections on the stream.
static CLIENTS: AtomicUsize = AtomicUsize::new(0);
/// The encoder failed to start and will not retry.
static BROKEN: AtomicBool = AtomicBool::new(false);

/// Counts one `/eyes` connection in; [`wants`] turns true.
pub fn attach() {
    CLIENTS.fetch_add(1, Ordering::Relaxed);
}

/// Counts one `/eyes` connection out; stops at zero, so an extra
/// detach for a connection that never attached does not go negative.
pub fn detach() {
    let _ = CLIENTS.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
}

/// A client is on the stream. The frame writer asks this of every
/// sealed frame: one relaxed load when the stream is off.
pub fn wants() -> bool {
    CLIENTS.load(Ordering::Relaxed) > 0
}

/// This build encodes: false without the macOS encoder, and false on
/// macOS once it failed to start.
pub fn available() -> bool {
    !BROKEN.load(Ordering::Relaxed) && encoder::available()
}

/// One presented frame, from the frame writer's readback closure on
/// the render thread. A frame nobody waits on stops here; a failed
/// readback is dropped.
pub fn frame(result: &ReadbackResult) {
    if !wants() {
        return;
    }
    let Ok((size, rgba)) = result else {
        return;
    };
    encoder::encode(*size, rgba);
}

/// Pushes one entry onto the ring (the encoder's callback thread),
/// evicting from the front while the ring is past [`CAP`]. Empty bytes
/// are refused: an empty entry would read as the chunked stream's end.
fn push(bytes: Vec<u8>) {
    if bytes.is_empty() {
        return;
    }
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let mut ring = RING.lock().unwrap_or_else(|e| e.into_inner());
    ring.bytes += bytes.len();
    ring.queue.push_back(Entry { seq, bytes });
    while ring.bytes > CAP
        && let Some(front) = ring.queue.pop_front()
    {
        ring.bytes -= front.bytes.len();
    }
    drop(ring);
    RING_ADDED.notify_one();
}

/// Waits up to `timeout` for entries and takes everything queued. An
/// empty Vec is a quiet stream, not an end: the caller polls on.
pub fn drain(timeout: Duration) -> Vec<Entry> {
    let deadline = Instant::now() + timeout;
    let mut ring = RING.lock().unwrap_or_else(|e| e.into_inner());
    while ring.queue.is_empty() {
        let Some(wait) = deadline.checked_duration_since(Instant::now()) else {
            return Vec::new();
        };
        if wait.is_zero() {
            return Vec::new();
        }
        ring = RING_ADDED
            .wait_timeout(ring, wait)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
    ring.bytes = 0;
    ring.queue.drain(..).collect()
}

/// The long form of the H.264 start code.
const START_CODE: [u8; 4] = [0, 0, 0, 1];

/// The parameter sets a stream opens with: each NAL behind its own
/// start code, the sequence sets then the picture ones. A decoder
/// reads exactly these before the first slice.
fn parameter_sets(sps: &[&[u8]], pps: &[&[u8]]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for nal in sps.iter().chain(pps) {
        bytes.extend_from_slice(&START_CODE);
        bytes.extend_from_slice(nal);
    }
    bytes
}

/// One AVCC body, the length-prefixed NALs VideoToolbox hands over, as
/// Annex-B: each `[u32 BE length][nal]` becomes `[00 00 00 01][nal]`.
/// Trailing bytes shorter than a length field are dropped, and a
/// length that names more than the buffer holds ends the walk there.
fn annexb(avcc: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(avcc.len());
    let mut rest = avcc;
    while rest.len() >= 4 {
        let length = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        let Some(nal) = rest.get(4..4 + length) else {
            break;
        };
        bytes.extend_from_slice(&START_CODE);
        bytes.extend_from_slice(nal);
        rest = &rest[4 + length..];
    }
    bytes
}

/// The encoder behind [`frame`] and [`available`].
#[cfg(all(feature = "head-eyes", target_os = "macos"))]
mod encoder {
    use std::ffi::{c_char, c_void};
    use std::ptr::{null, null_mut, NonNull};
    use std::slice;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFString, CFRetained, CFType};
    use objc2_core_media::{
        kCMTimeZero, kCMVideoCodecType_H264, kCMSampleAttachmentKey_NotSync, CMBlockBuffer,
        CMFormatDescription, CMGetAttachment, CMSampleBuffer, CMTime,
        CMVideoFormatDescriptionGetH264ParameterSetAtIndex,
    };
    use objc2_core_video::{
        kCVPixelFormatType_32BGRA, kCVReturnSuccess, CVPixelBuffer, CVPixelBufferCreate,
        CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferLockBaseAddress,
        CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    };
    use objc2_video_toolbox::{
        kVTCompressionPropertyKey_AllowFrameReordering, kVTCompressionPropertyKey_AverageBitRate,
        kVTCompressionPropertyKey_MaxKeyFrameInterval, kVTCompressionPropertyKey_ProfileLevel,
        kVTCompressionPropertyKey_RealTime, kVTEncodeFrameOptionKey_ForceKeyFrame,
        kVTProfileLevel_H264_High_AutoLevel, VTEncodeInfoFlags, VTCompressionSession,
        VTSessionSetProperty,
    };

    use super::{annexb, parameter_sets, push};

    /// The session behind a live encode, and the size and frame count
    /// it was made for. A frame of a different size replaces it, the
    /// new session's first frame forced to a key frame.
    struct Encoder {
        session: Option<Session>,
        size: (u32, u32),
        /// The frames this session has encoded: its presentation
        /// clock.
        frames: u64,
        /// The session's next frame forces a key frame.
        force_key: bool,
    }

    static ENCODER: Mutex<Encoder> = Mutex::new(Encoder {
        session: None,
        size: (0, 0),
        frames: 0,
        force_key: false,
    });

    /// The format description the last pushed frame came from, as a
    /// pointer: parameter sets ride the frames whose description
    /// differs from the last one's, and the key frames.
    static LAST_FORMAT: AtomicUsize = AtomicUsize::new(0);

    /// A VideoToolbox call's status: zero is success.
    type Status = i32;

    /// The retained compression session. A `VTCompressionSession` is a
    /// CF object, fine to carry across threads, and every Rust-side
    /// call holds [`ENCODER`]'s mutex; the output callback reads only
    /// this module's own statics.
    #[derive(Clone)]
    struct Session(CFRetained<VTCompressionSession>);
    unsafe impl Send for Session {}
    unsafe impl Sync for Session {}

    impl Drop for Session {
        fn drop(&mut self) {
            // SAFETY: the create docs' teardown: invalidate, then the
            // release the field's own drop makes.
            unsafe { self.0.invalidate() };
        }
    }

    impl Session {
        /// Makes the session: real-time, high profile, 20 Mbps
        /// average, a key frame every 90, no frame reordering. Any
        /// failure is the encoder gone for good ([`super::BROKEN`]).
        fn new(width: usize, height: usize) -> Result<Self, Status> {
            let mut raw: *mut VTCompressionSession = null_mut();
            // SAFETY: the out pointer is this call's own, the callback
            // a plain function, the refcon unused.
            let status = unsafe {
                VTCompressionSession::create(
                    None,
                    width as i32,
                    height as i32,
                    kCMVideoCodecType_H264,
                    None,
                    None,
                    None,
                    Some(encoded),
                    null_mut(),
                    NonNull::from(&mut raw),
                )
            };
            if status != 0 {
                return Err(status);
            }
            let Some(raw) = NonNull::new(raw) else {
                return Err(0);
            };
            // SAFETY: the create handed the retained session over;
            // this call takes that ownership.
            let session = unsafe { CFRetained::from_raw(raw) };
            // SAFETY: a live session the call only reads.
            let status = unsafe { session.prepare_to_encode_frames() };
            if status != 0 {
                return Err(status);
            }
            let rate = CFNumber::new_i32(20_000_000);
            let interval = CFNumber::new_i32(90);
            // SAFETY: the keys and the profile-level string are
            // VideoToolbox's own globals, read for what they are.
            let properties: [(&CFString, &CFType); 5] = [
                (
                    unsafe { kVTCompressionPropertyKey_RealTime },
                    CFBoolean::new(true).as_ref(),
                ),
                (
                    unsafe { kVTCompressionPropertyKey_ProfileLevel },
                    unsafe { kVTProfileLevel_H264_High_AutoLevel }.as_ref(),
                ),
                (unsafe { kVTCompressionPropertyKey_AverageBitRate }, rate.as_ref()),
                (
                    unsafe { kVTCompressionPropertyKey_MaxKeyFrameInterval },
                    interval.as_ref(),
                ),
                (
                    unsafe { kVTCompressionPropertyKey_AllowFrameReordering },
                    CFBoolean::new(false).as_ref(),
                ),
            ];
            for (key, value) in properties {
                // SAFETY: the session is live, the key a VideoToolbox
                // property key, the value the CF object it asks for.
                if unsafe { VTSessionSetProperty(&session, key, Some(value)) } != 0 {
                    eprintln!("head eyes: the encoder refused {key}");
                }
            }
            Ok(Self(session))
        }

        /// Copies the RGBA rows into a BGRA pixel buffer (the colours
        /// swapped in the same pass) and hands the buffer to the
        /// session. A copy or encode failure drops the frame; the
        /// stream takes the next one.
        fn encode_frame(
            &self,
            width: usize,
            height: usize,
            rgba: &[u8],
            frames: u64,
            force_key: bool,
        ) {
            let mut raw: *mut CVPixelBuffer = null_mut();
            // SAFETY: the out pointer is this call's own.
            if unsafe {
                CVPixelBufferCreate(
                    None,
                    width,
                    height,
                    kCVPixelFormatType_32BGRA,
                    None,
                    NonNull::from(&mut raw),
                )
            } != kCVReturnSuccess
            {
                return;
            }
            let Some(raw) = NonNull::new(raw) else {
                return;
            };
            // SAFETY: the create handed the retained buffer over; this
            // call takes that ownership.
            let buffer = unsafe { CFRetained::from_raw(raw) };
            // SAFETY: a live pixel buffer this call locks.
            if unsafe { CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags::empty()) }
                != kCVReturnSuccess
            {
                return;
            }
            copy_bgra(&buffer, width, height, rgba);
            let force = force_key.then(|| {
                // SAFETY: the key is VideoToolbox's own global, read
                // for what it is.
                CFDictionary::<CFType, CFType>::from_slices(
                    &[unsafe { kVTEncodeFrameOptionKey_ForceKeyFrame }.as_ref()],
                    &[CFBoolean::new(true).as_ref()],
                )
            });
            let properties: Option<&CFDictionary> = force.as_deref().map(AsRef::as_ref);
            let mut info = VTEncodeInfoFlags::empty();
            let presentation = unsafe { CMTime::new(frames as i64, 60) };
            // SAFETY: a live session and a locked pixel buffer of the
            // session's own size; the refcon unused.
            let status = unsafe {
                self.0.encode_frame(
                    &buffer,
                    presentation,
                    kCMTimeZero,
                    properties,
                    null_mut(),
                    &mut info,
                )
            };
            // SAFETY: the matching unlock of the lock above.
            unsafe { CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags::empty()) };
            if status != 0 {
                eprintln!("head eyes: encode failed: {status}");
            }
        }
    }

    /// This build encodes, until the first session creation fails.
    pub(super) fn available() -> bool {
        true
    }

    /// Encodes one presented frame. The first frame makes the session
    /// at that frame's size; a later frame of a different size
    /// replaces it, its first frame forced to a key one.
    pub(super) fn encode(size: (u32, u32), rgba: &[u8]) {
        let (width, height) = (size.0 as usize, size.1 as usize);
        if width == 0 || height == 0 || rgba.len() < width * height * 4 {
            return;
        }
        let mut encoder = ENCODER.lock().unwrap_or_else(|e| e.into_inner());
        if encoder.size != size {
            encoder.session = None;
            encoder.size = size;
            encoder.frames = 0;
            encoder.force_key = true;
        }
        if encoder.session.is_none() {
            match Session::new(width, height) {
                Ok(session) => encoder.session = Some(session),
                Err(status) => {
                    super::BROKEN.store(true, Ordering::Relaxed);
                    eprintln!("head eyes: no H.264 encoder at {width}x{height}: {status}");
                    return;
                }
            }
        }
        let Some(session) = encoder.session.clone() else {
            return;
        };
        let frames = encoder.frames;
        encoder.frames += 1;
        let force_key = std::mem::take(&mut encoder.force_key);
        session.encode_frame(width, height, rgba, frames, force_key);
    }

    /// Swaps the rows' R and B into a BGRA pixel buffer's (possibly
    /// padded) rows. The caller holds the buffer's lock.
    fn copy_bgra(buffer: &CVPixelBuffer, width: usize, height: usize, rgba: &[u8]) {
        let base = CVPixelBufferGetBaseAddress(buffer).cast::<u8>();
        let stride = CVPixelBufferGetBytesPerRow(buffer);
        if base.is_null() || stride < width * 4 {
            return;
        }
        let row_bytes = width * 4;
        for row in 0..height {
            let src = &rgba[row * row_bytes..][..row_bytes];
            // SAFETY: the row's bytes sit inside the locked buffer,
            // `stride` past the base address at most, and the lock
            // keeps them live for the write.
            let out = unsafe { slice::from_raw_parts_mut(base.add(row * stride), row_bytes) };
            for (pixel, out) in src.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
                out[0] = pixel[2];
                out[1] = pixel[1];
                out[2] = pixel[0];
                out[3] = pixel[3];
            }
        }
    }

    /// The session's output callback, on a VideoToolbox thread: each
    /// encoded sample joins the ring as Annex-B bytes, the parameter
    /// sets ahead of any frame that is a key frame or starts a new
    /// format description, so a client joining mid-stream decodes at
    /// the next one.
    unsafe extern "C-unwind" fn encoded(
        _refcon: *mut c_void,
        _source_frame: *mut c_void,
        status: Status,
        _info: VTEncodeInfoFlags,
        sample: *mut CMSampleBuffer,
    ) {
        if status != 0 {
            return;
        }
        let Some(sample) = (unsafe { sample.as_ref() }) else {
            return;
        };
        // A sync sample (no `NotSync` attachment, or the attachment
        // false) is a key frame.
        let mut key = true;
        let not_sync = unsafe {
            CMGetAttachment(sample, unsafe { kCMSampleAttachmentKey_NotSync }, null_mut())
        };
        if let Some(value) = not_sync {
            // The attachment is a CF object: compare it as one, against
            // the boolean true, through the CF type's own equality.
            let left: &CFType = value.as_ref();
            let truth = CFBoolean::new(true);
            let right: &CFType = truth.as_ref();
            key = left != right;
        }
        if let Some(desc) = (unsafe { sample.format_description() }) {
            let this = std::ptr::from_ref(&*desc) as usize;
            if key || LAST_FORMAT.load(Ordering::Relaxed) != this {
                LAST_FORMAT.store(this, Ordering::Relaxed);
                push(parameter_sets_from(&desc));
            }
        }
        if let Some(block) = (unsafe { sample.data_buffer() }) {
            let mut total = 0usize;
            let mut data: *mut c_char = null_mut();
            // SAFETY: the out pointers are this call's own.
            if unsafe { block.data_pointer(0, null_mut(), &mut total, &mut data) } == 0
                && total > 0
            {
                // SAFETY: the block owns `total` bytes at `data`, live
                // while the block is retained here.
                let bytes = unsafe { slice::from_raw_parts(data.cast::<u8>(), total) };
                push(annexb(bytes));
            }
        }
    }

    /// The format description's parameter sets behind their start
    /// codes: the NALs split by type into the sequence and picture
    /// sets ([`super::parameter_sets`]).
    fn parameter_sets_from(desc: &CMFormatDescription) -> Vec<u8> {
        let mut count = 0usize;
        // SAFETY: the out pointers are this call's own; the C call
        // takes a null set pointer for a count-only read.
        if unsafe {
            CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                desc,
                0,
                null_mut(),
                null_mut(),
                &mut count,
                null_mut(),
            )
        } != 0
            || count == 0
        {
            return Vec::new();
        }
        let mut sps = Vec::new();
        let mut pps = Vec::new();
        for index in 0..count {
            let mut pointer: *const u8 = null();
            let mut size = 0usize;
            // SAFETY: as above.
            if unsafe {
                CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                    desc,
                    index,
                    &mut pointer,
                    &mut size,
                    null_mut(),
                    null_mut(),
                )
            } != 0
            {
                break;
            }
            // SAFETY: the retained description owns the `size` bytes
            // at `pointer` for as long as it lives here.
            let nal = unsafe { slice::from_raw_parts(pointer, size) };
            match nal.first().map(|first| first & 0x1f) {
                Some(7) => sps.push(nal),
                Some(8) => pps.push(nal),
                _ => {}
            }
        }
        parameter_sets(&sps, &pps)
    }
}

/// The encoder's absence: [`frame`] stops at its [`wants`] gate, and
/// the route answers 501 ([`available`]).
#[cfg(not(all(feature = "head-eyes", target_os = "macos")))]
mod encoder {
    pub(super) fn available() -> bool {
        false
    }

    pub(super) fn encode(_size: (u32, u32), _rgba: &[u8]) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::head_pose_server::{chunk, chunk_end};

    #[test]
    fn the_parameter_sets_prefix_each_nal_with_a_start_code() {
        let bytes = parameter_sets(&[&[7, 1, 2, 3], &[7, 9]], &[&[8, 4, 5]]);
        assert_eq!(
            bytes,
            [0, 0, 0, 1, 7, 1, 2, 3, 0, 0, 0, 1, 7, 9, 0, 0, 0, 1, 8, 4, 5]
        );
        assert!(parameter_sets(&[], &[]).is_empty());
    }

    #[test]
    fn annexb_turns_each_length_prefix_into_a_start_code() {
        let avcc = [0, 0, 0, 3, 9, 8, 7, 0, 0, 0, 2, 1, 2];
        assert_eq!(annexb(&avcc), [0, 0, 0, 1, 9, 8, 7, 0, 0, 0, 1, 1, 2]);
    }

    #[test]
    fn annexb_tolerates_short_and_overshooting_trailing_bytes() {
        // Three bytes are too short for a length field: dropped.
        assert_eq!(annexb(&[0, 0, 0, 2, 1, 2, 9]), [0, 0, 0, 1, 1, 2]);
        // A length that names past the end ends the walk there.
        assert!(annexb(&[0, 0, 0, 9, 1, 2, 3]).is_empty());
        assert!(annexb(&[]).is_empty());
    }

    #[test]
    fn a_ring_past_its_cap_drops_its_oldest_entries() {
        let _ = drain(Duration::ZERO);
        push(vec![0u8; 100]);
        let first_seq = SEQ.load(Ordering::Relaxed) - 1;
        push(vec![1u8; CAP]);
        let second_seq = SEQ.load(Ordering::Relaxed) - 1;
        assert_eq!(second_seq, first_seq + 1, "seqs count pushes");
        // The 8 MiB entry pushed the ring past its cap: the first
        // entry is gone.
        let taken = drain(Duration::ZERO);
        assert_eq!(taken.len(), 1, "only the new entry survives");
        assert_eq!(taken[0].seq, second_seq);
        assert_eq!(taken[0].bytes.len(), CAP);
        // One more entry evicts the 8 MiB one in turn.
        push(vec![2u8; 1]);
        let third_seq = SEQ.load(Ordering::Relaxed) - 1;
        let taken = drain(Duration::ZERO);
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].seq, third_seq);
    }

    #[test]
    fn wants_gates_on_the_client_count() {
        assert!(!wants(), "no client counted");
        attach();
        attach();
        assert!(wants());
        detach();
        detach();
        assert!(!wants());
        detach();
        assert!(!wants(), "the count stops at zero");
    }

    #[test]
    fn frame_stops_at_the_gate_and_ignores_a_failed_readback() {
        // No client: nothing reaches the encoder. A zero-sized frame
        // keeps this true even if a parallel test's client lands in
        // between (the encoder refuses it).
        frame(&Err("no frame".to_owned()));
        frame(&Ok(((0, 0), Vec::new())));
    }

    #[test]
    fn a_chunk_frames_its_bytes_and_the_end_terminates_the_stream() {
        assert_eq!(chunk(&[1, 2, 3]), b"3\r\n\x01\x02\x03\r\n");
        assert_eq!(chunk(b"ok"), b"2\r\nok\r\n");
        assert_eq!(chunk_end(), b"0\r\n\r\n");
    }
}
