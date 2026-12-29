//! Icon groups used by the editing tools: a button, mode choices, and
//! section tabs. The button and its states come from the kit's Tool.

use dear_imgui_rs::Ui;

use super::audit::{Kind, record};
use super::button::{Tool, ToolHit};
use super::icon::{self, Icon};
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{fill, touch};
use crate::theme::tool_glyph::ToolGlyph;
use crate::theme::{self, Paint};

/// What an icon control draws: a glyph of the icon font, or a drawn one
/// where the font has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    Font(&'static str),
    Drawn(ToolGlyph),
}

/// One tool of an [`icon_toolbar`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolItem {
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
    pub(crate) fn new(mark: Mark, id: impl Into<String>, tip: impl Into<String>) -> Self {
        ToolItem { mark, id: id.into(), tip: tip.into(), on: false, off: None }
    }

    pub(crate) fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    pub(crate) fn off(mut self, why: Option<impl Into<String>>) -> Self {
        self.off = why.map(Into::into);
        self
    }
}

/// A tool's tooltip: its name and, when it has one, its key.
pub(crate) fn tip_with_key(name: &str, key: Option<&str>) -> String {
    match key {
        Some(k) => format!("{name} ({k})"),
        None => name.to_owned(),
    }
}

/// Paint `mark` about `centre` in the same icon space as the other tools.
fn paint_mark(ui: &Ui, dl: &Paint, mark: Mark, centre: [f32; 2], side: f32, colour: [f32; 4], off: bool) {
    match mark {
        Mark::Font(glyph) => {
            let _icon = crate::ui::kit::icon::font_size(ui, side);
            let [w, h] = ui.calc_text_size(glyph);
            dl.add_text([(centre[0] - w * 0.5).round(), (centre[1] - h * 0.5).round()], colour, glyph);
        }
        Mark::Drawn(glyph) => {
            if let Some(icon) = icon::tool(glyph) {
                icon::draw_tool_at(ui, dl, icon, centre.map(|v| v - side * 0.5), side, off);
            } else {
                theme::tool_glyph::paint(dl, glyph, centre, colour);
            }
        }
    }
}

/// One icon tool, `control_h` square: dim at rest, the hover and press
/// fills, a selected fill when `on`; greyed with its reason when off.
pub(crate) fn icon_tool(ui: &Ui, item: &ToolItem) -> bool {
    let h = crate::ui::kit::tokens::density::control_h();
    let label = format!("###{}", item.id);
    let name = if item.tip.is_empty() { item.id.as_str() } else { item.tip.as_str() };
    let tool = Tool::new(&item.id, Icon::Label, name, "")
        .side(h)
        .on(item.on)
        .off(item.off.as_deref());
    let hit = tool.answer_with(ui, &label, |dl, at, side, off| {
        let centre = at.map(|v| v + side * 0.5);
        let ink = if off { t::DISABLED } else { t::TEXT };
        paint_mark(ui, dl, item.mark, centre, side, theme::ink(ink), off);
    });
    record(Kind::Tool, &label);
    hit == Some(ToolHit::Run)
}


