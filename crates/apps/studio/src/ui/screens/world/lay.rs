//! Place's pane (docs/apps/studio/design/world.md, "Place"): the piece in
//! hand by its picture, how it lands, how each one differs, the area a
//! scatter lays over, what is like it, and how much room the level has.

use scenario_edit::{BlockKind, Role};

use super::{land, other_games};
use super::pieces;
use super::place::{Way, piece_words, preview};
use super::properties::shown;
use crate::app::App;
use crate::app::map_facts::limit_of;
use crate::app::piece_models::Model;
use crate::app::place_piece::{ALIKE, InHand};
use crate::app::place_tools::{AreaKind, Item};
use crate::app::world_tool::{self, PickFrom, WorldTool};
use crate::ui::kit::words::thousands;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::card::Card;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Combo, Limit, Number};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::{self, Len, Pad};
use crate::ui::screens::parts::inset;
use crate::ui::kit::tools::{self, Mark};
use crate::ui::place_tools;
use crate::ui::shell::Cx;
use crate::viewport::scatter::{MAX_JITTER, MAX_POINTS, Spec, Yaw};

const AREAS: [AreaKind; 4] = [AreaKind::Box, AreaKind::Circle, AreaKind::Volume, AreaKind::Flag];
const SCATTER_BLOCKS: [BlockKind; 9] = [
    BlockKind::Scenery, BlockKind::Crates, BlockKind::Weapons, BlockKind::Equipment,
    BlockKind::Vehicles, BlockKind::Machines, BlockKind::Creatures,
    BlockKind::StartingLocations, BlockKind::NetgameEquipment,
];

/// One of the pieces like the one in hand.
struct Like {
    id: String,
    name: String,
    why: String,
    icon: Icon,
}

pub(super) struct Lay {
    open: [bool; 5],
    launcher_open: bool,
    /// What is like the piece named, looked up once.
    like: Option<(String, Vec<Like>)>,
}

impl Default for Lay {
    fn default() -> Self {
        Self { open: [true; 5], launcher_open: true, like: None }
    }
}

/// Whether each new thing tips to lie on a slope. A scatter keeps its own.
pub(super) fn leans(cx: &Cx<'_, '_>) -> bool {
    if cx.app.place_scatters() { cx.app.place_tools.scatter.spec.align } else { cx.app.tool_options.snap_normal }
}

pub(super) fn set_leans(cx: &mut Cx<'_, '_>, on: bool) {
    if cx.app.place_scatters() {
        cx.app.place_tools.scatter.spec.align = on;
    } else {
        cx.app.tool_options.snap_normal = on;
        cx.app.tool_options.lean = 1.0;
    }
}

/// Whether each new thing faces its own way.
pub(super) fn turns(cx: &Cx<'_, '_>) -> bool {
    if cx.app.place_scatters() { cx.app.place_tools.scatter.spec.yaw == Yaw::Random } else { cx.app.tool_options.random[0] }
}

pub(super) fn set_turns(cx: &mut Cx<'_, '_>, on: bool) {
    if cx.app.place_scatters() {
        cx.app.place_tools.scatter.spec.yaw = if on { Yaw::Random } else { Yaw::Fixed(0.0) };
    } else {
        cx.app.tool_options.random[0] = on;
    }
}

/// A switch in a property's row. Whether it was flipped.
fn switch(cx: &Cx<'_, '_>, id: &str, name: &str, words: &str, does: &str, on: &mut bool, off: Option<&str>) -> bool {
    let mut flipped = false;
    land::property(cx.ui, id, Tip::new(name, does), None, |_| {
        flipped = button::toggle(cx.ui, &format!("{id}-on"), &Tip::new(words, does), on, false, off);
    });
    flipped
}

