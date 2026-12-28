//! The material a picture is in, in the Layers pane: how it glows and the
//! other pictures it is made of (docs/apps/studio/design/picture.md, "The
//! material it is in").

use dear_imgui_rs::Ui;
use map::TagId;
use shader_edit::instance::{Glow, GlowEdit, GlowPart, Swing};

use super::BITM;
use super::sheet::ink;
use crate::app::object_clock::Clock;
use crate::app::picture_material::{Material, PaintOn, Under};
use crate::app::tag_api;
use crate::theme;
use crate::ui::kit::layout::Area;
use crate::ui::kit::colour::{ColourField, Kept};
use crate::ui::kit::field::{Change, Combo, Number, TagField, TagHit};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::kit::touch::{Touch, fill_value as fill, line, over, touch};
use crate::ui::screens::parts::{Run, open_tag, opens, words_in};
use crate::ui::screens::pick::Pick;
use crate::ui::shell::Cx;

const LIST: &str = "##picture-under-list";
/// The longest a swing can be made here, in seconds.
const LONGEST: f32 = 120.0;
const SAYS: &str = "The picture only says where it glows and how much.";
const OWN: &str = "It glows in the picture's own colours.";

/// How a glow goes from its one colour to the other, in words.
fn swings(swing: Swing) -> &'static str {
    match swing {
        Swing::Still => "It stays",
        Swing::Gently => "Gently",
        Swing::Evenly => "Evenly",
        Swing::Jumps => "There, then at once back",
        Swing::Own => "By a curve of its own",
    }
}

fn hex(c: u32) -> String {
    format!("#{:06x}", c & 0x00ff_ffff)
}

/// The colour that [`hex`] says.
fn unhex(words: &str) -> Option<u32> {
    let digits = words.strip_prefix('#').filter(|d| d.len() == 6)?;
    u32::from_str_radix(digits, 16).ok()
}

fn timed(seconds: f32) -> String {
    format!("{} s", (seconds * 1000.0).round() / 1000.0)
}

/// The time that [`timed`] says, as long as one can be made here.
fn untimed(words: &str) -> Option<f32> {
    let seconds: f32 = words.strip_suffix(" s")?.parse().ok()?;
    seconds.is_finite().then(|| seconds.clamp(0.1, LONGEST))
}

/// How a value stands that `was` another: the open level's `own`, or changed
/// for every one.
fn stands(was: Option<&String>, own: bool) -> Change {
    match (was, own) {
        (None, _) => Change::None,
        (Some(_), true) => Change::Level,
        (Some(_), false) => Change::Everywhere,
    }
}

/// Colour `n` of `of` by how light it is.
fn called(n: usize, of: usize, dark_first: bool) -> String {
    match (if dark_first { n } else { of - 1 - n }, of) {
        (_, 1) => "Colour".to_owned(),
        (0, _) => "Dark".to_owned(),
        (n, _) if n + 1 == of => "Bright".to_owned(),
        (1, 3) => "Between".to_owned(),
        (n, _) => format!("Between {n}"),
    }
}

/// The colours in the order they are shown, the dark one first.
fn order(of: usize, dark_first: bool) -> Vec<usize> {
    if dark_first { (0..of).collect() } else { (0..of).rev().collect() }
}

pub(super) struct Glows {
    glow: bool,
    under: bool,
    pick: Pick,
    /// The place in the material whose list of pictures is open.
    slot: usize,
    /// Whether the first colour is the dark one, of which material and how
    /// many colours. It stays while one is dragged past the other.
    dark_first: Option<((TagId, usize), bool)>,
    /// Whether the clock ran and where it was, while a colour that is pointed
    /// at has it.
    was: Option<(bool, f64)>,
}

impl Default for Glows {
    fn default() -> Self {
        Self { glow: true, under: true, pick: Pick::default(), slot: 0, dark_first: None, was: None }
    }
}

