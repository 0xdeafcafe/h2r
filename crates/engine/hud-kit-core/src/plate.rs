//! Halo 2's score plate: where the scoreboard `nhdt` (`ui\hud\scoreboard`)
//! draws at the frame's bottom right in a multiplayer game, in each screen
//! mode (docs/formats/firefight/notes/2026-12-14-score-plate.md has the tag's
//! records, the frames and how to read them again).
//!
//! Every offset is the tag's own, from anchor 3 (the frame's bottom right
//! corner), read from `coagulation.map` on the disc. The frames of a match
//! agree with them (lab run 0156, `play-6`, `frame-000030.jpg` to
//! `frame-002620.jpg`, 960 by 622, 1.296 screen pixels a HUD pixel): the
//! bar's rows are 410.5 to 426 of 480 for the tag's -34, the emblem's left
//! edge is 101 from the frame's right, the variant name's ink starts at
//! 392.8 for the tag's -56 and font 6's five rows of lead, and the score's
//! digits end 103 from the right. A sprite's size is not in the tag: the
//! bar's and the emblem's are from the same frames.
//!
//! A HUD of ours that sits over the plate ([`crate::Describe::over_plate`])
//! is checked against these by the kit (`hud_kit::check`, the `retail`
//! check) and drawn over them in the kit's pictures; the Firefight layout
//! checks its own rectangles against them
//! (`game_rules::firefight::hud::layout::check`).

use crate::Mode;

/// A line of font 6 (`conduit-13`), the font of the plate's texts and of a
/// kit text: `h2 font conduit-13 <text>` is 21 rows high. Capitals and
/// digits fill rows 5 to 16 and a descender reaches row 19, which is why
/// the plate sets its own two text lines only 14 apart.
pub const LINE: i16 = 21;
/// A digit's advance in font 6: `0123456789` is 90 wide, and `110` on the
/// plate is 25 HUD pixels of ink in `frame-001400.jpg`.
pub const DIGIT: i16 = 9;

/// A score row's height: the bar's rows 532 to 551 of `frame-001400.jpg`.
pub const ROW: i16 = 16;
/// The two score rows' tops above the corner (`player_score` at -34 and
/// `other_player_score` at -16; each rides 18 down or up on the widget's
/// second input, so the two swap and never leave these two places). A
/// player with no rival has the upper row alone, as in every frame of the
/// run.
pub const ROWS_UP: [i16; 2] = [34, 16];
/// The bars' left edge from the corner (-84). The bar ends 6 short of the
/// corner and `player_arrow` fills the rest.
pub const BAR_LEFT: i16 = 84;
/// The emblems' left edge (-101; -21 in a quarter, which draws no bar) and
/// their size: the tag halves a 32 pixel emblem.
pub const EMBLEM_LEFT: [i16; 2] = [101, 21];
pub const EMBLEM: i16 = 16;
/// Where a score's digits end (-103; -23 in a quarter) and its line's top
/// above its row's (the text is at -36 for the row at -34).
pub const SCORE_END: [i16; 2] = [103, 23];
pub const SCORE_LEAD: i16 = 2;
/// The digits a score is given room for.
pub const SCORE_DIGITS: i16 = 7;
/// Where the plate's text lines end (-6): the bar's right end too.
pub const TEXT_END: i16 = 6;
/// The variant's name: its line's top above the corner (-56). A quarter
/// does not draw it (the tag puts it off the screen).
pub const NAME_UP: i16 = 56;
/// The time left, in a game with a time limit: -70, and -56 in a quarter.
pub const TIME_UP: [i16; 2] = [70, 56];
/// The characters a variant's or a player's name is given room for.
pub const NAME_CHARS: i16 = 16;
/// The talking player's name (ends at -22, top -88) and its icon (-20,
/// -86), drawn while a player talks. No frame shows them and voice is not
/// built (docs/platform/voice/live-voice.md), so the icon's size is assumed
/// an emblem's.
pub const TALKER_END: i16 = 22;
pub const TALKER_UP: i16 = 88;
pub const TALKER_ICON: [i16; 2] = [20, 86];

/// When the game draws a piece of the plate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// In every multiplayer game.
    Always,
    /// While another player or team has a score: the second row.
    Rival,
    /// In a game with a time limit.
    TimeLimit,
    /// While a player talks.
    Talking,
}

/// One widget of the plate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// The widget's name in the tag.
    pub name: &'static str,
    pub when: When,
    /// `[x0, y0, x1, y1]` from the frame's bottom right corner, ends
    /// exclusive. A text's is its line at the room it is given.
    pub rect: [i16; 4],
    /// What a text shows in a picture of ours; none for art.
    pub sample: Option<&'static str>,
}

