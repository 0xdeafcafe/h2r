//! The control grammar of the frame (docs/apps/studio/frame.md,
//! "Controls"): one look and one meaning per kind of control. Every bar,
//! header, strip and drawer row draws its controls through these helpers,
//! and the UI gate ([`check`]) fails a frame whose controls break the
//! grammar.
//!
//! | Kind | Look | Meaning |
//! |---|---|---|
//! | [`tab`] | no frame; the selected one filled and underlined | navigate |
//! | [`action`] | a framed button with a verb | do it now |
//! | [`menu`] | a framed button ending in a ▾ | open a list |
//! | [`picker`] | a framed button ending in … | open a dialog |
//! | [`readout`] | text, no frame | say a state |
//! | [`toggle`], [`switch`] | a checkbox or a switch | turn on or off |
//! | [`tool`] | an icon; filled when on; a corner mark when it opens a list | a tool of the World's strip |
use std::cell::RefCell;

use dear_imgui_rs::{PopupToken, StyleColor, StyleVar, Ui};

use crate::theme;

/// The mark that ends a menu's label. It is recorded in [`Drawn::shown`] and
/// drawn as a shape ([`draw_chevron`]), never as text, so the fonts need no
/// glyph for it.
pub const CHEVRON: &str = "\u{25be}";
/// The mark that ends a picker's label.
pub const ELLIPSIS: &str = "\u{2026}";
/// The mark that ends a label cut to fit ([`fit_text`]): two plain dots, so
/// a cut name never reads as a picker's ellipsis and the font has every
/// glyph (U+2025 is not in Inter and drew as "?").
pub const CUT: &str = "..";

/// What a control is, which fixes how it looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Tab,
    Breadcrumb,
    Action,
    Menu,
    Picker,
    Readout,
    Toggle,
    Tool,
}

/// A control a frame drew, recorded while the probe runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub kind: Kind,
    /// The label as given to Dear ImGui, ids included.
    pub label: String,
    /// What it shows, the drawn ▾ included.
    pub shown: String,
    /// The window it was drawn in, by name.
    pub window: String,
}

/// A chip a row of a list drew, with the type its group stands for.
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    pub chip: String,
    /// The type every row of the group shares ("" when it mixes types).
    pub group: String,
    pub window: String,
}

thread_local! {
    static DRAWN: RefCell<Option<Vec<Drawn>>> = const { RefCell::new(None) };
    static CHIPS: RefCell<Option<Vec<Chip>>> = const { RefCell::new(None) };
    static OVERLAY: RefCell<Option<Vec<OverlayText>>> = const { RefCell::new(None) };
}

/// A line of text drawn over the World's picture, with the rectangle it
/// takes (x0, y0, x1, y1).
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayText {
    pub text: String,
    pub rect: [f32; 4],
}

/// Record a thing drawn over the World's picture that text must keep off (a
/// face handle) for the gate ([`check_overlay`]): it takes part in the
/// overlap check, not the off-picture or glyph checks.
pub fn record_overlay_block(what: &str, at: [f32; 2], size: [f32; 2]) {
    OVERLAY.with(|d| {
        if let Some(v) = d.borrow_mut().as_mut() {
            v.push(OverlayText { text: format!("{BLOCK}{what}"), rect: [at[0], at[1], at[0] + size[0], at[1] + size[1]] });
        }
    });
}

/// Marks an [`OverlayText`] that is a drawn thing, not text.
const BLOCK: &str = "\u{1}";

/// Record a line of World overlay text for the gate ([`check_overlay`]).
pub fn record_overlay(text: &str, at: [f32; 2], size: [f32; 2]) {
    OVERLAY.with(|d| {
        if let Some(v) = d.borrow_mut().as_mut() {
            v.push(OverlayText { text: text.to_owned(), rect: [at[0], at[1], at[0] + size[0], at[1] + size[1]] });
        }
    });
}

/// The World overlay text drawn since [`begin`].
pub fn overlay_texts() -> Vec<OverlayText> {
    OVERLAY.with(|d| d.borrow().clone().unwrap_or_default())
}

