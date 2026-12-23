//! The camouflage switch `c5740` and the unit state sound `c5890`, as
//! kernels over a [`Callout`] host, transcribed from `h2 disasm`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Unit animation
//! requests"). The leaf `c5340` (the camouflage's ticks) runs as Rust;
//! `c5740` runs `c5890` as Rust at the `ESP` retail's call gives it, and
//! `c5890`'s one callee, `189210`, is a guest call at retail's `ESP` and
//! registers.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::fistp;
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::sse::Sse;
use crate::unit_part::UnitPart;

const NONE: u32 = u32::MAX;

/// `c5740`'s frame (`push ecx` and three pushes): its call to `c5890` is
/// made at the entry `ESP` less this.
pub const CAMO_FRAME: u32 = 0x10;
/// `c5890`'s frame (`sub esp, 10h` and `push edi`): `189210` is called at
/// its entry `ESP` less this, `edi` the four words at `E-10`.
pub const STATE_FRAME: u32 = 0x14;

/// The image's words and the guest callee, by address.
/// The guest functions.
pub mod callee {
    /// `189210 (eax 4000095, edi &{-1, sound, gain, 0})`: plays the sound
    /// on the object in `esi`.
    pub const SOUND: u32 = 0x0018_9210;
}

/// The guest globals and image constants.
pub mod global {
    /// The game globals (`[4e6948]`): `+8` the game mode, `+132` the
    /// campaign difficulty.
    pub const GAME_GLOBALS: u32 = 0x004e_6948;
    /// The players array (`[4e8c24]`, data at `+44`, `21c`-byte records;
    /// `+88` the player's flag).
    pub const PLAYERS: u32 = 0x004e_8c24;
    /// The Envy skull's byte.
    pub const ENVY: u32 = 0x004f_55dc;
    /// The tick rate's record (`[510c54]`, the rate at `+2`).
    pub const TICK_RATE: u32 = 0x0051_0c54;
    /// The globals tag (`[4e034c]`, `+134` the unit states' sounds, 8 bytes
    /// each from `+e8`).
    pub const GLOBALS: u32 = 0x004e_034c;
    /// The scales: the ticks' base and its two difficulty values, the
    /// ticks' scale, the camouflage's rate on and off, its ticks off, and
    /// the sound's gain.
    pub const K_ONE: u32 = 0x0045_dbc0;
    pub const K_HARD: u32 = 0x0045_dc2c;
    pub const K_LEGEND: u32 = 0x0045_dbbc;
    pub const K_TICKS: u32 = 0x0045_dc18;
    pub const K_RATE_ON: u32 = 0x0045_dc1c;
    pub const K_TICKS_OFF: u32 = 0x0045_dc00;
    pub const K_RATE_OFF: u32 = 0x0045_dc68;
}

guest_layout::layout! {
    /// The game globals the camouflage reads.
    pub struct Globals: 0x138 {
        /// The game mode: 1 is the campaign.
        MODE mode @ 0x08: u32,
        /// The campaign difficulty, 0 to 3.
        DIFFICULTY difficulty @ 0x132: i16,
        /// The table of sounds, eight bytes a state, from `+e8`.
        SOUNDS sounds @ 0x134: u32,
    }
}

guest_layout::layout! {
    /// A row of the players table.
    pub struct PlayerRow: 0x21c {
        /// The flag byte; 1 lets the unit camouflage.
        CAMO_FLAG camo_flag @ 0x88: u8,
    }
}

/// A sound state's offset in its row of the globals' sounds.
const SOUND_ROW: u32 = 0xe8;

/// `cvtsi2ss` of the tick rate (the word at `[[510c54]+2]`, sign-extended).
fn tick_rate<H: Callout>(h: &H) -> f32 {
    let at = h.read_u32(global::TICK_RATE).wrapping_add(2);
    f32::from(h.read_u16(at) as i16)
}

/// `c5340 () -> ax`: the camouflage's ticks: the tick rate times
/// `[45dc18]` times the difficulty's scale (`[45dbc0]`, or on the
/// campaign, mode 1, difficulty 2 `[45dc2c]` and 3 `[45dbbc]`), rounded to
/// nearest by `fistp`.
pub fn camo_ticks<H: Callout>(h: &H, s: &mut Sse) -> u16 {
    let globals = h.read_u32(global::GAME_GLOBALS);
    let mut scale = h.f32_at(global::K_ONE);
    let level = if h.field(globals, Globals::MODE) == 1 { h.field(globals, Globals::DIFFICULTY) } else { 1 };
    match level {
        2 => scale = h.f32_at(global::K_HARD),
        3 => scale = h.f32_at(global::K_LEGEND),
        _ => {}
    }
    let scale = s.mul(scale, h.f32_at(global::K_TICKS));
    let ticks = s.mul(tick_rate(h), scale);
    fistp(ticks) as u16
}

