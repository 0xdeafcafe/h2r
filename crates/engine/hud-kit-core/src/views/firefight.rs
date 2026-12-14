//! The Firefight HUD (docs/formats/firefight/firefight.md, "The HUD"): two lines of
//! words over Halo 2's score plate at the frame's bottom right, as kit
//! elements, in the plate's own font, colour and case, ending where the
//! plate's own text ends ([`crate::plate::TEXT_END`]). Every readout is a
//! word and its number, so each says what it is; the score is the plate's.
//!
//! - `ff.lives`: the lives left, `Lives 4`, right-justified at the block's
//!   right end;
//! - `ff.enemies`: the enemies left in the wave, `Enemies 12`, left of the
//!   lives on the same line;
//! - `ff.wave`: the wave of the round, `Wave 3 of 5`, on the line above, or
//!   a bonus round's clock, `Bonus 0:42`;
//! - `ff.round`: the round of the set, `Round 2 of 3`, left of the wave,
//!   after the set's number where sets repeat, `Set 2  Round 2 of 3`;
//! - `ff.skull.0..6`: seven gauges of two steps, off and on, one fixed slot
//!   a skull ([`SKULL_SLOTS`]) in a row over the lines, the pictures drawn
//!   from the skulls' strokes (`font::skulls`, from `game::skull_glyphs`'s
//!   strokes);
//! - `ff.banner`: the game's own timed centred line (`Kind::Banner`, the
//!   line the respawn timer sits under): the set, the round, the skull or
//!   the wave that begins, and the ends. The game draws and fades it.
//!
//! One layout: a state never adds, removes or moves an element, so each
//! readout and each skull keeps its place. The quarter screen (three or
//! four players) draws the lives, the enemies and the wave, one plate line
//! lower. The game (`game::firefight::hud::layout`) is the source of the
//! words and checks the places against the plate; it gives one [`State`]
//! for each local user's screen.
//!
//! A skull switched on blinks three times ([`Motion::Arrive`]) and stays
//! lit; the last life blinks the same way; no lives left is the warning
//! colour.
//!
//! The forge monitor's pills ([`super::forge`]) keep this module's count
//! constants ([`COUNT_MAX`], [`COUNT_LONGEST`], [`PILL_STEP`]).

use crate::model::{Describe, Glyphs, Hud, PILL_BODY, PILL_END, Pulse, Style, Value, Values};
use crate::motion::Motion;

pub const NAME: &str = "firefight";

pub const LIVES: &str = "ff.lives";
pub const ENEMIES: &str = "ff.enemies";
pub const WAVE: &str = "ff.wave";
pub const ROUND: &str = "ff.round";
pub const BANNER: &str = "ff.banner";

/// How many skull slots: Ghost, Catch, Black Eye, Thunderstorm, Famine,
/// Mythic, Iron, in that order (`font::skulls::SLOT_SKULLS`;
/// `game::firefight::hud::layout::SKULL_SLOTS`).
pub const SKULL_SLOTS: usize = font::skulls::SLOTS;
/// The skull slots' ids, in slot order.
pub const SKULLS: [&str; SKULL_SLOTS] = [
    "ff.skull.0",
    "ff.skull.1",
    "ff.skull.2",
    "ff.skull.3",
    "ff.skull.4",
    "ff.skull.5",
    "ff.skull.6",
];

/// The elements' ids, in draw order.
pub const IDS: [&str; 4 + SKULL_SLOTS + 1] = [
    LIVES, ENEMIES, WAVE, ROUND, SKULLS[0], SKULLS[1], SKULLS[2], SKULLS[3], SKULLS[4], SKULLS[5],
    SKULLS[6], BANNER,
];

/// The widest lives words: 64 pixels in font 6, the room the enemies
/// stand clear of.
pub const LIVES_LONGEST: &str = "Lives 999";
/// The widest enemies words.
pub const ENEMIES_LONGEST: &str = "Enemies 999";
/// The widest wave words: 92 pixels in font 6, the room the round stands
/// clear of (a bonus round's clock, `Bonus 99:59`, is 83).
pub const WAVE_LONGEST: &str = "Wave 16 of 16";
/// The widest round words: the last set of a definition with the most
/// rounds.
pub const ROUND_LONGEST: &str = "Set 256  Round 12 of 12";
/// The widest banner.
pub const BANNER_LONGEST: &str = "BONUS OVER 99 LIVES";