impl Lay {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, way: Way) {
        let ui = cx.ui;
        // A launcher acts on a selection, never on a new piece.
        if cx.app.session.selected().is_none() {
            cx.app.place_tools.launcher.picking = false;
            cx.app.place_tools.launcher.dragging = None;
        }
        let Some(id) = cx.app.world.piece.clone() else {
            let area = [ui.content_region_avail()[0], 6.0 * size::ROW + size::BUTTON];
            let act = Some(("Show the pieces", "Opens the Library at its pieces"));
            if feedback::empty(ui, "place-none", Icon::Crate, "Nothing in hand", "Pick a piece in the Library", act, area) {
                cx.app.world.pieces_asked = true;
            }
            if way == Way::Scatter {
                self.scatter(cx);
            }
            if cx.app.session.selected().is_some() {
                place_tools::launcher(ui, cx.app, &mut self.launcher_open);
            }
            return;
        };
        self.what(cx, &id);
        form::band(ui, "place-lands", "How it lands", "", &mut self.open[0]);
        if self.open[0] {
            lands(cx, way);
        }
        form::band(ui, "place-differs", "Each one differs", "", &mut self.open[1]);
        if self.open[1] {
            differs(cx, way);
        }
        if way == Way::Scatter {
            self.scatter(cx);
        } else {
            let mut start = false;
            if form::band(ui, "place-scatters", "Scatter", "", &mut start) {
                self.open[2] = true;
                cx.app.place_scatter(true);
            }
        }
        // Those like the one that was picked, whichever of them is next.
        let picked = cx.app.asset_picked().unwrap_or(&id).to_owned();
        self.like(cx, &picked);
        let kind = block_of(cx.app, &id);
        if let Some(kind) = kind {
            if limits_band(cx, "place-room", "", &mut self.open[4]) {
                room(cx, kind);
            }
        }
        // With a piece in hand only what throws has it: a lift or a pad.
        if let Some((block, index)) = cx.app.session.selected()
            && cx.app.launcher_info(block, index).is_ok_and(|info| info.phantom().is_some())
        {
            place_tools::launcher(ui, cx.app, &mut self.launcher_open);
        }
    }

    fn scatter(&mut self, cx: &mut Cx<'_, '_>) {
        form::band(cx.ui, "place-scatters", "Scatter", "", &mut self.open[2]);
        if self.open[2] {
            scatters(cx);
        }
    }

    /// The piece itself: a press asks for another.
    fn what(&mut self, cx: &mut Cx<'_, '_>, id: &str) {
        let ui = cx.ui;
        let entry = cx.app.palettes.held().and_then(|c| c.get(id).cloned());
        let picture = pieces::picture(cx, id);
        let other = match entry {
            Some(_) => None,
            None => other_games::known(cx, id),
        };
        let name = entry.as_ref().map(|e| e.name.clone()).or_else(|| other.as_ref().map(|o| o.name.clone())).unwrap_or_else(|| piece_words(id));
        let from = cx.app.palettes.held().zip(entry.as_ref()).map(|(c, e)| c.from(e)).or_else(|| other.as_ref().map(|o| o.from.clone())).unwrap_or_default();
        let icon = entry.as_ref().map(pieces::icon_of).or_else(|| other.as_ref().map(|o| o.icon)).unwrap_or(Icon::Crate);
        let tip = Tip::new(&name, "What the next press puts down. Press to pick another in the Library");
        let kind = block_of(cx.app, id).map_or("", |block| scenario_edit::layout::block(block).label);
        let note = preview::source(kind, &from);
        let mut facts = Vec::new();
        let model = world_tool::piece_block(id).is_none();
        if model {
            if let Some([x, y, z]) = entry.and_then(|e| e.extents) {
                let tip = Tip::new("Size", "How deep, wide and high it is, in world units");
                facts.push(("place-extents", tip, format!("{x:.1} × {y:.1} × {z:.1} units")));
            }
            let triangles = match cx.app.piece_model(id) {
                Model::Reading => {
                    crate::perf::keep_drawing("piece model");
                    "Reading it".to_owned()
                }
                Model::Ready(piece) => format!("{} triangles", thousands(piece.triangles())),
                Model::None(why) => format!("No model: {why}"),
            };
            facts.push(("place-triangles", Tip::new("Triangles", "How much there is to draw, at its finest"), triangles));
        }
        let card = Card { id: "place-piece", tip, note: &note, picture, icon, selected: false, off: None };
        if preview::show(ui, card, preview::Preview::Place(&facts)).is_some_and(|hit| hit.clicked || hit.return_pressed(ui)) {
            cx.app.world.pieces_asked = true;
        }
        if model {
            other_games::physics(cx, id);
        }
    }

    fn like(&mut self, cx: &mut Cx<'_, '_>, id: &str) {
        let ui = cx.ui;
        if self.like.as_ref().is_none_or(|(of, _)| of != id) {
            // Not kept until the palettes are read: there will be some then.
            let Some(catalogue) = cx.app.palettes.held() else { return };
            let found = catalogue.similar(id, ALIKE).unwrap_or_default();
            let like = found.into_iter().map(|s| Like { id: s.entry.id(), name: s.entry.name.clone(), why: s.why, icon: pieces::icon_of(s.entry) }).collect();
            self.like = Some((id.to_owned(), like));
        }
        let Some((_, like)) = self.like.as_ref().filter(|(_, like)| !like.is_empty()) else { return };
        form::band(ui, "place-like", "More like this", "", &mut self.open[3]);
        if !self.open[3] {
            return;
        }
        let mut take = None;
        inset(ui, Pad { top: space::GROUP, ..Pad::sides(space::EDGE, 0.0) }, |width| {
            layout::flow(ui, width, [space::EDGE; 2], &vec![size::PLACE_SUGGESTION; like.len()], |n, cell| {
                let one = &like[n];
                let picture = pieces::picture(cx, &one.id);
                let does = format!("Takes this one in hand: {}", one.why);
                let line = format!("place-like-{n}");
                let card = Card { id: &line, tip: Tip::new(&one.name, &does), note: &one.why, picture, icon: one.icon, selected: false, off: None };
                let hit = card.plain(ui, cell.size());
                if hit.clicked || hit.return_pressed(ui) {
                    take = Some(one.id.clone());
                }
            });
        });
        if take.is_some() {
            cx.app.world.piece = take;
        }
    }
}

