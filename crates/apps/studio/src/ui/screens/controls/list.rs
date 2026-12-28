use super::*;
use crate::ui::kit::button::Button;
use crate::ui::kit::field::TextField;
use crate::ui::kit::{rename, touch};
use canvas::SetAction;
use content::controls::{BUTTONS, CURSORS};

#[derive(Default)]
pub(super) struct List {
    entry: Option<Entry>,
}

struct Entry {
    value: String,
    new: bool,
    device: bool,
    focus: bool,
    buttons: bool,
    index: usize,
    revision: u64,
}

pub(super) fn user(s: &CursorSet) -> usize {
    usize::from(s.spartan) + 2 * usize::from(s.elite)
}

pub(super) const USERS: [&str; 4] = ["Neither", "Spartan", "Elite", "Both"];

impl List {
    pub(super) fn start(&mut self, app: &mut App, new: bool, device: bool) {
        app.controls_cancel();
        let d = &mut app.controls;
        if !new && d.stock() {
            d.error = Some(COPY.into());
            return;
        }
        d.error = None;
        let buttons = d.view == View::Buttons;
        let index = if buttons { d.button } else { d.cursor };
        let names = if buttons { d.button_names() } else { d.cursor_names() };
        let mut value = if device { d.button_set().device } else { names[index].clone() };
        if new {
            let from: String = value.chars().take(48).collect();
            value = format!("{from} copy");
            let mut n = 2;
            while names.iter().any(|name| name.eq_ignore_ascii_case(&value)) {
                value = format!("{from} copy {n}");
                n += 1;
            }
        }
        if new && let Err(why) = app.controls_new(&value) {
            app.controls.error = Some(why);
            return;
        }
        let d = &app.controls;
        let index = if buttons { d.button } else { d.cursor };
        self.entry = Some(Entry { value, new, device, focus: true, buttons, index, revision: d.revision });
        crate::perf::keep_drawing("set name");
    }

    fn edit(&mut self, ui: &Ui, app: &mut App) {
        let Some(entry) = &mut self.entry else { return };
        let (id, tip) = if entry.device {
            ("controls-device", Tip::new("Device", "Type the full controller name or clear it. Pressed by can learn it from a press."))
        } else {
            ("controls-name", Tip::new("Set name", "Return keeps the name. Escape cancels."))
        };
        let width = ui.content_region_avail()[0].max(1.0);
        if std::mem::take(&mut entry.focus) {
            ui.set_keyboard_focus_here();
        }
        let (done, escape) = touch::tight(ui, || {
            TextField::new(id, tip.key(Bound::Own("Return")), "", width).select_all().show(ui, &mut entry.value);
            rename::reselect(ui);
            let escape = ui.is_key_pressed_with_repeat(Key::Escape, false);
            (rename::finish(ui, true).or_else(|| ui.is_item_deactivated().then_some(false)), escape)
        });
        if done == Some(false) && entry.new && escape && app.controls.dirty() {
            app.controls.error = app.controls_finish_copy(None).err();
        } else if done == Some(true) {
            let name = entry.value.trim();
            let result = if entry.new && app.controls.dirty() {
                app.controls_finish_copy(Some(name))
            } else if entry.buttons {
                let mut set = app.controls.button_set();
                if entry.device {
                    set.device = name.into();
                } else {
                    set.name = name.into();
                }
                app.controls_edit_button(set)
            } else {
                let mut set = app.controls.cursor_set().clone();
                set.name = name.into();
                app.controls_edit_cursor(set)
            };
            if let Err(why) = result {
                app.controls.error = Some(why);
                entry.focus = true;
                return;
            }
        }
        if done.is_some() {
            self.entry = None;
        }
    }
}

impl Controls {
    pub(super) fn sets(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let new = Button::new("controls-new", "New set", "Copy the selected set and type a name")
            .icon(Icon::Add).key(Bound::Own("N")).beside_field();
        let mut start = false;
        bar::pane_tools(ui, ui.content_region_avail()[0], 0.0, |end| {
            if matches!(end, bar::End::Left) {
                start = bar::centred(ui, size::button(), || new.show(ui));
            }
        });
        if start {
            self.list.start(cx.app, true, false);
        }
        let d = &cx.app.controls;
        let pad = d.view == View::Buttons;
        let index = if pad { d.button } else { d.cursor };
        if self.list.entry.as_ref().is_some_and(|e| e.buttons != pad || e.index != index || e.revision != d.revision) {
            self.list.entry = None;
        }
        let names = if pad { d.button_names() } else { d.cursor_names() };
        let stock = if pad { BUTTONS.len() } else { CURSORS.len() };
        let order: Vec<_> = if pad && d.tour_listen && index >= stock {
            std::iter::once(index).chain((1..names.len()).filter(|&i| i != index)).collect()
        } else if pad {
            (0..names.len()).collect()
        } else {
            (stock..names.len()).rev().chain(0..stock).collect()
        };
        let mut action = None;
        for i in order {
            if self.list.entry.as_ref().is_some_and(|e| e.index == i) {
                self.list.edit(ui, cx.app);
                continue;
            }
            let image = if pad { self.buttons.thumbnail(cx, i) } else { self.texture(cx, i, false) };
            let note = if pad {
                i.checked_sub(stock).map_or("", |n| cx.app.controls.sets.buttons[n].device.as_str())
            } else {
                let who = user(cx.app.controls.cursor_at(i));
                if who == 0 { "" } else { USERS[who] }
            };
            let id = format!("controls-{}-{i}", if pad { "pad" } else { "cursor" });
            if let Some(act) = canvas::row(ui, &id, &names[i], note, image, i == index, i < stock, pad) {
                action = Some((i, act));
            }
        }
        if let Some((i, act)) = action {
            let app = &mut *cx.app;
            if i != index {
                app.controls_cancel();
                app.controls.error = None;
                if pad {
                    app.controls.button = i;
                } else {
                    app.controls.cursor = i;
                }
            }
            match act {
                SetAction::Pick => (),
                SetAction::Rename => self.list.start(app, false, false),
                SetAction::Device => self.list.start(app, false, true),
                SetAction::Delete => app.controls.error = app.controls_delete().err(),
            }
        }
    }
}
