//! `coop_roster`'s order against the rules feature: it needs the rules
//! feature, which lives in `game-rules`, so it runs here with the leaves.

/// The roster's window nests inside the rules' `set_body` window, both
/// inside `coop-players`' spawn (which answers and re-enters it): on each
/// side of the spawn the roster is the inner one, so each puts back what
/// it found, the inner first. A plan with the two and no order between
/// them is refused; this is the order.
#[test]
fn the_window_sits_inside_the_rules_body_window() {
    let rt = runtime::Runtime::new(
        runtime::Guest::new(),
        runtime::dispatch::Dispatch::default(),
    );
    let mut r = hooks::Registry::new(hooks::Switches::defaults());
    crate::coop_probe::install_live(&rt, &mut r, std::path::Path::new("/nonexistent"))
        .unwrap()
        .unwrap();
    crate::rules::feature::install(&mut r, None, false, Default::default(), None).unwrap();
    let text = r.build(&hooks::Base).unwrap().text();
    let line = text
        .lines()
        .find(|l| l.contains(" PLAYER_SPAWN: "))
        .unwrap_or_else(|| panic!("no PLAYER_SPAWN chain:\n{text}"));
    let (before, after) = line
        .split_once(" -> original -> ")
        .unwrap_or_else(|| panic!("{line}"));
    let at = |s: &str, needle: &str| {
        s.find(needle)
            .unwrap_or_else(|| panic!("{needle:?} not in {s:?}"))
    };
    let (players, rules, roster) = (
        "coop-players:",
        "rules:rules: the spawning team's body",
        "coop-roster:",
    );
    assert!(at(before, players) < at(before, rules), "{line}");
    assert!(at(before, rules) < at(before, roster), "{line}");
    // The text shows the after chain from the outside in, as the before.
    assert!(
        at(after, "rules:rules: the player's own body again") < at(after, roster),
        "{line}"
    );
}
