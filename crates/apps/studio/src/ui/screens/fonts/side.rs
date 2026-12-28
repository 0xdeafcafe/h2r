//! Properties and Import. Properties is the picked character's numbers, its
//! kerning and the font itself; Import makes characters from a TTF or OTF,
//! and slants the ones there are.

use dear_imgui_rs::Ui;
use font::{KernPair, MAX_KERN_PAIRS};

use super::{Ask, kernable, named};
use crate::app::font_edit::{self, FontEdit, OpenFont, label, parse_units};
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::field::{Change, Number, TextField};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::bar;
use crate::ui::kit::layout::{self, Area, Len, Pad, Stick};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::parts::{Run, button, fact, opens, words_in};
use crate::ui::shell::Cx;

/// A character's numbers, in the order of [`numbers`].
const PLACED: [(&str, &str, &str); 3] = [
    ("font-advance", "Advance", "From the character's left edge to where the next one starts"),
    ("font-across", "From the pen", "How far right of the pen the character's left edge is"),
    ("font-above", "Above the line", "How far its top is over the line the letters stand on"),
];
const SHARED: &str = "It is drawn as every character the font lacks. Paint it first";
/// How large an imported line may be, in pixels.
const SIZES: [f32; 2] = [4.0, 64.0];
#[cfg(not(feature = "native"))]
const SAVES: &str = "Save gives you the file. The game reads the files font_table.txt names in maps/fonts: put this one there in a folder copy of the disc.";
#[cfg(feature = "native")]
const SAVES: &str = "Never over a disc image, and never in a Git checkout. The game reads the files font_table.txt names in maps/fonts: put this one there in a folder copy of the disc.";
const NO_FILE: &str = "Pick a TTF or OTF first";

pub(super) struct Side {
    run: Run,
    /// The bands that are open: where it sits, its pairs, every other pair
    /// and the font.
    place: bool,
    pairs: bool,
    others: bool,
    font: bool,
    /// The letter typed for a new pair.
    next: String,
    /// The file characters are made from. The browser has its bytes instead
    /// ([`FontEdit::face`]).
    #[cfg(feature = "native")]
    path: String,
    size: f32,
    range: String,
    slant: f32,
}

impl Default for Side {
    fn default() -> Self {
        Self {
            run: Run::default(),
            place: true,
            pairs: true,
            others: false,
            font: true,
            next: String::new(),
            #[cfg(feature = "native")]
            path: String::new(),
            size: 13.0,
            range: "U+0020-U+007E".to_owned(),
            slant: font_edit::SLANT,
        }
    }
}

/// What a row of the kerning asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kern {
    Amount(usize, i16),
    Cut(usize),
}

/// How far the pen goes, right of the pen and above the line.
fn numbers(f: &font::Font<'_>, unit: u16) -> Option<[i16; 3]> {
    f.record(f.glyph_index(unit)).ok().map(|r| [r.advance, r.x_offset, r.y_offset])
}

fn whole(v: f32) -> i16 {
    v.round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
}

/// A letter of a pair: itself, or its code where nothing shows.
fn letter(b: u8) -> String {
    let c = char::from(b);
    if c.is_control() || c.is_whitespace() { format!("U+{b:04X}") } else { c.to_string() }
}

/// The pairs that have the character in them, and how many have not.
fn with(pairs: &[KernPair], unit: u16) -> (Vec<usize>, usize) {
    let mine: Vec<usize> = (0..pairs.len()).filter(|n| [pairs[*n].first, pairs[*n].second].iter().any(|b| u16::from(*b) == unit)).collect();
    let others = pairs.len() - mine.len();
    (mine, others)
}

/// The pair of the character and what is typed, or why there is none.
fn new_pair(pairs: &[KernPair], unit: u16, typed: &str) -> Result<KernPair, String> {
    let first = u8::try_from(unit).ok().filter(|b| *b != 0).ok_or("The game kerns the first 255 characters alone")?;
    if pairs.len() >= MAX_KERN_PAIRS {
        return Err(format!("A font holds {MAX_KERN_PAIRS} pairs"));
    }
    if typed.is_empty() {
        return Err("Type the letter that comes after it".to_owned());
    }
    let second = kernable(typed)?;
    if pairs.iter().any(|p| (p.first, p.second) == (first, second)) {
        return Err("That pair is there already".to_owned());
    }
    // One closer, so that it shows at once.
    Ok(KernPair { first, second, amount: -1 })
}

