use mocap::face::{FaceFrame, Landmarks, Observation, Point, Region};
use objc2::msg_send;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool, MessageReceiver, Sel};
use objc2::sel;
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_core_media::CMSampleBuffer;
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSString};

use crate::Result;
use crate::face::Event;

use super::super::picture::{self, Orientation};
use super::super::{class, describe};

pub struct Tracker {
    rectangles: Retained<AnyObject>,
    request: Retained<AnyObject>,
    orientation: Orientation,
    past: Option<[f32; 4]>,
}

pub(super) fn supported() -> bool {
    let Some(landmark) = AnyClass::get(c"VNDetectFaceLandmarksRequest") else {
        return false;
    };
    let Some(rectangles) = AnyClass::get(c"VNDetectFaceRectanglesRequest") else {
        return false;
    };
    // SAFETY: these are Vision's class capability queries. Revision 3 of
    // face rectangles is the first that supplies pitch.
    unsafe {
        let revisions: Retained<AnyObject> = msg_send![rectangles, supportedRevisions];
        let pitch: Bool = msg_send![&*revisions, containsIndex: 3usize];
        let has_constellations: Bool =
            msg_send![landmark, respondsToSelector: sel!(revision:supportsConstellation:)];
        has_constellations.as_bool() && pitch.as_bool() && {
            let supported: Bool =
                msg_send![landmark, revision: 3usize, supportsConstellation: 2usize];
            supported.as_bool()
        }
    }
}

impl Tracker {
    pub fn new(orientation: Orientation) -> Result<Self> {
        if !supported() {
            return Err(
                "Face capture needs Apple Vision with 76-point face landmarks and head pitch."
                    .into(),
            );
        }
        // SAFETY: these values name the documented 76-point Vision request.
        unsafe {
            let rectangles: Retained<AnyObject> =
                msg_send![class(c"VNDetectFaceRectanglesRequest"), new];
            let () = msg_send![&*rectangles, setRevision: 3usize];
            let request: Retained<AnyObject> =
                msg_send![class(c"VNDetectFaceLandmarksRequest"), new];
            let () = msg_send![&*request, setRevision: 3usize];
            let () = msg_send![&*request, setConstellation: 2usize];
            Ok(Self {
                rectangles,
                request,
                orientation,
                past: None,
            })
        }
    }

    pub fn read(&mut self, sample: &CMSampleBuffer) -> Result<Event> {
        // SAFETY: this worker owns the request. The buffer, request and
        // handler live until Vision has returned its observations.
        unsafe {
            let time = sample.presentation_time_stamp().seconds();
            let duration = sample.duration().seconds();
            let duration = (duration.is_finite() && duration > 0.0).then_some(duration);
            if !time.is_finite() {
                return Err("The face picture has no timestamp.".into());
            }
            let pixel = sample
                .image_buffer()
                .ok_or("The face sample has no picture.")?;
            let picture = picture::make(&pixel, self.orientation)?;
            let aspect = picture.width as f32 / picture.height as f32;
            let options: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::new();
            let handler: Allocated<AnyObject> = msg_send![class(c"VNImageRequestHandler"), alloc];
            let handler: Retained<AnyObject> = msg_send![
                handler, initWithCVPixelBuffer: &*pixel, orientation: self.orientation as u32, options: &*options
            ];
            let rectangles = perform(&handler, &self.rectangles)?;
            let chosen = rectangles.as_deref().and_then(|faces| self.select(faces));
            let face = if let Some((rectangle, bounds)) = chosen {
                let input = NSArray::from_slice(&[&*rectangle]);
                let () = msg_send![&*self.request, setInputFaceObservations: &*input];
                let results = perform(&handler, &self.request);
                let () =
                    msg_send![&*self.request, setInputFaceObservations: Option::<&AnyObject>::None];
                results?
                    .and_then(|faces| faces.firstObject())
                    .and_then(|face| read_face(&face, &rectangle, time, aspect, bounds))
            } else {
                None
            };
            self.past = face.as_ref().map(|face| face.bounds).or(self.past);
            Ok(Event::Frame {
                observation: Observation {
                    time,
                    duration,
                    face,
                },
                picture,
            })
        }
    }

    fn select(&self, faces: &NSArray<AnyObject>) -> Option<(Retained<AnyObject>, [f32; 4])> {
        // Prefer the previously tracked face, then the largest remaining face.
        let overlap = |b: [f32; 4]| {
            self.past.map_or(0.0, |a| {
                let x = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
                let y = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
                let area = x.max(0.0) * y.max(0.0);
                area / (a[2] * a[3] + b[2] * b[3] - area)
            })
        };
        faces
            .to_vec()
            .into_iter()
            .filter_map(|face| {
                let box_in_picture = bounds(&face)?;
                Some((face, box_in_picture))
            })
            .max_by(|(_, a), (_, b)| {
                let score = |b: [f32; 4]| 2.0 * overlap(b) + b[2] * b[3];
                score(*a).total_cmp(&score(*b))
            })
    }
}

