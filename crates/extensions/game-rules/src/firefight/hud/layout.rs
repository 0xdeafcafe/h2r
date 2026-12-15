//! The Firefight HUD's layout (docs/formats/firefight/firefight.md, "The HUD"): where
//! each element sits in a viewer's viewport, from the mode blob alone, and
//! the checks that no element sits on one of Halo 2's own.
//!
//! Halo 2 keeps the weapon top right, the grenades top left, the shield and
//! tracker bottom left and the game type's score plate bottom right. The
//! Firefight block stands over the plate, in the plate's own font and
//! ending where the plate's own text ends. What it shows and in what order
//! is Halo 3: ODST's Firefight HUD: the skulls on as a row of badges, the
//! round and the wave as pips, the lives as a count beside their mark:
//!
//! ```text
//!                         [s][s][s]     the skulls on, packed from the right
//!           Set 2  o o o  / / / / /     a circle a round, a bar a wave
//!               Enemies 12    4 [l]     what is left: the enemies, the lives
//!                               (5:00)  the plate: time left, with a limit
//!                               Holdout the plate: the variant's name
//!              110 [e][===========] <   the plate: the score rows
//! ```
//!
//! The plate shows the score, so the block has no score line. [`layout`] is
//! a pure function of a [`Mode`], the viewer's roster slot, the [`Scope`]
//! and the [`Screen`]; the HUD kit's `firefight` HUD draws these elements,
//! by the same ids, at the same places
//! (`content/modes/huds/firefight.hud.yaml`) and [`check`] holds them off
//! Halo 2's own.
//!
//! Every number here that the retail HUD decides is measured: the plate's
//! from the scoreboard tag and the frames of a match
//! (`hud_kit_core::plate`), the other pieces' from the same frames
//! ([`Screen::retail`]), the words' widths from the font ([`LIVES_W`]).
//! docs/formats/firefight/notes/2026-12-14-score-plate.md has the frames and how to
//! measure them again.

use ::firefight::Skull;
use hud_kit_core::plate::{self, When};
use hud_kit_core::views::firefight as kit;

use super::{Mode, Scope, lives_of};