/// The kind of thing piece `id` is in the level.
pub(super) fn block_of(app: &App, id: &str) -> Option<BlockKind> {
    if let Some(kind) = world_tool::piece_block(id) {
        return Some(kind);
    }
    let group = id.strip_prefix("tag:")?.split(':').next()?;
    app.placing_block(::tags::defs::parse_fourcc(group)?)
}

fn lands(cx: &mut Cx<'_, '_>, way: Way) {
    let scatter = way == Way::Scatter;
    let ground = if scatter { cx.app.place_tools.scatter.spec.ground } else { cx.app.tool_options.gravity };
    let tip = Tip::new("Rests on", "Lowers each new one onto the ground under it");
    let resting = ["Ground and structure", "Keep its height"];
    let mut picked = None;
    land::property(cx.ui, "place-ground", tip, None, |width| {
        let at = usize::from(!ground);
        picked = Combo::new("place-ground-on", tip, resting[at], width).choose(cx.ui, &resting, at);
    });
    if let Some(at) = picked {
        let ground = at == 0;
        if scatter {
            cx.app.place_tools.scatter.spec.ground = ground;
        } else {
            cx.app.tool_options.gravity = ground;
        }
    }
    if !scatter {
        let options = &mut cx.app.tool_options;
        let mut percent = if options.snap_normal { options.lean * 100.0 } else { 0.0 };
        let tip = Tip::new("Leans with slope", "At 0% it stands upright. At 100% it follows the slope");
        if land::number(cx.ui, "place-slope", tip, 0.0, &mut percent, |n| n.ends([0.0, 100.0]).step(0.5, 0).unit("%")) {
            options.snap_normal = percent > 0.0;
            options.lean = if options.snap_normal { percent / 100.0 } else { 1.0 };
        }
        let tip = Tip::new("Sinks in", "How far below the surface the base sits. Shift click keeps its height");
        land::number(cx.ui, "place-sink", tip, 0.0, &mut options.sink, |n| n.ends([0.0, 1.0]).step(0.01, 2).unit("units"));
        return;
    }
    let mut lean = leans(cx);
    let tip = Tip::new("Leans with slope", "Tips each new one to lie flat on a slope");
    land::property(cx.ui, "place-slope", tip, None, |_| {
        if button::tick(cx.ui, "place-slope-on", &tip, &mut lean, None) {
            set_leans(cx, lean);
        }
    });
}