impl Glows {
    /// The two bands. The picture of the material that is asked for.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, run: &mut Run, made: &Material) -> Option<PaintOn> {
        let off = cx.app.shown_tags().refusal(made.shader);
        cx.studio.tags.panel.follow_level(cx.app, made.shader);
        let mut moment = None;
        if made.on == Some(PaintOn::Glow) && opens(cx.ui, "picture-glow", "How it glows", "", &mut self.glow) {
            match &made.glow {
                Some(glow) => moment = self.glow(cx, run, (made, glow), off),
                None => words_in(cx.ui, OWN),
            }
        }
        self.show_moment(cx, moment);
        let front = cx.app.pixels.tag.clone().unwrap_or_default();
        let others: Vec<&Under> = made.pictures.iter().filter(|u| u.path.as_deref().is_none_or(|p| crate::app::pixels::tag_text(p) != front)).collect();
        if others.is_empty() || !opens(cx.ui, "picture-under", "Under it", "", &mut self.under) {
            return None;
        }
        let mut to = None;
        for one in others {
            to = self.other(cx, made, one, off).or(to);
        }
        to
    }

    /// Its colours, how it goes between them and how long that takes. The
    /// moment of a swing, in seconds, that has the colour pointed at.
    fn glow(&mut self, cx: &mut Cx<'_, '_>, run: &mut Run, (made, glow): (&Material, &Glow), off: Option<&'static str>) -> Option<f64> {
        let ui = cx.ui;
        let of = glow.colours.len();
        let key = (made.shader, of);
        let own = [
            level_has(cx, made.shader, &format!("colors[{}].color", glow.slot)),
            glow.curve.is_some_and(|n| ["function", "input", "input_b"].iter().any(|f| level_has(cx, made.shader, &format!("properties[{n}].{f}")))),
        ]
        .contains(&true);
        let dark_first = match self.dark_first {
            Some((k, first)) if k == key => first,
            _ => glow.dark_first(),
        };
        self.dark_first = Some((key, dark_first));
        let (mut change, mut back) = (None, None);
        let mut on = None;
        for n in order(of, dark_first) {
            let name = called(n, of, dark_first);
            let id = format!("picture-glow-{n}");
            let does = if of == 1 { "What the glow is seen in, everywhere it is white" } else { "What a white glow is seen in as it goes there and back. Point at it to see that moment" };
            let tip = Tip::new(&name, does);
            let mut c = unpacked(glow.colours[n]);
            let was = made.glow_was(GlowPart::Colour(n)).map(|g| hex(g.colours[n]));
            let stood = stands(was.as_ref(), own);
            let (mut hit, mut at) = (crate::ui::kit::colour::Hit::default(), false);
            let row = Property { id: &id, tip, change: stood, was: was.as_deref().unwrap_or(""), value: &hex(glow.colours[n]), off, ..Property::default() }.show(ui, |w, name| {
                let (a, b) = Area::here(ui, [w, size::FIELD]).corners();
                at = name.hovered || over(ui, a, b);
                hit = ColourField::new(&id, tip, w, Kept::Screen).change(stood).off(off).show(ui, &mut c);
            });
            if row.reset {
                back = Some(GlowPart::Colour(n));
            } else if let Some(rgb) = row.copied.as_deref().and_then(unhex) {
                change = Some((GlowEdit::Colour { n, rgb }, None));
            }
            if at && of > 1 {
                let [dark, bright] = glow.moments();
                on = match name.as_str() {
                    "Dark" => Some(dark),
                    "Bright" => Some(bright),
                    _ => None,
                };
            }
            if hit.changed {
                change = Some((GlowEdit::Colour { n, rgb: packed(c) }, run.dragged(hit.done)));
            } else if hit.done {
                run.dragged(true);
            }
        }
        let tip = Tip::new("Swings", "How it goes from the one colour to the other");
        let names: Vec<&str> = Swing::ALL.into_iter().map(swings).collect();
        let now = Swing::ALL.iter().position(|s| *s == glow.swing).unwrap_or(names.len());
        let mut to = None;
        let was = made.glow_was(GlowPart::Swing).map(|g| match &g.by {
            Some(by) if g.swing == glow.swing => format!("moved by the object's {}", by.replace('_', " ")),
            _ => swings(g.swing).to_owned(),
        });
        let stood = stands(was.as_ref(), own);
        let row = Property { id: "picture-glow-swings", tip, change: stood, was: was.as_deref().unwrap_or(""), value: swings(glow.swing), off, ..Property::default() }.show(ui, |w, _| {
            to = Combo::new("picture-glow-swing-in", tip, swings(glow.swing), w).change(stood).off(off).choose(ui, &names, now);
        });
        if row.reset {
            back = Some(GlowPart::Swing);
        }
        let to = to.or_else(|| row.copied.and_then(|words| names.iter().position(|n| *n == words)));
        if let Some(n) = to.filter(|n| *n != now) {
            change = Some((GlowEdit::Swing(Swing::ALL[n]), None));
        }
        if let Some(mut seconds) = glow.seconds {
            let tip = Tip::new("There and back", "How long one swing takes");
            let mut moved = false;
            let was = made.glow_was(GlowPart::Seconds).and_then(|g| g.seconds).map(timed);
            let stood = stands(was.as_ref(), own);
            let row = Property { id: "picture-glow-seconds", tip, change: stood, was: was.as_deref().unwrap_or(""), value: &timed(seconds), off, ..Property::default() }.show(ui, |w, _| {
                moved = Number::new("picture-glow-seconds-in", tip, w).step(0.05, 1).unit("s").ends([0.1, LONGEST]).change(stood).off(off).show(ui, &mut seconds);
            });
            if row.reset {
                back = Some(GlowPart::Seconds);
            } else if let Some(seconds) = row.copied.as_deref().and_then(untimed) {
                change = Some((GlowEdit::Seconds(seconds), None));
            } else if moved {
                change = Some((GlowEdit::Seconds(seconds), run.typed()));
            }
        }
        if of > 1 {
            bar(cx, glow);
        }
        if let Some(disc) = made.disc_glow() {
            match disc.colours.as_slice() {
                [only] => words_in(ui, &format!("On the disc it stays {}.", hex(*only))),
                [first, .., last] => {
                    let (dark, bright) = if disc.dark_first() { (*first, *last) } else { (*last, *first) };
                    words_in(ui, &format!("On the disc the dark end is {} and the bright end is {}.", hex(dark), hex(bright)));
                }
                [] => {}
            }
        }
        words_in(ui, &glow.by.as_ref().map_or_else(|| SAYS.to_owned(), |by| format!("What moves it is the object's {}. {SAYS}", by.replace('_', " "))));
        let done = match (back, change) {
            (Some(part), _) => cx.app.picture_glow_back(part),
            (None, Some((change, run))) => cx.app.picture_glow(&change, run),
            (None, None) => Ok(()),
        };
        if let Err(why) = done {
            cx.app.info(why);
        }
        on.zip(glow.seconds).map(|(share, long)| f64::from(share * long))
    }

    /// Stands the clock at `moment` for as long as there is one.
    fn show_moment(&mut self, cx: &mut Cx<'_, '_>, moment: Option<f64>) {
        let clock = &mut cx.app.object_clock;
        match (moment, self.was) {
            (Some(at), was) => {
                self.was = was.or_else(|| Some((clock.runs(), clock.now())));
                clock.stand_at(at);
            }
            (None, Some((runs, at))) => {
                clock.stand_at(at);
                clock.run(runs);
                self.was = None;
            }
            (None, None) => {}
        }
    }

    /// One of the other pictures of the material. The one to paint, when it
    /// is one that can be and it is opened.
    fn other(&mut self, cx: &mut Cx<'_, '_>, made: &Material, under: &Under, off: Option<&'static str>) -> Option<PaintOn> {
        let ui = cx.ui;
        let now = under.path.as_deref().unwrap_or("");
        let id = format!("picture-under-{}", under.slot);
        let does = match under.on {
            Some(PaintOn::Colour) => "The colour of it. Open it to paint that",
            Some(PaintOn::Glow) => "Where it glows. Open it to paint that",
            Some(PaintOn::Bumps) => "What stands out on it and what sinks in. Open it to paint that",
            None => "A picture its material reads. Other things may wear it too",
        };
        let tip = Tip::new(&under.words, does);
        let (mut asked, mut picked) = (None, None);
        let before = made.under_was(under.slot);
        let was = before.map(|p| p.unwrap_or("nothing").to_owned());
        let change = stands(was.as_ref(), level_has(cx, made.shader, &format!("bitmaps[{}].bitmap", under.slot)));
        let row = Property { id: &id, tip, change, was: was.as_deref().unwrap_or(""), value: now, off, ..Property::default() }.show(ui, |w, _| {
            let missing = !now.is_empty() && under.bitmap.is_none();
            let field = TagField { id: &id, tip, icon: Icon::Picture, path: now, class: "bitm", missing, takes: &["bitm"], width: w, change, off };
            ui.group(|| asked = field.show(ui));
            if asked == Some(TagHit::Pick) {
                self.slot = under.slot;
                self.pick.open(ui, LIST);
            }
            if self.slot == under.slot {
                picked = self.pick.show(ui, cx.app.shown_tags(), LIST, &[BITM], now);
            }
        });
        let copied = row.copied.filter(|p| tag_api::find_tag(cx.app.shown_tags(), &format!("bitm:{p}")).is_some());
        let to = match asked {
            _ if row.reset => before?.map(str::to_owned),
            _ if copied.is_some() => copied,
            Some(TagHit::Open) if under.on.is_some() => return under.on,
            Some(TagHit::Open) => {
                open_tag(cx.app, BITM, now, cx.actions);
                return None;
            }
            Some(TagHit::Clear) => None,
            Some(TagHit::Drop(path)) => Some(path),
            Some(TagHit::Pick) | None => Some(picked?),
        };
        if let Err(why) = cx.app.picture_put_under(under.slot, to.as_deref()) {
            cx.app.info(why);
        }
        None
    }
}

