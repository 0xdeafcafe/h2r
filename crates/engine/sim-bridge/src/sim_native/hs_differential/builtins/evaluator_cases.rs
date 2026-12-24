//! The evaluators `engine::hs_runtime`'s `evaluator_methods` follows: the
//! scenario interpolators over a scenario with four functions, and the
//! engine global writes. Every case lays out the whole of what it reads, so
//! the cases hold in any order.
use super::{Case, SCENARIO, SETTINGS_BLOCK, TIME, WORLD, World, word};

/// The x87 control word the game runs on, which the smooth curve rounds by.
pub(super) const X87_CONTROL: u16 = 0x027f;

/// The scenario's function records and their blobs, then the bloom override
/// block and the interpolator states, all in free room of the world region
/// (so the byte compare covers them).
const FUNCTIONS: u32 = WORLD + 0x9d00;
const BLOBS: u32 = WORLD + 0x9e00;
const BLOOM: u32 = WORLD + 0xb100;
const STATES: u32 = WORLD + 0xb140;

const NAMES: [u32; 4] = [0x1111, 0x2222, 0x3333, 0x4444];
const UNKNOWN: u32 = 0x9999;
const NO_PARENT: u16 = 0xffff;

type Pokes = Vec<(u32, Vec<u8>)>;

fn real(v: f32) -> u32 {
    v.to_bits()
}

/// What one interpolator's state holds.
#[derive(Clone, Copy)]
struct State {
    input: f32,
    from: f32,
    to: f32,
    current: f32,
    begin: f32,
    end: f32,
    phase: f32,
    flags: u8,
}

const AT_REST: State = State {
    input: 0.25,
    from: -1.0,
    to: 3.0,
    current: 15.0,
    begin: 10.0,
    end: 20.0,
    phase: 0.0,
    flags: 1,
};

fn state(index: u32, s: State) -> Pokes {
    let at = STATES + 4 + index * 0x20;
    let floats = [s.input, s.from, s.to, s.current, s.begin, s.end, s.phase];
    let mut bytes: Vec<u8> = floats
        .iter()
        .flat_map(|f| f.to_bits().to_le_bytes())
        .collect();
    bytes.push(s.flags);
    vec![(at, bytes)]
}

/// Function 0 maps 0..1 onto 10..20, 1 is raw, 2 is scaled by 0, and 3 has
/// no data and a parent out of range. All four states hold `s`.
fn fixture(s: State) -> Pokes {
    let mut pokes = vec![
        word(0x004e_0350, SCENARIO),
        word(SCENARIO + 0x3c0, 4),
        word(SCENARIO + 0x3c4, FUNCTIONS),
        word(0x004e_6740, STATES),
        word(STATES, NAMES[0]),
        word(0x0051_0c54, TIME),
        (TIME, vec![1]),
        word(TIME + 4, real(0.5)),
        word(TIME + 8, 20),
    ];
    for (i, (name, parent)) in NAMES
        .into_iter()
        .zip([NO_PARENT, NO_PARENT, 0, 7])
        .enumerate()
    {
        let i = i as u32;
        let (record, blob) = (FUNCTIONS + i * 0x18, BLOBS + i * 0x20);
        // Identity curves; only function 1's flags take the output raw.
        let flags = if i == 1 { 0xf0 } else { 0 };
        pokes.extend([
            word(record, name),
            word(record + 0xc, if i == 3 { 0 } else { 0x14 }),
            word(record + 0x10, blob),
            (record + 0x16, parent.to_le_bytes().to_vec()),
            (blob, vec![0, flags, 0, 0]),
            word(blob + 4, real(10.0)),
            word(blob + 8, real(20.0)),
        ]);
        pokes.extend(state(i, s));
    }
    pokes
}

/// [`fixture`] with more pokes on top.
fn with(s: State, more: impl IntoIterator<Item = (u32, Vec<u8>)>) -> Pokes {
    let mut pokes = fixture(s);
    pokes.extend(more);
    pokes
}

