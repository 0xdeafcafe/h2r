//! The Path tool's pane (docs/tools/path-array/studio-path-tool.md): what
//! the path in hand comes to, the pieces it repeats, how they are spaced and
//! turned, and the picked point. The state and writes are `app::path_tool`.
//! A number that is dragged is written when it is let go
//! (`DeskMut::path_settle`), so it is one step of Undo.

use std::collections::{HashMap, HashSet};

use dear_imgui_rs::{ListClipper, MouseButton, TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use path_array::{Align, Spacing};
use scenario_edit::native_view::preview::{self, Matrix};
use scenario_edit::{BlockKind, Role};

use super::land;
use super::place::{piece_words, preview as piece_preview};
use crate::ui::kit::card::Card;
use crate::app::App;
use crate::app::model_view::framing::{angles, fit};
use crate::app::path_tool::{Budget, auto_handles, is_smooth, split};
use crate::app::piece_models::Model;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::dialog::Dialog;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Number, Shown};
use crate::ui::kit::find;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::{self, Area, Len, Pad};
use crate::ui::kit::words::thousands;
use crate::ui::shell::Cx;

pub(super) const ID: &str = "path";

pub(super) struct Pane {
    /// The path, its pieces, their spacing, their turn and the point.
    open: [bool; 5],
    /// The piece whose fields are shown.
    piece: usize,
    pictures: Pictures,
    choose: Option<usize>,
    query: String,
}

