//! The host's side of a unit's equipment that needs no guest memory
//! (docs/games/h3/equipment.md, "The host"): the use as a plan, the commit
//! once the host has made the item's object, and the arithmetic of the
//! actions a tick answers. `sim_bridge::sim_equipment` calls these around
//! the guest callouts that make and delete objects; the tests here run them
//! over a fake step.
//!
//! The engine names no game: every game's equipment arrives through an
//! [`EquipmentStep`] ([`crate::equipment_steps`]).

use sim_tags::formats::TagFormat;

use crate::equipment_steps::{
    self, Deploy, EquipmentStep, EquipmentStepHost, Held, Item, Refused, Surface, Use, Vec3, ran,
};
use crate::movement::MovementModel;

/// Where a using unit stands and looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The unit's feet.
    pub position: Vec3,
    /// The unit's aim, as the body holds it (not yet horizontal).
    pub aim: Vec3,
}

/// What a use decided.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    /// The unit holds nothing, or nothing of this step's.
    Idle,
    /// The step refused it (no charge, no surface).
    Refused(Refused),
    /// The item deploys: the host makes its object.
    Deploy(Plan),
}

/// A deploy the host carries out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub unit: u32,
    pub held: Held,
    pub deploy: Deploy,
    /// The item's forward: the unit's aim made horizontal and square to the
    /// item's up ([`basis`]).
    pub forward: Vec3,
}

/// The unit `unit` uses what its slot holds. `format_of` is the format of a
/// definition, `word_of` reads a word of a definition's root. A step that
/// cannot run logs its gap once ([`ran`]) and the use is idle.
#[allow(clippy::too_many_arguments)]
pub fn plan(
    step: &dyn EquipmentStep,
    model: MovementModel,
    unit: u32,
    pose: Pose,
    surface: impl FnOnce(&Pose) -> Option<Surface>,
    format_of: &dyn Fn(u32) -> TagFormat,
    word_of: &dyn Fn(u32, u32) -> u32,
    host: &mut dyn EquipmentStepHost,
) -> Outcome {
    let Some(Some(held)) = ran(step.held(unit, host), model) else { return Outcome::Idle };
    if held.charges <= 0 {
        return Outcome::Idle;
    }
    let format = format_of(held.definition);
    if !step.claims(format) {
        return Outcome::Idle;
    }
    let word = |at: u32| word_of(held.definition, at);
    let request = Use {
        unit,
        position: pose.position,
        forward: horizontal(pose.aim),
        surface: surface(&pose),
        charges: held.charges,
    };
    match ran(step.deploy(format, &word, &request, host), model) {
        None => Outcome::Idle,
        Some(Err(why)) => Outcome::Refused(why),
        Some(Ok(deploy)) => {
            let (forward, _) = basis(request.forward, deploy.up);
            Outcome::Deploy(Plan { unit, held, deploy, forward })
        }
    }
}

/// The host made the item's object `object`: its state starts and the
/// unit's slot takes the charges the use left.
pub fn commit(
    step: &dyn EquipmentStep,
    model: MovementModel,
    plan: &Plan,
    object: u32,
    format_of: &dyn Fn(u32) -> TagFormat,
    word_of: &dyn Fn(u32, u32) -> u32,
    host: &mut dyn EquipmentStepHost,
) {
    let definition = plan.held.definition;
    let format = format_of(definition);
    let word = |at: u32| word_of(definition, at);
    let item = Item { handle: object, definition, owner: plan.unit, position: plan.deploy.position, up: plan.deploy.up };
    ran(step.deployed(format, &word, &item, host), model);
    ran(step.spent(plan.unit, plan.deploy.charges, host), model);
}

/// A direction with its vertical part taken out and made unit length; the
/// world's `x` when it has no horizontal part.
pub fn horizontal(aim: Vec3) -> Vec3 {
    let len = (aim[0] * aim[0] + aim[1] * aim[1]).sqrt();
    if len > 1e-6 { [aim[0] / len, aim[1] / len, 0.0] } else { [1.0, 0.0, 0.0] }
}

