//! A value of an effect in the pane beside it
//! (docs/apps/studio/design/effect.md, "A particle"): its line and its
//! number in a row, and under the one that is open its keys, what moves it
//! and its shapes. The document's edits are the screen's: a row answers the
//! whole value as it is asked to be ([`Did`]).

use dear_imgui_rs::{MouseButton, Ui};
use effect_edit::key_curves::{Ease, Keyed};
use effect_edit::{Drive, INPUTS, Line, Shape, WAVES, Wave};

use super::value::{self, At, Dot, Preset, Unit};
use crate::ui::kit::button::check;
use crate::ui::kit::curve::CurveField;
use crate::ui::kit::field::{self, Change, Combo, Number, note};
use crate::ui::kit::form::Property;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::timeline::{Clock, Hit, Item, Key, Span, Timeline, Track};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::screens::parts::{Run, row};

/// The open curve's height without its ruler.
const HIGH: f32 = 96.0;
/// A colour's keys lie on a plain track.
const LOW: f32 = 24.0;
/// The most a value's fields take of a form.
const WIDE: f32 = 280.0;
/// The alpha beside a colour.
const ALPHA_W: f32 = 60.0;

/// What a value's row is asked to be.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Did {
    /// Its new shape; the number is of the drag it is part of.
    Shape(Shape, Option<u64>),
    Drive(Drive),
}

/// A value to draw.
#[derive(Clone, Copy)]
pub(super) struct Of<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub shape: &'a Shape,
    /// The game's own values along it.
    pub line: &'a Line,
    pub unit: Unit,
    /// What moves it, for one that says.
    pub drive: Option<Drive>,
    pub off: Option<&'a str>,
    /// There is room for a form's rows.
    pub wide: bool,
}

/// The value a drag began at, and what it has come to.
struct Held {
    id: String,
    base: Shape,
    ends: [f64; 2],
    now: Shape,
}

#[derive(Default)]
pub(super) struct Curves {
    open: Option<String>,
    span: Option<Span>,
    held: Option<Held>,
    /// The curve copied last.
    clip: Option<Shape>,
}

impl Curves {
    /// Lets go of a drag nobody is in any more. Once a frame.
    pub(super) fn settle(&mut self, ui: &Ui) {
        if !ui.is_mouse_down(MouseButton::Left) && !ui.is_mouse_released(MouseButton::Left) {
            self.held = None;
        }
    }

    fn open(&mut self, id: &str) {
        self.close();
        self.open = Some(id.to_owned());
    }

    fn close(&mut self) {
        (self.open, self.span, self.held) = (None, None, None);
    }

    /// The value's row, and what is under it while it is open.
    pub(super) fn row(&mut self, ui: &Ui, run: &mut Run, of: &Of<'_>) -> Option<Did> {
        let drawn = value::drawn(of.shape, of.line, of.unit, None);
        let open = self.open.as_deref() == Some(of.id);
        let scales = !matches!(of.shape, Shape::Colour { .. } | Shape::Other { .. });
        let list = format!("##{}-menu", of.id);
        let mut did = None;
        let property = Property { id: of.id, tip: of.tip, change: Change::None, value: &drawn.shown, selected: open, off: of.off, ..Property::default() };
        let hit = row(ui, of.wide, &property, |w| {
            let curve = CurveField {
                id: &format!("{}-curve", of.id),
                tip: of.tip,
                lines: &drawn.lines,
                strip: &drawn.strip,
                shown: &drawn.shown,
                width: w.min(WIDE),
                open,
                scales,
                change: Change::None,
                off: of.off,
            };
            let hit = curve.show(ui);
            if hit.opened {
                if open { self.close() } else { self.open(of.id) }
            }
            if let Some(by) = hit.scaled {
                let held = self.hold(of, drawn.ends);
                let now = value::scaled(&held.base, f64::from(by));
                held.now = now.clone();
                did = Some(Did::Shape(now, run.dragged(hit.done)));
                if hit.done {
                    self.held = None;
                }
            }
            if hit.menu {
                menu::open_here(ui, &list);
            }
        });
        if hit.selected || hit.edit {
            if open { self.close() } else { self.open(of.id) }
        }
        if let Some(_list) = menu::here(ui, &list) {
            did = self.menu(ui, of).map(|s| Did::Shape(s, None)).or(did);
        }
        if self.open.as_deref() == Some(of.id) {
            did = self.keys(ui, run, of).or(did);
        }
        did
    }