/// A text line's height: font 6's (`hud_kit_core::plate::LINE`). The kit
/// claims a text's whole line, so the lines are a whole line apart.
pub const LINE: i16 = plate::LINE;
/// Where the words end, left of the frame's right edge: where the plate's
/// own text lines end (`frame-001400.jpg`: `Holdout` ends at 888 of 960,
/// the frame's edge at 898, 1.296 screen pixels a HUD pixel).
pub const END: i16 = plate::TEXT_END;
/// Where a picture's cell ends, left of the frame's right edge: a pixel
/// right of the words, for a picture's ink is a pixel inside its cell
/// (`font::skulls`).
pub const CELL_END: i16 = END - 1;
/// The room each line of words has: its widest words in font 6
/// (`h2 font conduit-13 "Enemies 999"` and so on give the width in
/// pixels): `999`, `Enemies 999`, `Wave 16 of 16`,
/// `Set 256  Round 12 of 12` and `Set 256`.
pub const LIVES_W: i16 = 27;
pub const ENEMIES_W: i16 = 85;
pub const WAVE_W: i16 = 92;
pub const ROUND_W: i16 = 156;
pub const SET_W: i16 = 51;
/// Between two readouts on a line: a little over a digit.
pub const GAP: i16 = 10;
/// The lives' mark, wide and tall, and its gap from the count.
pub const LIFE: i16 = kit::LIFE_PICTURE;
pub const LIFE_GAP: i16 = 2;
/// How far under a line's top font 6's capitals begin (rows 5 to 16 of
/// the 21): the mark's top, so the mark stands on the count's baseline.
pub const INK_DOWN: i16 = 5;
/// A pip's height, how far under the upper line's top the pips begin (a
/// pip is the height of a capital, a row lower), and a round's and a
/// wave's pip's width.
pub const PIP: i16 = kit::PIP_PICTURE;
pub const PIP_DOWN: i16 = 6;
pub const ROUND_PIP_W: i16 = kit::Pip::Round.width() as i16;
pub const WAVE_PIP_W: i16 = kit::Pip::Wave.width() as i16;
/// Between the wave pips, the round pips and the set's words.
pub const GROUP_GAP: i16 = 6;
/// A skull's badge, wide and tall: a place of the row.
pub const SKULL: i16 = kit::SKULL_PICTURE;
/// Where each piece ends, left of the frame's right edge: the lives'
/// count left of its mark, the enemies a [`GAP`] left of the widest
/// count, the round's words a gap left of the widest wave words, the
/// round pips a [`GROUP_GAP`] left of the five wave pips and the set's
/// words a group's gap left of the three round pips.
pub const LIVES_END: i16 = CELL_END + LIFE + LIFE_GAP;
pub const ENEMIES_END: i16 = LIVES_END + LIVES_W + GAP;
pub const ROUND_END: i16 = END + WAVE_W + GAP;
pub const ROUND_PIPS_END: i16 = CELL_END + WAVE_PIP_W * kit::WAVE_PIPS as i16 + GROUP_GAP;
pub const SET_END: i16 = ROUND_PIPS_END + ROUND_PIP_W * kit::ROUND_PIPS as i16 + GROUP_GAP;
/// The largest lives and enemies the lines show.
pub const LIVES_MAX: u16 = 999;
pub const ENEMIES_MAX: u16 = 999;
/// The widest banner, in characters: the longest skull name and " ON".
pub const BANNER_CHARS: usize = 23;
/// The skulls that have a picture, by slot: the row shows the ones on in
/// this order. Slot 6 is Iron, which has no session skull yet.
pub const SKULL_SLOTS: [Option<Skull>; 7] = [
    Some(Skull::Ghost),
    Some(Skull::Catch),
    Some(Skull::BlackEye),
    Some(Skull::Thunderstorm),
    Some(Skull::Famine),
    Some(Skull::Mythic),
    None,
];
/// The elements' ids, the kit's own: the lives' count and mark, the
/// enemies, the wave's and the round's words, the set's, the round and
/// wave pips and the skull row's places (each from the right), the banner.
pub const LIVES: &str = kit::LIVES;
pub const LIVES_ICON: &str = kit::LIVES_ICON;
pub const ENEMIES: &str = kit::ENEMIES;
pub const WAVE: &str = kit::WAVE;
pub const ROUND: &str = kit::ROUND;
pub const SET: &str = kit::SET;
pub const BANNER: &str = kit::BANNER;
pub const ROUND_PIP_IDS: [&str; kit::ROUND_PIPS] = kit::ROUNDS;
pub const WAVE_PIP_IDS: [&str; kit::WAVE_PIPS] = kit::WAVES;
pub const SKULL_IDS: [&str; 7] = kit::SKULLS;
/// How far above the frame's bottom the game draws its timed centred
/// line, the banner (`hud_kit::preview::BANNER_UP`; E `0x0024d554`).
pub const BANNER_UP: i16 = 40;

/// A rectangle in viewport pixels, from its top left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i16,
    pub y: i16,
    pub w: i16,
    pub h: i16,
}

impl Rect {
    pub const fn new(x: i16, y: i16, w: i16, h: i16) -> Rect {
        Rect { x, y, w, h }
    }
    pub const fn right(&self) -> i16 {
        self.x + self.w
    }
    pub const fn bottom(&self) -> i16 {
        self.y + self.h
    }
    /// The two share area; touching edges do not.
    pub fn overlaps(&self, o: &Rect) -> bool {
        self.w > 0
            && self.h > 0
            && o.w > 0
            && o.h > 0
            && self.x < o.right()
            && o.x < self.right()
            && self.y < o.bottom()
            && o.y < self.bottom()
    }
    /// The whole of `self` is inside `outer`.
    pub fn inside(&self, outer: &Rect) -> bool {
        self.x >= outer.x
            && self.y >= outer.y
            && self.right() <= outer.right()
            && self.bottom() <= outer.bottom()
    }
}