impl Default for Pane {
    fn default() -> Self {
        Self { open: [true; 5], piece: 0, pictures: Pictures::default(), choose: None, query: String::new() }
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
                // Keep enough detail for a single repeat piece, even after removing a second one.
                let size = size::PATH_PICTURE.map(|side| (side * 2.0) as u32);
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

/// A recipe's number. Only distances along the path and the point's size
/// have a meter. The allowed range can extend past the end of the fill.
fn number(
    ui: &Ui, id: &str, tip: Tip<'_>, usual: f64, value: &mut f64,
    meter: Option<[f32; 2]>, look: impl FnOnce(Number<'_>) -> Number<'_>,
) -> bool {
    let mut shown = *value as f32;
    let mut changed = false;
    let was = (*value != usual).then(|| usual.to_string());
    if land::property(ui, id, tip, was.as_deref(), |width| {
        changed = look(Number::new(id, tip, width)).show_meter(ui, &mut shown, meter);
    }) {
        shown = usual as f32;
        changed = true;
    }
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
            let words = called(app, def.kind, palette);
            out.push(Item { block: def.kind, palette, words });
        }
    }
    out
}

/// What a kind of thing has now and after, and whether that is too many.
fn budget(b: &Budget) -> String {
    let count = format!("{} to {}", thousands(b.now), thousands(b.after));
    match b.max {
        Some(max) => format!("{count} of {}", thousands(max)),
        None => count,
    }
}

fn fact(ui: &Ui, id: &str, name: &str, does: &str, value: &str) {
    let tip = Tip::new(name, does);
    land::property(ui, id, tip, None, |w| {
        Shown { ink: crate::ui::kit::tokens::TEXT, ..Shown::new(id, tip, value, w) }.show(ui);
    });
}

/// End a group with its actions at the right. The kit wraps them on a narrow pane.
fn actions(ui: &Ui, buttons: &[Button<'_>]) -> Option<usize> {
    let width = buttons.iter().map(|b| b.natural(ui)).sum::<f32>() + space::WORD * buttons.len().saturating_sub(1) as f32;
    let pad = Pad { top: space::EDGE, ..Pad::sides(space::LEVEL_CARD_INSET, 0.0) };
    let mut picked = None;
    layout::column(ui, |col| col.inset(pad, |row| {
        row.beside(&[Len::REST, Len::Is(width.min(row.width()))], 0.0, |i, side| {
            if i == 1 {
                picked = crate::ui::screens::parts::button_flow(ui, side, buttons, 0.0, size::button());
            }
        });
    }));
    picked
}

pub(super) fn pieces_of(n: usize) -> String {
    format!("{n} {}", if n == 1 { "piece" } else { "pieces" })
}

impl Pane {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let items = items(cx.app);
        // The pane can be open before the World picture is ready.
        cx.app.desk_mut().path_preview();
        let drawn = cx.app.path_tool.doc.recipe.points.len() >= 2;
        if cx.app.path_tool.doc.pieces.is_empty() {
            self.pictures.begin(cx, &HashSet::new());
            let (hint, action) = if items.is_empty() {
                ("Use Along a path on a piece in the Library", ("Browse pieces", "Open the Library at its pieces"))
            } else {
                ("", ("Choose a piece…", "Choose something from this level to repeat along the path"))
            };
            if feedback::empty(ui, "path-empty", Icon::Path, "No repeat pieces", hint, Some(action), room) {
                if items.is_empty() {
                    cx.app.world.pieces_asked = true;
                } else {
                    self.ask_for_piece(0);
                }
            }
        } else {
            Area::here(ui, room).scroll(ui, "##path-pane", |col| {
                col.put(|_| self.path(cx, drawn));
                col.put(|_| self.pieces(cx, &items));
                if !cx.app.path_tool.doc.pieces.is_empty() {
                    col.put(|_| self.spacing(cx));
                    col.put(|_| self.turn(cx));
                    col.put(|_| self.point(cx));
                }
            });
        }
        self.pick_piece(cx, &items);
        // A bar let go, or a number typed and left.
        if !ui.is_any_item_active() {
            cx.app.desk_mut().path_settle();
        }
    }

    /// What it comes to, and its Place, or a placed path's Remove.
    fn path(&mut self, cx: &mut Cx<'_, '_>, drawn: bool) {
        let ui = cx.ui;
        let id = cx.app.path_tool.id.clone();
        let made = cx.app.path_tool.preview_made();
        let layout = made.and_then(|m| m.layout.as_ref().ok());
        let count = layout.map_or_else(String::new, |l| pieces_of(l.placements.len()));
        form::band(ui, "path-this", id.as_deref().unwrap_or("New path"), &count, &mut self.open[0]);
        if !self.open[0] || !drawn {
            return;
        }
        if let Some(layout) = layout {
            fact(ui, "path-length-total", "Length", "Length along the path", &format!("{:.1} units", layout.length));
        }
        if let Some(made) = made {
            if let Some(bsp) = cx.app.bsp_now().filter(|_| cx.app.bsp_only() && cx.app.session.collision().is_some()) {
                let here = made.puts.iter().filter(|put| cx.app.bsp_at(put.at) == Some(bsp)).count();
                fact(ui, "path-bsp-pieces", "In this BSP", "Pieces on the path in the chosen BSP", &pieces_of(here));
            }
            for b in &made.budget {
                let def = scenario_edit::layout::block(b.block);
                let id = format!("path-budget-{}", b.block.name());
                fact(ui, &id, def.label, "Entries before and after placement, across the level", &budget(b));
            }
            let scaled = cx.app.path_tool.doc.recipe.points.iter().any(|p| p.scale != 1.0);
            if scaled && let Some(b) = made.budget.iter().find(|b| scenario_edit::layout::block(b.block).role(Role::Scale).is_none()) {
                land::say(ui, Level::Info, &format!("{} keep their own size", scenario_edit::layout::block(b.block).label));
            }
            if let Some(why) = made.off() {
                land::say(ui, Level::Warning, why);
            }
        }
        let Some(id) = id else {
            let off = made.map_or(Some("Draw it first"), |m| m.off());
            let button = Button::new("path-place", "Place it", "Puts the pieces in the level as one step of Undo")
                .icon(Icon::Done).key(Bound::Own("Return")).tone(Tone::Primary).off(off);
            if actions(ui, &[button]).is_some() && let Err(why) = cx.app.desk_mut().path_place() {
                cx.app.error(why);
            }
            return;
        };
        let keep_warning = "The pieces stay in the level. The path recipe is removed with no Undo.";
        land::say(ui, Level::Warning, keep_warning);
        let done = match actions(ui, &[
            Button::new("path-remove", "Remove path", "Takes the path and its pieces out of the level"),
            Button::new("path-bake", "Keep the pieces", keep_warning),
        ]) {
            Some(0) => cx.app.desk_mut().path_remove(&id).map(drop),
            Some(1) => cx.app.path_bake(&id).map(drop),
            _ => Ok(()),
        };
        if let Err(why) = done {
            cx.app.error(why);
        }
    }

    /// The pieces it repeats in turn, the picked one's fields under the list.
    fn pieces(&mut self, cx: &mut Cx<'_, '_>, items: &[Item]) {
        let ui = cx.ui;
        let count = cx.app.path_tool.doc.pieces.len();
        self.piece = self.piece.min(count - 1);
        let last = cx.app.path_tool.id.is_some() && count == 1;
        let mut add = false;
        let mut remove = false;
        let tools = 2.0 * size::TOOL + space::icon();
        form::band_with(ui, "path-pieces", "What it repeats", &count.to_string(), &mut self.open[1], tools, || {
            add = Tool::new("path-add", Icon::Add, "Add a piece", "Choose one more piece to lay in turn").show(ui);
            bar::next(ui);
            remove = Tool::new("path-remove-piece", Icon::Delete, "Remove piece", "Takes the selected piece out of the repeat list")
                .off(last.then_some("A placed path needs at least one piece")).show(ui);
        });
        if add {
            if items.is_empty() {
                cx.app.world.pieces_asked = true;
            } else {
                self.ask_for_piece(count);
            }
        }
        if remove {
            cx.app.path_tool.doc.pieces.remove(self.piece);
            cx.app.path_tool.doc.recipe.pieces.remove(self.piece);
            cx.app.path_tool.touch();
            self.piece = self.piece.min(count.saturating_sub(2));
            return;
        }
        if !self.open[1] {
            return;
        }
        let library_pieces: Vec<_> = cx.app.path_tool.doc.pieces.iter().map(|p| library_piece(cx.app, p.block, p.palette)).collect();
        let wanted = library_pieces.iter().flatten().map(|(tag, _)| tag.as_str()).collect();
        self.pictures.begin(cx, &wanted);
        for (i, library_piece) in library_pieces.iter().enumerate() {
            let piece = cx.app.path_tool.doc.pieces[i];
            let (id, name) = (format!("path-piece-{i}"), called(cx.app, piece.block, piece.palette));
            let kind = scenario_edit::layout::block(piece.block).label;
            let picture = library_piece.as_ref().and_then(|(tag, group)| self.pictures.show(cx, tag, *group));
            let does = "Double-click or press Enter to replace this piece";
            let opened = if count == 1 {
                let from = cx.app.session.map_name().map(|name| cx.app.name_of_map(name)).unwrap_or_default();
                let note = piece_preview::source(kind, &from);
                let card = Card { id: &id, tip: Tip::new(&name, does), note: &note, picture, icon: Icon::Crate, selected: false, off: None };
                piece_preview::show(ui, card, piece_preview::Preview::Path).is_some_and(|hit| {
                    (hit.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || hit.return_pressed(ui)
                })
            } else {
                let hit = Row::new(&id, &name).list().icon(Icon::Crate).thumbnail(picture).of(kind)
                    .selected(self.piece == i, cx.focused).does(does).show(ui);
                if hit.clicked || hit.opened {
                    self.piece = i;
                }
                hit.opened
            };
            if opened && !items.is_empty() {
                self.ask_for_piece(i);
            }
        }
        let tip = Tip::new("Piece length", "How much of the path this piece takes up");
        let length = &mut cx.app.path_tool.doc.recipe.pieces[self.piece].length;
        let usual = *length;
        if number(ui, "path-length", tip, usual, length, None, |n| n.ends([0.1, 20.0]).step(0.02, 2).unit("units")) {
            cx.app.path_tool.touch();
        }
    }

    fn ask_for_piece(&mut self, slot: usize) {
        self.choose = Some(slot);
        self.query.clear();
    }

    fn pick_piece(&mut self, cx: &mut Cx<'_, '_>, items: &[Item]) {
        let Some(slot) = self.choose else { return };
        let ui = cx.ui;
        let mut open = true;
        Dialog::new("Choose a piece###path-choose-piece").show(ui, &mut open, |d| {
            let chosen = d.body(|| {
                if d.search("path-piece-search", "Find a piece", &mut self.query) {
                    d.select(0);
                }
                let hits: Vec<_> = items.iter().filter(|item| {
                    let kind = scenario_edit::layout::block(item.block).label;
                    find::fits(&format!("{kind} {}", item.words), &self.query).is_some()
                }).collect();
                if hits.is_empty() {
                    feedback::empty(ui, "path-no-matches", Icon::Search, "No matching pieces", "", None, [d.width(), size::dialog_row()]);
                    return None;
                }
                let current = cx.app.path_tool.doc.pieces.get(slot);
                let initial = hits.iter().position(|item| current.is_some_and(|p| (p.block, p.palette) == (item.block, item.palette))).unwrap_or_default();
                let mut at = d.cursor(hits.len(), initial);
                d.list("##path-piece-choices", hits.len(), false, || {
                    let mut clip = ListClipper::new(hits.len()).items_height(size::dialog_row()).begin(ui);
                    clip.include_item_by_index(at);
                    for i in clip.iter() {
                        let item = hits[i];
                        let id = format!("path-choice-{}-{}", item.block.name(), item.palette);
                        let kind = scenario_edit::layout::block(item.block).label;
                        let row = Row::new(&id, &item.words).of(kind).icon(Icon::Crate).does("Use this piece in the path");
                        if d.pick(row, i == at) {
                            at = i;
                            d.select(at);
                        }
                    }
                });
                Some(hits[at])
            });
            let Some(use_piece) = d.action("path-use-piece", "Use piece", false, chosen.is_none().then_some("Choose a piece first")) else {
                return false;
            };
            if use_piece && let Some(item) = chosen {
                let same = cx.app.path_tool.doc.pieces.get(slot)
                    .is_some_and(|p| (p.block, p.palette) == (item.block, item.palette));
                if !same && let Err(why) = cx.app.desk_mut().path_pick_piece(slot, item.block, item.palette) {
                    cx.app.error(why);
                    return false;
                }
                self.piece = slot;
                self.open[1] = true;
            }
            true
        });
        self.choose = open.then_some(slot);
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
                changed |= number(ui, "path-gap", tip, 0.5, gap, Some([0.0, 4.0]), |n| n.ends([-0.9 * shortest, 10.0]).step(0.02, 2).unit("units"));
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
            ("path-start", Tip::new("Starts after", "Leaves this much of the path clear before the first piece"), &mut recipe.start_offset),
            ("path-end", Tip::new("Stops before", "Leaves this much of the path clear after the last piece"), &mut recipe.end_offset),
        ];
        for (id, tip, value) in trim {
            let ends = [0.0, long.max(1.0).max(*value as f32)];
            changed |= number(ui, id, tip, 0.0, value, Some(ends), |n| n.ends(ends).step(0.02, 2).unit("units"));
        }
        let tip = Tip::new("Reach the end", "Spreads the pattern by up to 5% to fill the space between the trims");
        let off = matches!(recipe.spacing, Spacing::Count { .. }).then_some("Choose end-to-end or gap spacing to use Reach the end");
        let mut fit = recipe.scale_to_fit && off.is_none();
        if (form::Property { id: "path-fit", tip, off, ..form::Property::default() }).tick(ui, &mut fit) {
            recipe.scale_to_fit = fit;
            changed = true;
        }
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
        let tip = Tip::new("Direction", "Lean with the path as it climbs, or stand as they do on flat ground");
        if let Some(n) = land::choice(ui, "path-align", tip, &["Follow the path", "Stay upright"], now) {
            recipe.align = if n == 0 { Align::Follow } else { Align::Upright };
            changed = true;
        }
        for (id, tip, at) in [
            ("path-side", Tip::new("To the side", "Off the line to its right. Below nothing, to its left"), 0),
            ("path-lift", Tip::new("Up", "Off the line, upwards"), 1),
        ] {
            changed |= number(ui, id, tip, 0.0, &mut recipe.offset[at], None, |n| n.ends([-5.0, 5.0]).step(0.02, 2).unit("units"));
        }
        let tip = Tip::new("Roll", "Turns every one of them about the line");
        changed |= number(ui, "path-bank", tip, 0.0, &mut recipe.bank, None, |n| n.ends([-180.0, 180.0]).step(0.5, 0).unit("\u{b0}"));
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
        form::band(ui, "path-point", &format!("Point {} of {n}", i + 1), "", &mut self.open[4]);
        if !self.open[4] {
            return;
        }
        let mut changed = false;
        // The end of an open path has one handle: it is neither.
        if closed || (i > 0 && i + 1 < n) {
            let now = usize::from(is_smooth(&recipe.points[i]));
            let tip = Tip::new("Shape", "How the line goes through this point");
            let mut shape = None;
            land::property(ui, "path-point-shape", tip, None, |_| {
                shape = tabs::segmented_tips(ui, &["Corner", "Curve"],
                    &["Lets the handles turn independently", "Keeps both handles on one line"], "path-point-shape", now);
            });
            if let Some(k) = shape.filter(|&k| k != now) {
                auto_handles(&mut recipe.points, i, closed, k == 1);
                changed = true;
            }
        }
        let tip = Tip::new("Tilt", "Rolls the pieces here, less and less to the next point");
        changed |= number(ui, "path-tilt", tip, 0.0, &mut recipe.points[i].tilt, None, |n| n.ends([-180.0, 180.0]).step(0.5, 0).unit("\u{b0}"));
        let tip = Tip::new("Size", "How large the pieces are here, going over to the next point's");
        changed |= number(ui, "path-scale", tip, 1.0, &mut recipe.points[i].scale, Some([0.0, 4.0]), |n| n.ends([0.1, 4.0]).step(0.01, 2).unit("×"));
        let last = ((!closed && i + 1 >= n) || n < 2).then_some("There is no point after it");
        let remove_off = (cx.app.path_tool.id.is_some() && n <= 2).then_some("A placed path needs at least two points");
        let does = "Puts a point halfway to the next. The line keeps its shape";
        let picked = actions(ui, &[
            Button::new("path-point-split", "Add one after", does).off(last),
            Button::new("path-point-remove", "Remove point", "Takes the point out of the path").off(remove_off),
        ]);
        if picked == Some(0) {
            cx.app.path_tool.point = split(&mut recipe.points, closed, i);
            changed = true;
        }
        if changed {
            cx.app.path_tool.touch();
        }
        if picked == Some(1) && let Err(why) = cx.app.path_tool.remove_point() {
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

    fn blank(dir: &std::path::Path) -> App {
        let (mut app, ..) = crate::app::tag_tests::opened_with_registry(
            dir, scenario_edit::fixture::fixture(), tags::registry::Registry::builtin(),
        );
        app.open_page("world").unwrap();
        app.take_world_tool(WorldTool::Path).unwrap();
        app
    }

    fn draft(dir: &std::path::Path) -> App {
        let mut app = blank(dir);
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
    fn placement_budget_shows_the_current_projected_and_maximum_counts() {
        let of = |max| Budget { block: BlockKind::Weapons, now: 2, after: 12_345, max, off: None };
        assert_eq!(budget(&of(Some(32_767))), "2 to 12,345 of 32,767");
        assert_eq!(budget(&of(None)), "2 to 12,345");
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
        assert!(h.scene.find("path-pane>###path-this").is_ok());
        assert!(h.scene.find("path-pane>###path-place").is_err(), "there is no new curve yet");
    }

    #[test]
    fn the_empty_path_opens_the_piece_picker_before_showing_placement_controls() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = blank(dir.path());
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        h.frames(&mut app, 4).unwrap();

        assert!(h.scene.find("path-pane>###path-place").is_err());
        h.step(&mut app, &Step::Click("pane-world-path>###path-empty".into(), Mouse::Left)).unwrap();
        let row = format!("path-choose-piece>###path-choice-{}-0", BlockKind::Weapons.name());
        h.step(&mut app, &Step::Click(row, Mouse::Left)).unwrap();
        h.step(&mut app, &Step::Click("path-choose-piece>###path-use-piece-ok".into(), Mouse::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();

        let piece = &app.path_tool.doc.pieces[0];
        assert_eq!((piece.block, piece.palette), (BlockKind::Weapons, 0));
        assert!(h.scene.find("path-pane>###path-pieces").is_ok());
        assert!(h.scene.find("path-pane>###path-place").is_err());

        app.path_tool.push_point([0.0, 0.0, 0.0]);
        app.path_tool.push_point([6.2, 0.0, 0.0]);
        h.frames(&mut app, 2).unwrap();
        assert!(h.scene.find("path-pane>###path-place").is_ok());
    }

    #[test]
    fn the_point_shape_switch_changes_the_picked_points_handles() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = draft(dir.path());
        app.path_tool.push_point([9.0, 3.0, 0.0]);
        app.path_tool.point = Some(1);
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        h.frames(&mut app, 4).unwrap();

        click(&mut h, &mut app, "###path-point-shape-0");
        assert!(!is_smooth(&app.path_tool.doc.recipe.points[1]));
        click(&mut h, &mut app, "###path-point-shape-1");
        assert!(is_smooth(&app.path_tool.doc.recipe.points[1]));
        assert_eq!(app.path_tool.point, Some(1));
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

        click(&mut h, &mut app, "###path-piece-1");
        click(&mut h, &mut app, "##path-remove-piece");
        assert_eq!(app.path_tool.doc.pieces.len(), 1);
        assert_eq!(app.path_tool.doc.recipe.pieces.len(), 1);
        assert!(h.scene.find("path-pane>###path-piece-1").is_err());
        let (picture, _) = h.scene.find("path-pane>###path-piece-0").unwrap();
        assert_eq!([picture[2] - picture[0], picture[3] - picture[1]], size::PATH_PICTURE);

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
