//! A made-up face in front of a camera that is not there, for a page that has
//! to be shown with a take on it: nobody is filmed and nothing is opened.

use body_camera::face::Event;
use body_camera::{CameraInfo, Picture};
use face_desk::made_up;

use super::super::App;
use super::{From, Step};

/// Of the flat pictures, in texels.
const SIZE: [u32; 2] = [160, 120];
/// Seconds without a word at the end, which stop the recording.
const QUIET: f64 = 2.0;

impl App {
    /// What Record does with a camera that is on, without one: the face counts
    /// in, says `seconds` of a line and is quiet.
    pub(crate) fn faces_act_out(&mut self, seconds: f64) -> Result<(), String> {
        self.faces_line()?;
        self.faces.from = Some(From::Camera(CameraInfo { id: "made-up".to_owned(), name: "A made-up face".to_owned() }));
        self.faces.step = Step::Record;
        self.faces.roll();
        let [width, height] = SIZE;
        for (observation, audio) in made_up::heard(seconds, QUIET) {
            let Some(face) = &observation.face else { continue };
            let picture = Picture { width, height, rgba: made_up::picture(face, SIZE) };
            self.faces_event(Event::Audio(audio));
            self.faces_event(Event::Frame { observation, picture });
            if !self.faces.busy() {
                break;
            }
        }
        Ok(())
    }
}
