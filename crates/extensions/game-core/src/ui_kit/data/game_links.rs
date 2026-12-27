//! The buttons of the game's own menus that a package may send to another
//! screen, and the `links.yaml` it says so in
//! (docs/extensions/game/ui-game-buttons.md). The game names the screen in its
//! code, so each button is known by the call its press makes: the hook on
//! the request (`crate::ui_kit::game_links`) reads the caller and the loader,
//! and only a pair of [`BUTTONS`] is changed.

use super::DataError;
use super::links::{self, LinkDoc, Links, SharedLinks};

/// The call a press makes, as the stack has it at the entry of
/// `SCREEN_REQUEST`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    /// Where the request returns to.
    pub ret: u32,
    /// Where `OPEN_SCREEN` returns to, for a press that asks through it:
    /// [`Call::ret`] is the same for all of those.
    pub outer: Option<u32>,
    /// The loader of the screen it opens, which tells the rows of one list
    /// apart where they share the call.
    pub loader: u32,
}

/// A button of the game's.
#[derive(Clone, Copy, Debug)]
pub struct Button {
    /// The screen it is on, `game:6`.
    pub screen: &'static str,
    /// Its row there, `row.2`, and after a colon the case where one row
    /// opens several screens.
    pub id: &'static str,
    /// What it says. Ours: the game's own text is on the disc.
    pub text: &'static str,
    /// The screen the game opens.
    pub opens: &'static str,
    /// The call, or why the button can't be sent anywhere else.
    pub call: Result<Call, &'static str>,
}

/// Where the opener most menus use returns to from its request.
pub const OPEN_SCREEN_RET: u32 = 0x0014_9f3f;

const fn asks(ret: u32, loader: u32) -> Result<Call, &'static str> {
    Ok(Call { ret, outer: None, loader })
}

const PARTY: &str = "The press makes a party, and the party opens the lobby once it is there: no press asks for that screen";

const fn button(
    screen: &'static str,
    id: &'static str,
    text: &'static str,
    opens: &'static str,
    call: Result<Call, &'static str>,
) -> Button {
    Button { screen, id, text, opens, call }
}

/// The buttons that were read: the main menu's, Settings' and the Xbox Live
/// menu's.
pub const BUTTONS: [Button; 11] = [
    button(
        "game:6",
        "row.0",
        "Campaign",
        "game:218",
        Err("Our campaign home is opened by this press already: send the link that goes there"),
    ),
    button("game:6", "row.1", "Xbox Live", "game:30", asks(0x0023_091d, 0x0025_245a)),
    button(
        "game:6",
        "row.1:account-asked",
        "Xbox Live, account asked for",
        "game:20",
        Err("The press picks the account for this screen first, and the menu waits for the answer"),
    ),
    button("game:6", "row.2", "Split screen", "game:30", asks(0x0023_0a5b, 0x0025_240c)),
    button("game:6", "row.3", "System link", "game:30", asks(0x0023_0ae1, 0x0025_2433)),
    button("game:6", "row.4", "Settings", "game:19", asks(0x0023_0b2a, SETTINGS)),
    // One call for both rows: the loader tells them apart.
    button("game:19", "row.0", "Player profiles", "game:193", asks(0x002b_1dfc, PROFILES)),
    button("game:19", "row.1", "Game variants", "game:60", asks(0x002b_1dfc, VARIANTS)),
    button("game:186", "row.0", "Quickmatch", "game:14", Err(PARTY)),
    button(
        "game:186",
        "row.1",
        "OptiMatch",
        "game:219",
        Ok(Call { ret: OPEN_SCREEN_RET, outer: Some(0x0023_1043), loader: 0x0023_0c8d }),
    ),
    button("game:186", "row.2", "Custom game", "game:14", Err(PARTY)),
];

const SETTINGS: u32 = 0x0023_0691;
const PROFILES: u32 = 0x002b_19dc;
const VARIANTS: u32 = 0x002b_1b01;

/// The game's own screens a button may be sent to, by their loaders: those
/// that read nothing the press before them left.
pub const SCREENS: [(&str, u32); 3] = [("game:19", SETTINGS), ("game:193", PROFILES), ("game:60", VARIANTS)];

