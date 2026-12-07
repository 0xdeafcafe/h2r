//! One hand authority per seat (docs/extensions/game/vr-head-look.md, "Hand
//! interactions"): the weapon pickup and toss ([`crate::hand_interact`]), the
//! Grunt carry ([`crate::grunt_carry_glue`]) and the Jackal shield
//! ([`crate::shield_hand`]) all take the hands through the one
//! [`Authority`] and the one [`Commands`] held here, so a hand has one
//! owner (free, reload, biped, shield or swap) whichever feature asks.
//!
//! Each feature keeps `commands` and `authority` fields, which its unit
//! tests drive on their own. In the game a feature's tick body runs inside
//! [`lend`]: the shared pair is swapped into those fields for the tick and
//! swapped back after, so the feature's code is the same either way and no
//! feature holds a second copy of a hand's state.
//!
//! * The grip edge is made once per tick per hand ([`Commands::make_side`]):
//!   a second feature's command the same tick sees the same edge.
//! * Each feature resolves with [`Authority::resolve_for`] and the
//!   [`Owner`](input_hands::hand_command::Owner)s it takes: a hand held by another
//!   owner is skipped, and a grab refused for lack of a target leaves the
//!   hand open to the next feature the same tick. The order of the tick's
//!   fixed points (the pickup in the hand-aim row, the carry before the
//!   game tick) is the stable order simultaneous claims resolve in; the
//!   first claim wins.
//! * Hand aim masks a hand's gestures by [`owned`], the shared authority's.
//! * One snapshot section ([`HandAuthority`]) saves the pair.

use std::sync::{Mutex, MutexGuard};

use hooks::{BuildError, Builder, Feature, Manifest, Registry};
use input_hands::hand_command::{Authority, Commands, Owner, Side};
use serde::{Deserialize, Serialize};

/// The feature's name.
pub const FEATURE: &str = "hand-authority";
/// The local seat.
pub const SEAT: u8 = 0;

/// The shared pair.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Hands {
    pub commands: Commands,
    pub authority: Authority,
}

static SHARED: Mutex<Option<Hands>> = Mutex::new(None);

fn shared() -> MutexGuard<'static, Option<Hands>> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs `f` on `state` with the shared pair swapped into the two fields
/// `fields` names, and puts them back after. `f` must not call [`owned`],
/// [`owner`] or [`with`] (the pair is locked for its whole run).
pub fn lend<S, R>(
    state: &mut S,
    fields: impl for<'a> Fn(&'a mut S) -> (&'a mut Commands, &'a mut Authority),
    f: impl FnOnce(&mut S) -> R,
) -> R {
    let mut guard = shared();
    let hands = guard.get_or_insert_with(Hands::default);
    {
        let (c, a) = fields(state);
        std::mem::swap(c, &mut hands.commands);
        std::mem::swap(a, &mut hands.authority);
    }
    let out = f(state);
    let (c, a) = fields(state);
    std::mem::swap(c, &mut hands.commands);
    std::mem::swap(a, &mut hands.authority);
    out
}

/// Runs `f` on the shared pair.
pub fn with<R>(f: impl FnOnce(&mut Hands) -> R) -> R {
    f(shared().get_or_insert_with(Hands::default))
}

/// The hands of seat 0 that hold a world interaction (left first): their
/// gestures are masked at admission.
pub fn owned() -> [bool; 2] {
    with(|h| h.authority.owned(SEAT))
}

/// What `side` of seat 0 holds.
pub fn owner(side: Side) -> Owner {
    with(|h| h.authority.owner(SEAT, side))
}

fn save() -> Vec<u8> {
    with(|h| serde_json::to_vec(h).unwrap_or_default())
}

fn load(bytes: &[u8]) -> Result<(), String> {
    let loaded: Hands =
        serde_json::from_slice(bytes).map_err(|e| format!("hand authority: {e}"))?;
    with(|h| *h = loaded);
    Ok(())
}

/// The snapshot section for the shared pair.
pub struct HandAuthority;

impl Feature for HandAuthority {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            FEATURE,
            "One owner for each hand: the pickup, the Grunt carry and the shield share it",
        )
        .doc("docs/extensions/game/vr-head-look.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.snapshot(hooks::SnapshotPolicy::section(save, |bytes, _| load(bytes)));
        Ok(())
    }
}

