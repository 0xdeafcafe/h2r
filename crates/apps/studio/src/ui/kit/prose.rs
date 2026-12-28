//! What a page that tells somebody how is made of: words with names in bold
//! and keys in caps, numbered steps, boxes of notes, names with what they
//! are, tables of keys, and the cards of steps and of things to make.
//!
//! In every text here `*Save*` is a name, in bold, and `` `Cmd+S` `` a key,
//! in a cap of its own as this keyboard writes it. Each part is drawn at the
//! cursor across a width it is given, cuts no word, and leaves the cursor
//! under itself.

use dear_imgui_rs::Ui;

use super::button::{Button, Tone};
use super::card::Shown;
use super::icon::{self, Icon};
use super::start::{self, INSET, Stage};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{end_at, fill, label, line, mid, text, tight, touch};
use crate::theme::{self, Paint};

/// A line of a paragraph, and a key's cap in it.
const LINE: f32 = 16.0;
const CAP: f32 = 16.0;
const CAP_PAD: f32 = 5.0;
const HEADING_SIZE: f32 = 16.0;
const HEADING_LINE: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Face {
    Plain,
    Bold,
    Key,
}

/// A word, or a key, of a text.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Piece {
    face: Face,
    words: String,
    /// There is a space before it. One without stays beside the one before
    /// it: the full stop after a key.
    apart: bool,
}

/// The words of `said`, each in its face.
fn pieces(said: &str) -> Vec<Piece> {
    let said = &*host_shell::words::say(said);
    let mut out: Vec<Piece> = Vec::new();
    let (mut face, mut words, mut apart) = (Face::Plain, String::new(), false);
    let mut take = |face: Face, words: &mut String, apart: &mut bool| {
        if !words.is_empty() {
            out.push(Piece { face, words: std::mem::take(words), apart: std::mem::take(apart) });
        }
    };
    for c in said.chars() {
        match c {
            '*' if face != Face::Key => {
                take(face, &mut words, &mut apart);
                face = if face == Face::Bold { Face::Plain } else { Face::Bold };
            }
            '`' => {
                take(face, &mut words, &mut apart);
                face = if face == Face::Key { Face::Plain } else { Face::Key };
            }
            ' ' if face != Face::Key => {
                take(face, &mut words, &mut apart);
                apart = true;
            }
            c => words.push(c),
        }
    }
    take(face, &mut words, &mut apart);
    for piece in out.iter_mut().filter(|p| p.face == Face::Key) {
        piece.words = host_shell::words::keys(&piece.words);
    }
    out
}

fn piece_width(ui: &Ui, piece: &Piece) -> f32 {
    match piece.face {
        Face::Plain => ui.calc_text_size(&piece.words)[0],
        Face::Bold => {
            let _bold = crate::ui::kit::words::push_bold(ui);
            ui.calc_text_size(&piece.words)[0]
        }
        Face::Key => cap_width(ui, &piece.words),
    }
}

fn cap_width(ui: &Ui, chord: &str) -> f32 {
    let _small = crate::ui::kit::words::push_caption(ui);
    (ui.calc_text_size(chord)[0] + 2.0 * CAP_PAD).ceil().max(CAP + 2.0)
}

/// Where each of `all` goes in lines `width` wide, `between` apart: how far
/// in and on which line. What has no space before it goes with the one
/// before it, so a line never starts with a comma.
fn places(all: &[(f32, bool)], width: f32, between: f32) -> Vec<(f32, usize)> {
    let mut out = Vec::with_capacity(all.len());
    let (mut x, mut row, mut n) = (0.0_f32, 0_usize, 0_usize);
    while n < all.len() {
        let end = (n + 1..all.len()).find(|i| all[*i].1).unwrap_or(all.len());
        let wide: f32 = all[n..end].iter().map(|(w, _)| w).sum();
        if x > 0.0 {
            x += between;
            if x + wide > width {
                (x, row) = (0.0, row + 1);
            }
        }
        for (w, _) in &all[n..end] {
            out.push((x, row));
            x += w;
        }
        n = end;
    }
    out
}

