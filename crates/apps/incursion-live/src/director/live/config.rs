//! One run's settings: where it traces, who decides ([`Config::source`])
//! and what the opening forces.
use super::{BrainSource, MenuOptions};
use std::path::PathBuf;

#[derive(Clone, Debug, Default)]
pub struct Config {
    pub run_id: String,
    pub observe_only: bool,
    pub traversal: bool,
    /// Use the open kit for two native squads. Keep the pilot disabled.
    pub native: bool,
    pub scripted: bool,
    pub neural_seed: Option<u32>,
    /// Test-only forcing of seed-gated features (`h2 play --incursion-force`).
    pub force: Force,
    pub menu: MenuOptions,
    pub dir: PathBuf,
    /// The session brain for a `rush` run (Studio's). Neural and scripted
    /// runs need none.
    pub brain: Option<BrainSource>,
}

/// Seed-gated features a test run can force on (`h2 play --incursion-force`).
/// The island and causeway go to the Director's [`MenuOptions`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Force {
    pub pelican: bool,
    pub warthog: bool,
    pub marine: bool,
    pub island: bool,
    pub causeway: bool,
    pub carrier: bool,
    /// Destination 1 in the Delta Halo biome (place::Biome::Delta).
    pub delta: bool,
}

impl Force {
    /// A comma-separated list of [`starter_map::INCURSION_FORCES`] names.
    pub fn parse(list: &str) -> Result<Self, String> {
        let mut force = Self::default();
        for name in list.split(',').filter(|n| !n.is_empty()) {
            let flag = match name {
                "pelican" => &mut force.pelican,
                "warthog" => &mut force.warthog,
                "marine" => &mut force.marine,
                "island" => &mut force.island,
                "causeway" => &mut force.causeway,
                "carrier" => &mut force.carrier,
                "delta" => &mut force.delta,
                _ => {
                    return Err(format!(
                        "unknown Incursion force {name:?}: use {}",
                        starter_map::INCURSION_FORCES.join(", ")
                    ));
                }
            };
            *flag = true;
        }
        Ok(force)
    }

    /// The seed bits the opening delivery reads: bit 2 a Pelican, bit 4 a
    /// Warthog in it, bit 5 a Marine passenger. Each implies the ones before.
    pub fn arrival(self, seed: u32) -> u32 {
        let mut bits = 0;
        if self.marine {
            bits |= 32;
        }
        if self.warthog || self.marine {
            bits |= 16;
        }
        if self.pelican || bits != 0 {
            bits |= 4;
        }
        seed | bits
    }

    pub fn any(self) -> bool {
        self != Self::default()
    }
}

impl Config {
    pub fn source(&self) -> &'static str {
        if self.neural_seed.is_some() {
            "neural"
        } else if self.scripted {
            "scripted"
        } else {
            "rush"
        }
    }

    pub fn mode(&self) -> &'static str {
        if self.observe_only {
            "observe_only"
        } else if self.native {
            "native"
        } else if self.traversal {
            "traversal"
        } else {
            "opposing_bot_pilot"
        }
    }
}
