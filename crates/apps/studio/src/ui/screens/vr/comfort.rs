//! Comfort: the starting sets and the rows that show in the picture
//! ([`super::dials`]), then the game's own VR and Video settings as it lists
//! them. A change of those goes to the running game, which keeps it.

use dear_imgui_rs::Ui;
use serde_json::{Value, json};

use super::{Request, buttons, dials, frames, note, part, why_not};
use crate::app::vr_desk::{View, dials::Group, fixed_setting};
use crate::ui::kit::tokens::size;
use crate::ui::screens::changes::parts::Sight;
use crate::play::vr_editor::{EditorOp, Row, RowKind, SettingGroup};
use crate::ui::kit::button::{Button, toggle};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, Number, Shown};
use crate::ui::kit::form::Property;
use crate::ui::kit::layout::Area;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::live;
use crate::ui::shell::Cx;

pub(super) struct Comfort {
    dials: [bool; 4],
    stream: bool,
    pacing: bool,
    game: bool,
    open: [bool; 4],
    /// A number being dragged: its setting and where it is. It is sent when
    /// it is let go.
    held: Option<(String, f32)>,
}

impl Default for Comfort {
    fn default() -> Self {
        Self { dials: [true; 4], open: [false; 4], stream: true, pacing: false, game: false, held: None }
    }
}

/// The groups, comfort first: this is what the pane is for.
const GROUPS: [SettingGroup; 4] = [SettingGroup::Comfort, SettingGroup::Input, SettingGroup::Picture, SettingGroup::Video];

/// The name without the word that every row here starts with.
fn name_of(row: &Row) -> &str {
    row.label.strip_prefix("VR ").unwrap_or(&row.label)
}

/// When a change shows, where that is not at once.
fn when(row: &Row) -> &'static str {
    match (row.pending, row.apply.as_str()) {
        (true, "next_map") => "Waits for the next level",
        (true, _) => "Waits for the game to start again",
        (false, "next_map") => "Shows from the next level",
        (false, "restart") => "Shows when the game starts again",
        _ => "",
    }
}

impl Comfort {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, focus: Option<bool>) {
        let (ui, room) = (cx.ui, cx.room);
        let mut rows = cx.app.vr_desk.settings.clone();
        rows.retain(|row| !fixed_setting(&row.key));
        let pause = Request::VrEditor(EditorOp::PauseMenu);
        let off = why_not(cx, &pause);
        let waits: Vec<_> = rows.iter().filter(|r| r.pending).map(|r| (Level::Info, format!("{}: {}", name_of(r), when(r)))).collect();
        let room = live::above(ui, "vr-comfort-said", &waits, room);
        Area::here(ui, room).scroll(ui, "##vr-comfort", |column| column.put(|_| {
            dials::comfort(cx, &mut self.dials);
            if cx.app.vr_desk.view == View::Speed {
                if let Some(rate) = focus {
                    self.stream = true;
                    self.pacing |= rate;
                }
                part(ui, "vr-speed-stream", "Stream", "", &mut self.stream, || {
                    if let Some(ppd) = cx.app.vr_desk.centre_ppd() {
                        dials::fixed(ui, "centre", "Centre", &format!("{ppd:.0} pixels per degree"), "Only the edges can change sharpness");
                    } else {
                        dials::fixed(ui, "centre", "Centre", "Warped view", "The warped view has no separate edge setting");
                    }
                    if focus == Some(false) {
                        Sight::of(ui).bring(ui, size::ROW * 2.0);
                    }
                    dials::rows(cx, Group::Edges);
                    frames::highest_rate(cx);
                    if cx.app.vr_desk.centre_ppd().is_some() {
                        live::note(ui, "vr-edge-sharpness", &[(Level::Info, "Only the edges change sharpness.".into())]);
                    }
                });
                part(ui, "vr-speed-pacing", "Pacing", "", &mut self.pacing, || {
                    if focus == Some(true) {
                        Sight::of(ui).bring(ui, size::ROW * 2.0);
                    }
                    frames::pacing_rows(cx, false);
                });
            }
            if cx.app.vr_desk.view == View::Speed {
                crate::ui::kit::form::band(ui, "vr-game-settings", "Game settings", "", &mut self.game);
                if !self.game {
                    return;
                }
            }
            if rows.is_empty() {
                let play = &cx.studio.play.play;
                note(ui, match (play.editor.graphics.reading, play.is_paired()) {
                    (true, _) => "Reading the game's own settings.",
                    (false, true) => "This game build lists no settings of its own.",
                    (false, false) => "Start a VR test to change game settings such as world scale.",
                });
                return;
            }
            for (n, group) in GROUPS.into_iter().enumerate() {
                let here: Vec<&Row> = rows.iter().filter(|r| SettingGroup::of(&r.key) == group).collect();
                if here.is_empty() {
                    continue;
                }
                let held = &mut self.held;
                part(ui, &format!("vr-group-{n}"), group.label(), "", &mut self.open[n], || {
                    for row in here {
                        if let Some(to) = setting(ui, row, held) {
                            let desk = &mut cx.app.vr_desk;
                            desk.settle();
                            desk.edit_setting(name_of(row), &row.key, row.value.clone(), to);
                        }
                    }
                });
            }
            note(ui, "The game keeps these itself, as its own menu does.");
            let mut open = false;
            buttons(ui, || open = Button::new("vr-pause-menu", "Open the game's menu", "Opens the pause menu in the headset").off(off.as_deref()).show(ui));
            if open {
                super::ask(cx, pause);
            }
        }));
    }
}

