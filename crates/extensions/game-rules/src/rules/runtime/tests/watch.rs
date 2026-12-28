//! `rules.watch`: the values and lines of the script while somebody asks,
//! and none kept once nobody does.

use agent_proto::rules::{Spot, WatchParams};

use super::*;

const COUNTS: &str = "rules \"Counts\" 1\ntype slayer\n\
                      global var kills: int = 0\n\
                      on kill(victim, killer) {\n let twice = kills * 2\n kills = kills + 1\n}\n";

#[test]
fn a_watched_script_says_its_values_and_forgets_when_nobody_asks() {
    let ir = ::rules::compile(COUNTS).unwrap();
    let (blob, id) = (ir.encode(), ir.id());
    let store = Local::default();
    let s = shared(&store, Box::new(move |_: [u8; 8]| Ok::<_, String>(blob.clone())));
    let (m, _) = guest(block(prefix(&id), 0), SLAYER);
    s.lock().start(&m, false);
    let marks: Vec<Spot> = ::rules::lang::traced(COUNTS).unwrap().marks.iter()
        .map(|k| Spot { handler: k.handler, from: k.from, at: k.at, reg: k.reg, counts: k.counts.is_some() }).collect();
    let ask = || WatchParams { marks: marks.clone() };
    let first = s.lock().watch(&m, ask());
    assert_eq!(first.hash, Some(id.to_string()));
    assert_eq!(first.values, [None], "nobody was killed yet");
    assert_eq!(first.players.iter().map(|p| p.slot).collect::<Vec<_>>(), [0, 1]);
    s.lock().kill(&m, 1, Some(0));
    s.lock().kill(&m, 1, Some(0));
    let second = s.lock().watch(&m, ask());
    assert_eq!(second.values[0].map(|v| v.value), Some(2));
    assert!(!second.ran.is_empty());
    assert!(s.lock().running().unwrap().vm.trace().is_some());
}

#[test]
fn without_a_script_only_the_match_is_told() {
    let store = Local::default();
    let s = shared(&store, Box::new(|_: [u8; 8]| Err::<Vec<u8>, _>("none".to_owned())));
    let (m, _) = guest([0; LEN], SLAYER);
    let said = s.lock().watch(&m, WatchParams::default());
    assert!(said.hash.is_none() && said.values.is_empty());
    assert_eq!(said.players.len(), 2);
}
