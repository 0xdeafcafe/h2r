//! Bind optional tasks only after the actual site has been published.
//! A spare, a return and a newly built site all use their real geometry.
use super::{super::gate::Sequence, MenuOptions, Pacing, Plan, Zone, place::Environment};

pub(super) fn select(
    menu: MenuOptions,
    visit: u32,
    plan: &mut Plan,
    pacing: Pacing,
    familiar: bool,
    investigating: bool,
) -> Option<&'static str> {
    if menu.director_objectives() && plan.squad_size >= 6 {
        let task = match plan.design.environment {
            // After a bad fight offer a single marked opponent. A slow
            // reinforcement is still coming, with no long carry required.
            Some(_) if pacing == Pacing::Relief => Some(("officer", Sequence::Single)),
            Some(Environment::Gorge) if !familiar || investigating => {
                Some(("controls", Sequence::Single))
            }
            Some(Environment::Island | Environment::Seafront) if !familiar || investigating => {
                Some(("relic", Sequence::Relay))
            }
            _ => None,
        };
        if let Some((name, sequence)) = task {
            plan.sequence = sequence;
            plan.objective = Zone::Deck;
            return Some(name);
        }
    }
    if plan.sequence == Sequence::Relay {
        // The flag is in the lower stores. Its destination is always the yard.
        plan.objective = Zone::Deck;
        return None;
    }
    if !menu.director_objectives() {
        return None;
    }
    let variation = u32::from(plan.design.shape?[6]).wrapping_add(visit);
    match plan.sequence {
        Sequence::Single => {
            [Some("officer"), Some("stores"), Some("hill"), None][(variation % 4) as usize]
        }
        Sequence::Either if variation % 3 != 0 => {
            plan.objective = Zone::Deck;
            Some("territory")
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn select(menu: MenuOptions, visit: u32, plan: &mut Plan) -> Option<&'static str> {
        super::select(menu, visit, plan, Pacing::Hold, false, false)
    }

    #[test]
    fn the_installed_site_and_player_determine_the_optional_job() {
        let mut p = Plan { squad_size: 10, ..Plan::default() };
        let menu = MenuOptions::default();
        for (env, name, sequence) in [
            (Environment::Gorge, "controls", Sequence::Single),
            (Environment::Island, "relic", Sequence::Relay),
        ] {
            p.design.environment = Some(env);
            p.design.shape = Some([0; 8]);
            p.objective = Zone::Yard;
            assert_eq!(select(menu, 1, &mut p), Some(name));
            assert_eq!((p.sequence, p.objective), (sequence, Zone::Deck));
            assert_ne!(super::select(menu, 5, &mut p, Pacing::Hold, true, false), Some(name));
            assert_eq!(super::select(menu, 5, &mut p, Pacing::Hold, true, true), Some(name));
            assert_eq!(super::select(menu, 5, &mut p, Pacing::Relief, true, true), Some("officer"));
            assert_eq!(p.sequence, Sequence::Single);
            for bits in 1..=3 {
                let pinned = MenuOptions::try_from(bits).unwrap();
                pinned.apply(2, &mut p, None);
                let sequence = p.sequence;
                assert_eq!(super::select(pinned, 2, &mut p, Pacing::Relief, false, true), None);
                assert_eq!(p.sequence, sequence);
            }
        }
    }

    #[test]
    fn visits_vary_without_changing_menu_choices() {
        let mut p = Plan::default();
        p.design.shape = Some([0; 8]);
        let menu = MenuOptions::default();
        assert_eq!(
            (1..=4).map(|i| select(menu, i, &mut p)).collect::<Vec<_>>(),
            [Some("stores"), Some("hill"), None, Some("officer")]
        );
        p.sequence = Sequence::Either;
        assert_eq!(select(menu, 1, &mut p), Some("territory"));
        for bits in 1..=3 {
            let pinned = MenuOptions::try_from(bits).unwrap();
            p.objective = Zone::Yard;
            pinned.apply(1, &mut p, None);
            assert_eq!(select(pinned, 1, &mut p), None);
            assert_eq!(p.objective == Zone::Deck, bits == 2);
        }
    }
}
