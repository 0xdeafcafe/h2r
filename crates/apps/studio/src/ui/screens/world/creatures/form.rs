//! The Flock pane (docs/apps/studio/creatures.md, "The Flock pane"): what
//! the picked flock is of, how many there are, where they stay, come from
//! and go, and its numbers to type. With none picked, what the next one is.

use ::content::creatures_doc::{Flock, MANNERS, MOST_CREATURES, N, Rule, Sink, Source};
use dear_imgui_rs::{Key, Ui};

use super::behaviour::{self, Sheet};
use super::species::{Picker, called};
use crate::app::CreatureAction as Do;
use crate::app::creatures::{Change, Pick, Put};
use crate::app::{Action, App};
use crate::ui::kit::button::{self, Button, Tool};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, Number, TextField, Vector};
use crate::ui::kit::flags::{Flag, Flags};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::rename::{self, Draft};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::{self, Area, Len, Pad};
use crate::ui::kit::words;
use crate::ui::screens::world::{land, parts};
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Form {
    /// The bands that are folded, by their id.
    folded: Vec<&'static str>,
    /// The name being typed, and whose.
    typed: Option<Draft<(usize, String)>>,
    picker: Picker,
}

fn act(cx: &mut Cx<'_, '_>, action: Do) {
    cx.actions.push(Action::Creature(action));
}

/// A script refers to a flock by name, so two flocks cannot share it.
pub(super) fn rename_flock(app: &mut App, flock: usize, name: &str) -> Result<(), String> {
    let others = app.session.flocks().iter().enumerate().filter(|(i, _)| *i != flock).map(|(_, f)| f.name.as_str());
    rename::unique(name, others)?;
    app.creature_apply(Do::Change { flock, change: Change::Name(name.to_owned()), drag: false })
        .map(drop)
        .map_err(|why| why.message().to_owned())
}

/// A number of `is`'s kind, as the pane shows it.
struct Ask<'a> {
    id: &'a str,
    tip: Tip<'a>,
    /// What a point of drag adds, and the places it shows.
    step: (f32, usize),
    ends: Option<[f32; 2]>,
    unit: &'a str,
}

impl Ask<'_> {
    fn show(&self, ui: &Ui, value: f32) -> Option<f32> {
        self.show_meter(ui, value, self.ends)
    }

    fn show_meter(&self, ui: &Ui, value: f32, meter: Option<[f32; 2]>) -> Option<f32> {
        let mut now = value;
        let mut changed = false;
        land::property(ui, self.id, self.tip, None, |w| {
            changed = self.control(ui, w, &mut now, meter);
        });
        (changed && now.is_finite()).then_some(now)
    }

    fn control(&self, ui: &Ui, width: f32, value: &mut f32, meter: Option<[f32; 2]>) -> bool {
        let field = Number::new(self.id, self.tip, width).unit(self.unit);
        self.ends.map_or(field, |ends| field.ends(ends)).step(self.step.0, self.step.1).show_meter(ui, value, meter)
    }
}

/// Number `n` of `flock` as a row. What it was set to.
fn number(ui: &Ui, flock: &Flock, n: N) -> Option<f32> {
    let is = n.is();
    let unit = match n {
        N::Rate => "a second",
        _ if is.unit == "degrees" => "\u{b0}",
        _ => is.unit,
    };
    let label = if n == N::Rate { "Arrive" } else { is.name };
    let (speed, places) = if behaviour::is_angle(n) {
        (1.0, 0)
    } else if matches!(n, N::Rate | N::MiddleNear) {
        (0.05, 1)
    } else if is.ends[1] <= 5.0 {
        (0.01, 2)
    } else {
        (0.05, 2)
    };
    // These bars show the usual range without limiting the saved value.
    let meter = match n {
        N::Rate | N::MiddleNear => [0.0, 5.0],
        _ if Rule::ALL.iter().any(|rule| rule.strength() == n) => [0.0, 1.0],
        _ => is.ends,
    };
    let id = format!("flock-{}", is.id);
    let ask = Ask { id: &id, tip: Tip::new(label, is.does), step: (speed, places), ends: Some(is.ends), unit };
    ask.show_meter(ui, behaviour::shown(n, flock.numbers[n]), Some(meter)).map(|v| behaviour::kept(n, v.max(behaviour::floor(n))))
}

