//! What is round the picture: the options of the tool in hand over it, the
//! strip of tools beside it, the two colours, the menu at the pointer and
//! the keys.

use bitmap_edit::{BlendMode, Combine, Document, Error, NodeId, Select, Text};
use dear_imgui_rs::{Key, Ui};

use super::bring::{self, For};
use super::hand::{FACES, Hand, Hold, SIZES, mix_words};
use super::laid::Decal;
use super::layers::{is_disc, stays};
use super::see::See;
use super::sheet::{How, Sheet, ink, picked, put_words, shift_layer};
use super::stripe::{self, Bands};
use crate::app::App;
use crate::app::picture_files;
use crate::app::picture_material::{Material, PaintOn};
use crate::app::pixels::Alpha;
use crate::theme;
use crate::ui::kit::layout::{Area, Stick};
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Tool, ToolHit};
use crate::ui::kit::field::{Combo, Number, TextField};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill_value as fill, line, over, touch};
use crate::ui::screens::model::free;
use crate::ui::screens::parts::Run;
use crate::ui::shell::Cx;

const NUMBER_W: f32 = size::VALUE_ROW_INLINE;
const MIX_W: f32 = size::DIALOG_LABEL;
const WORDS_W: f32 = size::LEVEL_CARD;
const SELECT_W: f32 = size::FORM_INLINE_MIN;
pub(super) const SEE_W: f32 = size::FORM_INLINE_MIN;
const MENU: &str = "##picture-menu";
const BRUSHES: &str = "picture-brush";
/// A colour of the strip, a side, and the room the two take.
const SWATCH: f32 = size::ICON;
const SWATCHES: [f32; 2] = [size::TOOL, size::PANE_TOOLS];

/// The words last agreed on by the text tool and the layer that says them.
#[derive(Default)]
pub(super) struct Said(Option<(NodeId, Text)>);

/// A share as per cent, in a field.
fn share(ui: &Ui, id: &str, words: &str, does: &str, value: &mut f32) {
    bar::word(ui, words);
    let mut shown = (*value * 100.0).round();
    let field = Number::new(id, Tip::new(words, does), NUMBER_W).ends([0.0, 100.0]).step(1.0, 0).unit("%");
    if bar::centred(ui, size::FIELD, || field.show(ui, &mut shown)) {
        *value = shown / 100.0;
    }
}

fn pixels(ui: &Ui, id: &str, words: &str, does: &str, ends: [f32; 2], value: &mut f32) {
    bar::word(ui, words);
    let field = Number::new(id, Tip::new(words, does), NUMBER_W).ends(ends).step(1.0, 0);
    if bar::centred(ui, size::FIELD, || field.show(ui, value)) {
        *value = value.round();
    }
}

fn mixes(ui: &Ui, hand: &mut Hand) {
    bar::word(ui, "Mix");
    let names = BlendMode::ALL.map(mix_words);
    let now = BlendMode::ALL.iter().position(|m| *m == hand.mix).unwrap_or(0);
    let tip = Tip::new("Mix", "How the paint meets what is under it");
    if let Some(n) = Combo::new("picture-mix", tip, names[now], MIX_W).bar().choose(ui, &names, now) {
        hand.mix = BlendMode::ALL[n];
    }
}

/// What a stroke keeps to, and where it sinks in too.
const PIECE: [&str; 2] = ["The piece", "A stroke stays inside the piece of the wrap it begins in. One that begins beside every piece goes anywhere"];
const PRESS: [&str; 2] = ["Press into Bumps too", "The same stroke sinks into the metal. Undo takes both off"];

/// How wide the options of a stroke are with those two in words: one of
/// them, or both.
fn stroke_w(ui: &Ui, hand: &Hand, press: bool, flow: &str) -> f32 {
    let word = |words: &str| ui.calc_text_size(words)[0].ceil() + 2.0 * space::ICON;
    let field = |words: &str, w: f32| word(words) + w + bar::next_width();
    let check = |[name, _]: [&str; 2]| (size::CHECK + space::TAB + ui.calc_text_size(name)[0]).ceil() + bar::gap_width();
    let mut w = field("Size", NUMBER_W) + field(flow, NUMBER_W) + bar::gap_width() + check(PIECE);
    if hand.has_edge() {
        w += field("Soft edge", NUMBER_W);
    }
    if press {
        w += check(PRESS) + bar::gap_width();
    }
    if !matches!(hand.hold, Hold::Eraser | Hold::Smooth) {
        w += field("Mix", MIX_W);
    }
    w + 2.0 * size::TOOL + bar::next_width()
}

