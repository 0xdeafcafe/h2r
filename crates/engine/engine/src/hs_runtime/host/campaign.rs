//! The guest's side of `sim_script::natives::campaign`: the controls block,
//! the profile training byte, the first player's look pitch (`0x00187f30`),
//! the flock pool (`0x002958a0`) and the seat test (`0x0011ab60`). Each
//! method names the guest fields it touches and is read against `h2 disasm`.
use super::{GuestHost, leaves, unchecked_body};
use crate::players_phases::{PLAYER_SIZE, PLAYERS, UNIT};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_core::det::X87;
use sim_script::natives::{HostResult, NONE, campaign::CampaignHost};

/// The controls block pointer (`[0x004e8c20]`, the local player slots at
/// `+0xc`), the profile table pointer (`[0x0051e9c0]`, `0x1b0` bytes a
/// profile, the training byte at `+0x194`), and the profile word of a
/// player record.
const CONTROLS: u32 = 0x004e_8c20;
const PROFILES: u32 = 0x0051_e9c0;
const PROFILE_SIZE: u32 = 0x1b0;
const TRAINING: u32 = 0x194;
const PLAYER_PROFILE: u32 = 0x28;
/// The look threshold the game writes (`0x0054e880`).
const LOOK_THRESHOLD: u32 = 0x0054_e880;
/// The unit body's look vector (`+0x18c`, three reals).
const LOOK_VECTOR: u32 = 0x18c;
/// The x87 control word the guest runs under: 53-bit precision, round to
/// nearest, every exception masked.
const CONTROL: u16 = 0x027f;
/// The flock pool pointer (`[0x0051ecb4]`: the count at `+0x38`, the used
/// bits at `+0x48`, the stride at `+0x24`, the data at `+0x44`), the byte
/// pointer whose `+1` enables the walk (`[0x004f55d0]`), the definition
/// table (`[[0x004e0350] + 0x354]`, `0x84` bytes a definition, its name at
/// `+0x80`), and a flock record's running byte.
const FLOCKS: u32 = 0x0051_ecb4;
const FLOCK_ENABLE: u32 = 0x004f_55d0;
const DEFINITIONS: u32 = 0x004e_0350;
const FLOCK_RUNNING: u32 = 0xe;
const FLOCK_SIZE: u32 = 40;

/// `0x00187f30`: the first local player's look pitch. The vector is read as
/// three singles and run on the x87 as the leaf does: `x*x`, `y*y`, their
/// sum, `fsqrt`, then `fpatan` with `z` the numerator, stored as a single.
fn look_pitch(m: &mut dyn GuestMemory) -> Result<u32, MemFault> {
    let controls = m.u32(CONTROLS)?;
    let mut player = NONE;
    for slot in 0..4u32 {
        let handle = m.u32(controls.wrapping_add(0xc + 4 * slot))?;
        if handle != NONE {
            player = handle;
            break;
        }
    }
    if player == NONE {
        return Ok(0);
    }
    let data = m.u32(m.u32(PLAYERS)?.wrapping_add(0x44))?;
    let unit = m.u32(data.wrapping_add((player & 0xffff).wrapping_mul(PLAYER_SIZE)).wrapping_add(UNIT))?;
    if unit == NONE {
        return Ok(0);
    }
    let vector = unchecked_body(m, unit)?.wrapping_add(LOOK_VECTOR);
    let (x, y, z) = (m.u32(vector)?, m.u32(vector.wrapping_add(4))?, m.u32(vector.wrapping_add(8))?);
    let fpu = X87::new(CONTROL);
    let (x, y, z) = (fpu.load32(x), fpu.load32(y), fpu.load32(z));
    let squares = fpu.add(fpu.mul(x, x), fpu.mul(y, y));
    Ok(fpu.store32(fpu.patan(z, fpu.sqrt(squares))))
}

