//! One thing's parts, its looks and what damage does to it
//! (docs/apps/studio/design/model.md): a vehicle, a weapon, a character, or
//! a model by itself. The picture ([`picture`]) with a table under it, of
//! the looks ([`looks`]), of the damage ([`damage`]) or of what it bumps
//! into things with ([`bumps`]), or with a part's shape in hand
//! ([`shape`]); what is picked at its right ([`side`]) and what it is made
//! of at its left ([`tree`]). How its pictures lie on it has the whole page
//! ([`lay`]).
//!
//! What it shows is the app's (`app::model_view`), which `model.setup.*`
//! and `model.damage.*` work on too. Every edit is one step of Undo. A thing
//! with no model yet has the ways to start one there ([`blank`]).

#[cfg(feature = "native")]
pub(super) mod source;

mod blank;
mod bring;
#[cfg_attr(not(feature = "native"), path = "no_build.rs")]
pub(super) mod build;
mod bumps;
mod clips;
mod damage;
mod lay;
mod looks;
pub(super) mod parts;
mod picture;
mod port;
mod shape;
mod side;
mod tree;

use std::rc::Rc;
use std::sync::Arc;

use dear_imgui_rs::{Key, StyleVar, Ui};
use map::TagId;

use self::parts::{Draft, Picking, WEAPONS, candidates, find, short, tidy};
use super::lit_by;
use super::tag;
use crate::app::frame;
use crate::app::model_damage::edit::Edit;
use crate::app::model_damage::hit::{Blow, Hurt};
use crate::app::model_damage::plan::{Plan, State};
use crate::app::model_damage::damage_of;
use crate::app::model_view::bench::Bench;
use crate::app::model_view::{Garment, Preset, Setup, SetupEdit, Shading};
use crate::app::shell::Page;
use crate::app::{Action, App, Doc};
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::form::Settings;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, keys, tabs};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

/// The lens of the page, and the tab of a tag it is.
const ID: &str = crate::fields::model_view::ID;
/// What the places of the panes are kept as while the Wrap bench is on.
const WRAP_PAGE: &str = "model-wrap";
const PREVIEW_CONTROL: f32 = size::MODEL_PREVIEW_CONTROL;

/// Whether what a model is lit by has room on the bar of the Wrap bench.
/// It is in Preview settings as well.
fn wrap_light(room: f32) -> bool {
    room >= 10.0 * PREVIEW_CONTROL
}

/// Show, the divider, the light switch and selector, and Run when it has a clock.
fn preview_tools_width(run: bool) -> f32 {
    let gap = bar::next_width();
    let divider = bar::gap_width();
    2.0 * PREVIEW_CONTROL + divider + size::TOOL + gap
        + if run { size::TOOL + gap } else { 0.0 }
}

const BENCHES: [(&str, &str); 5] = [
    ("Looks", "Which version of each part it wears, and what it carries. 1"),
    ("Damage", "How much each part holds, and what happens as it wears down. 2"),
    ("Shape", "The points, edges and faces of its parts. 3"),
    ("Wrap", "How its pictures lie on it, face by face. 4"),
    ("Bumps", "What other things hit when they meet it, and what shots hit. 5"),
];
const KEYS: [Key; 5] = [Key::Key1, Key::Key2, Key::Key3, Key::Key4, Key::Key5];
const MAIN_BENCHES: [(&str, &str); 4] = [BENCHES[0], BENCHES[1], BENCHES[2], BENCHES[4]];
const MAIN_BENCH_IDS: [&str; 4] = ["model-bench-0", "model-bench-1", "model-bench-2", "model-bench-4"];
const MAIN_BENCH_VALUES: [Bench; 4] = [Bench::Looks, Bench::Damage, Bench::Shape, Bench::Bumps];

/// A render model by itself has no looks or damage, and bumps into nothing.
const PLAIN: [(&str, &str); 3] = [("Model", "The model as it is. 1"), BENCHES[2], BENCHES[3]];

/// The pane a bench works in.
fn pane_of(bench: Bench) -> &'static str {
    ["looks", "damage", "properties", "properties", "bumps"][bench as usize]
}

/// The model as it is this frame.
struct Facts {
    tag: TagId,
    setup: Setup,
    plan: Option<Arc<Plan>>,
    hurt: Option<Arc<Hurt>>,
    /// Why its looks and its damage can't be changed.
    off: Option<String>,
    /// Why it takes no look more.
    full: Option<String>,
}

impl Facts {
    fn read(app: &mut App, tag: TagId) -> Result<Self, String> {
        let setup = app.model_setup(tag)?;
        if setup.target.hlmt.is_none() {
            let what = if setup.target.alone() { "A render model by itself" } else { "What is in your hands" };
            let off = Some(format!("{what} has no looks"));
            return Ok(Self { tag, off: off.clone(), full: off, setup, plan: None, hurt: None });
        }
        // One whose damage does not read still has its looks.
        let (plan, hurt) = app.model_hurt(tag).ok().unzip();
        let off = app.writable_hlmt(&setup).err();
        let full = off.clone().or_else(|| app.no_room_for_a_look(&setup));
        Ok(Self { tag, setup, plan, hurt, off, full })
    }

    fn off(&self) -> Option<&str> {
        self.off.as_deref()
    }

    /// Why another look can't be made.
    fn full(&self) -> Option<&str> {
        self.full.as_deref()
    }

    /// The look the picture wears.
    fn look(&self) -> Option<&crate::app::model_view::Variant> {
        self.setup.variants.get(self.setup.variant?)
    }
}

