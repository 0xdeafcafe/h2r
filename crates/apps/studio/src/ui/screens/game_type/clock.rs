//! Lighting belongs to the game type. A preset can leave every value alone.

use dear_imgui_rs::{Key, MouseCursor, Ui};

use super::arena::{Arena, STILL_SIZE, Stills};
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::button::{Button, check};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, line, text, touch};
use crate::ui::kit::{bar, card, words};
use crate::ui::shell::Cx;

const TITLE: &str = "Time of day";
const LENGTH: &str = "A day lasts";
const MOVES: &str = "Sun moves";
const HOURS: i32 = 24;
const LABELS: [i32; 5] = [0, 6, 12, 18, 24];
const CELLS: [(f32, usize); 5] = [(104.0, 0), (212.0, 1), (212.0, 2), (212.0, 3), (104.0, 0)];
const RULER_HEIGHT: f32 = 24.0;
const FILM_HEIGHT: f32 = 80.0;

pub(super) fn draw(cx: &mut Cx<'_, '_>, arena: &mut Arena) {
    let ui = cx.ui;
    interact::panel(ui, interact::Panel::GameType);
    let read = cx.app.rules.form_read().light.clone();
    let value = |key| read.iter().find(|l| l.name == key).and_then(|l| l.value).filter(|v| *v > 0);
    let hour = value("time_of_day");
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    let foot = dock.cut(Edge::Bottom, Len::Is(size::PANE_TOOLS));
    let clock = dock.cut(Edge::Bottom, Len::Is(RULER_HEIGHT + FILM_HEIGHT));
    let controls = dock.cut(Edge::Bottom, Len::Is(size::PANE_TOOLS));
    let stills = dock.fill(|area| arena.draw(cx, area, hour)).unwrap_or_default();
    foot.paint(t::PANE);
    controls.paint(t::PANE);
    clock.paint(t::PANE);
    if read.is_empty() {
        controls.draw(ui, |_| words::muted(ui, "Fix the script before changing the starting light."));
        return;
    }
    let mut edit = None;
    let reset = Button::new("match-default", "Use level light", "Remove the starting hour from the game type");
    let length = read.iter().find(|l| l.name == "day_length");
    let length_w = size::COMBO_MIN;
    let title_w = {
        let _bold = words::push_bold(ui);
        ui.calc_text_size(TITLE)[0].ceil() + size::ICON + 4.0 * space::ICON
    };
    let right_w = reset.natural(ui) + bar::strip_rule_width()
        + ui.calc_text_size(MOVES)[0].ceil() + size::CHECK + space::tab()
        + ui.calc_text_size(LENGTH)[0].ceil() + 2.0 * space::ICON + length_w;
    let areas = controls.pad(Pad::sides(space::EDGE, 0.0)).columns(&[Len::Is(title_w), Len::REST], 0.0);
    areas[0].draw(ui, |area| heading(ui, area));
    areas[1].draw(ui, |area| {
        let split = right_w + 2.0 * bar::PANE_INSET <= area.width();
        let reserve = if split { right_w } else { 0.0 };
        let side = if split { bar::End::Right } else { bar::End::Left };
        bar::pane_bar(ui, "match-clock-tools", area.width(), reserve, |end, w| {
            if end != side {
                return;
            }
            let why = hour.is_none().then_some("The level already sets the starting light");
            if reset.off(why).show(ui) {
                edit = Some(("time_of_day", None));
            }
            bar::gap(ui);
            let mut moves = value("day_night").is_some();
            let tip = Tip::new(MOVES, "Let the sun travel across the sky during the match");
            if check(ui, "match-moves", &tip, &mut moves, false, None) {
                edit = Some(("day_night", moves.then_some(1)));
            }
            if let Some(length) = length {
                bar::next(ui);
                bar::word(ui, LENGTH);
                let at = length.value.unwrap_or(length.lo);
                let names: Vec<_> = (length.lo..=length.hi).map(|n| length.words(n)).collect();
                let labels: Vec<_> = names.iter().map(String::as_str).collect();
                let tip = Tip::new(LENGTH, "Time for a full day while the sun moves");
                let now = if at > 0 { format!("{at} min") } else { length.words(at) };
                let combo = Combo::new("match-length", tip, &now, length_w.min(w)).off((!moves).then_some("Tick Sun moves to change the day length"));
                if let Some(n) = combo.choose(ui, &labels, (at - length.lo) as usize) {
                    edit = Some(("day_length", (n != 0).then_some(length.lo + n as i32)));
                }
            }
        });
    });
    let strip = clock.pad(Pad::sides(size::ICON, 0.0));
    if let Some(hour) = strip.draw(ui, |area| film(ui, area, hour, stills)).flatten() {
        edit = Some(("time_of_day", Some(hour)));
    }
    if let Some((name, value)) = edit
        && cx.app.match_light(name, value).is_err()
    {
        cx.app.error("The script could not take that light. Check the Script tab.");
    }
}

