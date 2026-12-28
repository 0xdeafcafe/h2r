//! Values shared by the desktop and browser picture screens. No paths to
//! pack files, image bytes for export or provider credentials.
use std::sync::Arc;
use crate::app::map_pack::Picture;

pub(crate) type Copies = [Option<Arc<Picture>>; 2];

#[derive(Default)]
pub(crate) struct Summary {
    pub phase: &'static str,
    pub busy: bool,
    pub scale: u32,
    pub complete: u64,
    pub total: u64,
    pub bytes: u64,
    pub seconds: [u64; 2],
    /// Bytes this job has written, and the seconds it has left by its pace.
    pub written: u64,
    pub left: Option<u64>,
    pub active: Option<usize>,
    pub next: Option<u32>,
    pub count: usize,
    pub seen: u64,
    pub refused: u64,
}

impl Summary {
    /// How long a build under way still takes, in words.
    pub fn left_words(&self) -> Option<String> {
        Some(match self.left?.div_ceil(60) {
            0 | 1 => "Less than a minute left".to_owned(),
            minutes => format!("About {minutes} min left"),
        })
    }
}

#[derive(Clone)]
pub(crate) struct Item {
    pub map: String,
    pub tag: String,
    pub image: u32,
    pub status: &'static str,
    pub picture: Option<Arc<Picture>>,
}
