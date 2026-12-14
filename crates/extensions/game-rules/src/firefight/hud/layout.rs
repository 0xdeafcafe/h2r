//! The Firefight HUD's layout (docs/formats/firefight/firefight.md, "The HUD"): where
//! each element sits in a viewer's viewport, from the mode blob alone, and
//! the checks that no element sits on one of Halo 2's own.
//!
//! Halo 2 keeps the weapon top right, the grenades top left, the shield and
//! tracker bottom left and the game type's score plate bottom right. The
//! Firefight block is two lines of words over the plate, in the plate's own
//! font and ending where the plate's own text ends:
//!
//! ```text
//!                             [s][s][s]     the skulls on
//!      Set 2  Round 2 of 3   Wave 3 of 5    where the match is
//!               Enemies 12       Lives 4    what is left
//!                               (5:00)      the plate: time left, with a limit
//!                               Holdout     the plate: the variant's name
//!              110 [e][===========] <       the plate: the score rows
//! ```
//!
//! Every readout is a word and its number, so each says what it is. The
//! plate shows the score, so the block has no score line. [`layout`] is a
//! pure function of a [`Mode`], the viewer's roster slot, the [`Scope`] and
//! the [`Screen`]; the HUD kit's `firefight` HUD draws these elements at the
//! same places (`content/modes/huds/firefight.hud.yaml`) and [`check`] holds
//! them off Halo 2's own.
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
/// Where the lines end, left of the frame's right edge: where the plate's
/// own text lines end (`frame-001400.jpg`: `Holdout` ends at 888 of 960,
/// the frame's edge at 898, 1.296 screen pixels a HUD pixel).
pub const END: i16 = plate::TEXT_END;
/// The room each readout has: its widest words in font 6
/// (`h2 font conduit-13 "Lives 999"` and so on give the width in pixels).
pub const LIVES_W: i16 = 64;
pub const ENEMIES_W: i16 = 85;
pub const WAVE_W: i16 = 92;
pub const ROUND_W: i16 = 156;
/// Between two readouts on a line: a little over a digit.
pub const GAP: i16 = 10;
/// A skull's picture, the pitch of the slots, and the row's gap over the
/// upper line.
pub const SKULL: i16 = 14;
pub const SKULL_PITCH: i16 = 16;
pub const SKULL_GAP: i16 = 1;
/// The lives line at one life: it blinks as it appears.
pub const LAST_LIFE: &str = "Last life";
/// The largest lives and enemies the lines show.
pub const LIVES_MAX: u16 = 999;
pub const ENEMIES_MAX: u16 = 999;
/// The widest banner, in characters: the longest skull name and " ON".
pub const BANNER_CHARS: usize = 23;
/// The skull slots: one per skull, by slot, fixed for the HUD's life.
/// Slot 6 is Iron, which has no session skull yet.
pub const SKULL_SLOTS: [Option<Skull>; 7] = [
    Some(Skull::Ghost),
    Some(Skull::Catch),
    Some(Skull::BlackEye),
    Some(Skull::Thunderstorm),
    Some(Skull::Famine),
    Some(Skull::Mythic),
    None,
];
/// The elements' ids: the four readouts, the seven skull slots, the banner.
pub const LIVES: &str = "lives";
pub const ENEMIES: &str = "enemies";
pub const WAVE: &str = "wave";
pub const ROUND: &str = "round";
pub const BANNER: &str = "banner";
pub const SKULL_IDS: [&str; 7] = [
    "skull_0", "skull_1", "skull_2", "skull_3", "skull_4", "skull_5", "skull_6",
];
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

    /// Whether the whole block is drawn: a quarter drops the round, the
    /// skulls and the banner, and keeps the lives, the enemies and the wave.
    fn small(self) -> bool {
        self == Screen::Quarter
    }
}

/// A readout's slot: its line at the room of its widest words, fixed for
/// the screen, whatever the state. The lower line's top is a line above
/// the plate's top; the lives and the wave end at [`END`], the enemies and
/// the round a [`GAP`] left of them. None for the round in a quarter, and
/// for an id that is not a readout's.
pub fn slot(id: &str, screen: Screen) -> Option<Rect> {
    let f = screen.frame();
    let (end, row, w) = match id {
        LIVES => (END, 0, LIVES_W),
        ENEMIES => (END + LIVES_W + GAP, 0, ENEMIES_W),
        WAVE => (END, 1, WAVE_W),
        ROUND if !screen.small() => (END + WAVE_W + GAP, 1, ROUND_W),
        _ => return None,
    };
    let top = screen.plate_top() + LINE * (row + 1);
    Some(Rect::new(f.right() - end - w, f.bottom() - top, w, LINE))
}

/// The slot of skull slot `i`: fixed for the screen, whatever the state,
/// in a row over the upper line, right to left from where the lines end.
/// None in a quarter, which draws no skulls.
pub fn skull_slot(i: usize, screen: Screen) -> Option<Rect> {
    if screen.small() {
        return None;
    }
    let f = screen.frame();
    let top = screen.plate_top() + LINE * 2 + SKULL_GAP + SKULL;
    let right = f.right() - END - SKULL_PITCH * i as i16;
    Some(Rect::new(right - SKULL, f.bottom() - top, SKULL, SKULL))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Gauge,
    /// The game's own timed centred line: the game places it, so it has a
    /// point and no extent here.
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Normal,
    /// The warning style: no lives left.
    Warning,
}

/// One element for one viewer. A hidden element keeps its rectangle: no
/// readout and no skull ever moves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    pub id: &'static str,
    pub kind: Kind,
    pub rect: Rect,
    pub shown: bool,
    /// A text element's words, right-justified in its rectangle.
    pub text: String,
    pub look: Look,
}

