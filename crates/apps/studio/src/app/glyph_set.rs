//! The game font's icon glyphs (docs/apps/studio/frame.md, "Content" >
//! "Text"): the private-use characters (U+E000 to U+F8FF) a localized
//! string holds for the game's buttons and symbols, as the glyph pictures
//! the Font editor reads ([`font_edit::OpenFont::sheet`]), and the text
//! forms around them.
//!
//! A string holds an icon as one private-use character. The Text bench
//! draws it as the glyph's picture, and its edit field holds it as the token
//! `‹E123›` (the field's font has no glyph for it): [`to_tokens`] and
//! [`from_tokens`] are the two ways round, and [`runs`] splits a text into
//! the words and icons to draw.

use std::collections::HashMap;
use std::sync::Arc;

use font::icons::{BUTTON_UNITS, Button, MENU_KEY_UNITS};

use super::font_edit::{self, OpenFont, Origin};
use super::map_pack::Picture;

/// The private-use range the game's icons are in.
pub const PUA: std::ops::RangeInclusive<u32> = 0xE000..=0xF8FF;

/// Glyphs across a row of the sheet, and the widest one is drawn.
const COLS: u32 = 32;
const MOST: u32 = 128;

/// Whether `c` is one of the game's icon characters.
pub fn is_icon(c: char) -> bool {
    PUA.contains(&(c as u32))
}

/// A piece of a string to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run<'a> {
    Text(&'a str),
    Icon(u16),
}

/// `text` as words and icons, in order. Text with no icon is one run.
pub fn runs(text: &str) -> Vec<Run<'_>> {
    let mut out = Vec::new();
    let mut start = 0;
    for (at, c) in text.char_indices() {
        if is_icon(c) {
            if start < at {
                out.push(Run::Text(&text[start..at]));
            }
            out.push(Run::Icon(c as u32 as u16));
            start = at + c.len_utf8();
        }
    }
    if start < text.len() {
        out.push(Run::Text(&text[start..]));
    }
    out
}

