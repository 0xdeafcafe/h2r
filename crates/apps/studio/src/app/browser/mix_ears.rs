//! No microphone in the browser: the page is given none, so Record says why
//! and nothing of `app/mixes/record.rs` is ever on.
use super::record::{Ear, Input};

/// Said by the Sound screen's Record.
pub const NOT_HERE: &str = "Not in the browser: the page has no microphone. Import a WAV or a FLAC";

pub(super) struct Listing;

pub(in crate::app) fn open(_id: Option<&str>) -> Result<Box<dyn Ear + Send>, String> {
    Err(NOT_HERE.to_owned())
}

pub(super) fn list() -> Listing {
    Listing
}

pub(super) fn listed(_: &Listing) -> Option<Vec<Input>> {
    Some(Vec::new())
}