/// The two as tools, for a bar with no room for their words.
fn small(ui: &Ui, app: &mut App, press: Option<Option<&str>>) {
    let piece = Tool::new("picture-piece", Icon::Inset, PIECE[0], PIECE[1]).key(Bound::None);
    if piece.switch(app.pixels.one_piece).show(ui) {
        app.pixels.one_piece ^= true;
    }
    if let Some(why) = press {
        bar::next(ui);
        let press = Tool::new("picture-press", Icon::Dig, PRESS[0], PRESS[1]).key(Bound::None);
        if press.switch(app.pixels.press).off(why).show(ui) {
            app.pixels.press ^= true;
        }
    }
    bar::gap(ui);
}

fn strength(ui: &Ui, hand: &mut Hand, label: &str) {
    share(ui, "picture-flow", label, "How much one pass puts down. 1 to 0 set it", &mut hand.flow);
    if hand.has_edge() {
        bar::next(ui);
        share(ui, "picture-soft", "Soft edge", "How much of the brush fades out. Shift and [ or ] step it", &mut hand.soft);
    }
}

/// Before there is a picture, show only the brush settings that fit.
pub(super) fn new_options(ui: &Ui, hand: &mut Hand, why: &str, room: f32) {
    let _off = crate::ui::kit::touch::disabled::off(ui, Some(why));
    let width = |label: &str| ui.calc_text_size(label)[0].ceil() + 2.0 * space::ICON + NUMBER_W + bar::next_width();
    if width("Size") <= room {
        pixels(ui, "picture-size", "Size", "How wide the brush is, in pixels", SIZES, &mut hand.size);
        if width("Size") + width("Flow") + width("Soft edge") <= room {
            bar::next(ui);
            strength(ui, hand, "Flow");
        }
    }
}

/// The options of the tool in hand, in `room` points. `press` is there when a
/// stroke can sink into the bumps too, with why it can't here.
pub(super) fn options(ui: &Ui, app: &mut App, hand: &mut Hand, press: Option<Option<&str>>, glow: bool, off: Option<&str>, room: f32) {
    let _off = crate::ui::kit::touch::disabled::off(ui, off);
    match hand.hold {
        hold if hold.strokes() => {
            let press = press.filter(|_| matches!(hold, Hold::Brush | Hold::Line));
            let flow = if glow { "Strength" } else { "Flow" };
            let in_words = stroke_w(ui, hand, press.is_some(), flow) <= room;
            pixels(ui, "picture-size", "Size", "How wide the brush is, in pixels. [ and ] step it", SIZES, &mut hand.size);
            bar::next(ui);
            if !in_words {
                small(ui, app, press);
            }
            strength(ui, hand, flow);
            if in_words {
                bar::gap(ui);
                let tip = Tip::new(PIECE[0], PIECE[1]);
                bar::centred(ui, size::BUTTON, || button::check(ui, "picture-piece", &tip, &mut app.pixels.one_piece, false, None));
            }
            if let Some(why) = press.filter(|_| in_words) {
                bar::gap(ui);
                let tip = Tip::new(PRESS[0], PRESS[1]);
                bar::centred(ui, size::BUTTON, || button::check(ui, "picture-press", &tip, &mut app.pixels.press, false, why));
                bar::gap(ui);
            }
            if !matches!(hold, Hold::Eraser | Hold::Smooth) {
                bar::next(ui);
                mixes(ui, hand);
            }
            bar::gap(ui);
            let mirror = Tool::new("picture-mirror", Icon::Mirror, "Mirror", "Paints the other side of the picture's middle too").key(Bound::None);
            if mirror.switch(hand.across.mirror).show(ui) {
                hand.across.mirror ^= true;
            }
            bar::next(ui);
            repeats(ui, hand);
        }
        Hold::Fill => {
            share(ui, "picture-unlike", "Spread", "How unlike the pixel you press a colour may be and still be filled", &mut hand.unlike);
            bar::next(ui);
            share(ui, "picture-flow", "Flow", "How much of the colour goes down. 1 to 0 set it", &mut hand.flow);
            bar::next(ui);
            mixes(ui, hand);
            bar::gap(ui);
            let joined = Tool::new("picture-joined", Icon::Weld, "Only what is joined", "Leaves the same colour alone where it is not joined to the pixel you press").key(Bound::None);
            if joined.switch(hand.joined).show(ui) {
                hand.joined ^= true;
            }
        }
        Hold::Box | Hold::Loop => {
            let any = app.pixels.doc.as_ref().is_some_and(|d| d.picture().selection().is_some());
            let words = if any { "Selection" } else { "Nothing selected" };
            let tip = Tip::new("Selection", "What can be done with what is selected, or to it");
            Combo::new("picture-selection", tip, words, SELECT_W).bar().list(ui, || selection_rows(ui, app, hand));
        }
        Hold::Stripe => stripe::options(ui, app, hand),
        Hold::Decal => {
            bar::word(ui, "Mark");
            let words = hand.decal.words().to_owned();
            Combo::new("picture-mark", Tip::new("Mark", "What a press puts on the picture"), &words, MIX_W).bar().list(ui, || decal_rows(ui, app, hand));
            if hand.decal == Decal::Number {
                bar::next(ui);
                bar::word(ui, "Number");
                let field = TextField::new("picture-number", Tip::new("Number", "What the mark says"), "7", NUMBER_W);
                bar::centred(ui, size::FIELD, || field.show(ui, &mut hand.number));
            }
        }
        Hold::Text => {
            bar::word(ui, "Words");
            let field = TextField::new("picture-words", Tip::new("Words", "What it says"), "Text", WORDS_W);
            bar::centred(ui, size::FIELD, || field.show(ui, &mut hand.words));
            bar::next(ui);
            pixels(ui, "picture-letters", "Height", "How high the letters are, in pixels", [4.0, 512.0], &mut hand.letters);
        }
        _ => repeats(ui, hand),
    }
}

