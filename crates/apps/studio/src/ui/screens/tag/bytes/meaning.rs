//! The Bytes pane: which field the bytes picked are, what they read as,
//! what is in their place in the disc's tag, a kept point or another tag,
//! and what the colours are. A reading typed over writes the bytes.

use dear_imgui_rs::Ui;
use map::TagId;
use serde_json::Value;
use tags::registry::{Field, Kind};

use super::{Bytes, at, colour};
use crate::app::byte_map::{self, Reading};
use crate::app::field_addr::FieldPath;
use crate::app::frame::plural;
use crate::app::tag_doc::{TagDoc, TagEntry};
use crate::app::{Action, App, TagAction, tag_api, tag_tree};
use crate::fields::row::is_angle;
use crate::theme;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Change, Combo, TextField};
use crate::ui::kit::form::{self, Property, RowHit};
use crate::ui::kit::hex;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll, text};
use crate::ui::shell::Cx;

/// The most bytes shown, and typed, as hex.
const HEX: u32 = 32;
/// The most shown of the bytes compared with.
const THERE: usize = 8;
/// Data and resources listed at most.
const LISTED: usize = 200;

/// What the bytes are set beside.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Against {
    #[default]
    Disc,
    Saved,
    /// A kept point, by its name.
    Kept(String),
    Tag(TagId),
}

/// A row that is typed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    At,
    Hex,
    As(Reading),
}

/// What is being typed, and the bytes it is for: a press on other bytes
/// ends it, and it is theirs still.
struct Typing {
    what: What,
    at: u32,
    len: u32,
    was: String,
    text: String,
    /// It has the keyboard this frame.
    live: bool,
}

/// The pane's own state.
#[derive(Default)]
pub(super) struct Side {
    shut: [bool; 3],
    listed: bool,
    typing: Option<Typing>,
    against: Against,
    /// The runs that differ from what it is set beside, and of what.
    differs: Option<((TagId, u64, Against), Vec<(u32, u32)>)>,
    /// The other tags of the class, by name, and the tag they are for.
    others: Option<(TagId, usize, Vec<(String, TagId)>)>,
}

impl Side {
    /// The same pane for another tag.
    pub(super) fn of_another(self) -> Self {
        let against = match self.against {
            Against::Saved => Against::Saved,
            _ => Against::Disc,
        };
        Self { shut: self.shut, listed: self.listed, against, ..Self::default() }
    }
}

/// How the bytes of field `f` read, `len` of them picked: each reading,
/// its name and what it says.
fn readings(f: Option<&Field>, len: u32) -> Vec<(Reading, &'static str, &'static str)> {
    let kind = f.map(|f| &f.kind);
    let mut out = Vec::new();
    match kind {
        Some(Kind::StringId) if len == 4 => out.push((Reading::StringId, "Name", "One of the level's names")),
        Some(Kind::TagRef { .. }) if len == 8 => out.push((Reading::TagRef, "Tag", "The tag it names, as class:path, or none")),
        Some(Kind::Datum { .. }) if len == 4 => out.push((Reading::TagId, "Tag", "The tag it names")),
        _ => {}
    }
    if f.is_some_and(is_angle) && len >= 4 {
        out.push((Reading::Angle, "Degrees", "The angle, which the tag keeps in radians"));
    }
    if len >= 4 {
        out.push((Reading::F32, "Number", "Four bytes as a number with a fraction"));
    }
    let signed = !matches!(kind, Some(Kind::Int { signed: false, .. } | Kind::Enum { .. } | Kind::Flags { .. }));
    let wide = match kind {
        Some(Kind::Int { bytes, .. }) => u32::from(*bytes).min(len),
        _ => len,
    };
    let whole = match (wide, signed) {
        (1, true) => Reading::I8,
        (1, false) => Reading::U8,
        (2 | 3, true) => Reading::I16,
        (2 | 3, false) => Reading::U16,
        (_, true) => Reading::I32,
        (_, false) => Reading::U32,
    };
    out.push((whole, "Whole number", "The bytes as a number with no fraction, the first byte the smallest"));
    out
}

