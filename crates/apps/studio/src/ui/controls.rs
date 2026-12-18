//! The control grammar of the frame (docs/apps/studio/frame.md,
//! "Controls"): one look and one meaning per kind of control. Every bar,
//! header, strip and drawer row draws its controls through these helpers,
//! and the UI gate ([`check`]) fails a frame whose controls break the
//! grammar.
//!
//! See `docs/apps/studio/design-standards.md` for the states of each
//! control. The theme paints the shared chrome. The helpers here attach
//! semantics, stable IDs and probe records to the widgets.
use std::cell::RefCell;

use dear_imgui_rs::{Key, Ui};

use crate::theme;

pub(crate) mod catalogue;
mod actions;
pub use actions::*;
mod list;
pub use list::*;
mod form;
pub use form::*;
pub mod sheet;
mod ribbon;
pub use ribbon::ribbon;
mod menu_bar;
pub use menu_bar::Bar;
mod visual;
pub use visual::*;
mod pane;
pub use pane::*;
pub mod drawer;
mod page;
pub use page::*;
pub mod popup_anchor;
pub use popup_anchor::{begin_popup_below, open_popup_below, open_popup_from};
pub mod page_head;
pub use page_head::{page_head, stat_line};
pub mod card;
pub use card::{CardHead, card, card_filling, card_filling_above};
pub mod dock;
pub mod scrub;
pub use scrub::{Scrub, Transport, scrub_bar, transport};
pub mod anchored;
pub use anchored::{Anchor, Host, anchored_window, toast_window};
mod framing;
pub use framing::{Framing, centred, framing_flags, framing_items, picture_room};

/// The mark that ends a menu's label. It is recorded in [`Drawn::shown`] and
/// drawn as a stroke (`theme::chevron`), never as text, so the fonts need
/// no glyph for it.
pub const CHEVRON: &str = "\u{25be}";
/// The mark that ends a picker's label, and a label cut to fit
/// ([`fit_text`]). A cut label is recorded as cut ([`Drawn::cut`]), so the
/// gate does not read it as a picker.
pub use crate::theme::ELLIPSIS;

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
    /// Whether what it shows is a label [`fit_text`] cut, so its … is the
    /// cut mark and not a picker's.
    pub cut: bool,
    /// A control named by its row, such as a field's value or a repair action.
    pub field: Option<String>,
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
    /// The width [`next_popup_size`] asked of the next popup, so it opens
    /// clear of the window's right edge ([`anchor_below`]).
    static NEXT_POPUP_W: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    /// The labels [`fit_text`] cut this frame, while recording.
    static CUTS: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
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
    CUTS.with(|d| *d.borrow_mut() = Some(Vec::new()));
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

/// Record a chip a row draws by hand.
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

pub(super) fn record(kind: Kind, label: &str) {
    record_shown(kind, label, visible(label));
}

fn record_shown(kind: Kind, label: &str, shown: &str) {
    DRAWN.with(|d| {
        if let Some(v) = d.borrow_mut().as_mut() {
            let cut = CUTS.with(|c| c.borrow().as_ref().is_some_and(|c| c.iter().any(|t| t == shown)));
            v.push(Drawn {
                kind,
                label: label.to_owned(),
                shown: shown.to_owned(),
                window: crate::probe::current_window(),
                cut,
                field: None,
            });
        }
    });
}

/// `text` cut to fit `max` points, ending in [`ELLIPSIS`] (…) when it had to be
/// cut; whole when it already fits. Show the whole text as the tooltip of
/// what draws it.
pub fn fit_text(ui: &Ui, text: &str, max: f32) -> String {
    let out = theme::fit(ui, text, max);
    if out != text {
        CUTS.with(|c| {
            if let Some(v) = c.borrow_mut().as_mut() {
                v.push(out.clone());
            }
        });
    }
    out
}

/// A navigation tab or segment. The current item has a neutral selected
/// surface and a 2 pt neutral underline. `id` is its stable ID.
pub fn tab(ui: &Ui, text: &str, id: &str, selected: bool) -> bool {
    navigation(ui, text, id, selected, Kind::Tab)
}

/// A tool of the Map home, one tab of its rail: the accent bar marks
/// the tool shown, and the tooltip names it. Its label is the glyph it
/// draws, so the probe's text checks measure the icon, not the name.
pub(super) fn level_tab(ui: &Ui, tab: crate::app::level_tab::LevelTab, selected: bool, tip: &str) -> bool {
    let glyph = theme::type_glyph::level_tab(tab);
    let label = format!("{}###level-tab-{}", glyph.0, tab.label());
    let clicked = theme::rail_tab(ui, &label, glyph, selected);
    record(Kind::Tab, &label);
    ui.set_item_tooltip(tip);
    clicked
}

/// A document in the open-documents strip. Its selected fill identifies the active editor.
pub(super) fn document_tab(ui: &Ui, text: &str, id: &str, selected: bool) -> bool {
    let label = format!("{text}###{id}");
    let clicked = theme::tab_button(ui, &label, selected, true, None);
    record(Kind::Tab, &label);
    clicked
}

/// A tag's document tab: its type glyph, its name and its edit scope chip;
/// a preview tab's name is faint and dotted (`theme::document_tab_marked`).
pub(super) fn document_tab_marked(
    ui: &Ui,
    text: &str,
    id: &str,
    selected: bool,
    glyph: Option<theme::type_glyph::Glyph>,
    chip: Option<&str>,
    preview: bool,
) -> bool {
    let label = format!("{text}###{id}");
    let clicked = theme::document_tab_marked(ui, &label, selected, glyph, chip, preview);
    record(Kind::Tab, &label);
    clicked
}

/// A named object in the navigation path, with the current one underlined.
pub(super) fn breadcrumb(ui: &Ui, text: &str, id: &str, selected: bool) -> bool {
    navigation(ui, text, id, selected, Kind::Breadcrumb)
}

/// The crumb where a path ends (the place shown): its text in the Medium
/// font at full ink, the hover fill, no underline; a tab marks a choice,
/// and a crumb is a place, not a choice.
pub(super) fn crumb_here(ui: &Ui, text: &str, id: &str) -> bool {
    let label = format!("{text}###{id}");
    let clicked = theme::crumb_here(ui, &label);
    record(Kind::Breadcrumb, &label);
    clicked
}

pub(super) fn type_crumb(ui: &Ui, glyph: theme::type_glyph::Glyph, text: &str, id: &str, selected: bool) -> bool {
    let label = format!("{text}###{id}");
    let clicked = theme::tab_button(ui, &label, selected, false, Some(glyph));
    record(Kind::Breadcrumb, &label);
    clicked
}

fn navigation(ui: &Ui, text: &str, id: &str, selected: bool, kind: Kind) -> bool {
    let label = format!("{text}###{id}");
    let clicked = theme::nav_tab(ui, &label, selected);
    record(kind, &label);
    clicked
}

