//! Games in the browser (docs/apps/studio/design/games.md, "In the
//! browser"): the one disc or folder that is open, its levels, and what is
//! only in ick for the computer. A page reads the disc where it is and can
//! keep no list of others.

use super::home::{Maps, busy, reading};
use crate::app::App;
use crate::app::frame::plural;
use crate::app::shell::{LinkPage, Page};
use crate::app::shortcuts::Command;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::start::{self, INSET};
use crate::ui::kit::things::{self, Columns, Dot, Thing};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::layout::{Area, Column, Pad};
use crate::ui::kit::words;
use crate::ui::shell::{Bars, Cx, Pane, Place, Screen, Status};
use crate::web::start::Ask;

/// Where ick for the computer is, and how it is built.
const GET: &str = "github.com/0xdeafcafe/h2r";
const DISC: (&str, &str) = ("Open a disc\u{2026}", "Picks a disc image of Halo 2: an .iso or .xiso");
const FOLDER: (&str, &str) = ("Open a folder\u{2026}", "Picks a folder with the game's maps in it");

const STAYS: [&str; 2] =
    ["It is read where it is, a few kilobytes at a time. Nothing is uploaded.", "The browser asks again for the disc each time you come back. What you made stays."];

/// What is done here, and what only ick for the computer does.
const HERE: [(bool, &str); 4] =
    [(true, "Open and change every Halo 2 level"), (true, "Save a changed copy of the level"), (false, "Play it"), (false, "Convert Halo and Halo 3")];

#[derive(Default)]
pub(in crate::ui::screens) struct Games {
    maps: Maps,
}

impl Games {
    /// The disc in the row of the list, and what the browser does not read.
    fn list(&mut self, cx: &mut Cx<'_, '_>, column: &mut Column<'_>) {
        let ui = cx.ui;
        let name = cx.app.start.disc.as_ref().map(|d| d.name.clone());
        let levels = cx.app.start.disc.as_ref().map_or(0, |d| d.maps.len());
        let holds = format!("{}, ready", plural(levels, "level", "levels"));
        let disc = name.as_deref().map(|name| Thing {
            id: "games-disc",
            icon: Icon::Disc,
            tip: Tip::new(name, "The disc or folder that is open. Its levels are under it"),
            place: "On this computer",
            has: "",
            dot: Dot::Good,
            state: &holds,
            size: "",
            act: None,
            off: None,
        });
        let other = Thing {
            id: "games-others",
            icon: Icon::Disc,
            tip: Tip::new("A disc of Halo or Halo 3", "Its levels are converted once, which the browser can't do"),
            place: "",
            has: "",
            dot: Dot::Waits,
            state: "Needs ick on your computer to convert it",
            size: "",
            act: None,
            off: None,
        };
        let rows: Vec<Thing<'_>> = disc.into_iter().chain([other]).collect();
        let columns = Columns::of(ui, &rows, column.width());
        if rows.len() == 2 {
            column.put(|w| things::group(ui, "Halo 2", "Opens as it is, straight from the disc", w));
            column.put(|w| rows[0].show(ui, &columns, w, false, false));
        }
        column.put(|w| things::group(ui, "Halo and Halo 3", "", w));
        column.put(|w| rows[rows.len() - 1].show(ui, &columns, w, false, false));
    }
}

impl Screen for Games {
    fn id(&self) -> &'static str {
        "games"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Games)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let focused = cx.focused;
        Area::here(ui, cx.room).scroll(ui, "##games-list", |column| {
            reading(ui, cx.app, column);
            if cx.app.start.disc.is_some() {
                self.list(cx, column);
                self.maps.draw(ui, cx.app, column, focused);
            } else {
                let height = size::DIALOG_PREVIEW * 0.75;
                column.put(|w| feedback::empty(ui, "games-none", Icon::Disc, "No disc is open",
                    "Choose Open a disc or Open a folder above, or drop it here.", None, [w, height]));
                self.list(cx, column);
            }
        });
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("here", "In the browser", Icon::Info, Place::Right).size(size::RIGHT.0)]
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        (place == Place::Right).then_some("here")
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        Area::here(ui, cx.room).scroll(ui, "##games-here", |column| {
            column.put(|w| start::section_note(ui, "Your disc stays here", "", w));
            column.inset(Pad::sides(INSET, space::EDGE), |inner| {
                inner.gap(space::WORD);
                for body in STAYS {
                    inner.put(|w| words::paragraph(ui, body, t::TEXT, w));
                }
            });
            column.put(|w| start::section_note(ui, "Here and in the app", "", w));
            column.inset(Pad { top: space::ICON, ..Pad::all(INSET) }, |inner| {
                for (here, words) in HERE {
                    let words = if here { words.to_owned() } else { format!("{words}: in ick for the computer") };
                    inner.put(|w| start::fact(ui, if here { Icon::Done } else { Icon::Remove }, &words, w));
                }
                inner.space(space::WORD);
                inner.put(|w| words::paragraph(ui, &format!("ick for the computer, and how to build it, is at {GET}."), t::DIM, w));
            });
        });
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let off = busy(cx.app);
        let mut ask = None;
        bar::tools(ui, "games-more", cx.room[0], 0.0, |end, _| {
            if end != bar::End::Left {
                return;
            }
            let disc = Button::new("games-disc-open", DISC.0, DISC.1).tone(Tone::Primary).key(Bound::Shell(Command::OpenSource)).off(off);
            if bar::centred(ui, size::BUTTON, || disc.show(ui)) {
                ask = Some(Ask::Disc);
            }
            bar::next(ui);
            if bar::centred(ui, size::BUTTON, || Button::new("games-folder-open", FOLDER.0, FOLDER.1).off(off).show(ui)) {
                ask = Some(Ask::Folder);
            }
        });
        if let Some(ask) = ask {
            cx.app.start.ask(ask);
        }
    }

    fn status(&self, app: &App) -> Status {
        let hint =
            if app.start.disc.is_some() { "Pick a level, then press Return to open it." } else { "Open your Halo 2 disc or its folder, or drop it on the window." };
        Status { hint: hint.to_owned(), cells: Vec::new() }
    }
}
