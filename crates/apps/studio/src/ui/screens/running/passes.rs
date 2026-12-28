//! The passes of the game's picture, as it drew them last: each can be left
//! out or drawn alone. The switches are the game's own view of its frame:
//! they change no package, no tag and nothing of the simulation. How long
//! the frames take is in a pane below ([`timing`]).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use dear_imgui_rs::{Key, MouseButton};

use super::{Does, OFF, SOLO, hung, over};
use crate::play::engine::Ask;
use crate::play::engine::live::Which;
use crate::play::render_passes::{Row, RowKind, rows};
use crate::ui::kit::button::{Button, check};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad};
use crate::ui::kit::live;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, ChoiceRow, Column};
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, tabs};
use crate::ui::screens::changes::parts::{Ring, Sight, beside};
use crate::ui::screens::parts::{button, fact, words_in};
use crate::ui::shell::Cx;

const COLUMNS: [Column<'static>; 4] = [
    Column { title: "Pass", width: 0.0, right: false },
    Column { title: "Requested", width: size::COMBO_MIN, right: false },
    Column { title: "Last frame", width: size::FORM_INLINE_MIN, right: false },
    Column { title: "Why not", width: 0.0, right: false },
];

/// An operation inherits the group's request. Only explicit overrides are
/// counted, reset or restored. This includes operations absent this frame.
type Switches = BTreeMap<String, String>;

fn reset_hint(cx: &Cx<'_, '_>) -> String {
    let held = cx.studio.play.play.render_passes.overrides();
    if held.is_empty() {
        super::RESET.to_owned()
    } else {
        format!("{}. {}", super::RESET, held.join(", "))
    }
}

/// Why the pass has no switches.
pub(super) fn fixed(r: &Row) -> Option<&'static str> {
    (!r.settable()).then_some("The game draws nothing without it")
}

/// What was asked, including any inherited request.
fn stands(r: &Row) -> &'static str {
    match r.requested.as_str() {
        _ if r.mandatory => "Required",
        "off" => "Left out",
        "solo" => "Alone",
        _ => "On",
    }
}

fn result(r: &Row) -> &'static str {
    match r.effective.as_str() {
        "drawn" => "Drawn",
        "partial" => "Partly drawn",
        "skipped" => "Skipped",
        "scheduled" => "Scheduled",
        _ => "Not scheduled",
    }
}