/// Overlay text that overlaps other overlay text, or runs past the World's
/// picture (`bounds`: x0, y0, x1, y1), one finding each.
#[cfg_attr(not(test), allow(dead_code))]
pub fn check_overlay(texts: &[OverlayText], bounds: Option<[f32; 4]>) -> Vec<String> {
    let mut out = Vec::new();
    for (i, a) in texts.iter().enumerate() {
        let a_block = a.text.starts_with(BLOCK);
        #[cfg(feature = "native")]
        if !a_block {
            let missing = crate::theme::missing_glyphs(&a.text);
            if !missing.is_empty() {
                out.push(format!("World text {:?} has glyphs the font lacks: {missing:?}", a.text));
            }
        }
        for b in &texts[i + 1..] {
            if a_block && b.text.starts_with(BLOCK) {
                continue;
            }
            let (x, y) = (a.rect[0].max(b.rect[0]) < a.rect[2].min(b.rect[2]), a.rect[1].max(b.rect[1]) < a.rect[3].min(b.rect[3]));
            if x && y {
                out.push(format!("World text {:?} overlaps {:?}", a.text.trim_start_matches(BLOCK), b.text.trim_start_matches(BLOCK)));
            }
        }
        if let Some(w) = bounds
            && !a_block
            && (a.rect[0] < w[0] - 0.5 || a.rect[2] > w[2] + 0.5 || a.rect[1] < w[1] - 0.5 || a.rect[3] > w[3] + 0.5)
        {
            out.push(format!("World text {:?} runs off the picture", a.text));
        }
    }
    out
}

/// Duplicate IDs Dear ImGui counted (`Headless::id_conflicts`): two visible
/// items hashing to one ID act as one, so each is a failure. Players run
/// with `ConfigDebugHighlightIdConflicts` off; this gate stands in for it.
#[cfg_attr(not(test), allow(dead_code))]
pub fn check_id_conflicts(notes: &[String]) -> Vec<String> {
    notes.iter().map(|n| format!("conflicting ID: {n}")).collect()
}

/// Kinds listed with nothing in them (`...  (0)`) while **Show empty
/// kinds** is off.
#[cfg_attr(not(test), allow(dead_code))]
pub fn check_empty_kinds(items: &[crate::probe::Item], show_empty: bool) -> Vec<String> {
    if show_empty {
        return Vec::new();
    }
    items
        .iter()
        .filter(|i| visible(&i.label).trim_end().ends_with("  (0)"))
        .map(|i| format!("{:?} is listed with Show empty kinds off", i.label))
        .collect()
}

/// Start recording this frame's controls and chips (the headless frames,
/// beside `probe::begin`); the real window never records.
pub fn begin() {
    DRAWN.with(|d| *d.borrow_mut() = Some(Vec::new()));
    CHIPS.with(|d| *d.borrow_mut() = Some(Vec::new()));
    OVERLAY.with(|d| *d.borrow_mut() = Some(Vec::new()));
}

/// The controls drawn since [`begin`].
pub fn drawn() -> Vec<Drawn> {
    DRAWN.with(|d| d.borrow().clone().unwrap_or_default())
}

/// The row chips drawn since [`begin`].
pub fn chips() -> Vec<Chip> {
    CHIPS.with(|d| d.borrow().clone().unwrap_or_default())
}

/// A row's chip (a tag type, a kind): a small badge before the row's text.
/// `group` is the type the row's group stands for ("" when the group
/// mixes types). A chip says only what the row's place does not: the
/// caller leaves out a chip equal to `group`, and the gate
/// ([`check_chips`]) fails one that is drawn.
pub fn row_chip(ui: &Ui, chip: &str, group: &str) {
    theme::link_badge(ui, crate::play::LinkTone::View, chip);
    record_chip(chip, group);
}

/// Record a chip a row draws by hand (the command bar's results).
pub fn record_chip(chip: &str, group: &str) {
    CHIPS.with(|d| {
        if let Some(v) = d.borrow_mut().as_mut() {
            v.push(Chip { chip: chip.to_owned(), group: group.to_owned(), window: crate::probe::current_window() });
        }
    });
}

/// The chips that repeat their group's type.
#[cfg_attr(not(test), allow(dead_code))]
pub fn check_chips(chips: &[Chip]) -> Vec<String> {
    chips
        .iter()
        .filter(|c| !c.group.is_empty() && c.chip.trim().eq_ignore_ascii_case(c.group.trim()))
        .map(|c| format!("the chip {:?} in {} repeats its group's type", c.chip, c.window))
        .collect()
}

fn record(kind: Kind, label: &str) {
    record_shown(kind, label, visible(label));
}