/// `bytes` read as `r`, as its row shows it and takes it.
fn shown(doc: &TagDoc, r: Reading, bytes: &[u8]) -> Option<String> {
    let words = byte_map::read_in(doc, r, bytes, false)?;
    Some(match r {
        Reading::StringId => words.trim_matches('"').to_owned(),
        // Its number, then the tag's name when it has one.
        Reading::TagId => words.split_once(' ').map_or_else(|| words.clone(), |(_, name)| name.to_owned()),
        _ => words,
    })
}

/// Where a reading `wide` bytes wide starts, of `len` bytes from `lo` with
/// the caret in them: the number of a row of numbers that the caret is in.
fn part(lo: u32, len: u32, caret: u32, wide: u32) -> u32 {
    if wide == 0 || len < wide {
        return lo;
    }
    lo + (caret.saturating_sub(lo) / wide).min(len / wide - 1) * wide
}

/// The bytes at `from` of what `b` is set beside.
fn there(app: &App, b: &Bytes, id: TagId, from: u32, len: u32) -> Option<Vec<u8>> {
    let doc = app.shown_tags();
    let address = b.map.base + from;
    match &b.side.against {
        Against::Disc => doc.read_disc(id, address, len),
        Against::Saved => doc.read_source(id, address, len).map(<[u8]>::to_vec),
        #[cfg(feature = "native")]
        Against::Kept(name) => app.checkpoint_bytes(id, name, address, len),
        // No point of a tag is kept in the browser.
        #[cfg(not(feature = "native"))]
        Against::Kept(_) => None,
        Against::Tag(other) => {
            let t = doc.tag(*other).filter(|t| from.checked_add(len).is_some_and(|end| end <= t.size))?;
            doc.read(*other, t.address + from, len)
        }
    }
}

/// The other tags of `t`'s class by their own names, or by path where two
/// have one name.
fn others(doc: &TagDoc, t: &TagEntry) -> Vec<(String, TagId)> {
    let all: Vec<&TagEntry> = doc.tags().iter().filter(|o| o.group == t.group && o.id != t.id).collect();
    let mut times = std::collections::HashMap::<&str, usize>::new();
    for o in &all {
        *times.entry(tag_tree::leaf(&o.name)).or_default() += 1;
    }
    let name = |o: &TagEntry| match tag_tree::leaf(&o.name) {
        leaf if times[leaf] == 1 => leaf.to_owned(),
        _ => o.name.clone(),
    };
    let mut out: Vec<(String, TagId)> = all.iter().map(|o| (name(o), o.id)).collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// A row of the pane.
struct Line<'a> {
    what: What,
    name: &'a str,
    does: &'a str,
    shown: &'a str,
    code: bool,
    change: Change,
    off: Option<&'a str>,
}

/// Draw `line` for the `len` bytes at `at`. What was typed in another row
/// goes to `done`.
fn row(ui: &Ui, typing: &mut Option<Typing>, done: &mut Vec<Typing>, (at, len): (u32, u32), line: &Line<'_>) -> RowHit {
    let id = match line.what {
        What::At => "tag-bytes-at".to_owned(),
        What::Hex => "tag-bytes-hex".to_owned(),
        What::As(r) => format!("tag-bytes-{}", r.id()),
    };
    let tip = Tip::new(line.name, line.does);
    let property = Property { id: &id, tip, change: line.change, value: line.shown, off: line.off, ..Property::default() };
    let new = |text: String, live| Typing { what: line.what, at, len, was: line.shown.to_owned(), text, live };
    let hit = property.show(ui, |w, _| {
        let _code = line.code.then(|| theme::push_code(ui));
        let mine = typing.as_ref().is_some_and(|t| t.what == line.what);
        let mut words = typing.as_ref().filter(|_| mine).map_or_else(|| line.shown.to_owned(), |t| t.text.clone());
        TextField::new(&id, tip, "", w).change(line.change).off(line.off).show(ui, &mut words);
        let live = ui.is_item_active();
        match typing {
            // Escape puts back what was there, in the frame it leaves the box.
            Some(t) if mine => (t.text, t.live) = (words, live),
            _ if live => done.extend(typing.replace(new(words, true))),
            _ => {}
        }
    });
    if let Some(text) = &hit.copied {
        done.push(new(text.clone(), false));
    }
    hit
}

