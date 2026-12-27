//! What Home and the splash are made of.

use dear_imgui_rs::Ui;

use super::{COLUMN, State, heading, states};
use crate::theme::Fonts;
use crate::ui::kit::art::Art;
use crate::ui::kit::button::Button;
use crate::ui::kit::card::Shot;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::splash::Splash;
use crate::ui::kit::start::{self, Found, Link, Running, Topic, Want, Was};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::touch::end_at;

/// The room beside the first column of specimens, and where the second is.
const LIST: f32 = 304.0;
const SECOND: f32 = 340.0;
const WIDE: f32 = 760.0;

pub(super) fn draw(ui: &Ui, fonts: &Fonts) {
    let one = COLUMN - 8.0;
    states(ui, "##kit-start", |row| {
        row("Link row", &mut |state| {
            let tip = Tip::new("Level", "Asks for a name and what to begin with").key(Bound::Own("Cmd+N"));
            Link::new("link", Icon::Level, tip).off(state.off()).show(ui, one);
        });
        row("Level", &mut |state| {
            Shot { id: "shot", tip: Tip::new("Ascension", "Opens the level"), note: "Yesterday", picture: Art::Splash.picture(), icon: Icon::Level, off: state.off() }
                .show(ui, one);
        });
        row("Picture to pick", &mut |state| {
            let shot = Shot { id: "pick", tip: Tip::new("Ascension", "Opens the film"), note: "Slayer, 14:32", picture: Art::Splash.picture(), icon: Icon::Film, off: state.off() };
            shot.pick(ui, 140.0, state == State::Selected, "10:12");
        });
        row("No picture", &mut |state| {
            Shot { id: "bare", tip: Tip::new("my_canyon", "Opens the level"), note: "Yours, 9 December", picture: None, icon: Icon::Level, off: state.off() }
                .show(ui, one);
        });
        row("Card", &mut |state| {
            let tip = Tip::new("A sound", "A sound of your own, on tracks");
            start::topics(ui, &[Topic { id: "card", tip, about: "Cut, mix, hear it", picture: None, icon: Icon::Sound, selected: state.on() }], one);
        });
    });
    let [x, y] = ui.cursor_screen_pos();
    heading(ui, "What waits for an answer");
    start::section_note(ui, "Needs you", "3", LIST);
    let row = Want {
        id: "kit-want-0",
        icon: Level::Error.icon(),
        words: "A player start is inside a wall",
        note: "beavercreek",
        why: "Whoever starts there cannot move. Goes to it",
        act: ("Show", "Goes to it"),
        other: None,
        off: None,
    };
    row.show(ui, LIST);
    let text = Want {
        id: "kit-want-1",
        icon: Icon::Text,
        words: "\u{201c}The gate is open\u{201d} was not saved",
        note: "warthog.unicode, 20 minutes ago",
        why: "ick stopped before it was kept",
        act: ("Put back", "Makes it unsaved text again"),
        other: Some(("Discard", "Throws the text away")),
        off: None,
    };
    text.show(ui, LIST);
    Want {
        id: "kit-want-2",
        icon: Icon::Refresh,
        words: "Halo 3 was read by an older ick",
        note: "33 levels",
        act: ("Update", "Reads it again"),
        off: Some("Wait for what is running"),
        ..row
    }
    .show(ui, LIST);
    heading(ui, "Under way");
    Running { id: "kit-running-0", words: "Baking light in lake_temple", step: "", amount: "62%", done: Some(0.62), stops: None }.show(ui, LIST);
    Running { id: "kit-running-1", words: "Reading halo2.iso", step: "Old Mombasa", amount: "11 of 27", done: None, stops: Some("Stops reading it") }.show(ui, LIST);
    heading(ui, "What's new");
    start::section_link(ui, "What's new", &Button::new("kit-news-all", "All of it", "Opens every change"), LIST);
    start::news(ui, "kit-news-0", "Paint on a model", "The picture and the thing side by side. Paint on either.", ("Show me", "Opens it"), true, LIST);
    start::news(ui, "kit-news-1", "Sounds on tracks", "Cut, fade and mix, and hear it where it is in the level.", ("Show me", "Opens it"), false, LIST);
    let foot = ui.cursor_screen_pos()[1];

    ui.set_cursor_screen_pos([x + SECOND, y]);
    ui.group(|| second(ui, fonts));
    end_at(ui, [x, foot.max(ui.item_rect_max()[1])]);
}

