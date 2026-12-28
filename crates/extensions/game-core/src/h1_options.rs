//! The sandbox a level is played in, as the "Sandbox" rows on the pregame
//! screens (docs/games/h1/asset-store.md, "Settings").
//!
//! Skulls opens the campaign list ([`CampaignPage`]). The first row opens
//! Review Mission. A on a setting opens a value picker. Multiplayer uses
//! a separate settings dialog
//! ([`page`]) over Game Setup, with sideways steps as well as the picker.
//! Both read the installed games from [`crate::sandbox::offers_for`]. Every
//! choice is saved at once and applies at the next level load.

use std::sync::Arc;

use settings::{Choice, Def, Store, Value};

use crate::setting_defs::{
    AXIS_CHOICES, CONTENT_AXIS_CHOICES, PHYSICS_CHOICES, PRESET_CHOICES, SANDBOX_CUSTOM, SANDBOX_FOLLOW, GAME_SANDBOX_MULTIPLAYER_CHARACTERS,
    GAME_SANDBOX, GAME_SANDBOX_BIPEDS, GAME_SANDBOX_CAMPAIGN, GAME_SANDBOX_CHARACTERS,
    GAME_SANDBOX_CAMPAIGN_BIPEDS, GAME_SANDBOX_CAMPAIGN_GAMEPLAY, GAME_SANDBOX_CAMPAIGN_HUD,
    GAME_SANDBOX_CAMPAIGN_VEHICLES, GAME_SANDBOX_CAMPAIGN_WEAPONS,
    GAME_SANDBOX_GAMEPLAY, GAME_SANDBOX_HUD, GAME_SANDBOX_PHYSICS, GAME_SANDBOX_VEHICLES,
    GAME_SANDBOX_WEAPONS,
};
use crate::list_class::{ListClass, ListLayout, Rows, TextBlock};
use crate::skulls_menu::{self, RowLegend};
use crate::ui::{Chosen, LABEL_SLOT, VALUE_SLOT};
use crate::ui_kit::spec::{Describe, ListPlace, ScreenSpec};
use crate::ui_kit::ids::{self, Family};
use crate::ui_kit::links::Link;
use crate::ui_kit::screen::KitScreen;
use crate::ui_kit::settings::Bindings;

/// The campaign page's title, row labels, descriptions and choices.
pub const IDS: Family = ids::family("h1 options");
/// The multiplayer page's string ids ([`page`]).
pub const PAGE_IDS: Family = ids::family("h1-options");

/// One option: a setting of a few choices.
pub struct OptionRow {
    pub def: &'static Def,
    /// The row's name, before its value ("All: Halo 1").
    pub label: &'static str,
    /// What the value picker A opens says: what the option does, what
    /// each choice means and when it takes effect, in a few short
    /// sentences (`crate::ui_kit::settings::EXPLAIN_UNITS` at most). The
    /// multiplayer page's rows say the same in their doc.
    pub explain: &'static str,
}

/// An option is its setting.
impl PartialEq for OptionRow {
    fn eq(&self, other: &Self) -> bool {
        self.def.key == other.def.key
    }
}
impl Eq for OptionRow {}
impl std::fmt::Debug for OptionRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "OptionRow({})", self.def.key)
    }
}

// Each pair has one player-facing name and explanation. The modes save
// independent choices, except the one physics, and only the campaign page adds Review Mission.
pub static SANDBOX: OptionRow = OptionRow {
    def: &GAME_SANDBOX,
    label: "All",
    explain: "Set every option to one game. Native uses the map's game. Change any row below to create a custom mix.",
};
pub static CAMPAIGN_SANDBOX: OptionRow = OptionRow {
    def: &GAME_SANDBOX_CAMPAIGN,
    ..SANDBOX
};

pub static GAMEPLAY: OptionRow = OptionRow {
    def: &GAME_SANDBOX_GAMEPLAY,
    label: "Gameplay",
    explain: "Choose damage and health rules. Halo 1 uses health packs. Halo 2 and Halo 3 have recharging health.",
};
pub static CAMPAIGN_GAMEPLAY: OptionRow = OptionRow {
    def: &GAME_SANDBOX_CAMPAIGN_GAMEPLAY,
    ..GAMEPLAY
};

/// The one row both pages share: a match has one physics
/// ([`GAME_SANDBOX_PHYSICS`]), so either page shows and sets the same value.
pub static PHYSICS: OptionRow = OptionRow {
    def: &GAME_SANDBOX_PHYSICS,
    label: "Physics",
    explain: "Moves everything. Halo 3's vehicles drive as Halo 2's for now, bar the Hornet and the Chopper.",
};

pub static HUD: OptionRow = OptionRow {
    def: &GAME_SANDBOX_HUD,
    label: "HUD",
    explain: "Choose the heads-up display, shield alerts and announcer. Native uses the map's own presentation.",
};
pub static CAMPAIGN_HUD: OptionRow = OptionRow {
    def: &GAME_SANDBOX_CAMPAIGN_HUD,
    ..HUD
};

pub static WEAPONS: OptionRow = OptionRow {
    def: &GAME_SANDBOX_WEAPONS,
    label: "Weapons",
    explain: "Choose weapons, equipment, grenades and arms. Native uses the map's own. Campaign Evolved tuning uses source numbers with borrowed Halo 2 assets.",
};
pub static CAMPAIGN_WEAPONS: OptionRow = OptionRow {
    def: &GAME_SANDBOX_CAMPAIGN_WEAPONS,
    ..WEAPONS
};

pub static VEHICLES: OptionRow = OptionRow {
    def: &GAME_SANDBOX_VEHICLES,
    label: "Vehicles",
    explain: "Choose which game supplies the vehicles. Native keeps the vehicles from the map's game.",
};
pub static CAMPAIGN_VEHICLES: OptionRow = OptionRow {
    def: &GAME_SANDBOX_CAMPAIGN_VEHICLES,
    ..VEHICLES
};

pub static BIPEDS: OptionRow = OptionRow {
    def: &GAME_SANDBOX_BIPEDS,
    label: "Player",
    explain: "Choose the player independently of AI characters. Native uses the map's own. Campaign Evolved tuning uses source numbers with a borrowed Halo 2 body.",
};
pub static CAMPAIGN_BIPEDS: OptionRow = OptionRow {
    def: &GAME_SANDBOX_CAMPAIGN_BIPEDS,
    ..BIPEDS
};

