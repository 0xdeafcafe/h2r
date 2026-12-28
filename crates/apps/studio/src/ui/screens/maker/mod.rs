//! Make (docs/apps/studio/asset-makers.md, "The Make page"). The picture
//! route is either From references or Like another, with a preview before Keep.
//! From code runs a script with a control for each value. The page and
//! `make.*` share the same app jobs.

mod code;
mod keep;
mod like;
mod references;
mod routes;
mod shelf;

use std::path::Path;

use dear_imgui_rs::Key;

use super::model::free;
use crate::app::App;
use crate::app::shell::{LinkPage, Page};
use crate::asset_maker::{Route, View};
use crate::ui::interact;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Len, Pad};
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::label;
use crate::ui::kit::{bar, tabs};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const ABOUT: &str = "about";
const KINDS: &str = "kinds";
const PICTURES: &str = "pictures";
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way { Blank, File, Words, References, Like, Code }

const STARTS: [(Way, &str, &str, &str); 6] = [
    (Way::Blank, "maker-view-0", "Blank", "Open New picture to paint a blank or use a game picture's dimensions"),
    (Way::File, "maker-view-1", "From a file", "Preview a picture before keeping it (3)"),
    (Way::Words, "maker-view-2", "From words", "Describe the picture or material"),
    (Way::References, "maker-view-references", "References", "Choose pictures to guide the next Picture AI draft"),
    (Way::Like, "maker-view-3", "Like another", "Make pictures in the style of a game picture"),
    (Way::Code, "maker-view-4", "From code", "Make a picture or sound with a script (2)"),
];

fn start_choice(ui: &dear_imgui_rs::Ui, selected: Way, width: f32) -> Option<Way> {
    let at = STARTS.iter().position(|(way, ..)| *way == selected).unwrap_or_default();
    let words = STARTS.map(|(_, _, name, does)| (name, does));
    if tabs::switch_width(ui, &words) <= width {
        let ids = STARTS.map(|(_, id, ..)| id);
        return bar::centred(ui, size::field(), || tabs::named(ui, "maker-view", &ids, &words, at)).map(|n| STARTS[n].0);
    }

    let current = words[at].0;
    let shown = format!("Start: {current}");
    let mut picked = None;
    Combo::new("maker-view", Tip::new("Start", "Lists the choices").note(current), &shown, width)
        .list(ui, || {
            for (way, id, name, does) in STARTS {
                if MenuRow::from_label(&label(name, id)).does(does).radio(way == selected).show(ui) {
                    picked = Some(way);
                }
            }
        });
    picked
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Start {
    #[default]
    Picture,
    Other,
}

/// The keys, as `app::shortcuts` names them.
const GO_KEY: &str = "Make them, or run the script";
const KEEP_KEY: &str = "Keep what was made";
const OPEN_KEY: &str = "Open what was made";
const AGAIN_KEY: &str = "Compare again, or have the assistant write it";

fn with_references(app: &App) -> bool {
    app.maker.ui.route == Route::References && app.maker.ui.picture.is_some()
}

pub(in crate::ui) fn takes_references(app: &App) -> bool {
    has_keys(app) && with_references(app)
}

/// Whether the keyboard is the page's.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    app.front_page() == Page::Link(LinkPage::Make)
}

/// A run finished, or a script was edited: run every frame, with the page
/// shut too.
pub(in crate::ui) fn tick(app: &mut App) {
    if app.make_picture_tick() {
        crate::perf::keep_drawing("maker-picture");
    }
    let Some(id) = app.make_code_tick() else { return };
    let Some(run) = app.maker.runs.last().filter(|r| r.script == Path::new(&app.maker.ui.script)) else { return };
    let described = &run.described;
    app.maker.ui.values.retain(|key, value| described.params.iter().any(|p| p.name == *key && p.check(value).is_ok()));
    app.maker.ui.said = Some(Ok(format!("The script changed, so it runs again (run {id})")));
}

/// Opens a file that was made in its own app.
fn open(file: &Path) {
    if let Err(why) = host_shell::files::open(file) {
        crate::ui::toast::push(why);
    }
}

