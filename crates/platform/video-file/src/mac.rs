use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{NonNull, null, null_mut};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_core_audio_types::{
    AudioStreamBasicDescription, kAudioFormatFlagIsFloat, kAudioFormatFlagIsPacked,
    kAudioFormatLinearPCM, kAudioFormatMPEG4AAC,
};
use objc2_core_foundation::CFRetained;
use objc2_core_media::{
    CMAudioFormatDescription, CMAudioFormatDescriptionCreate, CMBlockBuffer, CMSampleBuffer,
    CMSampleTimingInfo, CMTime, CMVideoFormatDescription,
    CMVideoFormatDescriptionCreateForImageBuffer, kCMBlockBufferAssureMemoryNowFlag,
    kCMTimeInvalid,
};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetDataSize, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferPool, CVPixelBufferUnlockBaseAddress, kCVPixelBufferHeightKey,
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_32BGRA,
};
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSString, NSURL};

use crate::{Codec, Pixels, SAMPLE_RATE, Settings, Stereo, Stop};

const WRITING: isize = 1;
const COMPLETED: isize = 2;

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVMediaTypeVideo: &'static NSString;
    static AVMediaTypeAudio: &'static NSString;
    static AVFileTypeMPEG4: &'static NSString;
    static AVVideoCodecKey: &'static NSString;
    static AVVideoCodecTypeH264: &'static NSString;
    static AVVideoCodecTypeHEVC: &'static NSString;
    static AVVideoWidthKey: &'static NSString;
    static AVVideoHeightKey: &'static NSString;
    static AVVideoCompressionPropertiesKey: &'static NSString;
    static AVVideoAverageBitRateKey: &'static NSString;
    static AVVideoExpectedSourceFrameRateKey: &'static NSString;
    static AVVideoMaxKeyFrameIntervalKey: &'static NSString;
    static AVVideoAllowFrameReorderingKey: &'static NSString;
    static AVVideoCleanApertureKey: &'static NSString;
    static AVVideoCleanApertureWidthKey: &'static NSString;
    static AVVideoCleanApertureHeightKey: &'static NSString;
    static AVVideoCleanApertureHorizontalOffsetKey: &'static NSString;
    static AVVideoCleanApertureVerticalOffsetKey: &'static NSString;
    static AVVideoColorPropertiesKey: &'static NSString;
    static AVVideoColorPrimariesKey: &'static NSString;
    static AVVideoColorPrimaries_ITU_R_709_2: &'static NSString;
    static AVVideoTransferFunctionKey: &'static NSString;
    static AVVideoTransferFunction_ITU_R_709_2: &'static NSString;
    static AVVideoYCbCrMatrixKey: &'static NSString;
    static AVVideoYCbCrMatrix_ITU_R_709_2: &'static NSString;
    static AVFormatIDKey: &'static NSString;
    static AVSampleRateKey: &'static NSString;
    static AVNumberOfChannelsKey: &'static NSString;
    static AVEncoderBitRateKey: &'static NSString;
}

type Dict = NSDictionary<NSString, AnyObject>;

pub(super) struct Writer {
    writer: Retained<AnyObject>,
    video: Retained<AnyObject>,
    adaptor: Retained<AnyObject>,
    video_format: Option<CFRetained<CMVideoFormatDescription>>,
    pending_video: VecDeque<CFRetained<CMSampleBuffer>>,
    pending_audio: VecDeque<CFRetained<CMSampleBuffer>>,
    audio: Option<AudioInput>,
    settings: Settings,
}

struct AudioInput {
    input: Retained<AnyObject>,
    format: CFRetained<CMAudioFormatDescription>,
}

impl Writer {
    pub(super) fn open(dir: &Path, settings: Settings) -> Result<Self> {
        autoreleasepool(|_| Self::configure(&dir.join("video.mp4"), settings))
    }

