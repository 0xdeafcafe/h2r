//! Where a player meets each screen and HUD, which is the order the tree of
//! the workspace has them in: the main menu, the lobby, the campaign, Forge,
//! in a game, and the HUDs.

use crate::app::App;
use crate::app::pieces::Front;
use crate::app::ui_screens::browse;

/// A part of the game, in the order a player comes to them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Place {
    MainMenu,
    Lobby,
    Campaign,
    Forge,
    InGame,
    Hud,
    /// What our screens are made of, which no player comes to.
    Parts,
}

impl Place {
    pub const ALL: [Self; 7] = [Self::MainMenu, Self::Lobby, Self::Campaign, Self::Forge, Self::InGame, Self::Hud, Self::Parts];

    /// The word the calls use.
    pub fn key(self) -> &'static str {
        match self {
            Self::MainMenu => "main-menu",
            Self::Lobby => "lobby",
            Self::Campaign => "campaign",
            Self::Forge => "forge",
            Self::InGame => "in-game",
            Self::Hud => "hud",
            Self::Parts => "parts",
        }
    }

    /// What it is called, and what is in it.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::MainMenu => ("Main menu", "From the title to the settings, and what opens over them"),
            Self::Lobby => ("Lobby", "Finding a game and setting it up"),
            Self::Campaign => ("Campaign", "Levels, skulls and playing it together"),
            Self::Forge => ("Forge", "Everything the editor in the game opens"),
            Self::InGame => ("In game", "Pausing, loading and what opens while a game runs"),
            Self::Hud => ("HUD", "What is drawn over the game for a player, a weapon or a vehicle"),
            Self::Parts => ("Samples", "What our screens are made of, one of each. No player comes to them"),
        }
    }

    pub fn of(front: &Front) -> Self {
        match front {
            Front::Hud(_) | Front::Package(_) | Front::Parts => Self::Hud,
            Front::Menu(tag) => of_tag(tag),
            Front::Ours(name) => of_ours(name),
        }
    }
}

/// The game's own screen `tag`, by the folder it is in.
fn of_tag(tag: &str) -> Place {
    let tag = tag.replace('/', "\\");
    let has = |part: &str| tag.contains(part);
    if has("\\main_menu") && !has("dialog") {
        return Place::MainMenu;
    }
    if ["load_level", "difficulty", "level_select", "campaign"].iter().any(|p| has(p)) {
        Place::Campaign
    } else if ["pause", "\\mp_menu", "loading", "\\multiplayer\\", "\\singleplayer\\", "ingame", "in_game"].iter().any(|p| has(p)) {
        Place::InGame
    } else if ["lobby", "mp_map", "mp_game", "xbox_live", "matchmaking", "playlist", "clan", "variant", "friends", "split_screen", "system_link"].iter().any(|p| has(p)) {
        Place::Lobby
    } else {
        Place::MainMenu
    }
}

/// A screen of ours, by the first word of its name.
fn of_ours(name: &str) -> Place {
    let head = name.split('.').next().unwrap_or(name);
    match head {
        "forge" => Place::Forge,
        "design" | "layout" => Place::Parts,
        "kit" => match name {
            "kit.picker.map-variant" | "kit.picker.mode" | "kit.picker.game" => Place::Lobby,
            _ => Place::Parts,
        },
        "map" | "siege" | "clankers" | "clanker" | "firefight" | "custom-games" | "variant-more-options" | "variant-quick" => Place::Lobby,
        "coop" | "skulls" | "campaigns" => Place::Campaign,
        _ if head.starts_with("campaign") || head.starts_with("h1-") || head.starts_with("skull") => Place::Campaign,
        _ if head.contains("firefight") || head.contains("clanker") || head.contains("games") => Place::Lobby,
        "theater" => if name == "theater.films" || name == "theater.detail" { Place::MainMenu } else { Place::InGame },
        "object-actions" | "pause" => Place::InGame,
        _ if head.contains("pause") || head.contains("overlay") || head.contains("actions") => Place::InGame,
        _ => Place::MainMenu,
    }
}

