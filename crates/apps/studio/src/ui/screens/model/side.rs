//! What is picked, in the Properties pane. For the looks: the versions of a
//! part as pictures, its health, what it is made of, what hits it. For the
//! damage: when a step comes and all that happens then.

use std::collections::BTreeMap;

use dear_imgui_rs::{StyleVar, Ui};

use super::damage::{at_step, comes_at, comes_with, comes_with_all, made, of_its};
use super::looks::{of_points, of_share, own_health_words};
use super::parts::{EFFECTS, HURTS, LASTING, Names, SHADERS, THINGS, percent, property, short, tidy, words_in};
use super::picture::{CARD, View};
use super::{Bench, Desk, Facts};
use crate::app::model_damage::edit::{Edit, StepEdit};
use crate::app::model_damage::plan::{Plan, State, Step};
use crate::app::model_damage::step_words;
use crate::app::model_view::looks::Wears;
use crate::app::model_view::{Garment, SetupEdit};
use crate::app::{frame, tag_api};
use crate::ui::kit::button::{Button, check};
use crate::ui::kit::card::Card;
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::field::{Combo, TextField};
use crate::ui::kit::form::{Property, band};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::popup_anchor;
use crate::ui::kit::rename::{self, Draft};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::picture_actions;
use crate::ui::shell::Cx;

/// Pictures of versions in a row.
const ACROSS: usize = 3;

/// What may bring a step, as the tag says it and as the screen does.
const HIT_BY: [(&str, &str); 3] = [
    ("receives_all_damage", "Anything"),
    ("receives_area_effect_damage", "Anything nearby"),
    ("receives_local_damage", "A hit on it"),
];

/// What a step stops the thing from doing: the tag's flags.
const STOPS: [(&str, &str); 6] = [
    ("inhibits_walking", "Walking"),
    ("inhibits_melee_attack", "Hitting"),
    ("inhibits_weapon_attack", "Shooting"),
    ("forces_drop_weapon", "Holding its weapon"),
    ("kills_weapon_primary_trigger", "The first trigger"),
    ("kills_weapon_secondary_trigger", "The second trigger"),
];

/// What lets go of a group of joints: the tag's word and the screen's.
const LETS_GO: [(&str, &str); 4] = [
    ("loosen_one_of_group", "Loosens one of"),
    ("loosen_entire_group", "Loosens all of"),
    ("destroy_one_of_group", "Breaks one of"),
    ("destroy_entire_group", "Breaks all of"),
];

#[derive(Default)]
pub(super) struct Side {
    /// The bands folded or opened by hand; the others are as they start.
    open: BTreeMap<&'static str, bool>,
    /// The shaders of the version picked, read once.
    made_of: Option<((u64, String, String), Vec<(usize, String)>)>,
    seats: Option<((u64, map::TagId), Vec<String>)>,
    /// A look's name as it is typed.
    name: Option<Draft<(map::TagId, usize, String)>>,
}

fn free_rename(ui: &Ui) -> bool {
    !crate::ui::interact::text_active(ui) && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
}

/// One of `options` in a field. The one picked. `now` is shown when it is
/// none of them.
fn choice(ui: &Ui, id: &str, tip: Tip<'_>, options: &[&str], on: usize, now: &str, off: Option<&str>) -> Option<usize> {
    let mut picked = None;
    let shown = options.get(on).copied().unwrap_or(now);
    property(ui, id, tip, "", off, |w| picked = Combo::new(&format!("{id}-field"), tip, shown, w).off(off).choose(ui, options, on));
    picked.filter(|n| *n != on)
}

/// A row that names a tag. The tag to name in it, `Some(None)` for none.
pub(super) fn names_tag(cx: &mut Cx<'_, '_>, desk: &mut Desk, id: &str, tip: Tip<'_>, takes: &[&str], now: Option<&str>, off: Option<&str>) -> Option<Option<String>> {
    let mut to = None;
    let names = Names { id, tip, now: now.unwrap_or_default(), takes, off };
    property(cx.ui, &format!("{id}-row"), tip, "", off, |w| to = desk.picking.field(cx, names, w));
    to
}

/// `a`, `b` and `c`.
fn listed(words: &[&str]) -> String {
    match words {
        [] => "nothing".to_owned(),
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

fn inspector_menu<'ui>(ui: &'ui Ui, id: &str, on: &crate::ui::kit::touch::Touch) -> Option<popup_anchor::AnchoredPopup<'ui>> {
    let popup = format!("##{id}-context");
    let asked = on.asks_menu(ui);
    if asked || ui.is_popup_open(&popup) {
        let width = size::RIGHT.0.min(ui.io().display_size()[0]);
        popup_anchor::next_popup_size([width, 0.0], [width, f32::MAX]);
    }
    menu::context_at(ui, id, on.rect(), asked)
}

impl Side {
    /// A band, and whether what is under it shows.
    pub(super) fn band(&mut self, ui: &Ui, id: &'static str, words: &str, note: &str, starts: bool) -> bool {
        let mut open = self.open.get(id).copied().unwrap_or(starts);
        if band(ui, id, words, note, &mut open) {
            self.open.insert(id, open);
        }
        open
    }

