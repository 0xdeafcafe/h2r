//! Game > Inspect > VR (docs/apps/studio/design/vr.md): how the game is in a
//! headset. The document is one of four views: the open level through a
//! headset that is not there ([`look`]) or what a real one shows
//! ([`picture`]), a weapon in the hands ([`hold`]), the buttons
//! ([`controls`]) and the frames ([`frames`]). The panes beside it are the
//! view's own, in the same files and in [`headset`], [`comfort`] and
//! [`dials`].
//!
//! What it shows and edits is the app's (`app::vr_desk`), which `vr.*` works
//! on too; the link to the game is `play::vr` and what sits beside it.

mod comfort;
mod controls;
mod dials;
mod frames;
mod headset;
mod hold;
mod look;
mod picture;
#[cfg(test)]
mod tests;

use std::time::Instant;

use agent_proto_vr::VrStreamMeasureParams;
use dear_imgui_rs::{Key, MouseButton, Ui};

use super::model::free;
use crate::app::App;
use crate::app::shell::{LinkPage, Page};
use crate::app::vr_desk::dials::Group;
use crate::app::vr_desk::frames::Shown;
use crate::app::vr_desk::hold::{LookFrom, Moves, Point, Way, held_with};
use crate::app::vr_desk::wear::Shows;
use crate::app::vr_desk::{Ask, Fitting, See, View};
use crate::play::pair::Request;
use crate::play::vr::VrOp;
use crate::play::vr_bench::{Ab, BenchOp};
use crate::play::vr_editor::{EditorOp, KeysOp, plain_words};
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Change, Combo, Number};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words::paragraph;
use crate::ui::kit::{bar, form, live, menu, row, tabs, touch};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const NO_HOLD: &str = "No weapon has a grip yet";
const AGAINST_W: f32 = size::LIST_SIDE_MIN;

const VIEWS: [(&str, &str); 4] = [
    ("Look", "The open level through a headset, with comfort, the menu and the HUD (1)"),
    ("Weapons", "A weapon in the hands and its scope, moved by dragging (2)"),
    ("Controls", "What each button of the controllers does (3)"),
    ("Speed", "Find what delays frames in the VR stream (4)"),
];

const SEES: [(&str, &str); 5] = [
    ("Here", "Preview the open level without a headset. E cycles through views"),
    ("Eye", "What the left eye of the running game has. E goes to the next"),
    ("Both", "Both eyes of the running game, side by side. E goes to the next"),
    ("Body", "The player from outside, hands and gun. E goes to the next"),
    ("Wide", "The wide shot taken last. E goes to the next"),
];

const FROMS: [(&str, &str); 3] = [
    ("Outside", "The gun and its hands from any side. O goes to the next"),
    ("Eye", "From the headset's left eye, with the hands as they are held. O goes to the next"),
    ("Original", "The headset's eye beside the original's own first person. O goes to the next"),
];

const MOVES: [(&str, &str); 4] = [
    ("Rest", "Held still, with its points to drag. R goes to the next"),
    ("Reload", "Plays the reload over and over. R goes to the next"),
    ("Melee", "Plays the melee over and over. R goes to the next"),
    ("Throw", "Plays a grenade thrown over and over. R goes to the next"),
];

/// A key of the screen, the view it works in where it is one view's, and
/// what it does. The tools and their tooltips name the same ones.
const KEYS: [(Key, Option<View>, Does); 43] = [
    (Key::Key1, None, Does::View(View::Look)),
    (Key::Key2, None, Does::View(View::Weapons)),
    (Key::Key3, None, Does::View(View::Controls)),
    (Key::Key4, None, Does::View(View::Speed)),
    (Key::D, None, Does::Devices),
    (Key::Z, None, Does::PointerSize),
    (Key::S, None, Does::Start),
    (Key::V, None, Does::Stream),
    (Key::L, None, Does::Listen),
    (Key::M, None, Does::Measure),
    (Key::F12, None, Does::Shot),
    (Key::Escape, None, Does::Leave),
    (Key::E, Some(View::Look), Does::See),
    (Key::N, Some(View::Look), Does::Shows),
    (Key::O, Some(View::Look), Does::Both),
    (Key::H, Some(View::Look), Does::Hud),
    (Key::J, Some(View::Look), Does::Sit),
    (Key::C, Some(View::Look), Does::Centre),
    (Key::R, Some(View::Look), Does::Rest),
    (Key::U, Some(View::Look), Does::Stand),
    (Key::I, Some(View::Weapons), Does::Hud),
    (Key::Q, Some(View::Weapons), Does::Rest),
    (Key::J, Some(View::Weapons), Does::Sit),
    (Key::U, Some(View::Weapons), Does::Stand),
    (Key::N, Some(View::Weapons), Does::Shows),
    (Key::W, Some(View::Weapons), Does::Weapon),
    (Key::P, Some(View::Weapons), Does::Point),
    (Key::T, Some(View::Weapons), Does::NextWay),
    (Key::C, Some(View::Weapons), Does::CopyHold),
    (Key::O, Some(View::Weapons), Does::From),
    (Key::R, Some(View::Weapons), Does::Moves),
    (Key::G, Some(View::Weapons), Does::Give),
    (Key::B, Some(View::Weapons), Does::Set),
    (Key::H, Some(View::Weapons), Does::Worn),
    (Key::F, Some(View::Weapons), Does::Fit),
    (Key::X, Some(View::Controls), Does::Place),
    (Key::H, Some(View::Speed), Does::Still),
    (Key::K, Some(View::Speed), Does::Keep),
    (Key::Y, Some(View::Speed), Does::UndoMeasurement),
    (Key::A, Some(View::Speed), Does::Against),
    (Key::T, Some(View::Speed), Does::Trial),
    (Key::Comma, Some(View::Speed), Does::Late { back: true }),
    (Key::Period, Some(View::Speed), Does::Late { back: false }),
];