/// The pairs after what a row asked for.
fn after(mut pairs: Vec<KernPair>, asks: Kern) -> Vec<KernPair> {
    match asks {
        Kern::Amount(n, to) => pairs[n].amount = to,
        Kern::Cut(n) => _ = pairs.remove(n),
    }
    pairs
}

/// One pair. What it asks for, and whether that is more of a drag.
fn pair(ui: &Ui, n: usize, p: KernPair, was: Option<i16>) -> Option<(Kern, bool)> {
    let id = format!("kern-{n}");
    let name = format!("{} {}", letter(p.first), letter(p.second));
    let was_words = was.map_or_else(|| "not there".to_owned(), |was| was.to_string());
    let value = p.amount.to_string();
    let tip = Tip::new(&name, "How far the second letter moves when it comes after the first. Below 0 is closer");
    let change = if was == Some(p.amount) { Change::None } else { Change::Everywhere };
    let row = Property { id: &id, tip, change, was: &was_words, value: &value, ..Property::default() };
    let mut asks = None;
    let hit = row.show(ui, |w, _| {
        layout::across(ui, [w, size::field()], &[Len::REST, Len::Is(size::field())], space::FIELD, |column, cell| {
            if column == 0 {
                let mut to = f32::from(p.amount);
                if Number::new(&id, tip, cell.width()).step(0.1, 0).unit("px").change(change).show(ui, &mut to) {
                    asks = Some((Kern::Amount(n, whole(to)), true));
                }
            } else if Tool::new(&format!("kern-cut-{n}"), Icon::Remove, "Remove the pair", "The two then stand as far apart as any others")
                .side(cell.width()).show(ui)
            {
                asks = Some((Kern::Cut(n), false));
            }
        });
    });
    if hit.reset {
        asks = Some((was.map_or(Kern::Cut(n), |was| Kern::Amount(n, was)), false));
    }
    if let Some(to) = hit.copied.and_then(|text| text.trim().parse::<f32>().ok()) {
        asks = Some((Kern::Amount(n, whole(to)), false));
    }
    asks.filter(|(asks, _)| *asks != Kern::Amount(n, p.amount))
}

impl Side {
    /// Ends a drag's step. Once a frame.
    pub(super) fn settle(&mut self, ui: &Ui) {
        self.run.settle(ui);
    }

    /// Another font is open.
    pub(super) fn another(&mut self) {
        self.next.clear();
        self.run.dragged(true);
    }

    /// Where the font is saved, in sight.
    pub(super) fn show_font(&mut self) {
        self.font = true;
    }

    pub(super) fn about(&mut self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        let (ui, room) = (cx.ui, cx.room);
        let fe = &mut cx.app.font_edit;
        let mut ask = None;
        Area::here(ui, room).scroll(ui, "##fonts-about", |column| column.put(|_| {
            match fe.unit {
                Some(unit) => {
                    ask = head(ui, fe, unit);
                    let details = "##font-place-details";
                    form::band_with(ui, "fonts-place", "Where it sits", "", &mut self.place, size::TOOL, || {
                        if Tool::new("font-place-more", Icon::More, "Position details", "Shows where the next character starts").show(ui) {
                            menu::open_below(ui, details, false);
                        }
                        if let Some(_menu) = menu::popup(ui, details)
                            && let Some(open) = &fe.open
                            && let Some([advance, across, _]) = numbers(&open.font(), unit)
                        {
                            let next = i32::from(advance) + i32::from(across);
                            fact(ui, "font-next", "Next one", "Where the next character starts, from the pen, before any kerning", &format!("{next} px"));
                        }
                    });
                    if self.place {
                        self.placed(ui, fe, unit);
                    }
                    self.kerning(ui, fe, unit);
                }
                None => words_in(ui, "No character is picked"),
            }
            let details = "##font-facts";
            form::band_with(ui, "fonts-font", "The font", "", &mut self.font, size::TOOL, || {
                if Tool::new("font-facts-more", Icon::More, "Font details", "Shows the source, game slots and line metrics").show(ui) {
                    menu::open_below(ui, details, false);
                }
                if let Some(_menu) = menu::popup(ui, details) {
                    font_details(ui, fe);
                }
            });
            if self.font {
                about_font(ui, fe);
            }
        }));
        ask
    }