pub static MULTIPLAYER_CHARACTERS: OptionRow = OptionRow {
    def: &GAME_SANDBOX_MULTIPLAYER_CHARACTERS,
    label: "AI Characters",
    explain: "Choose the models for AI allies and enemies. This leaves the player model and squad behavior unchanged.",
};
pub static AI_CHARACTERS: OptionRow = OptionRow {
    def: &GAME_SANDBOX_CHARACTERS,
    ..MULTIPLAYER_CHARACTERS
};

pub static MULTIPLAYER: &[&OptionRow] = &[
    &SANDBOX, &GAMEPLAY, &PHYSICS, &HUD, &WEAPONS, &VEHICLES, &BIPEDS, &MULTIPLAYER_CHARACTERS,
];
pub static CAMPAIGN: &[&OptionRow] = &[
    &CAMPAIGN_SANDBOX, &CAMPAIGN_GAMEPLAY, &PHYSICS, &CAMPAIGN_HUD, &CAMPAIGN_WEAPONS,
    &CAMPAIGN_VEHICLES, &CAMPAIGN_BIPEDS, &AI_CHARACTERS,
];

/// Both pages display effective choices. Inheritance stays in the settings file.
pub fn choices(row: &OptionRow) -> &'static [Choice] {
    if row == &SANDBOX || row == &CAMPAIGN_SANDBOX {
        PRESET_CHOICES
    } else if row == &WEAPONS || row == &CAMPAIGN_WEAPONS || row == &BIPEDS || row == &CAMPAIGN_BIPEDS {
        CONTENT_AXIS_CHOICES
    } else if row == &PHYSICS {
        PHYSICS_CHOICES
    } else {
        AXIS_CHOICES
    }
}

pub const CAMPAIGN_SCREEN: &str = "skulls.sandbox";
/// The campaign page's Review Mission.
pub const REVIEW_LINK: Link = Link::new(CAMPAIGN_SCREEN, "review");
const TITLE: &str = "SANDBOX";
const TITLE_ID: u32 = IDS.base;
const MAX_CHOICES: u32 = 5;
const PER_ROW: u32 = 2 + MAX_CHOICES;
const _: () = assert!((PER_ROW * CAMPAIGN.len() as u32) < IDS.len);

/// A label, help and a value for each choice.
fn row_id(index: usize) -> u32 {
    TITLE_ID + 1 + PER_ROW * index as u32
}

pub fn strings() -> Vec<(u32, &'static str)> {
    let mut strings = vec![(TITLE_ID, TITLE)];
    for (index, row) in CAMPAIGN.iter().enumerate() {
        let id = row_id(index);
        strings.push((id, row.label));
        strings.push((id + 1, row.explain));
        for (i, c) in choices(row).iter().enumerate() {
            strings.push((id + 2 + i as u32, c.label));
        }
    }
    strings
}

/// Extend the six embedded items to show Review and every setting.
const CAMPAIGN_LIST: ListLayout = ListLayout {
    skin: 2,
    anchor: [-254, 130],
    bitmaps_left_of: 0,
    visible: 1 + CAMPAIGN.len() as i16,
};
const HELP: TextBlock = TextBlock {
    rect: [-90, -244, -174, 244],
    ..crate::skulls_menu::DESCRIPTION_TEXT
};

pub struct CampaignPage(pub Arc<Store>);

impl CampaignPage {
    fn setting(row: i16) -> Option<(usize, &'static OptionRow)> {
        let index = usize::try_from(row).ok()?.checked_sub(1)?;
        Some((index, *CAMPAIGN.get(index)?))
    }

    pub fn class(self: &Arc<Self>) -> ListClass {
        ListClass::with_rows(
            "skulls-sandbox-screen",
            CAMPAIGN_SCREEN,
            Arc::clone(self) as Arc<dyn Rows>,
        )
        .layout(CAMPAIGN_LIST)
        .description(HELP)
        .footer(skulls_menu::REVIEW_FOOTER_ID)
        .action_buttons(&[])
        .buttons(Arc::new(crate::skulls_screen::campaign_button))
    }
}

impl Rows for CampaignPage {
    fn title_text(&self) -> Option<String> {
        self.text(self.title())
    }
    fn text(&self, id: u32) -> Option<String> {
        crate::skulls_menu::page_text(id)
    }


    fn content_spec(&self) -> Option<ScreenSpec> {
        Some(self.spec())
    }

    fn count(&self) -> usize {
        1 + CAMPAIGN.len()
    }

    fn title(&self) -> u32 {
        TITLE_ID
    }

    fn texts(&self, row: i16) -> Vec<(u32, u32)> {
        if row == 0 {
            return vec![(LABEL_SLOT, skulls_menu::REVIEW_ID)];
        }
        let Some((index, option)) = Self::setting(row) else {
            return vec![];
        };
        let id = row_id(index);
        vec![(LABEL_SLOT, id), (VALUE_SLOT, id + 2 + current(&self.0, option) as u32)]
    }

    fn description(&self, row: i16) -> Option<u32> {
        if row == 0 {
            return Some(skulls_menu::REVIEW_DESCRIPTION_ID);
        }
        Self::setting(row).map(|(index, _)| row_id(index) + 1)
    }

    fn focused_footer(&self, row: Option<i16>) -> Option<u32> {
        Some(if row.unwrap_or(0) == 0 {
            skulls_menu::REVIEW_FOOTER_ID
        } else {
            skulls_menu::SETTING_FOOTER_ID
        })
    }

    fn press(&self, row: i16) -> Chosen {
        if row == 0 {
            return Chosen::Push(REVIEW_LINK.to());
        }
        Self::setting(row)
            .and_then(|(_, option)| crate::ui_kit::picker::offer_list(pick(&self.0, option)))
            .map_or(Chosen::Nothing, Chosen::Open)
    }
}

