//! The level picker the toolbar's Open tool opens, and the peek card over a
//! place the editor has been (docs/apps/studio/frame.md, "The chain").

use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{self, Button, ButtonKind, Tool};
use crate::ui::kit::form::layout;
use crate::ui::kit::layout::{self as containers, Len, Stick};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::words;
use dear_imgui_rs::{MouseButton, Ui, WindowFlags};

use crate::app::App;
use crate::app::graph::Address;
use crate::app::frame;
use crate::app::level_catalog::{Entry, OpenWith, Tab, What};
use super::kit::{self, dialog::{Dialog, Foot, PreviewPane}, icon::Icon, menu::MenuRow, row::Row, tips::Tip};
use super::open_parts;
use crate::ui::kit::tips;
use super::map_list::MapListUi;
use crate::viewport::Gpu;
use crate::theme;

/// The picker's width, points: four cards and a scrollbar.
fn picker_width() -> f32 {
    use crate::ui::kit::tokens::{size, space};
    4.0 * size::LEVEL_CARD + 3.0 * space::LEVEL_CARD_GAP
        + 2.0 * crate::ui::kit::tokens::density::space().window_padding[0] + theme::look_number("theme.SCROLLBAR_W", theme::SCROLLBAR_W) + 4.0
}


/// The Open dialog keeps the selected game and list between frames.
#[derive(Default)]
pub struct LevelPicker {
    /// The path typed in the empty state's source setup: kept until the
    /// source opens.
    source: String,
    /// Why the typed or chosen source did not open, said under the path.
    source_error: Option<String>,
    opening_source: bool,
    query: String,
    tab: Option<String>,
    page: usize,
    request: Option<usize>,
    side: Option<f32>,
    package: bool,
}

impl LevelPicker {
    pub(super) fn ask(&mut self, page: usize) { self.request = Some(page); }
}

