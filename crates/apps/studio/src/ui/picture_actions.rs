//! The shared Make actions for a picture or material.

use dear_imgui_rs::Ui;

#[cfg(feature = "native")]
use crate::app::picture_actions::Subject;
use crate::app::{Action, App};
#[cfg(feature = "native")]
pub(in crate::ui) use crate::asset_maker::references::Target;
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};

pub(crate) const NEW: &str = "New picture from references...";
pub(crate) const NEW_DOES: &str = "Pick pictures to guide a new one";
pub(crate) const BASED_ON: &str = "Make a new one based on this...";
pub(crate) const BASED_ON_DOES: &str = "Open Picture AI with this as a reference";
pub(crate) const UPDATE: &str = "Update this one...";
pub(crate) const UPDATE_DOES: &str = "Open Picture AI to change this picture in place";
#[cfg(any(feature = "web", not(feature = "native")))]
pub(crate) const BROWSER_OFF: &str = "Picture AI needs the desktop app";

#[cfg(not(feature = "native"))]
#[derive(Clone)]
pub(in crate::ui) struct Target;

pub(super) fn bitmap(bitmap: &str, image: usize, package: Option<&str>) -> Target {
    #[cfg(feature = "native")]
    return Target::Bitmap {
        bitmap: bitmap.to_owned(),
        image,
        package: package.map(str::to_owned),
    };
    #[cfg(not(feature = "native"))]
    {
        let _ = (bitmap, image, package);
        Target
    }
}

pub(super) fn bitmap_for(app: &App, name: &str, image: usize) -> Target {
    #[cfg(feature = "native")]
    return app.bitmap_maker_target(name, image);
    #[cfg(not(feature = "native"))]
    {
        let _ = app;
        bitmap(name, image, None)
    }
}

pub(super) fn remember(app: &mut App, target: Target, picked: bool) {
    #[cfg(feature = "native")]
    if picked {
        app.pick_picture_maker_row(target);
    }
    #[cfg(not(feature = "native"))]
    let _ = (app, target, picked);
}

pub(super) fn material(material: String) -> Target {
    #[cfg(feature = "native")]
    return Target::Material { material };
    #[cfg(not(feature = "native"))]
    {
        let _ = material;
        Target
    }
}

/// The two actions in a row's context menu. True means update in place.
pub(in crate::ui) fn choices(ui: &Ui, off: Option<&str>) -> Option<bool> {
    #[cfg(not(feature = "native"))]
    let off = off.or(Some(BROWSER_OFF));
    if MenuRow::new("picture-based-on", BASED_ON)
        .does(BASED_ON_DOES)
        .icon(Icon::Star)
        .off(off)
        .show(ui)
    {
        return Some(false);
    }
    MenuRow::new("picture-update", UPDATE)
        .does(UPDATE_DOES)
        .icon(Icon::Picture)
        .off(off)
        .show(ui)
        .then_some(true)
}

pub(super) fn start(actions: &mut Vec<Action>, target: Target, update: bool) {
    #[cfg(feature = "native")]
    actions.push(Action::OpenPictureMaker {
        subject: Subject::Target(target),
        update,
    });
    #[cfg(not(feature = "native"))]
    let _ = (actions, target, update);
}

/// A focusable tool opens the same two choices.
pub(super) fn tool(
    ui: &Ui,
    id: &str,
    side: f32,
    target: &Target,
    actions: &mut Vec<Action>,
) -> bool {
    let (asked, picked) = chooser(ui, id, side, None);
    if let Some(update) = asked {
        start(actions, target.clone(), update);
    }
    picked
}

pub(super) fn chooser(ui: &Ui, id: &str, side: f32, off: Option<&str>) -> (Option<bool>, bool) {
    let list = format!("##{id}-choices");
    let pressed = Tool::new(id, Icon::Star, "Make", "Make a new one or update this one")
        .side(side)
        .more()
        .answer(ui)
        .is_some();
    let focused = ui.is_item_focused();
    if pressed {
        menu::open_below(ui, &list, false);
    }
    let asked = menu::popup(ui, &list).and_then(|_menu| choices(ui, off));
    (asked, pressed || focused)
}
