//! Read-only code listings and the shared source editor.

use dear_imgui_rs::{ListClipper, Ui, WindowFlags, sys};

use super::icon::{self, Icon};
use super::tokens::{self as t, space};
use crate::app::rules_edit::{self, HoverBlock, Span};
use crate::theme::{self, Fonts};

/// The most rows the list at the caret shows before it scrolls.
const MENU_ROWS: usize = 10;

/// A hover's and a list's documentation wrap at about this many
/// characters.
const POPUP_COLUMNS: f32 = 60.0;

const NUMBER_LANE: f32 = 48.0;
const MARK_LANE: f32 = 24.0;
const MARK_SIZE: f32 = 14.0;

/// The line number and diagnostic lanes of a read-only listing. Large
/// line numbers can grow their lane without taking room from the mark.
pub(crate) fn gutter_width(ui: &Ui, lines: usize, _pad: f32) -> f32 {
    let digits = lines.to_string().len();
    number_lane(digits as f32 * ui.calc_text_size("0")[0]) + MARK_LANE
}

fn number_lane(digits_width: f32) -> f32 {
    NUMBER_LANE.max(digits_width + space::EDGE)
}

/// The line numbers, right-aligned in the column left of the text, the
/// cursor's line brighter and an icon in the next lane beside a
/// line with a problem (`marked`: the 0-based line and the severity).
/// Only the lines in view are drawn.
#[allow(clippy::too_many_arguments)]
pub(crate) fn line_numbers(
    ui: &Ui,
    source: &str,
    cursor: usize,
    marked: &[(usize, &str)],
    left: [f32; 2],
    gutter: f32,
    _pad: f32,
    lh: f32,
) {
    let lines = source.split('\n').count().max(1);
    let list = theme::paint();
    let mark_x = left[0] + gutter - MARK_LANE;
    let mark_size = MARK_SIZE.min(lh);
    let number_edge = mark_x - space::EDGE;
    let top = ui.window_pos()[1];
    let bottom = top + ui.window_size()[1];
    let first = ((top - left[1]) / lh).floor().max(0.0) as usize;
    let last = (((bottom - left[1]) / lh).ceil().max(0.0) as usize).min(lines);
    let current = rules_edit::position_at(source, cursor).line as usize;
    let mut worst: Vec<Option<&str>> = vec![None; lines];
    for &(l, s) in marked {
        if let Some(w) = worst.get_mut(l)
            && (w.is_none() || s == "error")
        {
            *w = Some(s);
        }
    }
    for n in first..last {
        let text = (n + 1).to_string();
        let y = left[1] + n as f32 * lh;
        let x = number_edge - ui.calc_text_size(&text)[0];
        let colour = if n == current {
            theme::TEXT
        } else {
            t::LINE_NUMBER
        };
        list.add_text([x, y], theme::ink(colour), &text);
        if let Some(severity) = worst[n] {
            let icon = match severity {
                "error" => Icon::Error,
                "warning" => Icon::Warning,
                _ => Icon::Info,
            };
            icon::draw_on(ui, &list, icon, [mark_x, y + (lh - mark_size) * 0.5], mark_size, 1.0);
        }
    }
}

/// The text area's frame, under the widget.
pub(crate) fn frame(ui: &Ui, min: [f32; 2], max: [f32; 2]) {
    let rounding = ui.clone_style().frame_rounding();
    ui.get_window_draw_list()
        .add_rect(min, max, theme::ink(theme::SCRIPT_FRAME))
        .rounding(rounding)
        .filled(true)
        .build();
}