/// A key in its cap, centred down a line `tall` from `y`. How wide it is.
fn cap(ui: &Ui, dl: &Paint, x: f32, y: f32, tall: f32, chord: &str) -> f32 {
    let w = cap_width(ui, chord);
    let top = mid(y, tall, CAP);
    fill(dl, [x, top], [x + w, top + CAP], t::WELL);
    line(dl, [x, top], [x + w, top + CAP], t::BUTTON_LINE);
    let _small = crate::ui::kit::words::push_caption(ui);
    let words_w = ui.calc_text_size(chord)[0];
    text(ui, dl, x + ((w - words_w) * 0.5).floor(), top, CAP, words_w + 1.0, t::TEXT, chord);
    w
}

/// `said` over as many lines as it needs, with its corner at `at`. How tall
/// it is. With no `dl` it is only measured.
fn put(ui: &Ui, dl: Option<&Paint>, at: [f32; 2], width: f32, ink: [f32; 4], said: &str) -> f32 {
    let all = pieces(said);
    if all.is_empty() {
        return 0.0;
    }
    let sizes: Vec<(f32, bool)> = all.iter().map(|p| (piece_width(ui, p), p.apart)).collect();
    let places = places(&sizes, width, ui.calc_text_size(" ")[0]);
    let tall = (places.last().map_or(0, |(_, row)| *row) + 1) as f32 * LINE;
    let Some(dl) = dl else { return tall };
    for (piece, (x, row)) in all.iter().zip(&places) {
        let (x, y) = (at[0] + x, at[1] + *row as f32 * LINE);
        let room = at[0] + width - x + 1.0;
        match piece.face {
            Face::Plain => text(ui, dl, x, y, LINE, room, ink, &piece.words),
            Face::Bold => {
                let _bold = crate::ui::kit::words::push_bold(ui);
                text(ui, dl, x, y, LINE, room, t::TEXT, &piece.words)
            }
            Face::Key => cap(ui, dl, x, y, LINE, &piece.words),
        };
    }
    tall
}

/// The names on a dialog's lead line use the semibold body face.
pub(super) fn lead(ui: &Ui, said: &str, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let h = size::dialog_line_h();
    let pieces = pieces(said);
    let widths = pieces.iter().map(|p| {
        let _bold = (p.face == Face::Bold).then(|| super::words::push_bold(ui));
        (ui.calc_text_size(&p.words)[0], p.apart)
    }).collect::<Vec<_>>();
    let positions = places(&widths, width, ui.calc_text_size(" ")[0]);
    for (piece, &(at, row)) in pieces.iter().zip(&positions) {
        let _bold = (piece.face == Face::Bold).then(|| super::words::push_bold(ui));
        let ink = if piece.face == Face::Bold { t::TEXT } else { t::DIALOG_LABEL };
        text(ui, &theme::paint(), x + at, y + row as f32 * h, h, width - at, ink, &piece.words);
    }
    end_at(ui, [x, y + positions.last().map_or(0, |p| p.1 + 1) as f32 * h]);
}

/// A paragraph.
pub(crate) fn say(ui: &Ui, ink: [f32; 4], said: &str, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let tall = put(ui, Some(&theme::paint()), [x, y], width, ink, said);
    end_at(ui, [x, y + tall]);
}

/// A section heading within an article.
pub(crate) fn head(ui: &Ui, words: &str, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let _heading = super::words::push_title_at(ui, HEADING_SIZE);
    // A key in a heading is written out, as `What Cmd+S keeps`.
    let words: Vec<String> = words.split(' ').map(|w| if w.contains("Cmd+") { host_shell::words::keys(w) } else { w.to_owned() }).collect();
    let lines = super::words::wrap_lines(ui, &words.join(" "), width);
    let dl = theme::paint();
    for (row, words) in lines.iter().enumerate() {
        text(ui, &dl, x, y + row as f32 * HEADING_LINE, HEADING_LINE, width, t::TEXT, words);
    }
    end_at(ui, [x, y + lines.len() as f32 * HEADING_LINE]);
}

/// Step `n` of a list: its number, its name in bold when it has one, and
/// what is done.
pub(crate) fn step(ui: &Ui, n: usize, name: &str, said: &str, width: f32) {
    const LEFT: f32 = start::MARK + INSET;
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    start::mark(ui, &dl, [x, y], n, Stage::Later);
    let mut foot = y;
    if !name.is_empty() {
        let _bold = crate::ui::kit::words::push_bold(ui);
        text(ui, &dl, x + LEFT, y, LINE, width - LEFT, t::TEXT, name);
        foot += LINE;
    }
    let ink = if name.is_empty() { t::TEXT } else { t::LABEL };
    foot += put(ui, Some(&dl), [x + LEFT, foot], width - LEFT, ink, said);
    end_at(ui, [x, foot.max(y + start::MARK)]);
}

