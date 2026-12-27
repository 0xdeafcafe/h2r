//! The building in hand, at the right: its picture, what is done with it,
//! what can be pulled, what else fits, what is right and wrong with it, and
//! the buildings the map has.

use std::sync::Arc;

use building_chunks::Pulls;
use dear_imgui_rs::Ui;

use super::{OFFER, facts, picture, run, told};
use crate::app::App;
use crate::app::building::{Ask, COUNT, InHand, Like, Move, is_name, pulled};
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::card::{Card, SMALL, SMALL_PICTURE};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::TextField;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::world::{land, parts};
use crate::ui::shell::Cx;
use crate::viewport::building_tool::Asked;

/// A small card as wide as its picture is not pulled out of shape.
const FIT_W: f32 = SMALL_PICTURE[1] * 1.6;
const WAIT: &str = "Wait for the work that runs";

pub(super) struct Form {
    /// Which parts are open: what can be pulled, what fits, the checks, how
    /// it was made, and the map's.
    open: [bool; 5],
    /// Looking at it from higher up.
    above: bool,
}

impl Default for Form {
    fn default() -> Self {
        Self { open: [true, true, true, false, true], above: false }
    }
}

/// Two buttons side by side across the pane. `draw` has the width of one.
fn pair(ui: &Ui, draw: impl FnOnce(f32)) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0] - 2.0 * space::EDGE;
    ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
    draw(((w - space::WORD) * 0.5).floor().max(1.0));
    end_at(ui, [x, y + size::BUTTON + 2.0 * space::ICON]);
}

