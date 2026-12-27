//! Where a screen's buttons go, as its file says it
//! (docs/extensions/game/ui-screens.md, "Links"): the `links:` of
//! `content/ui/screens/<name>.yaml`, and `content/ui/links.yaml` for the
//! buttons of the game's own screens and of ours that have no file. Rust
//! names a button by a typed [`crate::ui_kit::links::Link`] and asks it
//! where to go.

use std::fmt::Write as _;

use indexmap::IndexMap;
use serde::Deserialize;

use super::{DataError, ScreenDoc};

/// A screen's links, by the button's id.
pub type Links = IndexMap<String, LinkDoc>;

/// The links of `links.yaml`, by the screen they start on: a screen of the
/// game as `game:6`, a place such as `place:forge`, or a screen of ours
/// that Rust draws with no file.
pub type SharedLinks = IndexMap<String, Links>;

/// One button and the screen it opens.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkDoc {
    /// The button of the pad, when it is not A ([`PRESSES`]).
    pub press: Option<String>,
    /// What the button says.
    pub text: String,
    /// The conditions Rust answers, each with the screen it leads to. The
    /// first that holds wins, before `open`.
    #[serde(default)]
    pub when: IndexMap<String, String>,
    /// The screen it opens.
    pub open: String,
}

/// The buttons a link may name.
pub const PRESSES: [&str; 14] = [
    "A", "B", "X", "Y", "Start", "Back", "DpadUp", "DpadDown", "DpadLeft", "DpadRight", "LeftStick", "RightStick", "LT",
    "RT",
];

impl LinkDoc {
    /// The screen it opens while the condition `holds`, or with none.
    pub fn to(&self, holds: Option<&str>) -> &str {
        holds.and_then(|c| self.when.get(c)).unwrap_or(&self.open)
    }

    /// Every screen it may open: each condition's, then the one without.
    pub fn branches(&self) -> impl Iterator<Item = (Option<&str>, &str)> {
        self.when
            .iter()
            .map(|(c, to)| (Some(c.as_str()), to.as_str()))
            .chain(std::iter::once((None, self.open.as_str())))
    }

    /// Sends the branch `when` to the screen `to`. False when there is no
    /// such condition.
    pub fn set(&mut self, when: Option<&str>, to: &str) -> bool {
        match when {
            None => self.open = to.to_owned(),
            Some(c) => match self.when.get_mut(c) {
                Some(open) => *open = to.to_owned(),
                None => return false,
            },
        }
        true
    }
}

/// A screen a link can open, and what must have been done first.
#[derive(Clone, Copy, Debug)]
pub struct Goal {
    pub name: &'static str,
    /// The links that get it ready, as `screen id`. Empty: any link of its
    /// part of the game.
    pub from: &'static [&'static str],
    /// What it shows that only those give it.
    pub needs: &'static str,
}

const fn free(name: &'static str) -> Goal {
    Goal { name, from: &[], needs: "" }
}

const fn after(name: &'static str, from: &'static [&'static str], needs: &'static str) -> Goal {
    Goal { name, from, needs }
}

/// The menus' screens, in the main menu and the lobby.
pub const MENUS: [Goal; 26] = [
    free("video"),
    free("video.display"),
    free("video.graphics"),
    free("voice"),
    free("h1-options"),
    free("clankers"),
    free("firefight"),
    free("firefight.wavesets"),
    after("campaign-home", &["game:6 campaign"], "the saved games, read as Campaign is pressed"),
    after("campaigns", &["campaign-home new", "campaign-home coop"], "the saved games, read as Campaign is pressed"),
    after("campaign-rally", &["game:11 level"], "the level that was chosen"),
    after("skulls", &["game:12 difficulty"], "the difficulty that was chosen"),
    after("skulls.start", &["skulls review", "skulls.sandbox review"], "the game that is about to start"),
    after("skulls.sandbox", &["skulls sandbox", "skulls review"], "the game that is about to start"),
    after("skulls.mp", &["game:178 skulls"], "the player who edits the game type"),
    after("variant-more-options", &["game:178 more"], "the game type that is edited"),
    after("variant-quick", &["game:23 quick"], "the lobby's game type"),
    after("mods", &["game:186 mods"], "the list, asked for as Mods is pressed"),
    after("mods.detail", &["mods map", "mods.pack map"], "the map that was chosen"),
    after("mods.pack", &["mods pack"], "the pack that was chosen"),
    after("coop", &["game:186 coop"], "the co-op party, made as Co-op Campaign is pressed"),
    after("coop.join", &["game:186 coop"], "the co-op party, made as Co-op Campaign is pressed"),
    after("coop.friends", &["coop invite"], "the co-op party"),
    after("theater.films", &["game:6 theater"], "the films, asked for as Theater is pressed"),
    after("theater.film", &["theater.films film"], "the film that was chosen"),
    after("live.join", &[], "a link that was opened"),
];

/// The pages of the pause menu's Game Setup.
pub const PAUSE: [Goal; 5] = [
    free("pause-map-categories"),
    free("pause-game-types"),
    free("pause-quick-options"),
    free("pause-clanker-options"),
    after("pause-game-rules", &["pause-game-types type"], "the game type that was chosen"),
];

/// Forge's pages.
pub const FORGE: [Goal; 11] = [
    free("forge.tools"),
    free("forge.settings"),
    free("forge.controls"),
    free("forge.variants"),
    free("forge.waves"),
    free("forge.enemy-types"),
    free("forge.map-limits"),
    after("forge.menu", &["place:forge menu", "place:forge tools", "place:forge settings"], "the monitor in flight, with no page up"),
    after("forge.rounds", &["forge.waves rounds", "forge.waves problems", "forge.menu waves"], "the waves"),
    after("forge.wave-problems", &["forge.waves rounds", "forge.waves problems", "forge.menu waves"], "the waves"),
    after("forge.coordinates", &["forge.wave coordinates"], "the thing that is aimed at"),
];

/// Where the links of `from` can go.
pub fn goals(from: &str) -> &'static [Goal] {
    if from.starts_with("forge.") || from == "place:forge" {
        &FORGE
    } else if from.starts_with("pause-") {
        &PAUSE
    } else {
        &MENUS
    }
}

