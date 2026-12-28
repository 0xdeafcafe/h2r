//! A sampled view. A script can have many threads or none. A name match
//! opens the definition, never an inferred execution position.
use std::collections::HashMap;

use dear_imgui_rs::{FocusedFlags, Key, Ui};
use hs::Item;

use crate::app::script_live::{Global, Live, Thread};
use crate::app::scripts::{Entry, LinkKind};
use crate::app::{Action, ScriptAction};
use crate::ui::kit::layout::{Area, Pad, Stick};
use crate::ui::kit::row::{self, Column, Row, Rows, TableRow};
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words::thousands;
use crate::ui::kit::{bar, button::Button, card, field, form, icon::Icon};
use crate::ui::screens::parts::{button, on_glass, words_in};
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Running {
    live: Live,
    find: String,
    scripts_folded: bool,
    globals_folded: bool,
    other_scripts: bool,
    other_globals: bool,
    sort: Option<(usize, bool)>,
}

fn used_by(e: Option<&Entry>, name: &str, kind: LinkKind) -> bool {
    e.is_some_and(|e| {
        let own = if matches!(e.source.item, Item::Global(_)) { LinkKind::Global } else { LinkKind::Script };
        (own == kind && e.source.name == name) || e.links.iter().any(|link| link.kind == kind && link.name == name)
    })
}

// Only a present slot can say it finished. A runnable slot does not
// identify a statement in the decompiled source. See docs/formats/hs/hs_vm.md.
fn state(wake: i64, tick: Option<u64>) -> (&'static str, Icon) {
    match wake {
        w if w == i64::from(hs::vm::FINISHED) => ("Finished", Icon::Done),
        w if w == i64::from(hs::vm::DORMANT) => ("Dormant", Icon::Moon),
        w if w < 0 => ("Suspended", Icon::Pause),
        w if w == 0 || tick.is_some_and(|t| w as u64 <= t) => ("Ready", Icon::Play),
        _ if tick.is_some() => ("Sleeping", Icon::Clock),
        _ => ("Scheduled", Icon::Clock),
    }
}

fn tick_words(tick: u64) -> String {
    usize::try_from(tick).map_or_else(|_| tick.to_string(), thousands)
}

fn band(ui: &Ui, id: &str, title: &str, note: &str, open: &mut bool) -> bool {
    Rows::default().within(ui, || form::band(ui, id, title, note, open));
    *open
}

fn expression(ui: &Ui) -> bool {
    button(ui, Button::new("script-expression", "Add expression…", "Opens the expression pane. Nothing runs until you ask").icon(Icon::Add))
}

/// The same name can occur in the two different namespaces.
struct Sample<'a> {
    ui: &'a Ui,
    names: HashMap<(&'a str, bool), Item>,
    selected: Option<Item>,
    focused: bool,
    tick: Option<u64>,
}