/// Something the screen does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    View(View),
    Devices,
    PointerSize,
    /// Start the chosen scene in VR.
    Start,
    /// The stream to the headset, on or off.
    Stream,
    /// Wait for a button of the controller for the picked action.
    Listen,
    /// Run the stand-in for a headset, or end it.
    Measure,
    /// A wide shot.
    Shot,
    See,
    /// The next of nothing, the menu and a cutscene.
    Shows,
    Both,
    Hud,
    /// The head of the stand-in as a seated one's, or a standing one's.
    Sit,
    Centre,
    /// The hands where they begin.
    Rest,
    /// Stand where the World looks.
    Stand,
    Weapon,
    Point,
    /// Held in one hand, two, or against the shoulder.
    Way(Way),
    NextWay,
    CopyHold,
    /// Where the gun is looked at from.
    From,
    /// What the hands do.
    Moves,
    /// Whose buttons are shown.
    Place,
    /// Put the weapon in the player's hands.
    Give,
    /// The player's own hands move the hold, in the headset.
    Worn,
    /// The other of the two sets of the reach.
    Set,
    Fit,
    /// The live frames stand still, or go on.
    Still,
    Keep,
    UndoMeasurement,
    Against,
    /// Measure as it is saved and as it is set, by the same motion.
    Trial,
    Late { back: bool },
    /// What waits, the picked frame, then the kept measurement.
    Leave,
}

/// Ask the game link for `what`, or say why it cannot be done.
fn ask(cx: &mut Cx<'_, '_>, what: Request) {
    match why_not(cx, &what) {
        Some(why) => cx.app.info(why),
        None => cx.studio.play.play.request(what),
    }
}

fn why_not(cx: &Cx<'_, '_>, what: &Request) -> Option<String> {
    let play = &cx.studio.play.play;
    let busy = || (matches!(what, Request::Vr(op) if *op != VrOp::CheckQuest) && play.vr.busy()).then_some("Waiting for the game");
    what.refusal(&play.displayed_link(cx.app)).or_else(busy).map(plain_words)
}

fn run(cx: &mut Cx<'_, '_>, does: Does) {
    let done = match does {
        Does::View(view) => {
            cx.app.vr_desk.view = view;
            Ok(())
        }
        Does::Devices => {
            headset::devices(cx);
            Ok(())
        }
        Does::PointerSize => cx.app.controls_open(crate::app::controls::View::Headset).map(|()| {
            let key = LinkPage::Controls.key();
            cx.actions.push(crate::app::Action::Go(crate::app::shell::Dest::Key(key.into())));
        }),
        Does::Start => {
            let (request, off) = headset::start(cx);
            match off {
                Some(why) => Err(why),
                None => {
                    cx.studio.play.play.request(request);
                    Ok(())
                }
            }
        }
        Does::Stream => {
            let on = cx.studio.play.play.vr.on();
            ask(cx, Request::Vr(if on { VrOp::Disable } else { VrOp::Enable { lan: false } }));
            Ok(())
        }
        Does::Listen => controls::listen(cx),
        Does::Measure => measure(cx),
        Does::Shot => picture::shot(cx),
        Does::See => {
            let desk = &mut cx.app.vr_desk;
            let n = See::ALL.iter().position(|s| *s == desk.see).unwrap_or(0);
            desk.see = See::ALL[(n + 1) % See::ALL.len()];
            Ok(())
        }
        Does::Shows => {
            let wear = &mut cx.app.vr_desk.wear;
            wear.show(Shows::ALL[(wear.shows as usize + 1) % Shows::ALL.len()]);
            Ok(())
        }
        Does::Both => {
            cx.app.vr_desk.wear.both ^= true;
            Ok(())
        }
        Does::Hud => {
            cx.app.vr_desk.wear.hud ^= true;
            Ok(())
        }
        Does::Sit => {
            let wear = &mut cx.app.vr_desk.wear;
            wear.sit(wear.head_m >= -0.2);
            Ok(())
        }
        Does::Centre => {
            crate::ui::kit::touch::acted("centre");
            cx.app.vr_desk.wear.centre();
            Ok(())
        }
        Does::Rest => {
            crate::ui::kit::touch::acted("rest");
            cx.app.vr_desk.wear.rest();
            Ok(())
        }
        Does::Stand => {
            crate::ui::kit::touch::acted("stand");
            cx.app.vr_stand()
        }
        Does::Weapon => {
            let desk = &mut cx.app.vr_desk;
            let names = &desk.hold.names;
            let at = names.iter().position(|n| Some(n) == desk.hold.weapon.as_ref());
            match names.get(at.map_or(0, |n| (n + 1) % names.len())).cloned() {
                Some(next) => desk.choose_weapon(&next),
                None => Err(NO_HOLD.into()),
            }
        }
        Does::Point => {
            let hold = &mut cx.app.vr_desk.hold;
            let has: Vec<Point> = hold.docs().map(|d| Point::ALL.into_iter().filter(|p| p.at(d).is_some()).collect()).unwrap_or_default();
            let at = has.iter().position(|p| *p == hold.point);
            if let Some(next) = has.get(at.map_or(0, |n| (n + 1) % has.len())) {
                hold.point = *next;
            }
            Ok(())
        }
        Does::Way(way) => hands(cx.app, way),
        Does::NextWay => match cx.app.vr_desk.hold.docs().map(Way::of) {
            Some(way) => hands(cx.app, Way::ALL[(way as usize + 1) % Way::ALL.len()]),
            None => Err("No weapon is open".into()),
        },
        Does::CopyHold => cx.app.vr_desk.copy_to_alike().map(|n| cx.app.info(format!("{n} more weapon{} held like it", if n == 1 { " is" } else { "s are" }))),
        Does::From => {
            let hold = &mut cx.app.vr_desk.hold;
            hold.from = LookFrom::ALL[(hold.from as usize + 1) % LookFrom::ALL.len()];
            Ok(())
        }
        Does::Moves => {
            let hold = &mut cx.app.vr_desk.hold;
            hold.play(Moves::ALL[(hold.moves as usize + 1) % Moves::ALL.len()], Instant::now());
            Ok(())
        }
        Does::Place => {
            controls::next_place(cx);
            Ok(())
        }
        Does::Give => {
            if let Some(name) = cx.app.vr_desk.hold.weapon.clone() {
                ask(cx, Request::VrEditor(EditorOp::Weapon(name)));
            }
            Ok(())
        }
        Does::Worn => {
            let on = !cx.app.vr_desk.fitting.on;
            match cx.studio.play.play.vr_fit_blocked(cx.app).filter(|_| on) {
                Some(why) => Err(why),
                None => {
                    cx.app.vr_desk.fitting = Fitting { on, ..Fitting::default() };
                    Ok(())
                }
            }
        }
        Does::Set => {
            if cx.studio.play.play.bench.current().is_some() {
                cx.app.vr_desk.choose_reach();
                ask(cx, Request::Bench(BenchOp::Ab(Ab::Toggle)));
                Ok(())
            } else {
                Err("The two sets are the running game's: start a VR test".into())
            }
        }
        Does::Fit => {
            let hold = &mut cx.app.vr_desk.hold;
            hold.from = LookFrom::Outside;
            hold.play(Moves::Rest, Instant::now());
            hold.orbit = None;
            cx.show_pane("grip");
            Ok(())
        }
        Does::Still => {
            let frames = &mut cx.app.vr_desk.frames;
            frames.hold(!frames.held());
            Ok(())
        }
        Does::Keep => {
            let desk = &mut cx.app.vr_desk;
            desk.frames.keep(desk.pacing.in_force).map(|_| ())
        }
        Does::UndoMeasurement => cx.app.vr_desk.frames.undo_measurement(),
        Does::Against => against(cx.app),
        Does::Trial => trial(cx),
        Does::Late { back } => {
            let found = cx.app.vr_desk.frames.next_late(back);
            if found { Ok(()) } else { Err(if back { "No late picture before it" } else { "No late picture after it" }.into()) }
        }
        Does::Leave => {
            leave(cx);
            Ok(())
        }
    };
    if let Err(why) = done {
        cx.app.info(crate::plain::told(&why));
    }
}

