//! The sandbox a level is played in, as the "Sandbox" rows on the pregame
//! screens (docs/games/h1/asset-store.md, "Settings").
//!
//! Skulls opens the campaign list ([`CampaignPage`]). The first row opens
//! Review Mission. A on a setting opens a value picker. Multiplayer uses
//! a separate settings dialog
//! ([`page`]) over Game Setup, with sideways steps as well as the picker.
//! Both read the installed games from [`crate::sandbox::offers`]. Every
//! choice is saved at once and applies at the next level load.

use std::sync::Arc;

use settings::{Choice, Def, Kind, Store, Value};

use crate::setting_defs::{
    GAME_SANDBOX, GAME_SANDBOX_BIPEDS, GAME_SANDBOX_CAMPAIGN, GAME_SANDBOX_CHARACTERS,
    GAME_SANDBOX_CAMPAIGN_BIPEDS, GAME_SANDBOX_CAMPAIGN_GAMEPLAY, GAME_SANDBOX_CAMPAIGN_HUD,
    GAME_SANDBOX_CAMPAIGN_VEHICLES, GAME_SANDBOX_CAMPAIGN_WEAPONS,
    GAME_SANDBOX_GAMEPLAY, GAME_SANDBOX_HUD, GAME_SANDBOX_VEHICLES, GAME_SANDBOX_WEAPONS,
};
use crate::list_class::{ListClass, ListLayout, Rows, TextBlock};
use crate::skulls_menu::{self, RowLegend};
use crate::ui::{Chosen, LABEL_SLOT, VALUE_SLOT};
use crate::ui_kit::spec::{Describe, ListPlace, ScreenSpec};
use crate::ui_kit::ids::{self, Family};
use crate::ui_kit::screen::KitScreen;
use crate::ui_kit::settings::Bindings;

/// The campaign page's title, row labels, descriptions and choices.
pub const IDS: Family = ids::family("h1 options");
/// The multiplayer page's string ids ([`page`]).
pub const PAGE_IDS: Family = ids::family("h1-options");

