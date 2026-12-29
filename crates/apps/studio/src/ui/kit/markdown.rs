//! Markdown as the assistant writes it, read and drawn: paragraphs,
//! headings, lists, quotes, tables, code and links
//! (docs/apps/studio/component-kit.md, "What a conversation is made of").
//!
//! A text may still be on its way, so half of one reads as what it is
//! becoming: a code block with no end goes on to the end of the text, and a
//! name in bold is bold from its first letter. Nothing above the last line
//! changes when more comes.

use std::cell::Cell;

use dear_imgui_rs::{FontStackToken, Ui};

use super::button::{Tool, open_web};
use super::icon::Icon;
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{end_at, fill, label, line, text, tight, touch};
use crate::theme::{self, Paint};

/// A line of text, and one of code.
const LINE: f32 = 18.0;
const CODE_LINE: f32 = 18.0;
/// Between two paragraphs, and round the text of a code block.
const GAP: f32 = 7.0;
const PAD: f32 = 6.0;
const INDENT: f32 = 14.0;
/// The deepest list that is still moved in.
const DEEPEST: usize = 4;
/// How many letters at the end of a text that comes are not all there yet.
pub(crate) const TAIL: f32 = 30.0;

/// How a text is set, and how much of it is there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    /// None is the size the page has.
    pub size: Option<f32>,
    pub line: f32,
    /// How many of its letters have come. The last [`TAIL`] of them fade in,
    /// and what is not there yet keeps its room.
    pub come: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self { size: None, line: LINE, come: f32::INFINITY }
    }
}

/// A [`Look`] while a text is drawn, and how many letters were.
struct How {
    look: Look,
    drawn: Cell<f32>,
}

impl How {
    fn new(look: Look) -> Self {
        Self { look, drawn: Cell::new(0.0) }
    }

    /// How much of what is drawn next is there, 0 to 1.
    fn seen(&self) -> f32 {
        ((self.look.come - self.drawn.get()) / TAIL).clamp(0.0, 1.0)
    }

    /// [`Self::seen`] of `words`, which are drawn now.
    fn takes(&self, words: &str) -> f32 {
        let seen = self.seen();
        self.drawn.set(self.drawn.get() + words.chars().count() as f32 + 1.0);
        seen
    }

    fn bold<'ui>(&self, ui: &'ui Ui) -> Option<FontStackToken<'ui>> {
        match (self.look.size, theme::BOLD_FONT.get()) {
            (Some(size), Some(font)) => Some(ui.push_font_with_size(Some(font), size)),
            _ => crate::ui::kit::words::push_bold(ui),
        }
    }
}

/// One part of a text, under the one before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Block {
    Para(String),
    Head(String),
    /// How deep it is, its number or a dot, and what it says.
    Item(usize, String, String),
    Quote(String),
    /// Its language, and the code.
    Code(String, String),
    /// The first row is its head.
    Table(Vec<Vec<String>>),
    Rule,
}

/// The mark of a list's line, and what is after it.
fn item(line: &str) -> Option<(String, &str)> {
    if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|m| line.strip_prefix(m)) {
        return Some(("\u{2022}".to_owned(), rest.trim_start()));
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = line.get(digits..)?;
    let rest = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))?;
    (1..=3).contains(&digits).then(|| (format!("{}.", &line[..digits]), rest.trim_start()))
}

fn cells(line: &str) -> Vec<String> {
    let line = line.trim().trim_start_matches('|');
    line.strip_suffix('|').unwrap_or(line).split('|').map(|c| c.trim().to_owned()).collect()
}

/// `|---|:--:|`: the line under a table's head.
fn under_head(line: &str) -> bool {
    line.contains('-') && line.contains('|') && line.chars().all(|c| "|-: \t".contains(c))
}