fn differs(cx: &mut Cx<'_, '_>, way: Way) {
    let mut turn = turns(cx);
    if switch(cx, "place-turned", "Turn", "Any way round", "Turns each new one a different way", &mut turn, None) {
        set_turns(cx, turn);
    }
    if way != Way::Scatter {
        let off = (!cx.app.piece_scales()).then_some("Things of this kind have one size");
        let range = &mut cx.app.tool_options.piece_size;
        let tip = Tip::new("Size", "The smallest and largest size of the next piece, relative to its own size");
        land::property(cx.ui, "place-size", tip, None, |width| {
            layout::across(cx.ui, [width, size::FIELD], &[Len::REST; 2], space::ICON, |i, cell| {
                let (id, name) = [("place-size-low", "Smallest"), ("place-size-high", "Largest")][i];
                let field = Number::new(id, Tip::new(name, tip.does), cell.width())
                    .ends([0.1, 10.0]).step(0.01, 2).unit("×").off(off);
                if field.show(cx.ui, &mut range[i]) && range[0] > range[1] {
                    range[1 - i] = range[i];
                }
            });
        });
        let off = cx.app.pick_alike_off();
        let words = ["This piece only", "This and those like it"];
        let from = if off.is_some() { PickFrom::One } else { cx.app.world.pick_from };
        let at = PickFrom::ALL.iter().position(|f| *f == from).unwrap_or(0);
        let tip = Tip::new("Pick from", "What the next press puts down: this piece each time, or one of it and those under More like this, by chance");
        let mut asked = None;
        let was = (at != 0).then_some(words[0]);
        if land::property(cx.ui, "place-pick", tip, was, |width| {
            asked = Combo::new("place-pick-from", tip, words[at], width).off(off).choose(cx.ui, &words, at);
        }) {
            asked = Some(0);
        }
        if let Some(n) = asked {
            cx.app.pick_from(PickFrom::ALL[n]);
        }
        return;
    }
    let scales = match scatter_block(cx) {
        Some(block) => scenario_edit::layout::block(block).role(Role::Scale).is_some(),
        None => cx.app.piece_scales(),
    };
    let off = (!scales).then_some("Things of this kind have one size");
    let tip = Tip::new("Size", "How much larger or smaller than the thing itself one may be");
    let mut percent = cx.app.place_tools.scatter.spec.scale_jitter * 100.0;
    if land::number(cx.ui, "place-sizes", tip, 0.0, &mut percent, |n| n.ends([0.0, MAX_JITTER * 100.0]).step(0.5, 0).unit("%").off(off)) {
        cx.app.place_tools.scatter.spec.scale_jitter = percent / 100.0;
    }
}