/// The skull pictures' first code unit, U+E600 (`font::skulls::FIRST`).
pub const SKULL_FIRST: u16 = font::skulls::FIRST;
/// The skull pictures' size, wide and tall.
pub const SKULL_PICTURE: i16 = font::skulls::PICTURE as i16;

/// Skull slot `slot`'s pictures: step 0 off, step 1 on.
pub const fn skull_glyphs(slot: usize) -> Glyphs {
    Glyphs {
        first: font::skulls::unit(slot, false),
        steps: 1,
        size: (SKULL_PICTURE, SKULL_PICTURE),
    }
}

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

/// How the lives line is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LivesLook {
    Normal,
    /// The last life: the line blinks three times as it appears.
    Last,
    /// None left: the warning colour, steady.
    Out,
}

/// What the HUD shows one local user.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct State {
    /// The lives' words and look; none for a viewer with no count.
    pub lives: Option<(String, LivesLook)>,
    /// The enemies' words; none while no wave is on.
    pub enemies: Option<String>,
    /// The wave's words, or a bonus round's clock.
    pub wave: Option<String>,
    /// The round's words, after the set's where sets repeat.
    pub round: Option<String>,
    /// Which skull slots are on.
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
    out.set(ENEMIES, text(&state.enemies));
    out.set(WAVE, text(&state.wave));
    out.set(ROUND, text(&state.round));
    for (id, on) in SKULLS.into_iter().zip(state.skulls) {
        out.set(
            id,
            if on {
                Value::fill(1.0).moving(Motion::Arrive)
            } else {
                Value::hidden()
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

/// The named states: the match as it goes, each look of the lives, a
/// skull coming on, a bonus round, a definition whose sets do not repeat,
/// the end, and the widest words.
pub fn states() -> Vec<(&'static str, State)> {
    // Set 2, round 2, wave 3, no skull on.
    let fighting = State {
        lives: Some(("Lives 4".into(), LivesLook::Normal)),
        enemies: some("Enemies 9"),
        wave: some("Wave 3 of 5"),
        round: some("Set 2  Round 2 of 3"),
        skulls: [false; SKULL_SLOTS],
        banner: None,
    };
    let with = |f: &dyn Fn(&mut State)| {
        let mut s = fighting.clone();
        f(&mut s);
        s
    };
    vec![
        ("fighting", fighting.clone()),
        ("wave-banner", with(&|s| s.banner = some("WAVE 3"))),
        ("skull-banner", with(&|s| {
            s.skulls[5] = true;
            s.banner = some("MYTHIC ON");
        })),
        ("between-waves", with(&|s| {
            s.enemies = None;
            s.banner = some("WAVE CLEAR");
        })),
        ("last-life", with(&|s| s.lives = Some(("Last life".into(), LivesLook::Last)))),
        ("no-lives", with(&|s| s.lives = Some(("No lives".into(), LivesLook::Out)))),
        ("no-own-lives", with(&|s| s.lives = None)),
        ("bonus", with(&|s| {
            s.wave = some("Bonus 0:42");
            s.enemies = None;
            s.banner = some("BONUS ROUND");
        })),
        ("no-sets", with(&|s| s.round = some("Round 2 of 3"))),
        ("many-rounds", with(&|s| s.round = some("Round 7 of 12"))),
        ("all-skulls", with(&|s| s.skulls = [true; SKULL_SLOTS])),
        ("game-over", State {
            banner: some("GAME OVER"),
            ..State::default()
        }),
        ("none", State::default()),
        ("widest", State {
            lives: Some((LIVES_LONGEST.into(), LivesLook::Normal)),
            enemies: some(ENEMIES_LONGEST),
            wave: some(WAVE_LONGEST),
            round: some(ROUND_LONGEST),
            skulls: [true; SKULL_SLOTS],
            banner: some(BANNER_LONGEST),
        }),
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

    /// The quarter screen draws the lives, the enemies and the wave alone
    /// (the file's header).
    fn partial_modes(&self) -> &'static [crate::Mode] {
        &[crate::Mode::Quarter]
    }

    /// The block rises 127 pixels from the corner, through the prompt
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
    /// map's: eleven text records (four lines and seven skull gauges) and
    /// the banner's channel; each text has its font in the modes it has an
    /// offset in and none in the others (the quarter screen draws the
    /// lives, the enemies and the wave alone); every place is from the
    /// bottom right corner.
    #[test]
    fn the_firefight_hud_compiles_to_records_in_every_mode() {
        let hud = hud();
        assert_eq!(hud.problems(), Vec::<String>::new());
        assert_eq!(hud.elements.iter().map(|e| e.id).collect::<Vec<_>>(), IDS);
        assert!(!hud.uses_grenade_row() && hud.has_text());
        let c = compile(&hud, &templates()).unwrap();
        assert_eq!(c.channels, [BANNER]);
        assert_eq!(c.widgets.len(), 11);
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
        for id in [LIVES, ENEMIES, WAVE] {
            assert_eq!(shown(id), [true, true, true], "{id}");
        }
        assert_eq!(shown(ROUND), [true, true, false]);
        for id in SKULLS {
            assert_eq!(shown(id), [true, true, false], "{id}");
        }
        let at = |id: &str| {
            let w = c.widgets.iter().find(|w| w.id == id).unwrap();
            (
                u16_at(&w.bytes, tf::ANCHOR),
                tf::OFFSETS.map(|o| (u16_at(&w.bytes, o) as i16, u16_at(&w.bytes, o + 2) as i16)),
            )
        };
        let corner = Anchor::BottomRight as u16;
        // Two lines, a line of the font apart, each ending 6 short of the
        // corner as the plate's own text does; one plate line lower in a
        // quarter.
        assert_eq!(at(LIVES), (corner, [(-6, -91), (-6, -91), (-6, -77)]));
        assert_eq!(at(ENEMIES), (corner, [(-80, -91), (-80, -91), (-80, -77)]));
        assert_eq!(at(WAVE), (corner, [(-6, -112), (-6, -112), (-6, -98)]));
        assert_eq!(at(ROUND).0, corner);
        assert_eq!(at(ROUND).1[..2], [(-108, -112), (-108, -112)]);
        // Every line is right-justified in the plate's font.
        for id in [LIVES, ENEMIES, WAVE, ROUND] {
            let e = hud.element(id).unwrap();
            assert!(
                matches!(e.kind, Kind::Text { font: Font::Hud, justify: Justify::End, .. }),
                "{id}"
            );
        }
        for (i, id) in SKULLS.into_iter().enumerate() {
            // A fixed slot a skull, 16 pixels on, over the lines.
            let x = -(16 * i as i16 + 20);
            assert_eq!(at(id).0, corner, "{id}");
            assert_eq!(at(id).1[..2], [(x, -127), (x, -127)], "{id}");
            let e = hud.element(id).unwrap();
            assert_eq!(e.kind, Kind::Gauge { glyphs: skull_glyphs(i) });
        }
    }

    /// The block's places against the plate's own: the lines end where the
    /// plate's text ends, the lower line's top is one line of the font
    /// above the plate's highest line with a time limit (the time left), in
    /// every mode, and each line is a line of the font above the one under
    /// it.
    #[test]
    fn the_lines_stand_a_line_over_the_plate() {
        let hud = hud();
        let at = |id: &str, m: Mode| hud.element(id).unwrap().at.offset(m);
        for m in Mode::ALL {
            let top = plate::top(m, |w| w != When::Talking);
            assert_eq!(at(LIVES, m), Some((-plate::TEXT_END, -(top + plate::LINE))), "{m:?}");
            let (_, lower) = at(LIVES, m).unwrap();
            assert_eq!(at(ENEMIES, m).map(|p| p.1), Some(lower), "{m:?}");
            assert_eq!(at(WAVE, m), Some((-plate::TEXT_END, lower - plate::LINE)), "{m:?}");
        }
        assert_eq!(at(ROUND, Mode::Full).map(|p| p.1), at(WAVE, Mode::Full).map(|p| p.1));
        assert_eq!(at(ROUND, Mode::Quarter), None);
    }

    /// Every state is the one layout, and a skull's slot is the same
    /// whatever is on.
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
        // Slots never move: the places do not read the state.
        let before = hud();
        for (_, s) in states() {
            let _ = values(&s);
        }
        assert_eq!(before, hud());
        assert_eq!(skull_glyphs(0).first, SKULL_FIRST);
        assert_eq!(skull_glyphs(6).unit(1.0), SKULL_FIRST + 13);
        assert_eq!(skull_glyphs(3).unit(0.0), SKULL_FIRST + 6);
        for i in 0..SKULL_SLOTS {
            let g = skull_glyphs(i);
            assert_eq!(g.units().count(), 2);
            assert_eq!((g.size.0, g.size.1), (SKULL_PICTURE, SKULL_PICTURE));
        }
    }


    /// A skull on arrives blinking and stays lit; the last life blinks as
    /// it appears; none left is the warning colour; a readout is its words,
    /// steady.
    #[test]
    fn the_looks_move_as_designed() {
        let s = State {
            lives: Some(("Last life".into(), LivesLook::Last)),
            enemies: Some("Enemies 9".into()),
            wave: Some("Wave 3 of 5".into()),
            skulls: [false, false, true, false, false, false, false],
            ..State::default()
        };
        let v = values(&s);
        let skull = v.get(SKULLS[2]).unwrap();
        assert!(skull.shown && skull.fill == 1.0 && skull.motion == Motion::Arrive);
        assert!(!v.get(SKULLS[3]).unwrap().shown);
        assert_eq!(v.get(LIVES).unwrap().motion, Motion::Arrive);
        let enemies = v.get(ENEMIES).unwrap();
        assert_eq!((enemies.text.as_str(), enemies.motion), ("Enemies 9", Motion::None));
        assert_eq!(v.get(WAVE).unwrap().text, "Wave 3 of 5");
        assert!(!v.get(ROUND).unwrap().shown);
        let out = values(&State {
            lives: Some(("No lives".into(), LivesLook::Out)),
            ..State::default()
        });
        assert_eq!(out.get(LIVES).unwrap().style, Style::Flash(Pulse::TimeWarning));
        assert_eq!(out.get(LIVES).unwrap().motion, Motion::None);
    }

    /// Each named state's words are no wider than the element's longest, in
    /// characters: the room the neighbour on the line stands clear of.
    #[test]
    fn no_states_words_outgrow_their_longest() {
        for (name, s) in states() {
            let lives = s.lives.as_ref().map(|(t, _)| t.clone());
            for (words, longest) in [
                (&lives, LIVES_LONGEST),
                (&s.enemies, ENEMIES_LONGEST),
                (&s.wave, WAVE_LONGEST),
                (&s.round, ROUND_LONGEST),
                (&s.banner, BANNER_LONGEST),
            ] {
                let n = words.as_ref().map_or(0, |t| t.chars().count());
                assert!(n <= longest.chars().count(), "{name}: {words:?}");
            }
        }
    }

    /// A skull switched on blinks three times in half a second and stays
    /// lit; one already on does not blink again when another comes on.
    #[test]
    fn a_skull_blinks_three_times_when_switched_on() {
        use crate::motion::{self, BLINK_MS, BLINKS};
        let skulls = |on: [bool; SKULL_SLOTS]| values(&State { skulls: on, ..State::default() });
        let off = skulls([false; SKULL_SLOTS]);
        let mut one = [false; SKULL_SLOTS];
        one[2] = true;
        let on = skulls(one);
        let (before, now) = (off.get(SKULLS[2]).unwrap(), on.get(SKULLS[2]).unwrap());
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
            assert!(v.shown && v.fill == 1.0, "{ms}: steady after the blinks");
        }
        // The same value keeps its stamp; a second skull on restamps its
        // own value alone.
        assert_eq!(motion::restamp(Some((&stamped, 3_000.0)), now, true), None);
        let mut two = one;
        two[0] = true;
        let both = skulls(two);
        assert!(!motion::changed(now, both.get(SKULLS[2]).unwrap()));
        assert!(motion::changed(off.get(SKULLS[0]).unwrap(), both.get(SKULLS[0]).unwrap()));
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
