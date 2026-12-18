//! Host input backends. Each lives in its own module so a tvOS or Xbox
//! build can swap them out without touching the device model.

pub mod fallback;
pub mod keyboard;
pub mod multi;
pub mod neutral;
pub mod page;
pub mod remote;
pub mod scripted;

#[cfg(feature = "gilrs")]
pub mod gilrs_pads;

#[cfg(feature = "game-controller")]
pub mod game_controller;

use crate::gamepad::Rumble;
use crate::host::{HostPad, HostPadId};
use crate::lightbar::Rgb;
use crate::report::DeviceInfo;

/// The name of the headset controllers' pad (`input-hands`' `headset` backend):
/// the keyboard fallback makes it player one over any other pad while a
/// headset posts ([`fallback::KeyboardFallback`]).
pub const HEADSET_PAD_NAME: &str = "Headset controllers";

/// A source of host pads.
pub trait HostBackend: Send {
    fn name(&self) -> &str;

    /// Refresh and return every currently connected pad, in stable order.
    /// Called once per [`InputManager::sync`](crate::InputManager::sync).
    fn poll(&mut self) -> Vec<HostPad>;

    /// The guest read pad `id`'s state through `XInputGetState` since the last
    /// sync, so whatever that state carried has been seen. Called at the start
    /// of the next [`InputManager::sync`](crate::InputManager::sync), before
    /// `poll`, at most once per sync. Default: nothing to consume.
    fn state_read(&mut self, _id: HostPadId) {}

    /// The direct look turn (`crate::look::Turn`) pad `id`'s newest state
    /// carries: what the motion the guest has not read yet turns, if the
    /// guest read it now. Asked after each `poll`, spent like that state
    /// ([`state_read`](Self::state_read)). Default: none.
    fn look_turn(&mut self, _id: HostPadId) -> crate::look::Turn {
        [0.0; 2]
    }

    /// Drive the pad's rumble motors. Default: no rumble.
    fn set_rumble(&mut self, _id: HostPadId, _rumble: Rumble) {}

    /// Override the pad's lightbar, or restore its original colour on `None`.
    fn set_lightbar(&mut self, _id: HostPadId, _rgb: Option<Rgb>) {}

    /// Pad `id` is on controller `port` (0 to 3). Called at the end of every
    /// [`InputManager::sync`](crate::InputManager::sync) for each of this
    /// backend's pads that has a port. Default: nothing to note.
    fn placed(&mut self, _id: HostPadId, _port: usize) {}

    /// The port (0 to 3) pad `id` should go on when it is inserted, if that
    /// port is free; otherwise it takes the lowest free one. Default: no
    /// preference.
    fn preferred_port(&self, _id: HostPadId) -> Option<usize> {
        None
    }

    /// The controllers behind this backend as of its last `poll`, as their
    /// own backend reports them (profile class, touchpad), for
    /// `h2 agent hostpads` ([`crate::report`]). A backend that wraps others
    /// passes theirs on. Default: none described.
    fn devices(&self) -> Vec<DeviceInfo> {
        Vec::new()
    }
}