fn record_shown(kind: Kind, label: &str, shown: &str) {
    DRAWN.with(|d| {
        if let Some(v) = d.borrow_mut().as_mut() {
            v.push(Drawn {
                kind,
                label: label.to_owned(),
                shown: shown.to_owned(),
                window: crate::probe::current_window(),
            });
        }
    });
}

/// The room a drawn ▾ takes after a label's text.
const CHEVRON_ROOM: f32 = 14.0;

/// A ▾ at the right of the last item, `inset` points in from its edge.
/// Inter has no U+25BE, so it is drawn.
fn draw_chevron(ui: &Ui, inset: f32) {
    let [_, y0] = ui.item_rect_min();
    let [x1, y1] = ui.item_rect_max();
    let (x, y) = (x1 - inset - 4.0, (y0 + y1) * 0.5);
    let colour = ui.style_color(StyleColor::Text);
    ui.get_window_draw_list()
        .add_triangle([x - 4.0, y - 2.0], [x + 4.0, y - 2.0], [x, y + 3.0], colour)
        .filled(true)
        .build();
}

/// `text` cut to fit `max` points of button label (its text width), ending
/// in [`CUT`] when it had to be cut. Whole when it already fits.
pub fn fit_text(ui: &Ui, text: &str, max: f32) -> String {
    if ui.calc_text_size(text)[0] <= max {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cut: String = chars[..mid].iter().collect::<String>() + CUT;
        if ui.calc_text_size(&cut)[0] <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo].iter().collect::<String>().trim_end().to_owned() + CUT
}

/// A navigation tab, or one part of a segmented control: no frame, the
/// selected one filled and underlined. `id` is its stable id.
pub fn tab(ui: &Ui, text: &str, id: &str, selected: bool) -> bool {
    navigation(ui, text, id, selected, Kind::Tab)
}

/// A named object in the navigation path, with the current one underlined.
pub(super) fn breadcrumb(ui: &Ui, text: &str, id: &str, selected: bool) -> bool {
    navigation(ui, text, id, selected, Kind::Breadcrumb)
}

fn navigation(ui: &Ui, text: &str, id: &str, selected: bool, kind: Kind) -> bool {
    let colour = theme::ACCENT;
    let label = format!("{text}###{id}");
    let fill = |a: f32| [colour[0], colour[1], colour[2], a];
    let _bg = ui.push_style_color(StyleColor::Button, theme::FLAT_BUTTON);
    let _hover = ui.push_style_color(StyleColor::ButtonHovered, fill(if selected { 0.20 } else { 0.09 }));
    let _active = ui.push_style_color(StyleColor::ButtonActive, fill(0.25));
    let _text = ui.push_style_color(StyleColor::Text, if selected { colour } else { theme::DIM });
    let clicked = ui.button(&label);
    if selected {
        let [x0, _] = ui.item_rect_min();
        let [x1, y1] = ui.item_rect_max();
        ui.get_window_draw_list()
            .add_rect([x0 + 4.0, y1 - 2.0], [x1 - 4.0, y1], colour)
            .rounding(1.0)
            .filled(true)
            .build();
    }
    record(kind, &label);
    clicked
}

/// Tabs side by side as one segmented control; the index clicked.
pub fn segmented(ui: &Ui, options: &[&str], id: &str, selected: usize) -> Option<usize> {
    segmented_off(ui, options, &[], id, selected)
}

/// [`segmented`] with options that are off: `off[i]` is `Some(reason)` when
/// option `i` cannot be picked, the reason one line. An off option is
/// greyed, its reason is its tooltip, and a click on it picks nothing.
pub fn segmented_off(
    ui: &Ui,
    options: &[&str],
    off: &[Option<&str>],
    id: &str,
    selected: usize,
) -> Option<usize> {
    // One lens is no choice: no tab bar (frame.md, "Controls").
    if !has_choice(options.len()) {
        return None;
    }
    let mut picked = None;
    for (i, o) in options.iter().enumerate() {
        if i > 0 {
            ui.same_line_with_spacing(0.0, 0.0);
        }
        let why = reason(off, i);
        let clicked = {
            let _grey = ui.begin_disabled_with_cond(why.is_some());
            tab(ui, o, &format!("{id}-{i}"), i == selected)
        };
        if let Some(why) = why {
            if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
                ui.set_item_tooltip(why);
            }
        }
        if pickable(clicked, why) {
            picked = Some(i);
        }
    }
    picked
}

