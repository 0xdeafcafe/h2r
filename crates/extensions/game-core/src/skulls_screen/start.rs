//! Final campaign confirmation. B returns to Sandbox. Every visit reads
//! the current selection, including edits made after backing out.
use std::sync::Arc;

use content::campaign_list as cl;
use guest_layout::memory::GuestMemory;
use tags::ui_levels;

use super::{PageFlow, campaign_class, difficulty_name};
use crate::campaigns::{self, RETAIL_CAMPAIGN};
use crate::list_class::{ListClass, ListLayout, Panel, PanelText, Rows, TextBlock};
use crate::skulls_menu::{self, SkullsScreen};
use crate::ui::{Chosen, LABEL_SLOT};
use crate::ui_kit::input::Input;
use crate::ui_kit::spec::{Describe, ListPlace, PaneText, RowSpec, ScreenSpec, ValueStyle};
use crate::ui_kit::{data, text_fit};

pub const SCREEN: &str = "skulls.start";
const LAYOUT: ListLayout = ListLayout {
    visible: 1,
    ..skulls_menu::LIST_LAYOUT
};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Mission {
    pub game: String,
    pub level: String,
    pub difficulty: i16,
    pub picture: Option<u32>,
    pub profiles: Vec<String>,
}

impl Mission {
    /// Read the same names and picture as Select Level, including campaigns
    /// installed in the globals tag. Map IDs are unique across campaigns.
    pub(crate) fn selected(
        m: &dyn GuestMemory,
        map: Option<u32>,
        campaign: Option<u32>,
        difficulty: i16,
    ) -> Self {
        let mut fetch = |at: u32, len: u32| {
            let mut bytes = vec![0; len as usize];
            m.read(at, &mut bytes).ok()?;
            Some(bytes)
        };
        let data = m
            .u32(campaigns::GLOBALS_TAG)
            .ok()
            .filter(|&v| v != 0)
            .and_then(|globals| fetch(globals, (ui_levels::MATG_LEVELS + 8) as u32))
            .and_then(|matg| {
                ui_levels::block(
                    &matg,
                    ui_levels::MATG_LEVELS,
                    ui_levels::LEVEL_DATA_SIZE,
                    16,
                    &mut fetch,
                )
                .ok()
            })
            .unwrap_or_default();
        let levels = ui_levels::block(
            &data,
            campaigns::UI_LEVELS as usize,
            cl::UI_LEVEL_LEN,
            ui_levels::MAX_LEVELS,
            &mut fetch,
        )
        .unwrap_or_default();
        let games = ui_levels::block(
            &data,
            campaigns::UI_CAMPAIGNS as usize,
            cl::UI_CAMPAIGN_LEN,
            ui_levels::MAX_LEVELS,
            &mut fetch,
        )
        .unwrap_or_default();
        let selected = levels
            .chunks_exact(cl::UI_LEVEL_LEN)
            .filter_map(cl::read_ui_level)
            .find(|(game, id, _, _)| *game != cl::FREE && *id != cl::FREE && Some(*id) == map);
        let game_id = selected.as_ref().map(|l| l.0).or(campaign);
        let game = games
            .chunks_exact(cl::UI_CAMPAIGN_LEN)
            .filter_map(cl::read_ui_campaign)
            .find(|(id, name)| Some(*id) == game_id && *id != cl::FREE && !name.trim().is_empty())
            .map(|(_, name)| name)
            .unwrap_or_else(|| {
                if game_id == Some(RETAIL_CAMPAIGN) {
                    "Halo 2"
                } else {
                    "Campaign"
                }
                .into()
            });
        let picture = selected.as_ref().and_then(|(_, _, [group, datum], _)| {
            (*group == campaigns::CARD_GROUP && *datum != cl::FREE).then_some(*datum)
        });
        let level = selected
            .map(|l| l.3)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| {
                map.filter(|&id| id != cl::FREE)
                    .map_or_else(|| "Selected level".into(), |id| format!("Level {id}"))
            });
        let profiles = crate::skulls::profiles_or_default(&crate::layout_glue::ReadGm(m)).0;
        Self {
            game,
            level,
            difficulty,
            picture,
            profiles,
        }
    }

    pub(crate) fn sample() -> Self {
        Self {
            game: "Halo: Combat Evolved".into(),
            level: "The Silent Cartographer".into(),
            difficulty: 2,
            picture: None,
            profiles: vec!["Chief".into()],
        }
    }
}