/// One setting. What it is set to.
fn setting(ui: &Ui, row: &Row, held: &mut Option<(String, f32)>) -> Option<Value> {
    let id = format!("vr-set-{}", row.key);
    let locked = row.locked.as_ref().map(|by| format!("Set by {by} for this run"));
    let off = locked.as_deref();
    let tip = Tip::new(name_of(row), if row.help.is_empty() { "One of the game's own settings" } else { &row.help }).note(when(row));
    let property = Property { id: &id, tip, fixed: true, off, ..Property::default() };
    let mut to = None;
    property.show(ui, |w, _| match &row.kind {
        RowKind::Bool => {
            let mut on = row.value.as_bool().unwrap_or(false);
            if toggle(ui, &id, &tip, &mut on, false, off) {
                to = Some(json!(on));
            }
        }
        RowKind::Choice(choices) => {
            let words: Vec<&str> = choices.iter().map(|(.., label)| label.as_str()).collect();
            let on = choices.iter().position(|(n, ..)| row.value.as_i64() == Some(*n)).unwrap_or(usize::MAX);
            if let Some(n) = Combo::new(&id, tip, &row.shown(), w).off(off).choose(ui, &words, on) {
                to = Some(json!(choices[n].0));
            }
        }
        RowKind::Int { steps, .. } if !steps.is_empty() && steps.len() <= 8 => {
            let words: Vec<&str> = steps.iter().map(|(_, label)| label.as_str()).collect();
            let on = steps.iter().position(|(n, _)| row.value.as_i64() == Some(*n)).unwrap_or(usize::MAX);
            if let Some(n) = Combo::new(&id, tip, &row.shown(), w).off(off).choose(ui, &words, on) {
                to = Some(json!(steps[n].0));
            }
        }
        RowKind::Int { min, max, .. } => {
            let now = row.value.as_i64().unwrap_or(*min);

            let mut v = held.as_ref().filter(|(k, _)| *k == row.key).map_or(now as f32, |(_, v)| *v);
            if Number::new(&id, tip, w).step(1.0, 0).ends([*min as f32, *max as f32]).off(off).show(ui, &mut v) {
                *held = Some((row.key.clone(), v.round()));
            }
            // It is sent once, when nothing holds it.
            if !super::holding(ui)
                && let Some((_, v)) = held.take_if(|(k, _)| *k == row.key)
                && v as i64 != now
            {
                to = Some(json!(v as i64));
            }
        }
        RowKind::Resolution => {
            Shown::new(&id, tip, &row.shown(), w).show(ui);
        }
    });
    to
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: &str, label: &str, apply: &str, pending: bool) -> Row {
        Row { key: key.into(), label: label.into(), help: String::new(), kind: RowKind::Bool, value: json!(true), apply: apply.into(), pending, locked: None }
    }

    #[test]
    fn a_row_says_its_own_name_and_when_a_change_shows() {
        let r = row("vr.world_scale", "VR World Scale", "live", false);
        assert_eq!((name_of(&r), when(&r)), ("World Scale", ""));
        assert_eq!(when(&row("a", "a", "next_map", false)), "Shows from the next level");
        assert_eq!(when(&row("a", "a", "restart", true)), "Waits for the game to start again");
    }

    #[test]
    fn every_group_has_its_place_once() {
        for g in SettingGroup::ALL {
            assert_eq!(GROUPS.iter().filter(|x| **x == g).count(), 1);
        }
    }
}