/// The mark between two breadcrumbs: a stroked chevron pointing right,
/// faint, 4 pt each side. Draw it between [`breadcrumb`]s on one line.
#[cfg_attr(not(test), allow(dead_code))]
pub fn crumb_separator(ui: &Ui) {
    ui.same_line_with_spacing(0.0, 4.0);
    let [x, y] = ui.cursor_screen_pos();
    ui.dummy([5.0, theme::control_h()]);
    theme::chevron_on(&theme::paint(), [x + 2.5, y + theme::control_h() * 0.5], theme::Chevron::Right, 5.0, theme::FAINT);
    ui.same_line_with_spacing(0.0, 4.0);
}

const RULE_WIDTH: f32 = 1.0;
const RULE_HEIGHT: f32 = 16.0;
const RULE_GAP: f32 = theme::GAP;

/// The total horizontal space between controls in adjacent toolbar groups.
pub(super) const fn strip_rule_width() -> f32 {
    2.0 * RULE_GAP + RULE_WIDTH
}

/// A vertical hairline centred between two toolbar groups.
pub fn strip_rule(ui: &Ui) {
    ui.same_line_with_spacing(0.0, RULE_GAP);
    let [x, y] = ui.cursor_screen_pos();
    let h = theme::control_h();
    ui.dummy([RULE_WIDTH, h]);
    let top = y + ((h - RULE_HEIGHT) * 0.5).round();
    theme::paint()
        .add_rect([x, top], [x + RULE_WIDTH, top + RULE_HEIGHT], theme::RULE)
        .filled(true)
        .build();
    ui.same_line_with_spacing(0.0, RULE_GAP);
}

/// The global bar's bottom edge, independent of its contents.
pub(super) fn bar_bottom_rule(ui: &Ui) {
    let [x, y] = ui.window_pos();
    let [w, h] = ui.window_size();
    ui.get_window_draw_list()
        .add_line([x, y + h - 0.5], [x + w, y + h - 0.5], theme::RULE)
        .build();
}

/// Tabs side by side as one segmented control; the index clicked.
pub fn segmented(ui: &Ui, options: &[&str], id: &str, selected: usize) -> Option<usize> {
    segmented_off(ui, options, &[], id, selected)
}

/// A name field that can submit on Enter.
pub(super) fn name_input(ui: &Ui, id: &str, name: &mut String, hint: &str, width: f32, focus: bool) -> bool {
    if focus {
        ui.set_keyboard_focus_here();
    }
    ui.set_next_item_width(width);
    let enter = ui.input_text(id, name).hint(hint).auto_select_all(true).enter_returns_true(true).build();
    record(Kind::Tool, id);
    enter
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
            ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
        }
        let why = reason(off, i);
        let clicked = {
            let _off = theme::off(ui, why);
            tab(ui, o, &format!("{id}-{i}"), i == selected)
        };
        if pickable(clicked, why) {
            picked = Some(i);
        }
    }
    picked
}

/// The width a [`segmented`] control of `options` takes: each tab and the
/// gaps between them.
pub fn segmented_width(ui: &Ui, options: &[String]) -> f32 {
    let tabs: f32 = options.iter().map(|o| theme::tab_width(ui, o, None)).sum();
    tabs + theme::SEGMENT_GAP * options.len().saturating_sub(1) as f32
}

/// One of `options` in `width`: the [`segmented`] tabs while they fit,
/// else a compact menu that names `label` and the current option and
/// lists every option, so none is cut at the pane's edge. The tabs keep
/// their `{id}-{i}` IDs, as do the menu's rows; the menu is `id`. The
/// index picked.
pub fn choice(ui: &Ui, label: &str, options: &[&str], id: &str, selected: usize, width: f32) -> Option<usize> {
    let owned: Vec<String> = options.iter().map(|o| (*o).to_owned()).collect();
    if segmented_width(ui, &owned) <= width {
        return segmented(ui, options, id, selected);
    }
    let current = options.get(selected).copied().unwrap_or("\u{2014}");
    rich_menu(ui, &format!("{label}: {current}"), id, label, || {
        options
            .iter()
            .enumerate()
            .map(|(i, o)| MenuItem::new(i, format!("{id}-{i}"), "", *o, "").current(i == selected).row())
            .collect()
    })
}

/// Whether `n` options are a choice: a segmented control of one is not drawn.
fn has_choice(n: usize) -> bool {
    n > 1
}

/// A verb that cannot be done now: a greyed-out button, `why` its
/// one-line tooltip, a click on it does nothing. Draws as [`action`] when
/// `off` is `None`.
pub fn action_off(ui: &Ui, text: &str, id: &str, off: Option<&str>) -> bool {
    verb(ui, text, id, theme::ButtonKind::Secondary, off)
}

/// The pane's primary verb, including its disabled reason.
pub(super) fn primary_action_off(ui: &Ui, text: &str, id: &str, off: Option<&str>) -> bool {
    verb(ui, text, id, theme::ButtonKind::Primary, off)
}

fn verb(ui: &Ui, text: &str, id: &str, kind: theme::ButtonKind, off: Option<&str>) -> bool {
    command(ui, &format!("{text}###{id}"), kind, off)
}

/// A command whose label already carries its stable item ID.
pub(crate) fn label_action(ui: &Ui, label: &str, off: Option<&str>) -> bool {
    command(ui, label, theme::ButtonKind::Secondary, off)
}

fn command(ui: &Ui, label: &str, kind: theme::ButtonKind, off: Option<&str>) -> bool {
    let clicked = {
        let _off = theme::off(ui, off);
        theme::button(ui, label, kind)
    };
    record(if visible(label).ends_with(ELLIPSIS) { Kind::Picker } else { Kind::Action }, label);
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

/// A verb on a raised button (a secondary button).
pub fn action(ui: &Ui, text: &str, id: &str) -> bool {
    verb(ui, text, id, theme::ButtonKind::Secondary, None)
}

/// A toolbar verb. Its neutral surface appears on hover or press.
pub fn ghost(ui: &Ui, text: &str, id: &str) -> bool {
    verb(ui, text, id, theme::ButtonKind::Ghost, None)
}

/// A menu or dropdown ending in ▾ that opens a list. The
/// list's body is drawn while the returned token lives. `tip` is its
/// tooltip ("" for none).
pub fn menu<'ui>(ui: &'ui Ui, text: &str, id: &str, tip: &str) -> Option<popup_anchor::AnchoredPopup<'ui>> {
    dropdown(ui, text, id, tip, None, || false, || {})
}

