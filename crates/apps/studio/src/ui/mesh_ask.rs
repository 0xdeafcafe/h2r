//! The question a mesh asks before it runs (docs/apps/studio/structure-import.md,
//! "In the window"): a dropped mesh with a New map package open (New map, or
//! Replace this map's structure), and File > Replace structure from mesh.
//! Replace says what goes and that it can come back
//! (`structure::overwrite_warning`).

use dear_imgui_rs::{Key, Ui};

use super::controls;
use crate::app::App;
use crate::app::structure::overwrite_warning;
use crate::theme::{self, ButtonKind};
use crate::ui::kit::tips;

const POPUP: &str = "Import a mesh###mesh-ask";

/// Draw the dialog while `app.mesh_ask` holds a mesh.
pub fn draw(ui: &Ui, app: &mut App) {
    let Some(ask) = app.mesh_ask.clone() else {
        return;
    };
    if !ui.is_popup_open(POPUP) {
        ui.open_popup(POPUP);
    }
    let Some(_m) = crate::ui::kit::dialog::auto_dialog(ui, POPUP, None) else {
        return;
    };
    let name = ask.file.file_name().and_then(|n| n.to_str()).unwrap_or("the mesh").to_owned();
    let package = app.structure_package();
    let Some(package) = package else {
        // The package closed under the question.
        app.mesh_ask = None;
        ui.close_current_popup();
        return;
    };
    let wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + crate::ui::kit::dialog::dialog_width(ui, 420.0));
    if ask.new_map {
        ui.text(format!("{name} can start a new map, or replace the structure of {package}."));
    } else {
        ui.text(format!("Replace the structure of {package} with {name}?"));
    }
    ui.text_colored(theme::WARN, overwrite_warning(&package));
    drop(wrap);
    ui.spacing();
    let new_off = app.import_mesh_off();
    let replace_off = app.replace_structure_off();
    let (cancel, new_map, replace) = controls::action_group(ui, |row| {
        let cancel = tips::told(row.ui(), row.ghost("Cancel", "mesh-ask-cancel"), "Leaves the map as it is") || ui.is_key_pressed(Key::Escape);
        let new_map = ask.new_map
            && match new_off {
                None => tips::told(row.ui(), row.button("New scenario", ButtonKind::Primary), "Makes a new map from this model and leaves the open one alone"),
                Some(why) => tips::told(row.ui(), row.action_off("New scenario", "mesh-ask-new", Some(why)), "Makes a new map from this model and leaves the open one alone"),
            };
        let replace = match replace_off {
            None => tips::told(row.ui(), row.button("Replace structure", ButtonKind::Danger), "Puts this model in place of the open level's walls and ground"),
            Some(why) => tips::told(row.ui(), row.action_off("Replace structure", "mesh-ask-replace", Some(why)), "Puts this model in place of the open level's walls and ground"),
        };
        (cancel, new_map, replace)
    });
    if cancel {
        app.mesh_ask = None;
    } else if new_map {
        app.mesh_ask = None;
        app.run_import_mesh(&ask.file);
    } else if replace {
        app.mesh_ask = None;
        app.run_replace_structure(&ask.file);
    }
    if app.mesh_ask.is_none() {
        ui.close_current_popup();
    }
}