/// `said` as its parts, in order.
pub(crate) fn blocks(said: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut lines = said.lines().peekable();
    // An empty line ends a paragraph.
    let mut open = false;
    while let Some(full) = lines.next() {
        let line = full.trim_start();
        if let Some(fence) = ["```", "~~~"].into_iter().find(|f| line.starts_with(f)) {
            let lang = line[3..].trim().to_owned();
            let mut code = String::new();
            for next in lines.by_ref() {
                if next.trim() == fence {
                    break;
                }
                code.push_str(next);
                code.push('\n');
            }
            code.truncate(code.trim_end().len());
            out.push(Block::Code(lang, code));
            open = false;
            continue;
        }
        if line.is_empty() {
            open = false;
            continue;
        }
        let hashes = line.bytes().take_while(|b| *b == b'#').count();
        if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
            out.push(Block::Head(line[hashes..].trim().trim_end_matches('#').trim_end().to_owned()));
            open = false;
            continue;
        }
        if line.len() >= 3 && ["-", "*", "_"].iter().any(|m| line.trim_end().replace(m, "").trim().is_empty()) && !line.contains(' ') {
            out.push(Block::Rule);
            open = false;
            continue;
        }
        if line.contains('|') && lines.peek().is_some_and(|next| under_head(next)) {
            lines.next();
            let mut rows = vec![cells(line)];
            while let Some(row) = lines.next_if(|l| l.contains('|')) {
                rows.push(cells(row));
            }
            out.push(Block::Table(rows));
            open = false;
            continue;
        }
        if let Some(quoted) = line.strip_prefix('>') {
            let quoted = quoted.trim();
            match out.last_mut() {
                Some(Block::Quote(said)) if open => {
                    said.push(' ');
                    said.push_str(quoted);
                }
                _ => out.push(Block::Quote(quoted.to_owned())),
            }
            open = true;
            continue;
        }
        if let Some((mark, rest)) = item(line) {
            let deep = (full.len() - line.len()) / 2;
            out.push(Block::Item(deep.min(DEEPEST), mark, rest.to_owned()));
            open = true;
            continue;
        }
        match out.last_mut() {
            Some(Block::Para(said) | Block::Item(_, _, said) | Block::Quote(said)) if open => {
                said.push(' ');
                said.push_str(line.trim_end());
            }
            _ => out.push(Block::Para(line.trim_end().to_owned())),
        }
        open = true;
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Face {
    Plain,
    Bold,
    Code,
    /// The address it goes to.
    Link(String),
}

/// A word of a line, or a link.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Piece {
    face: Face,
    words: String,
    /// There is a space before it.
    apart: bool,
}

/// An address a link may open: a page, never a file or a program.
fn page(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// What is taken apart into [`Piece`]s, and what was so far.
#[derive(Default)]
struct Reader {
    out: Vec<Piece>,
    words: String,
    bold: bool,
    apart: bool,
}

impl Reader {
    fn push(&mut self, face: Face, words: String) {
        if !words.is_empty() {
            self.out.push(Piece { face, words, apart: std::mem::take(&mut self.apart) });
        }
    }

    fn end_word(&mut self) {
        let words = std::mem::take(&mut self.words);
        self.push(if self.bold { Face::Bold } else { Face::Plain }, words);
    }
}

/// The words of a line, each in its face.
fn pieces(said: &str) -> Vec<Piece> {
    let mut r = Reader::default();
    let mut rest = said;
    let mut before = ' ';
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        let next = after.chars().next().unwrap_or(' ');
        let mut took = c.len_utf8();
        match c {
            ' ' | '\n' | '\t' => {
                r.end_word();
                r.apart = true;
            }
            '\\' if "*_`[]#|".contains(next) => {
                r.words.push(next);
                took += next.len_utf8();
            }
            '`' => {
                r.end_word();
                let marks = rest.bytes().take_while(|b| *b == b'`').count();
                let inside = &rest[marks..];
                let end = inside.find(&rest[..marks]).unwrap_or(inside.len());
                for (n, word) in inside[..end].split_whitespace().enumerate() {
                    r.apart |= n > 0;
                    r.push(Face::Code, word.to_owned());
                }
                took = (marks + end + marks).min(rest.len());
            }
            '*' if rest.starts_with("**") && (r.bold || !rest[2..].starts_with([' ', '*']) && rest.len() > 2) => {
                r.end_word();
                r.bold = !r.bold;
                took = 2;
            }
            // One star or line is a stress: it is said, not drawn.
            '*' | '_' if !before.is_alphanumeric() && next.is_alphanumeric() && closes(after, c) => {}
            '*' | '_' if !before.is_whitespace() && !next.is_alphanumeric() && opened(said, rest, c) => {}
            '[' => match linked(rest) {
                Some((words, url, len)) => {
                    r.end_word();
                    r.push(Face::Link(url), words);
                    took = len;
                }
                None => r.words.push(c),
            },
            'h' if !before.is_alphanumeric() && page(rest) => {
                r.end_word();
                let end = rest.find(|c: char| c.is_whitespace() || "<>\"'`".contains(c)).unwrap_or(rest.len());
                let mut url = rest[..end].trim_end_matches(['.', ',', ';', ':', '*', '_', '!', '?']);
                if !url.contains('(') {
                    url = url.trim_end_matches(')');
                }
                r.push(Face::Link(url.to_owned()), url.to_owned());
                took = url.len();
            }
            c => r.words.push(c),
        }
        before = rest[..took].chars().last().unwrap_or(' ');
        rest = &rest[took..];
    }
    r.end_word();
    r.out
}

