//! A trigger volume: its box, and what in the level uses it.

use scenario_edit::volumes::{BspSwitch, Frame, Holder, VolumeKind};

use super::{Steps, shown};
use crate::app::shortcuts::Command;
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App};
use crate::ui::kit::button::{self, Button, Tool};
use crate::ui::kit::tokens::size;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::bar;
use crate::ui::kit::field::{self, Change, Combo, Number, Shown, TextField, Vector};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

const UNPLACED: &str = "It moves with a placed object, which only a running game puts in its place";
/// The least a side of a box can be.
const THIN: f32 = 0.01;

/// The level's structures, each by its number and name.
fn structures(app: &App) -> Vec<(i16, String)> {
    let Some(scenario) = app.session.scenario() else { return Vec::new() };
    let bsps = scenario.structure_bsps().unwrap_or_default();
    let named = bsps.iter().enumerate().filter_map(|(n, id)| {
        let n = i16::try_from(n).ok()?;
        let name = scenario.tag_name(*id).and_then(crate::app::tag_api::path_leaf);
        let words = name.map_or_else(|| format!("BSP {n}"), |name| format!("BSP {n}: {name}"));
        Some((n, words))
    });
    named.collect()
}

fn structure_words(list: &[(i16, String)], n: i16) -> String {
    list.iter().find(|(at, _)| *at == n).map_or_else(|| format!("BSP {n}"), |(_, name)| name.clone())
}

fn upright(up: [f32; 3]) -> bool {
    (up[2] - 1.0).abs() < 1e-4
}

pub(super) struct Volume {
    open: [bool; 4],
    face_open: bool,
    links_open: bool,
    /// The two structures the next switch is between.
    between: [usize; 2],
    steps: Steps,
    // A distance is an offset, never the new total length of a side.
    offset: f32,
    origin: Option<(u64, usize, usize, Frame)>,
}

impl Default for Volume {
    fn default() -> Self {
        Self { open: [true; 4], face_open: true, links_open: true, between: [0, 1], steps: Steps::default(), offset: 0.0, origin: None }
    }
}

impl Volume {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, index: usize) {
        let ui = cx.ui;
        let Some(volumes) = cx.app.session.volumes() else { return };
        let Some(v) = volumes.triggers.get(index).cloned() else { return };
        let holders = volumes.holders(index);
        let locked = cx.app.session.scenario().and_then(|s| s.volume_refusal(VolumeKind::Trigger));
        let kept = cx.app.session.volume_remove_refusal(VolumeKind::Trigger, index);
        let unplaced = (!v.in_world()).then_some(UNPLACED);
        let off = locked.as_deref().or(unplaced);
        let active = cx.app.world_tool() == WorldTool::Volume;

        let mut name = v.name.clone().unwrap_or_default();
        let tip = Tip::new("Name", "The name scripts use. Return keeps it");
        land::property(ui, "volume-name", tip, None, |w| {
            let _volume = ui.push_id(&format!("{}-{index}", cx.app.session.world_rev()));
            let field = TextField::new("volume-name", tip, "Unnamed", w).on_return().select_all().off(locked.as_deref());
            if field.show(ui, &mut name) {
                let name = name.trim();
                cx.actions.push(Action::NameVolume { index, name: (!name.is_empty()).then(|| name.to_owned()) });
            }
        });
        shown(ui, "volume-kind", Tip::new("Kind", "The base kind. Links below can give it other uses"), "Trigger");
        let links = super::super::links::read(cx.app, super::super::links::End::Volume(index), None);
        if let Some(target) = super::super::links::properties(ui, &mut self.links_open, &links, false) {
            super::super::links::visit(cx, target);
        }

        let mut next = None;
        form::band_with(ui, "volume", "Box", "", &mut self.open[0], 2.0 * size::TOOL + bar::next_width(), || {
            let go = Tool::new("#volume-go", Icon::Target, "Go to it", "Brings it to the middle of the picture");
            if go.key(Bound::Shell(Command::Frame)).off(unplaced).show(ui) {
                cx.actions.push(Action::FocusSelected);
            }
            bar::next(ui);
            let delete = Tool::new("#volume-delete", Icon::Delete, "Delete", "Takes it out of the level");
            if delete.key(Bound::Shell(Command::Delete)).off(kept.as_deref()).show(ui) {
                cx.actions.push(Action::RemoveVolume(VolumeKind::Trigger, index));
            }
        });
        if self.open[0] {
            if let Some(why) = unplaced {
                land::say(ui, Level::Info, why);
            }
            next = area(ui, &v.frame, off);
        }
        let edited = next.is_some();
        if let Some(frame) = next {
            cx.actions.push(Action::SetVolumeFrame { index, frame, merge: Some(0x701e_0000_0000 | index as u64) });
        }
        self.steps.settle(cx, edited);

