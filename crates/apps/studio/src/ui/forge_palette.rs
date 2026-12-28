//! The Forge variant's piece palette and surface placement.
use std::{cell::RefCell, collections::HashMap, path::PathBuf};

use dear_imgui_rs::{ListClipper, TextureId, Ui};
use forge_doc::TagKey;
use level_palettes::Shelf;
use serde_json::Value;

use super::{forge_thumbnails::Thumbnails, map_list::MapListUi};
use crate::app::{
    Action, App, Doc,
    forge_palette::{DEFAULT_CATEGORY, Library, categories, tag_block},
    forge_variants::ForgeAction,
    kept::Kept,
};
use crate::ui::kit::{
    bar,
    button::Tool,
    card::{Shown, Shot},
    drag::{self, Cargo, Carried},
    field, form,
    icon::Icon,
    layout::{self, Pad},
    menu::{self, MenuRow},
    pane, row::{Row, Rows}, tips::{self, Bound, Tip}, tokens::{size, space}, touch::Touch, words,
};
use crate::viewport::Gpu;

const FAVOURITES: &str = "favourites";
const RECENT: &str = "recent";
const PREFAB_DIALOG: &str = "Save selection as prefab###forge-save-selection";
pub(crate) const DRAG_SOURCE: &str = "forge-palette";

thread_local! {
    // Surface placement and the pane use the same local shelf.
    static SHELF: RefCell<Option<(PathBuf, Kept<Shelf>)>> = const { RefCell::new(None) };
}

fn with_shelf<T>(app: &App, read: impl FnOnce(&mut Kept<Shelf>) -> T) -> T {
    let root = app.data_root();
    SHELF.with_borrow_mut(|shelf| {
        if shelf.as_ref().is_none_or(|(path, _)| path != &root) {
            let kept = Kept::at(&root, "forge-palette-shelf.json");
            *shelf = Some((root, kept));
        }
        read(&mut shelf.as_mut().expect("the Forge shelf is open").1)
    })
}

fn piece_id(row: &Value) -> Option<&str> {
    row["asset"].as_str().filter(|id| !id.is_empty())
}

fn row_off(row: &Value) -> Option<&'static str> {
    (row["group"] == "ctrl").then_some("Controls cannot be placed from here")
}

#[derive(Default)]
struct Matches {
    all: Vec<usize>,
    kinds: HashMap<String, Vec<usize>>,
    pieces: HashMap<String, usize>,
}

impl Matches {
    fn new(rows: &[Value], all: Vec<usize>) -> Self {
        let mut found = Self { all, ..Self::default() };
        for &i in &found.all {
            let row = &rows[i];
            if let Some(kind) = row["category"].as_str() {
                found.kinds.entry(kind.to_owned()).or_default().push(i);
            }
            if let Some(id) = piece_id(row) {
                found.pieces.entry(id.to_owned()).or_insert(i);
            }
        }
        found
    }

    fn kept(&self, ids: &[String]) -> Vec<usize> {
        ids.iter().filter_map(|id| self.pieces.get(id).copied()).collect()
    }
}

pub(super) struct Palette {
    category: &'static str,
    query: String,
    library: Option<Library>,
    context: Option<(PathBuf, String, u64)>,
    matches: Matches,
    choices_open: bool,
    grid: bool,
    scroll_to_top: bool,
    picked: Option<String>,
    problem_details: bool,
    save_prefab: bool,
    prefab_name: String,
    error: Option<String>,
    thumbnails: Thumbnails,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            category: DEFAULT_CATEGORY,
            query: String::new(),
            library: None,
            context: None,
            matches: Matches::default(),
            choices_open: true,
            grid: false,
            scroll_to_top: false,
            picked: None,
            problem_details: false,
            save_prefab: false,
            prefab_name: String::new(),
            error: None,
            thumbnails: Thumbnails::default(),
        }
    }
}

pub(crate) fn armed(app: &App) -> bool {
    app.forge_variants.armed.as_ref().is_some_and(|(asset, _)| {
        app.forge_variants
            .open
            .as_ref()
            .is_some_and(|o| o.asset() == *asset && Some(o.map.as_str()) == app.loaded_map())
    })
}