impl Form {
    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>, files: &[String]) {
        let ui = cx.ui;
        scroll(ui, "##building-pane", cx.room, || {
            match cx.app.building.hand().cloned() {
                Some(hand) => self.hand(cx, &hand),
                None => {
                    let room = [ui.content_region_avail()[0], 7.0 * size::ROW];
                    let act = Some(("Show buildings", "Brings the pane with the buildings to pick from in front"));
                    let hint = "Pick one under the picture";
                    if feedback::empty(ui, "building-none", Icon::Building, "No building is in hand", hint, act, room) {
                        cx.show_pane(OFFER);
                    }
                }
            }
            self.files(cx, files);
        });
    }

    fn hand(&mut self, cx: &mut Cx<'_, '_>, hand: &Arc<InHand>) {
        let ui = cx.ui;
        self.look(cx, hand);
        let j = &hand.held.judged;
        let ways = match (j.doors, j.openings.saturating_sub(j.doors)) {
            (0, 0) => "no openings".to_owned(),
            (doors, others) => format!("{doors} ways in, {others} other openings"),
        };
        parts::lines(ui, Icon::Measure, t::TEXT, &format!("{}, {ways}", facts(j)));
        if let Some(why) = cx.app.building.problem() {
            parts::lines(ui, Icon::Warning, t::TEXT, why);
        }
        name(ui, cx.app);
        acts(cx);

        form::band(ui, "building-parts", "Parts", "", &mut self.open[0]);
        if self.open[0]
            && let Some(asked) = handles(ui, hand, cx.app.building.is_busy())
        {
            run(cx.app, &asked);
        }
        self.fits(cx, hand);
        let wrong = hand.checks.iter().filter(|c| !c.ok).count();
        let note = if wrong > 0 { format!("{wrong} wrong") } else { String::new() };
        form::band(ui, "building-checks", "Checks", &note, &mut self.open[2]);
        if self.open[2] {
            for check in &hand.checks {
                let icon = if check.ok { Level::Done } else { Level::Warning }.icon();
                parts::lines(ui, icon, t::TEXT, &format!("{}: {}", check.name, check.says));
            }
        }
        form::band(ui, "building-made", "How it was made", "", &mut self.open[3]);
        if self.open[3] {
            let base = &hand.ready.styled.sources[hand.held.base].key;
            parts::lines(ui, Icon::Building, t::TEXT, &format!("Begun as {base}, as the game has it"));
            for did in hand.says() {
                parts::lines(ui, Icon::Extrude, t::TEXT, &did);
            }
        }
    }

    /// Its picture, from its front or from higher up.
    fn look(&mut self, cx: &mut Cx<'_, '_>, hand: &InHand) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let w = (ui.content_region_avail()[0] - 2.0 * space::EDGE).max(1.0);
        let h = (w / 1.6).round();
        let shown = picture(cx, "hand", hand.pictures[usize::from(self.above)].as_ref());
        let (name, does) =
            if self.above { ("From above", "Press to see it from its front") } else { ("From its front", "Press to see it from above") };
        ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
        let card = Card { id: "building-look", tip: Tip::new(name, does), note: "", picture: shown, icon: Icon::Building, selected: false, off: None };
        if card.plain(ui, [w, h]).clicked {
            self.above = !self.above;
        }
        end_at(ui, [x, y + h + 2.0 * space::ICON]);
    }

    /// What else fits at the handle that was asked for.
    fn fits(&mut self, cx: &mut Cx<'_, '_>, hand: &InHand) {
        let ui = cx.ui;
        let Some(fitting) = cx.app.building.fitting() else { return };
        let handle = fitting.handle.clone();
        let list: Vec<_> = fitting.list.iter().map(|(fit, shown)| (fit.step.says(), facts(&fit.held.judged), shown.clone())).collect();
        let at = hand.handles.iter().find(|h| h.id == handle).map(|h| hand.called(h)).unwrap_or_default();
        form::band(ui, "building-fits", "What fits", &at, &mut self.open[1]);
        if !self.open[1] {
            return;
        }
        if list.is_empty() {
            land::say(ui, Level::Info, "Nothing else of this style fits there");
            return;
        }
        let gap = space::ICON;
        let across = (((ui.content_region_avail()[0] - space::EDGE) / (FIT_W + gap)).floor() as usize).max(1);
        let [x, y] = ui.cursor_screen_pos();
        let off = cx.app.building.is_busy().then_some(WAIT);
        let mut pressed = None;
        for (n, (says, note, shown)) in list.iter().enumerate() {
            let picture = picture(cx, &format!("fit-{n}"), shown.as_ref());
            ui.set_cursor_screen_pos([x + space::EDGE + (n % across) as f32 * (FIT_W + gap), y + gap + (n / across) as f32 * (SMALL[1] + gap)]);
            let id = format!("building-fit-{n}");
            let tip = Tip::new(says, "Takes it for what is there now").note(note);
            let card = Card { id: &id, tip, note, picture, icon: Icon::Building, selected: false, off };
            if card.small(ui, FIT_W, "").clicked {
                pressed = Some(n);
            }
        }
        end_at(ui, [x, y + gap + list.len().div_ceil(across) as f32 * (SMALL[1] + gap)]);
        if let Some(n) = pressed.filter(|_| off.is_none()) {
            let done = cx.app.building_step(&handle, Move::Swap(n));
            told(cx.app, done);
        }
    }

    /// The buildings the map has a file of.
    fn files(&mut self, cx: &mut Cx<'_, '_>, files: &[String]) {
        if files.is_empty() {
            return;
        }
        let ui = cx.ui;
        form::band(ui, "building-files", "In this map", &files.len().to_string(), &mut self.open[4]);
        if !self.open[4] {
            return;
        }
        let off = cx.app.building.is_busy().then_some(WAIT);
        let mut pressed = None;
        for name in files {
            let id = format!("building-file-{name}");
            let on = cx.app.building.hand().is_some() && cx.app.building.name() == name;
            let row = Row::new(&id, name).icon(Icon::Building).selected(on, cx.focused).does("Takes the building in hand, to change it or stand it again");
            if row.off(off).show(ui).clicked {
                pressed = Some(name);
            }
        }
        if let Some(name) = pressed.filter(|_| off.is_none()) {
            let done = cx.app.building_open_file(name);
            told(cx.app, done);
        }
    }
}

/// What its file is called.
fn name(ui: &Ui, app: &mut App) {
    let mut name = app.building.name().to_owned();
    let tip = Tip::new("Name", "What the building's file in the map is called").note("Small letters, digits and dashes");
    let mut changed = false;
    land::property(ui, "building-name", tip, None, |w| changed = TextField::new("building-name-field", tip, "A name", w).show(ui, &mut name));
    if changed {
        app.building.rename(name);
    }
}