/// The screen `to` for the button `id` of `from`, or why it can't go there.
pub fn takes(from: &str, id: &str, to: &str) -> Result<&'static str, String> {
    let Some(goal) = goals(from).iter().find(|g| g.name == to) else {
        let part = match from {
            f if f.starts_with("forge.") || f == "place:forge" => "a page of Forge",
            f if f.starts_with("pause-") => "a page of the pause menu's Game Setup",
            _ => "a menu the game can open",
        };
        return Err(format!("{to} is not {part}"));
    };
    if to == from {
        return Err(format!("the button is on {to}"));
    }
    let ready = goal.from.iter().any(|l| l.split_once(' ') == Some((from, id)));
    if ready || (goal.from.is_empty() && goal.needs.is_empty()) {
        Ok(goal.name)
    } else {
        Err(format!("{to} needs {}", goal.needs))
    }
}

/// What is wrong with `links`, whose screen is `from`: where, and what.
pub fn wrong(from: &str, links: &Links) -> Option<(String, String)> {
    for (id, link) in links {
        let at = |field: &str| format!("links.{id}.{field}");
        if !super::plain(id) {
            return Some((format!("links.{id}"), "a link id is lower case, digits, '.', '-', '_'".into()));
        }
        if link.text.trim().is_empty() {
            return Some((at("text"), "a link says what its button says".into()));
        }
        if let Some(p) = &link.press
            && !PRESSES.contains(&p.as_str())
        {
            return Some((at("press"), format!("{p:?} is not one of {PRESSES:?}")));
        }
        for (when, to) in link.branches() {
            let field = when.map_or_else(|| "open".to_owned(), |c| format!("when.{c}"));
            if let Some(c) = when.filter(|c| !super::plain(c)) {
                return Some((at(&field), format!("{c:?}: a condition is lower case, digits, '.', '-', '_'")));
            }
            if let Err(why) = takes(from, id, to) {
                return Some((at(&field), why));
            }
        }
    }
    None
}

/// Whether the game opens `screen` from one of the tables: a link in it may
/// go only where they say.
pub fn opened(screen: &str) -> bool {
    MENUS.iter().chain(&PAUSE).chain(&FORGE).any(|g| g.name == screen)
}

/// `links.yaml` by the name Studio keeps it under beside the screens'
/// files, so a change of it is undone and saved as one of theirs is. No
/// screen has this name.
pub const SHARED: &str = "links";

/// `all` as a doc of no screen: each link by the screen it is on and its
/// id, `game:6 campaign`.
pub fn doc_of(all: &SharedLinks) -> ScreenDoc {
    doc_named(SHARED, all)
}

/// [`doc_of`], by the name it is kept under.
pub fn doc_named(name: &str, all: &SharedLinks) -> ScreenDoc {
    let mut doc: ScreenDoc =
        serde_yaml_ng::from_str(&format!("screen: {name}")).expect("a doc needs no more than its name");
    for (from, links) in all {
        doc.links.extend(links.iter().map(|(id, link)| (format!("{from} {id}"), link.clone())));
    }
    doc
}

/// What [`doc_of`] was made from.
pub fn shared_of(doc: &ScreenDoc) -> SharedLinks {
    let mut all = SharedLinks::new();
    for (key, link) in &doc.links {
        let (from, id) = key.split_once(' ').unwrap_or((SHARED, key));
        all.entry(from.to_owned()).or_default().insert(id.to_owned(), link.clone());
    }
    all
}

/// Reads `links.yaml`.
pub fn parse_shared(text: &str) -> Result<SharedLinks, DataError> {
    const FILE: &str = "links.yaml";
    let all: SharedLinks = serde_yaml_ng::from_str(text).map_err(|e| DataError::new(FILE, "", e.to_string()))?;
    for (from, links) in &all {
        if let Some((at, what)) = wrong(from, links) {
            return Err(DataError::new(FILE, &format!("{from}.{at}"), what));
        }
    }
    Ok(all)
}

