//! Mist in one place, in the Fog tool's bar and pane
//! (docs/apps/studio/design/fog.md, "Mist in one place"): what a press on the
//! ground makes, the brushes, the list of all the level's mist, and the
//! numbers of the picked one.

use content::fog_doc::place::MAX_PLACES;
use content::fog_doc::{Clip, Place, Plan, Shape};
use dear_imgui_rs::Ui;
use sky_edit::day;

use super::super::keyed::{Hour, pointed};
use super::super::land;
use super::{Bands, Part, body, lower, number, patch_size};
use crate::app::App;
use crate::app::level_fog::NOT_ON_THE_DISCS;
use crate::app::mist_places::{Brush, FogAction, SIZES, Way};
use crate::app::pools::words;
use crate::app::shortcuts::Command;
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Button, Tool};
use crate::ui::kit::card::Card;
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Number, TextField};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Len, Pad, column};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::rename::Draft;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::world::swatch;
use crate::ui::shell::Cx;

/// What the mist over the whole level is called.
pub(super) const OVER_ALL: &str = "Ground mist";
/// A level has one, and it is one of [`MAX_PLACES`].
const HAS_ONE: &str = "The level has a mist over all of it already";
/// What a carried row's list is called.
const LIST: &str = "fog-list";
const FULL: &str = "A level holds no more than this";
const BRUSH_SIZE_WIDTH: f32 = 56.0;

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
    bar::next(ui);
    bar::word(ui, "Size");
    let tip = Tip::new("Size", "How many world units the brush reaches from its middle").key(Bound::Own("[ ]"));
    let field = Number::new("fog-size", tip, BRUSH_SIZE_WIDTH).ends(SIZES).step(0.05, 2);
    bar::centred(ui, size::field(), || field.show(ui, &mut cx.app.fog.placing.size));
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
        (None, _) if app.placed_mist().is_some_and(|p| matches!(p.shape, Shape::Rectangle { .. })) => {
            "Drag a corner or a side. Twice on an edge adds a corner. Shift keeps it square."
        }
        (None, _) if app.placed_mist().is_some() => "Drag inside it to move it, its squares to shape it, and its arrows for its ceiling and floor.",
        (None, Way::Air) => return None,
        (None, Way::Box | Way::Round) => "Drag on the ground to lay mist.",
        (None, Way::Draw) => "Press for each corner. Return closes the outline.",
        (None, Way::Hollow) => "Press in a low place to fill it.",
    })
}

/// Which mist the list's + is to add.
pub(super) enum Add {
    Whole,
    By(Way),
}

/// The + of the list. `off` is why the level can have none, and `volumes` why
/// there is none in one place.
pub(super) fn add(ui: &Ui, app: &App, off: Option<&str>, volumes: Option<&str>) -> Option<Add> {
    let mut asked = None;
    let open = Tool::new("fog-add-mist", Icon::Add, "Add mist", "Over the whole level, or in one place").off(off).show(ui);
    button::fly_out(ui, "fog-add-mist", open, || {
        let has = app.level_mist().is_some().then_some(HAS_ONE);
        if MenuRow::new("fog-add-whole", "Whole level").does("Up to one height, over the lowest ground").icon(Icon::Water).off(has).show(ui) {
            asked = Some(Add::Whole);
        }
        let full = (app.placed_mists().len() >= MAX_PLACES).then_some(FULL);
        for (way, id, icon, name, does, key) in WAYS.into_iter().filter(|w| w.0 != Way::Air) {
            if MenuRow::new(&format!("{id}-add"), name).does(does).icon(icon).key(Bound::Panel(key)).off(volumes.or(full)).show(ui) {
                asked = Some(Add::By(way));
            }
        }
    });
    asked
}

/// Lays the mist over the level, or takes in hand what puts one down.
pub(super) fn added(app: &mut App, what: Add) -> Result<(), String> {
    match what {
        Add::Whole => {
            app.fog.placing.pick(None);
            let mist = app.usual_mist();
            app.set_level_mist(Some(mist))
        }
        Add::By(way) => {
            app.fog.placing.take(way);
            Ok(())
        }
    }
}

