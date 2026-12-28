//! Where Play starts the game, in the box beside it: this computer, or a
//! device or headset of the person's (docs/apps/studio/design/devices.md,
//! "From anywhere").

use dear_imgui_rs::Ui;

use super::kit::icon::Icon;
use super::kit::menu;
use super::native_menu::choice::{self, Choice, Does};
use crate::app::App;
use crate::app::device_hub::told;
use crate::app::play_way::state;
use crate::app::shell::LinkPage;
use crate::app::xbox::PlayAs;
use crate::devices::{Ask, Kind, Reach};

/// The picture of the place Play goes to.
pub(in crate::ui) fn icon(app: &App) -> Icon {
    match app.devices.goes().device {
        None => Icon::Computer,
        Some(_) => app.devices.target().map_or(Icon::Device, |device| of(device.kind)),
    }
}

fn of(kind: Kind) -> Icon {
    match kind {
        Kind::Phone | Kind::Tablet => Icon::Phone,
        Kind::AppleTv => Icon::Television,
        Kind::Quest => Icon::Headset,
        Kind::Xbox => Icon::Device,
    }
}

/// The rows of "Play on", in the box, in ick's Game menu and in the
/// system's: the places, then the ways to more of them.
pub(in crate::ui) fn choices(app: &App) -> [Vec<Choice>; 2] {
    let goes = app.devices.goes().device.as_ref();
    let mut places = vec![
        Choice::new("play-on-here", told::here(), Does::PlayHere)
            .says("Plays the level in this window")
            .icon(Icon::Computer)
            .radio(goes.is_none()),
    ];
    places.extend(app.devices.board.devices.iter().map(|device| {
        Choice::new(format!("play-on-{}", device.id), &device.name, Does::PlayOn(device.id.clone()))
            .says(format!("{}. {}", told::model(device), told::reach_does(device.reach)))
            .icon(of(device.kind))
            .note(state(app, device))
            .radio(goes == Some(&device.id))
            .off(device.never.as_deref())
    }));
    let kinds = Kind::ALL.map(Kind::words).join(", ");
    let ways = vec![
        Choice::new("play-on-join", "Join a running game\u{2026}", Does::Join)
            .says("Lists the games that run now, to get in one of them")
            .icon(Icon::Controller),
        Choice::new("play-on-add", "Link a device\u{2026}", Does::Link)
            .says(format!("Shows how one is set up, step by step: {kinds}"))
            .icon(Icon::Add),
    ];
    [places, ways]
}

/// Does what a row of [`choices`] says.
pub(in crate::ui) fn run(app: &mut App, does: &Does) {
    match does {
        Does::PlayHere => pick_here(app),
        Does::PlayOn(id) => pick(app, id),
        Does::Join => app.open_tool_page(LinkPage::Session),
        Does::Link => {
            app.devices.adds = true;
            super::screens::devices::open(app);
        }
        Does::Bots(_) | Does::Skill(_) => {}
    }
}

/// "Play on" in the Game menu: the same places. With nothing linked it has
/// this computer and the way to link one.
pub(in crate::ui) fn submenu(ui: &Ui, app: &mut App) {
    let does = format!("Where Play plays: {}", app.play_bar().field());
    menu::sub_with_icon(ui, "game-play-on", "Play on", &does, None, Some(Icon::Device), || rows(ui, app));
}

/// The places, for a list that is open, and the ways to more of them.
pub(in crate::ui) fn rows(ui: &Ui, app: &mut App) {
    let hub = &app.devices;
    if ui.is_window_appearing() && hub.has_machine() && !hub.board.looks
        && let Err(why) = app.ask_device(&Ask::Look)
    {
        app.error(why);
    }
    let [places, ways] = choices(app);
    let place = choice::rows(ui, &places);
    menu::rule(ui);
    if let Some(does) = place.or(choice::rows(ui, &ways)) {
        run(app, &does);
    }
}

/// This computer, and this game there.
fn pick_here(app: &mut App) {
    let mut done = app.play_on(None);
    if app.plays_as() != PlayAs::This {
        done = done.and(app.set_plays_as(PlayAs::This));
    }
    if let Err(why) = done {
        app.error(why);
    }
}

/// Play goes to the device `id`. One that is not linked with this computer,
/// or has not agreed to it, is shown on its page, where a person does that.
fn pick(app: &mut App, id: &str) {
    if let Err(why) = app.play_on(Some(id)) {
        app.error(why);
    }
    let wants = app.devices.unlinked(id) || app.devices.board.device(id).is_some_and(|device| device.reach == Reach::Untrusted);
    if !wants {
        return;
    }
    app.devices.picked = Some(id.to_owned());
    super::screens::devices::open(app);
}