fn quoted(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// Writes `links`, each line behind `pad`.
fn lines(out: &mut String, pad: &str, links: &Links) {
    for (id, l) in links {
        let press = l.press.as_ref().map(|p| format!("press: {p}, ")).unwrap_or_default();
        if l.when.is_empty() {
            let _ = writeln!(out, "{pad}{id}: {{ {press}text: {}, open: {} }}", quoted(&l.text), l.open);
            continue;
        }
        let _ = writeln!(out, "{pad}{id}:");
        if let Some(p) = &l.press {
            let _ = writeln!(out, "{pad}  press: {p}");
        }
        let _ = writeln!(out, "{pad}  text: {}", quoted(&l.text));
        let _ = writeln!(out, "{pad}  when:");
        for (c, to) in &l.when {
            let _ = writeln!(out, "{pad}    {c}: {to}");
        }
        let _ = writeln!(out, "{pad}  open: {}", l.open);
    }
}

/// The `links:` of a screen's file, or nothing when it has none.
pub(super) fn block(out: &mut String, links: &Links) {
    if !links.is_empty() {
        out.push_str("links:\n");
        lines(out, "  ", links);
    }
}

/// What `links.yaml` says at its top, kept when Studio writes the file.
const ABOUT: &str = "\
# Where the buttons go that are on a screen with no file here: the game's own
# (game:N, by its number), Forge's place in a level, and those of ours that
# Rust draws. The buttons of every other screen are in the `links:` of its
# file (docs/extensions/game/ui-screens.md, \"Links\").
";

/// `links.yaml` as text.
pub fn shared_to_yaml(all: &SharedLinks) -> String {
    written(ABOUT, all)
}

/// `all` as a file that says `about` at its top.
pub(super) fn written(about: &str, all: &SharedLinks) -> String {
    let mut out = about.to_owned();
    for (from, links) in all.iter().filter(|(_, links)| !links.is_empty()) {
        let _ = writeln!(out, "\n{}:", quoted(from));
        lines(&mut out, "  ", links);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHARED: &str = "\
\"game:186\":
  coop:
    text: \"Co-op Campaign\"
    when:
      guest: coop.join
    open: coop
\"place:forge\":
  tools: { press: DpadRight, text: \"Tools\", open: forge.tools }
";

    #[test]
    fn a_condition_that_holds_wins_and_the_rest_go_on() {
        let all = parse_shared(SHARED).unwrap();
        let coop = &all["game:186"]["coop"];
        assert_eq!(coop.to(None), "coop");
        assert_eq!(coop.to(Some("guest")), "coop.join");
        assert_eq!(coop.to(Some("nobody")), "coop");
        assert_eq!(coop.branches().collect::<Vec<_>>(), [(Some("guest"), "coop.join"), (None, "coop")]);
    }

    #[test]
    fn the_file_is_written_as_it_is_read() {
        let all = parse_shared(SHARED).unwrap();
        let text = shared_to_yaml(&all);
        assert!(text.ends_with(&SHARED.replace("\"place", "\n\"place")), "{text}");
        assert_eq!(parse_shared(&text).unwrap(), all);
    }

    /// The checkout's file is as Studio writes it, so a link that is sent
    /// elsewhere changes its own line.
    #[test]
    fn the_checkouts_file_is_kept_as_a_doc_and_written_back() {
        let text = &crate::ui_kit::data::docs::installed().links;
        let all = parse_shared(text).unwrap();
        let doc = doc_of(&all);
        assert_eq!(doc.links["game:6 campaign"].open, "campaign-home");
        assert_eq!(shared_to_yaml(&shared_of(&doc)), *text);
        assert!(crate::ui_kit::data::baked(SHARED).is_none(), "no screen has its name");
    }

    #[test]
    fn a_link_goes_only_where_its_button_can_get_the_screen_ready() {
        assert_eq!(takes("mods", "map", "mods.detail"), Ok("mods.detail"));
        assert_eq!(takes("mods", "map", "video"), Ok("video"));
        assert_eq!(takes("mods", "pack", "mods.detail").unwrap_err(), "mods.detail needs the map that was chosen");
        assert_eq!(takes("forge.menu", "waves", "video").unwrap_err(), "video is not a page of Forge");
        assert_eq!(takes("video", "display", "video").unwrap_err(), "the button is on video");
        assert!(takes("mods", "map", "live.join").is_err());
    }

    #[test]
    fn a_wrong_link_is_named_with_its_place() {
        let bad = SHARED.replace("coop.join", "nowhere");
        let e = parse_shared(&bad).unwrap_err();
        assert_eq!(e.at, "game:186.links.coop.when.guest");
        assert!(e.what.contains("nowhere"), "{}", e.what);
    }
}
