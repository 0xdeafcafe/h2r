//! Game content (docs/apps/studio/game-setup.md, "Game content"): every
//! game type there is, as cards by where they come from. The list at the
//! left narrows them, and the pane at the right says what the picked one is
//! ([`about`]).

mod about;
mod list;
mod objects;
mod preview;

const COLLECTIONS: [(&str, &str); 2] = [
    ("Objects", "Browse objects and their placements in the level"),
    ("Game types", "Browse rules, presets and their uses in playlists"),
];

use std::collections::BTreeSet;

use dear_imgui_rs::{Key, MouseButton};
use rules::types::Type;

use super::game_type::New;
use crate::app::game_setup::SetupAction;
use crate::app::game_setup::game_content::{Origin, Row, RowAction};
use crate::app::patch_store::package_label;
use crate::app::shell::{Doc, Page};
use crate::app::{Action, App};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::card::{CHOICE, Card};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::{feedback, field, form};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const FIND_W: f32 = 200.0;
/// The least a card is wide, and the room between two.
const CARD_W: f32 = 340.0;
const GAP: f32 = space::WORD;
const OBJECTS_PANE: &str = "objects";
/// The object shelf leaves the preview visible above it.
const OBJECTS_H: f32 = 316.0;

/// The author's own first.
const ORIGINS: [Origin; 3] = [Origin::Package, Origin::BuiltIn, Origin::Example];

#[derive(Default)]
pub(super) struct GameContent {
    objects: objects::Objects,
    new: New,
    about: about::About,
    list: list::List,
    /// The groups folded away, by name.
    shut: BTreeSet<String>,
    /// Bring the picked one's card into view when it is next drawn.
    reveal: bool,
}

fn send(cx: &mut Cx<'_, '_>, action: SetupAction) {
    cx.actions.push(Action::GameSetup(action));
}

fn act(cx: &mut Cx<'_, '_>, row: &Row, act: RowAction) {
    send(cx, SetupAction::ContentOpen { id: row.id.clone(), act });
}

fn origin_words(origin: Origin) -> &'static str {
    match origin {
        Origin::Package => "Yours",
        Origin::BuiltIn => "Built in",
        Origin::Example => "Examples",
    }
}

/// The group a row is in: its package's name, or where the game keeps it.
fn group(row: &Row) -> &str {
    match row.origin {
        Origin::Package => package_label(row.source.trim_start_matches("Package ")),
        other => origin_words(other),
    }
}

/// `rows` by group, the packages' first and each group by name.
fn groups(rows: &[Row]) -> Vec<(String, Vec<&Row>)> {
    let mut out: Vec<(String, Vec<&Row>)> = Vec::new();
    for origin in ORIGINS {
        let mut of: Vec<&Row> = rows.iter().filter(|r| r.origin == origin).collect();
        of.sort_by_cached_key(|r| (group(r).to_lowercase(), r.title.to_lowercase()));
        for row in of {
            match out.last_mut().filter(|(name, _)| name == group(row)) {
                Some((_, rows)) => rows.push(row),
                None => out.push((group(row).to_owned(), vec![row])),
            }
        }
    }
    out
}

fn icon(row: &Row) -> Icon {
    if !row.ok {
        return Icon::Warning;
    }
    match row.kind {
        Some(Type::Slayer) => Icon::Weapon,
        Some(Type::Ctf) => Icon::Flag,
        Some(Type::Assault) => Icon::Target,
        Some(Type::Oddball) => Icon::Skull,
        Some(Type::Koth) => Icon::Spot,
        Some(Type::Juggernaut) => Icon::Star,
        Some(Type::Territories) => Icon::Ground,
        Some(Type::Party) => Icon::Players,
        Some(Type::Firefight) => Icon::Wave,
        Some(Type::Siege) => Icon::Door,
        Some(Type::Incursion) => Icon::Path,
        None => Icon::Script,
    }
}

/// The row picked, wherever the search and the list have left it.
fn picked(app: &mut App) -> Option<Row> {
    let id = app.game_setup.content_selected.clone()?;
    app.game_content_cached().iter().find(|r| r.id == id).cloned()
}

fn count(n: usize) -> String {
    if n == 1 { "1 game type".to_owned() } else { format!("{n} game types") }
}

impl GameContent {
    /// The commands of a row, for its menu.
    fn commands(cx: &mut Cx<'_, '_>, row: &Row) {
        let ui = cx.ui;
        let all = [
            (RowAction::Open, "Open", Icon::Open, "Opens its script"),
            (RowAction::Playtest, "Play", Icon::Play, "Plays it on the open level"),
            (RowAction::MapSetup, "Map setup", Icon::Settings, "What a map has for it"),
            (RowAction::Reveal, "Show the file", Icon::Folder, "Shows its file in its folder"),
        ];
        for (what, words, icon, does) in all.into_iter().filter(|(what, ..)| row.actions.contains(what)) {
            let off = cx.app.game_content_refusal(row, what);
            if MenuRow::new(&format!("content-do-{}", what.word()), words).icon(icon).does(does).off(off.as_deref()).show(ui) {
                act(cx, row, what);
            }
        }
    }

