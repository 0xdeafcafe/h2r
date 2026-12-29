//! Games in the browser (docs/apps/studio/design/games.md, "In the
//! browser"): the Halo 2 disc or folder that is open and its levels, and the
//! discs of Halo and Halo 3, whose levels are converted once into this
//! browser's storage (docs/apps/studio-web/web-editor.md, "Halo and Halo 3").

use std::collections::BTreeSet;

use dear_imgui_rs::Ui;

use super::home::{Maps, busy, reading};
use crate::app::App;
use crate::app::dates::size_line;
use crate::app::frame::plural;
use crate::app::imports_titles::Group;
use crate::app::shell::{LinkPage, Page};
use crate::app::shortcuts::Command;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, open_web};
use crate::ui::kit::feedback::{self, Level as Meant};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Column, Dock, Edge, Len, Pad};
use crate::ui::kit::row::Row;
use crate::ui::kit::start::{self, INSET};
use crate::ui::kit::things::{self, Banner, Columns, Dot, Thing};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::screens::parts::buttons;
use crate::ui::shell::{Bars, Cx, Pane, Place, Screen, Status};
use crate::web::others::{Game, Level, Others, State};
use crate::web::start::Ask;

/// Where ick for the computer is, and how it is built.
const GET: &str = "https://github.com/0xdeafcafe/h2r";
const DISC: (&str, &str) = ("Open a disc\u{2026}", "Picks a disc image of Halo 2: an .iso or .xiso");
const FOLDER: (&str, &str) = ("Open a folder\u{2026}", "Picks a folder with the game's maps in it");
const OTHERS: (&str, &str) = ("Find Halo and Halo 3\u{2026}", "Picks a folder, and adds the discs of Halo and Halo 3 and the loose maps of Halo that are in it");
/// Why nothing converts without Halo 2.
const NO_HALO2: &str = "Open your Halo 2 disc first: a converted level uses what is on it";
const WAIT: &str = "Something else is being done with the levels";

const STAYS: [&str; 3] = [
    "It is read where it is, a few kilobytes at a time. Nothing is uploaded.",
    "The browser asks again for the disc each time you come back. Your packages stay.",
    "Converted levels are kept in this browser's own storage, and the game here has them too.",
];

/// What is done here, and what only ick for the computer does.
const HERE: [(bool, &str); 4] =
    [(true, "Open and change every Halo 2 level"), (true, "Convert levels of Halo and Halo 3"), (true, "Save a changed copy of the level"), (false, "Play it")];

#[derive(Default)]
pub(in crate::ui::screens) struct Games {
    maps: Maps,
    others: Converts,
}

/// The discs of the other games, and the levels of the one that is picked.
#[derive(Default)]
struct Converts {
    /// Whose levels are listed; with none, the first game that has any.
    picked: Option<Game>,
    /// The levels to convert, by their files' names.
    ticked: BTreeSet<String>,
    /// What was said last and put away.
    heard: String,
}

