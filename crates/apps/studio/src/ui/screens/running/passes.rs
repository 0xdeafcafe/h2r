//! The passes of the game's picture, as it drew them last: each can be left
//! out or drawn alone. The switches are the game's own view of its frame:
//! they change no package, no tag and nothing of the simulation. How long
//! the frames take is in a pane below ([`timing`]).

use std::collections::BTreeSet;
use std::time::Instant;

use dear_imgui_rs::{Key, MouseButton};

use super::{Does, OFF, SOLO, hung, instead, over, say};
use crate::app::App;
use crate::play::Play;
use crate::play::engine::Ask;
use crate::play::engine::live::Which;
use crate::play::render_passes::{Row, RowKind, rows};
use crate::ui::kit::button::{Button, check};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::live;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Column};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::changes::parts::{Head, Ring, Sight, beside};
use crate::ui::screens::parts::{button, fact, words_in};
use crate::ui::shell::Cx;

const COLUMNS: [Column<'static>; 3] = [
    Column { title: "Pass", width: 0.0, right: false },
    Column { title: "In the picture", width: 128.0, right: false },
    Column { title: "Why not", width: 0.0, right: false },
];

/// The passes the game names: its tree, or its groups alone from a game
/// that has drawn no frame since it was asked.
fn read(app: &App, play: &Play) -> Vec<Row> {
    match &play.render_passes.answer {
        Some(answer) => rows(answer),
        None => app
            .pairing
            .engine
            .toggles()
            .into_iter()
            .map(|t| Row {
                kind: RowKind::Group,
                depth: 1,
                id: t.id,
                label: t.label,
                requested: if t.on { "on" } else { "off" }.to_owned(),
                effective: if t.scheduled { "drawn" } else { "" }.to_owned(),
                mandatory: false,
                reason: (!t.scheduled).then(|| "not scheduled in the last frame".to_owned()),
                eye: None,
            })
            .collect(),
    }
}

/// Why the pass has no switches.
pub(super) fn fixed(r: &Row) -> Option<&'static str> {
    (!r.settable()).then_some("The game draws nothing without it")
}

/// How the pass is asked for, and whether it was in the last frame.
fn stands(r: &Row) -> &'static str {
    match (r.requested.as_str(), r.effective.as_str()) {
        ("off", _) => "Left out",
        ("solo", _) => "Alone",
        (_, "drawn") => "Drawn",
        _ => "Not drawn",
    }
}

/// `id` to `mode`: `off`, `solo` or `on`.
fn set(cx: &mut Cx<'_, '_>, id: &str, mode: &str) {
    let play = &mut cx.studio.play.play;
    if play.render_passes_offered() {
        play.render_pass_set(id, mode);
    } else {
        cx.app.pairing.engine.asks.push(Ask::Set { id: id.to_owned(), mode: mode.to_owned() });
    }
}

pub(super) fn reset(cx: &mut Cx<'_, '_>) {
    let play = &mut cx.studio.play.play;
    if play.render_passes_offered() {
        play.render_pass_reset();
    } else {
        cx.app.pairing.engine.asks.push(Ask::Reset);
    }
}

#[derive(Default)]
pub(super) struct Passes {
    rows: Vec<Row>,
    /// The bands that are folded, by the id of their heading.
    folded: BTreeSet<String>,
    pub(super) picked: Option<String>,
    head: Head,
    ring: Ring,
    bring: bool,
}

impl Passes {
    /// The pass that is picked, while the game still names it.
    pub(super) fn row(&self) -> Option<&Row> {
        self.rows.iter().find(|r| Some(&r.id) == self.picked.as_ref())
    }

    /// How many are not as the game draws them itself.
    pub(super) fn turned(&self) -> usize {
        self.rows.iter().filter(|r| matches!(r.requested.as_str(), "off" | "solo")).count()
    }

    /// The game went: its passes with it.
    pub(super) fn forget(&mut self) {
        self.rows.clear();
        self.picked = None;
    }

    /// The picked pass to `mode`, or drawn again when it is there already.
    pub(super) fn turn(&mut self, cx: &mut Cx<'_, '_>, mode: &str) {
        match self.row() {
            None => cx.app.info("Pick a pass first"),
            Some(r) => match fixed(r) {
                Some(why) => cx.app.info(why),
                None => {
                    let mode = if r.requested == mode { "on" } else { mode };
                    set(cx, &r.id, mode);
                }
            },
        }
    }

    pub(super) fn copy(&self, cx: &mut Cx<'_, '_>) {
        if let Some(id) = &self.picked {
            crate::ui::console::copy_text(cx.ui, id);
            crate::ui::toast::push("Copied");
        }
    }

    /// The rows that show, each with whether its band is open.
    fn listed(&self) -> Vec<&Row> {
        let mut open = true;
        self.rows
            .iter()
            .filter(|r| {
                let band = r.kind == RowKind::Heading && r.depth == 0;
                if band {
                    open = !self.folded.contains(&r.id);
                }
                band || open
            })
            .collect()
    }

