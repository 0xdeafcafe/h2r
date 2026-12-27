//! Disc packs live only on the computer that builds them.
const DESKTOP: &str = "Larger pictures need the desktop app";
#[derive(Default)]
pub(crate) struct Upscale;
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
    pub fn exclude(&mut self, _: &str, _: bool) -> Result<(), String> {
        Err(DESKTOP.into())
    }
    pub fn preview(
        &self,
        _: &str,
        _: &str,
        _: u32,
        _: u32,
        _: &[&[u8]],
    ) -> Result<(u32, u32, Vec<u8>), String> {
        Err(DESKTOP.into())
    }
}
pub(crate) fn panel(ui: &dear_imgui_rs::Ui, _: &mut crate::app::App, width: f32) {
    use crate::ui::kit::feedback::{self, Level};
    feedback::explain(ui, Level::Info, DESKTOP, width);
}
