//! The Picture band: how large the picture is, what the game keeps it as,
//! its smaller copies and what it takes; and the ways in and out.

use ::workspace::stored_picture::{Stored, is_even, kept_as};
use bitmap_edit::MAX_SIZE;
use dear_imgui_rs::Ui;
use map::TagId;
use tags::PixelFormat;

use super::bring;
use super::see::copies;
use super::Front;
use crate::app::pixels::Alpha;
use crate::app::textures::BitmapAction;
use crate::app::{Action, App, Doc};
use crate::ui::kit::button::{self, Button};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Change, Combo, Shown, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::rename::{self, Draft};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad};
use crate::ui::screens::parts::{leaf, opens, words_in};
use crate::ui::shell::Cx;

/// The ways a save writes a picture, the ones for colour first.
const KEPT: [PixelFormat; 12] = [
    PixelFormat::Dxt1,
    PixelFormat::Dxt5,
    PixelFormat::Dxt3,
    PixelFormat::Argb8888,
    PixelFormat::Xrgb8888,
    PixelFormat::Rgb565,
    PixelFormat::Argb1555,
    PixelFormat::Argb4444,
    PixelFormat::Y8,
    PixelFormat::A8Y8,
    PixelFormat::Ay8,
    PixelFormat::A8,
];

/// The ways bumps are kept: blocks of four colours show on them.
const BUMPS: [PixelFormat; 2] = [PixelFormat::P8Bump, PixelFormat::Argb8888];

/// The sizes a side can have.
const SIDES: [u32; 11] = [4, 8, 16, 32, 64, 128, 256, 512, 1024, 2048, 4096];

/// What a picture is kept as, and what that is good for.
fn kept(format: PixelFormat, alpha: Alpha) -> (String, &'static str) {
    use PixelFormat as F;
    let fourth = match alpha {
        Alpha::Clear => "see-through",
        Alpha::Shine => "shine",
        Alpha::Team => "team colour",
    };
    let and = |what: &str| format!("{what} and {fourth}");
    match format {
        F::Dxt1 => ("Colour".to_owned(), "The smallest. A pixel is there or it is not"),
        F::Dxt5 => (and("Colour"), "Small, with a fourth channel that changes slowly"),
        F::Dxt3 => (and("Colour") + ", in steps", "Small, with sixteen steps in the fourth channel"),
        F::Argb8888 => (and("Colour") + ", whole", "Every pixel as it is painted. Four to eight times as large"),
        F::Xrgb8888 => ("Colour, whole".to_owned(), "Every pixel as it is painted, with no fourth channel"),
        F::Rgb565 => ("Colour, in 65,000".to_owned(), "Two bytes a pixel and no blocks"),
        F::Argb1555 => ("Colour, cut out".to_owned(), "Two bytes a pixel. A pixel is there or it is not"),
        F::Argb4444 => (and("Colour") + ", in 4,000", "Two bytes a pixel, with sixteen steps in each channel"),
        F::Y8 => ("Greys".to_owned(), "One byte a pixel, from black to white"),
        F::A8Y8 => (and("Greys"), "Two bytes a pixel"),
        F::Ay8 => ("Greys that fade out".to_owned(), "One byte a pixel, for both how light it is and how clear"),
        F::A8 => ("The fourth channel alone".to_owned(), "One byte a pixel, and no colour"),
        F::P8Bump => ("Bumps, in 256 ways".to_owned(), "One byte a pixel, as the game's own: each leans the nearest way in the game's list. What is painted stays whole in the package"),
        other => (format!("{other:?}"), "Read here, and not written"),
    }
}

/// [`kept`] for a picture that is of `bumps`, or is not.
fn named(format: PixelFormat, alpha: Alpha, bumps: bool) -> (String, &'static str) {
    if bumps && format == PixelFormat::Argb8888 {
        return ("Bumps, whole".to_owned(), "Every pixel leans just as it is painted. Four times as large. For a smooth slope that shows steps");
    }
    kept(format, alpha)
}