fn heading(ui: &Ui, area: Area) {
    let icon_area = area.stick(Stick::Left, [size::ICON, size::ICON]);
    let (a, _) = icon_area.corners();
    icon::draw_at(ui, Icon::Clock, a, size::ICON, 1.0);
    let ([x, y], _) = area.corners();
    let inset = size::ICON + space::WORD;
    let _bold = words::push_bold(ui);
    text(ui, &theme::paint(), x + inset, y, area.height(), area.width() - inset, t::TEXT, TITLE);
}

fn film(ui: &Ui, area: Area, hour: Option<i32>, stills: Stills) -> Option<i32> {
    let tip = Tip::new("Start hour", "Drag or press Left or Right to set the starting light for this game type")
        .key(Bound::Focused("Left / Right"));
    let on = touch(ui, "##match-hour", area.size(), &tip);
    let ([x, _], [right, bottom]) = area.corners();
    let at = |h: i32| x + area.width() * h as f32 / HOURS as f32;
    let [ruler, pictures]: [Area; 2] = area.rows(&[Len::Is(RULER_HEIGHT), Len::REST], 0.0).try_into().ok()?;
    let selected = hour.map(|h| ((h + 3) / 6).min(4) as usize);
    let cells = CELLS.map(|(weight, _)| Len::Rest { weight, least: 0.0 });
    let dl = theme::paint();
    pictures.paint(t::WELL);
    for (i, (area, (_, sample))) in pictures.columns(&cells, 0.0).into_iter().zip(CELLS).enumerate() {
        let (a, b) = area.corners();
        if let Some(texture) = stills[sample] {
            card::cover(ui, (texture, STILL_SIZE), a, b, [0.5, 0.56]);
        }
        if selected == Some(i) && area.width() >= 4.0 && area.height() >= 4.0 {
            line(&dl, a, b, t::LINK);
            line(&dl, a.map(|p| p + 1.0), b.map(|p| p - 1.0), t::LINK);
        }
    }

    let ([_, top], [_, tick_y]) = ruler.corners();
    for h in 0..=HOURS {
        let tick = at(h).min(right - 1.0).round();
        let tick_height = if h % 6 == 0 { space::WORD } else { space::ICON };
        fill(&dl, [tick, (tick_y - tick_height).max(top)], [tick + 1.0, tick_y], t::DIM);
    }
    {
        let _caption = words::push_caption(ui);
        for h in LABELS {
            let label = format!("{h:02}:00");
            let width = ui.calc_text_size(&label)[0].ceil();
            let left = at(h) - width * 0.5;
            text(ui, &dl, left, top, size::CAPTION_LINE, width + 1.0, t::TEXT, &label);
        }
    }
    if let Some(h) = hour {
        let x = at(h).min(right - 1.0).round();
        let top = tick_y - space::WORD;
        fill(&dl, [x, top], [x + 1.0, bottom], t::MARK);
        fill(&dl, [x - space::ICON, top], [x + space::ICON + 1.0, top + space::ICON], t::MARK);
        for half in (1..space::ICON as u32).rev() {
            let y = tick_y - half as f32;
            fill(&dl, [x - half as f32, y], [x + half as f32 + 1.0, y + 1.0], t::MARK);
        }
    }
    on.ring(ui, &dl, false);
    if crate::ui::kit::touch::posed().is_some() {
        return None;
    }
    if on.hovered || on.held {
        ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
    }
    let mut next = None;
    if on.held && !on.focused || on.pressed {
        let share = ((ui.io().mouse_pos()[0] - x) / area.width()).clamp(0.0, 1.0);
        next = Some((share * HOURS as f32).round() as i32);
    }
    for (key, step) in [(Key::LeftArrow, -1), (Key::RightArrow, 1)] {
        if on.key(ui, key) {
            next = Some(hour.map_or(12, |h| h + step));
        }
    }
    next.map(|h| (h - 1).rem_euclid(HOURS) + 1).filter(|&h| Some(h) != hour)
}