/// Whether `n` options are a choice: a segmented control of one is not drawn.
fn has_choice(n: usize) -> bool {
    n > 1
}

/// A verb that cannot be done now: a greyed-out button, `why` its
/// one-line tooltip, a click on it does nothing. Draws as [`action`] when
/// `off` is `None`.
pub fn action_off(ui: &Ui, text: &str, id: &str, off: Option<&str>) -> bool {
    let Some(why) = off else {
        return action(ui, text, id);
    };
    let label = format!("{text}###{id}");
    {
        let _grey = ui.begin_disabled_with_cond(true);
        let _text = ui.push_style_color(StyleColor::Text, theme::DIM);
        ui.button(&label);
    }
    record(Kind::Action, &label);
    if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        ui.set_item_tooltip(why);
    }
    false
}

/// A primary action with the same disabled state and tooltip as [`action_off`].
pub(super) fn primary_action_off(ui: &Ui, text: &str, id: &str, off: Option<&str>) -> bool {
    if off.is_some() {
        return action_off(ui, text, id, off);
    }
    let _fill = ui.push_style_color(StyleColor::Button, theme::PRIMARY_ACTION);
    let _hover = ui.push_style_color(StyleColor::ButtonHovered, theme::PRIMARY_ACTION_HOVER);
    let _press = ui.push_style_color(StyleColor::ButtonActive, theme::PRIMARY_ACTION_PRESS);
    let _text = ui.push_style_color(StyleColor::Text, theme::PRIMARY_ACTION_TEXT);
    let label = format!("{text}###{id}");
    let clicked = ui.button(&label);
    record(Kind::Action, &label);
    clicked
}

/// Why option `i` is off, if it is.
fn reason<'a>(off: &[Option<&'a str>], i: usize) -> Option<&'a str> {
    off.get(i).copied().flatten()
}

/// Whether a click on an option picks it: not when it is off.
fn pickable(clicked: bool, why: Option<&str>) -> bool {
    clicked && why.is_none()
}

/// A verb on a raised button surface.
pub fn action(ui: &Ui, text: &str, id: &str) -> bool {
    let label = format!("{text}###{id}");
    let clicked = ui.button(&label);
    record(Kind::Action, &label);
    clicked
}

/// A menu or dropdown ending in ▾ that opens a list. The
/// list's body is drawn while the returned token lives. `tip` is its
/// tooltip ("" for none).
pub fn menu<'ui>(ui: &'ui Ui, text: &str, id: &str, tip: &str) -> Option<PopupToken<'ui>> {
    dropdown(ui, text, id, tip, None)
}

/// A labelled property's editable value fills its inspector column.
pub(super) fn field_menu<'ui>(ui: &'ui Ui, text: &str, id: &str, tip: &str) -> Option<PopupToken<'ui>> {
    dropdown(ui, text, id, tip, Some(ui.content_region_avail()[0]))
}

fn dropdown<'ui>(ui: &'ui Ui, text: &str, id: &str, tip: &str, field_width: Option<f32>) -> Option<PopupToken<'ui>> {
    let label = format!("{text}###{id}");
    let pad = ui.clone_style().frame_padding()[0];
    let gap = if text.is_empty() { 0.0 } else { 4.0 };
    let width = field_width.unwrap_or_else(|| ui.calc_text_size(text)[0] + 2.0 * pad + gap + CHEVRON_ROOM - 6.0);
    let clicked = {
        let _align = ui.push_style_var(StyleVar::ButtonTextAlign([0.0, 0.5]));
        let _surface = ui.push_style_color(StyleColor::Button, if field_width.is_some() { theme::RAISED } else { theme::FLAT_BUTTON });
        ui.button_with_size(&label, [width.max(1.0), ui.frame_height()])
    };
    draw_chevron(ui, pad);
    if clicked {
        ui.open_popup(format!("##{id}-list"));
    }
    if !tip.is_empty() {
        ui.set_item_tooltip(tip);
    }
    let shown = if text.is_empty() { CHEVRON.to_owned() } else { format!("{text} {CHEVRON}") };
    record_shown(Kind::Menu, &label, &shown);
    // A bar draws with no vertical window padding; its menus keep the
    // theme's, or the list's first and last rows are cut at its edges.
    let [x, y] = crate::theme::WINDOW_PADDING;
    // SAFETY: on the UI thread's context; pushed for the popup's Begin and
    // popped right after it, inside the same frame.
    unsafe {
        dear_imgui_rs::sys::igPushStyleVar_Vec2(
            dear_imgui_rs::sys::ImGuiStyleVar_WindowPadding,
            dear_imgui_rs::sys::ImVec2_c { x, y },
        );
    }
    let popup = ui.begin_popup(format!("##{id}-list"));
    // SAFETY: pops the one var pushed above.
    unsafe { dear_imgui_rs::sys::igPopStyleVar(1) };
    popup
}

