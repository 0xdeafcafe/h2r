//! Bind optional tasks only after the actual site has been published.
//! A spare, a return and a newly built site all use their real geometry.
use super::{super::gate::Sequence, MAX_INDEX, MenuOptions, Pacing, Plan, Zone, place::Environment};

pub(super) const PROTECT_DEFENDERS: u8 = 12;

pub(super) fn select(
    menu: MenuOptions,
    visit: u32,
    plan: &mut Plan,
    pacing: Pacing,
    familiar: bool,
    investigating: bool,
) -> Option<&'static str> {
    let variation = plan.design.shape.map(|s| u32::from(s[6]).wrapping_add(visit));
    if menu.director_objectives() && plan.squad_size >= 6 {
        let task = match plan.design.environment {
            // After a bad fight offer a single marked opponent. A slow
            // reinforcement is still coming, with no long carry required.
            Some(_) if pacing == Pacing::Relief => Some(("officer", Sequence::Single)),
            Some(Environment::Gorge) if !familiar || investigating => {
                Some(("controls", Sequence::Single))
            }
            Some(Environment::Island | Environment::Seafront) => {
                if !familiar || investigating {
                    Some(("relic", Sequence::Relay))
                } else if visit > MAX_INDEX
                    && plan.squad_size >= PROTECT_DEFENDERS
                    && variation.is_some_and(|n| n % 3 != 0)
                {
                    // A three-visit cycle also varies on a two-site shuttle.
                    Some(("protect", Sequence::Single))
                } else {
                    None
                }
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
    let variation = variation?;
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
    fn protection_varies_on_wide_coastal_returns_and_respects_the_menu() {
        use super::super::{defenders, place::Scale};

        let menu = MenuOptions::default();
        let first = MAX_INDEX + 1;
        for env in [Environment::Island, Environment::Seafront] {
            let mut plan = Plan::default();
            plan.design.environment = Some(env);
            plan.design.scale = Scale::Wide;
            plan.design.shape = Some([0; 8]);
            for pacing in [Pacing::Hold, Pacing::Reward, Pacing::Pressure] {
                plan.squad_size = defenders(plan.design.scale, pacing);
                let mut offers = 0;
                for visit in [first, first + 2, first + 4] {
                    plan.sequence = Sequence::Relay;
                    plan.objective = Zone::Yard;
                    if super::select(menu, visit, &mut plan, pacing, true, false) == Some("protect") {
                        assert_eq!((plan.sequence, plan.objective), (Sequence::Single, Zone::Deck));
                        offers += 1;
                    }
                }
                assert_eq!(offers, 2);
            }
            for bits in 1..=3 {
                let pinned = MenuOptions::try_from(bits).unwrap();
                pinned.apply(first, &mut plan, None);
                let sequence = plan.sequence;
                assert_eq!(
                    super::select(pinned, first, &mut plan, Pacing::Hold, true, false),
                    None
                );
                assert_eq!(plan.sequence, sequence);
            }
            let mut task = |visit, pace, familiar, investigating| {
                super::select(menu, visit, &mut plan, pace, familiar, investigating)
            };
            assert_ne!(task(MAX_INDEX, Pacing::Hold, true, false), Some("protect"));
            assert_eq!(task(first, Pacing::Hold, false, false), Some("relic"));
            assert_eq!(task(first, Pacing::Hold, true, true), Some("relic"));
            assert_eq!(task(first, Pacing::Relief, true, false), Some("officer"));
            plan.squad_size = defenders(Scale::Compact, Pacing::Pressure);
            assert_ne!(
                super::select(menu, first, &mut plan, Pacing::Pressure, true, false),
                Some("protect")
            );
            plan.squad_size = defenders(Scale::Wide, Pacing::Hold);
            plan.design.environment = Some(Environment::Gorge);
            assert_ne!(
                super::select(menu, first, &mut plan, Pacing::Hold, true, false),
                Some("protect")
            );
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
