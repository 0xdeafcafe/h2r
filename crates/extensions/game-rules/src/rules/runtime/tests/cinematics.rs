//! `play_cinematic` on the host (`super::super::world::cinematics`): when
//! the boundary starts one and when it ends the one that is on. What a
//! machine does then, and what a client hears, is tested beside the code.

use super::*;
use crate::rules::world::cinematics::Act;

/// The first death plays one, and the second another.
const FALLS: &str = "rules \"Falls\" 1\ntype slayer\nrequires hud.message\n\
                     global var deaths_seen: int = 0\n\
                     on kill(victim, killer) {\n\
                     deaths_seen = deaths_seen + 1\n\
                     if deaths_seen == 1 { play_cinematic(\"falls\") }\n\
                     if deaths_seen == 2 { play_cinematic(\"rises\") }\n\
                     }\n";

struct Host {
    s: Arc<Shared>,
    m: FakeGuest,
}

impl Host {
    /// A match of [`FALLS`] whose host is this machine.
    fn new(store: &Local) -> Host {
        let ir = ::rules::compile(FALLS).unwrap();
        assert_eq!(host_refusal(&ir), None);
        let blob = ir.encode();
        let s = shared(store, Box::new(move |_: [u8; 8]| Ok::<_, String>(blob.clone())));
        let (m, _) = guest(block(prefix(&ir.id()), 0), SLAYER);
        let line = s.lock().start(&m, false);
        assert!(s.lock().state().running, "{line}");
        Host { s, m }
    }

    fn death(&self) {
        self.s.lock().kill(&self.m, 0, Some(1));
    }

    /// What the boundary of the `n`th tick does about cinematics.
    fn acts(&mut self, n: u32) -> Vec<Act> {
        self.m.put_u32(GAME_TIME + 8, TICK + n);
        let work = self.s.lock().pre_tick(&self.m);
        let calls = work.map_or(Vec::new(), |w| w.calls);
        calls
            .into_iter()
            .filter_map(|c| match c {
                Call::Cinematic(act) => Some(act),
                _ => None,
            })
            .collect()
    }

    /// The authority answers that this machine is the host.
    fn answered(&self) {
        self.s.lock().finish(TICK, Some(true), Vec::new());
    }

    /// One with "falls" on.
    fn playing(store: &Local) -> Host {
        let mut h = Host::new(store);
        h.acts(1);
        h.answered();
        h.death();
        assert_eq!(h.acts(2), [play("falls")]);
        h
    }
}

fn play(name: &str) -> Act {
    Act::Play(name.into())
}

#[test]
fn a_cinematic_waits_for_the_host_to_know_it_is_one_and_is_played_once() {
    let store = Local::default();
    let mut h = Host::new(&store);
    h.death();
    assert_eq!(h.acts(1), [], "no authority answer yet");
    assert_eq!(h.s.lock().running().unwrap().pending(), [Call::Cinematic(play("falls"))]);
    h.answered();
    assert_eq!(h.acts(2), [play("falls")]);
    assert_eq!(h.acts(3), []);
    h.death();
    assert_eq!(h.acts(4), [play("rises")], "the machine ends the first itself");
}

#[test]
fn a_cinematic_ends_as_the_next_round_starts_and_with_its_script() {
    let store = Local::default();
    let mut h = Host::playing(&store);
    // One asked for as the round went is not the next round's.
    h.death();
    h.s.lock().round_start(&h.m);
    assert_eq!(h.acts(3), [Act::End]);
    h.s.lock().round_start(&h.m);
    assert_eq!(h.acts(4), [], "nothing is on");

    let store = Local::default();
    let mut h = Host::playing(&store);
    h.s.lock().ended();
    assert_eq!(h.acts(3), [Act::End]);
    assert_eq!(h.acts(4), []);
}

#[test]
fn a_reload_plays_on_under_a_script_that_still_plays_cinematics() {
    let store = Local::default();
    let mut h = Host::playing(&store);
    let other = FALLS.replace("rises", "stands");
    h.s.lock().swap(::rules::compile(&other).unwrap()).unwrap();
    assert_eq!(h.acts(3), []);
    let none = FALLS.replace("play_cinematic", "title");
    h.s.lock().swap(::rules::compile(&none).unwrap()).unwrap();
    assert_eq!(h.acts(4), [Act::End]);
    assert_eq!(h.acts(5), []);
}

/// A map with no such cinematic is said in `rules.state`, by the call, and
/// the match goes on.
#[test]
fn a_cinematic_the_map_lacks_is_an_error_of_its_call() {
    let store = Local::default();
    let mut h = Host::new(&store);
    h.acts(1);
    h.answered();
    h.death();
    h.m.put_u32(GAME_TIME + 8, TICK + 2);
    let work = h.s.lock().pre_tick(&h.m).unwrap();
    let Host { s, m } = h;
    drive(&s, m, work, true);
    let state = s.lock().state();
    assert!(state.running);
    assert_eq!(state.errors.len(), 1, "{:?}", state.errors);
    assert_eq!(state.errors[0].call, "play_cinematic");
    assert!(state.errors[0].error.contains("no scripts loaded"), "{:?}", state.errors);
}
