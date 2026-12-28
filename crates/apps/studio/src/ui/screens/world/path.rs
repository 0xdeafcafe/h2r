//! The Path tool's pane (docs/tools/path-array/studio-path-tool.md): what
//! the path in hand comes to, the pieces it repeats, how they are spaced and
//! turned, and the picked point. The state and writes are `app::path_tool`.
//! A number that is dragged is written when it is let go
//! (`DeskMut::path_settle`), so it is one step of Undo.

use std::collections::{HashMap, HashSet};

use dear_imgui_rs::{TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use path_array::{Align, Spacing};
use scenario_edit::native_view::preview::{self, Matrix};
use scenario_edit::{BlockKind, Role};

use super::land;
use super::place::piece_words;
use crate::app::App;
use crate::app::model_view::framing::{angles, fit};
use crate::app::path_tool::{Budget, auto_handles, is_smooth, split};
use crate::app::piece_models::Model;
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::Number;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

pub(super) const ID: &str = "path";

/// The spaces and offsets go this far, in the world's units.
const FAR: f32 = 10.0;
const OFF: f32 = 5.0;

pub(super) struct Pane {
    /// The path, its pieces, their spacing, their turn and the point.
    open: [bool; 5],
    /// The piece whose fields are shown.
    piece: usize,
    pictures: Pictures,
}

impl Default for Pane {
    fn default() -> Self {
        Self { open: [true; 5], piece: 0, pictures: Pictures::default() }
    }
}

struct Thumbnail {
    id: ExternalTextureId,
    _texture: wgpu::Texture,
}

/// Thumbnails of the current repeat list, keyed by their piece library IDs.
#[derive(Default)]
struct Pictures {
    world: u64,
    held: HashMap<String, Option<Thumbnail>>,
    asked: bool,
}

impl Pictures {
    fn begin(&mut self, cx: &mut Cx<'_, '_>, wanted: &HashSet<&str>) {
        let world = cx.app.session.world_rev();
        let same_world = self.world == world;
        self.held.retain(|tag, picture| {
            let keep = same_world && wanted.contains(tag.as_str());
            if !keep && let Some(picture) = picture {
                let _ = cx.gpu.renderer.unregister_external_texture(picture.id);
            }
            keep
        });
        self.world = world;
        self.asked = false;
    }

    fn show(&mut self, cx: &mut Cx<'_, '_>, tag: &str, group: [u8; 4]) -> Option<TextureId> {
        if let Some(picture) = self.held.get(tag) {
            return picture.as_ref().map(|p| p.id.texture_id());
        }
        if self.asked || !cx.ui.is_rect_visible([cx.ui.content_region_avail()[0], size::row()]) {
            return None;
        }
        self.asked = true;
        let picture = match cx.app.piece_model(tag) {
            Model::Reading => {
                crate::perf::keep_drawing("path piece pictures");
                return None;
            }
            Model::Ready(piece) => piece.bounds().and_then(|bounds| {
                let size = [52, 32]; // The kit row's 26 by 16 point picture at 2×.
                let camera = fit(bounds, &[], angles(group, bounds), size, 0.0);
                let gpu = &mut cx.gpu;
                let texture = preview::render(
                    gpu.device, gpu.queue, &[(piece.as_ref(), Matrix::IDENTITY)], &camera, size, preview::WELL_BACKGROUND, true,
                );
                let id = gpu.renderer.register_external_texture(&texture.create_view(&Default::default())).ok()?;
                Some(Thumbnail { id, _texture: texture })
            }),
            Model::None(_) => None,
        };
        let id = picture.as_ref().map(|p| p.id.texture_id());
        self.held.insert(tag.to_owned(), picture);
        crate::perf::keep_drawing("path piece pictures");
        id
    }
}

/// A recipe's number on a field. It is saved as short as it reads.
fn number(ui: &Ui, id: &str, tip: Tip<'_>, usual: f64, value: &mut f64, look: impl FnOnce(Number<'_>) -> Number<'_>) -> bool {
    let mut shown = *value as f32;
    let changed = land::number(ui, id, tip, usual as f32, &mut shown, look);
    if changed {
        *value = (f64::from(shown) * 1e4).round() / 1e4;
    }
    changed
}

