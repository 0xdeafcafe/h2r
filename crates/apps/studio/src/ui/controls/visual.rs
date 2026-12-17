//! The visual controls (docs/apps/studio/design-standards.md, "Visual
//! tools"): a tool is an icon in a grouped toolbar, a value is set by
//! dragging something that looks like it (a bar's fill, a dial, a ball, a
//! swatch, the sky), and a choice that changes the look is a tile showing
//! it. No control here is a number box: a number shows faint under the
//! pointer or while dragging, and a double-click types an exact one.
use std::cell::{Cell, RefCell};

use dear_imgui_rs::{ChildFlags, Key, MouseButton, StyleColor, Ui};

use super::{Kind, record};
use crate::theme::tool_glyph::ToolGlyph;
use crate::theme::{self, Face, Paint, Press, ValueBar};

/// The one way forward in an empty preview. Keep the command's usual ID
/// and refusal so keyboard navigation and the UI probe see the same action.
pub(crate) struct EmptyAction<'a> {
    pub label: &'a str,
    pub id: &'a str,
    pub off: Option<&'a str>,
}

/// A centred message inside an existing canvas or pane. Reserve the inset
/// and command first. Short panes lose the glyph, then the supporting copy.
/// No invisible hit target covers the button.
pub(crate) fn empty_view(
    ui: &Ui,
    size: [f32; 2],
    glyph: &str,
    title: &str,
    hint: &str,
    action: Option<EmptyAction<'_>>,
) -> bool {
    empty_view_in(ui, size, glyph, title, hint, action, false)
}

thread_local! {
    /// The last [`empty_card`] drawn, by frame: what marks drawn under it
    /// keep their labels clear of ([`card_keep_out`]).
    static CARD: std::cell::Cell<Option<(usize, [f32; 4])>> = const { std::cell::Cell::new(None) };
}

/// Where an [`empty_card`] stood this frame or the last (`[x0, y0, x1,
/// y1]`): labels drawn under it are left out there, not half hidden.
pub(crate) fn card_keep_out(ui: &Ui) -> Option<[f32; 4]> {
    CARD.with(|c| c.get()).filter(|(f, _)| ui.frame_count().saturating_sub(*f) <= 1).map(|(_, r)| r)
}

/// [`empty_view`] on a solid card of its own: over a picture or marks
/// that would show through its text (the World and the cinematic stage
/// with no live view).
pub(crate) fn empty_card(
    ui: &Ui,
    size: [f32; 2],
    glyph: &str,
    title: &str,
    hint: &str,
    action: Option<EmptyAction<'_>>,
) -> bool {
    empty_view_in(ui, size, glyph, title, hint, action, true)
}

fn empty_view_in(
    ui: &Ui,
    [w, h]: [f32; 2],
    glyph: &str,
    title: &str,
    hint: &str,
    action: Option<EmptyAction<'_>>,
    card: bool,
) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let cx = x + w * 0.5;
    let pad = if card { theme::GROUP_GAP } else { theme::EDGE };
    let width = (w - 2.0 * pad).clamp(1.0, 360.0);
    let height = (h - 2.0 * pad).max(0.0);
    let line = ui.text_line_height();
    let heading = line + 3.0;
    let button = action.as_ref().map_or(0.0, |_| theme::control_h());
    let gap = if action.is_some() { theme::GROUP_GAP } else { 0.0 };
    let room = height - button - gap;
    let mut rows = Vec::<String>::new();
    let mut cut = false;
    let max_rows = (((room - heading - theme::GAP) / line).floor() as usize).min(3);
    for word in hint.split_whitespace() {
        if let Some(row) = rows.last_mut() {
            let next = format!("{row} {word}");
            if ui.calc_text_size(&next)[0] <= width {
                *row = next;
                continue;
            }
        }
        if rows.len() == max_rows {
            cut = true;
            if let Some(last) = rows.last_mut() {
                *last = theme::fit(ui, &format!("{last}…"), width);
            }
            break;
        }
        let fitted = theme::fit(ui, word, width);
        cut |= fitted != word;
        rows.push(fitted);
    }
    let text_h = if room < heading { 0.0 } else if rows.is_empty() { heading } else { heading + theme::GAP + rows.len() as f32 * line };
    let icon_h = if !glyph.is_empty() && room >= text_h + 42.0 { 42.0 } else { 0.0 };
    let total = icon_h + text_h + if text_h > 0.0 { gap } else { 0.0 } + button;
    let mut top = y + ((h - total) * 0.5).round();
    if card && total > 0.0 {
        // As wide as its widest line, title, hint row or button.
        let title_w = {
            let _title = ui.push_font_with_size(None, heading);
            ui.calc_text_size(theme::fit(ui, title, width))[0]
        };
        let button_w = action.as_ref().map_or(0.0, |c| theme::action_width(ui, c.label, theme::ButtonKind::Primary));
        let used = rows.iter().map(|r| ui.calc_text_size(r)[0]).fold(title_w.max(button_w), f32::max).max(icon_h);
        let a = [(cx - used * 0.5 - pad).max(x).round(), (top - pad).max(y).round()];
        let b = [(cx + used * 0.5 + pad).min(x + w).round(), (top + total + pad).min(y + h).round()];
        theme::paint().add_rect(a, b, theme::CANVAS).filled(true).rounding(theme::container_r(8.0)).build();
        theme::paint().add_rect(a, b, theme::RULE).rounding(theme::container_r(8.0)).thickness(1.0).build();
        CARD.with(|c| c.set(Some((ui.frame_count(), [a[0], a[1], b[0], b[1]]))));
    }
    let draw =|s: &str, at: f32, colour: [f32; 4]| {
        let size = ui.calc_text_size(s);
        let pos = [(cx - size[0] * 0.5).round(), at];
        theme::paint().add_text(pos, colour, s);
        super::record_overlay(s, pos, size);
    };
    if icon_h > 0.0 {
        let _icon = theme::icon_size(ui, 30.0);
        let left = (cx - ui.calc_text_size(glyph)[0] * 0.5).round();
        theme::paint().add_text([left, top], theme::ACCENT, glyph);
        top += icon_h;
    }
    if text_h > 0.0 && width >= line {
        {
            let _title = ui.push_font_with_size(None, heading);
            let fitted = theme::fit(ui, title, width);
            cut |= fitted != title;
            draw(&fitted, top, theme::TEXT);
        }
        for (i, row) in rows.iter().enumerate() {
            draw(row, top + heading + theme::GAP + i as f32 * line, theme::DIM);
        }
        top += text_h + gap;
    }
    if cut && ui.is_mouse_hovering_rect([x, y], [x + w, top]) {
        ui.tooltip_text(format!("{title} · {hint}"));
    }
    let mut pressed = false;
    if let Some(cmd) = action {
        let bw = theme::action_width(ui, cmd.label, theme::ButtonKind::Primary);
        if height >= button && bw <= width {
            ui.set_cursor_screen_pos([(cx - bw * 0.5).round(), top]);
            pressed = super::primary_action_off(ui, cmd.label, cmd.id, cmd.off);
        }
    }
    ui.set_cursor_screen_pos([x, y]);
    ui.dummy([w, h]);
    pressed
}

/// What an icon control draws: a glyph of the icon font, or a drawn one
/// where the font has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Font(&'static str),
    Drawn(ToolGlyph),
}

