//! The scenario references shown both in Level and in Properties.

use std::collections::BTreeSet;

use ::rules::events::{Action as EventAction, Kind, Resolver, Trigger};
use hs::Item;
use scenario_edit::encounters::Target as SquadTarget;
use scenario_edit::layout::{BLOCKS, POSITION_GROUP_FIELD, POWER_GROUP_FIELD};
use scenario_edit::{BlockKind, Scenario, Value};

use crate::app::events::{EventsNow, Reading};
use crate::app::{Action, App, EncounterAction, ScriptAction};
use crate::ui::kit::{form, icon::Icon, row::Row, words};
use crate::ui::shell::Cx;

type Placement = (BlockKind, usize);
const DEVICES: [BlockKind; 3] = [
    BlockKind::Controls,
    BlockKind::Machines,
    BlockKind::LightFixtures,
];
const GROUP_FIELDS: [&str; 2] = [POSITION_GROUP_FIELD, POWER_GROUP_FIELD];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum End {
    Placement(Placement),
    Volume(usize),
    Squad(usize),
    Script(Item),
    Event(usize),
}

impl End {
    pub(super) fn selected(app: &App) -> Option<Self> {
        if let Some(index) = app.session.selected_volume() {
            return Some(Self::Volume(index));
        }
        if matches!(
            app.world_tool(),
            crate::app::world_tool::WorldTool::Squad | crate::app::world_tool::WorldTool::Event
        ) && let Some(SquadTarget::Squad(i) | SquadTarget::Start(i, _)) = app.encounters.selected
        {
            return Some(Self::Squad(i));
        }
        app.session.selected().map(Self::Placement)
    }

    pub(super) fn handle(self, app: &App, related: &[Link]) -> bool {
        !related.is_empty()
            || match self {
                Self::Placement(at) => {
                    app.session
                        .scenario()
                        .is_some_and(|s| teleporter(s, at).is_some())
                        || matches!(
                            at.0,
                            BlockKind::Controls | BlockKind::Machines | BlockKind::DeviceGroups
                        )
                }
                _ => false,
            }
    }

    fn from_key(key: &str) -> Option<Self> {
        if let Some(index) = key.strip_prefix("volume-") {
            return index.parse().ok().map(Self::Volume);
        }
        if let Some(index) = key.strip_prefix("squad-") {
            return index.parse().ok().map(Self::Squad);
        }
        super::level::entry_of(key).map(Self::Placement)
    }
}

pub(super) struct Link {
    pub target: End,
    pub name: String,
    pub why: String,
    icon: Icon,
}

fn int(s: &Scenario, (kind, index): Placement, field: &str) -> Option<i64> {
    s.get(kind, index, field).ok().and_then(Value::as_int)
}

fn teleporter(s: &Scenario, at: Placement) -> Option<(i64, i64)> {
    let ty = super::level::teleporter_kind(s, at)?;
    Some((ty, int(s, at, "identifier").unwrap_or(-1)))
}

fn device_group(s: &Scenario, at: Placement, field: &str) -> Option<usize> {
    let group = usize::try_from(int(s, at, field)?).ok()?;
    (group < s.block(BlockKind::DeviceGroups).len()).then_some(group)
}

fn parent(s: &Scenario, index: usize) -> Option<Placement> {
    let name = s.volumes.triggers.get(index)?.parent?;
    let (kind, row) = s.names.target(usize::from(name))?;
    let kind = BLOCKS
        .iter()
        .find(|block| block.object_type == Some(kind))?
        .kind;
    let row = usize::try_from(row).ok()?;
    (row < s.block(kind).len()).then_some((kind, row))
}

fn placement(app: &App, at: Placement, icon: Icon, why: impl Into<String>) -> Link {
    Link {
        target: End::Placement(at),
        name: {
            let name = super::parts::called(app, at.0, at.1).0;
            if icon == Icon::Teleporter {
                format!("{name} #{}", at.1)
            } else {
                name
            }
        },
        why: why.into(),
        icon,
    }
}

fn volume(s: &Scenario, index: usize, why: impl Into<String>) -> Option<Link> {
    s.volumes.triggers.get(index)?;
    Some(Link {
        target: End::Volume(index),
        name: s.volumes.caption(index),
        why: why.into(),
        icon: Icon::Volume,
    })
}