    fn configure(path: &Path, settings: Settings) -> Result<Self> {
        let url = file_url(path)?;
        let (width, height) = storage_size(settings);
        // SAFETY: selectors and constants come from AVFoundation. All objects
        // are retained and used on this worker, and the settings dictionaries
        // are copied or retained by the framework.
        unsafe {
            let allocation: Allocated<AnyObject> = msg_send![class(c"AVAssetWriter"), alloc];
            let writer: std::result::Result<Retained<AnyObject>, Retained<NSError>> =
                msg_send![allocation, initWithURL: &*url, fileType: AVFileTypeMPEG4, error: _];
            let writer = writer.map_err(|error| {
                anyhow::anyhow!(
                    "Could not open the Mac's video writer. {}",
                    error.localizedDescription()
                )
            })?;
            let () = msg_send![&*writer, setShouldOptimizeForNetworkUse: Bool::YES];
            let codec = match settings.codec {
                Codec::H264 => AVVideoCodecTypeH264,
                Codec::Hevc => AVVideoCodecTypeHEVC,
            };
            let colours = Dict::from_slices(
                &[
                    AVVideoColorPrimariesKey,
                    AVVideoTransferFunctionKey,
                    AVVideoYCbCrMatrixKey,
                ],
                &[
                    AVVideoColorPrimaries_ITU_R_709_2,
                    AVVideoTransferFunction_ITU_R_709_2,
                    AVVideoYCbCrMatrix_ITU_R_709_2,
                ],
            );
            let compression = Dict::from_slices(
                &[
                    AVVideoAverageBitRateKey,
                    AVVideoExpectedSourceFrameRateKey,
                    AVVideoMaxKeyFrameIntervalKey,
                    AVVideoAllowFrameReorderingKey,
                ],
                &[
                    &*NSNumber::new_u32(settings.bitrate()),
                    &*NSNumber::new_u32(settings.fps),
                    &*NSNumber::new_u32(2 * settings.fps),
                    &*NSNumber::new_bool(false),
                ],
            );
            let (display_width, display_height) = settings.encoded_size();
            let aperture = Dict::from_slices(
                &[
                    AVVideoCleanApertureWidthKey,
                    AVVideoCleanApertureHeightKey,
                    AVVideoCleanApertureHorizontalOffsetKey,
                    AVVideoCleanApertureVerticalOffsetKey,
                ],
                &[
                    &*NSNumber::new_u32(display_width),
                    &*NSNumber::new_u32(display_height),
                    &*NSNumber::new_i32(0),
                    &*NSNumber::new_i32(0),
                ],
            );
            let options = Dict::from_slices(
                &[
                    AVVideoCleanApertureKey,
                    AVVideoCodecKey,
                    AVVideoWidthKey,
                    AVVideoHeightKey,
                    AVVideoColorPropertiesKey,
                    AVVideoCompressionPropertiesKey,
                ],
                &[
                    &*aperture,
                    codec,
                    &*NSNumber::new_u32(width),
                    &*NSNumber::new_u32(height),
                    &*colours,
                    &*compression,
                ],
            );
            let video = writer_input(&writer, AVMediaTypeVideo, &options, None)?;
            let () = msg_send![&*video, setMediaTimeScale: settings.fps as i32];
            let pixel_options = Dict::from_slices::<NSString>(
                &[
                    kCVPixelBufferPixelFormatTypeKey.as_ref(),
                    kCVPixelBufferWidthKey.as_ref(),
                    kCVPixelBufferHeightKey.as_ref(),
                    kCVPixelBufferIOSurfacePropertiesKey.as_ref(),
                ],
                &[
                    &*NSNumber::new_u32(kCVPixelFormatType_32BGRA),
                    &*NSNumber::new_u32(width),
                    &*NSNumber::new_u32(height),
                    &*Dict::new(),
                ],
            );
            let allocation: Allocated<AnyObject> =
                msg_send![class(c"AVAssetWriterInputPixelBufferAdaptor"), alloc];
            let adaptor: Retained<AnyObject> = msg_send![
                allocation, initWithAssetWriterInput: &*video,
                sourcePixelBufferAttributes: &*pixel_options
            ];
            let audio = if settings.sound {
                let format = pcm_format()?;
                let options = Dict::from_slices(
                    &[
                        AVFormatIDKey,
                        AVSampleRateKey,
                        AVNumberOfChannelsKey,
                        AVEncoderBitRateKey,
                    ],
                    &[
                        &*NSNumber::new_u32(kAudioFormatMPEG4AAC),
                        &*NSNumber::new_u32(SAMPLE_RATE),
                        &*NSNumber::new_u32(2),
                        &*NSNumber::new_u32(192_000),
                    ],
                );
                let input = writer_input(&writer, AVMediaTypeAudio, &options, Some(&format))?;
                Some(AudioInput { input, format })
            } else {
                None
            };
            let started: Bool = msg_send![&*writer, startWriting];
            if !started.as_bool() {
                return Err(writer_error(&writer, "The Mac's encoder could not start."));
            }
            let () = msg_send![&*writer, startSessionAtSourceTime: CMTime::new(0, 1)];
            Ok(Self {
                writer,
                video,
                adaptor,
                video_format: None,
                pending_video: VecDeque::new(),
                pending_audio: VecDeque::new(),
                audio,
                settings,
            })
        }
    }

