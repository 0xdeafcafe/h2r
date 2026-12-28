use std::ffi::CStr;
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Bool, NSObjectProtocol};
use objc2::{AnyThread, DeclaredClass, define_class, extern_protocol, msg_send};
use objc2_core_media::CMSampleBuffer;
use objc2_foundation::{NSBundle, NSDictionary, NSError, NSObject, NSString, ns_string};

use crate::Result;
use crate::face::{Event, Queue};

use super::super::picture::Orientation;
use super::super::vision::video_settings;
use super::super::{class, describe, string_symbol};
use super::{audio, vision::Tracker};

pub(super) fn microphone() -> Option<String> {
    let media = string_symbol(c"AVMediaTypeAudio")?;
    // SAFETY: this is a device discovery query and does not open the input.
    unsafe {
        let device: Option<Retained<AnyObject>> =
            msg_send![class(c"AVCaptureDevice"), defaultDeviceWithMediaType: media];
        let name: Retained<NSString> = msg_send![&*device?, localizedName];
        Some(name.to_string())
    }
}

fn authorise(media: &NSString, device: &str, usage: &NSString, queue: &Arc<Queue>) -> Result<bool> {
    // SAFETY: media is one of AVFoundation's video or audio types.
    let status: isize =
        unsafe { msg_send![class(c"AVCaptureDevice"), authorizationStatusForMediaType: media] };
    match status {
        3 => Ok(true),
        0 => {
            let described = NSBundle::mainBundle()
                .objectForInfoDictionaryKey(usage)
                .and_then(|value| value.downcast::<NSString>().ok())
                .is_some_and(|description| !description.is_empty());
            if !described {
                return Err(format!(
                    "The app needs a {device} usage description before macOS can ask for access."
                ));
            }
            if queue.closed() {
                return Ok(false);
            }
            let waiting = queue.clone();
            let callback = RcBlock::new(move |granted: Bool| waiting.permission(granted.as_bool()));
            // SAFETY: AVFoundation copies this completion block and passes a BOOL.
            unsafe {
                let () = msg_send![
                    class(c"AVCaptureDevice"), requestAccessForMediaType: media, completionHandler: &*callback
                ];
            }
            match queue.wait_for_permission() {
                Some(true) => Ok(true),
                Some(false) => Err(format!(
                    "{device} access was declined. Allow it in System Settings under Privacy & Security."
                )),
                None => Ok(false),
            }
        }
        _ => Err(format!(
            "The app needs {device} access. Check System Settings under Privacy & Security."
        )),
    }
}

struct DelegateState {
    queue: Arc<Queue>,
    tracker: Option<Mutex<Tracker>>,
}

extern_protocol!(
    // SAFETY: the capture data outputs implement the callbacks documented by AVFoundation.
    unsafe trait AVCaptureVideoDataOutputSampleBufferDelegate: NSObjectProtocol {}
);
extern_protocol!(
    // SAFETY: the audio output uses the same CMSampleBuffer callback signature.
    unsafe trait AVCaptureAudioDataOutputSampleBufferDelegate: NSObjectProtocol {}
);

define_class!(
    // SAFETY: NSObject has no subclass obligations. Each retained delegate
    // receives samples on its own serial dispatch queue.
    #[unsafe(super = NSObject)]
    #[name = "H2FaceCaptureSampleDelegate"]
    #[ivars = DelegateState]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}
    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for Delegate {}
    unsafe impl AVCaptureAudioDataOutputSampleBufferDelegate for Delegate {}

    impl Delegate {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        fn received(&self, _output: &AnyObject, sample: &CMSampleBuffer, _connection: &AnyObject) {
            let state = self.ivars();
            if state.queue.closed() { return }
            let event = autoreleasepool(|_| match &state.tracker {
                Some(tracker) => tracker.lock().unwrap().read(sample),
                None => audio::read(sample).map(Event::Audio),
            });
            match event {
                Ok(event) => { state.queue.publish(event); }
                Err(why) => state.queue.fail(why),
            }
        }
    }
);

