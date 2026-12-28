//! A gradient in the picker's window: its bar with the stops under it, a
//! small diamond between two of them where half way falls, and what is done
//! to the stop in hand. The colour of that stop is the picker's.

use std::cell::Cell;

use dear_imgui_rs::{Key as Press, MouseButton, MouseCursor, Ui};
use key_curves::{Ease, Keyed};

use super::face::{self, FIRST, HAND};
use super::gradient::{paint, squares};
use super::stops::{self, Along, Clip, Past, Stops};
use super::swatches::{self, Ask};
use super::value::{Colour, Kept};
use crate::theme;
use crate::ui::kit::button::Tool;
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Len, Stick, across, column_wide, flow};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, fill, line, text, touch};

/// The bar, and the stops under it.
const BAR: f32 = 28.0;
const UNDER: f32 = 24.0;
/// Half a stop across and half a diamond, and how near the pointer takes
/// either.
const HALF: f32 = 6.0;
const SMALL: f32 = 4.0;
const NEAR: f32 = 8.0;
/// How far off the bar a stop is dragged to be let go of.
const OFF: f32 = 36.0;

/// The eases a stop's list has. Free is one whose half way was pulled.
const EASES: [Ease; 6] = [Ease::Step, Ease::Linear, Ease::Smooth, Ease::EaseIn, Ease::EaseOut, Ease::EaseInOut];

/// What a gradient runs along, for longer than its field draws.
#[derive(Clone, Debug, PartialEq)]
struct Lay {
    name: String,
    unit: String,
    along: Along<'static>,
}

impl Lay {
    fn along(&self) -> Along<'_> {
        Along { name: &self.name, unit: &self.unit, ..self.along }
    }
}

/// The gradient the window is open on.
#[derive(Clone, Debug)]
pub(super) struct Strip {
    lay: Lay,
    pub stops: Stops,
    /// As it was when the window opened.
    pub before: Stops,
    /// The stop in hand.
    pub on: usize,
    /// Its stops stay where they are, and as many as they are.
    pub fixed: bool,
    pub past: Past,
    kept: Kept,
    most: f32,
    sheer: bool,
    /// The place is to be typed.
    types: bool,
}

/// What the pointer has hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hold {
    /// The stop in hand, so far from where it was taken.
    Stop { off: f32, moved: bool },
    /// The diamond after a stop.
    Half(usize),
}

thread_local! {
    static HOLD: Cell<Option<Hold>> = const { Cell::new(None) };
    /// Places catch on round steps.
    static SNAPS: Cell<bool> = const { Cell::new(true) };
}

/// Where along the strip things are.
#[derive(Clone, Copy)]
struct Run<'a> {
    along: Along<'a>,
    left: f32,
    wide: f32,
}

impl Run<'_> {
    fn x(&self, at: f64) -> f32 {
        self.left + self.along.share(at) * self.wide
    }

    fn at(&self, x: f32) -> f64 {
        self.along.at(f64::from((x - self.left) / self.wide.max(1.0)))
    }

    /// The stop nearest to `x`, of those near enough to be meant.
    fn stop(&self, k: &Stops, x: f32) -> Option<usize> {
        let far = |n: &usize| stops::place(k, *n).map_or(f32::MAX, |at| (self.x(at) - x).abs());
        (0..stops::count(k)).filter(|n| far(n) <= NEAR).min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// Where the diamond after stop `n` is, when there is room for one.
    fn half(&self, k: &Stops, n: usize) -> Option<f32> {
        let (a, b) = (self.x(stops::place(k, n)?), self.x(stops::place(k, n + 1)?));
        let at = a + (b - a) * stops::half(k, n)? as f32;
        ((b - a).abs() > 4.0 * HALF).then_some(at)
    }

    fn diamond(&self, k: &Stops, x: f32) -> Option<usize> {
        (0..stops::count(k)).find(|n| self.half(k, *n).is_some_and(|at| (at - x).abs() <= NEAR - 2.0))
    }
}

