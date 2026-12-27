//! A new row of an event: each kind of trigger, condition and action with
//! its name in the menus, and one filled in with what the level has, so it
//! can be written at once. A kind the level has nothing for says why.

use ::rules::events::{
    Action, Audience, Condition, Door, Event, EventList, Kind, Placing, Repeat, Resolver, Ticks, Trigger, Who,
};

use super::EventsNow;

/// What a field of an event takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Take {
    Area,
    /// An object, a door or a lift.
    Object,
    /// An object that is no door and no lift.
    Movable,
    Machine,
    /// An object or an area: somewhere to be.
    Spot,
    /// Where a squad stands.
    Place,
    Squad,
    /// A squad of the Firefight kit, which is told what comes out and where.
    Slot,
    /// A squad of the level's own, which comes out as the level has it.
    LevelSquad,
    /// What Remove takes: an object or a squad.
    Gone,
}

impl Take {
    pub fn takes(self, kind: Kind) -> bool {
        let object = matches!(kind, Kind::Object | Kind::Machine);
        match self {
            Take::Area => kind == Kind::Area,
            Take::Object => object,
            Take::Movable => kind == Kind::Object,
            Take::Machine => kind == Kind::Machine,
            Take::Spot => object || kind == Kind::Area,
            Take::Place => object || matches!(kind, Kind::Area | Kind::SquadPlace),
            Take::Squad => kind.is_squad(),
            Take::Slot => matches!(kind, Kind::Squad(_)),
            Take::LevelSquad => kind == Kind::LevelSquad,
            Take::Gone => object || kind.is_squad(),
        }
    }

    const fn words(self) -> &'static str {
        match self {
            Take::Area => "an area",
            Take::Object | Take::Movable => "an object",
            Take::Machine => "a door or a lift",
            Take::Spot | Take::Place => "a place",
            Take::Squad => "a squad",
            Take::Slot => "a squad of the Firefight kit",
            Take::LevelSquad => "a squad of the level's own",
            Take::Gone => "an object or a squad",
        }
    }

    /// Why there is none, and what makes one.
    pub const fn none(self) -> &'static str {
        match self {
            Take::Area => "The level has no named trigger volume. Draw one, and give it a name",
            Take::Object | Take::Gone => "The level has no object with a name. Give one a name in Properties",
            Take::Movable => "The level has no crate, vehicle or switch with a name. Give one a name in Properties",
            Take::Machine => "The level has no door or lift with a name and a position group",
            Take::Spot | Take::Place => "The level has nothing with a name to go to. Name an object or a trigger volume",
            Take::Squad => "The level has no squad that can come out. Make one with the Squad tool, or set up Firefight on the level",
            Take::Slot => "Only a squad of the Firefight kit is put where you like, and the level has none. Set up Firefight on the level",
            Take::LevelSquad => "The level has no squad of its own that can come out. Make one with the Squad tool",
        }
    }
}

pub type Made<T> = Result<T, String>;

fn first(now: &EventsNow, take: Take) -> Made<String> {
    now.names(take).into_iter().next().ok_or_else(|| take.none().to_owned())
}

/// The kinds of trigger, in the menu's order.
pub const TRIGGERS: [&str; 10] = [
    "Someone enters",
    "Someone leaves",
    "A squad is dead",
    "A squad is small",
    "A switch is pressed",
    "Something is destroyed",
    "Time passes",
    "An objective is set",
    "A round starts",
    "Another event starts it",
];

pub const fn trigger_kind(t: &Trigger) -> usize {
    match t {
        Trigger::Enters { .. } => 0,
        Trigger::Leaves { .. } => 1,
        Trigger::SquadDown { .. } => 2,
        Trigger::SquadBelow { .. } => 3,
        Trigger::Pressed { .. } => 4,
        Trigger::Destroyed { .. } => 5,
        Trigger::Timer { .. } => 6,
        Trigger::ObjectiveSet { .. } => 7,
        Trigger::RoundStart => 8,
        Trigger::Started => 9,
    }
}