/// Whether the open level has a value of its own at `field` of what is
/// compiled in the material.
fn level_has(cx: &Cx<'_, '_>, shader: TagId, field: &str) -> bool {
    let path = format!("postprocess[0].{field}");
    cx.studio.tags.panel.stands(cx.app.shown_tags(), shader, &path).change == Change::Level
}

/// One swing, from its start to its end, with where the clock is in it. A
/// drag along it stands the clock there.
fn bar(cx: &mut Cx<'_, '_>, glow: &Glow) {
    let ui = cx.ui;
    let tip = match glow.seconds {
        Some(_) => Tip::new("One swing", "From its start to its end. Drag along it to stop it anywhere, on everything that is drawn as in the game"),
        None => Tip::new("Its colours", "From where the object's value is the least to where it is the most"),
    };
    Property { id: "picture-glow-bar", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
        let on = touch(ui, "##picture-glow-bar-in", [w, size::FIELD], &tip);
        let dl = theme::paint();
        let of = glow.shades.len().max(1) as f32;
        let at = |share: f32| on.min[0] + w * share;
        for (n, c) in glow.shades.iter().enumerate() {
            let [r, g, b] = unpacked(*c);
            fill(&dl, [at(n as f32 / of), on.min[1]], [at((n + 1) as f32 / of), on.max[1]], [r, g, b, 1.0]);
        }
        if let Some(long) = glow.seconds.map(f64::from) {
            across(ui, &mut cx.app.object_clock, &on, on.max, long);
        }
        line(&dl, on.min, on.max, on.ease(t::FIELD_LINE, t::TEXT, t::ACCENT));
        on.ring(ui, &dl, false);
    });
}