/// The placement block a click with the armed row adds to. `None` with
/// nothing armed, and for a prefab or a block-out piece.
pub(crate) fn armed_block(app: &App) -> Option<scenario_edit::BlockKind> {
    let (_, row) = app.forge_variants.armed.as_ref().filter(|_| armed(app))?;
    match row["source"].as_str() {
        Some("prefab" | "blockout") => None,
        Some("marker") => crate::app::forge_variants::marker(row["marker"].as_str()?).map(|m| m.block),
        _ => tag_block(row["group"].as_str()?),
    }
}

/// Shared entry point for tools that have picked a point on the level.
pub(crate) fn place_at_hit(app: &mut App, hit: Option<[f32; 3]>, repeat: bool) {
    if !armed(app) {
        return;
    }
    let Some(at) = hit else {
        return app.error("Choose a visible level surface to place the Forge item");
    };
    let picked = if repeat {
        app.forge_variants.armed.clone()
    } else {
        app.forge_variants.armed.take()
    };
    let Some((_, row)) = picked else {
        return;
    };
    // A refused action leaves the document's operation log unchanged.
    let before = app.forge_variants.open.as_ref().map_or(0, |open| open.doc.ops.len());
    place_row(app, &row, at);
    if app.forge_variants.open.as_ref().is_some_and(|open| open.doc.ops.len() > before)
        && let Some(id) = piece_id(&row)
        && let Err(error) = with_shelf(app, |shelf| {
            shelf.change(|shelf| shelf.placed(std::iter::once(id)))
        })
    {
        app.error(format!("The Forge recent pieces could not be saved: {error}"));
    }
}

fn place_row(app: &mut App, row: &Value, at: [f32; 3]) {
    let name = row["name"].as_str().unwrap_or("");
    let result = match row["source"].as_str() {
        Some("prefab") => app.forge_prefab_place(name, at),
        Some("blockout") => app.forge_piece_place(name, at),
        Some("marker") => {
            let marker = row["marker"].as_str().unwrap_or("").to_owned();
            return app.dispatch(Action::Forge(ForgeAction::PlaceMarker { marker, at }));
        }
        _ => {
            let group = row["group"].as_str().unwrap_or("");
            let Some(block) = tag_block(group) else {
                return app.error(format!(
                    "Forge documents have no placement block for {group}"
                ));
            };
            let item = TagKey {
                group: group.into(),
                path: row["path"].as_str().unwrap_or("").into(),
            };
            return app.dispatch(Action::Forge(ForgeAction::Place { block, item, at }));
        }
    };
    if let Err(e) = result {
        app.error(e);
    }
}

/// A World picture receives this within its displayed bounds, with the
/// snap-aware surface point that click placement would use under the pointer.
pub(crate) fn drop_at_hit(
    ui: &Ui,
    app: &mut App,
    bounds: [[f32; 2]; 2],
    hit: Option<[f32; 3]>,
) -> bool {
    if !drag::carries(DRAG_SOURCE) {
        return false;
    }
    let mut picked = None;
    let landed = drag::land(ui, bounds[0], bounds[1], |carried| {
        let Cargo::Entry { of, key } = &carried.what else { return None };
        if of != DRAG_SOURCE {
            return None;
        }
        let (asset, row): (String, Value) = serde_json::from_str(key).ok()?;
        let active = app.front_doc() == Some(Doc::Forge)
            && app.forge_variants.open.as_ref().is_some_and(|open| {
                open.asset() == asset && app.loaded_map() == Some(open.map.as_str())
            });
        if !active || !(app.forge_mode_on() || app.forge_game()) {
            return Some(Err("Open the piece's Forge variant on its level".into()));
        }
        if hit.is_none() {
            return Some(Err("Choose a visible level surface".into()));
        }
        picked = Some((asset, row));
        Some(Ok("Place in the Forge variant".into()))
    });
    if landed.is_some() && let Some(picked) = picked {
        app.forge_variants.armed = Some(picked);
        place_at_hit(app, hit, ui.io().key_super() || ui.io().key_ctrl());
        return true;
    }
    false
}