/// Trigger `kind` in the place of `from`, with what both have kept.
pub fn trigger(kind: usize, from: &Trigger, now: &EventsNow) -> Made<Trigger> {
    let area = || match from {
        Trigger::Enters { area, who } | Trigger::Leaves { area, who } => Ok((area.clone(), who.clone())),
        _ => Ok::<_, String>((first(now, Take::Area)?, Who::Players)),
    };
    let squad = || match from {
        Trigger::SquadDown { squad } | Trigger::SquadBelow { squad, .. } => Ok(squad.clone()),
        _ => first(now, Take::Squad),
    };
    Ok(match kind {
        0 => area().map(|(area, who)| Trigger::Enters { area, who })?,
        1 => area().map(|(area, who)| Trigger::Leaves { area, who })?,
        2 => Trigger::SquadDown { squad: squad()? },
        3 => Trigger::SquadBelow { squad: squad()?, count: 3 },
        4 => Trigger::Pressed { switch: first(now, Take::Object)?, team: None },
        5 => Trigger::Destroyed { object: first(now, Take::Object)? },
        6 => Trigger::Timer { after: Ticks::seconds(30) },
        7 => {
            let text = objectives(&now.list).into_iter().next();
            Trigger::ObjectiveSet { text: text.ok_or("No event sets an objective yet")? }
        }
        8 => Trigger::RoundStart,
        _ => Trigger::Started,
    })
}

/// The events another one may start.
pub fn startable(list: &EventList) -> Vec<String> {
    list.events.iter().filter(|e| e.when == Trigger::Started).map(|e| e.name.clone()).collect()
}

/// Why there is none.
pub const NONE_STARTS: &str = "No event waits to be started. In the one to start, set Happens to “Another event starts it”";

/// The objectives some event sets, each once.
pub fn objectives(list: &EventList) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for a in list.events.iter().flat_map(|e| &e.actions) {
        if let Action::Objective { text, .. } = a
            && !out.contains(text)
        {
            out.push(text.clone());
        }
    }
    out
}

/// The kinds of condition, in the menu's order.
pub const CONDITIONS: [&str; 8] = [
    "A squad is small",
    "A squad has enough",
    "Players are in an area",
    "Something still stands",
    "Another event has happened",
    "Another event has not happened",
    "By chance",
    "A test in the script",
];

pub const fn condition_kind(c: &Condition) -> usize {
    match c {
        Condition::SquadBelow { .. } => 0,
        Condition::SquadAtLeast { .. } => 1,
        Condition::PlayersIn { .. } => 2,
        Condition::Standing { .. } => 3,
        Condition::Happened { .. } => 4,
        Condition::NotHappened { .. } => 5,
        Condition::Chance { .. } => 6,
        Condition::Script { .. } => 7,
    }
}

/// Condition `kind` for the event at `event`.
pub fn condition(kind: usize, event: usize, now: &EventsNow) -> Made<Condition> {
    let other = || {
        let mut all = now.list.events.iter().enumerate();
        let found = all.find(|(i, _)| *i != event).map(|(_, e)| e.name.clone());
        found.ok_or_else(|| "There is no other event".to_owned())
    };
    Ok(match kind {
        0 => Condition::SquadBelow { squad: first(now, Take::Squad)?, count: 1 },
        1 => Condition::SquadAtLeast { squad: first(now, Take::Squad)?, count: 1 },
        2 => Condition::PlayersIn { area: first(now, Take::Area)?, at_least: 1 },
        3 => Condition::Standing { object: first(now, Take::Object)? },
        4 => Condition::Happened { event: other()? },
        5 => Condition::NotHappened { event: other()? },
        6 => Condition::Chance { percent: 50 },
        _ => Condition::Script { test: "count(players) > 1".into() },
    })
}