fn scatters(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    if !cx.app.place_tools.scatter.brush.pieces.is_empty() {
        land::acts(ui, |w| {
            let one = Button::new("scatter-brush-one", "One thing", "Clear the brush mix and use the single piece below");
            if one.width(w).show(ui) {
                cx.app.place_tools.scatter.brush.pieces.clear();
            }
        });
    }
    let item = scatter_item(cx);
    let kind = cx.app.place_tools.scatter.kind;
    let at = AREAS.iter().position(|a| *a == kind).unwrap_or(0);
    let tip = Tip::new("Area", "Draw an area or use a trigger volume or flag in this level");
    if let Some(n) = land::choice(ui, "place-area", tip, &AREAS.map(AreaKind::label), at) {
        let tool = &mut cx.app.place_tools.scatter;
        (tool.kind, tool.region, tool.drawing) = (AREAS[n], None, None);
    }
    scatter_source(cx);

    let tool = &mut cx.app.place_tools.scatter;
    let tip = Tip::new("How many", "The same number whatever the area, or more over a larger one");
    if let Some(n) = land::choice(ui, "place-amount", tip, &["A number", "By the area"], usize::from(tool.by_density)) {
        tool.by_density = n == 1;
    }
    if tool.by_density {
        let tip = Tip::new("In 10 \u{d7} 10", "How many there are in each 10 by 10 units of ground");
        land::number(ui, "place-density", tip, 2.0, &mut tool.density, |n| n.ends([0.0, 100.0]).step(0.05, 1));
    } else {
        let mut count = tool.count as f32;
        let tip = Tip::new("Number", "How many are laid, where they all fit");
        if land::number(ui, "place-count", tip, 20.0, &mut count, |n| n.ends([1.0, MAX_POINTS as f32]).step(0.2, 0)) {
            tool.count = count.round().clamp(1.0, MAX_POINTS as f32) as usize;
        }
    }
    let usual = Spec::default();
    let tip = Tip::new("Apart", "The least there is between two of them");
    land::number(ui, "place-apart", tip, usual.spacing, &mut tool.spec.spacing, |n| n.ends([0.0, 25.0]).step(0.05, 1).unit("units"));
    let mut clear = (tool.spec.avoid > 0.0).then_some(tool.spec.avoid);
    let tip = Tip::new("Keeps clear", "The least there is between one of them and what is there already");
    if land::optional(ui, "place-clear", tip, "Of nothing", 1.0, &mut clear, |n| n.ends([0.01, 25.0]).step(0.05, 2).unit("units")) {
        tool.spec.avoid = clear.unwrap_or(0.0);
    }

    let hand = match item {
        Some(item) => cx.app.scatter_item_refusal(&item).map_or(Ok(InHand::Here(item)), Err),
        None => cx.app.piece_in_hand(),
    };
    let made = cx.app.place_points();
    let count = made.as_ref().map_or(0, |m| m.points.len());
    let waiting = match cx.app.place_tools.scatter.kind {
        AreaKind::Volume => "Choose a trigger volume and press Use",
        AreaKind::Flag => "Choose a flag and press Use",
        _ => "Drag over the ground to draw the area",
    };
    match (&hand, &made) {
        (Err(why), _) => land::say(ui, Level::Warning, why),
        (Ok(_), None) => land::say(ui, Level::Info, waiting),
        (Ok(_), Some(made)) => {
            if let Some(why) = made.short() {
                land::say(ui, Level::Warning, &why);
            }
        }
    }
    if matches!(hand, Ok(InHand::Away(_))) && count > 0 {
        land::say(ui, Level::Info, "This piece comes from another level. Save puts it in this level's package");
    }
    let off = match (&hand, count) {
        (Err(why), _) => Some(why.as_str()),
        (Ok(_), 0) => Some(if made.is_none() { waiting } else { "Choose an area with room for at least one piece" }),
        _ => None,
    };
    let (mut lay, mut again) = (false, false);
    land::action_row(ui, |room, buttons| {
        let half = land::half(room);
        let words = if count == 0 { "Place".to_owned() } else { format!("Place {count}") };
        lay = buttons.show(Button::new("place-lay", &words, "Puts them all down, as one step of Undo").tone(Tone::Primary).width(half).off(off));
        let seed = cx.app.place_tools.scatter.spec.seed;
        let tip = format!("Moves them all about, by the same rules. The same seed gives the same positions. Current seed: {seed}");
        again = buttons.show(Button::new("place-again", "Shuffle", &tip).width(half));
    });
    if again {
        cx.app.place_reroll();
    }
    if lay {
        let result = if let (Some(item), Some(made)) = (item, made) {
            cx.app.scatter_commit(&item, &made.points).map(|_| cx.app.place_reroll())
        } else {
            cx.app.place_scattered()
        };
        if let Err(why) = result {
            cx.app.error(why);
        }
    }
    land::action_row(ui, |w, row| {
        let button = Button::new("scatter-paint", "Paint pieces", "Opens Paint to lay pieces along a stroke").width(w);
        if row.show(button)
            && let Err(why) = cx.app.take_world_tool(WorldTool::Paint).and_then(|()| cx.app.paint_hold(Some(true)))
        {
            cx.app.info(why);
        }
    });
}