    /// The drag of this value, begun now if there is none.
    fn hold(&mut self, of: &Of<'_>, ends: [f64; 2]) -> &mut Held {
        if self.held.as_ref().is_some_and(|h| h.id != of.id) {
            self.held = None;
        }
        self.held.get_or_insert_with(|| Held { id: of.id.to_owned(), base: of.shape.clone(), ends, now: of.shape.clone() })
    }

    /// The shapes it can take, and copy and paste.
    fn menu(&mut self, ui: &Ui, of: &Of<'_>) -> Option<Shape> {
        let mut to = None;
        let number = !matches!(of.shape, Shape::Colour { .. });
        if number {
            for (n, preset) in Preset::ALL.into_iter().enumerate() {
                let (words, does) = preset.words();
                if MenuRow::new(&format!("shape-{n}"), words).does(does).off(of.off).show(ui) {
                    to = Some(preset.shape(of.line));
                }
            }
            menu::rule(ui);
        }
        let between = of.shape.is_between();
        if MenuRow::new("differs", "Differs each time").does("Each one lies between two curves").check(between).off(of.off).show(ui) {
            to = Some(value::differing(of.shape, !between));
        }
        menu::rule(ui);
        if MenuRow::new("copy", "Copy the curve").key(Bound::Own("Cmd+C")).show(ui) {
            self.clip = Some(of.shape.clone());
        }
        let why = match &self.clip {
            None => Some("Copy a curve first"),
            Some(clip) if !value::alike(clip, of.shape) => Some("A colour and a number do not take each other's place"),
            Some(_) => of.off,
        };
        if MenuRow::new("paste", "Paste the curve").key(Bound::Own("Cmd+V")).off(why).show(ui) {
            to = self.clip.clone();
        }
        to
    }

    /// What is under the row of the open value.
    fn keys(&mut self, ui: &Ui, run: &mut Run, of: &Of<'_>) -> Option<Did> {
        let mut did = None;
        if matches!(of.shape, Shape::Number { .. } | Shape::Colour { .. }) {
            did = self.picture(ui, run, of);
        }
        did = did.or_else(|| self.figures(ui, run, of));
        if let Some(drive) = of.drive {
            did = did.or_else(|| moved_by(ui, of, drive).map(Did::Drive));
        }
        did
    }

    /// Its line with its keys, to drag.
    fn picture(&mut self, ui: &Ui, run: &mut Run, of: &Of<'_>) -> Option<Did> {
        let [x, y] = ui.cursor_screen_pos();
        let room = ui.content_region_avail()[0];
        let high = if matches!(of.shape, Shape::Colour { .. }) { LOW } else { HIGH };
        let held = self.held.as_ref().filter(|h| h.id == of.id);
        let ends = held.map(|h| h.ends);
        let shape = held.map_or(of.shape, |h| &h.now);
        let drawn = value::drawn(shape, of.line, of.unit, ends);
        let ends = drawn.ends;
        // The keys of a drag keep the numbers they had when it began.
        let dots = match held {
            Some(h) => {
                let want = value::dots(&h.now, ends);
                let base = value::dots(&h.base, ends);
                if want.len() == base.len() { want } else { base }
            }
            None => value::dots(shape, ends),
        };
        let words = ends.map(|v| of.unit.say(v));
        let keys = dots.iter().map(|d| Key { id: d.id, at: d.at as f32, value: d.height });
        let track = Track { high, keys: keys.collect(), lines: drawn.lines, ends: Some([words[1].as_str(), words[0].as_str()]).filter(|_| high > LOW), ..Track::default() };
        let span = self.span.get_or_insert_with(Span::bare);
        let tall = size::RULER + high + 2.0;
        ui.set_cursor_screen_pos([x + space::EDGE, y]);
        let id = format!("{}-keys", of.id);
        let hits = Timeline { id: &id, length: 1.0, clock: Clock::Frames(100.0), step: 0.0, tracks: &[track], marks: &[], range: None, snap: false, takes: None, off: of.off }.show(
            ui,
            [(room - 2.0 * space::EDGE).max(1.0), tall],
            span,
        );
        end_at(ui, [x, y + tall + space::ICON]);
        let picked: Vec<u32> = span.picked.iter().filter_map(|i| if let Item::Key(k) = i { Some(*k) } else { None }).collect();
        let mut did = None;
        let list = format!("##{}-key-menu", of.id);
        for hit in hits {
            match hit {
                Hit::KeysMoved { keys, done } => {
                    let to: Vec<Dot> = keys.iter().map(|k| Dot { id: k.id, at: f64::from(k.at), height: k.value }).collect();
                    let held = self.hold(of, ends);
                    let now = value::moved(&held.base, held.ends, &to);
                    held.now = now.clone();
                    did = Some(Did::Shape(now, run.dragged(done)));
                    if done {
                        self.held = None;
                    }
                }
                Hit::AddKey { at, value, .. } => did = Some(Did::Shape(value::added(of.shape, ends, f64::from(at), value), None)),
                Hit::Delete if !picked.is_empty() => {
                    did = Some(Did::Shape(value::removed(of.shape, &picked), None));
                    self.span = None;
                }
                Hit::Menu { on: Some(Item::Key(_)), .. } => menu::open_here(ui, &list),
                Hit::Menu { .. } => menu::open_here(ui, &format!("##{}-menu", of.id)),
                _ => {}
            }
        }
        if let Some(_list) = menu::here(ui, &list) {
            for (n, ease) in Ease::ALL.into_iter().filter(|e| *e != Ease::Free).enumerate() {
                if MenuRow::new(&format!("ease-{n}"), ease.name()).does("How it goes on to the next key").off(of.off).show(ui) {
                    did = Some(Did::Shape(value::eased(of.shape, &picked, ease), None));
                }
            }
            menu::rule(ui);
            if MenuRow::new("take", "Delete").danger().key(Bound::Own("Delete")).off(of.off).show(ui) {
                did = Some(Did::Shape(value::removed(of.shape, &picked), None));
                self.span = None;
            }
        }
        did
    }

