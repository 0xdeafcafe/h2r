//! A voice's lines under the new one: what waits to be said, what it made,
//! and its real ones on the level that is open.
//! docs/apps/studio/design/voice.md, "The lines".

use dear_imgui_rs::{ListClipper, MouseButton};

use super::{Ears, Sound, draft_mut, said, secs, tell, wave};
use crate::app::voice_lines::{FIRST_ROWS, Pick, Row, Shown};
use crate::app::{Action, App, tag_api};
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Column};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::layout::{self, Area, Pad};
use crate::ui::kit::touch::Touch;
use crate::ui::kit::words::paragraph;
use crate::ui::shell::Cx;

const REMOVE: &str = "##voice-remove";
const REMOVE_W: f32 = size::EMPTY_WIDTH;
const EMPTY_H: f32 = size::LIST_SIDE_MIN;
/// Under this the table's columns are the narrow ones.
const WIDE: f32 = size::DIALOG_WIDE;
const LENGTH_W: f32 = size::VALUE_ROW_INLINE;

#[derive(Default)]
pub(super) struct Lines {
    /// The rows as last listed, for the arrows.
    listed: Vec<Pick>,
    /// The column it is sorted by, and whether from the top down.
    sorted: Option<(usize, bool)>,
    /// The picked row is brought into view.
    go: bool,
    /// The row that is asked about before it is removed, and whether the
    /// question is still to be put.
    asked: Option<(Pick, bool)>,
}

/// Put `rows` in the order of column `by`.
fn sort(rows: &mut [Row], (by, down): (usize, bool)) {
    match by {
        0 => rows.sort_by(|a, b| a.name.cmp(&b.name)),
        2 => rows.sort_by_key(|r| r.ms),
        3 => rows.sort_by(|a, b| a.words.cmp(&b.words)),
        _ => rows.sort_by(|a, b| a.from.cmp(&b.from)),
    }
    if !down {
        rows.reverse();
    }
}

impl Lines {
    /// The row that Space plays and Return opens. A press on a take lets
    /// it go.
    pub(super) fn front(&self, app: &App) -> Option<Pick> {
        app.voices.view.picked.clone()
    }

    pub(super) fn leave(&self, app: &mut App) {
        app.voices.view.picked = None;
    }

    /// The row `by` away from the picked one.
    pub(super) fn step(&mut self, app: &mut App, by: isize) {
        let Some(last) = self.listed.len().checked_sub(1) else { return };
        let now = app.voices.view.picked.as_ref().and_then(|p| self.listed.iter().position(|l| l == p));
        let to = match now {
            Some(i) => i.saturating_add_signed(by).min(last),
            None => 0,
        };
        app.voices.view.picked = Some(self.listed[to].clone());
        self.go = true;
    }

    /// What Return and a double click do: a line that was made or typed
    /// comes back as the new line, a real one plays.
    pub(super) fn open(&mut self, app: &mut App, voice: &str, pick: &Pick, ears: &mut Ears) {
        match pick {
            Pick::Real(_) => return ears.press(app, voice, Sound::Line(pick.clone())),
            Pick::Made(id) => {
                let done = app.made_open(voice, *id);
                if tell(app, done).is_none() {
                    return;
                }
            }
            Pick::Draft(id) => app.voices.new_lines.open = Some(*id),
        }
        self.leave(app);
    }

    pub(super) fn ask_removal(&mut self, app: &mut App) {
        match self.front(app) {
            Some(Pick::Real(_)) => app.info("The game's own lines stay. Only one that was made or typed here can be removed"),
            Some(pick) => self.asked = Some((pick, true)),
            None => {}
        }
    }