/// The item's forward and up from the unit's horizontal aim and the up the
/// step chose: forward is the aim with its part along `up` taken out. An
/// aim along `up` (a mine on a wall facing it) takes any square axis.
pub fn basis(forward: Vec3, up: Vec3) -> (Vec3, Vec3) {
    let up = unit_of(up).unwrap_or([0.0, 0.0, 1.0]);
    let d = forward[0] * up[0] + forward[1] * up[1] + forward[2] * up[2];
    let f = [forward[0] - up[0] * d, forward[1] - up[1] * d, forward[2] - up[2] * d];
    let f = unit_of(f).unwrap_or_else(|| {
        // Square to `up` by crossing it with the axis it is least along.
        let axis = if up[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let c = [up[1] * axis[2] - up[2] * axis[1], up[2] * axis[0] - up[0] * axis[2], up[0] * axis[1] - up[1] * axis[0]];
        unit_of(c).unwrap_or([1.0, 0.0, 0.0])
    });
    (f, up)
}

fn unit_of(v: Vec3) -> Option<Vec3> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (len > 1e-6 && len.is_finite()).then(|| [v[0] / len, v[1] / len, v[2] / len])
}

/// A unit's shield and body (1.0 full) after a heal: each rises by its
/// fraction up to full, and a value already above full (an overshield) is
/// left as it is.
pub fn healed(shield: f32, health: f32, add_shield: f32, add_health: f32) -> (f32, f32) {
    let up = |v: f32, add: f32| if v >= 1.0 { v } else { (v + add.max(0.0)).min(1.0) };
    (up(shield, add_shield), up(health, add_health))
}

/// A shield (1.0 full) after a drain of `fraction` of the maximum; not
/// below empty.
pub fn drained(shield: f32, fraction: f32) -> f32 {
    (shield - fraction.max(0.0)).max(0.0)
}

/// A velocity after an impulse.
pub fn bumped(velocity: Vec3, add: Vec3) -> Vec3 {
    [velocity[0] + add[0], velocity[1] + add[1], velocity[2] + add[2]]
}

