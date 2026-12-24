//! The evaluators `engine::hs_runtime`'s `unit_commands` follows, over the
//! world's second object. Every case lays out the whole of what it reads, so
//! the cases hold in any order.
use super::{BODIES, BODY_SIZE, Case, TAG_INSTANCE, TIME, WORLD, World, word};

/// The object's definition, its damage model, the damage information and
/// the globals with the flip angle: free room at the top of the world
/// region (so the byte compare covers them).
const OBJECT_DEFINITION: u32 = WORLD + 0xfc00;
const DAMAGE_MODEL: u32 = WORLD + 0xfc80;
const INFORMATION: u32 = WORLD + 0xfd00;
const GLOBALS: u32 = WORLD + 0xfd80;
const PHYSICS: u32 = WORLD + 0xfe80;
/// The tag indices the definition and the model stand at.
const DEFINITION_TAG: u32 = 2;
const MODEL_TAG: u32 = 3;
const BODY: u32 = BODIES + BODY_SIZE;
const STATE: u32 = BODY + 0x288;

type Pokes = Vec<(u32, Vec<u8>)>;

fn fixture() -> Pokes {
    vec![
        word(0x004e_3b44, TAG_INSTANCE),
        word(TAG_INSTANCE + DEFINITION_TAG * 16 + 8, OBJECT_DEFINITION),
        word(TAG_INSTANCE + MODEL_TAG * 16 + 8, DAMAGE_MODEL),
        word(BODY, DEFINITION_TAG),
        word(OBJECT_DEFINITION + 0x38, MODEL_TAG),
        word(DAMAGE_MODEL + 0x60, 1),
        word(DAMAGE_MODEL + 0x64, INFORMATION),
        word(0x004e_034c, GLOBALS),
        word(GLOBALS + 0xf4, PHYSICS),
        word(0x0051_0c54, TIME),
        (TIME + 2, 30u16.to_le_bytes().to_vec()),
        (BODY + 0x33e, 0x200u16.to_le_bytes().to_vec()),
    ]
}

