//! Lighting belongs to the game type. A preset can leave every value alone.
use super::arena::Arena;
use crate::ui::interact;
use crate::ui::kit::button::{Button, check};
use crate::ui::kit::field::Combo;
use crate::ui::kit::layout::{Area, Dock, Edge, Len};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, day, words};
use crate::ui::shell::Cx;

pub(super) fn draw(cx: &mut Cx<'_, '_>, arena: &mut Arena) {
    let ui = cx.ui;
    interact::panel(ui, interact::Panel::GameType);
    let read = cx.app.rules.form_read().light.clone();
    let value = |key| read.iter().find(|l| l.name == key).and_then(|l| l.value).filter(|v| *v > 0);
    let hour = value("time_of_day");
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    let label = hour.map_or_else(|| "Level light".to_owned(), |h| format!("{:02}:00", h % 24));
    let title = format!("Time of day    {label}");
    let reset = Button::new("match-default", "Use level light", "Remove the starting hour from the game type");
    let length_w = size::COMBO_MIN + size::TOOL;
    let clock = dock.cut(Edge::Bottom, Len::Is(day::MATCH_HEIGHT));
    let controls = dock.cut(Edge::Bottom, Len::Is(size::PANE_TOOLS));
    dock.fill(|area| arena.draw(cx, area, hour));
    if read.is_empty() {
        controls.draw(ui, |_| words::muted(ui, "Fix the script before changing the starting light."));
        return;
    }
    let mut edit = None;
    controls.draw(ui, |area| bar::pane_bar(ui, "match-clock-tools", area.width(), 0.0, |end, w| {
        if end != bar::End::Left {
            return;
        }
        bar::word(ui, &title);
        let why = hour.is_none().then_some("The level already sets the starting light");
        if bar::centred(ui, size::button(), || reset.off(why).show(ui)) {
            edit = Some(("time_of_day", None));
        }
        bar::next(ui);
        let mut moves = value("day_night").is_some();
        let tip = Tip::new("Sun moves", "Let the sun travel across the sky during the match");
        if bar::centred(ui, size::FIELD, || check(ui, "match-moves", &tip, &mut moves, false, None)) {
            edit = Some(("day_night", moves.then_some(1)));
        }
        if let Some(length) = read.iter().find(|l| l.name == "day_length") {
            bar::next(ui);
            let at = length.value.unwrap_or(length.lo);
            let names: Vec<_> = (length.lo..=length.hi).map(|n| length.words(n)).collect();
            let labels: Vec<_> = names.iter().map(String::as_str).collect();
            let tip = Tip::new("Day length", "Time for a full day while the sun moves");
            let now = length.words(at);
            let combo = Combo::new("match-length", tip, &now, length_w.min(w)).off((!moves).then_some("Tick Sun moves to change the day length"));
            if let Some(n) = bar::centred(ui, size::field(), || combo.choose(ui, &labels, (at - length.lo) as usize)) {
                edit = Some(("day_length", (n != 0).then_some(length.lo + n as i32)));
            }
        }
    }));
    if let Some(hour) = clock.draw(ui, |area| day::match_hour(ui, area.width(), hour, None)).flatten() {
        edit = Some(("time_of_day", Some(hour)));
    }
    if let Some((name, value)) = edit
        && cx.app.match_light(name, value).is_err()
    {
        cx.app.error("The script could not take that light. Check the Script tab.");
    }
}