/// Adds the shared authority's snapshot section to `registry`.
pub fn install(registry: &mut Registry) -> anyhow::Result<bool> {
    registry
        .add(&HandAuthority)
        .map_err(|e| anyhow::anyhow!("hand authority: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use input_hands::hand_admit::{Admission, Admitted, Sample};
    use input_hands::hand_command::{Outcome, Reach, Record, Target, World};
    use input_hands::hands::{Hand, Pose};

    /// The tests share the one pair: one at a time.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    const WEAPON: Target = Target {
        datum: 7,
        generation: 1,
    };
    const GRUNT: Target = Target {
        datum: 9,
        generation: 1,
    };

    /// A world that lets the left hand take `0` as owner `1`.
    struct Allows(Target, Owner);
    impl World for Allows {
        fn generation(&self, datum: u32) -> Option<u16> {
            (datum == self.0.datum).then_some(self.0.generation)
        }
        fn legal(&self, _: u8, side: Side, t: Target) -> Option<Owner> {
            (side == Side::Left && t == self.0).then_some(self.1)
        }
        fn reach(&self, _: u8, _: [f32; 3], _: Target) -> Reach {
            Reach::Clear
        }
    }

    fn admitted(id: u64, grip: bool) -> Admitted {
        let at = Pose {
            q: [0.0, 0.0, 0.0, 1.0],
            p: [-0.3, -0.3, -0.3],
        };
        let h = Hand {
            grip: at,
            aim: at,
            v: [0.0; 3],
            w: [0.0; 3],
            ok: 3,
        };
        Admission::default().step(
            id,
            vec![Sample {
                epoch: 0,
                id,
                head: Some(([0.0, 0.0, 0.0, 1.0], [0.0, 1.6, 0.0])),
                hands: Some([h, h]),
                left_grip: grip,
                right_grip: false,
                rx: Some(0.0),
            }],
        )
    }

    /// One feature's tick on its own (lent) fields: its command for the left
    /// hand, then its resolve.
    fn tick(
        own: &mut Hands,
        tick: u64,
        grip: bool,
        owners: &[Owner],
        target: Option<Target>,
        world: &dyn World,
    ) -> Vec<Record> {
        let adm = admitted(tick, grip);
        lend(
            own,
            |s| (&mut s.commands, &mut s.authority),
            |s| {
                let cmd = s.commands.make_side(Side::Left, SEAT, tick, &adm, target);
                s.authority.resolve_for(owners, &[cmd], world)
            },
        )
    }

    fn fresh() -> MutexGuard<'static, ()> {
        let g = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        *shared() = None;
        g
    }

    #[test]
    fn one_hand_is_not_owned_by_two_features_in_the_same_tick() {
        let _g = fresh();
        let (mut pickup, mut carry) = (Hands::default(), Hands::default());
        let (w, g) = (Allows(WEAPON, Owner::Swap), Allows(GRUNT, Owner::Biped));
        // The pickup and the carry both propose a target for the left grip.
        let r = tick(&mut pickup, 1, true, &[Owner::Swap], Some(WEAPON), &w);
        let q = tick(&mut carry, 1, true, &[Owner::Biped], Some(GRUNT), &g);
        assert!(matches!(
            r[0].outcome,
            Outcome::Accepted {
                owner: Owner::Swap,
                ..
            }
        ));
        assert!(
            q.is_empty(),
            "the carry is turned away: the hand is the pickup's"
        );
        assert_eq!((owner(Side::Left), owned()), (Owner::Swap, [true, false]));
        // The carry's later release edge does not free the pickup's hand.
        assert!(tick(&mut carry, 2, false, &[Owner::Biped], None, &g).is_empty());
        assert_eq!(owner(Side::Left), Owner::Swap);
        // The owner's own release does.
        let up = tick(&mut pickup, 2, false, &[Owner::Swap], None, &w);
        assert!(matches!(up[0].outcome, Outcome::Released { .. }));
        assert_eq!(owner(Side::Left), Owner::Free);
        assert_eq!(
            (pickup, carry),
            (Hands::default(), Hands::default()),
            "the lent fields come back empty"
        );
    }

    #[test]
    fn the_tick_order_decides_overlapping_claims_and_a_refusal_hands_on() {
        let _g = fresh();
        let (mut pickup, mut carry) = (Hands::default(), Hands::default());
        let (w, g) = (Allows(WEAPON, Owner::Swap), Allows(GRUNT, Owner::Biped));
        // The pickup has nothing marked: the hand stays open to the carry.
        let none = tick(&mut pickup, 1, true, &[Owner::Swap], None, &w);
        let q = tick(&mut carry, 1, true, &[Owner::Biped], Some(GRUNT), &g);
        assert!(matches!(none[0].outcome, Outcome::Rejected(_)));
        assert!(matches!(
            q[0].outcome,
            Outcome::Accepted {
                owner: Owner::Biped,
                ..
            }
        ));
        // The same tick's late pickup proposal is turned away.
        assert!(tick(&mut pickup, 1, true, &[Owner::Swap], Some(WEAPON), &w).is_empty());
        assert_eq!(owner(Side::Left), Owner::Biped);
    }

    #[test]
    fn the_shared_pair_round_trips_a_snapshot() {
        let _g = fresh();
        let mut f = Hands::default();
        tick(
            &mut f,
            1,
            true,
            &[Owner::Biped],
            Some(GRUNT),
            &Allows(GRUNT, Owner::Biped),
        );
        let bytes = save();
        *shared() = None;
        assert_eq!(owned(), [false, false]);
        load(&bytes).unwrap();
        assert_eq!((owner(Side::Left), owned()), (Owner::Biped, [true, false]));
        assert_eq!(save(), bytes);
    }
}
