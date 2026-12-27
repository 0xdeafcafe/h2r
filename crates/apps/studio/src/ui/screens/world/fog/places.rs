//! Mist in one place, in the Fog tool's bar and pane
//! (docs/apps/studio/design/fog.md, "Mist in one place"): what a press on the
//! ground makes, the brushes, the list of all the level's mist, and the
//! numbers of the picked one.

use content::fog_doc::place::MAX_PLACES;
use content::fog_doc::{Clip, Place, Shape};
use dear_imgui_rs::Ui;

use super::super::keyed::Hour;
use super::super::land;
use super::{body, number};
use crate::app::App;
use crate::app::level_fog::NOT_ON_THE_DISCS;
use crate::app::mist_places::{Brush, FogAction, SIZES, Way};
use crate::app::pools::words;
use crate::app::shortcuts::Command;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Number, TextField};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;

const SIZE_W: f32 = 96.0;

/// What is in hand: the bar's id, icon, name, what it does, and its key as
/// `app::shortcuts` has it.
const WAYS: [(Way, &str, Icon, &str, &str, &str); 5] = [
    (Way::Air, "fog-air-way", Icon::Fog, "Air", "The ring and the arrow in the picture: how far one sees, and how high the level's mist lies", "The level's air and mist"),
    (Way::Box, "fog-box", Icon::Marquee, "Box", "Drag on the ground: mist from the lowest ground in it up. Shift keeps it square", "Mist in a box"),
    (Way::Round, "fog-round", Icon::Target, "Round", "Drag on the ground, from one side of it to the other. Shift keeps it a circle", "Mist in a round"),
    (Way::Draw, "fog-draw", Icon::Lasso, "Draw", "Press for each corner. Return, a double click or the first corner closes it", "Mist in an outline"),
    (Way::Hollow, "fog-hollow", Icon::Fill, "Hollow", "Press in a low place: mist fills it up to where it would run over", "Fill a hollow with mist"),
];

const BRUSHES: [(Brush, &str, Icon, &str, &str, &str); 2] = [
    (Brush::Thicken, "fog-thicken", Icon::Paint, "Thicken", "Paints more of the picked mist, or new mist on the ground with none picked", "Thicken mist with the brush"),
    (Brush::Thin, "fog-thin", Icon::Eraser, "Thin", "Paints the picked mist away. With none picked it paints where there is to be no mist", "Thin mist with the brush"),
];

/// The tools of the bar.
pub(super) fn tools(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let (way, brush) = (cx.app.fog.placing.way, cx.app.fog.placing.brush);
    for (n, (of, id, icon, name, does, key)) in WAYS.into_iter().enumerate() {
        if n > 0 {
            bar::next(ui);
        }
        if Tool::new(id, icon, name, does).key(Bound::Panel(key)).on(brush.is_none() && of == way).show(ui) {
            cx.app.fog.placing.take(of);
        }
    }
    bar::gap(ui);
    for (n, (of, id, icon, name, does, key)) in BRUSHES.into_iter().enumerate() {
        if n > 0 {
            bar::next(ui);
        }
        if Tool::new(id, icon, name, does).key(Bound::Panel(key)).switch(brush == Some(of)).show(ui) {
            cx.app.fog.placing.flip(of);
        }
    }
    if brush.is_some() {
        bar::next(ui);
        bar::word(ui, "Size");
        let tip = Tip::new("Size", "How far the brush reaches from its middle").key(Bound::Own("[ ]"));
        let field = Number::new("fog-size", tip, SIZE_W).ends(SIZES).step(0.05, 2).unit("units");
        bar::centred(ui, size::FIELD, || field.show(ui, &mut cx.app.fog.placing.size));
    }
    bar::gap(ui);
}