impl Describe for CampaignPage {
    fn spec(&self) -> ScreenSpec {
        use crate::ui_kit::{components, input::Input};
        let mut s = ScreenSpec::new(CAMPAIGN_SCREEN, TITLE);
        s.list = ListPlace::from(Some(CAMPAIGN_LIST));
        s.description = Some(HELP.into());
        s.content.row_help = true;
        s.footer = true;
        s.prompts = RowLegend::Review.prompts();
        s.inputs = vec![Input::Up, Input::Down, Input::A, Input::B];
        s.ids = vec![TITLE_ID, skulls_menu::REVIEW_FOOTER_ID];
        let mut review = crate::ui_kit::spec::RowSpec::action(skulls_menu::REVIEW)
            .press(crate::ui_kit::spec::Press::Open(REVIEW_LINK.to().into()))
            .describe(skulls_menu::REVIEW_DESCRIPTION)
            .ids(&[skulls_menu::REVIEW_ID, skulls_menu::REVIEW_DESCRIPTION_ID]);
        review.prompts = Some(s.prompts.clone());
        s.rows.push(review);
        for (i, option) in CAMPAIGN.iter().enumerate() {
            let names: Vec<_> = choices(option).iter().map(|c| c.label).collect();
            let at = current(&self.0, option);
            let id = row_id(i);
            let mut row = components::row::pick(option.label, &names, at)
                .describe(option.explain)
                .ids(&[id, id + 2 + at as u32, id + 1]);
            row.prompts = Some(RowLegend::Setting.prompts());
            s.rows.push(row);
        }
        s
    }
}

fn effective(store: &Store, row: &OptionRow) -> i64 {
    let raw = |d: &Def| store.get(d.key).unwrap_or(d.default).as_int().unwrap();
    match raw(row.def) {
        SANDBOX_FOLLOW => raw(&GAME_SANDBOX_CAMPAIGN),
        value => value,
    }
}

/// All describes the effective choices, even if an old profile pins every
/// campaign option to the same game independently of its stored default.
pub fn current(store: &Store, row: &OptionRow) -> usize {
    let value = if row == &CAMPAIGN_SANDBOX {
        let axes = &CAMPAIGN[1..];
        let first = effective(store, axes[0]);
        if axes.iter().all(|axis| effective(store, axis) == first) {
            first
        } else {
            SANDBOX_CUSTOM
        }
    } else {
        effective(store, row)
    };
    choices(row).iter().position(|c| c.value == value).unwrap_or(0)
}

/// The name of `row`'s choice in `store` ("Halo 1").
pub fn current_label(store: &Store, row: &OptionRow) -> &'static str {
    choices(row)[current(store, row)].label
}

/// Sets `row` to its choice `i`, saved at once; what to log.
pub fn choose(store: &Store, row: &OptionRow, i: usize) -> String {
    let c = &choices(row)[i.min(choices(row).len() - 1)];
    let key = row.def.key;
    if c.value == SANDBOX_CUSTOM {
        return format!("h1 options: {key} stays Custom");
    }
    let mut changed = false;
    let mut errors = Vec::new();
    let mut write = |def: &Def, value| match store.set(def.key, Value::Int(value)) {
        Ok(o) => {
            changed |= o.changed;
            if o.state.locked && o.state.value != Value::Int(value) {
                errors.push(format!("{} is locked", def.key));
            }
            errors.extend(o.not_saved);
        }
        Err(e) => errors.push(e.to_string()),
    };
    write(row.def, c.value);
    // Reapplying the stored game to a custom mix must also clear overrides.
    if row == &CAMPAIGN_SANDBOX && effective(store, row) == c.value {
        for axis in &CAMPAIGN[1..] {
            // The one physics has no campaign value to follow.
            write(axis.def, if *axis == &PHYSICS { c.value } else { SANDBOX_FOLLOW });
        }
    }
    let label = current_label(store, row);
    let action = if changed { "->" } else { "stays" };
    let mut line = format!("h1 options: {key} {action} {label}");
    if !errors.is_empty() {
        line.push_str(&format!("; {}", errors.join(", ")));
    }
    line
}

/// Only the All and Player rows install a player body.
fn player_mode(row: &OptionRow) -> Option<map::CacheType> {
    if row == &CAMPAIGN_SANDBOX || row == &CAMPAIGN_BIPEDS {
        Some(map::CacheType::Campaign)
    } else if row == &SANDBOX || row == &BIPEDS {
        Some(map::CacheType::Multiplayer)
    } else {
        None
    }
}

type Offers = dyn Fn(&str, Option<map::CacheType>) -> bool + Send + Sync;

fn offered(row: &OptionRow, c: &Choice, offers: &Offers) -> bool {
    c.name != "custom" && offers(c.name, player_mode(row))
}

/// Preserve the definition's indices even if an installed game is missing.
/// Keep a saved value visible until the player chooses another one.
fn listed(store: &Store, row: &OptionRow, offers: &Offers) -> Vec<(usize, Choice)> {
    let held = current(store, row);
    choices(row)
        .iter()
        .copied()
        .enumerate()
        .filter(|(i, c)| *i == held || offered(row, c, offers))
        .collect()
}

/// Steps `row` to its next listed choice ([`listed`]), wrapping, saved at
/// once; what to log.
pub fn step(store: &Store, row: &OptionRow) -> String {
    step_with(store, row, &crate::sandbox::offers_for)
}

fn step_with(store: &Store, row: &OptionRow, offers: &Offers) -> String {
    let list = listed(store, row, offers);
    let held = current(store, row);
    let at = list.iter().position(|(i, _)| *i == held).unwrap_or(0);
    choose(store, row, list[(at + 1) % list.len()].0)
}

/// Campaign picker with the current choice focused and help on the right.
pub fn pick(store: &Arc<Store>, row: &'static OptionRow) -> crate::ui_kit::picker::Pick {
    pick_with(store, row, &crate::sandbox::offers_for)
}