#[derive(Default)]
pub(in crate::ui) struct Maker {
    routes: routes::Routes,
    shelf: shelf::Shelf,
    import: super::picture::import::Import,
    like: like::Like,
    references: references::References,
    code: code::Code,
    game_picture_closed: bool,
}

impl Maker {
    fn start(&mut self, app: &mut App, way: Way, focus: bool) {
        app.maker.ui.said = None;
        match way {
            Way::File => app.maker.ui.route = Route::File,
            Way::Blank => {
                if let Err(why) = app.open_page("new-asset") {
                    app.maker.ui.said = Some(Err(why));
                }
            }
            Way::Words | Way::References => {
                if app.maker.ui.picture.is_some() {
                    app.make_show(View::Like);
                    app.maker.ui.route = Route::References;
                } else if let Err(why) = app.make_picture_open(None, false) {
                    app.maker.ui.said = Some(Err(why));
                    return;
                }
                if focus {
                    self.references.focus(way == Way::References);
                }
            }
            Way::Like => app.make_show(View::Like),
            Way::Code => app.make_show(View::Code),
        }
    }

    fn go(&mut self, cx: &mut Cx<'_, '_>) {
        match cx.app.maker.ui.view {
            View::Like if with_references(cx.app) => self.references.go(cx.app),
            View::Like => self.like.go(cx.app),
            View::Code => code::run(cx.app),
        }
    }

    fn game_picture(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut open = !self.game_picture_closed;
        form::band(ui, "maker-game-picture", "Start with a game picture", "", &mut open);
        self.game_picture_closed = !open;
        if !open {
            return;
        }
        if Row::new("maker-use-game-size", "Use its size and type…")
            .list().icon(Icon::Picture).does("Open New picture to choose a game picture for a blank canvas").show(ui).clicked
        {
            self.start(cx.app, Way::Blank, false);
        }
        if Row::new("maker-match-game-style", "Match its style…")
            .list().icon(Icon::Star).does("Open Like another and choose a game picture to compare").show(ui).clicked
        {
            self.start(cx.app, Way::Like, false);
        }
    }

    fn keep(&mut self, cx: &mut Cx<'_, '_>) {
        match cx.app.maker.ui.view {
            View::Like if with_references(cx.app) => self.references.keep(cx.app),
            View::Like => self.like.keep(cx.app),
            View::Code => self.code.keep(cx.app),
        }
    }

    fn open(&self, app: &App) {
        let file = match app.maker.ui.view {
            View::Like if with_references(app) => self.references.preview(app),
            View::Like => like::sheet(app),
            View::Code => code::output(app),
        };
        if let Some(file) = file {
            open(&file);
        }
    }

    /// The page's own keys, in whichever part has the keyboard.
    fn keys(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !cx.focused {
            return;
        }
        let io = ui.io();
        let pressed = |key| ui.is_key_pressed_with_repeat(key, false);
        let generator = matches!(cx.app.maker.ui.route, Route::Like | Route::Code | Route::References);
        // The prompt keeps plain Return for a new line.
        if with_references(cx.app) && (io.key_super() || io.key_ctrl()) && pressed(Key::Enter)
            && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
        {
            self.go(cx);
            return;
        }
        if !free(ui) || ui.is_any_item_active() {
            return;
        }
        if io.key_super() || io.key_ctrl() {
            if !generator { return; }
            if pressed(Key::Enter) {
                self.go(cx);
            } else if pressed(Key::V) && with_references(cx.app) {
                self.references.paste(cx.app);
            }
            return;
        }
        if io.key_alt() || io.key_shift() {
            return;
        }
        let by = isize::from(ui.is_key_pressed(Key::RightArrow)) - isize::from(ui.is_key_pressed(Key::LeftArrow));
        if pressed(Key::Key1) {
            let picture = if cx.app.maker.ui.picture.is_some() { Way::Words } else { Way::Like };
            self.start(cx.app, picture, false);
        } else if pressed(Key::Key2) {
            cx.app.make_show(View::Code);
        } else if pressed(Key::Key3) {
            self.start(cx.app, Way::File, false);
        } else if !generator {
            return;
        } else if with_references(cx.app) && self.references.keys(cx, by) {
            return;
        } else if by != 0 && cx.app.maker.ui.route == Route::Like {
            self.like.step(cx.app, by);
        } else if pressed(Key::K) {
            self.keep(cx);
        } else if pressed(Key::O) {
            self.open(cx.app);
        } else if pressed(Key::R) {
            match cx.app.maker.ui.view {
                View::Like if with_references(cx.app) => {}
                View::Like => self.like.compare_again(cx.app),
                View::Code => code::have_written(cx.app),
            }
        }
    }
}

