//! The AI notes pane: what assistants keep of this package from one
//! conversation to the next, and what the owner tells them
//! (docs/apps/studio/agent-api/studio-tools.md, "Notes").
//!
//! Words are kept once nobody is in the field, and Escape leaves them as
//! they were, as in the About pane. One the owner changes is theirs, and no
//! assistant changes it after.

use dear_imgui_rs::Key;

use crate::app::assistant_notes::{By, LETTERS, MOST, Note, NoteEdit};
use crate::ui::kit::button::Tool;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::field::area;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::kit::words::paragraph;
use crate::ui::shell::Cx;

/// Lines of text a note has room for.
const ROWS: f32 = 3.0;

struct Typed {
    package: String,
    /// The note, or a new one.
    note: Option<u32>,
    words: String,
    seen: bool,
}

#[derive(Default)]
pub(super) struct Notes {
    typed: Option<Typed>,
    folds: std::collections::BTreeSet<(String, u32)>,
    undo: std::collections::BTreeMap<String, Vec<(Vec<Note>, Vec<Note>)>>,
    /// Left for another field, and not kept yet.
    left: Vec<Typed>,
}

impl Notes {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, package: &str) {
        let ui = cx.ui;
        let notes: Vec<Note> = cx.app.assistants.notes(package).to_vec();
        let mut gone = None;
        scroll(ui, "##package-notes", cx.room, || {
            let w = (ui.content_region_avail()[0] - 2.0 * space::EDGE).max(40.0);
            let step = |down: f32| {
                let [x, y] = ui.cursor_screen_pos();
                ui.set_cursor_screen_pos([x, y + down]);
            };
            let can_undo = self.undo.get(package).is_some_and(|stack| !stack.is_empty());
            let mut open = !self.folds.contains(&(package.to_owned(), 0));
            let mut undo = false;
            form::band_with(ui, "package-notes-local", "On this computer", &notes.len().to_string(), &mut open, size::TOOL, || {
                let key = ui.is_window_focused_with_flags(dear_imgui_rs::FocusedFlags::CHILD_WINDOWS)
                    && !ui.is_any_item_active() && ui.is_key_pressed_with_repeat(Key::U, false);
                undo = Tool::new("package-note-undo", Icon::Undo, "Undo note edit", "Restores the last note you edited or removed here")
                    .key(Bound::Panel("Undo an edit in AI notes"))
                    .off((!can_undo).then_some("No note edits to undo")).show(ui) || (can_undo && key);
            });
            if undo && let Some(stack) = self.undo.get_mut(package)
                && let Some((before, after)) = stack.last() {
                match cx.app.assistants.undo_notes(package, before, after) {
                    Ok(()) => { stack.pop(); }
                    Err(why) => cx.app.error(why.to_owned()),
                }
            }
            self.fold(package, 0, open);
            if open {
                ui.indent_by(space::EDGE);
                step(space::ICON);
                paragraph(ui, "Assistants read these notes when they start work. The notes stay off Live.", t::DIM, w);
                if notes.len() < MOST {
                    paragraph(ui, "New note", t::TEXT, w);
                    let tip = Tip::new("New note", "Leave this field to keep the note. Escape cancels the edit");
                    self.field(cx, package, None, "", tip, w);
                }
                ui.unindent_by(space::EDGE);
            }
            for note in &notes {
                let mut open = !self.folds.contains(&(package.to_owned(), note.id));
                let who = if note.by == By::Owner { "Your note" } else { "Assistant note" };
                let limit = format!("{} / {LETTERS}", note.text.chars().count());
                form::band_with(ui, &format!("note-heading-{}", note.id), who, &limit, &mut open, size::TOOL, || {
                    if Tool::new(&format!("package-note-{}-out", note.id), Icon::Delete, "Remove note", "Takes this note out of the assistant’s instructions").show(ui) {
                        gone = Some(note.id);
                    }
                });
                self.fold(package, note.id, open);
                if open {
                    ui.indent_by(space::EDGE);
                    step(space::ICON);
                    let tip = Tip::new("Note", "Editing makes this your note. Only you can change it afterwards");
                    self.field(cx, package, Some(note.id), &note.text, tip, w);
                    ui.unindent_by(space::EDGE);
                }
            }
        });
        if let Some(id) = gone {
            self.typed = None;
            self.keep(cx, package, NoteEdit::Remove(id));
        }
        self.settle(cx);
    }

    fn fold(&mut self, package: &str, id: u32, open: bool) {
        let key = (package.to_owned(), id);
        if open { self.folds.remove(&key); } else { self.folds.insert(key); }
    }

    fn field(&mut self, cx: &Cx<'_, '_>, package: &str, note: Option<u32>, there: &str, tip: Tip<'_>, w: f32) {
        let mut words = match self.typed.as_mut().filter(|typed| typed.note == note && typed.package == package) {
            Some(typed) => {
                typed.seen = true;
                typed.words.clone()
            }
            None => there.to_owned(),
        };
        let id = note.map_or("package-note-new".to_owned(), |id| format!("package-note-{id}"));
        if area(cx.ui, &id, tip, &mut words, [w, ROWS * size::ROW]) {
            words = words.chars().take(LETTERS).collect();
            let now = Typed { package: package.to_owned(), note, words, seen: true };
            self.left.extend(self.typed.replace(now).filter(|was| was.note != note || was.package != package));
        }
    }

    /// What was typed is kept once nobody is in the field.
    fn settle(&mut self, cx: &mut Cx<'_, '_>) {
        if cx.ui.is_key_pressed(Key::Escape) {
            self.typed = None;
        }
        let busy = cx.ui.is_any_item_active();
        self.left.extend(self.typed.take_if(|typed| !(typed.seen && busy)));
        for typed in std::mem::take(&mut self.left) {
            let empty = typed.words.trim().is_empty();
            match typed.note {
                Some(id) if empty => self.keep(cx, &typed.package, NoteEdit::Remove(id)),
                Some(id) => self.keep(cx, &typed.package, NoteEdit::Set(id, typed.words)),
                None if empty => {}
                None => self.keep(cx, &typed.package, NoteEdit::Add(typed.words)),
            }
        }
        if let Some(typed) = &mut self.typed {
            typed.seen = false;
        }
    }
    fn keep(&mut self, cx: &mut Cx<'_, '_>, package: &str, edit: NoteEdit) {
        let before = cx.app.assistants.notes(package).to_vec();
        if cx.app.assistants.change_notes(package, By::Owner, &[edit]).is_err() {
            cx.app.error("Could not save this note. Check the notes and the data folder.".to_owned());
            return;
        }
        let after = cx.app.assistants.notes(package).to_vec();
        if before != after {
            self.undo.entry(package.to_owned()).or_default().push((before, after));
        }
    }
}