/// Draws the text again in the token colours: each line's runs between
/// tokens in plain text, each token in its kind's colour.
pub(crate) fn paint(ui: &Ui, text: &str, spans: &[Span], origin: [f32; 2], lh: f32) {
    let list = ui.get_window_draw_list();
    if spans.is_empty() {
        for (row, line) in text.split('\n').enumerate() {
            list.add_text([origin[0], origin[1] + row as f32 * lh], theme::ink(theme::TEXT), line);
        }
        return;
    }
    let mut by_line: Vec<Vec<&Span>> = vec![Vec::new(); text.split('\n').count()];
    for s in spans {
        if let Some(l) = by_line.get_mut(s.line) {
            l.push(s);
        }
    }
    for (n, line) in text.split('\n').enumerate() {
        let y = origin[1] + n as f32 * lh;
        let mut runs = by_line[n].clone();
        runs.sort_by_key(|s| s.start);
        let mut at = 0;
        let draw = |from: usize, to: usize, colour: [f32; 4]| {
            if from >= to || to > line.len() || !line.is_char_boundary(from) || !line.is_char_boundary(to) {
                return;
            }
            let x = origin[0] + ui.calc_text_size(&line[..from])[0];
            list.add_text([x, y], theme::ink(colour), &line[from..to]);
        };
        for s in runs {
            if s.start < at {
                continue;
            }
            draw(at, s.start, theme::TEXT);
            draw(s.start, s.end, theme::token_colour(s.kind));
            at = s.end;
        }
        draw(at, line.len(), theme::TEXT);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NameFilter {
    Encounter,
    Volume,
    Flag,
    Object,
    Script,
    Text,
    Label,
    Film,
    Sound,
}

impl NameFilter {
    fn for_kind(kind: Option<&str>) -> Self {
        match name_icon(kind) {
            Icon::Encounter | Icon::Players => Self::Encounter,
            Icon::Volume | Icon::Path | Icon::Level => Self::Volume,
            Icon::Flag => Self::Flag,
            Icon::Script => Self::Script,
            Icon::Text => Self::Text,
            Icon::Label => Self::Label,
            Icon::Camera | Icon::Film => Self::Film,
            Icon::Sound => Self::Sound,
            _ => Self::Object,
        }
    }
}

const NAME_FILTERS: [(NameFilter, Icon, &str); 9] = [
    (NameFilter::Encounter, Icon::Encounter, "Encounters"),
    (NameFilter::Volume, Icon::Volume, "Volumes and places"),
    (NameFilter::Flag, Icon::Flag, "Flags and goals"),
    (NameFilter::Object, Icon::Crate, "Objects and tags"),
    (NameFilter::Script, Icon::Script, "Scripts and language"),
    (NameFilter::Text, Icon::Text, "Text and string IDs"),
    (NameFilter::Label, Icon::Label, "Labels"),
    (NameFilter::Film, Icon::Film, "Cinematics and animation"),
    (NameFilter::Sound, Icon::Sound, "Sounds"),
];

struct MenuChoice<'a> {
    label: &'a str,
    detail: &'a str,
    kind: Option<&'a str>,
    secondary: Option<&'a str>,
}

enum MenuAction {
    Pick(usize),
    Filter(Option<NameFilter>),
}

enum MenuLine<'a> {
    Choice(usize, &'a MenuChoice<'a>),
    Heading(&'a str),
}

/// Draw the clipped list at the caret without taking the keyboard from the source.
#[allow(clippy::too_many_arguments)]
fn caret_menu(
    ui: &Ui,
    fonts: &Fonts,
    id: &str,
    at: [f32; 2],
    signature: Option<&str>,
    rows: &[MenuChoice<'_>],
    selected: usize,
    follow: bool,
    doc: &str,
    filters: Option<(Option<NameFilter>, &[NameFilter])>,
) -> (Option<MenuAction>, u32) {
    let mut lines = Vec::new();
    let mut previous = None;
    for (i, row) in rows.iter().enumerate() {
        if row.secondary != previous && let Some(heading) = row.secondary {
            lines.push(MenuLine::Heading(heading));
        }
        lines.push(MenuLine::Choice(i, row));
        previous = row.secondary;
    }
    let row = t::size::MENU_ROW.max(ui.text_line_height());
    let gap = ui.calc_text_size("MM")[0];
    let footer_side = row;
    let footer_width = footer_side * (NAME_FILTERS.len() + 1) as f32 + ui.calc_text_size("Return puts it in  ↵")[0] + gap;
    let width = rows
        .iter()
        .map(|entry| ui.calc_text_size(entry.label)[0] + ui.calc_text_size(entry.detail)[0])
        .fold(if filters.is_some() { footer_width } else { 0.0 }, f32::max)
        .min(ui.calc_text_size("M")[0] * POPUP_COLUMNS)
        + gap;
    let doc = rules_edit::hover_blocks(doc);
    let work = ui.main_viewport();
    let [screen_x, screen_y] = work.work_pos();
    let [screen_w, screen_h] = work.work_size();
    let help_width = if doc.is_empty() || screen_w < width + popup_width(ui) + gap * 3.0 { 0.0 } else { popup_width(ui) };
    let width = width.min((screen_w - help_width - gap * 3.0).max(64.0));
    let panel_rows = if help_width > 0.0 { lines.len().max(4) } else { lines.len() };
    let chrome_rows = usize::from(signature.is_some()) + usize::from(filters.is_some());
    let height = (row * panel_rows.clamp(1, MENU_ROWS) as f32).min(screen_h * 0.5)
        + row * chrome_rows as f32;
    let left = at[0].min(screen_x + screen_w - width - help_width - gap * 3.0).max(screen_x);
    let top = if at[1] + height + gap > screen_y + screen_h {
        (at[1] - height - gap - row).max(screen_y)
    } else {
        at[1]
    };
    let flags = WindowFlags::NO_DECORATION
        | WindowFlags::NO_DOCKING
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_FOCUS_ON_APPEARING
        | WindowFlags::NO_NAV
        | WindowFlags::ALWAYS_AUTO_RESIZE;
    let mut action = None;
    let mut window = 0;
    super::anchored::anchored_window(ui, id, super::anchored::Host::point([left, top]), super::anchored::Anchor::TopLeft, [0.0, 0.0], flags)
        .build(|| {
            // Keep the list in front when a click on the text brings it forward.
            // SAFETY: this callback runs with the popup's window current.
            unsafe {
                let current = sys::igGetCurrentWindow();
                window = (*current).ID;
                sys::igBringWindowToDisplayFront(current);
            }
            ui.group(|| {
                if let Some(signature) = signature {
                    if filters.is_some() {
                        let _font = ui.push_font(fonts.code);
                        ui.text(super::words::fit_key(ui, signature, width));
                    } else {
                        ui.text_disabled(signature);
                    }
                }
                super::pane::window::bounded(ui, &format!("{id}-rows"), width, row, lines.len(), MENU_ROWS, || {
                    let mut clip = ListClipper::new(lines.len()).items_height(row).begin(ui);
                    if follow && let Some(line) = lines.iter().position(|line| matches!(line, MenuLine::Choice(i, _) if *i == selected)) {
                        clip.include_item_by_index(line);
                    }
                    for line in clip.iter() {
                        match lines.get(line) {
                            Some(MenuLine::Heading(heading)) => completion_heading(ui, heading, row),
                            Some(MenuLine::Choice(i, entry)) => {
                                if completion_row(ui, *i, entry, *i == selected, row, filters.is_some()) {
                                    action = Some(MenuAction::Pick(*i));
                                }
                                if follow && *i == selected {
                                    ui.set_scroll_here_y(0.5);
                                }
                            }
                            None => {}
                        }
                    }
                });
                if let Some((filter, available)) = filters
                    && let Some(next) = completion_footer(ui, width, footer_side, filter, available)
                {
                    action = Some(MenuAction::Filter(next));
                }
            });
            if help_width > 0.0 {
                ui.same_line();
                super::pane::window::bounded(ui, &format!("{id}-help"), help_width, row, panel_rows, MENU_ROWS, || {
                    doc_blocks(ui, fonts, &doc, (help_width - gap).max(32.0));
                });
            }
        });
    (action, window)
}

fn completion_window_active(id: u32) -> bool {
    if id == 0 {
        return false;
    }
    // SAFETY: both windows belong to the ImGui context drawing this frame.
    unsafe {
        let context = &*sys::igGetCurrentContext();
        [context.NavWindow, context.ActiveIdWindow].into_iter().any(|window| {
            window.as_ref().is_some_and(|window| {
                window.ID == id || window.RootWindow.as_ref().is_some_and(|root| root.ID == id)
            })
        })
    }
}

fn completion_heading(ui: &Ui, heading: &str, height: f32) {
    use super::touch::{fill, text, tight};
    let [x, y] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0].max(1.0);
    let paint = theme::paint();
    fill(&paint, [x, y], [x + width, y + height], t::PANE);
    text(ui, &paint, x + space::EDGE, y, height, width - space::EDGE, t::DIM, heading);
    tight(ui, || ui.dummy([width, height]));
}

fn completion_row(ui: &Ui, i: usize, entry: &MenuChoice<'_>, selected: bool, height: f32, completion: bool) -> bool {
    use super::tips::Tip;
    use super::touch::{fill, text, tight, touch};
    let id = format!("{}##choice{i}", entry.label);
    let width = ui.content_region_avail()[0].max(1.0);
    let on = tight(ui, || touch(ui, &id, [width, height], &Tip::new(entry.label, "").note(entry.detail)));
    let [x, y] = on.min;
    let paint = theme::paint();
    fill(&paint, on.min, on.max, super::row::row_fill(&on, selected, true));
    let lit = super::row::row_lit(&on, selected, true);
    let (main, dim) = if lit { (t::ON_SELECTED, t::ON_SELECTED_NOTE) } else { (t::TEXT, t::DIM) };
    let mut left = x + space::EDGE;
    if completion {
        let side = t::size::ICON.min(height);
        icon::draw_on(ui, &paint, name_icon(entry.kind), [left, y + (height - side) * 0.5], side, 1.0);
        left += side + space::ICON;
    }
    let kind_x = x + width * 0.48;
    let detail_x = if completion { x + width * 0.66 } else { kind_x };
    text(ui, &paint, left, y, height, kind_x - left - space::WORD, main, entry.label);
    if let Some(kind) = entry.kind {
        let kind = match kind {
            "trigger_volume" => "Trigger volume".into(),
            "squad_start" => "Starting location".into(),
            kind => kind.replace('_', " "),
        };
        text(ui, &paint, kind_x, y, height, detail_x - kind_x - space::WORD, dim, &kind);
    }
    text(ui, &paint, detail_x, y, height, x + width - detail_x - space::WORD, dim, entry.detail);
    on.clicked
}

fn completion_footer(
    ui: &Ui,
    width: f32,
    side: f32,
    active: Option<NameFilter>,
    available: &[NameFilter],
) -> Option<Option<NameFilter>> {
    use super::button::Tool;
    use super::touch::text;
    let [x, y] = ui.cursor_screen_pos();
    let mut action = None;
    for (i, &(filter, icon, name)) in NAME_FILTERS.iter().enumerate() {
        if i > 0 {
            ui.same_line_with_spacing(0.0, 0.0);
        }
        if Tool::new(name, icon, name, "Show matching names of this kind")
            .side(side).on(active == Some(filter))
            .off((!available.contains(&filter)).then_some("No matches of this kind"))
            .show(ui)
        {
            action = Some(if active == Some(filter) { None } else { Some(filter) });
        }
    }
    ui.same_line_with_spacing(0.0, 0.0);
    if Tool::new("all-kinds", Icon::Grid, "All kinds", "Show all matches").side(side).on(active.is_none()).show(ui) {
        action = Some(None);
    }
    let help = "Return puts it in  ↵";
    let help_left = (x + width - ui.calc_text_size(help)[0] - space::EDGE)
        .max(x + side * (NAME_FILTERS.len() + 1) as f32 + space::WORD);
    text(ui, &theme::paint(), help_left, y, side, x + width - help_left, t::DIM, help);
    action
}

pub(crate) fn name_icon(kind: Option<&str>) -> Icon {
    match kind {
        None | Some("script" | "global" | "function" | "option") => Icon::Script,
        Some("squad" | "squad_group" | "squad_start" | "starting_location" | "ai_order" | "order" | "ai_line" | "ai_conversation" | "conversation") => Icon::Encounter,
        Some("trigger_volume" | "volume" | "zone" | "area" | "ai_zone" | "ai_area") => Icon::Volume,
        Some("flag" | "cutscene_flag" | "objective" | "goal" | "spawn") => Icon::Flag,
        Some("cutscene_camera_point") => Icon::Camera,
        Some("cutscene_recording" | "animation" | "animation_name") => Icon::Film,
        Some("vehicle") => Icon::Vehicle,
        Some("weapon") => Icon::Weapon,
        Some("object" | "object_name") => Icon::Crate,
        Some("scenery") => Icon::Scenery,
        Some("string ID" | "string_id" | "text key" | "text_key" | "cutscene_title" | "hud_message") => Icon::Text,
        Some("point" | "point_set" | "ai_firing_position") => Icon::Path,
        Some("structure_bsp" | "zone_set") => Icon::Level,
        Some("device_group" | "device") => Icon::Device,
        Some("sound" | "looping_sound") => Icon::Sound,
        Some("effect" | "damage_effect") => Icon::Effect,
        Some("sky") => Icon::Sky,
        Some(kind) => tags::defs::parse_fourcc(kind).map_or(Icon::Label, crate::ui::tags::class::icon),
    }
}

/// The width a popup's text wraps at: [`POPUP_COLUMNS`] characters of
/// the current font, an average letter's width each.
pub(crate) fn popup_width(ui: &Ui) -> f32 {
    const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";
    ui.calc_text_size(LETTERS)[0] / LETTERS.len() as f32 * POPUP_COLUMNS
}

/// A hover's blocks, each wrapped at `width` from where it starts: code
/// in the monospace font and a function's colour, prose in the UI font.
/// The wrap is pushed here rather than through `Ui::text_wrapped`, which
/// wraps at the window's edge: in a tooltip that sizes itself to its
/// contents that edge is the text's own width, a word per line.
pub(crate) fn doc_blocks(ui: &Ui, fonts: &Fonts, blocks: &[HoverBlock], width: f32) {
    for b in blocks {
        let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
        if b.code {
            let _font = ui.push_font(fonts.code);
            crate::ui::kit::words::coloured(ui, theme::token_colour(::rules::ide::TokenKind::Function), &b.text);
        } else {
            ui.text(&b.text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "native")]
    #[test]
    fn script_font_changes_line_pitch_without_widening_glyphs() {
        use crate::headless::{Headless, ONE_CONTEXT};

        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([400.0, 240.0], 1.0) else { return };
        let fonts = h.studio.fonts();
        h.draw(|ui| {
            ui.window("Script type").build(|| {
                let sample = "let score = 20";
                let body_width = {
                    let _font = ui.push_font(fonts.code);
                    ui.calc_text_size(sample)[0]
                };
                let _font = ui.push_font(fonts.editor_code);
                assert_eq!(ui.text_line_height(), 18.0);
                assert_eq!(ui.calc_text_size(sample)[0], body_width);
                assert_eq!([NUMBER_LANE, MARK_LANE], [48.0, 24.0]);
            });
        }).unwrap();
    }

    #[test]
    fn line_numbers_only_widen_their_own_lane() {
        assert_eq!(number_lane(7.0) + MARK_LANE, 72.0);
        assert_eq!(number_lane(35.0) + MARK_LANE, 72.0);
        assert_eq!(number_lane(42.0) + MARK_LANE, 74.0);
    }
}

#[path = "code/mod.rs"]
mod editor;
pub(crate) use editor::{Command, Editor, Fault, FaultAction, View, end_frame, menu_edit, text_owner};