pub(super) fn read(app: &App, at: End, events: Option<&EventsNow>) -> Vec<Link> {
    let mut links = Vec::new();
    let Some(s) = app.session.scenario() else {
        return links;
    };
    match at {
        End::Placement(at) => {
            if let Some((ty, channel)) = teleporter(s, at).filter(|(_, c)| *c >= 0) {
                let why = if ty == 7 {
                    "Comes out at"
                } else {
                    "Receives from"
                };
                for i in 0..s.block(at.0).len() {
                    let other = (at.0, i);
                    if teleporter(s, other) == Some((15 - ty, channel)) {
                        links.push(placement(app, other, Icon::Teleporter, why));
                    }
                }
            }
            if at.0 == BlockKind::DeviceGroups || DEVICES.contains(&at.0) {
                let groups: BTreeSet<_> = if at.0 == BlockKind::DeviceGroups {
                    BTreeSet::from([at.1])
                } else {
                    GROUP_FIELDS
                        .into_iter()
                        .filter_map(|field| {
                            let group = device_group(s, at, field)?;
                            links.push(placement(
                                app,
                                (BlockKind::DeviceGroups, group),
                                Icon::Group,
                                if field == POSITION_GROUP_FIELD {
                                    "Position group"
                                } else {
                                    "Power group"
                                },
                            ));
                            Some(group)
                        })
                        .collect()
                };
                for kind in DEVICES {
                    for i in 0..s.block(kind).len() {
                        let other = (kind, i);
                        if other != at
                            && GROUP_FIELDS.into_iter().any(|field| {
                                device_group(s, other, field)
                                    .is_some_and(|group| groups.contains(&group))
                            })
                        {
                            let icon = match kind {
                                BlockKind::Machines => Icon::Door,
                                BlockKind::LightFixtures => Icon::Light,
                                _ => Icon::Device,
                            };
                            let why = if at.0 == BlockKind::DeviceGroups {
                                "Member"
                            } else {
                                "Shares device group"
                            };
                            links.push(placement(app, other, icon, why));
                        }
                    }
                }
            }
            if !s.names_of(at.0, at.1).is_empty() {
                links.extend(
                    (0..s.volumes.triggers.len())
                        .filter(|&i| parent(s, i) == Some(at))
                        .filter_map(|i| volume(s, i, "Child trigger")),
                );
            }
        }
        End::Volume(index) => {
            if let Some(at) = parent(s, index) {
                let icon = super::level::icon_for(s, at);
                links.push(placement(app, at, icon, "Parent object"));
            }
        }
        End::Squad(index) => {
            let Some(state) = app.session.encounters() else {
                return links;
            };
            let Some(squad) = state.now.squads.get(index) else {
                return links;
            };
            let name = squad.name();
            if let Ok(loaded) = app.scripts_loaded() {
                for (id, name, volumes) in loaded.squad_uses(index) {
                    links.push(Link {
                        target: End::Script(id),
                        name: name.to_owned(),
                        why: "Used in script".into(),
                        icon: Icon::Script,
                    });
                    links.extend(
                        volumes
                            .into_iter()
                            .filter_map(|i| volume(s, i, format!("Also named in {name}"))),
                    );
                }
            }
            if let Some(now) = events.filter(|now| now.reading == Reading::Ready) {
                for (i, event) in now.list.events.iter().enumerate() {
                    let names_squad = event.actions.iter().any(|action| match action {
                        EventAction::SpawnSquad { squad, .. }
                        | EventAction::Order { squad, .. } => squad.eq_ignore_ascii_case(&name),
                        _ => false,
                    });
                    if !names_squad {
                        continue;
                    }
                    links.push(Link {
                        target: End::Event(i),
                        name: event.name.clone(),
                        why: "Used by event".into(),
                        icon: Icon::Event,
                    });
                    if let Trigger::Enters { area, .. } | Trigger::Leaves { area, .. } = &event.when
                        && !now.level.names.is_flag(area)
                        && let Some(thing) = now
                            .level
                            .names
                            .find(area)
                            .filter(|thing| thing.kind == Kind::Area)
                    {
                        let mut matches = s
                            .volumes
                            .triggers
                            .iter()
                            .enumerate()
                            .filter(|(_, v)| v.name.as_deref() == Some(thing.label.as_str()));
                        if let (Some((index, _)), None) = (matches.next(), matches.next()) {
                            links.extend(volume(s, index, format!("Triggers {}", event.name)));
                        }
                    }
                }
            }
        }
        End::Script(_) | End::Event(_) => {}
    }
    links
}