/// What the status line says of what is in hand.
pub(super) fn hint(app: &App) -> Option<&'static str> {
    let placing = &app.fog.placing;
    if app.mist_off().is_some() {
        return None;
    }
    Some(match (placing.brush, placing.way) {
        (Some(Brush::Thicken), _) => "Paint mist on the ground. [ and ] change the brush's size.",
        (Some(Brush::Thin), _) => "Paint mist away. [ and ] change the brush's size.",
        (None, _) if app.placed_mist().is_some() => "Drag inside it to move it, its squares to shape it, and its arrows for its ceiling and floor.",
        (None, Way::Air) => return None,
        (None, Way::Box | Way::Round) => "Drag on the ground to lay mist.",
        (None, Way::Draw) => "Press for each corner. Return closes the outline.",
        (None, Way::Hollow) => "Press in a low place to fill it.",
    })
}

fn kind(place: &Place) -> String {
    let [wide, deep] = place.shape.frame().size;
    let what = if place.keeps_out { "keeps out" } else { place.shape.word() };
    format!("{what}, {wide:.1} by {deep:.1}")
}

/// What a row's menu asked for.
enum Do {
    Act(FogAction),
    Hide(bool),
    Only,
    OverAll,
    Key,
}

/// Every mist of the level, the one over all of it first. `off` is why those
/// that stand somewhere are not drawn.
pub(super) fn list(cx: &mut Cx<'_, '_>, off: Option<&str>) -> Result<(), String> {
    let ui = cx.ui;
    let picked = cx.app.placed_mist().map(|p| p.id.clone());
    let mut rows: Vec<(Option<String>, String, bool)> = Vec::new();
    if let Some(mist) = cx.app.level_mist() {
        rows.push((None, "whole level".to_owned(), mist.hidden));
    }
    rows.extend(cx.app.placed_mists().iter().map(|p| (Some(p.id.clone()), kind(p), p.hidden)));
    let mut done = Ok(());
    for (id, note, hidden) in rows {
        let part = id.as_ref().map_or_else(|| "fog-whole".to_owned(), |id| format!("fog-place-{id}"));
        let name = id.as_deref().map_or_else(|| "Over the level".to_owned(), words);
        let why = off.filter(|_| id.is_some());
        let skipped = id.is_some() && cx.app.game_skips_volumes();
        let (eye, does) = if hidden { ("Show", "Puts it back in the level") } else { ("Hide", "Takes it out of the level, here and in the game, and keeps it in the list") };
        let row = Row::new(&part, &name)
            .icon(if why.is_some() || skipped { Icon::Warning } else { Icon::Fog })
            .list()
            .selected(picked == id, cx.focused)
            .dim(hidden || why.is_some())
            .note(if hidden { "hidden" } else { &note })
            .does(why.unwrap_or(if skipped { NOT_ON_THE_DISCS } else { "Its numbers are under the list" }))
            .trail(Icon::Show, eye, does)
            .show(ui);
        if row.trail {
            done = done.and(cx.app.mist_hide(id.as_deref(), !hidden));
        } else if row.clicked || (row.at.asks_menu(ui) && picked != id) {
            cx.app.fog.placing.pick(id.clone());
        }
        if let Some(_menu) = menu::context(ui, &part, &row.at)
            && let Some(what) = row_menu(ui, cx.app, id.is_some(), hidden, off)
        {
            // The menu is of the row it is on.
            cx.app.fog.placing.pick(id.clone());
            done = done.and(match what {
                Do::Act(act) => cx.app.fog_act(&act),
                Do::Hide(hide) => cx.app.mist_hide(id.as_deref(), hide),
                Do::Only => cx.app.mist_only(id.as_deref()),
                Do::OverAll => cx.app.mist_over_all(),
                Do::Key => cx.app.mist_key_here(),
            });
        }
    }
    done
}