/// Notes in a box, a line between each two.
pub(crate) fn notes(ui: &Ui, all: &[&str], width: f32) {
    const PAD: f32 = 5.0;
    let [x, y] = ui.cursor_screen_pos();
    let room = width - 2.0 * INSET;
    let tall: Vec<f32> = all.iter().map(|said| put(ui, None, [0.0; 2], room, t::TEXT, said) + 2.0 * PAD).collect();
    let foot = y + tall.iter().sum::<f32>();
    let dl = theme::paint();
    fill(&dl, [x, y], [x + width, foot], t::PANE);
    line(&dl, [x, y], [x + width, foot], t::LINE);
    let mut top = y;
    for (n, (said, tall)) in all.iter().zip(&tall).enumerate() {
        if n > 0 {
            fill(&dl, [x + 1.0, top], [x + width - 1.0, top + 1.0], t::ROW_LINE);
        }
        put(ui, Some(&dl), [x + INSET, top + PAD], room, t::TEXT, said);
        top += tall;
    }
    end_at(ui, [x, foot]);
}

const NAMES_MIN: f32 = 185.0;
const NAMES_GAP: f32 = 20.0;
const NAMES_ROW_GAP: f32 = 10.0;

/// How many names stand side by side in `width`, including the gaps.
pub(crate) fn names_across(width: f32) -> usize {
    (((width + NAMES_GAP) / (NAMES_MIN + NAMES_GAP)) as usize).clamp(1, 4)
}

/// Names, each with what it is under it, in rows across `width`.
pub(crate) fn names(ui: &Ui, all: &[(&str, &str)], width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let across = names_across(width);
    let w = ((width - (across - 1) as f32 * NAMES_GAP) / across as f32).floor();
    let dl = theme::paint();
    let mut top = y;
    for row in all.chunks(across) {
        let mut tall = 0.0f32;
        for (n, (name, about)) in row.iter().enumerate() {
            let left = x + n as f32 * (w + NAMES_GAP);
            let name = put(ui, Some(&dl), [left, top], w, t::TEXT, &format!("*{name}*"));
            tall = tall.max(name + put(ui, Some(&dl), [left, top + name], w, t::LABEL, about));
        }
        top += tall + NAMES_ROW_GAP;
    }
    end_at(ui, [x, (top - NAMES_ROW_GAP).max(y)]);
}

/// A table of keys: each row the keys that do it, and what they do.
pub(crate) fn keys(ui: &Ui, all: &[(Vec<String>, &str)], width: f32) {
    const PAD: f32 = 5.0;
    const KEYS_MIN: f32 = 128.0;
    let [x, y] = ui.cursor_screen_pos();
    let caps = |keys: &[String]| keys.iter().map(|k| cap_width(ui, k) + space::ICON).sum::<f32>();
    let left = all.iter().map(|(keys, _)| caps(keys)).fold(KEYS_MIN, f32::max).min(width * 0.45);
    let room = (width - left - 3.0 * INSET).max(1.0);
    let rows: Vec<(Vec<(f32, usize)>, f32)> = all
        .iter()
        .map(|(keys, does)| {
            let sizes: Vec<(f32, bool)> = keys.iter().map(|k| (cap_width(ui, k), true)).collect();
            let places = places(&sizes, left, space::ICON);
            let caps = (places.last().map_or(0, |(_, row)| *row) + 1) as f32 * LINE;
            let tall = caps.max(put(ui, None, [0.0; 2], room, t::TEXT, does)) + 2.0 * PAD;
            (places, tall)
        })
        .collect();
    let foot = y + rows.iter().map(|(_, tall)| tall).sum::<f32>();
    let dl = theme::paint();
    fill(&dl, [x, y], [x + width, foot], t::PANE);
    line(&dl, [x, y], [x + width, foot], t::LINE);
    let mut top = y;
    for (n, ((keys, does), (places, tall))) in all.iter().zip(&rows).enumerate() {
        if n > 0 {
            fill(&dl, [x + 1.0, top], [x + width - 1.0, top + 1.0], t::ROW_LINE);
        }
        for (key, (at, row)) in keys.iter().zip(places) {
            cap(ui, &dl, x + INSET + at, top + PAD + *row as f32 * LINE, LINE, key);
        }
        put(ui, Some(&dl), [x + 2.0 * INSET + left, top + PAD], room, t::TEXT, does);
        top += tall;
    }
    end_at(ui, [x, foot]);
}

