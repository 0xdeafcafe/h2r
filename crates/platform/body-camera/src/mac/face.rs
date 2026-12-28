use std::{sync::Arc, thread};

use objc2::rc::autoreleasepool;

use crate::face::{Queue, Session};
use crate::{CameraInfo, From, Result};

mod audio;
mod camera;
mod file;
mod vision;

pub(crate) fn cameras() -> Vec<CameraInfo> {
    if supported() {
        autoreleasepool(|_| super::camera::cameras())
    } else {
        Vec::new()
    }
}

pub(crate) fn supported() -> bool {
    autoreleasepool(|_| vision::supported())
}

pub(crate) fn microphone() -> Option<String> {
    autoreleasepool(|_| camera::microphone())
}

pub(crate) fn start(source: From) -> Result<Session> {
    let queue = Arc::new(Queue::new(matches!(source, From::Camera(_))));
    let worker = queue.clone();
    thread::Builder::new()
        .name("face-capture".into())
        .spawn(move || {
            let result = autoreleasepool(|_| match source {
                From::Camera(id) => camera::run(&id, &worker),
                From::File(path) => file::run(&path, &worker),
            });
            worker.finish(result);
        })
        .map_err(|why| format!("The face capture worker could not start. {why}"))?;
    Ok(Session { queue })
}
