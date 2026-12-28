//! Square chips, the kind tile and the path in a tag's title band.

use dear_imgui_rs::Ui;

use crate::theme;
use crate::ui::kit::feedback::badge::{dot, face};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::touch::{aside, fill, mid, touch};

pub(crate) const CHIP_H: f32 = 22.0;
pub(crate) const TILE: f32 = 32.0;
const TILE_GLYPH: f32 = 18.0;
const DOT: f32 = 6.0;
const CHEVRON: f32 = 8.0;
const CRUMB_SEP: &str = " \u{203a} ";

/// The accent behind a tag kind's tile and chip.
pub(crate) fn kind_fill(ink: [f32; 4]) -> [f32; 4] {
    let [r, g, b, _] = theme::look_colour(t::PANE);
    let ink = theme::look_colour(ink);
    [r + (ink[0] - r) * 0.2, g + (ink[1] - g) * 0.2, b + (ink[2] - b) * 0.2, 1.0]
}

pub(crate) fn band(at: [f32; 2], width: f32, height: f32) {
    fill(&theme::paint(), at, [at[0] + width, at[1] + height], t::PANE);
}

pub(crate) fn kind_tile(ui: &Ui, id: &str, at: [f32; 2], glyph: &str, ink: [f32; 4], tip: &Tip<'_>) {
    fill(&theme::paint(), at, [at[0] + TILE, at[1] + TILE], kind_fill(ink));
    {
        let _icon = crate::ui::kit::icon::font_size(ui, TILE_GLYPH);
        let [w, h] = ui.calc_text_size(glyph);
        ui.set_cursor_screen_pos([mid(at[0], TILE, w).round(), mid(at[1], TILE, h).round()]);
        crate::ui::kit::words::coloured(ui, ink, glyph);
    }
    ui.set_cursor_screen_pos(at);
    aside(ui, || touch(ui, id, [TILE, TILE], tip));
}

/// The dot before the words of a chip. A ring shows the tag as on disc.
#[derive(Clone, Copy)]
pub(crate) enum Dot {
    Clean,
    Unsaved,
    Saved,
}

/// A measured caption chip. The caller chooses its words, face and action.
pub(crate) struct Chip<'a> {
    pub fill: [f32; 4],
    pub edge: Option<[f32; 4]>,
    pub dot: Option<Dot>,
    pub glyph: Option<&'a str>,
    pub text: &'a str,
    pub chevron: bool,
}

impl Chip<'_> {
    pub(crate) fn decoration_width(&self, ui: &Ui) -> f32 {
        let mut w = 2.0 * space::WORD;
        if self.dot.is_some() {
            w += DOT + space::ICON;
        }
        if let Some(glyph) = self.glyph {
            w += ui.calc_text_size(glyph)[0] + space::ICON;
        }
        if self.chevron {
            w += space::ICON + CHEVRON;
        }
        w
    }

    pub(crate) fn width(&self, ui: &Ui) -> f32 {
        (self.decoration_width(ui) + crate::ui::kit::words::caption_width(ui, self.text)).ceil()
    }

    pub(crate) fn draw(&self, ui: &Ui, id: &str, at: [f32; 2], width: f32, tip: &Tip<'_>) -> bool {
        ui.set_cursor_screen_pos(at);
        let on = touch(ui, id, [width.max(1.0), CHIP_H], tip);
        let dl = theme::paint();
        let [x, y] = at;
        let fill = if self.chevron && (on.hovered || on.held) { theme::CONTROL_HOVER } else { self.fill };
        face(&dl, at, [x + width, y + CHIP_H], Some(theme::ink(fill)), self.edge.map(theme::ink));
        let centre = y + CHIP_H * 0.5;
        let mut left = x + space::WORD;
        if let Some(mark) = self.dot {
            let at = [left + DOT * 0.5, centre];
            match mark {
                Dot::Clean => dot(&dl, at, DOT * 0.5 - 0.5, theme::ink(theme::FAINT), false),
                Dot::Unsaved => dot(&dl, at, DOT * 0.5, theme::ink(t::WARN), true),
                Dot::Saved => dot(&dl, at, DOT * 0.5, theme::ink(t::OK), true),
            }
            left += DOT + space::ICON;
        }
        if let Some(glyph) = self.glyph {
            let [w, h] = ui.calc_text_size(glyph);
            dl.add_text([left, (centre - h * 0.5).round()], crate::theme::ink(t::TEXT), glyph);
            left += w + space::ICON;
        }
        let end = x + width - space::WORD - if self.chevron { space::ICON + CHEVRON } else { 0.0 };
        let shown = crate::ui::kit::words::caption_fit_middle(ui, self.text, (end - left).max(0.0) + 0.5);
        crate::ui::kit::words::caption_text(ui, &dl, [left, (centre - theme::CAPTION_SIZE * 0.5).round() - 1.0], theme::ink(t::TEXT), &shown);
        if self.chevron {
            crate::ui::kit::icon::chevron_on(&dl, [x + width - space::WORD - CHEVRON * 0.5, centre], theme::Chevron::Down, 3.5, t::DIM);
        }
        on.ring(ui, &dl, false);
        on.clicked
    }
}

