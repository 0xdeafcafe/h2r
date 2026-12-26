//! Place's pane (docs/apps/studio/design/world.md, "Place"): the piece in
//! hand by its picture, how it lands, how each one differs, the area a
//! scatter lays over, what is like it, and how much room the level has.

use scenario_edit::BlockKind;

use super::land;
use super::pieces;
use super::place::{Way, piece_words};
use super::properties::shown;
use crate::app::piece_pictures::Model;
use crate::app::place_piece::InHand;
use crate::app::place_tools::AreaKind;
use crate::app::world_tool;
use crate::theme::thousands;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::card::{Card, SMALL};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::shell::Cx;
use crate::viewport::scatter::{MAX_JITTER, MAX_POINTS, Spec, Yaw};

/// Pictures in a row of "More like this", and how many there are.
const ACROSS: usize = 3;
const LIKE: usize = 6;
const AREAS: [AreaKind; 2] = [AreaKind::Box, AreaKind::Circle];
/// The room a scatter leaves round what is there, when it leaves any.
const CLEAR: f32 = 1.0;

/// One of the pieces like the one in hand.
struct Like {
    id: String,
    name: String,
    why: String,
    icon: Icon,
}

pub(super) struct Lay {
    open: [bool; 5],
    /// What is like the piece named, looked up once.
    like: Option<(String, Vec<Like>)>,
}

impl Default for Lay {
    fn default() -> Self {
        Self { open: [true; 5], like: None }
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
        waits(cx);
        let Some(id) = cx.app.world.piece.clone() else {
            let area = [ui.content_region_avail()[0], 6.0 * size::ROW + size::BUTTON];
            let act = Some(("Show the pieces", "Opens the Library at its pieces"));
            if feedback::empty(ui, "place-none", Icon::Crate, "Nothing in hand", "Pick a piece in the Library", act, area) {
                cx.app.world.pieces_asked = true;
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
            form::band(ui, "place-scatters", "Scatter", "", &mut self.open[2]);
            if self.open[2] {
                scatters(cx);
            }
        }
        self.like(cx, &id);
        let kind = block_of(cx, &id);
        if let Some(kind) = kind {
            form::band(ui, "place-room", "Room in the level", "", &mut self.open[4]);
            if self.open[4] {
                room(cx, kind);
            }
        }
    }

    /// The piece itself: a press asks for another.
    fn what(&mut self, cx: &mut Cx<'_, '_>, id: &str) {
        let ui = cx.ui;
        let entry = cx.app.palettes.held().and_then(|c| c.get(id).cloned());
        let picture = pieces::picture(cx, id);
        let name = entry.as_ref().map_or_else(|| piece_words(id), |e| e.name.clone());
        let size = entry.as_ref().map(pieces::note).unwrap_or_default();
        let icon = entry.as_ref().map_or(Icon::Crate, pieces::icon_of);
        let tip = Tip::new(&name, "What the next press puts down. Press to pick another in the Library");
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x, y + space::ICON]);
        let card = Card { id: "place-piece", tip, note: &size, picture, icon, selected: false, off: None };
        if card.row(ui, ui.content_region_avail()[0]).clicked {
            cx.app.world.pieces_asked = true;
        }
        if world_tool::piece_block(id).is_some() {
            return;
        }
        let words = match cx.app.piece_model(id) {
            Model::Reading => {
                crate::perf::keep_drawing("piece model");
                "Reading it".to_owned()
            }
            Model::Ready(piece) => thousands(piece.triangles()),
            Model::None(why) => format!("No model: {why}"),
        };
        shown(ui, "place-triangles", Tip::new("Triangles", "How much there is to draw, at its finest"), &words);
        if let Some(entry) = entry {
            shown(ui, "place-from", Tip::new("From", "The levels that have it"), &entry.maps.join(", "));
        }
    }

    fn like(&mut self, cx: &mut Cx<'_, '_>, id: &str) {
        let ui = cx.ui;
        if self.like.as_ref().is_none_or(|(of, _)| of != id) {
            // Not kept until the palettes are read: there will be some then.
            let Some(catalogue) = cx.app.palettes.held() else { return };
            let found = catalogue.similar(id, LIKE).unwrap_or_default();
            let like = found.into_iter().map(|s| Like { id: s.entry.id(), name: s.entry.name.clone(), why: s.why, icon: pieces::icon_of(s.entry) }).collect();
            self.like = Some((id.to_owned(), like));
        }
        let Some((_, like)) = self.like.as_ref().filter(|(_, like)| !like.is_empty()) else { return };
        form::band(ui, "place-like", "More like this", "", &mut self.open[3]);
        if !self.open[3] {
            return;
        }
        let [x, y] = ui.cursor_screen_pos();
        let gap = space::ICON;
        let across = ui.content_region_avail()[0] - 2.0 * space::EDGE - (ACROSS - 1) as f32 * gap;
        let w = (across / ACROSS as f32).floor().max(1.0);
        let mut take = None;
        for (n, one) in like.iter().enumerate() {
            let at = [x + space::EDGE + (n % ACROSS) as f32 * (w + gap), y + gap + (n / ACROSS) as f32 * (SMALL[1] + gap)];
            ui.set_cursor_screen_pos(at);
            let picture = pieces::picture(cx, &one.id);
            let does = format!("Takes this one in hand: {}", one.why);
            let line = format!("place-like-{n}");
            let card = Card { id: &line, tip: Tip::new(&one.name, &does), note: &one.why, picture, icon: one.icon, selected: false, off: None };
            if card.small(ui, w, "").clicked {
                take = Some(one.id.clone());
            }
        }
        end_at(ui, [x, y + 2.0 * gap + like.len().div_ceil(ACROSS) as f32 * (SMALL[1] + gap)]);
        if take.is_some() {
            cx.app.world.piece = take;
        }
    }
}