impl Form {
    /// A band, with room for tools at its right, and whether it is open.
    fn band(&mut self, ui: &Ui, id: &'static str, words: &str, note: &str, tools: impl FnOnce()) -> bool {
        let folded = self.folded.contains(&id);
        let mut open = !folded;
        form::band_with(ui, id, words, note, &mut open, size::TOOL + space::ICON, tools);
        if open == folded {
            if open {
                self.folded.retain(|f| *f != id);
            } else {
                self.folded.push(id);
            }
        }
        open
    }

    /// With no flock picked: what a press on the level puts there.
    pub(super) fn next(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        Area::here(ui, cx.room).scroll(ui, "##flock-next", |col| col.put(|_| {
            let flocks = cx.app.session.flocks();
            let title = if flocks.is_empty() {
                "No flocks yet"
            } else if !flocks.iter().any(|flock| super::visible(cx.app, flock)) {
                "No flocks in this BSP"
            } else {
                "New flock"
            };
            words::note(ui, title, None);
            let held = cx.app.creature_held().unwrap_or_default();
            if let Some(id) = self.creature(cx, &held) {
                act(cx, Do::Hold { creature: Some(id), manner: None });
            }
            let manner = cx.app.manner_held(&held);
            let on = MANNERS.iter().position(|m| m == manner).unwrap_or(0);
            let tip = Tip::new("Like", manner.does);
            land::property(ui, "flock-manner", tip, None, |w| {
                let chosen = Combo::new("flock-manner", tip, manner.name, w).choose(ui, &MANNERS.map(|m| m.name), on);
                if let Some(manner) = chosen.and_then(|n| MANNERS.get(n)) {
                    act(cx, Do::Hold { creature: None, manner: Some(manner) });
                }
            });
            if cx.app.creatures.placing != Some(Put::Flock) {
                land::acts(ui, |_| {
                    let off = held.is_empty().then_some("Pick a creature first");
                    if Button::new("flock-first", "New flock", "Draw where the flock stays").icon(Icon::Creature).off(off).show(ui) {
                        act(cx, Do::Arm(Some(Put::Flock)));
                    }
                });
            }
        }));
    }

    /// The creature picker and a link to its model, in one row.
    fn creature(&mut self, cx: &mut Cx<'_, '_>, on: &str) -> Option<String> {
        let ui = cx.ui;
        let name = called(on);
        let tip = Tip::new("Creature", "What they are. One of another level is brought into this").note(on);
        let mut picked = None;
        land::property(ui, "flock-creature", tip, None, |w| {
            let parts: &[Len] = if on.is_empty() { &[Len::REST] } else { &[Len::REST, Len::Is(size::FIELD)] };
            layout::across(ui, [w, size::FIELD], parts, space::ICON, |n, cell| {
                if n == 0 {
                    let field = Combo::new("flock-creature", tip, &name, cell.width()).icon(Icon::Creature);
                    picked = self.picker.pick(cx, "flock-creature", &field, on);
                } else if Tool::new("flock-look", Icon::Open, "Open model", "Opens the creature’s model and materials")
                    .side(cell.width()).show(ui)
                {
                    look(cx, on);
                }
            });
        });
        picked
    }