/// `0x002958a0(name)`: the first used flock slot whose definition's name is
/// `name`, as a handle (the slot's salt word over its index), else none.
fn find_flock(m: &mut dyn GuestMemory, name: u32) -> Result<u32, MemFault> {
    if m.u8(m.u32(FLOCK_ENABLE)?.wrapping_add(1))? == 0 {
        return Ok(NONE);
    }
    let flocks = m.u32(FLOCKS)?;
    let mut index = 0i32;
    while index < m.i32(flocks.wrapping_add(0x38))? {
        let word = m.u32(m.u32(flocks.wrapping_add(0x48))?.wrapping_add(((index >> 5) as u32).wrapping_mul(4)))?;
        if word & (1u32 << (index & 31)) != 0 {
            let record = m
                .u32(flocks.wrapping_add(0x24))?
                .wrapping_mul(index as u32)
                .wrapping_add(m.u32(flocks.wrapping_add(0x44))?);
            let definition = i32::from(m.u16(record.wrapping_add(2))? as i16) as u32;
            let table = m.u32(m.u32(DEFINITIONS)?.wrapping_add(0x354))?;
            if m.u32(table.wrapping_add(definition.wrapping_mul(0x84)).wrapping_add(0x80))? == name {
                let salt = i32::from(m.u16(record)? as i16) as u32;
                return Ok(salt << 16 | index as u32);
            }
        }
        index += 1;
    }
    Ok(NONE)
}