/// One tool of an [`icon_toolbar`].
#[derive(Clone, Debug, PartialEq)]
pub struct ToolItem {
    pub mark: Mark,
    /// Its stable ID.
    pub id: String,
    /// Its name, with its key in brackets: `Extrude (E)`.
    pub tip: String,
    /// Drawn selected: the tool in use, a view that is on.
    pub on: bool,
    /// Why it cannot be used now: greyed, the reason its tooltip.
    pub off: Option<String>,
}

impl ToolItem {
    pub fn new(mark: Mark, id: impl Into<String>, tip: impl Into<String>) -> Self {
        ToolItem { mark, id: id.into(), tip: tip.into(), on: false, off: None }
    }

    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    pub fn off(mut self, why: Option<impl Into<String>>) -> Self {
        self.off = why.map(Into::into);
        self
    }
}

/// A tool's tooltip: its name and, when it has one, its key.
pub fn tip_with_key(name: &str, key: Option<&str>) -> String {
    match key {
        Some(k) => format!("{name} ({k})"),
        None => name.to_owned(),
    }
}

/// `colour` at the style's alpha (a disabled block greys it).
fn ink(ui: &Ui, colour: [f32; 4]) -> [f32; 4] {
    theme::faded(colour, ui.clone_style().alpha())
}

/// Paint `mark` about `centre`.
pub(crate) fn paint_mark(ui: &Ui, dl: &Paint, mark: Mark, centre: [f32; 2], colour: [f32; 4]) {
    match mark {
        Mark::Font(glyph) => {
            let _icon = theme::icon_size(ui, theme::ICON_BUTTON_SIZE);
            let [w, h] = ui.calc_text_size(glyph);
            dl.add_text([(centre[0] - w * 0.5).round(), (centre[1] - h * 0.5).round()], colour, glyph);
        }
        Mark::Drawn(glyph) => theme::tool_glyph::paint(dl, glyph, centre, colour),
    }
}

/// The number a control hints: beside the pointer at once while it is
/// dragged, after the usual pause while it is only hovered.
fn hint(ui: &Ui, active: bool, text: &str) {
    if active {
        ui.tooltip_text(text);
    } else {
        ui.set_item_tooltip(text);
    }
}

/// Typing an exact value: a double-click on the control just drawn opens
/// a one-field popup; Enter or Esc closes it. Whether `v` changed.
fn exact(ui: &Ui, id: &str, v: &mut f32, lo: f32, hi: f32) -> bool {
    let popup = format!("##{id}-exact");
    if ui.is_item_hovered() && ui.is_mouse_double_clicked(MouseButton::Left) {
        crate::ui::controls::open_popup_below(ui, &popup);
    }
    let style = theme::popup_style(ui);
    let open = crate::ui::controls::begin_popup_below(ui, &popup);
    drop(style);
    let Some(_open) = open else {
        return false;
    };
    if ui.is_window_appearing() {
        ui.set_keyboard_focus_here();
    }
    let mut x = *v;
    let mut changed = false;
    ui.set_next_item_width(96.0);
    if ui.input_float("##exact", &mut x) && x.is_finite() {
        let x = x.clamp(lo, hi);
        if x != *v {
            *v = x;
            changed = true;
        }
    }
    if ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter) || ui.is_key_pressed(Key::Escape) {
        ui.close_current_popup();
    }
    changed
}

/// One icon tool, `control_h` square: dim at rest, the hover and press
/// fills, a selected fill when `on`; greyed with its reason when off.
pub fn icon_tool(ui: &Ui, item: &ToolItem) -> bool {
    let h = theme::control_h();
    let label = format!("###{}", item.id);
    let clicked = {
        let _off = theme::off(ui, item.off.as_deref());
        let (clicked, hovered, held) = theme::press_box(ui, &label, [h, h]);
        let [x, y] = ui.item_rect_min();
        let colour = if item.on || hovered || held { theme::TEXT } else { theme::DIM };
        let dl = theme::paint();
        theme::paint_face(&dl, [x, y], [x + h, y + h], Face::Bare, Press { selected: item.on, hovered, held });
        paint_mark(ui, &dl, item.mark, [x + h * 0.5, y + h * 0.5], ink(ui, colour));
        theme::nav_ring(ui);
        clicked
    };
    record(Kind::Tool, &label);
    if item.off.is_some() {
        return false;
    }
    if !item.tip.is_empty() {
        ui.set_item_tooltip(&item.tip);
    }
    clicked
}

/// One tool of a rail ([`super::dock::rail`]): the rail's tab
/// (`theme::rail_face`), the tool's mark dim at rest and bright on hover
/// and while it is the tool in use, the accent bar then; greyed with its
/// reason when off.
pub fn rail_tool(ui: &Ui, item: &ToolItem) -> bool {
    let label = format!("###{}", item.id);
    let clicked = {
        let _off = theme::off(ui, item.off.as_deref());
        let (clicked, hovered, held, [x, y]) = theme::rail_face(ui, &label, item.on);
        let colour = if item.on { theme::TEXT } else { theme::eased_ink(theme::DIM, theme::TEXT, hovered, held) };
        let half = theme::RAIL_ICON * 0.5;
        paint_mark(ui, &theme::paint(), item.mark, [x + half, y + half], ink(ui, colour));
        theme::nav_ring(ui);
        clicked
    };
    record(Kind::Tool, &label);
    if item.off.is_some() {
        return false;
    }
    if !item.tip.is_empty() {
        ui.set_item_tooltip(&item.tip);
    }
    clicked
}

/// Tools as icons in groups, a hairline between groups, wrapping to the
/// width left. The (group, item) clicked.
pub fn icon_toolbar(ui: &Ui, groups: &[&[ToolItem]]) -> Option<(usize, usize)> {
    let h = theme::control_h();
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    let mut picked = None;
    let mut drawn = false;
    for (g, group) in groups.iter().enumerate() {
        for (i, item) in group.iter().enumerate() {
            if drawn {
                let gap = if i == 0 { super::strip_rule_width() } else { theme::SEGMENT_GAP };
                if ui.item_rect_max()[0] + gap + h <= right {
                    if i == 0 {
                        super::strip_rule(ui);
                    } else {
                        ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
                    }
                }
            }
            if icon_tool(ui, item) {
                picked = Some((g, i));
            }
            drawn = true;
        }
    }
    picked
}

/// An icon switch: [`icon_tool`] that is selected while `on` and flips it.
pub fn icon_toggle(ui: &Ui, mark: Mark, id: &str, tip: &str, on: &mut bool) -> bool {
    let clicked = icon_tool(ui, &ToolItem::new(mark, id, tip).on(*on));
    if clicked {
        *on = !*on;
    }
    clicked
}

/// A mode switch: icons side by side in one well, the current one raised.
/// `items` are each mode's mark and tooltip; the index clicked.
pub fn icon_segmented(ui: &Ui, id: &str, items: &[(Mark, &str)], selected: usize) -> Option<usize> {
    let modes: Vec<ToolItem> = items
        .iter()
        .enumerate()
        .map(|(i, (mark, tip))| ToolItem::new(*mark, format!("{id}-{i}"), *tip).on(i == selected))
        .collect();
    icon_modes(ui, &modes)
}

