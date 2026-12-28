//! `notes.*`, and the notes on the package as `read` and `change` have them
//! (docs/apps/studio/agent-api/studio-tools.md, "Notes"). Whoever calls is
//! an assistant here: the owner's own notes are written on the package's
//! page and nowhere else, so what says it is the owner's is.

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::super::{P, Reply, err};
use super::{Answer, Desk, refused};
use crate::app::App;
use crate::app::assistant_notes::{By, MOST, Note, NoteEdit, Noted};

pub(in crate::api) fn call(app: &mut App, method: &str, p: &P) -> Reply {
    let package = app.patch_package(p.opt_str("package")?);
    match method {
        m::NOTES_READ => Ok(json!({"package": package, "notes": rows(app, &package), "most": MOST})),
        m::NOTES_WRITE => {
            let edit = match (p.opt_u64("note")?, p.opt_str("text")?) {
                (None, Some(text)) => NoteEdit::Add(text.to_owned()),
                (Some(id), Some(text)) => NoteEdit::Set(number(id), text.to_owned()),
                (Some(id), None) => NoteEdit::Remove(number(id)),
                (None, None) => return Err(err(code::INVALID_PARAMS, "give text for a new note, or note to change or remove one")),
            };
            let done = app.assistants.change_notes(&package, By::Assistant, &[edit]).map_err(|(_, why)| err(code::REFUSED, why))?;
            Ok(json!({"package": package, "done": row(&done[0]), "notes": rows(app, &package)}))
        }
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

/// A note no package has, for a number none can have.
fn number(id: u64) -> u32 {
    u32::try_from(id).unwrap_or(0)
}

/// The notes on `package`, as `context` and `read` have them.
pub(super) fn rows(app: &App, package: &str) -> Vec<Value> {
    let row = |note: &Note| json!({"id": format!("note:{}", note.id), "by": note.by.word(), "text": note.text});
    app.assistants.notes(package).iter().map(row).collect()
}

fn row(done: &Noted) -> Value {
    json!({"id": format!("note:{}", done.id), "path": "", "was": done.was, "now": done.now})
}

/// `read` of the notes, or of one.
pub(super) fn read(desk: &mut Desk, id: Option<u32>) -> Result<Answer, RpcError> {
    let package = desk.app.patch_package(None);
    let mut rows = rows(desk.app, &package);
    if let Some(id) = id {
        let id = format!("note:{id}");
        rows.retain(|row| row["id"] == id.as_str());
        if rows.is_empty() {
            return Err(err(code::INVALID_PARAMS, format!("no {id} on this package: read notes answers them")));
        }
    }
    let says = format!("{} notes on the package edits go to. Those by owner are the owner's wishes for it.", rows.len());
    Ok(Answer::new(says, json!({"package": package, "rows": rows})).next("change with id notes and a value adds one; with a note's id it sets or removes yours."))
}

/// Whether `id` is of the notes.
pub(super) fn is_note(id: &Value) -> bool {
    id.as_str().map(str::trim).is_some_and(|id| id == "notes" || id.starts_with("note:"))
}

fn wanted(edit: &Value) -> Result<NoteEdit, String> {
    let id = edit["id"].as_str().unwrap_or_default().trim();
    let verb = edit["do"].as_str();
    let text = || edit["value"].as_str().map(str::to_owned).ok_or_else(|| "value: the note's words".to_owned());
    let Some(id) = id.strip_prefix("note:") else {
        return match verb {
            None | Some("add" | "set") => text().map(NoteEdit::Add),
            Some(_) => Err("id notes only adds one: note:3 names one to set or remove".into()),
        };
    };
    let id = id.parse().map_err(|_| format!("note:{id} is no note: read notes answers them"))?;
    match verb {
        None | Some("set") => text().map(|text| NoteEdit::Set(id, text)),
        Some("remove") => Ok(NoteEdit::Remove(id)),
        Some(_) => Err("do: a note is set or removed; id notes adds one".into()),
    }
}

/// `change` of the notes: all of the edits or none. No step of Undo: a note
/// is no part of the level.
pub(super) fn change(desk: &mut Desk, edits: &[Value], dry: bool) -> Result<Answer, RpcError> {
    let package = desk.app.patch_package(None);
    let subject = format!("package:{package}");
    let asked = edits.iter().enumerate().map(|(at, edit)| wanted(edit).map_err(|why| (at, why))).collect::<Result<Vec<_>, _>>();
    let done = asked.and_then(|asked| match dry {
        true => desk.app.assistants.try_notes(&package, By::Assistant, &asked),
        false => desk.app.assistants.change_notes(&package, By::Assistant, &asked),
    });
    match done {
        Ok(done) => {
            let rows: Vec<Value> = done.iter().map(row).collect();
            let says = match dry {
                true => format!("Nothing was changed. All {} notes would be.", rows.len()),
                false => format!("{} notes are kept, and the owner sees them on the package's page.", rows.len()),
            };
            Ok(Answer::new(says, json!({"dry_run": dry, "step": null, "subject": subject, "rows": rows})))
        }
        Err((at, why)) => {
            let rows: Vec<Value> = edits
                .iter()
                .enumerate()
                .map(|(n, edit)| match n == at {
                    true => json!({"id": edit["id"], "path": "", "refused": why}),
                    false => json!({"id": edit["id"], "path": "", "now": edit["value"]}),
                })
                .collect();
            let mut answer = Answer::new("One of the notes is refused, so none was changed.", json!({"dry_run": dry, "step": null, "subject": subject, "rows": rows}));
            answer.failed = !dry;
            answer.refused = Some(refused(&err(code::REFUSED, why)));
            Ok(answer)
        }
    }
}