/// A stress that `mark` begins ends further on in `after`.
fn closes(after: &str, mark: char) -> bool {
    let mut was = ' ';
    let mut all = after.chars().peekable();
    while let Some(c) = all.next() {
        if c == mark && !was.is_whitespace() && all.peek().is_none_or(|n| !n.is_alphanumeric()) {
            return true;
        }
        was = c;
    }
    false
}

/// The `mark` that `rest` of `said` starts with ends a stress.
fn opened(said: &str, rest: &str, mark: char) -> bool {
    let head = &said[..said.len() - rest.len()];
    let mut was = ' ';
    let mut open = false;
    for (at, c) in head.char_indices() {
        let next = head[at + c.len_utf8()..].chars().next();
        if c == mark && !open && !was.is_alphanumeric() && next.is_some_and(char::is_alphanumeric) {
            open = true;
        } else if c == mark && open && !next.is_some_and(char::is_alphanumeric) {
            open = false;
        }
        was = c;
    }
    open
}

/// `[words](address)` at the start of `rest`: its two parts and its length.
fn linked(rest: &str) -> Option<(String, String, usize)> {
    let (words, tail) = rest[1..].split_once("](")?;
    let (url, _) = tail.split_once(')')?;
    (page(url) && !words.is_empty() && !words.contains(['[', '\n'])).then(|| {
        let words: String = words.chars().filter(|c| !"*`".contains(*c)).collect();
        (words, url.to_owned(), rest.len() - tail.len() + url.len() + 1)
    })
}

fn width_of(ui: &Ui, how: &How, face: &Face, words: &str) -> f32 {
    let _font = match face {
        Face::Bold => how.bold(ui),
        Face::Code => crate::ui::kit::words::push_code(ui),
        Face::Plain | Face::Link(_) => None,
    };
    crate::ui::kit::words::wide(ui, words)
}

/// The start of `words` that is at most `room` wide, one letter at least.
fn fits(ui: &Ui, how: &How, face: &Face, words: &str, room: f32) -> usize {
    let mut end = 0;
    for (at, c) in words.char_indices() {
        let next = at + c.len_utf8();
        if end > 0 && width_of(ui, how, face, &words[..next]) > room {
            break;
        }
        end = next;
    }
    end
}

/// Words wider than a line are cut where the line ends: a path, an address.
fn broken(ui: &Ui, how: &How, all: Vec<Piece>, width: f32) -> Vec<(Piece, f32)> {
    let mut out = Vec::with_capacity(all.len());
    for mut piece in all {
        loop {
            let wide = width_of(ui, how, &piece.face, &piece.words);
            if wide <= width {
                out.push((piece, wide));
                break;
            }
            let at = fits(ui, how, &piece.face, &piece.words, width);
            let rest = piece.words.split_off(at);
            let face = piece.face.clone();
            let wide = width_of(ui, how, &face, &piece.words);
            out.push((piece, wide));
            if rest.is_empty() {
                break;
            }
            // It goes on on the next line, as if there were a space.
            piece = Piece { face, words: rest, apart: true };
        }
    }
    out
}