    fn card(&mut self, cx: &mut Cx<'_, '_>, row: &Row, width: f32) {
        let ui = cx.ui;
        let on = cx.app.game_setup.content_selected.as_deref() == Some(row.id.as_str());
        let id = format!("content-row-{}", row.id);
        let wrong = format!("Does not build, {}", row.checks);
        let note = if row.ok { &row.about } else { &wrong };
        let presets = row.presets_text();
        let card = Card { id: &id, tip: Tip::new(&row.title, &row.about).note(&presets), note, picture: None, icon: icon(row), selected: on, off: None };
        let hit = card.choice(ui, width);
        if on && std::mem::take(&mut self.reveal) {
            ui.set_scroll_here_y(0.5);
        }
        if hit.clicked {
            cx.app.game_setup.content_selected = Some(row.id.clone());
        }
        if (hit.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || hit.key(ui, Key::Enter) {
            act(cx, row, RowAction::Open);
        }
        if let Some(_menu) = menu::context(ui, &id, &hit) {
            Self::commands(cx, row);
        }
    }

    fn cards(&mut self, cx: &mut Cx<'_, '_>, rows: &[Row]) {
        let ui = cx.ui;
        for (name, of) in groups(rows) {
            let mut open = !self.shut.contains(&name);
            if form::band(ui, &format!("content-group-{name}"), &name, &of.len().to_string(), &mut open) {
                if open {
                    self.shut.remove(&name)
                } else {
                    self.shut.insert(name)
                };
            }
            if !open {
                continue;
            }
            let [x, y] = ui.cursor_screen_pos();
            let room = ui.content_region_avail()[0] - GAP;
            let across = ((room / (CARD_W + GAP)) as usize).max(1);
            let width = (room / across as f32 - GAP).max(1.0).floor();
            for (n, row) in of.iter().enumerate() {
                let cell = [(n % across) as f32, (n / across) as f32];
                ui.set_cursor_screen_pos([x + GAP + cell[0] * (width + GAP), y + GAP + cell[1] * (CHOICE + GAP)]);
                self.card(cx, row, width);
            }
            end_at(ui, [x, y + GAP + of.len().div_ceil(across) as f32 * (CHOICE + GAP)]);
        }
    }

    /// Why there is no card, and the way on.
    fn nothing(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let origin = cx.app.game_setup.content_origin;
        let query = cx.app.game_setup.content_query.trim().to_owned();
        let elsewhere = cx.app.game_content_cached().iter().any(|r| r.matches(&query));
        if !query.is_empty() {
            let words = format!("Nothing matches \u{201c}{query}\u{201d}");
            let (hint, act) = if elsewhere {
                ("Game types from elsewhere do", ("Show them", "Looks through every game type"))
            } else {
                ("The search looks at names, packages and presets", ("Clear the search", "Shows every game type again"))
            };
            if feedback::empty(ui, "content-no-match", Icon::Search, &words, hint, Some(act), room) {
                match (elsewhere, origin) {
                    (true, Some(_)) => send(cx, SetupAction::ContentOrigin(None)),
                    _ => cx.app.game_setup.content_query.clear(),
                }
            }
        } else if origin == Some(Origin::Package) {
            let hint = "Start one from a blank script, or from one of the game's own";
            let act = ("New game type", "Picks what it starts from");
            if feedback::empty(ui, "content-none-yours", Icon::Script, "You have not made a game type yet", hint, Some(act), room) {
                self.new.open();
            }
        } else {
            let act = ("Show all", "Shows every game type");
            if feedback::empty(ui, "content-none", Icon::Script, "There are none of these", "", Some(act), room) {
                send(cx, SetupAction::ContentOrigin(None));
            }
        }
    }

    fn verbs(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if Tool::new("content-new", Icon::Add, "New game type", "Starts a game type, empty or from one there is").show(ui) {
            self.new.open();
        }
        bar::gap(ui);
        let row = picked(cx.app);
        let tool = |cx: &mut Cx<'_, '_>, what: RowAction, icon: Icon, words: &str, does: &str, key: Bound| {
            let off = match &row {
                Some(row) if row.actions.contains(&what) => cx.app.game_content_refusal(row, what),
                Some(_) if what == RowAction::MapSetup => Some("Only Firefight and Siege need anything of a map".to_owned()),
                Some(_) => Some("It comes with the game".to_owned()),
                None => Some("Pick a game type first".to_owned()),
            };
            if Tool::new(&format!("content-{}", what.word()), icon, words, does).key(key).off(off.as_deref()).show(ui)
                && let Some(row) = &row
            {
                act(cx, row, what);
            }
        };
        tool(cx, RowAction::Open, Icon::Script, "Edit rules", "Opens its script, its presets and what it needs of a map", Bound::Own("Return"));
        bar::next(ui);
        tool(cx, RowAction::Playtest, Icon::Play, "Test this type", "Plays it on the open level", Bound::None);
        bar::next(ui);
        tool(cx, RowAction::MapSetup, Icon::Settings, "Map setup", "What the open map has for it", Bound::None);
        bar::gap(ui);
        #[cfg(feature = "native")]
        {
            tool(cx, RowAction::Reveal, Icon::Folder, "Show the file", "Shows its file in its folder", Bound::None);
            bar::next(ui);
        }
        if Tool::new("content-refresh", Icon::Refresh, "Read them again", "Looks for game types that were added or changed outside Studio").show(ui) {
            send(cx, SetupAction::ContentRefresh);
        }
    }
}

impl Screen for GameContent {
    fn id(&self) -> &'static str {
        "game-content"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Doc(Doc::GameContent)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        use crate::app::shortcuts::{Context, Run};
        crate::ui::interact::offer_keys(cx.ui, Context::GameContent, |_, run| matches!(run, Run::Panel));
        if objects::showing(cx.app) {
            self.objects.refresh(cx);
            return self.objects.document(cx);
        }
        let rows = cx.app.game_content_shown();
        if rows.is_empty() {
            return self.nothing(cx);
        }
        let room = cx.room;
        scroll(cx.ui, "##game-content-cards", room, || self.cards(cx, &rows));
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        if objects::showing(app) {
            return vec![
                Pane::new("types", "Content", Icon::Folder, Place::Left),
                Pane::new("about", "Placements", Icon::Level, Place::Right),
                Pane::new(OBJECTS_PANE, "Objects", Icon::Grid, Place::Foot).size(OBJECTS_H),
            ];
        }
        vec![Pane::new("types", "Game types", Icon::Script, Place::Left), Pane::new("about", "Properties", Icon::Info, Place::Right)]
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some("types"),
            Place::Right => Some("about"),
            Place::Foot => Some(OBJECTS_PANE),
            _ => None,
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if objects::showing(cx.app) {
            self.objects.refresh(cx);
            match id {
                "types" => self.objects.list(cx),
                "about" => self.objects.about(cx),
                OBJECTS_PANE => self.objects.shelf(cx),
                _ => {}
            }
            return;
        }
        match id {
            "types" => self.reveal |= self.list.draw(cx),
            "about" => {
                let row = picked(cx.app);
                // With no card to pick, the page says why.
                if row.is_some() || !cx.app.game_content_shown().is_empty() {
                    self.about.draw(cx, row.as_ref());
                }
            }
            _ => {}
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let show = objects::showing(cx.app);
        if show {
            self.objects.refresh(cx);
            if cx.app.shown_map_name().is_some() {
                self.objects.tools(cx);
                return;
            }
        }
        bar::ends(ui, cx.room[0], if show { 0.0 } else { FIND_W }, |end| match end {
            bar::End::Left => {
                if let Some(i) = crate::ui::kit::tabs::switch(ui, "content-collection", &COLLECTIONS, usize::from(!show)) {
                    cx.app.game_setup.objects.show = Some(i == 0);
                    cx.show_pane("types");
                    cx.show_pane("about");
                }
                bar::gap(ui);
                if !show { self.verbs(cx); }
            }
            bar::End::Right if show => {},
            bar::End::Right => bar::centred(ui, size::SEARCH, || {
                let tip = Tip::new("Find a game type", "Shows only those with these words in their name, package or presets");
                field::search(ui, "content-search", tip, "Find a game type", &mut cx.app.game_setup.content_query, FIND_W);
            }),
        });
        self.new.show(cx);
    }