    /// Draws what is picked. The bench a row of it goes to.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, view: &mut View, bench: Bench) -> Option<Bench> {
        let plan = f.plan.clone();
        let part = desk.part.clone().filter(|p| f.setup.regions.iter().any(|r| r.name == *p));
        if bench == Bench::Damage {
            let plan = plan?;
            self.step(cx, f, desk, view, &plan, part.as_deref());
            self.health(cx, f, desk, &plan, part.as_deref());
            self.seats(cx, f, desk, &plan);
            if part.is_some() {
                self.hit_by(cx, f, desk, &plan, part.as_deref());
            }
            self.warned(cx, f, desk, &plan, part.as_deref());
            return None;
        }
        if let Some(point) = desk.point.clone() {
            self.carries(cx, f, desk, &point);
            return None;
        }
        let Some(part) = part else {
            self.look(cx, f, desk);
            if let Some(plan) = plan {
                self.health(cx, f, desk, &plan, None);
            }
            return None;
        };
        self.versions(cx, f, desk, view, &part);
        if let Some(plan) = &plan {
            self.health(cx, f, desk, plan, Some(&part));
        }
        self.made_of(cx, f, desk, &part);
        let plan = plan?;
        self.hit_by(cx, f, desk, &plan, Some(&part));
        self.steps(cx.ui, desk, &plan, &part)
    }

    /// The look as a whole, when no part is picked.
    fn look(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk) {
        let ui = cx.ui;
        let Some(look) = f.look() else {
            self.name = None;
            return words_in(ui, f.off().unwrap_or("It has no look yet. New from this makes one of what the picture shows."));
        };
        let request = cx.focused && f.off().is_none() && free_rename(ui) && rename::pressed(ui);
        if request {
            self.open.insert("side-look", true);
        }
        if !self.band(ui, "side-look", "Look", &look.name, true) {
            self.name = None;
            return;
        }
        let tip = Tip::new("Name", "What the look is called where it is picked").key(Bound::Own("F2"));
        property(ui, "look-name", tip, "", f.off(), |w| {
            let field = TextField::new("look-name-field", tip, "Name", w).off(f.off());
            if f.off().is_some() {
                self.name = None;
                let mut name = look.name.clone();
                field.show(ui, &mut name);
                return;
            }
            let target = (f.tag, look.index, look.name.clone());
            if self.name.as_ref().is_some_and(|draft| draft.of != target) {
                self.name = None;
            }
            let draft = self.name.get_or_insert_with(|| Draft::new(target, &look.name).unfocused());
            if request {
                draft.focus();
            }
            let finished = draft.show_checked(ui, field, |name| desk.rename_look(cx.app, f, look.index, name));
            if finished.is_some() {
                self.name = None;
            } else if !request && rename::focused(ui) && free_rename(ui) {
                draft.focus();
                crate::perf::keep_drawing("look rename");
            }
        });
        let usual = f.setup.target.default_variant.unwrap_or(0) == look.index;
        let model = matches!(&f.setup.target.group.0, b"hlmt" | b"mode").then_some("What uses the model says which look it starts with: open that");
        let off = f.off().or(model).or(usual.then_some("Make another look the usual one to change this"));
        let tip = Tip::new("The usual one", "It starts with this look where nothing says another");
        property(ui, "look-usual", tip, "", off, |_| {
            let mut on = usual;
            if check(ui, "look-usual-field", &Tip::new("Yes", tip.does), &mut on, false, off) {
                desk.edit(cx.app, f, SetupEdit::Usual { index: look.index });
            }
        });
        for point in f.setup.fitting_points() {
            self.fitted(cx, f, desk, point);
        }
        let differs = f.setup.variants.iter().filter(|v| v.index != look.index && v.regions == look.regions).map(|v| v.name.as_str()).collect::<Vec<_>>();
        if !differs.is_empty() {
            words_in(ui, &format!("Its parts are the same as in {}.", listed(&differs)));
        }
        words_in(ui, "Pick a part in the picture or in the table to change it.");
    }

    fn carries(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, point: &str) {
        let words = f.look().map_or_else(String::new, |v| format!("in {}", v.name));
        if self.band(cx.ui, "side-carries", "Carries", &words, true) {
            self.fitted(cx, f, desk, point);
            words_in(cx.ui, "What is here goes along with the look: a turret, a pack, a helmet.");
        }
    }

    /// What the look carries on `point`.
    fn fitted(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, point: &str) {
        let Some(look) = f.look() else { return };
        let now = look.fitted(point).and_then(|o| o.object.as_deref());
        let tip = Tip::new(point, "What the look carries on this point");
        if let Some(object) = names_tag(cx, desk, &format!("look-fits-{point}"), tip, &THINGS, now, f.off()) {
            desk.edit(cx.app, f, SetupEdit::Fit { index: look.index, marker: point.to_owned(), object });
        }
    }

    /// Every version of `part`, as pictures.
    fn versions(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, view: &mut View, part: &str) {
        let ui = cx.ui;
        let versions = f.setup.versions(part).to_vec();
        let look = f.look();
        let wears = look.map(|v| v.wears(part, &versions));
        let words = look.map_or_else(|| "of a model with no look".to_owned(), |v| format!("in {}", v.name));
        if !self.band(ui, "side-version", "Version", &words, true) {
            return;
        }
        let off = f.off().or(look.is_none().then_some("Make a look first: New from this"));
        let edge = space::edge();
        let gap = space::word();
        let room = ui.content_region_avail()[0] - 2.0 * edge;
        let w = ((room - (ACROSS - 1) as f32 * gap) / ACROSS as f32).floor().max(1.0);
        let spacing = ui.push_style_var(StyleVar::ItemSpacing([gap, gap]));
        ui.indent_by(edge);
        for (n, name) in versions.iter().map(Some).chain([None]).enumerate() {
            if n % ACROSS != 0 {
                ui.same_line_with_spacing(0.0, gap);
            }
            let picture = name.and_then(|v| view.version(cx, f, part, v));
            let selected = match (&wears, name) {
                (Some(Wears::One(on)), Some(v)) => on == v,
                (Some(Wears::Nothing), None) => true,
                _ => false,
            };
            let said = name.map_or_else(String::new, |v| shown_when(f.plan.as_deref(), part, v, selected));
            let id = format!("version-{part}-{n}");
            let words = name.map_or("Leave it off", |v| v.as_str());
            let tip = Tip::new(words, "The look always wears this one. Drag it onto the picture, or rest on it to try it on");
            let card = Card { id: &id, tip, note: &said, picture, icon: Icon::Crate, selected, off };
            let on = card.small(ui, w, if name.is_none() { "None" } else { "" });
            if on.hovered && !drag::carrying() {
                desk.trying = Some((part.to_owned(), name.cloned()));
            }
            drag::carry(ui, &on, || Carried {
                what: Cargo::Value { field: format!("{CARD}{part}"), text: name.cloned().unwrap_or_default() },
                name: words.to_owned(),
                icon: Icon::Crate,
                picture,
                count: 1,
            });
            if let Some(look) = look.filter(|_| on.clicked && off.is_none()) {
                desk.edit(cx.app, f, SetupEdit::Dress(vec![Garment { index: look.index, region: part.to_owned(), permutation: name.cloned() }]));
            }
        }
        ui.unindent_by(edge);
        drop(spacing);
        self.chances(cx, f, desk, part, &versions, wears.as_ref());
    }

    /// How often the look wears each version.
    fn chances(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, part: &str, versions: &[String], wears: Option<&Wears>) {
        let ui = cx.ui;
        let Some(look) = f.look() else { return };
        let several = matches!(wears, Some(Wears::Chance(_)));
        let selected = match wears {
            Some(Wears::One(name)) => Some(Some(name)),
            Some(Wears::Nothing) => Some(None),
            _ => None,
        };
        let row = look.regions.iter().find(|r| r.region == part);
        let mut field = |name: Option<&String>, inline: bool| {
            let has = row.and_then(|r| r.permutations.iter().find(|p| match name {
                Some(name) => !p.hidden && p.name == *name,
                None => p.hidden,
            }));
            let now = has.map_or(if inline { 100.0 } else { 0.0 }, |p| p.probability * 100.0);
            let words = name.map_or("None", |v| v.as_str());
            let id = format!("chance-{part}-{words}");
            let tip = Tip::new(words, "How often the look wears this one, beside the others");
            let label = if inline { Tip::new("Chance", tip.does).note("Right click for the chances of the other versions") } else { tip };
            let (mut to, mut anchor) = (None, None);
            Property { id: &id, tip: label, off: f.off(), ..Property::default() }.show(ui, |w, name| {
                anchor = Some(*name);
                to = desk.draft.number(ui, &format!("{id}-field"), tip, now, w, |n| n.step(1.0, 0).unit("%").ends([0.0, 100.0]).off(f.off()));
            });
            if let Some(v) = to {
                desk.edit(cx.app, f, SetupEdit::Chance { index: look.index, region: part.to_owned(), permutation: name.cloned(), probability: v / 100.0 });
            }
            anchor
        };
        let names = || versions.iter().map(Some).chain([None]);
        if let Some(selected) = selected {
            if let Some(anchor) = field(selected, true)
                && let Some(_popup) = inspector_menu(ui, "side-chance", &anchor)
            {
                for name in names().filter(|name| *name != selected) {
                    field(name, false);
                }
            }
        } else {
            let words = wears.map(Wears::words).unwrap_or_default();
            if self.band(ui, "side-chance", "Chance", &words, several) {
                for name in names() {
                    field(name, false);
                }
            }
        }
    }

    /// The materials of the version the picture shows.
    fn made_of(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, part: &str) {
        let ui = cx.ui;
        let row = f.setup.regions.iter().find(|r| r.name == part);
        let Some(shown) = row.and_then(|r| r.picked.clone().or_else(|| r.permutations.first().cloned())) else { return };
        let key = (cx.app.shown_tags().rev(), part.to_owned(), shown);
        if self.made_of.as_ref().is_none_or(|(at, _)| *at != key) {
            let list = cx.app.model_part_shaders(f.tag, part, &key.2);
            self.made_of = Some((key, list));
        }
        let list = self.made_of.as_ref().map(|(_, l)| l.clone()).unwrap_or_default();
        if list.is_empty() || !self.band(ui, "side-made-of", "Made of", "", true) {
            return;
        }
        let off = (cx.app.browsing().is_some()).then_some("Open the level to change what it is made of");
        for (at, shader) in list.iter() {
            let words = if shader.is_empty() { "Material" } else { short(shader) };
            let tip = Tip::new(words, "What this much of the part is drawn with. Other parts with the same one change too");
            let id = format!("made-of-{at}");
            let target = picture_actions::material(shader.clone());
            let mut to = None;
            let mut picked = false;
            Property { id: &id, tip, off, ..Property::default() }.show(ui, |w, name| {
                let names = Names { id: &id, tip, now: shader, takes: &SHADERS, off };
                let show_maker = !shader.is_empty();
                let room = if show_maker { (w - size::FIELD - space::FIELD).max(1.0) } else { w };
                let [x, y] = ui.cursor_screen_pos();
                to = desk.picking.field(cx, names, room);
                if show_maker {
                    ui.set_cursor_screen_pos([x + room + space::FIELD, y]);
                    picked = picture_actions::tool(ui, &format!("{id}-maker"), size::FIELD, &target, cx.actions)
                        || name.clicked || name.focused;
                }
            });
            picture_actions::remember(cx.app, target, picked);
            if let Some(Some(shader)) = to
                && let Err(why) = cx.app.model_part_shader(f.setup.target.mode, *at, &shader)
            {
                desk.said(cx.app, &why);
            }
        }
    }

    fn health(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, plan: &Plan, part: Option<&str>) {
        let ui = cx.ui;
        let section = plan.section(part);
        let words = if !plan.known { "nothing hurts it" } else if part.is_some() && section.is_none() { "none of its own" } else { "" };
        if !self.band(ui, "side-health", "Health", words, true) {
            return;
        }
        let off = f.off();
        let who = part.unwrap_or("whole");
        let mut edit = None;
        let mut number = |id: &str, tip: Tip<'_>, now: f32, unit: &str, ends: [f32; 2], step: (f32, usize), note: &str| {
            let id = format!("{id}-{who}");
            let mut to = None;
            property(ui, &id, tip, note, off, |w| {
                to = desk.draft.number(ui, &format!("{id}-field"), tip, now, w, |n| n.step(step.0, step.1).unit(unit).ends(ends).off(off));
            });
            to
        };
        const LONG: [f32; 2] = [0.0, 3600.0];
        let mends = Tip::new("Mends after", "How long after the last hit it starts to mend. 0 never does");
        let back = Tip::new("All back in", "How long it takes to be as new from nothing");
        let Some(part) = part else {
            let whole = |health, shield, mends_after, all_back_in| Some(Edit::Whole { health, shield, mends_after, all_back_in });
            const MOST: [f32; 2] = [0.0, 100_000.0];
            if let Some(v) = number("health-holds", Tip::new("Holds", "All the health there is. The parts keep their shares"), plan.health, "", MOST, (1.0, 0), "") {
                edit = whole(Some(v), None, None, None);
            }
            if let Some(v) = number("health-shield", Tip::new("Shield", "What a hit takes before the health"), plan.shield, "", MOST, (1.0, 0), "") {
                edit = whole(None, Some(v), None, None);
            }
            if let Some(v) = number("health-mends", mends, plan.mends_after, " s", LONG, (0.05, 1), "") {
                edit = whole(None, None, Some(v), None);
            }
            if let Some(v) = number("health-back", back, plan.all_back_in, " s", LONG, (0.05, 1), "") {
                edit = whole(None, None, None, Some(v));
            }
            if let Some(edit) = edit {
                desk.damage(cx.app, f, false, &[edit]);
            }
            // Which of several looks it is for is worth saying here.
            if let Some(look) = f.look() {
                let refusal = cx.app.own_health_refusal(&f.setup, look.index);
                let (words, does) = own_health_words(cx.app, f, look.index);
                let [x, y] = ui.cursor_screen_pos();
                ui.set_cursor_screen_pos([x + space::EDGE, y + space::WORD]);
                if Button::new("health-own", words, does).off(refusal.as_deref()).show(ui) {
                    desk.own_health(cx.app, f, look.index, cx.actions);
                }
                end_at(ui, [x, y + size::BUTTON + 2.0 * space::WORD]);
            }
            return;
        };
        let (share, all) = section.map_or((0.0, 0.0), |s| (s.share, plan.points(s)));
        let of = format!("of {}", tidy(plan.health));
        if let Some(v) = number("health-share", Tip::new("Share", "How much of the whole's health it holds. The others keep theirs"), share * 100.0, "%", [0.0, 100.0], (0.5, 1), "") {
            edit = Some(of_share(part, v / 100.0));
        }
        if let Some(v) = number("health-points", Tip::new("Holds", "The same, in points"), all, &of, [0.0, plan.health.max(1.0)], (0.5, 1), "") {
            edit = Some(of_points(part, v));
        }
        let (now, whole) = section.map_or((0.0, 0.0), |s| (s.mends_after, s.all_back_in));
        let of = |mends_after, all_back_in| Some(Edit::Part { part: part.to_owned(), share: None, points: None, mends_after, all_back_in, hit_by: None });
        if let Some(v) = number("health-mends", mends, now, " s", LONG, (0.05, 1), "") {
            edit = of(Some(v), None);
        }
        if let Some(v) = number("health-back", back, whole, " s", LONG, (0.05, 1), "") {
            edit = of(None, Some(v));
        }
        if let Some(edit) = edit {
            desk.damage(cx.app, f, false, &[edit]);
        }
    }

    /// The materials a hit on which is a hit on `part`.
    fn hit_by(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, plan: &Plan, part: Option<&str>) {
        let ui = cx.ui;
        let (Some(part), false) = (part, plan.materials.is_empty()) else { return };
        let on = plan.section(Some(part)).map(|s| s.hit_by.clone()).unwrap_or_default();
        let words = listed(&on.iter().map(String::as_str).collect::<Vec<_>>());
        if !self.band(ui, "side-hit-by", "Hit by", &words, false) {
            return;
        }
        words_in(ui, "A hit on any of these is a hit on it. Each belongs to one part.");
        for (n, material) in plan.materials.iter().enumerate() {
            let mut is = on.contains(material);
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + space::EDGE, y]);
            let tip = Tip::new(material, "A hit on this material is a hit on the part");
            let flipped = check(ui, &format!("hit-by-{n}"), &tip, &mut is, false, f.off());
            end_at(ui, [x, y + size::ROW]);
            if flipped {
                let mut all = on.clone();
                all.retain(|m| m != material);
                if is {
                    all.push(material.clone());
                }
                desk.damage(cx.app, f, false, &[Edit::Part { part: part.to_owned(), share: None, points: None, mends_after: None, all_back_in: None, hit_by: Some(all) }]);
            }
        }
    }

    /// The part's steps, a row each: a press goes to it in Damage.
    fn steps(&mut self, ui: &Ui, desk: &mut Desk, plan: &Plan, part: &str) -> Option<Bench> {
        let of = |s: State| plan.step(Some(part), s).map(|step| (s, step));
        let steps: Vec<(State, &Step)> = State::ALL.into_iter().skip(1).filter_map(of).collect();
        let words = frame::plural(steps.len(), "step", "steps");
        if !self.band(ui, "side-steps", "Damage", &words, false) {
            return None;
        }
        let mut to = None;
        for (state, step) in steps {
            let (when, does) = (plan.when(Some(part), step), step_words(step));
            let icon = if step.plays.is_some() { Icon::Effect } else { Icon::Crate };
            if Row::new(&format!("side-step-{}", state.id()), state.label()).icon(icon).note(&when).does(&does).list().show(ui).clicked {
                (desk.state, desk.go, to) = (state, true, Some(Bench::Damage));
            }
        }
        if Row::new("side-step-all", "Change them in Damage").icon(Icon::Forward).does("Shows the table of what damage does").list().show(ui).clicked {
            (desk.go, to) = (true, Some(Bench::Damage));
        }
        to
    }

    /// What is wrong with `part`, each with the button that puts it right.
    fn warned(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, plan: &Plan, part: Option<&str>) {
        let ui = cx.ui;
        for (n, warning) in plan.warnings().into_iter().filter(|w| part.is_some() && w.part.as_deref() == part).enumerate() {
            words_in(ui, &format!("{}.", warning.words));
            let Some((words, edits)) = warning.offer else { continue };
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + space::EDGE, y]);
            let id = format!("damage-offer-{n}");
            if Button::new(&id, words, "Puts it right, as one step of Undo").off(f.off()).show(ui) {
                desk.damage(cx.app, f, true, &edits);
            }
            end_at(ui, [x, y + size::BUTTON + space::WORD]);
        }
    }

    /// When the step picked comes and what happens then.
    fn step(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, view: &View, plan: &Plan, part: Option<&str>) {
        let ui = cx.ui;
        let state = if part.is_some() { desk.state } else { State::Destroyed };
        let who = part.unwrap_or("the whole");
        if state == State::New {
            if self.band(ui, "side-when", who, "new", true) {
                let versions = f.setup.versions(who);
                let mut names = vec!["None"];
                names.extend(versions.iter().map(String::as_str));
                let worn = f.look().map(|v| v.wears(who, versions));
                let on = match &worn {
                    Some(Wears::One(v)) => names.iter().position(|n| n == v).unwrap_or(0),
                    Some(Wears::Chance(_)) => names.len(),
                    _ => 0,
                };
                if let Some(n) = choice(ui, "step-new", Tip::new("Shows", "The version the look wears when it is new"), &names, on, &worn.as_ref().map(Wears::words).unwrap_or_default(), f.off())
                    && let Some(index) = f.setup.variant
                {
                    let permutation = n.checked_sub(1).map(|n| versions[n].clone());
                    desk.edit(cx.app, f, SetupEdit::Dress(vec![Garment { index, region: who.to_owned(), permutation }]));
                }
                words_in(ui, "Pick a cell after New to say what damage does.");
            }
            return;
        }
        let Some(step) = plan.step(part, state).cloned() else {
            if self.band(ui, "side-when", who, state.words(), true) {
                words_in(ui, "Nothing happens here yet.");
                let [x, y] = ui.cursor_screen_pos();
                ui.set_cursor_screen_pos([x + space::EDGE, y]);
                let add = Button::new("step-make", "Add a step", "It comes when so much is left, and shows the version named for it").icon(Icon::Add).off(f.off());
                if add.show(ui) {
                    desk.damage(cx.app, f, true, &made(plan, part, state, state.usual()));
                }
                end_at(ui, [x, y + size::BUTTON + space::WORD]);
            }
            return;
        };
        let mut edits: Vec<Edit> = Vec::new();
        self.when(cx, f, desk, plan, part, state, &step, &mut edits);
        self.then(cx, f, desk, view, plan, part, state, &step, &mut edits);
        if !edits.is_empty() {
            desk.damage(cx.app, f, false, &edits);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn when(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, plan: &Plan, part: Option<&str>, state: State, step: &Step, edits: &mut Vec<Edit>) {
        let ui = cx.ui;
        let off = f.off();
        let who = part.unwrap_or("the whole");
        if !self.band(ui, "side-when", "When", &format!("{who}, {}", state.words()), true) {
            return;
        }
        let key = format!("{who}-{}", state.id());
        let own = Some(step.section) == plan.section(part).map(|s| s.index);
        let with = comes_with(plan, part, step);
        let of = with.unwrap_or_else(|| of_its(plan, part));
        let tip = Tip::new("Left", "How much is left when it comes. A number typed here goes by its own health")
            .note(&of);
        let label = tip.note("Right click for the other trigger settings");
        let (mut to, mut anchor) = (None, None);
        Property { id: "step-left", tip: label, off, ..Property::default() }.show(ui, |w, name| {
            anchor = Some(*name);
            to = desk.draft.number(ui, &format!("step-left-{key}"), tip, step.left * 100.0, w, |n| n.step(1.0, 0).unit("%").ends([0.0, 100.0]).off(off));
        });
        if let Some(v) = to {
            edits.extend(comes_at(plan, part, state, v / 100.0));
        }
        let here = |e: StepEdit| Edit::Step(StepEdit { part: part.map(str::to_owned), state: Some(state), section: at_step(plan, part, state).section, ..e });
        let names = HIT_BY.map(|(_, words)| words);
        let on = HIT_BY.iter().position(|(id, _)| *id == step.hit_by).unwrap_or(0);
        if let Some(n) = choice(ui, "step-hit-by", Tip::new("Hit by", "What may bring it: any harm, a blast nearby, or a hit on the part itself"), &names, on, "", off) {
            edits.push(here(StepEdit { hit_by: Some(HIT_BY[n].0.to_owned()), ..StepEdit::default() }));
        }
        let mut second = |id: &str, tip: Tip<'_>, now: f32, unit: &str, ends: [f32; 2], step: (f32, usize)| {
            let mut to = None;
            property(ui, id, tip, "", off, |w| to = desk.draft.number(ui, &format!("{id}-{key}"), tip, now, w, |n| n.step(step.0, step.1).unit(unit).ends(ends).off(off)));
            to
        };
        if let Some(v) = second("step-waits", Tip::new("Waits", "How long after that it happens"), step.waits, " s", [0.0, 600.0], (0.01, 2)) {
            edits.push(here(StepEdit { waits: Some(v), ..StepEdit::default() }));
        }
        if let Some(anchor) = anchor
            && let Some(_popup) = inspector_menu(ui, "step-trigger", &anchor)
        {
            if let Some(part) = part {
                const OF: [&str; 2] = ["Its own health", "All of it is gone"];
                let whole = Some(step.section) == plan.whole;
                let tip = Tip::new("Goes by", "Its own health, or the whole's: then it comes when there is none left");
                let on = if own { 0 } else if whole { 1 } else { OF.len() };
                if let Some(n) = choice(ui, "step-goes-by", tip, &OF, on, &plan.when(Some(part), step), off) {
                    edits.extend(if n == 0 { comes_at(plan, Some(part), state, step.left) } else { comes_with_all(plan, part, state) });
                }
            }
            if let Some(v) = second("step-skip", Tip::new("Does not come", "How often it does not happen at all"), step.skip * 100.0, "%", [0.0, 100.0], (1.0, 0)) {
                edits.push(here(StepEdit { skip: Some(v / 100.0), ..StepEdit::default() }));
            }
            if own && step.needs > 0.0 {
                words_in(ui, &format!("Only a single hit of {} of it brings it.", percent(step.needs)));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn then(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, view: &View, plan: &Plan, part: Option<&str>, state: State, step: &Step, edits: &mut Vec<Edit>) {
        let ui = cx.ui;
        let off = f.off();
        if !self.band(ui, "side-then", "Then", &frame_steps(plan, part, state), true) {
            return;
        }
        let here = |e: StepEdit| Edit::Step(StepEdit { part: part.map(str::to_owned), state: Some(state), section: at_step(plan, part, state).section, ..e });
        let of = part.and_then(|p| plan.part(p));
        let version = of.and_then(|p| p.version(None, state));
        if let Some(of) = of {
            let mut names = vec!["None"];
            names.extend(of.versions.iter().map(String::as_str));
            let on = version.map_or(names.len(), |v| v.shows.as_ref().map_or(0, |s| names.iter().position(|n| n == s).unwrap_or(names.len())));
            let tip = Tip::new("Shows", "The version of the part in this look from then on");
            let now = version.and_then(|v| v.shows.as_deref()).unwrap_or("no version");
            if let Some(n) = choice(ui, "step-shows", tip, &names, on, now, off) {
                edits.push(here(StepEdit { shows: Some(n.checked_sub(1).map(|n| of.versions[n].clone())), ..StepEdit::default() }));
            }
        }
        // The points of the model, for where each happens.
        let mut points: Vec<&str> = view.points().collect();
        points.sort_unstable();
        points.dedup();
        let mut places = vec!["The middle of it"];
        places.extend(points);
        let place = |id: &str, words: &str, now: Option<&String>| {
            let on = now.map_or(0, |n| places.iter().position(|p| p == n).unwrap_or(places.len()));
            let picked = choice(ui, id, Tip::new(words, "The point of the model it happens at"), &places, on, now.map_or("", |n| n.as_str()), off);
            picked.map(|n| (n > 0).then(|| places[n].to_owned()))
        };
        if let Some(plays) = names_tag(cx, desk, "step-plays", Tip::new("Plays", "The effect or the sound when it comes"), &EFFECTS, step.plays.as_deref(), off) {
            edits.push(here(StepEdit { plays: Some(plays), ..StepEdit::default() }));
        }
        if step.plays.is_some()
            && let Some(at) = place("step-at", "At", step.at.as_ref())
        {
            edits.push(here(StepEdit { at: Some(at), ..StepEdit::default() }));
        }
        if let Some(v) = version {
            let tip = Tip::new("Keeps playing", "An effect that goes on for as long as it is so: smoke, sparks");
            if let Some(keeps) = names_tag(cx, desk, "step-keeps", tip, &LASTING, v.keeps_playing.as_deref(), off) {
                edits.push(here(StepEdit { keeps_playing: Some(keeps), ..StepEdit::default() }));
            }
        }
        if let Some(hurts) = names_tag(cx, desk, "step-hurts", Tip::new("Hurts", "The harm it does to what is near: a blast"), &HURTS, step.hurts.as_deref(), off) {
            edits.push(here(StepEdit { hurts: Some(hurts), ..StepEdit::default() }));
        }
        edits.extend(breaks(ui, f, plan, step, off).map(here));

        let seats = self.seat_names(cx, f, plan);
        let mut names = vec!["Nobody"];
        names.extend(seats.iter().map(String::as_str));
        let on = step.throws_out.as_ref().map_or(0, |s| names.iter().position(|n| n == s).unwrap_or(names.len()));
        if let Some(n) = choice(ui, "step-throws", Tip::new("Throws out", "Whoever sits there is thrown out of it"), &names, on, step.throws_out.as_deref().unwrap_or_default(), off) {
            edits.push(here(StepEdit { throws_out: Some(n.checked_sub(1).map(|n| seats[n].clone())), ..StepEdit::default() }));
        }
        let tip = Tip::new("Kills it", "The thing is dead from then on, whatever health it has left");
        property(ui, "step-kills", tip, "", off, |_| {
            let mut on = step.has("kills_object");
            if check(ui, "step-kills-field", &Tip::new("Yes", tip.does), &mut on, false, off) {
                edits.push(here(StepEdit { kills: Some(on), ..StepEdit::default() }));
            }
        });
        let stops: Vec<&str> = STOPS.iter().filter(|(flag, _)| step.has(flag)).map(|(_, words)| *words).collect();
        let tip = Tip::new("Stops", "What it can no longer do");
        let label = tip.note("Right click for additional effect settings");
        let mut anchor = None;
        Property { id: "step-stops", tip: label, off, ..Property::default() }.show(ui, |w, name| {
            anchor = Some(*name);
            Combo::new("step-stops-field", tip, &listed(&stops), w).off(off).list(ui, || {
                for (flag, words) in STOPS {
                    let on = step.has(flag);
                    if MenuRow::new(&format!("stops-{flag}"), words).does("It can't any more").check(on).show(ui) {
                        let mut flags = step.flags.clone();
                        flags.retain(|f| f != flag);
                        if !on {
                            flags.push(flag.to_owned());
                        }
                        edits.push(here(StepEdit { flags: Some(flags), ..StepEdit::default() }));
                    }
                }
            });
        });
        if let Some(anchor) = anchor
            && let Some(_popup) = inspector_menu(ui, "step-extra-effects", &anchor)
        {
            if let Some(v) = version.filter(|v| v.keeps_playing.is_some())
                && let Some(at) = place("step-keeps-at", "At", v.keeps_at.as_ref())
            {
                edits.push(here(StepEdit { keeps_at: Some(at), ..StepEdit::default() }));
            }
            if step.waits > 0.0
                && let Some(plays) = names_tag(cx, desk, "step-waits-plays", Tip::new("While it waits", "The effect that plays until it comes"), &EFFECTS, step.waits_plays.as_deref(), off)
            {
                edits.push(here(StepEdit { waits_plays: Some(plays), ..StepEdit::default() }));
            }
            if step.hurts.is_some()
                && let Some(at) = place("step-hurts-at", "At", step.hurts_at.as_ref())
            {
                edits.push(here(StepEdit { hurts_at: Some(at), ..StepEdit::default() }));
            }
        }
    }

    /// The names of its seats: the damage's own, then the thing's.
    fn seat_names(&mut self, cx: &Cx<'_, '_>, f: &Facts, plan: &Plan) -> Vec<String> {
        let doc = cx.app.shown_tags();
        let key = (doc.rev(), f.tag);
        if self.seats.as_ref().is_none_or(|(at, _)| *at != key) {
            let tag = tag_api::read_tag(doc, f.tag).unwrap_or_default();
            let seats = tag["fields"]["seats"].as_array().cloned().unwrap_or_default();
            let names = seats.iter().filter_map(|s| s["label"].as_str()).filter(|n| !n.is_empty()).map(str::to_owned);
            self.seats = Some((key, names.collect()));
        }
        let mut out: Vec<String> = plan.seats.iter().map(|(s, _)| s.clone()).collect();
        out.extend(self.seats.iter().flat_map(|(_, names)| names.iter().cloned()));
        let mut seen = std::collections::BTreeSet::new();
        out.retain(|n| seen.insert(n.clone()));
        out
    }

    /// How much of a hit on whoever sits in it reaches them.
    fn seats(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, plan: &Plan) {
        let ui = cx.ui;
        let seats = self.seat_names(cx, f, plan);
        if seats.is_empty() {
            return;
        }
        let said: Vec<String> = plan.seats.iter().map(|(s, takes)| format!("{s} {}", percent(*takes))).collect();
        let words = if said.is_empty() { String::new() } else { said.join(", ") };
        if !self.band(ui, "side-seats", "Seats", &words, false) {
            return;
        }
        for seat in &seats {
            let takes = plan.seats.iter().find(|(s, _)| s == seat).map_or(1.0, |(_, t)| *t);
            let id = format!("seat-{seat}");
            let tip = Tip::new(seat, "How much of a hit on whoever sits there reaches them");
            let mut to = None;
            property(ui, &id, tip, "", f.off(), |w| {
                to = desk.draft.number(ui, &format!("{id}-field"), tip, takes * 100.0, w, |n| n.step(1.0, 0).unit("%").ends([0.0, 100.0]).off(f.off()));
            });
            if let Some(v) = to {
                desk.damage(cx.app, f, false, &[Edit::Seat { seat: seat.clone(), takes: v / 100.0 }]);
            }
        }
    }
}

/// What comes off when the step does: what is fitted to a point, or joints
/// of a group.
fn breaks(ui: &Ui, f: &Facts, plan: &Plan, step: &Step, off: Option<&str>) -> Option<StepEdit> {
    let mut names = vec!["Nothing".to_owned()];
    let mut does = vec![StepEdit { breaks: Some(None), breaks_group: Some(None), breaks_off: Some(None), ..StepEdit::default() }];
    let mut on = 0;
    for point in f.setup.fitting_points() {
        if step.breaks_off.as_deref() == Some(point) {
            on = names.len();
        }
        names.push(format!("What is at {point}"));
        does.push(StepEdit { breaks_off: Some(Some(point.to_owned())), ..StepEdit::default() });
    }
    for group in &plan.groups {
        for (id, words) in LETS_GO {
            if step.breaks.as_deref() == Some(id) && step.breaks_group.as_ref() == Some(group) {
                on = names.len();
            }
            names.push(format!("{words} {group}"));
            does.push(StepEdit { breaks: Some(Some(id.to_owned())), breaks_group: Some(Some(group.clone())), ..StepEdit::default() });
        }
    }
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let n = choice(ui, "step-breaks", Tip::new("Breaks off", "What lets go of the thing: something fitted to it, or its joints"), &names, on, "", off)?;
    does.into_iter().nth(n)
}

/// When a version of `part` is seen: `when new`, `major damage`.
fn shown_when(plan: Option<&Plan>, part: &str, version: &str, worn: bool) -> String {
    if worn {
        return "when new".to_owned();
    }
    let part = plan.and_then(|p| p.part(part));
    let shows = |s: &State| part.and_then(|p| p.version(None, *s)).is_some_and(|v| v.shows.as_deref() == Some(version));
    State::ALL.into_iter().skip(1).find(shows).map(|s| s.words().to_owned()).unwrap_or_default()
}


/// How many steps are in one cell, when it is not one.
fn frame_steps(plan: &Plan, part: Option<&str>, state: State) -> String {
    match plan.steps(part, state).len() {
        0 | 1 => String::new(),
        n => format!("the first of {n}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::model_damage::plan::tests::cart;

    #[test]
    fn a_card_says_when_its_version_is_seen() {
        let plan = cart();
        assert_eq!(shown_when(Some(&plan), "wheel", "base", true), "when new");
        assert_eq!(shown_when(Some(&plan), "wheel", "major", false), "major damage");
        assert_eq!(shown_when(Some(&plan), "lamp", "base", false), "");
        assert_eq!(shown_when(None, "wheel", "major", false), "");
    }

    #[test]
    fn a_list_reads_as_a_sentence() {
        assert_eq!(listed(&[]), "nothing");
        assert_eq!(listed(&["Walking"]), "Walking");
        assert_eq!(listed(&["Walking", "Hitting", "Shooting"]), "Walking, Hitting and Shooting");
    }
}

#[cfg(all(test, feature = "native"))]
mod rename_tests {
    use dear_imgui_rs::Key;

    use super::*;
    use crate::app::shell::Doc;
    use crate::app::{Action, App, shell_tests::Temp, tag_tests};
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::Step;

    #[test]
    fn f2_in_properties_keeps_a_rejected_look_name_for_correction() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 800.0], 1.0) else { return };
        let dir = Temp::new("model-look-name");
        let bytes = crate::api::anim::tests::anim_map_with(true, true);
        let (mut app, ..) = tag_tests::app_with_registry(&dir.0, bytes, tags::registry::Registry::builtin());
        let tag = tag_api::find_tag(app.shown_tags(), r"bipd:invented\stickman").unwrap();
        app.session.set_allow_growth(true);
        app.tags.allow_growth = true;
        app.model_setup_edit(tag, SetupEdit::New { name: "taken".into() }).unwrap();
        app.model_setup_edit(tag, SetupEdit::Select(Some(0))).unwrap();
        app.dispatch(Action::OpenDoc(Doc::Tag(tag)));
        app.show_tag_tab(tag, "biped", None).unwrap();
        app.model_view.state_for(tag).set_bench(Bench::Looks);
        h.frames(&mut app, 4).unwrap();
        h.studio.shell.focus_pane(&mut app, "properties");
        h.frames(&mut app, 3).unwrap();
        let there: Vec<_> = h.scene.items.iter().map(|i| i.label.clone()).collect();
        assert!(h.scene.find("##look-name-field").is_ok(), "{there:?}");

        let key = |h: &mut Headless, app: &mut App, key| h.step(app, &Step::Key(key, 1)).unwrap();
        let name = |app: &mut App| app.model_setup(tag).unwrap().variants[0].name.clone();
        key(&mut h, &mut app, Key::F2);
        key(&mut h, &mut app, Key::Home);
        h.hold(Key::ModShift, true);
        key(&mut h, &mut app, Key::End);
        h.hold(Key::ModShift, false);
        key(&mut h, &mut app, Key::Backspace);
        key(&mut h, &mut app, Key::Enter);
        assert_eq!(name(&mut app), "default", "blank leaves the saved name");

        h.frames(&mut app, 2).unwrap();
        h.step(&mut app, &Step::Type("taken".into())).unwrap();
        key(&mut h, &mut app, Key::Enter);
        assert_eq!(name(&mut app), "default", "a taken name leaves the saved name");

        h.frames(&mut app, 2).unwrap();
        h.step(&mut app, &Step::Type("_revised".into())).unwrap();
        key(&mut h, &mut app, Key::Enter);
        assert_eq!(name(&mut app), "taken_revised", "the field kept the rejected input");
    }
}
