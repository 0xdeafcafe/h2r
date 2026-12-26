//! The Forge screens offline: each a [`Page`] over its real class
//! ([`ListPage`] on a [`ForgeScreen`]) showing sample sheets, for
//! `h2 ui preview forge.*`, the sheet and the table tests.

use std::sync::Arc;

use super::screen::ForgeScreen;
use super::sheet::{self, Ask, Group, Item, Kind, Sheet, Tool};
use super::waves::{self, WavesAsk};
use crate::ui_kit::input::Input;
use crate::ui_kit::page::{Driven, Focus, ListEffect, ListPage, Live, Page, described, focus_line};
use crate::ui_kit::spec::{Describe, ScreenSpec};

/// A sample palette: three groups, unsorted, as a map lists its blocks.
pub fn sample_items() -> Vec<Item> {
    [
        (Group::Machines, "Gate", 0, 12),
        (Group::Scenery, "Beacon", 2, 12),
        (Group::Machines, "Button", 1, 12),
        (Group::Scenery, "Lantern", 0, 12),
        (Group::Scenery, "Marker", 0, 12),
        (Group::Scenery, "Panel", 0, 12),
        (Group::Scenery, "Pillar", 0, 12),
        (Group::Scenery, "Ramp", 0, 1),
        (Group::Scenery, "Tray", 0, 0),
        (Group::Crates, "Barrel", 3, 9),
    ]
    .into_iter()
    .map(|(group, name, placed, left)| Item {
        group,
        name: name.into(),
        placed,
        left,
        hidden: false,
    })
    .collect()
}

pub fn sample_thing(block: forge::BlockKind, kind: forge::ThingKind) -> forge::Thing {
    forge::Thing {
        id: forge::Endpoint::Base {
            block,
            index: 0,
            print: None,
        },
        block,
        kind,
        own: true,
        frame: forge::Frame::default(),
        fields: if kind == forge::ThingKind::Goal {
            vec![
                ("type", forge::Value::Int(0)),
                ("team", forge::Value::Int(0)),
                ("identifier", forge::Value::Int(0)),
            ]
        } else {
            vec![(
                "palette index",
                forge::Value::Tag(Some(forge::TagKey {
                    group: "scen".into(),
                    path: r"fixture\beacon".into(),
                })),
            )]
        },
        changed: false,
    }
}

/// A block-out piece's Properties: the object rows, then the piece's.
fn piece_sheet() -> Sheet {
    let facts = super::blockout::sample();
    let mut sheet = sheet::properties_sheet(
        &super::blockout::name(&facts.def),
        &sample_thing(forge::BlockKind::Crates, forge::ThingKind::Piece),
        0.,
    )
    .expect("rows");
    sheet.rows.extend(super::blockout::piece_rows(&facts));
    sheet
}