    /// The value in numbers: the key that is picked, or all of it.
    fn figures(&self, ui: &Ui, run: &mut Run, of: &Of<'_>) -> Option<Did> {
        let id = |part: &str| format!("{}-{part}", of.id);
        let picked = self.span.iter().flat_map(|s| &s.picked).filter_map(|i| if let Item::Key(k) = i { Some(*k) } else { None });
        let mut picked: Vec<u32> = picked.collect();
        picked.truncate(2);
        let mut to = None;
        if let [one] = picked.as_slice()
            && let Some((at, now)) = value::key(of.shape, *one)
        {
            let mut when = at * 100.0;
            if figure(ui, of, &id("at"), Tip::new("At", "How far along the key is"), Unit { words: "%", by: 1.0 }, &mut when) {
                to = Some(value::set_key(of.shape, *one, when / 100.0, now));
            }
            match now {
                At::Number(mut v) => {
                    if figure(ui, of, &id("value"), Tip::new("Value", "What it is at the key"), of.unit, &mut v) {
                        to = Some(value::set_key(of.shape, *one, at, At::Number(v)));
                    }
                }
                At::Colour(mut c) => {
                    if colour(ui, of, &id("colour"), Tip::new("Colour", "What it is at the key"), &mut c) {
                        to = Some(value::set_key(of.shape, *one, at, At::Colour(c)));
                    }
                }
            }
        }
        match of.shape {
            Shape::Number { value, to: other } => {
                let names = if other.is_some() { ["From", "To"] } else { ["Value", ""] };
                let mut both = [Some(value.clone()), other.clone()];
                for (n, name) in names.into_iter().enumerate() {
                    let Some(Keyed::Fixed(v)) = both[n].as_mut() else { continue };
                    if figure(ui, of, &id(&format!("all-{n}")), Tip::new(name, "The same from start to end. Double click the picture to add a key"), of.unit, v) {
                        let [Some(value), other] = both.clone() else { break };
                        to = Some(Shape::Number { value, to: other });
                    }
                }
            }
            Shape::Colour { value, to: other } => {
                let names = if other.is_some() { ["From", "To"] } else { ["Colour", ""] };
                let mut both = [Some(value.clone()), other.clone()];
                for (n, name) in names.into_iter().enumerate() {
                    let Some(Keyed::Fixed(c)) = both[n].as_mut() else { continue };
                    if colour(ui, of, &id(&format!("all-{n}")), Tip::new(name, "The same from start to end. Double click the line to add a key"), c) {
                        let [Some(value), other] = both.clone() else { break };
                        to = Some(Shape::Colour { value, to: other });
                    }
                }
            }
            Shape::Wave { value, to: other } => {
                if let Some(wave) = self.wave(ui, of, *value) {
                    to = Some(Shape::Wave { value: wave, to: *other });
                }
            }
            Shape::Other { kind } => {
                let tip = Tip::new("Formula", "It has no keys. Its menu has shapes to put in its place");
                row(ui, of.wide, &Property { id: &id("formula"), tip, ..Property::default() }, |_| note(ui, kind));
            }
        }
        let mut between = of.shape.is_between();
        let tip = Tip::new("Each time", "Each one lies between two curves, by a number of its own");
        let mut flipped = false;
        row(ui, of.wide, &Property { id: &id("between"), tip: Tip::new("Differs", tip.does), off: of.off, ..Property::default() }, |_| {
            flipped = check(ui, &id("differs"), &tip, &mut between, false, of.off);
        });
        if flipped {
            return Some(Did::Shape(value::differing(of.shape, between), None));
        }
        to.map(|shape| Did::Shape(shape, run.typed()))
    }