fn kind_icon(key: &str) -> Icon {
    match key {
        FAVOURITES => Icon::Star,
        RECENT => Icon::Clock,
        "weapons" => Icon::Weapon,
        "vehicles" => Icon::Vehicle,
        "scenery" | "natural" => Icon::Scenery,
        "spawns" => Icon::Players,
        "goals" => Icon::Flag,
        "equipment" | "crates" => Icon::Crate,
        "machines" => Icon::Door,
        "blockout" => Icon::Room,
        "prefabs" => Icon::Package,
        "" => Icon::Layers,
        _ => Icon::Mesh,
    }
}

fn kind_row(ui: &Ui, key: &str, name: &str, count: usize, selected: bool) -> bool {
    let id_name = if key == "spawns" { "Spawns" } else { name };
    let id = format!("forge-palette-{id_name}");
    let count = count.to_string();
    Row::new(&id, name)
        .tree(0, None)
        .icon(kind_icon(key))
        .note(&count)
        .selected(selected, false)
        .does("Shows the pieces in this list")
        .show(ui)
        .clicked
}

fn model_row(
    ui: &Ui,
    row: &Value,
    variant: &str,
    selected: bool,
    favourite: bool,
) -> (bool, bool) {
    let name = row["label"].as_str().unwrap_or("");
    let id = piece_id(row).unwrap_or("");
    let label = format!("{name}##{id}");
    let icon = kind_icon(row["category"].as_str().unwrap_or(""));
    let does = piece_use(row);
    let model = Row::from_label(&label)
        .list()
        .selected(selected, false)
        .icon(icon)
        .does(&does)
        .off(row_off(row));
    let model = if favourite {
        model.trail(Icon::Star, "Remove from favourites", "Takes this piece out of Favourites")
    } else if !id.is_empty() {
        model.trail_on_hover(Icon::Star, "Add to favourites", "Keeps this piece in Favourites")
    } else {
        model
    };
    let hit = model.show(ui);
    carry_piece(ui, &hit.at, row, variant, None);
    (hit.clicked && !drag::carrying(), hit.trail)
}

fn piece_use(row: &Value) -> String {
    const PICK: &str = "Pick this piece, then choose a surface";
    row["path"].as_str().map_or_else(|| PICK.into(), |path| format!("{PICK}\n{path}"))
}

fn carry_piece(
    ui: &Ui,
    on: &Touch,
    row: &Value,
    variant: &str,
    picture: Option<TextureId>,
) {
    if row_off(row).is_none() && piece_id(row).is_some() && crate::ui::kit::touch::disabled::off_now().is_none() {
        drag::carry(ui, on, || Carried {
            what: Cargo::Entry {
                of: DRAG_SOURCE.into(),
                key: serde_json::json!([variant, row]).to_string(),
            },
            name: row["label"].as_str().unwrap_or("").into(),
            icon: kind_icon(row["category"].as_str().unwrap_or("")),
            picture,
            count: 1,
        });
    }
}

fn model_tile(
    ui: &Ui,
    row: &Value,
    variant: &str,
    width: f32,
    shown: Option<Shown>,
    selected: bool,
    favourite: bool,
) -> (bool, bool) {
    let id = piece_id(row).unwrap_or("");
    let name = row["label"].as_str().unwrap_or("");
    let does = piece_use(row);
    let picture = shown.map(|(texture, _)| texture);
    let _off = crate::ui::kit::touch::disabled::off(ui, row_off(row));
    let on = crate::ui::kit::tile::Plate {
        id,
        tip: Tip::new(name, &does).key(Bound::Focused("Return")),
        picture,
        nothing: "No preview",
        mark: favourite.then_some((Icon::Star, "")),
        selected,
    }.show_as(ui, width, shown.map_or([1; 2], |(_, pixels)| pixels));
    carry_piece(ui, &on, row, variant, picture);
    let star = !id.is_empty() && menu::context(ui, id, &on).is_some_and(|_popup| {
        let (words, does) = if favourite {
            ("Remove from favourites", "Takes this piece out of Favourites")
        } else {
            ("Add to favourites", "Keeps this piece in Favourites")
        };
        MenuRow::new("forge-grid-favourite", words).does(does).icon(Icon::Star).show(ui)
    });
    ((on.clicked || on.return_pressed(ui)) && !drag::carrying(), star)
}