fn second(ui: &Ui, fonts: &Fonts) {
    heading(ui, "Where you were");
    start::section_note(ui, "Where you were", "", WIDE);
    let row = Was {
        id: "kit-was-0",
        tip: Tip::new("warthog.vehicle", "Double click opens it where you left it"),
        picture: Art::Splash.picture(),
        icon: Icon::Vehicle,
        kind: "Vehicle",
        unsaved: true,
        said: "Orange stripe on the hull. Two parts break off sooner",
        package: "Canyon night",
        when: "25 min ago",
        selected: true,
        focused: true,
    };
    row.show(ui, WIDE);
    let sound = Was {
        id: "kit-was-1",
        tip: Tip::new("door_open", "A sound"),
        picture: None,
        icon: Icon::Sound,
        kind: "Sound",
        unsaved: false,
        said: "Nothing changed",
        when: "Yesterday",
        ..row
    };
    sound.show(ui, WIDE);
    Was { id: "kit-was-2", selected: false, ..sound }.show(ui, 400.0);
    start::fact(ui, Icon::Sky, "The moon is larger and lower, and the clouds are lit from under", WIDE);
    heading(ui, "Steps");
    let steps = [("Add your disc", "Goes to it"), ("Open a level", "Goes to it"), ("Change something", "Goes to it")];
    let done = [true, false, false];
    start::steps(ui, "kit-step", &steps, &done);
    start::step(ui, 1, start::stage(&done, 1), "Open a level", "Beaver Creek is a good first one: small, with a bit of everything.", WIDE);
    start::step(ui, 2, start::stage(&done, 2), "Change something", "Drag a rock, or the sun. It is kept in a package of your own.", WIDE);
    heading(ui, "What can be made");
    let card = |id, name, about, icon, selected| Topic { id, tip: Tip::new(name, "Opens Getting started at it"), about, picture: None, icon, selected };
    start::topics(
        ui,
        &[
            card("kit-topic-0", "A level", "Ground, bases, starts", Icon::Level, false),
            card("kit-topic-1", "A model or a vehicle", "Shape, damage, drive", Icon::Vehicle, true),
            card("kit-topic-2", "Colours and textures", "Recolour, or paint", Icon::Paint, false),
        ],
        WIDE,
    );
    heading(ui, "Games found");
    start::found(
        ui,
        "Found on this Mac",
        &[
            Found {
                id: "kit-found-0",
                icon: Icon::Done,
                game: "Halo 2 for Xbox",
                place: "Downloads / halo2.iso",
                has: "27 levels",
                act: ("Use this", "Reads its levels"),
                off: None,
            },
            Found {
                id: "kit-found-1",
                icon: Icon::Disc,
                game: "Halo for Xbox",
                place: "Downloads / halo1.iso",
                has: "23 levels",
                act: ("Later, in Games", "Its levels can be converted there"),
                off: None,
            },
        ],
        540.0,
    );
    ui.dummy([1.0, 8.0]);
    start::outcome(ui, Level::Error.icon(), "holiday.iso is not a Halo disc", "It opened, but there are no maps in it.", 540.0);
    heading(ui, "The splash");
    Splash { picture: Art::Splash.picture(), light: Some(fonts.hero), step: "Reading halo2.iso: 38,412 tags", done: Some(0.63), version: "0.9   3a1f2c0" }.show(ui);
}
