use std::ffi::CStr;
use std::sync::Arc;
use std::thread;

use objc2::rc::autoreleasepool;
use objc2::runtime::AnyClass;
use objc2_foundation::{NSError, NSString};

use crate::queue::Queue;
use crate::{CameraInfo, Event, From, Result};

mod camera;
pub(crate) mod face;
mod file;
mod picture;
mod vision;

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}
#[link(name = "Vision", kind = "framework")]
unsafe extern "C" {}

fn class(name: &CStr) -> &'static AnyClass {
    AnyClass::get(name).expect("a macOS framework class is missing")
}

/// Resolve NSString constants introduced after the executable's deployment
/// target. The frameworks are linked for the process lifetime.
fn string_symbol(name: &CStr) -> Option<&'static NSString> {
    // SAFETY: callers name exported NSString *const values from the SDK.
    unsafe {
        let address = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
        let symbol = address.cast::<*const NSString>().as_ref()?;
        (*symbol).as_ref()
    }
}

fn describe(error: Option<&NSError>, otherwise: &str) -> String {
    error.map_or_else(
        || otherwise.to_owned(),
        |error| error.localizedDescription().to_string(),
    )
}

fn vision_available() -> bool {
    AnyClass::get(c"VNDetectHumanBodyPose3DRequest").is_some()
}

pub(crate) type Held = Arc<Queue>;

pub(crate) fn cameras() -> Vec<CameraInfo> {
    if !vision_available() {
        return Vec::new();
    }
    autoreleasepool(|_| camera::cameras())
}

pub(crate) fn start(source: From) -> Result<Held> {
    if !vision_available() {
        return Err("Body capture needs macOS 14 or later.".into());
    }
    let queue = Arc::new(Queue::new(matches!(source, From::Camera(_))));
    let worker_queue = Arc::clone(&queue);
    thread::Builder::new()
        .name("body-camera".into())
        .spawn(move || {
            let result = autoreleasepool(|_| match source {
                From::Camera(id) => camera::run(&id, &worker_queue),
                From::File(path) => file::run(&path, &worker_queue),
            });
            match result {
                Ok(()) => worker_queue.finish(Event::Ended),
                Err(why) => worker_queue.finish(Event::Refused(why)),
            }
        })
        .map_err(|why| format!("The body capture worker could not start. {why}"))?;
    Ok(queue)
}