    fn wave(&self, ui: &Ui, of: &Of<'_>, mut wave: Wave) -> Option<Wave> {
        let id = |part: &str| format!("{}-{part}", of.id);
        let mut changed = false;
        let names = WAVES.map(|(_, name)| name);
        let on = WAVES.iter().position(|(n, _)| *n == wave.wave).unwrap_or(0);
        let tip = Tip::new("Goes like", "The wave it repeats. Some of them only the game can draw");
        row(ui, of.wide, &Property { id: &id("wave"), tip, off: of.off, ..Property::default() }, |w| {
            if let Some(n) = Combo::new(&id("wave-list"), tip, names[on], w.min(WIDE)).off(of.off).choose(ui, &names, on) {
                wave.wave = WAVES[n].0;
                changed = true;
            }
        });
        changed |= figure(ui, of, &id("often"), Tip::new("How often", "Times it repeats from start to end"), Unit::NONE, &mut wave.frequency);
        changed |= figure(ui, of, &id("phase"), Tip::new("Starts at", "How far into the wave it starts, 0 to 1"), Unit::NONE, &mut wave.phase);
        changed |= figure(ui, of, &id("low"), Tip::new("From", "The least it is"), of.unit, &mut wave.low);
        changed |= figure(ui, of, &id("high"), Tip::new("To", "The most it is"), of.unit, &mut wave.high);
        changed.then_some(wave)
    }
}

/// A number in a row of its own, in `unit`.
fn figure(ui: &Ui, of: &Of<'_>, id: &str, tip: Tip<'_>, unit: Unit, v: &mut f64) -> bool {
    let mut shown = (*v * unit.by) as f32;
    let mut moved = false;
    row(ui, of.wide, &Property { id, tip, off: of.off, ..Property::default() }, |w| {
        let (speed, places) = if unit.by > 1.0 { (0.5, 1) } else { (0.01, 3) };
        moved = Number::new(&format!("{id}-field"), tip, w.min(WIDE)).step(speed, places).unit(unit.words.trim()).off(of.off).show(ui, &mut shown);
    });
    if moved {
        *v = f64::from(shown) / unit.by;
    }
    moved
}

fn colour(ui: &Ui, of: &Of<'_>, id: &str, tip: Tip<'_>, c: &mut [f64; 4]) -> bool {
    let mut rgb = [c[0] as f32, c[1] as f32, c[2] as f32];
    let mut alpha = c[3] as f32;
    let mut moved = false;
    row(ui, of.wide, &Property { id, tip, off: of.off, ..Property::default() }, |w| {
        moved |= field::colour(ui, &format!("{id}-field"), tip, &mut rgb, w.min(WIDE) - ALPHA_W - space::FIELD, Change::None, of.off);
        ui.same_line_with_spacing(0.0, space::FIELD);
        let tip = Tip::new("How much", "How much there is of the colour");
        moved |= Number::new(&format!("{id}-alpha"), tip, ALPHA_W).ends([0.0, 1.0]).step(0.01, 2).off(of.off).show(ui, &mut alpha);
    });
    if moved {
        *c = [rgb[0], rgb[1], rgb[2], alpha].map(f64::from);
    }
    moved
}

/// What moves it along its line, and between its two lines.
fn moved_by(ui: &Ui, of: &Of<'_>, drive: Drive) -> Option<Drive> {
    let mut to = None;
    let input = |part: &str, tip: Tip<'_>, on: u8| -> Option<u8> {
        let mut picked = None;
        let id = format!("{}-{part}", of.id);
        row(ui, of.wide, &Property { id: &id, tip, off: of.off, ..Property::default() }, |w| {
            let on = usize::from(on);
            let shown = INPUTS.get(on).copied().unwrap_or("Nothing");
            picked = Combo::new(&format!("{id}-list"), tip, shown, w.min(WIDE)).off(of.off).choose(ui, &INPUTS, on);
        });
        picked.and_then(|n| u8::try_from(n).ok())
    };
    if of.shape.is_moving()
        && let Some(n) = input("by", Tip::new("Runs with", "What takes it from the start of its line to the end"), drive.input)
    {
        to = Some(Drive { input: n, ..drive });
    }
    if of.shape.is_between()
        && let Some(n) = input("range", Tip::new("Differs by", "What puts each one between the two lines"), drive.range)
    {
        to = Some(Drive { range: n, ..drive });
    }
    to
}