impl Sample<'_> {
    fn threads(&self, id: &str, mut threads: Vec<&Thread>, sort: &mut Option<(usize, bool)>) -> Option<Item> {
        let ui = self.ui;
        let width = ui.content_region_avail()[0];
        let mut go = None;
        let detail = 76.0 + space::WORD;
        let columns = [
            Column { title: "Name", width: 0.0, right: false },
            Column { title: "State", width: detail, right: false },
            Column { title: "Wake tick", width: detail, right: true },
        ];
        if let Some(by) = row::binding_head(ui, id, &columns, *sort, width) {
            row::sort_by(sort, by);
        }
        if let Some((by, down)) = *sort {
            threads.sort_by(|a, b| {
                let order = match by {
                    0 => a.name.cmp(&b.name),
                    1 => state(a.wake, self.tick).0.cmp(state(b.wake, self.tick).0),
                    _ => a.wake.cmp(&b.wake),
                };
                if down { order.reverse() } else { order }
            });
        } else {
            threads.sort_by_key(|t| t.slot);
        }
        if threads.is_empty() { words_in(ui, "No matching thread in this sample."); }
        for t in threads {
            let target = self.names.get(&(t.name.as_str(), false)).copied();
            let id = format!("script-slot-{}", t.slot);
            let hint = format!("Slot {} · {}. Opens the definition. Signed wake tick {}", t.slot, super::side::kind_words(&t.kind), t.wake);
            let (state, icon) = state(t.wake, self.tick);
            let wake = if t.wake > 0 { tick_words(t.wake as u64) } else { String::new() };
            let off = target.is_none().then_some("No definition by this name in the level");
            let hit = TableRow::Trace.show_with(ui, &id, Some(icon), &columns, &[&t.name, state, &wake],
                target.is_some() && self.selected == target, self.focused, off);
            if off.is_none() {
                tips::last(ui, &Tip::new(&t.name, &hint).key(Bound::Focused("Return")));
            }
            if hit.clicked { go = target; }
        }
        go
    }

    fn global(&self, (n, g): (usize, &Global)) -> Option<Item> {
        let target = self.names.get(&(g.name.as_str(), true)).copied();
        let id = format!("script-value-{n}");
        let help = format!("{} · {}. Opens the global in this level.", g.ty, g.value);
        let value = match g.value.as_str() { "true" => "True", "false" => "False", other => other };
        let hit = Row::new(&id, &g.name).pitch(size::PANE_TOOLS).note(value).does(&help)
            .off(target.is_none().then_some("No global by this name in the level"))
            .selected(target.is_some() && self.selected == target, self.focused).show(self.ui);
        (hit.clicked || hit.opened).then_some(target).flatten()
    }
}

