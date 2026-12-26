//! What a script leaves behind when it is stopped part way, and which of its
//! calls change the world.

/// The words of a call: `(name argument ...)`, a quoted one with its quotes.
/// None when it isn't one plain call.
fn words(call: &str) -> Option<Vec<&str>> {
    let inner = call.trim().strip_prefix('(')?.strip_suffix(')')?;
    let mut words = Vec::new();
    let mut rest = inner.trim_start();
    while !rest.is_empty() {
        let end = if rest.starts_with('"') {
            let mut escaped = false;
            let close = rest.char_indices().skip(1).find(|(_, c)| {
                let closes = *c == '"' && !escaped;
                escaped = *c == '\\' && !escaped;
                closes
            });
            close?.0 + 1
        } else {
            rest.find(char::is_whitespace).unwrap_or(rest.len())
        };
        let (word, after) = rest.split_at(end);
        if !word.starts_with('"') && word.contains(['(', ')', '"']) {
            return None;
        }
        words.push(word);
        rest = after.trim_start();
    }
    Some(words)
}

/// The calls that put back what `calls` may leave on when the script stops
/// part way: the fade, the lens, the focus, sounds, and what bodies were
/// told to do. Each is safe when there is nothing to put back.
pub(crate) fn undoing<'a>(calls: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut undo: Vec<String> = Vec::new();
    for call in calls {
        let Some(words) = words(call) else { continue };
        let call = match words[..] {
            ["fade_out", r, g, b, _] => format!("(fade_in {r} {g} {b} 0)"),
            ["camera_set_field_of_view", ..] => {
                format!("(camera_set_field_of_view {} 0)", crate::compile::FOV)
            }
            ["cinematic_screen_effect_start", _] => "(cinematic_screen_effect_stop)".to_owned(),
            ["sound_impulse_start", sound, ..] => format!("(sound_impulse_stop {sound})"),
            ["sound_looping_start", sound, ..] => format!("(sound_looping_stop {sound})"),
            [
                "custom_animation"
                | "custom_animation_loop"
                | "custom_animation_relative"
                | "custom_animation_relative_loop"
                | "unit_custom_animation_at_frame",
                who,
                ..,
            ] => format!("(unit_stop_custom_animation {who})"),
            ["recording_play", who, _] => format!("(recording_kill {who})"),
            ["unit_set_emotional_state", who, expression, ..] => {
                format!("(unit_set_emotional_state {who} {expression} 0 0)")
            }
            _ => continue,
        };
        if !undo.contains(&call) {
            undo.push(call);
        }
    }
    undo
}

/// Whether a call changes only what is seen and heard: the camera, the lens,
/// fades, titles, sounds, effects and the sun.
pub(crate) fn only_shows(call: &str) -> bool {
    const SHOWS: [&str; 7] = [
        "camera_",
        "cinematic_",
        "fade_",
        "sound_",
        "effect_",
        "time_of_day_",
        "sun_",
    ];
    // This one is a weapon in the world.
    const WEAPON: &str = "cinematic_clone_players_weapon";
    words(call)
        .and_then(|w| w.first().copied())
        .is_some_and(|name| name != WEAPON && SHOWS.iter().any(|s| name.starts_with(s)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_is_read_with_its_quotes() {
        assert_eq!(
            words(r#"(custom_animation chief "a\\b c" "say \"hi\"" true)"#).unwrap(),
            [
                "custom_animation",
                "chief",
                r#""a\\b c""#,
                r#""say \"hi\"""#,
                "true"
            ]
        );
        assert_eq!(words("(cinematic_stop)").unwrap(), ["cinematic_stop"]);
        for bad in ["(if (a) (b))", "print", r#"(print "open)"#] {
            assert_eq!(words(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_stopped_script_is_put_back_once() {
        let calls = [
            "(camera_set wide 0)",
            "(fade_out 1 0.5 0 15)",
            r#"(sound_looping_start "wind" none 1)"#,
            r#"(sound_looping_start "wind" none 1)"#,
            r#"(custom_animation chief "g" "walk" false)"#,
            "(cinematic_screen_effect_start true)",
        ];
        assert_eq!(
            undoing(calls.into_iter()),
            [
                "(fade_in 1 0.5 0 0)",
                r#"(sound_looping_stop "wind")"#,
                "(unit_stop_custom_animation chief)",
                "(cinematic_screen_effect_stop)",
            ]
        );
    }

    #[test]
    fn a_picture_and_a_change_to_the_world_are_told_apart() {
        for call in [
            "(camera_set wide 0)",
            "(fade_in 0 0 0 30)",
            r#"(effect_new "dust" mark)"#,
            "(time_of_day_set 12)",
        ] {
            assert!(only_shows(call), "{call}");
        }
        for call in [
            "(object_create chief)",
            "(cinematic_clone_players_weapon a b c)",
            "(if (a) (camera_control true))",
        ] {
            assert!(!only_shows(call), "{call}");
        }
    }
}