/// The kinds of action, in the menu's order, and the group each is in.
pub const ACTIONS: [(&str, &str); 21] = [
    ("Level", "Open or close a door"),
    ("Level", "Send a door or a lift"),
    ("Level", "Move an object"),
    ("Level", "Damage an object"),
    ("Level", "Remove"),
    ("Squads", "Spawn a squad"),
    ("Squads", "Bring a squad by drop ship"),
    ("Squads", "Give a squad an order"),
    ("Players", "Message"),
    ("Players", "Title"),
    ("Players", "Objective"),
    ("Players", "Checkpoint"),
    ("Sound and picture", "Play music"),
    ("Sound and picture", "Stop music"),
    ("Sound and picture", "Play a sound"),
    ("Sound and picture", "Play a cinematic"),
    ("Sound and picture", "Set the time of day"),
    ("Sound and picture", "Put the level's light back"),
    ("Then", "Start another event"),
    ("Then", "Wait"),
    ("Script", "Script"),
];

pub const fn action_kind(a: &Action) -> usize {
    match a {
        Action::Door { .. } => 0,
        Action::GoTo { .. } => 1,
        Action::Move { .. } => 2,
        Action::Damage { .. } => 3,
        Action::Remove { .. } => 4,
        Action::Spawn { .. } | Action::SpawnSquad { .. } => 5,
        Action::DropShip { .. } => 6,
        Action::Order { .. } => 7,
        Action::Message { .. } => 8,
        Action::Title { .. } => 9,
        Action::Objective { .. } => 10,
        Action::Checkpoint => 11,
        Action::PlayMusic { .. } => 12,
        Action::StopMusic => 13,
        Action::PlaySound { .. } => 14,
        Action::Cinematic { .. } => 15,
        Action::TimeOfDay { .. } => 16,
        Action::ResetTimeOfDay => 17,
        Action::Start { .. } => 18,
        Action::Wait { .. } => 19,
        Action::Script { .. } => 20,
    }
}

/// Action `kind` for the event at `event`.
pub fn action(kind: usize, event: usize, now: &EventsNow) -> Made<Action> {
    let name = || now.list.events.get(event).map_or_else(String::new, |e| e.name.clone());
    Ok(match kind {
        0 => Action::Door { door: first(now, Take::Machine).or_else(|_| first(now, Take::Object))?, to: Door::Open },
        1 => Action::GoTo { machine: first(now, Take::Machine)?, percent: 100 },
        2 => {
            let object = first(now, Take::Movable)?;
            let to = now.names(Take::Spot).into_iter().find(|n| *n != object).ok_or(Take::Spot.none())?;
            Action::Move { object, to, over: Ticks::seconds(3) }
        }
        3 => Action::Damage { object: first(now, Take::Object)?, percent: 100 },
        4 => Action::Remove { what: first(now, Take::Gone)? },
        5 => match unused(Take::LevelSquad, now) {
            Some(squad) => Action::SpawnSquad { squad, order: None },
            None if now.names(Take::Squad).is_empty() => return Err(Take::Squad.none().into()),
            None => Action::Spawn { squads: vec![placing(event, now)?] },
        },
        6 => Action::DropShip { squad: placing(event, now)? },
        7 => {
            let order = now.level.names.orders().first().cloned().ok_or(NO_ORDER)?;
            Action::Order { squad: first(now, Take::Squad)?, order }
        }
        8 => Action::Message { to: Audience::All, text: name() },
        9 => Action::Title { text: name() },
        10 => Action::Objective { team: None, text: name() },
        11 => Action::Checkpoint,
        12 => Action::PlayMusic { track: now.level.music.first().cloned().ok_or("The level has no music")? },
        13 => Action::StopMusic,
        14 => Action::PlaySound { sound: now.level.sounds.first().cloned().ok_or("The level has no sound")?, at: None },
        15 => Action::Cinematic { name: now.level.cinematics.first().cloned().ok_or("The level has no cinematic")? },
        16 => Action::TimeOfDay { hour: 18.0.into(), pace: 0.0.into() },
        17 => Action::ResetTimeOfDay,
        18 => {
            let own = name();
            let other = startable(&now.list).into_iter().find(|n| *n != own);
            Action::Start { event: other.ok_or(NONE_STARTS)?, after: Ticks(0) }
        }
        19 => Action::Wait { time: Ticks::seconds(3) },
        _ => Action::Script { lines: "for each players p { score(p, 1) }".into() },
    })
}