/// [`icon_segmented`] over modes with IDs of their own: the one that is
/// `on` is the current mode. The index clicked, never the current one's.
pub fn icon_modes(ui: &Ui, items: &[ToolItem]) -> Option<usize> {
    let h = theme::control_h();
    let [x, y] = ui.cursor_screen_pos();
    let w = items.len() as f32 * h;
    {
        let dl = theme::paint();
        dl.add_rect([x, y], [x + w, y + h], ink(ui, theme::INPUT)).rounding(theme::control_r(theme::CONTROL_R)).filled(true).build();
        dl.add_rect([x + 0.5, y + 0.5], [x + w - 0.5, y + h - 0.5], ink(ui, theme::CONTROL_BORDER))
            .rounding(theme::control_r(theme::CONTROL_R))
            .build();
    }
    let mut picked = None;
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            ui.same_line_with_spacing(0.0, 0.0);
        }
        let label = format!("###{}", item.id);
        let (clicked, hovered, held) = theme::press_box(ui, &label, [h, h]);
        let [ix, iy] = ui.item_rect_min();
        let on = item.on;
        let fill = match (held, on, hovered) {
            (true, ..) => Some(theme::PRESS),
            (_, true, true) => Some(theme::BOX_HOVER),
            (_, true, _) => Some(theme::ACTIVE_CONTROL),
            (_, _, true) => Some(theme::HOVER),
            _ => None,
        };
        let dl = theme::paint();
        if let Some(fill) = fill {
            dl.add_rect([ix + 2.0, iy + 2.0], [ix + h - 2.0, iy + h - 2.0], ink(ui, fill))
                .rounding((theme::control_r(theme::CONTROL_R) - 1.0).max(0.0))
                .filled(true)
                .build();
        }
        let colour = if on || hovered || held { theme::TEXT } else { theme::DIM };
        paint_mark(ui, &dl, item.mark, [ix + h * 0.5, iy + h * 0.5], ink(ui, colour));
        theme::nav_ring(ui);
        record(Kind::Tool, &label);
        if !item.tip.is_empty() {
            ui.set_item_tooltip(&item.tip);
        }
        if clicked && !on {
            picked = Some(i);
        }
    }
    picked
}

/// A page's sections as icon tabs: each an icon, the current one with its
/// name beside it and the accent underline. The index clicked.
pub fn icon_tabs(ui: &Ui, id: &str, tabs: &[(Mark, &str)], selected: usize) -> Option<usize> {
    let h = theme::control_h();
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    let mut picked = None;
    // Every tab is named when the row has room for the names; else only the
    // chosen one is, and the others carry theirs as a tooltip.
    let named_w: f32 = tabs.iter().map(|(_, n)| h + ui.calc_text_size(n)[0] + 8.0 + theme::SEGMENT_GAP).sum();
    let all_named = named_w <= ui.content_region_avail()[0];
    for (i, (mark, name)) in tabs.iter().enumerate() {
        let on = i == selected;
        let w = if on || all_named { h + ui.calc_text_size(name)[0] + 8.0 } else { h };
        if i > 0 && ui.item_rect_max()[0] + theme::SEGMENT_GAP + w <= right {
            ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
        }
        // A tab drawn as its mark alone hides its name (`##`), so the label
        // says what is drawn; `###` keeps one id either way.
        let named = on || all_named;
        let label = if named { format!("{name}###{id}-{i}") } else { format!("##{name}###{id}-{i}") };
        let (clicked, hovered, held) = theme::press_box(ui, &label, [w, h]);
        let [x, y] = ui.item_rect_min();
        let dl = theme::paint();
        theme::paint_face(&dl, [x, y], [x + w, y + h], Face::Bare, Press { selected: on, hovered, held });
        let colour = if on || hovered || held { theme::TEXT } else { theme::DIM };
        paint_mark(ui, &dl, *mark, [x + h * 0.5, y + h * 0.5], ink(ui, colour));
        if named {
            let ty = y + ((h - ui.text_line_height()) * 0.5).round();
            dl.add_text([x + h, ty], ink(ui, colour), name);
        }
        if on {
            dl.add_rect([x + 4.0, y + h - 2.0], [x + w - 4.0, y + h], ink(ui, theme::ACCENT)).filled(true).build();
        }
        theme::nav_ring(ui);
        record(Kind::Tool, &label);
        if !on {
            ui.set_item_tooltip(name);
        }
        if clicked && !on {
            picked = Some(i);
        }
    }
    picked
}

/// A value set by dragging its bar (`theme::value_bar`): the fill is the
/// value, the label sits inside, the number shows in the text colour in its
/// own well at the right (the fill never runs under it), and a double-click
/// types one.
pub fn value_bar(ui: &Ui, id: &str, v: &mut f32, width: f32, bar: ValueBar<'_>) -> bool {
    theme::value_bar(ui, id, v, width, bar)
}

/// [`value_bar`] with its number written out (`shown`): for a value dragged
/// through a scale, such as a distance in km along its power of ten.
pub fn value_bar_shown(ui: &Ui, id: &str, v: &mut f32, width: f32, bar: ValueBar<'_>, shown: &str) -> bool {
    theme::value_bar_shown(ui, id, v, width, bar, Some(shown))
}

/// [`value_bar`] for a whole number between `lo` and `hi`.
pub fn count_bar(ui: &Ui, id: &str, label: &str, v: &mut u32, lo: u32, hi: u32, width: f32) -> bool {
    let mut x = *v as f32;
    let bar = ValueBar { label, lo: lo as f32, hi: hi as f32, decimals: 0, unit: "" };
    if !theme::value_bar(ui, id, &mut x, width, bar) {
        return false;
    }
    let n = whole(x, lo, hi);
    let changed = n != *v;
    *v = n;
    changed
}

/// `x` as a whole number between `lo` and `hi`.
fn whole(x: f32, lo: u32, hi: u32) -> u32 {
    if !x.is_finite() {
        return lo;
    }
    (x.round().max(0.0) as u32).clamp(lo, hi.max(lo))
}

/// A colour as a swatch, `control_h` square. A click opens its picker.
/// Whether the colour changed.
pub fn swatch(ui: &Ui, id: &str, colour: &mut [f32; 3], tip: &str) -> bool {
    let h = theme::control_h();
    let popup = format!("##{id}-pick");
    let (clicked, hovered, held) = theme::press_box(ui, &format!("##{id}"), [h, h]);
    let [x, y] = ui.item_rect_min();
    let dl = theme::paint();
    let [r, g, b] = *colour;
    dl.add_rect([x + 2.0, y + 2.0], [x + h - 2.0, y + h - 2.0], ink(ui, [r, g, b, 1.0]))
        .rounding((theme::control_r(theme::CONTROL_R) - 1.0).max(0.0))
        .filled(true)
        .build();
    let border = if hovered || held { theme::BOX_HOVER } else { theme::CONTROL_BORDER };
    dl.add_rect([x + 1.5, y + 1.5], [x + h - 1.5, y + h - 1.5], ink(ui, border)).rounding(theme::control_r(theme::CONTROL_R)).build();
    theme::nav_ring(ui);
    if !tip.is_empty() {
        ui.set_item_tooltip(tip);
    }
    if clicked {
        crate::ui::controls::open_popup_below(ui, &popup);
    }
    let style = theme::popup_style(ui);
    let open = crate::ui::controls::begin_popup_below(ui, &popup);
    drop(style);
    let Some(_open) = open else {
        return false;
    };
    ui.color_picker3("##picker", colour)
}