fn perform(
    handler: &AnyObject,
    request: &AnyObject,
) -> Result<Option<Retained<NSArray<AnyObject>>>> {
    // SAFETY: both objects belong to this worker and describe the same picture.
    unsafe {
        let requests = NSArray::from_slice(&[request]);
        let result: std::result::Result<(), Retained<NSError>> =
            msg_send![handler, performRequests: &*requests, error: _];
        result.map_err(|error| {
            format!(
                "Apple Vision could not read the face. {}",
                describe(Some(&error), "")
            )
        })?;
        Ok(msg_send![request, results])
    }
}

fn read_face(
    face: &AnyObject,
    rectangle: &AnyObject,
    time: f64,
    aspect: f32,
    bounds: [f32; 4],
) -> Option<FaceFrame> {
    // SAFETY: results of this request are VNFaceObservation objects.
    unsafe {
        let points: Option<Retained<AnyObject>> = msg_send![face, landmarks];
        let points = points?;
        let confidence: f32 = msg_send![&*points, confidence];
        let angles = [sel!(roll), sel!(yaw), sel!(pitch)].map(|selector| {
            let present: Bool = msg_send![rectangle, respondsToSelector: selector];
            if !present.as_bool() {
                return None;
            }
            let angle: *mut NSNumber = rectangle.send_message(selector, ());
            let angle = Retained::retain(angle);
            angle
                .map(|angle| angle.floatValue())
                .filter(|angle| angle.is_finite())
        });
        let read = |selector| region(&points, selector, bounds, confidence);
        Some(FaceFrame {
            time,
            bounds,
            aspect,
            angles,
            points: Landmarks {
                all: read(sel!(allPoints)),
                contour: read(sel!(faceContour)),
                inner_lips: read(sel!(innerLips)),
                outer_lips: read(sel!(outerLips)),
                eyes: [read(sel!(leftEye)), read(sel!(rightEye))],
                brows: [read(sel!(leftEyebrow)), read(sel!(rightEyebrow))],
                pupils: [read(sel!(leftPupil)), read(sel!(rightPupil))],
                nose: read(sel!(nose)),
                nose_crest: read(sel!(noseCrest)),
                median_line: read(sel!(medianLine)),
            },
        })
    }
}

fn bounds(observation: &AnyObject) -> Option<[f32; 4]> {
    // SAFETY: the observation is a VNFaceObservation.
    let rect: CGRect = unsafe { msg_send![observation, boundingBox] };
    let x = rect.origin.x as f32;
    let y = (1.0 - rect.origin.y - rect.size.height) as f32;
    let w = rect.size.width as f32;
    let h = rect.size.height as f32;
    let left = x.clamp(0.0, 1.0);
    let top = y.clamp(0.0, 1.0);
    let size = [
        (x + w).clamp(0.0, 1.0) - left,
        (y + h).clamp(0.0, 1.0) - top,
    ];
    (size[0] > 0.0 && size[1] > 0.0).then_some([x, y, w, h])
}

fn region(points: &AnyObject, selector: Sel, bounds: [f32; 4], confidence: f32) -> Region {
    // SAFETY: the selectors are VNFaceLandmarks2D region accessors. The
    // normalised point pointer is borrowed from the retained region.
    unsafe {
        let object: *mut AnyObject = points.send_message(selector, ());
        let object = Retained::retain(object);
        let Some(object) = object else {
            return Region::default();
        };
        let count: usize = msg_send![&*object, pointCount];
        let positions: *const CGPoint = msg_send![&*object, normalizedPoints];
        if positions.is_null() || !(1..=76).contains(&count) {
            return Region::default();
        }
        let estimates: Option<Retained<NSArray<NSNumber>>> =
            msg_send![&*object, precisionEstimatesPerPoint];
        let precision = estimates.map_or_else(Vec::new, |estimates| {
            estimates
                .to_vec()
                .iter()
                .map(|value| value.floatValue())
                .collect()
        });
        let [left, top, width, height] = bounds;
        let points: Vec<_> = std::slice::from_raw_parts(positions, count)
            .iter()
            .map(|p| {
                let x = p.x as f32;
                let y = 1.0 - p.y as f32;
                Point {
                    picture: [
                        (left + x * width).clamp(0.0, 1.0),
                        (top + y * height).clamp(0.0, 1.0),
                    ],
                    face: [x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)],
                }
            })
            .collect();
        Region {
            points,
            confidence: confidence.clamp(0.0, 1.0),
            precision,
        }
    }
}
