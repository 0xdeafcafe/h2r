//! The words for the events and the calls of the language.

/// What starts a handler, and what its arguments are.
pub(crate) const EVENTS: [(&str, &str, &[&str]); 26] = [
    ("init", "the script starts, before the first round", &[]),
    ("round_start", "a round starts", &[]),
    ("round_end", "a round ends", &[]),
    ("tick", "the match goes on, 30 times a second", &[]),
    ("timer", "a timer runs out", &["the timer"]),
    ("kill", "a player dies", &["who died", "who did it"]),
    ("spawn", "a player spawns", &["the player"]),
    ("death", "a player dies", &["the player"]),
    ("join", "a player joins", &["the player"]),
    ("quit", "a player quits", &["the player"]),
    ("pickup", "a player picks something up", &["the player", "what it is"]),
    ("drop", "a player drops something", &["the player", "what it is"]),
    ("press", "a player presses a switch", &["the player", "the switch"]),
    ("edit", "a player uses a power they were given", &["the player", "what they changed"]),
    ("enter", "something goes into an area", &["the area", "what went in"]),
    ("leave", "something leaves an area", &["the area", "what left"]),
    ("arrive", "something that was moving gets there", &["what it is"]),
    ("damage", "something is hurt", &["what it is", "who did it", "how much"]),
    ("squad_dead", "the last of a squad dies", &["the squad"]),
    ("actor_kill", "a player kills a character", &["the player", "its class"]),
    ("actor_assist", "a player helps with a character's kill", &["who killed it", "who helped", "its class"]),
    ("bounce", "a player superbounces", &["the player", "where", "its place in the chain", "whether it was a monster"]),
    ("bounced", "a player falls out of the map in a bounce", &["the player"]),
    ("touchdown", "a player lands", &["the player", "how fast down", "how fast up"]),
    ("launch", "a player's bounce throws them", &["the player", "where", "how fast"]),
    ("grounded", "a player's run of bounces ends", &["the player"]),
];

/// A call as a sentence: `{0}` is its first argument.
pub(crate) const CALLS: [(&str, usize, &str); 36] = [
    ("announce", 2, "announce {0} for {1}"),
    ("bot_attack", 2, "send the bot {0} at {1}"),
    ("bot_follow", 2, "have the bot {0} follow {1}"),
    ("bot_free", 1, "let the bot {0} do as it likes"),
    ("bot_go", 2, "send the bot {0} to {1}"),
    ("bot_hold", 2, "have the bot {0} hold {1}"),
    ("countdown", 2, "count down for {0} from {1}"),
    ("create", 2, "make {0} at {1}"),
    ("delete", 1, "take {0} out of the match"),
    ("eject", 1, "put {0} out of the vehicle"),
    ("end_round", 1, "end the round, won by {0}"),
    ("give", 2, "give {0} the weapon {1}"),
    ("hud_fill", 2, "fill {0} to {1}"),
    ("hud_show", 2, "show {0}: {1}"),
    ("hud_style", 2, "draw {0} in style {1}"),
    ("hud_text", 2, "write on {0} the words {1}"),
    ("hud_value", 2, "put on {0} the number {1}"),
    ("mark", 2, "put the waypoint {0} over {1}"),
    ("mark_player", 3, "put the waypoint {0} over {1} for {2}"),
    ("mark_team", 3, "put the waypoint {0} over {1} for {2}"),
    ("message", 2, "tell {0} {1}"),
    ("message_all", 1, "tell everyone {0}"),
    ("message_team", 2, "tell {0} {1}"),
    ("music", 1, "play the music {0}"),
    ("objective", 2, "set the objective of {0} to {1}"),
    ("reset_objective", 1, "send {0} back to its stand"),
    ("respawn", 1, "spawn {0} again"),
    ("role_traits", 2, "give {0} the carrier's traits: {1}"),
    ("score", 2, "give {0} points: {1}"),
    ("set_lives", 2, "set the lives of {0} to {1}"),
    ("set_team", 2, "move {0} to {1}"),
    ("sound_to", 2, "play {0} to {1}"),
    ("sound_to_all", 1, "play {0} to everyone"),
    ("spawn_objective", 3, "put {0} at {1} for {2}"),
    ("take", 2, "take from {0} the weapon {1}"),
    ("unmark", 1, "take the waypoint {0} away"),
];

/// A question as a sentence.
pub(crate) const ASKS: [(&str, usize, &str); 3] = [
    ("inside", 2, "{0} is inside {1}"),
    ("is_objective", 1, "{0} is a flag, a bomb or a ball"),
    ("alive", 1, "{0} is alive"),
];

/// A step to add. Each has gaps to fill where only a person knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewKind {
    /// Points for a player.
    Score,
    /// Words on a line of the HUD.
    Hud,
    /// Whatever is picked for it.
    Call,
    Set,
    If,
    Players,
}

impl NewKind {
    /// Its text with `~` for the indent of the step, and `@` for a name no
    /// other part of the script uses.
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::Score => "score(<player>, 1)",
            Self::Hud => "hud_text(<hud_line>, \"Words\")",
            Self::Call => "<call>",
            Self::Set => "<name> = <value>",
            Self::If => "if <test> {\n~}",
            Self::Players => "for each players @ {\n~}",
        }
    }
}

/// What a gap asks for.
pub(crate) fn asks(hole: &str) -> &'static str {
    match hole {
        "<player>" => "Pick a player",
        "<hud_line>" => "Pick a line of the HUD",
        "<call>" => "Pick what it does",
        "<name>" => "Pick what to change",
        "<test>" => "Pick what to ask",
        _ => "Pick a value",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_event_of_the_language_is_said() {
        for event in rules::Event::ALL {
            assert!(EVENTS.iter().any(|(name, ..)| *name == event.name()), "{}", event.name());
        }
        assert_eq!(EVENTS.len(), rules::Event::ALL.len());
    }

    #[test]
    fn a_sentence_names_each_argument_once() {
        for (name, many, says) in CALLS.iter().chain(&ASKS) {
            for n in 0..*many {
                assert_eq!(says.matches(&format!("{{{n}}}")).count(), 1, "{name}");
            }
            assert_eq!(says.matches('{').count(), *many, "{name}");
        }
    }
}