/// A step of the first ones: a card with a picture, how far it is, what is
/// done and the one button that goes there.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StepCard<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub said: &'a str,
    pub picture: Option<Shown>,
    pub icon: Icon,
    /// The button's words and what it does.
    pub act: (&'a str, &'a str),
    pub off: Option<&'a str>,
}

const GRID_INSET: f32 = space::EDGE;
const CARD_GAP: f32 = space::EDGE;
const STEP_PAD: f32 = space::EDGE;
/// The least a step's card is wide, and how tall its picture is.
const STEP_LEAST: f32 = 168.0;
const STEP_PICTURE: f32 = size::LEVEL_PICTURE;

/// How many cards of steps stand side by side: never three and one.
pub(crate) fn steps_across(width: f32) -> usize {
    let fits = |n: usize| card_width(width, n) >= STEP_LEAST;
    [4, 2].into_iter().find(|n| fits(*n)).unwrap_or(1)
}

fn card_width(width: f32, across: usize) -> f32 {
    ((width - 2.0 * GRID_INSET - (across - 1) as f32 * CARD_GAP) / across as f32).floor().max(1.0)
}

/// The cards of the steps, in rows across `width`. The first that is not
/// done stands out. The one whose button was pressed.
pub(crate) fn step_cards(ui: &Ui, cards: &[StepCard<'_>], done: &[bool], width: f32) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let across = steps_across(width);
    let w = card_width(width, across);
    let room = w - 2.0 * STEP_PAD;
    let said = cards.iter().map(|c| put(ui, None, [0.0; 2], room, t::LABEL, c.said)).fold(0.0, f32::max);
    let head = STEP_PICTURE + space::WORD + start::MARK + space::ICON;
    let act = size::dialog_button_height();
    let tall = head + said + space::WORD + act + STEP_PAD;
    let mut hit = None;
    for (n, card) in cards.iter().enumerate() {
        let at = [x + GRID_INSET + (n % across) as f32 * (w + CARD_GAP), y + GRID_INSET + (n / across) as f32 * (tall + CARD_GAP)];
        let stage = start::stage(done, n);
        let dl = theme::paint();
        fill(&dl, at, [at[0] + w, at[1] + tall], t::PANE);
        start::picture(ui, &dl, at, [w, STEP_PICTURE], card.picture, card.icon);
        line(&dl, at, [at[0] + w, at[1] + tall], if stage == Stage::Next { t::LINK } else { t::LINE });
        let left = at[0] + STEP_PAD;
        let top = at[1] + STEP_PICTURE + space::WORD;
        start::mark(ui, &dl, [left, top], n, stage);
        {
            let _bold = crate::ui::kit::words::push_bold(ui);
            text(ui, &dl, left + start::MARK + space::WORD, top, start::MARK, room - start::MARK - space::WORD, t::TEXT, card.name);
        }
        put(ui, Some(&dl), [left, at[1] + head], room, t::LABEL, card.said);
        let button = Button::new(card.id, card.act.0, card.act.1).off(card.off);
        let next = stage == Stage::Next;
        let foot = at[1] + tall - STEP_PAD;
        ui.set_cursor_screen_pos([left, foot - if next { act } else { mid(0.0, act, size::BUTTON) + size::BUTTON }]);
        if if next { button.tone(Tone::Primary).wide(ui).show(ui) } else { button.tone(Tone::Link).show(ui) } {
            hit = Some(n);
        }
    }
    let rows = cards.len().div_ceil(across) as f32;
    end_at(ui, [x, y + 2.0 * GRID_INSET + rows * tall + (rows - 1.0).max(0.0) * CARD_GAP]);
    hit
}

/// A picture of something, `size` big, or its icon while there is none.
pub(crate) fn plate(ui: &Ui, shown: Option<Shown>, icon: Icon, size: [f32; 2]) {
    let at = ui.cursor_screen_pos();
    start::picture(ui, &theme::paint(), at, size, shown, icon);
    end_at(ui, [at[0], at[1] + size[1]]);
}

/// Something to make: a card that picks it, with its page and a try under
/// it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MakeCard<'a> {
    pub id: &'a str,
    /// Its name, and what comes of it.
    pub tip: Tip<'a>,
    pub said: &'a str,
    pub picture: Option<Shown>,
    pub icon: Icon,
    pub selected: bool,
    /// What a try opens, and why it cannot be tried now.
    pub tries: &'a str,
    pub off: Option<&'a str>,
}

