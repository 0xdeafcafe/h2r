use super::*;
use engine::game_shared::{ENGINES, FADE_TICKS, GAME, INDEX};
use guest_layout::memory::FlatMemory;
use ir::interp::{Cpu, Exit, FlatMemory as OracleMemory};
use lifted::{
    code::{StepError, run_until},
    image::Image,
};
use runtime::runner::HARNESS_EXIT;

const HUD_SHOULD_RENDER: u32 = 0x0015_9170;
const HUD_GET_FADE: u32 = 0x0015_91e0;
const BASE: u32 = 0x0045_0000;
const END: u32 = 0x0061_0000;
const STACK: u32 = 0x0060_f000;
const ENGINE_STATE: u32 = 0x0060_0000;
const PLAYER_ARRAY: u32 = 0x0060_2000;
const PLAYER_DATA: u32 = 0x0060_3000;
const PLAYER: Datum = Datum(0x8654_0003);
const CLOCK: u32 = 0x0060_4000;

fn fixture(image: &Image, loaded: bool, user: i16, ticks: u8, seconds: f32) -> FlatMemory {
    let mut ram = FlatMemory {
        base: BASE,
        bytes: image.ram.bytes[BASE as usize..END as usize].to_vec(),
    };
    ram.set_u32(STACK, HARNESS_EXIT).unwrap();
    ram.set_u32(GAME, ENGINE_STATE).unwrap();
    ram.set_u32(ENGINE_STATE + INDEX, 2).unwrap();
    ram.set_u32(ENGINES + 2 * 4, u32::from(loaded)).unwrap();
    ram.set_u32(PLAYERS.base, PLAYER_ARRAY).unwrap();
    ram.set_u32(PLAYER_ARRAY + DATA, PLAYER_DATA).unwrap();
    let player = PLAYER_DATA + u32::from(PLAYER.index()) * Player::SIZE;
    ram.set_u16(Player::LOCAL_USER.at(player), user as u16)
        .unwrap();
    ram.set_u8(FADE_TICKS.at(i32::from(user) as u32), ticks)
        .unwrap();
    ram.set_u32(GAME_TIME.base, CLOCK).unwrap();
    ram.set_f32(GameTime::SECONDS_PER_TICK.at(CLOCK), seconds)
        .unwrap();
    ram
}

fn start(entry: u32, user: i16, mxcsr: u32) -> Cpu {
    let mut cpu = Cpu {
        eip: entry,
        mxcsr,
        ..Cpu::default()
    };
    cpu.gpr[0] = 0xa5a5_5afe;
    cpu.gpr[1] = PLAYER.raw();
    cpu.gpr[2] = i32::from(user) as u32;
    cpu.gpr[4] = STACK;
    cpu.gpr[6] = 0x3168_2aec;
    cpu.xmm = [u128::MAX; 8];
    cpu
}

#[test]
fn visibility_and_fade_match_the_original_image() {
    let Some(image) = Image::get() else { return };
    let mut code = image.original();
    let cases = [
        (false, 0, 255, 0.125),
        (true, 0, 0, 1.0 / 32.0),
        (true, 1, 4, 1.0 / 32.0),
        (true, 2, 8, 1.0 / 32.0),
        (true, 3, 9, 1.0 / 32.0),
        (true, -1, 7, 1.0 / 30.0),
        (true, 3, 4, -0.03125),
        (true, 1, 1, -0.0),
        (true, 2, 0, f32::INFINITY),
        (true, 0, 1, f32::INFINITY),
        (true, 1, 1, f32::NEG_INFINITY),
        (true, 1, 0, f32::from_bits(0x7f81_2345)),
        (true, 0, 7, f32::from_bits(0xffc1_2345)),
        (true, 1, 1, f32::from_bits(1)),
        (true, 3, 255, 1.0 / 60.0),
    ];
    // Compare the exact result bits and sticky arithmetic flags under
    // normal, directed and denormal-flushing arithmetic.
    for mxcsr in [0x1f80, 0x3f80, 0x5f80, 0x7f80, 0x9fc0] {
        for (loaded, user, ticks, seconds) in cases {
            let native = fixture(image, loaded, user, ticks, seconds);
            for entry in [HUD_SHOULD_RENDER, HUD_GET_FADE] {
                let mut fp = Fp::modeled(mxcsr);
                let actual = if entry == HUD_SHOULD_RENDER {
                    u32::from(should_render(&native, PLAYER, &mut fp).unwrap())
                } else {
                    fade_scale(&native, i32::from(user), &mut fp)
                        .unwrap()
                        .to_bits()
                };
                let mut cpu = start(entry, user, mxcsr);
                let mut ram = OracleMemory {
                    base: BASE,
                    bytes: native.bytes.clone(),
                };
                run_until(&mut code, &mut cpu, &mut ram, 100, |cpu| {
                    cpu.eip == HARNESS_EXIT
                })
                .unwrap();
                assert_eq!(cpu.gpr[4], STACK + 4);
                let expected = if entry == HUD_SHOULD_RENDER {
                    cpu.gpr[0] & 0xff
                } else {
                    cpu.xmm[0] as u32
                };
                let case = (entry, mxcsr, loaded, user, ticks, seconds.to_bits());
                assert_eq!(actual, expected, "{case:x?}");
                assert_eq!(fp.mxcsr(), Some(cpu.mxcsr), "{case:x?}");
            }
        }
    }
}

#[test]
fn disabled_engine_skips_unavailable_player_and_timing_data() {
    let Some(image) = Image::get() else { return };
    let mut code = image.original();
    for loaded in [false, true] {
        for entry in [HUD_SHOULD_RENDER, HUD_GET_FADE] {
            let mut native = fixture(image, loaded, 2, 1, 1.0 / 32.0);
            let missing_player_array = END + 0x1000;
            let missing_clock = END + 0x2000;
            native.set_u32(PLAYERS.base, missing_player_array).unwrap();
            native.set_u32(GAME_TIME.base, missing_clock).unwrap();
            let mut fp = Fp::modeled(0x1f80);
            let actual = if entry == HUD_SHOULD_RENDER {
                should_render(&native, PLAYER, &mut fp).map(u32::from)
            } else {
                fade_scale(&native, 2, &mut fp).map(f32::to_bits)
            };
            let mut cpu = start(entry, 2, 0x1f80);
            let mut ram = OracleMemory {
                base: BASE,
                bytes: native.bytes,
            };
            let original = run_until(&mut code, &mut cpu, &mut ram, 100, |cpu| {
                cpu.eip == HARNESS_EXIT
            });
            if loaded {
                let Err(StepError::Exit(Exit::Memory { fault, .. })) = original else {
                    panic!("expected an original read fault at {entry:#x}: {original:?}");
                };
                let Err(EntryError::Fault(actual)) = actual else {
                    panic!("expected a typed read fault at {entry:#x}: {actual:?}");
                };
                assert_eq!(
                    (actual.addr, actual.len, actual.write),
                    (fault.addr, 4, fault.write)
                );
            } else {
                original.unwrap();
                let expected = if entry == HUD_SHOULD_RENDER {
                    cpu.gpr[0] & 0xff
                } else {
                    cpu.xmm[0] as u32
                };
                assert_eq!(actual, Ok(expected));
            }
        }
    }
}