pub(super) fn edit(app: &App, from: &str, to: End) -> Result<Action, String> {
    let from = End::from_key(from).ok_or("The source row is no longer available")?;
    if from == to {
        return Err("Choose a different row".into());
    }
    let s = app
        .session
        .scenario()
        .ok_or("Open a level to link its entries")?;
    let (End::Placement(a), End::Placement(b)) = (from, to) else {
        return Err(match (from, to) {
            (End::Squad(_) | End::Script(_) | End::Event(_), _)
            | (_, End::Squad(_) | End::Script(_) | End::Event(_)) => {
                "Change that relationship in the script or event that uses the squad"
            }
            _ => "Trigger parents are read from the level and have no parent edit in Studio",
        }
        .into());
    };
    let (at, field, value) = match (teleporter(s, a), teleporter(s, b)) {
        (Some((7, _)), Some((8, channel))) => (a, "identifier", channel),
        (Some((8, channel)), Some((7, _))) => (b, "identifier", channel),
        (Some(_), _) | (_, Some(_)) => {
            return Err("Choose a teleporter entrance and an exit".into());
        }
        _ => device_edit(s, a, b)?,
    };
    if value < 0 {
        return Err("The exit has no valid channel. Set its Channel in Properties first".into());
    }
    let block = s.block(at.0);
    if !block.def.field(field).is_some_and(|def| def.editable) {
        return Err("The level keeps this field read-only".into());
    }
    if int(s, at, field) == Some(value) {
        return Err("These rows already share that link".into());
    }
    Ok(Action::SetField {
        block: at.0,
        index: at.1,
        field: field.into(),
        value: Value::Int(value),
        merge: None,
    })
}

fn device_edit(
    s: &Scenario,
    a: Placement,
    b: Placement,
) -> Result<(Placement, &'static str, i64), String> {
    let (device, field, group) = match (a.0, b.0) {
        (BlockKind::DeviceGroups, kind) if DEVICES.contains(&kind) => {
            (b, POSITION_GROUP_FIELD, a.1)
        }
        (kind, BlockKind::DeviceGroups) if DEVICES.contains(&kind) => {
            (a, POSITION_GROUP_FIELD, b.1)
        }
        (BlockKind::Controls, BlockKind::Machines) | (BlockKind::Machines, BlockKind::Controls) => {
            let (switch, door) = if a.0 == BlockKind::Controls {
                (a, b)
            } else {
                (b, a)
            };
            let held = |at| {
                GROUP_FIELDS
                    .into_iter()
                    .find_map(|field| device_group(s, at, field).map(|group| (field, group)))
            };
            if let Some((field, group)) = held(door) {
                (switch, field, group)
            } else if let Some((field, group)) = held(switch) {
                (door, field, group)
            } else {
                return Err("Give the switch or machine a device group first".into());
            }
        }
        _ => {
            return Err(
                "Choose compatible teleporters, a switch and machine, or a device and its group"
                    .into(),
            );
        }
    };
    if group >= s.block(BlockKind::DeviceGroups).len() {
        return Err("That device group is no longer in the level".into());
    }
    Ok((device, field, group as i64))
}

/// Draw the same references in the inspector and return the visited entry.
pub(super) fn properties(
    ui: &dear_imgui_rs::Ui,
    open: &mut bool,
    links: &[Link],
    handle: bool,
) -> Option<End> {
    if links.is_empty() && !handle {
        return None;
    }
    form::band(
        ui,
        "placement-links",
        "Links",
        &links.len().to_string(),
        open,
    );
    if !*open {
        return None;
    }
    if links.is_empty() {
        words::muted(
            ui,
            "Drag the dot on the selected Level row onto another entry.",
        );
    }
    let mut picked = None;
    for (i, link) in links.iter().enumerate() {
        let hit = Row::new(&format!("relation-{i}"), &link.name)
            .icon(link.icon)
            .link()
            .note(&link.why)
            .does(&link.why)
            .show(ui);
        if hit.clicked || hit.opened {
            picked = Some(link.target);
        }
    }
    picked
}

pub(super) fn visit(cx: &mut Cx<'_, '_>, target: End) {
    use crate::app::{shell::Dest, world_tool::WorldTool};
    match target {
        End::Placement(at) => cx.actions.push(Action::Select(Some(at))),
        End::Volume(i) => cx.actions.push(Action::SelectVolume(Some(i))),
        End::Squad(i) => {
            if let Err(why) = cx.app.take_world_tool(WorldTool::Squad) {
                cx.app.info(why);
                return;
            }
            cx.actions
                .push(Action::Encounter(EncounterAction::Select(Some(
                    SquadTarget::Squad(i),
                ))));
        }
        End::Script(item) => {
            cx.actions.push(Action::Go(Dest::Key("scripts".into())));
            cx.actions.push(Action::Script(ScriptAction::Select(item)));
        }
        End::Event(i) => super::events::follow(cx, i, None),
    }
}