/// Tools as icons in groups, a hairline between groups, wrapping to the
/// width left. The (group, item) clicked.
pub(crate) fn icon_toolbar(ui: &Ui, groups: &[&[ToolItem]]) -> Option<(usize, usize)> {
    let h = crate::ui::kit::tokens::density::control_h();
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    let mut picked = None;
    let mut drawn = false;
    for (g, group) in groups.iter().enumerate() {
        for (i, item) in group.iter().enumerate() {
            if drawn {
                let gap = if i == 0 { super::bar::strip_rule_width() } else { space::FIELD };
                if ui.item_rect_max()[0] + gap + h <= right {
                    if i == 0 {
                        super::bar::strip_rule(ui);
                    } else {
                        ui.same_line_with_spacing(0.0, space::FIELD);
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
pub(crate) fn icon_toggle(ui: &Ui, mark: Mark, id: &str, tip: &str, on: &mut bool) -> bool {
    let clicked = icon_tool(ui, &ToolItem::new(mark, id, tip).on(*on));
    if clicked {
        *on = !*on;
    }
    clicked
}

/// A mode switch: icons side by side in one well, the current one raised.
/// `items` are each mode's mark and tooltip; the index clicked.
pub(crate) fn icon_segmented(ui: &Ui, id: &str, items: &[(Mark, &str)], selected: usize) -> Option<usize> {
    let modes: Vec<ToolItem> = items
        .iter()
        .enumerate()
        .map(|(i, (mark, tip))| ToolItem::new(*mark, format!("{id}-{i}"), *tip).on(i == selected))
        .collect();
    icon_modes(ui, &modes)
}

/// [`icon_segmented`] over modes with IDs of their own: the one that is
/// `on` is the current mode. The index clicked, never the current one's.
pub(crate) fn icon_modes(ui: &Ui, items: &[ToolItem]) -> Option<usize> {
    let h = crate::ui::kit::tokens::density::control_h();
    let min = ui.cursor_screen_pos();
    let w = items.len() as f32 * h;
    let max = [min[0] + w, min[1] + h];
    fill(&theme::paint(), min, max, t::FIELD);
    super::touch::line(&theme::paint(), min, max, t::FIELD_LINE);
    let mut picked = None;
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            ui.same_line_with_spacing(0.0, 0.0);
        }
        if icon_tool(ui, item) && !item.on {
            picked = Some(i);
        }
    }
    picked
}

/// A page's sections as icon tabs: each an icon, the current one with its
/// name beside it and the accent underline. The index clicked.
pub(crate) fn icon_tabs(ui: &Ui, id: &str, tabs: &[(Mark, &str)], selected: usize) -> Option<usize> {
    let h = crate::ui::kit::tokens::density::control_h();
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    let mut picked = None;
    // Every tab is named when the row has room for the names; else only the
    // chosen one is, and the others carry theirs as a tooltip.
    let named_w: f32 = tabs.iter().map(|(_, n)| h + ui.calc_text_size(n)[0] + space::WORD + space::FIELD).sum();
    let all_named = named_w <= ui.content_region_avail()[0];
    for (i, (mark, name)) in tabs.iter().enumerate() {
        let on = i == selected;
        let w = if on || all_named { h + ui.calc_text_size(name)[0] + space::WORD } else { h };
        if i > 0 && ui.item_rect_max()[0] + space::FIELD + w <= right {
            ui.same_line_with_spacing(0.0, space::FIELD);
        }
        // A tab drawn as its mark alone hides its name (`##`), so the label
        // says what is drawn; `###` keeps one id either way.
        let named = on || all_named;
        let label = if named { format!("{name}###{id}-{i}") } else { format!("##{name}###{id}-{i}") };
        let hit = touch(ui, &label, [w, h], &Tip::new(name, "Shows this section").taken(on));
        let [x, y] = hit.min;
        let dl = theme::paint();
        let rest = if on { t::FIELD } else { theme::FLAT_BUTTON };
        fill(&dl, hit.min, hit.max, hit.ease(rest, t::FIELD_HOVER, t::ACCENT_PRESS));
        let colour = if on || hit.hovered || hit.held { t::TEXT } else { t::DIM };
        paint_mark(ui, &dl, *mark, [x + h * 0.5, y + h * 0.5], size::ICON, theme::ink(colour), crate::ui::kit::touch::disabled::off_now().is_some());
        if named {
            let ty = y + ((h - ui.text_line_height()) * 0.5).round();
            dl.add_text([x + h, ty], theme::ink(colour), name);
        }
        if on {
            dl.add_rect([x + 4.0, y + h - 2.0], [x + w - 4.0, y + h], theme::ink(theme::ACCENT)).filled(true).build();
        }
        hit.ring(ui, &dl, false);
        record(Kind::Tool, &label);
        if hit.clicked && !on {
            picked = Some(i);
        }
    }
    picked
}

/// A filled badge: `mark` and `text` in dark ink on `colour` (a geometry
/// kind, a state). Not a control.
pub(crate) fn mark_badge(ui: &Ui, mark: Mark, text: &str, colour: [f32; 4]) {
    let h = theme::CONTROL_H_COMPACT;
    let w = mark_badge_width(ui, text);
    let [x, y] = ui.cursor_screen_pos();
    ui.dummy([w, h]);
    let dl = theme::paint();
    dl.add_rect([x, y + 1.0], [x + w, y + h - 1.0], theme::ink(colour)).filled(true).build();
    let label = if theme::is_light() && theme::look_colour(colour) != colour {
        theme::PRIMARY_INK
    } else {
        theme::geo::BADGE_INK
    };
    paint_mark(ui, &dl, mark, [x + crate::ui::kit::tokens::space::BADGE + size::ICON * 0.5, y + h * 0.5], size::ICON, theme::ink(label), false);
    crate::ui::kit::words::caption_text(
        ui,
        &dl,
        [x + crate::ui::kit::tokens::space::BADGE + 16.0 + theme::TIGHT, y + ((h - theme::CAPTION_SIZE) * 0.5).round() - 1.0],
        theme::ink(label),
        text,
    );
    record(Kind::Readout, text);
}

/// The width a [`mark_badge`] of `text` takes.
pub(crate) fn mark_badge_width(ui: &Ui, text: &str) -> f32 {
    2.0 * crate::ui::kit::tokens::space::BADGE + 16.0 + theme::TIGHT + crate::ui::kit::words::caption_width(ui, text)
}

/// The head of a last-operation card or strip: the operation's mark and
/// name, and the note under them.
pub(crate) fn last_op_head(ui: &Ui, mark: Mark, title: &str, note: Option<&str>) {
    let [x, y] = ui.cursor_screen_pos();
    let line = ui.text_line_height();
    ui.dummy([16.0, line.max(16.0)]);
    let dl = theme::paint();
    paint_mark(ui, &dl, mark, [x + size::ICON * 0.5, y + line.max(size::ICON) * 0.5], size::ICON, theme::ink(t::DIM), false);
    ui.same_line_with_spacing(0.0, theme::TIGHT);
    crate::ui::kit::words::coloured(ui, theme::TEXT, title);
    record(Kind::Readout, title);
    if let Some(note) = note {
        crate::ui::kit::words::coloured(ui, theme::WARN, note);
        record(Kind::Readout, note);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tools_tooltip_names_its_key() {
        assert_eq!(tip_with_key("Extrude", Some("E")), "Extrude (E)");
        assert_eq!(tip_with_key("Weld", None), "Weld");
    }
}
