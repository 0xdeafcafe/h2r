//! What the clipboard's keys do in a tag's form: the field last clicked, the
//! rows picked, or the chunk picked of a list. The window and the browser's
//! page run the same.

use dear_imgui_rs::Ui;

use crate::app::interact::{Clip, ClipAction, PasteTo, Source};
use crate::app::shortcuts::Command;
use crate::app::{Action, App};

/// Called on the row's item. A pointer click leaves the navigation ID
/// there even while the keyboard ring is hidden. Hover never takes Copy.
pub(crate) fn copy_row(ui: &Ui, cells: &[&str]) {
    copy_cursor_row(ui, cells, None);
}

/// A list that drives its own cursor can move it without changing
/// Dear ImGui's navigation ID. Tab hands control back to the ring.
pub(crate) fn copy_cursor_row(ui: &Ui, cells: &[&str], cursor: Option<bool>) {
    let io = ui.io();
    if !(io.key_ctrl() || io.key_super()) || io.key_shift() || io.key_alt()
        || !ui.is_key_pressed_with_repeat(dear_imgui_rs::Key::C, false)
        || !cursor.filter(|_| !crate::ui::kit::keys::steering()).unwrap_or_else(|| ui.is_item_focused())
        || !ui.is_window_focused() || super::text_active(ui)
        || ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
        || crate::theme::posed().is_some() || crate::theme::off_now().is_some()
        || !crate::app::shortcuts::row_can_copy(super::context())
        || cells.iter().all(|cell| cell.is_empty())
    {
        return;
    }
    super::with(|s| s.row_copy = Some(crate::app::interact::row_text(cells)));
}

pub(crate) fn take_row_copy() -> Option<Action> {
    super::with(|s| s.row_copy.take()).map(|text| Action::Clipboard(ClipAction::Copy(Source::Text(text))))
}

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
    let indices = if f.list { super::picked_elements(f.tag, &f.path) } else { Vec::new() };
    let shown = || app.tag_fields.form.element(f.tag, &f.path);
    let system = (command == Command::Paste).then(|| super::system_text(ui)).flatten();
    selected_action(&f, &indices, shown, command, system).and_then(clip)
}

/// The header refers to the whole list. Picking even one entry narrows
/// Copy to that selection and moves the insertion point beside the cursor.
fn selected_action(
    f: &super::FieldPick,
    indices: &[u32],
    shown: impl FnOnce() -> u32,
    command: Command,
    system: Option<String>,
) -> Option<ClipAction> {
    let (tag, path) = (f.tag, &f.path);
    if command == Command::Paste {
        let to = if indices.is_empty() {
            PasteTo::Field { tag, path: path.clone() }
        } else {
            let at = shown().saturating_add(1);
            PasteTo::Element { tag, path: format!("{path}[{at}]") }
        };
        return Some(ClipAction::Paste { to, system });
    }
    let source = match indices {
        [] if !f.list || command == Command::Copy => Source::Field { tag, path: path.clone() },
        [] => Source::Element { tag, path: format!("{path}[{}]", shown()) },
        [i] => Source::Element { tag, path: format!("{path}[{i}]") },
        _ => Source::Elements { tag, path: path.clone(), indices: indices.to_vec() },
    };
    match command {
        Command::Copy => Some(ClipAction::Copy(source)),
        Command::Cut => Some(ClipAction::Cut(source)),
        Command::Duplicate => Some(ClipAction::Duplicate(source)),
        _ => None,
    }
}

/// Both hosts enable the same field, group and entry paste menus.
pub(crate) fn note_clip(clip: Option<&Clip>) {
    super::note_value_clip(matches!(clip, Some(Clip::Field { .. } | Clip::Text(_) | Clip::TagPath(_))));
    super::note_fields_clip(match clip {
        Some(Clip::Fields(group)) => Some(group),
        _ => None,
    });
    super::note_elements_clip(match clip {
        Some(Clip::Element(e)) => Some(super::ElementsClip { layout: e.layout.clone(), size: e.size, count: 1 }),
        Some(Clip::Block(b)) => Some(super::ElementsClip { layout: b.layout.clone(), size: b.size, count: b.elements.len() }),
        _ => None,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::interact::FieldPick;

    #[test]
    fn header_entry_and_range_have_distinct_clipboard_targets() {
        let tag = map::TagId(7);
        let f = FieldPick { tag, path: "parts".into(), list: true };
        for (indices, source, to) in [
            (vec![], Source::Field { tag, path: f.path.clone() }, PasteTo::Field { tag, path: f.path.clone() }),
            (vec![2], Source::Element { tag, path: "parts[2]".into() }, PasteTo::Element { tag, path: "parts[3]".into() }),
            (vec![1, 2, 4], Source::Elements { tag, path: f.path.clone(), indices: vec![1, 2, 4] },
                PasteTo::Element { tag, path: "parts[3]".into() }),
        ] {
            let action = |command| selected_action(&f, &indices, || 2, command, None);
            assert_eq!(action(Command::Copy), Some(ClipAction::Copy(source.clone())));
            assert_eq!(action(Command::Paste), Some(ClipAction::Paste { to, system: None }));
            if !indices.is_empty() {
                assert_eq!(action(Command::Cut), Some(ClipAction::Cut(source.clone())));
                assert_eq!(action(Command::Duplicate), Some(ClipAction::Duplicate(source)));
            }
        }
    }
}