/// A piece a path can repeat: what is in the lists the level has now.
struct Item {
    block: BlockKind,
    palette: usize,
    words: String,
}

/// What entry `palette` of `block`'s list is called.
fn called(app: &App, block: BlockKind, palette: usize) -> String {
    let scenario = app.session.scenario();
    let name = scenario.and_then(|s| s.tag_name(s.block(block).palette.get(palette)?.id));
    name.map_or_else(|| format!("Number {palette}"), piece_words)
}

/// Resolve the exact tag in the level, including its group and full path.
fn library_piece(app: &App, block: BlockKind, palette: usize) -> Option<(String, [u8; 4])> {
    let scenario = app.session.scenario()?;
    let tag = scenario.tags.get(&scenario.block(block).palette.get(palette)?.id)?;
    Some((format!("tag:{}:{}", tag.group, tag.name.as_deref()?), tag.group.0))
}

/// Every piece of the level's lists, by kind.
fn items(app: &App) -> Vec<Item> {
    let Some(s) = app.session.scenario() else { return Vec::new() };
    let mut out = Vec::new();
    for def in scenario_edit::layout::BLOCKS.iter().filter(|d| d.role(Role::PaletteIndex).is_some() && d.role(Role::Position).is_some()) {
        for (palette, _) in s.block(def.kind).palette.iter().enumerate().filter(|(_, r)| !r.is_none()) {
            let words = format!("{}, {}", called(app, def.kind, palette), def.label.to_lowercase());
            out.push(Item { block: def.kind, palette, words });
        }
    }
    out
}

/// What a kind of thing has now and after, and whether that is too many.
fn budget(b: &Budget) -> (Level, String) {
    let most = b.max.map_or(String::new(), |m| format!(" · limit {m}"));
    let label = scenario_edit::layout::block(b.block).label;
    let level = if b.off.is_some() { Level::Warning } else { Level::Info };
    (level, format!("{label} · {} before, {} after{most}", b.now, b.after))
}

fn pieces_of(n: usize) -> String {
    format!("{n} {}", if n == 1 { "piece" } else { "pieces" })
}