    pub(super) fn push(
        &mut self,
        frame: u64,
        pixels: &[u8],
        audio: &[Stereo],
        stop: &Stop,
    ) -> Result<()> {
        autoreleasepool(|_| self.append(frame, pixels, audio, stop))
    }

    fn append(&mut self, frame: u64, pixels: &[u8], samples: &[Stereo], stop: &Stop) -> Result<()> {
        // SAFETY: the adaptor owns the pool while the session is writing.
        // CoreVideo transfers ownership of the new pixel buffer to us.
        let picture = unsafe {
            let pool: *const CVPixelBufferPool = msg_send![&*self.adaptor, pixelBufferPool];
            let pool = pool
                .as_ref()
                .context("The Mac's encoder did not provide picture storage.")?;
            let mut pixel = null_mut();
            let status =
                CVPixelBufferPool::create_pixel_buffer(None, pool, NonNull::from(&mut pixel));
            let pixel = retained(status, pixel, "Allocating a picture")?;
            copy_pixels(&pixel, self.settings, pixels)?;
            if self.video_format.is_none() {
                let mut format = null();
                let status = CMVideoFormatDescriptionCreateForImageBuffer(
                    None,
                    &pixel,
                    NonNull::from(&mut format),
                );
                self.video_format =
                    Some(retained(status, format.cast_mut(), "Describing a picture")?);
            }
            let fps = self.settings.fps as i32;
            let mut timing = CMSampleTimingInfo {
                duration: CMTime::new(1, fps),
                presentationTimeStamp: CMTime::new(frame as i64, fps),
                decodeTimeStamp: kCMTimeInvalid,
            };
            let mut sample = null_mut();
            let format = self
                .video_format
                .as_deref()
                .expect("picture format is set above");
            let status = CMSampleBuffer::create_ready_with_image_buffer(
                None,
                &pixel,
                format,
                NonNull::from(&mut timing),
                NonNull::from(&mut sample),
            );
            retained(status, sample, "Preparing a picture")?
        };
        self.pending_video.push_back(picture);
        if let Some(audio) = &self.audio {
            let sample = pcm_sample(&audio.format, frame * samples.len() as u64, samples)?;
            self.pending_audio.push_back(sample);
        }

        // AVFoundation applies backpressure to the tracks independently.
        // Feed whichever input is ready while keeping picture memory bounded.
        let (width, height) = storage_size(self.settings);
        let pending_frames =
            (128 * 1024 * 1024 / (width as usize * height as usize * 4)).clamp(4, 120);
        let mut last_sent = Instant::now();
        loop {
            let sent = self.pump(stop)?;
            if self.pending_video.len() <= pending_frames
                && self.pending_audio.len() <= 4 * self.settings.fps as usize
            {
                return Ok(());
            }
            wait_for_input(sent, &mut last_sent).with_context(|| {
                format!(
                    "Encoding picture {} ({} pictures and {} audio blocks queued).",
                    frame + 1,
                    self.pending_video.len(),
                    self.pending_audio.len()
                )
            })?;
        }
    }

    fn pump(&mut self, stop: &Stop) -> Result<bool> {
        stop.check()?;
        // SAFETY: the writer owns these inputs. It retains any appended
        // buffers it needs after the append call returns.
        unsafe {
            let status: isize = msg_send![&*self.writer, status];
            if status != WRITING {
                return Err(writer_error(
                    &self.writer,
                    "The Mac's video writer stopped early.",
                ));
            }
            let mut sent = false;
            while let Some(picture) = self.pending_video.front() {
                let ready: Bool = msg_send![&*self.video, isReadyForMoreMediaData];
                if !ready.as_bool() {
                    break;
                }
                let accepted: Bool = msg_send![&*self.video, appendSampleBuffer: &**picture];
                if !accepted.as_bool() {
                    return Err(writer_error(
                        &self.writer,
                        "The Mac's encoder refused a picture.",
                    ));
                }
                self.pending_video.pop_front();
                sent = true;
            }
            if let Some(audio) = &self.audio {
                while let Some(sample) = self.pending_audio.front() {
                    let ready: Bool = msg_send![&*audio.input, isReadyForMoreMediaData];
                    if !ready.as_bool() {
                        break;
                    }
                    let accepted: Bool = msg_send![&*audio.input, appendSampleBuffer: &**sample];
                    if !accepted.as_bool() {
                        return Err(writer_error(
                            &self.writer,
                            "The Mac's encoder refused sound samples.",
                        ));
                    }
                    self.pending_audio.pop_front();
                    sent = true;
                }
            }
            Ok(sent)
        }
    }

