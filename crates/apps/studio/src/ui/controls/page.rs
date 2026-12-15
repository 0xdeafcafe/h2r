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
    /// "" in a docked tool whose dock head already names it: the header
    /// is then the source line, then the write chip and commands.
    pub title: &'a str,
    /// The item's type, on a chip that leads the path line ("" for none).
    pub kind: &'a str,
    /// Where it is read from or written to ("" for none).
    pub path: &'a str,
    /// Where edits go and whether they are saved: the page's one write
    /// chip, first among the commands (`None` for a page that writes nothing).
    pub write: Option<WriteChip<'a>>,
    pub actions: &'a [HeadAction<'a>],
}

/// Where a page's edits go and whether they are written, as its header's
/// write chip says it. A view says this only through the chip, never in
/// save words of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteChip<'a> {
    /// Edits go to `package`, for `scope` (**This map**, **All
    /// scenarios**). `unsaved` counts the changes not yet written, from
    /// comparing the document with its file, never from a flag that can
    /// go stale; the chip shows a dot and the count while it is over 0.
    /// [`UNCOUNTED`] says there are changes past what was counted.
    To { package: &'a str, scope: &'a str, unsaved: usize },
    /// Edits go to `package`, which holds `patch`, the last patch written
    /// for the document; `changes` counts how the open map still differs
    /// from its file. A disc map's file is never rewritten, so its changes
    /// stay after a save: they are the map's, apart from the saved patch.
    Patched { package: &'a str, scope: &'a str, changes: usize, patch: &'a str },
    /// Nothing here can be changed, and why (the chip's tooltip).
    ReadOnly(&'a str),
}

/// A [`WriteChip::To`] count for a document with more changes than its
/// count walked: the chip says **Unsaved** with no number.
pub const UNCOUNTED: usize = usize::MAX;

/// The title a header keeps beside its commands (or its whole width,
/// when shorter) before the commands move under the path.
const TITLE_MIN: f32 = 160.0;
/// The path a header keeps beside its type chip (or its whole width, when
/// shorter) before the path takes a line of its own.
const PATH_MIN: f32 = 120.0;

/// A page whose data has a readable width (a table of names) draws its
/// header, rows and data in one column at most `max_w` wide from the left,
/// so the header's commands end where the data ends however wide the
/// window. The column grows with its contents and does not scroll alone.
pub fn page_column(ui: &Ui, id: &str, max_w: f32, body: impl FnOnce()) {
    let w = ui.content_region_avail()[0].min(max_w).max(1.0);
    ui.child_window(id)
        .size([w, 0.0])
        .child_flags(dear_imgui_rs::ChildFlags::AUTO_RESIZE_Y)
        .build(ui, body);
}

/// A page's header, as the transform editor's: the type glyph and the
/// title in the title font, the write chip and the page's commands at the
/// right; under them the type chip and the path, then a rule. A title cut
/// to fit is whole on hover. A path is cut in the middle, so both of its
/// ends stay. Where the chip and commands would leave the title less than
/// [`TITLE_MIN`], they take a wrapping row of their own under the path.
/// The index of the command clicked.
pub fn page_header(ui: &Ui, head: &PageHead<'_>) -> Option<usize> {
    let gap = theme::space().item_spacing[0];
    let left = ui.cursor_pos()[0];
    let avail = ui.content_region_avail()[0].max(1.0);
    let chip_w = head.write.map(|w| write_chip_width(ui, &w).min(avail));
    let action_ws: Vec<f32> = head.actions.iter().map(|a| theme::action_width(ui, a.text, a.kind)).collect();
    let all: Vec<f32> = chip_w.into_iter().chain(action_ws.iter().copied()).collect();
    let actions_w = row_width(&all, gap);
    let (glyph_w, title_w, title_h) = {
        let _title = theme::push_title(ui);
        (ui.calc_text_size(head.glyph.0)[0] + 4.0, ui.calc_text_size(head.title)[0], ui.frame_height())
    };
    // With no title (the dock above names the tool) the chip and the
    // commands take their own row under the source.
    let titled = !head.title.is_empty();
    let beside = titled && actions_beside(avail - glyph_w, title_w, actions_w, gap);
    let room = avail - glyph_w - if beside && actions_w > 0.0 { actions_w + gap } else { 0.0 };
    if titled {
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
    if beside && actions_w > 0.0 {
        ui.same_line_with_pos(left + avail - actions_w);
        // Centre the chip and commands on the title's line: one row y for
        // every one of them (a `same_line` goes back to the line's top,
        // which would leave the first alone lower).
        let [cx, cy] = ui.cursor_screen_pos();
        let row_y = cy + ((title_h - theme::control_h()) * 0.5).max(0.0).round();
        ui.set_cursor_screen_pos([cx, row_y]);
        if let (Some(w), Some(cw)) = (head.write, chip_w) {
            write_chip(ui, &w, cw);
        }
        for (i, a) in head.actions.iter().enumerate() {
            if i > 0 || chip_w.is_some() {
                ui.same_line_with_spacing(0.0, gap);
                ui.set_cursor_screen_pos([ui.cursor_screen_pos()[0], row_y]);
            }
            if head_action(ui, a) {
                clicked = Some(i);
            }
        }
    }
    meta_line(ui, head.kind, head.path, gap);
    if !beside {
        // The commands are one group: when the chip and they do not share
        // the row, the chip takes the row and the commands wrap together
        // under it, rather than the chip splitting them.
        let together = actions_w <= avail;
        if !together && let (Some(w), Some(cw)) = (head.write, chip_w) {
            write_chip(ui, &w, cw);
        }
        super::action_group(ui, |row| {
            if together && let (Some(w), Some(cw)) = (head.write, chip_w) {
                row.item(cw, |ui| write_chip(ui, &w, cw));
            }
            for (i, (a, aw)) in head.actions.iter().zip(&action_ws).enumerate() {
                if row.item(*aw, |ui| head_action(ui, a)) {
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

/// A write chip's inset at each end, the room its dot or glyph takes, and
/// the widest it grows (its target is cut in the middle past that).
const CHIP_PAD: f32 = 8.0;
const DOT_ROOM: f32 = 16.0;
const CHIP_MAX: f32 = 280.0;

/// What a write chip says: its target (or **Read only**), and the unsaved
/// count while there is one.
fn chip_words(w: &WriteChip<'_>) -> (String, Option<String>) {
    match *w {
        WriteChip::To { package, scope, unsaved } => {
            let target = if scope.is_empty() { package.to_owned() } else { format!("{package} \u{b7} {scope}") };
            let count = match unsaved {
                0 => None,
                UNCOUNTED => Some("Unsaved".to_owned()),
                n => Some(format!("{n} unsaved")),
            };
            (target, count)
        }
        WriteChip::Patched { package, scope, changes, patch } => {
            let target = if scope.is_empty() { package.to_owned() } else { format!("{package} \u{b7} {scope}") };
            let count = match changes {
                0 => format!("saved {patch}"),
                1 => format!("saved {patch} \u{b7} 1 map change"),
                n => format!("saved {patch} \u{b7} {n} map changes"),
            };
            (target, Some(count))
        }
        WriteChip::ReadOnly(_) => ("Read only".to_owned(), None),
    }
}

/// A write chip's tooltip: the whole target and what the count means.
fn chip_tip(w: &WriteChip<'_>) -> String {
    let target = chip_words(w).0;
    match *w {
        WriteChip::To { unsaved: 0, .. } => format!("Edits go to {target}. Nothing unsaved: the document matches its file."),
        WriteChip::To { unsaved: UNCOUNTED, .. } => format!("Edits go to {target}. Changes not yet written to its file, more than were counted."),
        WriteChip::To { unsaved, .. } => format!(
            "Edits go to {target}. {unsaved} change{} not yet written to its file.",
            if unsaved == 1 { "" } else { "s" },
        ),
        WriteChip::Patched { changes, patch, .. } => format!(
            "Edits go to {target}. The last patch written for this tag there is {patch}. {}",
            match changes {
                0 => "The open map matches its file.".to_owned(),
                n => format!(
                    "The open map still differs from its file in {n} change{}: a disc map's file is never rewritten, and File > Save writes any edit not in a patch yet. The game takes the patch at its next map load.",
                    if n == 1 { "" } else { "s" },
                ),
            },
        ),
        WriteChip::ReadOnly(why) => why.to_owned(),
    }
}

/// The width a write chip asks for, at most [`CHIP_MAX`].
pub fn write_chip_width(ui: &Ui, w: &WriteChip<'_>) -> f32 {
    let (target, count) = chip_words(w);
    let count_w = count.map_or(0.0, |c| ui.calc_text_size(&c)[0] + 6.0);
    (2.0 * CHIP_PAD + DOT_ROOM + ui.calc_text_size(&target)[0] + count_w).ceil().min(CHIP_MAX)
}

/// The write chip `width` wide at the cursor, a control high on the
/// neutral well: a filled warning dot and the count while changes are
/// unsaved (a faint ring when none are), or the view glyph and **Read
/// only**. It is a readout, not a command; its tooltip says the whole.
pub fn write_chip(ui: &Ui, w: &WriteChip<'_>, width: f32) {
    let (target, count) = chip_words(w);
    let h = theme::control_h();
    let [x, y] = ui.cursor_screen_pos();
    let count_w = count.as_ref().map_or(0.0, |c| ui.calc_text_size(c)[0]);
    let gap_w = if count.is_some() { 6.0 } else { 0.0 };
    let room = (width - 2.0 * CHIP_PAD - DOT_ROOM - count_w - gap_w).max(1.0);
    let shown = theme::fit_middle(ui, &target, room);
    let ty = y + ((h - ui.text_line_height()) * 0.5).round();
    let dot = [x + CHIP_PAD + 4.0, y + h * 0.5];
    let dl = theme::paint();
    theme::paint_face(&dl, [x, y], [x + width, y + h], theme::Face::Well, theme::Press { selected: false, hovered: false, held: false });
    let text = match *w {
        WriteChip::ReadOnly(_) => {
            dl.add_text([x + CHIP_PAD, ty], ink(ui, theme::INFO), icon::EYE);
            theme::DIM
        }
        WriteChip::To { unsaved, .. } if unsaved > 0 => {
            dl.add_circle(dot, 4.0, ink(ui, theme::WARN)).filled(true).build();
            theme::TEXT
        }
        // Written: a quiet dot for the saved patch, not the warning one.
        WriteChip::Patched { .. } => {
            dl.add_circle(dot, 3.5, ink(ui, theme::OK)).filled(true).build();
            theme::TEXT
        }
        WriteChip::To { .. } => {
            dl.add_circle(dot, 3.5, ink(ui, theme::FAINT)).filled(false).build();
            theme::TEXT
        }
    };
    dl.add_text([x + CHIP_PAD + DOT_ROOM, ty], ink(ui, text), &shown);
    if let Some(c) = &count {
        let tone = if matches!(w, WriteChip::Patched { .. }) { theme::DIM } else { theme::WARN };
        dl.add_text([x + width - CHIP_PAD - count_w, ty], ink(ui, tone), c);
    }
    ui.dummy([width, h]);
    ui.set_item_tooltip(chip_tip(w));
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
// The whole state vocabulary of docs/apps/studio/design-standards.md;
// views take up the states as they need them.
#[cfg_attr(not(test), allow(dead_code))]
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
    view_state_marked(ui, state, state.glyph(), title, detail, action)
}

/// [`view_state`] under the page's own mark (`theme::type_glyph::fonts_page`),
/// so a page with no source or nothing in it shows the shape its tab and
/// header show rather than the generic file. A band keeps its state's glyph.
pub fn view_state_marked(ui: &Ui, state: ViewState, mark: &str, title: &str, detail: &str, action: Option<(&str, &str)>) -> bool {
    let label = action.map(|(text, id)| format!("{text}###{id}"));
    match state.look() {
        Look::Centred => theme::empty_inline(ui, mark, title, detail, label.as_deref()),
        Look::Band(tone, soft) => band(ui, state.glyph(), (tone, soft), title, detail, label.as_deref()),
    }
}

/// A calm notice above a page's content: the band of [`view_state`] in
/// the neutral blue under `glyph`, for something to know rather than
/// something wrong (Get Started's safe start). `action` is the whole label
/// of its one command (`Start safe###workspace-safe-start`). Whether the
/// action was pressed.
pub fn notice(ui: &Ui, glyph: &str, title: &str, detail: &str, action: Option<&str>) -> bool {
    band(ui, glyph, (theme::INFO, theme::INFO_SOFT), title, detail, action)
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
    fn the_write_chip_names_its_target_and_counts_only_what_is_unsaved() {
        let to = |unsaved| WriteChip::To { package: "ivory_tower", scope: "This map", unsaved };
        assert_eq!(chip_words(&to(3)), ("ivory_tower \u{b7} This map".to_owned(), Some("3 unsaved".to_owned())));
        // Nothing unsaved: no count, and no "Saved" word to go stale.
        assert_eq!(chip_words(&to(0)), ("ivory_tower \u{b7} This map".to_owned(), None));
        assert!(chip_tip(&to(1)).contains("1 change not yet written"));
        assert!(chip_tip(&to(0)).contains("Nothing unsaved"));
        let shipped = WriteChip::ReadOnly("Shipped tags are read-only. Copy it to a package to change it.");
        assert_eq!(chip_words(&shipped), ("Read only".to_owned(), None));
        assert_eq!(chip_tip(&shipped), "Shipped tags are read-only. Copy it to a package to change it.");
        let unscoped = WriteChip::To { package: "mods", scope: "", unsaved: 0 };
        assert_eq!(chip_words(&unscoped).0, "mods");
        // Past what was counted: a word, never a made-up number.
        assert_eq!(chip_words(&to(UNCOUNTED)).1.as_deref(), Some("Unsaved"));
        assert!(chip_tip(&to(UNCOUNTED)).contains("more than were counted"));
    }

    #[test]
    fn a_patched_chip_names_the_saved_patch_apart_from_the_maps_changes() {
        let patched = |changes| WriteChip::Patched { package: "Local scratch", scope: "1 map", changes, patch: "p-0001" };
        assert_eq!(
            chip_words(&patched(1)),
            ("Local scratch \u{b7} 1 map".to_owned(), Some("saved p-0001 \u{b7} 1 map change".to_owned()))
        );
        assert_eq!(chip_words(&patched(2)).1.as_deref(), Some("saved p-0001 \u{b7} 2 map changes"));
        assert_eq!(chip_words(&patched(0)).1.as_deref(), Some("saved p-0001"));
        let tip = chip_tip(&patched(1));
        assert!(tip.contains("last patch written for this tag there is p-0001"), "{tip}");
        assert!(tip.contains("differs from its file in 1 change:"), "{tip}");
        assert!(!tip.contains("not yet written to its file"), "{tip}");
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