/// A menu that can also open when a drag crosses its button. The caller
/// checks the last item's bounds after the button is drawn.
pub(super) fn drop_menu<'ui>(
    ui: &'ui Ui, text: &str, id: &str, tip: &str, drag_over: impl FnOnce() -> bool,
) -> Option<popup_anchor::AnchoredPopup<'ui>> {
    dropdown(ui, text, id, tip, None, drag_over, || {})
}

/// A labelled property's editable value fills its inspector column.
pub(super) fn field_menu<'ui>(ui: &'ui Ui, text: &str, id: &str, tip: &str) -> Option<popup_anchor::AnchoredPopup<'ui>> {
    dropdown(ui, text, id, tip, Some(ui.content_region_avail()[0]), || false, || {})
}

/// [`field_menu`] `width` wide, for a form whose fields share one width,
/// named by `field`, the label of the row it edits: two rows may show one
/// value ("Map Default").
pub(super) fn field_menu_w<'ui>(ui: &'ui Ui, field: &str, text: &str, id: &str, tip: &str, width: f32) -> Option<popup_anchor::AnchoredPopup<'ui>> {
    let list = dropdown(ui, text, id, tip, Some(width.min(ui.content_region_avail()[0])), || false, || {});
    // The menu's own record is the last one drawn: the list's rows come after.
    name_last_control(field);
    list
}

pub(super) fn name_last_control(field: &str) {
    DRAWN.with(|d| {
        if let Some(last) = d.borrow_mut().as_mut().and_then(|v| v.last_mut()) {
            last.field = Some(field.to_owned());
        }
    });
}

fn dropdown<'ui>(ui: &'ui Ui, text: &str, id: &str, tip: &str, field_width: Option<f32>, drag_over: impl FnOnce() -> bool, prepare: impl FnOnce()) -> Option<popup_anchor::AnchoredPopup<'ui>> {
    let label = format!("{text}###{id}");
    let list = format!("##{id}-list");
    let clicked = match field_width {
        Some(width) => theme::field_button(ui, id, text, theme::Trail::Chevron, width),
        None => theme::menu_button(ui, &label, ui.is_popup_open(&list)),
    };
    // The list always opens from this button, however it was opened.
    let anchor = popup_anchor::last_item_rect(ui);
    let bar_open = field_width.is_none() && menu_bar::visit(ui, &list, menu_bar::hovered(ui), ui.is_popup_open(&list));
    if clicked || bar_open || (!ui.is_popup_open(&list) && drag_over()) {
        ui.open_popup(&list);
    }
    if !tip.is_empty() {
        ui.set_item_tooltip(tip);
    }
    let shown = if text.is_empty() { CHEVRON.to_owned() } else { format!("{text} {CHEVRON}") };
    record_shown(Kind::Menu, &label, &shown);
    if ui.is_popup_open(&list) {
        prepare();
    }
    popup_anchor::place_next_popup_against(ui, &list, anchor);
    // The list's look and padding, pushed for its Begin only: a bar draws
    // with no vertical padding of its own, and the list's rows keep the
    // controls' border.
    let style = theme::popup_style(ui);
    let popup = popup_anchor::begin_placed(ui, &list);
    drop(style);
    popup
}

/// The right-click menu of the last item (a tab, a row, a tree item, a
/// field): opened against that item, never over it
/// ([`popup_anchor::place`]), with the menus' look and padding. Its rows
/// are [`theme::MenuEntry`]s. `id` names the menu, one per item.
pub fn context_menu<'ui>(ui: &'ui Ui, id: &str) -> Option<popup_anchor::AnchoredPopup<'ui>> {
    let list = format!("##{id}-context");
    if ui.is_item_clicked_with_button(dear_imgui_rs::MouseButton::Right) {
        popup_anchor::open_popup_below(ui, &list);
    }
    popup_anchor::place_next_popup(ui, &list);
    let style = theme::popup_style(ui);
    let popup = popup_anchor::begin_placed(ui, &list);
    drop(style);
    popup
}

/// Put the next popup against the last item, its button
/// ([`popup_anchor::place`]): Dear ImGui opens a popup at the mouse, on
/// top of the button it came from.
fn anchor_below(ui: &Ui, id: &str) {
    popup_anchor::place_next_popup_against(ui, id, popup_anchor::last_item_rect(ui));
}

/// Put the next popup at `at` (screen), its x kept inside the window as
/// [`anchor_below`] does: for a popup a menu's row opens, which has no
/// button of its own to sit under.
pub fn next_popup_at(at: [f32; 2], ui: &Ui) {
    let wide = NEXT_POPUP_W.with(|w| w.take()).max(420.0);
    let room = ui.io().display_size()[0] - wide;
    // SAFETY: sets the next window's position on the UI thread's context.
    unsafe {
        dear_imgui_rs::sys::igSetNextWindowPos(
            dear_imgui_rs::sys::ImVec2_c { x: at[0].min(room).max(0.0), y: at[1] },
            dear_imgui_rs::sys::ImGuiCond_Always,
            dear_imgui_rs::sys::ImVec2_c { x: 0.0, y: 0.0 },
        );
    }
}

/// Put the next popup's top right corner at `at` (screen): for a menu
/// whose trigger ends a row, so the list opens under it instead of over
/// it at the mouse. Dear ImGui keeps the popup inside the display.
pub fn next_popup_under_right(at: [f32; 2]) {
    // SAFETY: sets the next window's position on the UI thread's context.
    unsafe {
        dear_imgui_rs::sys::igSetNextWindowPos(
            dear_imgui_rs::sys::ImVec2_c { x: at[0], y: at[1] },
            dear_imgui_rs::sys::ImGuiCond_Always,
            dear_imgui_rs::sys::ImVec2_c { x: 1.0, y: 0.0 },
        );
    }
}

/// Bound the size of the next popup (the one a [`menu`] opens next): at
/// least `min` and at most `max` wide and tall, scrolling past `max`.
pub fn next_popup_size(min: [f32; 2], max: [f32; 2]) {
    NEXT_POPUP_W.with(|w| w.set(min[0]));
    next_window_bounds(min, max);
}

fn next_window_bounds(min: [f32; 2], max: [f32; 2]) {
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

/// What a [`MenuItem`] marks (an icon control's glyph is a [`Mark`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuMark {
    #[default]
    None,
    /// The place or choice in effect (the level open, where edits go):
    /// the selected fill and the accent rule.
    Current,
    /// A toggle that is on: a check at the right.
    Checked,
    /// A setting: a switch at the right, on or off. Picking it flips the
    /// setting and keeps the list open.
    Switch(bool),
}

