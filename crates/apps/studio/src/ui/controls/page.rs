//! The data-view kit's page parts (docs/apps/studio/design-standards.md,
//! "Data views"): the header that names the item, its type and its path
//! beside the page's commands; a section; and the state a view is in. The
//! rows between them are [`super::field_row`], [`super::fact_row`],
//! [`super::value_row`], [`super::field_note`] and [`super::action_row`].
//! Each measures the width it is given and rearranges before it cuts.
use dear_imgui_rs::Ui;

use super::form::wrap_value;
use crate::theme::{self, ButtonKind, icon, type_glyph::Glyph};

/// `colour` at the style's alpha (a disabled block greys it).
fn ink(ui: &Ui, colour: [f32; 4]) -> [f32; 4] {
    theme::faded(colour, ui.clone_style().alpha())
}

/// One command of a [`page_header`].
#[derive(Clone, Copy, Debug)]
pub struct HeadAction<'a> {
    pub text: &'a str,
    /// Its stable id.
    pub id: &'a str,
    pub kind: ButtonKind,
    /// Why it cannot be done now: it greys out with this as its tooltip.
    pub off: Option<&'a str>,
}

/// What a [`page_header`] names.
#[derive(Clone, Copy, Debug)]
pub struct PageHead<'a> {
    /// The type glyph before the title.
    pub glyph: Glyph,
    pub title: &'a str,
    /// The item's type, on a chip that leads the path line ("" for none).
    pub kind: &'a str,
    /// Where it is read from or written to ("" for none).
    pub path: &'a str,
    pub actions: &'a [HeadAction<'a>],
}

/// The title a header keeps beside its commands (or its whole width,
/// when shorter) before the commands move under the path.
const TITLE_MIN: f32 = 160.0;
/// The path a header keeps beside its type chip (or its whole width, when
/// shorter) before the path takes a line of its own.
const PATH_MIN: f32 = 120.0;

/// A page's header, as the transform editor's: the type glyph and the
/// title in the title font, the page's commands at the right; under them
/// the type chip and the path, then a rule. A title cut to fit is whole on
/// hover. A path is cut in the middle, so both of its ends stay. Where the
/// commands would leave the title less than [`TITLE_MIN`], they take a
/// wrapping row of their own under the path. The index of the command
/// clicked.
pub fn page_header(ui: &Ui, head: &PageHead<'_>) -> Option<usize> {
    let gap = theme::space().item_spacing[0];
    let left = ui.cursor_pos()[0];
    let avail = ui.content_region_avail()[0].max(1.0);
    let widths: Vec<f32> = head.actions.iter().map(|a| theme::action_width(ui, a.text, a.kind)).collect();
    let actions_w = row_width(&widths, gap);
    let (glyph_w, title_w, title_h) = {
        let _title = theme::push_title(ui);
        (ui.calc_text_size(head.glyph.0)[0] + 4.0, ui.calc_text_size(head.title)[0], ui.frame_height())
    };
    let beside = actions_beside(avail - glyph_w, title_w, actions_w, gap);
    let room = avail - glyph_w - if beside && actions_w > 0.0 { actions_w + gap } else { 0.0 };
    {
        let _title = theme::push_title(ui);
        ui.align_text_to_frame_padding();
        theme::type_glyph::lead(ui, head.glyph);
        let title = super::fit_text(ui, head.title, room.max(1.0));
        ui.text(&title);
        if title != head.title {
            ui.set_item_tooltip(head.title);
        }
    }
    let mut clicked = None;
    if beside && !head.actions.is_empty() {
        ui.same_line_with_pos(left + avail - actions_w);
        // Centre the commands on the title's line.
        let [cx, cy] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([cx, cy + ((title_h - theme::control_h()) * 0.5).max(0.0).round()]);
        for (i, a) in head.actions.iter().enumerate() {
            if i > 0 {
                ui.same_line_with_spacing(0.0, gap);
            }
            if head_action(ui, a) {
                clicked = Some(i);
            }
        }
    }
    meta_line(ui, head.kind, head.path, gap);
    if !beside {
        super::action_group(ui, |row| {
            for (i, (a, w)) in head.actions.iter().zip(&widths).enumerate() {
                if row.item(*w, |ui| head_action(ui, a)) {
                    clicked = Some(i);
                }
            }
        });
    }
    let [x, y] = ui.cursor_screen_pos();
    theme::paint().add_line([x, y + 0.5], [x + avail, y + 0.5], ink(ui, theme::RULE)).build();
    ui.dummy([avail, 1.0]);
    clicked
}

fn head_action(ui: &Ui, a: &HeadAction<'_>) -> bool {
    super::verb(ui, a.text, a.id, a.kind, a.off)
}