/// One option: a setting of a few choices.
pub struct OptionRow {
    pub def: &'static Def,
    /// The row's name, before its value ("Sandbox: Halo 1").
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

/// The preset: choosing one sets every axis to it; Custom is the axes
/// differing (`crate::sandbox::install`).
pub static SANDBOX: OptionRow = OptionRow {
    def: &GAME_SANDBOX,
    label: "Sandbox",
    explain: "Which game's parts this level plays with. Native keeps its own \
              game's; Halo 1, Halo 2 or Halo 3 swaps in that game's; Custom sets \
              each part below. From the next load.",
};

pub static GAMEPLAY: OptionRow = OptionRow {
    def: &GAME_SANDBOX_GAMEPLAY,
    label: "Gameplay",
    explain: "Whose movement, physics, damage and health this level plays with. \
              Halo 1: no health regeneration, health packs and a meter. Halo 2 \
              and 3: shields over recharging health. From the next load.",
};

/// Selecting a new base changes the parts set to Follow Sandbox.
pub static CAMPAIGN_SANDBOX: OptionRow = OptionRow {
    def: &GAME_SANDBOX_CAMPAIGN,
    label: "Sandbox",
    explain: "Choose the base game for this mission. Native uses the level's own game. \
              Parts set to Follow Sandbox use this choice.",
};

pub static CAMPAIGN_HUD: OptionRow = OptionRow {
    def: &GAME_SANDBOX_CAMPAIGN_HUD,
    label: "HUD",
    explain: "Choose the display and HUD alerts. Follow Sandbox uses the base game. \
              Native keeps the level's own HUD.",
};

pub static CAMPAIGN_GAMEPLAY: OptionRow = OptionRow {
    def: &GAME_SANDBOX_CAMPAIGN_GAMEPLAY,
    label: "Gameplay",
    explain: "Choose the rules for movement, physics, damage and health. Follow Sandbox \
              uses the base game. Native keeps the level's own rules.",
};

pub static CAMPAIGN_BIPEDS: OptionRow = OptionRow {
    def: &GAME_SANDBOX_CAMPAIGN_BIPEDS,
    label: "Player",
    explain: "Choose the player model. Follow Sandbox uses the base game. Native keeps \
              the level's own player model.",
};

pub static CAMPAIGN_WEAPONS: OptionRow = OptionRow {
    def: &GAME_SANDBOX_CAMPAIGN_WEAPONS,
    label: "Weapons",
    explain: "Choose the weapons and equipment. Follow Sandbox uses the base game. \
              Native keeps the level's own weapons.",
};

pub static CAMPAIGN_VEHICLES: OptionRow = OptionRow {
    def: &GAME_SANDBOX_CAMPAIGN_VEHICLES,
    label: "Vehicles",
    explain: "Choose the vehicles. Follow Sandbox uses the base game. Native keeps \
              the level's own vehicles.",
};

pub static AI_CHARACTERS: OptionRow = OptionRow {
    def: &GAME_SANDBOX_CHARACTERS,
    label: GAME_SANDBOX_CHARACTERS.label,
    explain: "Choose the AI characters. Follow Sandbox uses the base game. Native keeps \
              the level's own characters.",
};

pub static HUD: OptionRow = OptionRow {
    def: &GAME_SANDBOX_HUD,
    label: "HUD",
    explain: "Which game's HUD style, HUD alarms and announcer this level \
              plays with. Native keeps the level's own game's. From the next load.",
};

pub static WEAPONS: OptionRow = OptionRow {
    def: &GAME_SANDBOX_WEAPONS,
    label: "Weapons",
    explain: "Which game's weapons, equipment, grenades and first-person arms \
              this level plays with. Native keeps the level's own game's. From the next load.",
};

pub static VEHICLES: OptionRow = OptionRow {
    def: &GAME_SANDBOX_VEHICLES,
    label: "Vehicles",
    explain: "Which game's vehicles this level plays with. Native keeps the \
              level's own game's. From the next load.",
};

pub static BIPEDS: OptionRow = OptionRow {
    def: &GAME_SANDBOX_BIPEDS,
    label: "Bipeds",
    explain: "Which game's player units, characters, health and falling damage \
              this level plays with. Native keeps the level's own game's. From the next load.",
};

/// The base game followed by each independent campaign choice, in page order.
pub static CAMPAIGN: &[&OptionRow] = &[
    &CAMPAIGN_SANDBOX, &CAMPAIGN_HUD, &CAMPAIGN_GAMEPLAY, &CAMPAIGN_BIPEDS,
    &AI_CHARACTERS, &CAMPAIGN_WEAPONS, &CAMPAIGN_VEHICLES,
];
/// The multiplayer dialog's rows in document order.
pub static MULTIPLAYER: &[&OptionRow] = &[&SANDBOX, &GAMEPLAY, &HUD, &WEAPONS, &VEHICLES, &BIPEDS];

/// `row`'s choices, in order.
pub fn choices(row: &OptionRow) -> &'static [Choice] {
    match row.def.kind {
        Kind::Choice(c) => c,
        _ => panic!("{}: an option row is a choice", row.def.key),
    }
}

pub const CAMPAIGN_SCREEN: &str = "skulls.sandbox";
const TITLE: &str = "SANDBOX";
const TITLE_ID: u32 = IDS.base;
const MAX_CHOICES: u32 = 5;
const PER_ROW: u32 = 2 + MAX_CHOICES;
const _: () = assert!(1 + PER_ROW * CAMPAIGN.len() as u32 <= IDS.len);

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

/// Controls' two columns leave room for both AI Characters and Follow
/// Sandbox. Extend the six embedded items so every choice stays visible.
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
            return Chosen::Push(crate::skulls_screen::start::SCREEN);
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
            .press(crate::ui_kit::spec::Press::Open(crate::skulls_screen::start::SCREEN.into()))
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

/// The index of `row`'s choice in `store`.
pub fn current(store: &Store, row: &OptionRow) -> usize {
    let v = match store.get(row.def.key) {
        Some(Value::Int(v)) => v,
        _ => match row.def.default {
            Value::Int(v) => v,
            _ => 0,
        },
    };
    choices(row).iter().position(|c| c.value == v).unwrap_or(0)
}