/// Under how bumps are kept: a switch that shows both ways in the Preview,
/// or why there is one way alone.
fn both_row(ui: &Ui, app: &mut App, off: Option<&str>) {
    let by = app.bumps_by_number();
    let Some(by) = by else { return };
    let why = by.err();
    let tip = Tip::new("Show both", "Puts them on two balls in the Preview: in 256 ways, and whole. Look for steps in the shine");
    let said = off.is_some();
    let off = off.or(why);
    Property { id: "picture-both", tip, off, ..Property::default() }.show(ui, |_, _| {
        let mut on = app.bitmap_preview.both && why.is_none();
        if button::toggle(ui, "picture-both-on", &tip, &mut on, false, off) {
            app.bitmap_preview.both = on;
        }
    });
    if let Some(why) = why.filter(|_| !said) {
        words_in(ui, &format!("{why}. A level built here has them whole"));
    }
}

/// `n` bytes in words.
pub(super) fn bytes(n: u64) -> String {
    match n {
        0..1024 => format!("{n} bytes"),
        1024..1_048_576 => format!("{} KB", n / 1024),
        _ => format!("{:.1} MB", n as f64 / 1_048_576.0),
    }
}

/// The nearest size the game takes to `n`.
fn nearest(n: u32) -> u32 {
    let up = n.max(1).next_power_of_two();
    let down = if up > n { up / 2 } else { up };
    if n - down.min(n) < up - n { down } else { up }.clamp(SIDES[0], MAX_SIZE)
}

/// Why `sides` do not suit the game, when they do not.
fn wrong(sides: [u32; 2]) -> Option<String> {
    let bad = sides.into_iter().find(|n| !n.is_power_of_two())?;
    let near = nearest(bad);
    Some(format!("The game needs {}, {near} or {}", (near / 2).max(1), near * 2))
}

/// Why nothing is written to the picture in front of `tag`.
pub(super) fn locked(app: &App, tag: TagId) -> Option<String> {
    app.textures.open.get(&tag)?.images.get(app.pixels.at.image as usize)?.locked.clone()
}

/// What the picture in front is, and what is asked of it.
struct Is {
    tag: TagId,
    image: usize,
    size: [u32; 2],
    was: [u32; 2],
    format: PixelFormat,
    was_format: PixelFormat,
    /// A cube's sides are square.
    square: bool,
    /// One flat picture, which is painted at the size it is to have.
    flat: bool,
}

impl Is {
    fn of(app: &App, tag: TagId) -> Option<Is> {
        let image = app.pixels.at.image as usize;
        let info = app.textures.open.get(&tag)?.images.get(image)?;
        let source = info.source.as_ref()?;
        let was = [source.dimensions[0], source.dimensions[1]].map(u32::from);
        let asked = app.textures.wanted(tag, image);
        let (size, format) = asked.map_or((was, source.format), |r| ([r.width, r.height], r.format));
        Some(Is { tag, image, size, was, format, was_format: source.format, square: info.kind == "Cube", flat: info.kind == "D2" })
    }

    fn ask(&self, size: Option<[u32; 2]>, format: Option<PixelFormat>) -> Action {
        let [width, height] = [0, 1].map(|i| size.map(|s| s[i]));
        Action::Bitmap(BitmapAction::Reshape { tag: self.tag, image: self.image, width, height, format })
    }
}

fn change(same: bool) -> Change {
    if same { Change::None } else { Change::Everywhere }
}

/// One side's list of sizes.
fn side(ui: &Ui, id: &str, name: &str, now: u32, w: f32, bad: bool, off: Option<&str>) -> Option<u32> {
    let shown = now.to_string();
    let names: Vec<String> = SIDES.iter().map(u32::to_string).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let at = SIDES.iter().position(|s| *s == nearest(now)).unwrap_or(0);
    let combo = Combo::new(id, Tip::new(name, "Makes the picture this large. What is painted from then on is as fine"), &shown, w).off(off);
    let combo = if bad { combo.ink(t::ERROR) } else { combo };
    combo.choose(ui, &names, at).map(|n| SIDES[n])
}