pub struct Start(pub Arc<SkullsScreen>);

impl Start {
    pub fn class(self: &Arc<Self>, flow: Arc<PageFlow>) -> ListClass {
        let spec = self.presented();
        let block = |rect, font, colour| TextBlock {
            rect,
            font,
            colour,
            animation: skulls_menu::DESCRIPTION_ANIMATION,
        };
        let panel = Panel {
            art: vec![],
            texts: spec
                .texts
                .iter()
                .map(|t| PanelText {
                    block: block(t.rect, t.font, t.colour),
                    right: t.right,
                    bias: 0,
                })
                .collect(),
        };
        let d = spec.description.expect("skulls.start description");
        let ready = Arc::clone(&flow);
        let start = skulls_menu::level_select_list(
            ListClass::with_rows(
                "skulls-start-screen",
                SCREEN,
                Arc::clone(self) as Arc<dyn Rows>,
            ),
            LAYOUT,
        )
        .description(block(d.rect, d.font, d.colour))
        .panel(panel)
        .picture(crate::campaign_menu::PICTURE)
        .footer(skulls_menu::PLAY_FOOTER_ID)
        .pane_ready(Arc::new(move |_, _| {
            ready.opened.opened();
            Box::pin(async { Ok(()) })
        }));
        campaign_class(start, flow)
    }

    fn fields(&self) -> Vec<String> {
        let mission = self.0.mission();
        let mut fields = vec![
            mission
                .as_ref()
                .map(|m| text_fit::line(&m.game, 230))
                .unwrap_or_default(),
            mission
                .as_ref()
                .map(|m| text_fit::paragraph(&m.level, 230, 2).replace('\n', " "))
                .unwrap_or_default(),
            "Difficulty".into(),
            mission
                .as_ref()
                .map(|m| difficulty_name(m.difficulty))
                .unwrap_or_default()
                .into(),
        ];
        // Campaigns without setup choices cannot inherit another game's
        // edits. For editable campaigns read the pickers again on every visit.
        if !self.0.options().is_empty() {
            let mix = crate::setting_defs::sandbox_mix(&self.0.store()).for_campaign();
            for (label, value) in crate::campaign_info::selections(&mix) {
                fields.extend([label.to_owned(), text_fit::line(&value, 122)]);
            }
        }
        // The rally caption sits below the artwork, after all six possible
        // sandbox overrides, even when the mix fits a single line.
        fields.resize(FIELDS.len() - 1, String::new());
        fields.push(text_fit::line(
            &crate::campaign_menu::rally::selected_label(),
            220,
        ));
        fields
    }
}

const FIELDS: [&str; 17] = [
    "text.game",
    "text.level",
    "text.difficulty",
    "text.skill",
    "text.axis_0",
    "text.choice_0",
    "text.axis_1",
    "text.choice_1",
    "text.axis_2",
    "text.choice_2",
    "text.axis_3",
    "text.choice_3",
    "text.axis_4",
    "text.choice_4",
    "text.axis_5",
    "text.choice_5",
    "text.rally",
];

impl Rows for Start {
    fn title_text(&self) -> Option<String> {
        self.text(self.title())
    }