/// One of Halo 2's own HUD pieces, where it is on a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub name: &'static str,
    /// When the game draws it. The Firefight block stays off every piece
    /// but the talking player's, which [`Screen::retail`] leaves out.
    pub when: When,
    pub rect: Rect,
}

/// The viewport a viewer has: the whole screen, a split-screen half or a
/// quarter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// 640x480.
    Full,
    /// 640x240: two players.
    Half,
    /// 320x240: three or four players.
    Quarter,
}

impl Screen {
    pub const ALL: [Screen; 3] = [Screen::Full, Screen::Half, Screen::Quarter];

    /// The retail frame (the safe area the HUD draws in): x 48..592,
    /// y 36..444 at full size, scaled with the viewport.
    pub fn frame(self) -> Rect {
        match self {
            Screen::Full => Rect::new(48, 36, 544, 408),
            Screen::Half => Rect::new(48, 18, 544, 204),
            Screen::Quarter => Rect::new(24, 18, 272, 204),
        }
    }

    /// The kit's name for the screen.
    pub fn mode(self) -> hud_kit_core::Mode {
        match self {
            Screen::Full => hud_kit_core::Mode::Full,
            Screen::Half => hud_kit_core::Mode::Half,
            Screen::Quarter => hud_kit_core::Mode::Quarter,
        }
    }

    /// Halo 2's own HUD pieces the Firefight block stays off: the weapon,
    /// the grenades, the tracker with the shield over it, and every widget
    /// of the score plate a game may draw (`hud_kit_core::plate::pieces`:
    /// the two score rows, the variant's name and the time left), each from
    /// its own corner of the frame.
    ///
    /// The first three are measured on the frames of lab run 0156
    /// (`play-6`), as the darkest value of each pixel over every 24th frame
    /// from `frame-000000.jpg` to `frame-002620.jpg`, which leaves what the
    /// game draws in every frame: at 640 by 480 the weapon's panel and
    /// rounds are (489, 36) to (592, 77), the grenades (52, 36) to
    /// (151, 55), and the tracker's rim (47, 360) to (131, 443) with the
    /// shield's band above it from 346. No frame of a split screen exists:
    /// a split screen is given the full screen's sizes at the same corners,
    /// which is the larger case, and the kit's `retail` check places the
    /// tags' own split-screen widgets (`hud_kit::check`).
    pub fn retail(self) -> Vec<Piece> {
        let f = self.frame();
        let mut out = vec![
            Piece {
                name: "weapon",
                when: When::Always,
                rect: Rect::new(f.right() - 103, f.y, 103, 41),
            },
            Piece {
                name: "grenades",
                when: When::Always,
                rect: Rect::new(f.x + 4, f.y, 99, 19),
            },
            Piece {
                name: "tracker",
                when: When::Always,
                rect: Rect::new(f.x - 1, f.bottom() - 98, 84, 97),
            },
        ];
        for p in plate::pieces(self.mode()) {
            if p.when == When::Talking {
                continue;
            }
            let [x0, y0, x1, y1] = p.rect;
            out.push(Piece {
                name: p.name,
                when: p.when,
                rect: Rect::new(f.right() + x0, f.bottom() + y0, x1 - x0, y1 - y0),
            });
        }
        out
    }

    /// The plate's top above the frame's bottom, with every piece a game
    /// may draw: the time left's line, 70 (56 in a quarter).
    pub fn plate_top(self) -> i16 {
        plate::top(self.mode(), |w| w != When::Talking)
    }

    /// The screen of `users` local players: one has the whole screen, two
    /// a half each, three or four a quarter each.
    pub fn for_users(users: u32) -> Screen {
        match users {
            0 | 1 => Screen::Full,
            2 => Screen::Half,
            _ => Screen::Quarter,
        }
    }

    /// A quarter draws the block one plate line lower, with no words for
    /// the round and no banner.
    fn small(self) -> bool {
        self == Screen::Quarter
    }
}