    /// Flock `f`, with `pick` of it picked.
    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>, sheet: &mut Sheet, f: usize, pick: Pick) {
        let ui = cx.ui;
        let Some(flock) = cx.app.session.flocks().get(f).cloned() else { return };
        let set = |change: Change| Do::Change { flock: f, change, drag: false };
        let drag = |change: Change| Do::Change { flock: f, change, drag: true };
        Area::here(ui, cx.room).scroll(ui, "##flock-form", |col| col.put(|_| {
            self.name(cx, f, &flock.name);
            if let Some(id) = self.creature(cx, &flock.creature) {
                act(cx, set(Change::Creature(id)));
            }
            if self.band(ui, "flock-many", "How many", "", || {}) {
                many(cx, &flock, &drag);
            }
            let mut again = false;
            let on = cx.app.creatures.placing == Some(Put::Area);
            if self.band(ui, "flock-where", "Where they stay", "", || {
                again = Tool::new("flock-draw", Icon::Volume, "Draw it again", "Then drag over the ground: the box they stay in").on(on).show(ui);
            }) {
                place(cx, &flock, &set, &drag);
            }
            if again {
                act(cx, Do::Arm((!on).then_some(Put::Area)));
            }
            self.sources(cx, f, &flock, pick, &drag);
            self.sinks(cx, f, &flock, pick, &drag);
            if std::mem::take(&mut sheet.reveal_controls) {
                self.folded.retain(|id| !matches!(*id, "flock-does" | "flock-inspected"));
            }
            let mut graph = false;
            if self.band(ui, "flock-does", "What they do", "", || {
                graph = Tool::new("#flock-graph", Icon::Graph, "Show the graph", "Brings the graph of what they do in front").show(ui);
            }) {
                rules(cx, &flock, sheet, &set);
                if let Some((title, numbers)) = sheet.inspected(&flock)
                    && self.band(ui, "flock-inspected", title, "", || {})
                {
                    for n in numbers {
                        if let Some(v) = number(ui, &flock, n) {
                            act(cx, drag(Change::Number(n, v)));
                        }
                    }
                }
                speed(ui, &flock, &mut sheet.speed_open, |change| act(cx, drag(change)));
            }
            if graph {
                cx.show_pane(super::GRAPH);
            }
            let bsp = cx.app.bsp_now().or_else(|| u16::try_from(flock.bsp).ok());
            let n = super::bsp_count(cx.app, bsp);
            let limit = ::content::creatures_doc::MOST;
            if self.band(ui, "flock-game", "In the game", &format!("{n} of {limit} flocks"), || {}) {
                game(cx, &flock, &set);
                for fault in cx.app.flock_faults(f) {
                    land::say(ui, Level::Warning, fault);
                }
            }
        }));
    }

    /// Its name, kept with Return.
    fn name(&mut self, cx: &mut Cx<'_, '_>, f: usize, name: &str) {
        let ui = cx.ui;
        if self.typed.as_ref().is_none_or(|draft| draft.of.0 != f || draft.of.1 != name) {
            self.typed = Some(Draft::new((f, name.to_owned()), name).unfocused());
        }
        let tip = Tip::new("Name", "What scripts call it, to start it and stop it");
        let mut finished = None;
        land::property(ui, "flock-name", tip, None, |w| {
            if let Some(draft) = &mut self.typed {
                let field = TextField::new("flock-name", tip, "", w);
                finished = draft.show_checked(ui, field, |name| rename_flock(cx.app, f, name));
            }
        });
        if finished.is_some() {
            self.typed = None;
        }
    }

    fn sources(&mut self, cx: &mut Cx<'_, '_>, f: usize, flock: &Flock, pick: Pick, drag: &dyn Fn(Change) -> Do) {
        let ui = cx.ui;
        let put = ("flock-add-source", "Add a place they come from", "Then press on the ground where some come in", Put::Source);
        if !self.places(cx, "flock-sources", "Come from", flock.sources.len(), put) {
            return;
        }
        for (n, s) in flock.sources.iter().enumerate() {
            let mine = Pick::Source(f, n);
            row(cx, mine, pick, &format!("Entry {}", n + 1), s.radius, "Where some of the flock come in");
            if pick == mine
                && let Some(now) = source(ui, *s, flock.sources.len() > 1)
            {
                act(cx, drag(Change::Source(n, now)));
            }
        }
    }

    fn sinks(&mut self, cx: &mut Cx<'_, '_>, f: usize, flock: &Flock, pick: Pick, drag: &dyn Fn(Change) -> Do) {
        let ui = cx.ui;
        let put = ("flock-add-sink", "Add a place they go to", "Then press on the ground where they go. One that gets there is gone, and another comes in", Put::Sink);
        if !self.places(cx, "flock-sinks", "Go to", flock.sinks.len(), put) {
            return;
        }
        if flock.sinks.is_empty() {
            land::say(ui, Level::Info, "Nowhere: they stay until the level is left");
        }
        for (n, s) in flock.sinks.iter().enumerate() {
            let mine = Pick::Sink(f, n);
            row(cx, mine, pick, &format!("Exit {}", n + 1), s.radius, "Where they go, and are gone");
            if pick == mine
                && let Some(now) = sink(ui, *s)
            {
                act(cx, drag(Change::Sink(n, now)));
            }
        }
    }

    /// A band of places, with the tool that arms the next. Whether it is
    /// open.
    fn places(&mut self, cx: &mut Cx<'_, '_>, id: &'static str, words: &str, count: usize, (add, name, does, put): (&str, &str, &str, Put)) -> bool {
        let ui = cx.ui;
        let on = cx.app.creatures.placing == Some(put);
        let mut arm = false;
        let open = self.band(ui, id, words, &count.to_string(), || arm = Tool::new(add, Icon::Add, name, does).on(on).show(ui));
        if arm {
            act(cx, Do::Arm((!on).then_some(put)));
        }
        open
    }
}

