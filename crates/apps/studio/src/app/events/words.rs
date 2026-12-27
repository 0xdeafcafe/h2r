//! What an event says in words: the sentence the list, the pane and
//! `events.list` share.

use ::rules::events::{Action, Audience, Condition, Door, Event, Repeat, Ticks, Trigger, Who};

use crate::app::props::TEAM_NAMES;

/// `2 s`, `2.5 s`.
pub fn time(t: Ticks) -> String {
    let s = seconds(t);
    if s.fract() == 0.0 { format!("{s:.0} s") } else { format!("{} s", format!("{s:.2}").trim_end_matches('0')) }
}

pub fn seconds(t: Ticks) -> f32 {
    t.0 as f32 / Ticks::seconds(1).0 as f32
}

/// The nearest tick.
pub fn ticks(seconds: f32) -> Ticks {
    Ticks((seconds.max(0.0) * Ticks::seconds(1).0 as f32).round() as u32)
}

pub fn team(t: u8) -> String {
    TEAM_NAMES.get(usize::from(t)).map_or_else(|| format!("team {t}"), |name| (*name).to_owned())
}

fn who(w: &Who) -> String {
    match w {
        Who::Players => "a player".into(),
        Who::Team(t) => format!("a {} player", team(*t)),
        Who::Anything => "anything".into(),
        Who::Object(name) => name.clone(),
    }
}

/// "a player enters great_hall_floor".
pub fn when(t: &Trigger) -> String {
    match t {
        Trigger::Enters { area, who: w } => format!("{} enters {area}", who(w)),
        Trigger::Leaves { area, who: w } => format!("{} leaves {area}", who(w)),
        Trigger::SquadDown { squad } => format!("{squad} is dead"),
        Trigger::SquadBelow { squad, count } => fewer(squad, *count),
        Trigger::Pressed { switch, team: None } => format!("a player presses {switch}"),
        Trigger::Pressed { switch, team: Some(t) } => format!("a {} player presses {switch}", team(*t)),
        Trigger::Destroyed { object } => format!("{object} is destroyed"),
        Trigger::Timer { after } => format!("{} into the round", time(*after)),
        Trigger::ObjectiveSet { text } => format!("the objective “{text}” is set"),
        Trigger::RoundStart => "a round starts".into(),
        Trigger::Started => "another event starts it".into(),
    }
}

fn fewer(squad: &str, count: u32) -> String {
    if count == 1 { format!("{squad} has 0 left") } else { format!("{squad} has fewer than {count}") }
}

pub fn condition(c: &Condition) -> String {
    match c {
        Condition::SquadBelow { squad, count } => fewer(squad, *count),
        Condition::SquadAtLeast { squad, count } => format!("{squad} has {count} or more"),
        Condition::PlayersIn { area, at_least: 1 } => format!("a player is in {area}"),
        Condition::PlayersIn { area, at_least } => format!("{at_least} players are in {area}"),
        Condition::Standing { object } => format!("{object} still stands"),
        Condition::Happened { event } => format!("{event} has happened"),
        Condition::NotHappened { event } => format!("{event} has not happened"),
        Condition::Chance { percent } => format!("{percent} times in 100"),
        Condition::Script { test } => test.clone(),
    }
}

/// Every condition, or "always".
pub fn only_if(list: &[Condition]) -> String {
    if list.is_empty() { "always".into() } else { list.iter().map(condition).collect::<Vec<_>>().join(" and ") }
}

pub const fn repeat(r: Repeat) -> &'static str {
    match r {
        Repeat::Once => "Once",
        Repeat::OnceARound => "Once a round",
        Repeat::Always => "Each time",
    }
}