/// Bound the size of the next popup (the one a [`menu`] opens next): at
/// least `min` and at most `max` wide and tall, scrolling past `max`.
pub fn next_popup_size(min: [f32; 2], max: [f32; 2]) {
    // SAFETY: sets the next window's constraint on the UI thread's context.
    unsafe {
        dear_imgui_rs::sys::igSetNextWindowSizeConstraints(
            dear_imgui_rs::sys::ImVec2_c { x: min[0], y: min[1] },
            dear_imgui_rs::sys::ImVec2_c { x: max[0], y: max[1] },
            None,
            std::ptr::null_mut(),
        );
    }
}

/// The width of a [`menu`] labelled `text`, with the spacing after it.
pub fn menu_width(ui: &Ui, text: &str) -> f32 {
    let style = ui.clone_style();
    ui.calc_text_size(text)[0] + 2.0 * style.frame_padding()[0] + 4.0 + CHEVRON_ROOM - 6.0 + style.item_spacing()[0]
}

pub(super) fn same_line_if_fits(ui: &Ui, label: &str) {
    same_line_with_room(ui, menu_width(ui, label));
}

pub(super) fn same_line_with_room(ui: &Ui, width: f32) {
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    if ui.item_rect_max()[0] + width <= right {
        ui.same_line();
    }
}

/// A menu drawn as a status pill (the game pill): a rounded button with
/// a coloured dot, the text and a ▾. Returns the click; the caller opens
/// its list.
pub fn menu_pill(ui: &Ui, colour: [f32; 4], text: &str, id: &str) -> bool {
    // Room for the drawn ▾ after the text (two spaces and a third).
    let label = format!("{text}   ###{id}");
    let clicked = theme::pill_labelled(ui, colour, &label);
    draw_chevron(ui, theme::PILL_PADDING[0] - 4.0);
    record_shown(Kind::Menu, &label, &format!("{text} {CHEVRON}"));
    clicked
}

/// The width of a [`menu_pill`].
pub fn menu_pill_width(ui: &Ui, text: &str) -> f32 {
    theme::pill_width(ui, " ", text)
}

/// A picker: a button ending in … that opens a dialog (never
/// `< x >` arrows).
pub fn picker(ui: &Ui, text: &str, id: &str) -> bool {
    let label = format!("{text}{ELLIPSIS}###{id}");
    let _quiet = ui.push_style_color(StyleColor::Button, theme::FLAT_BUTTON);
    let clicked = ui.button(&label);
    record(Kind::Picker, &label);
    clicked
}

/// A status read-out: text with no frame. `colour` None is the dim text.
pub fn readout(ui: &Ui, text: &str, colour: Option<[f32; 4]>) {
    match colour {
        Some(c) => ui.text_colored(c, text),
        None => ui.text_disabled(text),
    }
    record(Kind::Readout, text);
}

/// A toggle: a checkbox.
pub fn toggle(ui: &Ui, text: &str, id: &str, on: &mut bool) -> bool {
    let label = format!("{text}###{id}");
    let changed = ui.checkbox(&label, on);
    record(Kind::Toggle, &label);
    changed
}

/// The width of a [`switch`] labelled `text`.
pub fn switch_width(ui: &Ui, text: &str) -> f32 {
    40.0 + ui.calc_text_size(text)[0]
}

/// A toggle drawn as a switch: the track, the knob, the text after it.
/// Returns the click; the caller flips the state.
pub fn switch(ui: &Ui, text: &str, id: &str, on: bool) -> bool {
    let label = format!("{text}###{id}");
    let _align = ui.push_style_var(StyleVar::ButtonTextAlign([1.0, 0.5]));
    let clicked = ui.button_with_size(&label, [switch_width(ui, text), ui.frame_height()]);
    let [x, y0] = ui.item_rect_min();
    let y = (y0 + ui.item_rect_max()[1]) * 0.5;
    let dl = ui.get_window_draw_list();
    let min = [x + 8.0, y - 6.0];
    let max = [x + 28.0, y + 6.0];
    dl.add_rect(min, max, if on { theme::ACTIVE_CONTROL } else { theme::BG })
        .rounding(6.0)
        .filled(true)
        .build();
    dl.add_rect(min, max, theme::RULE).rounding(6.0).build();
    dl.add_circle([x + if on { 22.0 } else { 14.0 }, y], 4.0, if on { theme::ACCENT } else { theme::DIM })
        .filled(true)
        .build();
    record(Kind::Toggle, &label);
    clicked
}

