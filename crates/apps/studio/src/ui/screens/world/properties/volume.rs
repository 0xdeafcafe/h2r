//! A trigger volume: its box, and what in the level uses it.

use scenario_edit::volumes::{BspSwitch, Frame, Holder, VolumeKind};

use super::placed::halves;
use super::{Steps, shown};
use crate::app::shortcuts::Command;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Change, Combo, Number, Vector};
use crate::ui::kit::form;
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
        Some((n, scenario.tag_name(*id).map_or_else(|| format!("Structure {n}"), str::to_owned)))
    });
    named.collect()
}

fn structure_words(list: &[(i16, String)], n: i16) -> String {
    list.iter().find(|(at, _)| *at == n).map_or_else(|| format!("Structure {n}"), |(_, name)| name.clone())
}

fn upright(up: [f32; 3]) -> bool {
    (up[2] - 1.0).abs() < 1e-4
}

pub(super) struct Volume {
    open: [bool; 2],
    /// The two structures the next switch is between.
    between: [usize; 2],
    steps: Steps,
    // A distance is an offset, never the new total length of a side.
    offset: f32,
    origin: Option<(usize, usize, u64)>,
}

impl Default for Volume {
    fn default() -> Self {
        Self { open: [true; 2], between: [0, 1], steps: Steps::default(), offset: 0.0, origin: None }
    }
}

