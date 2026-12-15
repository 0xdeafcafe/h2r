//! Only the local host's tick can produce a cue. Both inputs are events:
//! the native roster just became active or the objective committed a capture.
use super::Zone;

pub(super) fn line(
    native_started: bool,
    living: bool,
    secured: Option<Zone>,
) -> Option<&'static str> {
    match (living, secured, native_started) {
        (true, Some(_), _) => Some("site-captured"),
        (true, None, true) => Some("attack"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{HOLD, Objective, Plan, Sequence};
    use super::*;

    #[test]
    fn only_a_live_start_or_committed_control_gets_a_playable_line() {
        assert_eq!(line(true, false, None), None);
        assert_eq!(line(false, true, None), None);
        assert_eq!(line(true, true, Some(Zone::Yard)), Some("site-captured"));
        let attack = line(true, true, None).unwrap();
        assert_eq!(attack, "attack");
        for id in [attack, line(false, true, Some(Zone::Deck)).unwrap()] {
            let bytes = crate::medal_announcer::clip_bytes(id).unwrap();
            assert!(crate::medal_announcer::parse_wav(bytes).is_ok(), "{id}");
        }
    }

    #[test]
    fn relay_speaks_once_per_control_and_only_after_a_successful_reward() {
        let plan = Plan {
            epoch: 5,
            index: 1,
            yard: [3., 4., 1.],
            deck: [6., 9., 5.],
            exit: [24., 4., 1.],
            arrivals: vec![],
            to_deck: vec![],
            squad_size: 1,
            target: Zone::Deck,
            objective: Zone::Deck,
            sequence: Sequence::Relay,
            traversal: true,
            native: None,
        };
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
                lines.extend(line(false, true, secured));
            }
        }
        let repeat = objective
            .advance(&plan, Some((1, plan.yard)), || unreachable!())
            .unwrap();
        assert_eq!(line(false, true, repeat), None);
        assert_eq!(lines, ["site-captured", "site-captured"]);
    }
}