impl CampaignHost for GuestHost<'_> {
    fn animate_list(&mut self, objects: Vec<u32>, graph: u32, name: u32, boolean: u8) -> HostResult<bool> {
        use super::super::animation::{Animation, request};
        if objects.is_empty() {
            return Ok(true);
        }
        request(Animation::StartList { objects, graph, name, boolean });
        // The driver resumes with the result of the entire list.
        Ok(true)
    }
    /// `[[0x004e8c20] + 0xc + 4 * user]`.
    fn local_players(&mut self) -> HostResult<[u32; 4]> {
        self.at(|m| {
            let controls = m.u32(CONTROLS)?;
            let mut players = [NONE; 4];
            for (slot, player) in players.iter_mut().enumerate() {
                *player = m.u32(controls.wrapping_add(0xc + 4 * slot as u32))?;
            }
            Ok(players)
        })
    }
    /// The signed word `+0x28` of the player's record.
    fn player_profile(&mut self, player: u32) -> HostResult<i16> {
        self.at(|m| {
            let data = m.u32(m.u32(PLAYERS)?.wrapping_add(0x44))?;
            let record = data.wrapping_add((player & 0xffff).wrapping_mul(PLAYER_SIZE));
            Ok(m.u16(record.wrapping_add(PLAYER_PROFILE))? as i16)
        })
    }
    /// `[[0x0051e9c0] + profile * 0x1b0 + 0x194] |= bits`.
    fn profile_training_or(&mut self, profile: i16, bits: u8) -> HostResult<()> {
        self.at(|m| {
            let at = m
                .u32(PROFILES)?
                .wrapping_add((i32::from(profile) as u32).wrapping_mul(PROFILE_SIZE))
                .wrapping_add(TRAINING);
            let old = m.u8(at)?;
            m.set_u8(at, old | bits)
        })
    }
    fn player0_look_pitch(&mut self) -> HostResult<u32> {
        self.at(look_pitch)
    }
    fn look_threshold(&mut self) -> HostResult<u32> {
        self.at(|m| m.u32(LOOK_THRESHOLD))
    }
    fn find_flock(&mut self, name: u32) -> HostResult<u32> {
        self.at(|m| find_flock(m, name))
    }
    /// `[[0x0051ecb4] + 0x44] + (flock & 0xffff) * 40 + 0xe`.
    fn set_flock_running(&mut self, flock: u32, on: bool) -> HostResult<()> {
        self.at(|m| {
            let data = m.u32(m.u32(FLOCKS)?.wrapping_add(0x44))?;
            let at = data.wrapping_add((flock & 0xffff).wrapping_mul(FLOCK_SIZE)).wrapping_add(FLOCK_RUNNING);
            m.set_u8(at, u8::from(on))
        })
    }
    fn custom_animation_playing(&mut self, unit: u32) -> HostResult<bool> {
        self.at(|m| leaves::custom_animation_playing(m, unit))
    }
    fn unit_in_vehicle_seat(&mut self, name: u32, unit: u32, vehicle: u32) -> HostResult<bool> {
        self.at(|m| Ok(leaves::leaf_unit_scripting_vehicle_test_seat(m, name, unit, vehicle)? != 0))
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::animation::Animation;
    use super::super::super::builtins::Outcome;
    use super::super::super::{EngineCall, builtins};
    use super::*;
    use guest_layout::testing::FakeGuest;
    use hs::vm::{Cell, HsType};

    const CTRL: u32 = 0x0070_0000;
    const PLAYER_DATA: u32 = 0x0070_1000;
    const PLAYER_ARRAY: u32 = 0x0070_2000;
    const PROFILE_TABLE: u32 = 0x0070_3000;
    const OBJECT_ARRAY: u32 = 0x0070_4000;
    const OBJECT_DATA: u32 = 0x0070_5000;
    const BODY: u32 = 0x0070_6000;
    const FLOCK_ARRAY: u32 = 0x0070_7000;
    const FLOCK_BITS: u32 = 0x0070_7800;
    const FLOCK_DATA: u32 = 0x0070_8000;
    const DEFS_PTR: u32 = 0x0070_9000;
    const DEFS: u32 = 0x0070_a000;
    const ENABLE: u32 = 0x0070_b000;

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        for at in [
            CTRL, PLAYER_DATA, PLAYER_ARRAY, PROFILE_TABLE, OBJECT_ARRAY, OBJECT_DATA, BODY, FLOCK_ARRAY, FLOCK_DATA,
            DEFS_PTR, DEFS, ENABLE,
        ] {
            g.map(at, 0x1000);
        }
        g.map(0x004e_8000, 0x1000).map(0x0051_e000, 0x1000).map(0x0054_e000, 0x1000);
        g.map(0x004e_0000, 0x1000).map(0x004f_5000, 0x1000);
        g.put_u32(CONTROLS, CTRL).put_u32(PLAYERS, PLAYER_ARRAY).put_u32(PLAYER_ARRAY + 0x44, PLAYER_DATA);
        g.put_u32(PROFILES, PROFILE_TABLE);
        g
    }

    fn outcome(g: &mut FakeGuest, evaluate: u32, arguments: &[Cell]) -> Outcome {
        let call = EngineCall {
            index: 0,
            name: None,
            evaluate,
            return_type: HsType::VOID,
            parameters: &[],
            arguments,
            thread: 0,
        };
        builtins::run(g, &call).expect("a Rust body")
    }

    fn builtin(g: &mut FakeGuest, evaluate: u32) -> Cell {
        outcome(g, evaluate, &[]).done().expect("no fault")
    }

    #[test]
    fn training_marks_the_profile_of_each_local_player() {
        let mut g = guest();
        // User 1 and user 3 hold players 0 and 1; player 1 has no profile.
        g.put_u32(CTRL + 0xc, NONE).put_u32(CTRL + 0x10, 0x8000_0000).put_u32(CTRL + 0x14, NONE);
        g.put_u32(CTRL + 0x18, 0x8000_0001);
        g.put_u16(PLAYER_DATA + PLAYER_PROFILE, 2);
        g.put_u16(PLAYER_DATA + PLAYER_SIZE + PLAYER_PROFILE, 0xffff);
        g.put_u8(PROFILE_TABLE + 2 * PROFILE_SIZE + TRAINING, 0x10);
        builtin(&mut g, 0x002a_a890);
        assert_eq!(g.u8(PROFILE_TABLE + 2 * PROFILE_SIZE + TRAINING).unwrap(), 0x11);
        builtin(&mut g, 0x002a_a8d0);
        assert_eq!(g.u8(PROFILE_TABLE + 2 * PROFILE_SIZE + TRAINING).unwrap(), 0x15);
        assert_eq!(g.u8(PROFILE_TABLE + PROFILE_SIZE + TRAINING).unwrap(), 0, "profile 1 is not named");
    }

    #[test]
    fn looking_up_and_down_compare_the_pitch_with_the_threshold() {
        let mut g = guest();
        g.put_u32(CTRL + 0xc, 0x8000_0000).put_u32(CTRL + 0x10, NONE);
        g.put_u32(PLAYER_DATA + UNIT, 0x8000_0000);
        g.put_u32(super::super::OBJECTS, OBJECT_ARRAY).put_u32(OBJECT_ARRAY + 0x44, OBJECT_DATA);
        g.put_u32(OBJECT_DATA + 8, BODY);
        // Straight ahead and up: x = 1, y = 0, z = 1 is 45 degrees.
        g.put_f32(BODY + LOOK_VECTOR, 1.0).put_f32(BODY + LOOK_VECTOR + 4, 0.0).put_f32(BODY + LOOK_VECTOR + 8, 1.0);
        g.put_f32(LOOK_THRESHOLD, 0.5);
        assert_eq!(builtin(&mut g, 0x002a_9400).0, 1);
        assert_eq!(builtin(&mut g, 0x002a_9430).0, 0);
        g.put_f32(BODY + LOOK_VECTOR + 8, -1.0);
        assert_eq!(builtin(&mut g, 0x002a_9400).0, 0);
        assert_eq!(builtin(&mut g, 0x002a_9430).0, 1);
        g.put_f32(BODY + LOOK_VECTOR + 8, 0.1);
        assert_eq!(builtin(&mut g, 0x002a_9400).0, 0, "below the threshold");
        assert_eq!(builtin(&mut g, 0x002a_9430).0, 0);
        let pitch = f32::from_bits(GuestHost::new(&mut g).player0_look_pitch().unwrap());
        assert!((pitch - 0.1f32.atan2(1.0)).abs() < 1e-6);
    }

    /// The tutorial's gate (`test_mindread_up`): the threshold is the
    /// retail constant `[0x45dcdc]` (15 degrees, written to `[0x54e880]` by
    /// the static initialiser `0x3777d0`), and `player0_looking_up` is true
    /// from a look pitched 15 degrees up, false below it.
    #[test]
    fn looking_up_passes_at_the_tutorials_fifteen_degrees() {
        let mut g = guest();
        g.put_u32(CTRL + 0xc, 0x8000_0000).put_u32(CTRL + 0x10, NONE);
        g.put_u32(PLAYER_DATA + UNIT, 0x8000_0000);
        g.put_u32(super::super::OBJECTS, OBJECT_ARRAY).put_u32(OBJECT_ARRAY + 0x44, OBJECT_DATA);
        g.put_u32(OBJECT_DATA + 8, BODY);
        g.put_u32(LOOK_THRESHOLD, 0.261_799_4f32.to_bits());
        for (degrees, up) in [(20.0f32, 1), (16.0, 1), (10.0, 0), (0.0, 0), (-20.0, 0)] {
            let r = degrees.to_radians();
            g.put_f32(BODY + LOOK_VECTOR, r.cos()).put_f32(BODY + LOOK_VECTOR + 4, 0.0).put_f32(BODY + LOOK_VECTOR + 8, r.sin());
            assert_eq!(builtin(&mut g, 0x002a_9400).0, up, "{degrees} degrees");
        }
    }

    #[test]
    fn no_player_or_no_unit_looks_neither_way_past_a_positive_threshold() {
        let mut g = guest();
        g.put_u32(CTRL + 0xc, NONE).put_u32(CTRL + 0x10, NONE).put_u32(CTRL + 0x14, NONE).put_u32(CTRL + 0x18, NONE);
        g.put_f32(LOOK_THRESHOLD, 0.5);
        assert_eq!(GuestHost::new(&mut g).player0_look_pitch().unwrap(), 0);
        assert_eq!(builtin(&mut g, 0x002a_9400).0, 0);
        // A player with no unit answers zero too.
        g.put_u32(CTRL + 0xc, 0x8000_0000).put_u32(PLAYER_DATA + UNIT, NONE);
        assert_eq!(GuestHost::new(&mut g).player0_look_pitch().unwrap(), 0);
        // A zero threshold is passed by a zero pitch, in both directions.
        g.put_f32(LOOK_THRESHOLD, 0.0);
        assert_eq!(builtin(&mut g, 0x002a_9400).0, 1);
        assert_eq!(builtin(&mut g, 0x002a_9430).0, 1);
    }

    fn flocks(g: &mut FakeGuest) {
        g.put_u32(FLOCK_ENABLE, ENABLE).put_u8(ENABLE + 1, 1);
        g.put_u32(FLOCKS, FLOCK_ARRAY).put_u32(FLOCK_ARRAY + 0x38, 3).put_u32(FLOCK_ARRAY + 0x48, FLOCK_BITS);
        g.put_u32(FLOCK_ARRAY + 0x24, FLOCK_SIZE).put_u32(FLOCK_ARRAY + 0x44, FLOCK_DATA);
        g.put_u32(DEFINITIONS, DEFS_PTR).put_u32(DEFS_PTR + 0x354, DEFS);
        // Slots 0 and 2 are used; slot 1 is not, and names the same definition.
        g.put_u32(FLOCK_BITS, 0b101);
        for (slot, definition, salt) in [(0u32, 0u16, 0x8001u16), (1, 1, 0x8002), (2, 1, 0x8003)] {
            g.put_u16(FLOCK_DATA + slot * FLOCK_SIZE, salt).put_u16(FLOCK_DATA + slot * FLOCK_SIZE + 2, definition);
        }
        g.put_u32(DEFS + 0x80, 0x1111).put_u32(DEFS + 0x84 + 0x80, 0x2222);
    }

    fn named(g: &mut FakeGuest, evaluate: u32, name: u32) -> u32 {
        outcome(g, evaluate, &[Cell(name)]).done().expect("no fault").0
    }

    #[test]
    fn flocks_start_and_stop_by_the_name_of_their_definition() {
        let mut g = guest();
        flocks(&mut g);
        assert_eq!(named(&mut g, 0x002a_6200, 0x2222), 1);
        assert_eq!(g.u8(FLOCK_DATA + 2 * FLOCK_SIZE + FLOCK_RUNNING).unwrap(), 1, "the used slot of that name");
        assert_eq!(g.u8(FLOCK_DATA + FLOCK_SIZE + FLOCK_RUNNING).unwrap(), 0, "the unused slot is skipped");
        assert_eq!(named(&mut g, 0x002a_6270, 0x2222), 1);
        assert_eq!(g.u8(FLOCK_DATA + 2 * FLOCK_SIZE + FLOCK_RUNNING).unwrap(), 0);
        assert_eq!(named(&mut g, 0x002a_6200, 0x9999), 0, "no flock of that name");
        assert_eq!(GuestHost::new(&mut g).find_flock(0x1111).unwrap(), 0x8001_0000);
        assert_eq!(GuestHost::new(&mut g).find_flock(0x2222).unwrap(), 0x8003_0002);
        g.put_u8(ENABLE + 1, 0);
        assert_eq!(named(&mut g, 0x002a_6200, 0x1111), 0, "the walk is off while the enable byte is clear");
    }

    #[test]
    fn custom_animation_predicate_reads_the_live_channel_and_rejects_missing_bindings() {
        let mut g = guest();
        let unit = 0x8000_0000;
        let playing = |g: &mut FakeGuest| named(g, 0x002a_37a0, unit);
        assert_eq!(named(&mut g, 0x002a_37a0, NONE), 0);
        g.put_u32(super::super::OBJECTS, OBJECT_ARRAY).put_u32(OBJECT_ARRAY + 0x44, OBJECT_DATA);
        g.put_u32(OBJECT_DATA + 8, BODY).put_u16(BODY + 0x12a, 0x300);
        let channel = BODY + 0x300;
        g.put_u32(channel, 1).put_u16(channel + 6, 2).put_u32(channel + 0x68, 3);
        assert_eq!(playing(&mut g), 0);
        g.put_u32(channel + 0x7c, 0x0e00_00c2);
        assert_eq!(playing(&mut g), 1);
        for (at, value) in [(channel, 1), (channel + 0x68, 3)] {
            g.put_u32(at, NONE);
            assert_eq!(playing(&mut g), 0);
            g.put_u32(at, value);
        }
        g.put_u16(channel + 6, u16::MAX);
        assert_eq!(playing(&mut g), 0);
    }

    #[test]
    fn the_relative_animations_start_with_the_object_in_the_all_word() {
        let mut g = guest();
        // The cells: unit, graph, name, boolean, relative object.
        let cells = [Cell(0x8000_0001), Cell(0x7001), Cell(0x55), Cell(1), Cell(0x8000_0002)];
        for (evaluate, looped) in [(0x002a_3600, 0), (0x002a_3670, 1)] {
            match outcome(&mut g, evaluate, &cells) {
                Outcome::Animate(started) => assert_eq!(
                    started,
                    Animation::Start {
                        graph: 0x7001,
                        unit: 0x8000_0001,
                        name: 0x55,
                        boolean: 1,
                        all: 0x8000_0002,
                        looped
                    }
                ),
                other => panic!("{other:?}"),
            }
        }
    }
}
