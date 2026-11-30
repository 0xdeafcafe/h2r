//! Our existing screens, described for the kit: the skulls pages, the
//! co-op screens, the sign-in prompt and the account menu
//! ([`Describe`]), each with a sample state for the checks and previews
//! ([`sample`], `h2 ui preview <screen>`).
//!
//! The descriptions read the screens' own rows (their string ids resolved
//! through the tables that serve them), so a check here is a check of
//! what the game is handed.

use std::sync::Arc;

use crate::coop_live::{self, FriendRows, HostRows, JoinRows, Lobby};
use crate::list_class::Rows;
use crate::skulls::{self, SKULLS, State};
use crate::skulls_menu::{self, Mode, SkullsScreen};
use crate::ui_kit::input::{Glyph, Input, Prompt};
use crate::ui_kit::page::{AccountPage, Driven, ListPage, Live, described};
use crate::ui_kit::spec::{Describe, ListPlace, Press, RowSpec, ScreenSpec, ValueStyle};

/// The skulls pages' own art: the level select's bracket for the list
/// ([`skulls_menu::FRAME`]) and the skull picture ([`skulls_menu::PICTURE`],
/// drawn untinted here).
pub fn skulls_art() -> Vec<crate::ui_kit::view::PaneArt> {
    use crate::list_class::PictureSpec;
    use crate::ui_kit::view::{Art, PaneArt};
    let art = |p: PictureSpec, size: [u16; 2]| PaneArt {
        art: Art::Screen {
            screen_id: p.screen_id as i16,
            pane: p.pane as u16,
            index: p.bitmap as u16,
            image: p.image,
        },
        at: p.at,
        size,
        depth: 0,
    };
    vec![
        art(skulls_menu::FRAME, skulls_menu::FRAME_SIZE),
        art(skulls_menu::PICTURE, [256, 256]),
    ]
}

/// A string the skulls pages serve.
fn skull_text(id: u32) -> Option<String> {
    skulls_menu::strings()
        .into_iter()
        .find(|(i, _)| *i == id)
        .map(|(_, t)| t.to_string())
}

impl Describe for SkullsScreen {
    /// Both pages, one design (docs/extensions/game/skulls.md "The page"): Start
    /// Level (campaign), the options, then the skulls; a row A changes is
    /// `components::row::pick` on the one-text skin ("Mythic: On"), a
    /// locked skull `components::row::disabled` (its name alone), each
    /// with its own legend ([`skulls_menu::RowLegend`]) and its help.
    fn spec(&self) -> ScreenSpec {
        use crate::skulls_menu::PageRow;
        use crate::ui_kit::components::row as kit_row;
        let title = skull_text(self.title()).unwrap_or_else(|| "?".into());
        let campaign = self.mode() == Mode::Campaign;
        let mut s = ScreenSpec::new(
            if campaign {
                crate::skulls_screen::SCREEN
            } else {
                "skulls.mp"
            },
            &title,
        );
        s.list = ListPlace::from(Some(skulls_menu::LIST_LAYOUT));
        s.style = ValueStyle::Inline;
        s.description = Some(skulls_menu::DESCRIPTION_TEXT.into());
        s.scrolls = true;
        s.art = skulls_art();
        s.content.row_help = true;
        s.content.required_icons.push("art.1".into());
        s.footer = true;
        // The screen's legend is its first row kind's: Start Level's on
        // the campaign page, a skull's on the multiplayer one. Each row
        // carries its own.
        let first = if campaign {
            skulls_menu::RowLegend::Start
        } else {
            skulls_menu::RowLegend::Setting
        };
        s.prompts = first.prompts();
        s.ids = vec![self.title(), first.id()];
        s.inputs = vec![Input::Up, Input::Down, Input::A, Input::B];
        let on_off = skulls_menu::VALUES;
        for row in 0..self.count() as i16 {
            let ids: Vec<u32> = self
                .texts(row)
                .into_iter()
                .map(|(_, id)| id)
                .chain(Rows::description(self, row))
                .collect();
            let skull = |i: usize, state: State, help: String| {
                let label = SKULLS[i].label;
                match state {
                    State::On => kit_row::pick(label, &on_off, 0),
                    State::Off => kit_row::pick(label, &on_off, 1),
                    State::Locked => kit_row::disabled(label),
                }
                .describe(&help)
            };
            let spec = if campaign {
                match self.page_row(row) {
                    Some(PageRow::Start) => RowSpec::action(skulls_menu::START)
                        .press(Press::Act)
                        .describe(skulls_menu::START_DESCRIPTION),
                    Some(PageRow::Option(o)) => {
                        let halo1 = crate::h1_options::is_halo1(&self.store(), o);
                        kit_row::pick(o.label, &["Halo 1", "Halo 2"], usize::from(!halo1))
                            .describe(&crate::h1_options::description(o))
                    }
                    Some(PageRow::Skull(i)) => {
                        let state = self.state(i);
                        skull(i, state, skulls_menu::help(i, state))
                    }
                    None => continue,
                }
            } else {
                let (r, state) = (row as usize, self.mp_state(row as usize));
                skull(crate::skulls_mp::MP[r].index, state, skulls_menu::mp_help(r, state))
            };
            let mut spec = spec.ids(&ids);
            spec.prompts = Some(self.row_prompts(row));
            s.rows.push(spec);
        }
        s
    }
}

/// The co-op screens' inputs: the list's, and the action on A, X, Start.
fn coop_inputs() -> Vec<Input> {
    vec![
        Input::Up,
        Input::Down,
        Input::A,
        Input::B,
        Input::X,
        Input::Start,
    ]
}

fn coop_spec(
    name: &str,
    title: String,
    rows: impl Iterator<Item = (String, String, Press)>,
) -> ScreenSpec {
    let mut s = ScreenSpec::new(name, &title);
    s.inputs = coop_inputs();
    s.prompts = coop_live::prompts(name);
    s.footer = true;
    for (label, value, press) in rows {
        let r = if value.is_empty() && press != Press::Nothing {
            RowSpec::action(&label)
        } else {
            RowSpec::info(&label, &value)
        };
        s.rows.push(r.press(press));
    }
    s
}

fn coop_title(rows: &dyn Rows, lobby: &Lobby) -> String {
    let id = rows.title();
    lobby
        .texts
        .get(id - coop_live::TEXT_ID_BASE)
        .unwrap_or_else(|| "?".into())
}

impl Describe for HostRows {
    fn spec(&self) -> ScreenSpec {
        use coop_live::{ROW_INVITE, ROW_START};
        let rows = (0..self.count() as i16).filter_map(|r| {
            let (l, v) = self.row_texts(r)?;
            let press = match r {
                ROW_INVITE => Press::Open(coop_live::FRIENDS.into()),
                ROW_START => Press::Act,
                coop_live::ROW_STATUS | coop_live::ROW_PING => Press::Nothing,
                _ => Press::Step,
            };
            Some((l, v, press))
        });
        let mut s = coop_spec(coop_live::SCREEN, coop_title(self, &self.0), rows);
        // Six rows in five shown: Start scrolls into view (seen in game,
        // 2026-11-16), and is meant to.
        s.scrolls = true;
        if self.0.ping().is_none() {
            s.content.unavailable_values.push(format!("row.{}.value", coop_live::ROW_PING));
        }
        s
    }
}

impl Describe for FriendRows {
    fn spec(&self) -> ScreenSpec {
        let rows = (0..self.count() as i16).filter_map(|r| {
            let (l, v) = self.row_texts(r)?;
            let press = if self.0.friend_row_has_action(r) { Press::Step } else { Press::Nothing };
            Some((l, v, press))
        });
        let mut s = coop_spec(coop_live::FRIENDS, coop_title(self, &self.0), rows);
        s.scrolls = true;
        if self.0.friend(0).is_none() {
            s.content.empty_text = Some("row.0.label".into());
        }
        s
    }
}

impl Describe for JoinRows {
    fn spec(&self) -> ScreenSpec {
        let rows = (0..self.count() as i16).filter_map(|r| {
            let (l, v) = self.row_texts(r)?;
            let press = match r {
                coop_live::JOIN_READY => Press::Act,
                _ => Press::Nothing,
            };
            Some((l, v, press))
        });
        let mut s = coop_spec(coop_live::JOIN, coop_title(self, &self.0), rows);
        // Ready, the sixth row, scrolls into view as the host's Start does.
        s.scrolls = true;
        if self.0.guest().is_none() {
            s.content.unavailable_values.extend((0..4).map(|i| format!("row.{i}.value")));
        }
        s
    }
}

