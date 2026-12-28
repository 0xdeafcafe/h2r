use serde::Deserialize;

use crate::{
    App,
    app::{Action, Answer, Doc, new_map::NewMapForm, package_journal::ChangeRef},
};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Dialog {
    Move,
    MoveNew,
    CloseUnsaved,
    DuplicatePackage,
    Baking,
}

pub(super) fn show(app: &mut App, dialog: Dialog) -> Result<(), agent_proto::RpcError> {
    let refuse = |why| super::err(super::code::REFUSED, why);
    match dialog {
        Dialog::Move | Dialog::MoveNew => {
            let (package, id) = ("studio-tour-history", "c-0005");
            let change = app.change_read(package, id).map_err(super::failed)?;
            app.dialogs.tour_move = Some((
                ChangeRef::new(package, &change),
                matches!(dialog, Dialog::MoveNew).then(|| "Night rifles".into()),
            ));
        }
        Dialog::CloseUnsaved => {
            if !app.session.is_dirty() || app.pending().is_some() {
                return Err(refuse("Make an unsaved level edit first"));
            }
            app.dispatch(Action::CloseDoc(Doc::Map));
        }
        Dialog::Baking => app.open_tool_page(crate::app::shell::LinkPage::GenerateLightmaps),
        Dialog::DuplicatePackage => {
            if !app
                .known_packages()
                .iter()
                .any(|(id, _, _)| id == "lockout-night")
            {
                return Err(refuse("Create the Lockout night package first"));
            }
            app.dialogs.new_map = Some(NewMapForm {
                route: 7,
                package: "Lockout night".into(),
                ..NewMapForm::default()
            });
        }
    }
    Ok(())
}

pub(super) fn clear(app: &mut App, dialog: Option<Dialog>) {
    match dialog {
        Some(Dialog::Move | Dialog::MoveNew) => app.dialogs.tour_move = None,
        Some(Dialog::CloseUnsaved) if matches!(app.pending(), Some(Action::CloseDoc(Doc::Map))) => {
            app.resolve(Answer::Cancel);
        }
        Some(Dialog::DuplicatePackage) => app.dialogs.new_map = None,
        Some(Dialog::Baking) => app.close_tool_page(crate::app::shell::LinkPage::GenerateLightmaps),
        _ => {}
    }
}

pub(super) fn bake_queue() -> crate::app::light_queue::Queue {
    use crate::app::{
        light_bake::Bsps,
        light_queue::{Obs, Plan, Queue},
    };
    let mut queue = Queue::new(
        &Plan {
            maps: vec!["Canyon night (stand-in)".into()],
            bsps: Bsps::All,
            tier: "standard".into(),
            memory: "balanced".into(),
            skip_up_to_date: true,
        },
        |_| Some(52),
    );
    queue.begin(0, 0);
    queue.observe(
        0,
        &Obs {
            finished: 14,
            progress: 27,
            seconds: 66.0,
            ..Obs::default()
        },
    );
    queue
}

#[cfg(test)]
#[test]
fn the_bake_queue_has_only_one_running_map() {
    let queue = bake_queue();
    assert_eq!(queue.running(), Some(0));
    assert!(queue.next().is_none());
    assert_eq!(queue.items[0].percent, 27);
    assert_eq!((queue.items[0].finished, queue.items[0].total), (14, 52));
}

#[cfg(test)]
#[test]
fn the_unsaved_confirmation_requires_a_real_edit() {
    let mut app = App::new();
    assert!(show(&mut app, Dialog::CloseUnsaved).is_err());
    assert!(app.pending().is_none());
    assert!(show(&mut app, Dialog::DuplicatePackage).is_err());
    assert!(app.dialogs.new_map.is_none());
}
