//! The immersive stream's in-process encoder: a `VTCompressionSession`
//! for HEVC, fed NV12 pictures through `CVPixelBuffer`s from the
//! session's own pool, with the encoded samples framed as Annex-B access
//! units ([`super::hevc_units`]) and handed to a sink from VideoToolbox's
//! output callback (docs/extensions/game/vr-head-look.md, "The immersive
//! encoder"). Plain C FFI to the system frameworks; no crate wraps them.
//!
//! A session that cannot be made, or that fails a frame (the game
//! process's `kVTVideoEncoderMalfunctionErr`,
//! docs/engine/native-render/notes/2026-12-01-vt-poisoned-in-game.md),
//! answers an error and the caller falls back to the ffmpeg sidecar.

#![allow(non_snake_case, non_upper_case_globals, non_camel_case_types)]

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::hevc_units::{self, Colour, Key, Value};

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type OSStatus = i32;
type CMSampleBufferRef = *const c_void;

#[repr(C)]
struct Opaque {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CMTime {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}

/// `kCMTimeFlags_Valid`.
const VALID: u32 = 1;
const INVALID_TIME: CMTime = CMTime { value: 0, timescale: 0, flags: 0, epoch: 0 };

/// `kCMVideoCodecType_HEVC`, 'hvc1'.
const CODEC_HEVC: u32 = 0x6876_6331;
/// `kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange`, '420v': NV12, limited range.
const NV12_VIDEO_RANGE: i32 = 0x3432_3076;
/// `kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange`, 'x420': P010, limited range.
const P010_VIDEO_RANGE: i32 = 0x7834_3230;
/// `kCFNumberSInt64Type` and `kCFNumberSInt32Type`.
const NUMBER_I64: i32 = 4;
const NUMBER_I32: i32 = 3;
/// `kCVAttachmentMode_ShouldPropagate`.
const PROPAGATE: u32 = 1;
/// `kVTEncodeInfo_FrameDropped`.
const FRAME_DROPPED: u32 = 1 << 1;

type OutputCallback = extern "C" fn(*mut c_void, *mut c_void, OSStatus, u32, CMSampleBufferRef);

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: CFTypeRef;
    static kCFBooleanFalse: CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: Opaque;
    static kCFTypeDictionaryValueCallBacks: Opaque;
    fn CFRelease(value: CFTypeRef);
    fn CFRetain(value: CFTypeRef) -> CFTypeRef;
    fn CFNumberCreate(allocator: CFTypeRef, kind: i32, value: *const c_void) -> CFTypeRef;
    fn CFDictionaryCreate(
        allocator: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFTypeRef;
    fn CFDictionaryGetValue(dictionary: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn CFArrayGetCount(array: CFTypeRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CFTypeRef, index: isize) -> CFTypeRef;
    fn CFArrayCreate(allocator: CFTypeRef, values: *const CFTypeRef, count: isize, callbacks: *const c_void) -> CFTypeRef;
    fn CFNumberGetValue(number: CFTypeRef, kind: i32, value: *mut c_void) -> u8;
    static kCFTypeArrayCallBacks: Opaque;
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    static kCVPixelBufferPixelFormatTypeKey: CFStringRef;
    static kCVPixelBufferWidthKey: CFStringRef;
    static kCVPixelBufferHeightKey: CFStringRef;
    static kCVPixelBufferIOSurfacePropertiesKey: CFStringRef;
    static kCVImageBufferColorPrimariesKey: CFStringRef;
    static kCVImageBufferTransferFunctionKey: CFStringRef;
    static kCVImageBufferYCbCrMatrixKey: CFStringRef;
    fn CVPixelBufferPoolCreatePixelBuffer(allocator: CFTypeRef, pool: CFTypeRef, out: *mut CFTypeRef) -> i32;
    fn CVPixelBufferLockBaseAddress(buffer: CFTypeRef, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(buffer: CFTypeRef, flags: u64) -> i32;
    fn CVPixelBufferGetBaseAddressOfPlane(buffer: CFTypeRef, plane: usize) -> *mut u8;
    fn CVPixelBufferGetBytesPerRowOfPlane(buffer: CFTypeRef, plane: usize) -> usize;
    fn CVBufferSetAttachment(buffer: CFTypeRef, key: CFStringRef, value: CFTypeRef, mode: u32);
    fn CVPixelBufferGetIOSurface(buffer: CFTypeRef) -> *mut c_void;
    fn CVPixelBufferGetPixelFormatType(buffer: CFTypeRef) -> u32;
    fn CVPixelBufferGetPlaneCount(buffer: CFTypeRef) -> usize;
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    static kCMFormatDescriptionColorPrimaries_ITU_R_709_2: CFStringRef;
    static kCMFormatDescriptionTransferFunction_sRGB: CFStringRef;
    static kCMFormatDescriptionYCbCrMatrix_ITU_R_709_2: CFStringRef;
    static kCMSampleAttachmentKey_NotSync: CFStringRef;
    fn CMSampleBufferGetFormatDescription(sample: CMSampleBufferRef) -> CFTypeRef;
    fn CMSampleBufferGetDataBuffer(sample: CMSampleBufferRef) -> CFTypeRef;
    fn CMSampleBufferGetSampleAttachmentsArray(sample: CMSampleBufferRef, create: u8) -> CFTypeRef;
    fn CMBlockBufferGetDataLength(buffer: CFTypeRef) -> usize;
    fn CMBlockBufferGetDataPointer(
        buffer: CFTypeRef,
        offset: usize,
        length_at_offset: *mut usize,
        total_length: *mut usize,
        data: *mut *mut u8,
    ) -> OSStatus;
    fn CMBlockBufferCopyDataBytes(buffer: CFTypeRef, offset: usize, length: usize, dest: *mut c_void) -> OSStatus;
    fn CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(
        description: CFTypeRef,
        index: usize,
        set: *mut *const u8,
        size: *mut usize,
        count: *mut usize,
        nal_length: *mut i32,
    ) -> OSStatus;
}

#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" {
    static kVTCompressionPropertyKey_RealTime: CFStringRef;
    static kVTCompressionPropertyKey_AllowFrameReordering: CFStringRef;
    static kVTCompressionPropertyKey_MaxFrameDelayCount: CFStringRef;
    static kVTCompressionPropertyKey_AverageBitRate: CFStringRef;
    static kVTCompressionPropertyKey_ExpectedFrameRate: CFStringRef;
    static kVTCompressionPropertyKey_MaxKeyFrameInterval: CFStringRef;
    static kVTCompressionPropertyKey_ProfileLevel: CFStringRef;
    static kVTCompressionPropertyKey_ColorPrimaries: CFStringRef;
    static kVTCompressionPropertyKey_TransferFunction: CFStringRef;
    static kVTCompressionPropertyKey_YCbCrMatrix: CFStringRef;
    static kVTProfileLevel_HEVC_Main_AutoLevel: CFStringRef;
    static kVTProfileLevel_HEVC_Main10_AutoLevel: CFStringRef;
    static kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder: CFStringRef;
    static kVTVideoEncoderSpecification_EnableLowLatencyRateControl: CFStringRef;
    static kVTEncodeFrameOptionKey_ForceKeyFrame: CFStringRef;
    static kVTCompressionPropertyKey_EnableLTR: CFStringRef;
    static kVTEncodeFrameOptionKey_AcknowledgedLTRTokens: CFStringRef;
    static kVTEncodeFrameOptionKey_ForceLTRRefresh: CFStringRef;
    static kVTSampleAttachmentKey_RequireLTRAcknowledgementToken: CFStringRef;
    fn VTCompressionSessionCreate(
        allocator: CFTypeRef,
        width: i32,
        height: i32,
        codec: u32,
        encoder_specification: CFTypeRef,
        source_attributes: CFTypeRef,
        compressed_allocator: CFTypeRef,
        callback: OutputCallback,
        refcon: *mut c_void,
        session: *mut CFTypeRef,
    ) -> OSStatus;
    fn VTSessionSetProperty(session: CFTypeRef, key: CFStringRef, value: CFTypeRef) -> OSStatus;
    fn VTCompressionSessionPrepareToEncodeFrames(session: CFTypeRef) -> OSStatus;
    fn VTCompressionSessionGetPixelBufferPool(session: CFTypeRef) -> CFTypeRef;
    fn VTCompressionSessionEncodeFrame(
        session: CFTypeRef,
        image: CFTypeRef,
        pts: CMTime,
        duration: CMTime,
        frame_properties: CFTypeRef,
        source_refcon: *mut c_void,
        info_flags: *mut u32,
    ) -> OSStatus;
    fn VTCompressionSessionCompleteFrames(session: CFTypeRef, complete_until: CMTime) -> OSStatus;
    fn VTCompressionSessionInvalidate(session: CFTypeRef);
}

/// Where a session's units go: the Annex-B access unit, and the LTR
/// token VideoToolbox asks to have acknowledged when the unit is a
/// long-term reference (`kVTSampleAttachmentKey_RequireLTRAcknowledgementToken`).
/// A dropped sample delivers None so the matching pose retires in order.
pub type Sink = Box<dyn Fn(Option<Vec<u8>>, Option<i64>) + Send + Sync>;

/// What the output callback needs: where the units go, the first failure
/// it saw, and whether the encoder dropped the frame just submitted.
struct Ctx {
    sink: Sink,
    failed: Mutex<Option<String>>,
    dropped: AtomicBool,
}

impl Ctx {
    fn fail(&self, why: String) {
        self.failed.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(why);
    }
}

/// VideoToolbox's output callback, on its own thread: frame the sample
/// and give it to the sink.
extern "C" fn output(refcon: *mut c_void, _frame: *mut c_void, status: OSStatus, flags: u32, sample: CMSampleBufferRef) {
    // SAFETY: `refcon` is the `Ctx` `Session::new` leaked and frees only
    // after the session is invalidated, which waits out this callback.
    let ctx = unsafe { &*(refcon as *const Ctx) };
    if status != 0 {
        ctx.fail(format!("a frame failed with OSStatus {status}"));
        return;
    }
    // Retire exactly one input even when no compressed bytes follow.
    if flags & FRAME_DROPPED != 0 || sample.is_null() {
        ctx.dropped.store(true, Ordering::Release);
        (ctx.sink)(None, None);
        return;
    }
    match unsafe { unit_of(sample) } {
        Ok(unit) => (ctx.sink)(Some(unit), unsafe { ltr_token_of(sample) }),
        Err(why) => ctx.fail(why),
    }
}

/// The LTR token on a sample, when the encoder made it a long-term
/// reference the receiver is to acknowledge.
unsafe fn ltr_token_of(sample: CMSampleBufferRef) -> Option<i64> {
    unsafe {
        let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, 0);
        if attachments.is_null() || CFArrayGetCount(attachments) == 0 {
            return None;
        }
        let token = CFDictionaryGetValue(
            CFArrayGetValueAtIndex(attachments, 0),
            kVTSampleAttachmentKey_RequireLTRAcknowledgementToken,
        );
        if token.is_null() {
            return None;
        }
        let mut value = 0i64;
        (CFNumberGetValue(token, NUMBER_I64, (&raw mut value).cast()) != 0).then_some(value)
    }
}

/// The Annex-B access unit of an HEVC sample.
unsafe fn unit_of(sample: CMSampleBufferRef) -> Result<Vec<u8>, String> {
    unsafe {
        let block = CMSampleBufferGetDataBuffer(sample);
        if block.is_null() {
            return Err("a sample with no data".to_owned());
        }
        // A sample without the NotSync attachment is a sync (key) one.
        let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, 0);
        let key = attachments.is_null()
            || CFArrayGetCount(attachments) == 0
            || CFDictionaryGetValue(CFArrayGetValueAtIndex(attachments, 0), kCMSampleAttachmentKey_NotSync)
                != kCFBooleanTrue;
        let description = CMSampleBufferGetFormatDescription(sample);
        let mut sets: Vec<&[u8]> = Vec::new();
        let mut nal_length = 4;
        if key && !description.is_null() {
            let mut count = 0usize;
            let mut at = 0usize;
            while at == 0 || at < count {
                let (mut data, mut size) = (ptr::null(), 0usize);
                let status = CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(
                    description,
                    at,
                    &mut data,
                    &mut size,
                    &mut count,
                    &mut nal_length,
                );
                if status != 0 || data.is_null() {
                    return Err(format!("reading parameter set {at}: OSStatus {status}"));
                }
                // The sets live as long as the format description, which
                // the sample (alive for this call) holds.
                sets.push(std::slice::from_raw_parts(data, size));
                at += 1;
            }
        } else if !description.is_null() {
            let (mut data, mut size, mut count) = (ptr::null(), 0usize, 0usize);
            CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(
                description,
                0,
                &mut data,
                &mut size,
                &mut count,
                &mut nal_length,
            );
        }
        with_bytes(block, |bytes| hevc_units::annexb_unit(bytes, nal_length.clamp(1, 4) as usize, &sets, key))?
    }
}