pub(super) fn cases(w: &World, game: (u32, u16, u8, u16), cases: &mut Vec<Case>) {
    let unit = w.objects[1];
    let mut case = |evaluate: u32, arguments: &[u32], more: Pokes| {
        let mut pokes = fixture();
        pokes.extend(more);
        cases.push(Case {
            evaluate,
            arguments: arguments.to_vec(),
            game,
            pokes,
        })
    };

    // object_set_shadowless: forced, or the definition's choice.
    for flag in [0u32, 1, 0x80, 0x100] {
        for choice in [0u8, 1, 0xfe] {
            for flags in [0u32, 0x1_0000, u32::MAX, !0x1_0000] {
                case(
                    0x002a_1660,
                    &[unit, flag],
                    vec![(OBJECT_DEFINITION + 2, vec![choice]), word(BODY + 4, flags)],
                );
            }
        }
    }
    case(0x002a_1660, &[u32::MAX, 1], vec![word(BODY + 4, 0)]);

    // scripted_object_function_set. The clamp preserves signed zero and
    // unordered values. Poison both sides of the four-float array.
    let globals = WORLD + 0xff00;
    for index in [0, 1, 2, 3, 4, 0x10000, 0x8000_0000, u32::MAX] {
        for input in [
            0,
            0x8000_0000,
            1,
            0x3f00_0000,
            0x3f80_0000,
            0x3f80_0001,
            0xbf80_0000,
            0x7f80_0000,
            0xff80_0000,
            0x7fc0_0001,
            0x7f80_1234,
        ] {
            case(
                0x002a_16b0,
                &[index, input],
                vec![word(0x004d_e2f4, globals), (globals + 0x6c, vec![0xa5; 24])],
            );
        }
    }

    // object_vitality_pinned: each gate, around the pinned value (0.0002,
    // `0x3951b717`).
    let pinned = |own: u16, model: u32, count: u32, flags: u8, vitality: u32| -> Pokes {
        vec![
            (BODY + 0x10a, own.to_le_bytes().to_vec()),
            word(OBJECT_DEFINITION + 0x38, model),
            word(DAMAGE_MODEL + 0x60, count),
            (INFORMATION, vec![flags]),
            word(BODY + 0xec, vitality),
        ]
    };
    for (own, model, count, flags) in [
        (0x4000u16, MODEL_TAG, 1u32, 0u8),
        (0, MODEL_TAG, 1, 0x80),
        (0, MODEL_TAG, 1, 0x7f),
        (0, u32::MAX, 1, 0x80),
        (0, MODEL_TAG, 0, 0x80),
        (0, MODEL_TAG, u32::MAX, 0x80),
        (0x8000, MODEL_TAG, 0, 0),
    ] {
        for vitality in [
            0,
            0x8000_0000,
            0x3951_b717,
            0x3951_b718,
            (-1.0f32).to_bits(),
            1.0f32.to_bits(),
            0x7fc0_0001,
        ] {
            case(
                0x002a_2010,
                &[unit],
                pinned(own, model, count, flags, vitality),
            );
        }
    }
    case(0x002a_2010, &[u32::MAX], Vec::new());

    // unit_set_emotion_animation. First, middle and last string IDs from
    // the image table, then the default and an unknown name. The signed
    // unit offset also reaches a state before the start of the unit.
    for name in [0x0600_0084, 0x0700_01a9, 0x0400_01af, 0x0700_0001, 0] {
        for (offset, animation, rate) in [
            (0x200i16, 0x0000_ffff, 30i16),
            (-0x80, 0x1234_0000, 60),
            (0x200, 0xffff_0000, 30),
            (0x200, 0, 0),
            (0x200, 0, -30),
        ] {
            let at = BODY.wrapping_add(i32::from(offset) as u32);
            case(
                0x002a_3bd0,
                &[unit, name],
                vec![
                    (BODY + 0x33e, offset.to_le_bytes().to_vec()),
                    word(at + 0x5c, animation),
                    (at + 0x60, vec![0xa5; 16]),
                    (TIME + 2, rate.to_le_bytes().to_vec()),
                ],
            );
        }
    }
    case(0x002a_3bd0, &[u32::MAX, 0x0600_0084], Vec::new());

    // The weapon blends: the clear, a fresh start, the same blend again, a
    // new duration or direction, and the ends of the tick count.
    for evaluate in [0x002a_4440, 0x002a_4490] {
        for ticks in [
            0u32,
            1,
            2,
            30,
            60,
            127,
            128,
            1000,
            0x7fff,
            0x8000,
            0xffff,
            0x0001_001e,
        ] {
            for state in [
                [0u8, 0, 7, 0],
                [9, 29, 7, 0],
                [9, 29, 7, 1],
                [9, 29, 7, 2],
                [100, 1, 7, 0],
                [0x80, 0x80, 7, 3],
                [127, 126, 7, 1],
            ] {
                case(evaluate, &[unit, ticks], vec![(STATE, state.to_vec())]);
            }
        }
        // The tick rate decides the duration, ties rounding to even.
        for rate in [0u16, 15, 45, 60, 0xffff] {
            for ticks in [1u32, 3, 5, 30] {
                case(
                    evaluate,
                    &[unit, ticks],
                    vec![
                        (TIME + 2, rate.to_le_bytes().to_vec()),
                        (STATE, vec![50, 40, 7, 0]),
                    ],
                );
            }
        }
        // The rate other cases expect.
        case(evaluate, &[u32::MAX, 30], Vec::new());
    }

    // ai_vehicle_overturned: the up component around the cosine.
    for angle in [0.0f32, 0.5, 1.0, -0.5, 3.0, f32::NAN] {
        for up in [
            -1.0f32,
            0.0,
            0.479_425_54,
            0.841_470_96,
            0.877_582_55,
            1.0,
            f32::NAN,
        ] {
            case(
                0x002a_60f0,
                &[unit],
                vec![
                    word(PHYSICS + 0x70, angle.to_bits()),
                    word(BODY + 0x84, up.to_bits()),
                ],
            );
        }
    }
    case(0x002a_60f0, &[u32::MAX], Vec::new());
}