fn measure(cx: &mut Cx<'_, '_>) -> Result<(), String> {
    let desk = &mut cx.app.vr_desk;
    if !desk.frames.paired() {
        return Err("No game is running to measure: start a VR test".into());
    }
    let to = VrStreamMeasureParams { stop: desk.frames.measuring(), ..desk.frames.ask };
    to.check()?;
    desk.view = View::Speed;
    if to.stop {
        desk.stop_trial();
    }
    desk.ask(Ask::Measure(to));
    Ok(())
}

/// Two measurements by one motion, or the end of them.
fn trial(cx: &mut Cx<'_, '_>) -> Result<(), String> {
    let desk = &mut cx.app.vr_desk;
    if desk.trial.is_none() {
        desk.begin_trial(Instant::now())?;
        desk.view = View::Speed;
    } else if desk.frames.measuring() {
        return measure(cx);
    } else {
        desk.stop_trial();
    }
    Ok(())
}

fn hands(app: &mut App, way: Way) -> Result<(), String> {
    let hold = &app.vr_desk.hold;
    let docs = hold.docs().ok_or("No weapon is open")?;
    let to = held_with(docs, way, hold.held().map(|h| &**h))?;
    if hold.point.at(&to).is_none() {
        app.vr_desk.hold.point = Point::Hand;
    }
    app.vr_desk.settle();
    app.vr_desk.edit_docs(way.step(), to, false)
}

/// Hold the frames against the newest measurement that is not the one shown,
/// or against nothing.
fn against(app: &mut App) -> Result<(), String> {
    let frames = &mut app.vr_desk.frames;
    if frames.against.take().is_some() {
        return Ok(());
    }
    let other = |id: &str| !matches!(&frames.shown, Shown::Kept(on) if on == id);
    let newest = frames.runs.list().iter().filter(|e| other(&e.id)).max_by_key(|e| e.head.ended).map(|e| e.id.clone());
    frames.against = Some(newest.ok_or("Keep another measurement first")?);
    Ok(())
}

fn leave(cx: &mut Cx<'_, '_>) {
    if cx.studio.play.play.editor.keys.listening.is_some() {
        return ask(cx, Request::VrEditor(EditorOp::Keys(KeysOp::Cancel)));
    }
    let desk = &mut cx.app.vr_desk;
    if desk.action.take().is_some() {
        return;
    }
    if desk.view == View::Weapons && desk.hold.moves != Moves::Rest {
        return desk.hold.play(Moves::Rest, Instant::now());
    }
    if desk.view == View::Speed {
        if desk.frames.picked.is_some() {
            desk.frames.pick(None);
        } else {
            desk.frames.show(Shown::Live);
        }
    }
}

/// Something is held: a handle, a field or a key that moves a point. An
/// edit made now grows with the next.
fn holding(ui: &Ui) -> bool {
    let along = [Key::LeftArrow, Key::RightArrow, Key::UpArrow, Key::DownArrow, Key::PageUp, Key::PageDown];
    ui.is_mouse_down(MouseButton::Left) || ui.is_any_item_active() || along.into_iter().any(|k| ui.is_key_down(k))
}

/// Milliseconds, or a dash for a time nobody measured.
fn ms(v: Option<f32>) -> String {
    v.map_or_else(|| "-".into(), |v| if v >= 100.0 { format!("{v:.0}") } else { format!("{v:.1}") })
}

/// A row of plain words.
fn words_row(ui: &Ui, words: &str, ink: [f32; 4], w: f32) {
    Area::here(ui, [w, size::BAND]).draw(ui, |area| words_in(ui, area, words, ink));
}

