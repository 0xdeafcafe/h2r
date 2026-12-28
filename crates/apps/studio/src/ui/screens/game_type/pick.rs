//! What asks before the script changes: **New**, the names it declares,
//! the question an unsaved script waits on, and the two bands over the
//! text, for a rename and for a file another program saved.

use std::collections::HashSet;

use dear_imgui_rs::{Key, Ui};

use crate::app::rules_edit::{self, Replacement, Resolve, outline};
use crate::app::{App, Doc};
use crate::theme;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::field::{TextField, search};
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, mid, scroll};
use crate::ui::kit::words::paragraph;
use crate::ui::kit::{bar, menu};
use crate::ui::shell::Cx;

const REPLACE: &str = "Unsaved script###rules-replace";
const NEW: &str = "New game type script###rules-new-dialog";
const NAMES: &str = "##rules-symbols";
/// The lists' widths, and the lines of a script New shows.
const LIST_W: f32 = 260.0;
const NAMES_W: f32 = 420.0;
const SHOWN: usize = 200;
const RENAME_W: f32 = 220.0;

/// The question New, Open, a starter pick or Game content waits on when
/// the script has unsaved edits (`App::rules_replace`): Save, Discard or
/// Cancel. Closing it is Cancel; a failed Save keeps the script and asks
/// again. The World's Events pane asks it too.
pub(in crate::ui) fn replace_dialog(ui: &Ui, app: &mut App) {
    let mut want = app.rules.replacing.is_some();
    if !want && !ui.is_popup_open(REPLACE) {
        return;
    }
    let next = app.rules.replacing.as_ref().map(Replacement::label).unwrap_or_default();
    let title = app.rules.title.clone();
    let mut answer = None;
    crate::ui::kit::dialog::dialog(ui, REPLACE, &mut want, [400.0, 140.0], [560.0, 280.0], || {
        let width = ui.content_region_avail()[0];
        paragraph(ui, &format!("{title} has unsaved changes. Save them to the edit target before opening {next}?"), t::TEXT, width);
        ui.dummy([0.0, space::EDGE]);
        let choices = [
            ("rules-replace-save", "Save", "Saves the script, then opens the other", Tone::Primary, Resolve::Save),
            ("rules-replace-discard", "Discard", "Lets the changes go and opens the other", Tone::Danger, Resolve::Discard),
            ("rules-replace-cancel", "Cancel", "Keeps the script open as it is", Tone::Plain, Resolve::Cancel),
        ];
        for (id, words, does, tone, resolve) in choices {
            if Button::new(id, words, does).tone(tone).dialog(ui).show(ui) {
                answer = Some(resolve);
            }
            ui.same_line_with_spacing(0.0, space::EDGE);
        }
        ui.new_line();
        answer.is_some()
    });
    if answer.is_none() && !want && app.rules.replacing.is_some() {
        answer = Some(Resolve::Cancel);
    }
    if let Some(answer) = answer
        && let Err(why) = app.rules_resolve(answer)
    {
        app.error(why);
    }
}

/// New's dialog: a search over the blank script, the built-in game types
/// and the examples, with the picked one's text beside it.
#[derive(Default)]
pub(in crate::ui::screens) struct New {
    want: bool,
    find: String,
    /// The picked one's label; `None` is the blank script.
    pick: Option<String>,
}

/// A starter's label as its name and its kind: `Slayer (built in)` is
/// `("Slayer", "built in")`.
fn parts(label: &str) -> (&str, &str) {
    match label.rsplit_once(" (") {
        Some((name, kind)) => (name, kind.trim_end_matches(')')),
        None => (label, ""),
    }
}

/// The scripts New offers, built-in ones first, each text once.
fn starters() -> Vec<(String, &'static str)> {
    let mut all = rules_edit::starters();
    let mut seen = HashSet::new();
    all.retain(|(_, src)| seen.insert(*src));
    all.sort_by_cached_key(|(label, _)| (label.ends_with("(example)"), label.to_lowercase()));
    all
}

impl New {
    pub(in crate::ui::screens) fn open(&mut self) {
        (self.want, self.find) = (true, String::new());
    }