/// `said` over as many lines as it needs, with its corner at `at`. How tall
/// it is. With no `dl` it is only measured.
#[allow(clippy::too_many_arguments)]
fn put(ui: &Ui, how: &How, dl: Option<&Paint>, id: &str, at: [f32; 2], width: f32, ink: [f32; 4], said: &str, bold: bool) -> f32 {
    let mut all = pieces(said);
    if bold {
        all.iter_mut().filter(|p| p.face == Face::Plain).for_each(|p| p.face = Face::Bold);
    }
    let all = broken(ui, how, all, width.max(1.0));
    let between = crate::ui::kit::words::wide(ui, " ");
    let (mut x, mut row, mut n) = (0.0_f32, 0_usize, 0_usize);
    while n < all.len() {
        // What has no space before it stays with what it follows.
        let end = (n + 1..all.len()).find(|i| all[*i].0.apart).unwrap_or(all.len());
        let wide: f32 = all[n..end].iter().map(|(_, w)| w).sum();
        if x > 0.0 {
            x += between;
            if x + wide > width {
                (x, row) = (0.0, row + 1);
            }
        }
        for (nth, (piece, w)) in all[n..end].iter().enumerate() {
            if x > 0.0 && x + w > width {
                (x, row) = (0.0, row + 1);
            }
            if let Some(dl) = dl {
                draw(ui, how, dl, &format!("{id}-{}", n + nth), [at[0] + x, at[1] + row as f32 * how.look.line], *w, ink, piece);
            }
            x += w;
        }
        n = end;
    }
    if all.is_empty() { 0.0 } else { (row + 1) as f32 * how.look.line }
}

#[allow(clippy::too_many_arguments)]
fn draw(ui: &Ui, how: &How, dl: &Paint, id: &str, [x, y]: [f32; 2], w: f32, ink: [f32; 4], piece: &Piece) {
    let words = &piece.words;
    let seen = how.takes(words);
    if seen <= 0.0 {
        return;
    }
    let tall = how.look.line;
    let faded = |colour| theme::faded(colour, seen);
    match &piece.face {
        Face::Plain => _ = text(ui, dl, x, y, tall, w + 1.0, faded(ink), words),
        Face::Bold => {
            let _bold = how.bold(ui);
            text(ui, dl, x, y, tall, w + 1.0, faded(t::TEXT), words);
        }
        Face::Code => {
            fill(dl, [x - 1.0, y + 1.0], [x + w + 1.0, y + tall - 1.0], faded(t::WELL));
            let _code = crate::ui::kit::words::push_code(ui);
            text(ui, dl, x, y, tall, w + 1.0, faded(t::LABEL), words);
        }
        Face::Link(url) => {
            ui.set_cursor_screen_pos([x, y]);
            let on = tight(ui, || touch(ui, &label(words, id), [w, tall], &Tip::new("Open in the browser", url)));
            text(ui, dl, x, y, tall, w + 1.0, faded(t::LINK), words);
            if on.hovered {
                fill(dl, [x, y + tall - 2.0], [x + w, y + tall - 1.0], t::LINK);
            }
            on.ring(ui, dl, false);
            if on.clicked {
                open_web(ui, url);
            }
        }
    }
}

/// How much of `line` stands on one line of a code block.
fn code_rows(line: &str, across: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some((at, _)) = rest.char_indices().nth(across.max(1)) {
        out.push(&rest[..at]);
        rest = &rest[at..];
    }
    out.push(rest);
    out
}

