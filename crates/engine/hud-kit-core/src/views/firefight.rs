//! The Firefight HUD (docs/formats/firefight/firefight.md, "The HUD"): a block over
//! Halo 2's score plate at the frame's bottom right, as kit elements, in
//! the plate's own font and colour, ending where the plate's own text
//! ends ([`crate::plate::TEXT_END`]). What it shows and in what order is
//! Halo 3: ODST's Firefight HUD: the skulls on as a row of badges, the
//! round and the wave as pips, the lives as a count beside their mark.
//! The score is the plate's.
//!
//! ```text
//!                         [s][s][s]    the skulls on, packed from the right
//!           Set 2  o o o  / / / / /    the set, a circle a round, a bar a wave
//!                Enemies 12    4 [l]   the enemies left, the lives and their mark
//! ```
//!
//! - `ff.skull.0..6`: seven places from the right, each a gauge over the
//!   skulls' pictures ([`SKULL_GLYPHS`], `font::skulls`): place `k` shows
//!   the `k`th skull on in slot order ([`packed`]), so the row has no gap
//!   and its right end is the lines';
//! - `ff.wave.pip.0..4` and `ff.round.pip.0..2`: a bar a wave and a circle
//!   a round ([`pip_glyphs`], `font::skulls::Pip`), each a gauge of three
//!   pictures ([`Step`]): a ring or a thin slash still to come, filled at
//!   part strength when done, filled, larger and at full strength for the
//!   one that is on. The rounds and waves fill from the left and end
//!   where the lines end ([`pips`]);
//! - `ff.set`: the set, `Set 2`, left of the round pips, where sets repeat;
//! - `ff.wave` and `ff.round`: the same as words, `Wave 3 of 5` and
//!   `Round 7 of 12`, in the pips' place for what pips cannot show: more
//!   rounds than [`ROUND_PIPS`], more waves than [`WAVE_PIPS`], and a
//!   bonus round's clock, `Bonus 0:42`;
//! - `ff.lives` and `ff.lives.icon`: the lives left as a number and,
//!   right of it, their mark ([`LIFE_GLYPHS`]): a number then a picture,
//!   as the plate's own score rows are;
//! - `ff.enemies`: the enemies left in the wave, `Enemies 12`, left of
//!   the lives on the same line;
//! - `ff.banner`: the game's own timed centred line (`Kind::Banner`, the
//!   line the respawn timer sits under): the set, the round, the skull or
//!   the wave that begins, and the ends. The game draws and fades it.
//!
//! One layout: a state never adds, removes or moves an element. A place
//! of the skull row or a pip shows another picture or none; the pips and
//! the words that stand in for them share their place and never show
//! together. The quarter screen (three or four players) draws all of it
//! but the round's words, one plate line lower. The game
//! (`game::firefight::hud::layout`) is the source of the words and checks
//! the places against the plate; it gives one [`State`] for each local
//! user's screen.
//!
//! A skull switched on blinks three times ([`Motion::Arrive`]) and stays
//! lit, and a skull that moves a place as another comes on blinks with
//! it; a pip blinks as its round or wave begins; the last life blinks the
//! same way; no lives left is the warning colour and the hollow mark. The
//! kit's runtime draws no dimmed style, so what a pip says is in its
//! picture alone.
//!
//! The forge monitor's pills ([`super::forge`]) keep this module's count
//! constants ([`COUNT_MAX`], [`COUNT_LONGEST`], [`PILL_STEP`]).

use crate::model::{Describe, Glyphs, Hud, PILL_BODY, PILL_END, Pulse, Style, Value, Values};
use crate::motion::Motion;

pub use font::skulls::{Pip, Step};

pub const NAME: &str = "firefight";

pub const LIVES: &str = "ff.lives";
pub const LIVES_ICON: &str = "ff.lives.icon";
pub const ENEMIES: &str = "ff.enemies";
pub const WAVE: &str = "ff.wave";
pub const ROUND: &str = "ff.round";
pub const SET: &str = "ff.set";
pub const BANNER: &str = "ff.banner";

/// How many skulls have a picture: Ghost, Catch, Black Eye, Thunderstorm,
/// Famine, Mythic, Iron, in that order (`font::skulls::SLOT_SKULLS`;
/// `game::firefight::hud::layout::SKULL_SLOTS`), and so how many places
/// the row has.
pub const SKULL_SLOTS: usize = font::skulls::SLOTS;
/// The skull row's places, from the right.
pub const SKULLS: [&str; SKULL_SLOTS] = [
    "ff.skull.0",
    "ff.skull.1",
    "ff.skull.2",
    "ff.skull.3",
    "ff.skull.4",
    "ff.skull.5",
    "ff.skull.6",
];

/// The rounds a set has (`firefight::SET_ROUNDS`), and so the round pips:
/// a definition with more shows its round as words.
pub const ROUND_PIPS: usize = 3;
/// The round pips' places, from the right.
pub const ROUNDS: [&str; ROUND_PIPS] = ["ff.round.pip.0", "ff.round.pip.1", "ff.round.pip.2"];
/// The waves a round has in every definition (`firefight::validate`), and
/// so the wave pips.
pub const WAVE_PIPS: usize = 5;
/// The wave pips' places, from the right.
pub const WAVES: [&str; WAVE_PIPS] = [
    "ff.wave.pip.0",
    "ff.wave.pip.1",
    "ff.wave.pip.2",
    "ff.wave.pip.3",
    "ff.wave.pip.4",
];