    pub(in crate::ui::screens) fn show(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !self.want && !ui.is_popup_open(NEW) {
            return;
        }
        let all = starters();
        let Self { want, find, pick } = self;
        let mut create = false;
        crate::ui::kit::dialog::dialog(ui, NEW, want, [760.0, 520.0], [960.0, 720.0], || {
            let [w, _] = ui.content_region_avail();
            if ui.is_window_appearing() {
                ui.set_keyboard_focus_here();
            }
            search(ui, "rules-new-search", Tip::new("Find a script", "Lists only the scripts with these words in their name"), "Built-in game types and examples", find, w);
            let [x, y] = ui.cursor_screen_pos();
            end_at(ui, [x, y + space::ICON]);
            let typed = find.trim().to_lowercase();
            let shown: Vec<&(String, &str)> = all.iter().filter(|(l, _)| l.to_lowercase().contains(&typed)).collect();
            let blank = "blank script".contains(&typed);
            if !typed.is_empty() && pick.as_ref().is_none_or(|p| !shown.iter().any(|(l, _)| l == p)) && !(pick.is_none() && blank) {
                *pick = shown.first().map(|(l, _)| l.clone());
            }
            let room = (ui.content_region_avail()[1] - size::dialog_button_height() - space::word() - space::icon()).max(size::row());
            let [x, y] = ui.cursor_screen_pos();
            scroll(ui, "##rules-new-list", [LIST_W, room], || {
                let mut offer = |id: &str, name: &str, of: Option<&str>| {
                    let hit = Row::new(id, name).list().selected(pick.as_deref() == of, true).does("Press to see it, twice to start from it").show(ui);
                    if hit.clicked {
                        *pick = of.map(str::to_owned);
                    }
                    if hit.opened {
                        *pick = of.map(str::to_owned);
                        create = true;
                    }
                };
                if blank {
                    offer("rules-new-blank", "Blank script", None);
                }
                let mut heading = "";
                for (label, _) in &shown {
                    let (name, kind) = parts(label);
                    let group = if kind == "example" { "Examples" } else { "Built-in game types" };
                    if group != heading {
                        row::group(ui, group);
                        heading = group;
                    }
                    offer(&format!("rules-new-{label}"), name, Some(label));
                }
                if shown.is_empty() && !blank {
                    crate::ui::kit::field::note(ui, "None by that name");
                }
            });
            ui.set_cursor_screen_pos([x + LIST_W + space::WORD, y]);
            let src = match &*pick {
                None => rules_edit::BLANK,
                Some(l) => all.iter().find(|(x, _)| x == l).map_or("", |(_, s)| *s),
            };
            scroll(ui, "##rules-new-source", [(w - LIST_W - space::WORD).max(1.0), room], || {
                let _mono = theme::push_code(ui);
                let text = src.lines().take(SHOWN).collect::<Vec<_>>().join("\n");
                crate::ui::kit::words::coloured(ui, t::LABEL, text);
            });
            end_at(ui, [x, y + room + space::WORD]);
            let foot = menu::dialog_foot(ui, "rules-new", "Create", false, None);
            create |= foot == Some(true);
            create || foot.is_some()
        });
        // The editor's one dirty check: a changed script waits on Save,
        // Discard or Cancel ([`replace_dialog`]).
        if create {
            let next = self.pick.clone().map_or(Replacement::Blank, Replacement::Starter);
            let made = cx.app.rules_replace(next);
            // Asked for on Game content, the new script is on a page of its own.
            let away = made == Ok(true) && cx.app.front_doc() != Some(Doc::Rules);
            if let Err(why) = if away { cx.app.open_page("rules") } else { made.map(|_| ()) } {
                cx.app.error(why);
            }
        }
    }
}

/// The names the script declares, to go to one.
#[derive(Default)]
pub(super) struct Names {
    /// Open it when its button is next drawn.
    pub want: bool,
    find: String,
    at: usize,
}

impl Names {
    /// The list, under the button just drawn. `pressed` opens it.
    pub(super) fn show(&mut self, ui: &Ui, app: &mut App, pressed: bool) {
        if pressed || std::mem::take(&mut self.want) {
            (self.find, self.at) = (String::new(), 0);
            menu::open_below(ui, NAMES, false);
        }
        let Some(_list) = menu::popup(ui, NAMES) else { return };
        let opening = ui.is_window_appearing();
        if opening {
            ui.set_keyboard_focus_here();
        }
        let items = &app.rules.analysis.outline;
        let tip = Tip::new("Find a name", "Lists only the names with these words").key(Bound::Own("Up, Down, Return"));
        let typed = search(ui, "rules-symbols-search", tip, "Options, players, handlers, functions", &mut self.find, NAMES_W);
        let shown = outline::matching(items, &self.find);
        if typed {
            self.at = outline::best(items, &self.find).unwrap_or(0);
        }
        let mut moved = typed;
        let on = shown.iter().position(|&i| i == self.at).unwrap_or(0);
        for (key, to) in [(Key::DownArrow, on + 1), (Key::UpArrow, on.saturating_sub(1))] {
            if ui.is_key_pressed(key) {
                self.at = shown.get(to).or(shown.last()).copied().unwrap_or(0);
                moved = true;
            }
        }
        let mut go = None;
        let rows = shown.len().clamp(1, 16) as f32;
        scroll(ui, "##rules-symbols-list", [NAMES_W, rows * size::ROW], || {
            if shown.is_empty() {
                crate::ui::kit::field::note(ui, "None by that name");
            }
            for &i in &shown {
                let s = &items[i];
                let hit = Row::new(&format!("rules-symbol-{i}"), &s.name).tree(s.depth, None).note(&s.detail).selected(i == self.at, true).show(ui);
                if moved && i == self.at {
                    ui.set_scroll_here_y(0.5);
                }
                if hit.clicked || hit.opened {
                    go = Some(s.at);
                }
            }
        });
        let enter = !opening && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
        if enter && shown.contains(&self.at) {
            go = go.or(Some(items[self.at].at));
        }
        if let Some(at) = go {
            app.rules.jump(at);
            ui.close_current_popup();
        }
    }
}