/// Open the creature's own tag, which the Model screen shows with its parts
/// and materials.
pub(super) fn look(cx: &mut Cx<'_, '_>, creature: &str) {
    let path = creature.split_once(':').map_or(creature, |(_, path)| path);
    parts::open_tag(cx, path, Some(*b"crea"));
}

fn population(ui: &Ui, [least, most]: [i16; 2]) -> Option<[i16; 2]> {
    let count = |id, tip, value, limit| {
        let ask = Ask { id, tip, step: (0.1, 0), ends: Some([0.0, f32::from(limit)]), unit: "" };
        ask.show_meter(ui, f32::from(value), None).map(|v| v.round() as i16)
    };
    let cap = Tip::new("At most", "How many creatures the flock can have at once");
    let stored = Tip::new("At least", "The minimum saved with the flock. Its effect in the game is unconfirmed");
    let stored = count("flock-least", stored, least, most.clamp(0, MOST_CREATURES)).map(|v| [v, most]);
    let cap = count("flock-most", cap, most, MOST_CREATURES).map(|v| [least.min(v), v]);
    cap.or(stored)
}

fn many(cx: &mut Cx<'_, '_>, flock: &Flock, drag: &dyn Fn(Change) -> Do) {
    let ui = cx.ui;
    if let Some(to) = population(ui, flock.count) {
        act(cx, drag(Change::Count(to)));
    }
    if let Some(v) = number(ui, flock, N::Rate) {
        act(cx, drag(Change::Number(N::Rate, v)));
    }
    let tip = Tip::new("Size", "The smallest and largest size they arrive at");
    land::property(ui, "flock-size", tip, None, |width| {
        layout::across(ui, [width, size::FIELD], &[Len::REST; 2], space::ICON, |i, cell| {
            let n = [N::SizeLow, N::SizeHigh][i];
            let is = n.is();
            let id = format!("flock-{}", is.id);
            let ask = Ask { id: &id, tip: Tip::new(is.name, is.does), step: (0.01, 2), ends: Some(is.ends), unit: is.unit };
            let mut value = flock.numbers[n];
            if ask.control(ui, cell.width(), &mut value, None) && value.is_finite() {
                act(cx, drag(Change::Number(n, value)));
            }
        });
    });
}