/// A block of code in its well, with what copies it. How tall it is, and
/// whether that was pressed.
fn coded(ui: &Ui, dl: Option<&Paint>, id: &str, [x, y]: [f32; 2], width: f32, lang: &str, said: &str) -> (f32, bool) {
    let letter = {
        let _code = crate::ui::kit::words::push_code(ui);
        ui.calc_text_size("M")[0].max(1.0)
    };
    let across = ((width - 2.0 * PAD) / letter) as usize;
    let rows: Vec<String> = said.lines().flat_map(|l| code_rows(&l.replace('\t', "    "), across).into_iter().map(str::to_owned).collect::<Vec<_>>()).collect();
    let tall = size::ROW + rows.len().max(1) as f32 * CODE_LINE + PAD;
    let Some(dl) = dl else { return (tall, false) };
    fill(dl, [x, y], [x + width, y + tall], t::WELL);
    line(dl, [x, y], [x + width, y + tall], t::LINE);
    let word = if lang.is_empty() { "Code" } else { lang };
    text(ui, dl, x + PAD, y, size::ROW, width - size::ROW - 2.0 * PAD, t::DIM, word);
    ui.set_cursor_screen_pos([x + width - size::ROW - 1.0, y + 1.0]);
    let pressed = Tool::new(id, Icon::Copy, "Copy the code", "Puts it on the clipboard").side(size::ROW).show(ui);
    let _code = crate::ui::kit::words::push_code(ui);
    for (n, row) in rows.iter().enumerate() {
        text(ui, dl, x + PAD, y + size::ROW + n as f32 * CODE_LINE, CODE_LINE, width - 2.0 * PAD + 1.0, t::LABEL, row);
    }
    (tall, pressed)
}

/// A table with its columns as wide as they need, or as wide as there is
/// room for.
fn table(ui: &Ui, how: &How, dl: Option<&Paint>, id: &str, [x, y]: [f32; 2], width: f32, rows: &[Vec<String>]) -> f32 {
    let count = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
    let wants: Vec<f32> = (0..count)
        .map(|c| rows.iter().filter_map(|r| r.get(c)).map(|cell| ui.calc_text_size(cell)[0]).fold(24.0, f32::max) + 2.0 * PAD)
        .collect();
    let all: f32 = wants.iter().sum();
    let wide: Vec<f32> = wants.iter().map(|w| if all > width { (w / all * width).floor() } else { *w }).collect();
    let mut top = y;
    for (n, row) in rows.iter().enumerate() {
        let mut tall = how.look.line;
        for pass in [None, dl] {
            let mut left = x;
            if let (Some(dl), 0) = (pass, n) {
                fill(dl, [x, top], [x + wide.iter().sum::<f32>(), top + tall + PAD], t::WELL);
            }
            for (c, cell) in row.iter().enumerate() {
                let room = (wide[c] - 2.0 * PAD).max(1.0);
                let id = format!("{id}-{n}-{c}");
                tall = tall.max(put(ui, how, pass, &id, [left + PAD, top + PAD * 0.5], room, t::TEXT, cell, n == 0));
                left += wide[c];
            }
        }
        top += tall + PAD;
        if let Some(dl) = dl {
            fill(dl, [x, top - 1.0], [x + wide.iter().sum::<f32>(), top], t::ROW_LINE);
        }
    }
    top - y
}