/// One command of a rich menu ([`rich_menu`]): an icon, a title, a
/// one-line explainer of what it does, its shortcut and its mark. `key`
/// is what a pick answers with; `id` is its stable ID (`title###id`, the
/// label the probe and headless scripts find it by).
#[derive(Clone, Debug)]
pub struct MenuItem<K> {
    pub key: K,
    pub id: String,
    pub icon: &'static str,
    pub title: String,
    pub explain: String,
    pub shortcut: String,
    pub mark: MenuMark,
    /// The icon's colour (a type glyph's); the dim ink when None.
    pub colour: Option<[f32; 4]>,
    /// An option's value at the right, with a chevron ("" for none): the
    /// row opens a list of choices and keeps its menu open.
    pub value: String,
    /// Picking it leaves the menu open (it opens a list of its own).
    pub keep_open: bool,
    /// Why it is unavailable: the row fades and says this in place of
    /// its explainer.
    pub off: Option<String>,
    /// It opens a list of its own: a chevron at its right, and picking it
    /// leaves the menu open.
    pub submenu: bool,
}

impl<K> MenuItem<K> {
    pub fn new(key: K, id: impl Into<String>, icon: &'static str, title: impl Into<String>, explain: impl Into<String>) -> Self {
        Self {
            key,
            id: id.into(),
            icon,
            title: title.into(),
            explain: explain.into(),
            shortcut: String::new(),
            mark: MenuMark::None,
            colour: None,
            value: String::new(),
            keep_open: false,
            off: None,
            submenu: false,
        }
    }

    /// The icon in `colour` (a type glyph's).
    pub fn colour(mut self, colour: [f32; 4]) -> Self {
        self.colour = Some(colour);
        self
    }

    /// A switch at the right showing `on`.
    pub fn switch(mut self, on: bool) -> Self {
        self.mark = MenuMark::Switch(on);
        self
    }

    /// An option showing `value` at the right; it opens a list of its own.
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self.keep_open = true;
        self
    }

    /// A row that opens a list of its own: the chevron at its right.
    pub fn submenu(mut self) -> Self {
        self.submenu = true;
        self.keep_open = true;
        self
    }

    /// Picking it leaves the menu open.
    pub fn keep_open(mut self) -> Self {
        self.keep_open = true;
        self
    }

    pub fn shortcut(mut self, keys: impl Into<String>) -> Self {
        self.shortcut = keys.into();
        self
    }

    /// Marked as the one in effect when `on`.
    pub fn current(mut self, on: bool) -> Self {
        if on {
            self.mark = MenuMark::Current;
        }
        self
    }

    /// Checked when `on` (a toggle).
    pub fn checked(mut self, on: bool) -> Self {
        if on {
            self.mark = MenuMark::Checked;
        }
        self
    }

    /// Unavailable, for `why`, when it is given.
    pub fn off(mut self, why: Option<impl Into<String>>) -> Self {
        self.off = why.map(Into::into);
        self
    }

    /// What the row's second line says: the reason it is off, else its
    /// explainer.
    pub fn line(&self) -> &str {
        self.off.as_deref().unwrap_or(&self.explain)
    }

    /// This item as a row of its menu.
    pub fn row(self) -> MenuRow<K> {
        MenuRow::Item(self)
    }

    /// The label the row is drawn under.
    pub fn label(&self) -> String {
        format!("{}###{}", self.title, self.id)
    }
}

/// A row of a rich menu.
#[derive(Clone, Debug)]
pub enum MenuRow<K> {
    /// A small caps label over the items after it.
    Group(String),
    /// A rule between groups.
    Rule,
    Item(MenuItem<K>),
}

impl<K> MenuRow<K> {
    pub fn group(label: impl Into<String>) -> Self {
        Self::Group(label.into())
    }
}

impl<K> From<MenuItem<K>> for MenuRow<K> {
    fn from(item: MenuItem<K>) -> Self {
        Self::Item(item)
    }
}

/// A [`menu`] whose list is rich rows (docs/apps/studio/design-standards.md,
/// "Menus"): each command with its icon, title, explainer, shortcut and
/// mark. `rows` runs only while the list is open. The key of the row
/// picked this frame; a pick closes the list.
pub fn rich_menu<K: Clone>(ui: &Ui, text: &str, id: &str, tip: &str, rows: impl FnOnce() -> Vec<MenuRow<K>>) -> Option<K> {
    let _popup = menu(ui, text, id, tip)?;
    rich_rows(ui, &rows(), false)
}

/// The width a rich list of `rows` takes, popup padding left out: as wide
/// as its widest title and explainer, at most [`theme::MENU_MAX_W`] with
/// the padding.
pub fn rich_width<K>(ui: &Ui, rows: &[MenuRow<K>]) -> f32 {
    let mut text = 0.0f32;
    for row in rows {
        let MenuRow::Item(item) = row else { continue };
        let trail = theme::menu_row_trail(ui, &trail_text(item), item.mark == MenuMark::Checked, switch_of(item).is_some());
        text = text
            .max(ui.calc_text_size(&item.title)[0] + trail)
            .max(theme::caption_width(ui, item.line()));
    }
    let natural = text + theme::MENU_ICON_COL + 2.0 * theme::MENU_PAD_X;
    let cap = theme::MENU_MAX_W - 2.0 * theme::POPUP_PADDING[0];
    natural.max(theme::MENU_MIN_ROW_W).min(cap).ceil()
}

/// Draw `rows` in the open popup. With `fill`, rows take the popup's whole
/// width (a list given a fixed width); else the list is [`rich_width`].
/// The key of the row picked this frame; a pick closes the popup.
pub fn rich_rows<K: Clone>(ui: &Ui, rows: &[MenuRow<K>], fill: bool) -> Option<K> {
    let mut width = rich_width(ui, rows);
    if fill {
        width = width.max(ui.content_region_avail()[0]);
    }
    let spacing = ui.clone_style().item_spacing()[0];
    let _spacing = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([spacing, 0.0]));
    let mut picked = None;
    let mut close = false;
    for row in rows {
        match row {
            MenuRow::Group(label) => theme::menu_group(ui, label, width),
            MenuRow::Rule => theme::menu_rule(ui, width),
            MenuRow::Item(item) => {
                if rich_row(ui, item, width) && picked.is_none() {
                    picked = Some(item.key.clone());
                    close = !item.keep_open && switch_of(item).is_none();
                }
            }
        }
    }
    if close {
        ui.close_current_popup();
    }
    picked
}

/// One rich row `width` wide at the cursor, for a list drawn row by row
/// (a row with a drop target or a control after it). Whether it was
/// picked; it closes nothing.
pub fn rich_row<K>(ui: &Ui, item: &MenuItem<K>, width: f32) -> bool {
    let look = theme::MenuRowLook {
        icon: item.icon,
        title: &item.title,
        explain: item.line(),
        shortcut: &item.shortcut,
        current: item.mark == MenuMark::Current,
        checked: item.mark == MenuMark::Checked,
        colour: item.colour,
        switch: switch_of(item),
        value: &item.value,
        danger: false,
        submenu: item.submenu,
    };
    // An item that is off says why as its tooltip; one whose text is cut
    // shows it whole.
    let (clicked, cut) = {
        let _off = theme::off(ui, item.off.as_deref());
        theme::menu_row(ui, &item.label(), width, &look)
    };
    if item.off.is_none() && cut && ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::FOR_TOOLTIP) {
        ui.tooltip_text(tooltip(&format!("{}: {}", item.title, item.line())));
    }
    clicked && item.off.is_none()
}