    pub(super) fn step(&mut self, by: isize) {
        let all: Vec<String> =
            self.listed().into_iter().filter(|r| r.kind != RowKind::Heading).map(|r| r.id.clone()).collect();
        if let Some(to) = beside(&all, self.picked.as_ref(), by).cloned() {
            self.picked = Some(to);
            self.bring = true;
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) -> Option<Does> {
        let ui = cx.ui;
        cx.app.pairing.engine.wanted = true;
        let play = &mut cx.studio.play.play;
        play.render_passes_poll(Instant::now());
        self.rows = read(cx.app, play);
        let mut said: Vec<_> = play.render_passes.refusal.iter().map(|why| (Level::Warning, why.clone())).collect();
        let note = play.render_passes.note.clone().or_else(|| cx.app.pairing.engine.note.clone());
        let paired = play.is_paired();
        let offered = play.render_passes_offered();
        said.extend(hung(cx.app, Which::Rendering, Instant::now()).map(|words| (Level::Warning, words)));
        let ([w, h], mut asked) = over(cx.app, Which::Rendering, ui, &said, cx.room);
        if self.rows.is_empty() {
            let words = if paired && !offered {
                "This game does not say how it draws"
            } else {
                "Waiting for a frame of the game"
            };
            let hint = note.unwrap_or_else(|| "Its passes are listed from the next one it draws".into());
            feedback::empty(ui, "running-no-passes", Icon::Layers, words, &hint, None, [w, h]);
            return asked;
        }
        let [x, y] = ui.cursor_screen_pos();
        // They stand in the order they are drawn, which is what they are
        // read for: a column pressed changes nothing.
        let _ = self.head.draw(ui, "running-passes", &COLUMNS, None);
        let shown: Vec<Row> = self.listed().into_iter().cloned().collect();
        scroll(ui, "##running-passes", [w, (h - size::BAND).max(1.0)], || {
            self.head.measure(ui);
            let sight = Sight::of(ui);
            for r in &shown {
                if r.kind == RowKind::Heading && r.depth == 0 {
                    let mut open = !self.folded.contains(&r.id);
                    if form::band(ui, &format!("running-band-{}", r.id), &r.label, "", &mut open)
                        && !self.folded.remove(&r.id)
                    {
                        self.folded.insert(r.id.clone());
                    }
                    continue;
                }
                let picked = self.picked.as_ref() == Some(&r.id);
                if picked && std::mem::take(&mut self.bring) {
                    sight.bring(ui, size::ROW);
                }
                if !sight.has(ui, size::ROW) {
                    continue;
                }
                if r.kind == RowKind::Heading {
                    row::group(ui, &r.label);
                } else {
                    asked = self.pass(cx, r, picked).or(asked.take());
                }
            }
        });
        end_at(ui, [x, y + h]);
        asked
    }

    fn pass(&mut self, cx: &mut Cx<'_, '_>, r: &Row, picked: bool) -> Option<Does> {
        let ui = cx.ui;
        let name = r.eye.map_or_else(|| r.label.clone(), |eye| format!("{} (eye {eye})", r.label));
        let why = r.reason.as_deref().unwrap_or(if r.mandatory { "Always drawn" } else { "" });
        let id = format!("running-pass-{}", r.id);
        let icon = if r.kind == RowKind::Group { Icon::Layers } else { Icon::Mesh };
        let on = row::table_row_with(ui, &id, Some(icon), &COLUMNS, &[&name, stands(r), why], picked, cx.focused, None);
        if self.ring.came(&on, &id) || on.asks_menu(ui) {
            self.picked = Some(r.id.clone());
        }
        let mut asked = None;
        if let Some(_menu) = menu::context(ui, &id, &on) {
            for (words, does, icon, key, mode) in
                [("Leave it out", OFF, Icon::Remove, "O", "off"), ("Draw it alone", SOLO, Icon::Show, "S", "solo")]
            {
                let row =
                    MenuRow::new(words, words).does(does).icon(icon).key(Bound::Own(key)).check(r.requested == mode);
                if row.off(fixed(r)).show(ui) {
                    asked = Some(Does::Set(mode));
                }
            }
            menu::rule(ui);
            if MenuRow::new("running-copy", "Copy its id")
                .does("Copies the name the agent API knows it by")
                .icon(Icon::Copy)
                .key(Bound::Own("C"))
                .show(ui)
            {
                asked = Some(Does::Copy);
            }
        }
        let twice = on.hovered && ui.is_mouse_double_clicked(MouseButton::Left);
        if twice || on.key(ui, Key::Enter) {
            asked = Some(Does::Set("off"));
        }
        asked
    }

    /// The Properties of the pass that is picked.
    pub(super) fn properties(&mut self, cx: &mut Cx<'_, '_>) -> Option<Does> {
        let ui = cx.ui;
        let Some(r) = self.row().cloned() else {
            feedback::empty(
                ui,
                "running-no-pass",
                Icon::Layers,
                "No pass is picked",
                "Press one in the list",
                None,
                cx.room,
            );
            return None;
        };
        let mut asked = None;
        let why: Vec<_> = r.reason.iter().map(|why| (Level::Info, why.clone())).collect();
        let room = live::above(ui, "running-pass-said", &why, cx.room);
        scroll(ui, "##running-pass", room, || {
            fact(ui, "pass-name", "Pass", "What the game calls it", &r.label);
            fact(ui, "pass-id", "Id", "What the agent API calls it", &r.id);
            fact(ui, "pass-stands", "In the picture", "Whether the last frame drew it", stands(&r));
            if let Some(eye) = r.eye {
                fact(ui, "pass-eye", "Eye", "The eye of the headset it was drawn for", &eye.to_string());
            }
            let off = fixed(&r);
            for (id, words, does, key, mode) in
                [("pass-off", "Leave it out", OFF, "O", "off"), ("pass-solo", "Draw it alone", SOLO, "S", "solo")]
            {
                let [x, y] = ui.cursor_screen_pos();
                ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
                let mut on = r.requested == mode;
                if check(ui, id, &Tip::new(words, does).key(Bound::Own(key)), &mut on, false, off) {
                    asked = Some(Does::Set(mode));
                }
                end_at(ui, [x, y + space::ICON + size::BUTTON]);
            }
            let none = (self.turned() == 0).then_some("Every pass is drawn");
            if button(ui, Button::new("pass-reset", "Draw them all", super::RESET).key(Bound::Own("R")).off(none)) {
                asked = Some(Does::Reset);
            }
        });
        asked
    }
}

/// How long the game's frames took, and each part of them, as the game
/// measured itself.
pub(super) fn timing(cx: &mut Cx<'_, '_>) -> Option<Does> {
    let ui = cx.ui;
    let [w, h] = cx.room;
    if cx.app.pairing.engine_live.session_key().is_none() {
        if let Some(it) = instead(cx.app, Which::Rendering, Instant::now()) {
            say(ui, "running-no-timing", &it, false, cx.room);
        }
        return None;
    }
    cx.app.pairing.engine.wanted = true;
    let Some(perf) = cx.app.pairing.engine.perf() else {
        let hint = cx.app.pairing.engine.note.clone().unwrap_or_else(|| "It measures 30 ticks at a time".into());
        feedback::empty(
            ui,
            "running-no-timing",
            Icon::Clock,
            "The game has not timed its frames yet",
            &hint,
            None,
            cx.room,
        );
        return None;
    };
    let [x, y] = ui.cursor_screen_pos();
    scroll(ui, "##running-timing", [w, h], || {
        words_in(
            ui,
            &format!("{:.0} fps over {}", perf.fps, crate::app::frame::plural(perf.frames as usize, "frame", "frames")),
        );
        let columns = [("Part", 0.0), ("Mean, ms", 72.0), ("95 of 100", 72.0), ("Longest", 64.0)]
            .map(|(title, width)| Column { title, width, right: width > 0.0 });
        let _ = row::table_head(ui, "running-timing", &columns, None);
        for r in &perf.rows {
            let cells = [r.label.clone(), format!("{:.2}", r.mean), format!("{:.2}", r.p95), format!("{:.2}", r.max)];
            row::table_row(
                ui,
                &format!("running-time-{}", r.label),
                &columns,
                &cells.each_ref().map(String::as_str),
                false,
                cx.focused,
                None,
            );
        }
    });
    end_at(ui, [x, y + h]);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folded_band_hides_its_passes_from_the_list_and_the_keys() {
        let row = |kind, depth, id: &str| Row {
            kind,
            depth,
            id: id.into(),
            label: id.into(),
            requested: "on".into(),
            effective: "drawn".into(),
            mandatory: false,
            reason: None,
            eye: None,
        };
        let mut p = Passes {
            rows: vec![
                row(RowKind::Heading, 0, "passes"),
                row(RowKind::Group, 1, "pass.post"),
                row(RowKind::Heading, 0, "v0"),
                row(RowKind::Op, 2, "v0/world#0"),
            ],
            ..Passes::default()
        };
        assert_eq!(p.listed().len(), 4);
        p.folded.insert("passes".into());
        assert_eq!(p.listed().iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["passes", "v0", "v0/world#0"]);
        p.rows[1].requested = "off".into();
        assert_eq!((p.turned(), stands(&p.rows[1]), stands(&p.rows[3])), (1, "Left out", "Drawn"));
        p.rows[3].mandatory = true;
        assert!(fixed(&p.rows[3]).is_some() && fixed(&p.rows[1]).is_none());
    }
}
