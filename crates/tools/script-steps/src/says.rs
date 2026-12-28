//! What a call does, in a few words, for a list of the places a name is used.

/// The calls a level's scripts are mostly made of, as a person would say them.
const DOES: &[(&str, &str)] = &[
    ("ai_allegiance", "Makes two teams friends"),
    ("ai_disposable", "Lets the game take the bodies away"),
    ("ai_kill", "Kills them"),
    ("ai_living_count", "How many are alive"),
    ("ai_magically_see", "Makes one see another"),
    ("ai_migrate", "Moves them into another squad"),
    ("ai_place", "Places a squad"),
    ("ai_play_line", "Makes one say a line"),
    ("ai_set_orders", "Gives a squad new orders"),
    ("ai_spawn_count", "How many have been placed"),
    ("ai_strength", "How much of a squad is left"),
    ("ai_vehicle_enter", "Sends one into a seat"),
    ("ai_vehicle_enter_immediate", "Puts one in a seat at once"),
    ("ai_vehicle_get", "The vehicle one is in"),
    ("cs_run_command_script", "Gives a squad a command script"),
    ("game_save", "Saves a checkpoint when it is safe"),
    ("object_cannot_die", "Keeps a thing alive"),
    ("object_create", "Puts an object in the level"),
    ("object_create_anew", "Puts an object in the level afresh"),
    ("object_destroy", "Takes an object out of the level"),
    ("object_teleport", "Moves an object to a flag at once"),
    ("set", "Changes a global"),
    ("sleep", "Waits for a time"),
    ("sleep_forever", "Stops a script for good"),
    ("sleep_until", "Waits until something is true"),
    ("volume_test_object", "Whether a thing is in a volume"),
    ("volume_test_objects", "Whether any of them is in a volume"),
    ("wake", "Starts a script"),
];

/// What the call `name` does, when it is one of the usual ones.
pub fn does(name: &str) -> Option<&'static str> {
    DOES.binary_search_by_key(&name, |(n, _)| n).ok().map(|n| DOES[n].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_call_of_the_list_is_found_in_it() {
        assert!(DOES.iter().all(|(name, says)| does(name) == Some(says)), "the list is in order");
        assert_eq!(does("unheard_of"), None);
    }
}
