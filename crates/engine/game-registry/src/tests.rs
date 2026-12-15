use super::*;

struct Fake {
    key: &'static str,
    dual: Answer,
    health: Option<Health>,
    host: bool,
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
    fn health(&self) -> Option<Health> {
        self.health
    }
    fn hud(&self) -> Option<Hud> {
        Some(Hud { sensor: SensorCentre::Host, energy_huds: &[] })
    }
    fn hosts(&self) -> bool {
        self.host
    }
}

const HEALS: Option<Health> = Some(Health { body_heals: true });

static A: Fake = Fake { key: "a", dual: Answer::Own, health: HEALS, host: false };
static A_AGAIN: Fake = Fake { key: "a", dual: Answer::Own, health: HEALS, host: false };
static NO_DUAL: Fake = Fake { key: "nodual", dual: Answer::Off, health: HEALS, host: false };
static HOST: Fake = Fake { key: "host", dual: Answer::Own, health: HEALS, host: true };
static HOST_AGAIN: Fake = Fake { key: "host2", dual: Answer::Own, health: HEALS, host: true };
static NO_HEAL: Fake = Fake { key: "noheal", dual: Answer::Own, health: Some(Health { body_heals: false }), host: false };
static NO_MODEL: Fake = Fake { key: "nomodel", dual: Answer::Own, health: None, host: false };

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

#[test]
fn a_word_resolves_to_its_games_models_and_one_game_hosts() {
    let mut registry = Registry::default();
    assert!(registry.host().is_none());
    registry.register(&HOST).unwrap();
    registry.register(&NO_HEAL).unwrap();
    assert_eq!(registry.host().map(|g| g.key()), Some("host"));
    assert_eq!(registry.register(&HOST_AGAIN), Err(Refused::SecondHost("host2")));
    let (game, health) = registry.health_model("noheal").unwrap();
    assert_eq!((game.key(), health.body_heals), ("noheal", false));
    assert_eq!(registry.health_model("host").map(|(_, h)| h.body_heals), Some(true));
    assert!(registry.health_model("unknown").is_none());
    assert_eq!(registry.hud_model("host").map(|(_, h)| h.sensor), Some(SensorCentre::Host));
}

#[test]
fn a_game_that_owns_its_health_must_register_the_model() {
    let mut registry = Registry::default();
    let Err(Refused::Problems(problems)) = registry.register(&NO_MODEL) else {
        panic!("an own unit.health with no model was accepted");
    };
    assert_eq!(problems.iter().map(|p| p.capability).collect::<Vec<_>>(), [Capability::UnitHealth]);
}

#[test]
fn explain_names_the_models() {
    let table = explain(&NO_HEAL);
    assert!(table.contains("health model: the body does not heal"), "{table}");
    assert!(table.contains("HUD model:    the host's sensor table"), "{table}");
}