/// A place's number in `ids`: which pip or which place of the skull row
/// `id` is, from the right.
fn place(ids: &[&str], id: &str) -> Option<i16> {
    ids.iter().position(|i| *i == id).map(|i| i as i16)
}

/// An element's slot: fixed for the screen, whatever the state. The lower
/// line's top is a line above the plate's top and the upper line's a line
/// above that; the skull row stands on the upper line. Words have their
/// line at the room of their widest; a picture has its cell. The wave's
/// words end at [`END`] and the pictures at [`CELL_END`]; the rest stand
/// left of them ([`LIVES_END`] and the others). None for the round's
/// words in a quarter, and for an id that has no slot (the banner's,
/// which the game places).
pub fn slot(id: &str, screen: Screen) -> Option<Rect> {
    let f = screen.frame();
    let lower = screen.plate_top() + LINE;
    let upper = lower + LINE;
    // Each as its right end left of the frame's right edge, its top above
    // the frame's bottom, and its size.
    let (end, top, w, h) = match id {
        LIVES => (LIVES_END, lower, LIVES_W, LINE),
        LIVES_ICON => (CELL_END, lower - INK_DOWN, LIFE, LIFE),
        ENEMIES => (ENEMIES_END, lower, ENEMIES_W, LINE),
        WAVE => (END, upper, WAVE_W, LINE),
        ROUND if !screen.small() => (ROUND_END, upper, ROUND_W, LINE),
        SET => (SET_END, upper, SET_W, LINE),
        id => {
            if let Some(j) = place(&WAVE_PIP_IDS, id) {
                (CELL_END + WAVE_PIP_W * j, upper - PIP_DOWN, WAVE_PIP_W, PIP)
            } else if let Some(j) = place(&ROUND_PIP_IDS, id) {
                (ROUND_PIPS_END + ROUND_PIP_W * j, upper - PIP_DOWN, ROUND_PIP_W, PIP)
            } else if let Some(k) = place(&SKULL_IDS, id) {
                (CELL_END + SKULL * k, upper + SKULL, SKULL, SKULL)
            } else {
                return None;
            }
        }
    };
    Some(Rect::new(f.right() - end - w, f.bottom() - top, w, h))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    /// One picture of a run: a skull's badge, a pip, the lives' mark.
    Gauge,
    /// The game's own timed centred line: the game places it, so it has a
    /// point and no extent here.
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Normal,
    /// The last life: it blinks as it appears.
    Last,
    /// The warning style: no lives left.
    Warning,
}

/// One element for one viewer. A hidden element keeps its rectangle: no
/// element ever moves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    pub id: &'static str,
    pub kind: Kind,
    pub rect: Rect,
    pub shown: bool,
    /// A text element's words, right-justified in its rectangle.
    pub text: String,
    /// A gauge's picture, as its step in the kit's run: a place of the
    /// skull row has its skull's slot and one (`kit::SKULL_GLYPHS`), a pip
    /// its [`kit::Step`], the lives' mark 1 filled and 0 hollow.
    pub step: u8,
    pub look: Look,
}

/// The lives' count and look for `n` lives.
pub fn lives_text(n: u16) -> (String, Look) {
    let look = match n {
        0 => Look::Warning,
        1 => Look::Last,
        _ => Look::Normal,
    };
    (n.min(LIVES_MAX).to_string(), look)
}

/// The enemies' words: those alive and still to come in the wave.
pub fn enemies_text(left: u16) -> String {
    format!("Enemies {}", left.min(ENEMIES_MAX))
}

/// Whether the round and the wave are pips: no bonus round is on, and the
/// definition has no more rounds than round pips and no more waves a
/// round than wave pips. Else they are words in the pips' place.
pub fn as_pips(m: &Mode) -> bool {
    m.bonus_left == 0
        && (1..=kit::ROUND_PIPS).contains(&usize::from(m.rounds))
        && (1..=kit::WAVE_PIPS).contains(&usize::from(m.waves))
}