fn decal_rows(ui: &Ui, app: &mut App, hand: &mut Hand) {
    for mark in Decal::MADE {
        if MenuRow::new(&format!("mark-{}", mark.words()), mark.words()).radio(hand.decal == mark).show(ui) {
            hand.decal = mark;
        }
    }
    menu::rule(ui);
    if let Decal::Own(name, _) = &hand.decal {
        MenuRow::new("mark-own", name).radio(true).show(ui);
    }
    let from = MenuRow::new("mark-file", "From a file\u{2026}").icon(Icon::Open).does("An emblem of your own: a PNG, JPG, TGA, PSD or DDS");
    if from.show(ui)
        && let Some(path) = bring::ask(app, For::Decal)
    {
        take_decal(app, hand, &path);
    }
}

/// The picture at `path` as the emblem that is put down.
fn take_decal(app: &mut App, hand: &mut Hand, path: &std::path::Path) {
    match picture_files::open(path) {
        Ok((name, clip)) => hand.decal = Decal::Own(name, std::sync::Arc::new(clip)),
        Err(why) => app.error(why),
    }
}

/// Takes the brush or the emblem that was asked for in a menu, once its file
/// is here.
pub(super) fn take_picked(app: &mut App, hand: &mut Hand) {
    if let Some(path) = bring::came(app, For::Brush) {
        add_brush(app, hand, &path);
    }
    if let Some(path) = bring::came(app, For::Decal) {
        take_decal(app, hand, &path);
    }
}

fn repeats(ui: &Ui, hand: &mut Hand) {
    let repeat = Tool::new("picture-repeat", Icon::Tiles, "Repeat", "Shows the picture round itself, and what is painted over an edge comes in at the other side").key(Bound::None);
    if repeat.switch(hand.across.repeat).show(ui) {
        hand.across.repeat ^= true;
    }
}