/// Why no squad can be given an order.
pub const NO_ORDER: &str = "The level has no order with a name. Make one with the Squad tool";

/// The first squad `take` takes that no event spawns yet, or the first.
fn unused(take: Take, now: &EventsNow) -> Option<String> {
    let all = now.names(take);
    let used = |name: &String| now.list.events.iter().flat_map(|e| &e.actions).any(|a| spawns(a, name));
    all.iter().find(|n| !used(n)).or(all.first()).cloned()
}

/// A spawn once its squad was picked from every squad of the level: one of
/// the level's own comes out as the level has it, and one of the kit's is
/// told what and where.
pub fn settle(a: &mut Action, event: usize, now: &EventsNow) {
    let own = |name: &str| now.level.names.find(name).map(|t| t.kind == Kind::LevelSquad);
    let next = match &*a {
        Action::SpawnSquad { squad, .. } if own(squad) == Some(false) => {
            let Ok(kit) = placing(event, now) else { return };
            Action::Spawn { squads: vec![Placing { squad: squad.clone(), ..kit }] }
        }
        Action::Spawn { squads } => match &squads[..] {
            [one] if own(&one.squad) == Some(true) => Action::SpawnSquad { squad: one.squad.clone(), order: None },
            _ => return,
        },
        _ => return,
    };
    *a = next;
}

/// A squad for a new row: the first slot no event spawns into yet.
pub fn placing(event: usize, now: &EventsNow) -> Made<Placing> {
    // Where the event is about, when it is about a place.
    placing_at(
        match now.list.events.get(event).map(|e| &e.when) {
            Some(Trigger::Enters { area, .. } | Trigger::Leaves { area, .. }) => Some(area.as_str()),
            _ => None,
        },
        now,
    )
}

fn placing_at(at: Option<&str>, now: &EventsNow) -> Made<Placing> {
    let squad = unused(Take::Slot, now).ok_or(Take::Slot.none())?;
    let at = at.map_or_else(|| first(now, Take::Place), |at| Ok(at.to_owned()))?;
    Ok(Placing { squad, class: "grunt".into(), count: 4, at })
}

/// What a press on a thing of the level puts into the event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Put {
    /// The area that sets it off.
    #[default]
    Area,
    /// A squad that spawns there, or the level's squad that was pressed.
    Squad,
    /// Where the picked thing it does happens.
    Place,
    /// The door it opens.
    Door,
}

impl Put {
    pub const ALL: [Put; 4] = [Put::Area, Put::Squad, Put::Place, Put::Door];
}

