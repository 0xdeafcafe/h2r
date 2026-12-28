//! The Properties pane of an effect (docs/apps/studio/design/effect.md, "A
//! particle"): what is picked on the Timeline, or the effect itself. Each
//! row is one of the document's edits.

use effect_edit::{CurveName, Edit, Field, ItemId, Kind, List, Plain, Reference};
use map::FourCC;

use super::Open;
use super::curve::{Curves, Did, Of};
use super::film::Film;
use super::line::{Line, curve_words, edit};
use super::plain::{Plainly, TagAsked, TagRow, WIDE, back, field};
use super::value::drawn;
use crate::app::Action;
use crate::app::effect_edit::EffectAction;
use crate::app::fx::way;
use crate::app::tag_api;
use crate::fields::row::is_angle;
use crate::ui::kit::layout::{self, Len, Pad};
use crate::ui::kit::button::{Button, Tool, check, tick};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Combo, Number, Vector, note};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::parts::{Run, leaf, opens, row, words_in};
use crate::ui::screens::pick::Pick;
use crate::ui::screens::tag::side::Panes;
use crate::ui::shell::Cx;

const PMOV: FourCC = FourCC(*b"pmov");
const LSND: FourCC = FourCC(*b"lsnd");
const NOWHERE: &str = "Where the effect is";
/// The things that use it the pane lists. The rest are in the Used by pane.
const USERS: usize = 6;

const COMES_OUT: [CurveName; 3] = [CurveName::SpawnRate, CurveName::Lifespan, CurveName::Speed];
const LIFE: [CurveName; 4] = [CurveName::Size, CurveName::Spin, CurveName::Tint, CurveName::Alpha];
/// The fields that have a place of their own above the rest.
const PLACED: [&str; 3] = ["camera_mode", "fade", "lod"];

pub(super) struct Side {
    curves: Curves,
    run: Run,
    pick: Pick,
    open: [bool; 5],
    particles: bool,
    own: bool,
    own_more: bool,
    first_event_open: bool,
    used: bool,
    emitter: usize,
    of: Option<ItemId>,
}

impl Default for Side {
    fn default() -> Self {
        Self {
            curves: Curves::default(), run: Run::default(), pick: Pick::default(),
            open: [true, true, true, false, false], particles: true, own: true,
            own_more: false, first_event_open: false, used: true, emitter: 0, of: None,
        }
    }
}

/// Where an item is, as `tag.set` names it.
fn item_path(id: ItemId) -> String {
    let list = match id.list {
        List::Parts => "parts",
        List::Beams => "beams",
        List::Pushes => "accelerations",
        List::Particles => "particle_systems",
    };
    format!("events[{}].{list}[{}]", id.event, id.index)
}

/// What a curve of a particle does, in a line.
fn does(curve: CurveName) -> &'static str {
    match curve {
        CurveName::SpawnRate => "Particles made each tick, thirty ticks a second",
        CurveName::Lifespan => "How long each particle lives",
        CurveName::Speed => "How fast each one sets off, in units a second",
        CurveName::Spin => "How fast each one turns",
        CurveName::Size => "Times the particle's own size",
        CurveName::Tint => "Coloured over the particle's own colour",
        CurveName::Alpha => "Of the particle's own opacity",
        CurveName::ShapeSize => "How far the shape goes from its middle",
        CurveName::Spread => "How far they go to the side of their direction",
        CurveName::BeamColour => "Along the beam",
        CurveName::BeamAlpha => "How much of the beam is seen, along it",
        CurveName::BeamWidth => "Along the beam",
        CurveName::BeamLength => "How far it goes",
        CurveName::BeamYaw | CurveName::BeamPitch => "How far it bends, along the beam",
    }
}