/// The account menu ([`crate::account_screen`]): drawn in the stock
/// dialog today, described as the list it would be on the kit.
pub fn account_spec(a: &crate::account_screen::AccountScreen, now: i64) -> ScreenSpec {
    use crate::account_screen::{MENU, Step};
    let mut s = ScreenSpec::new("account", a.title());
    s.inputs = vec![Input::Up, Input::Down, Input::A, Input::B];
    // The sign-in prompt's block, its right edge held inside the title-safe
    // area (its own reaches 300, past it).
    let mut block: crate::ui_kit::spec::DescriptionBlock = crate::signin_screen::TEXT_BLOCK.into();
    block.rect[3] = block.rect[3].min(crate::ui_kit::layout::SAFE.right);
    s.description = Some(block);
    match &a.step {
        Step::Menu { focus } => {
            s.focus = *focus;
            s.rows = MENU.iter().map(|r| RowSpec::action(r)).collect();
            s.prompts = vec![
                Prompt::new(&[Glyph::A], "Select"),
                Prompt::new(&[Glyph::B], "Back"),
            ];
            // In the footer, not the description block: there it sat on
            // rows 1 and 2 (the first layout check's first finding).
            s.footer = true;
        }
        Step::ShowRecovery { .. } | Step::Done | Step::Error { .. } => {
            s.rows = vec![RowSpec::action(a.title()).describe(&a.text(now).replace("\r\n", "\n"))];
        }
        _ => {
            s.rows = vec![RowSpec::info(a.title(), "").describe(&a.text(now).replace("\r\n", "\n"))];
        }
    }
    s
}

/// The screens `h2 ui preview` knows, including the design specimens
/// and layout gallery. Append new screens to preserve existing ids.
pub const NAMES: [&str; 91] = [
    "forge.objects",
    "forge.properties",
    "forge.tools",
    "forge.settings",
    "forge.link",
    "forge.question",
    "forge.menu",
    "forge.controls",
    "forge.games",
    "forge.variants",
    "forge.variant",
    "campaigns",
    "skulls",
    "skulls.h1",
    "skulls.mp",
    "h1-options",
    "variant-more-options",
    crate::variant_quick::page::SCREEN,
    "coop",
    "coop.friends",
    "coop.join",
    "signin-code",
    "account",
    "kit.example",
    "kit.choices",
    "kit.dialog",
    "kit.dialog.large",
    crate::lab_takeover::SCREEN,
    crate::lab_takeover::ALONGSIDE_SCREEN,
    crate::lab_takeover::RUNNING_SCREEN,
    "clankers",
    crate::firefight::options::SCREEN,
    crate::clanker_card::SCREEN,
    "mods",
    "mods.pack",
    "mods.detail",
    crate::theater_ui::FILMS,
    crate::theater_ui::DETAIL,
    crate::theater_ui::OVERLAY,
    crate::theater_ui::PAUSE_MENU,
    "kit.picker",
    "kit.picker.game",
    MAP_VARIANT_PICKER,
    MODE_PICKER,
    MAP_PICKER_GROUPS,
    MAP_PICKER_SLAYER,
    MAP_PICKER_FIREFIGHT,
    MAP_PICKER_SIEGE,
    MAP_PICKER_VARIANTS,
    crate::custom_games::browser_filters::SCREEN,
    "design.title",
    "design.body",
    "design.panel-text",
    "design.description",
    "design.row.action",
    "design.row.value-inline",
    "design.row.value-column",
    "design.row.pick-inline",
    "design.row.setting",
    "design.row.info",
    "design.row.text",
    "design.row.disabled",
    "design.legend",
    "design.picker",
    "design.cells",
    "design.art",
    "design.focus",
    "layout.list",
    "layout.list.description",
    "layout.list.panel-edge",
    "layout.list.level-select",
    "layout.list.texts",
    "layout.dialog.settings",
    "layout.dialog.large",
    "layout.dialog.message",
    "layout.dialog.over-screen",
    "layout.code-entry",
    "layout.picker",
    "forge.map-limits",
    "forge.waves",
    "forge.rounds",
    "forge.round",
    "forge.wave",
    "forge.squads",
    "forge.squad",
    "forge.wave-problems",
    "forge.enemy-types",
    "kit.cards",
    crate::firefight::options::WAVE_SETS_SCREEN,
    "siege.variants",
    crate::forge_screens::OBJECT_ACTIONS_SCREEN,
];

/// The value picker as the Map Variant row opens it, with two usable map
/// variants and one that cannot be used (`crate::lobby_mode::map_variant_pick`).
pub const MAP_VARIANT_PICKER: &str = "kit.picker.map-variant";

/// The GAME MODE picker X opens in the pregame lobby, over the lobby
/// (docs/extensions/game/party-lobby.md, "Changing mode"; `crate::lobby_tabs::picker`).
pub const MODE_PICKER: &str = "kit.picker.mode";

/// The Select Map picker as Game Setup opens it: the groups (Halo 2, Map
/// Pack, Mods, Halo: CE), each opened with A
/// ([`crate::map_modes::sample_groups`]).
pub const MAP_PICKER_GROUPS: &str = "map.picker.groups";
/// A group's maps, for a lobby playing a game
/// type: every map of the group listed by name, those that play it first, the pane
/// listing the modes the focused map supports under its description, the
/// ones that do not play it refused ([`crate::map_modes`]).
pub const MAP_PICKER_SLAYER: &str = "map.picker.slayer";
pub const MAP_PICKER_FIREFIGHT: &str = "map.picker.firefight";
pub const MAP_PICKER_SIEGE: &str = "map.picker.siege";
/// The page A opens on a map with saved map variants, in a lobby playing
/// Siege: the map itself, then each variant, each with what it supports
/// ([`crate::map_modes::sample_page`]).
pub const MAP_PICKER_VARIANTS: &str = "map.picker.variants";

/// Every named state of screen `name` for the preview sheet: a list's
/// first, middle and last row focused; the sign-in prompt's pages
/// ([`crate::ui_kit::page::Page::states`]).
pub fn states(name: &str) -> Option<Vec<(String, ScreenSpec)>> {
    Some(live(name)?.specs())
}

/// Screen `name`'s named states as its Rust builds them: what the
/// converter reads (`crate::ui_kit::data::export`).
pub fn raw_states(name: &str) -> Option<Vec<(String, ScreenSpec)>> {
    Some(live(name)?.specs())
}

/// A sample of screen `name` in the state it opens in.
pub fn sample(name: &str) -> Option<ScreenSpec> {
    Some(live(name)?.spec())
}

/// Screen `name`'s page, live: the skulls pages for a profile with a few
/// skulls collected and one turned off, the co-op screens with no Live, the
/// sign-in prompt at its code page, the account menu, and the kit's
/// example. List screens step through their real classes
/// ([`ListPage`]): their rows write an in-memory profile store, never a
/// file.
pub fn live(name: &str) -> Option<Box<dyn Live>> {
    // A screen whose doc declares a card row or a floating menu is that
    // primitive's own page (docs/extensions/game/ui-screens.md, "Cards and the card
    // row", "The floating menu").
    if let Some(page) = crate::ui_kit::card::live(name).or_else(|| crate::ui_kit::floating::live(name)) {
        return Some(page);
    }
    match name {
        // The game's screens (`crate::forge_screens`).
        "forge.objects" | "forge.properties" | "forge.tools" | "forge.settings" | "forge.link"
        | "forge.question" | "forge.menu" | "forge.controls" | "forge.games"
        | "forge.variants" | "forge.variant" | "forge.map-limits" | "forge.waves"
        | "forge.rounds" | "forge.round" | "forge.wave" | "forge.squads" | "forge.squad"
        | "forge.wave-problems" | "forge.enemy-types" => {
            crate::forge_screens::pages::live(name)
        }
        "signin-code" => Some(Box::new(Driven::new(crate::signin_screen::SigninPage))),
        "account" => Some(Box::new(Driven::new(AccountPage))),
        "mods" | "mods.pack" | "mods.detail" => {
            use crate::mods_screen::spec::{Sample, preview::Preview};
            Some(Box::new(Preview::new(Sample::named(name)?)))
        }
        crate::theater_ui::FILMS | crate::theater_ui::DETAIL | crate::theater_ui::OVERLAY
        | crate::theater_ui::PAUSE_MENU => {
            crate::theater_ui::preview::live(name)
        }
        _ if name.starts_with("design.") || name.starts_with("layout.") => {
            crate::ui_kit::components::live(name)
        }
        // Quick Options for a script variant: Superbounce's rows, fewer
        // marks, a refusal (`crate::variant_quick::page::samples`).
        crate::variant_quick::page::SCREEN => Some(Box::new(crate::variant_quick::page::Samples::new())),
        _ => Some(Box::new(Driven::new(list_page(name)?))),
    }
}