/// How large a picture is, of `was`. The size that was asked for.
fn size_row(ui: &Ui, now: [u32; 2], was: [u32; 2], square: bool, wrong: Option<String>, off: Option<&str>) -> Option<[u32; 2]> {
    let mut to = None;
    let same = now == was;
    let is_was = was;
    let was = format!("{} \u{d7} {}", was[0], was[1]);
    let value = format!("{} \u{d7} {}", now[0], now[1]);
    let tip = Tip::new("Size", "How large the picture is, in pixels, across and down");
    let row = Property { id: "picture-side", tip, change: change(same), was: &was, value: &value, off, ..Property::default() };
    let hit = row.show(ui, |w, _| {
        let each = ((w - space::FIELD) * 0.5).floor();
        crate::ui::kit::bar::action_group_spaced(ui, space::FIELD, |row| {
            for (n, name) in ["Across", "Down"].into_iter().enumerate() {
                if let Some(side) = row.item(each, |ui| side(ui, ["picture-across", "picture-down"][n], name, now[n], each, wrong.is_some(), off)) {
                    let mut size = now;
                    size[n] = side;
                    to = Some(if square { [side; 2] } else { size });
                }
            }
        });
    });
    if hit.reset {
        to = Some(is_was);
    }
    if !same {
        words_in(ui, &format!("Was {} by {} on the disc", is_was[0], is_was[1]));
    }
    if let Some(why) = wrong {
        let row = Area::here(ui, [ui.content_region_avail()[0], size::PROPERTY]).pad(Pad::sides(space::EDGE, 0.0));
        let mut row = Dock::new(ui, row);
        row.gap(space::WORD);
        let fit = Button::new("picture-fit-size", "Fit it", "Makes it the nearest size the game takes").off(off);
        row.right(Len::Is(fit.natural(ui)), |_| {
            if fit.show(ui) {
                to = Some(now.map(nearest));
            }
        });
        row.fill(|message| feedback::message(ui, Level::Error, &why, message.width()));
    }
    to
}

fn kept_row(ui: &Ui, app: &mut App, is: &Is, off: Option<&str>) -> Option<Action> {
    let alpha = app.pixels.alpha();
    let bumps = app.bumps_by_number().is_some();
    let kept = |format| named(format, alpha, bumps);
    let (words, does) = kept(is.format);
    let (was, _) = kept(is.was_format);
    let mut to = None;
    let row = Property { id: "picture-kept", tip: Tip::new("Kept as", does), change: change(is.format == is.was_format), was: &was, value: &words, off, ..Property::default() };
    let hit = row.show(ui, |w, _| {
        Combo::new("picture-format", Tip::new("Kept as", does), &words, w).off(off).list(ui, || {
            if MenuRow::new("kept-best", "What suits it").icon(Icon::Star).does("The smallest that holds all this picture has").show(ui) {
                match app.suggest_bitmap_format(is.tag, is.image, Some((is.size[0], is.size[1]))) {
                    Ok(best) => to = Some(best),
                    Err(why) => app.info(why),
                }
            }
            menu::rule(ui);
            for &one in ways(bumps) {
                let (words, does) = kept(one);
                if MenuRow::new(&format!("kept-{one:?}"), &words).does(does).radio(one == is.format).show(ui) {
                    to = Some(one);
                }
            }
        });
    });
    if hit.reset {
        to = Some(is.was_format);
    }
    both_row(ui, app, off);
    to.map(|format| is.ask(None, Some(format)))
}

/// What the list of ways to keep a picture has.
fn ways(bumps: bool) -> &'static [PixelFormat] {
    if bumps { &BUMPS } else { &KEPT }
}

fn fourth_row(ui: &Ui, app: &mut App, off: Option<&str>) {
    let off = off.or(on_full_size(app));
    let now = app.pixels.alpha();
    let tip = Tip::new("Fourth channel", "What the picture's fourth channel is for. It says how the brush and the layers treat it, and changes no pixel");
    Property { id: "picture-fourth", tip, off, ..Property::default() }.show(ui, |w, _| {
        let names = Alpha::ALL.map(Alpha::label);
        let at = Alpha::ALL.iter().position(|a| *a == now).unwrap_or(0);
        if let Some(n) = Combo::new("picture-fourth-is", tip, names[at], w).off(off).choose(ui, &names, at)
            && let Err(why) = app.picture_alpha(Alpha::ALL[n])
        {
            app.info(why);
        }
    });
}

/// Why what is of the whole picture is not changed on a smaller copy.
fn on_full_size(app: &App) -> Option<&'static str> {
    (app.pixels.copy > 0).then_some("It is changed on the full size")
}

