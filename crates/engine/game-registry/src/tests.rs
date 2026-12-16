use super::*;

struct Fake {
    key: &'static str,
    dual: Answer,
    health: Option<Health>,
    host: bool,
    store: Option<Store>,
    levels: &'static [&'static str],
}

impl Game for Fake {
    fn key(&self) -> &'static str {
        self.key
    }
    fn name(&self) -> &'static str {
        "Fake"
    }
    fn label(&self) -> &'static str {
        "Fake"
    }
    fn level_word(&self) -> &'static str {
        if self.host { "fh" } else { "fg" }
    }
    fn words(&self) -> &'static [&'static str] {
        if self.host { &[] } else { &["fake one"] }
    }
    fn store(&self) -> Option<Store> {
        self.store
    }
    fn campaign_levels(&self) -> &'static [&'static str] {
        self.levels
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
const STORE: Option<Store> = Some(Store { dir: "noheal", key_prefix: "noheal\\", map_prefix: "noheal_", format: "noheal" });

const fn fake(key: &'static str, dual: Answer, health: Option<Health>, host: bool) -> Fake {
    Fake { key, dual, health, host, store: None, levels: &[] }
}

static A: Fake = fake("a", Answer::Own, HEALS, false);
static A_AGAIN: Fake = fake("a", Answer::Own, HEALS, false);
static NO_DUAL: Fake = fake("nodual", Answer::Off, HEALS, false);
static HOST: Fake = fake("host", Answer::Own, HEALS, true);
static HOST_AGAIN: Fake = fake("host2", Answer::Own, HEALS, true);
static NO_HEAL: Fake = Fake { store: STORE, levels: &["n10"], ..fake("noheal", Answer::Own, Some(Health { body_heals: false }), false) };
static SAME_STORE: Fake = Fake { store: STORE, ..fake("samestore", Answer::Own, HEALS, false) };
static NO_MODEL: Fake = fake("nomodel", Answer::Own, None, false);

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

#[test]
fn a_site_finds_a_game_by_its_folder_words_levels_and_models() {
    let mut registry = Registry::default();
    registry.register(&HOST).unwrap();
    registry.register(&NO_HEAL).unwrap();
    assert_eq!(registry.register(&SAME_STORE), Err(Refused::StoreTaken("samestore")));
    assert_eq!(registry.of_store_dir("NOHEAL").map(|g| g.key()), Some("noheal"));
    assert!(registry.of_store_dir("host").is_none(), "the host has no store");
    assert_eq!(registry.of_word("fg").map(|g| g.key()), Some("noheal"));
    assert_eq!(registry.of_word("Fake One").map(|g| g.key()), Some("noheal"));
    assert_eq!(registry.of_word("host").map(|g| g.key()), Some("host"));
    assert!(registry.of_word("nothing").is_none());
    assert_eq!(registry.of_campaign_level("N10").map(|g| g.key()), Some("noheal"));
    assert!(registry.of_campaign_level("n20").is_none());
    assert_eq!(registry.of_models("noheal", "host").map(|g| g.key()), Some("noheal"));
    assert_eq!(registry.of_models("host", "noheal").map(|g| g.key()), Some("noheal"));
    assert_eq!(registry.of_models("host", "host").map(|g| g.key()), Some("host"));
    assert_eq!(registry.of_models("unknown", "").map(|g| g.key()), Some("host"));
}

#[test]
fn explain_names_the_store() {
    assert!(explain(&NO_HEAL).contains("store:        noheal/ (maps noheal_*, tags noheal), level word fg"), "{}", explain(&NO_HEAL));
    assert!(explain(&HOST).contains("store:        none"), "{}", explain(&HOST));
}