/// A tile menu (docs/apps/studio/design-standards.md, "Menus"): `items` as icon
/// tiles, `columns` to a line, each its glyph in its ink over its title;
/// its explainer, or why it is off, is its tooltip. The key of the tile
/// picked this frame; a pick closes the popup.
pub fn rich_tiles<K: Clone>(ui: &Ui, items: &[MenuItem<K>], columns: usize) -> Option<K> {
    let _spacing = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([theme::MENU_TILE_GAP, theme::MENU_TILE_GAP]));
    let mut picked = None;
    for (i, item) in items.iter().enumerate() {
        if i % columns.max(1) != 0 {
            ui.same_line();
        }
        let colour = item.colour.unwrap_or(theme::DIM);
        let (clicked, _cut) = {
            let _off = theme::off(ui, item.off.as_deref());
            theme::menu_tile(ui, &item.label(), (item.icon, colour), &item.title, item.mark == MenuMark::Current)
        };
        if item.off.is_none() && ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::FOR_TOOLTIP) {
            ui.tooltip_text(tooltip(&format!("{}: {}", item.title, item.line())));
        }
        if clicked && item.off.is_none() && picked.is_none() {
            picked = Some(item.key.clone());
        }
    }
    if picked.is_some() {
        ui.close_current_popup();
    }
    picked
}

/// A row's switch, when it is a setting.
fn switch_of<K>(item: &MenuItem<K>) -> Option<bool> {
    match item.mark {
        MenuMark::Switch(on) => Some(on),
        _ => None,
    }
}

/// What a row shows at its right in text: its value, else its shortcut.
fn trail_text<K>(item: &MenuItem<K>) -> String {
    if item.value.is_empty() { item.shortcut.clone() } else { format!("{} {CHEVRON}", item.value) }
}

/// The most a tooltip says, in characters.
pub const TOOLTIP_MAX: usize = 90;

/// `text` on one line, cut to [`TOOLTIP_MAX`] characters.
pub fn tooltip(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= TOOLTIP_MAX {
        return line;
    }
    let cut: String = line.chars().take(TOOLTIP_MAX - 1).collect();
    format!("{}{ELLIPSIS}", cut.trim_end())
}

/// The item's tooltip as data, one value a line (a path, then what it
/// holds), not prose. The one tooltip that breaks lines:
/// `tooltips_are_one_plain_line` checks prose tooltips and leaves this
/// one alone by its name. Empty lines are left out.
pub fn tooltip_data<S: AsRef<str>>(ui: &Ui, lines: &[S]) {
    ui.set_item_tooltip(data_lines(lines));
}

/// [`tooltip_data`] shown now, for a hover the caller tested itself.
pub fn tooltip_data_now<S: AsRef<str>>(ui: &Ui, lines: &[S]) {
    ui.tooltip_text(data_lines(lines));
}