        let face_off = off.or_else(|| v.frame.axes().is_none().then_some("The box has no usable axes"));
        if !active {
            self.face_controls(cx, face_off);
        }
        // A face offset starts from the stored box. A simultaneous Box edit
        // takes precedence, so a face edit cannot overwrite it.
        if let Some(frame) = self.faces(cx, index, &v.frame, face_off, edited) {
            cx.actions.push(Action::SetVolumeFrame { index, frame, merge: None });
        }
        self.uses(cx, v.name.as_deref());
        self.other_uses(cx, index, &holders, v.in_world());
        form::band(ui, "volume-checks", "Checks", "", &mut self.open[3]);
        if self.open[3] {
            let (level, words) = box_check(&v.frame);
            land::say(ui, level, words);
            reach(cx, index);
        }
    }

    /// Properties can also edit a trigger picked with Select.
    fn face_controls(&mut self, cx: &mut Cx<'_, '_>, off: Option<&str>) {
        use crate::ui::kit::button::check;
        let ui = cx.ui;
        let view = &mut cx.studio.viewport;
        land::acts(ui, |_| {
            let tip = Tip::new("Faces", "Show the handles of the box's six sides");
            if check(ui, "volume-edit-faces", &tip, &mut view.volume_faces, false, off) && view.volume_faces {
                view.disarm();
            }
            bar::next(ui);
            let tip = Tip::new("Isolate", "Hide outlines of other trigger volumes");
            check(ui, "volume-isolate", &tip, &mut view.volume_isolate, false, None);
        });
    }

    fn faces(&mut self, cx: &mut Cx<'_, '_>, index: usize, frame: &Frame, off: Option<&str>, box_edited: bool) -> Option<Frame> {
        let ui = cx.ui;
        let view = &mut cx.studio.viewport;
        if !view.volume_faces || off.is_some() {
            self.origin = None;
            self.offset = 0.0;
            return None;
        }
        let mut apply = false;
        form::band_with(ui, "volume-face", "Face", "", &mut self.face_open, size::TOOL, || {
            apply = Tool::new("#volume-move-face", Icon::Done, "Move face", "Apply the distance in world units")
                .off((self.offset == 0.0).then_some("Enter a distance first")).show(ui);
        });
        if !self.face_open {
            return None;
        }
        let sides = ["Near", "Far", "Right", "Left", "Bottom", "Top"];
        let tip = Tip::new("Side", "Choose a side in the box's own axes");
        land::property(ui, "volume-side", tip, None, |width| {
            let face = view.volume_face.min(sides.len() - 1);
            if let Some(i) = Combo::new("volume-side", tip, sides[face], width).icon(Icon::Face).choose(ui, &sides, face) {
                view.volume_face = i;
            }
        });
        let origin = (cx.app.session.world_rev(), index, view.volume_face, *frame);
        if self.origin != Some(origin) {
            self.origin = Some(origin);
            self.offset = 0.0;
        }
        let tip = Tip::new("Move out", "Positive moves outwards. Negative moves inwards. Return applies the distance");
        let mut typed = false;
        land::property(ui, "volume-distance", tip, None, |width| {
            let span = frame.size[view.volume_face.min(sides.len() - 1) / 2];
            let changed = Number::new("volume-distance", tip, width).step(0.01, 2).unit("units").show_meter(ui, &mut self.offset, Some([0.0, span]));
            typed = changed && field::returned(ui);
        });
        land::tick(ui, "volume-keep-opposite", "Keep opposite", "In place", "Untick to move the opposite face by the same distance", &mut view.volume_keep_opposite);
        if !(apply || typed) || box_edited {
            return None;
        }
        let offset = std::mem::take(&mut self.offset);
        crate::viewport::resize_face(frame, view.volume_face, offset, view.volume_keep_opposite)
            .filter(|next| next != frame)
    }

    fn uses(&mut self, cx: &mut Cx<'_, '_>, name: Option<&str>) {
        use ::rules::events::{Kind, Resolver};
        use crate::app::events::words;
        use crate::ui::kit::row::Row;
        let ui = cx.ui;
        let now = cx.app.events_now();
        let mut events = Vec::new();
        if let Some(name) = name.filter(|n| !now.level.names.is_flag(n) && now.level.names.find(n).is_some_and(|t| t.kind == Kind::Area)) {
            for (index, event) in now.list.events.iter().enumerate() {
                let (at_trigger, actions) = event_uses(event, name);
                if at_trigger || !actions.is_empty() {
                    events.push((index, event, at_trigger, actions));
                }
            }
        }
        let off = cx.app.world_tool_off(WorldTool::Event);
        form::band_with(ui, "volume-uses", "Used by", &events.len().to_string(), &mut self.open[1], size::TOOL, || {
            let tool = Tool::new("#volume-find-events", Icon::Add, "Open Events", "Find events or use Area to link an event to this trigger");
            if tool.off(off.as_deref()).show(ui)
                && let Err(why) = cx.app.take_world_tool(WorldTool::Event)
            {
                cx.app.info(why);
            }
        });
        if !self.open[1] {
            return;
        }
        let only = events.len() == 1;
        for (index, event, at_trigger, actions) in events {
            let main_action = (!at_trigger).then(|| actions[0]);
            let id = main_action.map_or_else(|| format!("volume-event-{index}"), |j| format!("volume-event-{index}-{j}"));
            let tip = format!("Open this event. {}", words::when(&event.when));
            let hit = Row::new(&id, &event.name).list().icon(Icon::Event).note(words::repeat(event.repeat)).does(&tip).show(ui);
            if hit.clicked || hit.opened {
                super::super::events::follow(cx, index, main_action);
            }
            if only && super::super::events::summary::volume(ui, event, name, actions.iter().all(|&j| Some(j) == main_action)) {
                super::super::events::follow(cx, index, main_action);
            }
            for j in actions.into_iter().filter(|&j| Some(j) != main_action) {
                let id = format!("volume-event-{index}-{j}");
                let detail = words::action(&event.actions[j]);
                let hit = Row::new(&id, &detail).tree(1, None).does("Open this action").show(ui);
                if hit.clicked || hit.opened {
                    super::super::events::follow(cx, index, Some(j));
                }
            }
        }
    }

    fn other_uses(&mut self, cx: &mut Cx<'_, '_>, index: usize, holders: &[Holder], in_world: bool) {
        let ui = cx.ui;
        form::band(ui, "volume-other-uses", "Other uses", "", &mut self.open[2]);
        if !self.open[2] {
            return;
        }
        let list = structures(cx.app);
        if !holders.iter().any(|holder| matches!(holder, Holder::Kill(_))) {
            let tip = Tip::new("Kills on entry", "Kill players and objects that enter this box");
            let off = cx.app.session.volume_add_refusal(VolumeKind::Kill);
            land::property(ui, "volume-kills", tip, None, |_| {
                if button::tick(ui, "volume-kills", &tip, &mut false, off.as_deref()) {
                    cx.actions.push(Action::LinkKill(index));
                }
            });
        }
        if !holders.iter().any(|holder| matches!(holder, Holder::BspSwitch { .. })) && (!in_world || list.len() < 2) {
            let tip = Tip::new("Change structure", "A switch needs a world-space trigger and two structures");
            land::property(ui, "volume-changes", tip, None, |_| {
                button::tick(ui, "volume-changes", &tip, &mut false, Some(tip.does));
            });
        }
        for holder in holders {
            match *holder {
                Holder::Kill(i) => {
                    let id = format!("volume-kill-{i}");
                    let tip = Tip::new("Kills on entry", "Players and objects that enter it are killed");
                    let off = cx.app.session.volume_remove_refusal(VolumeKind::Kill, i);
                    land::property(ui, &id, tip, None, |_| {
                        if button::tick(ui, &id, &tip.note("Untick to remove the kill use and keep the trigger box"), &mut true, off.as_deref()) {
                            cx.actions.push(Action::RemoveVolume(VolumeKind::Kill, i));
                        }
                    });
                }
                Holder::BspSwitch { index: n, from, to } => {
                    let names = format!("{} to {}", structure_words(&list, from), structure_words(&list, to));
                    let tip = Tip::new("Change structure", "The two structures this trigger switches between").note(&names);
                    shown(ui, &format!("volume-switch-{n}"), tip, &format!("BSP {from} to BSP {to}"));
                }
            }
        }
        if in_world && list.len() > 1 {
            self.link(cx, index, &list);
        }
        for (id, name, tool, why) in [
            ("volume-sound", "Sound", WorldTool::Sound, "Open Sound to edit sound regions separately from this trigger"),
            ("volume-fog", "Fog", WorldTool::Fog, "Open Fog to edit mist separately from this trigger"),
        ] {
            let off = cx.app.world_tool_off(tool);
            land::property(ui, id, Tip::new(name, why), None, |w| {
                if Button::new(id, "Open tool", why).width(w).off(off.as_deref()).show(ui)
                    && let Err(why) = cx.app.take_world_tool(tool)
                {
                    cx.app.info(why);
                }
            });
        }
    }

    /// The two structures a player goes between here, and the press that
    /// makes it so.
    fn link(&mut self, cx: &mut Cx<'_, '_>, index: usize, list: &[(i16, String)]) {
        let ui = cx.ui;
        let Ok(volume) = i16::try_from(index) else { return };
        let words: Vec<&str> = list.iter().map(|(_, name)| name.as_str()).collect();
        let rows = [("volume-from", Tip::new("From", "The structure the player leaves")), ("volume-to", Tip::new("To", "The structure the player goes into"))];
        for ((id, tip), at) in rows.into_iter().zip(&mut self.between) {
            *at = (*at).min(words.len() - 1);
            land::property(ui, id, tip, None, |w| {
                if let Some(n) = Combo::new(id, tip, words[*at], w).choose(ui, &words, *at) {
                    *at = n;
                }
            });
        }
        let [from, to] = self.between;
        let full = cx.app.session.scenario().is_some_and(|s| {
            let block = s.volume_block(VolumeKind::BspSwitch);
            !cx.app.session.allow_growth() && block.len() >= block.capacity()
        });
        land::acts(ui, |w| {
            if full {
                let grow = Button::new("volume-grow", "Make room for one more", "The level's list of these is full. This lets full lists of the level grow");
                if grow.width(w).show(ui) {
                    cx.actions.push(Action::SetAllowGrowth(true));
                }
                return;
            }
            let link = Button::new("volume-link", "Change structure here", "Who goes in it leaves the first structure for the second");
            if link.width(w).off((from == to).then_some("The two are the same")).show(ui) {
                cx.actions.push(Action::LinkBsp(BspSwitch { volume, from: list[from].0, to: list[to].0 }));
            }
        });
    }
}

