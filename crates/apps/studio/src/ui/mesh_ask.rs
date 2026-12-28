//! The question a mesh asks before it runs (docs/apps/studio/structure-import.md,
//! "In the window"): a dropped mesh with a New map package open (New map, or
//! Replace this map's structure), and File > Replace structure from mesh.
//! Replace says what goes and that it can come back
//! (`structure::overwrite_warning`).

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::structure::overwrite_warning;
use crate::ui::kit::button::{Button, ButtonKind};
use crate::ui::kit::dialog::{Dialog, Foot};

const POPUP: &str = "Import a mesh###mesh-ask";

/// Draw the dialog while `app.mesh_ask` holds a mesh.
pub fn draw(ui: &Ui, app: &mut App) {
    let Some(ask) = app.mesh_ask.clone() else {
        return;
    };
    let name = ask.file.file_name().and_then(|n| n.to_str()).unwrap_or("the mesh").to_owned();
    let package = app.structure_package();
    let Some(package) = package else {
        // The package closed under the question.
        app.mesh_ask = None;
        crate::ui::kit::dialog::close_popup_unshown(POPUP);
        return;
    };
    let mut want = true;
    Dialog::new(POPUP).show(ui, &mut want, |d| {
        let question = if ask.new_map {
            format!("{name} can start a new map or replace the structure of {package}.")
        } else {
            format!("Replace the structure of {package} with {name}?")
        };
        d.body(|| d.ask(&question, &overwrite_warning(&package)));
        let new_off = app.import_mesh_off();
        let replace_off = app.replace_structure_off();
        let cancel = Button::from_label("Cancel###mesh-ask-cancel", ButtonKind::Ghost)
            .does("Leaves the map as it is");
        let new_map = match new_off {
            None => Button::from_label("New scenario", ButtonKind::Primary),
            Some(_) => Button::from_label("New scenario###mesh-ask-new", ButtonKind::Secondary).off(new_off),
        }.does("Makes a new map from this model and leaves the open one alone");
        let replace = match replace_off {
            None => Button::from_label("Replace structure", ButtonKind::Danger),
            Some(_) => Button::from_label("Replace structure###mesh-ask-replace", ButtonKind::Secondary).off(replace_off),
        }.does("Puts this model in place of the open level's walls and ground");
        let answer = if ask.new_map {
            d.buttons(&[(Foot::Does, new_map), (Foot::Other, replace), (Foot::Leaves, cancel)])
        } else {
            d.buttons(&[(Foot::Does, replace), (Foot::Leaves, cancel)])
        };
        match answer {
            Some(Foot::Leaves) => app.mesh_ask = None,
            Some(Foot::Does) if ask.new_map => {
                app.mesh_ask = None;
                app.run_import_mesh(&ask.file);
            }
            Some(_) => {
                app.mesh_ask = None;
                app.run_replace_structure(&ask.file);
            }
            None => {}
        }
        app.mesh_ask.is_none()
    });
}
