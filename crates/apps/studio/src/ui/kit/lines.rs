//! The lines of a log: a console transcript or a device's time, source and
//! message. A click picks a line, Shift and a click or a drag picks a run,
//! and the page copies them.

use dear_imgui_rs::{ItemHoveredFlags, Key, ListClipper, MouseButton, PopupQueryFlags, Ui};

use super::icon::{self, Icon};
use super::tips::{self, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, fill, mid, past_tab, scroll, text, tight, touch};
use crate::theme;

/// A line's height: they stand closer than a list's rows.
pub(crate) const LINE: f32 = 18.0;
/// The room its time takes.
const TIME: f32 = 48.0;
const PROMPT: f32 = 16.0;
const GAME_TIME: f32 = 52.0;
const GAME_LEVEL: f32 = 20.0;
const GAME_SOURCE: f32 = 84.0;
const SETUP_TIME: f32 = 88.0;
const SETUP_SOURCE: f32 = 160.0;
const LEVEL_ICON: f32 = 14.0;

/// The lines picked in a log.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Pick {
    anchor: Option<usize>,
    end: usize,
    dragging: bool,
    row_height: Option<f32>,
}

impl Pick {
    /// The first and the last.
    pub(crate) fn range(&self) -> Option<(usize, usize)> {
        self.anchor.map(|a| (a.min(self.end), a.max(self.end)))
    }

    /// Those of `all` it holds.
    pub(crate) fn of<'a, T>(&self, all: &'a [T]) -> Option<&'a [T]> {
        let (a, b) = self.range()?;
        all.get(a..=b.min(all.len().saturating_sub(1)))
    }

    fn has(&self, row: usize) -> bool {
        self.range().is_some_and(|(a, b)| (a..=b).contains(&row))
    }

    pub(crate) fn clear(&mut self) {
        *self = Pick { row_height: self.row_height, ..Pick::default() };
    }

    /// Line `row` was drawn as `on`, the last item. A press on the one line
    /// picked lets it go.
    fn touch(&mut self, ui: &Ui, on: &Touch, row: usize) {
        if on.pressed || (on.clicked && on.focused) {
            if ui.io().key_shift() && self.anchor.is_some() {
                self.end = row;
            } else if self.range() == Some((row, row)) {
                self.clear();
                return;
            } else {
                (self.anchor, self.end) = (Some(row), row);
            }
            self.dragging = on.pressed;
        } else if self.dragging
            // The line the drag began on holds the mouse: the others are
            // hovered only past it.
            && ui.is_item_hovered_with_flags(ItemHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM)
        {
            self.end = row;
        }
        if !ui.is_mouse_down(MouseButton::Left) {
            self.dragging = false;
        }
    }

    /// Only the pane holding the keyboard can copy or clear a range.
    pub(crate) fn keys(&mut self, ui: &Ui, focused: bool) -> bool {
        if !owns_keys(ui, focused) {
            return false;
        }
        if ui.is_key_pressed_with_repeat(Key::Escape, false) {
            self.clear();
        }
        command(ui) && ui.is_key_pressed_with_repeat(Key::C, false)
    }

    /// Return the line to reveal once, leaving the scroll position alone
    /// between presses. A log never acquires the keys on hover.
    pub(crate) fn navigate(&mut self, ui: &Ui, focused: bool, count: usize) -> Option<usize> {
        if !owns_keys(ui, focused) || self.dragging || super::keys::steering() {
            return None;
        }
        let last = count.checked_sub(1)?;
        if command(ui) && ui.is_key_pressed_with_repeat(Key::A, false) {
            (self.anchor, self.end) = (Some(0), last);
            return None;
        }
        let page = (ui.content_region_avail()[1] / self.row_height.unwrap_or(LINE)) as usize;
        let to = crate::ui::interact::result_step(ui, self.anchor.map(|_| self.end), count, page)?;
        self.move_to(to, last, ui.io().key_shift());
        Some(to)
    }

    fn move_to(&mut self, to: usize, last: usize, extend: bool) {
        self.anchor = Some(if extend { self.anchor.unwrap_or(to).min(last) } else { to });
        self.end = to;
    }

    /// What Copy says: `Copy 3 lines` with lines picked, else `all`.
    pub(crate) fn copy_words(&self, count: usize, all: &str) -> String {
        match self.range().map(|(a, b)| (b + 1).min(count).saturating_sub(a)) {
            Some(1) => "Copy the line".to_owned(),
            Some(n) if n > 1 => format!("Copy {n} lines"),
            _ => all.to_owned(),
        }
    }
}