/// `on` is one swing, `long` seconds, down to `to`: a drag along it stands
/// the clock there, and a line has where the clock is.
pub(super) fn across(ui: &Ui, clock: &mut Clock, on: &Touch, to: [f32; 2], long: f64) {
    let [x, y] = on.min;
    let wide = (to[0] - x).max(1.0);
    if on.held {
        let share = ((ui.io().mouse_pos()[0] - x) / wide).clamp(0.0, 1.0);
        clock.stand_at(f64::from(share) * long);
    }
    let share = (clock.within(long) / long) as f32;
    let at = (x + wide * share).round().min(to[0] - 3.0).max(x);
    let dl = theme::paint();
    fill(&dl, [at, y], [at + 3.0, to[1]], ink([0, 0, 0, 255]));
    fill(&dl, [at + 1.0, y], [at + 2.0, to[1]], t::TEXT);
}

pub(super) fn unpacked(c: u32) -> [f32; 3] {
    [16, 8, 0].map(|by| (c >> by & 0xff) as f32 / 255.0)
}

fn packed(c: [f32; 3]) -> u32 {
    c.into_iter().fold(0, |all, v| all << 8 | (v.clamp(0.0, 1.0) * 255.0).round() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dark_colour_is_first_whichever_end_it_is_at() {
        let names = |of: usize, dark_first: bool| order(of, dark_first).into_iter().map(|n| called(n, of, dark_first)).collect::<Vec<_>>();
        assert_eq!(names(1, true), ["Colour"]);
        assert_eq!(names(2, false), ["Dark", "Bright"]);
        assert_eq!(names(3, false), ["Dark", "Between", "Bright"]);
        assert_eq!(names(4, true), ["Dark", "Between 1", "Between 2", "Bright"]);
        assert_eq!(order(2, false), [1, 0]);
    }

    #[test]
    fn a_value_that_is_carried_is_read_from_its_words() {
        assert_eq!(unhex(&hex(0xff5a_1400)), Some(0x005a_1400));
        assert_eq!([unhex("5a1400"), unhex("#5a14"), unhex("bitm:a")], [None; 3]);
        assert_eq!((timed(8.0), untimed("2.5 s"), untimed("900 s")), ("8 s".to_owned(), Some(2.5), Some(LONGEST)));
        assert_eq!([untimed("#5a1400"), untimed("NaN s")], [None; 2]);
    }

    #[test]
    fn a_colour_is_packed_as_it_was() {
        for c in [0x5a1400, 0xffa63c, 0, 0xff_ffff] {
            assert_eq!(packed(unpacked(c)), c);
        }
    }
}