/// `read` over a block buffer's bytes: in place when they are one run of
/// memory, else from a copy.
///
/// # Safety
/// `block` is a live `CMBlockBuffer` nothing writes while `read` runs.
unsafe fn with_bytes<T>(block: CFTypeRef, read: impl FnOnce(&[u8]) -> T) -> Result<T, String> {
    unsafe {
        let length = CMBlockBufferGetDataLength(block);
        let (mut run, mut data) = (0usize, ptr::null_mut::<u8>());
        if length > 0
            && CMBlockBufferGetDataPointer(block, 0, &mut run, ptr::null_mut(), &mut data) == 0
            && !data.is_null()
            && run >= length
        {
            return Ok(read(std::slice::from_raw_parts(data, length)));
        }
        let mut bytes = vec![0u8; length];
        let status = CMBlockBufferCopyDataBytes(block, 0, length, bytes.as_mut_ptr().cast());
        if status != 0 {
            return Err(format!("copying a sample's bytes: OSStatus {status}"));
        }
        Ok(read(&bytes))
    }
}

unsafe fn release(value: CFTypeRef) {
    if !value.is_null() {
        unsafe { CFRelease(value) };
    }
}

unsafe fn number(value: i64, kind: i32) -> CFTypeRef {
    let n = value;
    match kind {
        NUMBER_I32 => {
            let small = value as i32;
            unsafe { CFNumberCreate(ptr::null(), kind, (&raw const small).cast()) }
        }
        _ => unsafe { CFNumberCreate(ptr::null(), kind, (&raw const n).cast()) },
    }
}

