//! Lighting belongs to the game type. A preset can leave every value alone.
use super::arena::Arena;
use crate::ui::interact;
use crate::ui::kit::button::{Button, check};
use crate::ui::kit::field::Combo;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, day, words};
use crate::ui::shell::Cx;

pub(super) fn draw(cx: &mut Cx<'_, '_>, arena: &mut Arena) {
    let ui = cx.ui;
    interact::panel(ui, interact::Panel::GameType);
    let read = cx.app.rules.form_read().light.clone();
    let value = |key| read.iter().find(|l| l.name == key).and_then(|l| l.value).filter(|v| *v > 0);
    let hour = value("time_of_day");
    let [x, y] = ui.cursor_screen_pos();
    let [w, h] = cx.room;
    let label = hour.map_or_else(|| "Level light".to_owned(), |h| format!("{:02}:00", h % 24));
    let title = format!("Time of day    {label}");
    let reset = Button::new("match-default", "Use level light", "Remove the starting hour from the game type");
    let moves_w = ui.calc_text_size("Sun moves")[0] + size::TOOL + space::EDGE;
    let length_w = size::COMBO_MIN + size::TOOL;
    let widths = [ui.calc_text_size(&title)[0], reset.natural(ui), moves_w, length_w];
    let mut rows = 1;
    let mut left = w;
    for width in widths {
        if width > left && left < w {
            rows += 1;
            left = w;
        }
        left -= width + space::EDGE;
    }
    let height = (h - day::MATCH_HEIGHT - rows as f32 * (size::button() + space::EDGE)).max(1.0);
    arena.draw(cx, height, hour);
    ui.set_cursor_screen_pos([x, y + height + space::EDGE]);
    if read.is_empty() {
        words::muted(ui, "Fix the script before changing the starting light.");
        return;
    }
    let mut edit = None;
    bar::action_group_spaced(ui, space::EDGE, |row| {
        row.item(widths[0], |ui| words::readout(ui, &title, None));
        let why = hour.is_none().then_some("The level already sets the starting light");
        if row.show(reset.off(why)) {
            edit = Some(("time_of_day", None));
        }
        let mut moves = value("day_night").is_some();
        let tip = Tip::new("Sun moves", "Let the sun travel across the sky during the match");
        if row.item(moves_w, |ui| check(ui, "match-moves", &tip, &mut moves, false, None)) {
            edit = Some(("day_night", moves.then_some(1)));
        }
        if let Some(length) = read.iter().find(|l| l.name == "day_length") {
            let at = length.value.unwrap_or(length.lo);
            let names: Vec<_> = (length.lo..=length.hi).map(|n| length.words(n)).collect();
            let labels: Vec<_> = names.iter().map(String::as_str).collect();
            let tip = Tip::new("Day length", "Time for a full day while the sun moves");
            let now = length.words(at);
            let combo = Combo::new("match-length", tip, &now, length_w).off((!moves).then_some("Tick Sun moves to change the day length"));
            if let Some(n) = row.item(length_w, |ui| combo.choose(ui, &labels, (at - length.lo) as usize)) {
                edit = Some(("day_length", (n != 0).then_some(length.lo + n as i32)));
            }
        }
    });
    ui.set_cursor_screen_pos([x, y + height + rows as f32 * (size::button() + space::EDGE)]);
    if let Some(hour) = day::match_hour(ui, w, hour, None) {
        edit = Some(("time_of_day", Some(hour)));
    }
    if let Some((name, value)) = edit
        && cx.app.match_light(name, value).is_err()
    {
        cx.app.error("The script could not take that light. Check the Script tab.");
    }
}