/// An existing scenario kind in hand uses the scenario's own palette or
/// copies a selected entry. A Library piece uses Place's import-aware path.
fn scatter_block(cx: &Cx<'_, '_>) -> Option<BlockKind> {
    cx.app.world.piece.as_deref().and_then(world_tool::piece_block).filter(|b| SCATTER_BLOCKS.contains(b))
}

fn scatter_item(cx: &mut Cx<'_, '_>) -> Option<Item> {
    let ui = cx.ui;
    let blocks = SCATTER_BLOCKS.map(|b| scenario_edit::layout::block(b).label);
    let current = scatter_block(cx);
    let at = current.and_then(|b| SCATTER_BLOCKS.iter().position(|k| *k == b)).unwrap_or(blocks.len());
    let name = blocks.get(at).copied().unwrap_or(if cx.app.world.piece.is_some() { "Piece in hand" } else { "Choose a kind" });
    let tip = Tip::new("Level entries", "Choose a kind from this level, or use a piece from the Library");
    land::property(ui, "scatter-block", tip, None, |w| {
        if let Some(n) = Combo::new("scatter-block", tip, name, w).choose(ui, &blocks, at) {
            cx.app.world.piece = Some(world_tool::block_piece(SCATTER_BLOCKS[n]));
        }
    });
    let block = scatter_block(cx)?;
    let mut item = cx.app.place_tools.scatter.item;
    if item.block != block || item.tag.is_some() || item.rock.is_some() {
        item = Item { block, ..Item::default() };
    }
    let selected = cx.app.session.selected().filter(|(kind, _)| *kind == block).map(|(_, i)| i);
    let can_copy = selected.is_some() || item.like.is_some();
    let tip = Tip::new("Copy", "Copies the selected entry at each point. Starts and item spawners need a copy");
    land::property(ui, "scatter-copy", tip, None, |w| {
        let pick = tools::ToolItem::new(Mark::Font(crate::theme::icon::COPY), "scatter-copy", tip.does)
            .on(item.like.is_some())
            .off(if can_copy { None } else { Some("Select an entry of this kind first") });
        let side = crate::ui::kit::tokens::density::control_h();
        layout::across(ui, [w, side.max(size::field())], &[Len::Is(side), Len::REST], space::ICON, |n, cell| {
            if n == 0 {
                if tools::icon_tool(ui, &pick) {
                    item.like = if item.like.is_some() { None } else { selected };
                }
            } else if let Some(i) = item.like {
                let name = cx.app.session.scenario().map_or_else(String::new, |s| s.label(block, i));
                let visible = crate::ui::kit::words::fit(ui, &name, cell.width());
                crate::ui::kit::field::Shown::new("scatter-copy-entry", tip.note(&name), &visible, cell.width()).show(ui);
            }
        });
    });
    if item.like.is_none() && scenario_edit::layout::block(block).role(Role::PaletteIndex).is_some()
        && let Some(scenario) = cx.app.session.scenario()
    {
        let names: Vec<_> = scenario.block(block).palette.iter().enumerate()
            .map(|(i, entry)| scenario.tag_name(entry.id).map_or_else(|| format!("Item {i}"), str::to_owned))
            .collect();
        let at = item.palette.unwrap_or_default();
        let current_name = names.get(at).map_or("Choose a palette item", String::as_str);
        let tip = Tip::new("Palette item", "The object from this level's palette to put at each point");
        let choices: Vec<_> = names.iter().map(String::as_str).collect();
        if choices.is_empty() {
            shown(ui, "scatter-palette", tip, "This palette is empty");
        } else {
            land::property(ui, "scatter-palette", tip, None, |w| {
                if let Some(i) = Combo::from_label("##scatter-palette", tip, current_name, w).choose(ui, &choices, at) {
                    item.palette = Some(i);
                }
            });
        }
    }
    cx.app.place_tools.scatter.item = item;
    Some(item)
}

