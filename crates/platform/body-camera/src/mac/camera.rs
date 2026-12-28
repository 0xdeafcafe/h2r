use std::sync::{Arc, Mutex};

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Bool, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DeclaredClass, define_class, extern_protocol, msg_send};
use objc2_core_media::CMSampleBuffer;
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSError, NSObject, NSString, ns_string};

use super::picture::Orientation;
use super::vision::{Tracker, video_settings};
use super::{class, describe, string_symbol};
use crate::queue::Queue;
use crate::{CameraInfo, Result};

const AUTH_NOT_DETERMINED: isize = 0;
const AUTH_GRANTED: isize = 3;

pub(super) fn cameras() -> Vec<CameraInfo> {
    let types: Vec<_> = [
        c"AVCaptureDeviceTypeBuiltInWideAngleCamera",
        c"AVCaptureDeviceTypeExternal",
        c"AVCaptureDeviceTypeContinuityCamera",
    ]
    .into_iter()
    .filter_map(string_symbol)
    .collect();
    let types = NSArray::from_slice(&types);
    let Some(video_type) = string_symbol(c"AVMediaTypeVideo") else {
        return Vec::new();
    };
    // SAFETY: discovery only enumerates devices. Zero names the
    // unspecified position (either front or rear).
    unsafe {
        let discovery: Retained<AnyObject> = msg_send![
            class(c"AVCaptureDeviceDiscoverySession"),
            discoverySessionWithDeviceTypes: &*types,
            mediaType: video_type,
            position: 0isize
        ];
        let devices: Retained<NSArray<AnyObject>> = msg_send![&*discovery, devices];
        devices
            .to_vec()
            .iter()
            .map(|device| {
                let id: Retained<NSString> = msg_send![&**device, uniqueID];
                let name: Retained<NSString> = msg_send![&**device, localizedName];
                CameraInfo {
                    id: id.to_string(),
                    name: name.to_string(),
                }
            })
            .collect()
    }
}

fn authorise(video_type: &NSString, queue: &Arc<Queue>) -> Result<bool> {
    // SAFETY: AVMediaTypeVideo is one of the values accepted by this method.
    let status: isize = unsafe {
        msg_send![class(c"AVCaptureDevice"), authorizationStatusForMediaType: video_type]
    };
    match status {
        AUTH_GRANTED => Ok(true),
        AUTH_NOT_DETERMINED => {
            let has_description = NSBundle::mainBundle()
                .objectForInfoDictionaryKey(ns_string!("NSCameraUsageDescription"))
                .and_then(|description| description.downcast::<NSString>().ok())
                .is_some_and(|description| !description.is_empty());
            if !has_description {
                return Err("The app needs a camera usage description before macOS can ask for camera access.".into());
            }
            if queue.closed() {
                return Ok(false);
            }
            let permissions = Arc::clone(queue);
            let completed = RcBlock::new(move |granted: Bool| {
                permissions.camera_permission(granted.as_bool());
            });
            // SAFETY: AVFoundation copies the block into its asynchronous
            // permission request and calls it with an Objective-C BOOL.
            unsafe {
                let () = msg_send![
                    class(c"AVCaptureDevice"),
                    requestAccessForMediaType: video_type,
                    completionHandler: &*completed
                ];
            }
            match queue.wait_for_camera_permission() {
                Some(true) => Ok(true),
                Some(false) => Err("Camera access was declined. Allow it in System Settings under Privacy & Security, Camera.".into()),
                None => Ok(false),
            }
        }
        _ => Err("The app does not have camera access. Check System Settings under Privacy & Security, Camera.".into()),
    }
}

struct DelegateState {
    queue: Arc<Queue>,
    tracker: Mutex<Tracker>,
}

extern_protocol!(
    // SAFETY: this is AVFoundation's protocol of optional video callbacks.
    unsafe trait AVCaptureVideoDataOutputSampleBufferDelegate: NSObjectProtocol {}
);

define_class!(
    // SAFETY: NSObject has no subclass obligations. The serial dispatch
    // queue owns calls into this delegate and the ivars use Rust locks.
    #[unsafe(super = NSObject)]
    #[name = "H2BodyCameraSampleDelegate"]
    #[ivars = DelegateState]
    struct Delegate;

    // SAFETY: NSObject provides its protocol methods, and the optional
    // AVFoundation callback implemented below matches the SDK signature.
    unsafe impl NSObjectProtocol for Delegate {}
    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for Delegate {}

    impl Delegate {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        fn received(&self, _output: &AnyObject, sample: &CMSampleBuffer, _connection: &AnyObject) {
            let state = self.ivars();
            if state.queue.closed() {
                return;
            }
            let result = autoreleasepool(|_| state.tracker.lock().unwrap().track(sample));
            match result {
                Ok(frame) => { state.queue.send(frame); }
                Err(why) => state.queue.camera_failed(why),
            }
        }
    }
);