/// A colour chip, a [`swatch`]'s size: a click picks `colour` (true). The
/// chip `on` wears the accent's ring.
pub fn colour_chip(ui: &Ui, id: &str, colour: [f32; 3], on: bool, tip: &str) -> bool {
    let h = theme::control_h();
    let (clicked, hovered, held) = theme::press_box(ui, &format!("##{id}"), [h, h]);
    let [x, y] = ui.item_rect_min();
    let dl = theme::paint();
    let [r, g, b] = colour;
    dl.add_rect([x + 3.0, y + 3.0], [x + h - 3.0, y + h - 3.0], ink(ui, [r, g, b, 1.0]))
        .rounding((theme::control_r(theme::CONTROL_R) - 1.0).max(0.0))
        .filled(true)
        .build();
    let (ring, thick) = if on {
        (theme::ACCENT, 2.0)
    } else if hovered || held {
        (theme::BOX_HOVER, 1.0)
    } else {
        (theme::CONTROL_BORDER, 1.0)
    };
    dl.add_rect([x + 1.0, y + 1.0], [x + h - 1.0, y + h - 1.0], ink(ui, ring)).rounding(theme::control_r(theme::CONTROL_R)).thickness(thick).build();
    theme::nav_ring(ui);
    if !tip.is_empty() {
        ui.set_item_tooltip(tip);
    }
    clicked
}

/// A [`dial`]'s face.
pub const DIAL: f32 = 40.0;

/// What a [`dial`] turns.
#[derive(Clone, Copy, Debug)]
pub struct Dial<'a> {
    /// The short name under the dial ("" for none).
    pub label: &'a str,
    pub lo: f32,
    pub hi: f32,
    pub unit: &'a str,
    pub decimals: usize,
    /// A compass: the needle points at the pointer and the value wraps
    /// (a heading). Otherwise a knob over a 270 degree sweep, turned by
    /// dragging up or right.
    pub compass: bool,
}

/// The value a compass dial reads for a pointer at (`dx`, `dy`) from its
/// centre (screen points, y down): degrees counter-clockwise from +x,
/// wrapped into `lo`..`lo + 360` and held within `hi`.
fn compass_value(dx: f32, dy: f32, lo: f32, hi: f32) -> f32 {
    let deg = (-dy).atan2(dx).to_degrees();
    (lo + (deg - lo).rem_euclid(360.0)).min(hi)
}

/// Where a knob's needle stands for `frac` of its sweep, in radians (0 is
/// +x, clockwise on screen): from lower left round the top to lower right.
fn knob_angle(frac: f32) -> f32 {
    std::f32::consts::PI * (0.75 + 1.5 * frac.clamp(0.0, 1.0))
}

/// An angle or a strength as a dial. Drag to turn it; the number shows
/// in its middle on hover or drag; a double-click types one. Whether the
/// value changed.
pub fn dial(ui: &Ui, id: &str, v: &mut f32, d: Dial<'_>) -> bool {
    let label_w = if d.label.is_empty() { 0.0 } else { theme::caption_width(ui, d.label) };
    let caption_h = if d.label.is_empty() { 0.0 } else { theme::CAPTION_SIZE + 4.0 };
    let w = DIAL.max(label_w);
    let (_, hovered, _) = theme::press_box(ui, &format!("{}###{id}", d.label), [w, DIAL + caption_h]);
    let active = ui.is_item_active();
    let [x, y] = ui.item_rect_min();
    let c = [x + w * 0.5, y + DIAL * 0.5];
    let r = DIAL * 0.5 - 3.0;
    let span = (d.hi - d.lo).max(f32::EPSILON);
    let mut changed = false;
    if active {
        let next = if d.compass {
            let m = ui.io().mouse_pos();
            let (dx, dy) = (m[0] - c[0], m[1] - c[1]);
            if dx * dx + dy * dy > 16.0 { compass_value(dx, dy, d.lo, d.hi) } else { *v }
        } else {
            let [dx, dy] = ui.io().mouse_delta();
            (*v + (dx - dy) * span / 160.0).clamp(d.lo, d.hi)
        };
        if next.is_finite() && next != *v {
            *v = next;
            changed = true;
        }
    }
    let dl = theme::paint();
    let lit = if active { theme::ACCENT } else if hovered { theme::TEXT } else { theme::DIM };
    let tau = std::f32::consts::TAU;
    dl.add_circle(c, r, ink(ui, if hovered || active { theme::HOVER } else { theme::INPUT })).build();
    if d.compass {
        dl.add_arc(c, r, 0.0, tau, ink(ui, theme::RULE_STRONG), 1.5);
        for q in 0..4 {
            let a = tau * q as f32 / 4.0;
            dl.add_line([c[0] + a.cos() * (r - 3.0), c[1] + a.sin() * (r - 3.0)], [c[0] + a.cos() * r, c[1] + a.sin() * r], ink(ui, theme::FAINT))
                .build();
        }
        let a = -v.to_radians();
        let tip = [c[0] + a.cos() * r, c[1] + a.sin() * r];
        dl.add_line([c[0] + a.cos() * r * 0.5, c[1] + a.sin() * r * 0.5], tip, ink(ui, lit)).thickness(2.0).build();
        dl.add_circle(tip, 3.0, ink(ui, lit)).build();
    } else {
        let frac = theme::bar_fraction(*v, d.lo, d.hi);
        dl.add_arc(c, r, knob_angle(0.0), knob_angle(1.0), ink(ui, theme::RULE_STRONG), 2.0);
        if frac > 0.0 {
            dl.add_arc(c, r, knob_angle(0.0), knob_angle(frac), ink(ui, lit), 2.5);
        }
        let a = knob_angle(frac);
        dl.add_circle([c[0] + a.cos() * r, c[1] + a.sin() * r], 3.0, ink(ui, lit)).build();
    }
    if hovered || active {
        let number = theme::hint_number(*v, d.decimals, "");
        let nw = theme::caption_width(ui, &number);
        let at = [(c[0] - nw * 0.5).round(), (c[1] - theme::CAPTION_SIZE * 0.5).round()];
        theme::caption_text(ui, &dl, at, ink(ui, if active { theme::TEXT } else { theme::FAINT }), &number);
    }
    if !d.label.is_empty() {
        let at = [(x + (w - label_w) * 0.5).round(), y + DIAL + 2.0];
        theme::caption_text(ui, &dl, at, ink(ui, if hovered || active { theme::TEXT } else { theme::DIM }), d.label);
    }
    theme::nav_ring(ui);
    if active {
        ui.tooltip_text(theme::hint_number(*v, d.decimals, d.unit));
    }
    exact(ui, id, v, d.lo, d.hi) || changed
}

/// Where a direction (`yaw`, `pitch` in degrees; yaw counter-clockwise
/// from +x seen from above, pitch up from the horizon) sits on a ball
/// looked down on: the zenith at the centre, the horizon on the rim, in
/// units of the radius (x right, y down). Below the horizon it stays on
/// the rim.
pub fn ball_point(yaw: f32, pitch: f32) -> [f32; 2] {
    let r = 1.0 - pitch.clamp(0.0, 90.0) / 90.0;
    let a = yaw.to_radians();
    [a.cos() * r, -a.sin() * r]
}

/// The direction a pointer at `p` (units of the radius from the centre)
/// sets: inside the rim the sky above, past it below the horizon, down
/// to `pitch_min` at twice the radius.
pub fn ball_direction(p: [f32; 2], pitch_min: f32) -> (f32, f32) {
    let r = (p[0] * p[0] + p[1] * p[1]).sqrt();
    let yaw = (-p[1]).atan2(p[0]).to_degrees().rem_euclid(360.0);
    let pitch = if r <= 1.0 { (1.0 - r) * 90.0 } else { ((1.0 - r) * 90.0).max(pitch_min.min(0.0)) };
    (yaw, pitch)
}

