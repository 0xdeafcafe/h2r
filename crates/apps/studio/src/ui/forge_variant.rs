//! The variant has its own dock layout, selection and undo log over the World picture.
mod objects;
mod session;

#[cfg(feature = "native")]
use crate::app::dock;
use crate::app::shell::Page;
use crate::ui::{appears_in::Draft, kit::{bar, feedback, icon::Icon}, screens::world::Variant, shell::{Cell, Cx, Status}};
use crate::ui::kit::layout::{Area, Pad, Stick};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::form;
use crate::ui::kit::tokens::{size, space};
use crate::app::shortcuts::Command;
use crate::ui::kit::tips::{self, Bound};
use std::collections::{BTreeMap, HashMap};

use dear_imgui_rs::Ui;
use forge_doc::Value as FieldValue;

use crate::app::forge_variants::{
    ForgeAction, Open, Origin, Thing, target_text, things, value_from_text, value_text,
};
use crate::app::{Action, App, Doc};

/// A number control edited and not yet let go.
struct Pending {
    key: String,
    target: String,
    field: String,
    like: FieldValue,
}

/// One map's rows of the Open variant dialog: (asset, name, what it is).
type Group = (String, Vec<(String, String, String)>);

/// The window's UI-only state.
#[derive(Default)]
pub struct ForgeVariantUi {
    /// The variant the drafts are of.
    shown: Option<String>,
    /// A text field's box by `<target>/<field>`: the value's text when the
    /// box was filled, and what the box holds. A value changed elsewhere
    /// (an undo, the API) fills the box again.
    drafts: HashMap<String, (String, String)>,
    /// A number field's control by `<target>/<field>`: the numbers when it
    /// was filled, and what it holds.
    numbers: HashMap<String, (Vec<f32>, Vec<f32>)>,
    /// The number control being edited; it sets the field when no control
    /// is held.
    pending: Option<Pending>,
    /// An object tag requested from the selected placement.
    open_tag: Option<forge_doc::TagKey>,
    /// Why the last text was not a value.
    error: Option<String>,
    /// The Open variant dialog's search and the rows it last read, by map.
    query: String,
    placement_query: String,
    bands: HashMap<&'static str, bool>,
    /// The list of **Appears in** opened over an object in every game.
    appears: Draft,
    listed: Option<Vec<Group>>,
}

const OPEN_POPUP: &str = "Open a Forge variant###forge-open-dialog";

fn files(ui: &Ui, open: &Open, actions: &mut Vec<Action>) -> bool {
    bar::action_group(ui, |row| {
        let pick = picker(row, "Open variant", "forge-open");
        tips::says(row.ui(), "Another Forge variant, of this map or any other");
        if picker(row, "Export", "forge-export") {
            let name = format!("{}.{}", open.file, forge::files::variants::VARIANT_EXT);
            #[cfg(feature = "native")]
            let picked = crate::ui::file_dialog::FileDialog::new()
                .set_title("Export the map variant")
                .add_filter("Map variant", &[forge::files::variants::VARIANT_EXT])
                .set_file_name(name)
                .save_file();
            // The browser asks where, or puts it with the downloads.
            #[cfg(not(feature = "native"))]
            let picked = Some(std::path::PathBuf::from(name));
            if let Some(path) = picked {
                actions.push(Action::Forge(ForgeAction::Export(path)));
            }
        }
        tips::says(row.ui(), "Write the variant file to a path of your choice");
        let save = Button::new("forge-save", "Save", "Writes the variant into the package your edits go to")
            .icon(Icon::Save).tone(Tone::Primary).key(Bound::Shell(Command::Save))
            .off((!open.dirty() && open.origin != Origin::Store).then_some("No edits since it was opened or saved"));
        if row.show(save) {
            actions.push(Action::Forge(ForgeAction::Save));
        }
        pick
    })
}

/// A [`crate::ui::kit::button::picker`] in an action row.
fn picker(row: &mut crate::ui::kit::bar::ActionGroup, text: &str, id: &str) -> bool {
    let label = format!("{text}{}", crate::theme::ELLIPSIS);
    let width = crate::ui::kit::bar::action_width(row.ui(), &label, crate::ui::kit::button::ButtonKind::Ghost);
    row.item(width, |ui| crate::ui::kit::button::picker(ui, text, id)) // tip: the caller's
}