    fn drain(&mut self, stop: &Stop) -> Result<()> {
        let mut video_done = false;
        let mut audio_done = self.audio.is_none();
        let mut last_sent = Instant::now();
        loop {
            let sent = self.pump(stop)?;
            // SAFETY: an input is marked finished only once, after all of
            // that input's samples have been sent. This frees the other
            // input to make progress while the writer finalises.
            unsafe {
                if !video_done && self.pending_video.is_empty() {
                    let () = msg_send![&*self.video, markAsFinished];
                    video_done = true;
                }
                if !audio_done && self.pending_audio.is_empty() {
                    let audio = self.audio.as_ref().expect("writing sound");
                    let () = msg_send![&*audio.input, markAsFinished];
                    audio_done = true;
                }
            }
            if video_done && audio_done {
                return Ok(());
            }
            wait_for_input(sent, &mut last_sent)?;
        }
    }

    pub(super) fn finish(&mut self, dir: &Path, frames: u64, stop: &Stop) -> Result<PathBuf> {
        autoreleasepool(|_| {
            self.drain(stop)?;
            let (tx, rx) = mpsc::channel();
            let completed = RcBlock::new(move || {
                let _ = tx.send(());
            });
            // SAFETY: all samples have been appended. The framework copies
            // the completion block, which captures only a thread-safe sender.
            unsafe {
                let end = CMTime::new(frames as i64, self.settings.fps as i32);
                let () = msg_send![&*self.writer, endSessionAtSourceTime: end];
                let () = msg_send![&*self.writer, finishWritingWithCompletionHandler: &*completed];
            }
            let started = Instant::now();
            loop {
                stop.check()?;
                match rx.recv_timeout(Duration::from_millis(10)) {
                    Ok(()) => break,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        bail!("The Mac's video writer stopped while saving.")
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        ensure!(
                            started.elapsed() < Duration::from_secs(60),
                            "The Mac's video writer timed out while saving."
                        );
                    }
                }
            }
            // SAFETY: this is AVAssetWriter's completion status.
            let status: isize = unsafe { msg_send![&*self.writer, status] };
            if status != COMPLETED {
                return Err(writer_error(
                    &self.writer,
                    "The Mac's video writer could not save the MP4.",
                ));
            }
            Ok(dir.join("video.mp4"))
        })
    }
}