/// The type chip and the path under a header's title: the path beside the
/// chip while it keeps [`PATH_MIN`], else on its own line.
fn meta_line(ui: &Ui, kind: &str, path: &str, gap: f32) {
    let full = ui.content_region_avail()[0].max(1.0);
    if !kind.is_empty() {
        theme::badge(ui, theme::DIM, kind);
    }
    if path.is_empty() {
        return;
    }
    let _caption = theme::push_caption(ui);
    if !kind.is_empty() && path_beside(full - ui.item_rect_size()[0] - gap, ui.calc_text_size(path)[0]) {
        ui.same_line_with_spacing(0.0, gap);
    }
    let [x, y] = ui.cursor_screen_pos();
    let shown = theme::fit_middle(ui, path, ui.content_region_avail()[0].max(1.0));
    let h = theme::pill_h();
    let ty = y + ((h - ui.text_line_height()) * 0.5).round();
    theme::paint().add_text([x, ty], ink(ui, theme::DIM), &shown);
    ui.dummy([ui.calc_text_size(&shown)[0].max(1.0), h]);
    if shown != path {
        ui.set_item_tooltip(path);
    }
}

/// The width of a row of items `widths` wide, `gap` apart.
fn row_width(widths: &[f32], gap: f32) -> f32 {
    widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32
}

/// Whether a header's commands fit at its title's right in `room`: the
/// title keeps its width or [`TITLE_MIN`], whichever is less.
fn actions_beside(room: f32, title_w: f32, actions_w: f32, gap: f32) -> bool {
    actions_w <= 0.0 || room - actions_w - gap >= title_w.min(TITLE_MIN)
}

/// Whether a path fits beside the type chip with `room` left after it.
fn path_beside(room: f32, path_w: f32) -> bool {
    room >= path_w.min(PATH_MIN)
}

/// A page section: the fold the transform editor groups its fields
/// under, its title cut to the row (whole on hover), a faint count after
/// it, and its open state kept by `id` while the title or count changes.
/// Whether it is open.
pub fn page_section(ui: &Ui, id: &str, title: &str, count: Option<usize>, default_open: bool) -> bool {
    let label = format!("{title}###{id}");
    match count {
        Some(n) => theme::fold_count(ui, &label, n, default_open),
        None => theme::fold(ui, &label, default_open),
    }
}

/// What a data view holds when it is not simply ready. Each names itself
/// and the next valid action, so no view is a blank pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewState {
    /// The data is on its way.
    Loading,
    /// The item holds nothing yet.
    Empty,
    /// A search or filter hides everything.
    NoMatches,
    /// Nothing to read from: no map, tag or package is open.
    NoSource,
    /// The game or service the view reads is not connected.
    Offline,
    /// What shows is older than its source.
    Stale,
    /// What shows cannot be changed here.
    ReadOnly,
    /// A read or write failed.
    Failed,
}

/// How a [`ViewState`] draws.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    /// In place of the content: centred glyph, title, hint and action.
    Centred,
    /// A band above the content that still shows: its tone, as the rail
    /// and glyph, over its soft fill.
    Band([f32; 4], [f32; 4]),
}

impl ViewState {
    fn look(self) -> Look {
        match self {
            Self::Loading | Self::Empty | Self::NoMatches | Self::NoSource => Look::Centred,
            Self::Offline | Self::Stale => Look::Band(theme::WARN, theme::WARN_SOFT),
            Self::ReadOnly => Look::Band(theme::INFO, theme::INFO_SOFT),
            Self::Failed => Look::Band(theme::ERROR, theme::ERROR_SOFT),
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Self::Loading => "",
            Self::Empty => icon::INBOX,
            Self::NoMatches => icon::SEARCH,
            Self::NoSource => icon::FILE,
            Self::Offline | Self::Stale => icon::ALERT,
            Self::ReadOnly => icon::EYE,
            Self::Failed => icon::ALERT_TRIANGLE,
        }
    }
}

/// The state a view is in, drawn where its content goes: centred in place
/// of the content for one with nothing to show (loading, empty, no
/// matches, no source), or as a tinted band with a rail in its tone above
/// what still shows (offline, stale, read-only, failed). `title` says
/// what is wrong in a few words, `detail` why and what to do, and `action`
/// is the next valid step (its text and stable id). Whether the action
/// was pressed.
pub fn view_state(ui: &Ui, state: ViewState, title: &str, detail: &str, action: Option<(&str, &str)>) -> bool {
    let label = action.map(|(text, id)| format!("{text}###{id}"));
    match state.look() {
        Look::Centred => theme::empty_inline(ui, state.glyph(), title, detail, label.as_deref()),
        Look::Band(tone, soft) => band(ui, state.glyph(), (tone, soft), title, detail, label.as_deref()),
    }
}

/// A band's inset on every side, and its rail's width.
const BAND_PAD: f32 = 8.0;
const RAIL_W: f32 = 2.0;
/// The text a band keeps beside its action before the action goes under it.
const BAND_TEXT_MIN: f32 = 180.0;

