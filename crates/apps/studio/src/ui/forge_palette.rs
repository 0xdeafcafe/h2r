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
use crate::theme;
use crate::ui::kit::{
    button,
    drag::{self, Cargo, Carried},
    field,
    icon::Icon,
    pane, row::Row, tips, tokens::size, words,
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
        "blockout" | "crates" => Icon::Crate,
        "prefabs" => Icon::Package,
        "" => Icon::Layers,
        _ => Icon::Mesh,
    }
}

fn kind_row(ui: &Ui, key: &str, name: &str, count: usize, selected: bool) -> bool {
    let id = format!("forge-palette-{name}");
    let count = count.to_string();
    Row::new(&id, name)
        .list()
        .icon(kind_icon(key))
        .note(&count)
        .selected(selected, true)
        .does("Shows the pieces in this list")
        .show(ui)
        .clicked
}

fn model_row(
    ui: &Ui,
    row: &Value,
    variant: &str,
    picture: Option<TextureId>,
    selected: bool,
    favourite: bool,
) -> (bool, bool) {
    let name = row["label"].as_str().unwrap_or("");
    let id = piece_id(row).unwrap_or("");
    let label = format!("{name}##{id}");
    let icon = kind_icon(row["category"].as_str().unwrap_or(""));
    let off = row_off(row);
    let does = row["path"].as_str().map_or_else(
        || "Pick this piece, then choose a surface".to_owned(),
        |path| format!("Pick this piece, then choose a surface\n{path}"),
    );
    let model = Row::from_label(&label)
        .list()
        .selected(selected, true)
        .icon(icon)
        .picture(picture)
        .does(&does)
        .off(off);
    let model = if favourite {
        model.trail(Icon::Star, "Remove from favourites", "Takes this piece out of Favourites")
    } else if !id.is_empty() {
        model.trail_on_hover(Icon::Star, "Add to favourites", "Keeps this piece in Favourites")
    } else {
        model
    };
    let hit = model.show(ui);
    if off.is_none() && !id.is_empty() && crate::ui::kit::touch::disabled::off_now().is_none() {
        drag::carry(ui, &hit.at, || Carried {
            what: Cargo::Entry {
                of: DRAG_SOURCE.into(),
                key: serde_json::json!([variant, row]).to_string(),
            },
            name: name.into(),
            icon,
            picture,
            count: 1,
        });
    }
    (hit.clicked && !drag::carrying(), hit.trail)
}

impl Palette {
    /// The left pane's search, kinds and clipped list of models. The caller
    /// provides the pane and keeps the variant's budget in its own space.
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
        let width = ui.content_region_avail()[0];
        if let Some((owner, row)) = &app.forge_variants.armed
            && *owner == asset
        {
            let line = format!("Place {} on a surface", row["label"].as_str().unwrap_or("item"));
            words::body(ui, crate::ui::kit::overlay::fit_text(ui, &line, width));
            words::muted(ui, host_shell::words::say("Cmd-click to repeat · Esc to cancel"));
            if !ui.is_popup_open(PREFAB_DIALOG) && crate::ui::interact::page_escape(ui) {
                app.forge_variants.armed = None;
            }
        }
        if !map_ready {
            words::wrapped(ui, format!("Open {} in Forge to place pieces.", open.map));
        }
        let mut reset_scroll = field::Search::new("forge-palette-search", "Search the palette", width)
            .show(ui, &mut self.query, &mut false).0;
        let mut rebuild_matches = reset_scroll;
        let context = (app.tags_root(), asset.clone(), app.package_document.revision);
        if self.library.is_none() || self.context.as_ref() != Some(&context) {
            match app.forge_library() {
                Ok(library) => {
                    self.library = Some(library);
                    self.context = Some(context);
                    rebuild_matches = true;
                }
                Err(e) => {
                    crate::ui::states::failed(ui, "The Forge palette could not be read", e);
                    self.actions(ui, app);
                    return;
                }
            }
        }
        let Some(library) = &self.library else { return };
        if rebuild_matches {
            self.matches = Matches::new(&library.rows, library.matching(None, &self.query));
        }

        let problems: Vec<_> = library.problems.as_array().into_iter().flatten()
            .filter_map(Value::as_str).collect();
        if !problems.is_empty() {
            words::note(ui, problem_summary(&problems), Some(theme::WARN));
            if crate::ui::kit::disclosure::fold(ui, "Details###forge-palette-problems", false) {
                for problem in problems {
                    words::muted(ui, "An item could not be loaded");
                    tips::says(ui, tips::tooltip(problem));
                }
            }
        }