pub(super) fn kind(place: &Place) -> String {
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
    KeyAll,
    Rename,
}

/// A mist as a row has it.
struct One {
    /// With none it is the one over the whole level.
    id: Option<String>,
    name: String,
    note: String,
    hidden: bool,
    /// What it is seen in at the hour that is shown. What keeps mist out has
    /// none.
    colour: Option<[f32; 3]>,
}

/// Every mist of the level, the one over all of it first.
fn all(app: &App) -> Vec<One> {
    let hour = app.mist_hour();
    let whole = app.level_mist().map(|mist| One {
        id: None,
        name: OVER_ALL.to_owned(),
        note: format!("up to {:.2}", day::at(&mist.height, hour)),
        hidden: mist.hidden,
        colour: Some(day::at(&mist.colour, hour)),
    });
    let placed = app.placed_mists().iter().map(|p| One {
        id: Some(p.id.clone()),
        name: words(&p.id),
        note: kind(p),
        hidden: p.hidden,
        colour: (!p.keeps_out).then(|| day::at(&p.colour, hour)),
    });
    whole.into_iter().chain(placed).collect()
}

/// The same under the Fog tool's row of the Level pane. `on` is whether the
/// tool is in hand, and `press` is given the one that was pressed.
pub(in crate::ui::screens::world) fn under_the_level(ui: &Ui, app: &App, on: bool, mut press: impl FnMut(Option<String>)) {
    let picked = app.placed_mist().map(|p| p.id.as_str());
    for one in all(app) {
        let id = one.id.as_deref();
        let part = id.map_or_else(|| "level-mist".to_owned(), |id| format!("level-mist-{id}"));
        let off = app.volumes_off().filter(|_| id.is_some());
        let row = Row::new(&part, &one.name);
        let row = one.colour.map_or(row.icon(Icon::Fog), |colour| row.swatch(colour));
        let hit = row
            .tree(2, None)
            .note(if one.hidden { "hidden" } else { &one.note })
            .dim(one.hidden || off.is_some())
            .selected(on && picked == id, false)
            .does(off.unwrap_or("Takes the Fog tool, with this mist picked"))
            .show(ui);
        if hit.clicked {
            press(one.id);
        }
    }
}