/// A direction as a ball seen from above: drag the light round it. The
/// centre is straight up, the rim the horizon; drag past the rim to put
/// it below. Whether the direction changed.
pub fn direction_ball(ui: &Ui, id: &str, yaw: &mut f32, pitch: &mut f32, size: f32, pitch_min: f32) -> bool {
    let (_, hovered, _) = theme::press_box(ui, &format!("##{id}"), [size, size]);
    let active = ui.is_item_active();
    let [x, y] = ui.item_rect_min();
    let c = [x + size * 0.5, y + size * 0.5];
    let r = size * 0.5 - 5.0;
    let mut changed = false;
    if active {
        let m = ui.io().mouse_pos();
        let (ny, np) = ball_direction([(m[0] - c[0]) / r, (m[1] - c[1]) / r], pitch_min);
        if (ny - *yaw).abs() > 1e-3 || (np - *pitch).abs() > 1e-3 {
            *yaw = ny;
            *pitch = np;
            changed = true;
        }
    }
    let p = ball_point(*yaw, *pitch);
    let at = [c[0] + p[0] * r, c[1] + p[1] * r];
    let below = *pitch < 0.0;
    let dl = theme::paint();
    dl.add_circle(c, r, ink(ui, theme::sky::BALL_SHADE)).build();
    if !below {
        // The lit side, toward the light.
        dl.add_circle([c[0] + p[0] * r * 0.4, c[1] + p[1] * r * 0.4], r * 0.55, ink(ui, theme::sky::BALL_LIT)).build();
    }
    let tau = std::f32::consts::TAU;
    dl.add_arc(c, r, 0.0, tau, ink(ui, if hovered || active { theme::BOX_HOVER } else { theme::RULE_STRONG }), 1.5);
    dl.add_arc(c, r * 0.5, 0.0, tau, ink(ui, theme::faded(theme::RULE_STRONG, 0.6)), 1.0);
    for q in 0..4 {
        let a = tau * q as f32 / 4.0;
        dl.add_line([c[0] + a.cos() * (r - 4.0), c[1] + a.sin() * (r - 4.0)], [c[0] + a.cos() * r, c[1] + a.sin() * r], ink(ui, theme::FAINT))
            .build();
    }
    dl.add_line(c, at, ink(ui, theme::faded(theme::sky::SUN, 0.5))).build();
    let light = if active { theme::ACCENT } else { theme::sky::SUN };
    if below {
        dl.add_arc(at, 4.5, 0.0, tau, ink(ui, light), 1.5);
    } else {
        dl.add_circle(at, if hovered || active { 5.5 } else { 4.5 }, ink(ui, light)).build();
    }
    theme::nav_ring(ui);
    if hovered || active {
        hint(ui, active, &format!("{:.0}\u{b0} round \u{b7} {:.0}\u{b0} up", *yaw, *pitch));
    }
    changed
}

thread_local! {
    /// The handle a [`range_bar`] drag took hold of: the upper one or not.
    static RANGE_UPPER: Cell<bool> = const { Cell::new(false) };
    /// Each [`last_op`] popover's height last frame, by ID.
    static POPOVER_H: RefCell<Vec<(String, f32)>> = const { RefCell::new(Vec::new()) };
}

/// Which handle of a range a press at `at` takes: the upper one when it
/// is the nearer (or the press is past both).
fn nearer_upper(at: f32, lo: f32, hi: f32) -> bool {
    (at - hi).abs() < (at - lo).abs() || at > hi
}

/// A range as one bar with two handles: the fill between them is the
/// range. Drag a handle; the numbers show on hover or drag. Whether
/// either end changed.
// The standards' range control (design-standards.md, "Visual tools");
// no Studio value is a range yet.
#[allow(dead_code)]
pub fn range_bar(ui: &Ui, id: &str, lo: &mut f32, hi: &mut f32, bounds: [f32; 2], width: f32) -> bool {
    let h = theme::control_h();
    let (_, hovered, _) = theme::press_box(ui, &format!("##{id}"), [width, h]);
    let active = ui.is_item_active();
    let [x, y] = ui.item_rect_min();
    let (x0, x1) = (x + 5.0, x + width - 5.0);
    let span = (bounds[1] - bounds[0]).max(f32::EPSILON);
    let to_x = |v: f32| x0 + (x1 - x0) * theme::bar_fraction(v, bounds[0], bounds[1]);
    let mut changed = false;
    if active {
        let m = ui.io().mouse_pos()[0];
        let at = bounds[0] + span * ((m - x0) / (x1 - x0).max(1.0)).clamp(0.0, 1.0);
        if ui.is_item_activated() {
            RANGE_UPPER.with(|u| u.set(nearer_upper(at, *lo, *hi)));
        }
        let upper = RANGE_UPPER.with(Cell::get);
        let (nl, nh) = if upper { (*lo, at.max(*lo)) } else { (at.min(*hi), *hi) };
        if nl != *lo || nh != *hi {
            *lo = nl;
            *hi = nh;
            changed = true;
        }
    }
    let dl = theme::paint();
    dl.add_rect([x, y + 4.0], [x + width, y + h - 4.0], ink(ui, theme::INPUT)).rounding(theme::control_r(theme::CONTROL_R)).filled(true).build();
    let fill = if active { theme::VALUE_FILL_DRAG } else if hovered { theme::VALUE_FILL_HOVER } else { theme::VALUE_FILL };
    dl.add_rect([to_x(*lo), y + 5.0], [to_x(*hi), y + h - 5.0], ink(ui, fill)).rounding(theme::control_r(0.0)).filled(true).build();
    for (v, upper) in [(*lo, false), (*hi, true)] {
        let held = active && RANGE_UPPER.with(Cell::get) == upper;
        let colour = if held { theme::ACCENT } else if hovered { theme::TEXT } else { theme::DIM };
        dl.add_rect([to_x(v) - 2.0, y + 2.0], [to_x(v) + 2.0, y + h - 2.0], ink(ui, colour)).rounding(theme::pill_r(2.0, 4.0)).filled(true).build();
    }
    theme::nav_ring(ui);
    if hovered || active {
        ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::ResizeEW));
        hint(ui, active, &format!("{:.2} to {:.2}", *lo, *hi));
    }
    changed
}

/// A curve as a small graph: `values` left to right between their lowest
/// and highest, `marker` a fraction along it (now). The fraction along
/// it the pointer is dragged to, so the caller can scrub.
pub fn mini_curve(ui: &Ui, id: &str, values: &[f32], size: [f32; 2], marker: Option<f32>) -> Option<f32> {
    let (_, hovered, _) = theme::press_box(ui, &format!("##{id}"), size);
    let active = ui.is_item_active();
    let [x, y] = ui.item_rect_min();
    let dl = theme::paint();
    dl.add_rect([x, y], [x + size[0], y + size[1]], ink(ui, theme::INPUT)).rounding(theme::control_r(theme::CONTROL_R)).filled(true).build();
    let (lo, hi) = values.iter().filter(|v| v.is_finite()).fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
    if values.len() > 1 && hi >= lo {
        let span = (hi - lo).max(f32::EPSILON);
        let points: Vec<[f32; 2]> = values
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let fx = i as f32 / (values.len() - 1) as f32;
                let fy = if v.is_finite() { (*v - lo) / span } else { 0.0 };
                [x + 3.0 + (size[0] - 6.0) * fx, y + size[1] - 3.0 - (size[1] - 6.0) * fy]
            })
            .collect();
        dl.add_polyline(points, ink(ui, if hovered || active { theme::TEXT } else { theme::DIM })).thickness(1.5).build();
    }
    if let Some(m) = marker {
        let mx = x + 3.0 + (size[0] - 6.0) * m.clamp(0.0, 1.0);
        dl.add_line([mx, y + 2.0], [mx, y + size[1] - 2.0], ink(ui, if active { theme::ACCENT } else { theme::WARN })).thickness(1.5).build();
    }
    theme::nav_ring(ui);
    active.then(|| ((ui.io().mouse_pos()[0] - x - 3.0) / (size[0] - 6.0).max(1.0)).clamp(0.0, 1.0))
}

