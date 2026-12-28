//! Where Play starts the game, beside Play in the toolbar: this computer, as
//! this game or the original Xbox's file of the level has it
//! ([`super::play_as`]), or a device or headset of the person's
//! (docs/apps/studio/design/devices.md, "From anywhere").

use dear_imgui_rs::Ui;

use super::kit::device::Model;
use super::kit::icon::Icon;
use super::kit::layout::{Area, Pad, Stick, column};
use super::kit::menu::{self, MenuRow};
use super::kit::tokens::{self as t, size, space};
use super::kit::touch::line;
use crate::app::App;
use crate::app::device_hub::told;
use crate::app::xbox::PlayAs;
use crate::devices::{Kind, Reach};
use crate::theme::{self, Fonts};

/// The side of a device's picture in a row and in the toolbar.
pub(in crate::ui) const PICTURE: f32 = size::ROW;

/// Where Play goes, in a few words.
pub(in crate::ui) fn shown(app: &App) -> String {
    match app.devices.target_name() {
        Some(name) => name.to_owned(),
        None if app.plays_as() == PlayAs::Xbox => app.plays_as().label().to_owned(),
        None => told::here(),
    }
}

/// The places, for a list that is open. `open` is asked for the Devices page.
pub(in crate::ui) fn rows(ui: &Ui, app: &mut App, fonts: &Fonts) {
    column(ui, |menu| {
        menu.put(|_| menu::group(ui, &format!("On {}", host_shell::words::this_computer())));
        menu.put(|_| super::play_as::rows(ui, app));
    });
    let mut picked = None;
    if !app.devices.board.devices.is_empty() {
        menu::rule(ui);
        menu::group(ui, "On your devices");
    }
    let goes = app.devices.goes().device.as_deref();
    for device in &app.devices.board.devices {
        let on = goes == Some(device.id.as_str());
        let note = if app.devices.board.live(&device.id).is_some() { "Running".to_owned() } else { told::reach(device.reach) };
        let does = format!("{}. {}", told::model(device), told::reach_does(device.reach));
        let picture = Area::here(ui, [PICTURE + space::icon(), size::MENU_ROW])
            .pad(Pad { left: space::icon(), ..Pad::default() })
            .stick(Stick::Left, [PICTURE; 2]);
        let row = MenuRow::new(&format!("play-on-{}", device.id), &device.name).does(&does).note(&note).off(device.never.as_deref()).show(ui);
        let (a, b) = picture.corners();
        Model::new(device.kind, &device.code).plate(ui, fonts, a, picture.size(), if device.reach.here() { 1.0 } else { 0.6 });
        if on {
            line(&theme::paint(), a, b, t::LINK);
        }
        if row {
            picked = Some((device.id.clone(), device.reach == Reach::Untrusted));
        }
    }
    menu::rule(ui);
    let kinds = Kind::ALL.map(Kind::words).join(", ");
    let add = MenuRow::new("play-on-add", "Set up a device…").does(&format!("Shows how one is set up, step by step: {kinds}")).icon(Icon::Add).show(ui);
    let page = MenuRow::new("play-on-page", "Your devices").does("Opens the Devices page: what is on each, and the game that runs there").icon(Icon::Device).show(ui);
    if let Some((id, wants)) = picked {
        if let Err(why) = app.play_on(Some(&id)) {
            app.error(why);
        }
        // One that has not agreed to this computer yet is set up there.
        if wants {
            app.devices.picked = Some(id);
            super::screens::devices::open(app);
        }
    }
    app.devices.adds |= add;
    if add || page {
        super::screens::devices::open(app);
    }
}