/// The plate's widgets in `mode`. A half screen places them as the full
/// screen does; a quarter draws the emblems, the scores and the time left.
pub fn pieces(mode: Mode) -> Vec<Piece> {
    let quarter = mode == Mode::Quarter;
    let q = usize::from(quarter);
    let piece = |name, when, rect| Piece { name, when, rect, sample: None };
    let text = |name, when, end: i16, up: i16, wide: i16, sample| Piece {
        name,
        when,
        rect: [-end - wide, -up, -end, LINE - up],
        sample: Some(sample),
    };
    let mut out = Vec::new();
    let rows = [
        ("player_score", "player_emblem", When::Always, "110"),
        ("other_player_score", "other_player_emblem", When::Rival, "95"),
    ];
    for ((bar, emblem, when, sample), up) in rows.into_iter().zip(ROWS_UP) {
        if !quarter {
            out.push(piece(bar, when, [-BAR_LEFT, -up, 0, ROW - up]));
        }
        let left = -EMBLEM_LEFT[q];
        out.push(piece(emblem, when, [left, -up, left + EMBLEM, ROW - up]));
        out.push(text(bar, when, SCORE_END[q], up + SCORE_LEAD, SCORE_DIGITS * DIGIT, sample));
    }
    let name = NAME_CHARS * DIGIT;
    if !quarter {
        out.push(text("variant_name", When::Always, TEXT_END, NAME_UP, name, "Firefight"));
    }
    out.push(text("time_left", When::TimeLimit, TEXT_END, TIME_UP[q], 5 * DIGIT, "5:00"));
    if !quarter {
        out.push(text("talking_player", When::Talking, TALKER_END, TALKER_UP, name, "Player"));
        let [x, y] = TALKER_ICON;
        out.push(piece("talking_player_icon", When::Talking, [-x, -y, EMBLEM - x, EMBLEM - y]));
    }
    out
}

/// The plate's top above the corner in `mode` with the pieces `shown`
/// keeps: the highest row a HUD over the plate must stay above.
pub fn top(mode: Mode, shown: impl Fn(When) -> bool) -> i16 {
    pieces(mode)
        .iter()
        .filter(|p| shown(p.when))
        .map(|p| -p.rect[1])
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tag's offsets: the rows at -34 and -16, the name at -56, the time
    /// left at -70 (a quarter: -56, with no name and no bar).
    #[test]
    fn the_pieces_are_the_tags_offsets() {
        let at = |mode, name: &str, text: bool| {
            pieces(mode)
                .into_iter()
                .find(|p| p.name == name && p.sample.is_some() == text)
                .map(|p| p.rect)
        };
        assert_eq!(at(Mode::Full, "player_score", false), Some([-84, -34, 0, -18]));
        assert_eq!(at(Mode::Full, "other_player_score", false), Some([-84, -16, 0, 0]));
        assert_eq!(at(Mode::Full, "player_emblem", false), Some([-101, -34, -85, -18]));
        assert_eq!(at(Mode::Full, "player_score", true), Some([-166, -36, -103, -15]));
        assert_eq!(at(Mode::Full, "variant_name", true), Some([-150, -56, -6, -35]));
        assert_eq!(at(Mode::Full, "time_left", true), Some([-51, -70, -6, -49]));
        assert_eq!(at(Mode::Full, "talking_player", true), Some([-166, -88, -22, -67]));
        for name in ["player_score", "variant_name", "time_left", "talking_player_icon"] {
            for text in [false, true] {
                assert_eq!(at(Mode::Half, name, text), at(Mode::Full, name, text), "{name}");
            }
        }
        assert_eq!(at(Mode::Quarter, "player_score", false), None);
        assert_eq!(at(Mode::Quarter, "variant_name", true), None);
        assert_eq!(at(Mode::Quarter, "player_emblem", false), Some([-21, -34, -5, -18]));
        assert_eq!(at(Mode::Quarter, "player_score", true), Some([-86, -36, -23, -15]));
        assert_eq!(at(Mode::Quarter, "time_left", true), Some([-51, -56, -6, -35]));
    }

    /// The plate's top: the name's line alone, the time left's with a time
    /// limit, the talker's while a player talks; a second score row adds
    /// nothing above.
    #[test]
    fn the_plates_top_rises_with_its_text_lines() {
        let one = |w: When| w == When::Always;
        let two = |w: When| w != When::Talking;
        assert_eq!(top(Mode::Full, one), 56);
        assert_eq!(top(Mode::Full, |w| matches!(w, When::Always | When::Rival)), 56);
        assert_eq!(top(Mode::Full, two), 70);
        assert_eq!(top(Mode::Half, two), 70);
        assert_eq!(top(Mode::Full, |_| true), 88);
        assert_eq!(top(Mode::Quarter, one), 36);
        assert_eq!(top(Mode::Quarter, two), 56);
    }
}