fn owns_keys(ui: &Ui, focused: bool) -> bool {
    focused && !crate::ui::interact::text_active(ui) && !ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP_ID)
}

fn command(ui: &Ui) -> bool {
    let io = ui.io();
    (io.key_super() || io.key_ctrl()) && !io.key_shift() && !io.key_alt()
}

/// `count` lines in `size`, those in sight drawn by `draw`. `show` is
/// brought to the middle; with none, a log that has `grown` keeps its end
/// in sight while it was.
pub(crate) fn list(ui: &Ui, id: &str, size: [f32; 2], count: usize, grown: bool, show: Option<usize>, draw: impl FnMut(usize)) {
    scroll(ui, id, size, || {
        draw_list(ui, count, grown, show, draw);
    });
}

/// A selectable diff in a dialog. Its own scroll view takes the keys.
pub(crate) fn diff<T: AsRef<str>>(
    ui: &Ui, id: &str, row_id: &str, size: [f32; 2], all: &[T], pick: &mut Pick, ink: impl Fn(&str) -> [f32; 4],
) {
    scroll(ui, id, size, || {
        let focused = ui.is_window_focused();
        let had_pick = pick.range().is_some();
        if pick.keys(ui, focused) {
            let words = pick.of(all).unwrap_or(all).iter().map(AsRef::as_ref).collect::<Vec<_>>().join("\n");
            crate::ui::interact::set_system_text(ui, &words);
            crate::ui::toast::push("Copied");
        }
        if had_pick && pick.range().is_none() {
            crate::ui::interact::consume_escape();
        }
        let reveal = pick.navigate(ui, focused, all.len());
        draw_list(ui, all.len(), false, reveal, |n| {
            let words = all[n].as_ref();
            line(ui, row_id, n, pick, "", words, ink(words), false);
        });
    });
}

fn draw_list(ui: &Ui, count: usize, grown: bool, show: Option<usize>, mut draw: impl FnMut(usize)) {
    let end = (show.is_none() && grown && ui.scroll_y() >= ui.scroll_max_y() - 1.0).then(|| count.checked_sub(1)).flatten();
    let to = show.filter(|&n| n < count).or(end);
    tight(ui, || {
        // The first row supplies the uniform pitch of this list.
        let mut rows = ListClipper::new(count).begin(ui);
        if let Some(n) = to {
            rows.include_item_by_index(n);
        }
        for n in rows.iter() {
            draw(n);
            if to == Some(n) {
                ui.set_scroll_here_y(if show.is_some() { 0.5 } else { 1.0 });
            }
        }
    });
}

/// Line `n` of a log. `lit` is the one a page asked for. Its paths show as
/// file names, and its tooltip has the whole of it when it does not fit.
pub(crate) fn line(ui: &Ui, id: &str, n: usize, pick: &mut Pick, time: &str, words: &str, ink: [f32; 4], lit: bool) -> Touch {
    let _mono = super::words::push_code(ui);
    let on = row(ui, id, n, pick, LINE, words, lit);
    let dl = theme::paint();
    let [x, y] = on.min;
    let end = on.max[0] - space::EDGE;
    let body = if time.is_empty() || time == ">" {
        let left = x + space::EDGE;
        text(ui, &dl, left, y, LINE, (end - left).min(PROMPT), t::LINK, time);
        left + PROMPT
    } else {
        // A time of the day is wider than one since a start.
        let time_w = ui.calc_text_size(time)[0].ceil();
        let right = (x + TIME.max(space::EDGE + time_w)).min(end);
        let time_w = time_w.min(right - x);
        text(ui, &dl, right - time_w, y, LINE, time_w, t::DIM, time);
        right + space::WORD
    };
    put(ui, &dl, [body, y], LINE, end - body, ink, words, true);
    on.ring(ui, &dl, false);
    on
}

