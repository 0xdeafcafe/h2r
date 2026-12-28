//! The native offscreen paint measurement does not run in the browser.

use dear_imgui_rs::{StyleColor, Ui};

use crate::theme::Paint;

type Rect = [f32; 4];

pub(crate) struct Role;

pub(crate) fn role(_: &'static str) -> Role {
    Role
}
pub(crate) fn active() -> bool {
    false
}
pub(crate) fn vertices(_: &Paint) -> Option<i32> {
    None
}
pub(crate) fn drawn_text(_: &Paint, _: [f32; 2], _: &str, _: u32) {}
pub(crate) fn text_run(_: &Paint, _: Rect, _: &str, _: u32) {}
pub(crate) fn stock_text(_: &Ui, _: &str, _: Option<[f32; 4]>, _: StyleColor, draw: impl FnOnce()) {
    draw();
}
pub(crate) fn box_paint(
    _: &Paint,
    _: [f32; 2],
    _: [f32; 2],
    _: Option<u32>,
    _: Option<u32>,
    _: Option<(u32, &'static str)>,
) {
}
pub(crate) fn structure(_: &'static str, _: &str, _: Rect, _: &[(&'static str, f32)]) {}
pub(crate) fn form_row(_: &str, _: Rect, _: f32, _: Rect) {}
pub(crate) fn form_group(_: &str, _: Rect, _: f32, _: f32) {}

pub(crate) mod pose {
    pub(crate) fn anchor(_: &str, _: &str, _: [f32; 2], _: Option<bool>) -> Option<bool> { None }
    pub(crate) fn tab(_: &str, _: &str, _: bool, _: bool) {}
    pub(crate) fn menu(_: &str) {}
    pub(crate) fn home_tab() -> bool { true }
    pub(crate) fn scrolling_to(_: &str, _: &str) -> bool { false }
    pub(crate) fn options() -> bool { false }
    pub(crate) fn options_drawn() {}
    pub(crate) fn pick<'a>(_: bool, _: impl IntoIterator<Item = (&'a str, &'a str)>) -> Option<usize> { None }
    pub(crate) fn weapon() -> Option<(usize, String)> { None }
    pub(crate) fn weapon_drawn() {}
    pub(crate) fn colour(_: &str, _: &str) -> Option<(bool, Option<usize>, Option<[f32; 2]>)> { None }
    pub(crate) fn colour_drawn(_: &str, _: bool, _: Option<usize>) {}
}