/// The elements' ids, in draw order.
pub const IDS: [&str; 6 + ROUND_PIPS + WAVE_PIPS + SKULL_SLOTS + 1] = [
    LIVES, LIVES_ICON, ENEMIES, WAVE, ROUND, SET, ROUNDS[0], ROUNDS[1], ROUNDS[2], WAVES[0],
    WAVES[1], WAVES[2], WAVES[3], WAVES[4], SKULLS[0], SKULLS[1], SKULLS[2], SKULLS[3], SKULLS[4],
    SKULLS[5], SKULLS[6], BANNER,
];

/// The widest lives count: 27 pixels in font 6, the room the enemies
/// stand clear of.
pub const LIVES_LONGEST: &str = "999";
/// The widest enemies words: 85 pixels.
pub const ENEMIES_LONGEST: &str = "Enemies 999";
/// The widest wave words: 92 pixels in font 6, the room the round's words
/// stand clear of (a bonus round's clock, `Bonus 99:59`, is 83).
pub const WAVE_LONGEST: &str = "Wave 16 of 16";
/// The widest round words: the last set of a definition with the most
/// rounds.
pub const ROUND_LONGEST: &str = "Set 256  Round 12 of 12";
/// The widest set words: 51 pixels.
pub const SET_LONGEST: &str = "Set 256";
/// The widest banner.
pub const BANNER_LONGEST: &str = "BONUS OVER 99 LIVES";

/// The skull pictures' first code unit, U+E620: the plate alone
/// (`font::skulls::FIRST`).
pub const SKULL_FIRST: u16 = font::skulls::FIRST;
/// The skull pictures' size, wide and tall.
pub const SKULL_PICTURE: i16 = font::skulls::PICTURE as i16;
/// A place of the skull row's pictures: step 0 the plate alone, step
/// `s + 1` slot `s`'s skull.
pub const SKULL_GLYPHS: Glyphs = Glyphs {
    first: SKULL_FIRST,
    steps: SKULL_SLOTS as u8,
    size: (SKULL_PICTURE, SKULL_PICTURE),
};

/// The fill that shows slot `skull`'s picture in a place of the row.
pub fn skull_fill(skull: usize) -> f32 {
    (skull.min(SKULL_SLOTS - 1) + 1) as f32 / SKULL_SLOTS as f32
}

/// The skull each place of the row shows, from the right: the slots that
/// are `on`, in slot order, with no gap; the places left over show none.
pub fn packed(on: [bool; SKULL_SLOTS]) -> [Option<usize>; SKULL_SLOTS] {
    let mut slots = (0..SKULL_SLOTS).filter(|slot| on[*slot]);
    std::array::from_fn(|_| slots.next())
}

/// The pips' height.
pub const PIP_PICTURE: i16 = font::skulls::PIP as i16;
/// A pip's pictures: step 0 still to come, 1 done, 2 the one that is on
/// ([`Step`]).
pub const fn pip_glyphs(pip: Pip) -> Glyphs {
    Glyphs {
        first: pip.unit(Step::ToCome),
        steps: 2,
        size: (pip.width() as i16, PIP_PICTURE),
    }
}

/// The fill that shows a pip at `step`.
pub fn pip_fill(step: Step) -> f32 {
    f32::from(step as u8) / 2.0
}

/// The pips of `total` rounds or waves with the zero-based `current` one
/// on, by place from the right: the last is at the right end, so the
/// first place shows it, and the places past `total` show none. The ones
/// before `current` are done, the ones after still to come.
pub fn pips<const N: usize>(current: u8, total: u8) -> [Option<Step>; N] {
    let total = usize::from(total).min(N);
    std::array::from_fn(|place| {
        let index = total.checked_sub(place + 1)?;
        Some(match index.cmp(&usize::from(current)) {
            std::cmp::Ordering::Less => Step::Done,
            std::cmp::Ordering::Equal => Step::Current,
            std::cmp::Ordering::Greater => Step::ToCome,
        })
    })
}

/// The lives' mark's size, wide and tall.
pub const LIFE_PICTURE: i16 = font::skulls::LIFE as i16;
/// The lives' mark's pictures: step 0 hollow, with no lives left, step 1
/// filled.
pub const LIFE_GLYPHS: Glyphs = Glyphs {
    first: font::skulls::life_unit(false),
    steps: 1,
    size: (LIFE_PICTURE, LIFE_PICTURE),
};

/// The widest count a pill shows: two digits, as a grenade count's. A
/// larger number shows as [`COUNT_MAX`]. (The Forge monitor's pills.)
pub const COUNT_LONGEST: &str = "99";
pub const COUNT_MAX: u16 = 99;

/// The gap between the kit's two pills: the retail panel's, its count
/// step (53) less a pill's width (50) (V: `grenade_bkd`; docs/tools/hud-kit/hud-kit.md,
/// "The pill").
pub const PILL_GAP: i16 = 3;
/// From one pill's left edge to the next's: the kit pill's width
/// ([`PILL_BODY`] and [`PILL_END`]) and the gap.
pub const PILL_STEP: i16 = PILL_BODY + PILL_END + PILL_GAP;