fn row_menu(ui: &Ui, app: &App, placed: bool, hidden: bool, off: Option<&str>) -> Option<Do> {
    let mut act = None;
    let mut line = |row: MenuRow<'_>, what: Do| {
        if row.show(ui) {
            act = Some(what);
        }
    };
    let (name, does) = if hidden { ("Show", "Puts it back in the level") } else { ("Hide", "Takes it out of the level and keeps it in the list") };
    line(MenuRow::new("fog-row-hide", name).does(does).icon(Icon::Show), Do::Hide(!hidden));
    line(MenuRow::new("fog-row-only", "Show nothing else").does("Hides all the others. Again, all are shown").key(Bound::Panel("Show only this mist, or all")), Do::Only);
    line(MenuRow::new("fog-row-key", "Key it here").does("Keeps all it is now at this hour").icon(Icon::Key).key(Bound::Panel("Key the mist at this hour")).off(off), Do::Key);
    let whole = (!placed).then_some("It lies over the whole level");
    menu::rule(ui);
    let key = Bound::Shell;
    line(MenuRow::new("fog-row-copy", "Copy").does("To paste in this level or in another").icon(Icon::Copy).key(key(Command::Copy)).off(whole), Do::Act(FogAction::Copy));
    let text = crate::ui::interact::system_text(ui).filter(|text| Clip::read(text).is_some());
    let none = off.or(text.is_none().then_some("No mist is copied"));
    line(MenuRow::new("fog-row-paste", "Paste").does("Puts what was copied beside where it was").icon(Icon::Paste).key(key(Command::Paste)).off(none), Do::Act(FogAction::Paste(text.unwrap_or_default())));
    let full = (app.placed_mists().len() >= MAX_PLACES).then_some("A level holds no more than this");
    line(MenuRow::new("fog-row-twice", "Duplicate").does("Another one like it, beside it").icon(Icon::Duplicate).key(key(Command::Duplicate)).off(whole.or(full)), Do::Act(FogAction::Duplicate));
    let has = app.level_mist().is_some().then_some("The level has a mist over all of it already");
    line(MenuRow::new("fog-row-all", "Lay it over the whole level").does("The same mist, without sides").off(whole.or(has)), Do::OverAll);
    menu::rule(ui);
    line(MenuRow::new("fog-row-remove", "Remove").does("Takes it out of the level").icon(Icon::Delete).key(key(Command::Delete)).danger().off(whole), Do::Act(FogAction::Remove));
    act
}

/// The picked one's name as it is typed.
#[derive(Default)]
pub(super) struct Picked {
    typed: Option<(String, String)>,
}

impl Picked {
    /// The numbers of the picked mist.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, was: &Place) -> Result<(), String> {
        let named = self.name(cx, &was.id);
        if named != Ok(false) {
            // Its numbers are under its other name from the next frame.
            return named.map(drop);
        }
        let ui = cx.ui;
        let hour = Hour { at: cx.app.mist_hour(), runs: cx.app.pairing.environment.playing(), keys: true };
        let mut now = was.clone();
        shape(ui, was, &mut now);
        let ground = was.ground.is_some();
        let mut on = ground;
        land::tick(ui, "fog-ground", "Lies", "On the ground", "It goes up and down with the ground, and its floor and ceiling are over it", &mut on);
        let mut out = was.keeps_out;
        if land::tick(ui, "fog-out", "Is", "Clear of mist", "It is no mist: it keeps the others out, as of a room", &mut out) {
            now.keeps_out = out;
        }
        lies(ui, &mut now, hour);
        if !now.keeps_out {
            let usual = cx.app.usual_mist().body;
            body(ui, &usual, &mut now.body);
        }
        let mut done = if now == *was { Ok(()) } else { cx.app.mist_put(now) };
        if on != ground {
            done = done.and(cx.app.mist_on_ground(on));
        }
        let paint = was.brushed.is_some() && !matches!(was.shape, Shape::Painted { .. });
        let (mut unpaint, mut remove) = (false, false);
        land::acts(ui, |w| {
            let half = land::half(w);
            if paint {
                unpaint = Button::new("fog-unpaint", "Take the paint off", "It is whole again, as it was before the brush").width(half).show(ui);
                ui.same_line_with_spacing(0.0, space::WORD);
            }
            let w = if paint { half } else { w };
            remove = Button::new("fog-remove", "Remove", "Takes it out of the level").key(Bound::Shell(Command::Delete)).tone(Tone::Danger).width(w).show(ui);
        });
        if unpaint {
            cx.app.fog_let_go();
            done = done.and(cx.app.mist_put(Place { brushed: None, ..was.clone() }));
        }
        if remove {
            done = done.and(cx.app.mist_take_out(&was.id));
        }
        done
    }

    /// What it is called, which Return keeps. Whether it has another name.
    fn name(&mut self, cx: &mut Cx<'_, '_>, id: &str) -> Result<bool, String> {
        let ui = cx.ui;
        let mut text = self.typed.take().filter(|(of, _)| of == id).map_or_else(|| words(id), |(_, text)| text);
        let tip = Tip::new("Name", "What it is called here and in the fog's file");
        let mut asked = None;
        land::property(ui, "fog-name", tip, None, |w| {
            TextField::new("fog-name", tip, "", w).show(ui, &mut text);
            if ui.is_item_active() {
                self.typed = Some((id.to_owned(), text.clone()));
            } else if ui.is_item_deactivated_after_edit() {
                asked = Some(text);
            }
        });
        match asked {
            Some(name) => cx.app.mist_rename(&name).map(|()| true),
            None => Ok(false),
        }
    }
}