/// The interpolators that take a name first, and the arguments after it.
fn queries() -> Vec<(u32, Vec<u32>)> {
    let mut all = vec![
        (0x002a_ba10, vec![real(1.0), real(4.0)]),
        (0x002a_ba60, vec![]),
        (0x002a_bac0, vec![]),
        (0x002a_bb00, vec![]),
        (0x002a_bb50, vec![real(2.0)]),
        (0x002a_bc10, vec![1]),
        (0x002a_bca0, vec![1]),
        (0x002a_be70, vec![real(0.25), 1]),
        (0x002a_bbc0, vec![1]),
        (0x002a_bd30, vec![]),
        (0x002a_bd80, vec![]),
        (0x002a_bdd0, vec![]),
        (0x002a_be20, vec![]),
    ];
    for evaluate in [0x002a_bf00, 0x002a_bf60, 0x002a_bfc0] {
        all.push((evaluate, vec![real(0.5), 1]));
    }
    all
}

const NO_NAME: [u32; 3] = [0x002a_c020, 0x002a_c040, 0x002a_c060];

pub(super) fn cases(w: &World, game: (u32, u16, u8, u16), cases: &mut Vec<Case>) {
    let mut add = |evaluate: u32, arguments: &[u32], pokes: Pokes| {
        cases.push(Case {
            evaluate,
            arguments: arguments.to_vec(),
            game,
            pokes,
        })
    };
    let nan = f32::from_bits(0x7fc1_2345);
    let odd = [
        0.0,
        -0.0,
        0.25,
        0.5,
        1.0,
        -1.0,
        2.0,
        f32::INFINITY,
        f32::NEG_INFINITY,
        nan,
    ];

    // Every guard of the lookup: no states, no scenario, no name, a name no
    // function has, no functions, a negative count, and the clock absent in
    // both ways. A stopped state, so a restart reads the clock.
    let stopped = State {
        flags: 2,
        ..AT_REST
    };
    for (evaluate, rest) in queries() {
        let mut call = |name: u32, pokes: Pokes| {
            let arguments: Vec<u32> = std::iter::once(name).chain(rest.iter().copied()).collect();
            add(evaluate, &arguments, pokes);
        };
        for name in NAMES.into_iter().chain([UNKNOWN, 0]) {
            call(name, fixture(stopped));
        }
        call(NAMES[0], with(stopped, [word(0x004e_6740, 0)]));
        call(NAMES[0], with(stopped, [word(0x004e_0350, 0)]));
        for count in [0, u32::MAX, 1] {
            call(NAMES[1], with(stopped, [word(SCENARIO + 0x3c0, count)]));
        }
        call(NAMES[0], with(stopped, [word(0x0051_0c54, 0)]));
        call(NAMES[0], with(stopped, [(TIME, vec![0])]));
    }
    for evaluate in NO_NAME {
        add(evaluate, &[], fixture(stopped));
        add(evaluate, &[], with(stopped, [word(0x004e_6740, 0)]));
        add(evaluate, &[], with(stopped, [word(0x004e_0350, 0)]));
        for count in [0, u32::MAX, 1] {
            add(
                evaluate,
                &[],
                with(stopped, [word(SCENARIO + 0x3c0, count)]),
            );
        }
        add(evaluate, &[], with(stopped, [word(0x0051_0c54, 0)]));
        add(evaluate, &[], with(stopped, [(TIME, vec![0])]));
    }

    // Start, restart and stop over every flag byte that matters and ticks
    // either side of the span.
    for flags in [0, 1, 2, 3, 0xfc, 0xff] {
        for tick in [0, 20, 31, u32::MAX] {
            let pokes = || with(State { flags, ..AT_REST }, [word(TIME + 8, tick)]);
            for name in [NAMES[0], NAMES[2]] {
                add(0x002a_ba60, &[name], pokes());
                add(0x002a_bac0, &[name], pokes());
                add(0x002a_bb00, &[name], pokes());
                add(0x002a_bb50, &[name, 0x7f80_1234], pokes());
                for (to, duration) in [
                    (1.0, 4.0),
                    (-2.0, 0.0),
                    (nan, 1.5),
                    (0.25, -1.0),
                    (f32::INFINITY, nan),
                ] {
                    add(0x002a_ba10, &[name, real(to), real(duration)], pokes());
                }
            }
            add(0x002a_c020, &[], pokes());
            add(0x002a_c040, &[], pokes());
        }
    }
    // A running state beside a stopped one.
    for evaluate in [0x002a_c020, 0x002a_c040] {
        add(evaluate, &[], with(AT_REST, state(2, stopped)));
    }
    // Times that do not divide evenly.
    for tick_length in [1.0 / 30.0, f32::INFINITY, nan] {
        let pokes = || with(stopped, [word(TIME + 4, real(tick_length))]);
        add(0x002a_ba10, &[NAMES[0], real(1.0), real(0.1)], pokes());
        add(0x002a_bac0, &[NAMES[0]], pokes());
        add(0x002a_c040, &[], pokes());
    }

    // The current input, raw and through each function.
    for input in odd {
        for phase in [0.0, 0.3, -0.75] {
            let s = State {
                input,
                phase,
                ..AT_REST
            };
            for name in NAMES {
                for apply in [0, 1, 0x100, 0x101] {
                    add(0x002a_bbc0, &[name, apply], fixture(s));
                }
            }
            // A function that is its own parent.
            let own = (FUNCTIONS + 2 * 0x18 + 0x16, 2u16.to_le_bytes().to_vec());
            add(0x002a_bbc0, &[NAMES[2], 1], with(s, [own]));
        }
    }

    // Each endpoint and an arbitrary explicit input, both raw and through
    // the curve. Use a phase and distinct endpoints to expose field mixups.
    for value in odd {
        let s = State {
            from: value,
            to: -value,
            phase: 0.125,
            ..AT_REST
        };
        for name in NAMES {
            for apply in [0, 1, 0x100] {
                add(0x002a_bc10, &[name, apply], fixture(s));
                add(0x002a_bca0, &[name, apply], fixture(s));
                add(0x002a_be70, &[name, real(value), apply], fixture(s));
            }
        }
    }

    // The stored words, bit for bit.
    for bits in [0x7fc1_2345, 0xffc0_0000, 0x8000_0000, 0x0000_0001] {
        let v = f32::from_bits(bits);
        let s = State {
            begin: v,
            end: v,
            phase: v,
            ..AT_REST
        };
        for evaluate in [0x002a_bd30, 0x002a_bdd0, 0x002a_be20] {
            add(evaluate, &[NAMES[0]], fixture(s));
        }
    }

    // The span: inside, at and past each end, empty, reversed and not finite.
    let spans = [
        (15.0, 10.0, 20.0),
        (13.3, 10.0, 17.7),
        (10.0, 10.0, 20.0),
        (20.0, 10.0, 20.0),
        (25.0, 10.0, 20.0),
        (5.0, 10.0, 20.0),
        (1.0, 5.0, 5.0),
        (1.0, 5.0, 4.0),
        (nan, 10.0, 20.0),
        (15.0, nan, 20.0),
        (15.0, 10.0, nan),
        (f32::INFINITY, 10.0, f32::INFINITY),
        (15.0, f32::NEG_INFINITY, 20.0),
    ];
    for flags in [1, 3] {
        for (current, begin, end) in spans {
            let s = State {
                current,
                begin,
                end,
                flags,
                ..AT_REST
            };
            add(0x002a_bd80, &[NAMES[0]], fixture(s));
            for apply in [0, 1] {
                for t in [15.0, 12.1, 25.0, -5.0, nan] {
                    add(0x002a_bf60, &[NAMES[0], real(t), apply], fixture(s));
                }
                for delta in [0.0, 2.2, -30.0, f32::INFINITY] {
                    add(0x002a_bfc0, &[NAMES[2], real(delta), apply], fixture(s));
                }
            }
        }
        // The fraction form, which reads no span.
        for fraction in odd.into_iter().chain([0.1, 1.0 / 3.0, 0.999_999_94]) {
            for apply in [0, 1, 0x100] {
                let s = State { flags, ..AT_REST };
                for name in [NAMES[0], NAMES[1], NAMES[2]] {
                    add(0x002a_bf00, &[name, real(fraction), apply], fixture(s));
                }
            }
        }
    }
    // Ends that blend to a NaN or an infinity.
    for (from, to) in [
        (f32::INFINITY, f32::INFINITY),
        (nan, 1.0),
        (1.0, nan),
        (0.1, 0.7),
    ] {
        for fraction in [0.0, 0.3, 1.0] {
            let s = State {
                from,
                to,
                ..AT_REST
            };
            add(0x002a_bf00, &[NAMES[1], real(fraction), 0], fixture(s));
        }
    }

    // Flipping the last one looked up, from either side of the middle.
    for input in odd.into_iter().chain([0.499_999_97, 0.500_000_06]) {
        for name in [NAMES[0], NAMES[3], UNKNOWN, 0] {
            let s = State {
                input,
                flags: 3,
                ..AT_REST
            };
            add(0x002a_c060, &[], with(s, [word(STATES, name)]));
        }
    }

    // The engine globals.
    let physics = || vec![word(0x0051_e9c4, super::PHYSICS_BLOCK)];
    add(0x002a_2ad0, &[], physics());
    add(0x002a_2ad0, &[], physics());
    for evaluate in [0x002a_b520, 0x002a_b600] {
        for block in [SETTINGS_BLOCK, 0] {
            let filled = (SETTINGS_BLOCK + 0x1ac, vec![0x5a; 0xc]);
            add(evaluate, &[], vec![word(0x0050_93e0, block), filled]);
        }
    }
    let values = [0, 1, 0x100, 0x101, 0xff, u32::MAX];
    for a in values {
        for b in values {
            add(0x002a_b670, &[a, b], vec![]);
        }
        add(0x002a_b880, &[a], vec![]);
        add(0x002a_c1f0, &[a], vec![]);
    }
    let bloom = || vec![word(0x0050_93e4, BLOOM), (BLOOM, vec![0x5a; 0x28])];
    for evaluate in [0x002a_c660, 0x002a_c840, 0x002a_c890, 0x002a_c8e0] {
        for v in values {
            add(evaluate, &[v], bloom());
        }
    }
    for evaluate in [
        0x002a_c6b0,
        0x002a_c7a0,
        0x002a_c7f0,
        0x002a_c930,
        0x002a_c980,
    ] {
        for v in [
            0,
            real(0.5),
            real(-2.0),
            real(nan),
            real(f32::INFINITY),
            u32::MAX,
        ] {
            add(evaluate, &[v], bloom());
        }
    }

    control_cases(w, &mut add);
}

