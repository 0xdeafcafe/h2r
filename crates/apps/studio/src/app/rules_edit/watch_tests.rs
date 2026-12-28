use agent_proto::rules::{Did as WireDid, Held, Side as WireSide, Stretch};

use super::*;

const SCRIPT: &str = "rules \"Watch\" 1\ntype slayer\nglobal var n: int = 0\non kill(victim, killer) {\n    let twice = n * 2\n    for each players p {\n        score(p, 3)\n    }\n}\n";

fn seat(slot: u8, name: &str, bot: bool, team: u8, score: i32) -> Seat {
    Seat { slot, name: name.to_owned(), bot, team, score }
}

/// An answer of a match with two teams that has [`SCRIPT`].
fn answer() -> Watched {
    let ir = rules::compile(SCRIPT).unwrap();
    let t = rules::lang::traced(SCRIPT).unwrap();
    let op = |line: u32| t.lines[0].iter().rposition(|l| *l == line).unwrap() as u16;
    Watched {
        tick: 900,
        hash: Some(ir.id().to_string()),
        ran: vec![Stretch { handler: 0, from: op(5), to: op(5) + 1, tick: 810 }],
        values: t.marks.iter().map(|m| Some(Held { tick: 810, value: if m.counts.is_some() { 2 } else { 8 } })).collect(),
        acts: vec![WireDid { handler: 0, op: op(7), tick: 810, entry: rules::caps::id::SCORE, args: vec![1, 3] }],
        sides: vec![WireSide { team: 0, score: 1 }, WireSide { team: 1, score: 4 }],
        players: vec![seat(0, "Ann", false, 0, 1), seat(1, "Clank", true, 1, 3), seat(3, "Clunk", true, 1, 1)],
    }
}

#[test]
fn each_line_says_its_value_and_what_it_did() {
    let mut w = Watch::default();
    w.heard(Ok(answer()));
    let lines = w.lines(SCRIPT);
    let at = |line: usize| lines.iter().find(|l| l.line == line).unwrap();
    assert_eq!((at(4).ran, at(4).value.as_str()), (true, "8"));
    assert_eq!((at(5).ran, at(5).value.as_str()), (false, "2 players"));
    let did = at(6).did.as_ref().unwrap();
    assert_eq!((did.words.as_str(), did.when(), did.handler.as_str()), ("Blue got 3", "3 s ago".to_owned(), "on kill"));
    assert_eq!(w.last(SCRIPT), [did.clone()]);
    assert!(w.lines(&SCRIPT.replace("* 2", "* 4")).is_empty(), "the match has another text");
}

#[test]
fn the_score_is_the_teams_or_the_players_where_there_are_none() {
    let mut w = Watch::default();
    w.heard(Ok(answer()));
    let sides = w.sides();
    assert_eq!((sides[0].name.as_str(), sides[0].who.as_str(), sides[0].score), ("Blue", "2 bots", 4));
    assert_eq!((sides[1].team, sides[1].who.as_str()), (Some(0), "1 player"));
    w.heard(Ok(Watched { sides: Vec::new(), ..answer() }));
    assert_eq!((w.sides()[0].name.as_str(), w.sides()[0].who.as_str()), ("Clank", "bot"));
    assert_eq!(w.last(SCRIPT)[0].words, "Clank got 3");
}

#[test]
fn the_game_is_asked_twice_a_second_while_somebody_reads() {
    let mut w = Watch::default();
    let start = Instant::now();
    assert!(w.take_due(SCRIPT, start).is_none(), "nobody reads it");
    w.want();
    assert_eq!(w.take_due(SCRIPT, start).unwrap().marks.len(), 2);
    w.want();
    assert!(w.take_due(SCRIPT, start + EVERY).is_none(), "one ask at a time");
    w.heard(Err("no".to_owned()));
    assert_eq!(w.why(), Some("no"));
    assert!(w.take_due("not a script", start + EVERY).unwrap().marks.is_empty());
    w.gone();
    assert!(w.why().is_none() && w.sides().is_empty());
}