/// The kind of thing piece `id` is in the level.
fn block_of(cx: &Cx<'_, '_>, id: &str) -> Option<BlockKind> {
    if let Some(kind) = world_tool::piece_block(id) {
        return Some(kind);
    }
    let group = id.strip_prefix("tag:")?.split(':').next()?;
    cx.app.placing_block(::tags::defs::parse_fourcc(group)?)
}

fn lands(cx: &mut Cx<'_, '_>, way: Way) {
    let scatter = way == Way::Scatter;
    let mut ground = cx.app.tool_options.gravity || scatter;
    let off = scatter.then_some("A scatter always lies on the ground");
    if switch(cx, "place-ground", "Rests", "On the ground", "Lowers each new one onto the ground under it", &mut ground, off) {
        cx.app.tool_options.gravity = ground;
    }
    let mut lean = leans(cx);
    if switch(cx, "place-slope", "Leans", "With the slope", "Tips each new one to lie flat on a slope", &mut lean, None) {
        set_leans(cx, lean);
    }
    if !scatter {
        let mut onto = cx.app.tool_options.snap_markers;
        let does = "One put down near another thing's marker goes onto it, as a weapon onto a rack";
        if switch(cx, "place-onto", "Joins", "The marker near it", does, &mut onto, None) {
            cx.app.tool_options.snap_markers = onto;
        }
    }
}

fn differs(cx: &mut Cx<'_, '_>, way: Way) {
    let mut turn = turns(cx);
    if switch(cx, "place-turned", "Turn", "Any way round", "Turns each new one a different way", &mut turn, None) {
        set_turns(cx, turn);
    }
    if way != Way::Scatter {
        for (n, id, name, does) in [(1, "place-tilted", "Tilt", "Tips each new one forward or back"), (2, "place-rolled", "Roll", "Tips each new one to a side")] {
            let mut on = cx.app.tool_options.random[n];
            if switch(cx, id, name, "Any amount", does, &mut on, None) {
                cx.app.tool_options.random[n] = on;
            }
        }
        return;
    }
    let off = (!cx.app.piece_scales()).then_some("Things of this kind have one size");
    let tip = Tip::new("Size", "How much larger or smaller than the thing itself one may be");
    let mut percent = cx.app.place_tools.scatter.spec.scale_jitter * 100.0;
    if land::number(cx.ui, "place-sizes", tip, 0.0, &mut percent, |n| n.ends([0.0, MAX_JITTER * 100.0]).step(0.5, 0).unit("%").off(off)) {
        cx.app.place_tools.scatter.spec.scale_jitter = percent / 100.0;
    }
}