fn wait_for_input(sent: bool, last_sent: &mut Instant) -> Result<()> {
    if sent {
        *last_sent = Instant::now();
    } else {
        ensure!(
            last_sent.elapsed() < Duration::from_secs(30),
            "The Mac's video encoder stopped accepting data."
        );
        thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

impl Drop for Writer {
    fn drop(&mut self) {
        autoreleasepool(|_| {
            // SAFETY: the writer remains retained. Cancellation returns after
            // AVFoundation has stopped writing and is a no-op on completion.
            unsafe {
                let () = msg_send![&*self.writer, cancelWriting];
            }
        });
    }
}

fn writer_input(
    writer: &AnyObject,
    media: &NSString,
    options: &Dict,
    format: Option<&CMAudioFormatDescription>,
) -> Result<Retained<AnyObject>> {
    // SAFETY: the objects and optional source format are valid AVFoundation
    // arguments. The writer takes ownership of its own reference to the input.
    unsafe {
        let accepted: Bool =
            msg_send![writer, canApplyOutputSettings: options, forMediaType: media];
        ensure!(
            accepted.as_bool(),
            "The Mac's encoder cannot make this video with the selected settings."
        );
        let input: Allocated<AnyObject> = msg_send![class(c"AVAssetWriterInput"), alloc];
        let input: Retained<AnyObject> = msg_send![
            input, initWithMediaType: media, outputSettings: options,
            sourceFormatHint: format.map_or(null(), std::ptr::from_ref)
        ];
        let allowed: Bool = msg_send![writer, canAddInput: &*input];
        ensure!(
            allowed.as_bool(),
            "The Mac's video writer could not add the {} track.",
            media
        );
        // The paired producer supplies its own interleaving and waits for
        // readiness without dropping samples. Use encoder readiness here
        // so the muxer does not block a full picture queue behind sound.
        let () = msg_send![&*input, setExpectsMediaDataInRealTime: Bool::YES];
        let () = msg_send![writer, addInput: &*input];
        Ok(input)
    }
}

fn file_url(path: &Path) -> Result<Retained<NSURL>> {
    let path = CString::new(path.as_os_str().as_bytes())
        .context("The video path contains a zero byte.")?;
    // SAFETY: NSURL copies this NUL-terminated filesystem path.
    Ok(unsafe {
        NSURL::fileURLWithFileSystemRepresentation_isDirectory_relativeToURL(
            NonNull::new(path.as_ptr().cast_mut()).expect("CString has storage"),
            false,
            None,
        )
    })
}

fn class(name: &CStr) -> &'static AnyClass {
    AnyClass::get(name).expect("AVFoundation is linked")
}

fn writer_error(writer: &AnyObject, problem: &str) -> anyhow::Error {
    // SAFETY: AVAssetWriter returns a retained NSError or nil through objc2.
    let error: Option<Retained<NSError>> = unsafe { msg_send![writer, error] };
    match error {
        Some(error) => anyhow::anyhow!("{problem} {}", error.localizedDescription()),
        None => anyhow::anyhow!("{problem}"),
    }
}

fn pcm_format() -> Result<CFRetained<CMAudioFormatDescription>> {
    let mut asbd = AudioStreamBasicDescription {
        mSampleRate: f64::from(SAMPLE_RATE),
        mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
        mBytesPerPacket: size_of::<Stereo>() as u32,
        mFramesPerPacket: 1,
        mBytesPerFrame: size_of::<Stereo>() as u32,
        mChannelsPerFrame: 2,
        mBitsPerChannel: 32,
        mReserved: 0,
    };
    let mut format = null();
    // SAFETY: CoreMedia copies the PCM layout. Null optional pointers are
    // paired with zero lengths. Success transfers ownership to this caller.
    unsafe {
        let status = CMAudioFormatDescriptionCreate(
            None,
            NonNull::from(&mut asbd),
            0,
            null(),
            0,
            null(),
            None,
            NonNull::from(&mut format),
        );
        retained(status, format.cast_mut(), "Describing the stereo samples")
    }
}

fn pcm_sample(
    format: &CMAudioFormatDescription,
    start: u64,
    samples: &[Stereo],
) -> Result<CFRetained<CMSampleBuffer>> {
    let sample_size = size_of::<Stereo>();
    let bytes = size_of_val(samples);
    let mut block = null_mut();
    let mut sample = null_mut();
    // SAFETY: CoreMedia allocates the block, then copies the PCM bytes.
    // The sample retains the block and format, and the timing and size
    // descriptors each describe every sample with one uniform entry.
    unsafe {
        let status = CMBlockBuffer::create_with_memory_block(
            None,
            null_mut(),
            bytes,
            None,
            null(),
            0,
            bytes,
            kCMBlockBufferAssureMemoryNowFlag,
            NonNull::from(&mut block),
        );
        let block = retained(status, block, "Allocating sound samples")?;
        let source = NonNull::from(samples).cast();
        let status = CMBlockBuffer::replace_data_bytes(source, &block, 0, bytes);
        ensure!(
            status == 0,
            "Could not copy sound samples (CoreMedia {status})."
        );
        let timing = CMSampleTimingInfo {
            duration: CMTime::new(1, SAMPLE_RATE as i32),
            presentationTimeStamp: CMTime::new(start as i64, SAMPLE_RATE as i32),
            decodeTimeStamp: kCMTimeInvalid,
        };
        let status = CMSampleBuffer::create_ready(
            None,
            Some(&block),
            Some(format),
            samples.len() as _,
            1,
            &timing,
            1,
            &sample_size,
            NonNull::from(&mut sample),
        );
        retained(status, sample, "Preparing sound samples")
    }
}

/// A successful Create call transfers ownership of a CF object.
unsafe fn retained<T: objc2_core_foundation::Type>(
    status: i32,
    pointer: *mut T,
    action: &str,
) -> Result<CFRetained<T>> {
    ensure!(status == 0, "{action} failed (Apple media error {status}).");
    let pointer = NonNull::new(pointer).with_context(|| format!("{action} returned no buffer."))?;
    // SAFETY: the caller passes a Create result, and we checked success.
    Ok(unsafe { CFRetained::from_raw(pointer) })
}

struct PixelLock<'a>(&'a CVPixelBuffer);

