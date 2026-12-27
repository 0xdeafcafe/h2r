//! `sim_script::natives::cs_motion` against the original `0x00277250` and
//! `0x00277120`, stepped from the same image: both must leave the command
//! script records byte for byte alike. The leaves write their own argument
//! slots; the stack is not compared.
//!
//! Needs the user's XBE (`H2_XBE`); skips without it.

use ir::interp::{Cpu, FlatMemory};
use sim_script::natives::HostResult;
use sim_script::natives::cs_motion::{self, CommandRecord};

const EXIT: u32 = 0xffff_fffc;
const PAUSE: u32 = 0x0027_7250;
const MOVE: u32 = 0x0027_7120;
/// The current script's index, the script array and the game time.
const CURRENT: u32 = 0x0050_2410;
const SCRIPTS: u32 = 0x0050_2408;
const TIME: u32 = 0x0051_0c54;
const SCRATCH: u32 = 0x0100_0000;
const ARRAY: u32 = SCRATCH;
const CLOCK: u32 = SCRATCH + 0x100;
const DATA: u32 = SCRATCH + 0x1000;
const STACK: u32 = SCRATCH + 0x8000;
const END: u32 = SCRATCH + 0x1_0000;
const RECORD: u32 = 0xd4;
const RECORDS: usize = 4 * RECORD as usize;

struct Game(FlatMemory);

impl Game {
    fn word(&self, at: u32) -> u32 {
        u32::from_le_bytes(self.0.bytes[at as usize..][..4].try_into().unwrap())
    }
}

impl CommandRecord for Game {
    fn command_store(&mut self, at: u32, bytes: &[u8]) -> HostResult<bool> {
        let index = self.word(CURRENT);
        if index == u32::MAX {
            return Ok(false);
        }
        let data = self.word(self.word(SCRIPTS) + 0x44);
        let at = (data + (index & 0xffff) * RECORD + at) as usize;
        self.0.bytes[at..at + bytes.len()].copy_from_slice(bytes);
        Ok(true)
    }

    fn tick_rate(&mut self) -> HostResult<i16> {
        Ok(self.word(self.word(TIME) + 2) as i16)
    }

    fn constant(&mut self, at: u32) -> HostResult<u32> {
        Ok(self.word(at))
    }
}

fn put(mem: &mut FlatMemory, at: u32, value: u32) {
    mem.bytes[at as usize..][..4].copy_from_slice(&value.to_le_bytes());
}

/// Values around every limit, both zeros, halves and the unrepresentable.
const REALS: [f32; 24] = [
    0.0,
    -0.0,
    0.5,
    1.5,
    2.5,
    -2.5,
    44.999,
    45.0,
    45.001,
    -45.0,
    -45.001,
    90.0,
    -90.0,
    134.999,
    135.0,
    135.001,
    -134.999,
    -135.0,
    180.0,
    1e9,
    -1e9,
    f32::INFINITY,
    f32::NEG_INFINITY,
    f32::NAN,
];

#[test]
fn motion_commands_match_lifted() {
    let Some(image) = lifted::image::Image::get() else {
        return;
    };
    let mut ram = image.fixture_ram(SCRATCH..END);
    let mut code = image.original();
    let pristine = ram.bytes.clone();
    for entry in [PAUSE, MOVE] {
        for (case, real) in REALS.into_iter().enumerate() {
            for (index, rate) in [(u32::MAX, 30i16), (0, 30), (0x1234_0002, 60), (3, -1)] {
                ram.bytes.copy_from_slice(&pristine);
                for at in (DATA..DATA + RECORDS as u32).step_by(4) {
                    put(&mut ram, at, at.wrapping_mul(0x9e37_79b9));
                }
                put(&mut ram, CURRENT, index);
                put(&mut ram, SCRIPTS, ARRAY);
                put(&mut ram, ARRAY + 0x44, DATA);
                put(&mut ram, TIME, CLOCK);
                put(&mut ram, CLOCK, u32::from(rate as u16) << 16);
                let bearing = (case as f32 * 7.25).to_bits();
                let distance = REALS[(case + 5) % REALS.len()].to_bits();
                let real = real.to_bits();
                put(&mut ram, STACK, EXIT);
                put(&mut ram, STACK + 4, if entry == PAUSE { real } else { bearing });
                put(&mut ram, STACK + 8, real);
                let mut game = Game(ram.clone());

                let mut cpu = Cpu {
                    gpr: [0, 0, 0, 0, STACK, 0, 0, 0],
                    eip: entry,
                    ..Cpu::default()
                };
                cpu.xmm[0] = u128::from(distance);
                lifted::code::run_until(&mut code, &mut cpu, &mut ram, 1000, |c| c.eip == EXIT)
                    .unwrap();

                if entry == PAUSE {
                    cs_motion::pause(&mut game, real).unwrap();
                } else {
                    cs_motion::move_in_direction(&mut game, bearing, distance, real).unwrap();
                }
                let records = DATA as usize..DATA as usize + RECORDS;
                assert_eq!(
                    game.0.bytes[records.clone()],
                    ram.bytes[records],
                    "{entry:#x} {:?} index {index:#x} rate {rate}",
                    f32::from_bits(real)
                );
            }
        }
    }
}
