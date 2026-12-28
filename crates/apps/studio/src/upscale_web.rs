//! Disc packs live only on the computer that builds them.
const DESKTOP: &str = "Larger pictures need the desktop app";
#[derive(Default)]
pub(crate) struct Upscale { pub open_settings: bool }
#[path = "upscale_queue.rs"]
mod queue;
pub(crate) use queue::{Copies, Item, Summary};
impl Upscale {
    pub fn desktop(&self) -> bool {
        false
    }
    pub fn revision(&self) -> u64 {
        0
    }
    pub fn excluded(&self, _: &str) -> bool {
        false
    }
    pub fn excluded_pictures(&self) -> impl ExactSizeIterator<Item = &str> {
        std::iter::empty::<&str>()
    }
    pub fn exclude(&mut self, _: &str, _: bool) -> Result<(), String> {
        Err(DESKTOP.into())
    }
    pub fn last_exclusion(&self) -> Option<&str> { None }
    pub fn undo_exclusion(&mut self) -> Result<(), String> { Err(DESKTOP.into()) }
    pub fn running(&self) -> bool { false }
    pub fn cancel(&self) -> Result<(), String> { Err(DESKTOP.into()) }
    pub fn summary(&self, _: &str) -> Summary { Summary::default() }
    pub fn item(&self, _: usize) -> Option<Item> { None }
    pub fn position(&self, _: &str, _: &str, _: u32) -> Option<usize> { None }
    pub fn completed(&self, _: &str, _: &str, _: u32) -> bool { false }
    pub fn preview(
        &self,
        _: &str,
        _: &str,
        _: u32,
        _: u32,
        _: &[&[u8]],
        _: [u32; 2],
    ) -> Result<Copies, String> {
        Err(DESKTOP.into())
    }
}
pub(crate) fn panel(ui: &dear_imgui_rs::Ui, _: &mut crate::app::App, width: f32) {
    use crate::ui::kit::feedback::{self, Level};
    feedback::explain(ui, Level::Info, DESKTOP, width);
}

impl crate::app::App {
    pub(crate) fn recheck_upscale(&mut self) -> Result<(), String> { Err(DESKTOP.into()) }
    pub(crate) fn open_upscale_picture(&mut self, _: map::TagId, _: u32) -> Result<(), String> {
        Err(DESKTOP.into())
    }
}
