//! Stand-in games for this crate's tests: each registers a key and the
//! health and HUD models the real manifest of that key holds (`h1-game`,
//! `h2-game`, `h3-game`), so a test resolves a sandbox word as a run does
//! without this crate depending on a game. Each test registers them itself
//! ([`register`]): nextest runs every test in its own process.

use game_registry::{Capability, Game, Health, Hud, Reply, SensorCentre};

struct TestGame {
    key: &'static str,
    name: &'static str,
    health: Option<Health>,
    hud: Option<Hud>,
    hosts: bool,
}

impl Game for TestGame {
    fn key(&self) -> &'static str {
        self.key
    }

    fn name(&self) -> &'static str {
        self.name
    }

    fn answer(&self, _: Capability) -> Reply {
        Reply::host("a stand-in for game-core's tests")
    }

    fn health(&self) -> Option<Health> {
        self.health
    }

    fn hud(&self) -> Option<Hud> {
        self.hud
    }

    fn hosts(&self) -> bool {
        self.hosts
    }
}

static HALO2: TestGame = TestGame {
    key: "halo2",
    name: "Halo 2",
    health: Some(Health { body_heals: true }),
    hud: Some(Hud { sensor: SensorCentre::Host, energy_huds: &[r"ui\hud\plasma_sword", r"ui\hud\pr_hud", r"ui\hud\pp_test"] }),
    hosts: true,
};

static HALO1: TestGame = TestGame {
    key: "halo1",
    name: "Halo: Combat Evolved",
    health: Some(Health { body_heals: false }),
    hud: Some(Hud {
        sensor: SensorCentre::Map,
        energy_huds: &[
            r"halo1\weapons\plasma rifle\plasma rifle_h1_weapon_hud",
            r"halo1\weapons\plasma pistol\plasma pistol_h1_weapon_hud",
        ],
    }),
    hosts: false,
};

static HALO3: TestGame = TestGame {
    key: "halo3",
    name: "Halo 3",
    health: None,
    hud: Some(Hud {
        sensor: SensorCentre::Layout,
        energy_huds: &[r"halo3\ui\chud\sword_h3_hud", r"halo3\ui\chud\plasma_rifle_h3_hud", r"halo3\ui\chud\plasma_pistol_h3_hud"],
    }),
    hosts: false,
};

/// Registers the stand-ins, the host first, as boot registers the games.
/// Idempotent.
pub(crate) fn register() {
    for g in [&HALO2, &HALO1, &HALO3] {
        game_registry::register(g);
    }
}