/// Where the match is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Stage {
    /// Before the first wave.
    Warmup = 0,
    /// The wave's squads are being placed.
    Spawning = 1,
    Fighting = 2,
    /// The last few actors hunt the players.
    Cleanup = 3,
    /// Between waves or rounds.
    Intermission = 4,
    Won = 5,
    Lost = 6,
    /// The director is done and no outcome was logged.
    Over = 7,
    /// Two teams: the first (red) team won.
    Team0Won = 8,
    /// Two teams: the second (blue) team won.
    Team1Won = 9,
    /// Two teams: level on score and lives.
    Draw = 10,
}

impl Stage {
    pub const ALL: [Stage; 11] = [
        Stage::Warmup,
        Stage::Spawning,
        Stage::Fighting,
        Stage::Cleanup,
        Stage::Intermission,
        Stage::Won,
        Stage::Lost,
        Stage::Over,
        Stage::Team0Won,
        Stage::Team1Won,
        Stage::Draw,
    ];

    /// The stage of a code (the mode blob's byte).
    pub fn from_code(code: u8) -> Option<Stage> {
        Stage::ALL.into_iter().find(|s| *s as u8 == code)
    }

    /// The stage of a match `team` won.
    pub fn team_won(team: u8) -> Stage {
        if team == 0 {
            Stage::Team0Won
        } else {
            Stage::Team1Won
        }
    }

    /// A stage only two teams reach.
    pub fn two_teams_only(self) -> bool {
        matches!(self, Stage::Team0Won | Stage::Team1Won | Stage::Draw)
    }

    /// The wave is on: enemies are being placed, fought or hunted.
    pub fn wave_on(self) -> bool {
        matches!(self, Stage::Spawning | Stage::Fighting | Stage::Cleanup)
    }

    /// The match is over.
    pub fn over(self) -> bool {
        matches!(
            self,
            Stage::Won
                | Stage::Lost
                | Stage::Over
                | Stage::Team0Won
                | Stage::Team1Won
                | Stage::Draw
        )
    }
}

/// How the lives are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LivesLook {
    Normal,
    /// The last life: the count and the mark blink three times as they
    /// appear.
    Last,
    /// None left: the count in the warning colour, steady, and the mark
    /// hollow.
    Out,
}

/// What the HUD shows one local user.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct State {
    /// The lives' count and look; none for a viewer with no count.
    pub lives: Option<(String, LivesLook)>,
    /// The enemies' words; none while no wave is on.
    pub enemies: Option<String>,
    /// The wave's words where pips do not show it, or a bonus round's
    /// clock.
    pub wave: Option<String>,
    /// The round's words where pips do not show it, after the set's where
    /// sets repeat.
    pub round: Option<String>,
    /// The set's words beside the round pips, where sets repeat.
    pub set: Option<String>,
    /// The round pips, by place from the right ([`pips`]).
    pub rounds: [Option<Step>; ROUND_PIPS],
    /// The wave pips, by place from the right.
    pub waves: [Option<Step>; WAVE_PIPS],
    /// Which skulls are on, by slot; the row packs them ([`packed`]).
    pub skulls: [bool; SKULL_SLOTS],
    /// The banner's words.
    pub banner: Option<String>,
}

/// Every element hidden: no match runs.
pub fn hidden() -> Values {
    values(&State::default())
}

/// The values for `state`: one for each element.
pub fn values(state: &State) -> Values {
    let mut out = Values::default();
    let text = |t: &Option<String>| t.as_ref().map_or_else(Value::hidden, |t| Value::text(t.clone()));
    out.set(
        LIVES,
        match &state.lives {
            None => Value::hidden(),
            Some((t, LivesLook::Normal)) => Value::text(t.clone()),
            Some((t, LivesLook::Last)) => Value::text(t.clone()).moving(Motion::Arrive),
            Some((t, LivesLook::Out)) => {
                Value::text(t.clone()).styled(Style::Flash(Pulse::TimeWarning))
            }
        },
    );
    out.set(
        LIVES_ICON,
        match &state.lives {
            None => Value::hidden(),
            Some((_, LivesLook::Normal)) => Value::fill(1.0),
            Some((_, LivesLook::Last)) => Value::fill(1.0).moving(Motion::Arrive),
            Some((_, LivesLook::Out)) => Value::fill(0.0),
        },
    );
    out.set(ENEMIES, text(&state.enemies));
    out.set(WAVE, text(&state.wave));
    out.set(ROUND, text(&state.round));
    out.set(SET, text(&state.set));
    let pip = |step: Option<Step>| match step {
        None => Value::hidden(),
        Some(Step::Current) => Value::fill(pip_fill(Step::Current)).moving(Motion::Arrive),
        Some(step) => Value::fill(pip_fill(step)),
    };
    for (id, step) in ROUNDS.into_iter().zip(state.rounds) {
        out.set(id, pip(step));
    }
    for (id, step) in WAVES.into_iter().zip(state.waves) {
        out.set(id, pip(step));
    }
    for (id, skull) in SKULLS.into_iter().zip(packed(state.skulls)) {
        out.set(
            id,
            match skull {
                Some(skull) => Value::fill(skull_fill(skull)).moving(Motion::Arrive),
                None => Value::hidden(),
            },
        );
    }
    out.set(BANNER, text(&state.banner));
    out
}

