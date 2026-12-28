//! The desktop's microphones, through `audio::input`.
use std::sync::mpsc::{Receiver, channel};

use audio::input::Microphone;
use audio::voice::{Devices, HostDevices};

use super::record::{Ear, Input};

/// The computer's list of microphones on its way: asking for it can take a
/// tenth of a second.
pub(super) type Listing = Receiver<Vec<Input>>;

pub(in crate::app) fn open(id: Option<&str>) -> Result<Box<dyn Ear + Send>, String> {
    Ok(Box::new(Microphone::open(id)))
}

pub(super) fn list() -> Listing {
    let (send, listing) = channel();
    std::thread::spawn(move || {
        let inputs = HostDevices.inputs().into_iter().map(|d| Input { id: d.id, name: d.name });
        let _ = send.send(inputs.collect());
    });
    listing
}

pub(super) fn listed(listing: &Listing) -> Option<Vec<Input>> {
    listing.try_recv().ok()
}

impl Ear for Microphone {
    fn format(&self) -> Option<Result<(u32, usize), String>> {
        Microphone::format(self).map(|f| f.map(|f| (f.rate, f.channels)))
    }

    fn heard(&mut self) -> Vec<f32> {
        Microphone::heard(self)
    }

    fn late_ms(&self) -> f64 {
        Microphone::late_ms(self)
    }

    fn lost(&self) -> Option<String> {
        Microphone::lost(self)
    }
}