/// The wave's words: the wave of the round, or a bonus round's clock.
pub fn wave_text(m: &Mode) -> String {
    if m.bonus_left > 0 {
        let secs = u32::from(m.bonus_left).div_ceil(super::banners::TICKS_PER_SECOND.into());
        return format!("Bonus {}:{:02}", secs / 60, secs % 60);
    }
    format!("Wave {} of {}", u16::from(m.wave) + 1, m.waves)
}

/// The set's words, beside the round pips where the sets repeat.
pub fn set_text(m: &Mode) -> String {
    format!("Set {}", u16::from(m.set) + 1)
}

/// The round's words: the round of the set, after the set's words where
/// the sets repeat.
pub fn round_text(m: &Mode) -> String {
    let round = format!("Round {} of {}", u16::from(m.round) + 1, m.rounds);
    if m.endless {
        format!("{}  {round}", set_text(m))
    } else {
        round
    }
}

/// Which skulls are on, by slot ([`SKULL_SLOTS`]).
pub fn skulls_on(m: &Mode) -> [bool; 7] {
    SKULL_SLOTS.map(|skull| skull.is_some_and(|s| m.skulls & (1 << s as u8) != 0))
}

/// The widest words a line's slot has room for (the kit's `longest`).
pub fn longest(id: &str) -> Option<&'static str> {
    match id {
        LIVES => Some(kit::LIVES_LONGEST),
        ENEMIES => Some(kit::ENEMIES_LONGEST),
        WAVE => Some(kit::WAVE_LONGEST),
        ROUND => Some(kit::ROUND_LONGEST),
        SET => Some(kit::SET_LONGEST),
        _ => None,
    }
}

/// The elements for `m` as the player at roster slot `local` sees them in
/// `scope` on `screen`, with the banner's words if one is up. Always the
/// same elements for a screen, in [`IDS`] order; a hidden one keeps its
/// place. A quarter has no words for the round.
///
/// The skulls on are packed from the right in slot order
/// (`kit::packed`), so the row has no gap. The round and the wave are
/// pips ([`as_pips`], `kit::pips`) with the set's words beside them, or
/// words in the same place; never both.
pub fn layout(
    m: &Mode,
    local: u8,
    scope: Scope,
    screen: Screen,
    banner: Option<&str>,
) -> Vec<Element> {
    let f = screen.frame();
    let block = scope != Scope::Monitor;
    let on = !m.stage.over();
    let words = |id: &'static str, shown: bool, text: String, look: Look| {
        slot(id, screen).map(|rect| Element {
            id,
            kind: Kind::Text,
            rect,
            shown,
            text,
            step: 0,
            look,
        })
    };
    let picture = |id: &'static str, shown: bool, step: u8, look: Look| {
        slot(id, screen).map(|rect| Element {
            id,
            kind: Kind::Gauge,
            rect,
            shown,
            text: String::new(),
            step,
            look,
        })
    };
    let mut out = Vec::with_capacity(IDS.len());

    // What is left: the viewer's lives in a match, beside their mark, and
    // the wave's enemies while a wave is on.
    let own = lives_of(m, local).filter(|_| block && scope == Scope::Match && on);
    let (count, look) = lives_text(own.unwrap_or(0));
    out.extend(words(LIVES, own.is_some(), count, look));
    let left = u8::from(own.is_some_and(|n| n > 0));
    out.extend(picture(LIVES_ICON, own.is_some(), left, look));
    let fighting = block && m.stage.wave_on() && m.bonus_left == 0;
    out.extend(words(ENEMIES, fighting, enemies_text(m.left), Look::Normal));

    // Where the match is: the round and the wave as pips with the set
    // beside them, or as words (a bonus round's clock in the wave's place).
    let here = block && on;
    let pips = as_pips(m);
    out.extend(words(WAVE, here && !pips, wave_text(m), Look::Normal));
    out.extend(words(ROUND, here && !pips, round_text(m), Look::Normal));
    out.extend(words(SET, here && pips && m.endless, set_text(m), Look::Normal));
    let pip = |id: &'static str, step: Option<kit::Step>| {
        picture(id, here && pips && step.is_some(), step.map_or(0, |s| s as u8), Look::Normal)
    };
    let rounds: [Option<kit::Step>; kit::ROUND_PIPS] = kit::pips(m.round, m.rounds);
    for (id, step) in ROUND_PIP_IDS.into_iter().zip(rounds) {
        out.extend(pip(id, step));
    }
    let waves: [Option<kit::Step>; kit::WAVE_PIPS] = kit::pips(m.wave, m.waves);
    for (id, step) in WAVE_PIP_IDS.into_iter().zip(waves) {
        out.extend(pip(id, step));
    }

    // The skulls on: place `k` of the row shows the `k`th of them.
    for (id, skull) in SKULL_IDS.into_iter().zip(kit::packed(skulls_on(m))) {
        let step = skull.map_or(0, |slot| slot as u8 + 1);
        out.extend(picture(id, block && skull.is_some(), step, Look::Normal));
    }

    // The game's timed line: centred across the frame, the game's own
    // distance above its bottom.
    out.push(Element {
        id: BANNER,
        kind: Kind::Line,
        rect: Rect::new(f.x + f.w / 2, f.bottom() - BANNER_UP, 0, 0),
        shown: banner.is_some() && !screen.small(),
        text: banner.unwrap_or("").to_owned(),
        step: 0,
        look: Look::Normal,
    });
    out
}

