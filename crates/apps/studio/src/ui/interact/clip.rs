//! What the clipboard's keys do in a tag's form: the field last clicked, the
//! rows picked, or the chunk picked of a list. The window and the browser's
//! page run the same.

use dear_imgui_rs::Ui;

use crate::app::interact::{Clip, ClipAction, PasteTo, Source};
use crate::app::shortcuts::Command;
use crate::app::{Action, App};

/// What Copy, Cut, Paste or Duplicate does there; nothing with no field
/// picked, or when the paste asks its review first.
pub(crate) fn tag_clip(ui: &Ui, app: &App, command: Command) -> Option<Action> {
    let clip = |a: ClipAction| Some(Action::Clipboard(a));
    // Rows picked with Cmd/Ctrl-click or Shift-click copy as
    // a group; a group on the clipboard pastes through its
    // review (fields/paste.rs).
    if command == Command::Copy
        && let Some(rows) = super::picked_rows().filter(|r| r.names.len() > 1)
        && let Some(tag) = rows.tag
    {
        return clip(ClipAction::Copy(Source::Fields {
            tag,
            element: rows.element(),
            names: rows.names,
        }));
    }
    let f = super::picked_field()?;
    if command == Command::Paste
        && let Some(Clip::Fields(group)) =
            app.clip_with(super::system_text(ui).as_deref())
    {
        let element = match super::picked_rows() {
            Some(rows) if rows.tag == Some(f.tag) => rows.element(),
            _ => f.path.rsplit_once('.').map_or("", |(e, _)| e).to_owned(),
        };
        super::ask_review(f.tag, element, group);
        return None;
    }
    // A chunk picked on a list's element strip copies and cuts
    // as that chunk.
    if f.list && matches!(command, Command::Copy | Command::Cut) {
        let indices = super::picked_elements(f.tag, &f.path);
        if indices.len() > 1 {
            let chunk = Source::Elements { tag: f.tag, path: f.path.clone(), indices };
            return clip(if command == Command::Copy {
                ClipAction::Copy(chunk)
            } else {
                ClipAction::Cut(chunk)
            });
        }
    }
    let field = || Source::Field { tag: f.tag, path: f.path.clone() };
    // A list's cut and duplicate are of the element its bar
    // shows; a value's are refused with the reason.
    let element = || {
        if f.list {
            let shown = app.tag_fields.form.element(f.tag, &f.path);
            Source::Element { tag: f.tag, path: format!("{}[{shown}]", f.path) }
        } else {
            field()
        }
    };
    match command {
        Command::Copy => clip(ClipAction::Copy(field())),
        Command::Cut => clip(ClipAction::Cut(element())),
        Command::Duplicate => clip(ClipAction::Duplicate(element())),
        Command::Paste => clip(ClipAction::Paste {
            to: PasteTo::Field { tag: f.tag, path: f.path.clone() },
            system: super::system_text(ui),
        }),
        _ => None,
    }
}
