//! The variant has its own dock layout, selection and undo log over the World picture.
mod objects;
mod session;

use crate::app::{dock, shell::Page};
use crate::ui::{kit::{bar, feedback, icon::Icon}, screens::world::Variant, shell::{Cx, Status}};
use crate::ui::kit::layout::{Area, Pad, Stick};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::words;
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
    /// Why the last text was not a value.
    error: Option<String>,
    /// The Open variant dialog's search and the rows it last read, by map.
    query: String,
    placement_query: String,
    listed: Option<Vec<Group>>,
}

const OPEN_POPUP: &str = "Open a Forge variant###forge-open-dialog";

fn files(ui: &Ui, open: &Open, actions: &mut Vec<Action>) -> bool {
    crate::ui::kit::bar::action_group(ui, |row| {
        if row.action_off("Save", "forge-save", (!open.dirty() && open.origin != Origin::Store).then_some("No edits since it was opened or saved")) {
            actions.push(Action::Forge(ForgeAction::Save));
        }
        tips::says_key(row.ui(), "Writes the variant into the package your edits go to", Bound::Shell(Command::Save));
        let pick = picker(row, "Open variant", "forge-open");
        tips::says(row.ui(), "Another Forge variant, of this map or any other");
        if picker(row, "Export", "forge-export") {
            let name = format!("{}.{}", open.file, forge::files::variants::VARIANT_EXT);
            let picked = crate::ui::file_dialog::FileDialog::new()
                .set_title("Export the map variant")
                .add_filter("Map variant", &[forge::files::variants::VARIANT_EXT])
                .set_file_name(name)
                .save_file();
            if let Some(path) = picked {
                actions.push(Action::Forge(ForgeAction::Export(path)));
            }
        }
        tips::says(row.ui(), "Write the variant file to a path of your choice");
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
        document, tools, pane, status,
    })
}

fn status(app: &App) -> Status {
    let hint = if app.forge_mode_on() {
        "Choose a piece and press a surface. Hold Command to place another. Escape puts it away."
    } else {
        "Open the variant's level and turn on Forge mode to place pieces."
    };
    Status { hint: hint.into(), cells: Vec::new() }
}

fn tools(cx: &mut Cx<'_, '_>) {
    use crate::ui::kit::{button::{Button, Tool}, tabs, tokens::size};
    let ui = cx.ui;
    let Some(open) = &cx.app.forge_variants.open else { return };
    let ready = cx.app.session.map_name() == Some(open.map.as_str());
    let on = cx.app.forge_mode_on();
    let running = cx.app.forge_game();
    let never = cx.app.pairing.game_never;
    let off = (!ready).then_some("Open the variant's level first");
    let selection = usize::from(on);
    bar::tools(ui, "forge-more", cx.room[0], 0.0, |end, _| {
        if end != bar::End::Left {
            return;
        }
        let tips = ["Return to the level", "Edit the map variant over the level"];
        if let Some(n) = bar::centred(ui, size::field(), || {
            tabs::segmented_all(ui, &["Level", "Forge variant"], &tips, &[None, off], "forge-mode-switch", selection)
        }).filter(|&n| n != selection) {
            cx.actions.push(if n == 0 { Action::LeaveForge } else { Action::OpenForge });
        }
        bar::gap(ui);
        if running {
            if Tool::new("forge-live-refresh", Icon::Refresh, "Refresh placements", "Reads the game's placements and object pool again").show(ui) {
                cx.actions.push(Action::Forge(ForgeAction::Refresh));
            }
        } else {
            let why = off.or(never.then_some(crate::play::pair::GAME_NEVER));
            if Button::new("forge-live-start", "Start in Forge", "Starts this level in Forge with the open variant")
                .beside_field().icon(Icon::Play).off(why).show(ui)
            {
                cx.actions.push(Action::Forge(ForgeAction::Play));
            }
        }
        bar::gap(ui);
        crate::ui::screens::world::variant_looks(cx);
    });
}

fn document(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Some(open) = &cx.app.forge_variants.open else { return };
    let st = &mut cx.studio.forge_variant;
    let asset = open.asset();
    if st.shown.as_deref() != Some(asset.as_str()) {
        *st = ForgeVariantUi { shown: Some(asset), ..Default::default() };
    }
    let ready = cx.app.session.map_name() == Some(open.map.as_str());
    let title = open.doc.title.clone();
    let from = format!("Variant of {}", open.map);
    picker_dialog(ui, cx.app, st, cx.actions);
    let area = Area::here(ui, ui.content_region_avail());
    area.draw(ui, |area| {
        if !ready || !(cx.app.forge_mode_on() || cx.app.forge_game()) {
            let hint = if ready { "Choose Forge variant to see the edits over this level." }
                else { "Open the matching level to see the variant here." };
            feedback::empty(ui, "forge-empty", Icon::Crate, "Map variant", hint, None, area.size());
            return;
        }
        let ([x, y], _) = area.corners();
        let [w, h] = area.size();
        cx.app.frame.dock_seen.push((dock::Panel::World, dock::Area::new(x, y, w, h)));
        cx.studio.play.prepare_world(cx.app);
        let shown = cx.studio.take_world_picture(cx.app);
        cx.studio.draw_world_picture(ui, cx.app, cx.gpu, shown, cx.actions);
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
    Area::here(ui, cx.room).scroll(ui, "##forge-pane", |column| {
        column.gap(space::GROUP);
        match id {
            "forge-palette" => {
                if let Some(open) = &cx.app.forge_variants.open {
                    column.put(|_| session::budget(ui, cx.app, open));
                }
                column.put(|_| cx.studio.forge_palette.inline(ui, cx.app, cx.gpu, &mut cx.studio.map_list));
            }
            "forge-variant" => {
                column.put(|_| {
                    if crate::ui::kit::disclosure::fold(ui, "Tools###forge-tools", true) {
                        session::tools(ui, cx.app, cx.actions);
                    }
                });
                column.put(|_| objects::draw(ui, cx.app, &mut cx.studio.forge_variant, cx.actions));
                column.put(|_| variant_files(cx));
                column.put(|_| session::live(ui, cx.app, cx.actions));
            }
            _ => {}
        }
    });
}

fn variant_files(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    if crate::ui::kit::disclosure::fold(ui, "Variant###forge-files", true)
        && let Some(open) = &cx.app.forge_variants.open
    {
        let package = open.package().map(|p| p.to_string()).unwrap_or_else(|| "Saved in the game".into());
        let detail = if open.doc.author.is_empty() { package } else { format!("{package} · by {}", open.doc.author) };
        words::note(ui, &detail, None);
        match forge_doc::play_form(&open.doc).check_variant() {
            Ok(()) => words::note(ui, "Ready to save or export", None),
            Err(e) => {
                words::muted(ui, "Fix the variant before saving or exporting");
                tips::says(ui, tips::tooltip(&e.to_string()));
            }
        }
        if files(ui, open, cx.actions) {
            cx.app.forge_variants.picker = true;
        }
    }
}