pub(super) fn maps_popup(ui: &Ui, app: &mut App, state: &mut LevelPicker, pictures: &mut MapListUi, gpu: &mut Gpu<'_>) {
    let levels = app.dialogs.take_want("scenarios");
    let packages = app.dialogs.take_want("open-package");
    if levels == Some(true) { state.ask(app.dialogs.open_tab.take().unwrap_or(0)); }
    if packages == Some(true) { state.ask(2); }
    let ask = state.request.take();
    if let Some(page) = ask {
        state.page = page;
        state.package = page == 2;
        state.query = app.dialogs.open_query.take().unwrap_or_default();
        state.source_error = None;
    }
    let id = super::OPEN_DIALOG;
    let mut want = ask.is_some() || (ui.is_popup_open(id) && levels != Some(false) && packages != Some(false));
    let mut picked = None;
    if let Some(path) = app.dialogs.open_path.take() {
        state.page = 4;
        state.source = path.to_string_lossy().into_owned();
        state.source_error = source_problem(&path);
    }
    if state.opening_source {
        if let Some(opened) = app.take_source_outcome() {
            state.opening_source = false;
            if settle_source(state,opened) { want = false; }
        } else if app.pending().is_some() || app.opening_source().is_none() {
            state.opening_source = false;
            want = false;
        }
    }
    if !want && !ui.is_popup_open(id) {
        app.dialogs.show("open-package",false);
        app.dialogs.show("scenarios",false);
        return;
    }
    let recent = app.recent_levels();
    let mut reveal = None;
    Dialog::new(id).preview().show(ui,&mut want,|d| {
        if state.page == 4 {
            if let Some(progress) = app.opening_source() {
                d.body(|| {
                    d.note(format!("Opening {}", progress.label));
                    d.progress(Some(progress.step as f32 / progress.of as f32), progress.stage);
                });
                let stop = Button::new("here-source-cancel", "Stop", crate::app::activity::CANCEL_SOURCE);
                return match d.background(Some(stop)) {
                    Some(Foot::Other) => {
                        app.cancel_source_open();
                        false
                    }
                    picked => picked.is_some(),
                };
            }
            let mut back = false;
            d.body(|| {
                if d.input("Path","here-source-path",Tip::new("Path","A disc image, map or maps folder"),
                    "Choose or drop a file",&mut state.source,None) {
                    state.source_error = None;
                }
                if let Some(why) = &state.source_error {
                    d.form("", |_| d.error(&crate::plain::shown(why)));
                }
                back = d.form("", |width| source_buttons(ui, state, width));
                if let Some(folder) = app.content_folder() {
                    d.form("Disc folder", |width| {
                        let path = folder.display().to_string();
                        let tip = Tip::new("Disc folder", &path);
                        kit::field::Shown::new("here-disc-folder", tip, &words::fit_middle(ui, &path, width), width).show(ui);
                    });
                }
            });
            if back { state.page = 0; d.select(0); }
            let off = if state.opening_source { Some("A file is opening") } else { state.source.trim().is_empty().then_some("Choose a file or folder first") };
            return match d.action("here-source","Open",false,off) {
                Some(true) => {
                    let path = std::path::PathBuf::from(state.source.trim());
                    state.source_error = source_problem(&path);
                    if state.source_error.is_none() {
                        app.dispatch(crate::app::Action::OpenSource(path));
                        if let Some(ok) = app.take_source_outcome() { return settle_source(state,ok); }
                        state.opening_source = app.opening_source().is_some() && app.pending().is_none();
                        return !state.opening_source;
                    }
                    false
                }
                other => other.is_some(),
            };
        }
        let mut action = None;
        let mut reason = None;
        let mut browse = false;
        let mut close_level = false;
        d.body(|| {
            let mut reset = d.search("here-search","Find a level, tag or package",&mut state.query);
            let query = state.query.trim().to_lowercase();
            let catalog = app.level_catalog("");
            let games: Vec<_> = catalog.tabs.iter().filter(|t| t.key != crate::app::level_catalog::CONTENT).collect();
            // Asked for again, it starts on the game in use, not on the one
            // looked through last time.
            if ask.is_some() { state.tab = None; }
            let mut game = games.iter().position(|t| state.tab.as_deref() == Some(t.key.as_str())).unwrap_or_else(|| {
                let last = crate::app::tags_side::resolve(&recent, &catalog);
                starts_on(&games, last.first().map(|shown| shown.entry.id.as_str()))
            });
            let controls = open_controls(ui, d.width(), app, &games, state.page, game);
            if let Some(page) = controls.page {
                state.page = page;
                reset = true;
            }
            if let Some(i) = controls.game {
                game = i;
                state.tab = Some(games[i].key.clone());
                reset = true;
            }
            browse = controls.browse;
            close_level = controls.close_level;
            let mut rows = Vec::new();
            match state.page {
                0 => if let Some(tab) = games.get(game) {
                    for group in &tab.groups {
                        rows.extend(group.entries.iter().map(|e| Choice::level(e,&group.label)));
                    }
                    // A source brought in whole follows the levels.
                    rows.sort_by_key(|r| matches!(r.action, Some(Pick::Import(_))));
                },
                1 => {
                    let doc = app.shown_tags();
                    for t in doc.tags() {
                        if !query.is_empty() && !t.name.to_lowercase().contains(&query) && !t.group_label().to_lowercase().contains(&query) { continue; }
                        let title = t.name.rsplit(['\\','/']).next().unwrap_or(&t.name);
                        rows.push(Choice {
                            id:format!("open-tag-{}",t.id.0), title:title.replace('_'," "),
                            note:crate::fields::row::kind_words(doc,t.group), detail:t.name.clone(),
                            icon:kit::icon::tag(t.group), picture:None, location:None,
                            action:Some(Pick::Tag(format!("tag:{}:{}",tags::defs::fourcc_text(t.group),t.name),app.browsing().map(str::to_owned))), off:None,
                        });
                    }
                }
                2 => {
                    let summaries = app.package_summaries();
                    for (id,name) in app.local_packages() {
                        let mut row = Choice::package(&id,&name,true);
                        if let Some(package) = summaries.iter().find(|p| p.id == id) {
                            row.title = package.name.clone();
                            row.detail = package.line();
                        }
                        rows.push(row);
                    }
                    if app.session.is_open() {
                        for p in app.session.packages() {
                            rows.push(Choice::package(p.dir_name(),&p.manifest.display_name(),false));
                        }
                    }
                    for e in catalog.tabs.iter().flat_map(|t|&t.groups).flat_map(|g|&g.entries) {
                        if matches!(e.what,What::Package(_)) { rows.push(Choice::level(e,"Level package")); }
                    }
                }
                _ => for item in crate::app::tags_side::resolve(&recent,&catalog) {
                    rows.push(Choice::level(item.entry,&item.entry.line));
                },
            }
            if state.page != 1 && !query.is_empty() {
                rows.retain(|r| r.says(&query));
            }
            let initial = if state.page == 0 && query.is_empty() { first_level(&rows) } else { 0 };
            reset |= ask.is_some();
            if reset { d.select(initial); }
            let mut at = d.cursor(rows.len(), initial);
            if let Some(pick) = crate::paint_probe::pose::pick(false, rows.iter().map(|r| (r.id.as_str(), r.title.as_str()))) {
                reset |= at != pick;
                at = pick;
            }
            let (one, many) = [("level","levels"), ("tag","tags"), ("package","packages"), ("recent level","recent levels")][state.page];
            d.note(frame::plural(rows.iter().filter(|r| !matches!(r.action, Some(Pick::Import(_)))).count(), one, many));
            let mut accept = false;
            let others = if state.page == 0 && rows.is_empty() { elsewhere(&games, game, &query) } else { Vec::new() };
            let mut other = None;
            d.split_preview(["##open-list","open-divider","##open-detail"],&mut state.side,|pane,room| match pane {
                PreviewPane::Choices => {
                    if rows.is_empty() {
                        if others.is_empty() {
                            words::wrapped(ui,if state.page == 1 && app.shown_tags().tags().is_empty() { "Open a level to see its tags" }
                            else if query.is_empty() { "Nothing here yet. Browse for a file or choose another list." } else { "No matches in this list" });
                        } else {
                            words::wrapped(ui, &format!("No matches in {}", games[game].label));
                        }
                        for (i, n) in &others {
                            let label = format!("Show {n} in {}", games[*i].label);
                            if Button::new(&format!("open-elsewhere-{}", games[*i].key), &label, "Looks for the same words in this game").show(ui) {
                                other = Some(*i);
                            }
                        }
                    }
                    open_parts::choices(ui, rows.len(), at, room[1], reset, |i| {
                        let r = &rows[i];
                        let pic = r.texture(pictures, gpu);
                        let hit = Row::new(&r.id, &r.title).list().selected(i == at, true).note(&r.note)
                            .photo(pic).icon(r.icon).does(r.off.as_deref().unwrap_or(&r.detail))
                            .pick_picture(ui);
                        if hit.clicked || hit.opened { at = i; accept = hit.opened; }
                        if let Some(_menu) = kit::menu::context(ui, &r.id, &hit.at) {
                            at = i;
                            accept |= MenuRow::new("open-row","Open").does("Opens this item").off(r.off.as_deref()).show(ui);
                            if let Some(path) = &r.location && MenuRow::new("open-location","Show location").does("Shows the source on this computer").show(ui) {
                                reveal = Some(path.clone());
                            }
                        }
                    });
                }
                PreviewPane::Detail => if let Some(r) = rows.get(at) {
                    let picture = r.texture(pictures,gpu);
                    let shot = kit::card::Shot { id:"open-preview",tip:Tip::new(&r.title,"Opens the selection"),note:"",picture,icon:r.icon,off:r.off.as_deref() };
                    let description = (r.off.is_none() && r.detail != r.note && r.detail != r.title)
                        .then(|| crate::plain::shown(&r.detail));
                    accept |= open_parts::detail(ui, room[0], shot, &r.note, description.as_deref()).clicked;
                },
            });
            if let Some(i) = other { state.tab = Some(games[i].key.clone()); }
            d.select(at);
            if let Some(r) = rows.get(at) { action = r.action.clone(); reason = r.off.clone(); }
            if accept { picked = action.clone(); }
        });
        if close_level { picked = Some(Pick::Content); }
        if browse { state.page = 4; }
        let off = reason.as_deref().or_else(|| action.is_none().then_some("Choose an item first"));
        let verb = match action.as_ref() {
            Some(Pick::Import(_)) => "Import",
            Some(Pick::ImportOpen(..)) => "Import and open",
            _ => "Open",
        };
        let answer = d.action("open-selection",verb,false,off);
        if answer == Some(true) { picked = action; }
        answer.is_some() || picked.is_some()
    });
    if let Some(path) = reveal { app.dispatch(crate::app::Action::RevealPath(path)); }
    app.dialogs.show("open-package", want && state.package);
    app.dialogs.show("scenarios", want && !state.package);
    if picked.is_some() { app.leave_home(); }
    match picked {
        Some(Pick::Local(id)) => app.dispatch(crate::app::Action::OpenAsset { asset:format!("package:{id}"), map:None }),
        Some(Pick::Scenario(id)) => app.dispatch(crate::app::Action::OpenPackage(id)),
        Some(Pick::Tag(asset,map)) => app.dispatch(crate::app::Action::OpenAsset { asset,map }),
        Some(Pick::Content) => {
            app.dispatch(crate::app::Action::CloseDoc(crate::app::Doc::Map));
            app.frame.chain.restore(None);
        }
        // The open level again: back to its scenario.
        Some(Pick::Back) => {
            let first = app.scenario_link();
            app.frame.chain.restore(first);
        }
        Some(Pick::Package(key)) => {
            app.frame.chain.restore(None);
            app.dispatch(crate::app::Action::OpenPackageEntry(key));
        }
        Some(Pick::Level(open)) => {
            app.frame.chain.restore(None);
            app.dispatch(open.action());
        }
        Some(Pick::Import(id)) => app.dispatch(crate::app::Action::InstallContent(id)),
        // The level opens when its source's import ends (`App::poll_content`).
        Some(Pick::ImportOpen(id, open)) => match app.content_install(&id) {
            Ok(_) => app.open_after_install(open),
            Err(e) => app.error(format!("install: {e}")),
        },
        Some(Pick::Scene(_)) | None => {}
    }
}