/// The words of the text tool and the layer that is picked are the same:
/// what is typed goes to the layer, and a layer that is picked, or changed
/// another way, gives the tool its words.
pub(super) fn follow_words(app: &mut App, hand: &mut Hand, said: &mut Said, run: &mut Run) {
    let layer = if hand.hold == Hold::Text { picked(app) } else { None };
    let node = layer.and_then(|id| app.pixels.doc.as_ref()?.picture().node(id));
    let Some((id, text)) = node.and_then(|n| Some((n.id, n.text.clone()?))) else {
        said.0 = None;
        return;
    };
    // What the tool has no field for stays as the layer has it.
    let [r, g, b] = hand.colours[0];
    let wanted = Text { text: hand.words.clone(), size: hand.letters, colour: [r, g, b, text.colour[3]], ..text.clone() };
    let agreed = said.0.as_ref().is_some_and(|(of, was)| *of == id && *was == text);
    if !agreed {
        hand.words.clone_from(&text.text);
        hand.letters = text.size;
        hand.colours[0] = [text.colour[0], text.colour[1], text.colour[2]];
    } else if wanted != text && !hand.words.trim().is_empty() {
        if let Err(why) = put_words(app, &wanted, Some(id), run.typed()) {
            app.info(why);
        }
        said.0 = Some((id, wanted));
        return;
    }
    said.0 = Some((id, text));
}

/// **Paint on**: which of the pictures of `made` the brush paints, and the
/// one that is asked for.
pub(super) fn paint_on(ui: &Ui, made: &Material) -> (Option<PaintOn>, f32) {
    let all = made.paints();
    if all.len() < 2 {
        return (None, 0.0);
    }
    let words: Vec<(&str, &str)> = all.iter().map(|on| (on.label(), brings(*on))).collect();
    let now = all.iter().position(|on| made.on == Some(*on)).unwrap_or(all.len());
    bar::word(ui, "Paint on");
    let to = tabs::switch(ui, "picture-paint-on", &words, now);
    bar::gap(ui);
    let width = ui.calc_text_size("Paint on")[0].ceil() + 2.0 * space::icon() + tabs::switch_width(ui, &words) + bar::gap_width();
    (to.filter(|n| *n != now).map(|n| all[n]), width)
}

fn brings(on: PaintOn) -> &'static str {
    match on {
        PaintOn::Colour => "The brush paints the colour of it. C",
        PaintOn::Glow => "The brush paints where it glows, and how much. L",
        PaintOn::Bumps => "The brush paints what stands out and what sinks in. U",
    }
}

/// The one its key was pressed for.
pub(super) fn paint_on_key(cx: &Cx<'_, '_>, made: &Material) -> Option<PaintOn> {
    let ui = cx.ui;
    let io = ui.io();
    if !cx.focused || !free(ui) || ui.is_any_item_active() || io.key_alt() || io.key_super() || io.key_ctrl() {
        return None;
    }
    let keys = if io.key_shift() { [Key::C, Key::G, Key::B] } else { [Key::C, Key::L, Key::U] };
    let on = PaintOn::ALL[keys.into_iter().position(|k| pressed(ui, k))?];
    (made.picture(on).is_some() && made.paints().len() > 1).then_some(on)
}

/// **See**: a channel or over squares, a glow over the colour when that is
/// `over`, and which of its copies.
pub(super) fn sees(ui: &Ui, app: &App, see: &mut See, over: bool, copy: &mut u32) {
    let alpha = app.pixels.alpha();
    let (w, h) = app.picture_whole().unwrap_or((1, 1));
    let all = app.picture_copies();
    let shown = match (*copy, *see) {
        (0, _) => see.words(alpha).to_owned(),
        (n, See::Colour) => format!("Copy {} of {all}", n + 1),
        (n, _) => format!("{}, copy {}", see.words(alpha), n + 1),
    };
    let tip = Tip::new("See", "What of the picture is shown");
    Combo::new("picture-see", tip, &shown, SEE_W).bar().list(ui, || {
        for one in See::ALL.into_iter().filter(|s| over || *s != See::Over) {
            if MenuRow::new(&format!("see-{one:?}"), one.words(alpha)).does(one.does(alpha)).radio(one == *see).show(ui) {
                *see = one;
            }
        }
        if all > 1 {
            menu::rule(ui);
            menu::sub(ui, "picture-copies", "A smaller copy", "What the game draws from farther away. Each can have paint of its own", None, || {
                for n in 0..all {
                    let name = if n == 0 { "The full size".to_owned() } else { format!("Copy {} of {all}", n + 1) };
                    let words = format!("{name}   {} \u{d7} {}", (w >> n).max(1), (h >> n).max(1));
                    if MenuRow::new(&format!("copy-{n}"), &words).radio(*copy == n).off(app.picture_copy_why(n)).show(ui) {
                        *copy = n;
                    }
                }
            });
        }
    });
}