/// One tile of a [`thumbnail_grid`].
#[derive(Clone, Debug, PartialEq)]
pub struct Thumb {
    pub id: String,
    /// The short name under the picture.
    pub label: String,
    pub tip: String,
}

impl Thumb {
    pub fn new(id: impl Into<String>, label: impl Into<String>, tip: impl Into<String>) -> Self {
        Thumb { id: id.into(), label: label.into(), tip: tip.into() }
    }
}

/// Choices that change the look, as tiles showing it: `picture` paints
/// tile `i` into its rectangle. The current one has the accent outline.
/// Tiles wrap to the width left. The index clicked.
pub(crate) fn thumbnail_grid(
    ui: &Ui,
    tiles: &[Thumb],
    selected: Option<usize>,
    size: [f32; 2],
    mut picture: impl FnMut(&Paint, usize, [f32; 2], [f32; 2]),
) -> Option<usize> {
    let caption_h = theme::CAPTION_SIZE + 4.0;
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    let mut picked = None;
    for (i, tile) in tiles.iter().enumerate() {
        if i > 0 && ui.item_rect_max()[0] + 6.0 + size[0] <= right {
            ui.same_line_with_spacing(0.0, 6.0);
        }
        let label = format!("{}###{}", tile.label, tile.id);
        let (clicked, hovered, held) = theme::press_box(ui, &label, [size[0], size[1] + caption_h]);
        let [x, y] = ui.item_rect_min();
        let on = selected == Some(i);
        let (a, b) = ([x, y], [x + size[0], y + size[1]]);
        let dl = theme::paint();
        {
            let _clip = dl.clip(a, b);
            picture(&dl, i, a, b);
        }
        if held {
            dl.add_rect(a, b, ink(ui, theme::SCRIM)).rounding(theme::container_r(theme::CONTROL_R)).filled(true).build();
        }
        let (border, thick) = match (on, hovered) {
            (true, _) => (theme::ACCENT, 2.0),
            (_, true) => (theme::BOX_HOVER, 1.0),
            _ => (theme::CONTROL_BORDER, 1.0),
        };
        dl.add_rect([a[0] + 0.5, a[1] + 0.5], [b[0] - 0.5, b[1] - 0.5], ink(ui, border))
            .rounding(theme::container_r(theme::CONTROL_R))
            .thickness(thick)
            .build();
        let text = theme::fit(ui, &tile.label, size[0]);
        let tw = theme::caption_width(ui, &text);
        let colour = if on || hovered { theme::TEXT } else { theme::DIM };
        theme::caption_text(ui, &dl, [(x + (size[0] - tw) * 0.5).round(), y + size[1] + 2.0], ink(ui, colour), &text);
        theme::card_nav_ring(ui);
        record(Kind::Tool, &label);
        if !tile.tip.is_empty() {
            ui.set_item_tooltip(&tile.tip);
        }
        if clicked {
            picked = Some(i);
        }
    }
    picked
}

/// A small picture of the sky at `time` (a fraction of the day) under
/// `cover` of cloud (0 clear to 1 overcast): what a time or cloud preset
/// tile shows.
pub(crate) fn sky_thumb(dl: &Paint, a: [f32; 2], b: [f32; 2], time: f32, cover: f32) {
    let [zenith, horizon] = theme::sky::at(time);
    let (w, h) = (b[0] - a[0], b[1] - a[1]);
    let ground = b[1] - h * 0.2;
    dl.add_gradient(a, [b[0], ground], [zenith, zenith, horizon, horizon]);
    let up = theme::sky::sun_height(time);
    if up > -0.15 {
        dl.add_circle([a[0] + w * 0.68, ground - up.max(0.0) * (ground - a[1]) * 0.7 - 2.0], 3.5, theme::sky::SUN).build();
    } else {
        dl.add_circle([a[0] + w * 0.68, a[1] + h * 0.28], 3.0, theme::sky::MOON).build();
    }
    let puffs = [[0.22, 0.30], [0.55, 0.22], [0.80, 0.42], [0.36, 0.50], [0.66, 0.56]];
    let shown = (cover.clamp(0.0, 1.0) * puffs.len() as f32).round() as usize;
    let dim = 0.35 + 0.65 * up.clamp(0.0, 1.0);
    let cloud = [theme::sky::CLOUD[0] * dim, theme::sky::CLOUD[1] * dim, theme::sky::CLOUD[2] * dim, theme::sky::CLOUD[3]];
    for p in puffs.iter().take(shown) {
        let c = [a[0] + w * p[0], a[1] + h * p[1]];
        let r = h * 0.11;
        dl.add_circle([c[0] - r, c[1] + r * 0.3], r * 0.8, cloud).build();
        dl.add_circle(c, r, cloud).build();
        dl.add_circle([c[0] + r, c[1] + r * 0.3], r * 0.8, cloud).build();
    }
    dl.add_rect([a[0], ground], b, theme::sky::GROUND).filled(true).build();
}

/// The clock a fraction of the day reads: `14:30`.
pub fn clock(time: f32) -> String {
    let minutes = (time.rem_euclid(1.0) * 24.0 * 60.0).round() as u32 % (24 * 60);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// The time of day as the sky over it: a bar of the day's sky from
/// midnight to midnight, the sun's arc across it and the sun (the moon
/// by night) where the time is. Drag along it to set the time; the clock
/// shows on hover or drag; a double-click types the hour. Whether `time`
/// (a fraction of the day) changed.
pub fn sky_bar(ui: &Ui, id: &str, time: &mut f32, size: [f32; 2]) -> bool {
    let (_, hovered, _) = theme::press_box(ui, &format!("##{id}"), size);
    let active = ui.is_item_active();
    let [x, y] = ui.item_rect_min();
    let (w, h) = (size[0], size[1]);
    let mut changed = false;
    if active {
        let t = ((ui.io().mouse_pos()[0] - x) / w.max(1.0)).clamp(0.0, 1.0);
        if (t - *time).abs() > 1e-4 {
            *time = t;
            changed = true;
        }
    }
    let dl = theme::paint();
    const COLUMNS: usize = 24;
    {
        let _clip = dl.clip([x, y], [x + w, y + h]);
        for i in 0..COLUMNS {
            let (t0, t1) = (i as f32 / COLUMNS as f32, (i + 1) as f32 / COLUMNS as f32);
            let ([z0, h0], [z1, h1]) = (theme::sky::at(t0), theme::sky::at(t1));
            dl.add_gradient([x + w * t0, y], [x + w * t1 + 0.5, y + h], [z0, z1, h1, h0]);
        }
        let mid = y + h * 0.62;
        let amp = h * 0.46;
        dl.add_line([x, mid], [x + w, mid], theme::faded(theme::sky::GROUND, 0.55)).build();
        let arc: Vec<[f32; 2]> = (0..=48)
            .map(|i| {
                let t = i as f32 / 48.0;
                [x + w * t, mid - theme::sky::sun_height(t) * amp]
            })
            .collect();
        dl.add_polyline(arc, theme::faded(theme::sky::SUN, 0.45)).build();
        for hour in [6.0f32, 12.0, 18.0] {
            let tx = x + w * hour / 24.0;
            dl.add_line([tx, y + h - 4.0], [tx, y + h], theme::faded(theme::TEXT, 0.5)).build();
        }
        let up = theme::sky::sun_height(*time);
        let sx = x + w * time.clamp(0.0, 1.0);
        dl.add_line([sx, y], [sx, y + h], theme::faded(theme::TEXT, if active { 0.8 } else { 0.35 })).build();
        let grab = if hovered || active { 1.5 } else { 0.0 };
        if up >= 0.0 {
            dl.add_circle([sx, mid - up * amp], 5.0 + grab, theme::sky::SUN).build();
        } else {
            // By night the moon rides where the sun would by day.
            dl.add_circle([sx, mid + up * amp], 4.0 + grab, theme::sky::MOON).build();
        }
    }
    let border = if active { theme::ACCENT } else if hovered { theme::BOX_HOVER } else { theme::CONTROL_BORDER };
    dl.add_rect([x + 0.5, y + 0.5], [x + w - 0.5, y + h - 0.5], ink(ui, border)).rounding(theme::control_r(theme::CONTROL_R)).build();
    theme::nav_ring(ui);
    if hovered || active {
        ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::ResizeEW));
        hint(ui, active, &clock(*time));
    }
    let mut hours = *time * 24.0;
    if exact(ui, id, &mut hours, 0.0, 24.0) {
        *time = (hours / 24.0).clamp(0.0, 1.0);
        changed = true;
    }
    changed
}

