//! The local host speaks on a roster start or a committed objective edge.
//! A completed state can persist for many ticks without another cue.
use super::{Plan, Sequence, Zone};

pub(super) fn line(
    plan: &Plan,
    native_started: bool,
    living: bool,
    secured: Option<Zone>,
    complete: bool,
    final_win: bool,
) -> Option<&'static str> {
    if !living {
        return None;
    }
    if secured.is_none() {
        return native_started.then_some("attack");
    }
    if plan.native.is_none() {
        return Some("site-captured");
    }
    // A Recover pickup has a HUD instruction. The available lines would
    // imply that the carrier had already delivered the intel.
    if !complete {
        return None;
    }
    if final_win {
        return Some("set-complete");
    }
    Some(match plan.sequence {
        Sequence::Single => "wave-complete",
        Sequence::Relay | Sequence::Either => "round-complete",
    })
}

#[cfg(test)]
mod tests {
    use super::super::{HOLD, Objective, native::Intent};
    use super::*;

    fn plan(sequence: Sequence) -> Plan {
        let deck = [6., 9., 5.];
        Plan {
            epoch: 5,
            index: 1,
            yard: [3., 4., 1.],
            deck,
            exit: [24., 4., 1.],
            arrivals: vec![],
            to_deck: vec![],
            squad_size: 1,
            target: Zone::Deck,
            objective: Zone::Deck,
            sequence,
            traversal: false,
            flyover: 0,
            native: Some(Intent {
                commit: 5,
                generation: 1,
                start: deck,
                deck,
            }),
        }
    }

    fn playable(id: &str) {
        let bytes = crate::medal_announcer::clip_bytes(id).unwrap();
        assert!(crate::medal_announcer::parse_wav(bytes).is_ok(), "{id}");
    }

    #[test]
    fn only_a_living_start_or_committed_finish_speaks() {
        for (sequence, expected) in [
            (Sequence::Single, "wave-complete"),
            (Sequence::Relay, "round-complete"),
            (Sequence::Either, "round-complete"),
        ] {
            let plan = plan(sequence);
            let start = |living| line(&plan, true, living, None, false, false);
            assert_eq!(start(false), None);
            assert_eq!(start(true), Some("attack"));
            playable(start(true).unwrap());
            for final_win in [false, true] {
                let finish = |started, zone| line(&plan, started, true, zone, true, final_win);
                let id = if final_win { "set-complete" } else { expected };
                assert_eq!(finish(true, Some(Zone::Deck)), Some(id));
                assert_eq!(finish(false, Some(Zone::Yard)), Some(id));
                assert_eq!(finish(false, None), None);
                playable(id);
            }
        }
    }

    #[test]
    fn recover_waits_for_delivery_even_at_the_final_destination() {
        let plan = plan(Sequence::Relay);
        let mut objective = Objective::new(plan.objective);
        let mut cues = vec![];
        for (unit, at) in [
            (1, plan.deck),
            (2, plan.yard),
            (2, plan.deck),
            (2, plan.yard),
            (2, plan.yard),
        ] {
            let secured = objective
                .advance_native(&plan, Some((unit, at)), &[], || Ok(()))
                .unwrap();
            cues.extend(line(
                &plan,
                false,
                true,
                secured,
                objective.complete(),
                true,
            ));
        }
        assert_eq!(cues, ["set-complete"]);
    }

    #[test]
    fn relay_speaks_once_per_control_and_only_after_a_successful_reward() {
        let mut plan = plan(Sequence::Relay);
        plan.traversal = true;
        plan.native = None;
        let mut objective = Objective::new(plan.objective);
        let mut lines = Vec::<&str>::new();
        for at in [plan.deck, plan.yard] {
            for tick in 0..HOLD {
                if at == plan.yard && tick + 1 == HOLD {
                    assert!(
                        objective
                            .advance(&plan, Some((1, at)), || Err("reward".into()))
                            .is_err()
                    );
                }
                let secured = objective.advance(&plan, Some((1, at)), || Ok(())).unwrap();
                lines.extend(line(
                    &plan,
                    false,
                    true,
                    secured,
                    objective.complete(),
                    false,
                ));
            }
        }
        let repeat = objective
            .advance(&plan, Some((1, plan.yard)), || unreachable!())
            .unwrap();
        assert_eq!(
            line(&plan, false, true, repeat, objective.complete(), false),
            None
        );
        assert_eq!(lines, ["site-captured", "site-captured"]);
        playable(lines[0]);
    }
}