/// The strip: every tool, and the two colours under them. Whether a colour
/// was asked for.
pub(super) fn strip(ui: &Ui, app: &mut App, hand: &mut Hand, made: Option<&Material>, off: Option<&str>) -> bool {
    let channels = made.filter(|m| m.paints().len() > 1);
    for (n, group) in FACES.iter().enumerate() {
        if n > 0 {
            bar::strip_gap(ui);
        }
        for face in *group {
            let key = match face.hold {
                Hold::Loop if channels.and_then(|m| m.picture(PaintOn::Glow)).is_some() => "Shift+L",
                Hold::Stripe if channels.and_then(|m| m.picture(PaintOn::Bumps)).is_some() => "Shift+U",
                _ => face.key,
            };
            let tool = Tool::new(face.id, face.icon, face.name, face.does).key(Bound::Own(key)).on(hand.hold == face.hold && off.is_none()).off(off);
            let hit = if face.hold == Hold::Brush { tool.more().answer(ui) } else { tool.answer(ui) };
            if hit.is_some() {
                hand.hold = face.hold;
            }
            if face.hold == Hold::Brush {
                let (a, b) = (ui.item_rect_min(), ui.item_rect_max());
                button::fly_out(ui, BRUSHES, hit == Some(ToolHit::More), || brush_rows(ui, app, hand));
                if off.is_none() && !app.pixels.dropped.is_empty() && over(ui, a, b) {
                    for path in std::mem::take(&mut app.pixels.dropped) {
                        add_brush(app, hand, &path);
                    }
                }
            }
        }
    }
    bar::strip_gap(ui);
    swatches(ui, hand, off)
}

/// The colour that paints over the one behind it. The front one opens the
/// Colour pane, the one behind takes its place.
fn swatches(ui: &Ui, hand: &mut Hand, off: Option<&str>) -> bool {
    let _off = crate::ui::kit::touch::disabled::off(ui, off);
    let pair = Area::here(ui, SWATCHES);
    let hex = |c: [u8; 3]| format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]);
    let draw = |corner: Stick, c: [u8; 3], id: &str, tip: &Tip<'_>| {
        pair.stick(corner, [SWATCH; 2]).draw(ui, |area| {
            let on = touch(ui, &format!("##{id}"), area.size(), tip);
            let dl = theme::paint();
            fill(&dl, on.min, on.max, ink([c[0], c[1], c[2], 255]));
            line(&dl, on.min, on.max, on.ease(t::TEXT, t::LINK, t::ACCENT));
            on.ring(ui, &dl, false);
            on.clicked
        }).unwrap_or_default()
    };
    pair.draw(ui, |_| {
        let [front, behind] = hand.colours.map(hex);
        let swap = draw(Stick::BottomRight, hand.colours[1], "picture-colour-behind", &Tip::new("The colour behind", "Takes the place of the one that paints").note(&behind).key(Bound::Own("X")));
        let asked = draw(Stick::TopLeft, hand.colours[0], "picture-colour-front", &Tip::new("The colour that paints", "Opens the Colour pane").note(&front));
        if swap {
            hand.swap();
        }
        asked
    }).unwrap_or_default()
}

/// The picture at `path` in the list of brushes, and in hand.
fn add_brush(app: &mut App, hand: &mut Hand, path: &std::path::Path) {
    match bring::brush(path) {
        Ok(brush) => {
            hand.brushes.push(brush);
            hand.take(hand.brushes.len() - 1);
            hand.hold = Hold::Brush;
        }
        Err(why) => app.error(why),
    }
}

fn brush_rows(ui: &Ui, app: &mut App, hand: &mut Hand) {
    for n in 0..hand.brushes.len() {
        let brush = &hand.brushes[n];
        if MenuRow::new(&format!("brush-{n}"), &brush.name).does(brush.does).radio(n == hand.brush).show(ui) {
            hand.take(n);
            if !hand.hold.strokes() {
                hand.hold = Hold::Brush;
            }
        }
    }
    menu::rule(ui);
    let from = MenuRow::new("brush-file", "From a picture\u{2026}").icon(Icon::Open).does("Dark parts of it paint and light parts do not. A picture dropped on the brush does the same");
    if from.show(ui)
        && let Some(path) = bring::ask(app, For::Brush)
    {
        add_brush(app, hand, &path);
    }
}