pub fn run(id: &str, queue: &Arc<Queue>) -> Result<()> {
    let video = string_symbol(c"AVMediaTypeVideo").ok_or("Video input is unavailable.")?;
    let audio = string_symbol(c"AVMediaTypeAudio").ok_or("Audio input is unavailable.")?;
    let id = NSString::from_str(id);
    // SAFETY: discovery looks up devices without opening them. Both inputs
    // and both outputs share the capture session's clock.
    unsafe {
        let camera: Option<Retained<AnyObject>> =
            msg_send![class(c"AVCaptureDevice"), deviceWithUniqueID: &*id];
        let camera = camera.ok_or("That camera is no longer available.")?;
        let is_camera: Bool = msg_send![&*camera, hasMediaType: video];
        if !is_camera.as_bool() {
            return Err("That device is not a camera.".into());
        }
        let microphone: Option<Retained<AnyObject>> =
            msg_send![class(c"AVCaptureDevice"), defaultDeviceWithMediaType: audio];
        let microphone = microphone.ok_or("There is no default microphone.")?;
        let tracker = Tracker::new(Orientation::Up)?;
        let pcm_settings = audio::settings()?;
        if !authorise(
            video,
            "Camera",
            ns_string!("NSCameraUsageDescription"),
            queue,
        )? || !authorise(
            audio,
            "Microphone",
            ns_string!("NSMicrophoneUsageDescription"),
            queue,
        )? || queue.closed()
        {
            return Ok(());
        }
        let session: Retained<AnyObject> = msg_send![class(c"AVCaptureSession"), new];
        add_input(&session, &camera, "camera")?;
        add_input(&session, &microphone, "microphone")?;
        let pictures: Retained<AnyObject> = msg_send![class(c"AVCaptureVideoDataOutput"), new];
        let voice: Retained<AnyObject> = msg_send![class(c"AVCaptureAudioDataOutput"), new];
        let () = msg_send![&*pictures, setVideoSettings: &*video_settings()];
        let () = msg_send![&*pictures, setAlwaysDiscardsLateVideoFrames: Bool::YES];
        let () = msg_send![&*voice, setAudioSettings: &*pcm_settings];
        add_output(&session, &pictures, "camera")?;
        add_output(&session, &voice, "microphone")?;
        let connection: Option<Retained<AnyObject>> =
            msg_send![&*pictures, connectionWithMediaType: video];
        if let Some(connection) = connection {
            let mirrored: Bool = msg_send![&*connection, isVideoMirroringSupported];
            if mirrored.as_bool() {
                let () = msg_send![&*connection, setAutomaticallyAdjustsVideoMirroring: Bool::NO];
                let () = msg_send![&*connection, setVideoMirrored: Bool::NO];
            }
        }
        let _picture_callback = Callback::attach(&pictures, queue, Some(tracker));
        let _sound_callback = Callback::attach(&voice, queue, None);
        let _runtime_error = observe(&session, c"AVCaptureSessionRuntimeErrorNotification", queue);
        let _stopped = observe(
            &session,
            c"AVCaptureSessionDidStopRunningNotification",
            queue,
        );
        if !queue.closed() {
            let () = msg_send![&*session, startRunning];
            let running: Bool = msg_send![&*session, isRunning];
            if !running.as_bool() {
                queue.fail("The camera and microphone did not start.".into());
            }
        }
        queue.wait_to_stop();
        let () = msg_send![&*session, stopRunning];
    }
    Ok(())
}