/// The level's `name` put into `event`, whose Do row `row` is picked. The
/// row to pick after it.
pub fn put(put: Put, name: &str, event: &mut Event, row: Option<usize>, now: &EventsNow) -> Made<Option<usize>> {
    let is = |take: Take| match now.level.names.find(name) {
        Some(t) if take.takes(t.kind) => Ok(()),
        Some(t) => Err(format!("\"{name}\" is {}, and this takes {}", t.kind.words(), take.words())),
        None => Err(match now.level.names.why_not(name) {
            Some(why) => format!("\"{name}\" is {why}"),
            None => format!("An event cannot find \"{name}\""),
        }),
    };
    match put {
        Put::Area => {
            is(Take::Area)?;
            match &mut event.when {
                Trigger::Enters { area, .. } | Trigger::Leaves { area, .. } => *area = name.into(),
                when => *when = Trigger::Enters { area: name.into(), who: Who::Players },
            }
            Ok(row)
        }
        Put::Squad if is(Take::Squad).is_ok() => {
            // With an order picked, it is the one the order goes to.
            if let Some(Action::Order { squad, .. }) = row.and_then(|r| event.actions.get_mut(r)) {
                *squad = name.into();
                return Ok(row);
            }
            is(Take::LevelSquad)?;
            event.actions.push(Action::SpawnSquad { squad: name.into(), order: None });
            Ok(Some(event.actions.len() - 1))
        }
        Put::Squad => {
            is(Take::Place)?;
            let squad = placing_at(Some(name), now)?;
            event.actions.push(Action::Spawn { squads: vec![squad] });
            Ok(Some(event.actions.len() - 1))
        }
        Put::Place => {
            match row.and_then(|r| event.actions.get_mut(r)) {
                Some(Action::Spawn { squads }) => {
                    is(Take::Place)?;
                    squads.iter_mut().for_each(|s| s.at = name.into());
                }
                Some(Action::DropShip { squad }) => {
                    is(Take::Place)?;
                    squad.at = name.into();
                }
                Some(Action::Move { to, .. }) => {
                    is(Take::Spot)?;
                    *to = name.into();
                }
                Some(Action::PlaySound { at, .. }) => {
                    is(Take::Spot)?;
                    *at = Some(name.into());
                }
                _ => return Err("Pick something the event does that has a place: a spawn, a move or a sound".into()),
            }
            Ok(row)
        }
        Put::Door => {
            is(Take::Object)?;
            if let Some(Action::Door { door, .. }) = row.and_then(|r| event.actions.get_mut(r)) {
                *door = name.into();
                return Ok(row);
            }
            event.actions.push(Action::Door { door: name.into(), to: Door::Open });
            Ok(Some(event.actions.len() - 1))
        }
    }
}

/// A name for an area drawn for the event named `event`, as nothing of the
/// level has.
pub fn area_name(event: &str, now: &EventsNow) -> String {
    let word = |c: char| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' };
    // A label has at most 32 letters, and a number may follow.
    let stem: String = event.chars().map(word).take(22).collect();
    let wanted = format!("{stem}_area");
    let taken = |n: &str| now.level.names.find(n).is_some() || now.level.names.why_not(n).is_some();
    if !taken(&wanted) {
        return wanted;
    }
    (2..).map(|n| format!("{wanted}_{n}")).find(|n| !taken(n)).expect("a free name")
}

fn spawns(a: &Action, squad: &str) -> bool {
    match a {
        Action::Spawn { squads } => squads.iter().any(|s| s.squad == squad),
        Action::DropShip { squad: s } => s.squad == squad,
        Action::SpawnSquad { squad: s, .. } => s == squad,
        _ => false,
    }
}

/// The kit's classes a squad can be of (`firefight_kit::retail::KEEP_ORDER`).
pub fn classes() -> Vec<&'static str> {
    use firefight_kit::retail::{KEEP_ORDER, Keep};
    KEEP_ORDER.iter().filter(|(_, keep)| *keep != Keep::Vehicle).map(|(name, _)| *name).collect()
}

/// An event under a new name: it says its name when a round starts, until
/// it is told what to do.
pub fn event(name: &str) -> Event {
    let text = Action::Message { to: Audience::All, text: name.into() };
    Event { repeat: Repeat::Once, ..Event::new(name, Trigger::RoundStart, vec![text]) }
}

/// `event`, or `event_2` and on, as no event is named.
pub fn free_name(wanted: &str, list: &EventList) -> String {
    let taken = |n: &str| list.events.iter().any(|e| e.name == n);
    if !taken(wanted) {
        return wanted.to_owned();
    }
    let stem = wanted.rsplit_once('_').filter(|(_, n)| n.parse::<u32>().is_ok()).map_or(wanted, |(stem, _)| stem);
    (2..).map(|n| format!("{stem}_{n}")).find(|n| !taken(n)).expect("a free name")
}

impl EventsNow {
    /// The names a field takes, sorted: those somebody gave a thing of the
    /// level, then the labels of its netgame flags.
    pub fn names(&self, take: Take) -> Vec<String> {
        let mut out: Vec<String> = Resolver::names(&self.level.names)
            .into_iter()
            .filter(|n| self.level.names.find(n).is_some_and(|t| take.takes(t.kind)))
            .collect();
        out.sort_by_cached_key(|n| (self.level.names.is_flag(n), n.clone()));
        out
    }
}