    /// The three numbers a character is placed by.
    fn placed(&mut self, ui: &Ui, fe: &mut FontEdit, unit: u16) {
        let Some(open) = &mut fe.open else { return };
        let (now, record, index) = {
            let f = open.font();
            let index = f.glyph_index(unit);
            match (numbers(&f, unit), f.record(index)) {
                (Some(now), Ok(record)) => (now, record, index),
                _ => return words_in(ui, "Its record can't be read"),
            }
        };
        let was = numbers(&open.was(), unit);
        let off = (index == 0).then_some(SHARED);
        let mut sets = None;
        for (n, (id, name, does)) in PLACED.into_iter().enumerate() {
            let old = was.map(|was| was[n]).filter(|was| *was != now[n]);
            let change = if old.is_some() { Change::Everywhere } else { Change::None };
            let (was_words, value) = (old.map_or_else(String::new, |v| v.to_string()), now[n].to_string());
            let tip = Tip::new(name, does);
            let row = Property { id, tip, change, was: &was_words, value: &value, off, ..Property::default() };
            let mut to = None;
            let hit = row.show(ui, |w, _| {
                let mut v = f32::from(now[n]);
                if Number::new(id, tip, w).step(0.1, 0).unit("px").change(change).off(off).show(ui, &mut v) {
                    to = Some(v);
                }
            });
            let run = to.and_then(|_| self.run.typed());
            let put = old.filter(|_| hit.reset).or_else(|| hit.copied.and_then(|text| text.trim().parse().ok()).map(whole));
            if let Some(to) = put.or(to.map(whole)).filter(|to| *to != now[n]) {
                sets = Some((n, to, run));
            }
        }
        if let Some(why) = off {
            words_in(ui, why);
        }
        fact(ui, "font-size", "Size", "What is drawn of it, in pixels", &format!("{} × {} px", record.width, record.height));
        if let Some((n, to, run)) = sets {
            let set = |of: usize| (n == of).then_some(to);
            let done = open.joined(run, |open| open.set_metrics(unit, set(0), set(1), set(2)));
            fe.status = Some(done.map(|()| format!("{} placed", label(unit))));
        }
    }