fn control_cases(w: &World, add: &mut impl FnMut(u32, &[u32], Pokes)) {
    use super::{
        CLOCK_BLOCK, CONTROL_BLOCK, CS_DATA, CS_POOL, GAME, HUD_BLOCK, HUD_FLAGS_BLOCK,
        PLAYER_POOL, SOUND_BLOCK,
    };

    // The game clock lives outside the compared world, so direct the
    // time-global pointer to a seeded block inside it for these setters.
    for rate in [0i16, 5, 15, 30, -30, i16::MAX] {
        for (from, to, seconds) in [
            (0.25, 2.0, 0.0),
            (2.0, 1.0, 2.25),
            (0.0, 99.0, -1.0),
            (-1.0, 99.0, 1.0),
            (0.0, f32::NAN, f32::NAN),
            (f32::NAN, f32::INFINITY, f32::INFINITY),
        ] {
            add(
                0x002a_95f0,
                &[real(from), real(to), real(seconds)],
                vec![
                    word(0x0051_0c54, CLOCK_BLOCK),
                    word(0x004e_6948, GAME),
                    (GAME + 0xe, rate.to_le_bytes().to_vec()),
                    (CLOCK_BLOCK, vec![0x5a; 0x40]),
                ],
            );
        }
    }

    for value in [0, 1, 0x80, 0x100, u32::MAX] {
        add(
            0x002a_a6a0,
            &[value],
            vec![
                word(0x0051_0c98, HUD_FLAGS_BLOCK),
                (HUD_FLAGS_BLOCK, vec![0xa5; 8]),
            ],
        );
    }
    for enabled in [0, 1, 0x80] {
        for name in [0x1234, 0x1001_1234] {
            add(
                0x002a_a430,
                &[name, 0x7fc0_0001],
                vec![
                    word(0x0051_ebf4, SOUND_BLOCK),
                    (SOUND_BLOCK + 0x14, vec![enabled]),
                    word(SOUND_BLOCK + 0x20, 0x1001_1234),
                    word(SOUND_BLOCK + 0x24, 0x5555_5555),
                ],
            );
        }
    }
    // A hole at either end and between active players, a player without
    // a screen and screen indices different from the controller slots.
    let [p, q, r] = w.players;
    let none = u32::MAX;
    let player_rows = WORLD + 0xe400;
    for players in [
        [none; 4],
        [none, p, q, r],
        [q, none, r, none],
        [p, p, none, q],
    ] {
        let mut pokes = vec![
            word(0x004e_8c20, CONTROL_BLOCK),
            word(0x004e_8c24, PLAYER_POOL),
            word(PLAYER_POOL + 0x44, player_rows),
            word(0x0051_e9c0, HUD_BLOCK),
            (HUD_BLOCK, vec![0xa5; 0x700]),
        ];
        for (i, player) in players.into_iter().enumerate() {
            pokes.push(word(CONTROL_BLOCK + 0xc + 4 * i as u32, player));
        }
        for (player, screen) in w.players.into_iter().zip([3i16, -1, 0]) {
            pokes.push((
                player_rows + (player & 0xffff) * 0x21c + 0x28,
                screen.to_le_bytes().to_vec(),
            ));
        }
        add(0x002a_a8b0, &[], pokes);
    }

    // Use independent room for the whole screen-effect block, including
    // the gamma field at +0x3f8.
    let screen = WORLD + 0xea80;
    let settings = |block, time: f64| {
        vec![
            word(0x0050_93e0, block),
            (screen, vec![0x5a; 0x400]),
            (0x0048_58a0, time.to_bits().to_le_bytes().to_vec()),
        ]
    };
    for block in [0, screen] {
        for index in [0, 1, 2, 3, 4, 0xffff, 0xabcd_0002] {
            add(0x002a_b140, &[index, 0x7f80_0001], settings(block, 0.0));
        }
        for base in [0.0, -0.0, 16_777_217.0, 0.1, f64::INFINITY] {
            for delta in [1.0, -0.125, f32::NAN, f32::NEG_INFINITY] {
                add(
                    0x002a_b2f0,
                    &[real(delta), real(0.25)],
                    settings(block, base),
                );
                add(
                    0x002a_b450,
                    &[real(2.0), real(0.5), real(delta)],
                    settings(block, base),
                );
            }
        }
        add(
            0x002a_b540,
            &[1, 2, 3, 4, 5, 6, 7, 0xffc0_0001],
            settings(block, 0.0),
        );
    }
    for value in [-1.0, -0.0, 0.0, 0.25, 5.0, 5.1, f32::INFINITY, f32::NAN] {
        add(0x002a_c450, &[real(value)], settings(screen, 0.0));
    }

    // populate_ai seeds the first actor's queue with record zero.
    for ai in w.ai {
        for next in [none, 0x1234_0001] {
            add(
                0x002a_68d0,
                &[ai],
                vec![
                    word(0x0050_2408, CS_POOL),
                    word(CS_POOL + 0x44, CS_DATA),
                    word(CS_DATA + 0x3c, next),
                    word(CS_DATA + 0xd4 + 0x3c, 2),
                    word(CS_DATA + 2 * 0xd4 + 0x3c, none),
                ],
            );
        }
    }
    // These run last because the atom stores replace the script fixture.
    for current in [none, 0x1234_0001] {
        let script = || {
            vec![
                word(0x0050_2408, CS_POOL),
                word(CS_POOL + 0x44, CS_DATA),
                word(0x0050_2410, current),
                (CS_DATA + 0xd4, vec![0xa5; 0xd4]),
            ]
        };
        for index in [0, 0xabcd_0005, 6, 0x8000, 0xffff] {
            add(0x002a_7a00, &[index], script());
            add(0x002a_80c0, &[index, w.ai[3], 0x1234, 0x5678], script());
        }
    }
}
