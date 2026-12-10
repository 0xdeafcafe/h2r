//! Machine and control tags as the device system reads them
//! (docs/engine/sim-objects/devices.md).
//!
//! `mach` and `ctrl` keep Halo 2's layout for every game's devices
//! (`crates/formats/tag-defs-data/defs/devi.txt`). A tag in Halo 3's format
//! ([`TagBytes::format_at`]) also has the engine extension past the retail
//! root, and Halo 3's machine flag bits 3 to 5 in the retail flag word;
//! any other tag has neither: the bytes past a retail root are another
//! block's, so they are never read for it ([`crate::read::extended`]).
//!
//! These two are read by hand: the typed store ([`crate::TagStore`]) holds
//! only the groups the simulation decodes at map load (`SIM_GROUPS`), and
//! the device system asks for a device when it creates one. The offsets are
//! the definitions' (a test reads them from `tags::defs`).

use crate::read::{extended, f32_at, i16_at, u16_at, u32_at};
use crate::{Fault, StringId, TagBytes};

/// Bytes of a `mach` root in Halo 3's format, and of a retail one.
pub const MACHINE_SIZE: u32 = 0x178;
pub const MACHINE_RETAIL: u32 = 0x134;
/// Bytes of a `ctrl` root in Halo 3's format, and of a retail one.
pub const CONTROL_SIZE: u32 = 0x148;
pub const CONTROL_RETAIL: u32 = 0x140;

/// `mach +0x11e` bits (`machine_flags` in `devi.txt`).
pub mod machine_flags {
    pub const PATHFINDING_OBSTACLE: u16 = 1 << 0;
    pub const BUT_NOT_WHEN_OPEN: u16 = 1 << 1;
    pub const ELEVATOR: u16 = 1 << 2;
    /// Halo 3's bits: set only by a Halo 3 tag, read only for one.
    pub const H3_PORTAL_BLOCKER: u16 = 1 << 3;
    pub const H3_NOT_PATHFINDING_MOBILE: u16 = 1 << 4;
    pub const H3_DEFAULT_OCCLUSION_BOUNDS: u16 = 1 << 5;
    /// Halo 2's bits, in every game's tags.
    pub const SHARED: u16 = PATHFINDING_OBSTACLE | BUT_NOT_WHEN_OPEN | ELEVATOR;
    /// Halo 3's bits.
    pub const H3: u16 = H3_PORTAL_BLOCKER | H3_NOT_PATHFINDING_MOBILE | H3_DEFAULT_OCCLUSION_BOUNDS;
}

/// What Halo 3's format adds to a device's retail layer: its device flags,
/// whole (`h3_device_flags`: bit 0 position loops, bit 2 allow
/// interpolation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct H3Device {
    pub device_flags: u32,
}

/// The device layer `mach` and `ctrl` share (`devi.txt` `0xbc..0x11c`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Device {
    /// Bit 0: the position loops (Halo 2's meaning, in every format).
    pub device_flags: u32,
    /// Power, power acceleration, position, position acceleration,
    /// depowered position, depowered acceleration: per second.
    pub rates: [f32; 6],
    pub lightmap_flags: u16,
    pub delay_time: f32,
    pub activation_radius: f32,
    /// The extension: `Some` for a tag in Halo 3's format only.
    pub h3: Option<H3Device>,
}

impl Device {
    fn read(b: &[u8], h3: Option<u32>) -> Device {
        Device {
            device_flags: u32_at(b, 0xbc),
            rates: std::array::from_fn(|i| f32_at(b, 0xc0 + 4 * i)),
            lightmap_flags: u16_at(b, 0xd8),
            delay_time: f32_at(b, 0x10c),
            activation_radius: f32_at(b, 0x118),
            h3: h3.map(|device_flags| H3Device { device_flags }),
        }
    }

    /// Whether the position loops: Halo 2's bit 0 for every format, which
    /// Halo 3's word agrees with.
    pub fn position_loops(&self) -> bool {
        self.device_flags & 1 != 0
    }

    /// Halo 3's allow-interpolation bit; never set on another format's tag.
    pub fn allow_interpolation(&self) -> bool {
        self.h3.is_some_and(|h| h.device_flags & 4 != 0)
    }
}

/// A `mach` tag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Machine {
    pub device: Device,
    /// Door 0, platform 1, gear 2.
    pub machine_type: u16,
    /// The retail word: [`machine_flags`]. Use [`Machine::shared_flags`] and
    /// [`Machine::h3_flags`] to read it by format.
    pub flags: u16,
    pub door_open_time: f32,
    pub door_occlusion_bounds: [f32; 2],
    pub collision_response: u16,
    pub elevator_node: i16,
    /// Discs 0, sectors 1, cut out 2, none 3.
    pub pathfinding_policy: u16,
}

impl Machine {
    /// Reads the machine tag whose root is at `at`.
    pub fn read(r: &dyn TagBytes, at: u32) -> Result<Machine, Fault> {
        let b = extended(r, at, MACHINE_RETAIL, MACHINE_SIZE)?;
        let h3 = is_h3(r, at).then(|| u32_at(&b, 0x138));
        Ok(Machine {
            device: Device::read(&b, h3),
            machine_type: u16_at(&b, 0x11c),
            flags: u16_at(&b, 0x11e),
            door_open_time: f32_at(&b, 0x120),
            door_occlusion_bounds: [f32_at(&b, 0x124), f32_at(&b, 0x128)],
            collision_response: u16_at(&b, 0x12c),
            elevator_node: i16_at(&b, 0x12e),
            pathfinding_policy: u16_at(&b, 0x130),
        })
    }

    /// Halo 2's flag bits 0 to 2, read for every format.
    pub fn shared_flags(&self) -> u16 {
        self.flags & machine_flags::SHARED
    }

    /// Halo 3's flag bits 3 to 5: zero for a tag that is not in Halo 3's
    /// format, whatever its word holds.
    pub fn h3_flags(&self) -> u16 {
        if self.device.h3.is_some() { self.flags & machine_flags::H3 } else { 0 }
    }
}

/// A `ctrl` tag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Control {
    pub device: Device,
    pub control_type: u16,
    pub control_trigger: u16,
    pub control_value: f32,
    pub action_string: StringId,
}

impl Control {
    /// Reads the control tag whose root is at `at`.
    pub fn read(r: &dyn TagBytes, at: u32) -> Result<Control, Fault> {
        let b = extended(r, at, CONTROL_RETAIL, CONTROL_SIZE)?;
        let h3 = is_h3(r, at).then(|| u32_at(&b, 0x144));
        Ok(Control {
            device: Device::read(&b, h3),
            control_type: u16_at(&b, 0x11c),
            control_trigger: u16_at(&b, 0x11e),
            control_value: f32_at(&b, 0x120),
            action_string: StringId(u32_at(&b, 0x124)),
        })
    }
}

fn is_h3(r: &dyn TagBytes, at: u32) -> bool {
    r.format_at(at) == tags::repo::TagFormat::Halo3
}

#[cfg(test)]
#[path = "device_tests.rs"]
mod tests;