/// Words that are not typed in, in a row's place for a field.
fn words(ui: &Ui, w: f32, shown: &str) {
    let [x, y] = ui.cursor_screen_pos();
    text(ui, &theme::paint(), x, y, size::FIELD, w, t::TEXT, shown);
    end_at(ui, [x + w, y + size::FIELD]);
}

/// The band `n` of the pane. Whether what is under it shows.
fn band(ui: &Ui, shut: &mut [bool; 3], n: usize, id: &str, name: &str, note: &str) -> bool {
    let mut open = !shut[n];
    form::band(ui, id, name, note, &mut open);
    shut[n] = !open;
    open
}

/// The pane, of the tag `tag`.
pub(in crate::ui::screens::tag) fn draw(cx: &mut Cx<'_, '_>, b: &mut Bytes, tag: &TagEntry) {
    let ui = cx.ui;
    if b.map.size == 0 {
        feedback::empty(ui, "tag-bytes-side-none", Icon::Bytes, "This tag has no bytes here", "", None, cx.room);
        return;
    }
    let (app, actions) = (&*cx.app, &mut *cx.actions);
    let mut done = Vec::new();
    scroll(ui, "##tag-bytes-side", cx.room, || {
        head(ui, app, b, tag.id, &mut done, actions);
        reads(ui, app.shown_tags(), b, tag.id, &mut done, actions);
        compare(ui, app, b, tag, actions);
        if band(ui, &mut b.side.shut, 2, "tag-bytes-colours", "Colours", "") {
            hex::colours(ui, &b.tones.iter().map(|tone| colour(*tone)).collect::<Vec<_>>());
        }
        form::band(ui, "tag-bytes-listed", "Data and resources", "", &mut b.side.listed);
        if b.side.listed {
            resources(ui, app.shown_tags(), b, tag.id);
        }
    });
    done.extend(b.side.typing.take_if(|t| !std::mem::take(&mut t.live)));
    for typed in done {
        finish(app.shown_tags(), b, tag.id, typed, actions);
    }
}

/// Which field it is, where, how long, and the way to what it points at.
fn head(ui: &Ui, app: &App, b: &mut Bytes, id: TagId, done: &mut Vec<Typing>, actions: &mut Vec<Action>) {
    let doc = app.shown_tags();
    let (lo, len) = (b.caret.span().0, b.caret.len());
    let node = b.current().map(|i| &b.map.nodes[i]);
    let name = b.current().map_or_else(|| "None".to_owned(), |i| b.map.words(doc, id, i));
    let path = node.map_or("", |n| n.path.as_str());
    let kind = node.and_then(|n| n.field()).map(|f| f.kind.clone());
    let changed = b.changed();
    let property = Property {
        id: "tag-bytes-field",
        tip: Tip::new("Field", "The field these bytes are").note(path),
        change: if changed { Change::Everywhere } else { Change::None },
        value: path,
        off: b.refusal(doc, id, lo, len).filter(|_| changed),
        ..Property::default()
    };
    let hit = property.show(ui, |w, _| words(ui, w, &name));
    let place = at(lo);
    let does = "Goes to a place in the tag: 0x40, or +10 from here, in hex";
    let line = Line { what: What::At, name: "At", does, shown: &place, code: false, change: Change::None, off: None };
    row(ui, &mut b.side.typing, done, (lo, len), &line);
    let long = plural(len as usize, "byte", "bytes");
    Property { id: "tag-bytes-length", tip: Tip::new("Length", "How many bytes are picked"), value: &long, ..Property::default() }.show(ui, |w, _| words(ui, w, &long));

    let count = node.map_or(0, |n| n.count);
    let to = match (&kind, b.holds()) {
        (Some(Kind::Data), Some(_)) => Some((format!("Go to its {count} bytes"), "Goes to where the data starts")),
        (_, Some(_)) => Some((format!("Go to its {}", plural(count as usize, "entry", "entries")), "Goes to where the list's entries start")),
        _ => b.names(doc, id).and_then(|t| doc.tag(t)).map(|t| (format!("Open {}", tag_tree::leaf(&t.name)), "Opens the tag it names")),
    };
    if let Some((words, does)) = to {
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + size::LABEL_W + space::TAB, y + space::ICON]);
        let pressed = Button::new("tag-bytes-go", &words, does).tone(Tone::Link).show(ui);
        end_at(ui, [x, y + size::BUTTON + 2.0 * space::ICON]);
        if pressed {
            b.follow(app, id, actions);
        }
    }
    if hit.reset {
        b.put_back(doc, id, actions);
    }
}