/// What uses the named volume, in the event and in each of its actions.
pub(in crate::ui::screens::world) fn volume_event_name(app: &mut App, index: usize) -> Option<String> {
    use ::rules::events::{Kind, Resolver};
    let name = app.session.volumes()?.triggers.get(index)?.name.clone()?;
    let now = app.events_now();
    if now.level.names.is_flag(&name) || now.level.names.find(&name)?.kind != Kind::Area {
        return None;
    }
    let mut names = now.list.events.iter().filter_map(|event| {
        let (trigger, actions) = event_uses(event, &name);
        (trigger || !actions.is_empty()).then_some(event.name.as_str())
    });
    let first = names.next()?;
    Some(match names.count() {
        0 => first.to_owned(),
        more => format!("{first} +{more}"),
    })
}

fn event_uses(event: &::rules::events::Event, name: &str) -> (bool, Vec<usize>) {
    use ::rules::events::{Action as Does, Condition, Trigger};
    let at_trigger = matches!(&event.when, Trigger::Enters { area, .. } | Trigger::Leaves { area, .. } if area == name)
        || event.conditions.iter().any(|c| matches!(c, Condition::PlayersIn { area, .. } if area == name));
    let actions = event.actions.iter().enumerate().filter_map(|(j, action)| {
        let uses_volume = match action {
            Does::Move { to, .. } | Does::PlaySound { at: Some(to), .. } => to == name,
            Does::Spawn { squads } => squads.iter().any(|s| s.at == name),
            Does::DropShip { squad } => squad.at == name,
            _ => false,
        };
        uses_volume.then_some(j)
    }).collect();
    (at_trigger, actions)
}