    /// The pairs with the character in them, a new one, and all the others.
    fn kerning(&mut self, ui: &Ui, fe: &mut FontEdit, unit: u16) {
        let Some(open) = &mut fe.open else { return };
        let pairs = open.font().header.kerning.clone();
        let source = open.was().header.kerning.clone();
        let was = |p: KernPair| source.iter().find(|q| (q.first, q.second) == (p.first, p.second)).map(|q| q.amount);
        let (mine, others) = with(&pairs, unit);
        let mut asks = None;
        let mut to = None;
        if opens(ui, "fonts-kerning", "Kerning", &format!("{} of {MAX_KERN_PAIRS}", mine.len()), &mut self.pairs) {
            if mine.is_empty() {
                words_in(ui, "No pair has this character in it");
            }
            for n in &mine {
                asks = pair(ui, *n, pairs[*n], was(pairs[*n])).or(asks);
            }
            let tip = Tip::new("Then", "The letter that comes after this character in a new pair");
            let row = Property { id: "kern-next", tip, fixed: true, ..Property::default() };
            let made = new_pair(&pairs, unit, self.next.trim());
            row.show(ui, |w, _| _ = TextField::new("kern-next", tip, "A letter", w).show(ui, &mut self.next));
            let why = made.as_ref().err().map(String::as_str);
            layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |inner| {
                let add = Button::new("kern-add", "Add the pair", "Adds it one pixel closer, to drag from there")
                    .icon(Icon::Add).off(why);
                if inner.put(|width| trailing_button(ui, width, add)) && let Ok(new) = made {
                    self.next.clear();
                    let mut all = pairs.clone();
                    all.push(new);
                    to = Some((all, None));
                }
                let back = Button::new("kern-back", "Put all kerning back", "Every pair as the font was read").tone(Tone::Link);
                if pairs != source && inner.put(|width| trailing_button(ui, width, back)) {
                    to = Some((source.clone(), None));
                }
            }));
        }
        if others > 0 && opens(ui, "fonts-other-pairs", "Every other pair", &others.to_string(), &mut self.others) {
            for n in (0..pairs.len()).filter(|n| !mine.contains(n)) {
                asks = pair(ui, n, pairs[n], was(pairs[n])).or(asks);
            }
        }
        if let Some((asks, drags)) = asks {
            let run = if drags { self.run.typed() } else { None };
            to = Some((after(pairs, asks), run));
        }
        if let Some((pairs, run)) = to {
            let done = open.joined(run, |open| open.set_kerning(&pairs));
            fe.status = Some(done.map(|()| "Kerning set".to_owned()));
        }
    }

    pub(super) fn import(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        #[cfg(not(feature = "native"))]
        let mut picks = false;
        let fe = &mut cx.app.font_edit;
        Area::here(ui, room).scroll(ui, "##fonts-import", |column| column.put(|_| {
            #[cfg(feature = "native")]
            self.face_row(ui);
            #[cfg(not(feature = "native"))]
            {
                picks = face_row(ui, fe);
            }
            self.import_form(ui, fe);
        }));
        #[cfg(not(feature = "native"))]
        if picks {
            cx.app.pick_face();
        }
    }

    /// The TTF or OTF that is named.
    #[cfg(feature = "native")]
    fn face_row(&mut self, ui: &Ui) {
        let tip = Tip::new("Font file", "The TTF or OTF on this Mac to make characters from");
        Property { id: "import-file", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
            layout::across(ui, [w, size::field()], &[Len::REST, Len::Is(size::field())], space::FIELD, |n, cell| {
                if n == 0 {
                    TextField::new("import-file", tip, "A TTF or OTF", cell.width()).show(ui, &mut self.path);
                } else if Tool::new("import-browse", Icon::Open, "Pick a font file\u{2026}", "Opens a file dialog").side(cell.width()).show(ui)
                    && let Some(file) = FileDialog::new().set_title("Pick a TTF or OTF").add_filter("Fonts", &["ttf", "otf"]).pick_file()
                {
                    self.path = file.display().to_string();
                }
            });
        });
    }

    /// The file's name, while there is one.
    #[cfg(feature = "native")]
    fn face<'a>(&'a self, _fe: &'a FontEdit) -> Option<&'a str> {
        Some(self.path.trim()).filter(|path| !path.is_empty())
    }

    #[cfg(not(feature = "native"))]
    fn face<'a>(&'a self, fe: &'a FontEdit) -> Option<&'a str> {
        fe.face()
    }

    /// What it holds.
    #[cfg(feature = "native")]
    fn face_bytes(&self, _fe: &FontEdit) -> Result<Vec<u8>, String> {
        let path = self.path.trim();
        std::fs::read(path).map_err(|e| format!("{path}: {e}"))
    }

    #[cfg(not(feature = "native"))]
    fn face_bytes(&self, fe: &FontEdit) -> Result<Vec<u8>, String> {
        fe.face_bytes().ok_or_else(|| NO_FILE.to_owned())
    }

    fn import_form(&mut self, ui: &Ui, fe: &mut FontEdit) {
        let rows = |id, tip| Property { id, tip, fixed: true, ..Property::default() };
        let tip = Tip::new("Characters", "Which ones, as A-Z, 0-9 or U+0020-U+007E with commas between, or all that the font has");
        rows("import-range", tip).show(ui, |w, _| _ = TextField::new("import-range", tip, "A-Z, 0-9", w).show(ui, &mut self.range));
        let tip = Tip::new("Size", "How tall a line of the new characters is");
        rows("import-size", tip).show(ui, |w, _| _ = Number::new("import-size", tip, w).step(0.1, 0).ends(SIZES).unit("px").show(ui, &mut self.size));
        let tip = Tip::new("Slant", "How far they lean right for each pixel up. 0 is upright, and 0.2 leans as Halo 1's HUD digits do");
        rows("import-slant", tip).show(ui, |w, _| _ = Number::new("import-slant", tip, w).step(0.01, 2).ends([0.0, 1.0]).show(ui, &mut self.slant));
        let Some(open) = &fe.open else { return };
        let units = parse_units(&self.range, &open.rows);
        let wrong = units.as_ref().err().map(String::as_str);
        let off = self.face(fe).is_none().then_some(NO_FILE).or(wrong);
        let mut done = None;
        let make = Button::new("import-make", "Import", "Draws them from the file, over the ones that are here").icon(Icon::Insert).tone(Tone::Primary).off(off);
        if button(ui, make)
            && let Ok(units) = &units
        {
            let file = self.face_bytes(fe);
            let open = fe.open.as_mut().ok_or_else(|| "No font is open".to_owned());
            done = Some(file.and_then(|file| imported(open?, &file, self.size.round(), units, self.slant)));
        }
        words_in(ui, "Slanting takes the characters the font has, with no file.");
        let lean = if self.slant == 0.0 { Some("At 0 they stand upright") } else { wrong };
        let slant = Button::new("import-slant-these", "Slant them", "Leans the characters named above, as far as Slant says").icon(Icon::Text).off(lean);
        if button(ui, slant)
            && let Ok(units) = &units
            && let Some(open) = &mut fe.open
        {
            done = Some(open.italic(units, self.slant).map(|n| format!("{n} characters slanted")));
        }
        fe.status = done.or(fe.status.take());
    }
}