fn data_lines<S: AsRef<str>>(lines: &[S]) -> String {
    lines.iter().map(AsRef::as_ref).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// The width of a [`menu`] labelled `text`, with the spacing after it.
pub fn menu_width(ui: &Ui, text: &str) -> f32 {
    theme::menu_button_width(ui, text, false) + ui.clone_style().item_spacing()[0]
}

/// A toolbar button, picker (including its ellipsis) or named tool, with
/// the current item spacing after it.
pub(super) fn button_width(ui: &Ui, text: &str) -> f32 {
    ui.calc_text_size(text)[0] + 2.0 * theme::space().bar_control_pad + ui.clone_style().item_spacing()[0]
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

/// The game status opens a list. An idle session has a hollow dot.
pub(super) fn status_menu(ui: &Ui, tone: crate::play::LinkTone, text: &str, id: &str, list: &str) -> bool {
    let label = format!("{text}###{id}");
    let open = ui.is_popup_open(list);
    let clicked = theme::menu_button_with_dot(ui, &label, open, Some(!matches!(tone, crate::play::LinkTone::Idle)));
    let clicked = clicked | menu_bar::visit(ui, list, menu_bar::hovered(ui), open);
    record_shown(Kind::Menu, &label, &format!("{text} {CHEVRON}"));
    clicked
}

/// The size of the game status menu, including its dot and chevron.
pub(super) fn status_menu_width(ui: &Ui, text: &str) -> f32 {
    theme::menu_button_width(ui, text, true)
}

pub(super) fn status_menu_height(ui: &Ui, text: &str) -> f32 {
    theme::menu_button_height(ui, text)
}

/// A picker opens a dialog and carries a single trailing ellipsis.
pub fn picker(ui: &Ui, text: &str, id: &str) -> bool {
    let label = format!("{text}{ELLIPSIS}###{id}");
    let clicked = theme::button(ui, &label, theme::ButtonKind::Ghost);
    record(Kind::Picker, &label);
    clicked
}

pub use picker as picker_text;

/// The bar's search: the search glyph and its Cmd+K key cap. It opens the
/// command bar; an icon, so it records as a tool.
pub fn search(ui: &Ui, id: &str, tip: &str, width: f32) -> bool {
    let clicked = theme::search_button(ui, id, tip, width);
    record(Kind::Tool, &format!("{}##{id}", theme::icon::SEARCH));
    clicked
}

/// A status read-out: text with no frame. `colour` None is the dim text.
pub fn readout(ui: &Ui, text: &str, colour: Option<[f32; 4]>) {
    ui.text_colored(colour.unwrap_or(theme::DIM), text);
    record(Kind::Readout, text);
}

/// [`readout`] that wraps at the panel's edge instead of clipping there: for
/// a sentence of a side panel.
pub fn note(ui: &Ui, text: &str, colour: Option<[f32; 4]>) {
    let _wrap = ui.push_text_wrap_pos(0.0);
    readout(ui, text, colour);
}

/// A setting switch that applies its toggle to `on`.
pub fn toggle(ui: &Ui, text: &str, id: &str, on: &mut bool) -> bool {
    let changed = switch(ui, text, id, *on);
    if changed {
        *on = !*on;
    }
    changed
}

/// A setting as a [`theme::toggle_button`]: the label inside the control,
/// lit while `on`; a click flips `on`. Prefer it to a [`switch`] in a
/// toolbar, where a switch would sit between two words. Whether it was
/// clicked.
pub fn toggle_button(ui: &Ui, glyph: Option<&str>, text: &str, id: &str, on: &mut bool) -> bool {
    let clicked = theme::toggle_button(ui, glyph, text, id, *on);
    record(Kind::Toggle, &format!("{text}###{id}"));
    if clicked {
        *on = !*on;
    }
    clicked
}

/// A filter chip of a chip row (a type to list): a setting, so it records
/// as a toggle. `on` draws it selected; whether it was clicked.
pub fn filter_chip(ui: &Ui, glyph: Option<(&str, [f32; 4])>, text: &str, id: &str, on: bool) -> bool {
    let clicked = theme::filter_chip(ui, glyph, text, id, on);
    record(Kind::Toggle, &format!("{text}###{id}"));
    clicked
}

/// The width of a [`filter_chip`] labelled `text` with a glyph or not.
pub fn filter_chip_width(ui: &Ui, glyph: Option<&str>, text: &str) -> f32 {
    theme::caption_width(ui, text) + 2.0 * theme::BADGE_PAD + glyph.map_or(0.0, |g| ui.calc_text_size(g)[0] + 4.0)
}

/// The width of a [`switch`] labelled `text`: the track, the label tight
/// after it and the clear space it keeps after the label.
pub fn switch_width(ui: &Ui, text: &str) -> f32 {
    if text.is_empty() {
        return SWITCH_W;
    }
    SWITCH_W + SWITCH_LABEL_GAP + ui.calc_text_size(text)[0] + SWITCH_TRAIL
}

/// A switch's track.
const SWITCH_W: f32 = 28.0;
const SWITCH_H: f32 = 16.0;
/// From the track to its label: tighter than any gap between controls,
/// so a label reads with its own switch.
const SWITCH_LABEL_GAP: f32 = theme::TIGHT;
/// The clear space a labelled switch keeps after its label (part of its
/// hit area), so the next control on the line stands well apart from
/// the label: with the item spacing after it, at least 14 pt against the
/// label's 5.
const SWITCH_TRAIL: f32 = 8.0;

/// A setting switch with a neutral track and a thumb indicating the state,
/// its label just after the track. Returns activation so the caller can
/// apply the change.
pub fn switch(ui: &Ui, text: &str, id: &str, on: bool) -> bool {
    let label = format!("{text}###{id}");
    let h = theme::control_h();
    let (clicked, hovered, held) = theme::press_box(ui, &label, [switch_width(ui, text), h]);
    let [x, y0] = ui.item_rect_min();
    let alpha = ui.clone_style().alpha();
    let ink = |c: [f32; 4]| theme::faded(c, alpha);
    let top = y0 + (h - SWITCH_H) * 0.5;
    let dl = theme::paint();
    let (min, max) = ([x, top], [x + SWITCH_W, top + SWITCH_H]);
    let track = match (held, on, hovered) {
        (true, _, _) => theme::RAISED_PRESS,
        (_, true, true) => theme::SELECT_HOVER,
        (_, true, _) => theme::SELECT,
        (_, _, true) => theme::HOVER,
        _ => theme::INPUT,
    };
    let border = if hovered || held { theme::BOX_HOVER } else { theme::RULE_STRONG };
    dl.add_rect(min, max, ink(track)).rounding(SWITCH_H * 0.5).filled(true).build();
    dl.add_rect([x + 0.5, top + 0.5], [x + SWITCH_W - 0.5, top + SWITCH_H - 0.5], ink(border))
        .rounding(SWITCH_H * 0.5)
        .build();
    let knob = [x + if on { 20.0 } else { 8.0 }, top + SWITCH_H * 0.5];
    dl.add_circle(knob, 5.0, ink(if on { theme::TEXT } else { theme::DIM })).filled(true).build();
    let ty = y0 + ((h - ui.text_line_height()) * 0.5).round();
    dl.add_text([x + SWITCH_W + SWITCH_LABEL_GAP, ty], ink(theme::TEXT), text);
    theme::nav_ring(ui);
    record(Kind::Toggle, &label);
    clicked
}

/// A tool of the World's strip: an icon `glyph` (its name is the tooltip
/// the caller sets), a neutral selected fill when `on`, with a small chevron
/// at its foot when it `opens` a list.
pub fn tool(ui: &Ui, glyph: &str, id: &str, on: bool, opens: bool) -> bool {
    let label = format!("{glyph}##{id}");
    let clicked = theme::icon_button(ui, glyph, id, "", on);
    if opens {
        let [x1, y1] = ui.item_rect_max();
        theme::chevron_on(&theme::paint(), [x1 - 5.0, y1 - 4.0], theme::Chevron::Down, 4.0, theme::DIM);
        record_shown(Kind::Menu, &label, &format!("{glyph} {CHEVRON}"));
    } else {
        record(Kind::Tool, &label);
    }
    clicked
}

/// A named tool uses bright text on a neutral fill when selected.
pub(super) fn named_tool(ui: &Ui, text: &str, id: &str, on: bool) -> bool {
    let label = format!("{text}###{id}");
    let clicked = theme::tool_label(ui, &label, on);
    record(Kind::Tool, &label);
    clicked
}

/// The windows whose every labelled widget must be one of the kinds: the
/// global bar and its breadcrumbs, the document strip and its level menu,
/// the Bench header, the Map home's rail of tools and the drawer row.
pub const CHROME: [&str; 5] = [
    "##studio-bar",
    super::document_tabs::WINDOW,
    "##bench-head",
    "##side-rail",
    "##drawer-row",
];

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
        // A label cut to fit ends in the ellipsis too; only there.
        let stray_ellipsis = if d.cut { v.trim_end_matches(ELLIPSIS).contains(ELLIPSIS) } else { v.contains(ELLIPSIS) };
        let wrong = match d.kind {
            Kind::Menu => (!menu).then_some("a menu ends in its chevron mark"),
            Kind::Picker => (!picker).then_some("a picker ends in …"),
            Kind::Tool | Kind::Readout => None,
            _ if menu || stray_ellipsis => Some("only a menu has the chevron mark and only a picker the ellipsis"),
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
    // Breadcrumbs and document tabs name assets. Two open tags can share a
    // leaf name, and a document may be named after a fixed control.
    for d in drawn.iter().filter(|d| !matches!(d.kind, Kind::Readout | Kind::Tool | Kind::Breadcrumb)
        && !(d.window == super::document_tabs::WINDOW && d.kind == Kind::Tab)
        // The Open level picker's game tabs are the games' names, which differ by a number.
        && !d.label.contains("###here-tabs-")
        // So are the Imports page's: Halo 1 and Halo 3.
        && !d.label.contains("###imports-game-")) {
        let n = match (d.kind, d.field.as_deref()) {
            // The number in a repair's subject (Halo 1, Halo 3) is part of
            // the name. Only captions with trailing counts lose the number.
            (Kind::Action | Kind::Picker, Some(row)) => row.trim().to_lowercase(),
            (_, Some(field)) => name(field),
            (_, None) => name(&d.shown),
        };
        if n.is_empty() {
            continue;
        }
        match seen.iter().find(|(m, e)| *m == n && e.label != d.label) {
            Some((_, e)) => out.push(format!(
                "{:?} and {:?} share the name {n:?} ({:?} {} in {}, {:?} {} in {})",
                e.shown, d.shown, e.kind, e.label, e.window, d.kind, d.label, d.window
            )),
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

const DIALOG_MARGIN: f32 = theme::GROUP_GAP;

/// Width available to a content-sized form before its first layout.
/// Keep a practical minimum for inputs. Narrower screens can scroll.
pub(crate) fn dialog_width(ui: &Ui, preferred: f32) -> f32 {
    let outer = DIALOG_MARGIN + theme::WINDOW_PADDING[0];
    (ui.main_viewport().work_size()[0] - 2.0 * outer).max(180.0).min(preferred)
}

/// Leave room for the shadow and keep the title bar reachable even
/// when the requested minimum is larger than the work area.
fn dialog_bounds(work: [f32; 2], mut min: [f32; 2], mut max: [f32; 2]) -> ([f32; 2], [f32; 2]) {
    for axis in 0..2 {
        let room = (work[axis] - 2.0 * DIALOG_MARGIN).max(1.0);
        max[axis] = max[axis].min(room);
        min[axis] = min[axis].min(max[axis]);
    }
    (min, max)
}

/// A picker's dialog, up while `want` is. A pick, the title's close
/// button and Escape all dismiss it. Only a pick runs the caller's action.
/// `want` is the state an agent method sets (`<picker>` calls), so the
/// window and the method open and close the same dialog. `min` and `max`
/// bound its size.
pub fn dialog(ui: &Ui, id: &str, want: &mut bool, min: [f32; 2], max: [f32; 2], body: impl FnOnce() -> bool) {
    let up = ui.is_popup_open(id);
    if *want && !up {
        ui.open_popup(id);
    } else if !*want {
        // Dismissed elsewhere (a pick an agent made, a caller's reset):
        // the popup closes before its window begins, so the frame shows
        // no empty box and the body runs none of its actions.
        if up {
            close_popup_unshown(id);
        }
        return;
    }
    place_dialog(ui, min, max);
    let mut open = true;
    let Some(modal) = theme::dialog_surface(ui, id, Some(&mut open), dear_imgui_rs::WindowFlags::empty()) else {
        *want = false;
        return;
    };
    let picked = body();
    let close = ui.is_key_pressed(dear_imgui_rs::Key::Escape) || picked;
    if close {
        ui.close_current_popup();
    }
    drop(modal);
    *want = open && !close;
}

/// Close the popup `id` names in the current window (and any opened over
/// it) without beginning it: Dear ImGui's `ClosePopupToLevel` at its place
/// in the open-popup stack.
fn close_popup_unshown(id: &str) {
    use dear_imgui_rs::sys;
    let Ok(name) = std::ffi::CString::new(id) else { return };
    // SAFETY: reads and edits the UI thread's own context; the stack is
    // only walked up to its size.
    unsafe {
        let popup = sys::igGetID_Str(name.as_ptr());
        let stack = &(*sys::igGetCurrentContext()).OpenPopupStack;
        let level = (0..stack.Size).find(|&n| (*stack.Data.add(n as usize)).PopupId == popup);
        if let Some(level) = level {
            sys::igClosePopupToLevel(level, true);
        }
    }
}

/// Enter (the main key or the keypad's), alone, while no text field has
/// the keys: a dialog's default action, the button
/// [`theme::enter_ring`] marks. Escape stays Cancel.
pub fn enter_pressed(ui: &Ui) -> bool {
    let io = ui.io();
    !io.want_text_input()
        && !io.key_super()
        && !io.key_ctrl()
        && !io.key_alt()
        && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter))
}

/// A content-sized dialog whose caller owns its popup and close logic.
/// Pass a flag for title-bar dismissal, or None when an explicit answer
/// is required. Fixed-width canvases remain reachable on small screens.
pub(crate) fn auto_dialog<'ui>(ui: &'ui Ui, id: &'ui str, open: Option<&'ui mut bool>) -> Option<theme::DialogSurface<'ui>> {
    use dear_imgui_rs::WindowFlags;
    if !ui.is_popup_open(id) {
        return None;
    }
    // Centred every frame: its first frames measure wrapped text at a
    // narrow width, and the size it settles to stays centred.
    place_dialog(ui, [0.0; 2], [f32::MAX; 2]);
    theme::dialog_surface(ui, id, open, WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::HORIZONTAL_SCROLLBAR)
}

/// The next window, a dialog, centred on the main window's work area
/// every frame and bounded by `min` and `max` within it.
fn place_dialog(ui: &Ui, min: [f32; 2], max: [f32; 2]) {
    let viewport = ui.main_viewport();
    let [x, y] = viewport.work_pos();
    let [w, h] = viewport.work_size();
    let (min, max) = dialog_bounds([w, h], min, max);
    next_window_bounds(min, max);
    // Centred every frame, so a resized window re-centres it; dialogs
    // are not dragged (docs/apps/studio/design-standards.md, "Views are anchored").
    // SAFETY: sets only the next window on the UI thread's context.
    unsafe {
        dear_imgui_rs::sys::igSetNextWindowPos(
            dear_imgui_rs::sys::ImVec2_c { x: x + w * 0.5, y: y + h * 0.5 },
            dear_imgui_rs::sys::ImGuiCond_Always,
            dear_imgui_rs::sys::ImVec2_c { x: 0.5, y: 0.5 },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialogs_fit_the_work_area_without_expanding_short_prompts() {
        let picker = ([560.0, 420.0], [760.0, 760.0]);
        assert_eq!(dialog_bounds([1280.0, 900.0], picker.0, picker.1), picker);
        assert_eq!(dialog_bounds([500.0, 360.0], picker.0, picker.1), ([468.0, 328.0], [468.0, 328.0]));
        assert_eq!(dialog_bounds([640.0, 360.0], [360.0, 0.0], [560.0, 400.0]), ([360.0, 0.0], [560.0, 328.0]));
    }

    #[test]
    fn dismissing_a_nested_picker_keeps_the_decision_dialog_and_its_inset() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([500.0, 360.0], 1.0) else {
            return;
        };
        let outer = "Edit target###test-target";
        let inner = "Choose###test-picker";
        let mut frames = 0;
        for frame in 0..3 {
            h.draw(|ui| {
                ui.window("Host###nested-test").build(|| {
                    if frame == 0 {
                        ui.open_popup(outer);
                    }
                    let font = ui.current_font();
                    let parent = auto_dialog(ui, outer, None).expect("still awaiting an explicit answer");
                    assert_eq!(ui.current_font(), font);
                    // Inside the 16 pt work area margin, each dialog has
                    // a 12 by 8 pt inset below its 56 pt head.
                    assert_eq!(dialog_width(ui, 760.0), 444.0);
                    assert_eq!(dialog_width(ui, 300.0), 300.0);
                    let origin = ui.cursor_pos();
                    assert_eq!(origin, [12.0, 64.0]);
                    ui.dummy([310.0, 30.0]);
                    let next = ui.cursor_pos();
                    if frame == 0 {
                        ui.open_popup(inner);
                    }
                    // ImGui closes the child when its open flag clears.
                    let mut show_child = frame == 0;
                    {
                        let child = auto_dialog(ui, inner, Some(&mut show_child));
                        assert_eq!(child.is_some(), frame == 0);
                        if child.is_some() {
                            assert_eq!(ui.cursor_pos(), origin);
                            ui.dummy([200.0, 50.0]);
                        }
                    }
                    assert_eq!(ui.cursor_pos(), next);
                    assert_eq!(ui.current_font(), font);
                    if frame == 2 {
                        assert!(!ui.is_popup_open(inner));
                        ui.close_current_popup();
                    }
                    drop(parent);
                    assert_eq!(ui.is_popup_open(outer), frame != 2);
                    frames += 1;
                });
            }).unwrap();
        }
        assert_eq!(frames, 3);
    }

    #[test]
    fn dialogs_keep_the_title_above_a_scrolling_body_and_dismiss_without_a_pick() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([500.0, 360.0], 1.0) else {
            return;
        };
        let mut want = true;
        let mut drawn = 0;
        for frame in 0..4 {
            if frame == 3 {
                want = false;
            }
            h.draw(|ui| {
                let _compact = theme::density(ui, theme::Density::Compact);
                let _flush = ui.push_style_var(dear_imgui_rs::StyleVar::WindowPadding([0.0; 2]));
                ui.window("Host###dialog-host").build(|| {
                    let font = ui.current_font();
                    dialog(ui, "Choose a map###dialog-test", &mut want, [560.0, 420.0], [760.0; 2], || {
                        drawn += 1;
                        assert_eq!(theme::current_density(), theme::Density::Comfortable);
                        assert_eq!(ui.current_font(), font);
                        let [x, y] = ui.window_pos();
                        let [px, py] = theme::WINDOW_PADDING;
                        let height = theme::PANE_HEAD_H;
                        assert_eq!(([px, py], height), ([12.0, 8.0], 56.0));
                        theme::section(ui, "Maps");
                        assert_eq!(ui.item_rect_min(), [x + px, y + height + py]);
                        ui.dummy([1.0, 800.0]);
                        if frame == 2 {
                            assert_eq!(ui.window_size(), [468.0, 328.0]);
                            assert!(ui.scroll_max_y() > 0.0);
                        }
                        false
                    });
                    assert_eq!(theme::current_density(), theme::Density::Compact);
                    assert_eq!(ui.clone_style().window_padding(), [0.0; 2]);
                    assert_eq!(ui.current_font(), font);
                });
            }).unwrap();
        }
        assert_eq!(drawn, 3, "a dismissal must not execute dialog actions");
        assert!(!want);
    }

    /// A rect as (x, y, w, h); the right and bottom edges are the sums.
    fn rect(x: f32, y: f32, w: f32, h: f32) -> [f32; 4] {
        [x, y, x + w, y + h]
    }

    fn d(kind: Kind, label: &str, window: &str) -> Drawn {
        Drawn { kind, label: label.into(), shown: visible(label).into(), window: window.into(), cut: false, field: None }
    }

    fn item(label: &str, window: &str) -> crate::probe::Item {
        crate::probe::Item { label: label.into(), window: window.into(), rect: [0.0; 4] }
    }

    #[test]
    fn repair_buttons_are_named_by_the_problem_they_fix() {
        let repair = |id: &str, source: &str| Drawn {
            field: Some(format!("Update · {source} is out of date")),
            ..d(Kind::Action, &format!("Update###{id}"), "home")
        };
        let a = repair("a", "Halo 1 disc");
        assert!(check(&[], &[a.clone(), repair("b", "Halo 3 disc")]).is_empty());
        assert_eq!(check(&[], &[a, repair("b", "Halo 1 disc")]).len(), 1);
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
        assert!(check_overlay(&[t(&format!("name{ELLIPSIS}"))], None).is_empty(), "the cut mark is in the font");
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
            d(Kind::Tool, "\u{e151}##bar-studio", "##studio-bar"),
            d(Kind::Menu, "Maps \u{25be}###bar-menu-maps", "##studio-bar"),
            d(Kind::Menu, "Modes \u{25be}###bar-menu-modes", "##studio-bar"),
            d(Kind::Menu, "Unsaved content package \u{25be}###bar-writes", "##studio-bar"),
            d(Kind::Menu, "Example level \u{25be}###link-pill", "##studio-bar"),
            d(Kind::Tab, "example###document-Map", "##document-tabs"),
            d(Kind::Tab, "Tag data###lens-primary", "##bench-head"),
            d(Kind::Tab, "Jobs (0)###drawer-jobs", "##drawer-row"),
            d(Kind::Tab, "Changes###lens-changes", "##bench-head"),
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
            d(Kind::Menu, "Package###package", "##studio-bar"),
            d(Kind::Picker, "Level###level", "##studio-bar"),
            d(Kind::Tab, "Packages###lens", "##bench-head"),
            d(Kind::Menu, "Packages (10 on) \u{25be}###bar-packages", "##studio-bar"),
        ];
        let items = [item("New...###new", "##document-tabs"), item("##hidden", "##studio-bar")];
        let found = check(&items, &drawn);
        let has = |s: &str| found.iter().any(|f| f.contains(s));
        assert!(has("Find...###find"), "{found:?}");
        assert!(has("\"Packages \u{25be}###tab\" in ##studio-bar: only a menu"), "{found:?}");
        assert!(has("a menu ends in"), "{found:?}");
        assert!(has("a picker ends in"), "{found:?}");
        assert!(has("New...###new\" in ##document-tabs is drawn without a kind"), "{found:?}");
        assert!(has("share the name \"packages\""), "{found:?}");
        // A menu's ▾ is drawn, not in its Dear ImGui label: what shows counts.
        let drawn_mark = Drawn { shown: "Levels \u{25be}".into(), ..d(Kind::Menu, "Levels###levels", "##studio-bar") };
        assert_eq!(check(&[item("Levels###levels", "##studio-bar")], &[drawn_mark]), Vec::<String>::new());
        assert!(!has("##hidden"), "{found:?}");
    }

}