/// Records a jam of `ticks` from game tick `now` for the HUD
/// ([`equipment_steps::jam`]).
pub fn jam_until(unit: u32, now: u32, ticks: u32) {
    equipment_steps::jam(unit, now.saturating_add(ticks));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::equipment_steps::{Action, NoHost, Unported};
    use std::sync::Mutex;

    const UNIT: u32 = 0x8001_0001;
    const DEF: u32 = 0x0123;

    /// A step with a one-unit slot and a kind that deploys at the feet, or
    /// on the surface when the word at 0 is 9 (it then needs one).
    struct Fake {
        slot: Mutex<Option<Held>>,
        started: Mutex<Vec<u32>>,
        unported: bool,
    }

    impl Fake {
        fn holding(charges: i16) -> Fake {
            Fake { slot: Mutex::new(Some(Held { definition: DEF, charges })), started: Mutex::new(vec![]), unported: false }
        }
    }

    impl EquipmentStep for Fake {
        fn model(&self) -> MovementModel {
            MovementModel::Halo3
        }
        fn claims(&self, format: TagFormat) -> bool {
            format == TagFormat::Halo3
        }
        fn deployable(&self, _: TagFormat, _: &dyn Fn(u32) -> u32) -> bool {
            true
        }
        fn deploy(
            &self,
            _: TagFormat,
            word: &dyn Fn(u32) -> u32,
            r: &Use,
            _: &mut dyn EquipmentStepHost,
        ) -> Result<Result<Deploy, Refused>, Unported> {
            if self.unported {
                return Err("fake unported");
            }
            if word(0) == 9 && r.surface.is_none() {
                return Ok(Err(Refused::NoSurface));
            }
            let up = r.surface.map_or([0.0, 0.0, 1.0], |s| s.normal);
            Ok(Ok(Deploy { position: r.position, up, lifetime: 30, charges: r.charges - 1 }))
        }
        fn deployed(&self, _: TagFormat, _: &dyn Fn(u32) -> u32, item: &Item, _: &mut dyn EquipmentStepHost) -> Result<(), Unported> {
            self.started.lock().unwrap().push(item.handle);
            Ok(())
        }
        fn tick(&self, _: TagFormat, _: &dyn Fn(u32) -> u32, _: &Item, _: &mut dyn EquipmentStepHost) -> Result<Vec<Action>, Unported> {
            Ok(vec![])
        }
        fn forget(&self, _: u32, _: &mut dyn EquipmentStepHost) {}
        fn held(&self, _: u32, _: &mut dyn EquipmentStepHost) -> Result<Option<Held>, Unported> {
            Ok(*self.slot.lock().unwrap())
        }
        fn spent(&self, _: u32, charges: i16, _: &mut dyn EquipmentStepHost) -> Result<(), Unported> {
            *self.slot.lock().unwrap() = (charges > 0).then_some(Held { definition: DEF, charges });
            Ok(())
        }
    }

    fn pose() -> Pose {
        Pose { position: [1.0, 2.0, 3.0], aim: [0.0, 3.0, -4.0] }
    }

    fn halo3(_: u32) -> TagFormat {
        TagFormat::Halo3
    }

    fn zero(_: u32, _: u32) -> u32 {
        0
    }

    fn run(step: &Fake) -> Outcome {
        plan(step, MovementModel::Halo3, UNIT, pose(), |_| None, &halo3, &zero, &mut NoHost)
    }

    #[test]
    fn a_unit_holding_a_charge_plans_a_deploy_at_its_feet_facing_its_aim() {
        let step = Fake::holding(2);
        let Outcome::Deploy(p) = run(&step) else { panic!("no deploy") };
        assert_eq!(p.deploy.position, [1.0, 2.0, 3.0]);
        assert_eq!(p.deploy.charges, 1);
        assert_eq!(p.forward, [0.0, 1.0, 0.0], "the aim's vertical part is gone");
    }

    #[test]
    fn an_empty_slot_a_spent_slot_or_foreign_data_is_idle() {
        let empty = Fake { slot: Mutex::new(None), started: Mutex::default(), unported: false };
        assert_eq!(run(&empty), Outcome::Idle);
        assert_eq!(run(&Fake::holding(0)), Outcome::Idle);
        let step = Fake::holding(1);
        let o = plan(&step, MovementModel::Halo3, UNIT, pose(), |_| None, &|_| TagFormat::Halo2, &zero, &mut NoHost);
        assert_eq!(o, Outcome::Idle);
    }

    #[test]
    fn a_refusal_and_an_unported_step_are_named_not_fatal() {
        let step = Fake::holding(1);
        let o = plan(&step, MovementModel::Halo3, UNIT, pose(), |_| None, &halo3, &|_, _| 9, &mut NoHost);
        assert_eq!(o, Outcome::Refused(Refused::NoSurface));
        let wall = |_: &Pose| Some(Surface { position: [0.0; 3], normal: [1.0, 0.0, 0.0] });
        let o = plan(&step, MovementModel::Halo3, UNIT, pose(), wall, &halo3, &|_, _| 9, &mut NoHost);
        let Outcome::Deploy(p) = o else { panic!("no deploy") };
        assert_eq!(p.deploy.up, [1.0, 0.0, 0.0]);
        assert!(p.forward[0].abs() < 1e-6, "forward is square to the wall's normal");
        let step = Fake { unported: true, ..Fake::holding(1) };
        assert_eq!(run(&step), Outcome::Idle);
    }

    #[test]
    fn the_commit_starts_the_item_and_spends_the_charge() {
        let step = Fake::holding(1);
        let Outcome::Deploy(p) = run(&step) else { panic!("no deploy") };
        commit(&step, MovementModel::Halo3, &p, 0x8002_0002, &halo3, &zero, &mut NoHost);
        assert_eq!(*step.started.lock().unwrap(), vec![0x8002_0002]);
        assert_eq!(*step.slot.lock().unwrap(), None, "the last charge empties the slot");
    }

    #[test]
    fn the_basis_is_square_and_never_degenerate() {
        assert_eq!(basis([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]), ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]));
        // The aim along the up: a square axis of unit length.
        let (f, u) = basis([0.0, 0.0, 1.0], [0.0, 0.0, 2.0]);
        assert_eq!(u, [0.0, 0.0, 1.0]);
        assert!((f[0] * f[0] + f[1] * f[1] + f[2] * f[2] - 1.0).abs() < 1e-5);
        assert!(f[2].abs() < 1e-6);
        assert_eq!(horizontal([0.0, 0.0, 1.0]), [1.0, 0.0, 0.0]);
    }

    #[test]
    fn heals_cap_at_full_and_leave_an_overshield_alone() {
        assert_eq!(healed(0.5, 0.9, 0.25, 0.5), (0.75, 1.0));
        let (shield, health) = healed(1.5, 0.25, 0.5, 0.25);
        assert_eq!((shield, health), (1.5, 0.5));
    }

    #[test]
    fn drains_stop_at_empty_and_impulses_add() {
        assert_eq!(drained(0.25, 0.5), 0.0);
        assert_eq!(drained(1.0, 0.25), 0.75);
        assert_eq!(bumped([1.0, 2.0, 3.0], [0.0, 0.0, 0.5]), [1.0, 2.0, 3.5]);
    }
}