/// The elements, in draw order ([`IDS`]).
pub fn hud() -> Hud {
    crate::data::builtin(NAME)
}

fn some(t: &str) -> Option<String> {
    Some(t.to_owned())
}

/// The slots in `slots` on, the rest off.
fn lit(slots: &[usize]) -> [bool; SKULL_SLOTS] {
    let mut on = [false; SKULL_SLOTS];
    for slot in slots {
        on[*slot] = true;
    }
    on
}

/// The named states: the match as it goes, no skull on, one, three and
/// all of them, the first and the last wave of a set, each look of the
/// lives, a bonus round, a definition whose sets do not repeat, one with
/// more rounds than pips, the end, and the widest words.
pub fn states() -> Vec<(&'static str, State)> {
    // Set 2, round 2 of 3, wave 3 of 5, four lives, no skull on.
    let fighting = State {
        lives: Some(("4".into(), LivesLook::Normal)),
        enemies: some("Enemies 9"),
        wave: None,
        round: None,
        set: some("Set 2"),
        rounds: pips(1, 3),
        waves: pips(2, 5),
        skulls: [false; SKULL_SLOTS],
        banner: None,
    };
    let with = |f: &dyn Fn(&mut State)| {
        let mut s = fighting.clone();
        f(&mut s);
        s
    };
    // The round and the wave as words, where pips do not show them.
    let words = |s: &mut State, round: &str, wave: &str| {
        s.round = some(round);
        s.wave = some(wave);
        s.set = None;
        s.rounds = [None; ROUND_PIPS];
        s.waves = [None; WAVE_PIPS];
    };
    vec![
        ("fighting", fighting.clone()),
        ("wave-banner", with(&|s| s.banner = some("WAVE 3"))),
        ("skull-banner", with(&|s| {
            s.skulls = lit(&[5]);
            s.banner = some("MYTHIC ON");
        })),
        // Ghost, Catch and Famine: slots 0, 1 and 4.
        ("three-skulls", with(&|s| s.skulls = lit(&[0, 1, 4]))),
        ("all-skulls", with(&|s| s.skulls = [true; SKULL_SLOTS])),
        ("between-waves", with(&|s| {
            s.enemies = None;
            s.banner = some("WAVE CLEAR");
        })),
        ("first-wave", with(&|s| {
            s.set = some("Set 1");
            s.rounds = pips(0, 3);
            s.waves = pips(0, 5);
        })),
        ("last-wave", with(&|s| {
            s.rounds = pips(2, 3);
            s.waves = pips(4, 5);
        })),
        ("last-life", with(&|s| s.lives = Some(("1".into(), LivesLook::Last)))),
        ("no-lives", with(&|s| s.lives = Some(("0".into(), LivesLook::Out)))),
        ("no-own-lives", with(&|s| s.lives = None)),
        ("bonus", with(&|s| {
            words(&mut *s, "Set 2  Round 2 of 3", "Bonus 0:42");
            s.enemies = None;
            s.banner = some("BONUS ROUND");
        })),
        ("no-sets", with(&|s| s.set = None)),
        ("many-rounds", with(&|s| words(&mut *s, "Round 7 of 12", "Wave 3 of 5"))),
        ("game-over", State {
            banner: some("GAME OVER"),
            ..State::default()
        }),
        ("none", State::default()),
        ("widest", with(&|s| {
            words(&mut *s, ROUND_LONGEST, WAVE_LONGEST);
            s.lives = Some((LIVES_LONGEST.into(), LivesLook::Normal));
            s.enemies = some(ENEMIES_LONGEST);
            s.skulls = [true; SKULL_SLOTS];
            s.banner = some(BANNER_LONGEST);
        })),
        ("widest-pips", with(&|s| {
            s.lives = Some((LIVES_LONGEST.into(), LivesLook::Normal));
            s.enemies = some(ENEMIES_LONGEST);
            s.set = some(SET_LONGEST);
            s.skulls = [true; SKULL_SLOTS];
        })),
    ]
}

/// The HUD's description.
pub struct Firefight;

impl Describe for Firefight {
    fn hud(&self) -> Hud {
        hud()
    }

    fn states(&self) -> Vec<(&'static str, Values)> {
        states().into_iter().map(|(n, s)| (n, values(&s))).collect()
    }