fn scatters(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let tool = &mut cx.app.place_tools.scatter;
    let at = AREAS.iter().position(|a| *a == tool.kind).unwrap_or(0);
    let tip = Tip::new("Area", "What a drag over the ground draws");
    if let Some(n) = land::choice(ui, "place-area", tip, &["Box", "Circle"], at) {
        (tool.kind, tool.region) = (AREAS[n], None);
    }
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
    if land::optional(ui, "place-clear", tip, "Of nothing", CLEAR, &mut clear, |n| n.ends([0.1, 25.0]).step(0.05, 1).unit("units")) {
        tool.spec.avoid = clear.unwrap_or(0.0);
    }

    let hand = cx.app.piece_in_hand();
    let made = cx.app.place_points();
    let count = made.as_ref().map_or(0, |m| m.points.len());
    match (&hand, &made) {
        (Err(why), _) => land::say(ui, Level::Warning, why),
        (Ok(_), None) => land::say(ui, Level::Info, "Drag over the ground to draw the area"),
        (Ok(_), Some(made)) => {
            if let Some(why) = made.short() {
                land::say(ui, Level::Warning, &why);
            }
        }
    }
    if matches!(hand, Ok(InHand::Away(_))) && count > 0 {
        land::say(ui, Level::Info, "They wait until the level is opened again: this piece comes from another one");
    }
    let off = match (&hand, count) {
        (Err(why), _) => Some(why.as_str()),
        (Ok(_), 0) => Some("Draw an area with ground in it first"),
        _ => None,
    };
    let (mut lay, mut again) = (false, false);
    land::acts(ui, |room| {
        let half = ((room - space::WORD) * 0.5).floor();
        let words = if count == 0 { "Place".to_owned() } else { format!("Place {count}") };
        lay = Button::new("place-lay", &words, "Puts them all down, as one step of Undo").tone(Tone::Primary).width(half).off(off).show(ui);
        ui.same_line_with_spacing(0.0, space::WORD);
        again = Button::new("place-again", "Shuffle", "Moves them all about, by the same rules").width(half).show(ui);
    });
    if again {
        cx.app.place_reroll();
    }
    if lay && let Err(why) = cx.app.place_scattered() {
        cx.app.error(why);
    }
}

/// How many of its kind the level has, and what it can hold.
fn room(cx: &mut Cx<'_, '_>, kind: BlockKind) {
    let ui = cx.ui;
    let def = scenario_edit::layout::block(kind);
    let have = cx.app.session.scenario().map_or(0, |s| s.block(kind).len());
    let words = match def.max_count {
        Some(most) => format!("{} of {}", thousands(have), thousands(most)),
        None => thousands(have),
    };
    shown(ui, "place-have", Tip::new(def.label, "How many the level has, and the most the game holds"), &words);
    if let Some(why) = cx.app.session.add_refusal(kind) {
        land::say(ui, Level::Warning, why);
    }
}

/// What was put down and is still to come, with the ways on from there.
fn waits(cx: &mut Cx<'_, '_>) {
    let count = cx.app.waiting_things();
    if count == 0 {
        return;
    }
    let ui = cx.ui;
    let last = cx.app.waiting().last().map(|w| w.id.clone());
    let words = if count == 1 {
        "One thing from another level waits: it stands here once this one is opened again".to_owned()
    } else {
        format!("{} things from other levels wait: they stand here once this one is opened again", thousands(count))
    };
    land::say(ui, Level::Info, &words);
    let again = cx.app.open_again();
    let off = again.is_none().then_some("This level is not of a package or a disc");
    let (mut open, mut back) = (false, false);
    land::acts(ui, |room| {
        let half = ((room - space::WORD) * 0.5).floor();
        open = Button::new("place-open", "Open again", "Opens this level again with them in it").width(half).off(off).show(ui);
        ui.same_line_with_spacing(0.0, space::WORD);
        back = Button::new("place-back", "Take back", "Forgets the last of them, and what was brought in for it").width(half).show(ui);
    });
    if open {
        cx.actions.extend(again);
    }
    if back
        && let Some(id) = last
        && let Err(why) = cx.app.unbring(&id)
    {
        cx.app.error(why);
    }
}