/// Where a button is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    /// A screen of ours, by its name.
    Ours(&'static str),
    /// A screen of the game's, by its number and its loader.
    Game(&'static str, u32),
}

impl Goal {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ours(name) | Self::Game(name, _) => name,
        }
    }
}

/// The button `id` of `screen`, when it is one that was read.
pub fn find(screen: &str, id: &str) -> Option<&'static Button> {
    BUTTONS.iter().find(|b| b.screen == screen && b.id == id)
}

/// Where `to` is for the button `id` of `screen`, or why it can't go there.
pub fn takes(screen: &str, id: &str, to: &str) -> Result<Goal, String> {
    let button = find(screen, id).ok_or_else(|| format!("{id} of {screen} is not a button a package can send elsewhere"))?;
    button.call.map_err(str::to_owned)?;
    if to == screen {
        return Err(format!("the button is on {to}"));
    }
    if let Some(&(name, loader)) = SCREENS.iter().find(|(name, _)| *name == to) {
        return Ok(Goal::Game(name, loader));
    }
    if to.starts_with("game:") {
        return Err(format!("{to} is set up by the press that opens it: of the game's own, a button can go to Settings, Player profiles and Game variants"));
    }
    links::takes(screen, id, to).map(Goal::Ours)
}

/// Whether `screen` opens on the main menu with no press before it, or why
/// not.
pub fn opens_alone(screen: &str) -> Result<(), String> {
    if SCREENS.iter().any(|(name, _)| *name == screen) {
        return Ok(());
    }
    if screen.starts_with("game:") {
        return Err(format!(
            "{screen} is set up by the press that opens it: of the game's own, Settings, Player profiles and Game variants open without one"
        ));
    }
    match links::MENUS.iter().find(|g| g.name == screen) {
        Some(goal) if goal.needs.is_empty() => Ok(()),
        Some(goal) => Err(format!("{screen} needs {}", goal.needs)),
        None => Err(format!("nothing opens {screen} from the main menu")),
    }
}

/// The entry of `links.yaml` that sends `button` to `to`.
pub fn entry(button: &Button, to: &str) -> LinkDoc {
    LinkDoc { text: button.text.to_owned(), open: to.to_owned(), ..LinkDoc::default() }
}

/// What is wrong with the `links` of `screen`: where, and what.
pub fn wrong(screen: &str, links: &Links) -> Option<(String, String)> {
    for (id, link) in links {
        if link.press.is_some() || !link.when.is_empty() {
            return Some((id.clone(), "a button of the game's has a text and an open, and no more".into()));
        }
        if let Err(why) = takes(screen, id, &link.open) {
            return Some((format!("{id}.open"), why));
        }
    }
    None
}

/// The name of a package's file.
pub const FILE: &str = "links.yaml";

/// Reads a package's `links.yaml`.
pub fn parse(text: &str) -> Result<SharedLinks, DataError> {
    if text.lines().all(|l| l.trim().is_empty() || l.trim_start().starts_with('#')) {
        return Ok(SharedLinks::new());
    }
    let all: SharedLinks = serde_yaml_ng::from_str(text).map_err(|e| DataError::new(FILE, "", e.to_string()))?;
    for (screen, links) in &all {
        if let Some((at, what)) = wrong(screen, links) {
            return Err(DataError::new(FILE, &format!("{screen}.{at}"), what));
        }
    }
    Ok(all)
}

const ABOUT: &str = "\
# Where buttons of the game's own menus go while this package is on, by the
# screen they are on and their row there. A button that is not here goes where
# the game sends it (docs/extensions/game/ui-game-buttons.md).
";

/// A package's `links.yaml` as text, or nothing when it sends no button.
pub fn to_yaml(all: &SharedLinks) -> String {
    if all.values().all(Links::is_empty) { String::new() } else { links::written(ABOUT, all) }
}