/// What is done with the building as a whole.
fn acts(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let tool = &cx.app.building;
    let (busy, stands, as_is) = (tool.is_busy(), tool.stands().is_some(), tool.is_as_it_stands());
    let bad_name = (!is_name(tool.name())).then(|| "Give it a name of small letters, digits and dashes".to_owned());
    let place_off = if busy {
        Some(WAIT.to_owned())
    } else if as_is {
        Some("The level has it just as it is".into())
    } else {
        bad_name.clone().or_else(|| cx.app.building_place_off())
    };
    let save_off = if busy { Some(WAIT.to_owned()) } else { bad_name };
    let busy = busy.then_some(WAIT);
    pair(ui, |w| {
        let (words, does) = if stands {
            ("Update", "Builds the map again with the building as it is now")
        } else {
            ("Place", "Builds the map again with the building in it, and joins the ground to it")
        };
        if Button::new("building-place", words, does).tone(Tone::Primary).width(w).off(place_off.as_deref()).show(ui) {
            let done = cx.app.building_stand();
            if let Some(why) = told(cx.app, done).and_then(|placed| placed.apart) {
                cx.app.info(format!("The ground does not meet the building: {why}"));
            }
        }
        ui.same_line_with_spacing(0.0, space::WORD);
        let off = busy.or((!stands).then_some("It is not in the level yet"));
        if Button::new("building-another", "Place another", "Leaves this one where it is, and gives you one more to put down").width(w).off(off).show(ui) {
            cx.app.building.stand_another();
        }
    });
    pair(ui, |w| {
        if Button::new("building-like", "More like this", "Makes other buildings that go on from this one").width(w).off(busy).show(ui) {
            let seed = cx.app.building.offer().seed.wrapping_add(1);
            let ask = Ask { seed, count: COUNT, like: Some(Like::Hand), ..Ask::default() };
            let done = cx.app.building_offer(None, ask);
            if told(cx.app, done).is_some() {
                cx.show_pane(OFFER);
            }
        }
        ui.same_line_with_spacing(0.0, space::WORD);
        if Button::new("building-save", "Save", "Writes the building's file into the map's package").width(w).off(save_off.as_deref()).show(ui) {
            let done = cx.app.building_save(None, false);
            if let Some(at) = told(cx.app, done) {
                cx.app.info(format!("Saved {}", at.display()));
            }
        }
    });
}

/// A row for each handle: less, more, and what else fits.
fn handles(ui: &Ui, hand: &InHand, busy: bool) -> Option<Asked> {
    let mut asked = None;
    for handle in &hand.handles {
        let (name, id) = (hand.called(handle), format!("building-{}", handle.id));
        let does = match handle.pulls {
            Pulls::Joint => "It is open here, and another structure can close it",
            Pulls::Nothing => "Nothing repeats here, but something else may fit",
            Pulls::Bay | Pulls::Storey | Pulls::Stretch => "Drag its arrow on the picture, or press here",
        };
        land::property(ui, &id, Tip::new(&name, does), None, |w| {
            let [x, y] = ui.cursor_screen_pos();
            let mut from = x;
            if !matches!(handle.pulls, Pulls::Joint | Pulls::Nothing) {
                let wait = busy.then_some(WAIT);
                let steps = [
                    ("less", Icon::Remove, -1, handle.drops, "Nothing here can be left out"),
                    ("more", Icon::Add, 1, handle.adds, "Nothing more fits here"),
                ];
                for (way, icon, times, can, why) in steps {
                    ui.set_cursor_screen_pos([from, y]);
                    let (part, words) = (format!("{id}-{way}"), pulled(handle, times));
                    let off = wait.or((!can).then_some(why));
                    let tool = Tool::new(&part, icon, &words, "Changes the building here, as one step of Undo").side(size::FIELD).off(off);
                    if tool.show(ui) {
                        asked = Some(Asked::Pull(handle.id.clone(), times));
                    }
                    from += size::FIELD + space::ICON;
                }
            }
            ui.set_cursor_screen_pos([from, y]);
            let part = format!("{id}-fits");
            let fits = Button::new(&part, "What fits", "Shows what else of the style fits here");
            if fits.width((x + w - from).max(1.0)).beside_field().off(busy.then_some(WAIT)).show(ui) {
                asked = Some(Asked::Fits(handle.id.clone()));
            }
        });
    }
    asked
}