fn place(cx: &mut Cx<'_, '_>, flock: &Flock, set: &dyn Fn(Change) -> Do, drag: &dyn Fn(Change) -> Do) {
    let ui = cx.ui;
    let names: Vec<String> = cx.app.session.volumes().map_or_else(Vec::new, |v| (0..v.triggers.len()).map(|i| v.caption(i)).collect());
    let words: Vec<&str> = ["None"].into_iter().chain(names.iter().map(String::as_str)).collect();
    let on = usize::try_from(flock.area).map_or(0, |a| a + 1);
    let tip = Tip::new("Area", "The box they turn back at. A trigger volume of the level: others can use it too");
    land::property(ui, "flock-area", tip, None, |w| {
        let shown = words.get(on).copied().unwrap_or("Gone from the level");
        if let Some(n) = Combo::new("flock-area", tip, shown, w).icon(Icon::Volume).choose(ui, &words, on) {
            act(cx, set(Change::Area(n.checked_sub(1))));
        }
    });
    if let Some(v) = number(ui, flock, N::Margin) {
        act(cx, drag(Change::Number(N::Margin, v)));
    }
    let tip = Tip::new("Stay inside", "They are held inside its walls. Else they turn back, and one that is frightened can get out");
    if let Some(on) = check(ui, "flock-held", tip, flock.is(Flock::HELD)) {
        act(cx, set(Change::Flag(Flock::HELD, on)));
    }
    let bsps = cx.app.scenario_bsps();
    if bsps.len() > 1 {
        let words: Vec<&str> = bsps.iter().map(|b| b.name.as_str()).collect();
        let on = bsps.iter().position(|b| i32::from(b.index) == i32::from(flock.bsp)).unwrap_or(words.len());
        let tip = Tip::new("Structure", "The part of the level it goes with: there are none while that part is not loaded");
        land::property(ui, "flock-bsp", tip, None, |w| {
            let shown = words.get(on).copied().unwrap_or("Gone from the level");
            if let Some(n) = Combo::new("flock-bsp", tip, shown, w).choose(ui, &words, on)
                && let Ok(bsp) = i16::try_from(bsps[n].index)
            {
                act(cx, set(Change::Structure(bsp)));
            }
        });
    }
}

/// A box to tick, in a row. What it was set to.
fn check(ui: &Ui, id: &str, tip: Tip<'_>, mut on: bool) -> Option<bool> {
    let mut hit = false;
    land::property(ui, id, tip, None, |_| hit = button::tick(ui, id, &tip, &mut on, None));
    hit.then_some(on)
}

/// A place's row: a press picks it, and one picked gives the flock back.
fn row(cx: &mut Cx<'_, '_>, mine: Pick, pick: Pick, words: &str, radius: f32, does: &str) {
    let ui = cx.ui;
    let id = match mine {
        Pick::Flock(_) => return,
        Pick::Source(_, n) => format!("flock-source-{n}"),
        Pick::Sink(_, n) => format!("flock-sink-{n}"),
    };
    let icon = if matches!(mine, Pick::Sink(..)) { Icon::Target } else { Icon::Drop };
    let note = format!("{radius:.1} units");
    let row = Row::new(&id, words).list().icon(icon).note(&note).does(does).selected(pick == mine, cx.focused);
    let hit = row.trail_on_hover(Icon::Delete, "Delete", "Takes it out").show(ui);
    if hit.trail || hit.at.key(ui, Key::Delete) || hit.at.key(ui, Key::Backspace) {
        act(cx, Do::Remove(mine));
    } else if hit.opened {
        act(cx, Do::Select(Some(mine)));
        act(cx, Do::Frame(mine));
    } else if hit.clicked {
        act(cx, Do::Select(Some(if pick == mine { Pick::Flock(mine.flock()) } else { mine })));
    }
    if let Some(_menu) = menu::context(ui, &id, &hit.at) {
        thing_menu(cx, mine);
    }
}

/// The menu of a flock's or a place's row.
pub(super) fn thing_menu(cx: &mut Cx<'_, '_>, pick: Pick) {
    let ui = cx.ui;
    if MenuRow::new("flock-go", "Go to it").does("Brings the camera to it").icon(Icon::Fit).key(Bound::Own("F")).show(ui) {
        act(cx, Do::Select(Some(pick)));
        act(cx, Do::Frame(pick));
    }
    if let Pick::Flock(f) = pick
        && MenuRow::new("flock-copy", "Duplicate").does("Puts one like it beside it, with an area of its own").icon(Icon::Duplicate).key(Bound::Own("Cmd+D")).show(ui)
    {
        act(cx, Do::Copy(f));
    }
    menu::rule(ui);
    if MenuRow::new("flock-delete", "Delete").does("Takes it out").icon(Icon::Delete).key(Bound::Own("Delete")).danger().show(ui) {
        act(cx, Do::Remove(pick));
    }
}