fn words_in(ui: &Ui, area: Area, words: &str, ink: [f32; 4]) {
    let area = area.pad(Pad::sides(space::edge(), 0.0));
    let ([x, y], _) = area.corners();
    touch::text(ui, &crate::theme::paint(), x, y, area.height(), area.width(), ink, &crate::plain::shown(words));
}

fn in_room(cx: &mut Cx<'_, '_>, area: Area, draw: impl FnOnce(&mut Cx<'_, '_>)) {
    area.draw(cx.ui, |area| {
        let room = std::mem::replace(&mut cx.room, area.size());
        draw(cx);
        cx.room = room;
    });
}

fn picture_label(ui: &Ui, area: Area, name: &str, facts: &str) {
    let inset = area.pad(Pad::all(space::edge()));
    let chip = inset.stick(Stick::TopLeft, [inset.width(), size::CHIP]);
    if !chip.is_empty() {
        let ([x, _], [_, y]) = chip.corners();
        chip.draw(ui, |_| bar::facts(ui, [x, y], chip.width(), name, facts));
    }
}

/// Words as long as they need to be, down a pane.
fn note(ui: &Ui, words: &str) {
    crate::ui::kit::pane::inset(ui, ui.content_region_avail()[0], |w| paragraph(ui, words, t::DIM, w));
}

/// A name and what it is, on a line.
fn fact(ui: &Ui, id: &str, name: &str, value: &str, does: &str) {
    row::Row::new(&format!("vr-fact-{id}"), name).list().pitch(size::PROPERTY).note(value).does(does).says(ui);
}

/// A number of a pane: its name, its field and the mark that says it was
/// changed.
#[derive(Clone, Copy, Default)]
struct Num<'a> {
    id: &'a str,
    name: &'a str,
    does: &'a str,
    unit: &'a str,
    ends: [f32; 2],
    decimals: usize,
    /// What it is saved as; `None` for one that is never saved.
    was: Option<f32>,
    /// Words after the name's tooltip: what the game goes by.
    more: &'a str,
    off: Option<&'a str>,
}

impl Num<'_> {
    /// The new value, typed, dragged or put back.
    fn show(&self, ui: &Ui, v: f32) -> Option<f32> {
        let least = 0.1_f32.powi(self.decimals as i32);
        let differs = self.was.is_some_and(|was| (was - v).abs() >= least * 0.5);
        let was = self.was.map(|w| format!("{w:.*} {}", self.decimals, self.unit)).unwrap_or_default();
        let value = format!("{v:.*}", self.decimals);
        let mut to = v;
        let mut moved = false;
        let tip = Tip::new(self.name, self.does).note(self.more);
        let change = if differs { Change::Everywhere } else { Change::None };
        let property = Property { id: self.id, tip, change, was: &was, value: &value, fixed: self.was.is_none(), off: self.off, ..Property::default() };
        let hit = property.show(ui, |w, _| {
            moved = Number::new(self.id, tip, w).step(least, self.decimals).unit(self.unit).ends(self.ends).change(change).off(self.off).show(ui, &mut to);
        });
        if hit.reset {
            return self.was;
        }
        if let Some(copied) = hit.copied.and_then(|t| t.trim().parse::<f32>().ok()).filter(|v| v.is_finite()) {
            return Some(copied.clamp(self.ends[0], self.ends[1]));
        }
        moved.then_some(to)
    }
}

/// A band that folds what is under it, and `body` while it is open.
fn part(ui: &Ui, id: &str, words: &str, note: &str, open: &mut bool, body: impl FnOnce()) {
    form::band(ui, id, words, note, open);
    if *open {
        body();
    }
}

/// Buttons in a pane, set in from its edge and with room round them.
fn buttons(ui: &Ui, draw: impl FnOnce()) {
    crate::ui::kit::pane::inset(ui, ui.content_region_avail()[0], |_| draw());
}

/// What the game last refused, in plain words.
fn trouble(cx: &Cx<'_, '_>) -> Option<String> {
    let play = &cx.studio.play.play;
    let said = [(&play.editor.line, play.editor.error), (&play.vr.line, play.vr.error), (&play.bench.line, play.bench.error)];
    let game = said.into_iter().find(|(line, error)| *error && !line.is_empty()).map(|(line, _)| plain_words(line));
    game.or_else(|| cx.app.vr_desk.fitting.trouble.clone()).or_else(|| cx.app.vr_desk.trouble.clone())
}

#[derive(Default)]
pub(in crate::ui) struct Vr {
    visible: Option<View>,
    look: look::Look,
    picture: picture::Picture,
    hold: hold::Gun,
    frames: frames::Frames,
    headset: headset::Headset,
    controls: controls::Controls,
    comfort: comfort::Comfort,
    placed: dials::Placed,
}

impl Vr {
    // Menu, keys and vr.show all land on the same docks. Leave manual
    // changes to the dock layout alone until a different view is picked.
    fn show_view(&mut self, cx: &mut Cx<'_, '_>) {
        let view = cx.app.vr_desk.view;
        if self.visible == Some(view) {
            return;
        }
        let first = self.visible.replace(view).is_none();
        if first && view == View::Look {
            return;
        }
        let panes: &[&'static str] = match view {
            View::Look => &["headset", "comfort"],
            View::Weapons => &["weapons", "hold", "grip"],
            View::Controls => &["headset", "controls"],
            View::Speed => &["kept", "comfort", "late"],
        };
        for &id in panes {
            cx.show_pane(id);
        }
    }

