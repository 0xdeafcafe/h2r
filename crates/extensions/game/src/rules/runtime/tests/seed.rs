//! The match seed (`crate::match_seed`): a VM's draws follow the game's
//! shared random words, so two runs of one game start draw the same values,
//! another start draws others, and a film's playback, which takes the words
//! from its game start, draws what the live run drew.

use super::*;
use crate::match_seed::MatchSeed;

const DRAWS: &str = r#"
rules "Draws" 1
type slayer
global var a: int = 0
global var b: int = 0
on init {
    a = random(1000000)
    b = random(1000000)
}
"#;

/// A started game playing [`DRAWS`] with shared random words `words` in
/// the guest and the seed taken from `seed`; its two draws.
fn draws(words: [u32; 2], seed: MatchSeed) -> (i32, i32) {
    let ir = ::rules::compile(DRAWS).unwrap();
    let blob = ir.encode();
    let rt = Runtime::new(Box::new(Local::default()), Box::new(move |_: [u8; 8]| Ok::<_, String>(blob.clone())))
        .with_seed(seed);
    let s = Arc::new(Shared::new(rt));
    let (mut m, _) = guest(block(prefix(&ir.id()), 0), SLAYER);
    crate::match_seed::testing::put_words(&mut m, words);
    let line = s.lock().start(&m, false);
    assert!(s.lock().state().running, "{line}");
    let lock = s.lock();
    let vm = &lock.running().unwrap().vm;
    (vm.global("a").unwrap(), vm.global("b").unwrap())
}

#[test]
fn two_runs_of_one_game_start_draw_the_same_values() {
    let first = draws(WORDS, MatchSeed::Guest);
    assert_eq!(draws(WORDS, MatchSeed::Guest), first);
    assert_ne!(first.0, first.1, "the two draws are two values");
}

#[test]
fn another_game_start_draws_other_values() {
    let first = draws(WORDS, MatchSeed::Guest);
    assert_ne!(draws([WORDS[0], WORDS[1] ^ 1], MatchSeed::Guest), first);
}

#[test]
fn a_films_playback_draws_what_the_live_run_drew() {
    let live = draws(WORDS, MatchSeed::Guest);
    // The playback's guest holds other words until its first update
    // writes the film's (`theater::film_play`); the film's start has the
    // live game's.
    let film = film::start::GameStart {
        random: WORDS,
        ..film_start()
    };
    assert_eq!(draws([0xdead, 0xbeef], MatchSeed::Film(film.random)), live);
    assert_eq!(film.match_seed(), film::start::match_seed(WORDS));
}

#[test]
fn a_game_with_no_shared_words_refuses_the_script_by_name() {
    let ir = ::rules::compile(DRAWS).unwrap();
    let blob = ir.encode();
    let rt = Runtime::new(Box::new(Local::default()), Box::new(move |_: [u8; 8]| Ok::<_, String>(blob.clone())));
    let s = Arc::new(Shared::new(rt));
    let (mut m, _) = guest(block(prefix(&ir.id()), 0), SLAYER);
    m.put_u32(crate::sim_glue::RANDOM_SEED_PTR, 0);
    let line = s.lock().start(&m, false);
    assert!(!s.lock().state().running, "{line}");
    assert!(line.contains("the match seed"), "{line}");
}

/// A film's game start with nothing but its random words of interest.
fn film_start() -> film::start::GameStart {
    film::start::GameStart {
        stamp: Default::default(),
        game: Default::default(),
        options: vec![0; film::start::OPTIONS_BYTES],
        random: [0, 0],
        start_hash: 0,
        settings: Default::default(),
        variant: None,
        map_variant: None,
        hash_detail: None,
    }
}
