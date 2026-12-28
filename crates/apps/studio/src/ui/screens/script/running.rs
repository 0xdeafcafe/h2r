//! The running game: a picture of it, the scripts it runs with the line
//! each is on and what that waits for, and the values watched
//! (docs/apps/studio/design/scripts.md, "While the level runs"). All of it
//! is what the game last said, and a name match opens the definition.

use std::ops::Range;

use dear_imgui_rs::{FocusedFlags, Key, Ui};
use hs::Item;

use super::{list, marks, shown};
use crate::app::App;
use crate::app::script_live::{Global, Live, Thread};
use crate::app::scripts::LinkKind;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::{TextField, returned};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::row::{self, Column, Row, Rows, TableRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::words::thousands;
use crate::ui::kit::{bar, card, form, tabs};
use crate::ui::screens::parts::{button, level_things as thing, words_in};
use crate::ui::shell::Cx;

const VIEWS: [&str; 2] = ["Level", "Player's view"];
const VIEWS_DO: [&str; 2] = ["The picture of the level", "What the player sees in the running game"];
const WAITS: f32 = 128.0;
const LINE: f32 = 40.0;

#[derive(Default)]
pub(super) struct Running {
    player: bool,
    scripts_folded: bool,
    watch_folded: bool,
    ended: bool,
    others: bool,
    sort: Option<(usize, bool)>,
    typed: String,
}

/// What a thread is doing, and what draws it.
fn state(wake: i64, held: bool, tick: Option<u64>) -> (&'static str, Icon) {
    match wake {
        _ if held => ("Held by your stop", Icon::Pause),
        w if w == i64::from(hs::vm::FINISHED) => ("Finished", Icon::Done),
        w if w == i64::from(hs::vm::DORMANT) => ("Not started", Icon::Moon),
        w if w < 0 => ("Suspended", Icon::Pause),
        w if w == 0 || tick.is_some_and(|t| w as u64 <= t) => ("Running", Icon::Play),
        _ => ("Sleeping", Icon::Clock),
    }
}

fn tick_words(tick: u64) -> String {
    usize::try_from(tick).map_or_else(|_| tick.to_string(), thousands)
}

fn band(ui: &Ui, id: &str, title: &str, note: &str, open: &mut bool) -> bool {
    Rows::default().within(ui, || form::band(ui, id, title, note, open));
    *open
}

fn value_words(value: &str) -> &str {
    match value {
        "true" => "True",
        "false" => "False",
        other => other,
    }
}

/// The value of what is watched: a global by its name, or what a call of a
/// script last answered. Nothing is run for it.
fn watched(live: &Live, what: &str) -> Option<String> {
    if let Some(g) = live.globals.iter().find(|g| g.name.eq_ignore_ascii_case(what)) {
        return Some(value_words(&g.value).to_owned());
    }
    let call = script_steps::calls(what).into_iter().next()?;
    live.answer(&call)
}

/// A line of the table of scripts.
struct Line<'a> {
    thread: &'a Thread,
    /// The definition, and its byte the thread is at.
    to: Option<(Item, usize)>,
    line: Option<usize>,
    words: String,
    icon: Icon,
}

fn line<'a>(app: &App, live: &Live, thread: &'a Thread) -> Line<'a> {
    let at = thread.at.as_ref().and_then(|at| marks::place(app, at));
    let (words, icon) = state(thread.wake, thread.held, live.tick);
    let ended = matches!(thread.wake, w if w == i64::from(hs::vm::FINISHED) || w == i64::from(hs::vm::DORMANT));
    let named = || app.scripts_loaded().ok()?.find(&thread.name);
    let to = at.as_ref().map(|at| (at.item, at.byte.unwrap_or(0))).or_else(|| named().map(|item| (item, 0)));
    match at.filter(|_| !ended) {
        Some(at) => {
            let words = if thread.held { words.to_owned() } else { at.waits.unwrap_or_else(|| words.to_owned()) };
            Line { thread, to, line: at.line, words, icon }
        }
        None => Line { thread, to, line: None, words: words.to_owned(), icon },
    }
}