impl Drop for PixelLock<'_> {
    fn drop(&mut self) {
        // SAFETY: this guard only exists after a successful lock.
        unsafe { CVPixelBufferUnlockBaseAddress(self.0, CVPixelBufferLockFlags::empty()) };
    }
}

fn storage_size(settings: Settings) -> (u32, u32) {
    // The hardware codecs on each architecture have minimum raster sizes.
    // AVFoundation records the centred visible rectangle as the clean aperture.
    let (min_width, min_height) = if cfg!(target_arch = "aarch64") {
        (16, 16)
    } else {
        match settings.codec {
            Codec::H264 => (640, 480),
            Codec::Hevc => (160, 64),
        }
    };
    let (width, height) = settings.encoded_size();
    (width.max(min_width), height.max(min_height))
}

#[repr(C)]
struct ImageBuffer {
    data: *mut c_void,
    height: usize,
    width: usize,
    row_bytes: usize,
}

#[link(name = "Accelerate", kind = "framework")]
unsafe extern "C" {
    fn vImagePermuteChannels_ARGB8888(
        source: *const ImageBuffer,
        destination: *const ImageBuffer,
        order: *const u8,
        flags: u32,
    ) -> isize;
}

fn copy_pixels(pixel: &CVPixelBuffer, settings: Settings, source: &[u8]) -> Result<()> {
    // SAFETY: the writer owns this new packed buffer and has yet to append it.
    let status = unsafe { CVPixelBufferLockBaseAddress(pixel, CVPixelBufferLockFlags::empty()) };
    ensure!(
        status == 0,
        "The Mac's encoder picture could not be locked (CoreVideo {status})."
    );
    let _lock = PixelLock(pixel);
    let (width, height) = storage_size(settings);
    let (visible_width, visible_height) = settings.encoded_size();
    let stride = CVPixelBufferGetBytesPerRow(pixel);
    let base = CVPixelBufferGetBaseAddress(pixel).cast::<u8>();
    let span = stride
        .checked_mul(height as usize)
        .context("The encoder picture is too large.")?;
    let row_bytes = width as usize * 4;
    ensure!(
        !base.is_null()
            && stride >= row_bytes
            && span <= CVPixelBufferGetDataSize(pixel)
            && span <= isize::MAX as usize,
        "The Mac's encoder supplied incomplete picture storage."
    );
    let src_w = settings.width as usize;
    let src_h = settings.height as usize;
    let src_stride = src_w * 4;
    let left = (width - visible_width) as usize / 2 * 4;
    let top = (height - visible_height) as usize / 2;
    let end = left + src_stride;
    // SAFETY: dimensions above bound each active row inside the locked packed
    // pixel buffer, and Encoder::push checks the source length. The two
    // buffers do not alias. Copies extend initialised edge pixels and rows.
    unsafe {
        let start = base.add(top * stride + left);
        match settings.pixels {
            Pixels::Bgra => {
                for y in 0..src_h {
                    source
                        .as_ptr()
                        .add(y * src_stride)
                        .copy_to_nonoverlapping(start.add(y * stride), src_stride);
                }
            }
            Pixels::Rgba => {
                let input = ImageBuffer {
                    data: source.as_ptr().cast_mut().cast(),
                    width: src_w,
                    height: src_h,
                    row_bytes: src_stride,
                };
                let output = ImageBuffer {
                    data: start.cast(),
                    width: src_w,
                    height: src_h,
                    row_bytes: stride,
                };
                let status =
                    vImagePermuteChannels_ARGB8888(&input, &output, [2, 1, 0, 3].as_ptr(), 0);
                ensure!(
                    status == 0,
                    "The Mac could not convert the picture to BGRA (vImage {status})."
                );
            }
        }
        for y in top..top + src_h {
            let row = base.add(y * stride);
            for x in (0..left).step_by(4) {
                row.add(left).copy_to_nonoverlapping(row.add(x), 4);
            }
            for x in (end..row_bytes).step_by(4) {
                row.add(end - 4).copy_to_nonoverlapping(row.add(x), 4);
            }
        }
        for y in 0..top {
            base.add(top * stride)
                .copy_to_nonoverlapping(base.add(y * stride), row_bytes);
        }
        for y in top + src_h..height as usize {
            base.add((top + src_h - 1) * stride)
                .copy_to_nonoverlapping(base.add(y * stride), row_bytes);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "mac/tests.rs"]
mod tests;