impl Volume {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, index: usize) {
        let ui = cx.ui;
        let Some(volumes) = cx.app.session.volumes() else { return };
        let Some(v) = volumes.triggers.get(index).cloned() else { return };
        let (title, holders) = (volumes.label(index), volumes.holders(index));
        let locked = cx.app.session.scenario().and_then(|s| s.volume_refusal(VolumeKind::Trigger));
        let kept = cx.app.session.volume_remove_refusal(VolumeKind::Trigger, index);
        let unplaced = (!v.in_world()).then_some(UNPLACED);
        form::band(ui, "volume", &title, &format!("volume {index}"), &mut self.open[0]);
        let mut next = None;
        if self.open[0] {
            if let Some(why) = unplaced {
                land::say(ui, Level::Info, why);
            }
            let off = locked.as_deref().or(unplaced);
            next = area(ui, &v.frame, off);
            if let Some(frame) = self.faces(cx, index, &v.frame, off) {
                next = Some(frame);
            }
            land::action_row(ui, |w, buttons| {
                let half = halves(w, 2);
                let go = Button::new("volume-go", "Go to it", "Brings it to the middle of the picture").key(Bound::Shell(Command::Frame));
                if buttons.show(go.width(half).off(unplaced)) {
                    cx.actions.push(Action::FocusSelected);
                }
                let delete = Button::new("volume-delete", "Delete", "Takes it out of the level").key(Bound::Shell(Command::Delete));
                if buttons.show(delete.width(half).off(kept.as_deref())) {
                    cx.actions.push(Action::RemoveVolume(VolumeKind::Trigger, index));
                }
            });
        }
        let edited = next.is_some();
        if let Some(frame) = next {
            cx.actions.push(Action::SetVolumeFrame { index, frame, merge: Some(0x701e_0000_0000 | index as u64) });
        }
        self.steps.settle(cx, edited);
        self.uses(cx, index, &holders, v.in_world(), v.name.as_deref());
    }

    fn faces(&mut self, cx: &mut Cx<'_, '_>, index: usize, frame: &Frame, off: Option<&str>) -> Option<Frame> {
        use crate::ui::kit::button::check;
        let ui = cx.ui;
        let view = &mut cx.studio.viewport;
        let off = off.or_else(|| frame.axes().is_none().then_some("The box has no usable axes"));
        land::acts(ui, |_| {
            let tip = Tip::new("Faces", "Drag one face of this box or move it a signed distance");
            if check(ui, "volume-edit-faces", &tip, &mut view.volume_faces, false, off) {
                self.offset = 0.0;
                if view.volume_faces {
                    view.disarm();
                }
            }
            crate::ui::kit::bar::next(ui);
            let tip = Tip::new("Isolate", "Hide outlines of other trigger volumes");
            check(ui, "volume-isolate", &tip, &mut view.volume_isolate, false, None);
        });
        if !view.volume_faces || off.is_some() {
            return None;
        }
        let sides = ["Back", "Front", "Right", "Left", "Bottom", "Top"];
        let tip = Tip::new("Face", "Choose a side in the box's own axes");
        land::property(ui, "volume-side", tip, None, |width| {
            let face = view.volume_face.min(5);
            if let Some(i) = Combo::new("volume-side", tip, sides[face], width).choose(ui, &sides, face) {
                view.volume_face = i;
            }
        });
        let origin = (index, view.volume_face, cx.app.session.world_rev());
        if self.origin != Some(origin) {
            self.origin = Some(origin);
            self.offset = 0.0;
        }
        land::tick(ui, "volume-keep-opposite", "Resize", "Keep opposite", "Untick to move the opposite face by the same distance", &mut view.volume_keep_opposite);
        let tip = Tip::new("Distance", "Positive moves outwards. Negative moves inwards. Each side stays at least 0.01 units long");
        land::property(ui, "volume-distance", tip, None, |width| {
            Number::new("volume-distance", tip, width).step(0.01, 2).show(ui, &mut self.offset);
        });
        let mut next = None;
        land::acts(ui, |width| {
            let button = Button::new("volume-move-face", "Move face", "Move by this distance in world units")
                .key(Bound::Focused("Return")).width(width);
            if button.off((self.offset == 0.0).then_some("Enter a distance first")).show(ui) {
                next = crate::viewport::resize_face(frame, view.volume_face, self.offset, view.volume_keep_opposite);
                self.offset = 0.0;
            }
        });
        next
    }

    fn uses(&mut self, cx: &mut Cx<'_, '_>, index: usize, holders: &[Holder], in_world: bool, name: Option<&str>) {
        let ui = cx.ui;
        use ::rules::events::{Action as Does, Condition, Kind, Resolver, Trigger};
        let now = cx.app.events_now();
        let mut events = Vec::new();
        if let Some(name) = name.filter(|n| !now.level.names.is_flag(n) && now.level.names.find(n).is_some_and(|t| t.kind == Kind::Area)) {
            for (i, event) in now.list.events.iter().enumerate() {
                let trigger = matches!(&event.when, Trigger::Enters { area, .. } | Trigger::Leaves { area, .. } if area == name);
                let check = event.conditions.iter().any(|c| matches!(c, Condition::PlayersIn { area, .. } if area == name));
                if trigger || check {
                    events.push((i, None, if trigger { "Area trigger" } else { "Players in this area" }.to_owned()));
                }
                for (j, action) in event.actions.iter().enumerate() {
                    let uses = match action {
                        Does::Move { to, .. } | Does::PlaySound { at: Some(to), .. } => to == name,
                        Does::Spawn { squads } => squads.iter().any(|s| s.at == name),
                        Does::DropShip { squad } => squad.at == name,
                        _ => false,
                    };
                    if uses {
                        events.push((i, Some(j), crate::app::events::words::action(action)));
                    }
                }
            }
        }
        let count = holders.len() + events.len();
        form::band(ui, "volume-uses", "Used by", &count.to_string(), &mut self.open[1]);
        if !self.open[1] {
            return;
        }
        let list = structures(cx.app);
        if count == 0 {
            land::say(ui, Level::Info, "No known uses. Other scripts can still test this volume.");
        }
        for (i, action, detail) in events {
            let id = action.map_or_else(|| format!("volume-event-{i}"), |j| format!("volume-event-{i}-{j}"));
            if super::super::events::link(ui, &id, &now.list.events[i], &detail) {
                super::super::events::follow(cx, i, action);
            }
        }
        for h in holders {
            match *h {
                Holder::Kill(i) => {
                    let id = format!("volume-kill-{i}");
                    let tip = Tip::new("Kills", "Who goes in it dies");
                    land::property(ui, &id, tip, None, |w| {
                        if Button::new(&id, "Stop it", "It stays as a volume that kills no one").width(w).beside_field().show(ui) {
                            cx.actions.push(Action::RemoveVolume(VolumeKind::Kill, i));
                        }
                    });
                }
                Holder::BspSwitch { index: n, from, to } => {
                    let tip = Tip::new("Changes", "Who goes in it leaves one structure of the level for the other");
                    let words = format!("{} to {}", structure_words(&list, from), structure_words(&list, to));
                    shown(ui, &format!("volume-switch-{n}"), tip, &words);
                }
            }
        }
        // A placed emitter and a mist region have their own shapes. A
        // trigger has no fields for either of them.
        use crate::app::world_tool::WorldTool;
        land::say(ui, Level::Info, "Sound and mist have their own shapes. Edit them separately.");
        land::action_row(ui, |w, buttons| {
            for (tool, id, label, tip) in [
                (WorldTool::Sound, "volume-sound", "Sound", "Place a sound with spherical or cylindrical reach"),
                (WorldTool::Fog, "volume-fog", "Fog", "Draw local mist in the fog document"),
            ] {
                let off = cx.app.world_tool_off(tool);
                let button = Button::new(id, label, tip).key(Bound::Focused("Return")).width(halves(w, 2));
                if buttons.show(button.off(off.as_deref())) && let Err(why) = cx.app.take_world_tool(tool) {
                    cx.app.error(why);
                }
            }
        });
        if in_world && list.len() > 1 {
            self.link(cx, index, &list);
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

/// The box's rows: the new one when a value changed.
fn area(ui: &dear_imgui_rs::Ui, frame: &Frame, off: Option<&str>) -> Option<Frame> {
    let (Some([forward, _, up]), Some(centre)) = (frame.axes(), frame.center()) else {
        land::say(ui, Level::Warning, "Its box in the file is flat, so it holds no one");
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
        land::property(ui, "volume-faces", tip, None, |w| turned = Number::new("volume-faces", tip, w).step(0.5, 1).unit("\u{b0}").off(off).show(ui, &mut yaw));
        if turned {
            let (s, c) = yaw.to_radians().sin_cos();
            ahead = [c, s, 0.0];
            changed = true;
        }
    }
    if changed { Frame::around(middle, ahead, up, size.map(|side| side.max(THIN))) } else { None }
}
