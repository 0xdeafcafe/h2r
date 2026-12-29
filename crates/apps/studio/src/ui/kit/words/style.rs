//! The kit's fonts and the headings shared by panels and forms.

use dear_imgui_rs::{FontStackToken, Ui};

use super::super::tokens::{density, space};
use super::{body, coloured, fit, fit_middle};
use crate::theme::{self, Fonts, Paint};

/// A badge's text width in the caption font.
pub(crate) fn caption_width(ui: &Ui, text: &str) -> f32 {
    let _font = push_caption(ui);
    ui.calc_text_size(text)[0]
}

/// `text` cut in the middle to `max` points as the caption font measures
/// it ([`fit_middle`] in [`caption_text`]'s font), so a chip measured with
/// [`caption_width`] keeps its words whole in that width.
pub(crate) fn caption_fit_middle(ui: &Ui, text: &str, max: f32) -> String {
    let _font = push_caption(ui);
    fit_middle(ui, text, max)
}

/// Caption-font text on a draw list.
pub(crate) fn caption_text(ui: &Ui, dl: &Paint, at: [f32; 2], colour: [f32; 4], text: &str) {
    let _font = push_caption(ui);
    dl.add_text(at, colour, text);
}

/// The line height of the caption font.
pub(crate) fn caption_line(_ui: &Ui) -> f32 {
    super::super::tokens::size::CAPTION_LINE
}

/// `text` cut to `max` points of the caption font.
pub(crate) fn fit_caption(ui: &Ui, text: &str, max: f32) -> String {
    let _font = push_caption(ui);
    fit(ui, text, max)
}

/// Caption-size text in [`theme::DIM`] on the current line.
pub(crate) fn caption_label(ui: &Ui, text: &str) {
    let _font = push_caption(ui);
    coloured(ui, theme::DIM, text);
}

/// The section gap of the current density (`density::Space::section_gap`) above
/// the next item, unless it is the first in its window.
pub(crate) fn section_gap(ui: &Ui) {
    let spacing = ui.clone_style().item_spacing()[1];
    // The content origin already includes the title bar and the actual
    // inset of this window. GetCursorPos also includes the scroll offset.
    if ui.cursor_pos()[1] <= ui.cursor_start_pos()[1] + ui.scroll_y() + spacing {
        return;
    }
    gap_after_item(ui, density::space().section_gap);
}

/// Complete the gap after an item. A flush row may already have popped
/// its zero spacing. Count only the space the cursor actually advanced
/// past the item, and suppress the spacing Dummy would add.
pub(crate) fn gap_after_item(ui: &Ui, gap: f32) {
    let [x, y] = ui.clone_style().item_spacing();
    let used = (ui.cursor_screen_pos()[1] - ui.item_rect_max()[1]).clamp(0.0, y.max(0.0));
    if gap > used {
        let _flush = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([x, 0.0]));
        ui.dummy([0.0, gap - used]);
    }
}

/// Bold text on its own line, with no gap above: a sub-heading inside a
/// list or form (the variant, playlist, HUD and texture tools).
pub(crate) fn bold_text(ui: &Ui, fonts: &Fonts, text: &str) {
    let _bold = ui.push_font(fonts.bold);
    body(ui, text);
}

/// A heading shared by inspectors and library sections, the section gap
/// above it.
pub(crate) fn section(ui: &Ui, label: impl AsRef<str>) {
    section_gap(ui);
    let _bold = push_bold(ui);
    body(ui, label.as_ref());
}

/// A sub-group's rule label: Medium [`theme::DIM`] text with the section gap
/// above it, then a 1 pt [`theme::RULE`] after the word gap.
pub(crate) fn group_header(ui: &Ui, label: &str) {
    group_header_reserving(ui, label, 0.0);
}

/// [`group_header`] whose rule stops `reserve` points short of the right
/// edge, for controls on the same row.
pub(crate) fn group_header_reserving(ui: &Ui, label: &str, reserve: f32) {
    section_gap(ui);
    let [x, y] = ui.cursor_screen_pos();
    let right = x + ui.content_region_avail()[0] - reserve;
    {
        let _medium = push_medium(ui);
        coloured(ui, theme::DIM, label);
    }
    let end = ui.item_rect_max()[0] + space::word();
    if end < right {
        let mid = (y + ui.text_line_height() * 0.5).round() + 0.5;
        theme::paint().add_line([end, mid], [right, mid], theme::ink(theme::RULE)).build();
    }
}

/// A title: SemiBold 16.
pub(crate) fn title(ui: &Ui, fonts: &Fonts, text: &str) {
    let _paint = crate::paint_probe::role("title");
    let _font = ui.push_font(fonts.title);
    body(ui, text);
}

/// A caption: 12 pt, dim unless `colour` is given.
pub(crate) fn caption(ui: &Ui, fonts: &Fonts, text: &str, colour: Option<[f32; 4]>) {
    let _font = ui.push_font(fonts.caption);
    coloured(ui, colour.unwrap_or(theme::DIM), text);
}

/// A hero line: Home's name and the Agent's setup only
/// (one per screen).
pub(crate) fn hero(ui: &Ui, fonts: &Fonts, text: &str) {
    let _paint = crate::paint_probe::role("title");
    let _font = ui.push_font(fonts.hero);
    body(ui, text);
}

/// Push the title font (SemiBold 16) while the token lives: a page
/// header's title. `None`, and the current font, before [`theme::load_fonts`].
pub(crate) fn push_title(ui: &Ui) -> Option<FontStackToken<'_>> {
    theme::TITLE_FONT.get().map(|f| ui.push_font(f))
}

/// [`push_title`]'s SemiBold at `size`: the About photo's caption strip
/// (`ui::about`), which scales with the frame.
pub(crate) fn push_title_at(ui: &Ui, size: f32) -> FontStackToken<'_> {
    ui.push_font_with_size(theme::TITLE_FONT.get(), size)
}

/// The hero's light letters at `size`: the title of an empty conversation.
pub(crate) fn push_hero_at(ui: &Ui, size: f32) -> FontStackToken<'_> {
    ui.push_font_with_size(theme::HERO_FONT.get(), size)
}

/// Push the Medium font while the token lives: an active tab's label, as
/// the document tabs'. `None`, and the current font, before [`theme::load_fonts`].
pub(crate) fn push_medium(ui: &Ui) -> Option<FontStackToken<'_>> {
    theme::MEDIUM_FONT.get().map(|f| ui.push_font(f))
}

/// Push the bold font (SemiBold 12) while the token lives.
pub(crate) fn push_bold(ui: &Ui) -> Option<FontStackToken<'_>> {
    theme::BOLD_FONT.get().map(|f| ui.push_font(f))
}

/// JetBrains Mono for numbers and stored bytes.
pub(crate) fn push_code(ui: &Ui) -> Option<FontStackToken<'_>> {
    theme::CODE_FONT.get().map(|f| ui.push_font(f))
}

/// Push the caption font (11) while the token lives.
pub(crate) fn push_caption(ui: &Ui) -> Option<FontStackToken<'_>> {
    theme::CAPTION_FONT.get().map(|f| ui.push_font(f))
}