/// The band and what is under it. Answers a file that was brought in.
pub(super) fn draw(cx: &mut Cx<'_, '_>, at: Front, copy: u32, open: &mut bool, named: &mut Option<Draft<(Doc, String)>>, off: Option<&str>) -> Option<std::path::PathBuf> {
    let (ui, tag) = (cx.ui, at.tag());
    if !opens(ui, "picture-about", "Picture", "", open) {
        return None;
    }
    let why = tag.and_then(|tag| locked(cx.app, tag));
    let fixed = why.as_deref();
    if let Front::Own(n) = at {
        name_row(ui, cx.app, Doc::SourceAsset(n), named);
    }
    if let Some(bitmap) = cx.app.pixels.tag.as_deref() {
        let owner = match at {
            Front::Own(n) => cx.app.own_picture(Doc::SourceAsset(n)).map(|own| own.package),
            _ => None,
        };
        if cx.app.picture_made_from_halo(bitmap, cx.app.pixels.at.image, owner.as_deref()) {
            words_in(ui, "Made from a Halo picture");
        }
    }
    match tag.and_then(|tag| Is::of(cx.app, tag)) {
        None if tag.is_none() => own(ui, cx.app, off),
        Some(is) => {
            let still = fixed.or(on_full_size(cx.app).filter(|_| is.flat));
            match size_row(ui, is.size, is.was, is.square, wrong(is.size), still) {
                Some(size) if is.flat => {
                    if let Err(why) = cx.app.picture_resize(size) {
                        cx.app.info(why);
                    }
                }
                size => cx.actions.extend(size.map(|size| is.ask(Some(size), None))),
            }
            cx.actions.extend(kept_row(ui, cx.app, &is, fixed));
            takes(ui, cx.app, &is);
        }
        None => words_in(ui, "How it is kept was not read"),
    }
    fourth_row(ui, cx.app, off);
    let mut from = None;
    layout::column(ui, |column| {
        column.inset(Pad::sides(space::EDGE, space::ICON), |inner| {
            inner.put(|_| {
                crate::ui::kit::bar::action_group_spaced(ui, space::word(), |row| {
                    if row.show(Button::new("picture-in", "Bring in\u{2026}", "Puts a picture on as a new layer: a PNG, JPG, TGA, PSD or DDS, or drop one on the page").off(off)) {
                        from = bring::ask(cx.app, bring::For::Layer);
                    }
                    if row.show(Button::new("picture-out", "Write out\u{2026}", "Writes what is shown to a PNG"))
                        && let Some(action) = bring::write_out(cx.app, tag, copy)
                    {
                        cx.actions.push(Action::Bitmap(action));
                    }
                });
            });
        });
    });
    from
}

fn shown(ui: &Ui, id: &str, tip: Tip<'_>, words: &str) {
    Property { id, tip, value: words, fixed: true, ..Property::default() }.show(ui, |w, _| {
        Shown::new(&format!("{id}-is"), tip, words, w).show(ui);
    });
}

const SUITS: &str = "What suits it";
const SUITS_DOES: &str = "The smallest that holds all this picture has";
const COPIES_DOES: &str = "Drawn from farther away. Without them a picture shimmers there. The interface needs none";
const TAKES_DOES: &str = "What it and its smaller copies take of the memory of a level that has it";