/// Every mist of the level. `off` is why those that stand somewhere are not
/// drawn.
pub(super) fn list(cx: &mut Cx<'_, '_>, off: Option<&str>, naming: &mut Option<Draft<String>>) -> Result<(), String> {
    let ui = cx.ui;
    let picked = cx.app.placed_mist().map(|p| p.id.clone());
    let mut done = Ok(());
    let w = ui.content_region_avail()[0];
    let (top, _) = Area::here(ui, [w, 0.0]).corners();
    let mut ground_row = None;
    let mut rows = all(cx.app);
    if rows.first().is_some_and(|one| one.id.is_none()) {
        rows.rotate_left(1);
    }
    for One { id, name, note, hidden, colour } in rows {
        if id.is_none() {
            ground_row = Some(Area::here(ui, [w, 0.0]).corners().1);
        }
        if let Some(draft) = naming.as_mut().filter(|draft| id.as_ref() == Some(&draft.of)) {
            if draft.row_checked(ui, "fog-place-rename", size::TABLE_ROW, |name| {
                cx.app.fog.placing.pick(id.clone());
                cx.app.mist_rename(name)
            }).is_some() {
                *naming = None;
            }
            continue;
        }
        let part = id.as_ref().map_or_else(|| "fog-whole".to_owned(), |id| format!("fog-place-{id}"));
        let why = off.filter(|_| id.is_some());
        let skipped = id.is_some() && cx.app.game_skips_volumes();
        let (eye, does) = if hidden { ("Show", "Puts it back in the level") } else { ("Hide", "Takes it out of the level, here and in the game, and keeps it in the list") };
        let row = Row::new(&part, &name).pitch(size::TABLE_ROW);
        let row = match colour {
            _ if why.is_some() => row.icon(Icon::Warning),
            Some(colour) => row.swatch_in(colour, size::FOG_SWATCH),
            None => row.icon(Icon::Fog),
        };
        let row = row
            .list()
            .selected(picked == id, cx.focused)
            .dim(hidden || why.is_some())
            .note(if hidden { "hidden" } else if id.is_none() { "whole level" } else { &note })
            .does(why.unwrap_or(match &id {
                Some(_) if skipped => NOT_ON_THE_DISCS,
                Some(_) => "Its colour, and what it is. Its numbers are under the list. Drag it up or down for its place here: mists that meet add up, whichever is higher",
                None => "Its colour, and how high it goes. Its numbers are under the list",
            }))
            .eye(!hidden, eye, does)
            .show(ui);
        if let Some(id) = &id {
            drag::carry(ui, &row.at, || Carried {
                what: Cargo::Entry { of: LIST.into(), key: id.clone() },
                name: name.clone(),
                icon: Icon::Fog,
                picture: None,
                count: 1,
            });
        }
        if row.trail {
            done = done.and(cx.app.mist_hide(id.as_deref(), !hidden));
        } else if row.clicked || (row.at.asks_menu(ui) && picked != id) {
            cx.app.fog.placing.pick(id.clone());
        }
        if row.rename && why.is_none() && let Some(id) = id.as_ref() {
            *naming = Some(Draft::new(id.clone(), &name));
            crate::perf::keep_drawing("mist rename");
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
                Do::KeyAll => cx.app.mist_key_all(),
                Do::Rename => {
                    if let Some(id) = id {
                        *naming = Some(Draft::new(id, &name));
                        crate::perf::keep_drawing("mist rename");
                    }
                    Ok(())
                }
            });
        }
    }
    let foot = ground_row.unwrap_or_else(|| Area::here(ui, [w, 0.0]).corners().1);
    let dropped = drag::land_between(ui, top, foot, size::TABLE_ROW, |c| match &c.what {
        Cargo::Entry { of, .. } if of == LIST => Some(Ok("Put it here in the list".into())),
        _ => None,
    });
    if let Some((slot, Carried { what: Cargo::Entry { key, .. }, .. })) = dropped {
        done = done.and(cx.app.mist_to(&key, slot));
    }
    drag::scroll_near_edge(ui);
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
    line(MenuRow::new("fog-row-key", "Key what changed").does("Keeps what you changed since it was picked at this hour").icon(Icon::Key).key(Bound::Panel("Key what changed in the mist")).off(off), Do::Key);
    line(MenuRow::new("fog-row-key-all", "Key all of it").does("Keeps all it is now at this hour").off(off), Do::KeyAll);
    let whole = (!placed).then_some("It lies over the whole level");
    menu::rule(ui);
    line(MenuRow::new("fog-row-rename", "Rename").does("Changes the mist name").key(Bound::Own("F2")).off(whole.or(off)), Do::Rename);
    let key = Bound::Shell;
    line(MenuRow::new("fog-row-copy", "Copy").does("To paste in this level or in another").icon(Icon::Copy).key(key(Command::Copy)).off(whole), Do::Act(FogAction::Copy));
    let text = crate::ui::interact::system_text(ui).filter(|text| Clip::read(text).is_some());
    let none = off.or(text.is_none().then_some("No mist is copied"));
    line(MenuRow::new("fog-row-paste", "Paste").does("Puts what was copied beside where it was").icon(Icon::Paste).key(key(Command::Paste)).off(none), Do::Act(FogAction::Paste(text.unwrap_or_default())));
    let full = (app.placed_mists().len() >= MAX_PLACES).then_some(FULL);
    line(MenuRow::new("fog-row-twice", "Duplicate").does("Another one like it, beside it").icon(Icon::Duplicate).key(key(Command::Duplicate)).off(whole.or(full)), Do::Act(FogAction::Duplicate));
    let has = app.level_mist().is_some().then_some(HAS_ONE);
    line(MenuRow::new("fog-row-all", "Lay it over the whole level").does("The same mist, without sides").off(whole.or(has)), Do::OverAll);
    menu::rule(ui);
    line(MenuRow::new("fog-row-remove", "Remove").does("Takes it out of the level").icon(Icon::Delete).key(key(Command::Delete)).danger().off(whole), Do::Act(FogAction::Remove));
    act
}