    fn count(&self) -> usize {
        1
    }
    fn title(&self) -> u32 {
        skulls_menu::START_TITLE_ID
    }
    fn texts(&self, row: i16) -> Vec<(u32, u32)> {
        if row == 0 {
            vec![(LABEL_SLOT, skulls_menu::PLAY_ID)]
        } else {
            vec![]
        }
    }
    fn press(&self, row: i16) -> Chosen {
        if row == 0 && self.0.mission().is_some() {
            Chosen::Act
        } else {
            Chosen::Nothing
        }
    }
    fn description(&self, row: i16) -> Option<u32> {
        (row == 0).then_some(skulls_menu::START_DESCRIPTION_ID)
    }
    fn text(&self, id: u32) -> Option<String> {
        (id == skulls_menu::START_DESCRIPTION_ID)
            .then(|| self.0.enabled_skulls())
            .or_else(|| crate::skulls_menu::page_text(id))
    }
    fn focused_panel(&self, row: i16) -> Option<Vec<String>> {
        (row == 0).then(|| self.presented().texts.into_iter().map(|t| t.text).collect())
    }
    fn prepare_picture(&self, _: &dyn GuestMemory, _: u32) -> Option<u32> {
        Some(self.0.mission().and_then(|m| m.picture).unwrap_or(u32::MAX))
    }
    fn content_spec(&self) -> Option<ScreenSpec> {
        Some(self.presented())
    }
}

impl Describe for Start {
    fn spec(&self) -> ScreenSpec {
        // ListPage adds the focused panel cells at the class's positions.
        let mut spec = self.presented();
        spec.texts.clear();
        spec
    }
}