fn parts(ui: &Ui, how: &How, dl: Option<&Paint>, id: &str, [x, y]: [f32; 2], width: f32, said: &str) -> (f32, Option<String>) {
    let mut copied = None;
    let mut top = y;
    let mut was_item = false;
    for (n, block) in blocks(said).iter().enumerate() {
        let id = format!("{id}-{n}");
        let is_item = matches!(block, Block::Item(..));
        if n > 0 {
            top += if is_item && was_item { GAP * 0.4 } else { GAP };
        }
        was_item = is_item;
        top += match block {
            Block::Para(said) => put(ui, how, dl, &id, [x, top], width, t::TEXT, said, false),
            Block::Head(said) => put(ui, how, dl, &id, [x, top], width, t::TEXT, said, true),
            Block::Quote(said) => {
                let tall = put(ui, how, dl, &id, [x + INDENT, top], width - INDENT, t::DIM, said, false);
                if let Some(dl) = dl {
                    fill(dl, [x + 3.0, top], [x + 5.0, top + tall], t::LINE);
                }
                tall
            }
            Block::Item(deep, mark, said) => {
                let left = x + *deep as f32 * INDENT;
                let mark_w = ui.calc_text_size(mark)[0].ceil();
                let inner = left + (mark_w + space::ICON).max(INDENT);
                if let Some(dl) = dl {
                    text(ui, dl, left, top, how.look.line, mark_w + 1.0, theme::faded(t::DIM, how.seen()), mark);
                }
                put(ui, how, dl, &id, [inner, top], x + width - inner, t::TEXT, said, false).max(how.look.line)
            }
            Block::Code(lang, said) => {
                // A block of code is there whole, once its first letter is.
                let there = dl.filter(|_| how.takes(said) > 0.0);
                let (tall, pressed) = coded(ui, there, &id, [x, top], width, lang, said);
                if pressed {
                    copied = Some(said.clone());
                }
                tall
            }
            Block::Table(rows) => table(ui, how, dl, &id, [x, top], width, rows),
            Block::Rule => {
                if let Some(dl) = dl {
                    fill(dl, [x, top], [x + width, top + 1.0], t::LINE);
                }
                1.0
            }
        };
    }
    (top - y, copied)
}

/// `said` across `width` at the cursor, which is left under it. The code
/// whose copy button was pressed.
pub(crate) fn show(ui: &Ui, id: &str, said: &str, width: f32) -> Option<String> {
    show_as(ui, Look::default(), id, said, width)
}

/// [`show`], set and come in as `look` says.
pub(crate) fn show_as(ui: &Ui, look: Look, id: &str, said: &str, width: f32) -> Option<String> {
    let _size = look.size.map(|size| ui.push_font_with_size(None, size));
    let at = ui.cursor_screen_pos();
    let (tall, copied) = parts(ui, &How::new(look), Some(&theme::paint()), id, at, width, said);
    end_at(ui, [at[0], at[1] + tall]);
    copied
}

/// `said` as code across `width`, `lang` over it. Whether its copy button was
/// pressed.
pub(crate) fn code(ui: &Ui, id: &str, lang: &str, said: &str, width: f32) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let (tall, pressed) = coded(ui, Some(&theme::paint()), id, [x, y], width, lang, said);
    end_at(ui, [x, y + tall]);
    pressed
}

/// Words as they were typed, line by line, in `ink`. How tall they are; with
/// no `at` they are only measured.
pub(crate) fn typed(ui: &Ui, id: &str, at: Option<[f32; 2]>, said: &str, width: f32, ink: [f32; 4]) -> f32 {
    let dl = theme::paint();
    let how = &How::new(Look::default());
    let mut tall = 0.0;
    for (n, line) in said.trim_end().lines().enumerate() {
        // Nothing in it is a mark, so none is read as one.
        let plain: Vec<Piece> = line.split_whitespace().map(|w| Piece { face: Face::Plain, words: w.to_owned(), apart: true }).collect();
        let (mut x, mut row) = (0.0_f32, 0_usize);
        let between = crate::ui::kit::words::wide(ui, " ");
        for (nth, (piece, w)) in broken(ui, how, plain, width.max(1.0)).iter().enumerate() {
            if x > 0.0 && x + between + w > width {
                (x, row) = (0.0, row + 1);
            } else if x > 0.0 {
                x += between;
            }
            if let Some(at) = at {
                draw(ui, how, &dl, &format!("{id}-{n}-{nth}"), [at[0] + x, at[1] + tall + row as f32 * LINE], *w, ink, piece);
            }
            x += w;
        }
        tall += (row + 1) as f32 * LINE;
    }
    tall
}