impl Side {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, open: &Open, line: &mut Line, film: &Film, live: bool, beside: &Panes) {
        self.run.settle(cx.ui);
        self.curves.settle(cx.ui);
        let ask = std::mem::take(&mut line.wants_tag);
        let picked = line.items();
        if self.of != picked.first().copied() {
            (self.of, self.emitter) = (picked.first().copied(), 0);
        }
        match (picked.as_slice(), line.event()) {
            ([one], _) => self.item(cx, open, *one, film, ask, live),
            ([], Some(0)) => {
                self.effect(cx, open, beside);
                if opens(cx.ui, "effect-first-event", "Event", "", &mut self.first_event_open) {
                    self.event(cx, open, 0);
                }
            }
            ([], Some(event)) => self.event(cx, open, event),
            ([], None) => self.effect(cx, open, beside),
            (many, _) => {
                words_in(cx.ui, &format!("{} things are picked. Pick one to see its values", many.len()));
                let ui = cx.ui;
                let remove = layout::column(ui, |column| {
                    column.inset(Pad::sides(space::EDGE, 0.0), |inner| {
                        inner.put(|_| Button::new("effect-many-delete", "Delete them", "Takes them all out").icon(Icon::Delete).off(open.off).show(ui))
                    })
                });
                if remove {
                    cx.actions.push(edit(open.tag, Edit::Remove { items: many.to_vec() }, None));
                }
            }
        }
    }

    // ------------------------------------------------------------- one thing

    fn item(&mut self, cx: &mut Cx<'_, '_>, open: &Open, id: ItemId, film: &Film, ask: bool, live: bool) {
        let Some(item) = open.item(id) else { return };
        let ui = cx.ui;
        let at = item_path(id);
        if let Some(why) = open.wrong.get(&id) {
            feedback::message(ui, Level::Error, why, ui.content_region_avail()[0]);
        }
        let fields = open.doc.fields(id).unwrap_or_default();
        let find = |name: &str| fields.iter().find(|f| f.field == name);
        let particle = item.kind == Kind::Particles;
        if ask {
            self.particles = true;
        }
        self.emitter = self.emitter.min(item.emitters.saturating_sub(1));
        if !particle || !live || opens(ui, "effect-particles", "Particles", "", &mut self.particles) {
            if particle && live {
                super::reach(cx, open.tag);
            }
            self.tag_of(cx, open, item, &at, ask);
            marker(cx, open, item, &at, film);
            if particle {
                self.movement(cx, open, item, &at);
                if let Some(f) = find("camera_mode") {
                    self.item_field(cx, open, id, &at, f);
                }
            }
        }
        let source = open.source(id, self.emitter);
        if let Some(source) = source.as_deref() {
            let n = self.emitter;
            let shown = |name: CurveName| source.view.curves.iter().position(|c| c.id.curve == name);
            if item.kind == Kind::Beam {
                for name in CurveName::BEAM {
                    if let Some(i) = shown(name) {
                        self.curve(cx, open, source, i);
                    }
                }
            } else {
                if opens(ui, "effect-comes-out", "Comes out", "", &mut self.open[0]) {
                    for i in COMES_OUT.into_iter().filter_map(shown) {
                        self.curve(cx, open, source, i);
                    }
                }
                if opens(ui, "effect-life", "Over its life", "", &mut self.open[1]) {
                    for i in LIFE.into_iter().filter_map(shown) {
                        self.curve(cx, open, source, i);
                    }
                }
                if opens(ui, "effect-shape", "Shape", "", &mut self.open[2]) {
                    let field = |name| source.view.fields.iter().find(|f| f.field == name);
                    if let Some(f) = field("emission_shape") {
                        self.emitter_field(cx, open, (id, n), &at, f);
                    }
                    if let Some(i) = shown(CurveName::Spread) {
                        self.curve(cx, open, source, i);
                    }
                    if let Some(f) = field("translational_offset") {
                        self.emitter_field(cx, open, (id, n), &at, f);
                    }
                }
            }
        }
        if let (Some(lod), Some(fade)) = (find("lod"), find("fade")) {
            let far = if let Plain::Numbers(v) = &lod.value { v.first().copied().unwrap_or(0.0) } else { 0.0 };
            let words = if far > 0.0 { format!("{} units", super::value::number(f64::from(far))) } else { String::new() };
            if opens(ui, "effect-far", "Far away", &words, &mut self.open[3]) {
                self.item_field(cx, open, id, &at, fade);
                self.item_field(cx, open, id, &at, lod);
            }
        }
        let mut shows = self.open[4] || !particle;
        if opens(ui, "effect-rest", "More", "", &mut shows) {
            if !particle || !live {
                super::reach(cx, open.tag);
            }
            if particle {
                self.emitter_controls(cx, open, item);
                if let Some(source) = source.as_deref() {
                    if let Some(i) = source.view.curves.iter().position(|c| c.id.curve == CurveName::ShapeSize) {
                        self.curve(cx, open, source, i);
                    }
                    if let Some(f) = source.view.fields.iter().find(|f| f.field == "relative_direction") {
                        self.emitter_field(cx, open, (id, self.emitter), &at, f);
                    }
                }
            }
            for f in fields.iter().filter(|f| !PLACED.contains(&f.field)) {
                self.item_field(cx, open, id, &at, f);
            }
        }
        if particle {
            self.open[4] = shows;
        }
    }

    fn tag_of(&mut self, cx: &mut Cx<'_, '_>, open: &Open, item: &effect_edit::Item, at: &str, ask: bool) {
        let name = match item.id.list {
            List::Parts => "reference",
            List::Beams => "shader",
            List::Particles => "particle",
            List::Pushes => return,
        };
        let groups: Vec<FourCC> = item.kind.takes().iter().filter_map(|g| g.as_bytes().try_into().ok().map(FourCC)).collect();
        let label = if item.kind == Kind::Particles { "Particle" } else { item.kind.label() };
        let tip = Tip::new(label, "The tag this part of the effect is");
        let now = item.reference.as_ref().map_or("", |r| r.path.as_str());
        let path = format!("{at}.{name}");
        let asked = TagRow { id: "effect-tag", tip, now, groups: &groups, path: &path, off: open.off, ask }.show(cx, open.tag, &mut self.pick);
        let reference = match asked {
            Some(TagAsked::To(group, path)) => Some(Reference { group: group.to_string(), path }),
            Some(TagAsked::Clear) => None,
            Some(TagAsked::Reset) => return back(cx, open.tag, &path),
            None => return,
        };
        cx.actions.push(edit(open.tag, Edit::Reference { item: item.id, reference }, None));
    }

    /// Which of a system's sources the rows are of.
    fn emitter_controls(&mut self, cx: &mut Cx<'_, '_>, open: &Open, item: &effect_edit::Item) {
        let ui = cx.ui;
        let count = item.emitters;
        self.emitter = self.emitter.min(count.saturating_sub(1));
        let tip = Tip::new("Source", "A system can send its particles from more than one place at once");
        row(ui, false, &Property { id: "effect-source", tip, off: open.off, ..Property::default() }, |w| {
            let buttons = [Len::REST, Len::Is(size::FIELD), Len::Is(size::FIELD)];
            layout::across(ui, [w.min(WIDE), size::FIELD], &buttons, space::ICON, |n, cell| match n {
                0 => {
                    let names: Vec<String> = (1..=count).map(|n| format!("{n} of {count}")).collect();
                    let names: Vec<&str> = names.iter().map(String::as_str).collect();
                    let shown = names.get(self.emitter).copied().unwrap_or("None");
                    if let Some(n) = Combo::new("effect-source-list", tip, shown, cell.width()).choose(ui, &names, self.emitter) {
                        self.emitter = n;
                    }
                }
                1 => {
                    if Tool::new("effect-source-add", Icon::Add, "Add a source", "A copy of this one").side(size::FIELD).off(open.off).show(ui) {
                        let like = (count > 0).then_some(self.emitter);
                        cx.actions.push(edit(open.tag, Edit::AddEmitter { item: item.id, like }, None));
                        self.emitter = count;
                    }
                }
                _ => {
                    let last = (count < 2).then_some("It has only this one");
                    if Tool::new("effect-source-take", Icon::Remove, "Take it out", "Takes this source out").side(size::FIELD).off(open.off.or(last)).show(ui) {
                        cx.actions.push(edit(open.tag, Edit::RemoveEmitter { item: item.id, emitter: self.emitter }, None));
                        self.emitter = self.emitter.saturating_sub(1);
                    }
                }
            });
        });
    }

    fn movement(&mut self, cx: &mut Cx<'_, '_>, open: &Open, item: &effect_edit::Item, at: &str) {
        let Some(source) = open.source(item.id, self.emitter) else { return };
        let tip = Tip::new("Moves like", "What pulls and slows its particles once they are out: gravity, drag, wind");
        let path = format!("{at}.emitters[{}].movement", self.emitter);
        let now = source.view.movement.as_deref().unwrap_or("");
        let asked = TagRow { id: "effect-moves", tip, now, groups: &[PMOV], path: &path, off: open.off, ask: false }.show(cx, open.tag, &mut self.pick);
        let to = match asked {
            Some(TagAsked::To(_, path)) => Some(path),
            Some(TagAsked::Clear) => None,
            Some(TagAsked::Reset) => return back(cx, open.tag, &path),
            None => return,
        };
        cx.actions.push(edit(open.tag, Edit::Movement { item: item.id, emitter: self.emitter, path: to }, None));
    }

    fn curve(&mut self, cx: &mut Cx<'_, '_>, open: &Open, source: &super::Source, n: usize) {
        let (curve, line) = (&source.view.curves[n], &source.lines[n]);
        let (words, unit) = curve_words(curve.id.curve);
        // A formula is drawn by keys that only come near it.
        let near = (curve.off > 1e-3).then(|| format!("Its keys come within {} of the game's own line", super::value::number(curve.off * unit.by)));
        let tip = Tip::new(words, does(curve.id.curve)).note(near.as_deref().unwrap_or(""));
        let id = format!("effect-curve-{:x}", super::line::code(super::line::Part::Curve(curve.id)));
        let was = source.was[n].as_ref();
        let was_words = was.map(|w| drawn(&w.shape, &w.line, unit, None).shown);
        let of = Of { id: &id, tip, shape: &curve.shape, line, unit, drive: curve.drive, off: open.off, was: was_words.as_deref(), wide: false };
        match self.curves.row(cx.ui, &mut self.run, &of) {
            Some(Did::Shape(shape, run)) => cx.actions.push(edit(open.tag, Edit::Curve { at: curve.id, shape }, run)),
            Some(Did::Drive(by)) => cx.actions.push(edit(open.tag, Edit::Drive { at: curve.id, by }, None)),
            Some(Did::Back) => {
                let Some(was) = was else { return };
                let mut edits = vec![Edit::Function { at: curve.id, bytes: was.bytes.clone() }];
                edits.extend(was.drive.filter(|by| Some(*by) != curve.drive).map(|by| Edit::Drive { at: curve.id, by }));
                cx.actions.push(Action::Effect(EffectAction::Edit { tag: open.tag, edits, run: None }));
            }
            None => {}
        }
    }

    fn item_field(&mut self, cx: &mut Cx<'_, '_>, open: &Open, item: ItemId, at: &str, f: &Field) {
        let path = format!("{at}.{}", f.field);
        if let Some(value) = plain(cx, open, &path, f) {
            let run = self.run.typed();
            cx.actions.push(edit(open.tag, Edit::Field { item, emitter: None, field: f.field.to_owned(), value }, run));
        }
    }

    fn emitter_field(&mut self, cx: &mut Cx<'_, '_>, open: &Open, (item, n): (ItemId, usize), at: &str, f: &Field) {
        let path = format!("{at}.emitters[{n}].{}", f.field);
        if let Some(value) = plain(cx, open, &path, f) {
            let run = self.run.typed();
            cx.actions.push(edit(open.tag, Edit::Field { item, emitter: Some(n), field: f.field.to_owned(), value }, run));
        }
    }

    // -------------------------------------------------- an event, the effect

    fn event(&mut self, cx: &mut Cx<'_, '_>, open: &Open, event: usize) {
        let Some(now) = open.line.events.get(event) else { return };
        let ui = cx.ui;
        let mut to = None;
        let mut pair = |id: &str, words: &str, does: &str, path: &str, was: [f64; 2]| {
            let mut v = was.map(|v| v as f32);
            let tip = Tip::new(words, does);
            let path = format!("events[{event}].{path}");
            let stands = cx.studio.tags.panel.stands(cx.app.shown_tags(), open.tag, &path);
            let mut moved = false;
            let hit = row(ui, false, &Property { id, tip, change: stands.change, was: &stands.was, off: open.off, ..Property::default() }, |w| {
                let field = Vector { id: &format!("{id}-field"), tip, width: w, speed: 0.01, decimals: 3, unit: "s", steers: false, change: stands.change, off: open.off };
                moved = field.show(ui, &mut v).changed;
            });
            if hit.reset {
                back(cx, open.tag, &path);
            }
            moved.then(|| [f64::from(v[0].min(v[1])).max(0.0), f64::from(v[0].max(v[1])).max(0.0)])
        };
        if let Some(wait) = pair("effect-wait", "Waits", "How long after the one before it ends, at least and at most", "delay_bounds", now.wait) {
            to = Some(Edit::Event { event, wait: Some(wait), length: None, chance: None, hold: false });
        }
        if let Some(length) = pair("effect-lasts", "Lasts", "How long it goes on, at least and at most", "duration_bounds", now.length) {
            to = Some(Edit::Event { event, wait: None, length: Some(length), chance: None, hold: false });
        }
        let tip = Tip::new("Plays", "How often it plays at all when the effect does");
        row(ui, false, &Property { id: "effect-chance", tip, off: open.off, ..Property::default() }, |w| {
            let mut v = (now.chance * 100.0) as f32;
            if Number::new("effect-chance-field", tip, w).ends([0.0, 100.0]).step(0.5, 0).unit("%").off(open.off).show(ui, &mut v) {
                to = Some(Edit::Event { event, wait: None, length: None, chance: Some(f64::from(v) / 100.0), hold: false });
            }
        });
        let tip = Tip::new("Repeats", "What loops the effect goes back to this event");
        let mut on = open.line.loops && open.line.loops_to == event;
        row(ui, false, &Property { id: "effect-loops", tip, off: open.off, ..Property::default() }, |_| {
            if check(ui, "effect-loops-here", &Tip::new("From here", tip.does), &mut on, false, open.off) {
                to = Some(if on { Edit::LoopTo { event } } else { Edit::PlayOnce });
            }
        });
        if let Some(to) = to {
            let run = self.run.typed();
            cx.actions.push(edit(open.tag, to, run));
        }
    }

    fn effect(&mut self, cx: &mut Cx<'_, '_>, open: &Open, beside: &Panes) {
        let ui = cx.ui;
        // The page itself says that nothing is in it, and what to do.
        for note in open.notes.iter().filter(|n| n.item.is_none() && !open.line.items.is_empty()) {
            feedback::message(ui, Level::Warning, &note.what, ui.content_region_avail()[0]);
        }
        let path = open.doc.key().path.clone();
        row(ui, false, &Property { id: "effect-name", tip: Tip::new("Name", "The last of its path").note(&path), ..Property::default() }, |_| note(ui, leaf(&path)));
        let count = open.line.items.len();
        let kind = match count {
            0 => "Effect".to_owned(),
            1 => "Effect, one thing in it".to_owned(),
            _ => format!("Effect, {count} things in it"),
        };
        row(ui, false, &Property { id: "effect-kind", tip: Tip::new("Kind", "What the tag is"), ..Property::default() }, |_| note(ui, &kind));
        if !opens(ui, "effect-own", "Effect", "", &mut self.own) {
            return self.used_by(cx, open, beside);
        }
        let names: Vec<String> = open.line.events.iter().map(|e| if e.start < effect_edit::TICK * 0.5 { "The start".to_owned() } else { format!("{:.2} s", e.start) }).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let tip = Tip::new("Repeats", "It goes back and plays on for as long as what plays it wants it");
        let mut repeats = open.line.loops;
        let off = open.off.or(open.line.events.is_empty().then_some("There is nothing in it to repeat yet"));
        row(ui, false, &Property { id: "effect-repeat", tip, off, ..Property::default() }, |_| {
            if tick(ui, "effect-repeat-on", &tip, &mut repeats, off) {
                cx.actions.push(edit(open.tag, if repeats { Edit::LoopTo { event: 0 } } else { Edit::PlayOnce }, None));
            }
        });
        let tip = Tip::new("Repeats from", "Where it goes back to when what plays it loops it");
        if open.line.loops && names.len() > 1 {
            row(ui, false, &Property { id: "effect-repeats", tip, off: open.off, ..Property::default() }, |w| {
                let shown = names.get(open.line.loops_to).copied().unwrap_or("The start");
                if let Some(event) = Combo::new("effect-repeats-list", tip, shown, w).off(open.off).choose(ui, &names, open.line.loops_to) {
                    cx.actions.push(edit(open.tag, Edit::LoopTo { event }, None));
                }
            });
        }
        let tip = Tip::new("Hum", "The sound that goes on for as long as the effect does");
        let now = open.line.sound.as_ref().map_or("", |s| s.path.as_str());
        let asked = TagRow { id: "effect-hum", tip, now, groups: &[LSND], path: "looping_sound", off: open.off, ask: false }.show(cx, open.tag, &mut self.pick);
        match asked {
            Some(TagAsked::To(_, path)) => cx.actions.push(edit(open.tag, Edit::Sound { path: Some(path) }, None)),
            Some(TagAsked::Clear) => cx.actions.push(edit(open.tag, Edit::Sound { path: None }, None)),
            Some(TagAsked::Reset) => back(cx, open.tag, "looping_sound"),
            None => {}
        }
        if opens(ui, "effect-own-more", "More", "", &mut self.own_more) {
            super::reach(cx, open.tag);
            for f in open.doc.effect_fields() {
                if let Some(value) = plain(cx, open, f.field, &f) {
                    let run = self.run.typed();
                    cx.actions.push(edit(open.tag, Edit::EffectField { field: f.field.to_owned(), value }, run));
                }
            }
        }
        self.used_by(cx, open, beside);
    }

    /// The things that play it, each a press away.
    fn used_by(&mut self, cx: &mut Cx<'_, '_>, open: &Open, beside: &Panes) {
        let count = beside.note("used-by").unwrap_or_default();
        if !opens(cx.ui, "effect-used-by", "Used by", &count, &mut self.used) {
            return;
        }
        let users = beside.users(USERS);
        if users.is_empty() {
            words_in(cx.ui, "nothing yet");
        }
        for (n, user) in users.iter().enumerate() {
            let hit = Row::new(&format!("effect-user-{n}"), &user.name).icon(user.icon).note(&user.does).does("Opens it. With Command it opens beside this one").show(cx.ui);
            if hit.clicked
                && let Some(entry) = cx.app.shown_tags().tag(open.tag).cloned()
            {
                beside.open_user(cx, &entry, user);
            }
        }
        if users.len() == USERS {
            words_in(cx.ui, "The Used by pane has all of them");
        }
    }
}