/// Setup log headings over the same columns as its rows. Leave room at the
/// trailing edge for the caller's Copy tool.
pub(crate) fn setup_head(ui: &Ui, width: f32, trailing: f32, names: [&str; 3]) {
    let [x, y] = ui.cursor_screen_pos();
    let [time, source, _, message, end] = DeviceColumns::Setup.edges(x, x + width);
    let dl = theme::paint();
    let height = size::TABLE_ROW;
    fill(&dl, [x, y], [x + width, y + height], t::WINDOW);
    fill(&dl, [x, y + height - 1.0], [x + width, y + height], t::ROW_LINE);
    let end = (end - trailing).max(x);
    for ((at, stop), words) in [(time, source), (source, message), (message, end)].into_iter().zip(names) {
        text(ui, &dl, at, y, height, (stop.min(end) - at).max(0.0), t::LABEL, words);
    }
}

/// A device log row with a Copy command. Game rows arrive as `source: message`
/// and setup rows as `check · outcome`, the same strings used by their callers.
pub(crate) fn copy_row(ui: &Ui, id: &str, n: usize, pick: &mut Pick, time: &str, words: &str, ink: [f32; 4], lit: bool) -> bool {
    let (columns, source, message) = device_columns(words);
    let on = row(ui, id, n, pick, size::ROW, words, lit);
    let dl = theme::paint();
    let [x, y] = on.min;
    let [time_x, level_x, source_x, body, end] = columns.edges(x, on.max[0]);
    text(ui, &dl, time_x, y, size::ROW, level_x - time_x, t::DIM, time);
    if source_x - level_x >= LEVEL_ICON {
        let level = match ink {
            colour if colour == t::WARN => Some(Icon::Warning),
            colour if colour == t::ERROR => Some(Icon::Error),
            _ => None,
        };
        if let Some(level) = level {
            icon::draw_at(ui, level, [level_x, mid(y, size::ROW, LEVEL_ICON)], LEVEL_ICON, 1.0);
        }
    }
    let source_room = (body - source_x - space::WORD).max(0.0);
    text(ui, &dl, source_x, y, size::ROW, source_room, t::DIM, source);
    let complete = ui.calc_text_size(source)[0] <= source_room && ui.calc_text_size(time)[0] <= level_x - time_x;
    put(ui, &dl, [body, y], size::ROW, end - body, ink, message, complete);
    on.ring(ui, &dl, false);
    let Some(_menu) = super::menu::context(ui, &format!("{id}-context-{n}"), &on) else { return false };
    if !pick.has(n) {
        *pick = Pick { anchor: Some(n), end: n, dragging: false, ..*pick };
    }
    super::menu::MenuRow::new("log-copy-range", "Copy")
        .does("Copies the selected lines with their times")
        .key(super::tips::Bound::Own("Cmd+C")).show(ui)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DeviceColumns { Game, Setup }

impl DeviceColumns {
    fn edges(self, x: f32, right: f32) -> [f32; 5] {
        let (time, level, source) = match self {
            Self::Game => (GAME_TIME, GAME_LEVEL, GAME_SOURCE),
            Self::Setup => (SETUP_TIME, 0.0, SETUP_SOURCE),
        };
        let start = (x + space::EDGE).min(right);
        let end = (right - space::EDGE).max(start);
        // On a narrow dock, keep at least half the room for the message.
        let scale = ((end - start) * 0.5 / (time + level + source)).min(1.0);
        [start, start + time * scale, start + (time + level) * scale, start + (time + level + source) * scale, end]
    }
}

fn device_columns(words: &str) -> (DeviceColumns, &str, &str) {
    if let Some((source, message)) = words.split_once(": ") {
        (DeviceColumns::Game, source, message)
    } else if let Some((source, message)) = words.split_once(" · ") {
        (DeviceColumns::Setup, source, message)
    } else {
        (DeviceColumns::Setup, "", words)
    }
}

fn row(ui: &Ui, id: &str, n: usize, pick: &mut Pick, height: f32, words: &str, lit: bool) -> Touch {
    let w = ui.content_region_avail()[0].max(1.0);
    let on = past_tab(ui, || touch(ui, &format!("##{id}-{n}"), [w, height], &Tip::new(if words.is_empty() { "An empty line" } else { words }, "")));
    pick.row_height = Some(height);
    pick.touch(ui, &on, n);
    let dl = theme::paint();
    if pick.has(n) {
        fill(&dl, on.min, on.max, t::PICKED);
    } else if lit {
        fill(&dl, on.min, on.max, t::SELECTED_IDLE);
    } else if on.hovered {
        fill(&dl, on.min, on.max, t::ROW_HOVER);
    }
    on
}

fn put(ui: &Ui, dl: &theme::Paint, [x, y]: [f32; 2], height: f32, room: f32, ink: [f32; 4], words: &str, complete: bool) {
    let short = short_paths(words);
    text(ui, dl, x, y, height, room, ink, &short);
    if complete && short == words && ui.calc_text_size(words)[0] <= room {
        tips::withdraw();
    }
}

/// Each absolute path in `text` as its file name: a line reads
/// `mappack.iso`, not the whole path.
pub(crate) fn short_paths(text: &str) -> String {
    text.split(' ')
        .map(|word| {
            let body = word.trim_start_matches(['(', '[', '"', '\'']);
            let lead = &word[..word.len() - body.len()];
            let core = body.trim_end_matches([')', ']', '"', '\'', ',', ';', '.']);
            let tail = &body[core.len()..];
            if core.starts_with('/') && core.matches('/').count() >= 2 {
                let name = core.rsplit('/').find(|p| !p.is_empty()).unwrap_or(core);
                format!("{lead}{name}{tail}")
            } else {
                word.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_keeps_the_anchor_across_direction_changes_and_shorter_logs() {
        let mut pick = Pick::default();
        for (to, last, extend, expected) in [
            (4, 8, false, (4, 4)), (7, 8, true, (4, 7)), (2, 8, true, (2, 4)),
            (0, 2, true, (0, 2)), (1, 2, false, (1, 1)),
        ] {
            pick.move_to(to, last, extend);
            assert_eq!(pick.range(), Some(expected));
        }
    }

    #[test]
    fn copy_uses_the_picked_range_in_either_direction_and_clips_short_logs() {
        let lines = ["one", "two", "three"];
        let pick = Pick { anchor: Some(2), end: 1, ..Pick::default() };
        assert_eq!(pick.of(&lines), Some(&lines[1..]));
        assert_eq!(pick.of(&lines[..2]), Some(&lines[1..2]));
        assert_eq!(pick.of::<&str>(&[]), None);
        assert_eq!(Pick::default().of(&lines), None);
        assert_eq!(pick.copy_words(3, "Copy it all"), "Copy 2 lines");
        assert_eq!(pick.copy_words(2, "Copy it all"), "Copy the line");
        assert_eq!(Pick::default().copy_words(3, "Copy it all"), "Copy it all");
    }

    #[test]
    fn paths_read_as_file_names() {
        assert_eq!(short_paths("opened /a/b/mappack.iso (9 maps)"), "opened mappack.iso (9 maps)");
        assert_eq!(short_paths("log: (/a/b/play.log)"), "log: (play.log)");
        assert_eq!(short_paths("x/y stays, so does /z"), "x/y stays, so does /z");
    }

    #[test]
    fn device_columns_keep_the_message_and_fit_narrow_docks() {
        assert_eq!(device_columns("renderer: Frame time: 23 ms"), (DeviceColumns::Game, "renderer", "Frame time: 23 ms"));
        assert_eq!(device_columns("Trust · Done"), (DeviceColumns::Setup, "Trust", "Done"));
        assert_eq!(device_columns("Checking iPhone"), (DeviceColumns::Setup, "", "Checking iPhone"));
        assert_eq!(DeviceColumns::Game.edges(0.0, 600.0), [8.0, 60.0, 80.0, 164.0, 592.0]);
        assert_eq!(DeviceColumns::Setup.edges(0.0, 600.0), [8.0, 96.0, 96.0, 256.0, 592.0]);
        let [start, _, _, body, end] = DeviceColumns::Setup.edges(10.0, 126.0);
        assert!(end - body >= (end - start) * 0.5);
    }
}