impl Palette {
    /// The search, category tree, piece choices and preview above the budget.
    pub(super) fn inline(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        pictures: &mut MapListUi,
    ) {
        if app.front_doc() != Some(Doc::Forge) {
            return;
        }
        let Some(open) = &app.forge_variants.open else {
            return;
        };
        let asset = open.asset();
        let map_ready = app.loaded_map() == Some(open.map.as_str()) && (app.forge_mode_on() || app.forge_game());
        let not_ready = (!map_ready).then(|| format!("Open {} in Forge to place pieces.", open.map));
        self.prefab_dialog(ui, app);
        let rebuild_matches = field::Search::new("forge-palette-search", "Search the palette", ui.content_region_avail()[0])
            .show(ui, &mut self.query, &mut false).0;
        self.scroll_to_top |= rebuild_matches;
        let context = (app.forge_items_of(), asset.clone(), app.package_document.revision);
        if self.library.is_none() || self.context.as_ref() != Some(&context) {
            let library = match app.forge_library() {
                Ok(library) => library,
                Err(e) => return crate::ui::states::failed(ui, "The Forge palette could not be read", e),
            };
            if self.context.as_ref().is_some_and(|(_, shown, _)| shown != &asset) {
                self.picked = None;
            }
            self.matches = Matches::new(&library.rows, library.matching(None, &self.query));
            self.library = Some(library);
            self.context = Some(context);
            self.thumbnails.clear(gpu, pictures);
            self.scroll_to_top = true;
        } else if rebuild_matches && let Some(library) = &self.library {
            self.matches = Matches::new(&library.rows, library.matching(None, &self.query));
        }
        let Some(library) = &self.library else { return };
        if let Some((owner, row)) = &app.forge_variants.armed
            && *owner == asset
        {
            self.picked = piece_id(row).map(str::to_owned);
            if !ui.is_popup_open(PREFAB_DIALOG) && crate::ui::interact::page_escape(ui) {
                app.forge_variants.armed = None;
            }
        }

        let shelf = with_shelf(app, |shelf| shelf.now().clone());
        let favourites = self.matches.kept(&shelf.favourites);
        let recent = self.matches.kept(&shelf.recent);
        let kinds = [(FAVOURITES, "Favourites"), (RECENT, "Placed last")];
        let choices = |key| match key {
            FAVOURITES => favourites.as_slice(),
            RECENT => recent.as_slice(),
            "" => self.matches.all.as_slice(),
            _ => self.matches.kinds.get(key).map_or(&[][..], Vec::as_slice),
        };
        let rows = Rows::default().within(ui, || {
            let mut title = if self.category.is_empty() { "All" } else { "Natural" };
            for (key, name) in kinds.into_iter().chain(categories()).filter(|(key, _)| *key != "natural") {
                let words = if key == "spawns" { "Player starts" } else { name };
                if kind_row(ui, key, words, choices(key).len(), self.category == key) {
                    self.category = key;
                    self.choices_open = true;
                    self.scroll_to_top = true;
                }
                if self.category == key {
                    title = words;
                }
            }
            let rows = choices(self.category);
            let grid = self.grid;
            form::band_with(ui, "forge-palette-pieces", title, &rows.len().to_string(),
                &mut self.choices_open, 2.0 * size::TOOL + bar::next_width(), || {
                    crate::ui::kit::touch::tight(ui, || {
                        if Tool::new("forge-palette-list", Icon::List, "List", "Shows the pieces in a list").switch(!grid).show(ui) {
                            self.grid = false;
                        }
                        bar::next(ui);
                        if Tool::new("forge-palette-grid", Icon::Grid, "Grid", "Shows the pieces by picture").switch(grid).show(ui) {
                            self.grid = true;
                        }
                    });
                }
            );
            self.scroll_to_top |= grid != self.grid;
            rows
        });
        if self.choices_open && rows.is_empty() {
            let message = match (self.category, self.query.trim().is_empty()) {
                (FAVOURITES, true) => "Star a piece to keep it here.",
                (RECENT, true) => "Pieces you place appear here.",
                _ => "Nothing in the palette matches.",
            };
            words::muted(ui, message);
        } else if self.choices_open {
            let reset_scroll = std::mem::take(&mut self.scroll_to_top);
            show_choices(ui, self.grid, rows.len(), reset_scroll, |i, tile_width| {
                let row = &library.rows[rows[i]];
                let id = piece_id(row).unwrap_or("");
                let selected = self.picked.as_deref() == Some(id);
                let favourite = shelf.is_favourite(id);
                let (pick, star) = {
                    let _off = crate::ui::kit::touch::disabled::off_if(ui, !map_ready, "Open this variant's level in Forge first");
                    if let Some(width) = tile_width {
                        let shown = self.thumbnails.shown(ui, app, row, gpu, pictures, false);
                        model_tile(ui, row, &asset, width, shown, selected, favourite)
                    } else {
                        model_row(ui, row, &asset, selected, favourite)
                    }
                };
                if pick && let Some(id) = piece_id(row) {
                    self.picked = Some(id.to_owned());
                    app.forge_variants.armed = Some((asset.clone(), row.clone()));
                }
                if star && let Err(error) = with_shelf(app, |shelf| {
                    shelf.change(|shelf| shelf.favour(id, !favourite))
                }) {
                    app.error(format!("The Forge favourites could not be saved: {error}"));
                }
            });
        }
        if self.choices_open
            && let Some(picked) = self.picked.as_ref().and_then(|id| self.matches.pieces.get(id))
            && rows.contains(picked)
        {
            let row = &library.rows[*picked];
            if let Some(shown) = self.thumbnails.shown(ui, app, row, gpu, pictures, true) {
                layout::column(ui, |column| column.inset(Pad::all(space::edge()), |column| {
                    column.put(|width| {
                        let [w, h] = size::FORGE_PREVIEW;
                        Shot {
                            id: "forge-picked-piece",
                            tip: Tip::new(row["label"].as_str().unwrap_or("Piece"), "Preview of the picked piece"),
                            note: "",
                            picture: Some(shown),
                            icon: kind_icon(self.category),
                            off: None,
                        }.alone(ui, [width.min(w), h]);
                    });
                }));
            }
        }
        if let Some(not_ready) = not_ready {
            words::wrapped(ui, not_ready);
        }
    }

