//! A cutscene's script calls in words, for the Cinematics inspector's
//! script events (docs/apps/studio/cinematics.md, "The document"): the
//! verb first, then what it acts on, so a row reads as a sentence
//! (`Fade out to black over 0.50 s`) and the raw call stays its tooltip.
//! A call this does not know reads as its name with spaces.

use hs::cinematic::TICKS_PER_SECOND;

/// `ticks` as seconds: `0.50 s`.
fn secs(ticks: u32) -> String {
    format!("{:.2} s", ticks as f32 / TICKS_PER_SECOND as f32)
}

/// A tag path's leaf: `sound\dialog\intro\line_one` is `line_one`.
fn leaf(path: &str) -> &str {
    let p = path.trim().trim_matches('"');
    p.rsplit(['\\', '/']).next().unwrap_or(p)
}

/// An argument with its outer parentheses and quotes off, its spaces
/// made single: a condition `(player_action_test_reset)` reads as
/// `player_action_test_reset`.
fn bare(arg: &str) -> String {
    let t = arg.trim();
    let t = t.strip_prefix('(').and_then(|s| s.strip_suffix(')')).unwrap_or(t);
    t.trim_matches('"').split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A fade's colour from its red, green and blue arguments.
fn colour(args: &[String]) -> String {
    let v: Vec<f32> = args.iter().take(3).filter_map(|a| a.trim().parse().ok()).collect();
    match v.as_slice() {
        [r, g, b] if *r == 0.0 && *g == 0.0 && *b == 0.0 => "black".into(),
        [r, g, b] if *r >= 1.0 && *g >= 1.0 && *b >= 1.0 => "white".into(),
        [r, g, b] => format!("colour {r} {g} {b}"),
        _ => "colour".into(),
    }
}

/// Whether an argument reads as true.
fn yes(arg: Option<&String>) -> bool {
    arg.is_some_and(|a| matches!(a.trim(), "true" | "1" | "on"))
}

/// The call's name as words: `object_create_anew` is `Object create anew`.
fn plain(call: &str) -> String {
    let words = call.replace('_', " ");
    let mut chars = words.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Script call `call` with `args` (each argument's source text) in words;
/// `ticks` is how long its effect takes when the script or the map says.
pub fn call_words(call: &str, args: &[String], ticks: Option<u32>) -> String {
    let a = |i: usize| args.get(i).map(|s| bare(s)).unwrap_or_default();
    let over = |t: Option<u32>| t.filter(|&t| t > 0).map_or_else(String::new, |t| format!(" over {}", secs(t)));
    let name = call.to_ascii_lowercase();
    match name.as_str() {
        "cinematic_start" => "Start the cutscene".into(),
        "cinematic_stop" => "End the cutscene".into(),
        "camera_control" => {
            if yes(args.first()) { "Take the camera".into() } else { "Give the camera back".into() }
        }
        "cinematic_show_letterbox" | "cinematic_show_letterbox_immediate" => {
            if yes(args.first()) { "Show the letterbox".into() } else { "Hide the letterbox".into() }
        }
        "fade_out" => format!("Fade out to {}{}", colour(args), over(ticks)),
        "fade_in" => format!("Fade in from {}{}", colour(args), over(ticks)),
        "sleep" => match ticks.or_else(|| args.first().and_then(|s| s.trim().parse().ok())) {
            Some(t) => format!("Wait {}", secs(t)),
            None => format!("Wait {}", a(0)),
        },
        "sleep_until" => format!("Wait until {}", a(0)),
        "sleep_forever" => "Wait forever".into(),
        "camera_set" => match ticks.filter(|&t| t > 0) {
            Some(t) => format!("Move the camera to {} over {}", a(0), secs(t)),
            None => format!("Cut to {}", a(0)),
        },
        "camera_set_relative" => format!("Cut to {} from {}", a(0), a(2)),
        "camera_set_animation" | "camera_set_animation_relative" => {
            format!("Play camera animation {}", leaf(&a(1).if_empty(&a(0))))
        }
        "camera_set_field_of_view" => format!("Field of view {}{}", a(0), over(ticks)),
        "object_create" | "object_create_anew" => format!("Create {}", a(0)),
        "object_destroy" => format!("Remove {}", a(0)),
        "object_teleport" => format!("Teleport {} to {}", a(0), a(1)),
        "object_hide" => {
            if yes(args.get(1)) { format!("Hide {}", a(0)) } else { format!("Show {}", a(0)) }
        }
        "recording_play" | "recording_play_and_delete" | "recording_play_and_hover" => {
            format!("{} plays recording {}", a(0), a(1))
        }
        "custom_animation" | "custom_animation_loop" | "unit_custom_animation_at_frame" | "scenery_animation_start" => {
            format!("{} plays animation {}", a(0), leaf(&a(2).if_empty(&a(1))))
        }
        "sound_impulse_start" | "sound_impulse_start_effect" => format!("Play sound {}", leaf(&a(0))),
        "sound_looping_start" => format!("Start looping sound {}", leaf(&a(0))),
        "sound_looping_stop" => format!("Stop looping sound {}", leaf(&a(0))),
        "ai_play_line" | "ai_play_line_at_player" | "ai_play_line_on_object" => format!("{} says {}", a(0), a(1)),
        "cinematic_set_title" => format!("Show title {}", a(0)),
        "print" => format!("Print \u{201c}{}\u{201d}", a(0)),
        "player_enable_input" => {
            if yes(args.first()) { "Give the player control".into() } else { "Take the player's control".into() }
        }
        "game_save" | "game_save_immediate" => "Save a checkpoint".into(),
        "map_reset" => "Reset the map".into(),
        _ => {
            let rest: Vec<String> = args.iter().map(|s| bare(s)).filter(|s| !s.is_empty()).collect();
            let head = plain(call);
            let tail = if rest.is_empty() { String::new() } else { format!(" {}", rest.join(" ")) };
            format!("{head}{tail}{}", over(ticks))
        }
    }
}

trait IfEmpty {
    fn if_empty(self, other: &str) -> String;
}

impl IfEmpty for String {
    fn if_empty(self, other: &str) -> String {
        if self.is_empty() { other.to_owned() } else { self }
    }
}

/// What a game error asks of the author next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextStep {
    /// Land the playhead again: the game did not take the seek.
    SeekAgain,
    /// Stop the scene again: the game was not put back.
    StopAgain,
    /// Nothing to retry: read it and clear it.
    Dismiss,
}

impl NextStep {
    pub fn label(self) -> &'static str {
        match self {
            NextStep::SeekAgain => "Seek again",
            NextStep::StopAgain => "Stop again",
            NextStep::Dismiss => "Dismiss",
        }
    }
}

/// What the game's error `text` is about, as a band's title, and the step
/// that answers it.
pub fn game_problem(text: &str) -> (&'static str, NextStep) {
    let t = text.to_ascii_lowercase();
    if t.contains("put back") || t.contains("not stopped") || t.contains("stop again") {
        ("The game was not stopped", NextStep::StopAgain)
    } else if t.contains("could not save its state") {
        ("The game could not save its state for the seek", NextStep::SeekAgain)
    } else if t.contains("stayed held") {
        ("The game stayed held: the cutscene does not run", NextStep::Dismiss)
    } else if t.contains("seek") || t.contains("try again") || t.contains("start before") {
        ("The game could not follow the playhead", NextStep::SeekAgain)
    } else {
        ("The game did not do it", NextStep::Dismiss)
    }
}

/// A script string as the map holds it: the decompiled source writes a
/// backslash as `\\` and a quote as `\"` (`hs::source`'s escapes), so a
/// tag path read from it shows each backslash twice until this.
pub fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.clone().next() {
                Some(n @ ('\\' | '"')) => {
                    out.push(n);
                    chars.next();
                }
                _ => out.push(c),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// A tag path's last part: `objects\characters\miranda\08_intra3\08_intra3`
/// is `08_intra3`.
pub fn tag_leaf(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// A cue's source as a short name: an animation's `graph animation` is the
/// graph's last part and the animation (`08_intra3 miranda_03`), anything
/// else its last part. The full path is the tooltip's.
pub fn short_source(source: &str) -> String {
    let source = source.trim();
    match source.rsplit_once(' ') {
        Some((graph, animation)) if graph.contains(['\\', '/']) => format!("{} {animation}", tag_leaf(graph.trim())),
        _ => tag_leaf(source).to_owned(),
    }
}

/// The game's own text as a sentence: its first letter a capital.
pub fn sentence(text: &str) -> String {
    let t = text.trim();
    let mut chars = t.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    /// The calls of the capture's `end_segment` read as sentences, verb
    /// first, never as raw script.
    #[test]
    fn script_calls_read_as_words() {
        assert_eq!(call_words("camera_control", &args(&["true"]), None), "Take the camera");
        assert_eq!(call_words("camera_control", &args(&["false"]), None), "Give the camera back");
        assert_eq!(call_words("cinematic_start", &[], None), "Start the cutscene");
        assert_eq!(call_words("fade_out", &args(&["0", "0", "0", "15"]), Some(15)), "Fade out to black over 0.50 s");
        assert_eq!(call_words("fade_in", &args(&["1", "1", "1", "30"]), Some(30)), "Fade in from white over 1.00 s");
        assert_eq!(
            call_words("sleep_until", &args(&["(player_action_test_reset)"]), None),
            "Wait until player_action_test_reset"
        );
        assert_eq!(call_words("sleep", &args(&["60"]), None), "Wait 2.00 s");
        assert_eq!(call_words("camera_set", &args(&["cam_a", "0"]), Some(0)), "Cut to cam_a");
        assert_eq!(call_words("camera_set", &args(&["cam_b", "60"]), Some(60)), "Move the camera to cam_b over 2.00 s");
        assert_eq!(call_words("object_teleport", &args(&["chief", "flag_one"]), None), "Teleport chief to flag_one");
        assert_eq!(call_words("recording_play", &args(&["chief", "chief_walk"]), None), "chief plays recording chief_walk");
        assert_eq!(
            call_words("sound_impulse_start", &args(&["sound\\dialog\\intro\\line_one", "chief", "1"]), None),
            "Play sound line_one"
        );
        assert_eq!(call_words("ai_play_line", &args(&["elite", "intro_line"]), None), "elite says intro_line");
        assert_eq!(call_words("print", &args(&["\"hello there\""]), None), "Print \u{201c}hello there\u{201d}");
        assert_eq!(call_words("map_reset", &[], None), "Reset the map");
        // Unknown calls: the name in words, then the arguments.
        assert_eq!(call_words("object_set_scale", &args(&["chief", "2", "30"]), None), "Object set scale chief 2 30");
        assert_eq!(call_words("weird_fade", &[], Some(15)), "Weird fade over 0.50 s");
        assert!(!call_words("fade_out", &args(&["0", "0", "0", "15"]), Some(15)).contains('('));
    }

    /// A game error names what went wrong and offers the step that answers
    /// it, never just the red text.
    #[test]
    fn a_game_error_offers_its_next_step() {
        let seek = "the game could not take the start before the seek (nothing was changed, try again): timeout";
        assert_eq!(game_problem(seek).1, NextStep::SeekAgain);
        assert_eq!(game_problem("the game was not put back (Stop again to retry): gone").1, NextStep::StopAgain);
        assert_eq!(game_problem("not stopped: no game").1, NextStep::StopAgain);
        assert_eq!(game_problem("no unit named grunt").1, NextStep::Dismiss);
        assert_eq!(NextStep::SeekAgain.label(), "Seek again");
        assert_eq!(sentence("  the game said no"), "The game said no");
        assert_eq!(sentence(""), "");
        let start = super::super::seek::start_failed("busy at each of the 300 points");
        assert_eq!(game_problem(&start), ("The game could not save its state for the seek", NextStep::SeekAgain));
        assert!(start.contains("nothing was changed") && start.contains("Seek again"), "{start}");
        let held = "intro not played: the cutscene was sent, but the game stayed held, so it does not run (Stop the scene and Play in game again): gone";
        assert_eq!(game_problem(held).1, NextStep::Dismiss);
    }

    /// The decompiled source doubles each backslash; the page shows the
    /// path as the map holds it, and its last part where room is short.
    #[test]
    fn script_strings_show_single_backslashes_and_short_names() {
        assert_eq!(unescape(r"objects\\characters\\miranda\\08_intra3"), r"objects\characters\miranda\08_intra3");
        assert_eq!(unescape(r#"say \"hi\" \n"#), r#"say "hi" \n"#);
        assert_eq!(unescape(r"one\two"), r"one\two");
        assert_eq!(tag_leaf(r"objects\characters\miranda\08_intra3"), "08_intra3");
        assert_eq!(
            short_source(r"objects\characters\miranda\08_intra3\08_intra3 miranda_03"),
            "08_intra3 miranda_03"
        );
        assert_eq!(short_source(r"sound\dialog\intro\line_one"), "line_one");
        assert_eq!(short_source("chief_walk"), "chief_walk");
    }
}