/// Each screen's named sample sheets.
pub fn samples(kind: Kind) -> Vec<(&'static str, Sheet)> {
    let at = |sheet: &Sheet, focus: usize| Sheet {
        focus,
        ..sheet.clone()
    };
    match kind {
        Kind::Objects => {
            let items = sample_items();
            vec![
                ("open", sheet::objects(&items, 1).expect("objects")),
                ("first", sheet::objects(&items, 0).expect("objects")),
                (
                    "blockout",
                    super::blockout::with_groups(sheet::objects(&items, 1)),
                ),
            ]
        }
        Kind::Properties => vec![
            (
                "piece",
                piece_sheet(),
            ),
            (
                "size",
                super::blockout::size_sheet(&super::blockout::sample().def),
            ),
            (
                "material",
                super::blockout::material_sheet(&super::blockout::sample()),
            ),
            (
                "beacon",
                sheet::properties_sheet(
                    "Beacon",
                    &sample_thing(forge::BlockKind::Scenery, forge::ThingKind::Object),
                    17.5,
                )
                .expect("rows"),
            ),
            (
                // An own item spawner of a collection the document changes,
                // in a kit session: its Team, Spare clips, Place at start, Restore original
                // and Duplicate rows.
                "spawner",
                sheet::properties_sheet_with(
                    "Rifles",
                    &forge::Thing {
                        changed: true,
                        fields: vec![
                            ("respawn time", forge::Value::Int(30)),
                            ("abandon limit", forge::Value::Int(120)),
                            ("game type 1", forge::Value::Int(12)),
                            ("game type 2", forge::Value::Int(12)),
                            ("game type 3", forge::Value::Int(12)),
                            ("game type 4", forge::Value::Int(12)),
                        ],
                        ..sample_thing(
                            forge::BlockKind::NetgameEquipment,
                            forge::ThingKind::ItemSpawner,
                        )
                    },
                    0.,
                    &sheet::Extras {
                        kit: true,
                        team: Some(1),
                        spare_clips: Some(Some(2)),
                        place_at_start: Some(false),
                        ..sheet::Extras::default()
                    },
                )
                .expect("rows"),
            ),
            (
                // A starting point of the map's own set to High: its Team
                // and Weight rows.
                "start",
                sheet::properties_sheet_with(
                    "Starting point",
                    &forge::Thing {
                        fields: vec![("team", forge::Value::Int(1))],
                        ..sample_thing(
                            forge::BlockKind::StartingLocations,
                            forge::ThingKind::StartingPoint,
                        )
                    },
                    90.,
                    &sheet::Extras {
                        weight: Some(Some(forge_doc::SpawnWeight::High)),
                        ..sheet::Extras::default()
                    },
                )
                .expect("rows"),
            ),
            (
                "gate",
                sheet::properties_sheet(
                    "Gate",
                    &sample_thing(forge::BlockKind::NetgameFlags, forge::ThingKind::Goal),
                    90.,
                )
                .expect("rows"),
            ),
        ],
        Kind::Coordinates => vec![(
            "beacon",
            sheet::coordinates_sheet(
                "Beacon",
                forge::Frame {
                    position: [1.25, -2.5, 3.75],
                    rotation: [0.5, 0.25, -0.5],
                },
            ),
        )],
        Kind::Tools => vec![
            ("objects", sheet::tools(Tool::Objects)),
            ("links", sheet::tools(Tool::Links)),
            ("nav", sheet::tools(Tool::Nav)),
            ("ai", sheet::tools(Tool::Ai)),
        ],
        Kind::Settings => vec![
            ("open", sheet::settings(2, 0, false)),
            ("fine", sheet::settings(0, 0, true)),
        ],
        Kind::Link => vec![
            (
                "teleporter",
                sheet::link("Teleporter sender 2", "Teleporter receiver 5", "Channel 3"),
            ),
            (
                "device",
                sheet::link("Gate", "Lift", "Its device group applies on Rebuild map."),
            ),
        ],
        Kind::Question => vec![
            ("delete-linked", sheet::question(Ask::DeleteLinked, "")),
            ("restore", sheet::question(Ask::Restore, "")),
            ("overwrite", sheet::question(Ask::Overwrite, "Courtyard")),
            ("leave", sheet::question(Ask::Leave, "")),
            ("load", sheet::question(Ask::Load, "")),
            (
                "delete-variant",
                sheet::question(Ask::DeleteVariant, "Courtyard"),
            ),
            ("reset-waves", sheet::question(Ask::Waves(WavesAsk::Reset), "")),
            (
                "remove-round",
                sheet::question(Ask::Waves(WavesAsk::RemoveRound(1)), ""),
            ),
            (
                "start-from",
                sheet::question(Ask::Waves(WavesAsk::StartFrom(1)), "Attrition"),
            ),
        ],
        // A state a tab, in the strip's order (`SheetPage::step` steps
        // them).
        Kind::Menu => {
            let facts = super::menu::sample_facts();
            super::menu::Tab::ALL
                .into_iter()
                .map(|tab| (tab.state(), super::menu::sheet(tab, &facts)))
                .collect()
        }
        Kind::Waves => {
            let f = waves::sample_facts();
            let open = waves::waves_sheet(&f);
            let last = at(&open, open.rows.len() - 1);
            vec![("open", open), ("last", last)]
        }
        Kind::Rounds => {
            let open = waves::rounds_sheet(&waves::sample_facts());
            let add = at(&open, open.rows.len() - 1);
            vec![("open", open), ("add", add)]
        }
        Kind::Round => {
            let f = waves::sample_facts();
            let open = waves::round_sheet(&f, 0).expect("round 1");
            let second = waves::round_sheet(&f, 1).expect("round 2");
            vec![("open", open), ("second", second)]
        }
        Kind::Wave => {
            let f = waves::sample_facts();
            let open = waves::wave_sheet(&f, 0, 0).expect("wave 1");
            let boss = waves::wave_sheet(&f, 0, 4).expect("the boss wave");
            let drop = waves::drop_sheet(&f, 1).expect("drop zone 1");
            vec![("open", open), ("boss", boss), ("drop", drop)]
        }
        Kind::Squads => {
            let open = waves::squads_sheet(&waves::sample_facts(), 0, 0).expect("wave 1");
            let add = at(&open, open.rows.len() - 1);
            vec![("open", open), ("add", add)]
        }
        Kind::Squad => {
            let f = waves::sample_facts();
            let at_squad = |squad| waves::At {
                round: 0,
                wave: 0,
                squad,
            };
            let elite = waves::squad_sheet(&f, at_squad(0)).expect("squad 1");
            let grunt = waves::squad_sheet(&f, at_squad(1)).expect("squad 2");
            vec![("open", elite), ("unbuilt", grunt)]
        }
        Kind::WaveProblems => {
            let open = waves::problems_sheet(&waves::sample_facts()).expect("problems");
            vec![("open", open)]
        }
        Kind::EnemyTypes => {
            let open = waves::enemy_types_sheet(&waves::sample_enemy_types()).expect("types");
            let last = at(&open, open.rows.len() - 1);
            vec![("open", open), ("last", last)]
        }
        Kind::ObjectActions => {
            let open = super::object_menu::sample();
            let last = at(&open, open.rows.len() - 1);
            vec![("open", open), ("last", last)]
        }
        Kind::MapLimits => {
            let open = super::map_limits::sheet(&super::map_limits::Usage::sample());
            let last = at(&open, open.rows.len() - 1);
            let unavailable = super::map_limits::sheet(&super::map_limits::Usage::default());
            vec![("open", open), ("last", last), ("unavailable", unavailable)]
        }
        Kind::Controls => {
            let open = sheet::controls();
            let last = at(&open, open.rows.len() - 1);
            vec![("open", open), ("last", last)]
        }
        Kind::Games => {
            use forge_doc::games::GameSet;
            let open = super::games::sheet(GameSet::of(&[2, 3]));
            let done = at(&super::games::sheet(GameSet::ALL), 8);
            vec![("open", open), ("all", done)]
        }
        Kind::Variants => {
            let rows = sample_variants();
            let open = super::variants::list_sheet(&rows, Some("Courtyard"));
            let unusable = at(&open, 3);
            let empty = super::variants::list_sheet(&[], None);
            vec![("open", open), ("unusable", unusable), ("empty", empty)]
        }
        Kind::Variant => {
            let rows = sample_variants();
            let open = Some("Courtyard");
            vec![
                ("saved", super::variants::variant_sheet(&rows[0], open)),
                ("open", super::variants::variant_sheet(&rows[1], open)),
                ("live", super::variants::variant_sheet(&rows[2], open)),
                ("unusable", super::variants::variant_sheet(&rows[3], open)),
            ]
        }
    }
}