impl Start {
    fn presented(&self) -> ScreenSpec {
        let mut s = ScreenSpec::new(SCREEN, skulls_menu::START_TITLE);
        s.list = ListPlace::from(Some(LAYOUT));
        s.style = ValueStyle::Inline;
        s.inputs = vec![Input::A, Input::B];
        s.footer = true;
        s.prompts = skulls_menu::RowLegend::Play.prompts();
        s.ids = vec![self.title(), skulls_menu::PLAY_FOOTER_ID];
        s.rows.push(
            RowSpec::action(skulls_menu::PLAY)
                .describe(&self.0.enabled_skulls())
                .ids(&[skulls_menu::PLAY_ID, skulls_menu::START_DESCRIPTION_ID]),
        );
        s.rows[0].prompts = Some(s.prompts.clone());
        s.art = crate::ui_kit::screens::skulls_art();
        s.texts = FIELDS
            .into_iter()
            .zip(self.fields())
            .map(|(id, text)| PaneText {
                id: id.into(),
                text,
                rect: [0; 4],
                font: 1,
                colour: [1.; 3],
                right: false,
            })
            .collect();
        let doc = data::require(SCREEN).expect("skulls.start screen");
        data::present(&s, &doc, &data::active_design()).expect("skulls.start layout")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{h1_options, skulls};
    use guest_layout::testing::FakeGuest;

    fn setup() -> Arc<SkullsScreen> {
        Arc::new(SkullsScreen::new(Arc::new(settings::Store::defaults(
            crate::setting_defs::ALL,
        ))))
    }

    #[test]
    fn selected_map_supplies_the_game_mission_and_art_even_with_a_stale_campaign_id() {
        let mut m = FakeGuest::new();
        let (globals, ui, games, levels) = (0x1000, 0x2000, 0x3000, 0x5000);
        let game = crate::ui_kit::screens::campaign_picker_sample().state;
        let b = &game.built[0];
        let level = &b.levels[3];
        let picture = 0xe011_0023;
        m.put_u32(campaigns::GLOBALS_TAG, globals)
            .put_u32(globals + campaigns::MATG_UI, 1)
            .put_u32(globals + campaigns::MATG_UI + 4, ui)
            .put_u32(ui + campaigns::UI_CAMPAIGNS, 1)
            .put_u32(ui + campaigns::UI_CAMPAIGNS + 4, games)
            .put_u32(ui + campaigns::UI_LEVELS, 2)
            .put_u32(ui + campaigns::UI_LEVELS + 4, levels)
            .put(games, &cl::ui_campaign_record(b))
            .put(
                levels,
                &cl::ui_level_record(b.campaign_id, &b.levels[0], [0, cl::FREE]),
            )
            .put(
                levels + cl::UI_LEVEL_LEN as u32,
                &cl::ui_level_record(b.campaign_id, level, [campaigns::CARD_GROUP, picture]),
            );
        let mission = Mission::selected(&m, Some(level.map_id), Some(RETAIL_CAMPAIGN), 3);
        assert_eq!(mission.game, b.names[0]);
        assert_eq!(mission.level, level.names[0]);
        assert_eq!(mission.picture, Some(picture));
        assert_eq!(mission.profiles, [skulls::DEFAULT_PROFILE]);
        let setup = setup();
        setup.open_for("Chief".into(), h1_options::CAMPAIGN, Some(mission));
        let start = Start(setup);
        assert_eq!(start.prepare_picture(&m, 55), Some(picture));
        assert_eq!(start.fields()[3], "Legendary");
        let missing = Mission::selected(&m, Some(87), Some(RETAIL_CAMPAIGN), 0);
        assert_eq!(missing.level, "Level 87");
        assert_eq!(missing.game, "Halo 2");
        assert_eq!(missing.picture, None);
    }

    #[test]
    fn review_reflects_picker_edits_and_only_the_enabled_skulls_of_signed_in_players() {
        let setup = setup();
        let start = Start(Arc::clone(&setup));
        assert_eq!(start.press(0), Chosen::Nothing);
        let mut mission = Mission::sample();
        mission.profiles.push("Arbiter".into());
        setup.open_for("Chief".into(), h1_options::CAMPAIGN, Some(mission));
        assert_eq!(setup.press(0), Chosen::Push(h1_options::CAMPAIGN_SCREEN));
        let sandbox = h1_options::CampaignPage(setup.store());
        assert_eq!(sandbox.press(0), Chosen::Push(SCREEN));
        assert_eq!(start.press(0), Chosen::Act);
        assert_eq!(start.press(1), Chosen::Nothing);
        assert_eq!(
            start.text(skulls_menu::START_DESCRIPTION_ID).unwrap(),
            "No skulls enabled"
        );
        let st = setup.store();
        let choose = |row, choice: &str| {
            let p = h1_options::pick(&st, row);
            (p.set)(p.values.iter().position(|v| v == choice).unwrap());
        };
        choose(&h1_options::CAMPAIGN_SANDBOX, "Halo 3");
        let uniform = start.focused_panel(0).unwrap();
        assert_eq!(uniform[4..6], ["Sandbox", "Halo 3"]);
        assert!(uniform[6..16].iter().all(String::is_empty));
        assert_eq!(uniform[16], "Mission Start");
        choose(&h1_options::CAMPAIGN_GAMEPLAY, "Halo 1");
        choose(&h1_options::CAMPAIGN_BIPEDS, "Halo 2");
        choose(&h1_options::AI_CHARACTERS, "Native");
        choose(&h1_options::CAMPAIGN_VEHICLES, "Halo 1");
        skulls::record_pickup(&st, &["Chief".into(), "Arbiter".into()], 12);
        skulls::record_pickup(&st, &["Chief".into()], 6);
        skulls::record_pickup(&st, &["Arbiter".into()], skulls::TOTAL - 1);
        skulls::record_pickup(&st, &["Someone else".into()], 0);
        let flip = setup.pick(setup.row_of_skull(6).unwrap()).unwrap();
        (flip.set)(1);
        let spec = start.content_spec().unwrap();
        assert_eq!(
            spec.description_text().unwrap(),
            "2 skulls enabled: Mythic, Invincible"
        );
        let cells = start.focused_panel(0).unwrap();
        assert_eq!(
            cells[..16],
            [
                "Halo: Combat Evolved",
                "The Silent Cartographer",
                "Difficulty",
                "Heroic",
                "HUD",
                "Halo 3",
                "Gameplay",
                "Halo 1",
                "Player",
                "Halo 2",
                "AI Characters",
                "Native",
                "Weapons",
                "Halo 3",
                "Vehicles",
                "Halo 1"
            ]
        );
        assert_eq!(
            spec.texts.iter().map(|t| &t.text).collect::<Vec<_>>(),
            cells.iter().collect::<Vec<_>>()
        );
        // Follow Sandbox values change together after returning to Sandbox.
        choose(&h1_options::CAMPAIGN_SANDBOX, "Halo 2");
        let revised = start.focused_panel(0).unwrap();
        assert_eq!(
            [revised[5].as_str(), revised[13].as_str()],
            ["Halo 2", "Halo 2"]
        );
        assert_eq!(revised[7], "Halo 1");
        (flip.set)(0);
        assert_eq!(
            start.presented().description_text().unwrap(),
            "3 skulls enabled: Blind, Mythic, Invincible"
        );
    }

    #[test]
    fn a_campaign_without_options_does_not_show_another_campaign_s_choices() {
        let setup = setup();
        h1_options::choose(&setup.store(), &h1_options::CAMPAIGN_SANDBOX, 1);
        setup.open_for("Chief".into(), &[], Some(Mission::sample()));
        let cells = Start(setup).focused_panel(0).unwrap();
        assert_eq!(cells[3], "Heroic");
        assert!(cells[4..16].iter().all(String::is_empty));
    }

    #[test]
    fn all_skulls_fit_the_start_description_and_the_panel_clears_the_footer() {
        let setup = setup();
        let mut mission = Mission::sample();
        mission.level = "A long mission title that needs two lines of space".into();
        setup.open_for("Chief".into(), h1_options::CAMPAIGN, Some(mission));
        for i in 0..skulls::TOTAL {
            skulls::record_pickup(&setup.store(), &["Chief".into()], i);
        }
        h1_options::choose(&setup.store(), &h1_options::CAMPAIGN_SANDBOX, 1);
        h1_options::choose(&setup.store(), &h1_options::CAMPAIGN_GAMEPLAY, 1);
        let spec = Start(setup).presented();
        assert_eq!(spec.texts[15].text, "Halo 1");
        assert_eq!(spec.texts[16].id, "text.rally");
        let skulls = spec.description_text().unwrap();
        assert!(skulls.encode_utf16().count() < 256, "{skulls}");
        assert!(skulls.starts_with("21 skulls enabled: "));
        for def in &skulls::SKULLS {
            assert!(skulls.contains(def.label));
        }
        let [top, left, bottom, right] = spec.description.unwrap().rect;
        let lines = crate::ui_kit::spec::wrap(&skulls, i32::from(right - left), &text_fit::width);
        assert!(lines.len() * 20 <= (top - bottom) as usize, "{lines:?}");
        assert!(bottom > -187);
        for (i, t) in spec.texts.iter().enumerate() {
            for other in &spec.texts[..i] {
                let [a, b, c, d] = other.rect;
                assert!(
                    t.rect[0] <= c || t.rect[2] >= a || t.rect[1] >= d || t.rect[3] <= b,
                    "{t:?} overlaps {other:?}"
                );
            }
            assert!(
                t.rect[2] > top
                    && (t.rect[3] < skulls_menu::PICTURE_BOX[1]
                        || t.rect[0] < skulls_menu::PICTURE_BOX[2]),
                "{t:?}"
            );
            // The guest strips line breaks and wraps at the widget edge.
            // Measure the lines the player sees, including each single-row cell.
            let width = i32::from(t.rect[3] - t.rect[1]);
            let wrapped = crate::ui_kit::spec::wrap(&t.text, width, &text_fit::width);
            if t.id == "text.level" {
                assert_eq!(wrapped.len(), 2);
                assert_eq!(
                    wrapped.join(" "),
                    "A long mission title that needs two lines of space"
                );
            }
            assert!(
                wrapped.iter().all(|line| text_fit::width(line) <= width),
                "{t:?}"
            );
            assert!(
                wrapped.len() * 20 <= (t.rect[0] - t.rect[2]) as usize,
                "{t:?}"
            );
        }
    }
}