/// One screen of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub front: Front,
    pub name: String,
    /// It is in a folder with others of its name.
    pub note: String,
    pub changed: bool,
}

/// `words_like_this` or `words-like.this` as a person writes it.
pub fn plain(name: &str) -> String {
    let words = name.replace(['_', '-', '.'], " ");
    let mut letters = words.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// What `front` is called where its place is said already.
pub fn name_of(front: &Front) -> String {
    match front {
        Front::Menu(tag) => crate::app::ui_flow::game_title(tag)
            .map(str::to_owned)
            .unwrap_or_else(|| plain(tag.rsplit(['\\', '/']).next().unwrap_or(tag).trim_end_matches("_screen"))),
        Front::Ours(name) if name == "variant-quick" => "Quick options".into(),
        Front::Ours(name) => match name.split_once('.') {
            Some((head, rest)) if matches!(head, "forge" | "design" | "layout" | "kit") => plain(rest),
            _ => plain(name),
        },
        Front::Hud(name) => match name.rsplit(['\\', '/']).next().unwrap_or(name) {
            "masterchief" | "master_chief" => "Master Chief".into(),
            "dervish" => "Arbiter".into(),
            leaf => plain(leaf),
        },
        Front::Package(name) => plain(name),
        Front::Parts => String::new(),
    }
}

/// Those a player comes to first, by what their names start with.
const FIRST: [&str; 3] = ["main menu", "start", "settings"];

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The menus there are, the game's and ours, by the place a player meets
    /// them in. The HUDs are [`App::menus_huds`].
    pub fn menus_screens(&mut self) -> Vec<(Place, Vec<Row>)> {
        let edited = self.ui_screens.edit.dirty_screens();
        let retail = self.ui_screens.retail();
        let known = browse::ours_tree().states.keys();
        let mut ours: Vec<String> = known.chain(&self.ui_screens.made).cloned().collect();
        ours.sort();
        ours.dedup();
        let menus = retail.into_iter().map(|tag| {
            let changed = super::super::tag_api::find_tag(&self.tags, &format!("wgit:{tag}")).is_some_and(|id| self.tags.is_changed(id));
            (Front::Menu(tag), changed)
        });
        let ours = ours.into_iter().map(|name| {
            let changed = edited.contains(&name);
            (Front::Ours(name), changed)
        });
        let mut rows: Vec<(Place, Row)> = menus.chain(ours).map(|(front, changed)| {
            let row = Row { name: name_of(&front), note: String::new(), changed, front };
            (Place::of(&row.front), row)
        }).collect();
        let rank = |row: &Row| {
            let name = row.name.to_lowercase();
            FIRST.iter().position(|f| name.starts_with(f)).unwrap_or(FIRST.len())
        };
        rows.sort_by_cached_key(|(place, row)| (*place, rank(row), row.name.to_lowercase(), matches!(row.front, Front::Ours(_))));
        let twice: Vec<bool> = (0..rows.len())
            .map(|n| [n.checked_sub(1), Some(n + 1)].into_iter().flatten().filter_map(|i| rows.get(i)).any(|(place, row)| (place, &row.name) == (&rows[n].0, &rows[n].1.name)))
            .collect();
        for ((_, row), twice) in rows.iter_mut().zip(twice) {
            row.note = match &row.front {
                Front::Ours(_) => "ick".to_owned(),
                Front::Menu(tag) if twice => plain(tag.rsplit(['\\', '/']).nth(1).unwrap_or_default()),
                _ => String::new(),
            };
        }
        Place::ALL.into_iter().map(|place| (place, rows.iter().filter(|(at, _)| *at == place).map(|(_, row)| row.clone()).collect())).filter(|(_, rows): &(_, Vec<_>)| !rows.is_empty()).collect()
    }
}