/// The ground of a band over the text, `w` wide; the cursor is where its
/// first part sits.
fn band(ui: &Ui, w: f32) -> [f32; 2] {
    let at = ui.cursor_screen_pos();
    bar::ground(ui, w, size::PANE_TOOLS);
    at
}

/// What a name is changed to (F2), while it is asked. How tall it is.
pub(super) fn rename_band(cx: &mut Cx<'_, '_>) -> f32 {
    let ui = cx.ui;
    let typing = cx.app.rules.typing;
    let Some(ren) = &mut cx.app.rules.renaming else { return 0.0 };
    let [x, y] = band(ui, cx.room[0]);
    bar::word(ui, &format!("Rename {} to", ren.old));
    let at = ui.cursor_screen_pos()[0];
    ui.set_cursor_screen_pos([at, mid(y, size::PANE_TOOLS, size::FIELD)]);
    if std::mem::take(&mut ren.focus) {
        ui.set_keyboard_focus_here();
    }
    let tip = Tip::new("The new name", "Changes the name and every use of it").key(Bound::Own("Return"));
    let hit = bar::action_group_spaced(ui, space::word(), |row| {
        let finished = row.item(RENAME_W, |ui| {
            if TextField::new("rules-rename", tip, "", RENAME_W).show(ui, &mut ren.name) {
                ren.problem = None;
            }
            crate::ui::kit::rename::finish(ui, false)
        });
        let entered = finished == Some(true);
        let left = finished == Some(false) || (!typing && crate::ui::interact::edit_escape(ui));
        let go = row.show(Button::new("rules-rename-go", "Rename", "Changes the name and every use of it").tone(Tone::Primary).beside_field());
        let cancel = row.show(Button::new("rules-rename-cancel", "Cancel", "Leaves the name as it is").beside_field());
        [entered || go, left || cancel]
    });
    if let Some(why) = &ren.problem {
        let from = ui.item_rect_max()[0] + space::WORD;
        crate::ui::kit::rename::reason(ui, [from, y], x + cx.room[0] - from, why);
    }
    end_at(ui, [x, y + size::PANE_TOOLS]);
    if hit[1] {
        cx.app.rules.renaming = None;
        cx.app.rules.want_cursor = Some(cx.app.rules.cursor);
    } else if hit[0]
        && let Err(why) = cx.app.rules.finish_rename()
    {
        if let Some(ren) = &mut cx.app.rules.renaming {
            ren.problem = Some(why);
            ren.focus = true;
            crate::perf::keep_drawing("rules rename refusal");
        }
    }
    size::PANE_TOOLS
}

/// The question when the file changed on disk while the script has unsaved
/// edits. How tall it is.
pub(super) fn conflict_band(cx: &mut Cx<'_, '_>) -> f32 {
    if cx.app.rules.conflict.is_none() {
        return 0.0;
    }
    let ui = cx.ui;
    let [x, y] = band(ui, cx.room[0]);
    let buttons = [
        ("rules-keep", "Keep mine", "Keeps the text here: the next save writes over the file", Tone::Plain),
        ("rules-take", "Take the file's", "Puts the file's text here and lets the changes go", Tone::Danger),
    ];
    let mut hit = [false; 2];
    ui.set_cursor_screen_pos([x, mid(y, size::PANE_TOOLS, size::field())]);
    bar::action_group_spaced(ui, space::word(), |row| {
        for (n, (id, words, does, tone)) in buttons.into_iter().enumerate() {
            hit[n] = row.show(Button::new(id, words, does).tone(tone).beside_field());
        }
    });
    let text_left = ui.item_rect_max()[0] + space::word();
    ui.set_cursor_screen_pos([text_left, mid(y, size::PANE_TOOLS, size::TOOL)]);
    bar::word(ui, "The file changed on disk, and this script has unsaved changes");
    end_at(ui, [x, y + size::PANE_TOOLS]);
    if hit[0] {
        cx.app.rules.keep_mine();
    } else if hit[1] && cx.app.rules.take_conflict() {
        cx.app.rules_took_from_disk();
    }
    size::PANE_TOOLS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_offers_the_built_in_scripts_then_the_examples_each_once() {
        let all = starters();
        let first = all.iter().position(|(l, _)| l.ends_with("(example)")).unwrap();
        assert!(first > 0 && all[first..].iter().all(|(l, _)| l.ends_with("(example)")));
        let texts: HashSet<&str> = all.iter().map(|(_, s)| *s).collect();
        assert_eq!(texts.len(), all.len());
        assert_eq!(parts("Slayer (built in)"), ("Slayer", "built in"));
        assert_eq!(parts("Mine"), ("Mine", ""));
    }
}