/// What was pressed of a [`MakeCard`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MakeHit {
    Pick(usize),
    Read(usize),
    Try(usize),
}

/// The least a card of something to make is wide.
const MAKE_LEAST: f32 = 132.0;
const MAKE_PAD: f32 = space::ICON;
const MAKE_COPY_PAD: f32 = 2.0;
const MAKE_ROW_GAP: f32 = space::ICON;
const MAKE_DESC: f32 = 50.0;
const MAKE_PICTURE: f32 = 88.0;
const MAKE_LINK_GAP: f32 = 12.0;

/// How many cards of things to make stand side by side: five, three or two,
/// so ten of them never leave one alone for want of a little room.
pub(crate) fn makes_across(width: f32) -> usize {
    let fits = |n: usize| card_width(width, n) >= MAKE_LEAST;
    [5, 3, 2].into_iter().find(|n| fits(*n)).unwrap_or(1)
}

fn make_picture(width: f32) -> [f32; 2] {
    let room = (width - 2.0 * MAKE_PAD).max(1.0);
    [room, (room * 9.0 / 16.0).round().clamp(1.0, MAKE_PICTURE)]
}

/// The cards of what can be made, in rows across `width`. The ids are `{id}`, `{id}-read` and
/// `{id}-try`.
pub(crate) fn make_cards(ui: &Ui, cards: &[MakeCard<'_>], width: f32) -> Option<MakeHit> {
    let [x, y] = ui.cursor_screen_pos();
    let across = makes_across(width);
    let w = card_width(width, across);
    let [picture_w, picture_h] = make_picture(w);
    let room = (picture_w - 2.0 * MAKE_COPY_PAD).max(1.0);
    let name_room = room - size::ICON - space::ICON;
    let bold = |c: &MakeCard<'_>| format!("*{}*", c.tip.name);
    let sizes: Vec<(f32, f32)> = cards.iter().map(|c| {
        let name = put(ui, None, [0.0; 2], name_room, t::TEXT, &bold(c));
        let said = (put(ui, None, [0.0; 2], room, t::LABEL, c.said) + MAKE_COPY_PAD).max(MAKE_DESC);
        (name, said)
    }).collect();
    let words = sizes.iter().map(|(name, said)| name + said).fold(0.0, f32::max);
    let picks = MAKE_PAD + picture_h + MAKE_COPY_PAD + words;
    let links = |words| Button::new("", words, "").tone(Tone::Link).natural(ui);
    let side_by_side = links("Read") + MAKE_LINK_GAP + links("Try it") <= room;
    let actions = if side_by_side { size::button() } else { 2.0 * size::button() };
    let tall = picks + actions + MAKE_PAD;
    let mut hit = None;
    for (n, (card, (name_h, _))) in cards.iter().zip(&sizes).enumerate() {
        let at = [x + GRID_INSET + (n % across) as f32 * (w + CARD_GAP), y + GRID_INSET + (n / across) as f32 * (tall + MAKE_ROW_GAP)];
        ui.set_cursor_screen_pos(at);
        let on = tight(ui, || touch(ui, &label(card.tip.name, card.id), [w, picks], &card.tip));
        let dl = theme::paint();
        let foot = [at[0] + w, at[1] + tall];
        let face = if card.selected { t::SELECTED_CARD } else { on.ease(t::WINDOW, t::POPUP_HOVER, t::BUTTON_PRESS) };
        fill(&dl, at, foot, face);
        if card.selected || on.hovered {
            line(&dl, at, foot, if card.selected { t::LINK } else { t::BUTTON_LINE });
        }
        let picture_at = [at[0] + MAKE_PAD, at[1] + MAKE_PAD];
        start::picture(ui, &dl, picture_at, [picture_w, picture_h], card.picture, card.icon);
        let left = picture_at[0] + MAKE_COPY_PAD;
        let top = picture_at[1] + picture_h + MAKE_COPY_PAD;
        icon::draw(ui, card.icon, [left, mid(top, LINE, size::ICON)]);
        put(ui, Some(&dl), [left + size::ICON + space::ICON, top], name_room, t::TEXT, &bold(card));
        put(ui, Some(&dl), [left, top + name_h + MAKE_COPY_PAD], room, t::LABEL, card.said);
        on.ring(ui, &dl, false);
        if on.clicked {
            hit = Some(MakeHit::Pick(n));
        }
        let read = format!("{}-read", card.id);
        let read = Button::new(&read, "Read", "Opens its page of the guide").key(Bound::Own("Space")).tone(Tone::Link);
        ui.set_cursor_screen_pos([left, at[1] + picks]);
        if read.width(read.natural(ui).min(room)).show(ui) {
            hit = Some(MakeHit::Read(n));
        }
        let try_id = format!("{}-try", card.id);
        let try_at = if side_by_side { [left + read.natural(ui) + MAKE_LINK_GAP, at[1] + picks] } else { [left, at[1] + picks + size::button()] };
        ui.set_cursor_screen_pos(try_at);
        let try_it = Button::new(&try_id, "Try it", card.tries).key(Bound::Own("Enter")).tone(Tone::Link).off(card.off);
        if try_it.width(try_it.natural(ui).min(room)).show(ui) {
            hit = Some(MakeHit::Try(n));
        }
    }
    let rows = cards.len().div_ceil(across) as f32;
    end_at(ui, [x, y + 2.0 * GRID_INSET + rows * tall + (rows - 1.0).max(0.0) * MAKE_ROW_GAP]);
    hit
}

/// One thing of a list with a note at its right: what opens, what is
/// needed. The note goes under the name where both do not fit.
pub(crate) fn thing(ui: &Ui, icon: Icon, name: &str, note: &str, width: f32) {
    const ROW: f32 = size::CHIP;
    let [x, y] = ui.cursor_screen_pos();
    let left = size::ICON + space::WORD;
    let room = width - left;
    let (name_w, note_w) = (ui.calc_text_size(name)[0], ui.calc_text_size(note)[0]);
    let dl = theme::paint();
    icon::draw(ui, icon, [x, mid(y, ROW, size::ICON)]);
    let beside = name_w + 2.0 * space::WORD + note_w <= room;
    let top = mid(y, ROW, LINE);
    let name_h = put(ui, Some(&dl), [x + left, top], room, t::TEXT, name);
    let foot = if note.is_empty() || beside {
        text(ui, &dl, x + width - note_w, top, LINE, note_w, t::DIM, note);
        top + name_h
    } else {
        top + name_h + put(ui, Some(&dl), [x + left, top + name_h], room, t::DIM, note)
    };
    end_at(ui, [x, (foot + (top - y)).max(y + ROW)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_words_names_and_keys() {
        let all = pieces("Press *New from this*, then `[`.");
        let faces: Vec<(Face, &str, bool)> = all.iter().map(|p| (p.face, p.words.as_str(), p.apart)).collect();
        use Face::{Bold, Key, Plain};
        assert_eq!(
            faces,
            [
                (Plain, "Press", false),
                (Bold, "New", true),
                (Bold, "from", true),
                (Bold, "this", true),
                (Plain, ",", false),
                (Plain, "then", true),
                (Key, "[", true),
                (Plain, ".", false),
            ]
        );
        assert!(pieces("").is_empty());
    }

    /// A comma goes to the next line with its word, never alone.
    #[test]
    fn lines_break_only_where_there_is_a_space() {
        let words = [(40.0, false), (30.0, true), (5.0, false), (40.0, true)];
        assert_eq!(places(&words, 200.0, 5.0), [(0.0, 0), (45.0, 0), (75.0, 0), (85.0, 0)]);
        assert_eq!(places(&words, 78.0, 5.0), [(0.0, 0), (0.0, 1), (30.0, 1), (0.0, 2)]);
    }

    #[test]
    fn the_four_steps_stand_in_one_row_two_or_one() {
        assert_eq!([1000.0, 820.0, 600.0, 300.0].map(steps_across), [4, 4, 2, 1]);
        assert_eq!([900.0, 420.0, 150.0].map(names_across), [4, 2, 1]);
        assert_eq!([1200.0, 734.0, 600.0, 320.0, 200.0].map(makes_across), [5, 5, 3, 2, 1]);
    }

    #[test]
    fn make_pictures_match_the_drawn_card_and_shrink_with_it() {
        assert_eq!(make_picture(164.0), [156.0, 88.0]);
        assert_eq!(make_picture(132.0), [124.0, 70.0]);
    }
}