/// A tool of the World's strip: an icon `glyph` (its name is the tooltip
/// the caller sets), filled when `on`, with a corner mark when it `opens`
/// a list.
pub fn tool(ui: &Ui, glyph: &str, id: &str, on: bool, opens: bool) -> bool {
    let label = format!("{glyph}##{id}");
    tool_button(ui, &label, [theme::TOOL_BUTTON, ui.frame_height()], on, opens)
}

/// A tool with a visible name, sized like the other controls on the rail.
pub(super) fn named_tool(ui: &Ui, text: &str, id: &str, on: bool) -> bool {
    let label = format!("{text}###{id}");
    tool_button(ui, &label, [0.0, ui.frame_height()], on, false)
}

fn tool_button(ui: &Ui, label: &str, size: [f32; 2], on: bool, opens: bool) -> bool {
    let _fill = ui.push_style_color(StyleColor::Button, if on { theme::ACTIVE_CONTROL } else { theme::FLAT_BUTTON });
    let _text = on.then(|| ui.push_style_color(StyleColor::Text, theme::ACCENT));
    let clicked = ui.button_with_size(label, size);
    if opens {
        let [x1, y1] = ui.item_rect_max();
        ui.get_window_draw_list()
            .add_triangle([x1 - 7.0, y1 - 3.0], [x1 - 3.0, y1 - 3.0], [x1 - 3.0, y1 - 7.0], theme::TEXT)
            .filled(true)
            .build();
    }
    record(Kind::Tool, label);
    clicked
}

/// The windows whose every labelled widget must be one of the kinds: the
/// global bar, the chain row, the Bench's header and the drawer's row.
pub const CHROME: [&str; 4] = ["##studio-bar", "##studio-chain", "##bench-head", "##drawer-row"];

/// What a label shows: the part before its `##` id.
#[cfg_attr(not(test), allow(dead_code))]
pub fn visible(label: &str) -> &str {
    label.split("##").next().unwrap_or(label).trim()
}

/// The name two controls must not share: the visible text without its
/// mark, cut before a count, in lower case. Empty for an icon.
#[cfg_attr(not(test), allow(dead_code))]
fn name(label: &str) -> String {
    let v = visible(label).trim_end_matches(CHEVRON).trim_end_matches(ELLIPSIS);
    let cut = v.find(|c: char| c == '(' || c.is_ascii_digit()).unwrap_or(v.len());
    let n = v[..cut].trim().to_lowercase();
    if n.chars().any(|c| c.is_alphabetic()) { n } else { String::new() }
}

/// What breaks the grammar in a drawn frame: a control whose look is not
/// its kind's, a labelled widget of [`CHROME`] drawn without a kind, and
/// two controls with one name.
#[cfg_attr(not(test), allow(dead_code))]
pub fn check(items: &[crate::probe::Item], drawn: &[Drawn]) -> Vec<String> {
    let mut out = Vec::new();
    for d in drawn {
        let v = d.shown.as_str();
        let menu = v.ends_with(CHEVRON);
        let picker = v.ends_with(ELLIPSIS);
        let wrong = match d.kind {
            Kind::Menu => (!menu).then_some("a menu ends in its chevron mark"),
            Kind::Picker => (!picker).then_some("a picker ends in …"),
            Kind::Tool | Kind::Readout => None,
            _ if menu || v.contains(ELLIPSIS) => Some("only a menu has the chevron mark and only a picker the ellipsis"),
            _ => None,
        };
        let wrong = wrong.or((v.contains("...") || v.contains('<') && v.contains('>') && d.kind != Kind::Readout)
            .then_some("no ASCII ... and no < x > arrows"));
        if let Some(why) = wrong {
            out.push(format!("{:?} {:?} in {}: {why}", d.kind, d.label, d.window));
        }
    }
    for i in items {
        if !CHROME.contains(&i.window.as_str()) || visible(&i.label).is_empty() {
            continue;
        }
        if !drawn.iter().any(|d| d.window == i.window && d.label == i.label) {
            out.push(format!("{:?} in {} is drawn without a kind (use ui::controls)", i.label, i.window));
        }
    }
    let mut seen: Vec<(String, &Drawn)> = Vec::new();
    // Breadcrumbs name assets from the project. Their position distinguishes
    // them from fixed controls, even when an asset is named after a view.
    for d in drawn.iter().filter(|d| !matches!(d.kind, Kind::Readout | Kind::Tool | Kind::Breadcrumb)) {
        let n = name(&d.shown);
        if n.is_empty() {
            continue;
        }
        match seen.iter().find(|(m, e)| *m == n && e.label != d.label) {
            Some((_, e)) => out.push(format!("{:?} and {:?} share the name {n:?}", e.shown, d.shown)),
            None => seen.push((n, d)),
        }
    }
    out
}

