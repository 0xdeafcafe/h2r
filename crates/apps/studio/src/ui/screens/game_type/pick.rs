//! What asks before the script changes: **New**, the names it declares,
//! the question an unsaved script waits on, and the two bands over the
//! text, for a rename and for a file another program saved.

use std::collections::HashSet;

use dear_imgui_rs::{Key, Ui};

use crate::app::rules_edit::{self, Replacement, Resolve, outline};
use crate::app::{App, Doc};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::field::{TextField, search};
use crate::ui::kit::layout::{self, Area, Len, Stick};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::kit::{bar, menu};
use crate::ui::shell::Cx;

const REPLACE: &str = "Unsaved script###rules-replace";
const NEW: &str = "New game type script###rules-new-dialog";
const NAMES: &str = "##rules-symbols";
/// The lists' widths, and the lines of a script New shows.
const NAMES_W: f32 = size::FORM_W;
const SHOWN: usize = 200;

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
    crate::ui::kit::dialog::Dialog::new(REPLACE).show(ui, &mut want, |d| {
        use crate::ui::kit::dialog::Foot;
        d.body(|| d.ask(&format!("{title} has unsaved changes."), &format!("Save them to the edit target before opening {next}?")));
        answer = d.buttons(&[
            (Foot::Does, Button::new("rules-replace-save", "Save", "Saves the script, then opens the other").tone(Tone::Primary)),
            (Foot::Other, Button::new("rules-replace-discard", "Discard", "Lets the changes go and opens the other").tone(Tone::Danger)),
            (Foot::Leaves, Button::new("rules-replace-cancel", "Cancel", "Keeps the script open as it is")),
        ]).map(|hit| match hit { Foot::Does => Resolve::Save, Foot::Other => Resolve::Discard, Foot::Leaves => Resolve::Cancel });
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
        crate::ui::kit::dialog::Dialog::new(NEW).preview().lead("Choose a starting point for the new script.").show(ui, want, |d| {
            let empty = d.body(|| {
                d.search("rules-new-search", "Built-in game types and examples", find);
                let typed = find.trim().to_lowercase();
                let mut shown = Vec::new();
                if "blank script".contains(&typed) {
                    shown.push((None, rules_edit::BLANK));
                }
                shown.extend(all.iter().filter(|(l, _)| l.to_lowercase().contains(&typed)).map(|(l, src)| (Some(l.as_str()), *src)));
                if shown.is_empty() {
                    crate::ui::kit::field::note(ui, "None by that name");
                    return true;
                }
                let at = shown.iter().position(|(name, _)| *name == pick.as_deref()).unwrap_or_default();
                let at = std::cell::Cell::new(d.step(at, shown.len()));
                d.preview_named("##rules-new-source", d.list_height(shown.len()).max(size::dialog_row() * 4.0), |_| {
                    d.list("##rules-new-list", shown.len(), false, || {
                        for (i, (label, _)) in shown.iter().enumerate() {
                            let (name, note) = label.map_or(("Blank script", ""), parts);
                            let id = format!("rules-new-{}", label.unwrap_or("blank"));
                            if d.pick(Row::new(&id, name).note(note).does("Shows the script. Press twice to start from it"), at.get() == i) {
                                at.set(i);
                            }
                        }
                    });
                }, |w| {
                    let _mono = crate::ui::kit::words::push_code(ui);
                    let text = shown[at.get()].1.lines().take(SHOWN).collect::<Vec<_>>().join("\n");
                    crate::ui::kit::words::paragraph(ui, &text, t::LABEL, w);
                });
                *pick = shown[at.get()].0.map(str::to_owned);
                false
            });
            let foot = d.action("rules-new", "Create", false, empty.then_some("Choose a script first"));
            create = foot == Some(true);
            foot.is_some()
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

/// What a name is changed to (F2), while it is asked.
pub(super) fn rename_band(cx: &mut Cx<'_, '_>, area: Area) {
    let ui = cx.ui;
    let typing = cx.app.rules.typing;
    let Some(ren) = &mut cx.app.rules.renaming else { return };
    area.paint(t::WINDOW);
    let title = format!("Rename {} to", ren.old);
    let go = Button::new("rules-rename-go", "Rename", "Changes the name and every use of it").tone(Tone::Primary).beside_field();
    let cancel = Button::new("rules-rename-cancel", "Cancel", "Leaves the name as it is").beside_field();
    let tip = Tip::new("The new name", "Changes the name and every use of it").key(Bound::Own("Return"));
    let parts = [
        Len::Part { share: 0.24, least: 0.0, most: ui.calc_text_size(&title)[0] + 2.0 * space::ICON },
        Len::Part { share: 0.34, least: size::COMBO_MIN, most: size::LEFT.0 },
        Len::Is(go.natural(ui)),
        Len::Is(cancel.natural(ui)),
        Len::REST,
    ];
    let mut hit = [false; 2];
    layout::across(ui, area.size(), &parts, space::WORD, |n, cell| {
        let line = cell.stick(Stick::Left, [cell.width(), size::FIELD]);
        match n {
            0 => bar::said(ui, &crate::ui::kit::words::fit(ui, &title, cell.width())),
            1 => {
                line.draw(ui, |line| {
                    if std::mem::take(&mut ren.focus) {
                        ui.set_keyboard_focus_here();
                    }
                    if TextField::new("rules-rename", tip, "", line.width()).show(ui, &mut ren.name) {
                        ren.problem = None;
                    }
                    let finished = crate::ui::kit::rename::finish(ui, false);
                    hit[0] |= finished == Some(true);
                    hit[1] |= finished == Some(false) || (!typing && crate::ui::interact::edit_escape(ui));
                });
            }
            2 => hit[0] |= line.draw(ui, |line| go.width(line.width()).show(ui)).unwrap_or(false),
            3 => hit[1] |= line.draw(ui, |line| cancel.width(line.width()).show(ui)).unwrap_or(false),
            _ => {
                if let Some(why) = &ren.problem {
                    crate::ui::kit::rename::reason(ui, cell.corners().0, cell.width(), why);
                }
            }
        }
    });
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
}

/// The question when the file changed on disk while the script has unsaved
/// edits.
pub(super) fn conflict_band(cx: &mut Cx<'_, '_>, area: Area) {
    let buttons = [
        ("rules-keep", "Keep mine", "Keeps the text here: the next save writes over the file", Tone::Plain),
        ("rules-take", "Take the file's", "Puts the file's text here and lets the changes go", Tone::Danger),
    ];
    let buttons = buttons.map(|(id, words, does, tone)| Button::new(id, words, does).tone(tone).beside_field());
    let hit = conflict_controls(cx.ui, area, buttons, "The file changed on disk, and this script has unsaved changes");
    if hit[0] {
        cx.app.rules.keep_mine();
    } else if hit[1] && cx.app.rules.take_conflict() {
        cx.app.rules_took_from_disk();
    }
}

/// Two ways to settle a document conflict, with the reason in the remaining room.
pub(in crate::ui::screens) fn conflict_controls(ui: &Ui, area: Area, buttons: [Button<'_>; 2], words: &str) -> [bool; 2] {
    area.paint(t::WINDOW);
    let parts = [Len::Is(buttons[0].natural(ui)), Len::Is(buttons[1].natural(ui)), Len::REST];
    let mut hit = [false; 2];
    layout::across(ui, area.size(), &parts, space::WORD, |n, cell| {
        if let Some(button) = buttons.get(n) {
            hit[n] = cell.stick(Stick::Left, [cell.width(), size::FIELD]).draw(ui, |line| button.width(line.width()).show(ui)).unwrap_or(false);
        } else {
            bar::said(ui, &crate::ui::kit::words::fit(ui, words, cell.width()));
        }
    });
    hit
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
