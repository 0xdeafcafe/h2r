//! The `content/sky` package's sky-light items in force
//! (`level_light::sky_light_package`), read at the checkout the game mounted.
pub use level_light::sky_light_package::*;

/// Puts the item of map `map` at map load `generation` in force, once per
/// load (`level_light::sky_light_package::ensure_for_level` over the checkout's
/// package).
pub fn ensure(mem: &dyn guest_layout::memory::GuestMemory, map: &str, generation: u64) {
    #[cfg(feature = "gpu")]
    let package = game_core::native_map::checkout_path(DIR);
    #[cfg(not(feature = "gpu"))]
    let package = std::path::PathBuf::from(DIR);
    let level = Level { game: game_of(map).map(str::to_owned), bound: true };
    ensure_for_level(map, generation, package, || {
        let enabled = game_core::variant_ext::in_game(&game_core::layout_glue::ReadGm(mem)).day_night();
        let private = game_core::editor_bots::requested().is_some_and(|request| request.count == 0);
        match_clock(map, private, enabled)
    }, &level);
}

// A typical expedition should reach dusk and night without spending
// the opening fight in darkness. Use the same clock through every join.
fn match_clock(map: &str, private: bool, enabled: bool) -> MatchClock {
    if private && enabled && agent::hot::region::is_incursion(Some(map)) {
        MatchClock::Fallback { start_hour: 14.0, period_minutes: 12.0 }
    } else {
        enabled.into()
    }
}

#[test]
fn expedition_clock_requires_the_private_map_and_an_enabled_variant() {
    assert_eq!(match_clock("incursion", true, false), MatchClock::Map);
    assert_eq!(match_clock("incursion", false, true), MatchClock::Animate);
    assert_eq!(match_clock("coagulation", true, true), MatchClock::Animate);
    assert_eq!(
        match_clock(r"maps\Incursion.map", true, true),
        MatchClock::Fallback { start_hour: 14.0, period_minutes: 12.0 }
    );
}

/// The game the loaded level `map` is of, as a sky preset routes it
/// (`content::package::SKY_GAMES`): the movement and health model of the
/// sandbox its image was built for (`game_core::sandbox::loaded`); a level
/// served from its own file is the host's (`None` with no game registered).
pub fn game_of(map: &str) -> Option<&'static str> {
    game_core::sandbox::game_word(map)
}