/// The labels of a drawn frame (the items the probe saw and the controls
/// drawn, ids cut) with a character neither Inter nor the icon font has:
/// Dear ImGui draws a "?" for it.
#[cfg(feature = "native")]
#[cfg_attr(not(test), allow(dead_code))]
pub fn check_glyphs(items: &[crate::probe::Item], drawn: &[Drawn]) -> Vec<String> {
    let mut out = Vec::new();
    let labels = items
        .iter()
        .map(|i| (i.label.as_str(), i.window.as_str()))
        .chain(drawn.iter().map(|d| (d.label.as_str(), d.window.as_str())));
    for (label, window) in labels {
        let missing = crate::theme::missing_glyphs(visible(label));
        let finding = format!("{:?} in {window} has glyphs the font lacks: {missing:?}", visible(label));
        if !missing.is_empty() && !out.contains(&finding) {
            out.push(finding);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rect as (x, y, w, h); the right and bottom edges are the sums.
    fn rect(x: f32, y: f32, w: f32, h: f32) -> [f32; 4] {
        [x, y, x + w, y + h]
    }

    fn d(kind: Kind, label: &str, window: &str) -> Drawn {
        Drawn { kind, label: label.into(), shown: visible(label).into(), window: window.into() }
    }

    fn item(label: &str, window: &str) -> crate::probe::Item {
        crate::probe::Item { label: label.into(), window: window.into(), rect: [0.0; 4] }
    }

    #[test]
    fn an_off_option_has_its_reason_and_picks_nothing() {
        let off = [None, Some("needs a paired game"), None];
        assert_eq!(reason(&off, 0), None);
        assert_eq!(reason(&off, 1), Some("needs a paired game"));
        // Past the list, and with no list at all, every option is on.
        assert_eq!(reason(&off, 5), None);
        assert_eq!(reason(&[], 1), None);
        assert!(pickable(true, reason(&off, 0)));
        assert!(!pickable(true, reason(&off, 1)));
        assert!(!pickable(false, reason(&off, 0)));
    }

    #[cfg(feature = "native")]
    #[test]
    fn text_with_a_glyph_the_font_lacks_is_found() {
        let t = |text: &str| OverlayText { text: text.into(), rect: [0.0, 0.0, 10.0, 0.0 + 10.0] };
        assert!(check_overlay(&[t("Grid 1 u")], None).is_empty());
        assert!(check_overlay(&[t(&format!("name{CUT}"))], None).is_empty(), "the cut mark is in the font");
        assert_eq!(check_overlay(&[t("cut\u{2025}")], None).len(), 1);
    }

    #[cfg(feature = "native")]
    #[test]
    fn a_label_with_a_glyph_the_font_lacks_is_found() {
        let items = [item("Fine \u{2026}###a", "bar"), item("Cut\u{2025}###b", "bar"), item("\u{e408}", "bar")];
        assert_eq!(check_glyphs(&items, &[]).len(), 1);
    }

    #[test]
    fn a_handle_under_a_label_is_found_but_two_handles_are_not() {
        let r = |x: f32, y: f32| [x, y, x + 8.0, y + 8.0];
        let handle = |rect| OverlayText { text: format!("{BLOCK}face handle"), rect };
        let label = OverlayText { text: "stand 72 u".into(), rect: rect(0.0, 0.0, 60.0, 14.0) };
        assert_eq!(check_overlay(&[label.clone(), handle(r(20.0, 4.0))], None).len(), 1);
        assert!(check_overlay(&[handle(r(0.0, 0.0)), handle(r(2.0, 2.0))], None).is_empty());
    }

    #[test]
    fn overlapping_world_text_and_empty_kinds_are_found() {
        // Rects as (x, y, w, h), so no four-number array reads as a colour.
        let r = |x: f32, y: f32, w: f32, h: f32| [x, y, x + w, y + h];
        let t = |text: &str, rect: [f32; 4]| OverlayText { text: text.into(), rect };
        let picture = Some(r(0.0, 0.0, 200.0, 200.0));
        let texts = [t("warthog 150 u", r(10.0, 10.0, 80.0, 14.0)), t("crouch 50 u", r(10.0, 18.0, 70.0, 14.0)), t("far", r(10.0, 100.0, 30.0, 14.0))];
        let found = check_overlay(&texts, picture);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(check_overlay(&[t("wide", r(0.0, 0.0, 300.0, 10.0))], picture).len(), 1);
        let rows = [item("\u{f1b2}  Volumes  (0)", "outliner"), item("Scenery  (2)", "outliner")];
        assert_eq!(check_empty_kinds(&rows, false).len(), 1);
        assert!(check_empty_kinds(&rows, true).is_empty());
    }

    #[test]
    fn one_option_is_no_tab_bar() {
        assert!(!has_choice(0));
        assert!(!has_choice(1));
        assert!(has_choice(2));
    }

    #[test]
    fn a_chip_equal_to_its_groups_type_is_found() {
        let c = |chip: &str, group: &str| Chip { chip: chip.into(), group: group.into(), window: "w".into() };
        assert_eq!(check_chips(&[c("eqip", ""), c("weap", "eqip")]), Vec::<String>::new());
        assert_eq!(check_chips(&[c("eqip", "eqip")]).len(), 1);
    }

    #[test]
    fn a_frame_in_the_grammar_has_no_findings() {
        let drawn = [
            d(Kind::Picker, "Go to\u{2026}###bar-studio", "##studio-bar"),
            d(Kind::Menu, "Writes to scratch \u{25be}###bar-writes", "##studio-bar"),
            d(Kind::Tab, "Fields###lens-primary", "##bench-head"),
            d(Kind::Tab, "All patches (0)###drawer-patches", "##drawer-row"),
            d(Kind::Tab, "Patches###lens-patches", "##bench-head"),
            d(Kind::Readout, "EDITS GO TO scratch", "##bench-head"),
        ];
        let items: Vec<_> = drawn.iter().filter(|x| x.kind != Kind::Readout).map(|x| item(&x.label, &x.window)).collect();
        assert_eq!(check(&items, &drawn), Vec::<String>::new());
    }

    #[test]
    fn the_check_finds_a_wrong_look_a_control_without_a_kind_and_a_shared_name() {
        let drawn = [
            d(Kind::Action, "Find...###find", "##studio-bar"),
            d(Kind::Tab, "Packages \u{25be}###tab", "##studio-bar"),
            d(Kind::Menu, "Writes to###writes", "##studio-bar"),
            d(Kind::Picker, "Level###level", "##studio-bar"),
            d(Kind::Tab, "Packages###lens", "##bench-head"),
            d(Kind::Menu, "Packages (10 on) \u{25be}###bar-packages", "##studio-bar"),
        ];
        let items = [item("New...###new", "##studio-bar"), item("##hidden", "##studio-bar")];
        let found = check(&items, &drawn);
        let has = |s: &str| found.iter().any(|f| f.contains(s));
        assert!(has("Find...###find"), "{found:?}");
        assert!(has("\"Packages \u{25be}###tab\" in ##studio-bar: only a menu"), "{found:?}");
        assert!(has("a menu ends in"), "{found:?}");
        assert!(has("a picker ends in"), "{found:?}");
        assert!(has("New...###new\" in ##studio-bar is drawn without a kind"), "{found:?}");
        assert!(has("share the name \"packages\""), "{found:?}");
        // A menu's ▾ is drawn, not in its Dear ImGui label: what shows counts.
        let drawn_mark = Drawn { shown: "Levels \u{25be}".into(), ..d(Kind::Menu, "Levels###levels", "##studio-chain") };
        assert_eq!(check(&[item("Levels###levels", "##studio-chain")], &[drawn_mark]), Vec::<String>::new());
        assert!(!has("##hidden"), "{found:?}");
    }
}