/// The TTF or OTF that is picked. Whether another is asked for.
#[cfg(not(feature = "native"))]
fn face_row(ui: &Ui, fe: &FontEdit) -> bool {
    let tip = Tip::new("Font file", "The TTF or OTF to make characters from. It stays on your computer");
    let mut picks = false;
    Property { id: "import-file", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
        let words = fe.face().unwrap_or("Pick a TTF or OTF\u{2026}");
        picks = Button::new("import-browse", words, "Opens your browser's file picker").icon(Icon::Open).width(w).show(ui);
    });
    picks
}

fn imported(open: &mut OpenFont, file: &[u8], size: f32, units: &[u16], slant: f32) -> Result<String, String> {
    let (done, left) = open.import(file, size, units, slant)?;
    Ok(if left.is_empty() { format!("{} characters imported", done.len()) } else { format!("{} characters imported, {} the file has not", done.len(), left.len()) })
}

/// The character, and what can be done with it.
fn head(ui: &Ui, fe: &FontEdit, unit: u16) -> Option<Ask> {
    let mut ask = None;
    fact(ui, "font-character", "Character", "The one that is picked, and its code", &named(unit));
    if let Some(open) = &fe.open {
        let index = open.font().glyph_index(unit);
        fact(ui, "font-record", "Record", "Its place in the font. Record 0 stands for every character the font lacks", &index.to_string());
    }
    const MORE: &str = "##font-character-actions";
    bar::pane_tools(ui, ui.content_region_avail()[0], size::TOOL, |end| match end {
        bar::End::Left => {
            if bar::centred(ui, size::BUTTON, || Button::new("font-add", "Add to your line", "Puts it at the end of the line under the page").icon(Icon::Add).show(ui)) {
                ask = Some(Ask::Add);
            }
        }
        bar::End::Right => {
            if Tool::new("font-character-more", Icon::More, "Character actions", "Shows what can be done with this character").show(ui) {
                menu::open_below(ui, MORE, false);
            }
            if let Some(_more) = menu::popup(ui, MORE)
                && MenuRow::from_label("Paint it###font-paint").icon(Icon::Paint).does("Shows it large, to paint and to place").show(ui)
            {
                ask = Some(Ask::Paint);
            }
        }
    });
    ask
}

fn trailing_button(ui: &Ui, width: f32, button: Button<'_>) -> bool {
    let row = Area::here(ui, [width, size::PANE_TOOLS]);
    row.stick(Stick::Right, [button.natural(ui), size::button()])
        .draw(ui, |area| button.width(area.width()).show(ui))
        .unwrap_or_default()
}

/// The font's name and size, outstanding changes and where Save writes it.
fn about_font(ui: &Ui, fe: &mut FontEdit) {
    let Some(open) = &fe.open else { return };
    let f = open.font();
    let h = &f.header;
    let height = i32::from(h.ascent) + i32::from(h.descent) + i32::from(h.leading);
    fact(ui, "font-name", "Name", "The file name of the open font", &open.name);
    fact(ui, "font-line-height", "Line height", "The ascent, descent and leading combined", &format!("{height} px"));
    fact(ui, "font-fact-drawn", "Characters", "The ones it draws", &open.rows.len().to_string());
    if open.changes > 0 {
        let words = open.changed.map_or_else(|| open.changes.to_string(), |c| c.words());
        fact(ui, "font-changes", "Changed", "What differs from the file since the last save", &words);
    }
    #[cfg(feature = "native")]
    {
        let tip = Tip::new("Saves to", "The file Save writes this font to").note(SAVES);
        let row = Property { id: "font-save-to", tip, fixed: true, ..Property::default() };
        let name = open.name.clone();
        row.show(ui, |w, _| {
            layout::across(ui, [w, size::field()], &[Len::REST, Len::Is(size::field())], space::FIELD, |n, cell| {
                if n == 0 {
                    TextField::new("font-save-to", tip, "No file yet", cell.width()).show(ui, &mut fe.save_path);
                } else if Tool::new("font-save-browse", Icon::Open, "Pick where it saves\u{2026}", "Opens a file dialog. Nothing is written until you save").side(cell.width()).show(ui)
                    && let Some(file) = super::ask_where(&name, &fe.save_path)
                {
                    fe.save_path = file.display().to_string();
                }
            });
        });
    }
}

