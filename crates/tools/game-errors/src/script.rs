//! A script the game stopped, from what `hs.faults` answers.

use crate::{At, Kind, Level, Said, Subject};

/// One entry of `hs.faults`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stop {
    /// The script whose thread it was. None for a global's first value.
    pub script: Option<String>,
    /// The function it was in, by name.
    pub function: Option<String>,
    pub at: Option<At>,
    /// The game's own words.
    pub error: String,
}

/// What `stop` says, in plain words.
pub fn stopped(stop: Stop) -> Said {
    let name = stop.function.as_deref();
    let said = why(&stop.error, name);
    let sentence = match (&stop.script, &stop.at) {
        (Some(_), Some(at)) => format!("It stopped at line {}: {said}", at.line),
        (Some(_), None) => format!("It stopped: {said}"),
        (None, _) => format!("A global could not be worked out: {said}"),
    };
    let subject = match stop.script {
        Some(script) => Subject::Script(script),
        None => Subject::Level,
    };
    let said = if subject == Subject::Level { sentence.clone() } else { format!("stopped: {said}") };
    Said { level: Level::Error, kind: Kind::Script, subject, said, sentence, field: None, at: stop.at, raw: stop.error }
}

/// Why, from the words of `hs::vm::VmError`.
fn why(error: &str, function: Option<&str>) -> String {
    let of = function.unwrap_or("a function");
    if let Some(rest) = error.strip_prefix("builtin ").or_else(|| error.strip_prefix("custom builtin ")) {
        if let Some(nth) = rest.split_once(": argument ").and_then(|(_, r)| r.split(' ').next()?.parse::<usize>().ok()) {
            return format!("{of} was not given a {} value it can use", ordinal(nth + 1));
        }
        if rest.ends_with("has a null evaluator") || rest.ends_with("is not native") || rest.ends_with(": unimplemented") {
            return format!("this game cannot run {of}");
        }
        return match rest.split_once(": ") {
            Some((_, why)) => format!("{of} did not work: {why}"),
            None => format!("{of} did not work"),
        };
    }
    if error.starts_with("no cast from type") {
        return "a value is of the wrong kind for where it is used".to_owned();
    }
    if error.starts_with("begin_random with") {
        return "begin_random has more than 32 things to pick from".to_owned();
    }
    match error {
        "thread exceeded the step limit" => "it ran too long without a wait".to_owned(),
        "thread stack exceeds its byte limit" => "too many calls are inside one another".to_owned(),
        "thread pool is full" => "too many scripts run at once".to_owned(),
        "sleep_forever script argument is not an atom" => "sleep_forever needs the name of a script".to_owned(),
        "a global initializer slept" => "a global's first value cannot wait".to_owned(),
        _ => match error.strip_prefix("bad node: ") {
            Some(why) => format!("its code does not read ({why})"),
            None => error.to_owned(),
        },
    }
}

fn ordinal(n: usize) -> String {
    match n {
        1 => "first".to_owned(),
        2 => "second".to_owned(),
        3 => "third".to_owned(),
        4 => "fourth".to_owned(),
        5 => "fifth".to_owned(),
        6 => "sixth".to_owned(),
        n => format!("{n}th"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop(error: &str) -> Stop {
        Stop {
            script: Some("lift_start".into()),
            function: Some("object_teleport".into()),
            at: Some(At { within: "lift_start".into(), token: 9, line: 7 }),
            error: error.into(),
        }
    }

    #[test]
    fn a_stopped_script_says_its_line_and_why() {
        let said = stopped(stop("builtin 27: argument 0 missing or mistyped"));
        assert_eq!(said.said, "stopped: object_teleport was not given a first value it can use");
        assert_eq!(said.sentence, "It stopped at line 7: object_teleport was not given a first value it can use");
        assert_eq!((said.subject, said.level), (Subject::Script("lift_start".into()), Level::Error));
        assert_eq!(said.at.unwrap().line, 7);
        assert_eq!(said.raw, "builtin 27: argument 0 missing or mistyped");
    }

    #[test]
    fn every_way_the_game_stops_a_script_is_in_plain_words() {
        for (error, words) in [
            ("custom builtin 4 is not native", "this game cannot run object_teleport"),
            ("builtin 4 has a null evaluator", "this game cannot run object_teleport"),
            ("builtin 4: unimplemented", "this game cannot run object_teleport"),
            ("no cast from type 5 to 9", "a value is of the wrong kind for where it is used"),
            ("thread exceeded the step limit", "it ran too long without a wait"),
            ("thread pool is full", "too many scripts run at once"),
            ("begin_random with 40 branches overruns its bitmap", "begin_random has more than 32 things to pick from"),
        ] {
            assert_eq!(stopped(stop(error)).said, format!("stopped: {words}"), "{error}");
        }
    }

    #[test]
    fn what_has_no_words_of_ours_keeps_the_games() {
        assert_eq!(stopped(stop("global index 0x0100 out of range")).said, "stopped: global index 0x0100 out of range");
        let bare = Stop { function: None, at: None, ..stop("builtin 3: the unit is gone") };
        assert_eq!(stopped(bare).sentence, "It stopped: a function did not work: the unit is gone");
    }

    #[test]
    fn a_global_with_no_value_is_about_the_level() {
        let said = stopped(Stop { script: None, at: None, ..stop("a global initializer slept") });
        assert_eq!(said.subject, Subject::Level);
        assert_eq!(said.said, "A global could not be worked out: a global's first value cannot wait");
    }
}
