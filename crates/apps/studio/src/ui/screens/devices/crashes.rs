//! The times the game ended by itself on the device: what happened in words,
//! and where in the game that was.

use dear_imgui_rs::{Key, PopupQueryFlags, Ui};

use super::{Devices, copied, said};
use crate::app::device_hub::told;
use crate::devices::{Crash, Device};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

const CALLS: &str = "Opens the report and shows where the game stopped";
const COPY: &str = "Copies the report and its calls, including the full function and file names";

fn copy_key(ui: &Ui, focused: bool) -> bool {
    let io = ui.io();
    focused && (io.key_super() || io.key_ctrl()) && !io.key_shift() && !io.key_alt()
        && !crate::ui::interact::text_active(ui) && !ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP)
        && ui.is_key_pressed_with_repeat(Key::C, false)
}

/// A context command belongs to this exact report even if another is open.
fn entry(ui: &Ui, device: &Device, crash: &Crash, selected: bool, focused: bool, recent: bool) -> bool {
    let prefix = if recent { "device-exit" } else { "device-crash" };
    let id = format!("{prefix}-{}", crash.id);
    let when = crash.at.map(told::ago).unwrap_or_default();
    let does = format!("{CALLS}. Right-click or press Shift F10 for actions. {}", crash.said);
    let hit = Row::new(&id, &crash.what).list().icon(Icon::Warning).note(&when).does(&does).selected(selected, focused).show(ui);
    if let Some(_menu) = menu::context(ui, &id, &hit.at) {
        if MenuRow::new("device-show-calls", "Show calls").does(CALLS).show(ui) {
            return true;
        }
        if MenuRow::new("device-copy-report", "Copy report").icon(Icon::Copy).does(COPY).show(ui) {
            copied(ui, &told::crash(crash, &device.name));
        }
    }
    hit.clicked
}

impl Devices {
    /// The device supplies its newest report first. Keep the summary short
    /// and open the full list at the same report, even after a refresh.
    pub(super) fn previous_exits(&mut self, cx: &mut Cx<'_, '_>, device: &Device) {
        let ui = cx.ui;
        let crashes = cx.app.devices.board.crashes(&device.id);
        let recent = &crashes[..crashes.len().min(2)];
        let Some(first) = recent.first() else { return };
        let open = recent.iter().find(|c| Some(c.id.as_str()) == self.crash.as_deref()).unwrap_or(first);
        row::group(ui, &format!("Crashes   {}", crashes.len()));
        let mut to = None;
        for crash in recent {
            if entry(ui, device, crash, crash.id == open.id, cx.focused, true) {
                to = Some(crash.id.clone());
            }
        }
        bar::action_group(ui, |row| {
            if row.show(Button::new("device-exit-calls", "Show calls", CALLS)) {
                to = Some(open.id.clone());
            }
            let copy = Button::new("device-exit-copy", "Copy report", COPY).icon(Icon::Copy).key(Bound::Own("Cmd+C"));
            if row.show(copy) || copy_key(ui, cx.focused) {
                copied(ui, &told::crash(open, &device.name));
            }
        });
        if let Some(id) = to {
            self.crash = Some(id);
            cx.show_pane("crashes");
        }
    }

    pub(super) fn crashes_pane(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let hub = &cx.app.devices;
        let Some(device) = hub.shown() else {
            feedback::empty(ui, "device-crashes-none", Icon::Warning, "No device yet", "The times the game ends by itself on it are kept here", None, cx.room);
            return;
        };
        let crashes = hub.board.crashes(&device.id);
        if crashes.is_empty() {
            let words = format!("The game has not ended by itself on {}", device.name);
            feedback::empty(ui, "device-crashes-none", Icon::Done, &words, "When it does, what happened and where shows here", None, cx.room);
            return;
        }
        let open = self.crash.as_deref().and_then(|id| crashes.iter().find(|c| c.id == id)).unwrap_or(&crashes[0]);
        let count = if crashes.len() == 1 { "Once".to_owned() } else { format!("{} times", crashes.len()) };
        let mut copy = copy_key(ui, cx.focused);
        bar::pane_tools(ui, cx.room[0], size::TOOL, |end| match end {
            End::Left => bar::said(ui, &count),
            End::Right => copy |= Tool::new("device-crash-copy", Icon::Copy, "Copy report", COPY).key(Bound::Own("Cmd+C")).show(ui),
        });
        if copy {
            copied(ui, &told::crash(open, &device.name));
        }
        let mut to = None;
        scroll(ui, "##device-crashes", [cx.room[0], (cx.room[1] - size::PANE_TOOLS).max(1.0)], || {
            for crash in crashes {
                if entry(ui, device, crash, crash.id == open.id, cx.focused, false) {
                    to = Some(crash.id.clone());
                }
            }
            let shown = crashes.iter().find(|c| Some(c.id.as_str()) == to.as_deref()).unwrap_or(open);
            whole(ui, shown);
        });
        if to.is_some() {
            self.crash = to;
        }
    }
}

/// One crash: what happened, and its call stack with the game's own
/// functions bright and the system's dim.
fn whole(ui: &Ui, crash: &Crash) {
    row::group(ui, "What happened");
    said(ui, Some(Level::Error), &format!("{}.", crash.what.trim_end_matches('.')));
    if let Some(commit) = &crash.commit {
        said(ui, None, &format!("The game was built from commit {commit}."));
    }
    row::group(ui, "Where it was, the last call first");
    if let Some(why) = &crash.unnamed {
        said(ui, Some(Level::Warning), &format!("These are addresses and not names. {why}"));
    }
    if crash.frames.is_empty() {
        said(ui, None, "The device kept no calls for this one.");
    }
    for (n, frame) in crash.frames.iter().enumerate() {
        let id = format!("device-frame-{n}");
        let file = frame.place.rsplit('/').next().unwrap_or_default();
        let whose = if frame.ours { "The game's own" } else { "The system's" };
        let does = format!("{whose} · {}  {}", frame.name, frame.place);
        let name = frame.name.rsplit("::").next().unwrap_or_default().replace('_', " ");
        let words = if name.is_empty() { whose } else { name.as_str() };
        Row::new(&id, words).list().note(file).dim(!frame.ours).does(&does).show(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::state;
    use crate::app::device_hub::stand_in;
    use crate::script::{Button, Step};

    #[test]
    fn report_menu_opens_the_clicked_stack_and_copy_keeps_the_selection() {
        state("crash-menu", stand_in::board, |h, app, asked| {
            let click = |name: &str, button| Step::Click(name.into(), button);
            h.step(app, &click("###device-see-crash", Button::Left)).unwrap();
            h.frames(app, 3).unwrap();
            let before = asked.borrow().len();
            for (row, command) in [("c1", "show-calls"), ("c2", "copy-report")] {
                h.step(app, &click(&format!("###device-crash-{row}"), Button::Right)).unwrap();
                h.frames(app, 2).unwrap();
                h.step(app, &click(&format!("###menu-device-{command}"), Button::Left)).unwrap();
                h.frames(app, 2).unwrap();
                assert_eq!(asked.borrow().len(), before, "reading a report never starts a device job");
                assert!(h.scene.find("###device-frame-2").is_ok(), "the older report stays open");
            }
        });
    }
}