fn source_buttons(ui: &Ui, state: &mut LevelPicker, width: f32) -> bool {
    use crate::ui::file_dialog::FileDialog;

    let buttons = [
        Button::new("here-source-choose", "Choose disc or map", "Selects a file on this computer"),
        Button::new("here-source-folder", "Choose folder", "Selects a folder of maps"),
        Button::new("here-back", "Back", "Returns to the level list"),
    ];
    let sizes = buttons.map(|button| [button.natural(ui), size::button()]);
    let mut picked = None;
    containers::flow(ui, width, [space::edge(); 2], &sizes, |index, area| {
        if buttons[index].width(area.width()).show(ui) {
            picked = Some(index);
        }
    });
    let source = match picked {
        Some(0) => FileDialog::new().set_title("Open a disc image or map")
            .add_filter("Disc image or map", &["iso", "xiso", "map"]).pick_file(),
        Some(1) => FileDialog::new().set_title("Open a folder of maps").pick_folder(),
        Some(2) => return true,
        _ => None,
    };
    if let Some(path) = source {
        state.source = path.to_string_lossy().into_owned();
        state.source_error = None;
    }
    false
}

#[derive(Default)]
struct OpenControls {
    page: Option<usize>,
    game: Option<usize>,
    browse: bool,
    close_level: bool,
}