/// What the bytes read as, each reading typed over to write it.
fn reads(ui: &Ui, doc: &TagDoc, b: &mut Bytes, id: TagId, done: &mut Vec<Typing>, actions: &mut Vec<Action>) {
    if !band(ui, &mut b.side.shut, 0, "tag-bytes-reads", "Reads as", "") {
        return;
    }
    let (lo, len) = (b.caret.span().0, b.caret.len());
    let why = b.refusal(doc, id, lo, len);
    let changed = if b.changed() { Change::Everywhere } else { Change::None };
    let field = b.current().and_then(|i| b.map.nodes[i].field().cloned());
    let mut back = false;
    for (n, (r, name, does)) in readings(field.as_ref(), len).into_iter().enumerate() {
        let wide = r.width() as u32;
        let from = part(lo, len, b.caret.at(), wide);
        let Some(shown) = doc.read(id, b.map.base + from, wide).and_then(|bytes| shown(doc, r, &bytes)) else { continue };
        // The first says that the field is changed, for them all.
        let change = if n == 0 { changed } else { Change::None };
        let line = Line { what: What::As(r), name, does, shown: &shown, code: false, change, off: why };
        back |= row(ui, &mut b.side.typing, done, (from, wide), &line).reset;
    }
    let bytes = doc.read(id, b.map.base + lo, len.min(HEX)).unwrap_or_default();
    let mut shown = byte_map::hex_text(&bytes);
    if len > HEX {
        shown.push('\u{2026}');
    }
    let long = (len > HEX).then_some("Pick fewer bytes to type them here");
    let line = Line { what: What::Hex, name: "Bytes", does: "Pairs of hex digits", shown: &shown, code: true, change: Change::None, off: why.or(long) };
    row(ui, &mut b.side.typing, done, (lo, len), &line);
    // Text ends at the first nought.
    let letters = bytes.split(|b| *b == 0).next().unwrap_or_default();
    let shown: String = letters.iter().map(|b| if (0x20..0x7f).contains(b) { *b as char } else { '\u{b7}' }).collect();
    let not = (!letters.iter().all(|b| (0x20..0x7f).contains(b))).then_some("These bytes are not text");
    let line = Line { what: What::As(Reading::Text), name: "Text", does: "Letters, up to the first nought", shown: &shown, code: true, change: Change::None, off: why.or(not).or(long) };
    row(ui, &mut b.side.typing, done, (lo, len), &line);
    if let Some(note) = &b.note {
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::EDGE, y]);
        feedback::message(ui, Level::Warning, note, ui.content_region_avail()[0] - space::EDGE);
        end_at(ui, [x, y + size::ROW]);
    }
    if back {
        b.put_back(doc, id, actions);
    }
}