/// Width of the whole path, in the caption face used to draw it.
pub(crate) fn path_width(ui: &Ui, path: &str) -> f32 {
    crate::ui::kit::words::caption_width(ui, &path.replace('\\', CRUMB_SEP))
}

/// The path's caption around `centre`, with its uncut text as the tooltip.
/// Returns the drawn width so Copy can sit just after it.
pub(crate) fn path(ui: &Ui, id: &str, [start, centre]: [f32; 2], path: &str, room: f32, short: bool) -> f32 {
    let _font = crate::ui::kit::words::push_caption(ui);
    let measure = |s: &str| ui.calc_text_size(s)[0];
    let list = crumbs(path, room, short, measure);
    let y = (centre - ui.text_line_height() * 0.5).round();
    let dl = theme::paint();
    let mut x = start;
    for (i, crumb) in list.iter().enumerate() {
        if i > 0 {
            dl.add_text([x, y], crate::theme::ink(t::DISABLED), CRUMB_SEP);
            x += measure(CRUMB_SEP);
        }
        dl.add_text([x, y], crate::theme::ink(theme::FAINT), crumb);
        x += measure(crumb);
    }
    ui.set_cursor_screen_pos([start, y]);
    aside(ui, || touch(ui, id, [(x - start).max(1.0), ui.text_line_height()], &Tip::new(path, "")));
    x - start
}

/// A fitted scope note with its whole text on hover. The dot marks a
/// scope applying only to the open level.
pub(crate) fn scope_note(ui: &Ui, words: &str, level_only: bool) {
    const RADIUS: f32 = 3.0;
    const LEAD: f32 = 2.0 * RADIUS + 6.0;
    let mut room = ui.content_region_avail()[0];
    if level_only {
        let [x, y] = ui.cursor_screen_pos();
        room -= LEAD;
        dot(&theme::paint(), [x + RADIUS, y + ui.text_line_height() * 0.5], RADIUS, t::DIM, true);
        ui.set_cursor_screen_pos([x + LEAD, y]);
    }
    let shown = crate::ui::kit::overlay::fit_text(ui, words, room.max(0.0));
    crate::ui::kit::words::readout(ui, &shown, None);
    if shown != words {
        crate::ui::kit::tips::says(ui, words);
    }
}

/// The middle crumbs give way first. The first and the last two stay
/// visible even in the short form.
fn crumbs(path: &str, room: f32, short: bool, measure: impl Fn(&str) -> f32) -> Vec<&str> {
    let parts: Vec<_> = path.split('\\').filter(|p| !p.is_empty()).collect();
    let sep = measure(CRUMB_SEP);
    let width = |list: &[&str]| list.iter().map(|s| measure(s)).sum::<f32>() + sep * list.len().saturating_sub(1) as f32;
    if parts.len() <= 3 || (!short && width(&parts) <= room) {
        return parts;
    }
    let mut head = if short { 1 } else { parts.len() - 3 };
    loop {
        let mut list = parts[..head].to_vec();
        list.push(theme::ELLIPSIS);
        list.extend_from_slice(&parts[parts.len() - 2..]);
        if head <= 1 || width(&list) <= room {
            return list;
        }
        head -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crumbs_cut_in_the_middle() {
        let m = |s: &str| s.chars().count() as f32 * 6.0;
        let path = r"sound\dialog\multiplayer\games\names\assault";
        assert_eq!(crumbs(path, 1000.0, false, m).len(), 6);
        let cut = crumbs(path, 200.0, false, m);
        assert_eq!(cut.first(), Some(&"sound"));
        assert!(cut.contains(&theme::ELLIPSIS), "{cut:?}");
        assert_eq!(cut[cut.len() - 2..], ["names", "assault"]);
        let short = crumbs(path, 1000.0, true, m);
        assert_eq!(short, ["sound", "\u{2026}", "names", "assault"]);
        assert_eq!(crumbs(r"a\b", 1.0, true, m), ["a", "b"]);
    }
}