    pub(super) fn menu(&mut self, ui: &Ui) {
        if MenuRow::from_label("Refresh palette###forge-palette-refresh")
            .does("Reads the pieces and the saved prefabs again").show(ui)
        {
            self.library = None;
        }
        if MenuRow::from_label("Save selection as prefab###forge-prefab-save")
            .does("Keep the selected things as a prefab of the palette").show(ui)
        {
            self.prefab_name.clear();
            self.error = None;
            self.save_prefab = true;
        }
        for (key, name) in [("", "All"), ("natural", "Natural")] {
            let count = if key.is_empty() { self.matches.all.len() } else { self.matches.kinds.get(key).map_or(0, Vec::len) };
            if MenuRow::from_label(&format!("{name}###forge-palette-{name}"))
                .does("Shows the pieces in this list").icon(kind_icon(key)).note(&count.to_string())
                .radio(self.category == key).show(ui)
            {
                self.category = key;
                self.choices_open = true;
                self.scroll_to_top = true;
            }
        }
        let problems: Vec<_> = self.library.as_ref()
            .and_then(|library| library.problems.as_array()).into_iter().flatten()
            .filter_map(Value::as_str).collect();
        if !problems.is_empty() {
            menu::rule(ui);
            if MenuRow::from_label("Details###forge-palette-problems")
                .does(problem_summary(&problems)).icon(Icon::Warning).check(self.problem_details).show(ui)
            {
                self.problem_details = !self.problem_details;
            }
            if self.problem_details {
                words::muted(ui, problem_summary(&problems));
                for problem in problems {
                    words::muted(ui, "An item could not be loaded");
                    tips::says(ui, tips::tooltip(problem));
                }
            }
        }
    }