/// The last part of a tag's path.
fn leaf(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// "Spawn hall_elites, hall_grunts".
pub fn action(a: &Action) -> String {
    match a {
        Action::Door { door, to } => {
            let does = match to {
                Door::Open => "Open",
                Door::Close => "Close",
                Door::Lock => "Lock",
                Door::Unlock => "Unlock",
            };
            format!("{does} {door}")
        }
        Action::GoTo { machine, percent } => format!("Send {machine} to {percent}%"),
        Action::Move { object, to, .. } => format!("Move {object} to {to}"),
        Action::Spawn { squads } => {
            format!("Spawn {}", squads.iter().map(|s| s.squad.as_str()).collect::<Vec<_>>().join(", "))
        }
        Action::DropShip { squad } => format!("Bring {} by drop ship", squad.squad),
        Action::SpawnSquad { squad, order: None } => format!("Spawn {squad}"),
        Action::SpawnSquad { squad, order: Some(order) } => format!("Spawn {squad} with the order {order}"),
        Action::Order { squad, order } => format!("Give {squad} the order {order}"),
        Action::PlayMusic { track } => format!("Play music {}", leaf(track)),
        Action::StopMusic => "Stop music".into(),
        Action::PlaySound { sound, at: None } => format!("Play {}", leaf(sound)),
        Action::PlaySound { sound, at: Some(at) } => format!("Play {} at {at}", leaf(sound)),
        Action::Message { to, text } => match to {
            Audience::All => format!("Message “{text}”"),
            Audience::Team(t) => format!("Message to {} “{text}”", team(*t)),
            Audience::Player => format!("Message to the player “{text}”"),
            Audience::TheirTeam => format!("Message to their team “{text}”"),
        },
        Action::Title { text } => format!("Title “{text}”"),
        Action::Objective { team: None, text } => format!("Objective “{text}”"),
        Action::Objective { team: Some(t), text } => format!("Objective for {} “{text}”", team(*t)),
        Action::Checkpoint => "Checkpoint".into(),
        Action::Damage { object, percent } => format!("Take {percent}% from {object}"),
        Action::Remove { what } => format!("Remove {what}"),
        Action::Cinematic { name } => format!("Play the cinematic {name}"),
        Action::TimeOfDay { hour, .. } => format!("Set the time to {}", clock(f64::from(*hour))),
        Action::ResetTimeOfDay => "Put the light back".into(),
        Action::Start { event, .. } => format!("Start {event}"),
        Action::Wait { time: t } => format!("Wait {}", time(*t)),
        Action::Script { lines } => match lines.trim().lines().collect::<Vec<_>>()[..] {
            [] => "Script".into(),
            [one] => one.trim().to_owned(),
            [first, ..] => format!("{} …", first.trim()),
        },
    }
}

/// `19:30`.
pub fn clock(hour: f64) -> String {
    let minutes = (hour * 60.0).round() as u32;
    format!("{}:{:02}", minutes / 60, minutes % 60)
}

/// How long an action takes: "at once", "over 3 s".
pub fn lasts(a: &Action) -> String {
    match a {
        Action::Move { over, .. } if !over.is_zero() => format!("over {}", time(*over)),
        Action::Title { .. } => "for 3 s".into(),
        Action::DropShip { .. } => "in 8 s".into(),
        Action::Start { after, .. } if !after.is_zero() => format!("after {}", time(*after)),
        Action::Wait { .. } => "before the next".into(),
        _ => "at once".into(),
    }
}

/// All it does, on one line: "Spawn hall_elites, close hall_door".
pub fn does(e: &Event) -> String {
    let mut out = String::new();
    for a in &e.actions {
        let words = action(a);
        if out.is_empty() {
            out = words;
            continue;
        }
        out.push_str(", ");
        // The first letter alone: a script's line stays as it is written.
        if matches!(a, Action::Script { .. }) {
            out.push_str(&words);
        } else {
            let mut letters = words.chars();
            out.extend(letters.next().map(|c| c.to_ascii_lowercase()));
            out.push_str(letters.as_str());
        }
    }
    out
}

/// What a match makes of it that its own words do not say.
pub fn in_a_match(e: &Event) -> Vec<&'static str> {
    let kits = |s: &str| s.starts_with("ff_slot_");
    let asks = e.conditions.iter().any(|c| match c {
        Condition::SquadBelow { squad, .. } | Condition::SquadAtLeast { squad, .. } => kits(squad),
        _ => false,
    });
    let waits = match &e.when {
        Trigger::SquadDown { squad } | Trigger::SquadBelow { squad, .. } => kits(squad),
        _ => false,
    };
    let mut squads = asks || waits;
    let (mut own, mut ship, mut film, mut checkpoint) = (false, false, false, false);
    for a in &e.actions {
        match a {
            Action::Spawn { .. } => squads = true,
            Action::DropShip { .. } => (squads, ship) = (true, true),
            Action::SpawnSquad { .. } => own = true,
            Action::Order { squad, .. } => squads |= kits(squad),
            Action::Remove { what } => squads |= kits(what),
            Action::Cinematic { .. } => film = true,
            Action::Checkpoint => checkpoint = true,
            _ => {}
        }
    }
    let all = [
        (own, "A squad of the level comes out as the Squad tool has it, with its Normal count, against the players"),
        (squads, "A squad ff_slot_ is of the level's Firefight kit. The script does not start on a level without one"),
        (ship, "The drop ship flies in for 8 seconds. The script does not start on a level without the squad's ship"),
        (film, "Players cannot move while the cinematic plays, and every shot in the air is gone as it starts"),
        (checkpoint, "Players spawn at the checkpoint. The doors, the squads and the score stay as they are"),
    ];
    all.into_iter().filter(|(on, _)| *on).map(|(_, words)| words).collect()
}