/// What of the field the strip has to know.
#[derive(Clone, Copy)]
pub(super) struct Laid<'a> {
    pub along: Along<'a>,
    pub kept: Kept,
    /// How far over white a stop's colour can go.
    pub most: f32,
    pub sheer: bool,
    pub fixed: bool,
}

impl Strip {
    pub(super) fn new(laid: Laid<'_>, stops: &Stops, past: Past, on: usize) -> Self {
        let Laid { along, kept, most, sheer, fixed } = laid;
        let lay = Lay { name: along.name.to_owned(), unit: along.unit.to_owned(), along: Along { name: "", unit: "", ends: along.ends, step: along.step, decimals: along.decimals, clock: along.clock } };
        Self { lay, stops: stops.clone(), before: stops.clone(), on: on.min(stops::count(stops).saturating_sub(1)), fixed, past, kept, most, sheer, types: false }
    }

    /// The colour of the stop in hand.
    pub(super) fn colour(&self) -> Colour {
        self.kept.read(stops::value(&self.stops, self.on))
    }

    /// What was there when the window opened.
    pub(super) fn was(&self) -> Colour {
        let at = stops::place(&self.stops, self.on).unwrap_or(self.lay.along.ends[0]);
        self.kept.read(self.before.at(at))
    }

    /// The stops are others: the one in hand is one of them.
    pub(super) fn stays(&mut self) {
        self.on = self.on.min(stops::count(&self.stops).saturating_sub(1));
    }

    /// The stop in hand has the colour `c`.
    pub(super) fn give(&mut self, c: Colour) {
        let c = Colour { strength: c.strength.min(self.most.max(1.0)), ..c };
        let to = self.kept.put(stops::value(&self.stops, self.on), c);
        stops::set_value(&mut self.stops, self.on, to);
    }

    /// The field has `stops`: not what was made here, so changed elsewhere.
    pub(super) fn sees(&mut self, laid: Laid<'_>, stops: &Stops, past: Past) -> bool {
        if stops::alike(&self.stops, stops) {
            self.past = past;
            return false;
        }
        *self = Self::new(laid, stops, past, self.on);
        true
    }

    pub(super) fn clip(&self) -> Clip {
        Clip::of(&self.stops, &self.lay.along(), self.kept)
    }

    /// Another gradient in its place.
    pub(super) fn wear(&mut self, clip: &Clip) {
        if self.fixed {
            clip.colours_onto(&mut self.stops, self.kept);
        } else {
            self.stops = clip.onto(&self.stops, &self.lay.along(), self.kept);
        }
        self.stays();
    }