/// The Open variant dialog: a searchable list of the variants of every
/// map, a caption a map, a row a variant. It is up while
/// `forge_variants.picker` is (`forge.variant.picker`).
fn picker_dialog(ui: &Ui, app: &mut App, st: &mut ForgeVariantUi, actions: &mut Vec<Action>) {
    let mut want = app.forge_variants.picker;
    if want && !ui.is_popup_open(OPEN_POPUP) {
        st.query.clear();
        st.listed = None;
    }
    crate::ui::kit::dialog::Dialog::new(OPEN_POPUP).lead("Choose a Forge variant to edit.").show(ui, &mut want, |d| {
        use crate::ui::kit::button::{Button, Tone};
        use crate::ui::kit::dialog::Foot;
        let picked = d.body(|| {
            if d.search("forge-open-search", "Search variants", &mut st.query) {
                st.listed = None;
                d.select(0);
            }
            let groups = st.listed.get_or_insert_with(|| {
                let mut by_map: BTreeMap<String, Vec<(String, String, String)>> = BTreeMap::new();
                let rows = app
                    .forge_variant_list(&st.query, 200)
                    .ok()
                    .and_then(|v| v["rows"].as_array().cloned())
                    .unwrap_or_default();
                for r in rows.iter().filter(|r| r["editable"].as_bool().unwrap_or(false)) {
                    let Some(asset) = r["asset"].as_str() else { continue };
                    let what = match (r["package"].as_str(), r["source"].as_str()) {
                        (Some(package), _) => format!("Item of {package}"),
                        (None, Some("saved")) => "Saved in the game".to_owned(),
                        (None, Some(source)) => source.to_owned(),
                        (None, None) => String::new(),
                    };
                    by_map
                        .entry(r["map"].as_str().unwrap_or("").to_owned())
                        .or_default()
                        .push((asset.to_owned(), r["name"].as_str().unwrap_or("").to_owned(), what));
                }
                by_map.into_iter().collect()
            });
            if groups.is_empty() {
                crate::ui::states::empty(ui, "No Forge variant matches");
            }
            let rows = groups.iter().flat_map(|(map, rows)| rows.iter().map(move |row| (map, row))).collect::<Vec<_>>();
            let mut selected = d.selection(rows.len());
            d.list("##forge-open-list", rows.len(), false, || {
                for (i, (map, (asset, name, what))) in rows.iter().enumerate() {
                    let row = crate::ui::kit::row::Row::new(asset, name).note(map).does(what);
                    if d.pick(row, i == selected) {
                        selected = i;
                    }
                }
            });
            d.select(selected);
            rows.get(selected).map(|(_, row)| row.0.clone())
        });
        let open = Button::new("forge-open-ok", "Open", "Opens the selected variant").tone(Tone::Primary).off(picked.is_none().then_some("Choose a variant"));
        let close = Button::new("forge-open-close", "Cancel", "Leaves the open variant as it is");
        match d.buttons(&[(Foot::Does, open), (Foot::Leaves, close)]) {
            Some(Foot::Does) => {
                actions.push(Action::OpenAsset { asset: picked.unwrap(), map: None });
                true
            }
            hit => hit.is_some(),
        }
    });
    app.forge_variants.picker = want;
}

pub(super) fn page(app: &App) -> Option<Variant> {
    (app.front_page() == Page::Doc(Doc::Forge)).then_some(Variant {
        document, tools, strip, pane, status,
    })
}

fn status(app: &App) -> Status {
    let hint = if app.forge_mode_on() {
        "Choose a piece and press a surface. Hold Command to place another. Escape puts it away."
    } else {
        "Open the variant's level and turn on Forge mode to place pieces."
    };
    let mut cells = Vec::new();
    if let Some(map) = app.session.map_name()
        && app.forge_variants.open.as_ref().is_some_and(|open| open.map == map)
    {
        let level = app.name_of_map(map);
        let state = if app.forge_base_dirty() { "edited" } else { "unchanged" };
        cells.push(Cell {
            id: "forge-base-status",
            words: format!("{level} {state}"),
            does: "The open level's edit state. Forge changes belong to the variant",
            acts: false,
        });
    }
    #[cfg(feature = "native")]
    if let Some(fps) = app.picture_fps() {
        cells.push(Cell {
            id: "world-fps",
            words: format!("{fps:.0} fps"),
            does: "How many pictures of the level come in a second. Opens the Profiler",
            acts: true,
        });
    }
    Status { hint: hint.into(), cells }
}