/// The kit's choice rows as a dialog (docs/extensions/game/ui-builder.md "The Dialog
/// kind"): on the game's own settings dialog (the lobby's Quick Options,
/// `quick_options`) as the shared settings dialog its doc declares
/// (`kit.dialog`, `crate::ui_kit::settings`), as the Clankers and Halo 1
/// Options pages are, or on the large dialog, the one the game maps have
/// too (a pause menu's screen).
pub fn dialog_example(
    store: Arc<settings::Store>,
    base: crate::ui_kit::dialog::DialogBase,
) -> crate::ui_kit::screen::KitScreen {
    use crate::ui_kit::choice::example::{COUNT, LEVEL};
    use crate::ui_kit::dialog::DialogBase;
    match base {
        DialogBase::QuickOptions => crate::ui_kit::settings::screen(
            "kit-dialog",
            "kit.dialog",
            crate::ui_kit::ids::family("kit.dialog"),
            Some(store),
            crate::ui_kit::settings::Bindings::new(),
        )
        .unwrap_or_else(|e| panic!("{e}")),
        DialogBase::Large | DialogBase::ValuePicker => crate::ui_kit::screen::KitScreen::new(
            "kit-dialog-large",
            "kit.dialog.large",
            crate::ui_kit::ids::family("kit.dialog.large"),
        )
        .row(COUNT.row(Arc::clone(&store)))
        .row(LEVEL.row(store)),
    }
}

/// The value picker's sample: the kit's Count (nine values, so the list
/// scrolls past its six), 4 held, over the lobby's Game Setup as the
/// Clankers page's pickers are.
pub fn picker_sample() -> crate::ui_kit::picker::Pick {
    use crate::ui_kit::choice::example::{COUNT, store};
    let store = store();
    let values = COUNT.choices().into_iter().map(|(_, n)| n).collect();
    let current = COUNT.index(&store);
    crate::ui_kit::picker::Pick::new(
        COUNT.label,
        values,
        current,
        COUNT.description,
        Arc::new(move |i| COUNT.set(&store, i)),
    )
    .over(crate::ui_kit::view::Opener::GAME_SETUP_CLANKERS)
}

/// The picker screen `name` (`kit.picker` or `kit.picker.game`) as a game
/// offers it: titled `title`, with `rows` for its values, over the
/// setup dialog. A script's `offer_pick`/`pick_row` labels are the title
/// and rows (`rules::world::choice`). None for another screen or no rows.
pub fn live_offer(name: &str, title: &str, rows: &[String]) -> Option<Box<dyn Live>> {
    if !matches!(name, "kit.picker" | "kit.picker.game") || rows.is_empty() {
        return None;
    }
    let pick = crate::ui_kit::picker::Pick::new(title, rows.to_vec(), 0, "", Arc::new(|_| String::new()))
        .over(crate::ui_kit::view::Opener::GAME_SETUP_CLANKERS);
    crate::ui_kit::picker::offer_list(pick)?;
    let p = Arc::new(crate::ui_kit::picker::Picker::new(name == crate::ui_kit::picker::GAME_NAME));
    Some(Box::new(Driven::new(ListPage::new(p.class(), described(&p)))))
}

/// The lobby's pickers' samples: [`MAP_VARIANT_PICKER`], Original and
/// three map variants, the second usable one held and the last unusable; [`MODE_PICKER`], the GAME MODE picker X
/// opens (`crate::lobby_tabs::picker::pick`) for the leader of an Xbox
/// Live custom game lobby with every mode on, Custom Games held. Their
/// choices write nothing.
pub fn lobby_pick_sample(name: &str) -> Option<crate::ui_kit::picker::Pick> {
    match name {
        MAP_VARIANT_PICKER => {
            use crate::lobby_mode::VariantEntry;
            let usable = |file: &str, name: &str, detail: &str| VariantEntry {
                file: file.into(),
                name: name.into(),
                sentence: None,
                detail: detail.into(),
                id: None,
                suggested_for: None,
                ground: false,
                waves: false,
            };
            Some(crate::lobby_mode::map_variant_pick(
                Ok(vec![
                    usable("castle-keep", "Castle Keep", "By Builder. Adds 4 Crates, 2 Spawns."),
                    usable("lockout-towers", "Lockout Towers", "By Builder. Adds 3 Scenery."),
                    VariantEntry {
                        file: "old-keep".into(),
                        name: "Old Keep".into(),
                        sentence: Some(
                            ::forge::files::variants::Problem::BaseHash
                                .sentence("Old Keep", "court"),
                        ),
                        detail: String::new(),
                        id: None,
                        suggested_for: None,
                        ground: false,
                        waves: false,
                    },
                ]),
                Some("lockout-towers"),
                Arc::new(|_| String::new()),
            ))
        }
        MAP_PICKER_SLAYER | MAP_PICKER_FIREFIGHT | MAP_PICKER_SIEGE => {
            use crate::map_modes::Played;
            let played = match name {
                MAP_PICKER_FIREFIGHT => Played::Firefight,
                MAP_PICKER_SIEGE => Played::Siege,
                _ => Played::Other,
            };
            let (group, rows) = crate::map_modes::sample(played);
            let (blocked, details) = (rows.iter().map(|r| r.1).collect(), rows.iter().map(|r| r.2.clone()).collect());
            Some(
                crate::ui_kit::picker::Pick::new(
                    &group,
                    rows.into_iter().map(|r| r.0).collect(),
                    0,
                    "Maps that play this game type come first.",
                    Arc::new(|_| String::new()),
                )
                .over(crate::ui_kit::view::Opener::GAME_SETUP)
                .details(details)
                .blocked(blocked),
            )
        }
        MAP_PICKER_GROUPS => Some(
            crate::ui_kit::picker::Pick::new(
                "Select Map",
                crate::map_modes::sample_groups(),
                0,
                "Choose a group, then a map.",
                Arc::new(|_| String::new()),
            )
            .over(crate::ui_kit::view::Opener::GAME_SETUP),
        ),
        MAP_PICKER_VARIANTS => {
            let (map, rows) = crate::map_modes::sample_page(crate::map_modes::Played::Siege);
            let (blocked, details) = (rows.iter().map(|r| r.1).collect(), rows.iter().map(|r| r.2.clone()).collect());
            Some(
                crate::ui_kit::picker::Pick::new(
                    &map,
                    rows.into_iter().map(|r| r.0).collect(),
                    1,
                    "The map itself, then its map variants.",
                    Arc::new(|_| String::new()),
                )
                .over(crate::ui_kit::view::Opener::GAME_SETUP)
                .details(details)
                .blocked(blocked),
            )
        }
        MODE_PICKER => {
            use crate::lobby_tabs::{Facts, Place, Present, Tab, header::Shown, row};
            let facts = Facts {
                playlists: true,
                live_co_op: true,
                remote_members: false,
            };
            let shown = Shown {
                place: Place::XboxLive,
                leader: true,
                selected: Tab::CustomGames,
                row: row(Present::ALL, Place::XboxLive, facts),
                clanker: None,
            };
            Some(crate::lobby_tabs::picker::pick(&shown, Present::ALL))
        }
        _ => None,
    }
}

/// The kit's choice rows on a page laid out as Game Options is (the
/// level select's list, the description pane, the legend in the footer):
/// what a page such as a bots page's Count and Difficulty looks like.
pub fn choices_example(store: Arc<settings::Store>) -> crate::ui_kit::screen::KitScreen {
    use crate::ui_kit::choice::example::{COUNT, LEVEL};
    crate::ui_kit::screen::KitScreen::new(
        "kit-choices",
        "kit.choices",
        crate::ui_kit::ids::family("kit.choices"),
    )
    .row(COUNT.row(Arc::clone(&store)))
    .row(LEVEL.row(store))
}