/// How the last thing asked went, over the page.
fn says(cx: &Cx<'_, '_>, column: &mut layout::Column<'_>) {
    let Some(said) = &cx.app.maker.ui.said else { return };
    let (level, words) = match said {
        Ok(words) => (Level::Done, words),
        Err(why) => (Level::Error, why),
    };
    column.inset(Pad::sides(space::edge(), space::icon()), |inset| {
        inset.put(|width| feedback::explain(cx.ui, level, words, width));
    });
}

impl Screen for Maker {
    fn kept_as(&self, app: &App) -> &'static str {
        if with_references(app) { "picture-ai" } else { self.id() }
    }

    fn id(&self) -> &'static str {
        "maker"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Make)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        self.keys(cx);
        let ui = cx.ui;
        layout::column_wide(ui, cx.room[0], |column| {
            if !with_references(cx.app) {
                says(cx, column);
            }
            column.put(|width| {
                let room = [width, ui.content_region_avail()[1].min(cx.room[1]).max(1.0)];
                let whole = std::mem::replace(&mut cx.room, room);
                match cx.app.maker.ui.route {
                    Route::File => {
                        self.import.draw(cx);
                    }
                    Route::Other => self.routes.choices(cx),
                    Route::References => self.references.draw(cx, room),
                    Route::Like => self.like.draw(cx, room),
                    Route::Code => self.code.draw(cx, room),
                }
                cx.room = whole;
            });
        });
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        if with_references(app) {
            return vec![Pane::new(ABOUT, "Picture AI", Icon::Picture, Place::Right).size(size::RIGHT.0 + 2.0 * space::EDGE)];
        }
        let mut panes = vec![Pane::new(KINDS, "Make", Icon::List, Place::Left).size(size::LEFT.0 + size::TOOL)];
        if app.maker.ui.route != Route::Other {
            panes.push(Pane::new(ABOUT, "Properties", Icon::Settings, Place::Right).size(size::RIGHT.0));
        }
        if app.maker.ui.route == Route::File {
            let package = app.staged_package();
            if app.package_set().listed.iter().any(|entry| entry.id == package && entry.dir.is_some()) {
                panes.push(Pane::new(PICTURES, "Pictures", Icon::Picture, Place::Foot).size(size::MAKE_PACKAGE_STRIP));
            }
        }
        panes
    }

    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        (id == PICTURES).then(|| format!("Pictures in {}", shelf::package_name(app)))
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some(KINDS),
            Place::Right => Some(ABOUT),
            Place::Foot => Some(PICTURES),
            _ => None,
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.keys(cx);
        if id == KINDS {
            if let Some(start) = self.routes.list(cx) {
                cx.app.maker.ui.said = None;
                cx.app.maker.ui.route = match start {
                    Start::Picture => Route::File,
                    Start::Other => Route::Other,
                };
            }
            return;
        }
        if id == PICTURES {
            if cx.app.maker.ui.route == Route::File {
                self.shelf.draw(cx);
            }
            return;
        }
        match cx.app.maker.ui.route {
            Route::File => {
                if !self.import.rows(cx) && cx.app.new_asset.staged.is_some() {
                    self.game_picture(cx);
                }
            }
            Route::Other => {}
            Route::References => self.references.rows(cx),
            Route::Like => self.like.rows(cx),
            Route::Code => self.code.rows(cx),
        }
    }

    fn bars(&self, app: &App) -> Bars {
        Bars { tools: app.maker.ui.route != Route::Other, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let selected = match cx.app.maker.ui.route {
            Route::File => Way::File,
            Route::References => Way::Words,
            Route::Like => Way::Like,
            Route::Code => Way::Code,
            Route::Other => return,
        };
        let toolbar = Area::here(ui, cx.room).pad(Pad::sides(space::icon(), 0.0));
        if cx.app.maker.ui.route == Route::File {
            let width = cx.room[0];
            let zoom = super::picture::import::ZOOM_WIDTH;
            let segments = toolbar.columns(&[Len::REST, Len::Is(zoom)], space::word());
            let show_zoom = cx.app.new_asset.staged.is_some() && segments[0].width() >= size::COMBO_MIN;
            let mut picked = None;
            bar::tools(ui, "maker-file-tools", width, if show_zoom { zoom } else { 0.0 }, |end, _| match end {
                bar::End::Left => {
                    let room = if show_zoom { segments[0].width() } else { toolbar.width() };
                    picked = start_choice(ui, selected, room.max(1.0));
                }
                bar::End::Right if show_zoom => self.import.tools(cx),
                bar::End::Right => {}
            });
            if let Some(n) = picked {
                self.start(cx.app, n, true);
            }
            return;
        }
        if with_references(cx.app) {
            // The preview mode belongs to the picture. Keep the other ways to
            // start within reach without a second row of competing tabs.
            let width = cx.room[0];
            let menu = size::FORM_LABEL_W.min(toolbar.width().max(1.0));
            let mut picked = None;
            bar::tools(ui, "maker-preview-tools", width, menu, |end, _| match end {
                bar::End::Left => self.references.tools(cx),
                bar::End::Right => {
                    picked = start_choice(ui, selected, menu);
                }
            });
            if let Some(n) = picked {
                self.start(cx.app, n, true);
            }
            return;
        }
        let row = Area::here(ui, [cx.room[0], size::TOOL]);
        let sides = row.columns(&[Len::at_least(size::COMBO_MIN), Len::Is(size::LEFT.0)], 0.0);
        let width = sides[0].width().max(1.0);
        if let Some(n) = start_choice(ui, selected, width) {
            self.start(cx.app, n, true);
        }
        bar::gap(ui);
        match cx.app.maker.ui.route {
            Route::Like => self.like.tools(cx),
            Route::Code => code::tools(cx),
            _ => {}
        }
    }

    fn status(&self, app: &App) -> Status {
        match app.maker.ui.route {
            Route::File => return Status {
                hint: if app.new_asset.staged.is_some() {
                    "Drop a picture on the preview to change the source. K keeps the picture and opens it."
                } else {
                    "Choose Blank to paint, or From words to describe a picture."
                }.into(),
                cells: app.new_asset.staged.as_ref().map_or_else(Vec::new, |_| {
                    let form = &app.new_asset.form;
                    let kinds = crate::app::new_asset::KINDS;
                    let label = kinds[form.kind.min(kinds.len() - 1)].label.to_lowercase();
                    let package = self::shelf::package_name(app);
                    vec![
                        Cell { id: "kind", words: format!("New {label}"), does: "How the new picture will be used", acts: false },
                        Cell { id: "package", words: package, does: "The package that will hold it", acts: false },
                    ]
                }),
            },
            Route::Other => return Status { hint: "Choose how to begin.".into(), cells: Vec::new() },
            _ => {}
        }
        let (hint, words) = match app.maker.ui.view {
            View::Like if with_references(app) => return self.references.status(app),
            View::Like => ("Left and Right pick one, K keeps it. The game's own picture is measured, never sent", like::state(app)),
            View::Code => ("Cmd+Enter runs the script, K keeps what it made", code::state(app)),
        };
        let does = "How the last ones that were asked for are doing";
        Status { hint: hint.into(), cells: vec![Cell { id: "state", words, does, acts: false }] }
    }
}

#[cfg(test)]
mod tests;