impl Running {
    fn picture(&self, cx: &mut Cx<'_, '_>) {
        let Some(map) = cx.app.session.map_name().map(str::to_owned) else { return };
        let name = cx.app.name_of_map(&map);
        let live = if self.live.tick.is_some() && !self.live.stale { cx.studio.script_picture(cx.app, cx.gpu) } else { None };
        let picture = live.or_else(|| {
            let pic = cx.app.campaign_level_picture("halo2", &map).or_else(|| cx.app.test_level_picture(&map))?;
            let id = cx.studio.map_list.picture(cx.gpu, &format!("script-level:{map}"), &pic)?;
            Some((id, [pic.width, pic.height]))
        });
        let Some(picture) = picture else { return; };
        let ui = cx.ui;
        let width = ui.content_region_avail()[0];
        Area::here(ui, [width, size::SCRIPT_PICTURE]).draw(ui, |area| {
            let (top, bottom) = area.corners();
            card::cover(ui, picture, top, bottom, [0.5; 2]);
            let glass = area.inset(Stick::BottomLeft, [area.width(), size::TOOL], Pad::all(space::EDGE));
            let room = glass.pad(Pad::sides(space::EDGE, 0.0)).width().floor();
            let name = crate::ui::kit::words::fit(ui, &name, room);
            if !name.is_empty() && ui.calc_text_size(&name)[0] <= room {
                glass.overlay(ui, |area| {
                    on_glass(ui, "script-live-level", area.corners().0, None, &[(&name, t::MARK)]);
                });
            }
        });
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, list: &super::list::List) {
        self.live.update(cx.app);
        let ui = cx.ui;
        let mut go = None;
        let mut ask = false;
        let mut properties = false;
        let room = cx.room;
        Area::here(ui, room).scroll(ui, "##script-running", |col| col.put(|_| {
            self.picture(cx);
            let live = &mut self.live;
            let has = live.tick.is_some() || !live.threads.is_empty() || !live.globals.is_empty();
            let note = if live.stale { format!("Earlier values · {}", live.note) }
                else if live.held { "Values held · Game continues".to_owned() }
                else if has { "Live".to_owned() }
                else { live.note.to_owned() };
            let detail = live.detail.as_deref().unwrap_or("The game supplies its active script slots and scalar globals");
            let tick = live.tick.map_or_else(String::new, |tick| format!("Tick {}", tick_words(tick)));
            let help = format!("{}. {detail}. Opens the selected definition's properties", live.note);
            let mark = if live.stale { Icon::Warning } else if live.held { Icon::Pause } else if has { Icon::Play } else { Icon::Clock };
            let status = Row::new("script-sample", &note).icon(mark).of(&tick).does(&help);
            if has {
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
                        properties |= hit.opened || hit.clicked;
                    }
                    bar::End::Right => pressed = hold.show(ui),
                });
                if pressed || key { live.held = !live.held; }
                if field::search(ui, "script-live-find", Tip::new("Find a value", "Matches script and global names"),
                    "Find a script or global", &mut self.find, width) {
                    self.scripts_folded = false;
                    self.globals_folded = false;
                }
                let find = self.find.trim().to_lowercase();
                let Ok(l) = cx.app.scripts_loaded() else { return };
                let names = l.entries.iter()
                    .map(|e| ((e.source.name.as_str(), matches!(e.source.item, Item::Global(_))), e.source.item)).collect();
                let selected = cx.app.scripts.selected;
                let entry = selected.and_then(|item| l.entry(item));
                let mut scripts = !self.scripts_folded;
                let mut watch = !self.globals_folded;
                let tick = match live.globals_tick {
                    Some(t) if Some(t) != live.tick => format!("Tick {}", tick_words(t)),
                    _ => String::new(),
                };
                // Put the selected definition and its references together.
                // A search always sees every slot, including folded groups.
                let scoped = entry.is_some() && find.is_empty();
                let (threads, others): (Vec<_>, Vec<_>) = live.threads.iter()
                    .filter(|t| find.is_empty() || t.name.to_lowercase().contains(&find))
                    .partition(|t| !scoped || used_by(entry, &t.name, LinkKind::Script));
                let (globals, rest): (Vec<_>, Vec<_>) = live.globals.iter().enumerate()
                    .filter(|(_, g)| find.is_empty() || g.name.to_lowercase().contains(&find))
                    .partition(|(_, g)| !scoped || used_by(entry, &g.name, LinkKind::Global));
                let sample = Sample { ui, names, selected, focused: cx.focused, tick: live.tick };
                let group = entry.filter(|e| scoped && matches!(e.source.item, Item::Script(_)))
                    .map(|e| list.group(e)).unwrap_or_default();
                if band(ui, "script-live-scripts", "Scripts", &group, &mut scripts) {
                    go = sample.threads("script-live-head", threads, &mut self.sort);
                }
                if band(ui, "script-live-globals", "Watch", &tick, &mut watch) {
                    if globals.is_empty() {
                        words_in(ui, "No matching scalar value in this sample.");
                    }
                    for value in globals {
                        go = sample.global(value).or(go);
                    }
                    ask = expression(ui);
                }
                if !others.is_empty() && band(ui, "script-other-slots", "Other scripts", &thousands(others.len()), &mut self.other_scripts) {
                    go = sample.threads("script-other-head", others, &mut self.sort).or(go);
                }
                if !rest.is_empty() && band(ui, "script-other-globals", "Other globals", &thousands(rest.len()), &mut self.other_globals) {
                    for value in rest {
                        go = sample.global(value).or(go);
                    }
                }
                self.scripts_folded = !scripts;
                self.globals_folded = !watch;
            } else {
                let hit = status.pitch(size::PANE_TOOLS).show(ui);
                properties |= hit.opened || hit.clicked;
                let info = Button::new("script-properties", "Show references", "Shows what the selected definition uses and what calls it");
                properties |= button(ui, info);
                ask = expression(ui);
            }
        }));
        if let Some(item) = go { cx.actions.push(Action::Script(ScriptAction::Select(item))); }
        if ask { cx.show_pane("game"); }
        if properties { cx.show_pane("about"); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn states_use_the_vm_sentinels_and_the_sample_tick() {
        assert_eq!(state(-1, None), ("Finished", Icon::Done));
        assert_eq!(state(-2, Some(3785)), ("Dormant", Icon::Moon));
        assert_eq!(state(-3, Some(3785)), ("Suspended", Icon::Pause));
        assert_eq!(state(3812, Some(3785)), ("Sleeping", Icon::Clock));
        assert_eq!(state(3812, None), ("Scheduled", Icon::Clock));
        assert_eq!(state(3785, Some(3785)), ("Ready", Icon::Play));
        assert_eq!(state(0, None), ("Ready", Icon::Play));
        assert_eq!(tick_words(3812), "3,812");
    }
}