    fn keys(&mut self, cx: &mut Cx<'_, '_>, document: bool) {
        let ui = cx.ui;
        let io = ui.io();
        if !cx.focused || !free(ui) || io.key_ctrl() || io.key_super() || io.key_alt() {
            return;
        }
        let view = cx.app.vr_desk.view;
        if view == View::Weapons && ui.is_key_pressed_with_repeat(Key::K, false) {
            self.look.toggle_hands();
        }
        for (key, only, does) in KEYS {
            if only.is_none_or(|v| v == view) && ui.is_key_pressed_with_repeat(key, false) {
                run(cx, if document && does == Does::CopyHold { Does::Centre } else { does });
            }
        }
        if document {
            match view {
                // Its arrows walk the stand-in ([`look`]).
                View::Look | View::Controls | View::Weapons => {}
                View::Speed => self.frames.steps(ui, cx.app),
            }
        }
    }

    fn left_tools(&mut self, cx: &mut Cx<'_, '_>, views: f32) {
        let ui = cx.ui;
        let mut asked = None;
        let [names, does] = [VIEWS.map(|v| v.0), VIEWS.map(|v| v.1)];
        if let Some(n) = tabs::choice(ui, "View", &names, &does, "vr-view", cx.app.vr_desk.view as usize, views) {
            asked = Some(Does::View(View::ALL[n]));
        }
        bar::gap(ui);
        // The game's tools are every view's, so they come before its own.
        asked = game_tools(cx).or(asked);
        bar::gap(ui);
        let more = match cx.app.vr_desk.view {
            View::Look => picture_tools(cx),
            View::Controls => controls::tools(cx),
            View::Weapons => hold_tools(cx),
            View::Speed => {
                let hit = frame_tools(cx);
                bar::gap(ui);
                let hit = frame_other_tools(cx).or(hit);
                frame_words(cx);
                hit
            }
        };
        if let Some(does) = more.or(asked) {
            run(cx, does);
        }
    }

    fn against_tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let frames = &mut cx.app.vr_desk.frames;
        bar::said(ui, "Against");
        bar::next(ui);
        let shown = frames.against.as_deref().and_then(|id| frames.runs.entry(id)).map_or("None", |e| e.head.name.as_str());
        let tip = Tip::new("Against", "Compares the stage medians with a saved measurement").key(Bound::Own("A"));
        let mut pick = None;
        bar::centred(ui, size::FIELD, || Combo::new("vr-against", tip, shown, AGAINST_W).list(ui, || {
            if menu::MenuRow::new("vr-against-none", "None").radio(frames.against.is_none()).show(ui) {
                pick = Some(None);
            }
            for entry in frames.runs.list().iter().filter(|e| !matches!(&frames.shown, Shown::Kept(on) if *on == e.id)) {
                let id = format!("vr-against-{}", entry.id);
                let active = frames.against.as_deref() == Some(entry.id.as_str());
                if menu::MenuRow::new(&id, &entry.head.name).radio(active).show(ui) {
                    pick = Some(Some(entry.id.clone()));
                }
            }
        }));
        if let Some(pick) = pick {
            frames.against = pick;
        }
    }
}

fn game_tools(cx: &mut Cx<'_, '_>) -> Option<Does> {
    let ui = cx.ui;
    let mut asked = None;
    let link = cx.studio.play.play.displayed_link(cx.app);
    if link.can_stop {
        if Tool::new("vr-stop", Icon::Stop, "Stop", "Ends the game ick started").show(ui) {
            cx.app.pairing.input.request_release();
            ask(cx, Request::Stop);
        }
    } else {
        let (_, off) = headset::start(cx);
        let does = "Starts the scene chosen under Headset, with VR on. The open document stays as it is";
        if Tool::new("vr-start", Icon::Play, "Start VR test", does).key(Bound::Own("S")).off(off.as_deref()).show(ui) {
            asked = Some(Does::Start);
        }
    }
    bar::next(ui);
    let on = cx.studio.play.play.vr.on();
    let off = why_not(cx, &Request::Vr(if on { VrOp::Disable } else { VrOp::Enable { lan: false } }));
    let does = "Draws both eyes and sends them to a headset on USB. Over the network is under Headset";
    if Tool::new("vr-stream", Icon::Headset, "Stream to the headset", does).key(Bound::Own("V")).switch(on).off(off.as_deref()).show(ui) {
        asked = Some(Does::Stream);
    }
    asked
}

fn picture_tools(cx: &mut Cx<'_, '_>) -> Option<Does> {
    let ui = cx.ui;
    let mut asked = None;
    if let Some(n) = tabs::switch(ui, "vr-see", &SEES, cx.app.vr_desk.see as usize) {
        cx.app.vr_desk.see = See::ALL[n];
    }
    bar::gap(ui);
    if cx.app.vr_desk.see == See::Here {
        return look::tools(cx);
    }
    let off = picture::no_shot(cx);
    let does = "Saves one wide picture from between the eyes, as the Picture pane sets it";
    if Tool::new("vr-shot", Icon::Picture, "Wide shot", does).key(Bound::Own("F12")).off(off).show(ui) {
        asked = Some(Does::Shot);
    }
    asked
}

/// All the preview controls share the Look pose and tuning history.
fn fit_dials(cx: &mut Cx<'_, '_>, sections: &mut [bool; 4]) {
    let ui = cx.ui;
    let [seat, rest @ ..] = sections;
    part(ui, "vr-seat", "Seat", "Stand-in", seat, || {
        let choices = [("Standing", "Stand at full height (J)"), ("Seated", "Lower the stand-in’s eyes (J)")];
        let wear = &mut cx.app.vr_desk.wear;
        let mut chosen = None;
        let tip = Tip::new("Position", "Shows the stand-in seated or standing");
        Property { id: "vr-position", tip, fixed: true, ..Property::default() }.show(ui, |_, _| {
            chosen = tabs::switch(ui, "vr-position", &choices, usize::from(wear.head_m < -0.2));
        });
        if let Some(position) = chosen {
            wear.sit(position == 1);
        }
        dials::rows(cx, Group::Height);
    });
    for (group, open) in Group::PLACED.into_iter().zip(rest) {
        dials::group(cx, group, open);
    }
}

