use super::*;

struct Fake {
    key: &'static str,
    dual: Answer,
}

impl Game for Fake {
    fn key(&self) -> &'static str {
        self.key
    }
    fn name(&self) -> &'static str {
        "Fake"
    }
    fn answer(&self, capability: Capability) -> Reply {
        let answer = if capability.required() { self.dual } else { Answer::Own };
        Reply { answer, state: State::Built, note: "fake" }
    }
}

static A: Fake = Fake { key: "a", dual: Answer::Own };
static A_AGAIN: Fake = Fake { key: "a", dual: Answer::Own };
static NO_DUAL: Fake = Fake { key: "nodual", dual: Answer::Off };

#[test]
fn every_capability_has_a_distinct_word_that_reads_back() {
    let mut words: Vec<&str> = Capability::ALL.iter().map(|c| c.word()).collect();
    for c in Capability::ALL {
        assert_eq!(Capability::from_word(c.word()), Some(c));
    }
    words.sort_unstable();
    words.dedup();
    assert_eq!(words.len(), Capability::ALL.len());
}

#[test]
fn a_game_is_registered_once_and_found_by_key() {
    let mut registry = Registry::default();
    registry.register(&A).unwrap();
    registry.register(&A).unwrap();
    assert_eq!(registry.games().len(), 1);
    assert!(registry.find("a").is_some());
    assert_eq!(registry.register(&A_AGAIN), Err(Refused::Duplicate("a")));
}

#[test]
fn a_game_answering_off_to_a_required_capability_is_refused() {
    let mut registry = Registry::default();
    let Err(Refused::Problems(problems)) = registry.register(&NO_DUAL) else {
        panic!("dual wield off was accepted");
    };
    let refused: Vec<Capability> = problems.iter().map(|p| p.capability).collect();
    let required: Vec<Capability> = Capability::ALL.into_iter().filter(|c| c.required()).collect();
    assert_eq!(refused, required);
    assert!(refused.contains(&Capability::VehicleDrive) && refused.contains(&Capability::HudHealth));
    assert!(registry.games().is_empty());
}

#[test]
fn explain_lists_every_capability() {
    let table = explain(&A);
    for c in Capability::ALL {
        assert!(table.contains(c.word()), "{} missing from\n{table}", c.word());
    }
}