fn reason(r: &Row) -> &str {
    match r.reason.as_deref() {
        Some(why) if why.starts_with("another op") => "Another pass is drawn alone",
        Some(why) if why.starts_with("its pass group") => "The whole group is off",
        Some(why) if why.starts_with("render.toggle") => "Switched off in the game",
        Some(why) if why.contains("render.pass.set") => "Switched off",
        Some(why) => why,
        None => "",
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

/// A pass beside a pick: how it ran and the choice of what is drawn.
const SHOWS: [(&str, &str, &str); 3] = [
    ("On", "on", "Draws the pass as the game does"),
    ("Off", "off", "Leaves the pass out of the game's picture"),
    ("Solo", "solo", "Draws the pass alone"),
];

#[derive(Default)]
pub(in crate::ui) struct Passes {
    rows: Vec<Row>,
    session: Option<u64>,
    read_at: Option<Instant>,
    held: Switches,
    undo: Vec<Switches>,
    /// The bands that are folded, by the id of their heading.
    folded: BTreeSet<String>,
    pub(super) picked: Option<String>,
    ring: Ring,
    bring: bool,
}

impl Passes {
    /// The pass that is picked, while the game still names it.
    pub(super) fn row(&self) -> Option<&Row> {
        self.rows.iter().find(|r| Some(&r.id) == self.picked.as_ref())
    }

    /// How many are not as the game draws them itself.
    pub(in crate::ui) fn turned(&self) -> usize {
        self.held.len()
    }

    /// The game went: its passes with it.
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }

    fn current(&self, cx: &Cx<'_, '_>) -> bool {
        self.session.is_some() && self.session == cx.app.pairing.engine_live.session_key()
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(super) fn undo(&mut self, cx: &mut Cx<'_, '_>) {
        if self.current(cx) && let Some(previous) = self.undo.pop() {
            for (id, mode) in previous {
                set(cx, &id, &mode);
                self.remember(id, &mode);
            }
        }
    }

    pub(in crate::ui) fn reset(&mut self, cx: &mut Cx<'_, '_>) {
        if !self.current(cx) || self.held.is_empty() {
            return;
        }
        self.clear_overrides();
        let play = &mut cx.studio.play.play;
        if play.render_passes_offered() {
            play.render_pass_reset();
        } else {
            cx.app.pairing.engine.asks.push(Ask::Reset);
        }
    }

    fn clear_overrides(&mut self) {
        self.undo.push(std::mem::take(&mut self.held));
        for r in self.rows.iter_mut().filter(|r| r.settable()) {
            r.requested = "on".into();
        }
    }

    fn remember(&mut self, id: String, mode: &str) {
        if let Some(r) = self.rows.iter_mut().find(|r| r.id == id) {
            r.requested = mode.to_owned();
        }
        if mode == "on" {
            self.held.remove(&id);
        } else {
            self.held.insert(id, mode.to_owned());
        }
    }

    /// The picked pass to `mode`, or drawn again when it is there already.
    pub(super) fn turn(&mut self, cx: &mut Cx<'_, '_>, mode: &str) {
        if !self.current(cx) {
            return;
        }
        match self.row() {
            None => cx.app.info("Pick a pass first"),
            Some(r) => match fixed(r) {
                Some(why) => cx.app.info(why),
                None => {
                    let id = r.id.clone();
                    let mode = if self.mode(&id) == mode { "on" } else { mode };
                    self.put(cx, id, mode);
                }
            },
        }
    }

    /// What `id` itself was asked, whatever its group was.
    fn mode(&self, id: &str) -> &str {
        self.held.get(id).map_or("on", String::as_str)
    }

    fn put(&mut self, cx: &mut Cx<'_, '_>, id: String, mode: &str) {
        self.undo.push(Switches::from([(id.clone(), self.mode(&id).to_owned())]));
        set(cx, &id, mode);
        self.remember(id, mode);
    }

    /// Beside a pick in Inspect: every pass group of the last frame, each
    /// On, Off or Solo. `area` is what is left below the pane's own tools.
    pub(in crate::ui) fn layers(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        let ui = cx.ui;
        if cx.app.pairing.engine_live.session_key().is_none() {
            self.forget();
            area.draw(ui, |body| feedback::empty(ui, "inspect-no-passes", Icon::Layers, "No game is running",
                "Play the level to turn its passes off or draw one alone.", None, body.size()));
            return;
        }
        let said: Vec<_> = self.refresh(cx).into_iter().filter(|(level, _)| *level == Level::Warning).collect();
        let mut dock = Dock::new(ui, area);
        if !said.is_empty() {
            dock.top(live::NOTE, |_| live::note(ui, "inspect-passes-said", &said));
        }
        if !self.rows.iter().any(|r| r.kind == RowKind::Group) {
            let words = if cx.studio.play.play.render_passes_offered() {
                "Waiting for a frame"
            } else {
                "This game does not report passes"
            };
            dock.fill(|body| feedback::empty(ui, "inspect-no-groups", Icon::Layers, words, "", None, body.size()));
            return;
        }
        let names = SHOWS.map(|(name, _, _)| name);
        let tips = SHOWS.map(|(_, _, does)| does);
        let wide = tabs::switch_width(ui, &names.map(|name| (name, "")));
        let columns = [
            Column { title: "Pass", width: 0.0, right: false },
            Column { title: "Last frame", width: size::FORM_INLINE_MIN, right: false },
            Column { title: "Show", width: wide, right: false },
        ];
        dock.top(size::BAND, |_| row::table_head(ui, "inspect-passes", &columns, None));
        let mut asked = None;
        dock.rest().scroll(ui, "##inspect-passes", |column| column.put(|_| {
            for r in self.rows.iter().filter(|r| r.kind == RowKind::Group) {
                let id = format!("inspect-pass-{}", r.id);
                let line = ChoiceRow {
                    icon: Icon::Layers,
                    columns: &columns,
                    cells: &[&*r.label, result(r), ""],
                    at: 2,
                    asks: false,
                    selected: self.picked.as_ref() == Some(&r.id),
                    focused: cx.focused,
                };
                let was = SHOWS.iter().position(|(_, mode, _)| *mode == self.mode(&r.id)).unwrap_or_default();
                let on = line.show(ui, &id, |_, _| {
                    let off = [fixed(r); SHOWS.len()];
                    if let Some(n) = tabs::segmented_all(ui, &names, &tips, &off, &format!("{id}-show"), was).filter(|&n| n != was) {
                        asked = Some((r.id.clone(), SHOWS[n].1));
                    }
                });
                if on.clicked {
                    self.picked = Some(r.id.clone());
                }
            }
        }));
        if let Some((id, mode)) = asked {
            self.put(cx, id, mode);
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

    /// Both views use the same subscription and the same last good frame.
    /// While held, finish an edit or a first read, then keep the picture.
    fn refresh(&mut self, cx: &mut Cx<'_, '_>) -> Vec<(Level, String)> {
        let session = cx.app.pairing.engine_live.session_key();
        if self.session != session {
            self.forget();
            self.session = session;
        }
        let play = &mut cx.studio.play.play;
        play.render_passes.for_session(session);
        let now = Instant::now();
        if !cx.app.pairing.engine_live.hold || self.rows.is_empty() || play.render_passes.needs_read() {
            play.render_passes_poll(now);
        }
        let state = &play.render_passes;
        let answer = if play.is_paired() { state.answer.as_ref() } else { cx.app.pairing.engine.passes.as_ref() };
        if let Some(tree) = answer {
            if self.rows.is_empty() || self.read_at != state.received {
                self.rows = rows(tree);
                self.read_at = state.received;
                self.held = tree["overrides"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|o| Some((o["id"].as_str()?.to_owned(), o["mode"].as_str()?.to_owned())))
                    .collect();
                if self.row().is_none() {
                    self.picked = None;
                }
            }
        } else {
            self.rows.clear();
            self.read_at = None;
        }
        let mut said = Vec::new();
        for why in state.refusal.iter().chain(&state.note) {
            said.push((Level::Warning, crate::plain::told(why)));
        }
        if let Some(at) = self.read_at {
            let age = now.saturating_duration_since(at).as_secs();
            let words = if age == 0 { "Last frame".into() } else { format!("Read {age} s ago") };
            said.push((Level::Info, words));
        } else if !self.rows.is_empty() {
            said.push((Level::Info, "Last frame".into()));
        }
        said
    }

    /// Beside Objects, the tick asks the game to draw a group and the
    /// right-hand words say what actually ran in its most recent frame.
    pub(super) fn compact(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if cx.app.pairing.engine_live.session_key().is_none() {
            self.forget();
            feedback::empty(ui, "running-no-compact", Icon::Layers, "Compare render passes",
                "During play, hide a pass or draw it alone to see what it changes.", None, cx.room);
            return;
        }
        let said = self.refresh(cx);
        let hint = reset_hint(cx);
        let reset = Button::new("running-compact-status-act", "Draw all", &hint)
            .off(self.held.is_empty().then_some("Every pass is drawn"));
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let pressed = if said.iter().any(|(level, _)| *level == Level::Warning) {
            dock.top(live::NOTE, |_| live::note_with(ui, "running-compact-status", &said, (!self.held.is_empty()).then_some(("Draw all", hint.as_str())))).unwrap_or(false)
        } else {
            dock.top(size::PANE_TOOLS, |tools| {
                let mut pressed = false;
                bar::pane_tools(ui, tools.width(), reset.natural(ui), |end| match end {
                    bar::End::Left => {
                        if let Some((_, words)) = said.first() {
                            bar::word(ui, words);
                        }
                    }
                    bar::End::Right => pressed = bar::centred(ui, size::button(), || reset.show(ui)),
                });
                pressed
            }).unwrap_or(false)
        };
        if pressed {
            self.reset(cx);
        }
        if !self.rows.iter().any(|r| r.kind == RowKind::Group) {
            let what = if cx.studio.play.play.render_passes_offered() {
                "Waiting for a frame"
            } else {
                "This game does not report passes"
            };
            dock.fill(|body| feedback::empty(ui, "running-no-groups", Icon::Layers, what, "", None, body.size()));
            return;
        }
        let mut asked = None;
        let columns = [Column { title: "Pass", width: 0.0, right: false }, Column { title: "State", width: size::COMBO_MIN, right: false }];
        dock.top(size::BAND, |_| row::table_head(ui, "running-compact-passes", &columns, None));
        let tools = dock.cut(Edge::Bottom, Len::Is(size::PANE_TOOLS));
        dock.rest().scroll(ui, "##running-compact", |column| column.put(|_| {
            for r in self.rows.iter().filter(|r| r.kind == RowKind::Group) {
                let id = format!("running-compact-{}", r.id);
                let note = match (r.requested.as_str(), r.effective.as_str()) {
                    ("solo", _) => format!("Alone · {}", result(r)),
                    ("off", "skipped") => "Left out".to_owned(),
                    _ => result(r).to_owned(),
                };
                let tip = format!("{} · {}. {}", r.id, stands(r), super::OFF);
                let hit = row::Row::new(&id, &r.label)
                    .list()
                    .tick(r.requested != "off")
                    .note(&note)
                    .does(&tip)
                    .selected(self.picked.as_ref() == Some(&r.id), cx.focused)
                    .trail_on_hover(Icon::Show, "Draw alone", super::SOLO)
                    .show(ui);
                if self.ring.came(&hit.at, &id) || hit.at.asks_menu(ui) || hit.clicked || hit.trail {
                    self.picked = Some(r.id.clone());
                }
                if hit.trail {
                    asked = Some(Does::Set("solo"));
                } else if hit.clicked {
                    asked = Some(Does::Set("off"));
                }
                asked = Self::menu(cx, r, &id, &hit.at, self.can_undo()).or(asked.take());
            }
        }));
        tools.draw(ui, |tools| bar::pane_tools(ui, tools.width(), 0.0, |end| {
            if matches!(end, bar::End::Left) {
                let off = self.row().map_or(Some("Pick a pass first"), fixed);
                bar::centred(ui, size::button(), || bar::action_group(ui, |row| {
                    let omit = Button::new("running-compact-off", "Leave out", super::OFF).key(Bound::Own("O")).off(off);
                    let solo = Button::new("running-compact-solo", "Draw alone", super::SOLO).key(Bound::Own("S")).off(off);
                    if row.show(omit) {
                        asked = Some(Does::Set("off"));
                    }
                    if row.show(solo) {
                        asked = Some(Does::Set("solo"));
                    }
                }));
            }
        }));
        match asked {
            Some(Does::Set(mode)) => self.turn(cx, mode),
            Some(Does::Copy) => self.copy(cx),
            Some(Does::Undo) => self.undo(cx),
            _ => {}
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, area: Area) -> Option<Does> {
        let ui = cx.ui;
        cx.app.pairing.engine.wanted = true;
        let mut said = self.refresh(cx);
        let play = &cx.studio.play.play;
        let paired = play.is_paired();
        let offered = play.render_passes_offered();
        said.extend(hung(cx.app, Which::Rendering, Instant::now()).map(|words| (Level::Warning, words)));
        let (body, mut asked) = over(cx.app, Which::Rendering, ui, &said, area);
        if self.rows.is_empty() {
            let words = if paired && !offered {
                "This game does not say how it draws"
            } else {
                "Waiting for a frame of the game"
            };
            body.draw(ui, |body| feedback::empty(ui, "running-no-passes", Icon::Layers, words, "", None, body.size()));
            return asked;
        }
        let mut dock = Dock::new(ui, body);
        // They stand in the order they are drawn, which is what they are
        // read for: a column pressed changes nothing.
        dock.top(size::BAND, |_| row::table_head(ui, "running-passes", &COLUMNS, None));
        let shown: Vec<Row> = self.listed().into_iter().cloned().collect();
        dock.rest().scroll(ui, "##running-passes", |column| column.put(|_| {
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
        }));
        asked
    }

    fn pass(&mut self, cx: &mut Cx<'_, '_>, r: &Row, picked: bool) -> Option<Does> {
        let ui = cx.ui;
        let name = r.eye.map_or_else(|| r.label.clone(), |eye| format!("{} (eye {eye})", r.label));
        let why = reason(r);
        let id = format!("running-pass-{}", r.id);
        let icon = if r.kind == RowKind::Group { Icon::Layers } else { Icon::Mesh };
        let cells = [&*name, stands(r), result(r), why];
        let on = row::table_row_with(ui, &id, Some(icon), &COLUMNS, &cells, picked, cx.focused, None);
        tips::last(ui, &Tip::new(&name, &r.id).note(r.reason.as_deref().unwrap_or("")));
        if self.ring.came(&on, &id) || on.asks_menu(ui) {
            self.picked = Some(r.id.clone());
        }
        let twice = on.hovered && ui.is_mouse_double_clicked(MouseButton::Left);
        if r.settable() && (twice || on.key(ui, Key::Enter)) {
            return Some(Does::Set("off"));
        }
        Self::menu(cx, r, &id, &on, self.can_undo())
    }

    fn menu(cx: &Cx<'_, '_>, r: &Row, id: &str, on: &crate::ui::kit::touch::Touch, undo: bool) -> Option<Does> {
        let ui = cx.ui;
        let mut asked = None;
        if let Some(_menu) = menu::context(ui, id, on) {
            if r.settable() {
                for (words, does, icon, key, mode) in
                    [("Leave it out", OFF, Icon::Remove, "O", "off"), ("Draw it alone", SOLO, Icon::Show, "S", "solo")]
                {
                    if MenuRow::new(words, words)
                        .does(does)
                        .icon(icon)
                        .key(Bound::Own(key))
                        .check(r.requested == mode)
                        .show(ui)
                    {
                        asked = Some(Does::Set(mode));
                    }
                }
                menu::rule(ui);
            }
            if undo && MenuRow::new("running-pass-undo", "Undo pass change")
                .does("Restore the previous pass settings")
                .icon(Icon::Undo)
                .key(Bound::Own("Y"))
                .show(ui)
            {
                asked = Some(Does::Undo);
            }
            if MenuRow::new("running-copy", "Copy its id")
                .does("Copies the name the agent API knows it by")
                .icon(Icon::Copy)
                .key(Bound::Own("C"))
                .show(ui)
            {
                asked = Some(Does::Copy);
            }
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
                "Inspect a pass",
                "Select a pass to see whether it ran and why.",
                None,
                cx.room,
            );
            return None;
        };
        let mut asked = None;
        let why: Vec<_> = r.reason.iter().map(|_| (Level::Info, reason(&r).to_owned())).collect();
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        dock.top(live::NOTE, |_| live::note(ui, "running-pass-said", &why));
        dock.rest().scroll(ui, "##running-pass", |column| column.put(|_| {
            fact(ui, "pass-name", "Pass", &r.id, &r.label);
            fact(ui, "pass-want", "Requested", "What the game was asked to draw", stands(&r));
            fact(ui, "pass-stands", "In the picture", "Whether the last frame drew it", result(&r));
            if let Some(eye) = r.eye {
                fact(ui, "pass-eye", "Eye", "The eye of the headset it was drawn for", &eye.to_string());
            }
            if !r.settable() {
                return;
            }
            layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |fields| {
                fields.gap(space::GROUP);
                for (id, words, does, key, mode) in
                    [("pass-off", "Leave it out", OFF, "O", "off"), ("pass-solo", "Draw it alone", SOLO, "S", "solo")]
                {
                    let mut on = r.requested == mode;
                    fields.band(size::button(), |_| {
                        if check(ui, id, &Tip::new(words, does).key(Bound::Own(key)), &mut on, false, None) {
                            asked = Some(Does::Set(mode));
                        }
                    });
                }
            }));
            let none = (self.turned() == 0).then_some("Every pass is drawn");
            let hint = reset_hint(cx);
            if button(ui, Button::new("pass-reset", "Draw them all", &hint).key(Bound::Own("R")).off(none)) {
                asked = Some(Does::Reset);
            }
        }));
        asked
    }
}

/// How long the game's frames took, and each part of them, as the game
/// measured itself.
pub(super) fn timing(cx: &mut Cx<'_, '_>) -> Option<Does> {
    let ui = cx.ui;
    if cx.app.pairing.engine_live.session_key().is_none() {
        feedback::empty(ui, "running-no-timing", Icon::Clock, "Frame timings",
            "Compare average and peak times for each part of the frame during play.", None, cx.room);
        return None;
    }
    cx.app.pairing.engine.wanted = true;
    let Some(perf) = cx.app.pairing.engine.perf() else {
        let hint = cx.app.pairing.engine.note.as_deref()
            .map(crate::plain::told)
            .unwrap_or_else(|| "It measures 30 ticks at a time".into());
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
    Area::here(ui, cx.room).scroll(ui, "##running-timing", |column| column.put(|_| {
        words_in(
            ui,
            &format!("{:.0} fps over {}", perf.fps, crate::app::frame::plural(perf.frames as usize, "frame", "frames")),
        );
        let columns = [("Part", 0.0), ("Mean, ms", size::VALUE_ROW_NUMBER), ("95 of 100", size::VALUE_ROW_NUMBER), ("Longest", size::VALUE_ROW_INLINE)]
            .map(|(title, width)| Column { title, width, right: width > 0.0 });
        let _ = row::table_head(ui, "running-timing", &columns, None);
        for r in &perf.rows {
            let cells = [r.label.clone(), format!("{:.2}", r.mean), format!("{:.2}", r.p95), format!("{:.2}", r.max)];
            row::table_row_with(
                ui,
                &format!("running-time-{}", r.label),
                Some(Icon::Clock),
                &columns,
                &cells.each_ref().map(String::as_str),
                false,
                cx.focused,
                None,
            );
        }
    }));
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_reset_keeps_only_explicit_overrides_even_for_ops_absent_from_this_frame() {
        let mut p = Passes::default();
        p.remember("pass.fog".into(), "off");
        p.remember("view0/other".into(), "solo");
        let held = p.held.clone();
        p.clear_overrides();
        assert_eq!(p.turned(), 0);
        assert!(p.can_undo());
        assert_eq!(p.undo.pop(), Some(held));
        p.forget();
        assert!(!p.can_undo());
    }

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
        p.held.insert("pass.post".into(), "off".into());
        assert_eq!((p.turned(), stands(&p.rows[1]), result(&p.rows[1])), (1, "Left out", "Drawn"));
        p.rows[3].mandatory = true;
        assert!(fixed(&p.rows[3]).is_some() && fixed(&p.rows[1]).is_none());
    }
}