/// How the picture at `path` is kept once it is made and a package adds it
/// (`workspace::stored_picture`).
/// `picked` is how it is to be kept, once that is not the usual way.
pub(super) fn own_facts(ui: &Ui, app: &App, path: &str, size: [u32; 2], picked: &mut Option<Stored>) {
    let usual = Stored::usual(path, size);
    let now = picked.unwrap_or(usual);
    let bumps = usual.format == Some(PixelFormat::P8Bump);
    let automatic = ("Automatic".to_owned(), "Choose the smallest format that preserves the picture when you save");
    let (words, does) = now.format.map_or_else(|| automatic.clone(), |f| kept(f, Alpha::Clear));
    let mut to = None;
    let tip = Tip::new("Kept as", does);
    let hit = Property { id: "picture-kept", tip, change: change(picked.is_none()), was: "As usual", value: &words, ..Property::default() }.show(ui, |w, _| {
        Combo::new("picture-format", tip, &words, w).list(ui, || {
            if !bumps {
                if MenuRow::new("kept-best", &automatic.0).icon(Icon::Star).does(automatic.1).radio(now.format.is_none()).show(ui) {
                    to = Some(Stored { format: None, ..now });
                }
                menu::rule(ui);
            }
            for &format in ways(bumps) {
                let (words, does) = kept(format, Alpha::Clear);
                let one = Stored { format: Some(format), ..now };
                if MenuRow::new(&format!("kept-{format:?}"), &words).does(does).radio(now.format == one.format).off(one.suits(size).err().as_deref()).show(ui) {
                    to = Some(one);
                }
            }
        });
    });
    if hit.reset {
        *picked = None;
    }
    // The most it can come to, for no pixel is there yet.
    let most = Stored { format: now.format.or(Some(PixelFormat::Dxt5)), ..now };
    let is = kept_as(size, most, &[], app.bump_table().as_ref());
    let count = some(is.as_ref().map_or(0, |k| k.copies));
    let off = (!is_even(size) && !now.copies).then_some("Its sides have to be 4, 8, 16 and on");
    Property { id: "picture-copies", tip: Tip::new("Smaller copies", COPIES_DOES), value: &count, off, ..Property::default() }.show(ui, |_, _| {
        let mut on = now.copies;
        if button::toggle(ui, "picture-copies-on", &Tip::new(&count, COPIES_DOES), &mut on, false, off) {
            to = Some(Stored { copies: on, mip_count: None, ..now });
        }
    });
    if let Some(to) = to {
        *picked = (to != usual).then_some(to);
    }
    match is {
        Ok(is) => {
            let words = if now.format.is_some() { bytes(is.bytes) } else { format!("Up to {}", bytes(is.bytes)) };
            shown(ui, "picture-takes", Tip::new("Takes", TAKES_DOES), &words);
        }
        Err(why) => words_in(ui, &why),
    }
}

/// `n` smaller copies in words.
fn some(n: u32) -> String {
    if n > 0 { n.to_string() } else { "None".to_owned() }
}

/// How the picture in front, which a package adds, is kept, and the ways to
/// keep it otherwise. It is said at once, with no save.
fn own_kept(ui: &Ui, app: &mut App, size: [u32; 2], off: Option<&str>) {
    let is = app.own_kept();
    let (now, said) = app.own_stored().unwrap_or((Stored::WHOLE, true));
    let alpha = app.pixels.alpha();
    let bumps = app.bumps_by_number().is_some();
    let kept = |format| named(format, alpha, bumps);
    let format = now.format.or(is.as_ref().ok().map(|k| k.format));
    let (words, does) = format.map_or((SUITS.to_owned(), SUITS_DOES), kept);
    let mut to = None;
    let mark = change(!said);
    let row = Property { id: "picture-kept", tip: Tip::new("Kept as", does), change: mark, was: "As usual", value: &words, off, ..Property::default() };
    let hit = row.show(ui, |w, _| {
        Combo::new("picture-format", Tip::new("Kept as", does), &words, w).off(off).list(ui, || {
            if !bumps {
                if MenuRow::new("kept-best", SUITS).icon(Icon::Star).does(SUITS_DOES).radio(now.format.is_none()).show(ui) {
                    to = Some(Some(Stored { format: None, ..now }));
                }
                menu::rule(ui);
            }
            for &one in ways(bumps) {
                let (words, does) = kept(one);
                if MenuRow::new(&format!("kept-{one:?}"), &words).does(does).radio(now.format == Some(one)).show(ui) {
                    to = Some(Some(Stored { format: Some(one), ..now }));
                }
            }
        });
    });
    if hit.reset {
        to = Some(None);
    }
    both_row(ui, app, off);
    let count = some(is.as_ref().map_or(0, |k| k.copies));
    let off = off.or((!is_even(size) && !now.copies).then_some("Its sides have to be 4, 8, 16 and on"));
    let tip = Tip::new("Smaller copies", COPIES_DOES);
    Property { id: "picture-copies", tip, value: &count, off, ..Property::default() }.show(ui, |_, _| {
        let mut on = now.copies;
        if button::toggle(ui, "picture-copies-on", &Tip::new(&count, COPIES_DOES), &mut on, false, off) {
            to = Some(Some(Stored { copies: on, mip_count: None, ..now }));
        }
    });
    match is {
        Ok(is) => shown(ui, "picture-takes", Tip::new("Takes", TAKES_DOES), &bytes(is.bytes)),
        Err(why) => words_in(ui, &why),
    }
    unseen(ui, app);
    if let Some(stored) = to
        && let Some(tag) = app.pixels.tag.clone()
        && let Err(why) = app.own_picture_keep(&tag, stored)
    {
        app.info(why);
    }
}