/// Opens the menu at the pointer.
pub(super) fn ask_menu(ui: &Ui) {
    menu::open_here(ui, MENU);
}

/// The menu at the pointer: the brushes, or what is selected.
pub(super) fn at_pointer(ui: &Ui, app: &mut App, hand: &mut Hand) {
    let Some(_menu) = menu::here(ui, MENU) else { return };
    if hand.hold.strokes() { brush_rows(ui, app, hand) } else { selection_rows(ui, app, hand) }
}

fn edit(app: &mut App, f: impl FnOnce(&mut Document) -> Result<(), Error>) {
    if let Err(why) = app.picture_edit(None, f) {
        app.info(why);
    }
}

fn selection_rows(ui: &Ui, app: &mut App, hand: &mut Hand) {
    let some = app.pixels.doc.as_ref().is_some_and(|d| d.picture().selection().is_some());
    let none = (!some).then_some("Nothing is selected");
    let disc = app.pixels.active == 0 && is_disc(app);
    let locked = disc.then_some(stays(app));
    if MenuRow::new("select-all", "Everything").key(Bound::Own("Cmd+A")).show(ui) {
        edit(app, |d| d.select(&Select::All, Combine::Replace, 0.0));
    }
    if MenuRow::new("select-none", "Nothing").key(Bound::Own("Escape")).off(none).show(ui) {
        edit(app, Document::deselect);
    }
    if MenuRow::new("select-rest", "The rest instead").does("Selects what was not selected").off(none).show(ui) {
        edit(app, Document::invert_selection);
    }
    let layer = picked(app);
    if MenuRow::new("select-layer", "What the layer covers").does("Selects where the picked layer has paint").off(layer.is_none().then_some("No layer is picked")).show(ui)
        && let Some(id) = layer
    {
        edit(app, |d| d.select_layer(id, Combine::Replace));
    }
    menu::rule(ui);
    if MenuRow::new("select-soften", "A softer edge").does("Fades the edge over four pixels more").off(none).show(ui) {
        edit(app, |d| d.feather_selection(4.0));
    }
    for (id, words, by) in [("select-wider", "A pixel wider", 1), ("select-narrower", "A pixel narrower", -1)] {
        if MenuRow::new(id, words).off(none).show(ui) {
            edit(app, |d| d.grow_selection(by));
        }
    }
    menu::rule(ui);
    if MenuRow::new("select-lift", "Put on a layer of its own").does("Copies what is selected onto a new layer").off(none).show(ui)
        && let Some(id) = layer
    {
        lift(app, id);
    }
    if MenuRow::new("select-fill", "Fill with the colour").off(none.or(locked)).show(ui)
        && let Some(id) = layer
    {
        let (colour, mix) = (hand.colour(), hand.mix);
        edit(app, |d| d.fill(id, colour, mix, 1.0).map(drop));
    }
    if MenuRow::new("select-clear", "Clear").icon(Icon::Delete).key(Bound::Own("Delete")).off(none.or(locked)).show(ui) {
        clear(app);
    }
}

/// What is selected of layer `id`, on a new one over it.
fn lift(app: &mut App, id: NodeId) {
    match app.picture_edit(None, |d| d.layer_via_copy(id, "Copy")) {
        Ok(id) => super::sheet::pick_layer(app, id),
        Err(why) => app.info(why),
    }
}

/// Clears what is selected of the picked layer, or all of it.
fn clear(app: &mut App) {
    let Some(id) = picked(app) else { return };
    if app.pixels.active == 0 && is_disc(app) {
        app.info(stays(app));
        return;
    }
    edit(app, |d| d.clear(id).map(drop));
}

/// Copies what is selected of the picked layer, and with `cut` takes it off.
fn copy(app: &mut App, cut: bool, system: bool) {
    match bring::copied(app) {
        Ok(clip) => {
            app.picture_copy(clip, system);
            if cut {
                clear(app);
            }
        }
        Err(why) => app.info(why),
    }
}

/// Puts what was copied on as a new layer.
fn put_on(app: &mut App, hand: &Hand, sheet: &mut Sheet, run: &mut Run, system: bool) {
    let Some(clip) = app.picture_copied(system) else { return app.info("No picture is copied") };
    let corners = bring::place(app, &clip);
    if let Err(why) = sheet.lay(app, hand, "Pasted", &clip, corners, run) {
        app.info(why);
    }
}