fn pick_with(store: &Arc<Store>, row: &'static OptionRow, offers: &Offers) -> crate::ui_kit::picker::Pick {
    let list = listed(store, row, offers);
    let now = current(store, row);
    let at = list.iter().position(|(i, _)| *i == now).unwrap_or(0);
    let indices: Vec<usize> = list.iter().map(|(i, _)| *i).collect();
    let held = Arc::clone(store);
    let set = Arc::new(move |i: usize| match indices.get(i) {
        Some(&at) => choose(&held, row, at),
        None => format!("h1 options: {}: no offered choice {i}", row.def.key),
    });
    crate::ui_kit::picker::Pick::new(
        row.label,
        list.iter().map(|(_, c)| c.label.to_string()).collect(),
        at,
        row.explain,
        set,
    )
}

/// Puts the sandbox's mix in force from `store` now, and again each time
/// an axis changes (`crate::sandbox::install`). Once, at boot.
pub fn install_switches(store: &Arc<Store>) {
    crate::sandbox::install(store);
}

/// The multiplayer screen's id for `Open` rows and the loader registry.
pub const SCREEN: &str = "h1-options";

/// The Sandbox page over `store`: the shared settings dialog
/// (`crate::ui_kit::settings`) its doc declares,
/// `content/ui/screens/h1-options.yaml`: its header, the [`MULTIPLAYER`]
/// row (the choice's name in its value column), and the Game Setup row's
/// text and help (`settings.caller`). Its class is
/// `features.h1-options-screen` (`crate::h1_options_row::SCREEN_FEATURE`).
///
/// All and Player require the multiplayer representation. The other
/// rows can also use a source installed from a campaign map.
pub fn page(store: Arc<Store>) -> KitScreen {
    page_with(store, Arc::new(crate::sandbox::offers_for))
}