/// `c5890 (ax state)`; `ret`. `e` is its entry `ESP`; `ebx` and `esi` the
/// caller's, which `189210` reads (`esi` the object). With the globals'
/// sound for the state (`[[[4e034c]+134] + 8·state + e8]`) not none,
/// `189210` plays it with gain `[45dbc0]`. Answers `eax`: none, or
/// `189210`'s.
pub async fn state_sound<H: Callout>(h: &mut H, e: u32, state: u16, ebx: u32, esi: u32) -> u32 {
    let globals = h.read_u32(global::GLOBALS);
    let table = h.field(globals, Globals::SOUNDS);
    let at = table.wrapping_add((i32::from(state as i16) as u32).wrapping_mul(8)).wrapping_add(SOUND_ROW);
    let sound = h.read_u32(at);
    if sound == NONE {
        return NONE;
    }
    let gain = h.read_u32(global::K_ONE);
    let frame = e.wrapping_sub(0x10);
    h.write_u32(frame, NONE);
    h.write_u32(frame.wrapping_add(4), sound);
    h.write_u32(frame.wrapping_add(8), gain);
    h.write_u32(frame.wrapping_add(0xc), 0);
    h.enter(e.wrapping_sub(STATE_FRAME));
    let g = GuestCall::new(callee::SOUND)
        .eax(0x0400_0095)
        .ecx(globals)
        .edx(table)
        .ebx(ebx)
        .esi(esi)
        .edi(frame)
        .xmm0(u128::from(gain));
    h.call("unit state sound 189210", g).await.eax
}

/// `c5740 (eax unit; on: stack 0)`; `ret 4`. `e` is the entry `ESP`;
/// `ecx` and `ebx` the entry's (`ecx` retail's kept word at `E-4`, `ebx`
/// passed on to `189210` with its low byte the player's flag). Answers
/// `eax`, which no caller reads.
///
/// Only a unit with a player (`+13c`) whose flag byte (`+88`) is 1, or in
/// the campaign (mode 1) with the Envy skull. Switching on, a unit with
/// no parent (`+1fc`) and mode 0 takes mode 1, the ticks of `c5340`, flag
/// bit 3 and the rate `[45dc1c]` per tick, then state 0; any other unit
/// state 2. Switching off, mode 1 takes mode 2, the ticks `[45dc00]` per
/// tick (written as retail over `on` at `E+4`, `fistp` into `E-4`), flag
/// bit 3 cleared and the rate `[45dc68]` per tick, then state 1.
pub async fn camo_set<H: Callout>(h: &mut H, e: u32, unit: u32, on: u32, ecx: u32, ebx: u32) -> u32 {
    let mut s = Sse::new();
    h.write_u32(e.wrapping_sub(4), ecx);
    let body = h.body(Datum(unit));
    let part = kind_part(body);
    let link = h.field(part, UnitPart::PLAYER).0;
    if link == NONE {
        return (unit & 0xffff).wrapping_mul(3);
    }
    let players = h.read_u32(h.read_u32(global::PLAYERS).wrapping_add(0x44));
    let flag = h.field(players.wrapping_add((link & 0xffff).wrapping_mul(PlayerRow::SIZE)), PlayerRow::CAMO_FLAG);
    let ebx = (ebx & !0xff) | u32::from(flag);
    if flag != 1 && (h.field(h.read_u32(global::GAME_GLOBALS), Globals::MODE) != 1 || h.read_u8(global::ENVY) == 0) {
        return 1;
    }
    let state = if on as u8 != 0 {
        if h.field(part, UnitPart::SEAT) != -1 || h.field(part, UnitPart::CAMO_MODE) != 0 {
            2
        } else {
            h.set_field(part, UnitPart::CAMO_MODE, 1);
            let ticks = camo_ticks(h, &mut s);
            h.set_field(part, UnitPart::CAMO_TICKS, ticks as i16);
            let flags = h.field(part, UnitPart::FLAGS);
            h.set_field(part, UnitPart::FLAGS, flags | 8);
            let rate = s.mul(tick_rate(h), h.f32_at(global::K_RATE_ON));
            h.set_field(part, UnitPart::CAMO_RATE, rate);
            0
        }
    } else {
        if h.field(part, UnitPart::CAMO_MODE) != 1 {
            return 1;
        }
        h.set_field(part, UnitPart::CAMO_MODE, 2);
        let ticks = s.mul(tick_rate(h), h.f32_at(global::K_TICKS_OFF));
        h.write_u32(e.wrapping_add(4), ticks.to_bits());
        let whole = fistp(ticks) as u32;
        h.write_u32(e.wrapping_sub(4), whole);
        h.set_field(part, UnitPart::CAMO_TICKS, whole as u16 as i16);
        let flags = h.field(part, UnitPart::FLAGS);
        h.set_field(part, UnitPart::FLAGS, flags & !8);
        let rate = s.mul(tick_rate(h), h.f32_at(global::K_RATE_OFF));
        h.set_field(part, UnitPart::CAMO_RATE, rate);
        1
    };
    let inner = e.wrapping_sub(CAMO_FRAME).wrapping_sub(4);
    state_sound(h, inner, state, ebx, unit).await
}