fn pressed(ui: &Ui, key: Key) -> bool {
    ui.is_key_pressed_with_repeat(key, false)
}

/// The keys of the page. The arrows move what is in hand only while the
/// picture does not have the ring: then they move the picture.
pub(super) fn keys(cx: &mut Cx<'_, '_>, hand: &mut Hand, sheet: &mut Sheet, bands: &mut Bands, how: &How<'_>, run: &mut Run) {
    const TOOLS: [Key; 13] = [Key::V, Key::M, Key::L, Key::I, Key::B, Key::E, Key::S, Key::G, Key::R, Key::U, Key::D, Key::T, Key::P];
    const FLOW: [Key; 10] = [Key::Key1, Key::Key2, Key::Key3, Key::Key4, Key::Key5, Key::Key6, Key::Key7, Key::Key8, Key::Key9, Key::Key0];
    let ui = cx.ui;
    if !cx.focused || !free(ui) || ui.is_any_item_active() {
        return;
    }
    let io = ui.io();
    let (shift, alt, cmd) = (io.key_shift(), io.key_alt(), io.key_super() || io.key_ctrl());
    if how.off.is_some() || alt {
        return;
    }
    if cmd {
        if pressed(ui, Key::A) && !shift {
            edit(cx.app, |d| d.select(&Select::All, Combine::Replace, 0.0));
        }
        if shift {
            return;
        }
        let system = cx.studio.dialogs;
        if pressed(ui, Key::C) || pressed(ui, Key::X) {
            copy(cx.app, pressed(ui, Key::X), system);
        }
        if pressed(ui, Key::V) {
            put_on(cx.app, hand, sheet, run, system);
        }
        return;
    }
    if sheet.laid_keys(ui, cx.app, run) || bands.keys(ui, cx.app, hand, run) {
        return;
    }
    for (key, by) in [(Key::LeftBracket, -1), (Key::RightBracket, 1)] {
        if hand.hold != Hold::Stripe && ui.is_key_pressed(key) {
            if shift { hand.softer(0.05 * by as f32) } else { hand.wider(by) }
        }
    }
    if hand.hold == Hold::Move {
        let far = if shift { 10.0 } else { 1.0 };
        for (key, along) in [(Key::LeftArrow, [-far, 0.0]), (Key::RightArrow, [far, 0.0]), (Key::UpArrow, [0.0, -far]), (Key::DownArrow, [0.0, far])] {
            if ui.is_key_pressed(key)
                && let Err(why) = shift_layer(cx.app, how, None, along)
            {
                cx.app.info(why);
            }
        }
        run.dragged(true);
    }
    if shift {
        if pressed(ui, Key::L) {
            hand.hold = Hold::Loop;
        } else if pressed(ui, Key::U) {
            hand.hold = Hold::Stripe;
        }
        return;
    }
    if let Some(n) = TOOLS.iter().position(|k| pressed(ui, *k)) {
        let mut all = FACES.iter().copied().flatten();
        hand.hold = all.nth(n).map_or(hand.hold, |f| f.hold);
    }
    if let Some(n) = FLOW.iter().position(|k| pressed(ui, *k)) {
        hand.flow = (n + 1) as f32 / 10.0;
    }
    if pressed(ui, Key::X) {
        hand.swap();
    }
    if pressed(ui, Key::Delete) || pressed(ui, Key::Backspace) {
        clear(cx.app);
    }
    let some = cx.app.pixels.doc.as_ref().is_some_and(|d| d.picture().selection().is_some());
    if some && pressed(ui, Key::Escape) {
        edit(cx.app, Document::deselect);
    }
}

/// The first way to see a picture: over squares when parts of it are clear.
pub(super) fn first_see(app: &App) -> See {
    let clear = app.pixels.alpha() == Alpha::Clear && app.pixels.canvas().is_some_and(|c| c.to_rgba().chunks_exact(4).any(|p| p[3] != 255));
    if clear { See::Squares } else { See::Colour }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_takes_the_tool_the_strip_says_it_does() {
        // `keys` finds a tool by its place in the strip.
        let keys: String = FACES.iter().copied().flatten().map(|f| f.key).collect();
        assert_eq!(keys, "VMLIBESGRUDTP");
    }
}