impl Running {
    fn picture(&mut self, cx: &mut Cx<'_, '_>, live: bool) {
        let ui = cx.ui;
        let width = ui.content_region_avail()[0];
        let off = (!live).then_some("The game is not running");
        let on = usize::from(self.player && live);
        bar::pane_bar(ui, "script-running-view", width, 0.0, |end, _| {
            if end == bar::End::Left
                && let Some(n) = bar::centred(ui, size::FIELD, || tabs::segmented_all(ui, &VIEWS, &VIEWS_DO, &[None, off], "script-running-of", on))
            {
                self.player = n == 1;
            }
        });
        let picture = if self.player && live { cx.studio.script_picture(cx.app, cx.gpu) } else { thing::level_picture(cx) };
        let name = cx.app.session.map_name().map(str::to_owned).map(|map| cx.app.name_of_map(&map)).unwrap_or_default();
        let area = Area::here(ui, [width, size::SCRIPT_PICTURE]);
        match picture {
            Some(picture) => {
                area.draw(ui, |area| {
                    let (top, bottom) = area.corners();
                    card::cover(ui, picture, top, bottom, [0.5; 2]);
                    thing::label(cx, area, &name, "");
                });
            }
            None if self.player && live => words_in(ui, "The game has sent no picture yet"),
            None => {}
        }
    }

    /// The table of `lines`. The place in a text to go to, when one was
    /// pressed.
    fn table(&mut self, ui: &Ui, id: &str, mut lines: Vec<Line<'_>>, selected: Option<Item>, focused: bool) -> Option<(Item, Range<usize>)> {
        let columns = [
            Column { title: "Script", width: 0.0, right: false },
            Column { title: "Waits for", width: WAITS, right: false },
            Column { title: "Line", width: LINE, right: true },
        ];
        if let Some(by) = row::binding_head(ui, id, &columns, self.sort, ui.content_region_avail()[0]) {
            row::sort_by(&mut self.sort, by);
        }
        match self.sort {
            Some((by, down)) => lines.sort_by(|a, b| {
                let order = match by {
                    0 => a.thread.name.cmp(&b.thread.name),
                    1 => a.words.cmp(&b.words),
                    _ => a.line.cmp(&b.line),
                };
                if down { order.reverse() } else { order }
            }),
            None => lines.sort_by_key(|l| (!l.thread.held, l.thread.slot)),
        }
        let mut go = None;
        for l in lines {
            let id = format!("script-slot-{}", l.thread.slot);
            let at = l.line.map_or_else(String::new, |n| n.to_string());
            let off = l.to.is_none().then_some("No definition by this name in the level");
            let on = l.to.is_some_and(|(item, _)| selected == Some(item));
            let hit = TableRow::Trace.show_with(ui, &id, Some(l.icon), &columns, &[&l.thread.name, &l.words, &at], on, focused, off);
            if off.is_none() {
                let does = format!("{}. Goes to its line. Slot {}, wake tick {}", l.words, l.thread.slot, l.thread.wake);
                crate::ui::kit::tips::last(ui, &Tip::new(&l.thread.name, &does).key(Bound::Focused("Return")));
            }
            if hit.clicked
                && let Some((item, byte)) = l.to
            {
                go = Some((item, byte..byte));
            }
        }
        go
    }

    /// The values watched, and the row that adds one.
    fn watch(&mut self, cx: &mut Cx<'_, '_>, live: &Live) {
        let ui = cx.ui;
        let mut drop = None;
        for (n, what) in cx.app.scripts.watch.iter().enumerate() {
            let value = watched(live, what);
            let note = value.as_deref().unwrap_or("Not said yet");
            let does = if value.is_some() { "What the game last said" } else { "No script has asked the game for it since the level started" };
            let id = format!("script-watch-{n}");
            let line = Row::new(&id, what).icon(Icon::Label).note(note).does(does);
            if line.trail(Icon::Close, "Stop watching", "Takes it off the list").show(ui).trail {
                drop = Some(n);
            }
        }
        if let Some(n) = drop {
            cx.app.scripts.watch.remove(n);
        }
        let width = ui.content_region_avail()[0];
        bar::pane_bar(ui, "script-watch-add-bar", width, size::TOOL, |end, w| match end {
            bar::End::Left => {
                let tip = Tip::new("Watch", "A global, or a call as a script has it: the game says what it last came to").key(Bound::Own("Return"));
                bar::centred(ui, size::FIELD, || TextField::new("script-watch-what", tip, "Type a name or a call to watch", w).show(ui, &mut self.typed));
                if returned(ui) {
                    self.add(cx.app);
                }
            }
            bar::End::Right => {
                let off = self.typed.trim().is_empty().then_some("Type a name or a call first");
                if Tool::new("script-watch-add", Icon::Add, "Watch it", "Puts it on the list").off(off).show(ui) {
                    self.add(cx.app);
                }
            }
        });
    }