/// The lives' words and look for `n` lives.
pub fn lives_text(n: u16) -> (String, Look) {
    match n {
        0 => ("No lives".into(), Look::Warning),
        1 => (LAST_LIFE.into(), Look::Normal),
        n => (format!("Lives {}", n.min(LIVES_MAX)), Look::Normal),
    }
}

/// The enemies' words: those alive and still to come in the wave.
pub fn enemies_text(left: u16) -> String {
    format!("Enemies {}", left.min(ENEMIES_MAX))
}

/// The wave's words: the wave of the round, or a bonus round's clock.
pub fn wave_text(m: &Mode) -> String {
    if m.bonus_left > 0 {
        let secs = u32::from(m.bonus_left).div_ceil(super::banners::TICKS_PER_SECOND.into());
        return format!("Bonus {}:{:02}", secs / 60, secs % 60);
    }
    format!("Wave {} of {}", u16::from(m.wave) + 1, m.waves)
}

/// The round's words: the round of the set, after the set's number where
/// the sets repeat.
pub fn round_text(m: &Mode) -> String {
    let round = format!("Round {} of {}", u16::from(m.round) + 1, m.rounds);
    if m.endless {
        format!("Set {}  {round}", u16::from(m.set) + 1)
    } else {
        round
    }
}

/// The widest words a readout's slot has room for (the kit's `longest`).
pub fn longest(id: &str) -> Option<&'static str> {
    match id {
        LIVES => Some(kit::LIVES_LONGEST),
        ENEMIES => Some(kit::ENEMIES_LONGEST),
        WAVE => Some(kit::WAVE_LONGEST),
        ROUND => Some(kit::ROUND_LONGEST),
        _ => None,
    }
}

/// The elements for `m` as the player at roster slot `local` sees them in
/// `scope` on `screen`, with the banner's words if one is up. Always the
/// same elements for a screen, in [`IDS`] order; a hidden one keeps its
/// place. A quarter has no round and no skull slots.
pub fn layout(
    m: &Mode,
    local: u8,
    scope: Scope,
    screen: Screen,
    banner: Option<&str>,
) -> Vec<Element> {
    let f = screen.frame();
    let small = screen.small();
    let block = scope != Scope::Monitor;
    let on = !m.stage.over();
    let bonus = m.bonus_left > 0;
    let mut out = Vec::with_capacity(IDS.len());
    let mut line = |id: &'static str, text: String, shown: bool, look: Look| {
        if let Some(rect) = slot(id, screen) {
            out.push(Element {
                id,
                kind: Kind::Text,
                rect,
                shown,
                text,
                look,
            });
        }
    };

    // What is left: the viewer's lives in a match, and the wave's enemies
    // while a wave is on.
    let own = lives_of(m, local).filter(|_| block && scope == Scope::Match && on);
    let (words, look) = lives_text(own.unwrap_or(0));
    line(LIVES, words, own.is_some(), look);
    let fighting = block && m.stage.wave_on() && !bonus;
    line(ENEMIES, enemies_text(m.left), fighting, Look::Normal);
    // Where the match is: the wave (a bonus round's clock in its place) and
    // the round.
    line(WAVE, wave_text(m), block && on, Look::Normal);
    line(ROUND, round_text(m), block && on, Look::Normal);

    for (i, skull) in SKULL_SLOTS.iter().enumerate() {
        let Some(rect) = skull_slot(i, screen) else {
            continue;
        };
        out.push(Element {
            id: SKULL_IDS[i],
            kind: Kind::Gauge,
            rect,
            shown: block && skull.is_some_and(|s| m.skulls & (1 << s as u8) != 0),
            text: String::new(),
            look: Look::Normal,
        });
    }

    // The game's timed line: centred across the frame, the game's own
    // distance above its bottom.
    out.push(Element {
        id: BANNER,
        kind: Kind::Line,
        rect: Rect::new(f.x + f.w / 2, f.bottom() - BANNER_UP, 0, 0),
        shown: banner.is_some() && !small,
        text: banner.unwrap_or("").to_owned(),
        look: Look::Normal,
    });
    out
}

/// What is wrong with `elements` on `screen`: an element outside the
/// frame, on one of Halo 2's own pieces ([`Screen::retail`], the plate's
/// second row and time left included) or on another, a repeated id, a
/// readout or a skull off its slot, words wider than their slot's. Hidden
/// elements are held to it too: a slot is checked for every state it may
/// show. Empty when the layout is sound.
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
            if e.rect.overlaps(&o.rect) {
                bad.push(format!("{} overlaps {}", e.id, o.id));
            }
        }
        if let Some(n) = SKULL_IDS.iter().position(|id| *id == e.id) {
            if skull_slot(n, screen) != Some(e.rect) {
                bad.push(format!("{}: off its slot", e.id));
            }
        }
        if e.kind == Kind::Text {
            if slot(e.id, screen) != Some(e.rect) {
                bad.push(format!("{}: off its slot", e.id));
            }
            let room = longest(e.id).map_or(0, |t| t.chars().count());
            if e.text.chars().count() > room {
                bad.push(format!("{}: {:?} is wider than its slot", e.id, e.text));
            }
        }
    }
    bad
}

/// The ids, in the order [`layout`] makes them (the kit's draw order); a
/// quarter has no round and no skull slots.
pub const IDS: [&str; 12] = [
    LIVES,
    ENEMIES,
    WAVE,
    ROUND,
    SKULL_IDS[0],
    SKULL_IDS[1],
    SKULL_IDS[2],
    SKULL_IDS[3],
    SKULL_IDS[4],
    SKULL_IDS[5],
    SKULL_IDS[6],
    BANNER,
];