    /// Why `clip` cannot go here.
    pub(super) fn refuses(&self, clip: &Clip) -> Option<&'static str> {
        refuses(self.fixed, &self.stops, clip)
    }

    /// The bar, the stops and the row of tools, `width` across.
    pub(super) fn show(&mut self, ui: &Ui, width: f32) {
        let lay = self.lay.clone();
        let along = lay.along();
        column_wide(ui, width, |body| {
            body.band(BAR + UNDER, |area| {
                let tip = if self.fixed {
                    Tip::new("Stops", "Pick a stop to edit its colour").key(Bound::Own("Tab"))
                } else {
                    Tip::new("Stops", "Press the bar for a new one. Drag one along, off the bar to take it out, with Option to copy it")
                        .key(Bound::Own("Left, Right, Tab, A, Backspace, M"))
                };
                // The end stops stand on the bar's ends, and reach past them.
                let ([x, _], _) = area.corners();
                let run = Run { along, left: x + HALF, wide: (area.width() - 2.0 * HALF).max(1.0) };
                let under = run.at(ui.io().mouse_pos()[0]);
                let there = self.kept.read(self.past.at(&self.stops, &along, under));
                let said = format!("{}, {}, at {}", there.hex(), there.name(), along.say(under));
                let on = touch(ui, "##colour-stops", area.size(), &tip.note(&said));
                face::pressed(&on);
                if HAND.get() == FIRST {
                    HAND.set(on.id);
                }
                if crate::ui::kit::touch::disabled::off_now().is_none() && crate::ui::kit::touch::posed().is_none() {
                    self.steer(ui, &on, &run);
                }
                self.draw(ui, &on, &run);
            });
            body.put(|width| self.tools(ui, width, &along));
        });
    }

    fn leaving(&self, ui: &Ui, on: &Touch) -> bool {
        let y = ui.io().mouse_pos()[1];
        matches!(HOLD.get(), Some(Hold::Stop { .. })) && !self.fixed && stops::few(&self.stops).is_none() && (y < on.min[1] - OFF || y > on.max[1] + OFF)
    }

    fn place(&self, along: &Along<'_>, at: f64) -> f64 {
        if SNAPS.get() { along.snapped(at) } else { along.held(at) }
    }

    /// A stop at `at` in the colour that is there.
    fn add(&mut self, along: &Along<'_>, at: f64) {
        let there = self.past.at(&self.stops, along, at);
        if let Some(n) = stops::put(&mut self.stops, along, at, there) {
            self.on = n;
        }
    }

    fn steer(&mut self, ui: &Ui, on: &Touch, run: &Run<'_>) {
        let [mx, my] = ui.io().mouse_pos();
        let along = &run.along;
        let near = run.stop(&self.stops, mx);
        let low = my > on.min[1] + BAR;
        let half = if low && near.is_none() && !self.fixed { run.diamond(&self.stops, mx) } else { None };
        if on.held || on.hovered && (near.is_some() || half.is_some()) {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        }
        if on.pressed {
            if near.is_none() && half.is_none() && !low && !self.fixed {
                self.add(along, self.place(along, run.at(mx)));
            }
            HOLD.set(match (near, half) {
                (Some(n), _) => {
                    self.on = n;
                    let at = stops::place(&self.stops, n).map_or(mx, |at| run.x(at));
                    (!self.fixed).then_some(Hold::Stop { off: mx - at, moved: false })
                }
                (None, Some(n)) => Some(Hold::Half(n)),
                _ if low || self.fixed => None,
                _ => Some(Hold::Stop { off: 0.0, moved: false }),
            });
        }
        self.types |= on.hovered && near.is_some() && ui.is_mouse_double_clicked(MouseButton::Left);
        if on.held && ui.is_mouse_dragging(MouseButton::Left) {
            self.drag(ui, run, mx);
        }
        if HOLD.get().is_some() && !ui.is_mouse_down(MouseButton::Left) {
            if self.leaving(ui, on) && stops::taken(&mut self.stops, self.on) {
                self.on = self.on.saturating_sub(1);
            }
            HOLD.set(None);
        }
        self.dropped(ui, on, run, near, mx);
        self.keys(ui, on, along);
        const LIST: &str = "##colour-stops-menu";
        if on.asks_menu(ui) {
            if let Some(n) = near.filter(|_| on.hovered) {
                self.on = n;
            }
            menu::open_here(ui, LIST);
        }
        if let Some(_list) = menu::here(ui, LIST) {
            self.menu(ui, along);
        }
    }

    fn drag(&mut self, ui: &Ui, run: &Run<'_>, mx: f32) {
        match HOLD.get() {
            Some(Hold::Stop { off, moved }) => {
                let to = self.place(&run.along, run.at(mx - off));
                if stops::place(&self.stops, self.on) == Some(to) {
                    return;
                }
                let gone = if !moved && ui.io().key_alt() {
                    // The one it was taken from stays.
                    let value = stops::value(&self.stops, self.on);
                    let free = run.stop(&self.stops, run.x(to)).is_none();
                    free.then(|| stops::put(&mut self.stops, &run.along, to, value)).flatten()
                } else {
                    stops::moved(&mut self.stops, &run.along, self.on, to)
                };
                if let Some(n) = gone {
                    self.on = n;
                    HOLD.set(Some(Hold::Stop { off, moved: true }));
                }
            }
            Some(Hold::Half(n)) => {
                let (Some(a), Some(b)) = (stops::place(&self.stops, n), stops::place(&self.stops, n + 1)) else { return };
                let (a, b) = (run.x(a), run.x(b));
                stops::set_half(&mut self.stops, n, f64::from((mx - a) / (b - a)));
            }
            None => {}
        }
    }

    /// A swatch let go on a stop is that one's colour, and on the bar a new
    /// stop; a gradient is all of it.
    fn dropped(&mut self, ui: &Ui, on: &Touch, run: &Run<'_>, near: Option<usize>, x: f32) {
        let says = |c: &Carried| match &c.what {
            Cargo::Colour(_) => Some(match (near, self.fixed) {
                (Some(_), _) => Ok("Give the stop this colour".to_owned()),
                (None, false) => Ok("Add a stop in this colour".to_owned()),
                (None, true) => Err("Its stops stay as they are: drop it on one".to_owned()),
            }),
            Cargo::Gradient(clip) => Some(self.refuses(clip).map_or_else(|| Ok("Use this gradient".to_owned()), |why| Err(why.to_owned()))),
            _ => None,
        };
        match drag::land(ui, on.min, on.max, says).map(|c| c.what) {
            Some(Cargo::Colour(c)) => {
                if let Some(n) = near {
                    self.on = n;
                } else {
                    self.add(&run.along, self.place(&run.along, run.at(x)));
                }
                let was = self.colour();
                self.give(Colour { alpha: was.alpha, ..c });
            }
            Some(Cargo::Gradient(clip)) => self.wear(&clip),
            _ => {}
        }
    }

    fn keys(&mut self, ui: &Ui, on: &Touch, along: &Along<'_>) {
        let last = stops::count(&self.stops).saturating_sub(1);
        let mine = HAND.get() == on.id;
        if mine && face::key(ui, on, Press::Tab) {
            let shift = ui.io().key_shift();
            self.on = match (shift, self.on) {
                (true, 0) => last,
                (true, n) => n - 1,
                (false, n) if n >= last => 0,
                (false, n) => n + 1,
            };
        }
        if self.fixed || !mine {
            return;
        }
        let by = f64::from(i8::from(face::key(ui, on, Press::RightArrow)) - i8::from(face::key(ui, on, Press::LeftArrow)));
        if by != 0.0
            && let Some(at) = stops::place(&self.stops, self.on)
        {
            let step = along.step * if ui.io().key_shift() { 10.0 } else { 1.0 };
            if let Some(n) = stops::moved(&mut self.stops, along, self.on, at + by * step) {
                self.on = n;
            }
        }
        if ui.io().key_super() || ui.io().key_ctrl() {
            return;
        }
        if face::key(ui, on, Press::A) {
            self.add_after(along);
        }
        if (face::key(ui, on, Press::Backspace) || face::key(ui, on, Press::Delete)) && stops::taken(&mut self.stops, self.on) {
            self.on = self.on.saturating_sub(1);
        }
        if face::key(ui, on, Press::M) {
            self.turn(along);
        }
    }

    fn add_after(&mut self, along: &Along<'_>) {
        let at = stops::room_after(&self.stops, along, self.on);
        self.add(along, at);
    }

    fn turn(&mut self, along: &Along<'_>) {
        if stops::turned(&mut self.stops, along) {
            self.on = stops::count(&self.stops).saturating_sub(1).saturating_sub(self.on);
        }
    }

    fn menu(&mut self, ui: &Ui, along: &Along<'_>) {
        if let Some(clip) = copy_rows(ui, &self.clip(), |clip| self.refuses(clip)) {
            self.wear(&clip);
        }
        if self.fixed {
            return;
        }
        menu::rule(ui);
        let few = |n: usize, why: &'static str| (stops::count(&self.stops) < n).then_some(why);
        let (between, two) = (few(3, "It has nothing between two stops"), few(2, "It has one colour"));
        if MenuRow::new("picture", "Take one from a picture...").icon(Icon::Picture).does("The picture's colours from dark to light, under Gradients kept").show(ui) {
            swatches::ask(Ask::GradientPicture);
        }
        if MenuRow::new("spread", "Space evenly").does("The same room between each stop and the next").off(between).show(ui) {
            stops::spread(&mut self.stops);
        }
        if MenuRow::new("turn", "Turn it round").does("Its colours the other way round").key(Bound::Own("M")).off(two).show(ui) {
            self.turn(along);
        }
        if MenuRow::new("one", "One colour all along").does("The stop in hand's colour, without stops").off(two).show(ui) {
            self.stops = Keyed::Fixed(stops::value(&self.stops, self.on));
            self.on = 0;
        }
        if MenuRow::new("take", "Take the stop out").danger().key(Bound::Own("Backspace")).off(stops::few(&self.stops)).show(ui) && stops::taken(&mut self.stops, self.on) {
            self.on = self.on.saturating_sub(1);
        }
    }

    fn draw(&self, ui: &Ui, on: &Touch, run: &Run<'_>) {
        let dl = theme::paint();
        let (a, b) = ([on.min[0] + HALF, on.min[1]], [on.max[0] - HALF, on.min[1] + BAR]);
        if self.sheer {
            squares(&dl, a, b);
        }
        paint(&dl, a, b, &run.along, self.kept, &self.stops, |at| self.past.at(&self.stops, &run.along, at));
        line(&dl, a, b, on.ease(t::FIELD_LINE, t::LABEL, t::LABEL));
        let y = b[1] + 7.0;
        let held = HOLD.get();
        for n in 0..stops::count(&self.stops) {
            if let Some(x) = run.half(&self.stops, n).filter(|_| !self.fixed) {
                let ink = if held == Some(Hold::Half(n)) { t::TEXT } else { t::DIM };
                let around = |by: f32| [[x, y - by], [x + by, y], [x, y + by], [x - by, y]];
                dl.add_poly(&around(SMALL + 1.0), theme::ink(ink));
                dl.add_poly(&around(SMALL - 0.5), theme::ink(t::WINDOW));
            }
        }
        let going = self.leaving(ui, on);
        let order = (0..stops::count(&self.stops)).filter(|n| *n != self.on).chain((stops::count(&self.stops) > 0).then_some(self.on));
        for n in order {
            let Some(at) = stops::place(&self.stops, n) else { continue };
            let c = self.kept.read(stops::value(&self.stops, n));
            stop(&dl, [run.x(at), b[1]], c, n == self.on, going && n == self.on);
        }
        on.ring(ui, &dl, false);
    }

    /// Add, take out, turn round, catch on steps; where the stop is, and how
    /// it goes on to the next.
    fn tools(&mut self, ui: &Ui, width: f32, along: &Along<'_>) {
        if self.fixed {
            crate::ui::kit::words::muted(ui, "Its stops stay where they are. Each has its own colour");
            return;
        }
        let tools = 4.0 * size::TOOL;
        let fields = if width - tools - space::FIELD < size::LIST_SIDE_MIN { width } else { width - tools - space::FIELD };
        flow(ui, width, [space::FIELD; 2], &[[tools, size::TOOL], [fields, size::TOOL]], |n, cell| {
            if n == 0 {
                across(ui, cell.size(), &[Len::REST; 4], 0.0, |n, _| self.tool(ui, along, n));
            } else {
                self.fields(ui, along, cell);
            }
        });
    }

    fn tool(&mut self, ui: &Ui, along: &Along<'_>, n: usize) {
        if n == 0 && Tool::new("colour-stop-add", Icon::Add, "Add a stop", "Puts one half way to the next, in the colour there").key(Bound::Own("A")).show(ui) {
            self.add_after(along);
        }
        if n == 1 && Tool::new("colour-stop-take", Icon::Delete, "Take the stop out", "The last two stay").key(Bound::Own("Backspace")).off(stops::few(&self.stops)).show(ui)
            && stops::taken(&mut self.stops, self.on)
        {
            self.on = self.on.saturating_sub(1);
        }
        if n == 2 && Tool::new("colour-stop-turn", Icon::Mirror, "Turn it round", "Its colours the other way round").key(Bound::Own("M")).show(ui) {
            self.turn(along);
        }
        if n == 3 && Tool::new("colour-stop-snap", Icon::Snap, "Catch on steps", "Stops go to round places").switch(SNAPS.get()).show(ui) {
            SNAPS.set(!SNAPS.get());
        }
    }

    fn fields(&mut self, ui: &Ui, along: &Along<'_>, area: Area) {
        let Some(at) = stops::place(&self.stops, self.on) else {
            crate::ui::kit::words::muted(ui, "One colour all along");
            return;
        };
        let labels = ["At", "Between"].map(|word| ui.calc_text_size(word)[0].ceil());
        let parts = [Len::Is(labels[0]), Len::Is(56.0), Len::Is(labels[1]), Len::REST];
        across(ui, area.size(), &parts, space::FIELD, |n, cell| {
            let field = cell.stick(Stick::Centre, [cell.width(), size::field()]);
            field.draw(ui, |field| match n {
                0 | 2 => {
                    let ([x, y], _) = field.corners();
                    text(ui, &theme::paint(), x, y, field.height(), field.width(), t::DIM, ["At", "Between"][n / 2]);
                }
                1 => {
                    let said = along.say(at);
                    let by = along.by();
                    let mut to = (at * by) as f32;
                    let tip = Tip::new(along.name, "Where the stop is. Press the stop twice to type it").note(&said);
                    if std::mem::take(&mut self.types) {
                        ui.set_keyboard_focus_here();
                    }
                    let ends = [along.ends[0].min(along.ends[1]), along.ends[0].max(along.ends[1])].map(|end| (end * by) as f32);
                    let unit = if along.unit == "%" { "%" } else { "" };
                    if Number::new("colour-stop-at", tip, field.width()).ends(ends).step((along.step * by) as f32 * 0.25, along.decimals).unit(unit).show(ui, &mut to)
                        && let Some(n) = stops::moved(&mut self.stops, along, self.on, f64::from(to) / by)
                    {
                        self.on = n;
                    }
                }
                _ => self.ease(ui, field.width()),
            });
        });
    }

    fn ease(&mut self, ui: &Ui, width: f32) {
        let ease = self.stops.curve().and_then(|c| c.keys().get(self.on)).map_or(Ease::Linear, |k| k.ease);
        let last = self.on + 1 >= stops::count(&self.stops);
        let name = if ease == Ease::Free { "Pulled" } else { ease.name() };
        let tip = Tip::new("Between", "How the colour goes on to the next stop. The small diamond is where it is half way");
        let on = EASES.iter().position(|e| *e == ease).unwrap_or(EASES.len());
        let combo = Combo::new("colour-stop-ease", tip, name, width).off(last.then_some("It is the last one"));
        if let Some(n) = combo.choose(ui, &EASES.map(Ease::name), on) {
            stops::set_ease(&mut self.stops, self.on, EASES[n]);
        }
    }
}