fn at(ui: &Ui, id: &str, does: &str, now: [f32; 3]) -> Option<[f32; 3]> {
    let tip = Tip::new("At", does);
    let mut to = now;
    let mut changed = false;
    land::property(ui, id, tip, None, |w| {
        changed = Vector { id, tip, width: w, speed: 0.05, decimals: 2, unit: "", steers: false, change: Default::default(), off: None }.show(ui, &mut to).changed;
    });
    (changed && to.iter().all(|v| v.is_finite())).then_some(to)
}

fn source(ui: &Ui, s: Source, several: bool) -> Option<Source> {
    let to = at(ui, "flock-source-at", "Where they come in", s.at).map(|at| Source { at, ..s });
    let ask = Ask { id: "flock-source-round", tip: Tip::new("Round it", "They come in within this of it, on every side"), step: (0.02, 2), ends: Some([0.0, 20.0]), unit: "units" };
    let to = to.or(ask.show(ui, s.radius).map(|v| Source { radius: v.max(0.0), ..s }));
    let ask = Ask { id: "flock-source-way", tip: Tip::new("Start off", "The way they go when they come in"), step: (1.0, 0), ends: None, unit: "\u{b0}" };
    let to = to.or(ask.show(ui, s.yaw.to_degrees()).map(|v| Source { yaw: v.to_radians(), ..s }));
    if !several {
        return to;
    }
    let does = "How often this one is taken beside the others. With 0 on all of them each is taken as often";
    let ask = Ask { id: "flock-source-often", tip: Tip::new("How often", does), step: (0.01, 2), ends: Some([0.0, 10.0]), unit: "" };
    to.or(ask.show(ui, s.weight).map(|v| Source { weight: v.max(0.0), ..s }))
}

fn sink(ui: &Ui, s: Sink) -> Option<Sink> {
    let to = at(ui, "flock-sink-at", "Where they go", s.at).map(|at| Sink { at, ..s });
    let ask = Ask { id: "flock-sink-round", tip: Tip::new("Gone within", "One this near to it is gone. 0 counts as 1"), step: (0.02, 2), ends: Some([0.0, 20.0]), unit: "units" };
    to.or(ask.show(ui, s.radius).map(|v| Sink { radius: v.max(0.0), ..s }))
}

/// The preset and the rules as ticks.
fn rules(cx: &mut Cx<'_, '_>, flock: &Flock, sheet: &mut Sheet, set: &dyn Fn(Change) -> Do) {
    let ui = cx.ui;
    let on = flock.manner().and_then(|m| MANNERS.iter().position(|of| of == m));
    let tip = Tip::new("Like", "Puts every number here to those of one way of going about");
    land::property(ui, "flock-like", tip, None, |w| {
        let shown = on.map_or("Their own way", |n| MANNERS[n].name);
        let chosen = Combo::new("flock-like", tip, shown, w).choose(ui, &MANNERS.map(|m| m.name), on.unwrap_or(MANNERS.len()));
        if let Some(manner) = chosen.and_then(|n| MANNERS.get(n)) {
            act(cx, set(Change::Manner(manner)));
        }
    });
    rule_ticks(ui, flock, |rule, on| {
        if on {
            sheet.pick(rule);
        }
        act(cx, set(Change::Rule(rule, on)));
    });
}