fn box_check(frame: &Frame) -> (Level, &'static str) {
    if frame.corners().is_some_and(|corners| corners.iter().flatten().all(|v| v.is_finite())) {
        (Level::Done, "All sides have room")
    } else {
        (Level::Warning, "The box has no usable shape")
    }
}

/// Whether a player gets into trigger `index`, as far as it can be known.
#[cfg(feature = "native")]
fn reach(cx: &mut Cx<'_, '_>, index: usize) {
    use crate::app::bot_nav::reach::VolumeReach;
    let Some(reach) = cx.app.volume_reach(index) else { return };
    let level = match reach {
        VolumeReach::Way(_) => Level::Done,
        VolumeReach::NoWay => Level::Warning,
        VolumeReach::Reading | VolumeReach::Unknown(_) => Level::Info,
    };
    land::say(cx.ui, level, &reach.words());
}

#[cfg(not(feature = "native"))]
fn reach(cx: &mut Cx<'_, '_>, _: usize) {
    land::say(cx.ui, Level::Info, "Can\u{2019}t tell whether a player can reach the trigger: ick in the browser does not read the ways through a level");
}

/// The box's rows: the new one when a value changed.
fn area(ui: &dear_imgui_rs::Ui, frame: &Frame, off: Option<&str>) -> Option<Frame> {
    let (Some([forward, _, up]), Some(centre)) = (frame.axes(), frame.center()) else {
        return None;
    };
    let _off = crate::ui::kit::touch::disabled::off(ui, off);
    let vector = |id: &str, tip: Tip<'_>, v: &mut [f32; 3]| {
        let mut changed = false;
        land::property(ui, id, tip, None, |width| {
            changed = Vector { id, tip, width, speed: 0.05, decimals: 2, unit: "", steers: false, change: Change::None, off }.show(ui, v).changed;
        });
        changed
    };
    let (mut middle, mut size) = (centre, frame.size);
    let mut changed = vector("volume-middle", Tip::new("Middle", "Where the middle of the box is").note("World units"), &mut middle);
    changed |= vector("volume-size", Tip::new("Size", "How long it is forward, sideways and up").note("World units"), &mut size);
    let mut ahead = forward;
    // One that leans is turned by its handles alone.
    if upright(up) {
        let tip = Tip::new("Turn", "Its turn about the vertical, in degrees");
        let mut yaw = forward[1].atan2(forward[0]).to_degrees();
        let mut turned = false;
        land::property(ui, "volume-faces", tip, None, |w| turned = Number::new("volume-faces", tip, w).step(0.5, 0).unit("\u{b0}").off(off).show(ui, &mut yaw));
        if turned {
            let (s, c) = yaw.to_radians().sin_cos();
            ahead = [c, s, 0.0];
            changed = true;
        }
    }
    if changed { Frame::around(middle, ahead, up, size.map(|side| side.max(THIN))) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::rules::events::{Action as Does, Event, Trigger, Who};

    #[test]
    fn volume_event_uses_keep_links_to_each_matching_action() {
        let sound = |area: &str| Does::PlaySound { sound: "bell".into(), at: Some(area.into()) };
        let mut event = Event::new("arrival", Trigger::RoundStart, vec![sound("yard"), sound("hall"), sound("yard")]);
        assert_eq!(event_uses(&event, "yard"), (false, vec![0, 2]));

        event.when = Trigger::Enters { area: "yard".into(), who: Who::Players };
        assert_eq!(event_uses(&event, "yard"), (true, vec![0, 2]));
        assert_eq!(event_uses(&event, "cave"), (false, vec![]));
    }

    #[test]
    fn volume_check_rejects_non_finite_corners_and_flat_boxes() {
        let mut frame = Frame::around([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [2.0; 3]).unwrap();
        assert_eq!(box_check(&frame).0, Level::Done);
        frame.size[0] = 0.0;
        assert_eq!(box_check(&frame).0, Level::Warning);
        frame.size[0] = f32::MAX;
        frame.origin[0] = f32::MAX;
        assert_eq!(box_check(&frame).0, Level::Warning);
    }
}
