//! The AI notes pane: what assistants keep of this package from one
//! conversation to the next, and what the owner tells them
//! (docs/apps/studio/agent-api/studio-tools.md, "Notes").
//!
//! Words are kept once nobody is in the field, and Escape leaves them as
//! they were, as in the About pane. One the owner changes is theirs, and no
//! assistant changes it after.

use dear_imgui_rs::Key;

use crate::app::assistant_notes::{By, LETTERS, MOST, Note, NoteEdit};
use crate::ui::kit::button::Button;
use crate::ui::kit::field::area;
use crate::ui::kit::tips::Tip;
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
            ui.indent_by(space::EDGE);
            step(space::EDGE);
            paragraph(ui, "An AI reads these when it starts on this package. They stay on this computer and are never shared.", t::DIM, w);
            for note in &notes {
                step(space::ICON);
                let tip = Tip::new("Note", "What an AI is to know of this package. Change it and it is yours");
                self.field(cx, package, Some(note.id), &note.text, tip, w);
                paragraph(ui, if note.by == By::Owner { "Yours. An AI can't change it" } else { "An AI wrote it" }, t::DIM, w);
                if Button::new(&format!("package-note-{}-out", note.id), "Remove", "Takes the note away").show(ui) {
                    gone = Some(note.id);
                }
            }
            step(space::EDGE);
            if notes.len() < MOST {
                paragraph(ui, "A new note", t::TEXT, w);
                let tip = Tip::new("New note", "A name, the style, or what you don't want. It is kept when you leave the field");
                self.field(cx, package, None, "", tip, w);
            }
            ui.unindent_by(space::EDGE);
        });
        if let Some(id) = gone {
            self.typed = None;
            keep(cx, package, NoteEdit::Remove(id));
        }
        self.settle(cx);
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
        for typed in self.left.drain(..) {
            let empty = typed.words.trim().is_empty();
            match typed.note {
                Some(id) if empty => keep(cx, &typed.package, NoteEdit::Remove(id)),
                Some(id) => keep(cx, &typed.package, NoteEdit::Set(id, typed.words)),
                None if empty => {}
                None => keep(cx, &typed.package, NoteEdit::Add(typed.words)),
            }
        }
        if let Some(typed) = &mut self.typed {
            typed.seen = false;
        }
    }
}

fn keep(cx: &mut Cx<'_, '_>, package: &str, edit: NoteEdit) {
    if let Err((_, why)) = cx.app.assistants.change_notes(package, By::Owner, &[edit]) {
        cx.app.error(why);
    }
}