        let shelf = with_shelf(app, |shelf| shelf.now().clone());
        let favourites = self.matches.kept(&shelf.favourites);
        let recent = self.matches.kept(&shelf.recent);
        let mut rows = &[][..];
        let mut title = "";
        let kinds = [(FAVOURITES, "Favourites"), (RECENT, "Placed last"), ("", "All")];
        for (key, name) in kinds.into_iter().chain(categories()) {
            let list = match key {
                FAVOURITES => favourites.as_slice(),
                RECENT => recent.as_slice(),
                "" => self.matches.all.as_slice(),
                _ => self.matches.kinds.get(key).map_or(&[][..], Vec::as_slice),
            };
            if kind_row(ui, key, name, list.len(), self.category == key) && self.category != key {
                self.category = key;
                reset_scroll = true;
            }
            if self.category == key {
                rows = list;
                title = name;
            }
        }

        words::section(ui, title);
        if rows.is_empty() {
            let message = match (self.category, self.query.trim().is_empty()) {
                (FAVOURITES, true) => "Star a piece to keep it here.",
                (RECENT, true) => "Pieces you place appear here.",
                _ => "Nothing in the palette matches.",
            };
            words::muted(ui, message);
        } else {
            let pitch = size::row();
            let reserve = 2.0 * (size::button() + crate::ui::kit::tokens::density::space().item_spacing[1]);
            let room = (ui.content_region_avail()[1] - reserve).max(pitch);
            let height = room.min(rows.len() as f32 * pitch);
            pane::window::fixed(ui, "##forge-choices", [width, height], || {
                if reset_scroll {
                    ui.set_scroll_y(0.0);
                }
                for i in ListClipper::new(rows.len()).items_height(pitch).begin(ui).iter() {
                    let row = &library.rows[rows[i]];
                    let picture = self.thumbnails.texture(ui, app, row, gpu, pictures);
                    let id = piece_id(row).unwrap_or("");
                    let selected = app.forge_variants.armed.as_ref().is_some_and(|(owner, armed)| {
                        owner == &asset && piece_id(armed) == piece_id(row)
                    });
                    let favourite = shelf.is_favourite(id);
                    let (pick, star) = {
                        let _off = crate::ui::kit::touch::disabled::off_if(ui, !map_ready, "Open this variant's level in Forge first");
                        model_row(ui, row, &asset, picture, selected, favourite)
                    };
                    if pick {
                        app.forge_variants.armed = Some((asset.clone(), row.clone()));
                    }
                    if star
                        && let Err(error) = with_shelf(app, |shelf| {
                            shelf.change(|shelf| shelf.favour(id, !favourite))
                        })
                    {
                        app.error(format!("The Forge favourites could not be saved: {error}"));
                    }
                }
            });
        }
        self.actions(ui, app);
    }

    fn actions(&mut self, ui: &Ui, app: &mut App) {
        if tips::told(ui, button::ghost(ui, "Refresh palette", "forge-palette-refresh"), "Reads the pieces and the saved prefabs again") {
            self.library = None;
        }
        let save = PREFAB_DIALOG;
        if crate::ui::kit::button::ghost(ui, "Save selection as prefab", "forge-prefab-save") {
            self.prefab_name.clear();
            self.error = None;
            ui.open_popup(save);
        }
        tips::says(ui, "Keep the selected things as a prefab of the palette");
        let mut shown = true;
        if let Some(_modal) = crate::ui::kit::dialog::auto_dialog(ui, save, Some(&mut shown)) {
            theme::section(ui, "Name");
            crate::ui::kit::field::TextField::new("prefab-name", crate::ui::kit::tips::Tip::new("Prefab name", "What the group is called in the palette"), "", crate::ui::kit::dialog::dialog_width(ui, 320.0)).show(ui, &mut self.prefab_name);
            if let Some(e) = &self.error {
                crate::ui::states::failed(ui, "The prefab was not saved", e)
            }
            use crate::ui::kit::button::{Button, Tone};
            use crate::ui::kit::menu::{Foot, dialog_foot_buttons};

            let cancel = Button::new("forge-prefab-cancel", "Cancel", "Closes this without saving a prefab").tone(Tone::Ghost);
            let save = Button::new("forge-prefab-ok", "Save", "Saves the picked pieces as one prefab to place again").tone(Tone::Primary);
            let picked = dialog_foot_buttons(ui, &[(Foot::Leaves, cancel), (Foot::Does, save)], None, Some(Foot::Leaves));
            if picked == Some(Foot::Leaves) {
                ui.close_current_popup();
            } else if picked == Some(Foot::Does) {
                match app.forge_prefab_save(self.prefab_name.trim()) {
                    Ok(_) => {
                        self.library = None;
                        ui.close_current_popup();
                    }
                    Err(e) => self.error = Some(e),
                }
            }
        }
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
                            let (pick, star) = model_row(ui, &row, "test-variant", None, armed, favourite);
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