fn desk_tools(cx: &mut Cx<'_, '_>, look: &mut look::Look) {
    let ui = cx.ui;
    let wear = cx.app.vr_desk.wear;
    let mut asked = None;
    let hud_w = crate::ui::kit::button::switch_width(ui, "HUD");
    let hands_w = crate::ui::kit::button::switch_width(ui, "Hands");
    bar::pane_bar(ui, "vr-desk-tools", cx.room[0], hud_w + hands_w + bar::NEXT, |end, _| {
        if end == bar::End::Right {
            bar::centred(ui, size::field(), || look.hands_switch(ui));
            bar::next(ui);
            let tip = Tip::new("HUD", "Show the HUD in the stand-in").key(Bound::Own("I"));
            let mut shown = wear.hud;
            if bar::centred(ui, size::field(), || crate::ui::kit::button::check(ui, "vr-desk-hud", &tip, &mut shown, false, None)) {
                asked = Some(Does::Hud);
            }
            return;
        }
        let views = [
            ("In play", "See the open level (N)"),
            ("Menu", "Place the menu in front of the stand-in (N)"),
            ("Cutscene", "See the cutscene panel (N)"),
        ];
        for (id, name, tip, key, act) in [
            ("vr-desk-stand", "Stand", "Stand under the World camera", "U", Does::Stand),
            ("vr-desk-centre", "Centre", "Face ahead at standing height", "C", Does::Centre),
            ("vr-desk-rest", "Reset hands", "Return the hands to their starting positions", "Q", Does::Rest),
        ] {
            let off = (act == Does::Stand && !cx.app.session.is_open()).then_some("Open a level to stand in it");
            let button = Button::new(id, name, tip).key(Bound::Own(key)).off(off);
            if bar::centred(ui, size::button(), || button.show(ui)) {
                asked = Some(act);
            }
            bar::next(ui);
        }
        bar::gap(ui);
        if let Some(n) = tabs::switch(ui, "vr-desk-shows", &views, wear.shows as usize) {
            cx.app.vr_desk.wear.show(Shows::ALL[n]);
        }
    });
    if let Some(does) = asked {
        run(cx, does);
    }
}

fn hold_tools(cx: &mut Cx<'_, '_>) -> Option<Does> {
    let ui = cx.ui;
    let hold = &mut cx.app.vr_desk.hold;
    if let Some(n) = tabs::switch(ui, "vr-from", &FROMS, hold.from as usize) {
        hold.from = LookFrom::ALL[n];
    }
    bar::gap(ui);
    if let Some(n) = tabs::switch(ui, "vr-moves", &MOVES, hold.moves as usize) {
        hold.play(Moves::ALL[n], Instant::now());
    }
    None
}

fn hold_actions(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let mut asked = None;
    let give = cx.app.vr_desk.hold.weapon.clone().map(|name| Request::VrEditor(EditorOp::Weapon(name)));
    let none = give.is_none().then_some(NO_HOLD);
    let off = give.as_ref().and_then(|r| why_not(cx, r));
    let give = give_button().key(Bound::Own("G")).off(off.as_deref().or(none));
    if bar::centred(ui, size::button(), || give.show(ui)) {
        asked = Some(Does::Give);
    }
    bar::next(ui);
    let on = cx.app.vr_desk.fitting.on;
    let off = cx.studio.play.play.vr_fit_blocked(cx.app).filter(|_| !on);
    let does = "The left hand moves it there: its trigger takes the gun, X sets its place, Y undoes";
    let fit = worn_button().does(does).key(Bound::Own("H")).tone(if on { Tone::Primary } else { Tone::Plain }).off(off.as_deref());
    if bar::centred(ui, size::button(), || fit.show(ui)) {
        asked = Some(Does::Worn);
    }
    bar::next(ui);
    if Tool::new("vr-fit", Icon::Fit, "Fit", "Frame the whole weapon at rest").key(Bound::Own("F")).off(none).show(ui) {
        crate::ui::kit::touch::acted("fit");
        asked = Some(Does::Fit);
    }
    if let Some(does) = asked {
        run(cx, does);
    }
}

fn give_button() -> Button<'static> {
    Button::new("vr-give", "Give to player", "Puts it in the player's hands in the running game").icon(Icon::Weapon)
}

fn worn_button() -> Button<'static> {
    Button::new("vr-worn", "Fit in headset", "").icon(Icon::Headset)
}

fn frame_tools(cx: &mut Cx<'_, '_>) -> Option<Does> {
    let ui = cx.ui;
    let frames = &mut cx.app.vr_desk.frames;
    let mut asked = None;
    let away = (frames.shown != Shown::Live).then_some("A kept measurement is shown");
    let held = frames.held();
    let (icon, does) = if held { (Icon::Play, "Lets the frames go on") } else { (Icon::Pause, "Stops the frames where they are, and stops asking the game") };
    if Tool::new("vr-still", icon, "Hold", does).key(Bound::Own("H")).switch(held).off(away).show(ui) {
        asked = Some(Does::Still);
    }
    bar::next(ui);
    let none = away.or(frames.live().rows.is_empty().then_some("There are no frames to keep"));
    if Tool::new("vr-keep", Icon::Save, "Keep frames", "Keeps the live frames as a measurement").key(Bound::Own("K")).off(none).show(ui) {
        asked = Some(Does::Keep);
    }
    bar::gap(ui);
    let told = frames.told();
    let late = &told.judged.late;
    for (id, icon, name, back, key) in [("vr-late-before", Icon::Back, "The late one before", true, ","), ("vr-late-after", Icon::Forward, "The late one after", false, ".")] {
        if Tool::new(id, icon, name, "Picks it, and says why it was late").key(Bound::Own(key)).off(late.is_empty().then_some("No picture came late")).show(ui) {
            asked = Some(Does::Late { back });
        }
        if back {
            bar::next(ui);
        }
    }
    asked
}