    /// The question before a line is removed, while it is asked.
    pub(super) fn removal(&mut self, cx: &mut Cx<'_, '_>, voice: &str) {
        let ui = cx.ui;
        let Some((pick, ask)) = &mut self.asked else { return };
        if std::mem::take(ask) {
            menu::open_here(ui, REMOVE);
        }
        let Some(_popup) = menu::here(ui, REMOVE) else {
            self.asked = None;
            return;
        };
        let words = match pick {
            Pick::Made(_) => "Remove this line? Its sound is deleted from this Mac. The copy a package has stays.",
            _ => "Remove this line? Takes it made before stay in the list.",
        };
        let answer = layout::column_wide(ui, REMOVE_W, |column| {
            column.gap(space::WORD);
            column.put(|w| paragraph(ui, words, t::TEXT, w));
            column.put(|_| menu::popup_actions(ui, "voice-remove", "Remove", true, None))
        });
        let Some(yes) = answer else { return };
        ui.close_current_popup();
        if let (true, Some((pick, _))) = (yes, self.asked.take()) {
            match pick {
                Pick::Made(id) => {
                    let done = cx.app.made_remove(voice, id);
                    said(cx.app, done);
                }
                Pick::Draft(id) => cx.app.new_line_remove(id),
                Pick::Real(_) => {}
            }
            self.leave(cx.app);
        }
        self.asked = None;
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, voice: &str, w: f32, ears: &mut Ears) {
        let ui = cx.ui;
        let (shown, find, all) = {
            let v = &cx.app.voices.view;
            (v.shown, v.find.clone(), v.all)
        };
        let rows = cx.app.voice_rows(voice, shown, &find);
        // A real line is read once, a few in a frame, for its length.
        if matches!(shown, Shown::All | Shown::Real | Shown::NoWords) && cx.app.voice_measure(voice, 1) {
            crate::perf::keep_drawing("voice lines");
        }
        let mut rows = match rows {
            Ok(rows) => rows,
            Err(why) => {
                feedback::empty(ui, "voice-lines-shut", Icon::Warning, "The lines it made do not read", &why, None, [w, EMPTY_H]);
                return;
            }
        };
        if let Some(by) = self.sorted {
            sort(&mut rows, by);
        }
        let total = rows.len();
        let most = if all || !find.trim().is_empty() { total } else { total.min(FIRST_ROWS) };
        rows.truncate(most);
        self.listed = rows.iter().map(|r| r.pick.clone()).collect();
        if rows.is_empty() {
            Self::none(cx, w, &find);
            return;
        }

        let (name_w, wave_w, from_w) = if w >= WIDE { (size::SCREEN_THUMB[1], size::LEVEL_CARD, size::DIALOG_MIN_BUTTON) } else { (size::SCREEN_THUMB[1], size::VALUE_ROW_NUMBER, size::DIALOG_MIN_BUTTON) };
        let col = |title, width, right| Column { title, width, right };
        let columns = [col("Line", name_w, false), col("Sound", wave_w, false), col("Length", LENGTH_W, true), col("Words", 0.0, false), col("Words from", from_w, false)];
        if let Some(n) = row::table_head(ui, "voice-lines", &columns, self.sorted).filter(|n| *n != 1) {
            self.sorted = match self.sorted {
                Some((by, true)) if by == n => Some((n, false)),
                Some((by, false)) if by == n => None,
                _ => Some((n, true)),
            };
        }
        if std::mem::take(&mut self.go)
            && let Some(i) = rows.iter().position(|r| cx.app.voices.view.picked.as_ref() == Some(&r.pick))
        {
            let ([_, top], _) = Area::here(ui, [w, size::ROW]).corners();
            ui.set_scroll_from_pos_y(top + size::ROW * i as f32 - ui.window_pos()[1], 0.5);
        }
        for i in ListClipper::new(rows.len()).items_height(size::ROW).begin(ui).iter() {
            self.row(cx, voice, i, &rows[i], &columns, [name_w, wave_w], ears);
        }
        if most < total {
            layout::column_wide(ui, w, |column| {
                column.inset(Pad::sides(space::EDGE, space::ICON), |inner| {
                    inner.put(|_| {
                        let words = format!("Show all {total}");
                        if Button::new("voice-all", &words, "Lists every line").tone(Tone::Link).show(ui) {
                            cx.app.voices.view.all = true;
                        }
                    });
                });
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, cx: &mut Cx<'_, '_>, voice: &str, i: usize, r: &Row, columns: &[Column<'_>], [name_w, wave_w]: [f32; 2], ears: &mut Ears) {
        let ui = cx.ui;
        let sound = Sound::Line(r.pick.clone());
        let playing = ears.on(&sound);
        let long = r.ms.map(secs).unwrap_or_default();
        let cells = [r.name.as_str(), "", &long, r.words.as_deref().unwrap_or("Not written down yet"), &r.from];
        let picked = cx.app.voices.view.picked.as_ref() == Some(&r.pick);
        let id = format!("voice-line-{i}");
        let icon = if playing { Icon::Stop } else { Icon::Play };
        let on = row::table_row_with(ui, &id, Some(icon), columns, &cells, picked, cx.focused, r.why.as_deref());
        let inset = 3.0;
        let from = on.min[0] + name_w + space::FIELD;
        let heard = r.ms.and_then(|ms| ears.along(cx.app, &sound, ms));
        wave(&theme::paint(), [from, on.min[1] + inset], [from + wave_w - 2.0 * space::FIELD, on.max[1] - inset], &r.envelope, heard);
        if on.clicked {
            cx.app.voices.view.picked = Some(r.pick.clone());
            // On its icon it plays.
            if !on.focused && ui.io().mouse_pos()[0] < on.min[0] + size::ICON + 2.0 * space::FIELD {
                ears.press(cx.app, voice, sound);
            }
        }
        if on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
            self.open(cx.app, voice, &r.pick, ears);
        }
        self.menu(cx, voice, &id, &on, r, ears);
    }

    fn menu(&mut self, cx: &mut Cx<'_, '_>, voice: &str, id: &str, on: &Touch, r: &Row, ears: &mut Ears) {
        let ui = cx.ui;
        let Some(_menu) = menu::context(ui, id, on) else { return };
        if ui.is_window_appearing() {
            cx.app.voices.view.picked = Some(r.pick.clone());
        }
        let sound = Sound::Line(r.pick.clone());
        let (icon, words) = if ears.on(&sound) { (Icon::Stop, "Stop") } else { (Icon::Play, "Play") };
        if MenuRow::new("voice-line-play", words).icon(icon).key(Bound::Panel("Play what is picked, or stop")).off(r.why.as_deref()).show(ui) {
            ears.press(cx.app, voice, sound);
        }
        match &r.pick {
            Pick::Real(tag) => {
                menu::rule(ui);
                if MenuRow::new("voice-line-like", "Say the new line like this").does("The new line copies the way this one is said").show(ui)
                    && let Some(d) = draft_mut(cx.app, voice)
                {
                    d.how.like = Some(tag.clone());
                }
                if MenuRow::new("voice-line-replace", "Put the new line in its place").does("The game plays the new line wherever it plays this one").show(ui)
                    && let Some(d) = draft_mut(cx.app, voice)
                {
                    d.becomes.replaces = Some(tag.clone());
                }
                let at = tag_api::find_tag(cx.app.shown_tags(), &format!("snd!:{tag}"));
                let off = at.is_none().then_some("The level in front has no such sound");
                if MenuRow::new("voice-line-open", "Open the sound").does("Opens it in the Sound editor").icon(Icon::Open).off(off).show(ui) {
                    cx.actions.extend(at.map(Action::OpenTagBeside));
                }
            }
            Pick::Made(_) | Pick::Draft(_) => {
                if MenuRow::new("voice-line-again", "Open it again").does("Shows it as the new line, to say again or to keep").icon(Icon::Open).key(Bound::Panel("Keep the take, open the line, or tick it")).show(ui) {
                    self.open(cx.app, voice, &r.pick, ears);
                }
            }
        }
        let off = r.words.is_none().then_some("Its words are not written down yet");
        if MenuRow::new("voice-line-copy", "Copy its words").icon(Icon::Copy).off(off).show(ui) {
            interact::set_system_text(ui, r.words.as_deref().unwrap_or_default());
        }
        if !matches!(r.pick, Pick::Real(_)) {
            menu::rule(ui);
            if MenuRow::new("voice-line-remove", "Remove").danger().icon(Icon::Delete).key(Bound::Panel("Remove the picked line")).show(ui) {
                self.asked = Some((r.pick.clone(), true));
            }
        }
    }

    /// Nothing is listed: why, and what brings something.
    fn none(cx: &mut Cx<'_, '_>, w: f32, find: &str) {
        let ui = cx.ui;
        let level = cx.app.voice_level();
        let (map, why) = (level.map().is_some(), level.why().map(str::to_owned));
        let narrowed = !find.trim().is_empty() || cx.app.voices.view.shown != Shown::All;
        let (words, hint) = if narrowed {
            ("No line here has that", "Another word, or all of the lines, may")
        } else if let Some(why) = &why {
            ("The level's sounds do not read", why.as_str())
        } else if !map {
            ("No level is open", "Open one to hear what this voice says on it")
        } else {
            ("This voice says nothing on this level", "It can still say something new")
        };
        let act = narrowed.then_some(("Show all lines", "Empties the search, and lists every kind"));
        if feedback::empty(ui, "voice-lines-none", Icon::Mic, words, hint, act, [w, EMPTY_H]) {
            let v = &mut cx.app.voices.view;
            (v.shown, v.find) = (Shown::All, String::new());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, ms: Option<u64>) -> Row {
        Row { pick: Pick::Real(name.into()), name: name.into(), words: None, from: String::new(), ms, envelope: Vec::new(), why: None }
    }

    #[test]
    fn a_column_sorts_both_ways_and_what_has_no_length_goes_first() {
        let mut rows = vec![row("b", Some(900)), row("c", None), row("a", Some(200))];
        let names = |rows: &[Row]| rows.iter().map(|r| r.name.clone()).collect::<String>();
        sort(&mut rows, (0, true));
        assert_eq!(names(&rows), "abc");
        sort(&mut rows, (2, true));
        assert_eq!(names(&rows), "cab");
        sort(&mut rows, (2, false));
        assert_eq!(names(&rows), "bac");
    }
}
