//! The four steps somebody takes first: how far each is, and where its
//! button goes.

use crate::app::App;
use crate::ui::kit::card::Shown;
use crate::ui::kit::icon::Icon;
use crate::ui::shell::Cx;

/// One of the steps as it is now.
pub(super) struct First {
    pub name: &'static str,
    /// What is done, with its keys (`kit::prose`).
    pub said: String,
    pub act: (String, &'static str),
    pub off: Option<String>,
    pub icon: Icon,
    /// The level whose picture it has.
    pub level: &'static str,
}

/// The pictures of the levels, for those that have one.
#[cfg(feature = "native")]
pub(super) struct Pictures(super::super::home::Levels);

#[cfg(feature = "native")]
impl Pictures {
    pub(super) fn read(app: &App) -> Self {
        Self(super::super::home::Levels::read(app))
    }

    pub(super) fn of(&self, cx: &mut Cx<'_, '_>, level: &str) -> Option<Shown> {
        self.0.named(level).filter(|_| !level.is_empty())?.shown(cx)
    }
}

/// The browser shares Home's cache of pictures from the disc.
#[cfg(not(feature = "native"))]
pub(super) struct Pictures;

#[cfg(not(feature = "native"))]
impl Pictures {
    pub(super) fn read(_app: &App) -> Self {
        Self
    }

    pub(super) fn of(&self, cx: &mut Cx<'_, '_>, level: &str) -> Option<Shown> {
        if level.is_empty() { return None }
        cx.studio.map_list.level_picture(cx.gpu, cx.app, level)
    }
}

const NO_LEVEL: &str = "Open a level first";
const CHANGE: &str = "Pick a rock and drag it. `Cmd+Z` takes it back";

#[cfg(feature = "native")]
pub(super) fn steps(app: &mut App, pictures: &Pictures) -> ([First; 4], [bool; 4]) {
    use crate::app::commands::catalogue;
    use crate::app::frame::plural;

    let levels = pictures.0.halo2();
    let file = app.source().and_then(|s| s.path().file_name()).map(|n| n.to_string_lossy().into_owned());
    let disc = levels > 0 || file.is_some();
    let read = match file {
        _ if !disc => "An .iso or .xiso of Halo 2, or its folder. ick reads it where it is and never changes it.".to_owned(),
        Some(file) => format!("ick reads {file} where it is. {}.", plural(levels, "level", "levels")),
        None => format!("ick reads it where it is. {}.", plural(levels, "level", "levels")),
    };
    let no_level = (!app.session.is_open()).then(|| NO_LEVEL.to_owned());
    let play = app.loaded_map().map_or_else(|| "Play".to_owned(), |map| format!("Play {}", app.name_of_map(map)));
    let first = [
        First {
            name: "Add your disc",
            said: read,
            act: if disc { ("Games".to_owned(), "Every disc and folder ick reads from. Done once it has found a Halo 2 level") } else { ("Choose your disc".to_owned(), "Asks on Home where it is. Done once ick has found a Halo 2 level") },
            off: None,
            icon: Icon::Disc,
            level: "",
        },
        First {
            name: "Open a level",
            said: "Press `Cmd+O`, then pick a level. The right button looks round, and `W` `A` `S` `D` flies.".to_owned(),
            act: ("Open a level".to_owned(), "Lists every level of your disc. Done once one has been opened"),
            off: (!disc).then(|| "Add your disc first".to_owned()),
            icon: Icon::Level,
            level: "beavercreek",
        },
        First {
            name: "Change something",
            said: format!("{CHANGE}, and `Cmd+S` keeps it in your package."),
            act: ("Show me".to_owned(), "Goes to the level, where anything can be picked and dragged. Done once something in it is changed"),
            off: no_level,
            icon: Icon::Move,
            level: "coagulation",
        },
        First {
            name: "Play it",
            said: "`F5` starts the game on this level. `Esc` gives the mouse back.".to_owned(),
            act: (play, "Starts the game on this level. Done once it has been played from here"),
            off: catalogue::off(app, catalogue::get("play")),
            icon: Icon::Play,
            level: "",
        },
    ];
    (first, app.first_steps(disc))
}

#[cfg(feature = "native")]
pub(super) fn go(cx: &mut Cx<'_, '_>, n: usize) {
    let app = &mut *cx.app;
    let went = match n {
        0 if app.source().is_some() || Pictures::read(app).0.halo2() > 0 => app.open_page("games"),
        0 => {
            app.frame.home_extract = true;
            app.open_page("home")
        }
        1 => {
            super::super::home::every_level(app);
            Ok(())
        }
        2 => app.open_page("world"),
        _ => {
            cx.studio.run_command(cx.ui, cx.app, "play", cx.actions);
            Ok(())
        }
    };
    if let Err(why) = went {
        cx.app.error(why);
    }
}

#[cfg(not(feature = "native"))]
pub(super) fn steps(app: &mut App, _pictures: &Pictures) -> ([First; 4], [bool; 4]) {
    use crate::app::shell::Doc;

    let (disc, level) = (app.start.disc.is_some(), app.start.file.is_some());
    let no_level = || (!level).then(|| NO_LEVEL.to_owned());
    let first = [
        First {
            name: "Add your disc",
            said: "An .iso or .xiso of Halo 2. It is read where it is, a few kilobytes at a time, and never changed.".to_owned(),
            act: ("Choose your disc".to_owned(), "Asks for the disc image"),
            off: app.start.reading.is_some().then(|| "Something is being read".to_owned()),
            icon: Icon::Disc,
            level: "",
        },
        First {
            name: "Open a level",
            said: "Pick one on Home. Hold the right button to look round, and `W` `A` `S` `D` to fly.".to_owned(),
            act: ("Home".to_owned(), "Lists the levels of your disc"),
            off: (!disc).then(|| "Add your disc first".to_owned()),
            icon: Icon::Level,
            level: "",
        },
        First {
            name: "Change something",
            said: format!("{CHANGE}."),
            act: ("Show me".to_owned(), "Goes to the level, where anything can be picked and dragged"),
            off: no_level(),
            icon: Icon::Move,
            level: "",
        },
        First {
            name: "Save it",
            said: "`Ctrl+S` or `Cmd+S` keeps your changes in a package in this browser. *File > Save patched copy* downloads the level with them in it.".to_owned(),
            act: ("To the level".to_owned(), "Goes to the level"),
            off: no_level(),
            icon: Icon::Save,
            level: "",
        },
    ];
    let saved = app.opened_package().is_some();
    let changed = saved || app.doc_dirty(Doc::Map);
    (first, [disc, level, changed, saved])
}

#[cfg(not(feature = "native"))]
pub(super) fn go(cx: &mut Cx<'_, '_>, n: usize) {
    let went = match n {
        0 => {
            cx.app.start.ask(crate::web::start::Ask::Disc);
            Ok(())
        }
        1 => cx.app.open_page("home"),
        _ => cx.app.open_page("world"),
    };
    if let Err(why) = went {
        cx.app.error(why);
    }
}