fn tools(cx: &mut Cx<'_, '_>) {
    use crate::app::world_tool::WorldTool;
    use crate::ui::kit::{button::Tool, tabs, tokens::size};
    let ui = cx.ui;
    let Some(open) = &cx.app.forge_variants.open else { return };
    let ready = cx.app.session.map_name() == Some(open.map.as_str());
    let on = cx.app.forge_mode_on();
    #[cfg(feature = "native")]
    let (running, never) = (cx.app.forge_game(), cx.app.pairing.game_never);
    let captured = captured(cx.app);
    let _off = crate::ui::kit::touch::disabled::off(ui, captured);
    let off = (!ready).then_some("Open the variant's level first");
    let selection = usize::from(on);
    bar::tools(ui, "forge-more", cx.room[0], crate::ui::screens::world::VARIANT_LOOKS_WIDTH, |end, _| {
        if end == bar::End::Right {
            crate::ui::screens::world::variant_looks(cx);
            return;
        }
        let select = Tool::new("forge-select", Icon::Select, "Select", "Selects placements in the level picture");
        if select.on(cx.app.world_tool() == WorldTool::Select).show(ui)
            && let Err(why) = cx.app.take_world_tool(WorldTool::Select)
        {
            cx.app.info(why);
        }
        bar::next(ui);
        let tips = ["Return to the level", "Edit the map variant over the level"];
        if let Some(n) = bar::centred(ui, size::field(), || {
            tabs::segmented_all(ui, &["Level", "Forge variant"], &tips, &[None, off], "forge-mode-switch", selection)
        }).filter(|&n| n != selection) {
            cx.actions.push(if n == 0 { Action::LeaveForge } else { Action::OpenForge });
        }
        bar::gap(ui);
        crate::ui::screens::world::variant_snap(cx);
        bar::gap(ui);
        session::placement_tools(cx);
        // Play in the window's own bar plays the variant in the browser.
        #[cfg(feature = "native")]
        {
            bar::gap(ui);
            let why = off.or(never.then_some(crate::play::pair::GAME_NEVER))
                .or(running.then_some("The game is already running in Forge"));
            if Button::new("forge-live-start", "Start in Forge", "Starts this level in Forge with the open variant")
                .beside_field().icon(Icon::Play).off(why).show(ui)
            {
                cx.actions.push(Action::Forge(ForgeAction::Play));
            }
        }
    });
    if captured.is_none() {
        crate::ui::interact::viewport(ui);
    }
}

/// Why the tools rest: the game has the keyboard and the mouse.
fn captured(app: &App) -> Option<&'static str> {
    #[cfg(feature = "native")]
    return app.pairing.input.captured().then_some(crate::ui::game_view::CAPTURED_REASON);
    #[cfg(not(feature = "native"))]
    crate::ui::screens::world::playing(app)
}

fn strip(cx: &mut Cx<'_, '_>) {
    use crate::app::world_tool::WorldTool;
    use crate::ui::kit::button::Tool;

    let ui = cx.ui;
    let captured = captured(cx.app);
    let _off = crate::ui::kit::touch::disabled::off(ui, captured);
    let now = cx.app.world_tool();
    for (tool, icon, name, does) in [
        (WorldTool::Select, Icon::Select, "Select", "Picks a placement"),
        (WorldTool::Move, Icon::Move, "Move", "Moves the picked placement"),
        (WorldTool::Rotate, Icon::Rotate, "Rotate", "Turns the picked placement"),
    ] {
        if Tool::new(tool.id(), icon, name, does).key(Bound::Shell(Command::Take(tool))).on(now == tool).show(ui)
            && let Err(why) = cx.app.take_world_tool(tool)
        {
            cx.app.info(why);
        }
    }
    bar::strip_gap(ui);
    if Tool::new("forge-strip-palette", Icon::Crate, "Forge palette", "Shows the pieces that the variant can place").show(ui) {
        cx.show_pane("forge-palette");
    }
    if Tool::new("forge-strip-level", Icon::Level, "Level", "Leaves Forge and returns to the level").show(ui) {
        cx.actions.push(Action::LeaveForge);
    }
    use agent_proto::forge::Tool as MonitorTool;
    for (kind, id, icon, name, does) in [
        (MonitorTool::Links, "forge-strip-links", Icon::Link, "Links", "Connect placed objects"),
        (MonitorTool::Nav, "forge-strip-nav", Icon::Path, "Nav", "Build and inspect the navigation mesh"),
        (MonitorTool::Ai, "forge-strip-ai", Icon::Encounter, "AI", "Work with AI markers"),
    ] {
        let off = cx.app.forge_tool_off();
        let pressed = Tool::new(id, icon, name, does).off(off).on(cx.app.forge_variants.live.tool == Some(kind)).show(ui);
        #[cfg(feature = "native")]
        if pressed {
            cx.actions.push(Action::Forge(ForgeAction::Tool(kind)));
        }
        #[cfg(not(feature = "native"))]
        let _ = pressed;
    }
    #[cfg(feature = "native")]
    let lit = cx.app.lighting == scenario_edit::native_view::Lighting::Game;
    #[cfg(not(feature = "native"))]
    let lit = cx.app.lit();
    if Tool::new("forge-strip-light", Icon::Light, "Light", "Switches the level lighting").switch(lit).show(ui) {
        cx.actions.push(cx.app.other_light());
    }
    if captured.is_none() {
        crate::ui::interact::viewport(ui);
    }
}