/// What is picked, and what the panes have in hand together.
#[derive(Default)]
struct Desk {
    part: Option<String>,
    /// The point picked in the tree, or among what a look carries.
    point: Option<String>,
    /// The state of the part whose step is picked.
    state: State,
    /// The tables go to what was picked somewhere else.
    go: bool,
    /// How much is left of each part stands over the picture.
    tags: bool,
    /// The look the others are compared with, by name; the usual one until
    /// another is picked.
    compare: Option<String>,
    /// A version the pointer is over, for the picture to try on.
    trying: Option<(String, Option<String>)>,
    /// What it is hit with, and what one hit takes.
    with: Option<(String, f32)>,
    /// A look that was just made, whose name is to be typed.
    fresh: Option<String>,
    /// Why the last edit was not done, until another is.
    refused: Option<String>,
    /// It was just given its model: what it still needs shows.
    brought: bool,
    /// What the damage page changes in the look shown changes in every look.
    every: bool,
    /// The thing that opens next, on its damage.
    hurt_next: Option<TagId>,
    draft: Draft,
    picking: Picking,
}

impl Desk {
    fn pick(&mut self, part: Option<String>) {
        if self.part != part {
            self.go = true;
        }
        (self.part, self.point) = (part, None);
    }

    /// Picks a point, and what is fitted to it.
    fn pick_point(&mut self, point: String) {
        self.go |= self.point.as_ref() != Some(&point);
        (self.part, self.point) = (None, Some(point));
    }

    fn said(&mut self, app: &mut App, why: &str) {
        app.info(why);
        self.refused = Some(why.to_owned());
    }

    /// Changes a look.
    fn edit(&mut self, app: &mut App, f: &Facts, edit: SetupEdit) {
        self.fresh = None;
        match app.model_setup_edit(f.tag, edit) {
            Ok(_) => self.refused = None,
            Err(why) => self.said(app, &why),
        }
    }

    /// Has the look shown wear these, or every look with [`Self::every`] on.
    fn dress(&mut self, app: &mut App, f: &Facts, garments: Vec<Garment>) {
        let looks = if self.every { f.setup.variants.len() } else { 0 };
        let all = (0..looks).flat_map(|index| garments.iter().map(move |g| Garment { index, ..g.clone() }));
        let all: Vec<Garment> = all.collect();
        self.edit(app, f, SetupEdit::Dress(if all.is_empty() { garments } else { all }));
    }

    /// Renames a look. The field that submitted the name shows any refusal.
    fn rename_look(&mut self, app: &mut App, f: &Facts, index: usize, name: &str) -> Result<(), String> {
        app.model_setup_edit(f.tag, SetupEdit::Rename { index, name: name.trim().to_owned() })?;
        self.fresh = None;
        self.refused = None;
        Ok(())
    }

    /// Changes the damage: in every look when a step is `new` or
    /// [`Self::every`] is on, else what the look shows changes in that look
    /// alone.
    fn damage(&mut self, app: &mut App, f: &Facts, new: bool, edits: &[Edit]) {
        match app.model_damage_edit(f.tag, None, new || self.every, edits) {
            Ok(_) => self.refused = None,
            Err(why) => self.said(app, &why),
        }
    }

    /// Goes to the thing that has look `index` with a health of its own,
    /// which it makes the first time.
    fn own_health(&mut self, app: &mut App, f: &Facts, index: usize, actions: &mut Vec<Action>) {
        match app.own_health(f.tag, index) {
            Ok(own) => {
                self.refused = None;
                if own.made {
                    let named = app.tags.tag(own.tag).map(|t| short(&t.name).to_owned()).unwrap_or_default();
                    app.info(format!("{named} has a health of its own: place it like any other"));
                }
                self.hurt_next = Some(own.tag);
                actions.push(Action::OpenDoc(Doc::Tag(own.tag)));
            }
            Err(why) => self.said(app, &why),
        }
    }

    /// The level's ones in look `index` take the health of its own.
    fn wear_own_health(&mut self, app: &mut App, f: &Facts, index: usize) {
        match app.wear_own_health(&f.setup, index) {
            Ok(n) => {
                self.refused = None;
                app.info(format!("{} on the level {} a health of its own", frame::plural(n, "thing", "things"), if n == 1 { "has" } else { "have" }));
            }
            Err(why) => self.said(app, &why),
        }
    }

    /// A look like the picture, which waits for its name.
    fn keep(&mut self, app: &mut App, f: &Facts) {
        let name = f.setup.new_look_name();
        let edit = match f.setup.variants.is_empty() {
            true => SetupEdit::New { name: name.clone() },
            false => SetupEdit::Keep { name: name.clone() },
        };
        self.edit(app, f, edit);
        if self.refused.is_none() {
            app.model_view.state.show_damage = false;
            self.fresh = Some(name);
        }
    }
}

type Read = Rc<Result<Facts, String>>;

#[derive(Default)]
pub(in crate::ui) struct Model {
    desk: Desk,
    was: Bench,
    facts: Option<(usize, Read)>,
    tag: Option<TagId>,
    /// It showed the model of a weapon in the player's hands.
    hands: bool,
    view: picture::View,
    lay: lay::Lay,
    looks: looks::Table,
    damage: damage::Table,
    shape: shape::Shape,
    bumps: bumps::Bench,
    side: side::Side,
    tree: tree::Tree,
    blank: blank::Blank,
    clips: clips::Clips,
    port: port::Ports,
    /// Its changes, its links and its history, as every tag has them.
    beside: tag::side::Panes,
    weapons: Option<(u64, Rc<Vec<String>>)>,
}

/// Whether the tag in front is a model or a thing with one, seen as one.
fn front(app: &App, page: Page) -> bool {
    app.shows_model(page)
}