    fn prefab_dialog(&mut self, ui: &Ui, app: &mut App) {
        let mut shown = std::mem::take(&mut self.save_prefab) || ui.is_popup_open(PREFAB_DIALOG);
        crate::ui::kit::dialog::Dialog::new(PREFAB_DIALOG).lead("Keep the selected pieces together in the palette.").show(ui, &mut shown, |d| {
            d.body(|| {
                let tip = crate::ui::kit::tips::Tip::new("Prefab name", "What the group is called in the palette");
                if d.input("Name", "prefab-name", tip, "", &mut self.prefab_name, self.error.as_deref()) {
                    self.error = None;
                }
            });
            let off = self.prefab_name.trim().is_empty().then_some("Give the prefab a name");
            match d.action("forge-prefab", "Save", false, off) {
                Some(true) => match app.forge_prefab_save(self.prefab_name.trim()) {
                    Ok(_) => { self.library = None; true }
                    Err(e) => { self.error = Some(e); false }
                }
                hit => hit.is_some(),
            }
        });
    }
}

fn show_choices(
    ui: &Ui,
    grid: bool,
    count: usize,
    reset_scroll: bool,
    mut choice: impl FnMut(usize, Option<f32>),
) {
    let width = ui.content_region_avail()[0];
    if width <= 0.0 {
        return;
    }
    if grid {
        let gap = space::edge();
        let tile = size::PLACE_PREVIEW[0].min(width);
        let pitch = crate::ui::kit::tile::Plate::height(tile) + gap;
        let columns = layout::tile_columns(width, tile, gap, count);
        let lines = count.div_ceil(columns);
        pane::window::bounded(ui, "##forge-grid", width, pitch, lines, 2, || {
            if reset_scroll {
                ui.set_scroll_y(0.0);
            }
            let width = ui.content_region_avail()[0];
            let tile = tile.min((width - gap * (columns - 1) as f32) / columns as f32);
            let sizes = vec![[tile, pitch]; columns];
            for line in ListClipper::new(lines).items_height(pitch).begin(ui).iter() {
                let first = line * columns;
                let n = (count - first).min(columns);
                layout::flow(ui, width, [gap, 0.0], &sizes[..n], |i, area| choice(first + i, Some(area.width())));
            }
        });
    } else {
        let pitch = size::row();
        pane::window::bounded(ui, "##forge-choices", width, pitch, count, 6, || {
            if reset_scroll {
                ui.set_scroll_y(0.0);
            }
            for i in ListClipper::new(count).items_height(pitch).begin(ui).iter() {
                choice(i, None);
            }
        });
    }
}