fn band(ui: &Ui, glyph: &str, (tone, soft): ([f32; 4], [f32; 4]), title: &str, detail: &str, action: Option<&str>) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let gap = theme::space().item_spacing;
    let line = ui.text_line_height();
    let control_h = theme::control_h();
    let inner_x = x + RAIL_W + BAND_PAD;
    let glyph_w = if glyph.is_empty() { 0.0 } else { ui.calc_text_size(glyph)[0] + 6.0 };
    let text_x = inner_x + glyph_w;
    let text_room = x + w - BAND_PAD - text_x;
    let button_w = action.map(|a| theme::action_width(ui, a, ButtonKind::Secondary));
    let (beside, text_w) = band_layout(text_room, button_w, gap[0]);
    let title_lines = {
        let _bold = theme::push_bold(ui);
        wrap_value(title, text_w, |s| ui.calc_text_size(s)[0])
    };
    let detail_lines = if detail.is_empty() { Vec::new() } else { wrap_value(detail, text_w, |s| ui.calc_text_size(s)[0]) };
    let text_h = (title_lines.len() + detail_lines.len()) as f32 * line + if detail_lines.is_empty() { 0.0 } else { 2.0 };
    let body_h = if beside { text_h.max(control_h) } else { text_h };
    let under = if action.is_some() && !beside { gap[1] + 4.0 + control_h } else { 0.0 };
    let h = BAND_PAD + body_h + under + BAND_PAD;
    let top = y + BAND_PAD + ((body_h - text_h) * 0.5).round();
    {
        let dl = theme::paint();
        dl.add_rect([x, y], [x + w, y + h], ink(ui, soft)).rounding(theme::CONTROL_R).filled(true).build();
        dl.add_rect([x, y], [x + RAIL_W, y + h], ink(ui, tone)).filled(true).build();
        if !glyph.is_empty() {
            dl.add_text([inner_x, top], ink(ui, tone), glyph);
        }
        {
            let _bold = theme::push_bold(ui);
            for (i, l) in title_lines.iter().enumerate() {
                dl.add_text([text_x, top + i as f32 * line], ink(ui, theme::TEXT), l);
            }
        }
        let detail_top = top + title_lines.len() as f32 * line + 2.0;
        for (i, l) in detail_lines.iter().enumerate() {
            dl.add_text([text_x, detail_top + i as f32 * line], ink(ui, theme::DIM), l);
        }
    }
    let mut pressed = false;
    if let (Some(label), Some(bw)) = (action, button_w) {
        let at = if beside {
            [x + w - BAND_PAD - bw, y + BAND_PAD + ((body_h - control_h) * 0.5).round()]
        } else {
            let bx = if bw <= text_room { text_x } else { inner_x };
            [bx, y + BAND_PAD + text_h + gap[1] + 4.0]
        };
        ui.set_cursor_screen_pos(at);
        pressed = super::label_action(ui, label, None);
    }
    // Claim the band's room, so the content follows under it.
    ui.set_cursor_screen_pos([x, y]);
    ui.dummy([w, h]);
    pressed
}

/// Whether a band's action fits at its right while its text keeps
/// [`BAND_TEXT_MIN`] of `text_room`, and the width its text wraps at.
fn band_layout(text_room: f32, button_w: Option<f32>, gap: f32) -> (bool, f32) {
    match button_w {
        Some(b) if text_room - b - gap >= BAND_TEXT_MIN => (true, text_room - b - gap),
        _ => (false, text_room.max(1.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_commands_stay_beside_the_title_while_it_keeps_its_room() {
        assert_eq!(row_width(&[60.0, 70.0], 6.0), 136.0);
        assert_eq!(row_width(&[], 6.0), 0.0);
        // No commands: always beside.
        assert!(actions_beside(10.0, 400.0, 0.0, 6.0));
        // A short title keeps its own width; a long one keeps TITLE_MIN.
        assert!(actions_beside(80.0 + 136.0 + 6.0, 80.0, 136.0, 6.0));
        assert!(!actions_beside(79.0 + 136.0 + 6.0, 80.0, 136.0, 6.0));
        assert!(actions_beside(TITLE_MIN + 136.0 + 6.0, 900.0, 136.0, 6.0));
        assert!(!actions_beside(TITLE_MIN + 135.0 + 6.0, 900.0, 136.0, 6.0));
    }

    #[test]
    fn a_path_takes_its_own_line_when_the_chip_leaves_it_too_little() {
        assert!(path_beside(PATH_MIN, 900.0));
        assert!(!path_beside(PATH_MIN - 1.0, 900.0));
        assert!(path_beside(50.0, 50.0));
    }

    #[test]
    fn a_band_puts_its_action_under_the_text_when_narrow() {
        assert_eq!(band_layout(400.0, Some(80.0), 6.0), (true, 314.0));
        assert_eq!(band_layout(BAND_TEXT_MIN + 85.0, Some(80.0), 6.0), (false, BAND_TEXT_MIN + 85.0));
        assert_eq!(band_layout(200.0, None, 6.0), (false, 200.0));
    }

    #[test]
    fn every_state_has_a_look_and_the_bands_a_glyph() {
        use ViewState::*;
        for s in [Loading, Empty, NoMatches, NoSource, Offline, Stale, ReadOnly, Failed] {
            if matches!(s.look(), Look::Band(..)) {
                assert!(!s.glyph().is_empty(), "{s:?}");
            }
        }
        assert_eq!(Failed.look(), Look::Band(theme::ERROR, theme::ERROR_SOFT));
        assert_eq!(NoMatches.look(), Look::Centred);
    }
}