/// How wide [`typed`] needs to be to keep each line of `said` on one line.
pub(crate) fn typed_width(ui: &Ui, said: &str) -> f32 {
    let between = crate::ui::kit::words::wide(ui, " ");
    let one = |line: &str| {
        let words: Vec<f32> = line.split_whitespace().map(|w| crate::ui::kit::words::wide(ui, w)).collect();
        words.iter().sum::<f32>() + between * words.len().saturating_sub(1) as f32
    };
    said.trim_end().lines().map(one).fold(0.0, f32::max).ceil() + 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn faces(said: &str) -> Vec<(Face, String, bool)> {
        pieces(said).into_iter().map(|p| (p.face, p.words, p.apart)).collect()
    }

    #[test]
    fn a_text_is_its_parts() {
        let said = "## The bridge\nTwo squads\nstand there.\n\n- one\n  - *inside*\n2. two\n   goes on\n\n> said\n> before\n\n| a | b |\n|---|:-:|\n| 1 | 2 |\n\n---\n```rust\nfn a() {}\n\nlet b;\n```\nend";
        assert_eq!(
            blocks(said),
            [
                Block::Head("The bridge".into()),
                Block::Para("Two squads stand there.".into()),
                Block::Item(0, "\u{2022}".into(), "one".into()),
                Block::Item(1, "\u{2022}".into(), "*inside*".into()),
                Block::Item(0, "2.".into(), "two goes on".into()),
                Block::Quote("said before".into()),
                Block::Table(vec![vec!["a".into(), "b".into()], vec!["1".into(), "2".into()]]),
                Block::Rule,
                Block::Code("rust".into(), "fn a() {}\n\nlet b;".into()),
                Block::Para("end".into()),
            ]
        );
    }

    /// What came already reads the same when more comes.
    #[test]
    fn half_a_text_reads_as_what_it_is_becoming() {
        assert_eq!(blocks("so:\n```\nlet a"), [Block::Para("so:".into()), Block::Code(String::new(), "let a".into())]);
        assert_eq!(faces("a **bold na"), [(Face::Plain, "a".into(), false), (Face::Bold, "bold".into(), true), (Face::Bold, "na".into(), true)]);
        assert_eq!(faces("see `tags.li"), [(Face::Plain, "see".into(), false), (Face::Code, "tags.li".into(), true)]);
        let whole = "First.\n\nSecond **one**.\n\n- a\n- b `c`\n";
        let all = blocks(whole);
        for (at, _) in whole.char_indices() {
            let so_far = blocks(&whole[..at]);
            let kept = so_far.len().saturating_sub(1);
            assert_eq!(so_far[..kept], all[..kept], "{at}");
        }
    }

    #[test]
    fn marks_are_read_and_names_with_lines_in_them_are_not() {
        assert_eq!(faces("*soft* word"), [(Face::Plain, "soft".into(), false), (Face::Plain, "word".into(), true)]);
        assert_eq!(faces("2 * 3 ** 4"), ["2", "*", "3", "**", "4"].iter().enumerate().map(|(n, w)| (Face::Plain, (*w).to_owned(), n > 0)).collect::<Vec<_>>());
        assert_eq!(faces("objects\\weapons\\battle_rifle"), [(Face::Plain, "objects\\weapons\\battle_rifle".into(), false)]);
        assert_eq!(faces("**Done**."), [(Face::Bold, "Done".into(), false), (Face::Plain, ".".into(), false)]);
    }

    #[test]
    fn a_link_opens_a_page_and_nothing_else() {
        let link = |words: &str, url: &str| (Face::Link(url.to_owned()), words.to_owned(), false);
        assert_eq!(faces("[the page](https://a.b/c_d)"), [link("the page", "https://a.b/c_d")]);
        assert_eq!(faces("https://a.b/c)."), [link("https://a.b/c", "https://a.b/c"), (Face::Plain, ").".into(), false)]);
        for other in ["[run](file:///bin/sh)", "[x](javascript:1)", "[x](/etc/passwd)"] {
            assert!(faces(other).iter().all(|(f, ..)| *f == Face::Plain), "{other}");
        }
    }

    #[test]
    fn long_code_goes_on_on_the_next_line() {
        assert_eq!(code_rows("abcdefg", 3), ["abc", "def", "g"]);
        assert_eq!(code_rows("", 3), [""]);
        assert_eq!(code_rows("\u{e9}\u{e9}\u{e9}", 2), ["\u{e9}\u{e9}", "\u{e9}"]);
    }
}