fn open_controls(ui: &Ui, width: f32, app: &App, games: &[&Tab<'_>], page: usize, game: usize) -> OpenControls {
    let can_close = app.session.is_open() || app.loaded_halo1().is_some();
    let has_menu = can_close || !games.is_empty();
    let labels: Vec<_> = games.iter().map(|tab| tab.label.as_str()).collect();
    let browse_tip = "Chooses a disc, map or folder on this computer";
    let browse_button = Button::new("open-browse", "Browse", browse_tip);
    let options = [Len::Is(size::TOOL), Len::Is(size::OPEN_GAME)];
    let browse = [Len::Is(browse_button.natural(ui))];
    // The games are the levels' alone: with no such field the menu stands at
    // the end of the row.
    let extras = match (has_menu, page == 0 && !games.is_empty()) {
        (false, _) => &browse[..],
        (true, false) => &options[..1],
        (true, true) => &options[..],
    };
    let mut controls = OpenControls::default();
    let picked = open_parts::filters(
        ui, width, page,
        &["Levels in a game", "Tags in the open level", "Local and level packages", "Recently opened levels"],
        extras,
        |index, cell, active| match index {
            0 if !has_menu => {
                let face = cell.stick(Stick::Left, [cell.width(), size::button()]);
                controls.browse = face.draw(ui, |area| browse_button.width(area.width()).show(ui)).unwrap_or_default();
            }
            0 => {
                let open = Tool::new("open-more", Icon::More, "More", "Shows other ways to open or close a source")
                    .side(cell.width()).show(ui);
                button::fly_out(ui, "open-more", open, || {
                    controls.browse = MenuRow::from_label("Browse###open-browse").icon(Icon::FolderOpen).does(browse_tip).show(ui);
                    if active == 0 && can_close {
                        controls.close_level = MenuRow::from_label("Close level###here-repository").does("Returns to Content").show(ui);
                    }
                });
            }
            _ if active == 0 => {
                let field = cell.stick(Stick::Left, [cell.width(), size::dialog_control()]);
                controls.game = field.draw(ui, |area| {
                    let tip = Tip::new("Game", "Lists levels for this game");
                    kit::field::Combo::new("here-tabs", tip, labels[game], area.width()).icon(Icon::Disc).choose(ui, &labels, game)
                }).flatten();
            }
            _ => {}
        },
    );
    controls.page = picked;
    controls
}

struct Choice {
    id:String, title:String, note:String, detail:String, icon:Icon, action:Option<Pick>,
    picture:Option<std::sync::Arc<crate::app::map_pack::Picture>>, off:Option<String>, location:Option<String>,
}

/// The game whose levels Open starts on: that of the open level, else of
/// `last`, the entry of the level opened last, else Halo 2.
fn starts_on(games: &[&Tab<'_>], last: Option<&str>) -> usize {
    let has = |test: &dyn Fn(&Entry<'_>) -> bool| games.iter().position(|t| t.groups.iter().flat_map(|g| &g.entries).any(test));
    has(&|e| e.current)
        .or_else(|| last.and_then(|id| has(&|e| e.id == id)))
        .or_else(|| games.iter().position(|t| t.key == level_sources::host::GAME))
        .unwrap_or(0)
}

/// The other games with a level `query` finds, and how many each has: what
/// Open says when the game shown has none.
fn elsewhere(games: &[&Tab<'_>], shown: usize, query: &str) -> Vec<(usize, usize)> {
    if query.is_empty() {
        return Vec::new();
    }
    let found = |t: &Tab<'_>| {
        let levels = t.groups.iter().flat_map(|g| g.entries.iter().map(move |e| Choice::level(e, &g.label)));
        levels.filter(|r| !matches!(r.action, Some(Pick::Import(_))) && r.says(query)).count()
    };
    games.iter().enumerate().filter(|(i, _)| *i != shown).map(|(i, t)| (i, found(t))).filter(|(_, n)| *n > 0).collect()
}

/// The row in front: the current level, else the first that can open.
fn first_level(rows: &[Choice]) -> usize {
    rows.iter().position(|r| matches!(r.action, Some(Pick::Back)))
        .or_else(|| rows.iter().position(|r| matches!(r.action, Some(Pick::Level(_) | Pick::ImportOpen(..)))))
        .unwrap_or_default()
}

impl Choice {
    /// It has `query` (lower case) in its words.
    fn says(&self, query: &str) -> bool {
        [&self.title, &self.note, &self.detail, &self.id].iter().any(|s| s.to_lowercase().contains(query))
    }
    fn level(e: &Entry<'_>, note:&str) -> Self {
        let off = match &e.what { What::Locked(why) => Some(why.clone()), What::Unsupported(why) => Some(why.to_string()), _ => None };
        let open = match &e.what { What::Open(w) | What::ImportOpen {open:w,..} => Some(w), _ => None };
        let location = match open {
            Some(OpenWith::Content { path,.. } | OpenWith::Evolved {path,..}) => Some(path.to_string_lossy().into_owned()),
            _ => None,
        };
        let detail = e.card.map(|c|&c.description).filter(|s| !s.is_empty()).cloned()
            .or_else(||e.tooltip()).unwrap_or_else(||e.line.clone());
        Self { id:e.id.clone(),title:e.title.clone(),note:note.to_owned(),detail,
            icon:if matches!(e.what,What::Package(_)) { Icon::Package } else { Icon::Level },
            action:entry_pick(e,false),picture:e.picture.cloned(),off,location }
    }
    fn package(id:&str,title:&str,local:bool) -> Self {
        let prefix = if local { "open-local-package" } else { "open-package" };
        Self { id:format!("{prefix}-{id}"),title:if title.is_empty() { id } else { title }.to_owned(),
            note:if local { "Local" } else { "Level" }.into(),detail:id.to_owned(),icon:Icon::Package,
            action:Some(if local { Pick::Local(id.into()) } else { Pick::Scenario(id.into()) }),
            picture:None,off:None,location:None }
    }
    fn texture(&self, pictures:&mut MapListUi,gpu:&mut Gpu<'_>) -> Option<kit::card::Shown> {
        let p = self.picture.as_ref()?;
        Some((pictures.picture(gpu,&format!("level-picker-{}",self.id),p)?,[p.width,p.height]))
    }
}

/// The popup `id` at `at`, sized as the picker is, with `body` in it. The
/// pick `body` returns, when it returns one.
fn popup_at(ui: &Ui, id: &str, at: [f32; 2], body: impl FnOnce() -> Option<Pick>) -> Option<Pick> {
    if !ui.is_popup_open(id) {
        return None;
    }
    let h = ui.main_viewport().work_size()[1] * 0.8;
    let width = picker_width();
    crate::ui::kit::popup_anchor::next_popup_size([width, 0.0], [width, h.max(240.0)]);
    crate::ui::kit::popup_anchor::next_popup_at(at, ui);
    let style = crate::ui::kit::popup_anchor::style(ui);
    let popup = crate::ui::kit::popup_anchor::begin_placed(ui, id);
    drop(style);
    let _popup = popup?;
    body()
}

/// The popup the VR page's scene picker opens (`ui::screens::vr`).
pub(super) const SCENE_POPUP: &str = "##vr-scene-picker";

/// The VR scene picker is restricted to playable levels in the host game.
/// Returns `Some(Some(stem))` when a level is picked, `Some(None)` for the content
/// stage. It opens at `at`, under the scene button.
pub(super) fn scene_popup(
    ui: &Ui,
    app: &App,
    state: &mut LevelPicker,
    pictures: &mut MapListUi,
    gpu: &mut Gpu<'_>,
    at: [f32; 2],
    chosen: Option<&str>,
) -> Option<Option<String>> {
    let picked = popup_at(ui, SCENE_POPUP, at, || picker_body(ui, app, state, pictures, gpu, chosen));
    match picked {
        Some(Pick::Scene(stem)) => Some(Some(stem)),
        Some(Pick::Content) => Some(None),
        _ => None,
    }
}

/// What the picker asks for.
#[derive(Clone)]
enum Pick {
    Content,
    Back,
    Level(OpenWith),
    /// A source to import, by its id (`Action::InstallContent`).
    Import(String),
    /// A level of a source to import: the import, then the level.
    ImportOpen(String, OpenWith),
    /// A package under `<data>/maps`, by its key.
    Package(String),
    Local(String),
    Scenario(String),
    Tag(String,Option<String>),
    /// A level's file stem, in the scene use.
    Scene(String),
}

/// Why `path` cannot be a source, before it is opened: nothing there, or a
/// file that is not a disc image or a map. A folder is for the open to
/// read (`App::open_source`).
fn source_problem(path: &std::path::Path) -> Option<String> {
    if !path.exists() {
        return Some(format!("File not found: {}", path.display()));
    }
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    if path.is_file() && !matches!(ext.as_deref(), Some("iso" | "xiso" | "map")) {
        return Some(format!(
            "{} is not a disc image or a map (.iso, .xiso or .map)",
            path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
        ));
    }
    None
}

/// What the picker does with a source's open: it closes once the source is
/// open, and otherwise keeps the path and says why under it.
fn settle_source(state: &mut LevelPicker, opened: Result<(), String>) -> bool {
    match opened {
        Ok(()) => {
            state.source.clear();
            state.source_error = None;
            true
        }
        Err(why) => {
            state.source_error = Some(why);
            false
        }
    }
}

/// The picker's search, tabs and cards in the open popup.
fn picker_body(ui: &Ui, app: &App, state: &mut LevelPicker, pictures: &mut MapListUi, gpu: &mut Gpu<'_>, chosen: Option<&str>) -> Option<Pick> {
    let mut pick = None;
    let full = ui.content_region_avail()[0];
    if ui.is_window_appearing() { ui.set_keyboard_focus_here(); }
    let mut list = None;
    let width = bar::action_width(ui, "Content stage", ButtonKind::Ghost);
    bar::ends(ui, full, width, |end| match end {
        End::Left => bar::action_group(ui, |row| {
            row.item(220.0, |ui| crate::ui::kit::field::Search::new("here-search", "Search levels", 220.0).show(ui, &mut state.query, &mut false));
            let entered = ui.is_item_deactivated() && ui.is_key_pressed(dear_imgui_rs::Key::Enter);
            let query = state.query.trim().to_lowercase();
            list = Some((query.is_empty(), app.level_catalog(&query), entered));
        }),
        End::Right => {
            if tips::told(ui, crate::ui::kit::button::ghost(ui, "Content stage", "vr-scene-stage"), "Shows a flat stage with just the content") {
                pick = Some(Pick::Content);
            }
        }
    });
    let (empty, catalog, entered) = list?;
    let Some(tab) = catalog.tabs.iter().find(|t| t.key == level_sources::host::GAME) else {
        ui.dummy([0.0, 8.0]);
        if empty {
            crate::ui::kit::feedback::empty_state(ui, theme::icon::DISC, "No levels yet", "Open a disc image, a map or a folder of maps, or put them in the disc folder");
        } else {
            crate::ui::kit::feedback::empty_state(ui, theme::icon::SEARCH, "No level matches", "Try another name or file name");
        }
        return pick;
    };
    let width = ui.content_region_avail()[0];
    let _spacing = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([crate::ui::kit::tokens::space::LEVEL_CARD_GAP, crate::ui::kit::tokens::space::LEVEL_CARD_GAP]));
    let mut first = None;
    for group in &tab.groups {
        // A scene is a level: a source to import is not one.
        // The menu and shared maps are no place to test either.
        let entries: Vec<&Entry<'_>> = group
            .entries
            .iter()
            .filter(|e| (matches!(e.what, What::Open(_)) && e.mode != level_sources::Mode::Shared))
            .collect();
        if entries.is_empty() {
            continue;
        }
        crate::ui::kit::menu::rich::menu_group(ui, &group.label, width);
        bar::action_group(ui, |row| {
            for e in entries {
                let current = chosen.is_some_and(|c| c.eq_ignore_ascii_case(&e.stem));
                let width = crate::ui::kit::tokens::size::LEVEL_CARD;
                if let Some(p) = row.item(width, |ui| card(ui, &tab.key, e, current, pictures, gpu)) {
                    pick = Some(p);
                }
                if first.is_none() {
                    first = entry_pick(e, true);
                }
            }
        });
    }
    if entered && pick.is_none() {
        pick = first;
    }
    if pick.is_some() {
        ui.close_current_popup();
    }
    pick
}

/// The glyph and tint a level card shows when it has no picture.
pub(super) fn entry_glyph(e: &Entry<'_>) -> (&'static str, [f32; 4]) {
    match &e.what {
        What::Import { .. } | What::ImportOpen { .. } => (theme::icon::PLUS, theme::ACCENT),
        What::Package(_) => (theme::icon::PACKAGE, theme::level_tint(false, false)),
        What::Unsupported(_) | What::Locked(_) => (theme::icon::DISC, theme::level_tint(false, false)),
        What::Open(_) => match e.mode {
            level_sources::Mode::Campaign => (theme::icon::MAP, theme::level_tint(true, false)),
            level_sources::Mode::Multiplayer => (theme::icon::SWORDS, theme::level_tint(false, true)),
            level_sources::Mode::Shared => (theme::icon::LAYERS, theme::level_tint(false, false)),
        },
    }
}

/// What a click on `e` asks for.
fn entry_pick(e: &Entry<'_>, scene: bool) -> Option<Pick> {
    if scene {
        return matches!(e.what, What::Open(_)).then(|| Pick::Scene(e.stem.clone()));
    }
    match &e.what {
        What::Open(_) if e.current => Some(Pick::Back),
        What::Open(open) => Some(Pick::Level(open.clone())),
        What::Import { id, .. } => Some(Pick::Import(id.clone())),
        What::ImportOpen { id, open } => Some(Pick::ImportOpen(id.clone(), open.clone())),
        What::Package(key) => Some(Pick::Package(key.clone())),
        What::Locked(_) | What::Unsupported(_) => None,
    }
}

/// One card of the grid, in tab `game` (its game key); what a click on it
/// asks for. A level with no picture draws its poster, the placeholder
/// every surface shares (`crate::ui::kit::card::poster::poster_of`).
fn card(ui: &Ui, game: &str, e: &Entry<'_>, current: bool, pictures: &mut MapListUi, gpu: &mut Gpu<'_>) -> Option<Pick> {
    let picture = e.picture.and_then(|pic| {
        let texture = pictures.picture(gpu, &format!("level-picker-{}", e.id), pic)?;
        Some((texture, crop(pic.width, pic.height)))
    });
    let (glyph, tint) = entry_glyph(e);
    let why = match &e.what {
        What::Locked(why) => Some(why.as_str()),
        What::Unsupported(why) => Some(*why),
        _ => None,
    };
    let _off = crate::ui::kit::touch::disabled::off(ui, why);
    // A source card (import it, or why not) keeps its glyph.
    let level = !matches!(e.what, What::Import { .. } | What::Unsupported(_));
    let look = crate::ui::kit::card::level::MapCardLook {
        picture: picture.map(|(t, (uv0, uv1))| (t, uv0, uv1)),
        poster: level.then(|| crate::ui::kit::card::poster::poster_of(game, e.mode)),
        glyph: (glyph, tint),
        title: &e.title,
        line: &e.line,
        current,
    };
    let clicked = crate::ui::kit::card::level::map_card(ui, &format!("{}###{}", e.title, e.id), &look);
    if let Some(tip) = e.tooltip() {
        tips::says(ui, crate::ui::kit::tips::tooltip(&tip));
    }
    if clicked { entry_pick(e, true) } else { None }
}

/// The UVs that crop a `w` by `h` picture to the card's thumbnail,
/// centred.
pub(super) fn crop(w: u32, h: u32) -> ([f32; 2], [f32; 2]) {
    let want = (crate::ui::kit::tokens::size::LEVEL_CARD - 8.0) / (crate::ui::kit::tokens::size::LEVEL_PICTURE - 4.0);
    let have = w.max(1) as f32 / h.max(1) as f32;
    if have > want {
        let keep = want / have;
        ([(1.0 - keep) * 0.5, 0.0], [(1.0 + keep) * 0.5, 1.0])
    } else {
        let keep = have / want;
        ([0.0, (1.0 - keep) * 0.5], [1.0, (1.0 + keep) * 0.5])
    }
}

/// The card of Space on a non-tag chip or row, beside the pointer:
/// the type's glyph and the name, the path, then its facts as two columns.
/// It reads the node and moves nothing; Space or Esc closes it, and so do
/// any click and the pointer reaching another row (`frame::peek_stays`).
pub(super) fn peek_card(ui: &Ui, app: &mut App) {
    let Some(address) = app.frame.peek.clone() else {
        return;
    };
    if matches!(address, Address::Tag { .. }) {
        return; // Tag previews use the shared media card.
    }
    let clicked = [MouseButton::Left, MouseButton::Right, MouseButton::Middle].into_iter().any(|b| ui.is_mouse_clicked(b));
    if !frame::peek_stays(&address, app.frame.hovered_before.as_ref(), clicked) {
        app.frame.peek = None;
        return;
    }
    let index = app.index().ok();
    let here = app.loaded_map().map(str::to_owned);
    let package = app.edit_target();
    let scope = frame::scope_for(&app.frame.chain, here.as_deref(), None);
    let peek = frame::peek(&address, index.as_deref(), &scope, package.as_deref(), here.as_deref());
    let flags = WindowFlags::NO_DECORATION
        | WindowFlags::ALWAYS_AUTO_RESIZE
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_FOCUS_ON_APPEARING
        | WindowFlags::NO_NAV_FOCUS;
    // Beside the pointer where Space was pressed (the row or chip peeked),
    // opening away from the nearer edges; under the bar's left end when
    // the pointer is not on the window.
    let main = crate::ui::kit::anchored::Host::main(ui);
    let at = app.frame.peek_at.unwrap_or_else(|| ui.io().mouse_pos());
    let inside = (0..2).all(|i| at[i].is_finite() && at[i] >= main.pos[i] && at[i] <= main.pos[i] + main.size[i]);
    let (host, anchor, offset) = if inside {
        use crate::ui::kit::anchored::Anchor as A;
        let anchor = match frame::peek_corner(at, main.pos, main.size) {
            (false, false) => A::TopLeft,
            (true, false) => A::TopRight,
            (false, true) => A::BottomLeft,
            (true, true) => A::BottomRight,
        };
        (crate::ui::kit::anchored::Host::point(at), anchor, [16.0, 16.0])
    } else {
        (main, crate::ui::kit::anchored::Anchor::TopLeft, [10.0, super::shell::chrome::height() + 6.0])
    };
    crate::ui::kit::anchored::anchored_window(ui, "##studio-peek", host, anchor, offset, flags)
        .build(|| {
            crate::ui::kit::icon::lead(ui, theme::type_glyph::address(&address));
            words::body(ui, frame::peek_title(&peek));
            if let Some(path) = peek["path"].as_str() {
                words::muted(ui, path);
            }
            let rows = frame::peek_rows(&peek);
            let labels: Vec<_> = rows.iter().map(|(label, _)| (*label, "")).collect();
            let column = layout::field_column(ui, &labels);
            for (label, value) in &rows {
                layout::fact_row(ui, label, "", value, column, None);
            }
            ui.separator();
            words::muted(ui, "Space or Esc closes");
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_and_export_layout_audit() {
        use crate::app::map_cards_tests::Temp;
        use crate::headless::{Headless, ONE_CONTEXT};
        use crate::script::{Button, Step};
        use crate::theme::Theme;

        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let temp = Temp::new("open-export-layout");
        let path = temp.0.join("example.map");
        std::fs::write(&path, scenario_edit::fixture::fixture_retail()).unwrap();
        for theme in [Theme::Dark, Theme::Light] {
            let _shot = theme::photograph(theme);
            let Ok(mut h) = Headless::new([1000.0, 800.0], 1.0) else { return };
            let mut app = App::new();
            app.set_data_root(temp.0.join("data"));
            app.dispatch(crate::app::Action::OpenSource(path.clone()));
            let click = |name: &str| Step::Click(name.into(), Button::Left);
            let audit = |h: &mut Headless, app: &mut App, target: &str| {
                for width in [1000.0, 1440.0] {
                    let size = [width, 800.0];
                    h.resize(size);
                    for _ in 0..4 {
                        h.frame(app, 1.0 / 60.0).unwrap();
                        kit::audit::forms().assert_aligned();
                    }
                    h.scene.find(target).unwrap();
                    if target == "##open-more" {
                        let choices: Vec<_> = h.scene.items.iter()
                            .filter(|item| item.window.contains("##open-list") && item.label.contains("###") && !item.label.contains("##open-list"))
                            .collect();
                        for choice in &choices {
                            assert_eq!(choice.rect[3] - choice.rect[1], 36.0, "{}", choice.label);
                        }
                        for pair in choices.windows(2) {
                            assert_eq!(pair[0].rect[3], pair[1].rect[1], "the clipper and pictures share one pitch");
                        }
                    }
                    let issues = crate::layout_check::check(&h.scene.items, &h.scene.windows, size)
                        .into_iter().chain(crate::layout_check::check_items(&h.scene.items, &h.scene.windows))
                        .filter(|f| ["###open-", "###here-", "##here-source-", "###export-target-", "###xbox-"]
                            .iter().any(|id| f.item.contains(*id)))
                        .collect::<Vec<_>>();
                    assert!(issues.is_empty(), "{theme:?} {width} {target}: {issues:?}");
                }
            };
            for id in ["open-package", "scenarios"] {
                assert!(app.dialog_set(id, true, &serde_json::Value::Null, true).is_ok());
                audit(&mut h, &mut app, "##open-more");
                if id == "scenarios" {
                    h.step(&mut app, &click("##open-more")).unwrap();
                    h.step(&mut app, &click("###open-browse")).unwrap();
                    audit(&mut h, &mut app, "##here-source-path");
                    assert!(kit::audit::forms().rows.iter().any(|r| r.1 == "Path"));
                    h.step(&mut app, &click("###here-source-cancel")).unwrap();
                } else {
                    h.step(&mut app, &click("###open-selection-cancel")).unwrap();
                }
            }
            app.ask_game_export();
            audit(&mut h, &mut app, "###export-target-0");
            h.step(&mut app, &click("###export-target-1")).unwrap();
            app.wait_xbox();
            audit(&mut h, &mut app, "###xbox-problems");
        }
    }

    #[test]
    fn open_previews_the_current_level_ahead_of_the_source() {
        let mut rows = Vec::new();
        for action in [Pick::Import("disc".into()), Pick::Level(OpenWith::Select("level".into())), Pick::Back] {
            let mut row = Choice::package("id", "title", false);
            row.action = Some(action);
            rows.push(row);
        }
        assert_eq!(first_level(&rows), 2);
        assert_eq!(first_level(&rows[..2]), 1);
        assert_eq!(first_level(&rows[..1]), 0);
        assert_eq!(first_level(&[]), 0);
    }

    #[test]
    fn open_starts_on_the_game_in_use_and_else_on_halo_2() {
        use crate::app::level_catalog::Group;
        let entry = |id: &str, current| Entry {
            id: id.into(), title: id.into(), stem: id.into(), line: String::new(), mode: level_sources::Mode::Multiplayer,
            what: What::Open(OpenWith::Select(id.into())), current, card: None, picture: None, package_dir: None,
            tip: None, edition: String::new(), rank: 0, also: Vec::new(),
        };
        let tab = |key: &str, entries| Tab { key: key.into(), label: key.into(), groups: vec![Group { label: String::new(), entries }] };
        let tabs = |open| [tab("halo1", vec![entry("a10", false)]), tab("halo2", vec![entry("lockout", false)]), tab("halo3", vec![entry("guardian", open)])];
        let on = |open, last| starts_on(&tabs(open).iter().collect::<Vec<_>>(), last);
        assert_eq!(on(false, None), 1, "Halo 2 with none");
        assert_eq!(on(false, Some("a10")), 0, "the last");
        assert_eq!(on(false, Some("gone")), 1);
        assert_eq!(on(true, Some("a10")), 2, "the open level's");
        assert_eq!(starts_on(&[], None), 0);
    }

    #[test]
    fn open_says_which_other_game_has_the_level_looked_for() {
        use crate::app::level_catalog::Group;
        let entry = |id: &str| Entry {
            id: id.into(), title: id.into(), stem: id.into(), line: String::new(), mode: level_sources::Mode::Multiplayer,
            what: What::Open(OpenWith::Select(id.into())), current: false, card: None, picture: None, package_dir: None,
            tip: None, edition: String::new(), rank: 0, also: Vec::new(),
        };
        let tab = |key: &str, ids: &[&str]| Tab {
            key: key.into(), label: key.into(),
            groups: vec![Group { label: String::new(), entries: ids.iter().map(|id| entry(id)).collect() }],
        };
        let tabs = [tab("halo1", &["a10"]), tab("halo2", &["lockout", "midship"]), tab("halo3", &["guardian"])];
        let games: Vec<_> = tabs.iter().collect();
        assert_eq!(elsewhere(&games, 0, "lock"), [(1, 1)], "Lockout is under Halo 2");
        assert_eq!(elsewhere(&games, 1, "lock"), [], "the game shown is not another one");
        assert_eq!(elsewhere(&games, 1, "nothing"), []);
        assert_eq!(elsewhere(&games, 0, ""), [], "nothing was looked for");
    }

    #[test]
    fn a_source_path_is_checked_before_it_opens() {
        let t = crate::app::map_cards_tests::Temp::new("source-problem");
        let missing = t.0.join("missing.map");
        assert_eq!(source_problem(&missing), Some(format!("File not found: {}", missing.display())));
        let text = t.0.join("notes.txt");
        std::fs::write(&text, "x").unwrap();
        assert!(source_problem(&text).is_some_and(|why| why.starts_with("notes.txt is not a disc image")));
        let map = t.0.join("Invented.MAP");
        std::fs::write(&map, "x").unwrap();
        assert_eq!(source_problem(&map), None, "the open reads it");
        assert_eq!(source_problem(&t.0), None, "a folder of maps");
    }

    #[test]
    fn a_source_that_does_not_open_keeps_the_picker_and_its_path() {
        let mut state = LevelPicker { source: "/discs/halo2.iso".into(), ..LevelPicker::default() };
        assert!(!settle_source(&mut state, Err("not an Xbox image".into())));
        assert_eq!(state.source, "/discs/halo2.iso");
        assert_eq!(state.source_error.as_deref(), Some("not an Xbox image"));
        assert!(settle_source(&mut state, Ok(())));
        assert!(state.source.is_empty() && state.source_error.is_none());
    }

    #[test]
    fn the_picker_learns_why_a_source_did_not_open() {
        let t = crate::app::map_cards_tests::Temp::new("source-outcome");
        let map = t.0.join("broken.map");
        std::fs::write(&map, "not a map").unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(crate::app::Action::OpenSource(map));
        assert!(matches!(app.take_source_outcome(), Some(Err(_))));
        assert_eq!(app.take_source_outcome(), None, "taken once");
    }
}