/// A [`size_cell`]'s width and height.
pub const SIZE_CELL: [f32; 2] = [40.0, 30.0];

/// What the pointer did to a [`size_cell`] this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellPress {
    pub clicked: bool,
    pub hovered: bool,
}

/// How much of a size bar `part` of `most` fills: never less than a
/// sliver for something that is there, never more than all of it.
pub fn size_share(part: usize, most: usize) -> f32 {
    if part == 0 || most == 0 {
        return 0.0;
    }
    (part as f32 / most as f32).clamp(0.06, 1.0)
}

/// One of many like things as a small cell (a cluster of a BSP): its
/// short `text` over a bar whose fill is its size against the biggest
/// (`share`, 0 to 1). The selected one wears the accent; `faint` draws
/// one that is shown but not edited. Cells are laid out by the caller.
pub fn size_cell(ui: &Ui, id: &str, text: &str, share: f32, selected: bool, faint: bool) -> CellPress {
    let [w, h] = SIZE_CELL;
    let label = format!("{text}###{id}");
    let (clicked, hovered, held) = theme::press_box(ui, &label, [w, h]);
    let [x, y] = ui.item_rect_min();
    let dl = theme::paint();
    theme::paint_face(&dl, [x, y], [x + w, y + h], Face::Bare, Press { selected, hovered, held });
    let colour = match (selected || hovered || held, faint) {
        (true, _) => theme::TEXT,
        (_, true) => theme::FAINT,
        _ => theme::DIM,
    };
    let tw = theme::caption_width(ui, text);
    theme::caption_text(ui, &dl, [(x + (w - tw) * 0.5).round(), y + 4.0], ink(ui, colour), text);
    let (bx, by) = (x + 5.0, y + h - 9.0);
    let span = w - 10.0;
    dl.add_rect([bx, by], [bx + span, by + 4.0], ink(ui, theme::RULE)).rounding(theme::pill_r(2.0, 4.0)).filled(true).build();
    let fill = span * share.clamp(0.0, 1.0);
    if fill > 0.0 {
        let bar = if selected { theme::ACCENT } else if faint { theme::FAINT } else { theme::DIM };
        dl.add_rect([bx, by], [bx + fill.max(2.0), by + 4.0], ink(ui, bar)).rounding(theme::pill_r(2.0, 4.0)).filled(true).build();
    }
    theme::nav_ring(ui);
    record(Kind::Tool, &label);
    CellPress { clicked, hovered }
}

/// A filled badge: `mark` and `text` in dark ink on `colour` (a geometry
/// kind, a state). Not a control.
pub fn mark_badge(ui: &Ui, mark: Mark, text: &str, colour: [f32; 4]) {
    let h = theme::CONTROL_H_COMPACT;
    let w = count_badge_width(ui, text);
    let [x, y] = ui.cursor_screen_pos();
    ui.dummy([w, h]);
    let dl = theme::paint();
    dl.add_rect([x, y + 1.0], [x + w, y + h - 1.0], ink(ui, colour)).rounding(theme::pill_r(theme::CONTROL_R, h - 2.0)).filled(true).build();
    paint_mark(ui, &dl, mark, [x + theme::BADGE_PAD + 8.0, y + h * 0.5], ink(ui, theme::geo::BADGE_INK));
    theme::caption_text(
        ui,
        &dl,
        [x + theme::BADGE_PAD + 16.0 + theme::TIGHT, y + ((h - theme::CAPTION_SIZE) * 0.5).round() - 1.0],
        ink(ui, theme::geo::BADGE_INK),
        text,
    );
    record(Kind::Readout, text);
}

/// The width a [`count_badge`] of `text` takes.
pub fn count_badge_width(ui: &Ui, text: &str) -> f32 {
    2.0 * theme::BADGE_PAD + 16.0 + theme::TIGHT + theme::caption_width(ui, text)
}

/// A passive count or fact (`39 built-in`): `mark` and `text` in the dim
/// ink inside a hairline outline, no fill, so it never outweighs a control
/// beside it. A solid [`mark_badge`] is for a selection or an exceptional
/// state. Not a control.
pub fn count_badge(ui: &Ui, mark: Mark, text: &str) {
    let h = theme::CONTROL_H_COMPACT;
    let w = count_badge_width(ui, text);
    let [x, y] = ui.cursor_screen_pos();
    ui.dummy([w, h]);
    let dl = theme::paint();
    dl.add_rect([x + 0.5, y + 1.5], [x + w - 0.5, y + h - 1.5], ink(ui, theme::RULE_STRONG)).rounding(theme::pill_r(theme::CONTROL_R, h - 2.0)).build();
    paint_mark(ui, &dl, mark, [x + theme::BADGE_PAD + 8.0, y + h * 0.5], ink(ui, theme::FAINT));
    theme::caption_text(
        ui,
        &dl,
        [x + theme::BADGE_PAD + 16.0 + theme::TIGHT, y + ((h - theme::CAPTION_SIZE) * 0.5).round() - 1.0],
        ink(ui, theme::DIM),
        text,
    );
    drop(dl);
    record(Kind::Readout, text);
}