/// Its name and every word of its row, for a search.
pub fn all(e: &Event) -> String {
    [e.name.as_str(), &when(&e.when), &only_if(&e.conditions), repeat(e.repeat), &does(e)].join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_reads_as_a_sentence() {
        let area = "hall".to_owned();
        assert_eq!(when(&Trigger::Enters { area: area.clone(), who: Who::Players }), "a player enters hall");
        assert_eq!(when(&Trigger::Leaves { area, who: Who::Team(1) }), "a Blue player leaves hall");
        assert_eq!(when(&Trigger::SquadBelow { squad: "grunts".into(), count: 1 }), "grunts has 0 left");
        assert_eq!(only_if(&[]), "always");
        let asks = [Condition::Happened { event: "ambush".into() }, Condition::Chance { percent: 40 }];
        assert_eq!(only_if(&asks), "ambush has happened and 40 times in 100");
        let e = Event::new("a", Trigger::RoundStart, vec![
            Action::Door { door: "gate".into(), to: Door::Close },
            Action::Message { to: Audience::All, text: "Go".into() },
            Action::Script { lines: "Score(p, 1)\nmore()".into() },
        ]);
        assert_eq!(does(&e), "Close gate, message “Go”, Score(p, 1) …");
        assert_eq!(action(&Action::TimeOfDay { hour: 19.5.into(), pace: 0.0.into() }), "Set the time to 19:30");
        let order = || "hold_hall".to_owned();
        let out = Action::SpawnSquad { squad: "hall_elites".into(), order: Some(order()) };
        assert_eq!(action(&out), "Spawn hall_elites with the order hold_hall");
        let told = Action::Order { squad: "hall_elites".into(), order: order() };
        assert_eq!(action(&told), "Give hall_elites the order hold_hall");
        let start = Action::Start { event: "reward".into(), after: Ticks::seconds(5) };
        assert_eq!((action(&start), lasts(&start)), ("Start reward".into(), "after 5 s".into()));
        assert_eq!(action(&Action::Wait { time: Ticks::seconds(3) }), "Wait 3 s");
    }

    #[test]
    fn a_time_shows_seconds_and_keeps_its_ticks() {
        for (t, words) in [(0, "0 s"), (60, "2 s"), (75, "2.5 s"), (1, "0.03 s")] {
            assert_eq!(time(Ticks(t)), words);
            assert_eq!(ticks(seconds(Ticks(t))), Ticks(t));
        }
    }
}