fn page_with(store: Arc<Store>, offers: Arc<Offers>) -> KitScreen {
    let mut binds = Bindings::new();
    for row in MULTIPLAYER.iter().copied() {
        let offers = Arc::clone(&offers);
        binds = binds.offer(row.def.key, move |v| match v {
            Value::Int(v) => choices(row).iter().find(|c| c.value == *v).is_some_and(|c| offered(row, c, &*offers)),
            _ => false,
        });
    }
    crate::ui_kit::settings::screen(
        crate::h1_options_row::SCREEN_FEATURE,
        SCREEN,
        PAGE_IDS,
        Some(store),
        binds,
    )
    .unwrap_or_else(|e| panic!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list_class::Rows;
    use crate::setting_defs::ALL as DEFS;
    use crate::ui::Chosen;

    fn store_at(dir: &std::path::Path) -> Store {
        Store::load(DEFS, Some(&settings::path_in(dir)), &|_| None, &[]).0
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("h2-h1opt-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn doc() -> Arc<crate::ui_kit::data::ScreenDoc> {
        crate::ui_kit::data::require(SCREEN).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn each_screen_lists_its_rows_with_their_defaults() {
        let s = Store::defaults(DEFS);
        let names = |rows: &[&OptionRow]| rows.iter().map(|r| r.label).collect::<Vec<_>>();
        assert_eq!(names(MULTIPLAYER), ["All", "Gameplay", "Physics", "HUD", "Weapons", "Vehicles", "Player", "AI Characters"]);
        assert_eq!(names(CAMPAIGN), names(MULTIPLAYER));
        for (campaign, mp) in CAMPAIGN.iter().zip(MULTIPLAYER) {
            assert_eq!(campaign.explain, mp.explain);
            assert_eq!(choices(campaign), choices(mp));
            let own = if *mp == &PHYSICS { "The level's own" } else { "Native" };
            assert_eq!(campaign.def.key == mp.def.key, *mp == &PHYSICS, "only the physics is shared");
            assert_eq!(current_label(&s, campaign), own);
            assert_eq!(current_label(&s, mp), own);
        }
        assert_eq!(current(&s, &SANDBOX), 0);
        assert_eq!(current_label(&s, &SANDBOX), "Native");
        let names: Vec<&str> = choices(&SANDBOX).iter().map(|c| c.name).collect();
        assert_eq!(names, ["native", "halo1", "halo2", "halo3", "custom"], "the sandbox ids");
        let axis: Vec<&str> = choices(&HUD).iter().map(|c| c.name).collect();
        assert_eq!(axis, ["native", "halo1", "halo2", "halo3"], "an axis has no custom");
        for row in [&WEAPONS, &BIPEDS, &CAMPAIGN_WEAPONS, &CAMPAIGN_BIPEDS] {
            let names: Vec<_> = choices(row).iter().map(|c| c.name).collect();
            assert_eq!(names, ["native", "halo1", "halo2", "halo3", "campaign-evolved"]);
            assert_eq!(choices(row)[4].value, 6);
        }
        for row in [&SANDBOX, &GAMEPLAY, &PHYSICS, &HUD, &VEHICLES, &MULTIPLAYER_CHARACTERS,
            &CAMPAIGN_SANDBOX, &CAMPAIGN_GAMEPLAY, &CAMPAIGN_HUD, &CAMPAIGN_VEHICLES, &AI_CHARACTERS] {
            assert!(!choices(row).iter().any(|c| c.name == "campaign-evolved"), "{}", row.def.key);
        }
    }

    #[test]
    fn campaign_evolved_tuning_is_an_installed_weapon_and_player_choice_for_each_mode() {
        use vfs::level_map::SandboxOffer;
        let sources = [SandboxOffer {
            id: "campaign-evolved".into(), campaign_player: false, multiplayer_player: true,
        }];
        let offers = move |id: &str, mode| crate::sandbox::offers_in(Some(&sources), id, mode);
        let store = Arc::new(Store::defaults(DEFS));
        for row in [&WEAPONS, &BIPEDS, &CAMPAIGN_WEAPONS] {
            let pick = pick_with(&store, row, &offers);
            assert_eq!(pick.values, ["Native", "Campaign Evolved tuning"], "{}", row.def.key);
        }
        assert_eq!(pick_with(&store, &CAMPAIGN_BIPEDS, &offers).values, ["Native"]);
        let unavailable = |_: &str, _: Option<map::CacheType>| false;
        assert_eq!(pick_with(&store, &WEAPONS, &unavailable).values, ["Native"]);
    }

    #[test]
    fn campaign_evolved_authored_screen_constructs_and_selects_the_persisted_content_value() {
        use crate::ui_kit::spec::Describe;
        let store = Arc::new(Store::defaults(DEFS));
        let offers: Arc<Offers> = Arc::new(|id, _| matches!(id, "native" | "halo2" | "campaign-evolved"));
        // Construct the real authored settings screen. Its builder checks
        // each YAML value list against the Def before filtering offers.
        let screen = page_with(Arc::clone(&store), offers);
        assert!(screen.slots() <= PAGE_IDS.len);
        for (index, row) in [(4, &WEAPONS), (6, &BIPEDS)] {
            assert_eq!(screen.press(index), Chosen::Open(crate::ui_kit::picker::NAME));
            let pick = crate::ui_kit::picker::current().expect("authored content picker");
            assert_eq!(pick.values, ["Native", "Halo 2", "Campaign Evolved tuning"]);
            (pick.set)(2);
            assert_eq!(store.get(row.def.key), Some(Value::Int(6)));
            assert_eq!(screen.spec().rows[index as usize].shown_value().as_deref(), Some("Campaign Evolved tuning"));
        }
        for index in [0, 1, 2, 3, 5, 7] {
            assert_eq!(screen.press(index), Chosen::Open(crate::ui_kit::picker::NAME));
            let pick = crate::ui_kit::picker::current().expect("authored other-axis picker");
            assert!(!pick.values.iter().any(|value| value == "Campaign Evolved tuning"));
        }
    }

    #[test]
    fn campaign_evolved_tuning_persists_without_changing_all_gameplay_or_enemies() {
        let _held = crate::sandbox::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch("evolved-tuning");
        let store = Arc::new(store_at(&dir));
        install_switches(&store);
        for row in [&WEAPONS, &BIPEDS, &CAMPAIGN_WEAPONS, &CAMPAIGN_BIPEDS] {
            choose(&store, row, 4);
            assert_eq!(current_label(&store, row), "Campaign Evolved tuning");
            assert_eq!(store.get(row.def.key), Some(Value::Int(6)));
        }
        let saved = store_at(&dir);
        let mix = crate::setting_defs::sandbox_mix(&saved);
        for mode in [mix.for_multiplayer(), mix.for_campaign()] {
            assert_eq!(mode.weapons, "campaign-evolved");
            assert_eq!(mode.bipeds, "campaign-evolved");
            assert_eq!(mode.hud, "native");
            assert_eq!(mode.vehicles, "native");
            assert_eq!(mode.gameplay, "native");
            assert_eq!(mode.characters, "native");
        }
        assert_eq!(current_label(&store, &SANDBOX), "Custom");
        assert_eq!(current_label(&store, &CAMPAIGN_SANDBOX), "Custom");
        crate::sandbox::set("native");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn strings_are_distinct_ours_and_in_the_family() {
        let v = strings();
        let mut ids: Vec<u32> = v.iter().map(|(i, _)| *i).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), v.len());
        assert!(ids.iter().all(|i| IDS.owns(*i)));
        assert!(ids.iter().all(|i| crate::layout_glue::is_ours(*i)));
        for row in CAMPAIGN {
            assert!(choices(row).len() <= MAX_CHOICES as usize);
        }
    }

    #[test]
    fn campaign_pickers_write_only_their_own_values_and_refresh_the_list() {
        let store = Arc::new(Store::defaults(DEFS));
        let page = CampaignPage(Arc::clone(&store));
        let strings: std::collections::BTreeMap<_, _> = strings().into_iter().collect();
        let cells = |i| {
            let text = page.texts(i);
            assert_eq!((text[0].0, text[1].0), (LABEL_SLOT, VALUE_SLOT));
            for (_, id) in &text {
                assert_eq!(page.text(*id).as_deref(), Some(strings[id]));
            }
            (strings[&text[0].1], strings[&text[1].1])
        };
        assert_eq!(page.title_text().as_deref(), Some(TITLE));
        assert_eq!(page.count(), 9);
        assert_eq!(page.press(0), Chosen::Push(crate::skulls_screen::start::SCREEN));
        assert_eq!(page.texts(0), [(LABEL_SLOT, skulls_menu::REVIEW_ID)]);
        assert_eq!(page.description(0), Some(skulls_menu::REVIEW_DESCRIPTION_ID));
        assert_eq!(page.focused_footer(Some(0)), Some(skulls_menu::REVIEW_FOOTER_ID));
        for (i, option) in CAMPAIGN.iter().enumerate() {
            let row = i as i16 + 1;
            assert_eq!(page.focused_footer(Some(row)), Some(skulls_menu::SETTING_FOOTER_ID));
            assert_eq!(cells(row), (option.label, if i == 0 { "Native" } else { "Halo 2" }));
            assert_eq!(strings[&page.description(row).unwrap()], option.explain);
            assert_eq!(page.sideways(row, true), None);
            assert_eq!(page.press(row), Chosen::Open(crate::ui_kit::picker::NAME));
            let pick = crate::ui_kit::picker::current().unwrap();
            assert_eq!(pick.title, option.label.to_uppercase());
            assert_eq!(pick.current, if i == 0 { 0 } else { 2 });
            assert_eq!(pick.description, option.explain);
            let choice = pick.values.iter().position(|v| v == "Halo 2").unwrap();
            (pick.set)(choice);
            assert_eq!(cells(row), (option.label, "Halo 2"));
            assert_eq!(page.spec().rows[i + 1].shown_value().as_deref(), Some("Halo 2"));
        }
        assert_eq!(page.press(-1), Chosen::Nothing);
        assert_eq!(page.press(9), Chosen::Nothing);
        for row in MULTIPLAYER.iter().filter(|row| **row != &PHYSICS) {
            assert_eq!(current_label(&store, row), "Native");
        }
        assert_eq!(current_label(&store, &PHYSICS), "Halo 2", "the match's one physics");
    }

    #[test]
    fn the_physics_row_is_one_value_on_both_pages() {
        let _g = crate::sandbox::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let store = Arc::new(Store::defaults(DEFS));
        install_switches(&store);
        let at = |list: &[&OptionRow]| list.iter().position(|row| *row == &PHYSICS).unwrap();
        let campaign = CampaignPage(Arc::clone(&store));
        let mp = page(Arc::clone(&store));
        let shown = || {
            let row = campaign.spec().rows[at(CAMPAIGN) + 1].shown_value();
            assert_eq!(mp.spec().rows[at(MULTIPLAYER)].shown_value(), row);
            row.unwrap()
        };
        for (i, label) in [(1, "Halo 1"), (2, "Halo 2"), (3, "Halo 3"), (0, "The level's own")] {
            choose(&store, &PHYSICS, i);
            assert_eq!(shown(), label);
            let mix = crate::setting_defs::sandbox_mix(&store);
            assert_eq!(mix.for_campaign().physics, mix.for_multiplayer().physics);
        }
        // Either page's All sets every row it lists, this one too.
        choose(&store, &CAMPAIGN_SANDBOX, 1);
        assert_eq!(shown(), "Halo 1");
        choose(&store, &SANDBOX, 2);
        assert_eq!(shown(), "Halo 2");
        assert_eq!(current_label(&store, &CAMPAIGN_SANDBOX), "Custom");
        crate::sandbox::set("native");
    }

    #[test]
    fn ai_characters_filter_unavailable_games() {
        let s = Arc::new(Store::defaults(DEFS));
        let offers = |id: &str, _| matches!(id, "sandbox" | "native" | "halo2");
        let pick = pick_with(&s, &AI_CHARACTERS, &offers);
        assert_eq!(pick.values, ["Native", "Halo 2"]);
        assert_eq!(pick.current, 0);
        (pick.set)(1);
        assert_eq!(current_label(&s, &AI_CHARACTERS), "Halo 2");

        let none = |id: &str, _| matches!(id, "sandbox" | "native");
        let held = pick_with(&s, &AI_CHARACTERS, &none);
        assert_eq!(held.values, ["Native", "Halo 2"]);
        assert_eq!(held.current, 1);
        (held.set)(0);
        assert_eq!(pick_with(&s, &AI_CHARACTERS, &none).values, ["Native"]);
    }

    /// The multiplayer page is the shared settings dialog: its row is
    /// [`MULTIPLAYER`]'s, its name and its choice alone in Quick Options'
    /// two columns, its header the same whatever has the focus, and the
    /// focused row's help under the rows.
    #[test]
    fn the_multiplayer_page_is_the_shared_settings_dialog() {
        use crate::ui_kit::dialog::{DialogBase, SETTINGS_HELP_TEXT};
        use crate::ui_kit::spec::{Describe, ScreenSpec, ValueStyle};
        let d = doc();
        let keys: Vec<&str> = d.rows.values().filter_map(|r| r.setting.as_deref()).collect();
        let options: Vec<&str> = MULTIPLAYER.iter().map(|r| r.def.key).collect();
        assert_eq!(keys, options, "a row per multiplayer option, in order");
        for (r, o) in d.rows.values().zip(MULTIPLAYER) {
            assert_eq!(r.text, o.label);
            assert_eq!(r.explain.as_deref(), Some(o.explain), "{}: the Skulls page says the same", o.label);
        }
        let p = page(Arc::new(Store::defaults(DEFS)));
        assert!(p.slots() <= PAGE_IDS.len);
        let s = p.spec();
        assert_eq!(s.style, ValueStyle::Setting);
        let dialog = s.dialog.as_ref().expect("a dialog");
        assert_eq!(dialog.base, DialogBase::QuickOptions);
        assert_eq!(dialog.rows, s.rows);
        assert_eq!(s.description.map(|b| b.rect), Some(SETTINGS_HELP_TEXT.rect));
        let (label, value) = s.rows[0].cells(s.style);
        assert_eq!((label.as_str(), value.as_deref()), ("All", Some("Native")));
        assert_eq!(s.help, None, "no page line in place of the rows'");
        let caller = d.settings.clone().and_then(|s| s.caller).expect("a caller");
        assert_eq!(caller.label, "Sandbox Options");
        for (row, r) in d.rows.values().enumerate() {
            let focused = ScreenSpec {
                focus: row,
                ..s.clone()
            };
            assert_eq!(focused.description_text(), r.help.clone());
            assert!(Rows::description(&p, row as i16).is_some_and(|id| PAGE_IDS.owns(id)));
        }
        assert_eq!(Rows::description(&p, MULTIPLAYER.len() as i16), None);
        // The Game Setup row's text and help are the page's own slots.
        assert_ne!(p.row_label_id(), p.title());
        assert!(p.row_help_id().is_some_and(|id| PAGE_IDS.owns(id)));
    }

    /// Every option has an explanation for the value picker that is
    /// player copy and fits its block.
    #[test]
    fn every_option_has_real_picker_copy() {
        use crate::ui_kit::dialog::PICKER_HELP_TEXT;
        use crate::ui_kit::spec::{fallback, wrap};
        let width = i32::from(PICKER_HELP_TEXT.rect[3]) - i32::from(PICKER_HELP_TEXT.rect[1]);
        let height = i32::from(PICKER_HELP_TEXT.rect[0]) - i32::from(PICKER_HELP_TEXT.rect[2]);
        for r in CAMPAIGN.iter().chain(MULTIPLAYER) {
            let e = r.explain;
            assert!(!e.is_empty(), "{}", r.label);
            assert!(e.encode_utf16().count() <= crate::ui_kit::settings::EXPLAIN_UNITS, "{}: {e}", r.label);
            let lines = wrap(e, width, &fallback::width).len() as i32;
            assert!(lines * fallback::LINE <= height, "{}: {lines} lines", r.label);
            let lower = e.to_lowercase();
            for bad in ["docs/", "todo", "placeholder", "lorem", "tbd"] {
                assert!(!lower.contains(bad), "{}: {e}", r.label);
            }
        }
    }

    /// Left and right step through the choices, A opens the value picker
    /// whose choice is saved too; a store loaded again has it.
    #[test]
    fn stepping_saves_and_a_new_run_reads_it() {
        use crate::ui_kit::spec::Describe;
        let dir = scratch("step");
        let s = Arc::new(store_at(&dir));
        let p = page(Arc::clone(&s));
        let value = |row: usize| {
            let spec = p.spec();
            spec.rows[row].cells(spec.style).1.unwrap_or_default()
        };
        assert_eq!(value(0), "Native");
        let line = p.sideways(0, true).unwrap();
        assert!(line.contains("game.sandbox"), "{line}");
        assert_eq!(value(0), "Halo 1");
        assert_eq!(p.press(0), Chosen::Open(crate::ui_kit::picker::NAME));
        let pick = crate::ui_kit::picker::current().expect("the picker's pick");
        assert_eq!(pick.title, "ALL");
        assert_eq!(pick.values, ["Native", "Halo 1", "Halo 2", "Halo 3"]);
        assert_eq!(pick.current, 1);
        assert_eq!(pick.description, SANDBOX.explain);
        assert!((pick.set)(2).contains("game.sandbox -> Halo 2"));
        let again = store_at(&dir);
        assert_eq!(crate::setting_defs::game_sandbox(&again), "halo2");
        assert_eq!(p.press(MULTIPLAYER.len() as i16), Chosen::Nothing, "no such row");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The sandbox in force follows the axes at boot and on every change;
    /// the preset and the axes keep each other in step.
    #[test]
    fn the_sandbox_follows_each_choice() {
        let _g = crate::sandbox::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch("switch");
        let s = Arc::new(store_at(&dir));
        install_switches(&s);
        assert_eq!(crate::sandbox::get(), "native");
        let id = |g: &str, c: &str| {
            format!("mix:hud={g},weapons={g},vehicles={g},bipeds={g},gameplay={g},campaign={c},campaign_gameplay={c}")
        };
        step(&s, &SANDBOX);
        assert_eq!(crate::sandbox::get(), id("halo1", "native"));
        assert_eq!(current_label(&s, &HUD), "Halo 1", "the preset set the axes");
        assert_eq!(current_label(&s, &BIPEDS), "Halo 1");
        assert_eq!(current_label(&s, &GAMEPLAY), "Halo 1");
        for row in CAMPAIGN[1..].iter().filter(|row| **row != &PHYSICS) {
            assert_eq!(current_label(&s, row), "Native", "{}: the preset leaves the campaign's", row.label);
        }
        // The one physics is the campaign's too, so its All is a mix.
        assert_eq!(current_label(&s, &PHYSICS), "Halo 1");
        assert_eq!(current_label(&s, &CAMPAIGN_SANDBOX), "Custom");
        step(&s, &SANDBOX);
        assert_eq!(crate::sandbox::get(), id("halo2", "native"));
        step(&s, &SANDBOX);
        assert_eq!(crate::sandbox::get(), id("halo3", "native"));
        step(&s, &SANDBOX);
        assert_eq!(crate::sandbox::get(), "native", "wraps");
        assert_eq!(current_label(&s, &WEAPONS), "Native");
        assert_eq!(current_label(&s, &CAMPAIGN_SANDBOX), "Native", "the physics is the level's own again");
        // An axis alone makes the preset Custom and a mix the id in force.
        choose(&s, &VEHICLES, 3);
        assert_eq!(current_label(&s, &SANDBOX), "Custom");
        assert_eq!(
            crate::sandbox::get(),
            "mix:hud=native,weapons=native,vehicles=halo3,bipeds=native,gameplay=native,campaign=native"
        );
        choose(&s, &VEHICLES, 0);
        assert_eq!(current_label(&s, &SANDBOX), "Native", "the axes agree again");
        assert_eq!(crate::sandbox::get(), "native");
        crate::sandbox::set("native");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A multiplayer mix leaves the campaign preset alone.
    #[test]
    fn campaign_all_ignores_a_multiplayer_mix() {
        let _g = crate::sandbox::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let s = Arc::new(Store::defaults(DEFS));
        install_switches(&s);
        let names: Vec<&str> = choices(&CAMPAIGN_SANDBOX).iter().filter(|c| c.name != "custom").map(|c| c.label).collect();
        assert_eq!(names, ["Native", "Halo 1", "Halo 2", "Halo 3"]);
        assert_eq!(pick(&s, &CAMPAIGN_SANDBOX).values, names);
        choose(&s, &HUD, 2);
        assert_eq!(current_label(&s, &SANDBOX), "Custom");
        let held = pick(&s, &CAMPAIGN_SANDBOX);
        assert_eq!((held.values.len(), held.current), (4, 0), "the campaign's row is untouched");
        assert!(!CAMPAIGN_SANDBOX.explain.contains("Custom"));
        choose(&s, &CAMPAIGN_SANDBOX, 1);
        assert_eq!(current_label(&s, &SANDBOX), "Custom", "the preset does not follow the campaign's");
        assert!(crate::sandbox::get().ends_with("gameplay=native,campaign=halo1,campaign_gameplay=halo1,physics=halo1"));
        crate::sandbox::set("native");
    }

    #[test]
    fn all_resets_the_same_game_and_ai_choices_are_independent_across_modes() {
        use crate::setting_defs::sandbox_mix;
        let _g = crate::sandbox::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch("ai-mix");
        let store = Arc::new(store_at(&dir));
        install_switches(&store);
        let mp = page(Arc::clone(&store));
        let select = |row, name| {
            assert_eq!(mp.press(row), Chosen::Open(crate::ui_kit::picker::NAME));
            let p = crate::ui_kit::picker::current().unwrap();
            (p.set)(p.values.iter().position(|v| v == name).unwrap());
        };
        select(0, "Halo 2");
        select(7, "Halo 1");
        choose(&store, &CAMPAIGN_SANDBOX, 1);
        choose(&store, &AI_CHARACTERS, 3);
        for row in [ &SANDBOX, &CAMPAIGN_SANDBOX ] {
            assert_eq!(current_label(&store, row), "Custom");
        }
        let saved = sandbox_mix(&store_at(&dir));
        assert_eq!(saved, sandbox_mix(&store));
        let campaign = saved.for_campaign();
        assert_eq!(campaign.bipeds, "halo1");
        assert_eq!(campaign.characters, "halo3");
        let multiplayer = saved.for_multiplayer();
        assert_eq!(multiplayer.bipeds, "halo2");
        assert_eq!(multiplayer.characters, "halo1");
        choose(&store, &CAMPAIGN_SANDBOX, 1);
        assert_eq!(sandbox_mix(&store).for_campaign().id(), "halo1");
        assert_eq!(sandbox_mix(&store).for_multiplayer(), multiplayer);
        select(0, "Halo 2");
        assert_eq!(sandbox_mix(&store).for_multiplayer().id(), "halo2");
        assert_eq!(sandbox_mix(&store_at(&dir)), sandbox_mix(&store));
        crate::sandbox::set("native");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sandbox_picker_requires_the_current_modes_player_only_for_all_and_player() {
        use vfs::level_map::SandboxOffer;
        let sources = [
            SandboxOffer { id: "halo1".into(), campaign_player: true, multiplayer_player: false },
            SandboxOffer { id: "halo2".into(), campaign_player: true, multiplayer_player: true },
            SandboxOffer { id: "halo3".into(), campaign_player: false, multiplayer_player: true },
        ];
        let offers: Arc<Offers> = Arc::new(move |id, mode| crate::sandbox::offers_in(Some(&sources), id, mode));
        let store = Arc::new(Store::defaults(DEFS));
        let all = |row: &OptionRow| [if row == &PHYSICS { "The level's own" } else { "Native" }, "Halo 1", "Halo 2", "Halo 3"];
        for row in CAMPAIGN.iter().copied() {
            let pick = pick_with(&store, row, &*offers);
            if row == &CAMPAIGN_SANDBOX || row == &CAMPAIGN_BIPEDS {
                assert_eq!(pick.values, ["Native", "Halo 1", "Halo 2"], "{}", row.label);
            } else {
                assert_eq!(pick.values, all(row), "{}", row.label);
            }
        }
        let page = page_with(Arc::clone(&store), Arc::clone(&offers));
        for (i, row) in MULTIPLAYER.iter().copied().enumerate() {
            assert_eq!(page.press(i as i16), Chosen::Open(crate::ui_kit::picker::NAME));
            let pick = crate::ui_kit::picker::current().unwrap();
            if row == &SANDBOX || row == &BIPEDS {
                assert_eq!(pick.values, ["Native", "Halo 2", "Halo 3"], "{}", row.label);
            } else {
                assert_eq!(pick.values, all(row), "{}", row.label);
            }
        }

        // The filtered choices must still write the original setting indices.
        let player = MULTIPLAYER.iter().position(|r| *r == &BIPEDS).unwrap() as i16;
        page.sideways(player, true).unwrap();
        assert_eq!(current_label(&store, &BIPEDS), "Halo 2");
        choose(&store, &CAMPAIGN_BIPEDS, 2);
        step_with(&store, &CAMPAIGN_BIPEDS, &*offers);
        assert_eq!(current_label(&store, &CAMPAIGN_BIPEDS), "Native");
    }

    /// A level's build refuses a sandbox the set does not offer, so no
    /// Sandbox row lists one: not the page's rows (left, right and the
    /// value picker), not the campaign's picker. A held one stays listed
    /// until it is changed away from.
    #[test]
    fn sandbox_rows_list_only_the_offered_sandboxes() {
        let set = |id: &str, _| id != "halo3";
        let s = Arc::new(Store::defaults(DEFS));
        let p = page_with(Arc::clone(&s), Arc::new(set));
        let weapons = MULTIPLAYER.iter().position(|r| r.def.key == WEAPONS.def.key).unwrap() as i16;
        assert_eq!(p.press(weapons), Chosen::Open(crate::ui_kit::picker::NAME));
        let pick = crate::ui_kit::picker::current().expect("the picker's pick");
        assert_eq!(pick.values, ["Native", "Halo 1", "Halo 2", "Campaign Evolved tuning"], "no Halo 3: the set has no halo3 sandbox");
        assert!((pick.set)(2).contains("game.sandbox.weapons -> Halo 2"));
        assert_eq!(current_label(&s, &WEAPONS), "Halo 2");
        // Right from Halo 2 skips Halo 3 and reaches the installed tuning
        // choice. Its persisted value is 6, independently of this list index.
        p.sideways(weapons, true).unwrap();
        assert_eq!(current_label(&s, &WEAPONS), "Campaign Evolved tuning");
        assert_eq!(s.get(WEAPONS.def.key), Some(Value::Int(6)));
        p.sideways(weapons, true).unwrap();
        assert_eq!(current_label(&s, &WEAPONS), "Native");
        assert_eq!(p.press(0), Chosen::Open(crate::ui_kit::picker::NAME));
        let preset = crate::ui_kit::picker::current().unwrap();
        assert_eq!(preset.values, ["Native", "Halo 1", "Halo 2"]);
        // A held Halo 3 (an older choice) is shown and listed, and goes
        // once changed away from.
        s.set(GAME_SANDBOX_VEHICLES.key, Value::Int(choices(&VEHICLES)[3].value)).unwrap();
        let vehicles = MULTIPLAYER.iter().position(|r| r.def.key == VEHICLES.def.key).unwrap() as i16;
        assert_eq!(p.press(vehicles), Chosen::Open(crate::ui_kit::picker::NAME));
        let held = crate::ui_kit::picker::current().unwrap();
        assert_eq!(held.values, ["Native", "Halo 1", "Halo 2", "Halo 3"]);
        assert_eq!(held.current, 3);
        (held.set)(0);
        assert_eq!(p.press(vehicles), Chosen::Open(crate::ui_kit::picker::NAME));
        assert_eq!(crate::ui_kit::picker::current().unwrap().values, ["Native", "Halo 1", "Halo 2"]);
        // The campaign's picker and stepping keep to the set too.
        let camp = pick_with(&s, &CAMPAIGN_SANDBOX, &set);
        assert_eq!(camp.values, ["Native", "Halo 1", "Halo 2"]);
        assert!((camp.set)(2).contains("Halo 2"));
        step_with(&s, &CAMPAIGN_SANDBOX, &set);
        assert_eq!(current_label(&s, &CAMPAIGN_SANDBOX), "Native", "Halo 2 wraps past Halo 3");
        // Only Native when no store level is served.
        let none = |id: &str, _| id == "native" || id == "custom";
        assert_eq!(pick_with(&s, &CAMPAIGN_SANDBOX, &none).values, ["Native"]);
    }
}