/// The name of `row`'s choice in `store` ("Halo 1").
pub fn current_label(store: &Store, row: &OptionRow) -> &'static str {
    choices(row)[current(store, row)].label
}

/// Sets `row` to its choice `i`, saved at once; what to log.
pub fn choose(store: &Store, row: &OptionRow, i: usize) -> String {
    let c = &choices(row)[i.min(choices(row).len() - 1)];
    match store.set(row.def.key, Value::Int(c.value)) {
        Ok(o) if !o.changed => format!(
            "h1 options: {} stays {}",
            row.def.key,
            current_label(store, row)
        ),
        Ok(o) => match o.not_saved {
            None => format!("h1 options: {} -> {}", row.def.key, c.label),
            Some(why) => format!("h1 options: {} -> {}; not saved: {why}", row.def.key, c.label),
        },
        Err(e) => format!("h1 options: {}: {e}", row.def.key),
    }
}

/// Whether `row` lists choice `c` under `offers` (`crate::sandbox::offers`:
/// the sandbox ids the set offers).
fn offered(c: &Choice, offers: &dyn Fn(&str) -> bool) -> bool {
    offers(c.name)
}

/// Preserve the definition's indices even if an installed game is missing.
/// Keep a saved value visible until the player chooses another one.
fn listed(store: &Store, row: &OptionRow, offers: &dyn Fn(&str) -> bool) -> Vec<(usize, Choice)> {
    let held = current(store, row);
    choices(row)
        .iter()
        .copied()
        .enumerate()
        .filter(|(i, c)| *i == held || offered(c, offers))
        .collect()
}

/// Steps `row` to its next listed choice ([`listed`]), wrapping, saved at
/// once; what to log.
pub fn step(store: &Store, row: &OptionRow) -> String {
    step_with(store, row, &crate::sandbox::offers)
}

fn step_with(store: &Store, row: &OptionRow, offers: &dyn Fn(&str) -> bool) -> String {
    let list = listed(store, row, offers);
    let held = current(store, row);
    let at = list.iter().position(|(i, _)| *i == held).unwrap_or(0);
    choose(store, row, list[(at + 1) % list.len()].0)
}

/// Campaign picker with the current choice focused and help on the right.
pub fn pick(store: &Arc<Store>, row: &'static OptionRow) -> crate::ui_kit::picker::Pick {
    pick_with(store, row, &crate::sandbox::offers)
}