/// The picked one's name as it is typed, and the picture of its paint.
pub(super) struct Picked {
    typed: Option<Draft<String>>,
    paint: swatch::Made<(Plan, [f32; 3])>,
}

impl Default for Picked {
    fn default() -> Self {
        Self { typed: None, paint: swatch::Made::new("fog-paint-") }
    }
}

impl Picked {
    /// The bands of the picked mist. `volumes` is why it is not drawn.
    /// `dark` is set while its light is held off, and `within` to how far one
    /// sees in it while that is pointed at.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, was: &Place, volumes: Option<&str>, bands: &mut Bands, dark: &mut bool, within: &mut Option<f32>) -> Result<(), String> {
        let ui = cx.ui;
        if let Some(why) = volumes {
            if bands.band(ui, Part::Own, &words(&was.id), &kind(was)) {
                land::say(ui, Level::Info, &format!("It is kept, and not drawn: {}", lower(why)));
            }
            return Ok(());
        }
        let hour = Hour { at: cx.app.mist_hour(), runs: cx.app.pairing.environment.playing(), keys: true };
        let mut now = was.clone();
        let ground = was.ground.is_some();
        let (mut on, mut remove) = (ground, false);
        let mut renamed = false;
        let usual = cx.app.usual_mist().body;
        let open = bands.band_with(ui, Part::Own, &words(&was.id), "", size::TOOL, || {
            form::Settings::popup(ui, "fog-place-options", || {
                renamed = self.name(cx, &was.id);
                if renamed {
                    return;
                }
                shape(ui, was, &mut now);
                land::tick(ui, "fog-ground", "Lies", "On the ground", "It goes up and down with the ground, and its floor and ceiling are over it", &mut on);
                land::tick(ui, "fog-out", "Is", "Clear of mist", "It is no mist: it keeps the others out, as of a room", &mut now.keeps_out);
                if !now.keeps_out {
                    patch_size(ui, &usual, &mut now.body);
                }
                remove = MenuRow::from_label("Remove###fog-remove").does("Takes it out of the level").key(Bound::Shell(Command::Delete)).danger().show(ui);
            });
        });
        if renamed {
            return Ok(());
        }
        if remove {
            return cx.app.mist_take_out(&was.id);
        }
        if open {
            *within = lies(ui, &mut now, hour);
        }
        if !now.keeps_out {
            *dark = body(ui, bands, &usual, &mut now.body, cx.app.level_wind());
        }
        let brushed = self.painted(cx, was, bands);
        let left_out = left_out(was).join("\n");
        if bands.band_told(ui, Part::Game, "In a game", &left_out) {
            if cx.app.game_skips_volumes() {
                land::say(ui, Level::Warning, NOT_ON_THE_DISCS);
            } else {
                land::say(ui, Level::Info, "Retail shows one flat mist for a level. Evolve shows this one.");
            }
        }
        if let Some(brushed) = brushed {
            cx.app.fog_let_go();
            now.brushed = brushed;
        }
        let mut done = if now == *was { Ok(()) } else { cx.app.mist_put(now) };
        if on != ground {
            done = done.and(cx.app.mist_on_ground(on));
        }
        done
    }

    /// What the brush did, as a picture from over it with north up when it is
    /// not turned, and the buttons that make it even and take it off again.
    /// What it is to be instead.
    fn painted(&mut self, cx: &mut Cx<'_, '_>, was: &Place, bands: &mut Bands) -> Option<Option<Plan>> {
        let (ui, plan) = (cx.ui, was.brushed.as_ref()?);
        if !bands.band(ui, Part::Painted, "Painted", "1") {
            return None;
        }
        let colour = content::fog_doc::linear(day::at(&was.colour, cx.app.mist_hour()));
        let picture = self.paint.show(cx, &was.id, &(plan.clone(), colour), |(plan, colour)| {
            swatch::paint(|u, v| colour.map(|c| c * plan.at([u, 1.0 - v]) * 0.5))
        });
        let side = size::FOG_PAINT;
        // With no shape under it the paint is all there is.
        let all = matches!(was.shape, Shape::Painted { .. });
        let [thinnest, thickest] = plan.ends();
        let (mut fill, mut clear) = (false, false);
        let inset = space::EDGE + space::GROUP;
        column(ui, |body| {
            body.inset(Pad::sides(inset, 0.0), |body| {
                body.band(side, |row| {
                    let cells = row.columns(&[Len::Is(side), Len::REST], inset);
                    cells[0].draw(ui, |cell| {
                        let tip = Tip::new("Painted", "Lighter is thicker, where you painted");
                        Card { id: "fog-painted-preview", tip, note: "", picture, icon: Icon::Paint, selected: false, off: None }.plain(ui, cell.size());
                    });
                    cells[1].draw(ui, |_| {
                        column(ui, |body| {
                            body.put(|w| crate::ui::kit::words::paragraph(ui, "Thicker where you painted.", crate::ui::kit::words::Words::Label.colour(), w));
                            body.put(|_| bar::action_group_spaced(ui, space::FIELD, |buttons| {
                                let does = if all { "All of the box it was painted in is as thick as its thickest" } else { "All of it is as thick as its thickest" };
                                let even = (thinnest == thickest && thickest > 0.0).then_some("It is as thick all over");
                                fill = buttons.show(Button::new("fog-fill-paint", "Fill", does).beside_field().off(even));
                                let does = if all { "Takes the paint off. None of it is left until you paint more" } else { "Takes the paint off. It is whole again, as it was before the brush" };
                                let none = (all && thickest == 0.0).then_some("There is no paint on it");
                                clear = buttons.show(Button::new("fog-unpaint", "Clear", does).beside_field().off(none));
                            }));
                        });
                    });
                });
            });
        });
        // A shape without paint is even already.
        let even = |amount: f32| (all || amount != 1.0).then(|| Plan::even(amount));
        match (fill, clear) {
            (true, _) => Some(even(if thickest > 0.0 { thickest } else { 1.0 })),
            (_, true) => Some(even(if all { 0.0 } else { 1.0 })),
            _ => None,
        }
    }

    /// What it is called, which Return keeps. Whether it has another name.
    fn name(&mut self, cx: &mut Cx<'_, '_>, id: &str) -> bool {
        let ui = cx.ui;
        if self.typed.as_ref().is_none_or(|draft| draft.of != id) {
            self.typed = Some(Draft::new(id.to_owned(), &words(id)).unfocused());
        }
        let tip = Tip::new("Name", "What it is called here and in the fog's file");
        let mut finished = None;
        land::property(ui, "fog-name", tip, None, |w| {
            if let Some(draft) = &mut self.typed {
                let field = TextField::new("fog-name", tip, "", w);
                finished = draft.show_checked(ui, field, |name| cx.app.mist_rename(name));
            }
        });
        if finished.is_some() {
            self.typed = None;
        }
        matches!(finished, Some(Some(_)))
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

/// What a game lit as Retail leaves out of `place`, piece by piece. A map of
/// the disc leaves out as much in either light, for now.
pub(super) fn left_out(place: &Place) -> Vec<&'static str> {
    if place.keeps_out {
        return vec!["Its place: Retail has no holes in its mist"];
    }
    let body = &place.body;
    let keyed = place.floor.is_keyed() || place.ceiling.is_keyed() || place.sight.is_keyed() || place.amount.is_keyed() || place.colour.is_keyed();
    let torn = body.patches.torn > 0.0;
    [
        (true, "Its sides: Retail's mist covers all lower ground"),
        (true, "Its floor: Retail's mist has a ceiling alone"),
        (place.ground.is_some(), "The ground under it: Retail's mist is level"),
        (place.brushed.is_some(), "Your paint: Retail's mist is as thick all over"),
        (torn, "Its patches: Retail's mist is even"),
        (torn && body.drift.speed > 0.0, "Its drift: Retail's mist stands still"),
        (body.takes != 1.0, "The light it takes: Retail's mist has one colour in any light"),
        (body.shafts, "Shadows in it: Retail's mist has none"),
        (body.glow > 0.0, "Its glow: Retail's mist gives no light"),
        (keyed, "Its keys: Retail's mist is the same all day"),
    ]
    .into_iter()
    .filter_map(|(has, words)| has.then_some(words))
    .collect()
}