/// Sample map variants: two saved (the second is the open one), one from
/// Xbox Live and one that fails a check.
pub fn sample_variants() -> Vec<super::variants::Row> {
    use super::variants::Row;
    let row = |file: &str, name: &str, saved, sentence: Option<String>| Row {
        file: file.into(),
        name: name.into(),
        saved,
        upload: saved && sentence.is_none(),
        sentence,
    };
    vec![
        row("Arena", "Arena", true, None),
        row("Courtyard", "Courtyard", true, None),
        row("Two_Towers", "Two Towers", false, None),
        row(
            "Old_Arena",
            "Old Arena",
            true,
            Some(forge::files::variants::Problem::BaseHash.sentence("Old Arena", "court")),
        ),
    ]
}

/// A Forge screen in one of its sample sheets, its focus where the
/// presses left it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub sample: usize,
    pub focus: usize,
}

pub struct SheetPage {
    kind: Kind,
    samples: Vec<(&'static str, Sheet)>,
}

impl SheetPage {
    pub fn new(kind: Kind) -> Self {
        SheetPage {
            kind,
            samples: samples(kind),
        }
    }

    /// The screen showing sample `s`: a class of its own, so a page's
    /// presses never reach another's.
    pub fn screen(&self, s: Shown) -> Arc<ForgeScreen> {
        let screen = ForgeScreen::new(self.kind);
        let sheet = Sheet {
            focus: s.focus,
            ..self.samples[s.sample].1.clone()
        };
        screen.show(sheet).expect("a sample fits its screen");
        Arc::new(screen)
    }
}

impl Page for SheetPage {
    type State = Shown;
    type Event = Input;
    type Effect = ListEffect;

    fn step(&self, s: &mut Shown, input: Input) -> ListEffect {
        // The Forge menu's tabs are its samples: a step of the strip
        // shows the next one, focused on its first row.
        let (kind, button) = input.event();
        if self.kind == Kind::Menu
            && let Some(right) = super::menu::turn_of(kind, button)
        {
            let tab = super::menu::Tab::ALL[s.sample % super::menu::Tab::ALL.len()].next(right);
            *s = Shown {
                sample: tab.index(),
                focus: 0,
            };
            return ListEffect::Hook;
        }
        let screen = self.screen(*s);
        let page = ListPage::new(screen.class(), described(&screen));
        let mut focus = Focus(s.focus);
        let e = page.step(&mut focus, input);
        s.focus = focus.0;
        e
    }

    fn handled(e: &ListEffect) -> bool {
        *e != ListEffect::None
    }

    fn spec(&self, s: &Shown) -> ScreenSpec {
        self.screen(*s).spec()
    }

    fn states(&self) -> Vec<(String, Shown)> {
        self.samples
            .iter()
            .enumerate()
            .map(|(i, (name, sheet))| {
                (
                    name.to_string(),
                    Shown {
                        sample: i,
                        focus: sheet.focus,
                    },
                )
            })
            .collect()
    }

    fn summary(&self, s: &Shown) -> String {
        let spec = self.spec(s);
        format!("{} | {}", spec.title, focus_line(&spec))
    }
}

/// The page of the Forge screen `name`, for `h2 ui preview`.
pub fn live(name: &str) -> Option<Box<dyn Live>> {
    Some(Box::new(Driven::new(SheetPage::new(Kind::of_screen(
        name,
    )?))))
}
