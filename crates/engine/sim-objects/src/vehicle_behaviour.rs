//! The vehicle behaviour seam (docs/dev/multi-game.md, "Seams"): a game
//! other than Halo 2 adds behaviours on top of a vehicle type's Halo 2
//! physics through a [`VehicleBehaviour`] it registers at startup. The
//! ground path ([`crate::vehicle::VehicleHost::game_behaviour`]) asks the
//! registry for the behaviour of the vehicle's game
//! ([`crate::movement::vehicle_game`]: the sandbox's Gameplay, or the
//! definition's format when it is the level's own game) that claims the
//! definition's format (the loaded map's table, rule 5, by content)
//! ([`VehicleBehaviours::for_vehicle`]) and, for one that applies, runs it
//! after the type's physics. Under Halo 2's Gameplay, or for a definition
//! without the game's data, the vehicle has the retail update alone.
//!
//! The values cross as plain data ([`Motion`], [`Tick`]) and the
//! definition's bytes as little-endian words by offset; a behaviour never
//! sees guest memory. The host reads the root's velocities, calls
//! [`VehicleBehaviour::step`] and writes the answer back.

use std::sync::{Arc, Mutex};

use sim_tags::formats::TagFormat;

use crate::movement::MovementModel;

/// The body's motion a behaviour reads and changes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    /// World units a second.
    pub linear: [f32; 3],
    /// Radians a second, world axes.
    pub angular: [f32; 3],
    /// The body's unit forward and up.
    pub forward: [f32; 3],
    pub up: [f32; 3],
}

/// One tick's inputs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tick {
    /// Seconds.
    pub dt: f32,
    /// The vehicle's power (Halo 3's `object +0x2ac`): 1 driven.
    pub power: f32,
    /// The boost's fraction while boosting, `None` otherwise.
    pub boost: Option<f32>,
    /// The vertical control of a vehicle that rises on input (the pilot's
    /// lift input, `body +0x1b8`), `None` for one that does not.
    pub rise: Option<Rise>,
    /// Where the driver aims, `None` when nothing drives or the aim is
    /// degenerate.
    pub aim: Option<Aim>,
    /// The vehicle's object datum (raw), for a behaviour that keeps a state
    /// per vehicle (the Hornet's rise target).
    pub object: u32,
}

/// The driver's aim against the body.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Aim {
    /// Radians about the body's up from its forward to the driver's
    /// desired aim (the unit's `desired_aim`), positive turning left.
    pub yaw_error: f32,
}

/// A rising vehicle's vertical state for a tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rise {
    /// The lift input, -1..1.
    pub input: f32,
    /// The body's height: the world z of its root.
    pub height: f32,
    /// Gravity's acceleration along z, negative (world units a second squared).
    pub gravity: f32,
}

/// The [`Aim`] of a desired aim vector against a body's `forward` and `up`:
/// both are flattened onto the plane across `up`, and the error is the signed
/// angle between them (positive turning left). `None` when either is too
/// short to have a direction there.
pub fn aim_error(aim: [f32; 3], forward: [f32; 3], up: [f32; 3]) -> Option<Aim> {
    fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }
    fn flat(v: [f32; 3], up: [f32; 3]) -> [f32; 3] {
        let k = dot(v, up);
        [v[0] - up[0] * k, v[1] - up[1] * k, v[2] - up[2] * k]
    }
    let (a, f) = (flat(aim, up), flat(forward, up));
    if dot(a, a) < 1.0e-6 || dot(f, f) < 1.0e-6 {
        return None;
    }
    let cross = [f[1] * a[2] - f[2] * a[1], f[2] * a[0] - f[0] * a[2], f[0] * a[1] - f[1] * a[0]];
    Some(Aim { yaw_error: dot(cross, up).atan2(dot(f, a)) })
}

/// A game's behaviours for the vehicles whose definitions it claims.
pub trait VehicleBehaviour: Send + Sync {
    /// The sandbox key the game registers under ([`MovementModel::word`]);
    /// a second behaviour for the same key replaces the first.
    fn model(&self) -> MovementModel;
    /// Whether a definition in `format` carries this game's data.
    fn claims(&self, format: TagFormat) -> bool;
    /// Whether the definition, whose little-endian words `word` reads by
    /// offset, has a behaviour to run; false leaves the retail update
    /// untouched (no velocity is read or written).
    fn applies(&self, word: &dyn Fn(u32) -> u32) -> bool;
    /// What the definition floats on ([`crate::buoyancy`]), when it gives
    /// water values. The host steps it through the level's bodies of
    /// water, apart from [`VehicleBehaviour::applies`]; a level with none
    /// leaves the motion alone.
    fn floater(&self, _word: &dyn Fn(u32) -> u32) -> Option<crate::buoyancy::Floater> {
        None
    }
    /// One tick: the motion after the behaviours. The host writes it back
    /// when it differs from `m`.
    fn step(&self, word: &dyn Fn(u32) -> u32, m: Motion, t: Tick) -> Motion;
}

/// The registered behaviours, one per model key.
#[derive(Clone, Default)]
pub struct VehicleBehaviours(Vec<Arc<dyn VehicleBehaviour>>);

impl VehicleBehaviours {
    /// Registers `behaviour`, replacing an earlier one for the same model.
    pub fn register(&mut self, behaviour: Arc<dyn VehicleBehaviour>) {
        self.0.retain(|b| b.model() != behaviour.model());
        self.0.push(behaviour);
    }