/// "10 campaign, 13 multiplayer".
fn holds(levels: &[Level<'_>]) -> String {
    let of = |group| levels.iter().filter(|l| l.group == group).count();
    let mut words = Vec::new();
    for (group, one) in [(Group::Campaign, "campaign"), (Group::Multiplayer, "multiplayer"), (Group::Other, "other")] {
        if of(group) > 0 {
            words.push(format!("{} {one}", of(group)));
        }
    }
    words.join(", ")
}

/// How the disc of a game stands.
fn standing(others: &Others, game: Game, levels: &[Level<'_>]) -> (Dot, String) {
    let open = levels.iter().filter(|l| l.path.is_some()).count();
    let source = others.source(game);
    if let Some(job) = others.converting(game) {
        return (Dot::Busy, format!("Converting, {} of {} done", job.done, job.of));
    }
    match source {
        Some(s) if !s.why.is_empty() => (Dot::Bad, format!("Not read: {}", s.why)),
        Some(s) if !s.source.is_empty() && s.levels.is_none() => (Dot::Busy, "Reading what is on it".into()),
        _ if open > 0 => (Dot::Good, format!("{} open", plural(open, "level", "levels"))),
        Some(s) if !s.source.is_empty() => (Dot::Waits, "Nothing converted yet".into()),
        Some(s) if !s.remembered.is_empty() => (Dot::Waits, "The browser asks for it again".into()),
        _ => (Dot::Waits, "No disc is added".into()),
    }
}

/// How a level stands: a word in its colour, and more for its tooltip.
fn says(level: &Level<'_>) -> (String, [f32; 4], String) {
    match level.state {
        State::Opens { without: 0, .. } => ("Opens".into(), t::OK, "Press its icon at the right, or press Return, to open it".into()),
        State::Opens { without, why } => {
            (format!("Opens, {without} left out"), t::OK, format!("{} did not convert. The first: {why}", plural(without, "tag of it", "tags of it")))
        }
        State::Now => ("Now".into(), t::ACCENT, "It is being converted".into()),
        State::Waits => ("Not converted".into(), t::DIM, "Tick it, then press Convert".into()),
        State::Failed(why) => ("Failed".into(), t::ERROR, format!("It did not convert: {why}")),
    }
}

impl Converts {
    /// The levels a press of Convert is for: those ticked, or with none
    /// ticked those that do not open yet.
    fn wanted(&self, levels: &[Level<'_>]) -> Vec<String> {
        let on_disc = levels.iter().filter(|l| l.bytes > 0);
        let ticked: Vec<String> = on_disc.clone().filter(|l| self.ticked.contains(l.stem)).map(|l| l.stem.to_owned()).collect();
        if ticked.is_empty() { on_disc.filter(|l| l.path.is_none()).map(|l| l.stem.to_owned()).collect() } else { ticked }
    }

    fn draw(&mut self, ui: &Ui, app: &App, column: &mut Column<'_>, focused: bool) -> Option<Ask> {
        let others = &app.start.others;
        let lists = Game::ALL.map(|game| others.levels(game));
        let shown = self.picked.or_else(|| Game::ALL.into_iter().zip(&lists).find(|(_, l)| !l.is_empty()).map(|(game, _)| game));
        let mut ask = self.news(ui, others, column);
        for (game, levels) in Game::ALL.into_iter().zip(&lists) {
            column.put(|w| things::group(ui, game.name(), "Converted once, then opens like the rest", w));
            ask = self.disc(ui, others, column, game, levels, shown == Some(game) && focused).or(ask);
            if shown == Some(game) && !levels.is_empty() {
                ask = self.levels(ui, app, column, game, levels, focused).or(ask);
            }
        }
        ask
    }

    /// The conversion that runs, or how the last one ended.
    fn news(&mut self, ui: &Ui, others: &Others, column: &mut Column<'_>) -> Option<Ask> {
        if let Some((game, job)) = Game::ALL.into_iter().find_map(|game| Some((game, others.converting(game)?))) {
            self.heard.clear();
            let title = others.levels(game).into_iter().find(|l| l.stem.eq_ignore_ascii_case(&job.level)).map(|l| l.title);
            let words = title.map_or_else(|| job.doing.clone(), |title| format!("Converting {title}"));
            let amount = if job.of > 0 { format!("{} of {}", job.done, job.of) } else { String::new() };
            let share = (job.of > 0).then(|| job.done as f32 / job.of as f32);
            let acts = [Button::new("games-convert-stop", "Stop", "Stops after what is done. The levels that are converted stay")];
            let about = "It goes on while you work, as long as this tab is open.";
            let banner = Banner { level: Meant::Info, words: &words, amount: &amount, bar: Some(share), about, note: "", acts: &acts };
            return column.put(|w| banner.show(ui, w)).map(|_| Ask::StopConvert);
        }
        let (said, failed) = others.said().filter(|(said, _)| *said != self.heard)?;
        let acts = [Button::new("games-convert-heard", "Close", "Puts this away")];
        let (level, words) = if failed { (Meant::Warning, "Not everything converted") } else { (Meant::Info, "Converting ended") };
        let banner = Banner { level, words, amount: "", bar: None, about: said, note: "", acts: &acts };
        if column.put(|w| banner.show(ui, w)).is_some() {
            self.heard = said.to_owned();
        }
        None
    }

    fn disc(&mut self, ui: &Ui, others: &Others, column: &mut Column<'_>, game: Game, levels: &[Level<'_>], focused: bool) -> Option<Ask> {
        let source = others.source(game);
        let of = |what: fn(&crate::web::others::Source) -> &String| source.map_or("", |s| what(s).as_str());
        let (file, remembered) = (of(|s| &s.source), of(|s| &s.remembered));
        let none = format!("Your disc of {}", game.name());
        let name = [file, remembered, &none].into_iter().find(|n| !n.is_empty()).unwrap_or_default();
        let (dot, state) = standing(others, game, levels);
        let holds = holds(levels);
        let bytes = source.filter(|s| s.bytes > 0).map_or_else(String::new, |s| size_line(s.bytes));
        let add = format!("Picks a disc image of {}: an .iso or .xiso", game.name());
        let act = if !file.is_empty() {
            ("Take off", "Takes the disc off this list. The levels that were converted from it stay")
        } else if !remembered.is_empty() {
            ("Open", "Lets the browser ask you for the disc again")
        } else {
            ("Add\u{2026}", &add[..])
        };
        let id = format!("games-{}", game.id());
        let row = Thing {
            id: &id,
            icon: Icon::Disc,
            tip: Tip::new(name, if levels.is_empty() { "Its levels are listed once its disc is added" } else { "Lists its levels under it" }),
            place: if file.is_empty() { "" } else { "On this computer" },
            has: &holds,
            dot,
            state: &state,
            size: &bytes,
            act: Some(act),
            off: others.job().map(|_| WAIT),
        };
        let columns = Columns::of(ui, std::slice::from_ref(&row), column.width());
        let hit = column.put(|w| row.show(ui, &columns, w, focused, focused));
        if hit.act {
            return Some(if file.is_empty() { Ask::OtherDisc(game) } else { Ask::ForgetOther(game) });
        }
        if hit.on.clicked && self.picked != Some(game) {
            self.picked = Some(game);
            self.ticked.clear();
        }
        None
    }

    /// The levels of `game`, each with a tick, and what is done with those
    /// that are ticked.
    fn levels(&mut self, ui: &Ui, app: &App, column: &mut Column<'_>, game: Game, levels: &[Level<'_>], focused: bool) -> Option<Ask> {
        let off = if app.start.disc.is_none() { Some(NO_HALO2) } else { app.start.others.job().map(|_| WAIT) };
        let mut ask = None;
        let wanted = self.wanted(levels);
        let on_disc = levels.iter().any(|l| l.bytes > 0);
        if on_disc {
            let words = if wanted.is_empty() { "Convert".to_owned() } else { format!("Convert {}", plural(wanted.len(), "level", "levels")) };
            let does = if self.ticked.is_empty() { "Converts every level of it that does not open yet" } else { "Converts the levels that are ticked, those that open already again" };
            let none = wanted.is_empty().then_some("Every level of it opens. Tick one to convert it again");
            let untick = self.ticked.is_empty().then_some("No level is ticked");
            let acts = [
                Button::new("games-convert", &words, does).tone(Tone::Primary).off(off.or(none)),
                Button::new("games-tick-all", "Tick all", "Ticks every level of it"),
                Button::new("games-tick-none", "Untick all", "Takes every tick away").off(untick),
            ];
            match column.inset(Pad::all(INSET), |inner| buttons(ui, inner, &acts)) {
                Some(0) => ask = Some(Ask::Convert { game, levels: wanted }),
                Some(1) => self.ticked = levels.iter().filter(|l| l.bytes > 0).map(|l| l.stem.to_owned()).collect(),
                Some(_) => self.ticked.clear(),
                None => {}
            }
        }
        let mut group = None;
        for level in levels {
            if group != Some(level.group) {
                group = Some(level.group);
                column.put(|w| start::section_note(ui, level.group.label(), "", w));
            }
            let (word, ink, more) = says(level);
            let does = format!("{more}. Its file is {}.map", level.stem);
            let id = format!("games-{}-{}", game.id(), level.stem);
            let mut row = Row::new(&id, &level.title).list().icon(Icon::Level).state(&word, ink).does(&does);
            if level.bytes > 0 {
                row = row.tick(self.ticked.contains(level.stem));
            }
            if level.path.is_some() {
                row = row.trail(Icon::FolderOpen, "Open", "Opens the level here");
            }
            let hit = column.put(|_| row.selected(false, focused).show(ui));
            if (hit.trail || hit.opened) && busy(app).is_none()
                && let Some(path) = &level.path
            {
                self.ticked.remove(level.stem);
                ask = Some(Ask::Map(path.clone()));
            } else if hit.clicked && level.bytes > 0 && !self.ticked.remove(level.stem) {
                self.ticked.insert(level.stem.to_owned());
            }
        }
        ask
    }
}

impl Games {
    /// The Halo 2 disc that is open.
    fn halo2(&self, cx: &Cx<'_, '_>, column: &mut Column<'_>) {
        let ui = cx.ui;
        let Some(disc) = &cx.app.start.disc else { return };
        let ready = format!("{}, ready", plural(cx.app.listed_levels().len(), "level", "levels"));
        let row = Thing {
            id: "games-disc",
            icon: Icon::Disc,
            tip: Tip::new(&disc.name, "The disc or folder that is open. Its levels are at the foot of the page"),
            place: "On this computer",
            has: "",
            dot: Dot::Good,
            state: &ready,
            size: "",
            act: None,
            off: None,
        };
        let columns = Columns::of(ui, std::slice::from_ref(&row), column.width());
        column.put(|w| things::group(ui, "Halo 2", "Opens as it is, straight from the disc", w));
        column.put(|w| row.show(ui, &columns, w, false, false));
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
                self.halo2(cx, column);
            } else {
                column.band(size::BROWSER_EMPTY, |area| feedback::empty(ui, "games-none", Icon::Disc, "No disc is open",
                    "Choose Open a disc or Open a folder above, or drop it here.", None, area.size()));
            }
            if let Some(ask) = self.others.draw(ui, cx.app, column, focused) {
                cx.app.start.ask(ask);
            }
            self.maps.draw(ui, cx.app, column, focused);
        });
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("here", "In the browser", Icon::Info, Place::Right)]
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        (place == Place::Right).then_some("here")
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let foot = dock.cut(Edge::Bottom, Len::Is(size::PANE_TOOLS));
        dock.rest().scroll(ui, "##games-here", |column| {
            column.put(|w| start::section_note(ui, "Your disc stays here", "", w));
            column.inset(Pad::sides(INSET, space::EDGE), |message| {
                message.gap(space::WORD);
                for words in STAYS {
                    message.put(|width| crate::ui::kit::words::paragraph(ui, words, t::TEXT, width));
                }
            });
            column.put(|w| start::section_note(ui, "Here and in the app", "", w));
            column.inset(Pad::sides(INSET, space::ICON), |facts| {
                for (here, words) in HERE {
                    facts.put(|w| start::fact(ui, if here { Icon::Done } else { Icon::Remove }, words, w));
                }
            });
        });
        foot.draw(ui, |area| bar::pane_tools(ui, area.width(), 0.0, |end| {
            if end == bar::End::Left && bar::centred(ui, size::BUTTON, || {
                Button::new("games-get-app", "Get ick for this computer", "Opens ick and its build instructions").show(ui)
            }) {
                open_web(ui, GET);
            }
        }));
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
            bar::next(ui);
            let adding = cx.app.start.others.job().map(|_| WAIT);
            if bar::centred(ui, size::BUTTON, || Button::new("games-others-find", OTHERS.0, OTHERS.1).off(adding).show(ui)) {
                ask = Some(Ask::OtherFolder);
            }
        });
        if let Some(ask) = ask {
            cx.app.start.ask(ask);
        }
    }

    fn status(&self, app: &App) -> Status {
        let hint =
            if app.start.disc.is_some() { "Pick a level to open it, or tick levels of Halo and Halo 3 to convert them." } else { "Open your Halo 2 disc or its folder, or drop it on the window." };
        Status { hint: hint.to_owned(), cells: Vec::new() }
    }
}
