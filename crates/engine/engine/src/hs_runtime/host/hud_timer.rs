//! HUD clock shared by scenario scripts and the HUD draw.
//! `0x24c8e2`, `0x24c93f` and `0x2aaf30` through `0x2ab0a0` use
//! the 16 bytes starting at `[[0x5023f4] + 0x1398]`.
use super::{GuestHost, HUD_GLOBALS, record};
use sim_script::natives::{
    HostResult,
    hud_timer::{Clock, HudTimerHost},
};

const STARTED: u32 = 0x1398;
const DURATION: u32 = 0x139c;
const WARNING: u32 = 0x139e;
const X: u32 = 0x13a0;
const Y: u32 = 0x13a2;
const CORNER: u32 = 0x13a4;
const PAUSED: u32 = 0x13a6;
const SHOWN: u32 = 0x13a7;

impl HudTimerHost for GuestHost<'_> {
    fn hud_clock(&mut self) -> HostResult<Clock> {
        self.at(|m| {
            let hud = m.u32(HUD_GLOBALS)?;
            Ok(Clock {
                started: m.i32(hud.wrapping_add(STARTED))?,
                duration: m.u16(hud.wrapping_add(DURATION))? as i16,
                corner: m.u16(hud.wrapping_add(CORNER))? as i16,
                paused: m.u8(hud.wrapping_add(PAUSED))?,
                shown: m.u8(hud.wrapping_add(SHOWN))?,
            })
        })
    }

    fn start_hud_timer(&mut self, started: i32, duration: i16, corner: i16) -> HostResult<()> {
        self.at(|m| {
            let hud = m.u32(HUD_GLOBALS)?;
            m.set_u16(hud.wrapping_add(DURATION), duration as u16)?;
            m.set_u8(hud.wrapping_add(PAUSED), 0)?;
            m.set_u8(hud.wrapping_add(SHOWN), 1)?;
            m.set_i32(hud.wrapping_add(STARTED), started)?;
            m.set_u16(hud.wrapping_add(CORNER), corner as u16)
        })
    }

    fn set_hud_timer_warning(&mut self, ticks: i16) -> HostResult<()> {
        self.at(|m| m.set_u16(record(m, HUD_GLOBALS, WARNING)?, ticks as u16))
    }

    fn set_hud_timer_position(&mut self, x: i16, y: i16, corner: i16) -> HostResult<()> {
        self.at(|m| {
            let hud = m.u32(HUD_GLOBALS)?;
            m.set_u16(hud.wrapping_add(X), x as u16)?;
            m.set_u16(hud.wrapping_add(Y), y as u16)?;
            m.set_u16(hud.wrapping_add(CORNER), corner as u16)
        })
    }

    fn show_hud_timer(&mut self, shown: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, HUD_GLOBALS, SHOWN)?, shown))
    }

    fn pause_hud_timer(&mut self, paused: u8, duration: Option<i16>) -> HostResult<()> {
        self.at(|m| {
            let hud = m.u32(HUD_GLOBALS)?;
            m.set_u8(hud.wrapping_add(PAUSED), paused)?;
            if let Some(duration) = duration {
                m.set_u16(hud.wrapping_add(DURATION), duration as u16)?;
            }
            Ok(())
        })
    }
}