/// Use the same region builders as the scenario and socket tools.
fn scatter_source(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let (volume, total, name, empty) = match cx.app.place_tools.scatter.kind {
        AreaKind::Volume => (true, cx.app.session.volumes().map_or(0, |v| v.triggers.len()), "Volume", "This level has no trigger volumes"),
        AreaKind::Flag => (
            false,
            cx.app.session.scenario().map_or(0, |s| s.block(BlockKind::NetgameFlags).len()),
            "Flag",
            "This level has no netgame flags",
        ),
        _ => return,
    };
    if total == 0 {
        land::say(ui, Level::Info, empty);
        return;
    }
    let tool = &mut cx.app.place_tools.scatter;
    tool.source = tool.source.min(total - 1);
    let tip = Tip::new(name, "Which entry of this level supplies the area, by its number");
    if let Some(i) = land::whole(ui, "scatter-source", tip, tool.source as u32, [0, (total - 1) as u32], "") {
        tool.source = i as usize;
    }
    let i = tool.source;
    land::action_row(ui, |w, row| {
        if row.show(Button::new("scatter-use", "Use", "Takes this entry's area as the area to fill").width(w)) {
            let region = if volume { cx.app.scatter_volume(i) } else { cx.app.scatter_flag(i) };
            match region {
                Ok(region) => cx.app.place_tools.scatter.region = Some(region),
                Err(why) => cx.app.error(why),
            }
        }
    });
}

/// How many of its kind the level has, and what it can hold.
fn room(cx: &mut Cx<'_, '_>, kind: BlockKind) {
    let ui = cx.ui;
    let def = scenario_edit::layout::block(kind);
    let have = cx.app.session.scenario().map_or(0, |s| s.block(kind).len());
    let limit = |id: &str, tip: Tip<'_>, most: usize| {
        land::property(ui, id, tip, None, |width| {
            Limit { id: &format!("{id}-of"), tip, now: have, most, width }.show(ui);
        });
    };
    let name = if kind == BlockKind::NetgameEquipment { "Come back" } else { def.label };
    let tip = Tip::new(name, "How many the whole level has, and the most the game holds");
    let told = limit_of(kind);
    let whole = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    if let Some(most) = told.map(|l| whole(l.here)).or(def.max_count) {
        limit("place-have", tip, most);
    } else {
        shown(ui, "place-have", tip, &thousands(have));
    }
    if let Some(l) = told {
        limit("place-xbox", Tip::new("On an Xbox", "How many of this kind the original game holds across the level"), whole(l.xbox));
        if let Some(left) = l.left(have as u64) {
            land::say(ui, Level::Warning, &format!("{left}."));
        }
    }
    if let Some(why) = cx.app.session.add_refusal(kind) {
        land::say(ui, Level::Warning, why);
    }
}

