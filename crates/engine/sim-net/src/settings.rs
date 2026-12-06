//! Host settings past retail. Every one is off by default, and default play
//! is retail's. Each is a seam: the wire already carries what it would read
//! (tick, input number, acknowledgements), and turning one on before its
//! code exists panics by name rather than playing retail quietly.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostSettings {
    /// The host checks melee reach and facing, muzzle distance, throw speed.
    pub validation: bool,
    /// Fire events tested against the shooter's tick, from a pose ring.
    pub rewind: bool,
    /// Numbered inputs, acknowledged; the client replays the rest.
    pub reconciliation: bool,
    /// Remote units drawn between two tick-stamped snapshots.
    pub interpolation: bool,
    /// Fields as deltas against the last acknowledged snapshot.
    pub delta: bool,
}

impl HostSettings {
    /// Retail's profile.
    pub const RETAIL: HostSettings = HostSettings {
        validation: false,
        rewind: false,
        reconciliation: false,
        interpolation: false,
        delta: false,
    };

    /// Panics naming the first setting that is on: none is built yet.
    pub fn require_built(&self) {
        for (on, name) in [
            (self.validation, "host validation"),
            (self.rewind, "server rewind"),
            (self.reconciliation, "prediction with reconciliation"),
            (self.interpolation, "interpolation"),
            (self.delta, "delta compression"),
        ] {
            assert!(!on, "sim-net: {name} is a seam, not built (docs/live/netcode-options.md)");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_retail() {
        assert_eq!(HostSettings::default(), HostSettings::RETAIL);
        HostSettings::RETAIL.require_built();
    }

    #[test]
    #[should_panic(expected = "server rewind is a seam")]
    fn an_unbuilt_setting_panics_by_name() {
        HostSettings { rewind: true, ..HostSettings::RETAIL }.require_built();
    }
}