    fn status(&self, app: &App) -> Status {
        if objects::showing(app) {
            let (places, levels) = self.objects.counts(app);
            let plural = crate::app::frame::plural;
            let cells = if places == 0 { Vec::new() } else {
                vec![
                    Cell { id: "object-places", words: plural(places, "placement", "placements"), does: "Placements of the object in the open level", acts: false },
                    Cell { id: "object-levels", words: plural(levels, "level", "levels"), does: "Levels whose placements are shown", acts: false },
                ]
            };
            return Status { hint: "Drag to turn the model. Double-click a placement to go there.".into(), cells };
        }
        let Some(rows) = &app.game_setup.rows else { return Status::default() };
        let mut cells = vec![Cell { id: "count", words: count(rows.len()), does: "How many game types there are", acts: false }];
        let broken = rows.iter().filter(|r| !r.ok).count();
        if broken > 0 {
            let words = if broken == 1 { "1 does not build".to_owned() } else { format!("{broken} do not build") };
            cells.insert(0, Cell { id: "broken", words, does: "Picks the first one that does not build", acts: true });
        }
        let on = app.game_setup.content_selected.as_ref().and_then(|id| rows.iter().find(|r| r.id == *id));
        let hint = match on {
            Some(row) => format!("Press Return or double click to open {}", row.title),
            None => "Pick a game type to see what it is".to_owned(),
        };
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id != "broken" {
            return;
        }
        let first = cx.app.game_content_cached().iter().find(|r| !r.ok).map(|r| r.id.clone());
        cx.app.game_setup.content_query.clear();
        cx.app.game_setup.content_selected = first;
        send(cx, SetupAction::ContentOrigin(None));
        self.shut.clear();
        self.reveal = true;
        cx.show_pane("about");
    }
}

#[cfg(all(test, feature = "native"))]
mod tests;