/// The last operation's options, by the viewport (Blender's adjust last
/// operation): a small card whose lower left corner sits at `corner`,
/// headed by the operation's `mark` and `title`, `note` a line under it
/// (what else the edit touches), then `body`, the operation's visual
/// controls. It shows only while there is a last operation to adjust.
pub fn last_op(ui: &Ui, id: &str, corner: [f32; 2], mark: Mark, title: &str, note: Option<&str>, body: impl FnOnce()) {
    let height = POPOVER_H.with(|p| p.borrow().iter().find(|(k, _)| k == id).map_or(72.0, |(_, h)| *h));
    let back = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([corner[0], corner[1] - height]);
    {
        let _bg = ui.push_style_color(StyleColor::ChildBg, theme::POPUP);
        let _radius = ui.push_style_var(dear_imgui_rs::StyleVar::ChildRounding(theme::container_r(theme::CHILD_R)));
        let _edge = ui.push_style_color(StyleColor::Border, theme::RULE_STRONG);
        let flags = ChildFlags::BORDERS
            | ChildFlags::AUTO_RESIZE_X
            | ChildFlags::AUTO_RESIZE_Y
            | ChildFlags::ALWAYS_AUTO_RESIZE
            | ChildFlags::ALWAYS_USE_WINDOW_PADDING;
        theme::flagged_pane(ui, &format!("##{id}"), flags, || {
            let _face = theme::panel_face(ui, true);
            last_op_head(ui, mark, title, note);
            body();
        });
    }
    let drawn = ui.item_rect_size()[1];
    POPOVER_H.with(|p| {
        let mut p = p.borrow_mut();
        match p.iter_mut().find(|(k, _)| k == id) {
            Some(entry) => entry.1 = drawn,
            None => p.push((id.to_owned(), drawn)),
        }
    });
    ui.set_cursor_screen_pos(back);
}

/// The head of a last-operation card or strip: the operation's mark and
/// name, and the note under them.
pub fn last_op_head(ui: &Ui, mark: Mark, title: &str, note: Option<&str>) {
    let [x, y] = ui.cursor_screen_pos();
    let line = ui.text_line_height();
    ui.dummy([16.0, line.max(16.0)]);
    let dl = theme::paint();
    paint_mark(ui, &dl, mark, [x + 8.0, y + line.max(16.0) * 0.5], ink(ui, theme::DIM));
    ui.same_line_with_spacing(0.0, theme::TIGHT);
    ui.text_colored(theme::TEXT, title);
    record(Kind::Readout, title);
    if let Some(note) = note {
        ui.text_colored(theme::WARN, note);
        record(Kind::Readout, note);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_preview_reserves_the_action_even_when_short() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut ctx, _fonts) = crate::context(None);
        ctx.font_atlas().try_claim_legacy_renderer().unwrap().build();
        ctx.io_mut().set_display_size([640.0, 480.0]);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        let ui = ctx.frame();
        crate::probe::begin();
        ui.window("Preview")
            .size([360.0, 360.0], dear_imgui_rs::Condition::Always)
            .build(|| {
                for (id, h) in [("short", 64.0), ("full", 200.0)] {
                    let [x, y] = ui.cursor_screen_pos();
                    super::super::begin();
                    let cmd = EmptyAction { label: "Enable Live World", id, off: None };
                    assert!(!empty_view(ui, [240.0, h], theme::icon::MAP, "Live World is off",
                        "Preview this level while the simulation stays paused.", Some(cmd)));
                    let rows = super::super::overlay_texts();
                    assert_eq!(rows.is_empty(), id == "short");
                    let bounds = [x + 12.0, y + 12.0, x + 228.0, y + h - 12.0];
                    assert!(super::super::check_overlay(&rows, Some(bounds)).is_empty());
                    let cmd = crate::probe::items().into_iter().find(|i| i.label.ends_with(&format!("###{id}"))).unwrap();
                    let [l, t, r, b] = cmd.rect;
                    assert!(l >= bounds[0] && r <= bounds[2] && t >= bounds[1] && b <= bounds[3]);
                    assert!(rows.iter().all(|row| row.rect[3] < t));
                }
            });
        let _ = ctx.render_legacy();
    }

    #[test]
    fn a_size_bar_shows_a_sliver_for_anything_there() {
        assert_eq!(size_share(0, 10), 0.0);
        assert_eq!(size_share(10, 10), 1.0);
        assert_eq!(size_share(1, 1000), 0.06);
        assert_eq!(size_share(5, 0), 0.0);
    }

    #[test]
    fn a_tools_tooltip_names_its_key() {
        assert_eq!(tip_with_key("Extrude", Some("E")), "Extrude (E)");
        assert_eq!(tip_with_key("Weld", None), "Weld");
    }

    #[test]
    fn a_count_is_whole_and_within_its_ends() {
        assert_eq!(whole(2.6, 1, 64), 3);
        assert_eq!(whole(-4.0, 1, 64), 1);
        assert_eq!(whole(900.0, 1, 64), 64);
        assert_eq!(whole(f32::NAN, 1, 64), 1);
    }

    #[test]
    fn a_compass_reads_counter_clockwise_from_the_right() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        assert!(near(compass_value(10.0, 0.0, 0.0, 360.0), 0.0));
        // Up on screen is a quarter turn counter-clockwise.
        assert!(near(compass_value(0.0, -10.0, 0.0, 360.0), 90.0));
        assert!(near(compass_value(-10.0, 0.0, 0.0, 360.0), 180.0));
        assert!(near(compass_value(0.0, 10.0, 0.0, 360.0), 270.0));
        // A range that starts below zero keeps the negative half.
        assert!(near(compass_value(0.0, 10.0, -180.0, 180.0), -90.0));
    }

    #[test]
    fn a_knob_sweeps_from_lower_left_to_lower_right() {
        let pi = std::f32::consts::PI;
        assert_eq!(knob_angle(0.0), pi * 0.75);
        assert_eq!(knob_angle(1.0), pi * 2.25);
        assert_eq!(knob_angle(7.0), knob_angle(1.0));
    }

    #[test]
    fn the_ball_puts_the_zenith_in_the_middle_and_the_horizon_on_the_rim() {
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4;
        assert!(near(ball_point(0.0, 90.0), [0.0, 0.0]));
        assert!(near(ball_point(0.0, 0.0), [1.0, 0.0]));
        // Yaw runs counter-clockwise seen from above: 90 is up the screen.
        assert!(near(ball_point(90.0, 0.0), [0.0, -1.0]));
        assert!(near(ball_point(180.0, 45.0), [-0.5, 0.0]));
        // Below the horizon stays on the rim.
        assert!(near(ball_point(0.0, -30.0), [1.0, 0.0]));
    }

    #[test]
    fn a_drag_on_the_ball_reads_back_the_direction_it_shows() {
        for (yaw, pitch) in [(30.0f32, 60.0f32), (200.0, 10.0), (359.0, 80.0)] {
            let (y, p) = ball_direction(ball_point(yaw, pitch), -90.0);
            assert!((y - yaw).abs() < 1e-2 && (p - pitch).abs() < 1e-2, "{yaw} {pitch} read {y} {p}");
        }
        // Past the rim is below the horizon, no lower than the floor.
        assert!((ball_direction([1.5, 0.0], -90.0).1 + 45.0).abs() < 1e-3);
        assert_eq!(ball_direction([3.0, 0.0], -90.0).1, -90.0);
        assert_eq!(ball_direction([1.5, 0.0], 0.0).1, 0.0);
    }

    #[test]
    fn a_press_takes_the_nearer_handle() {
        assert!(!nearer_upper(0.1, 0.2, 0.8));
        assert!(nearer_upper(0.7, 0.2, 0.8));
        assert!(nearer_upper(0.95, 0.2, 0.8));
        // Both handles together: a press above takes the upper one.
        assert!(nearer_upper(0.6, 0.5, 0.5));
        assert!(!nearer_upper(0.4, 0.5, 0.5));
    }

    #[test]
    fn the_clock_reads_hours_and_minutes() {
        assert_eq!(clock(0.0), "00:00");
        assert_eq!(clock(0.5), "12:00");
        assert_eq!(clock(14.5 / 24.0), "14:30");
        assert_eq!(clock(1.0), "00:00");
    }
}