/// Additional facts available from the menu on The font.
fn font_details(ui: &Ui, fe: &FontEdit) {
    let Some(open) = &fe.open else { return };
    let f = open.font();
    let h = &f.header;
    let px = |v: i16| format!("{v} px");
    let lines = [
        ("ascent", "Ascent", "From the line the letters stand on to the top of a line of text", px(h.ascent)),
        ("descent", "Descent", "From the line the letters stand on to its foot", px(h.descent)),
        ("leading", "Leading", "Between two lines of text", px(h.leading)),
        ("records", "Records", "The characters it holds, used or not", h.glyph_count.to_string()),
    ];
    for (id, name, does, value) in lines {
        fact(ui, &format!("font-fact-{id}"), name, does, &value);
    }
    let from = open.origin.path().display().to_string();
    let listed = fe.list.as_ref().ok().filter(|_| fe.origin.as_ref() == Some(&open.origin)).and_then(|l| l.iter().find(|f| f.name.eq_ignore_ascii_case(&open.name)));
    let table = listed.map(|f| f.slots.iter().map(usize::to_string).collect::<Vec<_>>().join(", ")).filter(|s| !s.is_empty());
    fact(ui, "font-fact-table", "Known as", "Its lines in font_table.txt, from 0, which the game calls it by", table.as_deref().unwrap_or("No line of the table"));
    fact(ui, "font-fact-from", "Read from", &from, &super::file_name(&from));
    words_in(ui, SAVES);
}

#[cfg(test)]
mod tests {
    use super::*;

    const AV: KernPair = KernPair { first: b'A', second: b'V', amount: -2 };
    const TO: KernPair = KernPair { first: b'T', second: b'o', amount: -1 };

    #[test]
    fn a_character_has_the_pairs_it_is_either_letter_of() {
        let pairs = [AV, TO, KernPair { first: b'V', second: b'A', amount: -2 }];
        assert_eq!(with(&pairs, u16::from(b'A')), (vec![0, 2], 1));
        assert_eq!(with(&pairs, u16::from(b'o')), (vec![1], 2));
        assert_eq!(with(&pairs, 0xe100), (vec![], 3), "no pair names one past 255");
    }

    #[test]
    fn a_new_pair_is_one_the_font_can_hold() {
        let a = u16::from(b'A');
        assert_eq!(new_pair(&[AV], a, "T"), Ok(KernPair { first: b'A', second: b'T', amount: -1 }));
        assert!(new_pair(&[AV], a, "V").unwrap_err().contains("already"));
        assert!(new_pair(&[AV], a, "").unwrap_err().contains("Type"));
        assert!(new_pair(&[AV], 0xe100, "V").unwrap_err().contains("255"));
        let full: Vec<KernPair> = (1..=MAX_KERN_PAIRS as u8).map(|second| KernPair { first: b'x', second, amount: 0 }).collect();
        assert!(new_pair(&full, a, "V").unwrap_err().contains("96"));
    }

    #[test]
    fn a_row_changes_its_own_pair_alone() {
        assert_eq!(after(vec![AV, TO], Kern::Amount(1, 3)), [AV, KernPair { amount: 3, ..TO }]);
        assert_eq!(after(vec![AV, TO], Kern::Cut(0)), [TO]);
    }

    #[test]
    fn a_letter_with_nothing_to_see_goes_by_its_code() {
        assert_eq!([letter(b'A'), letter(b' '), letter(7)], ["A", "U+0020", "U+0007"]);
        assert_eq!([whole(-1.6), whole(1.0e9)], [-2, i16::MAX]);
    }
}
