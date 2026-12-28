//! A sampled view. A script can have many threads or none. A name match
//! opens the definition, never an inferred execution position.
use dear_imgui_rs::{FocusedFlags, Key};
use hs::Item;

use crate::app::script_live::Live;
use crate::app::scripts::{Entry, LinkKind};
use crate::app::{Action, ScriptAction};
use crate::ui::kit::{bar, button::Button, card, field, icon::Icon, layout::{Area, Pad, Stick}, row::{self, Row}, tips::{Bound, Tip}, tokens::{self as t, size, space}};
use crate::ui::screens::parts::{button, on_glass, words_in};
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Running {
    live: Live,
    find: String,
}

fn used_by(e: Option<&Entry>, name: &str, kind: LinkKind) -> bool {
    e.is_some_and(|e| e.source.name == name || e.links.iter().any(|link| link.kind == kind && link.name == name))
}

fn wake_words(wake: i64, tick: Option<u64>) -> String {
    if wake >= 0 && tick.is_some_and(|tick| wake as u64 > tick) {
        format!("Sleeps until {wake}")
    } else {
        format!("Wake {wake}")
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

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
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
                else { live.note.to_owned() };
            let detail = live.detail.as_deref().unwrap_or("The game supplies its active script slots and scalar globals");
            let tick = live.tick.map_or_else(String::new, |tick| format!("Tick {tick}"));
            let help = format!("{detail}. Opens the selected definition's properties");
            let status = Row::new("script-sample", &note).list().icon(Icon::Clock).note(&tick).does(&help);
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
                        let hit = bar::centred(ui, size::row(), || status.show_width(ui, w));
                        properties |= hit.opened || hit.clicked;
                    }
                    bar::End::Right => pressed = bar::centred(ui, size::button(), || hold.show(ui)),
                });
                if pressed || key { live.held = !live.held; }
                let width = ui.content_region_avail()[0];
                field::search(ui, "script-live-find", Tip::new("Find a value", "Matches script and global names"),
                    "Find a script or global", &mut self.find, width);
                let find = self.find.trim().to_lowercase();
                let Ok(l) = cx.app.scripts_loaded() else { return };
                let names: std::collections::HashMap<_, _> = l.entries.iter()
                    .map(|e| ((e.source.name.as_str(), matches!(e.source.item, Item::Global(_))), e.source.item)).collect();
                let selected = cx.app.scripts.selected;
                let entry = selected.and_then(|item| l.entry(item));
                crate::ui::kit::things::group(ui, "Scripts", "", width);
                let mut threads: Vec<_> = live.threads.iter().filter(|t| t.name.to_lowercase().contains(&find)).collect();
                threads.sort_by_key(|t| (!used_by(entry, &t.name, LinkKind::Script), t.slot));
                if threads.is_empty() { words_in(ui, "No matching thread in this sample."); }
                for t in threads {
                    let target = names.get(&(t.name.as_str(), false)).copied();
                    let id = format!("script-slot-{}", t.slot);
                    let hint = format!("Slot {} · {}. Opens the definition. Wake is the game's signed wake tick.", t.slot, super::side::kind_words(&t.kind));
                    let words = wake_words(t.wake, live.tick);
                    let hit = Row::new(&id, &t.name).list().icon(Icon::Script).note(&words).does(&hint)
                        .off(target.is_none().then_some("No definition by this name in the level"))
                        .selected(target.is_some() && selected == target, cx.focused).show(ui);
                    if hit.clicked || hit.opened { go = target; }
                }
                let label = match live.globals_tick {
                    Some(t) if Some(t) != live.tick => format!("Globals · Tick {t}"),
                    _ => "Globals".to_owned(),
                };
                row::group(ui, &label);
                let mut globals: Vec<_> = live.globals.iter().enumerate().filter(|(_, g)| g.name.to_lowercase().contains(&find)).collect();
                globals.sort_by_key(|(_, g)| !used_by(entry, &g.name, LinkKind::Global));
                if globals.is_empty() { words_in(ui, "No matching scalar value in this sample."); }
                for (n, g) in globals {
                    let target = names.get(&(g.name.as_str(), true)).copied();
                    let id = format!("script-value-{n}");
                    let help = format!("{} · {}. Opens the global in this level.", g.ty, g.value);
                    let hit = Row::new(&id, &g.name).list().note(&g.value).does(&help)
                        .off(target.is_none().then_some("No global by this name in the level"))
                        .selected(target.is_some() && selected == target, cx.focused).show(ui);
                    if hit.clicked || hit.opened { go = target; }
                }
            } else {
                let hit = status.show(ui);
                properties |= hit.opened || hit.clicked;
                let info = Button::new("script-properties", "Show references", "Shows what the selected definition uses and what calls it");
                properties |= button(ui, info);
            }
            ask = button(ui, Button::new("script-expression", "Add expression", "Opens the expression pane. Nothing runs until you ask"));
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
    fn only_a_future_wake_is_described_as_sleeping() {
        assert_eq!(wake_words(3812, Some(3785)), "Sleeps until 3812");
        assert_eq!(wake_words(-1, Some(3785)), "Wake -1");
        assert_eq!(wake_words(3812, None), "Wake 3812");
        assert_eq!(wake_words(3785, Some(3785)), "Wake 3785");
    }
}