    /// The behaviour that claims a definition in `format`, if any.
    pub fn claiming(&self, format: TagFormat) -> Option<&dyn VehicleBehaviour> {
        self.0.iter().find(|b| b.claims(format)).map(|b| &**b)
    }

    /// The behaviour a vehicle in `format` runs when its game is `game`
    /// ([`crate::movement::vehicle_game`]): `game`'s, when it claims the
    /// format. Halo 2's game has none: its update is the retail one.
    pub fn for_vehicle(&self, game: MovementModel, format: TagFormat) -> Option<&dyn VehicleBehaviour> {
        if game == MovementModel::Halo2 {
            return None;
        }
        self.0.iter().find(|b| b.model() == game && b.claims(format)).map(|b| &**b)
    }
}

static REGISTERED: Mutex<Option<Arc<VehicleBehaviours>>> = Mutex::new(None);

/// The process's registry, which the composition root fills at startup
/// ([`register`]); the hosts' default `vehicle_behaviours`.
pub fn registered() -> Arc<VehicleBehaviours> {
    REGISTERED.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// Registers `behaviour` in the process's registry.
pub fn register(behaviour: Arc<dyn VehicleBehaviour>) {
    let mut g = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = g.as_deref().cloned().unwrap_or_default();
    all.register(behaviour);
    *g = Some(Arc::new(all));
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(MovementModel, TagFormat, f32);

    impl VehicleBehaviour for Fake {
        fn model(&self) -> MovementModel {
            self.0
        }
        fn claims(&self, format: TagFormat) -> bool {
            format == self.1
        }
        fn applies(&self, _: &dyn Fn(u32) -> u32) -> bool {
            true
        }
        fn step(&self, _: &dyn Fn(u32) -> u32, mut m: Motion, _: Tick) -> Motion {
            m.linear[0] += self.2;
            m
        }
    }

    #[test]
    fn the_registry_answers_by_format_and_a_second_behaviour_for_a_model_replaces_the_first() {
        let mut all = VehicleBehaviours::default();
        assert!(all.claiming(TagFormat::Halo3).is_none());
        all.register(Arc::new(Fake(MovementModel::Halo3, TagFormat::Halo3, 1.0)));
        all.register(Arc::new(Fake(MovementModel::Halo3, TagFormat::Halo3, 2.0)));
        let b = all.claiming(TagFormat::Halo3).expect("claimed");
        assert_eq!(b.step(&|_| 0, Motion::default(), Tick::default()).linear[0], 2.0);
        assert!(all.claiming(TagFormat::Halo2).is_none());
        assert!(all.claiming(TagFormat::Halo1).is_none());
    }

    /// A floater is asked of the behaviour a vehicle runs, so a Halo 2
    /// vehicle (no behaviour) is never given one, whatever its bytes say.
    #[test]
    fn a_halo_2_vehicle_is_never_given_a_floater() {
        use crate::movement::vehicle_game;
        struct Floats;
        impl VehicleBehaviour for Floats {
            fn model(&self) -> MovementModel {
                MovementModel::Halo3
            }
            fn claims(&self, format: TagFormat) -> bool {
                format == TagFormat::Halo3
            }
            fn applies(&self, _: &dyn Fn(u32) -> u32) -> bool {
                false
            }
            fn floater(&self, _: &dyn Fn(u32) -> u32) -> Option<crate::buoyancy::Floater> {
                Some(crate::buoyancy::Floater::default())
            }
            fn step(&self, _: &dyn Fn(u32) -> u32, m: Motion, _: Tick) -> Motion {
                m
            }
        }
        let mut all = VehicleBehaviours::default();
        all.register(Arc::new(Floats));
        for format in TagFormat::ALL {
            let b = all.for_vehicle(vehicle_game(MovementModel::Halo2, false, format), format);
            assert!(b.is_none(), "Halo 2's game has no behaviour, so no floater ({format:?})");
        }
        let halo3 = all.for_vehicle(MovementModel::Halo3, TagFormat::Halo3).expect("claimed");
        assert!(halo3.floater(&|_| 0).is_some());
        assert!(all.for_vehicle(MovementModel::Halo3, TagFormat::Halo2).is_none());
    }

    #[test]
    fn a_vehicle_runs_the_behaviour_of_its_game_only_on_that_games_data() {
        use crate::movement::vehicle_game;
        let mut all = VehicleBehaviours::default();
        all.register(Arc::new(Fake(MovementModel::Halo3, TagFormat::Halo3, 1.0)));
        let pick = |model, own_game, format| {
            all.for_vehicle(vehicle_game(model, own_game, format), format).map(|b| b.model())
        };
        // Halo 2: no game's behaviour, whatever the format.
        for format in TagFormat::ALL {
            assert_eq!(pick(MovementModel::Halo2, false, format), None);
        }
        // Halo 3: its behaviour on its data; the rest is Halo 2's.
        assert_eq!(pick(MovementModel::Halo3, false, TagFormat::Halo3), Some(MovementModel::Halo3));
        assert_eq!(pick(MovementModel::Halo3, false, TagFormat::Halo2), None);
        assert_eq!(pick(MovementModel::Halo3, false, TagFormat::Halo1), None);
        // Halo 1: no Halo 3 behaviour, even on Halo 3's data.
        assert_eq!(pick(MovementModel::Halo1, false, TagFormat::Halo3), None);
        // Its own game: by format, whatever the model.
        for model in [MovementModel::Halo1, MovementModel::Halo2, MovementModel::Halo3] {
            assert_eq!(pick(model, true, TagFormat::Halo3), Some(MovementModel::Halo3));
            assert_eq!(pick(model, true, TagFormat::Halo2), None);
        }
    }
}
