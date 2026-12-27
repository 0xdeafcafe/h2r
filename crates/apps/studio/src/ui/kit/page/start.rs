//! What the Start Page and the splash are made of.

use dear_imgui_rs::Ui;

use super::{State, heading, states};
use crate::theme::{self, Fonts};
use crate::ui::kit::art::Art;
use crate::ui::kit::card::{Shot, cover};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Column;
use crate::ui::kit::splash::Splash;
use crate::ui::kit::start::{self, Link, Want};
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill, scroll};

const HEAD: [(&str, &str); 3] = [("Levels", "The levels you had open"), ("Learn", "Guides to each part"), ("What's new", "What changed in this version")];

pub(super) fn draw(ui: &Ui, fonts: &Fonts, tab: &mut usize) {
    states(ui, "##kit-start", |row| {
        row("Link row", &mut |state| {
            let tip = Tip::new("Open a level", "Lists every level").key(Bound::Own("Cmd+O"));
            Link::new("link", Icon::Open, tip).off(state.off()).show(ui, 140.0);
        });
        row("Guide", &mut |state| {
            Link::new("guide", Icon::Help, Tip::new("Make a level", "Opens the guide")).line("Ground, buildings, light").off(state.off()).show(ui, 140.0);
        });
        row("Level", &mut |state| {
            Shot { id: "shot", tip: Tip::new("Ascension", "Opens the level"), note: "Yesterday", picture: Art::Ring.picture(), icon: Icon::Level, selected: state.on(), off: state.off() }.show(ui, 140.0);
        });
        row("Picture to pick", &mut |state| {
            let shot = Shot { id: "pick", tip: Tip::new("Ascension", "Opens the film"), note: "Slayer, 14:32", picture: Art::Ring.picture(), icon: Icon::Film, off: state.off() };
            shot.pick(ui, 140.0, state == State::Selected, "10:12");
        });
        row("No picture", &mut |state| {
            let on = state != State::Selected;
            Shot { id: "bare", tip: Tip::new("my_canyon", "Opens the level"), note: "Yours, 9 December", picture: None, icon: Icon::Level, selected: false, off: state.off() }.show(ui, if on { 140.0 } else { 100.0 });
        });
    });
    heading(ui, "Tabs over the ring");
    let [x, y] = ui.cursor_screen_pos();
    let end = [x + 900.0, y + 146.0];
    fill(&theme::paint(), [x, y], end, t::SPACE);
    if let Some(ring) = Art::Ring.picture() {
        cover(ui, ring, [x, y], end, [0.5, 0.6]);
    }
    ui.set_cursor_screen_pos([x + 24.0, end[1] - tabs::HEAD]);
    if let Some(n) = tabs::head_tabs(ui, "kit-head", &HEAD, *tab) {
        *tab = n;
    }
    end_at(ui, [x, end[1]]);
    let [x, y] = ui.cursor_screen_pos();
    heading(ui, "What waits for an answer");
    start::wants(
        ui,
        &[
            Want { id: "kit-want-0", icon: Level::Error.icon(), words: "A player start is inside a wall", note: "coagulation", act: ("Show", "Goes to it"), other: None, off: None },
            Want { id: "kit-want-1", icon: Icon::Text, words: "Strings typed in warthog.unicode were not saved", note: "", act: ("Restore", "Puts them back"), other: Some(("Discard", "Throws them away")), off: None },
        ],
        280.0,
    );
    ui.dummy([1.0, space::EDGE]);
    heading(ui, "Under way");
    start::work(ui, "kit-work-0", "Lighting coagulation", "62%", Some(0.62), None, 280.0);
    start::work(ui, "kit-work-1", "Opening halo2.iso", "", None, Some("Stops opening it"), 280.0);
    heading(ui, "Sources");
    let columns = [("", 32.0), ("Game", 120.0), ("Where", 0.0), ("Has", 80.0), ("", 100.0)].map(|(title, width)| Column { title, width, right: false });
    scroll(ui, "##kit-sources", [560.0, size::BAND + 2.0 * size::ROW], || {
        start::sources_head(ui, &columns);
        start::source(ui, "kit-source-0", Icon::Done, &columns, &["Halo 2, Xbox", "Downloads / halo2.iso", "30 levels"], "Use this", "Reads its levels", None);
        start::source(ui, "kit-source-1", Icon::Info, &columns, &["Halo, Xbox", "Downloads / halo.iso", "24 levels"], "Bring in later", "Its levels can be converted", None);
    });
    heading(ui, "Steps");
    start::steps(ui, &["Reads the tags", "Opens Coagulation"], 280.0);
    let foot = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + 600.0, y + space::EDGE]);
    Splash { picture: Art::Splash.picture(), light: Some(fonts.hero), step: "Reading halo2.iso: 38,412 tags", done: Some(0.63), version: "0.9   3a1f2c0" }.show(ui);
    end_at(ui, foot);
}