pub(super) fn run(id: &str, queue: &Arc<Queue>) -> Result<()> {
    let video_type = string_symbol(c"AVMediaTypeVideo").ok_or("Video input is unavailable.")?;
    let id = NSString::from_str(id);
    // SAFETY: looking up a previously discovered camera does not open it.
    let device: Option<Retained<AnyObject>> =
        unsafe { msg_send![class(c"AVCaptureDevice"), deviceWithUniqueID: &*id] };
    let device = device.ok_or("That camera is no longer available.")?;
    // SAFETY: hasMediaType only queries the capture device.
    let is_video: Bool = unsafe { msg_send![&*device, hasMediaType: video_type] };
    if !is_video.as_bool() {
        return Err("That device is not a camera.".into());
    }
    if !authorise(video_type, queue)? || queue.closed() {
        return Ok(());
    }

    let tracker = Tracker::new(Orientation::Up)?;
    let dispatch = DispatchQueue::new("h2recomp.body-camera.vision", None);
    let settings = video_settings();
    // SAFETY: the session and its inputs and output are configured on this
    // worker. A retained delegate receives callbacks on the separate serial
    // queue. The delegate sees only video sample buffers until drained.
    unsafe {
        let input: std::result::Result<Retained<AnyObject>, Retained<NSError>> =
            msg_send![class(c"AVCaptureDeviceInput"), deviceInputWithDevice: &*device, error: _];
        let input = input.map_err(|error| {
            format!(
                "The camera could not be opened. {}",
                describe(Some(&error), "")
            )
        })?;
        let output: Retained<AnyObject> = msg_send![class(c"AVCaptureVideoDataOutput"), new];
        let session: Retained<AnyObject> = msg_send![class(c"AVCaptureSession"), new];
        let () = msg_send![&*output, setVideoSettings: &*settings];
        let () = msg_send![&*output, setAlwaysDiscardsLateVideoFrames: Bool::YES];
        let can_add: Bool = msg_send![&*session, canAddInput: &*input];
        if !can_add.as_bool() {
            return Err("The camera could not be connected.".into());
        }
        let () = msg_send![&*session, addInput: &*input];
        let can_add: Bool = msg_send![&*session, canAddOutput: &*output];
        if !can_add.as_bool() {
            return Err("The camera cannot supply pictures to body capture.".into());
        }
        let () = msg_send![&*session, addOutput: &*output];

        let delegate = Delegate::alloc().set_ivars(DelegateState {
            queue: Arc::clone(queue),
            tracker: Mutex::new(tracker),
        });
        let delegate: Retained<Delegate> = msg_send![super(delegate), init];
        let callback: &ProtocolObject<dyn AVCaptureVideoDataOutputSampleBufferDelegate> =
            ProtocolObject::from_ref(&*delegate);
        let () = msg_send![&*output, setSampleBufferDelegate: callback, queue: &*dispatch];
        let connection: Option<Retained<AnyObject>> =
            msg_send![&*output, connectionWithMediaType: video_type];
        if let Some(connection) = connection {
            let supports_mirror: Bool = msg_send![&*connection, isVideoMirroringSupported];
            if supports_mirror.as_bool() {
                let () = msg_send![&*connection, setAutomaticallyAdjustsVideoMirroring: Bool::NO];
                let () = msg_send![&*connection, setVideoMirrored: Bool::NO];
            }
        }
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
                queue.camera_failed("The camera did not start.".into());
            }
        }
        queue.until_closed();
        let () = msg_send![&*session, stopRunning];
        let () = msg_send![
            &*output,
            setSampleBufferDelegate:
                Option::<&ProtocolObject<dyn AVCaptureVideoDataOutputSampleBufferDelegate>>::None,
            queue: Option::<&DispatchQueue>::None
        ];
        dispatch.exec_sync(|| {});
    }
    Ok(())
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

fn observe(session: &AnyObject, name: &std::ffi::CStr, sender: &Arc<Queue>) -> Option<Observer> {
    let name = string_symbol(name)?;
    let sender = Arc::clone(sender);
    let handler = RcBlock::new(move |notification: *mut AnyObject| {
        autoreleasepool(|_| {
            // SAFETY: this handler only receives the session's AVFoundation
            // notifications. The error key, if present, contains an NSError.
            let error = unsafe {
                let notification = notification.as_ref();
                let Some(notification) = notification else {
                    return;
                };
                let info: Option<Retained<NSDictionary<NSString, NSError>>> =
                    msg_send![notification, userInfo];
                info.and_then(|info| info.objectForKey(string_symbol(c"AVCaptureSessionErrorKey")?))
            };
            sender.camera_failed(describe(
                error.as_deref(),
                "The camera stopped sending pictures.",
            ));
        });
    });
    // SAFETY: NSNotificationCenter copies the block and delivering on a nil
    // operation queue calls it on the posting thread.
    unsafe {
        let centre: Retained<AnyObject> = msg_send![class(c"NSNotificationCenter"), defaultCenter];
        let token: Retained<AnyObject> = msg_send![
            &*centre,
            addObserverForName: name,
            object: session,
            queue: Option::<&AnyObject>::None,
            usingBlock: &*handler
        ];
        Some(Observer { centre, token })
    }
}

#[cfg(test)]
mod tests {
    use objc2::runtime::AnyProtocol;
    use objc2::{ClassType, sel};

    use super::*;

    #[test]
    fn sample_delegate_registers_with_avfoundation() {
        let protocol = AnyProtocol::get(c"AVCaptureVideoDataOutputSampleBufferDelegate")
            .expect("AVFoundation capture protocol");
        let delegate = Delegate::class();
        assert!(delegate.conforms_to(protocol));
        delegate
            .verify_sel::<(&AnyObject, &CMSampleBuffer, &AnyObject), ()>(
                sel!(captureOutput:didOutputSampleBuffer:fromConnection:),
            )
            .expect("AVFoundation capture callback");
    }
}