/// The heading of a level's limits, with a link to all of them. The browser
/// has no pane of them.
pub(super) fn limits_band(cx: &mut Cx<'_, '_>, id: &str, note: &str, open: &mut bool) -> bool {
    #[cfg(not(feature = "native"))]
    return form::band(cx.ui, id, "Limits", note, open);
    #[cfg(feature = "native")]
    {
        let ui = cx.ui;
        let link = format!("{id}-all");
        let all = Button::new(&link, "Show all", "Opens Limits: everything the level fills, beside an original Xbox").tone(Tone::Link).beside_field();
        let mut hit = false;
        form::band_with(ui, id, "Limits", note, open, all.natural(ui), || hit = all.show(ui));
        if hit {
            cx.app.show_limits(None);
        }
        *open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shell_tests::{Temp, level_app};
    use crate::app::Action;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button as Mouse, Step};
    use crate::ui::screens::world::tests::window;
    use crate::viewport::launch::Axis;
    use crate::viewport::scatter::Region;

    #[test]
    fn place_limits_follow_the_kind_in_hand() {
        assert_eq!(limit_of(BlockKind::Scenery).map(|l| l.xbox), Some(2000));
        assert_eq!(limit_of(BlockKind::NetgameEquipment).map(|l| l.xbox), Some(100));
        assert_eq!(limit_of(BlockKind::StartingLocations), None);
    }

    fn press(h: &mut Headless, app: &mut App, part: &str) {
        h.step(app, &Step::Click(part.to_owned(), Mouse::Left)).unwrap();
    }

    #[test]
    fn the_place_pane_aims_the_selected_launcher_with_no_piece_in_hand() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let temp = Temp::new("place-pane-launcher");
        let mut app = level_app(&temp.0);
        let picked = (BlockKind::Weapons, 0);
        app.dispatch(Action::MovePlacement { block: picked.0, index: picked.1, position: [0.0; 3], ypr: Some([0.0; 3]) });
        app.dispatch(Action::Select(Some(picked)));
        let mut h = window(&mut app, WorldTool::Place);

        assert!(app.world.piece.is_none());
        assert!(h.scene.find("pane-world-place>###place-launcher").is_ok());
        press(&mut h, &mut app, "pane-world-place>###launcher-pick");
        assert!(app.place_tools.launcher.picking);
        assert_eq!(app.place_tools.launcher.of, Some(picked));

        // The target completed by the picture's picker.
        app.place_tools.launcher.target = Some([12.0, 9.0, 0.0]);
        app.place_tools.launcher.picking = false;
        h.frames(&mut app, 2).unwrap();
        press(&mut h, &mut app, "pane-world-place>###launcher-axis-1");
        assert_eq!(app.place_tools.launcher.axis, Axis::Forward);
        press(&mut h, &mut app, "pane-world-place>###launcher-apex-auto");
        assert_eq!(app.place_tools.launcher.apex, Some(2.0));
        let shows_height = |h: &Headless| {
            h.scene.items.iter().any(|i| i.window.contains("pane-world-place") && i.label.ends_with("##launcher-apex"))
        };
        assert!(shows_height(&h));
        press(&mut h, &mut app, "pane-world-place>###launcher-apex-auto");
        assert_eq!(app.place_tools.launcher.apex, None);
        assert!(!shows_height(&h));
        press(&mut h, &mut app, "pane-world-place>###launcher-apex-auto");

        let rotation = |app: &App| {
            app.session.scenario().unwrap().get(picked.0, picked.1, "rotation").unwrap().as_vec3().unwrap()
        };
        let before = rotation(&app);
        press(&mut h, &mut app, "pane-world-place>Aim launcher##launcher-apply");
        assert_ne!(rotation(&app), before);
        assert_eq!(app.session.selected(), Some(picked));
        assert!(app.session.is_dirty());
        assert!(matches!(app.save_action(), Ok(Action::Save)));
        app.dispatch(Action::Undo);
        assert_eq!(rotation(&app), before);
    }

    #[test]
    fn the_scatter_form_shuffles_and_places_copies_as_one_edit() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let temp = Temp::new("place-pane-scatter-copy");
        let mut app = level_app(&temp.0);
        let picked = (BlockKind::Weapons, 0);
        app.dispatch(Action::SetAllowGrowth(true));
        app.dispatch(Action::Select(Some(picked)));
        let mut h = window(&mut app, WorldTool::Place);
        press(&mut h, &mut app, "tools-world>##place-scatter");
        app.world.piece = Some(world_tool::block_piece(picked.0));
        let tool = &mut app.place_tools.scatter;
        tool.region = Some(Region::Box { min: [-20.0, -20.0, 0.0], max: [20.0, 20.0, 4.0] });
        tool.spec.ground = false;
        tool.count = 4;
        h.frames(&mut app, 2).unwrap();

        press(&mut h, &mut app, "pane-world-place>###scatter-copy");
        assert_eq!(app.place_tools.scatter.item.like, Some(picked.1));
        assert!(h.scene.find("pane-world-place>###scatter-copy-entry").is_ok());
        let count = |app: &App| app.session.scenario().unwrap().block(picked.0).len();
        let before = count(&app);
        let seed = app.place_tools.scatter.spec.seed;
        press(&mut h, &mut app, "pane-world-place>###place-again");
        assert_ne!(app.place_tools.scatter.spec.seed, seed);
        assert_eq!(count(&app), before);
        press(&mut h, &mut app, "pane-world-place>###place-lay");
        assert_eq!(count(&app), before + 4);
        app.dispatch(Action::Undo);
        assert_eq!(count(&app), before);
    }
}