fn document(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Some(asset) = cx.app.forge_variants.open.as_ref().map(crate::app::forge_variants::Open::asset) else { return };
    if cx.studio.forge_variant.shown.as_deref() != Some(asset.as_str()) {
        cx.show_pane("forge-palette");
    }
    let Some(open) = &cx.app.forge_variants.open else { return };
    let st = &mut cx.studio.forge_variant;
    let ready = cx.app.session.map_name() == Some(open.map.as_str());
    if st.shown.as_deref() != Some(asset.as_str()) {
        *st = ForgeVariantUi { shown: Some(asset), ..Default::default() };
        if ready && cx.app.forge_mode_on() && open.selection.is_empty()
            && let Some(key) = &open.selected
            && crate::app::forge_variants::parse_target(key).is_ok()
        {
            cx.actions.extend([Action::Forge(ForgeAction::Select(Some(key.clone()))), Action::FocusSelected]);
        }
    }
    let title = open.doc.title.clone();
    let from = format!("Variant of {}", cx.app.name_of_map(&open.map));
    picker_dialog(ui, cx.app, st, cx.actions);
    let area = Area::here(ui, ui.content_region_avail());
    area.draw(ui, |area| {
        if !ready || !(cx.app.forge_mode_on() || cx.app.forge_game()) {
            let hint = if ready { "Choose Forge variant to see the edits over this level." }
                else { "Open the matching level to see the variant here." };
            feedback::empty(ui, "forge-empty", Icon::Crate, "Map variant", hint, None, area.size());
            return;
        }
        #[cfg(feature = "native")]
        {
            let ([x, y], _) = area.corners();
            let [w, h] = area.size();
            cx.app.frame.dock_seen.push((dock::Panel::World, dock::Area::new(x, y, w, h)));
            cx.studio.play.prepare_world(cx.app);
            let shown = cx.studio.take_world_picture(cx.app);
            cx.studio.draw_world_picture(ui, cx.app, cx.gpu, shown, cx.actions);
        }
        #[cfg(not(feature = "native"))]
        if !crate::ui::screens::world::variant_level(cx) {
            return;
        }
        variant_caption(ui, area, &title, &from);
    });
}

fn variant_caption(ui: &Ui, area: Area, title: &str, from: &str) {
    let inner = area.pad(Pad::all(space::edge()));
    let caption = inner.stick(Stick::BottomLeft, [inner.width(), size::TOOL]);
    if caption.is_empty() || caption.height() < size::TOOL {
        return;
    }
    let ([x, _], [_, bottom]) = caption.corners();
    bar::facts(ui, [x, bottom], caption.width(), title, from);
}

fn pane(id: &str, cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    Area::here(ui, cx.room).scroll(ui, "##forge-pane", |column| match id {
        "forge-palette" => {
            column.put(|_| cx.studio.forge_palette.inline(ui, cx.app, cx.gpu, &mut cx.studio.map_list));
            if let Some(open) = &cx.app.forge_variants.open {
                column.put(|_| session::budget(ui, cx.app, open, &mut cx.studio.forge_variant));
            }
        }
        "forge-variant" => {
            let degrees = cx.studio.viewport.snap.angle_step;
            let state = &mut cx.studio.forge_variant;
            column.put(|_| {
                if band(ui, state, "forge-tools", "Tools", "", true) {
                    session::tools(ui, cx.app, cx.actions);
                }
                objects::draw(ui, cx.app, state, cx.actions, degrees);
                variant_files(ui, cx.app, state, cx.actions);
                #[cfg(feature = "native")]
                session::live(ui, cx.app, state, cx.actions);
            });
        }
        _ => {}
    });
}

fn band(ui: &Ui, state: &mut ForgeVariantUi, id: &'static str, name: &str, note: &str, default: bool) -> bool {
    let on = state.bands.entry(id).or_insert(default);
    form::band(ui, id, name, note, on);
    *on
}

fn variant_files(ui: &Ui, app: &mut App, state: &mut ForgeVariantUi, actions: &mut Vec<Action>) {
    if !band(ui, state, "forge-files", "Variant", "", true) {
        return;
    }
    let Some(open) = &app.forge_variants.open else { return };
    let package = open.package().map(|p| p.to_string()).unwrap_or_else(|| if cfg!(feature = "native") { "Saved in the game" } else { "In no package yet" }.into());
    let detail = if open.doc.author.is_empty() { package } else { format!("{package} · by {}", open.doc.author) };
    let width = ui.content_region_avail()[0];
    match forge_doc::play_form(&open.doc).check_variant() {
        Ok(()) => {
            feedback::message(ui, feedback::Level::Done, "Ready to save and export", width);
            tips::says(ui, &detail);
        }
        Err(e) => {
            feedback::message(ui, feedback::Level::Error, "Fix the variant before saving or exporting", width);
            tips::says(ui, tips::tooltip(&e.to_string()));
        }
    }
    if files(ui, open, actions) {
        app.forge_variants.picker = true;
    }
}