/// Its keys are free: nothing is typed, no list is open and no part of the
/// window has the ring.
pub(super) fn free(ui: &Ui) -> bool {
    let popup = ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP);
    !popup && !ui.io().want_text_input() && !keys::steering()
}

/// The thing in front, while it has nothing to draw yet.
fn blank_tag(app: &App) -> Option<TagId> {
    tag::entry(app).map(|t| t.id).filter(|id| app.nothing_to_draw(*id))
}

impl Model {
    fn bench(&self, app: &App) -> Bench {
        app.model_view.state.bench()
    }

    fn go_to(&mut self, app: &mut App, bench: Bench) {
        app.model_view.state.set_bench(bench);
    }

    /// What is in front, read once a frame before any part draws.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) -> Option<Read> {
        let frame = cx.ui.frame_count();
        if let Some((at, facts)) = &self.facts
            && *at == frame
        {
            return Some(facts.clone());
        }
        let entry = tag::entry(cx.app).filter(|_| front(cx.app, cx.page)).cloned()?;
        cx.studio.tags.begin(cx.app, &entry);
        // The tab `tag.view` tells of follows the page.
        if cx.app.tag_fields.tab != ID {
            cx.app.tag_fields.tab = ID.to_owned();
        }
        self.beside.sync(cx, &entry);
        let state = cx.app.model_view.state_for(entry.id);
        if self.tag != Some(entry.id) {
            self.tag = Some(entry.id);
            state.show_damage |= self.desk.hurt_next == Some(entry.id);
            self.desk = Desk { tags: true, with: self.desk.with.take(), every: self.desk.every, ..Desk::default() };
        }
        let selection = state.selection_request.take();
        // What was under the pointer in the last frame is on it in this one.
        self.lay.begin();
        // The picture of the Wrap bench has the room of what it is made of.
        cx.app.frame.panes.starts(WRAP_PAGE, &[Place::Left]);
        let trying = self.desk.trying.take();
        if state.trying != trying {
            state.trying = trying;
            crate::perf::keep_drawing("a version tried on");
        }
        self.clips.advance(cx, entry.id);
        let facts = Rc::new(Facts::read(cx.app, entry.id));
        let bench = self.bench(cx.app);
        if let Ok(f) = facts.as_ref() {
            // The two models of a weapon have parts of their own.
            if std::mem::replace(&mut self.hands, f.setup.target.hands) != f.setup.target.hands {
                (self.desk.part, self.desk.point) = (None, None);
            }
            if let Some(selection) = selection {
                self.desk.pick(selection.part);
                self.desk.state = selection.damage_step.unwrap_or_default();
                self.desk.go = true;
            }
            self.damage.look_over(f);
            match bench {
                Bench::Shape => self.shape.look(cx, f, &mut self.desk),
                _ => self.shape.leave(cx.app),
            }
            match bench {
                Bench::Bumps => self.bumps.look(cx, f),
                _ => self.bumps.leave(),
            }
        }
        self.facts = Some((frame, facts.clone()));
        if self.was != bench {
            self.was = bench;
            self.desk.go = true;
            cx.show_pane(pane_of(bench));
            #[cfg(feature = "native")]
            {
                self.lay.goes_to = self.shape.opens.take().filter(|_| bench == Bench::Wrap);
            }
        }
        // An agent's call changes it too.
        self.lay.ways.look = cx.app.model_view.wearing.look;
        Some(facts)
    }

    fn last(&self) -> Option<&Facts> {
        self.facts.as_ref().and_then(|(_, f)| f.as_ref().as_ref().ok())
    }

    /// The keys of its own, in the part that has the keyboard.
    fn keys(&mut self, cx: &mut Cx<'_, '_>, f: &Facts) {
        let ui = cx.ui;
        if !cx.focused || !free(ui) || self.looks.has_keys() || self.damage.has_keys() || self.shape.has_keys() {
            return;
        }
        let io = ui.io();
        let (command, alt) = (io.key_ctrl() || io.key_super(), io.key_alt());
        let bench = self.bench(cx.app);
        let (shaping, wrapping) = (bench == Bench::Shape, bench == Bench::Wrap);
        // While a key moves a piece the others are for that.
        if wrapping && self.lay.grabs() {
            return;
        }
        if wrapping && !alt {
            self.lay.keys(cx, command);
        }
        if command {
            if ui.is_key_pressed(Key::D) && f.full.is_none() && !shaping && !wrapping {
                self.desk.keep(cx.app, f);
            }
            return;
        }
        if alt {
            if ui.is_key_pressed(Key::H) {
                self.desk.edit(cx.app, f, SetupEdit::Reset);
            }
            return;
        }
        // With Shift they are what is picked of a shape.
        if shaping && io.key_shift() {
            return;
        }
        // In Wrap the first four numbers belong to Pick; 5 still goes to Bumps.
        for (key, bench) in KEYS.into_iter().zip(Bench::ALL).filter(|(_, b)| !wrapping || (!io.key_shift() && *b == Bench::Bumps)) {
            if ui.is_key_pressed(key) && Bench::of(f.setup.target.alone()).contains(&bench) {
                self.go_to(cx.app, bench);
            }
        }
        for (key, by) in [(Key::LeftBracket, -1), (Key::RightBracket, 1)] {
            if ui.is_key_pressed(key) && !f.setup.variants.is_empty()
                && !(wrapping && self.lay.shows_checker() && !io.key_shift())
            {
                let to = f.setup.variant.unwrap_or(0) as isize + by;
                let to = to.rem_euclid(f.setup.variants.len() as isize) as usize;
                self.desk.edit(cx.app, f, SetupEdit::Select(Some(to)));
            }
        }
        if ui.is_key_pressed(Key::Z) {
            cx.actions.push(cx.app.other_light());
        }
        if !shaping && ui.is_key_pressed(Key::L) {
            cx.app.step_object_light(io.key_shift());
        }
        if ui.is_key_pressed(Key::T)
            && let Some(swing) = self.view.swing()
        {
            let clock = &mut cx.app.object_clock;
            if io.key_shift() { clock.step(swing, false) } else { clock.run(!clock.runs()) }
        }
        if ui.is_key_pressed(Key::F) {
            if wrapping && !io.key_shift() && self.lay.frame_selection() {
                return;
            }
            let part = io.key_shift().then(|| self.desk.part.clone()).flatten();
            let point = io.key_shift().then(|| self.desk.point.clone()).flatten();
            self.view.frame(cx, f, part.as_deref(), point.as_deref());
        }
        if let Some(part) = self.desk.part.clone().filter(|_| !wrapping && ui.is_key_pressed(Key::H)) {
            let shown = f.setup.regions.iter().any(|r| r.name == part && r.picked.is_some());
            self.desk.edit(cx.app, f, SetupEdit::Show { region: part, visible: !shown });
        }
    }

    /// The weapons of the level, by name.
    fn weapons(&mut self, app: &App) -> Rc<Vec<String>> {
        let rev = app.shown_tags().rev();
        match &self.weapons {
            Some((at, list)) if *at == rev => list.clone(),
            _ => {
                let list = Rc::new(candidates(app.shown_tags(), &WEAPONS));
                self.weapons = Some((rev, list.clone()));
                list
            }
        }
    }

    fn look_tools(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, bench: Bench) {
        let ui = cx.ui;
        bar::word(ui, "Look");
        let width = if bench == Bench::Damage { size::FACT_LABEL[0] } else { size::FORM_INLINE_MIN };
        self.look_field(cx, f, width);
        bar::next(ui);
        match bench {
            Bench::Damage => {
                self.damage_tools(cx, f);
                let (Some(plan), Some(_)) = (&f.plan, &f.hurt) else { return };
                let off = (!plan.known).then_some("Give it health first");
                let new = cx.app.model_view.state.blows.is_empty().then_some("It is as new");
                if Tool::new("model-mend", Icon::Refresh, "Mend it", "Puts the thing in the picture back as new").off(off.or(new)).show(ui) {
                    cx.app.model_mend(f.tag);
                }
                return;
            }
            Bench::Bumps => return self.bumps.tools(cx, f, &mut self.desk),
            _ => {}
        }
        let new = Button::new("model-new-look", "New from this", "Makes a look of what the picture shows")
            .icon(Icon::Add)
            .key(Bound::Own("Cmd+D"))
            .off(f.full());
        if bar::centred(ui, size::BUTTON, || new.show(ui)) {
            self.desk.keep(cx.app, f);
        }
        if let (Some(point), Some(look)) = (f.setup.fitting_points().first().copied(), f.look()) {
            bar::gap(ui);
            let label = if point.eq_ignore_ascii_case("turret") { "Turret" } else { "Fitted" };
            bar::word(ui, label);
            self.fitted_field(cx, f, point, look);
        }
    }

    fn look_field(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, width: f32) {
        let ui = cx.ui;
        let names: Vec<&str> = f.setup.variants.iter().map(|v| if v.name.is_empty() { "(no name)" } else { v.name.as_str() }).collect();
        let on = f.setup.variant.unwrap_or(names.len());
        let none = names.is_empty().then_some("It has no look yet");
        let tip = Tip::new("Look", "What the picture wears").key(Bound::Own("[ ]"));
        if let Some(n) = Combo::new("model-look", tip, names.get(on).copied().unwrap_or("None"), width).bar().off(none).choose(ui, &names, on) {
            self.desk.edit(cx.app, f, SetupEdit::Select(Some(n)));
        }
    }

    fn fitted_field(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, point: &str, look: &crate::app::model_view::Variant) {
        let now = look.fitted(point).and_then(|o| o.object.as_deref());
        let mut worn: Vec<&str> = f.setup.variants.iter().filter_map(|v| v.fitted(point)?.object.as_deref()).collect();
        worn.sort_unstable();
        worn.dedup();
        let mut names = vec!["None"];
        names.extend(worn.iter().map(|w| short(w)));
        let on = now.and_then(|n| worn.iter().position(|w| *w == n)).map_or(0, |n| n + 1);
        let tip = Tip::new(point, "What the look carries at this point");
        if let Some(n) = Combo::new("model-fits", tip, names[on], size::COMBO_MIN).bar().off(f.off()).choose(cx.ui, &names, on) {
            let object = n.checked_sub(1).map(|n| worn[n].to_owned());
            self.desk.edit(cx.app, f, SetupEdit::Fit { index: look.index, marker: point.to_owned(), object });
        }
    }

    fn damage_tools(&mut self, cx: &mut Cx<'_, '_>, f: &Facts) {
        let ui = cx.ui;
        let (Some(plan), Some(hurt)) = (&f.plan, &f.hurt) else { return };
        let off = (!plan.known).then_some("Give it health first");
        let weapons = self.weapons(cx.app);
        let mut names = vec!["A tenth of it"];
        names.extend(weapons.iter().map(|w| short(w)));
        let on = self.desk.with.as_ref().and_then(|(t, _)| weapons.iter().position(|w| w == t)).map_or(0, |n| n + 1);
        let tip = Tip::new("Hit with", "A tenth of its health, or one hit from a weapon");
        let shown = picture::with_words(&self.desk);
        bar::word(ui, "Hit with");
        if let Some(n) = Combo::new("model-hit-with", tip, &shown, size::FACT_LABEL[1]).bar().icon(Icon::Weapon).off(off).choose(ui, &names, on) {
            self.desk.with = None;
            if let Some(weapon) = n.checked_sub(1).map(|n| weapons[n].clone()) {
                let doc = cx.app.shown_tags();
                match find(doc, &weapon).and_then(|t| damage_of(doc, t.id)) {
                    Some(damage) => self.desk.with = Some((weapon, damage)),
                    None => self.desk.said(cx.app, &format!("{} says no damage of its own: a hit takes a tenth", short(&weapon))),
                }
            }
        }
        let mut left = hurt.whole * 100.0;
        let tip = Tip::new("Left", "How much of the object's health is left");
        bar::next(ui);
        bar::word(ui, "Left");
        if bar::centred(ui, size::FIELD, || {
            Number::new("model-left", tip, size::VALUE_ROW_NUMBER).step(0.5, 0).unit("%").ends([0.0, 100.0]).off(off).show(ui, &mut left)
        })
            && let Err(why) = cx.app.model_blow(f.tag, Blow::Left((left / 100.0).clamp(0.0, 1.0)), 1)
        {
            self.desk.said(cx.app, &why);
        }
        bar::next(ui);
    }

    fn settings(&mut self, cx: &mut Cx<'_, '_>, bench: Bench) {
        let ui = cx.ui;
        let swing = self.view.swing();
        let mut labels = vec!["Backdrop", "Brightness"];
        labels.extend(swing.map(|_| "Time"));
        if bench == Bench::Wrap {
            labels.extend(["Lit from", "Material", "Wearing", "Sheet", "Compare"]);
        }
        let rows = Settings::new(ui, &labels);
        rows.show(ui, "Backdrop", |width| lit_by::backdrop(cx, "model-backdrop", width));
        if bench == Bench::Wrap {
            rows.show(ui, "Lit from", |width| lit_by::lit_from(cx, "model-lit-from", width, Bound::Own("L"), false));
        }
        rows.show(ui, "Brightness", |width| lit_by::brightness(cx, "model-brightness", width));
        if bench == Bench::Wrap {
            self.lay.settings(cx, &rows);
        }
        if let Some(swing) = swing {
            rows.show(ui, "Time", |width| lit_by::time_field(cx, "model-time", width, swing));
        }
    }

    /// Whether the bar has Run. In Damage its room is Left's: T and Time in
    /// Preview settings still work the clock.
    fn run_on_bar(&self, bench: Bench) -> bool {
        bench != Bench::Damage && self.view.swing().is_some()
    }

    /// The right end: what the picture shows, its light, and the whole tag.
    fn view_tools(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, bench: Bench) {
        let ui = cx.ui;
        if bench == Bench::Wrap {
            self.lay.ends(cx);
            Settings::popup(ui, "model-settings", || self.settings(cx, bench));
            bar::next(ui);
        } else {
            let tip = Tip::new("Show", "What stands over the model, how it is drawn and where it is seen from");
            Combo::new("model-show", tip, "Show", PREVIEW_CONTROL).bar().list(ui, || {
                self.show_rows(cx, f);
                menu::rule(ui);
                if !f.setup.target.alone() && MenuRow::from_label("Wrap###model-bench-3").does(BENCHES[3].1).key(Bound::Own("4")).show(ui) {
                    self.go_to(cx.app, Bench::Wrap);
                }
                Settings::popup(ui, "model-settings", || self.settings(cx, bench));
                if let Some(link) = tag::front(cx.app).map(|(link, _)| link.clone()) {
                    tag::bar::whole(cx, &link, Some(f.tag));
                }
            });
            bar::gap(ui);
        }
        if self.run_on_bar(bench) {
            lit_by::run_tool(cx, "model-runs", Bound::Own("T"));
            bar::next(ui);
        }
        if Tool::new("model-light", Icon::Light, "Light", "Shows the light or the model's plain colours").switch(cx.app.lit()).key(Bound::Own("Z")).show(ui) {
            cx.actions.push(cx.app.other_light());
        }
        bar::next(ui);
        if bench == Bench::Wrap {
            if let Some(link) = tag::front(cx.app).map(|(link, _)| link.clone()) {
                tag::bar::whole(cx, &link, Some(f.tag));
            }
            if wrap_light(cx.room[0]) {
                bar::next(ui);
                lit_by::lit_from(cx, "model-lit-from-bar", PREVIEW_CONTROL, Bound::Own("L"), true);
            }
        } else {
            let key = if bench == Bench::Shape { Bound::None } else { Bound::Own("L") };
            lit_by::lit_from(cx, "model-lit-from", PREVIEW_CONTROL, key, true);
        }
    }

    fn show_rows(&mut self, cx: &mut Cx<'_, '_>, f: &Facts) {
        let ui = cx.ui;
        let state = &mut cx.app.model_view.state;
        if MenuRow::new("model-show-tags", "Health").does("How much is left of each part, over it, in Damage").check(self.desk.tags).show(ui) {
            self.desk.tags = !self.desk.tags;
        }
        if MenuRow::new("model-show-fitted", "Fitted").does("What the look carries: a turret, a pack, a helmet").check(state.fitted).show(ui) {
            state.fitted = !state.fitted;
        }
        if MenuRow::new("model-show-points", "Points").does("The named points things are fitted to and effects come from").check(state.markers).show(ui) {
            state.markers = !state.markers;
        }
        if MenuRow::new("model-show-bones", "Bones").does("The bones it moves by").check(state.bones).show(ui) {
            state.bones = !state.bones;
        }
        menu::rule(ui);
        for (shading, words, does) in [
            (Shading::Textured, "Its pictures", "As the game draws it"),
            (Shading::Shaded, "Plain grey", "Its shape alone, lit from where you look"),
            (Shading::Wireframe, "Lines", "The edges of its faces"),
        ] {
            if MenuRow::new(shading.id(), words).does(does).radio(state.shading == shading).show(ui) {
                state.shading = shading;
            }
        }
        menu::rule(ui);
        for preset in Preset::ALL {
            if MenuRow::new(preset.id(), preset.label()).does("Looks at it from there").show(ui) {
                state.orbit = preset.into();
            }
        }
        if MenuRow::new("model-show-fit", "Fit it").does("Moves back until all of what is picked is in the picture").icon(Icon::Fit).key(Bound::Own("F")).show(ui) {
            let (part, point) = (self.desk.part.clone(), self.desk.point.clone());
            self.view.frame(cx, f, part.as_deref(), point.as_deref());
        }
    }

    fn blank_tools(&mut self, cx: &mut Cx<'_, '_>, tag: TagId) {
        let ui = cx.ui;
        let off = Some(blank::CELL);
        bar::tools(ui, "model-tools-more", cx.room[0], preview_tools_width(false), |end, _| match end {
            bar::End::Left => {
                let disabled = crate::ui::kit::touch::disabled::off(ui, off);
                bar::centred(ui, size::field(), || tabs::named(ui, "model-bench", &MAIN_BENCH_IDS, &MAIN_BENCHES, 0));
                drop(disabled);
                bar::gap(ui);
                bar::word(ui, "Look");
                let tip = Tip::new("Look", "What the picture wears. Until another is made it is the usual one, default");
                Combo::new("model-look", tip, "default", size::FORM_INLINE_MIN).bar().off(off).choose(ui, &[], 0);
                bar::next(ui);
                bar::centred(ui, size::BUTTON, || {
                    Button::new("model-new-look", "New from this", "Makes a look of what the picture shows")
                        .icon(Icon::Add).key(Bound::Own("Cmd+D")).off(off).show(ui);
                });
            }
            bar::End::Right => {
                let tip = Tip::new("Show", "What stands over the model, how it is drawn and where it is seen from");
                Combo::new("model-show", tip, "Show", PREVIEW_CONTROL).bar().list(ui, || {
                    Settings::popup(ui, "model-settings", || self.settings(cx, Bench::Looks));
                    if let Some(link) = tag::front(cx.app).map(|(link, _)| link.clone()) {
                        tag::bar::whole(cx, &link, Some(tag));
                    }
                });
                bar::gap(ui);
                if Tool::new("model-light", Icon::Light, "Light", "Shows the light or the model's plain colours").switch(cx.app.lit()).show(ui) {
                    cx.actions.push(cx.app.other_light());
                }
                bar::next(ui);
                lit_by::lit_from(cx, "model-lit-from", PREVIEW_CONTROL, Bound::None, true);
            }
        });
    }

}