impl Pane {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##path-pane", room, || {
            self.path(cx);
            self.pieces(cx);
            self.spacing(cx);
            self.turn(cx);
            self.point(cx);
        });
        // A bar let go, or a number typed and left.
        if !ui.is_any_item_active() {
            cx.app.desk_mut().path_settle();
        }
    }

    /// What it comes to, and its Place, or a placed path's Remove.
    fn path(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let id = cx.app.path_tool.id.clone();
        let mut lines: Vec<(Level, String)> = Vec::new();
        let (mut off, mut note) = (None, String::new());
        // The pane asks for itself: the viewport draws nothing with no picture.
        cx.app.desk_mut().path_preview();
        match cx.app.path_tool.preview_made() {
            None => lines.push((Level::Info, "Press on the ground to put its first point down".to_owned())),
            Some(made) => {
                off = made.off().map(str::to_owned);
                if let Ok(l) = &made.layout {
                    note = format!("{} · {:.2} units", pieces_of(l.placements.len()), l.length);
                }
                lines.extend(made.budget.iter().map(budget));
                let sized = cx.app.path_tool.doc.recipe.points.iter().any(|p| p.scale != 1.0);
                let fixed = made.budget.iter().find(|b| scenario_edit::layout::block(b.block).role(Role::Scale).is_none());
                if let Some(b) = fixed.filter(|_| sized) {
                    lines.push((Level::Info, format!("{} keep their own size", scenario_edit::layout::block(b.block).label)));
                }
                if let Some(why) = &off {
                    lines.push((Level::Error, why.clone()));
                }
            }
        }
        form::band(ui, "path-this", id.as_deref().unwrap_or("A new path"), "", &mut self.open[0]);
        if !self.open[0] {
            return;
        }
        if !note.is_empty() {
            land::say(ui, Level::Info, &note);
        }
        for (level, words) in &lines {
            land::say(ui, *level, words);
        }
        let Some(id) = id else {
            let off = off.as_deref().or_else(|| cx.app.path_tool.preview_made().is_none().then_some("Draw it first"));
            let mut place = false;
            land::acts(ui, |w| {
                place = Button::new("path-place", "Place it", "Puts the pieces in the level, as one step of Undo")
                    .key(Bound::Own("Return")).tone(Tone::Primary).width(w).off(off).show(ui);
            });
            if place && let Err(why) = cx.app.desk_mut().path_place() {
                cx.app.error(why);
            }
            return;
        };
        let keep_warning = "The pieces stay in the level. The path recipe is removed with no Undo.";
        land::say(ui, Level::Warning, keep_warning);
        let (mut remove, mut keep) = (false, false);
        bar::action_group(ui, |buttons| {
            remove = buttons.show(Button::new("path-remove", "Remove it", "Takes the path and its pieces out of the level"));
            keep = buttons.show(Button::new("path-bake", "Keep the pieces", keep_warning));
        });
        let done = if remove {
            cx.app.desk_mut().path_remove(&id).map(drop)
        } else if keep {
            cx.app.path_bake(&id).map(drop)
        } else {
            Ok(())
        };
        if let Err(why) = done {
            cx.app.error(why);
        }
    }

    /// The pieces it repeats in turn, the picked one's fields under it.
    fn pieces(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let count = cx.app.path_tool.doc.pieces.len();
        self.piece = self.piece.min(count.saturating_sub(1));
        form::band(ui, "path-pieces", "What it repeats", &count.to_string(), &mut self.open[1]);
        if !self.open[1] {
            return;
        }
        let items = items(cx.app);
        let names: Vec<&str> = items.iter().map(|i| i.words.as_str()).collect();
        let library_pieces: Vec<_> = cx.app.path_tool.doc.pieces.iter().map(|p| library_piece(cx.app, p.block, p.palette)).collect();
        let wanted = library_pieces.iter().flatten().map(|(tag, _)| tag.as_str()).collect();
        self.pictures.begin(cx, &wanted);
        let last = cx.app.path_tool.id.is_some() && count == 1;
        let (mut gone, mut put) = (None, None);
        for (i, library_piece) in library_pieces.iter().enumerate() {
            let piece = cx.app.path_tool.doc.pieces[i];
            let (id, name) = (format!("path-piece-{i}"), called(cx.app, piece.block, piece.palette));
            let on = self.piece == i;
            let picture = library_piece.as_ref().and_then(|(tag, group)| self.pictures.show(cx, tag, *group));
            let row = Row::new(&id, &name).list().icon(Icon::Crate).picture(picture).selected(on, cx.focused).does("One of what the path lays, in turn");
            let hit = if last { row.show(ui) } else { row.trail_on_hover(Icon::Delete, "Take it out", "The path lays the others").show(ui) };
            if hit.trail {
                gone = Some(i);
            } else if hit.clicked {
                self.piece = i;
            }
            if !on {
                continue;
            }
            let now = items.iter().position(|it| (it.block, it.palette) == (piece.block, piece.palette)).unwrap_or(items.len());
            if let Some(n) = land::one_of(ui, "path-is", Tip::new("It is", "Another thing the level has"), &names, now) {
                put = Some((i, n));
            }
            let tip = Tip::new("Takes", "How much of the path it has: as long as its model, to start with");
            let length = &mut cx.app.path_tool.doc.recipe.pieces[i].length;
            let usual = *length;
            if number(ui, "path-length", tip, usual, length, |n| n.ends([0.1, 20.0]).step(0.02, 2)) {
                cx.app.path_tool.touch();
            }
        }
        if let Some(i) = gone {
            cx.app.path_tool.doc.pieces.remove(i);
            cx.app.path_tool.doc.recipe.pieces.remove(i);
            cx.app.path_tool.touch();
        }
        let tip = Tip::new("Add", "One more to lay in turn. For a thing the level has not, pick it in the Library and press Along a path");
        if let Some(n) = land::add(ui, "path-add", tip, "A piece", &items.iter().map(|i| i.words.clone()).collect::<Vec<_>>(), "The level has nothing to lay yet") {
            put = Some((count, n));
            self.piece = count;
        }
        if let Some((slot, n)) = put
            && let Err(why) = cx.app.desk_mut().path_pick_piece(slot, items[n].block, items[n].palette)
        {
            cx.app.error(why);
        }
    }

    fn spacing(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        form::band(ui, "path-spaces", "Spaces", "", &mut self.open[2]);
        if !self.open[2] {
            return;
        }
        let made = cx.app.path_tool.preview_made().and_then(|p| p.layout.as_ref().ok());
        let (laid, long) = made.map_or((0, 20.0), |l| (l.placements.len(), l.length as f32));
        let recipe = &mut cx.app.path_tool.doc.recipe;
        let mut changed = false;
        let now = match recipe.spacing {
            Spacing::PieceLength => 0,
            Spacing::Gap { .. } => 1,
            Spacing::Count { .. } => 2,
        };
        let ways = ["End to end", "With a gap", "So many of them"];
        if let Some(n) = land::one_of(ui, "path-spacing", Tip::new("They stand", "How far each is from the next"), &ways, now) {
            recipe.spacing = match n {
                0 => Spacing::PieceLength,
                1 => Spacing::Gap { gap: 0.5 },
                _ => Spacing::Count { count: laid.max(2) as u32 },
            };
            changed = true;
        }
        // They may overlap, and none is swallowed whole.
        let shortest = recipe.pieces.iter().map(|p| p.length).fold(1.0f64, f64::min) as f32;
        match &mut recipe.spacing {
            Spacing::PieceLength => {}
            Spacing::Gap { gap } => {
                let tip = Tip::new("Gap", "The space after each. Below nothing, they overlap");
                changed |= number(ui, "path-gap", tip, 0.5, gap, |n| n.ends([-0.9 * shortest, FAR]).step(0.02, 2));
            }
            Spacing::Count { count } => {
                let tip = Tip::new("How many", "Exactly this many, over the whole path");
                if let Some(n) = land::whole(ui, "path-count", tip, *count, [1, 200], "") {
                    *count = n;
                    changed = true;
                }
            }
        }
        let trim = [
            ("path-start", Tip::new("Start trim", "Leaves this much of the path clear before the first piece"), &mut recipe.start_offset),
            ("path-end", Tip::new("End trim", "Leaves this much of the path clear after the last piece"), &mut recipe.end_offset),
        ];
        for (id, tip, value) in trim {
            let ends = [0.0, long.max(1.0).max(*value as f32)];
            changed |= number(ui, id, tip, 0.0, value, |n| n.ends(ends).step(0.02, 2).unit("units"));
        }
        let tip = Tip::new("Reach the end", "Spreads the pattern by up to 5% to fill the space between the trims");
        let off = matches!(recipe.spacing, Spacing::Count { .. }).then_some("Choose end-to-end or gap spacing to use Reach the end");
        let mut fit = recipe.scale_to_fit && off.is_none();
        land::property(ui, "path-fit", Tip::new("Fit", tip.does), None, |_| {
            if button::check(ui, "path-fit", &tip, &mut fit, false, off) {
                recipe.scale_to_fit = fit;
                changed = true;
            }
        });
        if changed {
            cx.app.path_tool.touch();
        }
    }

    fn turn(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        form::band(ui, "path-turns", "How they stand", "", &mut self.open[3]);
        if !self.open[3] {
            return;
        }
        let recipe = &mut cx.app.path_tool.doc.recipe;
        let mut changed = false;
        let now = usize::from(recipe.align == Align::Upright);
        let tip = Tip::new("They", "Lean with the path as it climbs, or stand as they do on flat ground");
        if let Some(n) = land::choice(ui, "path-align", tip, &["Follow the path", "Stay upright"], now) {
            recipe.align = if n == 0 { Align::Follow } else { Align::Upright };
            changed = true;
        }
        for (id, tip, at) in [
            ("path-side", Tip::new("To the side", "Off the line to its right. Below nothing, to its left"), 0),
            ("path-lift", Tip::new("Up", "Off the line, upwards"), 1),
        ] {
            changed |= number(ui, id, tip, 0.0, &mut recipe.offset[at], |n| n.ends([-OFF, OFF]).step(0.02, 2));
        }
        let tip = Tip::new("Roll", "Turns every one of them about the line");
        changed |= number(ui, "path-bank", tip, 0.0, &mut recipe.bank, |n| n.ends([-180.0, 180.0]).step(0.5, 0).unit("\u{b0}"));
        if changed {
            cx.app.path_tool.touch();
        }
    }

    /// The picked point: its shape, its tilt and its size.
    fn point(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let recipe = &mut cx.app.path_tool.doc.recipe;
        let (n, closed) = (recipe.points.len(), recipe.closed);
        let Some(i) = cx.app.path_tool.point.filter(|i| *i < n) else { return };
        form::band(ui, "path-point", "The picked point", &format!("{} of {n}", i + 1), &mut self.open[4]);
        if !self.open[4] {
            return;
        }
        let mut changed = false;
        // The end of an open path has one handle: it is neither.
        if closed || (i > 0 && i + 1 < n) {
            let now = usize::from(is_smooth(&recipe.points[i]));
            if let Some(k) = land::one_of(ui, "path-point-shape", Tip::new("It is", "How the line goes through it"), &["A corner", "A curve"], now) {
                auto_handles(&mut recipe.points, i, closed, k == 1);
                changed = true;
            }
        }
        let tip = Tip::new("Tilt", "Rolls the pieces here, less and less to the next point");
        changed |= number(ui, "path-tilt", tip, 0.0, &mut recipe.points[i].tilt, |n| n.ends([-180.0, 180.0]).step(0.5, 0).unit("\u{b0}"));
        let tip = Tip::new("Size", "How large the pieces are here, going over to the next point's");
        changed |= number(ui, "path-scale", tip, 1.0, &mut recipe.points[i].scale, |n| n.ends([0.1, 4.0]).step(0.01, 2));
        let last = ((!closed && i + 1 >= n) || n < 2).then_some("There is no point after it");
        let (mut more, mut gone) = (false, false);
        land::action_row(ui, |w, buttons| {
            let half = land::half(w);
            let does = "Puts a point halfway to the next. The line keeps its shape";
            more = buttons.show(Button::new("path-point-split", "Add one after", does).width(half).off(last));
            gone = buttons.show(Button::new("path-point-remove", "Remove it", "Takes the point out of the path").width(half));
        });
        if more {
            cx.app.path_tool.point = split(&mut recipe.points, closed, i);
            changed = true;
        }
        if changed {
            cx.app.path_tool.touch();
        }
        if gone && let Err(why) = cx.app.path_tool.remove_point() {
            cx.app.error(why);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::world_tool::WorldTool;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button as Mouse, Step};

    fn draft(dir: &std::path::Path) -> App {
        let (mut app, ..) = crate::app::tag_tests::opened_with_registry(
            dir, scenario_edit::fixture::fixture(), tags::registry::Registry::builtin(),
        );
        app.open_page("world").unwrap();
        app.take_world_tool(WorldTool::Path).unwrap();
        app.desk_mut().path_pick_piece(0, BlockKind::Weapons, 0).unwrap();
        app.path_tool.push_point([0.0, 0.0, 0.0]);
        app.path_tool.push_point([6.2, 0.0, 0.0]);
        app
    }

    fn click(h: &mut Headless, app: &mut App, id: &str) {
        h.step(app, &Step::Click(format!("path-pane>{id}"), Mouse::Left)).unwrap();
    }

    fn weapons(app: &App) -> usize {
        app.session.scenario().unwrap().block(BlockKind::Weapons).len()
    }

    #[test]
    fn a_kind_that_is_full_is_a_warning_with_its_numbers() {
        let of = |max, off| Budget { block: BlockKind::Weapons, now: 2, after: 9, max, off };
        let (level, words) = budget(&of(Some(8), Some("too many".into())));
        assert_eq!(level, Level::Warning);
        assert!(words.ends_with("2 before, 9 after · limit 8"), "{words}");
        assert_eq!(budget(&of(None, None)).0, Level::Info);
    }

    #[test]
    fn with_no_level_there_is_nothing_to_lay() {
        assert!(items(&App::new()).is_empty());
        assert_eq!(called(&App::new(), BlockKind::Scenery, 3), "Number 3");
        assert_eq!([pieces_of(1), pieces_of(2)], ["1 piece", "2 pieces"]);
    }

    #[test]
    fn place_checks_the_budget_and_keep_forgets_only_the_recipe() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = draft(dir.path());
        let mut h = Headless::new([1440.0, 960.0], 1.0).unwrap();
        h.frames(&mut app, 4).unwrap();

        let before = weapons(&app);
        let made = app.path_tool.preview_made().unwrap();
        assert_eq!((made.budget[0].now, made.budget[0].after), (before, before + 6));
        assert!(made.off().is_some(), "the fixture's full block cannot grow yet");
        click(&mut h, &mut app, "###path-place");
        assert_eq!(weapons(&app), before);
        assert!(app.path_tool.id.is_none());

        app.session.set_allow_growth(true);
        // A fresh recipe value also refreshes the preview after the budget switch.
        app.path_tool.doc.recipe.end_offset = 0.1;
        h.frames(&mut app, 2).unwrap();
        click(&mut h, &mut app, "###path-place");
        let id = app.path_tool.id.as_deref().unwrap();
        assert_eq!(app.path_tool.find(id).unwrap().entries.len(), 6);
        assert_eq!(weapons(&app), before + 6);
        assert!(h.scene.find("path-pane>###path-bake").is_ok());
        assert!(h.scene.find("path-pane>###path-place").is_err());
        assert!(h.scene.find("path-pane>###path-placed").is_err());

        let rev = app.session.placement_rev();
        click(&mut h, &mut app, "###path-bake");
        assert!(app.path_tool.placed().is_empty());
        assert_eq!(app.session.placement_rev(), rev, "keeping the pieces makes no placement edit");
        assert_eq!(weapons(&app), before + 6);
        assert!(h.scene.find("path-pane>###path-place").is_ok());
    }

    #[test]
    fn repeat_rows_trim_resets_and_reach_end_act_on_the_preview() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = draft(dir.path());
        app.session.set_allow_growth(true);
        app.desk_mut().path_pick_piece(1, BlockKind::Weapons, 0).unwrap();
        app.path_tool.doc.recipe.start_offset = 0.2;
        app.path_tool.doc.recipe.end_offset = 0.1;
        let mut h = Headless::new([1440.0, 960.0], 1.0).unwrap();
        h.frames(&mut app, 4).unwrap();

        click(&mut h, &mut app, "##path-piece-1-trail");
        assert_eq!(app.path_tool.doc.pieces.len(), 1);
        assert_eq!(app.path_tool.doc.recipe.pieces.len(), 1);
        assert!(h.scene.find("path-pane>###path-piece-1").is_err());
        assert!(h.scene.find("path-pane>###path-piece-0").is_ok());

        click(&mut h, &mut app, "##path-start-mark");
        assert_eq!(app.path_tool.doc.recipe.start_offset, 0.0);
        assert_eq!(app.path_tool.doc.recipe.end_offset, 0.1);
        click(&mut h, &mut app, "##path-end-mark");
        assert_eq!(app.path_tool.doc.recipe.end_offset, 0.0);
        click(&mut h, &mut app, "###path-fit");
        assert!(app.path_tool.doc.recipe.scale_to_fit);
        let layout = app.path_tool.preview_made().unwrap().layout.as_ref().unwrap();
        assert_eq!(layout.placements.len(), 6);
        assert!((layout.placements[0].stretch - layout.length / 6.0).abs() < 1e-6);
        assert!(h.scene.find("path-pane>Reach the end###path-fit").is_ok());
    }
}
