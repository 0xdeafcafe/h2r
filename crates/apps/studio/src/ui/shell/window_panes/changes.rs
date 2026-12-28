//! Unsaved edits and saved changes the running game takes on a reload.

use crate::app::{Action, App};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout;
use crate::ui::kit::row::{self, Row};
use crate::ui::screens::changes::unsaved_row;
use crate::ui::shell::Cx;

pub(in crate::ui::shell) fn count(app: &mut App) -> usize {
    app.unsaved_count() + app.changes_waiting().count()
}

pub(in crate::ui::shell) fn draw(cx: &mut Cx<'_, '_>) {
    let unsaved = cx.app.unsaved_rows();
    if unsaved.is_empty() && cx.app.changes_waiting().next().is_none() {
        feedback::empty(cx.ui, "footer-changes-empty", Icon::Save, "No changes waiting", "Unsaved edits and changes that need a game reload appear here", None, cx.room);
        return;
    }

    let ui = cx.ui;
    layout::column(ui, |column| {
        if !unsaved.is_empty() {
            column.put(|_| {
                row::group(ui, "Not saved yet");
                for (n, (edit, words)) in unsaved.into_iter().enumerate() {
                    let id = format!("footer-unsaved-{n}");
                    let hit = unsaved_row(ui, &id, &words, &edit, "Goes to the edit");
                    if hit.trail {
                        for (_, why) in cx.app.save_pending(&[edit]) {
                            cx.app.error(why);
                        }
                    } else if hit.clicked || hit.opened {
                        cx.app.review_pending(&edit);
                    }
                }
            });
        }

        let mut waiting = cx.app.changes_waiting().peekable();
        if waiting.peek().is_some() {
            column.put(|width| {
                row::group(ui, "Waiting for a reload");
                for (package, change) in waiting {
                    let id = format!("footer-waiting-{package}-{change}");
                    let name = cx.app.changes_name(package);
                    let hit = Row::new(&id, change).icon(Icon::Refresh).note(&name).does("Opens the package where this change was saved").show_width(ui, width);
                    if hit.clicked || hit.opened {
                        cx.actions.push(Action::OpenAsset { asset: format!("package:{package}"), map: None });
                    }
                }
            });
        }
    });
}