/// Paint that the game never shows.
fn unseen(ui: &Ui, app: &App) {
    if let Some(why) = app.picture_unseen_paint() {
        words_in(ui, &why);
    }
}

/// What a picture that a package adds is called.
fn name_row(ui: &Ui, app: &mut App, doc: Doc, typed: &mut Option<Draft<(Doc, String)>>) {
    let Some(own) = app.own_picture(doc) else { return };
    let now = leaf(own.tag.split_once(':').map_or(own.tag.as_str(), |(_, path)| path)).to_owned();
    let does = format!("What it is called, whole {}. Return keeps it. Escape puts it back", own.tag);
    let key = (doc, own.tag.clone());
    if typed.as_ref().is_none_or(|draft| draft.of != key) {
        *typed = Some(Draft::new(key, &now).unfocused());
    }
    let tip = Tip::new("Name", &does);
    Property { id: "picture-name-row", tip, ..Property::default() }.show(ui, |w, label| {
        let field = TextField::new("picture-name", tip, "A name", w);
        let draft = typed.as_mut().expect("picture name draft");
        let done = draft.show_checked(ui, field, |name| {
            let said = app.own_picture_rename(doc, name)?;
            if !said.is_empty() {
                app.info(said);
            }
            Ok(())
        });
        if rename::focused(ui) || rename::requested(ui, label) {
            draft.focus();
        }
        if done.is_some() {
            *typed = None;
        }
    });
}

/// The rows of a picture that a package adds.
fn own(ui: &Ui, app: &mut App, off: Option<&str>) {
    let Some((w, h)) = app.picture_whole() else { return };
    let size = [w, h];
    let fixed = off.or(on_full_size(app));
    if let Some([w, h]) = size_row(ui, size, size, false, None, fixed)
        && let Err(why) = app.picture_edit(None, |d| d.resize(w, h))
    {
        app.info(why);
    }
    own_kept(ui, app, size, off);
}

/// The size a new picture is to have.
pub(super) fn new_size(ui: &Ui, size: [u32; 2], was: [u32; 2]) -> Option<[u32; 2]> {
    size_row(ui, size, was, false, None, None)
}

/// Its smaller copies, and what all of it takes.
fn takes(ui: &Ui, app: &mut App, is: &Is) {
    let cost = app.bitmap_save_cost(is.tag, is.image, None);
    let shown = |id: &str, tip: Tip<'_>, words: &str| shown(ui, id, tip, words);
    match cost {
        Ok(cost) => {
            let count = some(cost.mips);
            let all = copies(is.size[0], is.size[1]) - 1;
            let does = format!("Drawn from farther away. A picture this size has up to {all}");
            shown("picture-copies", Tip::new("Smaller copies", &does), &count);
            let words = if cost.asked == cost.stored { bytes(cost.asked) } else { format!("{}, was {}", bytes(cost.asked), bytes(cost.stored)) };
            shown("picture-takes", Tip::new("Takes", "What it and its smaller copies take of the level's memory"), &words);
        }
        Err(why) => words_in(ui, &why),
    }
    unseen(ui, app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_the_game_does_not_take_says_the_ones_near_it() {
        assert_eq!(wrong([512, 256]), None);
        assert_eq!(wrong([500, 256]).as_deref(), Some("The game needs 256, 512 or 1024"));
        assert_eq!([500, 300, 512, 3, 9000].map(nearest), [512, 256, 512, 4, MAX_SIZE]);
    }

    #[test]
    fn every_way_to_keep_it_has_a_name_of_its_own() {
        for alpha in Alpha::ALL {
            let mut names: Vec<String> = KEPT.iter().map(|f| kept(*f, alpha).0).collect();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), KEPT.len(), "{names:?}");
        }
        let bumps = BUMPS.map(|f| named(f, Alpha::Shine, true).0);
        assert_eq!(bumps, ["Bumps, in 256 ways", "Bumps, whole"]);
    }

    #[test]
    fn bytes_are_said_in_the_largest_unit_that_fits() {
        assert_eq!([900, 349_525, 2_796_202].map(bytes), ["900 bytes", "341 KB", "2.7 MB"]);
    }
}