    fn add(&mut self, app: &mut App) {
        let what = std::mem::take(&mut self.typed).trim().to_owned();
        let list = &mut app.scripts.watch;
        if !what.is_empty() && !list.contains(&what) {
            list.push(what);
        }
    }

    /// The pane. The place in a text to go to, when one was asked for.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) -> Option<(Item, Range<usize>)> {
        // The game's answers stay the app's: what is drawn here reads them.
        let mut live = std::mem::take(&mut cx.app.scripts.live);
        let go = self.pane(cx, &mut live);
        cx.app.scripts.live = live;
        go
    }

    fn pane(&mut self, cx: &mut Cx<'_, '_>, live: &mut Live) -> Option<(Item, Range<usize>)> {
        let (ui, room, focused) = (cx.ui, cx.room, cx.focused);
        let (mut go, mut ask, mut properties) = (None, false, false);
        let has = live.tick.is_some() || !live.threads.is_empty() || !live.globals.is_empty();
        Area::here(ui, room).scroll(ui, "##script-running", |col| col.put(|_| {
            self.picture(cx, has && !live.stale);
            self.status(cx, live, has, &mut properties);
            if !has {
                properties |= button(ui, Button::new("script-properties", "Show references", "Shows what the selected definition uses and what calls it"));
                ask = button(ui, Button::new("script-expression", "Add expression…", "Opens the expression pane. Nothing runs until you ask").icon(Icon::Add));
                return;
            }
            let app = &*cx.app;
            let selected = app.scripts.selected;
            let lines = live.threads.iter().map(|t| line(app, live, t));
            let (ended, runs): (Vec<_>, Vec<_>) = lines.partition(|l| matches!(l.icon, Icon::Done | Icon::Moon));
            let mut open = !self.scripts_folded;
            if band(ui, "script-live-scripts", "Scripts", &thousands(runs.len()), &mut open) {
                if runs.is_empty() {
                    words_in(ui, "No script is running.");
                } else {
                    go = self.table(ui, "script-live-head", runs, selected, focused);
                }
            }
            self.scripts_folded = !open;
            let uses = shown(cx.app, |_, e, _| {
                let own = matches!(e.source.item, Item::Global(_)).then(|| e.source.name.clone());
                own.into_iter().chain(e.links.iter().filter(|k| k.kind == LinkKind::Global).map(|k| k.name.clone())).collect::<Vec<_>>()
            }).unwrap_or_default();
            let (used, rest): (Vec<_>, Vec<_>) = live.globals.iter().enumerate().partition(|(_, g)| uses.contains(&g.name));
            let mut open = !self.watch_folded;
            if band(ui, "script-live-globals", "Watch", "", &mut open) {
                self.watch(cx, live);
                for value in used {
                    go = global(cx, value, selected).or(go.take());
                }
                ask = button(ui, Button::new("script-expression", "Add expression…", "Opens the expression pane. Nothing runs until you ask").icon(Icon::Add));
            }
            self.watch_folded = !open;
            if !ended.is_empty() {
                let mut open = self.ended;
                if band(ui, "script-other-slots", "Finished or not started", &thousands(ended.len()), &mut open) {
                    go = self.table(ui, "script-other-head", ended, selected, focused).or(go.take());
                }
                self.ended = open;
            }
            if !rest.is_empty() && band(ui, "script-other-globals", "Other globals", &thousands(rest.len()), &mut self.others) {
                for value in rest {
                    go = global(cx, value, selected).or(go.take());
                }
            }
        }));
        if ask {
            cx.show_pane("game");
        }
        if properties {
            cx.show_pane("about");
        }
        go
    }

    /// What the readings are of, and what freezes them.
    fn status(&mut self, cx: &mut Cx<'_, '_>, live: &mut Live, has: bool, properties: &mut bool) {
        let ui = cx.ui;
        let stop = live.threads.iter().any(|t| t.held);
        let (note, mark) = if live.stale {
            (format!("Earlier values: {}", live.note), Icon::Warning)
        } else if stop {
            ("The game is held by your stop".to_owned(), Icon::Pause)
        } else if live.held {
            ("Values held. The game goes on".to_owned(), Icon::Pause)
        } else if has {
            ("Live".to_owned(), Icon::Play)
        } else {
            (live.note.to_owned(), Icon::Clock)
        };
        let detail = live.detail.as_deref().unwrap_or("The game says which scripts it runs and what its globals hold");
        let tick = live.tick.map_or_else(String::new, |tick| format!("Tick {}", tick_words(tick)));
        let help = format!("{}. {detail}. Opens the selected definition's properties", live.note);
        let status = Row::new("script-sample", &note).icon(mark).of(&tick).does(&help);
        if !has {
            let hit = status.pitch(size::PANE_TOOLS).show(ui);
            *properties |= hit.opened || hit.clicked;
            return;
        }
        let io = ui.io();
        let key = cx.focused && ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS)
            && !io.want_text_input() && !io.key_super() && !io.key_ctrl() && !io.key_alt() && !io.key_shift()
            && ui.is_key_pressed_with_repeat(Key::H, false);
        let label = if live.held { "Resume values" } else { "Hold values" };
        let hold = Button::new("script-hold", label, "Freezes only these readings. The game and picture continue")
            .key(Bound::Panel("Hold or resume the sampled values"));
        let mut pressed = false;
        let width = ui.content_region_avail()[0];
        bar::pane_bar(ui, "script-runtime-tools", width, hold.natural(ui), |end, w| match end {
            bar::End::Left => {
                let hit = status.pitch(size::TOOL).show_width(ui, w);
                *properties |= hit.opened || hit.clicked;
            }
            bar::End::Right => pressed = hold.show(ui),
        });
        if pressed || key {
            live.held = !live.held;
        }
    }
}