/// The icon characters of `text` as the token `‹E123›`: the form the edit
/// field holds, since its font has no glyph for them.
pub fn to_tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if is_icon(c) {
            out.push_str(&format!("‹{:X}›", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// [`to_tokens`] the other way: each `‹E123›` of four hex digits in the
/// private-use range is its character. Any other `‹…›` stays as written.
pub fn from_tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('‹') {
        out.push_str(&rest[..open]);
        let after = &rest[open + '‹'.len_utf8()..];
        let token = after.find('›').and_then(|close| {
            let hex = &after[..close];
            let code = (hex.len() == 4 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| u32::from_str_radix(hex, 16).ok())
                .flatten()
                .filter(|c| PUA.contains(c))?;
            Some((char::from_u32(code)?, close + '›'.len_utf8()))
        });
        match token {
            Some((c, used)) => {
                out.push(c);
                rest = &after[used..];
            }
            None => {
                out.push('‹');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The name the game's button glyphs go by, where the font's units are
/// known (`font::icons::BUTTON_UNITS`).
pub fn name_of(unit: u16) -> Option<&'static str> {
    let button = BUTTON_UNITS
        .iter()
        .chain(MENU_KEY_UNITS.iter())
        .find(|(u, _)| *u == unit)
        .map(|(_, b)| *b)?;
    Some(match button {
        Button::A => "A button",
        Button::B => "B button",
        Button::X => "X button",
        Button::Y => "Y button",
        Button::Black => "Black button",
        Button::White => "White button",
        Button::LeftTrigger => "Left trigger",
        Button::RightTrigger => "Right trigger",
        Button::DpadUp => "D-pad up",
        Button::DpadDown => "D-pad down",
        Button::DpadLeft => "D-pad left",
        Button::DpadRight => "D-pad right",
        Button::Start => "Start",
        Button::Back => "Back",
        Button::LeftStick => "Left stick",
        Button::RightStick => "Right stick",
        Button::LeftStickClick => "Left stick click",
        Button::RightStickClick => "Right stick click",
    })
}

/// What the game puts in the place of a unit no font has a picture of
/// (docs/formats/tags/ui.md, "Substitution units").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    /// The button an action is on, by its glyph as the default layout has
    /// it, and what the action is.
    Button(u16, &'static str),
    /// Words the game writes in: what they are.
    Words(&'static str),
}

/// The actions, each with its button in the default layout
/// (docs/platform/input/controller-layouts.md).
const ACTIONS: [(u16, u16, &str); 12] = [
    (0xe446, 0xe100, "Jump"),
    (0xe447, 0xe104, "Switch grenades"),
    (0xe448, 0xe102, "Action"),
    (0xe449, 0xe103, "Switch weapons"),
    (0xe44a, 0xe101, "Melee"),
    (0xe44b, 0xe105, "Flashlight"),
    (0xe44c, 0xe106, "Throw a grenade"),
    (0xe44d, 0xe107, "Fire"),
    (0xe450, 0xe110, "Crouch"),
    (0xe451, 0xe111, "Zoom"),
    (0xe456, 0xe10e, "Move"),
    (0xe457, 0xe10f, "Look"),
];

/// The words the game writes in, where what they are is known.
const VALUES: [(u16, &str); 14] = [
    (0xe408, "map"),
    (0xe40a, "game type"),
    (0xe413, "seconds"),
    (0xe414, "player"),
    (0xe416, "party leader"),
    (0xe41f, "network"),
    (0xe422, "count"),
    (0xe425, "players"),
    (0xe426, "level"),
    (0xe427, "level's description"),
    (0xe428, "difficulty"),
    (0xe43a, "playlist"),
    (0xe43b, "playlist's description"),
    (0xe45d, "percent"),
];

/// What the game replaces `unit` with before it draws the text, if it does.
pub fn token(unit: u16) -> Option<Token> {
    if let Some((_, button, name)) = ACTIONS.iter().find(|(u, _, _)| *u == unit) {
        return Some(Token::Button(*button, name));
    }
    if let Some((_, what)) = VALUES.iter().find(|(u, _)| *u == unit) {
        return Some(Token::Words(what));
    }
    (0xe408..=0xe45e).contains(&unit).then_some(Token::Words("value"))
}

/// The hover text of an icon: its code, and its name where it has one.
pub fn describe(unit: u16) -> String {
    match (name_of(unit), token(unit)) {
        (Some(name), _) => format!("U+{unit:04X} · {name}"),
        (None, Some(Token::Button(button, action))) => format!("U+{unit:04X} · {action}: {} unless the player moved it", name_of(button).unwrap_or("a button")),
        (None, Some(Token::Words(what))) => format!("U+{unit:04X} · The game writes the {what} here"),
        (None, None) => format!("U+{unit:04X}"),
    }
}

/// Every icon glyph of the game font, drawn once on one sheet.
#[derive(Clone, Debug)]
pub struct GameGlyphs {
    /// The font file the glyphs are from.
    pub font: String,
    /// The units with a picture, in order.
    pub units: Vec<u16>,
    /// A cell's side in pixels, and the cells across.
    pub cell: u32,
    pub cols: u32,
    pub sheet: Arc<Picture>,
    place: HashMap<u16, usize>,
    /// How wide each is, in the order of `units`, and how tall a line of
    /// them.
    wide: Vec<u32>,
    line: u32,
}

impl GameGlyphs {
    /// The icon glyphs of `open`; `None` when it has none with pixels.
    pub fn from_font(open: &OpenFont) -> Option<Self> {
        let units: Vec<u16> = open
            .rows
            .iter()
            .map(|r| r.unit)
            .filter(|u| PUA.contains(&u32::from(*u)) && open.glyph_rgba(*u).is_some())
            .collect();
        if units.is_empty() {
            return None;
        }
        let (ascent, descent) = {
            let f = open.font();
            (f.header.ascent, f.header.descent)
        };
        let line = (i32::from(ascent) + i32::from(descent)).clamp(8, 64) as u32 + 2;
        // A weapon's is much wider than it is tall.
        let wide: Vec<u32> = units.iter().map(|u| open.glyph_rgba(*u).map_or(line, |(w, _, _)| w.clamp(1, MOST))).collect();
        let cell = wide.iter().copied().max().unwrap_or(line).max(line);
        let sheet = Arc::new(open.sheet(&units, cell, COLS));
        let place = units.iter().enumerate().map(|(i, u)| (*u, i)).collect();
        Some(Self { font: open.name.clone(), units, cell, cols: COLS, sheet, place, wide, line })
    }

    /// The icons of the font in `origin` that has the most: the one the
    /// game draws its button codes with. Fonts that do not read are passed
    /// over; none with an icon is an error that says so.
    pub fn load(origin: &Origin) -> Result<Self, String> {
        let mut listed = font_edit::list(origin)?;
        // The fonts the game's table names come first, in table order.
        listed.sort_by_key(|f| f.slots.first().copied().unwrap_or(usize::MAX));
        let mut best: Option<Self> = None;
        for f in listed {
            let Ok(bytes) = font_edit::read(origin, &f.name) else { continue };
            let Ok(open) = OpenFont::new(f.name.clone(), origin.clone(), bytes) else { continue };
            if let Some(g) = Self::from_font(&open)
                && best.as_ref().is_none_or(|b| g.units.len() > b.units.len())
            {
                best = Some(g);
            }
        }
        best.ok_or_else(|| "no font here has icon glyphs (U+E000 to U+F8FF)".to_owned())
    }

    /// Where `unit`'s picture is on the sheet, as UV corners.
    pub fn uv(&self, unit: u16) -> Option<([f32; 2], [f32; 2])> {
        let n = *self.place.get(&unit)?;
        let (i, wide) = (n as u32, self.wide[n]);
        let (w, h) = (self.sheet.width as f32, self.sheet.height as f32);
        // `OpenFont::sheet` puts it in the middle of its cell, from the top.
        let (x, y) = (i % self.cols * self.cell + (self.cell - wide) / 2, i / self.cols * self.cell);
        Some(([x as f32 / w, y as f32 / h], [(x + wide) as f32 / w, (y + self.line) as f32 / h]))
    }

    /// How wide `unit`'s picture is for one as tall as a line.
    pub fn shape(&self, unit: u16) -> f32 {
        self.place.get(&unit).map_or(1.0, |n| self.wide[*n] as f32 / self.line as f32)
    }

    pub fn has(&self, unit: u16) -> bool {
        self.place.contains_key(&unit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_splits_into_words_and_icons() {
        assert_eq!(runs("plain"), [Run::Text("plain")]);
        assert_eq!(
            runs("Press \u{e100} to \u{e101}\u{e102}!"),
            [
                Run::Text("Press "),
                Run::Icon(0xe100),
                Run::Text(" to "),
                Run::Icon(0xe101),
                Run::Icon(0xe102),
                Run::Text("!"),
            ]
        );
        assert_eq!(runs("\u{e100}"), [Run::Icon(0xe100)]);
        assert!(runs("").is_empty());
        // The edges of the range, and a character just outside it.
        assert_eq!(runs("\u{d7ff}\u{e000}\u{f8ff}\u{f900}").len(), 4);
        assert_eq!(runs("é雪"), [Run::Text("é雪")]);
    }

    #[test]
    fn tokens_go_there_and_back() {
        let text = "Press \u{e100} to jump, \u{f8ff} é雪";
        let shown = to_tokens(text);
        assert_eq!(shown, "Press ‹E100› to jump, ‹F8FF› é雪");
        assert_eq!(from_tokens(&shown), text);
        // Lower case digits are read too; anything else stays as written.
        assert_eq!(from_tokens("‹e100›"), "\u{e100}");
        for kept in ["‹E10›", "‹E1000›", "‹0041›", "‹zzzz›", "‹E100", "a ‹ b ›", "›‹"] {
            assert_eq!(from_tokens(kept), kept);
        }
        assert_eq!(from_tokens("‹‹E100››"), "‹\u{e100}›");
    }

    #[test]
    fn the_buttons_have_names_and_the_rest_a_code() {
        assert_eq!(name_of(0xe100), Some("A button"));
        assert_eq!(name_of(0xe111), Some("Right stick click"));
        assert_eq!(name_of(0xe292), Some("B button"));
        assert_eq!(name_of(0xe500), None);
        assert_eq!(describe(0xe100), "U+E100 · A button");
        assert_eq!(describe(0xe500), "U+E500");
    }

    #[test]
    fn what_the_game_writes_in_is_named() {
        assert_eq!(token(0xe448), Some(Token::Button(0xe102, "Action")));
        assert_eq!(describe(0xe448), "U+E448 · Action: X button unless the player moved it");
        assert_eq!(token(0xe408), Some(Token::Words("map")));
        assert_eq!(token(0xe430), Some(Token::Words("value")), "it is written in, whatever it is");
        for unit in [0xe100, 0xe405, 0xe45f, 0xe500] {
            assert_eq!(token(unit), None, "{unit:04x}");
        }
        assert!(ACTIONS.iter().all(|(_, button, _)| name_of(*button).is_some()));
    }

    #[test]
    fn a_font_with_no_icons_gives_no_glyphs() {
        let bytes = font_edit::tests::invented();
        let open = OpenFont::new("conduit-8".into(), Origin::File("conduit-8".into()), bytes).unwrap();
        assert!(GameGlyphs::from_font(&open).is_none());
    }
}