/// The campaign picker with Halo 1 installed beside the test campaign,
/// Chief signed in, a50 finished on Heroic, the Halo 1 options at their
/// defaults: an in-memory store and progress, never a file.
pub fn campaign_picker_sample() -> crate::campaign_menu::PickerRows {
    use content::campaign_list::{self as cl, CampaignManifest, FIXTURE, HALO1};
    let ms = [
        CampaignManifest::parse(HALO1).unwrap(),
        CampaignManifest::parse(FIXTURE).unwrap(),
    ];
    let state = crate::campaigns::State {
        built: cl::build(&ms, &[1], &[0x65]).unwrap(),
        selection: Default::default(),
        progress: crate::campaigns::Progress::memory(),
        cards: Default::default(),
    };
    state.progress.finished("Chief", "halo1", 2, 0x1003);
    state.selection.set_seen(crate::campaigns::Seen {
        profiles: vec!["Chief".into()],
        pictures: Default::default(),
    });
    let store = Arc::new(settings::Store::defaults(crate::setting_defs::ALL));
    crate::campaign_menu::PickerRows::new(Arc::new(state), Some(store))
}

/// Screen `name`'s page when it is a list screen: its real class over a
/// sample (see [`live`]).
pub fn list_page(name: &str) -> Option<ListPage> {
    let skull_store = || {
        let store = Arc::new(settings::Store::defaults(crate::setting_defs::ALL));
        for i in [0, 2, 4, 9, 12] {
            skulls::record_pickup(&store, &["Chief".to_string()], i);
        }
        let _ = skulls::toggle(&store, "Chief", SKULLS[4].key);
        store
    };
    let lobby = || {
        let levels = vec![coop_live::Level {
            stem: "03a_oldmombasa".into(),
            campaign: 1,
            map: 3,
            name: Some("Outskirts".into()),
        }];
        Arc::new(Lobby::new(levels, None, None, Box::new(|_| Vec::new())))
    };
    let skulls_page = |s: SkullsScreen| {
        let s = Arc::new(s);
        let class = crate::skulls_screen::class(
            Arc::clone(&s),
            skulls_menu::DESCRIPTION_TEXT,
            skulls_menu::LIST_LAYOUT,
            skulls_menu::PICTURE,
            Arc::new(crate::skulls_screen::PageFlow::default()),
        );
        ListPage::new(class, described(&s))
    };
    let list = Some;
    match name {
        "skulls" => {
            let s = SkullsScreen::new(skull_store());
            s.open("Chief".into());
            list(skulls_page(s))
        }
        "skulls.h1" => {
            let s = SkullsScreen::new(skull_store());
            s.open_with("Chief".into(), crate::h1_options::CAMPAIGN);
            list(skulls_page(s))
        }
        "skulls.mp" => {
            let s = Arc::new(SkullsScreen::multiplayer(skull_store()));
            s.open("Chief".into());
            let class = crate::skulls_mp_row::mp_class(
                Arc::clone(&s),
                skulls_menu::DESCRIPTION_TEXT,
                skulls_menu::LIST_LAYOUT,
                skulls_menu::PICTURE,
            );
            list(ListPage::new(class, described(&s)))
        }
        "h1-options" => {
            let s = Arc::new(crate::h1_options::page(skull_store()));
            list(ListPage::new(s.class(), described(&s)))
        }
        "variant-more-options" => {
            let p = Arc::new(crate::variant_page::Page::new());
            let e = variants::ext::Ext {
                gravity: 50,
                ..Default::default()
            };
            p.read(e.encode());
            let class = crate::variant_page::class(
                Arc::clone(&p),
                skulls_menu::DESCRIPTION_TEXT,
                skulls_menu::LIST_LAYOUT,
            );
            list(ListPage::new(class, move || p.spec()))
        }
        crate::variant_quick::page::SCREEN => list(crate::variant_quick::page::sample_page()),
        "coop" | "coop.friends" | "coop.join" => {
            let lobby = lobby();
            let [host, friends, join] = coop_live::classes(&lobby);
            match name {
                "coop" => list(ListPage::new(host, described(&Arc::new(HostRows(lobby))))),
                "coop.friends" => list(ListPage::new(
                    friends,
                    described(&Arc::new(FriendRows(lobby))),
                )),
                _ => list(ListPage::new(join, described(&Arc::new(JoinRows(lobby))))),
            }
        }
        "campaigns" => {
            let rows = Arc::new(campaign_picker_sample());
            list(ListPage::new(
                crate::campaign_menu::picker_class(Arc::clone(&rows)),
                described(&rows),
            ))
        }
        "kit.example" => {
            let s = Arc::new(crate::ui_kit::screen::example().0);
            list(ListPage::new(s.class(), described(&s)))
        }
        "kit.choices" => {
            let s = Arc::new(choices_example(crate::ui_kit::choice::example::store()));
            list(ListPage::new(s.class(), described(&s)))
        }
        "kit.dialog" | "kit.dialog.large" => {
            let base = if name == "kit.dialog" {
                crate::ui_kit::dialog::DialogBase::QuickOptions
            } else {
                crate::ui_kit::dialog::DialogBase::Large
            };
            let s = Arc::new(dialog_example(
                crate::ui_kit::choice::example::store(),
                base,
            ));
            list(ListPage::new(s.class(), described(&s)))
        }
        crate::clanker_card::SCREEN => list(crate::clanker_card::page_sample()),
        crate::lab_takeover::SCREEN => list(crate::lab_takeover::sample_page()),
        crate::lab_takeover::ALONGSIDE_SCREEN => list(crate::lab_takeover::sample_alongside_page()),
        crate::lab_takeover::RUNNING_SCREEN => list(crate::lab_takeover::sample_running_page()),
        crate::custom_games::browser_filters::SCREEN => {
            list(crate::custom_games::browser_filters::sample_page())
        }
        "clankers" => {
            let store = Arc::new(settings::Store::defaults(&crate::clankers::DEFS));
            let s = Arc::new(crate::clankers::page(store));
            list(ListPage::new(s.class(), described(&s)))
        }
        crate::firefight::options::SCREEN => {
            let store = Arc::new(settings::Store::defaults(&crate::firefight::options::DEFS));
            let s = Arc::new(crate::firefight::options::page(store));
            list(ListPage::new(s.class(), described(&s)))
        }
        "mods" | "mods.pack" | "mods.detail" => {
            use crate::mods_screen::spec::{Sample, sample_repo};
            let open = Sample::named(name)?;
            list(open.page(sample_repo(open)))
        }
        "kit.picker" | "kit.picker.game" => {
            crate::ui_kit::picker::offer(picker_sample());
            let p = Arc::new(crate::ui_kit::picker::Picker::new(
                name == crate::ui_kit::picker::GAME_NAME,
            ));
            list(ListPage::new(p.class(), described(&p)))
        }
        MAP_VARIANT_PICKER => {
            crate::ui_kit::picker::offer_list(lobby_pick_sample(name)?)?;
            let p = Arc::new(crate::ui_kit::picker::Picker::new(false));
            list(ListPage::new(p.class(), described(&p)))
        }
        // The held value first, so the picker opens on it; then the
        // first and last.
        MAP_PICKER_GROUPS | MAP_PICKER_VARIANTS => {
            let pick = lobby_pick_sample(name)?;
            let at = [0, 1, pick.values.len().saturating_sub(1)];
            crate::ui_kit::picker::offer_list(pick)?;
            let p = Arc::new(crate::ui_kit::picker::Picker::new(false));
            list(ListPage::new(p.class(), described(&p)).with_states(&at))
        }
        MAP_PICKER_SLAYER | MAP_PICKER_FIREFIGHT | MAP_PICKER_SIEGE => {
            let pick = lobby_pick_sample(name)?;
            let at = [0, 2, pick.values.len().saturating_sub(1)];
            crate::ui_kit::picker::offer_list(pick)?;
            let p = Arc::new(crate::ui_kit::picker::Picker::new(false));
            list(ListPage::new(p.class(), described(&p)).with_states(&at))
        }
        MODE_PICKER => {
            let pick = lobby_pick_sample(name)?;
            let at = [pick.current, 0, pick.values.len().saturating_sub(1)];
            crate::ui_kit::picker::offer_list(pick)?;
            let p = Arc::new(crate::ui_kit::picker::Picker::new(false));
            list(ListPage::new(p.class(), described(&p)).with_states(&at))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_kit::spec::{Finding, check_fallback};

    /// The GAME MODE picker's sample is the picker X opens: the lobby modes
    /// in title case, Custom Games held, over the lobby; its states draw.
    #[test]
    fn the_mode_picker_lists_the_lobby_modes_with_custom_games_held() {
        use crate::lobby_tabs::Tab;
        let p = lobby_pick_sample(MODE_PICKER).expect("the mode picker has a sample");
        assert_eq!(p.title, "GAME MODE");
        assert_eq!(p.values, ["Multiplayer", "Custom Games", "Forge"]);
        assert_eq!(
            p.values,
            [Tab::Multiplayer, Tab::CustomGames, Tab::Forge].map(Tab::title_case)
        );
        assert_eq!(p.values[p.current], "Custom Games");
        assert_eq!(p.opener, crate::ui_kit::view::Opener::LOBBY);
        assert_eq!(p.description, "Choose what this lobby plays.");
        assert!(NAMES.contains(&MODE_PICKER));
        let s = sample(MODE_PICKER).expect("the mode picker opens");
        assert_eq!(s.rows.len(), 3);
        assert_eq!(s.focus, 1, "it opens on the held value");
        let states = states(MODE_PICKER).unwrap();
        let names: Vec<&str> = states.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["focus-1", "focus-0", "focus-2"], "the held value first");
        assert_eq!(states[0].1.focus, p.current);
    }

    /// The kit's legend is the skulls page's own, glyph for glyph, and the
    /// description the page serves is the described one.
    #[test]
    fn the_skulls_legend_and_descriptions_are_the_served_ones() {
        let s = sample("skulls").unwrap();
        assert_eq!(
            crate::ui_kit::input::footer_legend(&s.prompts),
            skulls_menu::PROMPT
        );
        for (row, r) in s.rows.iter().enumerate() {
            let focused = ScreenSpec {
                focus: row,
                ..s.clone()
            };
            let served = skull_text(*r.ids.last().unwrap()).unwrap();
            assert_eq!(focused.description_text().unwrap(), served, "row {row}");
        }
    }

    /// Every screen, without the disc: ids in families, presses handled.
    /// Widths are the disc test's (`preview_and_check_against_the_disc`).
    #[test]
    fn every_screen_passes_the_fallback_checks_but_the_known_ones() {
        for name in NAMES {
            let s = sample(name).unwrap();
            let f: Vec<Finding> = check_fallback(&s)
                .into_iter()
                .filter(|f| !matches!(f, Finding::Wide { .. } | Finding::Description { .. }))
                .collect();
            assert_eq!(f, vec![], "{name}: {f:#?}");
        }
    }

    /// Our settings dialogs: the pages that are Quick Options inside.
    const QUICK_PAGES: [&str; 5] = [
        "clankers",
        "h1-options",
        crate::firefight::options::SCREEN,
        crate::custom_games::browser_filters::SCREEN,
        crate::variant_quick::page::SCREEN,
    ];

    /// Screen `name` drawn from `from` has every widget the kit's own
    /// Quick Options sample (`kit.dialog`) has where that sample has it:
    /// the panel, the title, the header's lines, the rows' bars, labels
    /// and values, the help under the rows and the legend, each the same
    /// art or font and justification.
    fn assert_quick_options_inside(from: &crate::ui_kit::preview::From<'_>, name: &str) {
        use crate::ui_kit::view::Kind;
        let (quick, _) = from.draw(&sample("kit.dialog").unwrap(), "q").unwrap();
        let (v, _) = from.draw(&sample(name).unwrap(), "q").unwrap();
        let mut compared = 0;
        for w in &quick.widgets {
            let same = w.id.starts_with("panel.")
                || ["title", "header.name", "header.about", "description", "legend"]
                    .contains(&w.id.as_str())
                || ["row.0.", "row.1."].iter().any(|p| w.id.starts_with(p));
            if !same {
                continue;
            }
            let ours = v
                .widget(&w.id)
                .unwrap_or_else(|| panic!("{name}: no {}", w.id));
            assert_eq!(ours.rect, w.rect, "{name}: {}", w.id);
            assert_eq!(ours.layer, w.layer, "{name}: {}", w.id);
            match (&ours.kind, &w.kind) {
                (Kind::Art { art: a, .. }, Kind::Art { art: b, .. }) => {
                    assert_eq!(a, b, "{name}: {}", w.id)
                }
                (
                    Kind::Text {
                        font: a,
                        justify: ja,
                        ..
                    },
                    Kind::Text {
                        font: b,
                        justify: jb,
                        ..
                    },
                ) => assert_eq!((a, ja), (b, jb), "{name}: {}", w.id),
                _ => panic!("{name}: {} is another kind", w.id),
            }
            compared += 1;
        }
        for id in [
            "panel.0",
            "title",
            "header.name",
            "header.about",
            "description",
            "legend",
            "row.0.label",
            "row.0.value",
        ] {
            assert!(quick.widget(id).is_some(), "kit.dialog has {id}");
        }
        assert!(compared >= 8, "{name}: {compared} widgets compared");
        assert_eq!(v.list, quick.list, "{name}");
    }

    /// Our settings dialogs are the shared settings dialog on Quick
    /// Options, inside as well as out: a dialog on `quick_options`, its
    /// list (skin, anchor, a row per setting), each value alone in the
    /// value column, a capitalised title and the legend in its footer;
    /// the header (one icon in Quick Options' game type picture, the name
    /// and what the window is for) the same in every focus, and the
    /// focused row's help under the rows; drawn, laid out as the kit's
    /// Quick Options sample is ([`assert_quick_options_inside`]).
    #[test]
    fn our_settings_dialogs_are_quick_options_inside() {
        use crate::ui_kit::dialog::{
            DialogBase, DialogGeometry, QUICK_NAME_TEXT, QUICK_OPTIONS_SCREEN_ID, QUICK_PICTURE,
            QUICK_PICTURE_DEPTH, QUICK_PICTURE_SIZE, SETTINGS_ABOUT_TEXT, SETTINGS_HELP_TEXT,
        };
        use crate::ui_kit::spec::{fallback, wrap};
        let g = DialogGeometry::fallback_for(DialogBase::QuickOptions);
        let lines = |text: &str, b: crate::list_class::TextBlock| {
            wrap(text, i32::from(b.rect[3] - b.rect[1]), &fallback::width).len()
        };
        for name in QUICK_PAGES {
            let s = sample(name).unwrap();
            let d = s
                .dialog
                .as_ref()
                .unwrap_or_else(|| panic!("{name}: a dialog"));
            assert_eq!(d.base, DialogBase::QuickOptions, "{name}");
            assert_eq!(d.rows, s.rows, "{name}");
            assert_eq!(s.style, ValueStyle::Setting, "{name}: the value alone");
            assert_eq!(
                s.list,
                DialogGeometry::list_place(crate::ui_kit::dialog::QUICK_LIST, s.rows.len()),
                "{name}: Quick Options' own list"
            );
            assert_eq!(g.list, crate::ui_kit::dialog::QUICK_LIST, "{name}");
            assert!(
                s.rows.len() <= g.list_items,
                "{name}: fits without scrolling"
            );
            assert_eq!(
                s.description,
                Some(SETTINGS_HELP_TEXT.into()),
                "{name}: the help under the rows"
            );
            assert!(
                s.footer && s.footer_text().is_some(),
                "{name}: a footer legend"
            );
            assert_eq!(s.title, s.title.to_uppercase(), "{name}: as QUICK OPTIONS");
            // The header: one icon, the name and the about lines.
            assert_eq!(s.art.len(), 1, "{name}: one icon");
            let icon = &s.art[0];
            assert!(
                matches!(
                    icon.art,
                    crate::ui_kit::view::Art::Screen { screen_id, pane: 0, index: 1, image }
                        if screen_id == QUICK_OPTIONS_SCREEN_ID
                            && (0..crate::ui_kit::dialog::icon::COUNT as i16
                                + crate::ui_art::MP_GAMES2.ids.len() as i16)
                                .contains(&image)
                ),
                "{name}: {:?} is not an icon in Quick Options' picture",
                icon.art
            );
            assert_eq!(
                (icon.at, icon.size, icon.depth),
                (QUICK_PICTURE.at, QUICK_PICTURE_SIZE, QUICK_PICTURE_DEPTH),
                "{name}"
            );
            let ids: Vec<&str> = s.texts.iter().map(|t| t.id.as_str()).collect();
            assert_eq!(ids, ["header.name", "header.about"], "{name}");
            assert_eq!(s.texts[0].rect, QUICK_NAME_TEXT.rect, "{name}");
            assert_eq!(s.texts[1].rect, SETTINGS_ABOUT_TEXT.rect, "{name}");
            assert_eq!(lines(&s.texts[0].text, QUICK_NAME_TEXT), 1, "{name}: one name line");
            assert_eq!(lines(&s.texts[1].text, SETTINGS_ABOUT_TEXT), 1, "{name}: one about line");
            assert_eq!(s.help, None, "{name}: the rows' help, no page line");
            for (row, r) in s.rows.iter().enumerate() {
                let (label, value) = r.cells(s.style);
                assert_eq!(label, r.label, "{name}");
                let v = value.unwrap_or_else(|| panic!("{name}: {} has a value", r.label));
                assert!(!v.contains('<') && !v.contains('>'), "{name}: {v:?}");
                let help = r.description.as_deref().unwrap_or("");
                assert!(!help.is_empty() && !help.contains('\n'), "{name}: {help:?}");
                assert!(lines(help, SETTINGS_HELP_TEXT) <= 2, "{name}: {help:?}, two lines at most");
                assert!(
                    s.texts.iter().all(|t| t.text != help && t.text != r.label),
                    "{name}: the about line says the window, not a row"
                );
                let focused = ScreenSpec {
                    focus: row,
                    ..s.clone()
                };
                assert_eq!(focused.description_text().as_deref(), Some(help), "{name}");
                assert_eq!(focused.art, s.art, "{name}: the icon stays");
                assert_eq!(focused.texts, s.texts, "{name}: the header stays");
            }
            assert_quick_options_inside(&crate::ui_kit::preview::From::Synthetic, name);
            let (v, _) = crate::ui_kit::preview::From::Synthetic
                .draw(&s, "q")
                .unwrap();
            let w = v
                .widget("art.0")
                .unwrap_or_else(|| panic!("{name}: no icon drawn"));
            assert_eq!(
                w.rect,
                [
                    QUICK_PICTURE.at[1],
                    QUICK_PICTURE.at[0],
                    QUICK_PICTURE.at[1] - QUICK_PICTURE_SIZE[1] as i16,
                    QUICK_PICTURE.at[0] + QUICK_PICTURE_SIZE[0] as i16,
                ],
                "{name}: the icon where Quick Options has its picture"
            );
            assert!(v.widget("name").is_none(), "{name}: no name line follows the focus");
        }
    }

    /// A mod's page is the pregame lobby's layout, drawn from `from`: its
    /// one row (the action) where the lobby's buttons are, the lobby's
    /// panels under it, the body and status on them, the map's picture
    /// under them, and the table column's facts (white names left, pale
    /// values right, 22 apart) and checklist; nothing but the action is a
    /// row, so nothing else takes the focus.
    fn assert_lobby_inside(from: &crate::ui_kit::preview::From<'_>) {
        use crate::mods_screen::page_layout as l;
        use crate::ui_kit::view::{Art, Justify, Kind, Layer};
        let s = sample("mods.detail").unwrap();
        assert_eq!(s.rows.len(), 1, "one row: the action");
        assert_eq!(s.rows[0].press, Press::Act);
        assert!(!s.scrolls);
        assert_eq!(s.texts.len(), l::TEXTS);
        let (v, _) = from.draw(&s, "lobby").unwrap();
        assert_eq!(v.focus.as_deref(), Some("row.0"));
        assert!(v.widget("row.1.label").is_none());
        // The action's bar on the lobby buttons' band (153 to 174).
        let bar = v.widget("row.0.art.0").unwrap().rect;
        assert!(bar[0] <= 174 && bar[2] >= 153, "{bar:?}");
        // The lobby's backings, at the lobby's own places, as panels.
        for (k, spec) in l::ART.iter().enumerate() {
            let w = v.widget(&format!("panel.{k}")).unwrap();
            assert_eq!(w.layer, Layer::Panel);
            assert_eq!([w.rect[1], w.rect[0]], spec.at);
            assert!(matches!(
                w.kind,
                Kind::Art {
                    art: Art::Screen {
                        screen_id: 14,
                        pane: 0,
                        ..
                    },
                    ..
                }
            ));
        }
        // The picture: the lobby's picture widget, nothing over it.
        let pic = v.widget("art.0").unwrap();
        assert_eq!([pic.rect[1], pic.rect[0]], l::PICTURE.at);
        let text = |id: &str| {
            let w = v.widget(id).unwrap_or_else(|| panic!("no {id}"));
            match &w.kind {
                Kind::Text { font, justify, .. } => (w.rect, *font, *justify),
                _ => panic!("{id} is not a text"),
            }
        };
        assert_eq!(text("page.body").0, l::BODY.rect);
        assert_eq!(text("description").0, l::STATUS.rect);
        for k in 0..l::FACT_ROWS {
            let (r, font, j) = text(&format!("page.fact.{k}.label"));
            let [top, left, bottom, right] = l::row_rect(k);
            assert_eq!(
                (r, font, j),
                ([top, left, bottom, l::VALUE_LEFT - 5], 1, Justify::Left),
                "fact {k}"
            );
            let (r, _, j) = text(&format!("page.fact.{k}.value"));
            assert_eq!(
                (r, j),
                ([top, l::VALUE_LEFT, bottom, right], Justify::Right),
                "fact {k}"
            );
        }
        assert_eq!(text("page.check.heading").0[1], text("page.check.0.0").0[1]);
        assert!(l::BODY.rect[2] > l::STATUS.rect[0]);
        for w in v.widgets.iter().filter(|w| w.id.starts_with("page.")) {
            let r = w.rect;
            assert!(
                r[1] >= l::TABLE_LEFT
                    || w.id == "page.body"
                    || (w.id.starts_with("page.check.") && r[1] >= l::CHECK_LEFT),
                "{}: in the table column",
                w.id
            );
            assert!(
                r[2] > pic.rect[0] || r[3] < pic.rect[1] || r[1] > pic.rect[3],
                "{}: off the picture",
                w.id
            );
        }
    }

    #[test]
    fn a_mods_page_is_the_lobby_layout_with_one_action() {
        assert_lobby_inside(&crate::ui_kit::preview::From::Synthetic);
        // The list keeps the level select's layout, and every row is a map
        // (or a pack) its press opens.
        let list = sample("mods").unwrap();
        assert_eq!(list.list, ListPlace::from(Some(skulls_menu::LIST_LAYOUT)));
        let opens: Vec<&Press> = list.rows.iter().map(|r| &r.press).collect();
        let (detail, pack) = (
            Press::Open(crate::mods_screen::DETAIL.into()),
            Press::Open(crate::mods_screen::PACK.into()),
        );
        assert_eq!(opens, [&detail, &detail, &pack, &detail]);
    }

    #[test]
    fn a_mods_pack_is_the_lists_layout_download_all_then_its_maps() {
        let s = sample("mods.pack").unwrap();
        assert_eq!(s.list, ListPlace::from(Some(skulls_menu::LIST_LAYOUT)));
        assert_eq!(s.title, "Sample Pack");
        let labels: Vec<&str> = s.rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels[0], "Download All (3)");
        assert_eq!(labels.len(), 4);
        assert_eq!(s.rows[0].press, Press::Act);
        assert!(
            s.rows[1..]
                .iter()
                .all(|r| r.press == Press::Open(crate::mods_screen::DETAIL.into()))
        );
    }

    #[test]
    fn screens_describe_themselves_as_json_for_the_ui_stack() {
        let s = sample("coop").unwrap();
        let j = serde_json::to_value(&s).unwrap();
        assert_eq!(j["name"], "coop");
        assert_eq!(j["rows"][2]["label"], "Invite a Friend");
        assert_eq!(j["rows"][2]["press"]["open"], "coop.friends");
        assert_eq!(j["rows"][0]["kind"], "info");
        let k = serde_json::to_value(sample("skulls").unwrap()).unwrap();
        assert_eq!(k["style"], "inline");
        assert_eq!(k["prompts"][0]["glyphs"][0], "A");
    }

    /// Findings left on purpose, each with its reason.
    ///
    /// - The dialog samples' unfocused rows (white at 40%) against what
    ///   is under them: the large dialog's panel is see-through, retail's
    ///   way, and the sample opens it over the main menu, whose logo is
    ///   under its rows (its real users open it over a pause menu); the
    ///   Quick Options dialogs (the sample, Clankers, Halo 1 Options) pass
    ///   on the disc's art, but the synthetic source has no `fs_dialog` to
    ///   cover their opener's rows.
    /// - The same for the dialogs opened over another page: the browser's
    ///   filters and the Clanker card (Quick Options), and the Theater
    ///   pause menu's pickers (the large dialog, over the menu's own rows;
    ///   its camera picker's title also lands on them).
    /// - The Forge screens on the large dialog (the object menu, Tools,
    ///   Link and the questions): they open over the running game, which
    ///   no preview draws, so the sample opens them over the main menu as
    ///   `kit.picker.game`'s does.
    fn known(screen: &str, issue: &crate::ui_kit::layout::Issue) -> bool {
        use crate::ui_kit::layout::Issue;
        matches!(
            (screen, issue),
            (
                "kit.dialog" | "kit.dialog.large" | "clankers" | "firefight" | "h1-options" | "kit.picker" | "kit.picker.game"
                | crate::variant_quick::page::SCREEN
                | MAP_VARIANT_PICKER
                | MODE_PICKER
                | "browser.filters" | "clanker_player_options" | "theater.pause-menu"
                | "forge.objects" | "forge.tools" | "forge.link" | "forge.question" | "forge.games"
                | "forge.variant" | "forge.rounds" | "forge.squads" | "forge.wave-problems"
                | crate::forge_screens::OBJECT_ACTIONS_SCREEN,
                Issue::Contrast { id, .. }
            )
                if id.starts_with("row.")
        ) || matches!(
            (screen, issue),
            // A page over the live picture: its header has no band under it.
            ("theater.pause-menu" | crate::forge_screens::OBJECT_ACTIONS_SCREEN, Issue::Contrast { id, .. })
                if id == "title" || id == "legend"
        ) || (
            // The specimens and layouts on a dialog's rows: kit.dialog's.
            (screen.starts_with("design.") || screen.starts_with("layout."))
                && matches!(issue, Issue::Contrast { id, .. } if id.starts_with("row."))
        )
    }

    /// Without a disc: every screen in every state drawn from the synthetic
    /// source, a PNG and a JSON each, and the sheet.
    #[test]
    fn every_state_draws_without_a_disc() {
        let dir = std::env::temp_dir().join(format!("h2-ui-sheet-{}", std::process::id()));
        let from = crate::ui_kit::preview::From::Synthetic;
        let sheet = crate::ui_kit::preview::write_sheet(&from, &dir).unwrap();
        assert!(sheet.exists());
        // One picture per screen and state, none overwritten by another
        // screen built from the same spec (skulls and skulls.h1).
        let mut stems = Vec::new();
        for name in NAMES {
            for (state, _) in states(name).unwrap() {
                let stem = format!("{name}-{state}");
                assert!(dir.join(format!("{stem}.png")).exists(), "{stem}");
                stems.push(stem);
            }
        }
        let n = stems.len();
        stems.sort();
        stems.dedup();
        assert_eq!(stems.len(), n, "every state's files are its own");
        let json: serde_json::Value = serde_json::from_slice(
            &std::fs::read(dir.join("signin-code-code-wrong.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(json["state"], "code-wrong");
        assert!(
            json["widgets"]
                .as_array()
                .unwrap()
                .iter()
                .any(|w| w["id"] == "title")
        );
        // And every state passes the layout checks that need no art.
        let mut issues = Vec::new();
        for name in NAMES {
            let all = states(name).unwrap();
            assert!(!all.is_empty(), "{name}");
            for (state, spec) in all {
                let (v, _) = from.draw(&spec, &state).unwrap();
                let r = crate::ui_kit::layout::check(
                    &v,
                    from.source(),
                    &crate::ui_kit::layout::Rules::for_spec(&spec),
                );
                issues.extend(
                    r.issues
                        .iter()
                        .filter(|i| !known(name, i))
                        .map(|i| format!("{name}/{state}: {i}")),
                );
            }
        }
        assert!(issues.is_empty(), "{issues:#?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// With the disc (`disc/halo2.iso`, or `H2_DISC`): every screen checked
    /// against the real list geometry and fonts, and, with
    /// `H2_UI_PREVIEW_DIR` set, drawn there. Skipped without a disc.
    #[test]
    fn preview_and_check_against_the_disc() {
        let iso = std::env::var_os("H2_DISC")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso")
            });
        if !iso.exists() {
            eprintln!("no disc at {}; skipped", iso.display());
            return;
        }
        let disc = crate::ui_kit::preview::Disc::open(&iso).unwrap();
        // The geometry without a disc is the disc's, layout for layout.
        for name in ["coop", "skulls"] {
            let place = sample(name).unwrap().list;
            let d = disc.geometry(place).unwrap();
            let f = crate::ui_kit::view::Geometry::fallback(place);
            assert_eq!(f, d, "{name}: Geometry::fallback differs from the disc");
        }
        for base in [
            crate::ui_kit::dialog::DialogBase::Large,
            crate::ui_kit::dialog::DialogBase::QuickOptions,
            crate::ui_kit::dialog::DialogBase::ValuePicker,
        ] {
            assert_eq!(
                crate::ui_kit::dialog::DialogGeometry::fallback_for(base),
                disc.dialog_geometry_for(base).unwrap(),
                "DialogGeometry::fallback_for({base:?}) differs from the disc"
            );
        }
        // The value picker's description block and list are
        // `low_level_settings`' own.
        {
            use crate::ui_kit::dialog::{
                PICKER_ANIMATION, PICKER_HELP_TEXT, PICKER_LIST, PICKER_LIST_ROWS,
                VALUE_PICKER_SCREEN_ID,
            };
            let picker = disc
                .screen(VALUE_PICKER_SCREEN_ID)
                .expect("low_level_settings");
            assert_eq!(picker.header_layout(), 2, "the large dialog's header");
            let pane = &picker.panes[0];
            assert_eq!(pane.animation.0, PICKER_ANIMATION);
            let help = &pane.text_blocks[0];
            let r = help.rect;
            assert_eq!([r.top, r.left, r.bottom, r.right], PICKER_HELP_TEXT.rect);
            assert_eq!(help.font, PICKER_HELP_TEXT.font);
            assert_eq!(help.text_color, PICKER_HELP_TEXT.colour);
            assert_eq!(help.animation.0, PICKER_HELP_TEXT.animation);
            let list = &pane.lists[0];
            assert_eq!(list.skin, PICKER_LIST.skin);
            assert_eq!([list.anchor.x, list.anchor.y], PICKER_LIST.anchor);
            assert_eq!(list.visible_items as usize, PICKER_LIST_ROWS);
        }
        // Quick Options' help line, name line and list, which our settings
        // dialogs' header and rows use, are its tag's own, and those pages
        // are laid out as Quick Options on the disc's geometry too.
        {
            use crate::ui_kit::dialog::{
                QUICK_ANIMATION, QUICK_HELP_TEXT, QUICK_LIST, QUICK_LIST_ROWS,
                QUICK_OPTIONS_SCREEN_ID,
            };
            let quick = disc.screen(QUICK_OPTIONS_SCREEN_ID).expect("quick_options");
            let pane = &quick.panes[0];
            assert_eq!(pane.animation.0, QUICK_ANIMATION);
            let help = &pane.text_blocks[0];
            let r = help.rect;
            assert_eq!([r.top, r.left, r.bottom, r.right], QUICK_HELP_TEXT.rect);
            assert_eq!(help.font, QUICK_HELP_TEXT.font);
            assert_eq!(help.text_color, QUICK_HELP_TEXT.colour);
            assert_eq!(help.animation.0, QUICK_HELP_TEXT.animation);
            assert_eq!(
                help.flags & 3,
                1,
                "left-justified, as TextBlock::bytes writes"
            );
            // The variant-name line, where a settings dialog of ours names
            // what its window changes.
            let name = &pane.text_blocks[1];
            let r = name.rect;
            let q = crate::ui_kit::dialog::QUICK_NAME_TEXT;
            assert_eq!([r.top, r.left, r.bottom, r.right], q.rect);
            assert_eq!((name.font, name.animation.0), (q.font, q.animation));
            assert!(
                name.text_color.iter().all(|c| (c - 1.0).abs() < 0.02),
                "white: {:?}",
                name.text_color
            );
            // A settings dialog's about block is the help line's own
            // block, in its font, colour and animation.
            {
                use crate::ui_kit::dialog::SETTINGS_ABOUT_TEXT as ABOUT;
                assert_eq!(ABOUT.rect, [help.rect.top, help.rect.left, help.rect.bottom, help.rect.right]);
                assert_eq!(
                    (ABOUT.font, ABOUT.colour, ABOUT.animation),
                    (help.font, help.text_color, help.animation.0)
                );
            }
            let list = &pane.lists[0];
            assert_eq!(list.skin, QUICK_LIST.skin);
            assert_eq!([list.anchor.x, list.anchor.y], QUICK_LIST.anchor);
            assert_eq!(list.visible_items as usize, QUICK_LIST_ROWS);
            // Its game type picture, where our pages show their icons:
            // the block, and `mp_games2`'s icons, 40 x 40 each.
            {
                use crate::ui_kit::dialog::{
                    QUICK_PICTURE, QUICK_PICTURE_DEPTH, QUICK_PICTURE_SIZE, icon,
                };
                assert_eq!(QUICK_PICTURE.screen_id, QUICK_OPTIONS_SCREEN_ID as u32);
                assert_eq!(QUICK_PICTURE.pane, 0);
                let pic = &pane.bitmaps[QUICK_PICTURE.bitmap as usize];
                assert_eq!([pic.top_left.x, pic.top_left.y], QUICK_PICTURE.at);
                assert_eq!(pic.animation.0, QUICK_PICTURE.animation);
                assert_eq!(pic.image, QUICK_PICTURE.image);
                assert_eq!(pic.render_depth_bias, QUICK_PICTURE_DEPTH);
                assert_eq!(
                    crate::ui_kit::dialog::DialogBase::QuickOptions.content_bitmaps(),
                    [QUICK_PICTURE.bitmap as u16],
                    "the base's own picture is left out; ours goes there"
                );
                for i in 0..icon::COUNT {
                    let img = disc
                        .image(pic.bitmap, i as i16)
                        .unwrap_or_else(|| panic!("mp_games2 has no image {i}"));
                    assert_eq!(img.height as u16, QUICK_PICTURE_SIZE[1], "image {i}");
                    assert!(
                        (img.width as u16).abs_diff(QUICK_PICTURE_SIZE[0]) <= 1,
                        "image {i}: {} wide",
                        img.width
                    );
                }
                assert!(disc.image(pic.bitmap, icon::COUNT as i16).is_none());
                // Our settings dialogs' copy in the disc's font: the name
                // and the about one line each, each row's help two at most.
                use crate::ui_kit::dialog::{QUICK_NAME_TEXT, SETTINGS_ABOUT_TEXT, SETTINGS_HELP_TEXT};
                let lines = |text: &str, b: crate::list_class::TextBlock| {
                    let width = i32::from(b.rect[3]) - i32::from(b.rect[1]);
                    crate::ui_kit::spec::wrap(text, width, &|t| disc.fonts.width(b.font, t)).len()
                };
                for name in QUICK_PAGES {
                    let s = sample(name).unwrap();
                    assert_eq!(lines(&s.texts[0].text, QUICK_NAME_TEXT), 1, "{name}: the name");
                    assert_eq!(lines(&s.texts[1].text, SETTINGS_ABOUT_TEXT), 1, "{name}: the about");
                    for r in s.rows {
                        let help = r.description.unwrap_or_default();
                        assert!(lines(&help, SETTINGS_HELP_TEXT) <= 2, "{name}: {help:?}");
                    }
                }
            }
            for name in QUICK_PAGES {
                assert_quick_options_inside(&crate::ui_kit::preview::From::Disc(&disc), name);
            }
        }
        // A mod's page: the pregame lobby's own blocks (pane 0), and the
        // page laid out as the lobby on the disc's geometry too.
        {
            use crate::mods_screen::page_layout as l;
            let lobby = disc
                .screen(l::LOBBY_SCREEN_ID as i16)
                .expect("pregame_lobby");
            let pane = &lobby.panes[0];
            let body = &pane.text_blocks[0];
            let r = body.rect;
            assert_eq!([r.top, r.left, r.right], [135, -258, 45]);
            assert_eq!(l::BODY.rect[..2], [r.top, r.left]);
            // The lobby's status text is conduit-13 (font 4); the page sets
            // its body in conduit-12 (font 1) on purpose, so the body and its hint fit.
            assert_eq!((body.font, l::BODY.font), (4, 1));
            assert_eq!(
                (body.text_color, body.animation.0),
                (l::BODY.colour, l::BODY.animation)
            );
            assert_eq!(body.render_depth_bias, l::TEXT_BIAS);
            // The table column's first row: a value (right) and a name.
            let value = &pane.text_blocks[11];
            let r = value.rect;
            assert_eq!(
                [r.top, r.left, r.bottom],
                [l::row_rect(0)[0], 118, l::row_rect(0)[2]]
            );
            assert_eq!(value.flags & 3, 2, "right-justified");
            assert_eq!(value.text_color, l::PALE_BLUE);
            let next = &pane.text_blocks[12];
            assert_eq!(value.rect.top - next.rect.top, l::ROW_STEP);
            for (spec, size) in l::ART.iter().zip(l::ART_SIZES) {
                let b = &pane.bitmaps[spec.bitmap as usize];
                assert_eq!([b.top_left.x, b.top_left.y], spec.at);
                assert_eq!(b.animation.0, spec.animation);
                assert_eq!(b.image, spec.image);
                let _ = size;
            }
            let pic = &pane.bitmaps[l::PICTURE.bitmap as usize];
            assert_eq!(pic.animation.0, l::PICTURE.animation);
            assert_eq!(pic.image, l::PICTURE.image);
            assert_lobby_inside(&crate::ui_kit::preview::From::Disc(&disc));
        }
        // Every state passes the layout checks on the disc's art and fonts,
        // the art ones included, with our art where the package appends it.
        let art = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/ui/art");
        assert!(disc.add_package_art(&art) > 0, "no art in {}", art.display());
        let mut issues = Vec::new();
        for name in NAMES {
            for (state, spec) in states(name).unwrap() {
                let v = disc.view(&spec, &state).unwrap();
                let r = crate::ui_kit::layout::check(
                    &v,
                    &disc,
                    &crate::ui_kit::layout::Rules::for_spec(&spec),
                );
                assert!(r.skipped.is_empty(), "{name}/{state}: {:?}", r.skipped);
                for n in &r.notes {
                    eprintln!("note: {name}/{state}: {n}");
                }
                issues.extend(
                    r.issues
                        .iter()
                        .filter(|i| !known(name, i))
                        .map(|i| format!("{name}/{state}: {i}")),
                );
            }
        }
        for i in &issues {
            logging::info!(target: "layout", "{i}");
        }
        // The sheet first, so a finding can be looked at.
        if let Some(dir) = std::env::var_os("H2_UI_SHEET_DIR") {
            let from = crate::ui_kit::preview::From::Disc(&disc);
            let path =
                crate::ui_kit::preview::write_sheet(&from, std::path::Path::new(&dir)).unwrap();
            eprintln!("wrote {}", path.display());
        }
        assert!(issues.is_empty(), "{} layout findings", issues.len());
        let out = std::env::var_os("H2_UI_PREVIEW_DIR").map(std::path::PathBuf::from);
        let mut report = Vec::new();
        for name in NAMES {
            let s = sample(name).unwrap();
            let g = disc.geometry(s.list).unwrap();
            eprintln!(
                "{name}: list at {:?}, {} visible, items {} high, label {:?} font {} ({:?}), value {:?}",
                g.anchor,
                g.visible,
                g.item_height,
                g.label.0,
                g.label.1,
                disc.fonts.file(g.label.1).map(|f| f.0),
                g.value
            );
            for f in disc.check(&s).unwrap() {
                report.push(format!("{name}: {f}"));
            }
            if let Some(dir) = &out {
                std::fs::create_dir_all(dir).unwrap();
                for focus in [0, s.rows.len().saturating_sub(1)] {
                    let f = ScreenSpec { focus, ..s.clone() };
                    let path = dir.join(format!("{name}-focus{focus}.png"));
                    disc.render(&f).unwrap().write_png(&path).unwrap();
                    eprintln!("wrote {}", path.display());
                }
            }
        }
        for r in &report {
            logging::info!(target: "finding", "{r}");
        }
        assert!(report.is_empty(), "{} findings", report.len());
    }
}