/// A global of the running level. Its definition, when it was pressed.
fn global(cx: &Cx<'_, '_>, (n, g): (usize, &Global), selected: Option<Item>) -> Option<(Item, Range<usize>)> {
    let target = cx.app.scripts_loaded().ok().and_then(|l| {
        l.entries.iter().find(|e| matches!(e.source.item, Item::Global(_)) && e.source.name == g.name).map(|e| e.source.item)
    });
    let help = format!("{}: {}. Opens the global in this level", g.ty, g.value);
    let hit = Row::new(&format!("script-value-{n}"), &g.name).icon(list::icon(Item::Global(0))).note(value_words(&g.value)).does(&help)
        .off(target.is_none().then_some("No global by this name in the level"))
        .selected(target.is_some() && selected == target, cx.focused).show(cx.ui);
    (hit.clicked || hit.opened).then_some(target).flatten().map(|item| (item, 0..0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_says_what_it_is_doing() {
        assert_eq!(state(-1, false, None), ("Finished", Icon::Done));
        assert_eq!(state(-2, false, Some(3785)), ("Not started", Icon::Moon));
        assert_eq!(state(-3, false, Some(3785)), ("Suspended", Icon::Pause));
        assert_eq!(state(3812, false, Some(3785)), ("Sleeping", Icon::Clock));
        assert_eq!(state(3785, false, Some(3785)), ("Running", Icon::Play));
        assert_eq!(state(3812, true, Some(3785)).0, "Held by your stop");
        assert_eq!(tick_words(3812), "3,812");
    }

    #[test]
    fn a_watch_reads_a_global_or_what_a_call_last_came_to() {
        let live = Live {
            globals: vec![Global { name: "b_dropped".into(), ty: "boolean".into(), value: "true".into() }],
            answers: [(("ai_living_count".to_owned(), vec!["reds".to_owned()]), "5".to_owned())].into(),
            ..Live::default()
        };
        assert_eq!(watched(&live, "b_dropped").as_deref(), Some("True"));
        assert_eq!(watched(&live, "(ai_living_count reds)").as_deref(), Some("5 alive"));
        assert_eq!(watched(&live, "(ai_living_count blues)"), None);
    }
}