unsafe fn dictionary(entries: &[(CFTypeRef, CFTypeRef)]) -> CFTypeRef {
    let keys: Vec<CFTypeRef> = entries.iter().map(|e| e.0).collect();
    let values: Vec<CFTypeRef> = entries.iter().map(|e| e.1).collect();
    unsafe {
        CFDictionaryCreate(
            ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            entries.len() as isize,
            (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
            (&raw const kCFTypeDictionaryValueCallBacks).cast(),
        )
    }
}

fn key_of(key: Key) -> CFStringRef {
    unsafe {
        match key {
            Key::RealTime => kVTCompressionPropertyKey_RealTime,
            Key::AllowFrameReordering => kVTCompressionPropertyKey_AllowFrameReordering,
            Key::MaxFrameDelayCount => kVTCompressionPropertyKey_MaxFrameDelayCount,
            Key::AverageBitRate => kVTCompressionPropertyKey_AverageBitRate,
            Key::ExpectedFrameRate => kVTCompressionPropertyKey_ExpectedFrameRate,
            Key::MaxKeyFrameInterval => kVTCompressionPropertyKey_MaxKeyFrameInterval,
            Key::ProfileLevel => kVTCompressionPropertyKey_ProfileLevel,
            Key::ColorPrimaries => kVTCompressionPropertyKey_ColorPrimaries,
            Key::TransferFunction => kVTCompressionPropertyKey_TransferFunction,
            Key::YCbCrMatrix => kVTCompressionPropertyKey_YCbCrMatrix,
            Key::EnableLtr => kVTCompressionPropertyKey_EnableLTR,
        }
    }
}

fn colour_of(colour: Colour) -> CFStringRef {
    unsafe {
        match colour {
            Colour::Primaries709 => kCMFormatDescriptionColorPrimaries_ITU_R_709_2,
            Colour::TransferSrgb => kCMFormatDescriptionTransferFunction_sRGB,
            Colour::Matrix709 => kCMFormatDescriptionYCbCrMatrix_ITU_R_709_2,
        }
    }
}

/// Sessions alive now: one while a stream runs, none once the last client
/// left; more than one for longer than a restart is a session left behind.
static LIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn live_sessions() -> usize {
    LIVE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Rate control budgets bits on the input timeline. At half refresh a
/// fixed 72 fps timeline only advances half a second per second. Follow
/// actual submissions, bounding the credit from a loading pause to two
/// refresh periods so a resume cannot buy a multi-second burst.
#[derive(Default)]
struct EncodeClock {
    previous: Option<std::time::Instant>,
    us: i64,
}

impl EncodeClock {
    fn next(&mut self, now: std::time::Instant) -> CMTime {
        const LIMIT_US: u128 = 2_000_000 / hevc_units::FRAME_RATE as u128;
        if let Some(last) = self.previous.replace(now) {
            self.us += now.saturating_duration_since(last).as_micros().clamp(1, LIMIT_US) as i64;
        }
        CMTime { value: self.us, timescale: 1_000_000, flags: VALID, epoch: 0 }
    }
}

/// One live compression session for one picture size and bitrate.
pub struct Session {
    raw: CFTypeRef,
    ctx: *mut Ctx,
    force_key: CFTypeRef,
    pub size: (u32, u32),
    pub mbps: u32,
    /// Main10 over P010 pictures (else Main over NV12).
    pub ten_bit: bool,
    /// The encoder epoch whose units this session's output is stamped
    /// with (set by the maker; a session of an older epoch is replaced).
    pub epoch: u64,
    clock: EncodeClock,
    /// The pool handle given out to the readback, withdrawn on drop.
    lent: Option<Arc<Lender>>,
    /// The session took `EnableLTR`: a refresh is a P frame from an
    /// acknowledged long-term reference.
    pub ltr: bool,
    /// The next frame is to be a refresh ([`Self::request_refresh`]).
    refresh: bool,
    /// LTR tokens the headset decoded, handed to the encoder with the next frame.
    acked: Vec<i64>,
    /// A dropped frame was to be a key: the next one is.
    rekey: bool,
}

impl Session {
    /// A session for even `size` pictures (NV12, or P010 and Main10 when
    /// `ten_bit`) at `mbps`; each encoded
    /// access unit goes to `sink`.
    pub fn new(
        size: (u32, u32),
        mbps: u32,
        ten_bit: bool,
        sink: Sink,
    ) -> Result<Session, String> {
        let ctx = Box::into_raw(Box::new(Ctx { sink, failed: Mutex::new(None), dropped: AtomicBool::new(false) }));
        // SAFETY: plain framework calls; every object made here is
        // released on both the error and the success paths.
        unsafe {
            let spec = dictionary(&[
                (kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder, kCFBooleanTrue),
                (kVTVideoEncoderSpecification_EnableLowLatencyRateControl, kCFBooleanTrue),
            ]);
            let (width, height) = (number(i64::from(size.0), NUMBER_I32), number(i64::from(size.1), NUMBER_I32));
            let format = number(i64::from(if ten_bit { P010_VIDEO_RANGE } else { NV12_VIDEO_RANGE }), NUMBER_I32);
            let io_surface = dictionary(&[]);
            let attributes = dictionary(&[
                (kCVPixelBufferPixelFormatTypeKey, format),
                (kCVPixelBufferWidthKey, width),
                (kCVPixelBufferHeightKey, height),
                (kCVPixelBufferIOSurfacePropertiesKey, io_surface),
            ]);
            let mut raw: CFTypeRef = ptr::null();
            let status = VTCompressionSessionCreate(
                ptr::null(),
                size.0 as i32,
                size.1 as i32,
                CODEC_HEVC,
                spec,
                attributes,
                ptr::null(),
                output,
                ctx.cast(),
                &mut raw,
            );
            for made in [spec, width, height, format, io_surface, attributes] {
                release(made);
            }
            if status != 0 || raw.is_null() {
                drop(Box::from_raw(ctx));
                return Err(format!("VTCompressionSessionCreate: OSStatus {status}"));
            }
            let force_key = dictionary(&[(kVTEncodeFrameOptionKey_ForceKeyFrame, kCFBooleanTrue)]);
            LIVE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let mut session = Session {
                raw,
                ctx,
                force_key,
                size,
                mbps,
                ten_bit,
                epoch: 0,
                clock: EncodeClock::default(),
                lent: None,
                ltr: false,
                refresh: false,
                acked: Vec::new(),
                rekey: false,
            };
            let mut delay_status = None;
            for (key, value, essential) in hevc_units::properties(mbps, ten_bit) {
                let status = session.set(key, value);
                if key == Key::MaxFrameDelayCount {
                    delay_status = Some(status);
                }
                if key == Key::EnableLtr {
                    session.ltr = status == 0;
                }
                if status != 0 {
                    if essential {
                        return Err(format!("setting {key:?}: OSStatus {status}"));
                    }
                    // Best effort: once per property, then carry on.
                    static LOGGED: Mutex<Vec<Key>> = Mutex::new(Vec::new());
                    let mut logged = LOGGED.lock().unwrap_or_else(|e| e.into_inner());
                    if !logged.contains(&key) {
                        logged.push(key);
                        eprintln!("head eyes: VideoToolbox refused {key:?} (OSStatus {status}); carrying on without it");
                    }
                }
            }
            // Which of the two ways to get a frame out applied, said once:
            // the encoder's zero frame delay (some Macs refuse it, -12900),
            // or the CompleteFrames after each submit, which flushes the
            // frame whatever the delay ([`Session::submit`]).
            static DELAY_SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !DELAY_SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                match delay_status {
                    Some(0) => eprintln!("head eyes: frames come out by MaxFrameDelayCount 0 (applied), with CompleteFrames after each submit as well"),
                    Some(status) => eprintln!("head eyes: frames come out by CompleteFrames after each submit (MaxFrameDelayCount refused, OSStatus {status})"),
                    None => eprintln!("head eyes: frames come out by CompleteFrames after each submit (no MaxFrameDelayCount set)"),
                }
            }
            let status = VTCompressionSessionPrepareToEncodeFrames(raw);
            if status != 0 {
                return Err(format!("VTCompressionSessionPrepareToEncodeFrames: OSStatus {status}"));
            }
            Ok(session)
        }
    }

    unsafe fn set(&mut self, key: Key, value: Value) -> OSStatus {
        unsafe {
            let (value, owned) = match value {
                Value::Bool(true) => (kCFBooleanTrue, false),
                Value::Bool(false) => (kCFBooleanFalse, false),
                Value::Int(n) => (number(n, NUMBER_I64), true),
                Value::Colour(colour) => (colour_of(colour), false),
                Value::MainAutoLevel => (kVTProfileLevel_HEVC_Main_AutoLevel, false),
                Value::Main10AutoLevel => (kVTProfileLevel_HEVC_Main10_AutoLevel, false),
            };
            let status = VTSessionSetProperty(self.raw, key_of(key), value);
            if owned {
                release(value);
            }
            status
        }
    }

    /// A new rate on the live session (`AverageBitRate` is read/write
    /// while encoding): no new session, no key picture.
    pub fn set_rate(&mut self, mbps: u32) -> Result<(), String> {
        // SAFETY: the session is live until drop.
        let status = unsafe { self.set(Key::AverageBitRate, Value::Int(i64::from(mbps) * 1_000_000)) };
        if status != 0 {
            return Err(format!("setting AverageBitRate live: OSStatus {status}"));
        }
        self.mbps = mbps;
        Ok(())
    }

    /// The next frame recovers a lost one: a refresh from an acknowledged
    /// LTR with [`Self::ltr`], else a key picture (the caller asks for the
    /// key itself then).
    pub fn request_refresh(&mut self) {
        self.refresh = true;
    }

    /// LTR tokens whose frames the headset decoded.
    pub fn acknowledge(&mut self, tokens: impl IntoIterator<Item = i64>) {
        self.acked.extend(tokens);
    }

    pub fn refresh_pending(&self) -> bool {
        self.refresh
    }

    /// The first failure the output callback or an encode call saw.
    pub fn failure(&self) -> Option<String> {
        // SAFETY: `ctx` lives until `drop`.
        unsafe { (*self.ctx).failed.lock().unwrap_or_else(|e| e.into_inner()).clone() }
    }

    /// Encodes one NV12 (P010 for a ten-bit session) picture (`size` tightly packed: luma, then
    /// interleaved chroma) from a pool buffer the rows are written into.
    /// `force_key` makes it a key picture.
    pub fn encode(&mut self, nv12: &[u8], force_key: bool) -> Result<(), String> {
        if let Some(why) = self.failure() {
            return Err(why);
        }
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let n = if self.ten_bit { 2 } else { 1 };
        if nv12.len() < width * height * 3 / 2 * n {
            return Err(format!("{} NV12/P010 bytes for {width}x{height}", nv12.len()));
        }
        // SAFETY: the buffer is locked while written and released after
        // the encode call, which retains it.
        unsafe {
            let pool = VTCompressionSessionGetPixelBufferPool(self.raw);
            if pool.is_null() {
                return Err("the session has no pixel buffer pool".to_owned());
            }
            let mut buffer: CFTypeRef = ptr::null();
            let status = CVPixelBufferPoolCreatePixelBuffer(ptr::null(), pool, &mut buffer);
            if status != 0 || buffer.is_null() {
                return Err(format!("CVPixelBufferPoolCreatePixelBuffer: CVReturn {status}"));
            }
            let result = self.fill_and_encode(buffer, nv12, width * n, height, force_key);
            release(buffer);
            result
        }
    }

    unsafe fn fill_and_encode(
        &mut self,
        buffer: CFTypeRef,
        nv12: &[u8],
        // Bytes in a row of either plane (the width, twice it for P010).
        width: usize,
        height: usize,
        force_key: bool,
    ) -> Result<(), String> {
        unsafe {
            let status = CVPixelBufferLockBaseAddress(buffer, 0);
            if status != 0 {
                return Err(format!("CVPixelBufferLockBaseAddress: CVReturn {status}"));
            }
            let (luma, chroma) = nv12.split_at(width * height);
            for (plane, rows, source) in [(0usize, height, luma), (1, height / 2, chroma)] {
                let base = CVPixelBufferGetBaseAddressOfPlane(buffer, plane);
                let stride = CVPixelBufferGetBytesPerRowOfPlane(buffer, plane);
                if base.is_null() || stride < width {
                    CVPixelBufferUnlockBaseAddress(buffer, 0);
                    return Err(format!("plane {plane} of the pool buffer: stride {stride}"));
                }
                if stride == width {
                    ptr::copy_nonoverlapping(source.as_ptr(), base, width * rows);
                } else {
                    for row in 0..rows {
                        ptr::copy_nonoverlapping(source[row * width..].as_ptr(), base.add(row * stride), width);
                    }
                }
            }
            CVPixelBufferUnlockBaseAddress(buffer, 0);
            self.submit(buffer, force_key)
        }
    }

    /// Encodes a pool buffer the readback already wrote ([`Picture`]):
    /// no copy. An error when it is not of this session's size.
    pub fn encode_picture(&mut self, picture: Picture, force_key: bool) -> Result<(), String> {
        if let Some(why) = self.failure() {
            return Err(why);
        }
        if picture.ten_bit != self.ten_bit {
            return Err("a picture of the other sample depth".to_owned());
        }
        if picture.size != self.size {
            return Err(format!("a {}x{} picture for a {}x{} session", picture.size.0, picture.size.1, self.size.0, self.size.1));
        }
        // SAFETY: the picture's buffer is live and unlocked; the encode
        // call retains it past the picture's drop.
        unsafe { self.submit(picture.buffer, force_key) }
    }

    /// The pool buffer `lend` gave out, for the readback to write rows
    /// into on its own thread. Made once per session.
    pub fn lend(&mut self) -> Result<Arc<Lender>, String> {
        if let Some(lent) = &self.lent {
            return Ok(lent.clone());
        }
        // SAFETY: the pool belongs to the session; the lender holds its own
        // reference to it.
        let pool = unsafe { VTCompressionSessionGetPixelBufferPool(self.raw) };
        if pool.is_null() {
            return Err("the session has no pixel buffer pool".to_owned());
        }
        let lender = Arc::new(Lender { pool: unsafe { CFRetain(pool) }, size: self.size, ten_bit: self.ten_bit });
        self.lent = Some(lender.clone());
        Ok(lender)
    }

    /// Tags `buffer` and hands it to the session.
    unsafe fn submit(&mut self, buffer: CFTypeRef, force_key: bool) -> Result<(), String> {
        unsafe {
            for (key, value) in [
                (kCVImageBufferColorPrimariesKey, colour_of(Colour::Primaries709)),
                (kCVImageBufferTransferFunctionKey, colour_of(Colour::TransferSrgb)),
                (kCVImageBufferYCbCrMatrixKey, colour_of(Colour::Matrix709)),
            ] {
                CVBufferSetAttachment(buffer, key, value, PROPAGATE);
            }
            let pts = self.clock.next(std::time::Instant::now());
            let mut flags = 0u32;
            // A key, or the LTR options (tokens the headset decoded, a
            // refresh) made for this frame alone.
            let mut made: Vec<CFTypeRef> = Vec::new();
            // What this frame takes with it, given back if it is dropped.
            let force_key = std::mem::take(&mut self.rekey) || force_key;
            let mut tokens: Vec<i64> = Vec::new();
            let mut refreshing = false;
            let options = if force_key {
                self.refresh = false;
                self.force_key
            } else if self.ltr && (self.refresh || !self.acked.is_empty()) {
                let mut entries: Vec<(CFTypeRef, CFTypeRef)> = Vec::new();
                if !self.acked.is_empty() {
                    tokens = std::mem::take(&mut self.acked);
                    let numbers: Vec<CFTypeRef> = tokens.iter().map(|&t| number(t, NUMBER_I64)).collect();
                    let array = CFArrayCreate(
                        ptr::null(),
                        numbers.as_ptr(),
                        numbers.len() as isize,
                        (&raw const kCFTypeArrayCallBacks).cast(),
                    );
                    made.extend(numbers);
                    made.push(array);
                    entries.push((kVTEncodeFrameOptionKey_AcknowledgedLTRTokens, array));
                }
                refreshing = std::mem::take(&mut self.refresh);
                if refreshing {
                    entries.push((kVTEncodeFrameOptionKey_ForceLTRRefresh, kCFBooleanTrue));
                }
                let dict = dictionary(&entries);
                made.push(dict);
                dict
            } else {
                ptr::null()
            };
            (*self.ctx).dropped.store(false, Ordering::Release);
            let status = VTCompressionSessionEncodeFrame(self.raw, buffer, pts, INVALID_TIME, options, ptr::null_mut(), &mut flags);
            for object in made {
                release(object);
            }
            if status != 0 {
                return Err(format!("VTCompressionSessionEncodeFrame: OSStatus {status}"));
            }
            // Emit the frame now, not when the next one arrives: whatever
            // the encoder's delay setting, this frame's output is out
            // (the callback has run) when the call returns. A failure only
            // means the frame may come later. Never flush from another
            // thread: that stops the encoder's output after a few seconds.
            let status = VTCompressionSessionCompleteFrames(self.raw, pts);
            if status != 0 {
                static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    eprintln!("head eyes: CompleteFrames failed (OSStatus {status}); frames may leave the encoder late");
                }
            }
            if (*self.ctx).dropped.swap(false, Ordering::AcqRel) {
                self.rekey = force_key;
                self.refresh |= refreshing;
                self.acked.splice(0..0, tokens);
            }
            Ok(())
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        // SAFETY: invalidating waits out the output callback, so the
        // context is free to go after it.
        unsafe {
            VTCompressionSessionInvalidate(self.raw);
            release(self.raw);
            release(self.force_key);
            drop(Box::from_raw(self.ctx));
        }
        if let Some(lent) = self.lent.take() {
            super::withdraw(&lent);
        }
    }
}

/// A session's pixel buffer pool, lent to the readback worker: each
/// [`Self::borrow`] is a buffer the rows are written into, then encoded
/// ([`Session::encode_picture`]). `CVPixelBufferPool` is thread-safe.
pub struct Lender {
    pool: CFTypeRef,
    pub size: (u32, u32),
    pub ten_bit: bool,
}

// SAFETY: a retained CVPixelBufferPool, whose calls are thread-safe.
unsafe impl Send for Lender {}
unsafe impl Sync for Lender {}

impl Lender {
    /// A free buffer from the pool; an error when the pool has none.
    pub fn borrow(&self) -> Result<Picture, String> {
        let mut buffer: CFTypeRef = ptr::null();
        // SAFETY: the pool is retained for the lender's life.
        let status = unsafe { CVPixelBufferPoolCreatePixelBuffer(ptr::null(), self.pool, &mut buffer) };
        if status != 0 || buffer.is_null() {
            return Err(format!("CVPixelBufferPoolCreatePixelBuffer: CVReturn {status}"));
        }
        Ok(Picture { buffer, size: self.size, ten_bit: self.ten_bit })
    }
}

impl Drop for Lender {
    fn drop(&mut self) {
        // SAFETY: the reference taken in `Session::lend`.
        unsafe { release(self.pool) }
    }
}

/// One pool buffer, owned until it is encoded or dropped.
pub struct Picture {
    buffer: CFTypeRef,
    pub size: (u32, u32),
    pub ten_bit: bool,
}

// SAFETY: a retained CVPixelBuffer, used by one thread at a time.
unsafe impl Send for Picture {}

impl Picture {
    /// The buffer's IOSurface, for the GPU to write its two planes straight
    /// into (the zero-copy route, `gfx::surface`): `None` unless the buffer
    /// is IOSurface-backed two-plane NV12 (`'420v'`) or, for a ten-bit
    /// picture, P010 (`'x420'`): the layouts the GPU's plane textures are
    /// made for. Valid while the picture lives.
    pub fn io_surface(&self) -> Option<gfx::readback::IoSurface> {
        let want = if self.ten_bit { P010_VIDEO_RANGE } else { NV12_VIDEO_RANGE };
        // SAFETY: plain queries of a live buffer; the surface is not retained
        // here, the buffer holds it.
        unsafe {
            if CVPixelBufferGetPixelFormatType(self.buffer) != want as u32 || CVPixelBufferGetPlaneCount(self.buffer) != 2 {
                return None;
            }
            std::ptr::NonNull::new(CVPixelBufferGetIOSurface(self.buffer)).map(gfx::readback::IoSurface)
        }
    }

    /// Writes a tightly packed NV12 (P010 when `ten_bit`) picture of the buffer's size into its
    /// two planes, at their own strides ([`gfx::readback::copy_nv12`], [`gfx::readback::copy_p010`]).
    pub fn fill(&self, mapped: &[u8]) -> Result<(), String> {
        // SAFETY: the buffer is locked while its planes are written; each
        // plane is `stride * rows` bytes.
        unsafe {
            let status = CVPixelBufferLockBaseAddress(self.buffer, 0);
            if status != 0 {
                return Err(format!("CVPixelBufferLockBaseAddress: CVReturn {status}"));
            }
            let height = self.size.1 as usize;
            let plane = |at: usize, rows: usize| {
                let base = CVPixelBufferGetBaseAddressOfPlane(self.buffer, at);
                let stride = CVPixelBufferGetBytesPerRowOfPlane(self.buffer, at);
                (!base.is_null()).then(|| (std::slice::from_raw_parts_mut(base, stride * rows), stride))
            };
            let result = match (plane(0, height), plane(1, height / 2)) {
                (Some((luma, luma_stride)), Some((chroma, chroma_stride))) => {
                    let copy = if self.ten_bit { gfx::readback::copy_p010 } else { gfx::readback::copy_nv12 };
                    copy(mapped, self.size, luma, luma_stride, chroma, chroma_stride)
                }
                _ => Err("a plane of the pool buffer has no base address".to_owned()),
            };
            CVPixelBufferUnlockBaseAddress(self.buffer, 0);
            result
        }
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: the reference `Lender::borrow` made.
        unsafe { release(self.buffer) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[link(name = "CoreMedia", kind = "framework")]
    unsafe extern "C" {
        fn CMBlockBufferCreateWithMemoryBlock(
            allocator: CFTypeRef,
            memory: *mut c_void,
            block_length: usize,
            block_allocator: CFTypeRef,
            custom_source: *const c_void,
            offset: usize,
            length: usize,
            flags: u32,
            out: *mut CFTypeRef,
        ) -> OSStatus;
        fn CMBlockBufferCreateEmpty(allocator: CFTypeRef, capacity: u32, flags: u32, out: *mut CFTypeRef) -> OSStatus;
        fn CMBlockBufferAppendBufferReference(
            buffer: CFTypeRef,
            target: CFTypeRef,
            offset: usize,
            length: usize,
            flags: u32,
        ) -> OSStatus;
        fn CMBlockBufferReplaceDataBytes(source: *const c_void, dest: CFTypeRef, offset: usize, length: usize) -> OSStatus;
    }

    /// A block buffer of its own memory holding `bytes`.
    fn block(bytes: &[u8]) -> CFTypeRef {
        let mut out: CFTypeRef = ptr::null();
        // SAFETY: CoreMedia allocates the block now (flag 1), of the size written.
        unsafe {
            let status = CMBlockBufferCreateWithMemoryBlock(
                ptr::null(),
                ptr::null_mut(),
                bytes.len(),
                ptr::null(),
                ptr::null(),
                0,
                bytes.len(),
                1,
                &mut out,
            );
            assert_eq!(status, 0);
            assert_eq!(CMBlockBufferReplaceDataBytes(bytes.as_ptr().cast(), out, 0, bytes.len()), 0);
        }
        out
    }

    #[test]
    fn a_samples_bytes_read_the_same_in_one_run_or_two() {
        // SAFETY: every buffer is live until released at the end.
        unsafe {
            let whole = block(&[1, 2, 3, 4, 5]);
            let (head, tail) = (block(&[1, 2]), block(&[3, 4, 5]));
            let mut split: CFTypeRef = ptr::null();
            assert_eq!(CMBlockBufferCreateEmpty(ptr::null(), 2, 0, &mut split), 0);
            assert_eq!(CMBlockBufferAppendBufferReference(split, head, 0, 2, 0), 0);
            assert_eq!(CMBlockBufferAppendBufferReference(split, tail, 0, 3, 0), 0);
            let (mut run, mut data) = (0usize, ptr::null_mut::<u8>());
            assert_eq!(CMBlockBufferGetDataPointer(split, 0, &mut run, ptr::null_mut(), &mut data), 0);
            assert_eq!(run, 2, "the split buffer is read by copy");
            for buffer in [whole, split] {
                assert_eq!(with_bytes(buffer, <[u8]>::to_vec).unwrap(), [1, 2, 3, 4, 5]);
            }
            for buffer in [split, head, tail, whole] {
                release(buffer);
            }
        }
    }

    #[test]
    fn the_clock_tracks_submissions_without_banking_a_pause() {
        use std::time::{Instant, Duration};
        let mut clock = EncodeClock::default();
        let t = Instant::now();
        assert_eq!(clock.next(t).value, 0);
        assert_eq!(clock.next(t + Duration::from_millis(25)).value, 25_000);
        assert_eq!(clock.next(t + Duration::from_secs(4)).value, 52_777);
        assert_eq!(clock.next(t + Duration::from_secs(4)).value, 52_778);
    }

    #[test]
    #[ignore = "requires a hardware HEVC Main10 encoder"]
    fn main10_emits_every_picture_from_both_input_paths() {
        use super::super::{Codec, has_slice, picture_kind};

        let output = Arc::new(Mutex::new(Vec::new()));
        let sink = output.clone();
        let mut session = Session::new(
            (3840, 2048), 150, true,
            Box::new(move |unit, _| sink.lock().unwrap().push(unit)),
        ).unwrap();
        let pool = session.lend().unwrap();
        let mut frame = vec![0; 3840 * 2048 * 3];
        // Neutral P010 with a growing bright stripe. At 3840 pixels the
        // packed stride is also the aligned GPU readback stride.
        for byte in frame.iter_mut().skip(1).step_by(2) {
            *byte = 128;
        }
        let key = |n: usize| matches!(n, 0 | 5 | 8);
        for n in 0..12 {
            for byte in frame[n * 512..(n + 1) * 512].iter_mut().skip(1).step_by(2) {
                *byte = 210;
            }
            if n % 2 == 0 {
                let picture = pool.borrow().unwrap();
                picture.fill(&frame).unwrap();
                session.encode_picture(picture, key(n)).unwrap();
            } else {
                session.encode(&frame, key(n)).unwrap();
            }
        }
        let pictures = output.lock().unwrap();
        assert_eq!(pictures.len(), 12);
        for (n, unit) in pictures.iter().enumerate() {
            let bytes = unit.as_ref().expect("unexpected frame drop");
            assert!(has_slice(bytes, Codec::Hevc));
            if key(n) {
                assert!(picture_kind(bytes, Codec::Hevc).1, "missing IDR at {n}");
            }
        }
    }

    #[test]
    fn a_dropped_frame_retires_its_record_without_a_picture() {
        let units = Arc::new(AtomicUsize::new(0));
        let seen = units.clone();
        let ctx = Ctx {
            sink: Box::new(move |unit, _| {
                seen.fetch_add(usize::from(unit.is_none()), Ordering::Relaxed);
            }),
            failed: Mutex::new(None),
            dropped: AtomicBool::new(false),
        };
        let refcon = (&raw const ctx).cast_mut().cast::<c_void>();
        for flags in [0, FRAME_DROPPED] {
            output(refcon, ptr::null_mut(), 0, flags, ptr::null());
            assert!(ctx.dropped.swap(false, Ordering::Relaxed));
        }
        assert!(ctx.failed.lock().unwrap().is_none());
        output(refcon, ptr::null_mut(), -1, 0, ptr::null());
        assert!(!ctx.dropped.load(Ordering::Relaxed), "a failed frame is not a dropped one");
        assert!(ctx.failed.lock().unwrap().is_some());
        assert_eq!(units.load(Ordering::Relaxed), 2);
    }
}

#[cfg(test)]
mod bench {
    use super::Session;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Instant;

    /// Per-frame encode time of one session at `size`, `n` frames of a
    /// moving picture, measured submit to output (`encode` returns once
    /// CompleteFrames has flushed the frame).
    fn run(size: (u32, u32), n: u32) -> f64 {
        let units = Arc::new(AtomicU64::new(0));
        let seen = units.clone();
        let mut s = Session::new(size, 150, false, Box::new(move |unit, _| { if unit.is_some() { seen.fetch_add(1, Ordering::Relaxed); } })).expect("session");
        let (w, h) = (size.0 as usize, size.1 as usize);
        let mut nv12 = vec![0u8; w * h * 3 / 2];
        let mut total = 0.0;
        for f in 0..n {
            for (i, b) in nv12.iter_mut().enumerate().step_by(7) {
                *b = ((i as u32).wrapping_mul(2654435761).wrapping_add(f * 977) >> 24) as u8;
            }
            let t = Instant::now();
            s.encode(&nv12, f == 0).expect("encode");
            if f >= 5 { total += t.elapsed().as_secs_f64() * 1e3; }
        }
        total / f64::from(n - 5)
    }

    /// `cargo xtask test -p game-vr -E 'test(encode_one_vs_two)' -- --ignored --nocapture`
    #[test]
    #[ignore = "a timing run on the machine's encoder"]
    fn encode_one_vs_two() {
        for &(w, h) in &[(3840u32, 2048u32), (4128, 2208)] {
            let one = run((w, h), 60);
            let t = Instant::now();
            let halves: Vec<_> = (0..2).map(|_| std::thread::spawn(move || run((w / 2, h), 60))).collect();
            let two: Vec<f64> = halves.into_iter().map(|j| j.join().unwrap()).collect();
            eprintln!("bench {w}x{h}: one session {one:.1} ms/frame; two halves in parallel {:.1} / {:.1} ms/frame (wall {:.0} ms for 60)", two[0], two[1], t.elapsed().as_secs_f64() * 1e3);
        }
    }
}