/// The same bytes of the disc's tag, the saved one, a kept point or
/// another tag, and the ways to take them and to the next that differs.
fn compare(ui: &Ui, app: &App, b: &mut Bytes, tag: &TagEntry, actions: &mut Vec<Action>) {
    let doc = app.shown_tags();
    let id = tag.id;
    if b.side.others.as_ref().is_none_or(|(of, n, _)| (*of, *n) != (id, doc.tags().len())) {
        b.side.others = Some((id, doc.tags().len(), others(doc, tag)));
    }
    // The copies of the tag itself, then the other tags of its class.
    let mut copies = vec![("The disc", Against::Disc), ("The saved tag", Against::Saved)];
    #[cfg(feature = "native")]
    copies.extend(app.checkpoints().iter().filter(|c| c.tag == id).map(|c| (c.name.as_str(), Against::Kept(c.name.clone()))));
    let list = b.side.others.as_ref().map_or(&[][..], |(.., list)| list.as_slice());
    let on = match &b.side.against {
        Against::Tag(of) => list.iter().position(|(_, t)| t == of).map(|n| copies.len() + n),
        copy => copies.iter().position(|(_, a)| a == copy),
    };
    // A kept point can go, and a level close.
    let on = on.unwrap_or(0);
    if on == 0 {
        b.side.against = Against::Disc;
    }
    let now = (id, doc.rev(), b.side.against.clone());
    if b.side.differs.as_ref().is_none_or(|(of, _)| *of != now) {
        // A tag of the class can be shorter, or longer.
        let len = match &b.side.against {
            Against::Tag(other) => doc.tag(*other).map_or(0, |t| t.size).min(b.map.size),
            _ => b.map.size,
        };
        let both = doc.read(id, b.map.base, len).zip(there(app, b, id, 0, len));
        b.side.differs = Some((now, both.map(|(now, then)| byte_map::diff_runs(&now, &then)).unwrap_or_default()));
    }
    let runs = b.side.differs.as_ref().map_or(0, |(_, runs)| runs.len());
    let note = if runs == 0 { "the same".to_owned() } else { plural(runs, "difference", "differences") };
    if !band(ui, &mut b.side.shut, 1, "tag-bytes-compare", "Compare with", &note) {
        return;
    }
    let list = b.side.others.as_ref().map_or(&[][..], |(.., list)| list.as_slice());
    let names: Vec<&str> = copies.iter().map(|(name, _)| *name).chain(list.iter().map(|(name, _)| name.as_str())).collect();
    let tip = Tip::new("Copy", "Which copy of the tag, or which other tag, the bytes are set beside");
    let mut picked = None;
    Property { id: "tag-bytes-copy-of", tip, value: names[on], ..Property::default() }.show(ui, |w, _| {
        picked = Combo::new("tag-bytes-against", tip, names[on], w).choose(ui, &names, on);
    });
    let picked = picked.map(|n| copies.get(n).map_or_else(|| Against::Tag(list[n - copies.len()].1), |(_, copy)| copy.clone()));

    let (lo, len) = (b.caret.span().0, b.caret.len());
    let then = there(app, b, id, lo, len);
    let hex = match &then {
        Some(bytes) => byte_map::hex_text(&bytes[..bytes.len().min(THERE)]),
        None => "No such bytes".to_owned(),
    };
    let field = b.current().and_then(|i| b.map.nodes[i].field().cloned());
    let (r, ..) = readings(field.as_ref(), len)[0];
    let from = (part(lo, len, b.caret.at(), r.width() as u32) - lo) as usize;
    let value = then.as_ref().and_then(|bytes| shown(doc, r, bytes.get(from..)?)).unwrap_or_default();
    Property { id: "tag-bytes-there", tip: Tip::new("There", "The same bytes there, and what they read as"), value: &hex, ..Property::default() }.show(ui, |w, _| {
        let [x, y] = ui.cursor_screen_pos();
        let used = {
            let _code = theme::push_code(ui);
            text(ui, &theme::paint(), x, y, size::FIELD, w, t::TEXT, &hex)
        } + space::WORD;
        text(ui, &theme::paint(), x + used, y, size::FIELD, w - used, t::DIM, &value);
        end_at(ui, [x + w, y + size::FIELD]);
    });

    let same = then.is_some() && then == doc.read(id, b.map.base + lo, len);
    let why = b.refusal(doc, id, lo, len).or(then.is_none().then_some("There are no such bytes there")).or(same.then_some("They are the same there"));
    let take = Button::new("tag-bytes-take", "Put this back", "Writes the bytes from there over these").off(why);
    let next = Button::new("tag-bytes-next", "Next difference", "Goes to the next bytes that differ").off((runs == 0).then_some("Nothing differs"));
    let [x, y] = ui.cursor_screen_pos();
    let right = x + ui.content_region_avail()[0] - space::EDGE;
    let top = y + space::ICON;
    ui.set_cursor_screen_pos([(right - next.natural(ui) - space::WORD - take.natural(ui)).max(x), top]);
    let take = take.show(ui);
    ui.same_line_with_spacing(0.0, space::WORD);
    let next = next.show(ui);
    end_at(ui, [x, top + size::BUTTON + space::EDGE]);

    if let Some(bytes) = then.filter(|_| take) {
        b.write(doc, id, lo, bytes, actions);
    }
    let run = b.side.differs.as_ref().filter(|_| next).and_then(|(_, runs)| byte_map::step_change(runs, b.caret.at(), true).or(runs.first().copied()));
    if let Some((from, len)) = run {
        b.pick_run(from, len);
    }
    if let Some(against) = picked {
        b.side.against = against;
    }
}

