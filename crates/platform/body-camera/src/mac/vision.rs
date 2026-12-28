use std::mem;
use std::ptr;

use mocap::{Frame, JOINTS, Joint};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, Bool, Sel};
use objc2::{msg_send, sel};
use objc2_core_media::CMSampleBuffer;
use objc2_core_video::{kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_32BGRA};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSString};

use super::picture::{self, Orientation};
use super::{class, describe, string_symbol};
use crate::queue::Sample;
use crate::{Event, Result, Untracked};

pub(super) fn video_settings() -> Retained<NSDictionary<NSString, NSNumber>> {
    // SAFETY: this CoreVideo constant is a CFString, toll-free bridged
    // with NSString, and has process lifetime.
    let key = unsafe { &*ptr::from_ref(kCVPixelBufferPixelFormatTypeKey).cast::<NSString>() };
    let format = NSNumber::numberWithUnsignedInt(kCVPixelFormatType_32BGRA);
    NSDictionary::from_slices(&[key], &[&*format])
}

/// A SIMD matrix's storage layout. We only pass it as an output pointer:
/// returning this Rust type by value would use a different ABI.
#[repr(C, align(16))]
#[derive(Default)]
struct Matrix([[f32; 4]; 4]);

type ReadPosition =
    unsafe extern "C-unwind" fn(&AnyObject, Sel, *mut Matrix, &NSString, *mut *mut NSError) -> Bool;

struct Observation<'a> {
    object: &'a AnyObject,
    read_position: ReadPosition,
}

impl<'a> Observation<'a> {
    fn new(object: &'a AnyObject) -> Result<Self> {
        let method = object
            .class()
            .instance_method(sel!(getCameraRelativePosition:forJointName:error:))
            .ok_or("Apple Vision did not supply camera-space joints.")?;
        // SAFETY: this is Vision's implementation of the exact Objective-C
        // method from VNObservation.h. The Rust signature has the same
        // pointer arguments and BOOL return as the SDK.
        let read_position = unsafe { mem::transmute::<_, ReadPosition>(method.implementation()) };
        Ok(Self {
            object,
            read_position,
        })
    }

    fn position(&self, joint: &NSString) -> Option<[f32; 3]> {
        let mut matrix = Matrix::default();
        let mut error = ptr::null_mut();
        // SAFETY: the aligned matrix is writable for the duration of the
        // call. Vision reads the caller's NSError slot even on success.
        let ok = unsafe {
            (self.read_position)(
                self.object,
                sel!(getCameraRelativePosition:forJointName:error:),
                &mut matrix,
                joint,
                &raw mut error,
            )
        };
        let [x, y, z, _] = matrix.0[3];
        (ok.as_bool() && [x, y, z].iter().all(|coordinate| coordinate.is_finite()))
            .then_some([x, y, z])
    }

    fn projected(&self, joint: &NSString) -> Option<[f32; 2]> {
        // SAFETY: these are the documented VNHumanBodyPose3DObservation
        // and VNPoint accessors. Vision gets a writable NSError out slot.
        unsafe {
            let mut error = ptr::null_mut::<NSError>();
            let point: Option<Retained<AnyObject>> = msg_send![
                self.object, pointInImageForJointName: joint, error: &raw mut error
            ];
            let point = point?;
            let x: f64 = msg_send![&*point, x];
            let y: f64 = msg_send![&*point, y];
            (x.is_finite() && y.is_finite()).then_some([x as f32, (1.0 - y) as f32])
        }
    }

    fn body_height(&self) -> Option<f32> {
        // SAFETY: bodyHeight is a float property on this Vision observation.
        let height: f32 = unsafe { msg_send![self.object, bodyHeight] };
        (height.is_finite() && height > 0.0).then_some(height)
    }
}

pub(super) struct Tracker {
    names: [&'static NSString; JOINTS],
    origin: Option<f64>,
    orientation: Orientation,
}

impl Tracker {
    pub fn new(orientation: Orientation) -> Result<Self> {
        let names = Joint::ALL
            .iter()
            .map(|&joint| {
                string_symbol(symbol(joint))
                    .ok_or_else(|| format!("Apple Vision did not supply the {joint:?} joint."))
            })
            .collect::<Result<Vec<_>>>()?;
        let names = names.try_into().expect("one name per joint");
        Ok(Self {
            names,
            origin: None,
            orientation,
        })
    }