/// What the palette's read problems come to, in one plain line.
fn problem_summary(problems: &[&str]) -> &'static str {
    if problems.iter().any(|p| p.contains("no tags tree")) {
        "Only the package's items are listed: the disc's tags are not extracted yet"
    } else {
        "Part of the palette could not be read"
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn palette_problems_come_to_one_plain_line() {
        let missing = "no tags tree at /tmp/x/tags: not a tag repository (workspace.extract builds it)";
        assert!(problem_summary(&[missing]).contains("not extracted"));
        assert!(!problem_summary(&["bad item"]).contains('/'));
    }

    #[test]
    fn shelves_keep_piece_identity_and_order_through_filtering_and_reload() {
        let warthog = json!({"asset": "tag:vehi:hog", "label": "Warthog", "category": "vehicles"});
        let prefab = json!({"asset": "prefab:Warthog", "label": "Warthog", "category": "prefabs"});
        let mut shelf = Shelf::default();
        shelf.favour("tag:vehi:hog", true);
        shelf.favour("marker:missing", true);
        shelf.favour("prefab:Warthog", true);
        shelf.placed(["prefab:Warthog", "tag:vehi:hog"].into_iter());
        shelf.placed(std::iter::once("tag:vehi:hog"));
        let rows = [warthog, prefab];
        let found = Matches::new(&rows, vec![0, 1]);
        assert_eq!(found.kept(&shelf.favourites), [1, 0]);
        assert_eq!(found.kept(&shelf.recent), [0, 1]);
        assert_eq!(found.kinds["vehicles"], [0]);

        let mut reloaded = rows;
        reloaded.swap(0, 1);
        reloaded[1]["label"] = json!("Chaingun Warthog");
        let filtered = Matches::new(&reloaded, vec![1]);
        assert_eq!(filtered.kept(&shelf.favourites), [1]);
        let found = Matches::new(&reloaded, vec![0, 1]);
        assert_eq!(found.kept(&shelf.recent), [1, 0]);
        assert_eq!(found.kept(&shelf.favourites), [0, 1]);
    }

    #[cfg(feature = "native")]
    #[test]
    fn the_palette_rows_filter_favourite_arm_and_carry_a_piece() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use dear_imgui_rs::Condition;

        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([400.0, 260.0], 1.0) else { return };
        let row = json!({"asset": "tag:vehi:hog", "label": "Warthog", "category": "vehicles"});
        let id = piece_id(&row).unwrap();
        let mut category = DEFAULT_CATEGORY;
        let mut shelf = Shelf::default();
        let mut armed = false;
        let mut frame = |h: &mut Headless| {
            let mut drop = None;
            h.draw(|ui| {
                crate::ui::kit::begin_frame(ui);
                ui.window("Forge palette test")
                    .position([0.0, 0.0], Condition::Always)
                    .size([360.0, 220.0], Condition::Always)
                    .build(|| {
                        if kind_row(ui, "vehicles", "Vehicles", 1, category == "vehicles") {
                            category = "vehicles";
                        }
                        if category == "vehicles" {
                            let favourite = shelf.is_favourite(id);
                            let (pick, star) = model_row(ui, &row, "test-variant", armed, favourite);
                            armed |= pick;
                            if star {
                                shelf.favour(id, !favourite);
                            }
                        }
                        drop = drag::land(ui, [12.0, 100.0], [300.0, 180.0], |carried| {
                            matches!(&carried.what, Cargo::Entry { of, .. } if of == DRAG_SOURCE)
                                .then(|| Ok("Place in the Forge variant".into()))
                        });
                    });
                crate::ui::kit::end_frame(ui);
            }).unwrap();
            ((category, shelf.is_favourite(id), armed), drop)
        };
        frame(&mut h);
        assert!(h.scene.find("Warthog##tag:vehi:hog").is_err());
        let vehicle = h.scene.find("###forge-palette-Vehicles").unwrap().1;
        for down in [false, true, false] {
            h.mouse(vehicle, down);
            frame(&mut h);
        }
        let star = h.scene.find("##tag:vehi:hog-trail").unwrap().1;
        let mut last = ("", false, false);
        for down in [false, true, false] {
            h.mouse(star, down);
            last = frame(&mut h).0;
        }
        assert_eq!(last, ("vehicles", true, false));
        let model = h.scene.find("Warthog##tag:vehi:hog").unwrap().1;
        for down in [false, true, false] {
            h.mouse(model, down);
            last = frame(&mut h).0;
        }
        assert_eq!(last, ("vehicles", true, true));

        h.mouse(model, true);
        frame(&mut h);
        h.mouse([100.0, 120.0], true);
        frame(&mut h);
        assert!(drag::carries(DRAG_SOURCE));
        h.mouse([100.0, 120.0], false);
        let Some(Carried { what: Cargo::Entry { key, .. }, .. }) = frame(&mut h).1 else {
            panic!("the Forge piece was not carried to the drop target");
        };
        let (variant, piece): (String, Value) = serde_json::from_str(&key).unwrap();
        assert_eq!(variant, "test-variant");
        assert_eq!(piece_id(&piece), Some(id));
    }
}