impl Screen for Model {
    fn id(&self) -> &'static str {
        "model"
    }

    fn shows(&self, app: &App, page: Page) -> bool {
        front(app, page)
    }

    fn kept_as(&self, app: &App) -> &'static str {
        if self.bench(app) == Bench::Wrap && blank_tag(app).is_none() { WRAP_PAGE } else { self.id() }
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let table = if blank_tag(app).is_some() { size::LOOKS_FOOT } else { size::MODEL_FOOT };
        let foot = |id, words, icon| Pane::new(id, words, icon, Place::Foot).size(table);
        let mut panes = vec![Pane::new("model", "Model", Icon::Volume, Place::Left)];
        // A render model alone has none of them.
        let whole = tag::front(app).is_some_and(|(_, key)| key.group.0 != *b"mode");
        let bench = self.bench(app);
        if whole && bench != Bench::Wrap {
            panes.extend([foot("looks", "Looks", Icon::Star), foot("damage", "Damage", Icon::Effect), foot("bumps", "Bumps", Icon::Collide)]);
        }
        if bench != Bench::Wrap {
            panes.extend([foot("clips", "Clips", Icon::Film), foot("port", "Bring clips", Icon::Download)]);
        }
        if whole && bench == Bench::Damage && blank_tag(app).is_none() {
            panes.push(foot("problems", "Problems", Icon::Warning));
        }
        panes.push(Pane::new("properties", "Properties", Icon::Settings, Place::Right));
        if let Some((_, key)) = tag::front(app) {
            // The model is the document: it needs no preview.
            panes.extend(tag::side::panes(key.group, false).into_iter().filter(|p| p.id != "preview"));
        }
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some("model"),
            Place::Right => Some("properties"),
            _ => None,
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        let f = self.last().filter(|f| Some(f.tag) == tag::entry(app).map(|t| t.id))?;
        let n = match id {
            "looks" => f.setup.variants.len(),
            "problems" => self.damage.warnings().len(),
            _ => return self.beside.note(id),
        };
        (n > 0).then(|| n.to_string())
    }

    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        if id != "properties" || blank_tag(app).is_some() {
            return None;
        }
        let f = self.last().filter(|f| Some(f.tag) == tag::entry(app).map(|t| t.id))?;
        let part = self.desk.part.as_deref().filter(|part| f.setup.regions.iter().any(|r| r.name == *part));
        match self.bench(app) {
            Bench::Looks => part.map(str::to_owned).or_else(|| self.desk.point.clone()),
            Bench::Damage if f.plan.as_ref().is_some_and(|plan| plan.known) => Some(match part {
                Some(part) => format!("{part}, {}", self.desk.state.words()),
                None => "The whole".to_owned(),
            }),
            Bench::Shape => self.shape.title(),
            Bench::Wrap => self.lay.named().map(|(name, _)| name).filter(|name| name.starts_with("Piece ")),
            _ => None,
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let Some(facts) = self.ready(cx) else { return };
        if matches!(id, "changes" | "used-by" | "uses" | "history") {
            if let Some(t) = tag::entry(cx.app).cloned() {
                self.beside.draw(id, cx, &t);
            }
            return;
        }
        let _tight = cx.ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        let Ok(f) = facts.as_ref() else {
            let Some(tag) = blank_tag(cx.app) else { return };
            return match (id, blank::foot(id)) {
                ("model", _) => self.blank.tree(cx.ui, cx.room[0]),
                ("looks", Some(words)) => self.blank.looks(cx.ui, cx.room[0], words),
                (_, Some(words)) => parts::words_in(cx.ui, words),
                _ => self.blank.side(cx, &mut self.desk, tag),
            };
        };
        self.keys(cx, f);
        match id {
            "model" => self.tree.draw(cx, f, &mut self.desk, &mut self.view),
            "looks" => self.looks.draw(cx, f, &mut self.desk),
            "damage" => self.damage.draw(cx, f, &mut self.desk),
            "problems" => self.damage.problems(cx, f, &mut self.desk),
            "bumps" => {
                // Its table can stay open over another bench.
                if self.bench(cx.app) != Bench::Bumps {
                    self.bumps.look(cx, f);
                }
                self.bumps.table(cx, f, &mut self.desk);
            }
            "clips" => self.clips.draw(cx, f),
            "port" => self.port.draw(cx, f),
            _ => {
                let bench = self.bench(cx.app);
                match bench {
                    Bench::Shape => return self.shape.side(cx, f, &mut self.desk),
                    Bench::Bumps => return self.bumps.side(cx, &mut self.desk),
                    Bench::Wrap => return self.lay.side(cx, f, &mut self.side, &mut self.desk),
                    _ => {}
                }
                // What was just started, or is a copy of yours, says what it lacks.
                let whole = self.desk.part.is_none() && self.desk.point.is_none();
                if let Some(hlmt) = f.setup.target.hlmt.filter(|_| whole) {
                    let tip = Tip::new(tag::reach::WORDS, "What an edit of the model changes: one thing, all that uses it on this map, or every map");
                    parts::property(cx.ui, "model-reach", tip, "", None, |w| tag::reach::draw(cx.ui, cx.app, &mut cx.studio.tags, hlmt, w, Bound::None, cx.actions));
                }
                if whole && bench == Bench::Looks && (self.desk.brought || cx.app.lacks_of_its_own(f.tag)) {
                    self.blank.needs(cx, &mut self.desk, f.tag);
                }
                if let Some(bench) = self.side.draw(cx, f, &mut self.desk, &mut self.view, bench) {
                    self.go_to(cx.app, bench);
                }
            }
        }
    }

    fn bars(&self, app: &App) -> Bars {
        Bars { tools: true, strip: self.bench(app) == Bench::Shape && blank_tag(app).is_none() }
    }

    fn strip(&mut self, cx: &mut Cx<'_, '_>) {
        if self.ready(cx).is_some_and(|facts| facts.is_ok()) && self.bench(cx.app) == Bench::Shape {
            self.shape.strip(cx);
        }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(facts) = self.ready(cx) else { return };
        let ui = cx.ui;
        let Ok(f) = facts.as_ref() else {
            return if let Some(tag) = blank_tag(cx.app) {
                self.blank_tools(cx, tag);
            } else {
                bar::word(ui, "The model could not be read");
            };
        };
        let room = cx.room[0];
        let bench = self.bench(cx.app);
        let run = self.run_on_bar(bench);
        let draw = |end| match end {
            bar::End::Left => {
                let alone = f.setup.target.alone();
                if alone {
                    let on = Bench::PLAIN.iter().position(|b| *b == bench).unwrap_or(0);
                    if let Some(n) = bar::centred(ui, size::field(), || tabs::switch(ui, "model-bench", &PLAIN, on)) {
                        self.go_to(cx.app, Bench::PLAIN[n]);
                    }
                } else if bench == Bench::Wrap {
                    let mut benches = BENCHES;
                    if f.setup.target.group.0 == *b"weap" {
                        for (i, (_, tip)) in benches[..4].iter_mut().enumerate() {
                            let text = *tip;
                            *tip = text.strip_suffix([" 1", " 2", " 3", " 4"][i]).unwrap_or(text);
                        }
                    }
                    // Those the other benches show keep their places: Wrap
                    // comes after them.
                    let order = [Bench::Looks, Bench::Damage, Bench::Shape, Bench::Bumps, Bench::Wrap];
                    let words = order.map(|b| benches[b as usize]);
                    let ids = ["model-bench-0", "model-bench-1", "model-bench-2", "model-bench-4", "model-bench-3"];
                    if let Some(n) = bar::centred(ui, size::field(), || tabs::named(ui, "model-bench", &ids, &words, order.len() - 1)) {
                        self.go_to(cx.app, order[n]);
                    }
                } else {
                    let on = MAIN_BENCH_VALUES.iter().position(|b| *b == bench).unwrap_or_default();
                    if let Some(n) = bar::centred(ui, size::field(), || tabs::named(ui, "model-bench", &MAIN_BENCH_IDS, &MAIN_BENCHES, on)) {
                        self.go_to(cx.app, MAIN_BENCH_VALUES[n]);
                    }
                }
                bar::gap(ui);
                match bench {
                    Bench::Shape => self.shape.tools(cx),
                    Bench::Wrap => self.lay.tools(cx),
                    _ if alone => bar::word(ui, "A render model by itself"),
                    _ => self.look_tools(cx, f, bench),
                }
            }
            bar::End::Right => self.view_tools(cx, f, bench),
        };
        if bench == Bench::Wrap {
            bar::document_tools(|| {
                let tools = 3.0 + f32::from(u8::from(run));
                let light = if wrap_light(room) { bar::next_width() + PREVIEW_CONTROL } else { 0.0 };
                let right = lay::Lay::ends_width() + tools * size::TOOL + (tools - 1.0) * bar::next_width() + light;
                bar::ends(ui, room, right, draw);
            });
        } else {
            let right = preview_tools_width(run);
            let mut draw = draw;
            bar::tools(ui, "model-tools-more", room, right, |end, _| draw(end));
        }
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        // The keys of a tag's form are for its own fields, not for these.
        interact::panel(cx.ui, interact::Panel::Page);
        let Some(facts) = self.ready(cx) else { return tag::missing(cx) };
        match facts.as_ref() {
            Ok(f) => {
                self.keys(cx, f);
                let bench = self.bench(cx.app);
                if bench == Bench::Wrap {
                    if cx.focused && free(cx.ui) && !self.lay.grabs() {
                        self.lay.tab(cx.ui);
                    }
                    return self.wrap(cx, f);
                }
                self.view.draw(cx, f, &mut self.desk, &mut self.lay, &mut self.shape, &mut self.bumps, bench);
            }
            Err(why) => match blank_tag(cx.app) {
                Some(tag) => self.blank.document(cx, &mut self.desk, tag),
                None => picture::unread(cx, why),
            },
        }
    }

    fn status(&self, app: &App) -> Status {
        let Some(id) = tag::entry(app).map(|t| t.id) else { return Status::default() };
        let mut cells = Vec::new();
        let Some(f) = self.last().filter(|f| f.tag == id) else {
            let mut hint = String::new();
            if blank_tag(app).is_some() {
                let usual = match () {
                    () if bring::shows(app, id) => bring::HINT,
                    () if build::shows(app, id) => build::HINT,
                    () => blank::HINT,
                };
                hint = self.desk.refused.clone().unwrap_or_else(|| usual.to_owned());
                cells.push(Cell { id: "blank", words: blank::CELL.to_owned(), does: "It has no model yet", acts: false });
            }
            cells.extend(tag::cells(app, id));
            return Status { hint, cells };
        };
        let bench = self.bench(app);
        match (&f.plan, &f.hurt, f.look()) {
            _ if bench == Bench::Shape => self.shape.cells(f, &mut cells),
            _ if bench == Bench::Bumps => self.bumps.cells(&mut cells),
            _ if bench == Bench::Wrap => {
                if let Some(words) = self.lay.cell() {
                    cells.push(Cell { id: "wrap", words, does: "How many faces of the material are picked", acts: false });
                }
                if self.lay.shows_checker() {
                    cells.push(Cell { id: "wrap-preview", words: "Squares and Stretch are never saved".into(),
                        does: "The diagnostic view leaves the model and its pictures as they are", acts: false });
                }
            }
            (Some(plan), Some(hurt), _) if bench == Bench::Damage && plan.health > 0.0 => {
                let words = format!("{} of {} left", tidy(plan.health * hurt.whole), tidy(plan.health));
                cells.push(Cell { id: "left", words, does: "What the thing in the picture has left of its health", acts: false });
            }
            (_, _, look) => {
                let parts = frame::plural(f.setup.regions.len(), "part", "parts");
                let words = look.map_or_else(|| parts.clone(), |v| format!("{}, {parts}", v.name));
                cells.push(Cell { id: "look", words, does: "The look the picture wears", acts: false });
            }
        }
        if bench == Bench::Wrap && f.setup.target.group.0 == *b"weap" {
            cells.extend(tag::cells(app, id).into_iter().filter(|c| c.id != "live"));
            cells.push(Cell {
                id: "wrap-live", words: "Preview in Studio".to_owned(), acts: false,
                does: "The running game cannot take a changed wrap. Save the level and open it in the game to see it there",
            });
        } else {
            cells.extend(tag::cells(app, id));
        }
        let part = self.desk.part.as_deref();
        let hint = match bench {
            _ if self.desk.refused.is_some() => self.desk.refused.clone().unwrap_or_default(),
            _ if self.looks.naming() => "Type a name for the new look. Everything it shows can be changed one part at a time.".to_owned(),
            Bench::Damage => self.damage.hint(part),
            Bench::Looks => "Click a cell to pick what the look wears there. Drag over several to change them together.".to_owned(),
            Bench::Shape => self.shape.hint(),
            Bench::Bumps => self.bumps.hint(),
            Bench::Wrap => self.lay.hint(),
        };
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "live" => tag::show(cx.app, "live"),
            "problems" => cx.app.frame.drawer = Some(frame::Drawer::Problems),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_bench_has_its_words_and_its_pane() {
        assert_eq!(Bench::ALL.map(pane_of), ["looks", "damage", "properties", "properties", "bumps"]);
        for (n, bench) in Bench::ALL.into_iter().enumerate() {
            assert_eq!(bench as usize, n);
        }
        for (n, bench) in Bench::PLAIN.into_iter().enumerate() {
            assert!(bench == Bench::Looks || PLAIN[n] == BENCHES[bench as usize]);
        }
    }

    #[test]
    fn a_part_picked_somewhere_else_brings_the_tables_to_it() {
        let mut desk = Desk { point: Some("turret".into()), ..Desk::default() };
        desk.pick(Some("hull".into()));
        assert!(desk.go && desk.point.is_none());
        desk.go = false;
        desk.pick(Some("hull".into()));
        assert!(!desk.go, "it is there already");
        desk.pick_point("turret".into());
        assert!(desk.go && desk.part.is_none());
        assert_eq!(desk.point.as_deref(), Some("turret"));
    }
}