/// The tag's data and what it keeps outside the level's file. A press on
/// data goes to its bytes.
fn resources(ui: &Ui, doc: &TagDoc, b: &mut Bytes, id: TagId) {
    let w = ui.content_region_avail()[0];
    let all = tag_api::resources(doc, id).unwrap_or_default();
    let list = |key: &str| all[key].as_array().cloned().unwrap_or_default();
    let (data, raw) = (list("data"), list("raw"));
    if data.is_empty() && raw.is_empty() {
        feedback::message(ui, Level::Info, "It has none", w);
        return;
    }
    let path = |v: &Value| v["path"].as_str().unwrap_or_default().to_owned();
    let long = |v: &Value| v["size"].as_u64().map_or_else(|| "size not known".to_owned(), |n| plural(n as usize, "byte", "bytes"));
    let mut picked = None;
    for (n, v) in data.iter().take(LISTED).enumerate() {
        let (id, path, long) = (format!("tag-bytes-data-{n}"), path(v), long(v));
        if Row::new(&id, &path).list().icon(Icon::Bytes).note(&long).does("Goes to its bytes").show(ui).clicked {
            picked = Some(path);
        }
    }
    for (n, v) in raw.iter().take(LISTED).enumerate() {
        let (id, path, long) = (format!("tag-bytes-raw-{n}"), path(v), long(v));
        let does = format!("In {} at {}", v["file"].as_str().unwrap_or("another file"), at(v["offset"].as_u64().unwrap_or_default() as u32));
        if Row::new(&id, &path).list().icon(Icon::Reference).note(&long).does(&does).show(ui).clicked {
            picked = Some(path);
        }
    }
    if data.len() > LISTED || raw.len() > LISTED || all["truncated"] == true {
        feedback::message(ui, Level::Info, "The rest are not listed", w);
    }
    if let Some(path) = picked {
        // What is outside the tag has no bytes here: its pointer is shown.
        let _ = b.select_path(&FieldPath::new(path.clone()).data()) || b.select_path(&FieldPath::new(path));
    }
}

/// Do what was typed.
fn finish(doc: &TagDoc, b: &mut Bytes, id: TagId, typed: Typing, actions: &mut Vec<Action>) {
    if typed.text == typed.was {
        return;
    }
    let bytes = match typed.what {
        What::At => match byte_map::go_to(&b.map, b.caret.at(), &typed.text) {
            Ok(to) => return b.go(to),
            Err(why) => Err(why),
        },
        What::Hex => byte_map::parse_hex(&typed.text),
        // A name the level lacks is added to it.
        What::As(Reading::StringId) => {
            let address = b.map.base + typed.at;
            b.note = b.refusal(doc, id, typed.at, typed.len).map(str::to_owned);
            if b.note.is_none() {
                let label = byte_map::write_label(&b.map, address);
                actions.push(Action::Tag(TagAction::SetString { tag: id, address, text: typed.text.trim().to_owned(), label }));
                actions.push(Action::Tag(TagAction::Seal));
            }
            return;
        }
        What::As(r) => byte_map::write_in(doc, r, &typed.text, false, typed.len as usize),
    };
    match bytes {
        Ok(bytes) => b.write(doc, id, typed.at, bytes, actions),
        Err(why) => b.note = Some(format!("Not changed: {why}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_of_numbers_reads_the_one_the_caret_is_in() {
        // Three numbers from 8, the caret in the second.
        assert_eq!(part(8, 12, 13, 4), 12);
        assert_eq!(part(8, 12, 19, 4), 16);
        // What is left over at the end is the last whole one's.
        assert_eq!(part(8, 7, 14, 4), 8);
        assert_eq!(part(8, 2, 9, 4), 8);
        assert_eq!(part(8, 12, 13, 0), 8);
    }

    #[test]
    fn bytes_read_as_wide_as_they_are() {
        let names = |len| readings(None, len).iter().map(|(r, name, _)| (*r, *name)).collect::<Vec<_>>();
        assert_eq!(names(1), [(Reading::I8, "Whole number")]);
        assert_eq!(names(2), [(Reading::I16, "Whole number")]);
        assert_eq!(names(12), [(Reading::F32, "Number"), (Reading::I32, "Whole number")]);
    }
}