fn pick_with(store: &Arc<Store>, row: &'static OptionRow, offers: &dyn Fn(&str) -> bool) -> crate::ui_kit::picker::Pick {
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
/// A Sandbox row lists only the sandboxes the set offers
/// (`crate::sandbox::offers`), which every level's build checks each axis
/// against: Native, Custom and those the store has tags for.
pub fn page(store: Arc<Store>) -> KitScreen {
    page_with(store, Arc::new(crate::sandbox::offers))
}

fn page_with(store: Arc<Store>, offers: Arc<dyn Fn(&str) -> bool + Send + Sync>) -> KitScreen {
    let mut binds = Bindings::new();
    for row in MULTIPLAYER.iter().copied() {
        let offers = Arc::clone(&offers);
        binds = binds.offer(row.def.key, move |v| match v {
            Value::Int(v) => choices(row).iter().find(|c| c.value == *v).is_some_and(|c| offered(c, &*offers)),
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
        assert_eq!(
            names(MULTIPLAYER),
            ["Sandbox", "Gameplay", "HUD", "Weapons", "Vehicles", "Bipeds"]
        );
        assert_eq!(
            names(CAMPAIGN),
            ["Sandbox", "HUD", "Gameplay", "Player", "AI Characters", "Weapons", "Vehicles"]
        );
        for row in &CAMPAIGN[1..] {
            assert_eq!(current_label(&s, row), "Follow Sandbox");
            assert_eq!(
                choices(row).iter().map(|c| c.name).collect::<Vec<_>>(),
                ["sandbox", "native", "halo1", "halo2", "halo3"]
            );
        }
        assert_eq!(CAMPAIGN[0].def.key, "game.sandbox.campaign");
        assert!(!choices(CAMPAIGN[0]).iter().any(|c| c.name == "custom"));
        for r in CAMPAIGN.iter().chain(MULTIPLAYER) {
            assert_eq!(current(&s, r), 0, "{}", r.label);
        }
        assert_eq!(current_label(&s, &AI_CHARACTERS), "Follow Sandbox");
        assert_eq!(current(&s, &SANDBOX), 0);
        assert_eq!(current_label(&s, &SANDBOX), "Native");
        let names: Vec<&str> = choices(&SANDBOX).iter().map(|c| c.name).collect();
        assert_eq!(names, ["native", "halo1", "halo2", "halo3", "custom"], "the sandbox ids");
        let axis: Vec<&str> = choices(&HUD).iter().map(|c| c.name).collect();
        assert_eq!(axis, ["native", "halo1", "halo2", "halo3"], "an axis has no custom");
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
        assert_eq!(page.count(), 8);
        assert_eq!(page.press(0), Chosen::Push(crate::skulls_screen::start::SCREEN));
        assert_eq!(page.texts(0), [(LABEL_SLOT, skulls_menu::REVIEW_ID)]);
        assert_eq!(page.description(0), Some(skulls_menu::REVIEW_DESCRIPTION_ID));
        assert_eq!(page.focused_footer(Some(0)), Some(skulls_menu::REVIEW_FOOTER_ID));
        for (i, option) in CAMPAIGN.iter().enumerate() {
            let row = i as i16 + 1;
            assert_eq!(page.focused_footer(Some(row)), Some(skulls_menu::SETTING_FOOTER_ID));
            assert_eq!(cells(row), (option.label, if i == 0 { "Native" } else { "Follow Sandbox" }));
            assert_eq!(strings[&page.description(row).unwrap()], option.explain);
            assert_eq!(page.sideways(row, true), None);
            assert_eq!(page.press(row), Chosen::Open(crate::ui_kit::picker::NAME));
            let pick = crate::ui_kit::picker::current().unwrap();
            assert_eq!(pick.title, option.label.to_uppercase());
            assert_eq!(pick.current, 0);
            assert_eq!(pick.description, option.explain);
            let choice = pick.values.iter().position(|v| v == "Halo 2").unwrap();
            (pick.set)(choice);
            assert_eq!(cells(row), (option.label, "Halo 2"));
            assert_eq!(page.spec().rows[i + 1].shown_value().as_deref(), Some("Halo 2"));
        }
        assert_eq!(page.press(-1), Chosen::Nothing);
        assert_eq!(page.press(8), Chosen::Nothing);
        for row in MULTIPLAYER {
            assert_eq!(current_label(&store, row), "Native");
        }
    }

    #[test]
    fn ai_characters_filter_unavailable_games() {
        let s = Arc::new(Store::defaults(DEFS));
        let offers = |id: &str| matches!(id, "sandbox" | "native" | "halo2");
        let pick = pick_with(&s, &AI_CHARACTERS, &offers);
        assert_eq!(pick.values, ["Follow Sandbox", "Native", "Halo 2"]);
        assert_eq!(pick.current, 0);
        (pick.set)(2);
        assert_eq!(current_label(&s, &AI_CHARACTERS), "Halo 2");

        let none = |id: &str| matches!(id, "sandbox" | "native");
        let held = pick_with(&s, &AI_CHARACTERS, &none);
        assert_eq!(held.values, ["Follow Sandbox", "Native", "Halo 2"]);
        assert_eq!(held.current, 2);
        (held.set)(0);
        assert_eq!(pick_with(&s, &AI_CHARACTERS, &none).values, ["Follow Sandbox", "Native"]);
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
        assert_eq!((label.as_str(), value.as_deref()), ("Sandbox", Some("Native")));
        assert_eq!(s.help, None, "no page line in place of the rows'");
        let caller = d.settings.clone().and_then(|s| s.caller).expect("a caller");
        assert_eq!(caller.label, "Sandbox...");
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
        assert_eq!(pick.title, "SANDBOX");
        assert_eq!(pick.values, ["Native", "Halo 1", "Halo 2", "Halo 3", "Custom"]);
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
        assert_eq!(current_label(&s, &CAMPAIGN_SANDBOX), "Native", "the preset leaves the campaign's");
        step(&s, &SANDBOX);
        assert_eq!(crate::sandbox::get(), id("halo2", "native"));
        step(&s, &SANDBOX);
        assert_eq!(crate::sandbox::get(), id("halo3", "native"));
        step(&s, &SANDBOX);
        assert_eq!(current_label(&s, &SANDBOX), "Custom", "the fifth choice");
        assert_eq!(crate::sandbox::get(), id("halo3", "native"), "custom keeps the axes");
        step(&s, &SANDBOX);
        assert_eq!(crate::sandbox::get(), "native", "wraps");
        assert_eq!(current_label(&s, &WEAPONS), "Native");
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

    /// The campaign's Sandbox row is its own setting with no Custom, and a
    /// multiplayer mix leaves it alone.
    #[test]
    fn the_campaign_picker_has_no_custom_and_ignores_a_mix() {
        let _g = crate::sandbox::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let s = Arc::new(Store::defaults(DEFS));
        install_switches(&s);
        let names: Vec<&str> = choices(&CAMPAIGN_SANDBOX).iter().map(|c| c.label).collect();
        assert_eq!(names, ["Native", "Halo 1", "Halo 2", "Halo 3"]);
        assert_eq!(pick(&s, &CAMPAIGN_SANDBOX).values, names);
        choose(&s, &HUD, 2);
        assert_eq!(current_label(&s, &SANDBOX), "Custom");
        let held = pick(&s, &CAMPAIGN_SANDBOX);
        assert_eq!((held.values.len(), held.current), (4, 0), "the campaign's row is untouched");
        assert!(!CAMPAIGN_SANDBOX.explain.contains("Custom"));
        choose(&s, &CAMPAIGN_SANDBOX, 1);
        assert_eq!(current_label(&s, &SANDBOX), "Custom", "the preset does not follow the campaign's");
        assert!(crate::sandbox::get().ends_with("gameplay=native,campaign=halo1,campaign_gameplay=halo1"));
        crate::sandbox::set("native");
    }

    /// A level's build refuses a sandbox the set does not offer, so no
    /// Sandbox row lists one: not the page's rows (left, right and the
    /// value picker), not the campaign's picker. A held one stays listed
    /// until it is changed away from.
    #[test]
    fn sandbox_rows_list_only_the_offered_sandboxes() {
        let set = |id: &str| id != "halo3";
        let s = Arc::new(Store::defaults(DEFS));
        let p = page_with(Arc::clone(&s), Arc::new(set));
        let weapons = MULTIPLAYER.iter().position(|r| r.def.key == WEAPONS.def.key).unwrap() as i16;
        assert_eq!(p.press(weapons), Chosen::Open(crate::ui_kit::picker::NAME));
        let pick = crate::ui_kit::picker::current().expect("the picker's pick");
        assert_eq!(pick.values, ["Native", "Halo 1", "Halo 2"], "no Halo 3: the set has no halo3 sandbox");
        assert!((pick.set)(2).contains("game.sandbox.weapons -> Halo 2"));
        assert_eq!(current_label(&s, &WEAPONS), "Halo 2");
        // Right from Halo 2 wraps to Native, past Halo 3.
        p.sideways(weapons, true).unwrap();
        assert_eq!(current_label(&s, &WEAPONS), "Native");
        assert_eq!(p.press(0), Chosen::Open(crate::ui_kit::picker::NAME));
        let preset = crate::ui_kit::picker::current().unwrap();
        assert_eq!(preset.values, ["Native", "Halo 1", "Halo 2", "Custom"]);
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
        let none = |id: &str| id == "native" || id == "custom";
        assert_eq!(pick_with(&s, &CAMPAIGN_SANDBOX, &none).values, ["Native"]);
    }
}