/// Why `clip` cannot take the place of `k`.
pub(super) fn refuses(fixed: bool, k: &Stops, clip: &Clip) -> Option<&'static str> {
    (fixed && clip.stops.len() != stops::count(k)).then_some("It has another number of stops, and these stay as they are")
}

thread_local! {
    static CLIP: std::cell::RefCell<Option<Clip>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn copy(clip: Clip) {
    CLIP.with(|c| *c.borrow_mut() = Some(clip));
}

/// The gradient that was copied, and why it cannot go where `refuses` says.
pub(super) fn copied(refuses: impl Fn(&Clip) -> Option<&'static str>) -> Result<Clip, &'static str> {
    let clip = CLIP.with(|c| c.borrow().clone()).ok_or("Copy a gradient first")?;
    refuses(&clip).map_or(Ok(clip), Err)
}

/// Copy, paste and keep: the rows any gradient's menu has. What was pasted.
pub(super) fn copy_rows(ui: &Ui, this: &Clip, refuses: impl Fn(&Clip) -> Option<&'static str>) -> Option<Clip> {
    if MenuRow::new("copy", "Copy the gradient").icon(Icon::Copy).does("For another gradient, along anything").key(Bound::Own("Cmd+C")).show(ui) {
        copy(this.clone());
    }
    let there = copied(refuses);
    let mut out = None;
    if MenuRow::new("paste", "Paste the gradient").icon(Icon::Paste).does("Stretched to this one's length").key(Bound::Own("Cmd+V")).off(there.as_ref().err().copied()).show(ui) {
        out = there.ok();
    }
    if MenuRow::new("keep", "Keep this one").icon(Icon::Star).does("Under Gradients kept, saved with the package").show(ui) {
        swatches::ask(Ask::KeepGradient(this.clone()));
    }
    out
}

/// A stop: its colour in a mark that points at its place on the bar's foot.
fn stop(dl: &theme::Paint, [x, y]: [f32; 2], c: Colour, on: bool, going: bool) {
    const TIP: f32 = 6.0;
    let foot = y + UNDER - 6.0;
    let shape = |by: f32| [[x, y - by], [x + HALF + by, y + TIP], [x + HALF + by, foot + by], [x - HALF - by, foot + by], [x - HALF - by, y + TIP]];
    let edge = if on { t::MARK } else { t::MARK_EDGE };
    let faint = if going { 0.35 } else { 1.0 };
    if on {
        dl.add_poly(&shape(2.0), theme::ink(theme::faded(t::ACCENT_HOVER, faint)));
    }
    dl.add_poly(&shape(0.5), theme::ink(theme::faded(edge, faint)));
    dl.add_poly(&shape(-1.0), theme::value_ink(theme::faded(c.ink(), faint)));
    if c.strength > 1.0 {
        // A light over white has a white foot.
        fill(dl, [x - HALF + 1.0, foot - 4.0], [x + HALF - 1.0, foot - 1.0], theme::faded(t::MARK, faint));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use key_curves::{Curve, Key};

    fn strip(fixed: bool) -> Strip {
        let stops = Keyed::Curve(Curve::new(vec![Key::new(0.0, [0.0, 0.0, 0.0, 1.0]), Key::new(12.0, [0.5, 0.5, 0.5, 1.0]), Key::new(24.0, [1.0; 4])]).unwrap());
        Strip::new(Laid { along: Along::HOURS, kept: Kept::Light, most: 16.0, sheer: false, fixed }, &stops, Past::default(), 1)
    }

    #[test]
    fn the_pointer_takes_what_is_nearest() {
        let s = strip(false);
        let run = Run { along: Along::HOURS, left: 100.0, wide: 240.0 };
        assert_eq!((run.stop(&s.stops, 222.0), run.stop(&s.stops, 150.0)), (Some(1), None));
        assert_eq!((run.diamond(&s.stops, 161.0), run.diamond(&s.stops, 130.0)), (Some(0), None));
        assert_eq!((run.x(12.0), run.at(220.0)), (220.0, 12.0));
        let short = Run { wide: 30.0, ..run };
        assert_eq!(short.half(&s.stops, 0), None, "there is no room for one between two stops");
    }

    #[test]
    fn a_colour_goes_to_the_stop_in_hand_and_no_other() {
        let mut s = strip(false);
        s.give(Colour { strength: 4.0, ..Colour::plain([1.0, 0.0, 0.0]) });
        assert_eq!((stops::value(&s.stops, 1), stops::value(&s.stops, 2)), ([4.0, 0.0, 0.0, 1.0], [1.0; 4]));
        assert_eq!(s.colour().strength, 4.0);
        assert_eq!(s.was(), Kept::Light.read([0.5, 0.5, 0.5, 1.0]));
        let laid = Laid { along: Along::HOURS, kept: Kept::Light, most: 16.0, sheer: false, fixed: false };
        assert!(!s.sees(laid, &s.stops.clone(), Past::default()));
        let before = s.before.clone();
        assert!(s.sees(laid, &before, Past::default()), "Undo is seen");
        assert_eq!(s.on, 1);
    }

    #[test]
    fn stops_that_stay_take_the_colours_alone() {
        let mut s = strip(true);
        let mut other = strip(false);
        other.add(&Along::HOURS, 6.0);
        assert_eq!(other.on, 1);
        assert!(s.refuses(&other.clip()).is_some());
        let mut three = strip(false);
        three.turn(&Along::HOURS);
        assert_eq!(three.on, 1);
        s.wear(&three.clip());
        assert_eq!((stops::place(&s.stops, 1), stops::value(&s.stops, 0)), (Some(12.0), [1.0; 4]));
    }
}