fn add_input(session: &AnyObject, device: &AnyObject, name: &str) -> Result<()> {
    // SAFETY: the capture device and session are owned by this worker.
    unsafe {
        let input: std::result::Result<Retained<AnyObject>, Retained<NSError>> =
            msg_send![class(c"AVCaptureDeviceInput"), deviceInputWithDevice: device, error: _];
        let input = input.map_err(|error| {
            format!(
                "The {name} could not be opened. {}",
                describe(Some(&error), "")
            )
        })?;
        let supported: Bool = msg_send![session, canAddInput: &*input];
        if !supported.as_bool() {
            return Err(format!("The {name} could not be connected."));
        }
        let () = msg_send![session, addInput: &*input];
    }
    Ok(())
}

fn add_output(session: &AnyObject, output: &AnyObject, name: &str) -> Result<()> {
    // SAFETY: the capture output and session are owned by this worker.
    unsafe {
        let supported: Bool = msg_send![session, canAddOutput: output];
        if !supported.as_bool() {
            return Err(format!("The {name} cannot supply samples."));
        }
        let () = msg_send![session, addOutput: output];
    }
    Ok(())
}

struct Callback<'a> {
    output: &'a AnyObject,
    _delegate: Retained<Delegate>,
    dispatch: dispatch2::DispatchRetained<DispatchQueue>,
}

impl<'a> Callback<'a> {
    fn attach(output: &'a AnyObject, queue: &Arc<Queue>, tracker: Option<Tracker>) -> Self {
        let name = if tracker.is_some() {
            "h2.face.vision"
        } else {
            "h2.face.voice"
        };
        let dispatch = DispatchQueue::new(name, None);
        // SAFETY: both AVFoundation delegates expect the sample method
        // implemented above. This guard retains the delegate until detached.
        unsafe {
            let delegate = Delegate::alloc().set_ivars(DelegateState {
                queue: queue.clone(),
                tracker: tracker.map(Mutex::new),
            });
            let delegate: Retained<Delegate> = msg_send![super(delegate), init];
            let () = msg_send![output, setSampleBufferDelegate: &*delegate, queue: &*dispatch];
            Self {
                output,
                _delegate: delegate,
                dispatch,
            }
        }
    }
}

impl Drop for Callback<'_> {
    fn drop(&mut self) {
        // SAFETY: clear the callback before dropping it, then drain the
        // serial queue from the capture worker.
        unsafe {
            let () = msg_send![
                self.output, setSampleBufferDelegate: Option::<&AnyObject>::None,
                queue: Option::<&DispatchQueue>::None
            ];
        }
        self.dispatch.exec_sync(|| {});
    }
}

struct Observer {
    centre: Retained<AnyObject>,
    token: Retained<AnyObject>,
}

impl Drop for Observer {
    fn drop(&mut self) {
        // SAFETY: the token belongs to this notification centre.
        unsafe {
            let () = msg_send![&*self.centre, removeObserver: &*self.token];
        }
    }
}

fn observe(session: &AnyObject, name: &CStr, queue: &Arc<Queue>) -> Option<Observer> {
    let name = string_symbol(name)?;
    let queue = queue.clone();
    let handler = RcBlock::new(move |note: *mut AnyObject| {
        autoreleasepool(|_| {
            // SAFETY: this block receives notifications about this capture session.
            let error = unsafe {
                let note = note.as_ref();
                note.and_then(|note| {
                    let info: Option<Retained<NSDictionary<NSString, NSError>>> =
                        msg_send![note, userInfo];
                    info.and_then(|info| {
                        info.objectForKey(string_symbol(c"AVCaptureSessionErrorKey")?)
                    })
                })
            };
            queue.fail(describe(
                error.as_deref(),
                "The camera and microphone stopped sending samples.",
            ));
        });
    });
    // SAFETY: NSNotificationCenter copies the block until the guard drops.
    unsafe {
        let centre: Retained<AnyObject> = msg_send![class(c"NSNotificationCenter"), defaultCenter];
        let token: Retained<AnyObject> = msg_send![
            &*centre, addObserverForName: name, object: session,
            queue: Option::<&AnyObject>::None, usingBlock: &*handler
        ];
        Some(Observer { centre, token })
    }
}
