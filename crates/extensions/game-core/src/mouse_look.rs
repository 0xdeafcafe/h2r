//! Direct mouse look's game side (docs/platform/input/input.md, "Mouse
//! look"): the look sink XAPI hands each read's turn to.
//!
//! The keyboard pad turns mouse counts into an angle (`input::look`), and
//! the angle rides with the `XInputGetState` read that delivers it
//! (`InputManager::take_look`), through the input taps that log, replay or
//! replace a read (`xapi::tap::InputTap::look`). In that same read, before
//! the frame's player control `0x1870a0` integrates the stick and builds
//! the action, [`apply`] adds it to the facing in the player-control
//! record of the local user on that controller. The action then carries
//! the facing like any other, so films, Theater and the netcode see it.
//!
//! On top of the turn, from guest memory only, so a replay of the same
//! reads turns the same way:
//!
//! - **Look inversion**: the profile's, as the stick's remap `0x217c40`
//!   applies it: the port's look-rate record (`0x51ea18`, `0x1c` bytes a
//!   port) `+0x1a` set negates pitch (`engine::sim_seats::input::remap`).
//! - **Pitch limits**: the record's live limits (`touch_glue::turn`).
//! - **No turn** while the game holds look (scripted control,
//!   `touch_glue::LOOK_LOCKED`), unit input is disabled (players globals
//!   `+6`), a cinematic blocks input (`cinematic_barrier`), or the user has
//!   no unit.
//!
//! Zoom is divided out on the host before the read is taken
//! (`input::look::direct_turn`), so the logged angle is the applied one.

use std::sync::Mutex;

use guest_layout::DatumHandle;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::view::{Record, players};

use crate::layout_glue::Gm;
use crate::touch_glue as pc;

/// The look-rate records the remap reads, one a controller port.
pub use engine::sim_seats::input::{RATES, RATES_SIZE};
/// In a look-rate record: set, the stick's pitch is inverted.
pub const RATES_INVERT: u32 = 0x1a;
/// The players' globals pointer (`0x4e8c20`).
const PLAYERS_GLOBALS: u32 = crate::coop_jip::at::PLAYERS_GLOBALS;
/// In the players' globals: the shared unit-input-disable byte.
const INPUT_DISABLED: u32 = 6;
/// In the players' globals: the four local users' player datums.
const LOCAL_USERS: u32 = 0xc;
const USERS: u32 = 4;
/// A player's local controller index (i32, -1 for a remote player).
const PLAYER_CONTROLLER: u32 = guest_layout::player::Player::CONTROLLER.offset;

/// The local user (0 to 3) whose player is on controller `port`.
pub fn user_of_port(m: &dyn GuestMemory, port: u32) -> Option<u32> {
    let globals = m.u32(PLAYERS_GLOBALS).ok().filter(|&g| g != 0)?;
    let array = players::array(m).ok()??;
    (0..USERS).find(|&user| {
        let Some(id) = m
            .u32(globals.wrapping_add(LOCAL_USERS + 4 * user))
            .ok()
            .and_then(DatumHandle::from_raw)
        else {
            return false;
        };
        let Some(p) = array.get(m, id).ok().flatten() else {
            return false;
        };
        p.listed(m).unwrap_or(false)
            && m.u32(p.addr().wrapping_add(PLAYER_CONTROLLER)).ok() == Some(port)
    })
}

/// Whether the game takes no look from `user` now.
pub fn held(m: &dyn GuestMemory, user: u32) -> bool {
    let locked = m.u8(pc::LOOK_LOCKED + pc::LOOK_LOCKED_STRIDE * user).map_or(true, |b| b != 0);
    let disabled = m
        .u32(PLAYERS_GLOBALS)
        .ok()
        .filter(|&g| g != 0)
        .map_or(true, |g| m.u8(g.wrapping_add(INPUT_DISABLED)).map_or(true, |b| b != 0));
    let cinematic = engine::sim_seats::input::cinematic_barrier(|a| m.u8(a), |a| m.u32(a)).unwrap_or(true);
    locked || disabled || cinematic
}

/// `turn` (radians `[right, up]`) as the game applies it on controller
/// `port`: pitch negated when the port's profile inverts look.
pub fn game_turn(m: &dyn GuestMemory, port: u32, turn: input::look::Turn) -> (f64, f64) {
    let inverted = m
        .u8(RATES + RATES_SIZE * port + RATES_INVERT)
        .is_ok_and(|b| b != 0);
    let up = f64::from(turn[1]);
    (f64::from(turn[0]), if inverted { -up } else { up })
}

/// Adds `turn` to the facing of the local user on controller `port`. False
/// when nothing was turned: no such user, look held, no unit, a
/// non-finite turn or an unreadable record.
pub fn apply(m: &mut dyn GuestMemory, port: u32, turn: input::look::Turn) -> bool {
    if !(turn[0].is_finite() && turn[1].is_finite()) || turn == [0.0; 2] {
        return false;
    }
    let Some(user) = user_of_port(&*m, port) else {
        return false;
    };
    if held(&*m, user) {
        return false;
    }
    let Some(record) = m
        .u32(pc::PLAYER_CONTROL)
        .ok()
        .filter(|&b| b != 0)
        .map(|b| b.wrapping_add(pc::PC_HEADER + pc::PC_STRIDE * user))
    else {
        return false;
    };
    let unit = m.u32(record.wrapping_add(pc::PC_UNIT)).unwrap_or(u32::MAX);
    if unit == u32::MAX || unit == 0 {
        return false;
    }
    let t = game_turn(&*m, port, turn);
    pc::turn(&mut Mem(m), record, t)
}

/// Guest memory as [`Gm`], for `touch_glue`'s facing writes.
struct Mem<'a>(&'a mut dyn GuestMemory);

impl Gm for Mem<'_> {
    fn rd(&self, addr: u32, out: &mut [u8]) -> bool {
        self.0.read(addr, out).is_ok()
    }
    fn wr(&mut self, addr: u32, data: &[u8]) -> bool {
        self.0.write(addr, data).is_ok()
    }
}

/// XAPI's guest memory as `guest_layout`'s.
struct XapiMem<'a>(&'a mut dyn xapi::GuestMemory);

impl GuestMemory for XapiMem<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        let fault = MemFault { addr, len: buf.len() as u32, write: false };
        self.0.check(addr, buf.len(), false).map_err(|_| fault)?;
        self.0.read(addr, buf).map_err(|_| fault)
    }
    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        let fault = MemFault { addr, len: data.len() as u32, write: true };
        self.0.check(addr, data.len(), true).map_err(|_| fault)?;
        self.0.write(addr, data).map_err(|_| fault)
    }
}

/// Makes mouse look direct: XAPI hands each read's turn to [`apply`], and
/// the keyboard pad reports turns in place of right-stick deflection
/// (`input::look::set_direct`). Without XAPI (a host with no guest pads)
/// mouse look stays on the stick.
pub fn install_sink<S: xapi::Storage>(xapi: Option<&Mutex<xapi::Xapi<S>>>) {
    let Some(x) = xapi else { return };
    x.lock()
        .unwrap_or_else(|e| e.into_inner())
        .set_look_sink(Some(Box::new(
            |m: &mut dyn xapi::GuestMemory, port: usize, turn: input::look::Turn| {
                apply(&mut XapiMem(m), port as u32, turn);
            },
        )));
    input::look::set_direct(true);
}

#[cfg(test)]
#[path = "mouse_look_tests.rs"]
mod tests;