/// How large it is and how it is turned, where that is two numbers and one.
fn shape(ui: &Ui, was: &Place, now: &mut Place) {
    let (Shape::Rectangle { size, turn, .. } | Shape::Round { size, turn, .. }) = &was.shape else { return };
    let (mut size, mut turn) = (*size, *turn);
    let sized = land::pair(ui, "fog-size-of", Tip::new("Size", "How wide and how long it is, before its turn"), &mut size);
    let turned = number(ui, "fog-turn", Tip::new("Turned", "It is the knob in the picture. Shift goes by 15 degrees there"), 0.0, &mut turn, [-180.0, 180.0], 0.5, "\u{b0}");
    if !sized && !turned {
        return;
    }
    let mut next = was.shape.turned(turn);
    if let Shape::Rectangle { size: held, .. } | Shape::Round { size: held, .. } = &mut next {
        *held = size.map(|s| s.clamp(0.1, 1e4));
    }
    // Turned it takes its paint along, and in another size the paint stays.
    *now = was.turned(turn).reshaped(next);
}

/// Where it lies and how thick it is.
fn lies(ui: &Ui, now: &mut Place, hour: Hour) {
    let over = if now.ground.is_some() { "units over the ground" } else { "units" };
    let whole = now.keeps_out;
    let tip = Tip::new("Floor", "It begins at this height. It is the arrow that points down");
    hour.number(ui, "fog-floor", tip, &mut now.floor, |n| n.step(0.05, 2).unit(over));
    let tip = Tip::new("Ceiling", "It goes up to this height. It is the arrow that points up").key(Bound::Own("Up Down"));
    hour.number(ui, "fog-ceiling", tip, &mut now.ceiling, |n| n.step(0.05, 2).unit(over));
    if !whole {
        hour.colour(ui, "fog-place-colour", Tip::new("Colour", "What it is seen in"), &mut now.colour);
        let tip = Tip::new("One sees", "How far off a thing is gone, for one who stands in it");
        hour.number(ui, "fog-place-sight", tip, &mut now.sight, |n| n.ends([0.5, 200.0]).step(0.05, 2).unit("units"));
    }
    let does = if whole { "How much of the others it keeps out" } else { "0 is none of it, 1 all of it. Keys make it come and go over the day" };
    hour.number(ui, "fog-place-amount", Tip::new("How much", does), &mut now.amount, |n| n.ends([0.0, 1.0]).step(0.005, 2));
    let tip = Tip::new("Thins over", "It is whole this far under its ceiling, and thins out from there up. More is a softer top");
    let mut soft = now.soft;
    number(ui, "fog-soft", tip, 0.6, &mut soft, [0.0, 40.0], 0.02, "units");
    now.soft = soft;
    if !matches!(now.shape, Shape::Painted { .. }) {
        let tip = Tip::new("Soft edge", "It comes in over this far inside its sides. It is the dashed line in the picture");
        let mut edge = now.edge;
        number(ui, "fog-edge", tip, 1.0, &mut edge, [0.0, 40.0], 0.02, "units");
        now.edge = edge;
    }
}