/// What is said of the frames, after every tool: words that come and go
/// push nothing.
fn frame_words(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let frames = &mut cx.app.vr_desk.frames;
    let told = frames.told();
    let late = &told.judged.late;
    if let Some(n) = late.iter().position(|l| Some(l.n) == frames.picked) {
        bar::gap(ui);
        bar::said(ui, &format!("Late picture {} of {}", n + 1, late.len()));
    }
    if let Some(left) = frames.left(Instant::now()) {
        bar::gap(ui);
        let which = cx.app.vr_desk.trial.as_ref().map_or("", |t| t.which());
        bar::said(ui, &format!("Measuring{which}, {} s left", left.as_secs()));
    }
}

fn frame_other_tools(cx: &mut Cx<'_, '_>) -> Option<Does> {
    let ui = cx.ui;
    let frames = &cx.app.vr_desk.frames;
    let mut asked = None;
    let undo = frames.undo_name();
    if Tool::new("vr-undo-measurement", Icon::Undo, "Undo", undo.unwrap_or("Undo a measurement edit"))
        .key(Bound::Own("Y")).off(undo.is_none().then_some("No measurement edit to undo")).show(ui)
    {
        asked = Some(Does::UndoMeasurement);
    }
    bar::gap(ui);
    let running = frames.left(Instant::now());
    let off = (!frames.paired()).then_some("No game is running: start a VR test");
    let (icon, name, does) = match running {
        Some(_) => (Icon::Stop, "End the measurement", "Ends the stand-in and keeps what it gave"),
        None => (Icon::Measure, "Measure without a headset", "The stand-in receives the stream and keeps the frames. Choose its settings under Measurements"),
    };
    if Tool::new("vr-measure", icon, name, does).key(Bound::Own("M")).on(running.is_some()).off(off).show(ui) {
        asked = Some(Does::Measure);
    }
    bar::next(ui);
    let desk = &cx.app.vr_desk;
    let on = desk.trial.is_some();
    let why = off.map(str::to_owned).or_else(|| desk.no_trial().filter(|_| !on));
    let does = "Measures as it is saved and as it is set here, by one motion, side by side";
    if Tool::new("vr-trial", Icon::Split, "Compare with what is saved", does).key(Bound::Own("T")).switch(on).off(why.as_deref()).show(ui) {
        asked = Some(Does::Trial);
    }
    asked
}