/// A package's links by the name Studio keeps them under beside our
/// screens' files, as [`links::SHARED`] is for ours. No screen has it.
pub const SENT: &str = "game-links";

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// Rows that share a call must differ in the loader, or a press of one
    /// would be taken for the other.
    #[test]
    fn no_two_buttons_make_the_same_call() {
        let calls: Vec<Call> = BUTTONS.iter().filter_map(|b| b.call.ok()).collect();
        assert_eq!(calls.len(), 7);
        let told: BTreeSet<(u32, Option<u32>, u32)> = calls.iter().map(|c| (c.ret, c.outer, c.loader)).collect();
        assert_eq!(told.len(), calls.len());
        let shared: Vec<&Button> = BUTTONS.iter().filter(|b| b.call.is_ok_and(|c| c.ret == 0x002b_1dfc)).collect();
        assert_eq!(shared.len(), 2, "Settings' two rows are one call");
    }

    /// `OPEN_SCREEN` hides who called it: a button behind it names the call
    /// before.
    #[test]
    fn a_hidden_caller_is_named_by_the_call_before_it() {
        for b in &BUTTONS {
            let Ok(call) = b.call else { continue };
            assert_eq!(call.ret == OPEN_SCREEN_RET, call.outer.is_some(), "{} {}", b.screen, b.id);
        }
    }

    #[test]
    fn a_button_that_cannot_be_told_or_does_more_says_why() {
        let shut: Vec<String> = BUTTONS.iter().filter(|b| b.call.is_err()).map(|b| format!("{} {}", b.screen, b.id)).collect();
        assert_eq!(shut, ["game:6 row.0", "game:6 row.1:account-asked", "game:186 row.0", "game:186 row.2"]);
        assert_eq!(takes("game:186", "row.0", "video").unwrap_err(), PARTY);
        assert!(takes("game:6", "row.0", "video").unwrap_err().contains("campaign home"));
        assert!(takes("game:12", "row.0", "video").unwrap_err().contains("not a button"));
    }

    #[test]
    fn a_button_goes_only_to_a_screen_that_needs_nothing_from_it() {
        assert_eq!(takes("game:6", "row.2", "video"), Ok(Goal::Ours("video")));
        assert_eq!(takes("game:6", "row.2", "game:19"), Ok(Goal::Game("game:19", SETTINGS)));
        assert_eq!(takes("game:19", "row.0", "game:19").unwrap_err(), "the button is on game:19");
        assert!(takes("game:6", "row.2", "game:30").unwrap_err().contains("set up by the press"));
        assert!(takes("game:6", "row.2", "campaigns").unwrap_err().contains("the saved games"));
        assert!(takes("game:6", "row.2", "nowhere").is_err());
    }

    #[test]
    fn a_screen_that_needs_a_press_does_not_open_alone() {
        for name in ["video", "firefight", "game:19", "game:60"] {
            assert_eq!(opens_alone(name), Ok(()), "{name}");
        }
        assert!(opens_alone("game:30").unwrap_err().contains("the press that opens it"));
        assert!(opens_alone("campaigns").unwrap_err().contains("the saved games"));
        assert!(opens_alone("forge.tools").unwrap_err().contains("from the main menu"));
    }

    #[test]
    fn the_file_is_written_as_it_is_read() {
        let mut all = SharedLinks::new();
        all.entry("game:6".into()).or_default().insert("row.2".into(), entry(find("game:6", "row.2").unwrap(), "video"));
        let text = to_yaml(&all);
        assert!(text.ends_with("\n\"game:6\":\n  row.2: { text: \"Split screen\", open: video }\n"), "{text}");
        assert_eq!(parse(&text).unwrap(), all);
        assert_eq!(parse("").unwrap(), SharedLinks::new());
        assert_eq!(parse(ABOUT).unwrap(), SharedLinks::new());
        assert_eq!(to_yaml(&SharedLinks::new()), "");
    }

    #[test]
    fn a_wrong_link_is_named_with_its_place() {
        let e = parse("\"game:186\":\n  row.0: { text: \"Quickmatch\", open: video }\n").unwrap_err();
        assert_eq!((e.at.as_str(), e.what.as_str()), ("game:186.row.0.open", PARTY));
        let e = parse("\"game:6\":\n  row.2: { press: X, text: \"Split screen\", open: video }\n").unwrap_err();
        assert_eq!(e.at, "game:6.row.2");
    }
}