    fn multiplayer_only(&self) -> Option<&'static str> {
        Some("Firefight runs on multiplayer maps, over the score plate a campaign game does not draw")
    }

    /// The quarter screen draws all of the block but the round's words
    /// (the file's header).
    fn partial_modes(&self) -> &'static [crate::Mode] {
        &[crate::Mode::Quarter]
    }

    /// The block rises 132 pixels from the corner, through the prompt
    /// line's box, in the split screens.
    fn over_prompt_modes(&self) -> &'static [crate::Mode] {
        &[crate::Mode::Half, crate::Mode::Quarter]
    }

    /// The block is over the score plate: held off it, its second row and
    /// its time left, and drawn over it in a picture.
    fn over_plate(&self) -> bool {
        true
    }

    /// Firefight is a game of its own: never on the screen with a
    /// superbounce game's HUDs, and its block, at the bottom right, never
    /// meets the Forge readout's.
    fn never_with(&self) -> &'static [&'static str] {
        &[
            super::superbounce::NAME,
            super::superbounce_readout::NAME,
            super::forge_readout::NAME,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Anchor, Font, Justify, Kind};
    use crate::plate::{self, When};
    use crate::records::{self, NO_FONT, WidgetKind, text as tf};
    use crate::templates::{GrenadeRow, TextTemplate, Templates};
    use crate::{Mode, compile};
    use map::{FourCC, TagId};

    fn u16_at(b: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([b[at], b[at + 1]])
    }

    fn templates() -> Templates {
        let shad = FourCC(*b"shad");
        Templates {
            nhdt: TagId(0xe000_0001),
            text: Ok(TextTemplate {
                shader: (shad, TagId(0xe000_0003)),
                string: 0x0400_0123,
            }),
            art: Vec::new(),
            row: Ok(GrenadeRow {
                pill_anchor: 1,
                pill: [(106, 0), (80, 1), (60, 2)],
                count_anchor: 1,
                count: [(118, -1), (90, -2), (70, -3)],
                panel: 103.0,
                frag: [53.0, 50.0],
                step: [(53, 0), (40, 0), (30, 0)],
            }),
        }
    }

    /// The HUD compiles against the player's templates with no art of the
    /// map's: twenty-one text records (five lines, the lives' mark, eight
    /// pips and seven skull places) and the banner's channel; each has its
    /// font in the modes it has an offset in and none in the others (the
    /// quarter screen draws all but the round's words); every place is
    /// from the bottom right corner.
    #[test]
    fn the_firefight_hud_compiles_to_records_in_every_mode() {
        let hud = hud();
        assert_eq!(hud.problems(), Vec::<String>::new());
        assert_eq!(hud.elements.iter().map(|e| e.id).collect::<Vec<_>>(), IDS);
        assert!(!hud.uses_grenade_row() && hud.has_text());
        let c = compile(&hud, &templates()).unwrap();
        assert_eq!(c.channels, [BANNER]);
        assert_eq!(c.widgets.len(), IDS.len() - 1);
        assert_eq!(c.widgets.len(), 21);
        // The banner is the game's timed line, at full and half size.
        let banner = hud.element(BANNER).unwrap();
        assert_eq!(banner.kind, Kind::Banner { longest: BANNER_LONGEST });
        let modes = Mode::ALL.map(|m| banner.at.offset(m).is_some());
        assert_eq!(modes, [true, true, false]);
        let font = |w: &records::Widget, mode: Mode| w.bytes[tf::FONTS + mode.index()] as i8;
        let shown = |id: &str| -> [bool; 3] {
            let w = c.widgets.iter().find(|w| w.id == id).unwrap();
            assert_eq!(w.kind, WidgetKind::Text, "{id}");
            Mode::ALL.map(|m| font(w, m) != NO_FONT)
        };
        for id in IDS {
            let want = match id {
                BANNER => continue,
                ROUND => [true, true, false],
                _ => [true, true, true],
            };
            assert_eq!(shown(id), want, "{id}");
        }
        let at = |id: &str| {
            let w = c.widgets.iter().find(|w| w.id == id).unwrap();
            (
                u16_at(&w.bytes, tf::ANCHOR),
                tf::OFFSETS.map(|o| (u16_at(&w.bytes, o) as i16, u16_at(&w.bytes, o + 2) as i16)),
            )
        };
        let corner = Anchor::BottomRight as u16;
        // Two lines, a line of the font apart, one plate line lower in a
        // quarter. The wave's words end 6 short of the corner as the
        // plate's own text does; the lives' count ends left of its mark,
        // whose picture ends a pixel right of the words.
        assert_eq!(at(LIVES), (corner, [(-19, -91), (-19, -91), (-19, -77)]));
        assert_eq!(at(LIVES_ICON), (corner, [(-17, -86), (-17, -86), (-17, -72)]));
        assert_eq!(at(ENEMIES), (corner, [(-56, -91), (-56, -91), (-56, -77)]));
        assert_eq!(at(WAVE), (corner, [(-6, -112), (-6, -112), (-6, -98)]));
        assert_eq!(at(ROUND).0, corner);
        assert_eq!(at(ROUND).1[..2], [(-108, -112), (-108, -112)]);
        assert_eq!(at(SET), (corner, [(-87, -112), (-87, -112), (-87, -98)]));
        // Every line is right-justified in the plate's font.
        for id in [LIVES, ENEMIES, WAVE, ROUND, SET] {
            let e = hud.element(id).unwrap();
            assert!(
                matches!(e.kind, Kind::Text { font: Font::Hud, justify: Justify::End, .. }),
                "{id}"
            );
        }
        assert_eq!(hud.element(LIVES_ICON).unwrap().kind, Kind::Gauge { glyphs: LIFE_GLYPHS });
        // The pips sit on the upper line's capitals: the waves 8 pixels
        // on from the right, then the rounds 10 pixels on.
        for (i, id) in WAVES.into_iter().enumerate() {
            let x = -(8 * i as i16 + 13);
            assert_eq!(at(id), (corner, [(x, -106), (x, -106), (x, -92)]), "{id}");
            let e = hud.element(id).unwrap();
            assert_eq!(e.kind, Kind::Gauge { glyphs: pip_glyphs(Pip::Wave) });
        }
        for (i, id) in ROUNDS.into_iter().enumerate() {
            let x = -(10 * i as i16 + 61);
            assert_eq!(at(id), (corner, [(x, -106), (x, -106), (x, -92)]), "{id}");
            let e = hud.element(id).unwrap();
            assert_eq!(e.kind, Kind::Gauge { glyphs: pip_glyphs(Pip::Round) });
        }
        for (i, id) in SKULLS.into_iter().enumerate() {
            // A place a skull, 20 pixels on, standing on the upper line.
            let x = -(20 * i as i16 + 25);
            assert_eq!(at(id), (corner, [(x, -132), (x, -132), (x, -118)]), "{id}");
            let e = hud.element(id).unwrap();
            assert_eq!(e.kind, Kind::Gauge { glyphs: SKULL_GLYPHS });
        }
    }

    /// The block's places against the plate's own: the wave's words end
    /// where the plate's text ends, the lower line's top is one line of the
    /// font above the plate's highest line with a time limit (the time
    /// left), in every mode, each line is a line of the font above the one
    /// under it, and the skull row stands on the upper line.
    #[test]
    fn the_lines_stand_a_line_over_the_plate() {
        let hud = hud();
        let at = |id: &str, m: Mode| hud.element(id).unwrap().at.offset(m);
        for m in Mode::ALL {
            let top = plate::top(m, |w| w != When::Talking);
            let lower = -(top + plate::LINE);
            assert_eq!(at(LIVES, m).map(|p| p.1), Some(lower), "{m:?}");
            assert_eq!(at(ENEMIES, m).map(|p| p.1), Some(lower), "{m:?}");
            assert_eq!(at(WAVE, m), Some((-plate::TEXT_END, lower - plate::LINE)), "{m:?}");
            assert_eq!(at(SET, m).map(|p| p.1), Some(lower - plate::LINE), "{m:?}");
            for id in SKULLS {
                let (_, y) = at(id, m).unwrap();
                assert_eq!(y + SKULL_PICTURE, lower - plate::LINE, "{m:?} {id}");
            }
            // A picture's cell ends a pixel right of the words: its ink
            // is a pixel inside it.
            let right = |id: &str, wide: i16| at(id, m).map(|p| p.0 + wide);
            assert_eq!(right(SKULLS[0], SKULL_PICTURE), Some(1 - plate::TEXT_END), "{m:?}");
            assert_eq!(right(WAVES[0], pip_glyphs(Pip::Wave).size.0), Some(1 - plate::TEXT_END), "{m:?}");
            assert_eq!(right(LIVES_ICON, LIFE_PICTURE), Some(1 - plate::TEXT_END), "{m:?}");
        }
        assert_eq!(at(ROUND, Mode::Full).map(|p| p.1), at(WAVE, Mode::Full).map(|p| p.1));
        assert_eq!(at(ROUND, Mode::Quarter), None);
    }

    /// Every state is the one layout, and the pictures are the runs the
    /// font has.
    #[test]
    fn every_state_is_the_one_layout() {
        let h = hud();
        for (name, v) in Firefight.states() {
            assert_eq!(v.layout_problems(&h), Vec::<String>::new(), "{name}");
        }
        assert_eq!(hidden().layout_problems(&h), Vec::<String>::new());
        for (id, v) in &hidden().0 {
            assert!(!v.shown, "{id}");
        }
        // Places never move: they do not read the state.
        let before = hud();
        for (_, s) in states() {
            let _ = values(&s);
        }
        assert_eq!(before, hud());
        // A place of the row shows the plate alone at 0 and slot `s` at
        // the fill for it.
        assert_eq!(SKULL_GLYPHS.unit(0.0), SKULL_FIRST);
        assert_eq!(SKULL_GLYPHS.units().count(), SKULL_SLOTS + 1);
        for slot in 0..SKULL_SLOTS {
            assert_eq!(SKULL_GLYPHS.unit(skull_fill(slot)), font::skulls::unit(slot), "slot {slot}");
        }
        for pip in Pip::ALL {
            let g = pip_glyphs(pip);
            assert_eq!(g.units().count(), 3);
            for step in Step::ALL {
                assert_eq!(g.unit(pip_fill(step)), pip.unit(step), "{pip:?} {step:?}");
            }
        }
        assert_eq!(LIFE_GLYPHS.unit(0.0), font::skulls::life_unit(false));
        assert_eq!(LIFE_GLYPHS.unit(1.0), font::skulls::life_unit(true));
        // Every picture is the size its gauge claims.
        for g in [SKULL_GLYPHS, pip_glyphs(Pip::Round), pip_glyphs(Pip::Wave), LIFE_GLYPHS] {
            for step in 0..=g.steps {
                let p = g.picture(f32::from(step) / f32::from(g.steps)).expect("a picture");
                assert_eq!((i16::try_from(p.width), i16::try_from(p.height)), (Ok(g.size.0), Ok(g.size.1)));
            }
        }
    }

    /// The skulls on are packed from the right in slot order, whichever
    /// are on: none, one, three, all.
    #[test]
    fn the_skulls_on_are_packed_from_the_right() {
        assert_eq!(packed([false; SKULL_SLOTS]), [None; SKULL_SLOTS]);
        assert_eq!(packed(lit(&[5])), [Some(5), None, None, None, None, None, None]);
        assert_eq!(packed(lit(&[4, 0, 1])), [Some(0), Some(1), Some(4), None, None, None, None]);
        assert_eq!(packed([true; SKULL_SLOTS]), [0, 1, 2, 3, 4, 5, 6].map(Some));
        let shown = |on: [bool; SKULL_SLOTS]| -> Vec<Option<u16>> {
            let v = values(&State { skulls: on, ..State::default() });
            SKULLS
                .into_iter()
                .map(|id| {
                    let x = v.get(id).unwrap();
                    x.shown.then(|| SKULL_GLYPHS.unit(x.fill))
                })
                .collect()
        };
        assert!(shown([false; SKULL_SLOTS]).iter().all(Option::is_none));
        // Ghost, Catch and Famine: three places, no gap, the rest hidden.
        let three = shown(lit(&[0, 1, 4]));
        let unit = |slot: usize| Some(font::skulls::unit(slot));
        assert_eq!(three[..3], [unit(0), unit(1), unit(4)]);
        assert!(three[3..].iter().all(Option::is_none));
        let all = shown([true; SKULL_SLOTS]);
        for slot in 0..SKULL_SLOTS {
            assert_eq!(all[slot], unit(slot), "slot {slot}");
        }
    }

    /// The pips fill from the left and end at the right: the first place
    /// is the last round or wave; the ones before the one that is on are
    /// done, the ones after still to come, and the places past the total
    /// show none.
    #[test]
    fn the_pips_fill_from_the_left() {
        use Step::{Current, Done, ToCome};
        assert_eq!(pips::<WAVE_PIPS>(2, 5), [ToCome, ToCome, Current, Done, Done].map(Some));
        assert_eq!(pips::<WAVE_PIPS>(0, 5), [ToCome, ToCome, ToCome, ToCome, Current].map(Some));
        assert_eq!(pips::<WAVE_PIPS>(4, 5), [Current, Done, Done, Done, Done].map(Some));
        assert_eq!(pips::<ROUND_PIPS>(1, 3), [ToCome, Current, Done].map(Some));
        assert_eq!(pips::<ROUND_PIPS>(0, 2), [Some(ToCome), Some(Current), None]);
        assert_eq!(pips::<ROUND_PIPS>(0, 1), [Some(Current), None, None]);
        assert_eq!(pips::<ROUND_PIPS>(0, 0), [None; ROUND_PIPS]);
        // A pip that is on blinks as it arrives; the others are steady.
        let v = values(&State {
            rounds: pips(1, 3),
            waves: pips(2, 5),
            ..State::default()
        });
        let pip = |id: &str| v.get(id).unwrap().clone();
        assert_eq!((pip(WAVES[2]).fill, pip(WAVES[2]).motion), (1.0, Motion::Arrive));
        assert_eq!((pip(WAVES[3]).fill, pip(WAVES[3]).motion), (0.5, Motion::None));
        assert_eq!((pip(WAVES[0]).fill, pip(WAVES[0]).motion), (0.0, Motion::None));
        assert!(pip(WAVES[0]).shown && pip(ROUNDS[1]).shown);
        assert_eq!(pip(ROUNDS[1]).motion, Motion::Arrive);
        // No dimmed style: the kit's runtime draws none.
        for (name, values) in Firefight.states() {
            for (id, x) in &values.0 {
                assert!(
                    matches!(x.style, Style::Normal | Style::Flash(_)),
                    "{name} {id}: {:?}",
                    x.style
                );
            }
        }
    }

    /// A skull on arrives blinking and stays lit; the last life blinks as
    /// it appears, its mark with it; none left is the warning colour and
    /// the hollow mark; a readout is its words, steady.
    #[test]
    fn the_looks_move_as_designed() {
        let s = State {
            lives: Some(("1".into(), LivesLook::Last)),
            enemies: Some("Enemies 9".into()),
            wave: Some("Wave 3 of 5".into()),
            skulls: [false, false, true, false, false, false, false],
            ..State::default()
        };
        let v = values(&s);
        let skull = v.get(SKULLS[0]).unwrap();
        assert!(skull.shown && skull.fill == skull_fill(2) && skull.motion == Motion::Arrive);
        assert!(!v.get(SKULLS[1]).unwrap().shown);
        assert_eq!(v.get(LIVES).unwrap().motion, Motion::Arrive);
        let mark = v.get(LIVES_ICON).unwrap();
        assert!(mark.shown && mark.fill == 1.0 && mark.motion == Motion::Arrive);
        let enemies = v.get(ENEMIES).unwrap();
        assert_eq!((enemies.text.as_str(), enemies.motion), ("Enemies 9", Motion::None));
        assert_eq!(v.get(WAVE).unwrap().text, "Wave 3 of 5");
        assert!(!v.get(ROUND).unwrap().shown);
        assert!(!v.get(SET).unwrap().shown);
        let out = values(&State {
            lives: Some(("0".into(), LivesLook::Out)),
            ..State::default()
        });
        assert_eq!(out.get(LIVES).unwrap().style, Style::Flash(Pulse::TimeWarning));
        assert_eq!(out.get(LIVES).unwrap().motion, Motion::None);
        let mark = out.get(LIVES_ICON).unwrap();
        assert!(mark.shown && mark.fill == 0.0 && mark.motion == Motion::None);
        // No count, no mark.
        assert!(!hidden().get(LIVES_ICON).unwrap().shown);
    }

    /// Each named state's words are no wider than the element's longest, in
    /// characters: the room the neighbour on the line stands clear of. The
    /// pips and the words that stand in for them never show together.
    #[test]
    fn no_states_words_outgrow_their_longest() {
        for (name, s) in states() {
            let lives = s.lives.as_ref().map(|(t, _)| t.clone());
            for (words, longest) in [
                (&lives, LIVES_LONGEST),
                (&s.enemies, ENEMIES_LONGEST),
                (&s.wave, WAVE_LONGEST),
                (&s.round, ROUND_LONGEST),
                (&s.set, SET_LONGEST),
                (&s.banner, BANNER_LONGEST),
            ] {
                let n = words.as_ref().map_or(0, |t| t.chars().count());
                assert!(n <= longest.chars().count(), "{name}: {words:?}");
            }
            let pips = s.rounds.iter().chain(&s.waves).any(Option::is_some);
            let words = s.wave.is_some() || s.round.is_some();
            assert!(!(pips && words), "{name}: pips and words");
            assert!(!(s.set.is_some() && words), "{name}: the set and words");
        }
    }

    /// A skull switched on blinks three times in half a second and stays
    /// lit; one already on does not blink again when a later slot's comes
    /// on, and moves a place, blinking, when an earlier slot's does.
    #[test]
    fn a_skull_blinks_three_times_when_switched_on() {
        use crate::motion::{self, BLINK_MS, BLINKS};
        let skulls = |on: [bool; SKULL_SLOTS]| values(&State { skulls: on, ..State::default() });
        let off = skulls([false; SKULL_SLOTS]);
        let on = skulls(lit(&[2]));
        let (before, now) = (off.get(SKULLS[0]).unwrap(), on.get(SKULLS[0]).unwrap());
        assert!(motion::changed(before, now), "off to on starts the motion");
        let stamped = motion::restamp(Some((before, 60_000.0)), now, true).unwrap();
        let slot = BLINK_MS / (2 * BLINKS) as f32;
        let seen: Vec<bool> = (0..2 * BLINKS)
            .map(|k| motion::animate(&stamped, k as f32 * slot + 1.0, true).shown)
            .collect();
        assert_eq!(seen, [true, false, true, false, true, false]);
        assert_eq!(seen.iter().filter(|s| !**s).count(), BLINKS as usize);
        for ms in [BLINK_MS, BLINK_MS + 1.0, 2_000.0, 600_000.0] {
            let v = motion::animate(&stamped, ms, true);
            assert!(v.shown && v.fill == skull_fill(2), "{ms}: steady after the blinks");
        }
        // The same value keeps its stamp; a later slot's skull takes the
        // next place and restamps its own value alone.
        assert_eq!(motion::restamp(Some((&stamped, 3_000.0)), now, true), None);
        let later = skulls(lit(&[2, 5]));
        assert!(!motion::changed(now, later.get(SKULLS[0]).unwrap()));
        assert!(motion::changed(off.get(SKULLS[1]).unwrap(), later.get(SKULLS[1]).unwrap()));
        // An earlier slot's skull takes the first place: the one that was
        // there moves on a place, and both blink.
        let earlier = skulls(lit(&[0, 2]));
        assert!(motion::changed(now, earlier.get(SKULLS[0]).unwrap()));
        assert_eq!(earlier.get(SKULLS[1]).unwrap().fill, skull_fill(2));
        assert!(motion::changed(on.get(SKULLS[1]).unwrap(), earlier.get(SKULLS[1]).unwrap()));
    }

    #[test]
    fn the_firefight_hud_is_never_shown_with_superbounce() {
        assert!(Firefight.never_with().contains(&super::super::superbounce::NAME));
        assert!(Firefight.never_with().contains(&super::super::superbounce_readout::NAME));
        // The other side says it too, or the runtime's check finds one
        // direction enough.
        let ours = Firefight.hud().name;
        for d in [
            Box::new(super::super::superbounce::Superbounce) as Box<dyn Describe>,
            Box::new(super::super::superbounce_readout::Readout),
        ] {
            let meets = d.never_with().contains(&ours) || Firefight.never_with().contains(&d.hud().name);
            assert!(meets, "{}", d.hud().name);
        }
        assert!(Firefight.multiplayer_only().is_some());
    }

    /// The stage codes read back, and the stages say what they are.
    #[test]
    fn the_stages_read_back() {
        for s in Stage::ALL {
            assert_eq!(Stage::from_code(s as u8), Some(s));
        }
        assert_eq!(Stage::from_code(11), None);
        assert!(Stage::Fighting.wave_on() && !Stage::Intermission.wave_on());
        assert!(Stage::Draw.over() && Stage::Draw.two_teams_only());
        assert_eq!(Stage::team_won(1), Stage::Team1Won);
    }
}