    pub fn track(&mut self, sample: &CMSampleBuffer) -> Result<Sample> {
        // SAFETY: the sample is a live AVFoundation video sample and both
        // accessors only read its attachment and timestamp data.
        let (pixel, time) = unsafe {
            (
                sample.image_buffer(),
                sample.presentation_time_stamp().seconds(),
            )
        };
        let pixel = pixel.ok_or("The video sample did not contain a picture.")?;
        if !time.is_finite() {
            return Err("The video sample did not contain a timestamp.".into());
        }
        let time = time - *self.origin.get_or_insert(time);
        let picture = picture::make(&pixel, self.orientation)?;

        // SAFETY: create one Vision request for this sample. The typed
        // CVPixelBuffer and its orientation live through performRequests.
        let observation = unsafe {
            let request: Retained<AnyObject> =
                msg_send![class(c"VNDetectHumanBodyPose3DRequest"), new];
            let requests = NSArray::from_slice(&[&*request]);
            let options: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::new();
            let handler: Allocated<AnyObject> = msg_send![class(c"VNImageRequestHandler"), alloc];
            let handler: Retained<AnyObject> = msg_send![
                handler, initWithCVPixelBuffer: &*pixel, orientation: self.orientation as u32, options: &*options
            ];
            let done: std::result::Result<(), Retained<NSError>> =
                msg_send![&*handler, performRequests: &*requests, error: _];
            done.map_err(|error| {
                format!(
                    "Apple Vision could not read the pose. {}",
                    describe(Some(&error), "")
                )
            })?;
            let results: Option<Retained<NSArray<AnyObject>>> = msg_send![&*request, results];
            results.and_then(|results| results.firstObject())
        };
        if let Some((frame, height)) = observation
            .as_deref()
            .map(|object| self.frame(object, time))
            .transpose()?
            .flatten()
        {
            return Ok(Sample {
                event: Event::Frame { frame, picture },
                untracked: None,
                height,
            });
        }
        Ok(Sample {
            event: Event::NobodyThere,
            untracked: Some(Untracked { time, picture }),
            height: None,
        })
    }

    fn frame(&self, object: &AnyObject, time: f64) -> Result<Option<(Frame, Option<f32>)>> {
        let observation = Observation::new(object)?;
        let Some(root) = observation.position(self.names[Joint::Root as usize]) else {
            return Ok(None);
        };
        // Choose the Z sign that makes points in front of the lens have
        // negative Z, matching the public camera axes.
        let z_sign = if root[2] > 0.0 { -1.0 } else { 1.0 };
        let mut frame = Frame {
            time,
            root: [root[0], root[1], root[2] * z_sign],
            ..Frame::default()
        };
        for (index, name) in self.names.iter().enumerate() {
            let Some([x, y, z]) = observation.position(name) else {
                continue;
            };
            frame.joints[index] = [x - root[0], y - root[1], (z - root[2]) * z_sign];
            if let Some(flat) = observation.projected(name) {
                frame.flat[index] = flat.map(|coordinate| coordinate.clamp(0.0, 1.0));
                if flat
                    .iter()
                    .all(|coordinate| (0.0..=1.0).contains(coordinate))
                {
                    frame.seen[index] = 1.0;
                }
            }
        }
        Ok(Some((frame, observation.body_height())))
    }
}

fn symbol(joint: Joint) -> &'static std::ffi::CStr {
    match joint {
        Joint::Root => c"VNHumanBodyPose3DObservationJointNameRoot",
        Joint::Spine => c"VNHumanBodyPose3DObservationJointNameSpine",
        Joint::CenterShoulder => c"VNHumanBodyPose3DObservationJointNameCenterShoulder",
        Joint::CenterHead => c"VNHumanBodyPose3DObservationJointNameCenterHead",
        Joint::TopHead => c"VNHumanBodyPose3DObservationJointNameTopHead",
        Joint::LeftShoulder => c"VNHumanBodyPose3DObservationJointNameLeftShoulder",
        Joint::LeftElbow => c"VNHumanBodyPose3DObservationJointNameLeftElbow",
        Joint::LeftWrist => c"VNHumanBodyPose3DObservationJointNameLeftWrist",
        Joint::RightShoulder => c"VNHumanBodyPose3DObservationJointNameRightShoulder",
        Joint::RightElbow => c"VNHumanBodyPose3DObservationJointNameRightElbow",
        Joint::RightWrist => c"VNHumanBodyPose3DObservationJointNameRightWrist",
        Joint::LeftHip => c"VNHumanBodyPose3DObservationJointNameLeftHip",
        Joint::LeftKnee => c"VNHumanBodyPose3DObservationJointNameLeftKnee",
        Joint::LeftAnkle => c"VNHumanBodyPose3DObservationJointNameLeftAnkle",
        Joint::RightHip => c"VNHumanBodyPose3DObservationJointNameRightHip",
        Joint::RightKnee => c"VNHumanBodyPose3DObservationJointNameRightKnee",
        Joint::RightAnkle => c"VNHumanBodyPose3DObservationJointNameRightAnkle",
    }
}