/// Where on the object an item is.
fn marker(cx: &mut Cx<'_, '_>, open: &Open, item: &effect_edit::Item, at: &str, film: &Film) {
    let ui = cx.ui;
    let mut names: Vec<String> = open.line.markers.iter().flatten().cloned().chain(film.markers()).chain(item.marker.clone()).collect();
    names.sort();
    names.dedup();
    names.insert(0, NOWHERE.to_owned());
    let on = item.marker.as_ref().and_then(|m| names.iter().position(|n| n == m)).unwrap_or(0);
    let shown: Vec<String> = names.iter().map(|n| way(n).map_or_else(|| n.clone(), |w| format!("{n} ({})", w.words))).collect();
    let shown: Vec<&str> = shown.iter().map(String::as_str).collect();
    let tip = Tip::new("Comes from", "The marker of the object it starts at, or a way the game knows. Pick what it is fired from to choose any of that object's");
    let path = format!("{at}.{}", if item.id.list == List::Beams { "location_index" } else { "location" });
    let stands = cx.studio.tags.panel.stands(cx.app.shown_tags(), open.tag, &path);
    let hit = row(ui, false, &Property { id: "effect-marker", tip, change: stands.change, was: &stands.was, off: open.off, ..Property::default() }, |w| {
        if let Some(n) = Combo::new("effect-marker-list", tip, shown[on], w).icon(Icon::Target).change(stands.change).off(open.off).choose(ui, &shown, on) {
            let marker = (n > 0).then(|| names[n].clone());
            cx.actions.push(edit(open.tag, Edit::Marker { item: item.id, marker }, None));
        }
    });
    if hit.reset {
        back(cx, open.tag, &path);
    }
}

/// A plain field of the effect at `path`: what it was changed to.
fn plain(cx: &mut Cx<'_, '_>, open: &Open, path: &str, f: &Field) -> Option<Plain> {
    let ui = cx.ui;
    let doc = cx.app.shown_tags();
    let angle = tag_api::resolve(doc, open.tag, path).is_ok_and(|(_, _, f)| is_angle(&f));
    let stands = cx.studio.tags.panel.stands(doc, open.tag, path);
    let words = if f.field == "emission_shape" { "From a" } else { f.label };
    let choices = if f.field == "camera_mode" { &["Any view", "First person", "Third person", "Both views"][..] } else { f.choices };
    let tip = Tip::new(words, "A value the game reads with this part").note(path);
    let id = format!("effect-{path}");
    let mut to = None;
    let p = Property { id: &id, tip, change: stands.change, was: &stands.was, off: open.off, ..Property::default() };
    let hit = row(ui, false, &p, |w| {
        let id = format!("{id}-field");
        to = field(ui, &Plainly { id: &id, tip, choices, angle, colour: false, change: stands.change, off: open.off }, &f.value, w);
    });
    if to.is_none() && hit.reset {
        back(cx, open.tag, path);
    }
    to
}