/// Where it lies and how thick it is. Answers how far one sees in it while
/// that is pointed at.
fn lies(ui: &Ui, now: &mut Place, hour: Hour) -> Option<f32> {
    let whole = now.keeps_out;
    if !whole {
        hour.colour(ui, "fog-place-colour", Tip::new("Colour", "What it is seen in"), &mut now.colour);
    }
    let (floor, ceiling) = if now.ground.is_some() {
        ("World units above the ground where the mist starts. It is the arrow that points down", "World units above the ground where the mist ends. It is the arrow that points up")
    } else {
        ("The mist's lower height in world units. It is the arrow that points down", "The mist's upper height in world units. It is the arrow that points up")
    };
    let tip = Tip::new("Floor", floor);
    hour.number(ui, "fog-floor", tip, &mut now.floor, |n| n.step(0.05, 2));
    let tip = Tip::new("Ceiling", ceiling).key(Bound::Own("Up Down"));
    hour.number(ui, "fog-ceiling", tip, &mut now.ceiling, |n| n.step(0.05, 2));
    let mut on = false;
    if !whole {
        let tip = Tip::new("See in it", "World units before a thing disappears in the mist for someone standing in it");
        on = pointed(ui, || {
            hour.number(ui, "fog-place-sight", tip, &mut now.sight, |n| n.ends([0.5, 200.0]).step(0.05, 2));
        });
    }
    let does = if whole { "How much of the others it keeps out" } else { "0 is none of it, 1 all of it. Keys make it come and go over the day" };
    hour.number(ui, "fog-place-amount", Tip::new("Amount", does), &mut now.amount, |n| n.ends([0.0, 1.0]).step(0.005, 2));
    let tip = Tip::new("Thins upwards", "It is whole this many world units under its ceiling, and thins from there up. More is a softer top");
    number(ui, "fog-soft", tip, 0.6, &mut now.soft, [0.0, 40.0], 0.02, "");
    if !matches!(now.shape, Shape::Painted { .. }) {
        let tip = Tip::new("Soft edge", "The world units it fades over inside its sides. It is the dashed line in the picture");
        number(ui, "fog-edge", tip, 1.0, &mut now.edge, [0.0, 40.0], 0.02, "");
    }
    on.then(|| day::at(&now.sight, hour.at))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_leaves_out_what_the_mist_has_and_nothing_else() {
        let shape = Shape::Rectangle { at: [0.0; 2], size: [4.0; 2], turn: 0.0 };
        let mut place = Place::new("mist-1", shape, 0.0, 1.0);
        (place.body.patches.torn, place.body.shafts) = (0.0, false);
        let plain = left_out(&place);
        assert_eq!(plain.len(), 2, "its sides and its floor: {plain:?}");
        (place.body.patches.torn, place.body.drift.speed, place.body.glow) = (0.5, 1.0, 0.2);
        let more = left_out(&place);
        for what in ["patches", "drift", "glow"] {
            assert!(more.iter().any(|line| line.contains(what)), "{what} is not in {more:?}");
        }
        assert!(more.iter().all(|line| line.chars().count() <= 90));
    }
}
