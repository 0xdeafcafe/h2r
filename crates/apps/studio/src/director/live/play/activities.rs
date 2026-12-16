//! Vary a task independently of the physical site. A second visit can
//! offer a different fight without rebuilding the road or changing posts.
use super::{super::gate::Sequence, MenuOptions, Plan, Zone};

pub(super) fn select(menu: MenuOptions, visit: u32, plan: &mut Plan) -> Option<&'static str> {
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
