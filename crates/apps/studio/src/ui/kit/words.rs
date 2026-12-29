//! The text styles: every line of words on a page is one of these.

use dear_imgui_rs::{StyleColor, Ui};

use super::button::{Button, ButtonKind};
use super::tokens as t;
use crate::theme;

mod measure;
mod style;

pub(crate) use measure::{fit, fit_key, fit_middle, fit_name, text_top, thousands, wide, wrap_lines};
pub(crate) use style::{
    bold_text, caption, caption_fit_middle, caption_label, caption_line, caption_text, caption_width,
    fit_caption, gap_after_item, group_header, group_header_reserving, hero, push_bold, push_caption,
    push_code, push_hero_at, push_medium, push_title, push_title_at, section, section_gap, title,
};

/// What a line of words is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Words {
    /// The product's name on the splash and Home.
    Hero,
    /// A page's or a dialog's heading.
    Title,
    /// A part's heading.
    Strong,
    Body,
    /// A field's label.
    Label,
    /// Beside something else: a unit, a count, what it was.
    Dim,
    /// Small print.
    Caption,
    Good,
    Warn,
    Bad,
    /// A path, a number in hex, a script.
    Code,
}

impl Words {
    pub(crate) const ALL: [Words; 11] = [
        Words::Hero,
        Words::Title,
        Words::Strong,
        Words::Body,
        Words::Label,
        Words::Dim,
        Words::Caption,
        Words::Good,
        Words::Warn,
        Words::Bad,
        Words::Code,
    ];

    pub(crate) fn colour(self) -> [f32; 4] {
        match self {
            Words::Hero | Words::Title | Words::Strong | Words::Body | Words::Code => t::TEXT,
            Words::Label => t::LABEL,
            Words::Dim | Words::Caption => t::DIM,
            Words::Good => t::OK,
            Words::Warn => t::WARN,
            Words::Bad => t::ERROR,
        }
    }

    /// `text` in this style, at the cursor, on one line.
    pub(crate) fn show(self, ui: &Ui, fonts: &theme::Fonts, text: &str) {
        let line = || coloured(ui, self.colour(), text);
        match self {
            Words::Hero => hero(ui, fonts, text),
            Words::Title => title(ui, fonts, text),
            Words::Strong => {
                let _bold = push_bold(ui);
                line();
            }
            Words::Caption => {
                let _small = push_caption(ui);
                line();
            }
            Words::Code => {
                let _mono = push_code(ui);
                line();
            }
            _ => line(),
        }
    }
}

/// Body text in the active font and ink, on the current line.
pub(crate) fn body(ui: &Ui, text: impl AsRef<str>) {
    let text = text.as_ref();
    crate::paint_probe::stock_text(ui, text, None, StyleColor::Text, || ui.text(text));
}

/// A quiet label, hint or secondary value in the active font.
pub(crate) fn muted(ui: &Ui, text: impl AsRef<str>) {
    let text = text.as_ref();
    crate::paint_probe::stock_text(ui, text, None, StyleColor::TextDisabled, || ui.text_disabled(text));
}

/// Body text wrapped at the active wrap width or at the pane edge.
pub(crate) fn wrapped(ui: &Ui, text: impl AsRef<str>) {
    let text = text.as_ref();
    crate::paint_probe::stock_text(ui, text, None, StyleColor::Text, || ui.text_wrapped(text));
    #[cfg(all(test, feature = "native"))]
    if ui.is_item_visible() {
        crate::probe::painted(text);
    }
}

/// A help button beside the last item. Its popover holds a full explanation.
pub(crate) fn help(ui: &Ui, id: &str, text: &str) {
    const WIDTH: f32 = 360.0;
    let popup = format!("##help-{id}");
    let label = format!("?##help-button-{id}");
    let button = Button::from_label(&label, ButtonKind::Ghost).does("More about this");
    super::bar::same_line_with_room(ui, button.natural(ui));
    if button.show(ui) {
        super::popup_anchor::open_popup_below(ui, &popup);
    }
    if let Some(_popup) = super::popup_anchor::begin_popup_below(ui, &popup) {
        let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + WIDTH);
        body(ui, text);
    }
}

/// A line whose status or content supplies its ink.
pub(crate) fn coloured(ui: &Ui, colour: [f32; 4], text: impl AsRef<str>) {
    let text = text.as_ref();
    crate::paint_probe::stock_text(ui, text, Some(theme::look_colour(colour)), StyleColor::Text, || {
        ui.text_colored(theme::look_colour(colour), text);
    });
}

/// A warning in the active font.
pub(crate) fn warning(ui: &Ui, text: impl AsRef<str>) {
    coloured(ui, t::WARN, text);
}

/// `text` in the body style, wrapped to `width`.
pub(crate) fn paragraph(ui: &Ui, text: &str, colour: [f32; 4], width: f32) {
    let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
    let shown = crate::plain::shown(text);
    coloured(ui, colour, &shown);
    #[cfg(all(test, feature = "native"))]
    if ui.is_item_visible() {
        crate::probe::painted(&shown);
    }
}

/// A status read-out: text with no frame. `colour` None is the dim text.
pub fn readout(ui: &Ui, text: &str, colour: Option<[f32; 4]>) {
    coloured(ui, colour.unwrap_or(t::DIM), text);
    super::audit::record(super::audit::Kind::Readout, text);
}

/// [`readout`] that wraps at the panel's edge instead of clipping there: for
/// a sentence of a side panel.
pub fn note(ui: &Ui, text: &str, colour: Option<[f32; 4]>) {
    let _wrap = ui.push_text_wrap_pos(0.0);
    readout(ui, text, colour);
}
