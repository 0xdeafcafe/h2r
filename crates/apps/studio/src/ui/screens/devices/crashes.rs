//! The times the game ended by itself on the device: what happened in words,
//! and where in the game that was.

use dear_imgui_rs::Ui;

use super::{Devices, copied, said};
use crate::app::device_hub::told;
use crate::devices::Crash;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

impl Devices {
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
        let mut copy = false;
        bar::pane_tools(ui, cx.room[0], size::TOOL, |end| match end {
            End::Left => bar::said(ui, &count),
            End::Right => copy = Tool::new("device-crash-copy", Icon::Copy, "Copy this one", "Copies what happened and where, to paste in a report").show(ui),
        });
        if copy {
            copied(ui, &told::crash(open, &device.name));
        }
        let mut to = None;
        scroll(ui, "##device-crashes", [cx.room[0], (cx.room[1] - size::PANE_TOOLS).max(1.0)], || {
            for crash in crashes {
                let id = format!("device-crash-{}", crash.id);
                let when = crash.at.map(told::ago).unwrap_or_default();
                let row = Row::new(&id, &crash.what).list().icon(Icon::Warning).note(&when).does(&crash.said);
                if row.selected(crash.id == open.id, cx.focused).show(ui).clicked {
                    to = Some(crash.id.clone());
                }
            }
            whole(ui, open);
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
    said(ui, None, &crash.said);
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
        let does = if frame.place.is_empty() { whose.to_owned() } else { format!("{whose}, {}", frame.place) };
        Row::new(&id, &frame.name).list().note(file).dim(!frame.ours).does(&does).show(ui);
    }
}