impl Screen for Vr {
    fn id(&self) -> &'static str {
        "vr"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Vr)
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let inspector = |id, words, icon| Pane::new(id, words, icon, Place::Right).size(size::VR_INSPECTOR);
        let mut panes = vec![
            Pane::new("headset", "Headset", Icon::Headset, Place::Left),
            Pane::new("motion", "Motion", Icon::Record, Place::Left),
            Pane::new("kept", "Measurements", Icon::Measure, Place::Left),
            Pane::new("weapons", "Weapons", Icon::Weapon, Place::Left),
            inspector("comfort", "Comfort", Icon::Settings),
            inspector("placed", "Menu and HUD", Icon::Layers),
            inspector("controls", "Controls", Icon::Controller),
            inspector("view", "Picture", Icon::Picture),
            inspector("hold", "Hold", Icon::Weapon),
        ];
        if app.vr_desk.view == View::Speed {
            panes.push(Pane::new("late", "Late pictures", Icon::Warning, Place::Foot).size(size::VR_LATE));
        } else {
            panes.push(inspector("stream", "Stream", Icon::Link));
        }
        if app.vr_desk.view == View::Weapons {
            panes.push(Pane::new("grip", "Grip", Icon::Weapon, Place::Foot).size(size::VR_GRIP));
        }
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some("headset"),
            Place::Right => Some("comfort"),
            _ => None,
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        let desk = &app.vr_desk;
        let changed = |on: bool| on.then(|| "changed".to_owned());
        match id {
            "kept" => Some(desk.frames.runs.list().len()).filter(|n| *n > 0).map(|n| n.to_string()),
            "comfort" => changed(desk.tuning.group_dirty(&Group::COMFORT) || desk.pacing_dirty() || desk.tuning.group_dirty(&[Group::Edges])),
            "placed" => changed(desk.tuning.group_dirty(&Group::PLACED)),
            "controls" => changed(desk.tuning.controls_dirty()),
            "weapons" => desk.hold.lacking.tags.as_ref().and_then(|t| t.as_ref().ok()).map(Vec::len).filter(|n| *n > 0).map(|n| format!("{n} without")),
            "hold" => changed(desk.reach_dirty() || desk.hold.dirty().next().is_some()),
            "stream" => changed(desk.pacing_dirty()),
            _ => None,
        }
    }

    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        if id != "grip" {
            return None;
        }
        let (weapon, open) = app.vr_desk.hold.front()?;
        let mut title = hold::weapon_name(weapon);
        if open.dirty() {
            title.push('*');
        }
        Some(title)
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        cx.app.vr_desk.look(Instant::now());
        self.keys(cx, false);
        match id {
            "headset" => self.headset.link(cx),
            "motion" => self.headset.motion(cx),
            "kept" => self.frames.kept(cx),
            "comfort" => self.comfort.draw(cx, self.frames.focus.take()),
            "placed" => self.placed.pane(cx),
            "weapons" => {
                if cx.app.vr_desk.view == View::Weapons {
                    headset::brief(cx);
                }
                let area = Area::here(cx.ui, cx.ui.content_region_avail());
                in_room(cx, area, |cx| self.hold.weapons(cx));
            }
            "grip" => {
                let io = cx.ui.io();
                if cx.focused && free(cx.ui) && !io.key_super() && !io.key_ctrl() && !io.key_alt() {
                    hold::nudge(cx.ui, cx.app);
                }
                self.hold.draw(cx);
            }
            "view" => self.picture.pane(cx),
            "hold" => self.hold.pane(cx),
            "stream" => self.frames.stream(cx),
            "late" => self.frames.late(cx),
            _ => self.controls.draw(cx),
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let view = cx.app.vr_desk.view;
        let hold = give_button().natural(cx.ui) + worn_button().natural(cx.ui) + size::TOOL + 2.0 * bar::next_width();
        let against = cx.ui.calc_text_size("Against")[0].ceil() + bar::next_width() + AGAINST_W;
        let right = match view {
            View::Weapons => hold,
            View::Speed => against,
            _ => 0.0,
        };
        // Beside the widest right end, the game's tools and the arrow: the
        // views fold into one field in all of them or in none.
        let beside = hold.max(against) + 2.0 * bar::gap_width() + 3.0 * size::TOOL + bar::next_width() + 2.0 * space::WORD;
        let views = (cx.room[0] - beside).max(size::COMBO_MIN);
        bar::tools(cx.ui, "vr-more", cx.room[0], right, |end, _| match (end, view) {
            (bar::End::Left, _) => self.left_tools(cx, views),
            (bar::End::Right, View::Weapons) => hold_actions(cx),
            (bar::End::Right, View::Speed) => self.against_tools(cx),
            (bar::End::Right, _) => {}
        });
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        interact::panel(ui, interact::Panel::Page);
        cx.app.vr_desk.look_document(Instant::now());
        self.show_view(cx);
        if !holding(ui) {
            cx.app.vr_desk.settle();
            cx.studio.play.play.vr.flush_wide();
        }
        self.keys(cx, true);
        let room = cx.room;
        let said: Vec<_> = trouble(cx).into_iter().map(|why| (Level::Warning, why)).collect();
        cx.room = live::above(ui, "vr-trouble", &said, room);
        match cx.app.vr_desk.view {
            View::Look if cx.app.vr_desk.see == See::Here => self.look.draw(cx),
            View::Look => self.picture.draw(cx),
            View::Weapons => {
                let mut dock = Dock::new(ui, Area::here(ui, cx.room));
                let tools = dock.cut(Edge::Bottom, Len::Is(size::PANE_TOOLS));
                in_room(cx, dock.rest(), |cx| self.picture.fitting(cx, &mut self.look));
                in_room(cx, tools, |cx| desk_tools(cx, &mut self.look));
            }
            View::Controls => self.controls.board(cx),
            View::Speed => self.frames.draw(cx),
        }
        cx.room = room;
    }

    fn status(&self, app: &App) -> Status {
        let desk = &app.vr_desk;
        let f = &desk.frames;
        let mut cells = Vec::new();
        if desk.view == View::Speed {
            let missed = match &f.shown {
                Shown::Live => f.live().head.missed,
                Shown::Kept(id) => f.runs.entry(id).map_or(0, |e| e.head.missed),
            };
            if missed > 0 {
                let does = "Frames between two reads of the game. Their times are not known, and none is made up";
                cells.push(Cell { id: "missed", words: format!("{missed} not read"), does, acts: false });
            }
            if f.held() && f.shown == Shown::Live {
                cells.push(Cell { id: "held", words: "Held".into(), does: "The frames stand still. Press to let them go on", acts: true });
            }
            if let Shown::Kept(id) = &f.shown
                && let Some(e) = f.runs.entry(id)
            {
                cells.push(Cell { id: "live", words: e.head.name.clone(), does: "A kept measurement is shown. Press to go back to the live frames", acts: true });
            }
        }
        if desk.fitting.on {
            let words = if desk.fitting.moving { "The left hand has the gun" } else { "Fitted in the headset" };
            cells.push(Cell { id: "worn", words: words.into(), does: "The player's hands move the hold. Press to end it", acts: true });
        }
        if desk.view == View::Weapons && let Some(headset) = desk.tour_headset.as_ref() {
            if desk.wear.head_m < -0.2 {
                cells.push(Cell { id: "seat", words: "Seated".into(), does: "The stand-in is seated", acts: false });
            }
            if headset.stream.on {
                cells.push(Cell { id: "connected", words: "Headset connected".into(), does: "The stand-in headset is streaming", acts: false });
            }
        }
        let unsaved = desk.unsaved();
        if !unsaved.is_empty() {
            cells.push(Cell { id: "unsaved", words: format!("Not saved: {}", unsaved.join(", ")), does: "Changed since content/vr was saved. Save writes it", acts: false });
        }
        let hint = match (desk.view, f.picked) {
            (View::Look, _) if desk.see == See::Here && !app.session.is_open() => "Choose a level to preview it, or select Weapons to adjust a grip.",
            (View::Look, _) if desk.see == See::Here => "Drag to look. Up and Down walk. Left and Right turn, or sidestep with Shift. Drag a hand to move it or hold Shift to turn it.",
            (View::Look, _) if desk.see == See::Body => "Drag to walk round the player, scroll to come closer.",
            (View::Look, _) => "Scroll to look closer. E goes to the next picture.",
            (View::Weapons, _) if desk.fitting.on => "In the headset: hold the left trigger and move the gun, X puts the left hand where it is, Y takes a step back.",
            (View::Weapons, _) if desk.hold.moves != Moves::Rest => "It plays over and over. Esc brings the points back.",
            (View::Weapons, _) => "Drag a point, with Shift along the barrel, or the ring to turn it. P picks the next, and the arrows, Page Up and Page Down move it.",
            (View::Controls, _) => "Drag an action onto a button. With Option it stays beside what is there. X goes from foot to vehicle to two weapons.",
            (View::Speed, None) => "Press a picture to see where its time went. Comma and full stop go from late one to late one.",
            (View::Speed, Some(_)) => "Comma and full stop move between late pictures. H follows the stream again.",
        };
        Status { hint: hint.into(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "worn" => cx.app.vr_desk.fitting = Fitting::default(),
            "held" => cx.app.vr_desk.frames.hold(false),
            "live" => cx.app.vr_desk.frames.show(Shown::Live),
            _ => {}
        }
    }
}