/// The round and the wave as words stand where the pips and the set's
/// words do: `a` and `b` are one of each, which never show together
/// ([`as_pips`]).
fn alternates(a: &str, b: &str) -> bool {
    let words = |id: &str| id == WAVE || id == ROUND;
    let pips = |id: &str| id == SET || ROUND_PIP_IDS.contains(&id) || WAVE_PIP_IDS.contains(&id);
    (words(a) && pips(b)) || (pips(a) && words(b))
}

/// What is wrong with `elements` on `screen`: an element outside the
/// frame, on one of Halo 2's own pieces ([`Screen::retail`], the plate's
/// second row and time left included) or on another, a repeated id, an
/// element off its slot, words wider than their slot's. Hidden elements
/// are held to it too: a slot is checked for every state it may show.
/// The one pair that may share a place is the round or the wave as words
/// and a pip or the set's words, and only while one of the two is hidden.
/// Empty when the layout is sound.
pub fn check(screen: Screen, elements: &[Element]) -> Vec<String> {
    let mut bad = Vec::new();
    let f = screen.frame();
    let retail = screen.retail();
    for (i, e) in elements.iter().enumerate() {
        if elements[..i].iter().any(|o| o.id == e.id) {
            bad.push(format!("{}: id repeated", e.id));
        }
        if !e.rect.inside(&f) {
            bad.push(format!("{}: {:?} outside the frame {f:?}", e.id, e.rect));
        }
        for p in &retail {
            if e.rect.overlaps(&p.rect) {
                bad.push(format!(
                    "{}: {:?} overlaps the retail {} {:?}",
                    e.id, e.rect, p.name, p.rect
                ));
            }
        }
        for o in &elements[..i] {
            let apart = alternates(e.id, o.id) && !(e.shown && o.shown);
            if e.rect.overlaps(&o.rect) && !apart {
                bad.push(format!("{} overlaps {}", e.id, o.id));
            }
        }
        if e.kind != Kind::Line && slot(e.id, screen) != Some(e.rect) {
            bad.push(format!("{}: off its slot", e.id));
        }
        if e.kind == Kind::Text {
            let room = longest(e.id).map_or(0, |t| t.chars().count());
            if e.text.chars().count() > room {
                bad.push(format!("{}: {:?} is wider than its slot", e.id, e.text));
            }
        }
    }
    bad
}

/// The ids, in the order [`layout`] makes them (the kit's draw order); a
/// quarter has no words for the round.
pub const IDS: [&str; 22] = kit::IDS;