fn rule_ticks(ui: &Ui, flock: &Flock, mut edit: impl FnMut(Rule, bool)) {
    let rules = [Rule::Middle, Rule::Forward, Rule::Align, Rule::Wander, Rule::Apart, Rule::Danger, Rule::Level, Rule::Sink];
    let ids = rules.map(|rule| format!("flock-rule-{}", rule.id()));
    let list: [Flag<'_>; 8] = std::array::from_fn(|i| Flag { bit: i as u32, name: rules[i].name(), does: rules[i].does() });
    let mut bits = rules.iter().enumerate().fold(0u64, |bits, (i, &rule)| bits | u64::from(flock.has(rule)) << i);
    crate::ui::screens::parts::inset(ui, Pad::sides(space::EDGE, 0.0), |width| {
        let flags = Flags { id: "flock-rules", list: &list, width, was: None, off: None };
        flags.show_named(ui, &mut bits, &ids.each_ref().map(String::as_str));
    });
    for (i, rule) in rules.into_iter().enumerate() {
        let on = bits & (1 << i) != 0;
        if on != flock.has(rule) {
            edit(rule, on);
        }
    }
}

fn speed(ui: &Ui, flock: &Flock, open: &mut bool, mut edit: impl FnMut(Change)) {
    form::band(ui, "flock-speed", "Speed", "", open);
    if *open {
        for n in [N::Throttle, N::MaxThrottle] {
            if let Some(v) = number(ui, flock, n) {
                edit(Change::Number(n, v));
            }
        }
    }
}

fn game(cx: &mut Cx<'_, '_>, flock: &Flock, set: &dyn Fn(Change) -> Do) {
    let ui = cx.ui;
    let tip = Tip::new("Wait for a script", "None come until a script calls flock_start with its name");
    if let Some(on) = check(ui, "flock-waits", tip, flock.is(Flock::WAITS)) {
        act(cx, set(Change::Flag(Flock::WAITS, on)));
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use dear_imgui_rs::Condition;

    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};

    fn draw(h: &mut Headless, flock: &mut Flock, open: &mut bool) {
        h.draw(|ui| {
            ui.window("Flock controls")
                .position([24.0, 24.0], Condition::Always)
                .size([304.0, 400.0], Condition::Always)
                .build(|| {
                    if let Some(count) = population(ui, flock.count) {
                        flock.count = count;
                    }
                    let mut toggled = None;
                    rule_ticks(ui, flock, |rule, on| toggled = Some((rule, on)));
                    if let Some((rule, on)) = toggled {
                        flock.rule(rule, on);
                    }
                    speed(ui, flock, open, |_| {});
                });
        }).unwrap();
    }

    fn click(h: &mut Headless, flock: &mut Flock, open: &mut bool, id: &str) {
        let (_, at) = h.scene.find(id).unwrap();
        for down in [false, true, false] {
            h.mouse(at, down);
            draw(h, flock, open);
        }
    }

    #[test]
    fn the_rule_tick_edits_the_flock_and_speed_opens_both_fields() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 480.0], 1.0) else { return };
        let mut flock = Flock::default();
        flock.rule(Rule::Middle, false);
        let mut open = false;
        draw(&mut h, &mut flock, &mut open);
        let cell = |rule: &str| h.scene.find(&format!("###flock-rule-{rule}")).unwrap().0;
        let [middle, forward, align] = ["middle", "forward", "align"].map(cell);
        assert!(middle[2] <= forward[0]);
        assert_eq!(middle[1], forward[1]);
        assert_eq!(align[1] - middle[1], size::FLAG);
        click(&mut h, &mut flock, &mut open, "###flock-rule-middle");
        assert!(flock.has(Rule::Middle));
        assert!(h.scene.find("##flock-max_throttle-press").is_err());
        click(&mut h, &mut flock, &mut open, "###flock-speed");
        assert!(open);
        assert!(h.scene.find("##flock-throttle-press").is_ok());
        assert!(h.scene.find("##flock-max_throttle-press").is_ok());
        assert!(h.scene.find("##flock-turns_over-press").is_err());
    }

    #[test]
    fn typing_a_stored_minimum_does_not_raise_the_population_cap() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 480.0], 1.0) else { return };
        let mut flock = Flock { count: [2, 12], ..Flock::default() };
        let mut open = false;
        draw(&mut h, &mut flock, &mut open);
        click(&mut h, &mut flock, &mut open, "##flock-least-press");
        h.type_text("20");
        draw(&mut h, &mut flock, &mut open);
        h.hold(Key::Enter, true);
        draw(&mut h, &mut flock, &mut open);
        h.hold(Key::Enter, false);
        draw(&mut h, &mut flock, &mut open);
        assert_eq!(flock.count, [12, 12]);
    }
}
