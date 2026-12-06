//! "New from this" and "Bring into" on the edit strip
//! (docs/tools/workspace/tag-workspace.md, "New from this and Bring into"): the two asks, the
//! text they need, the closure counted by **Count** (what the write adds and
//! what blocks it) and **Write**, which is offered only when nothing blocks
//! it. The counting and the write are `app::patch_store::bring`.
use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::patch_store::bring::BringOpen;
use crate::theme;

/// The strip's bring row for the tag `tag` (`<group>:<path>`).
pub(super) fn strip(ui: &Ui, app: &mut App, tag: &str) {
    let open = app.patch_state.bring.clone().filter(|b| b.tag == tag);
    let Some(mut b) = open else {
        if super::controls::action(ui, "New from this", "bring-copy") {
            let path = tag.split_once(':').map_or(tag, |(_, p)| p);
            app.patch_state.bring = Some(BringOpen::new(tag, true, format!("{path}_copy")));
        }
        ui.same_line();
        if super::controls::action(ui, "Bring into", "bring-take") {
            app.patch_state.bring = Some(BringOpen::new(tag, false, String::new()));
        }
        return;
    };
    ui.text_disabled(if b.copy {
        "New tag path"
    } else {
        "Take from map (blank: the first that has it)"
    });
    ui.same_line();
    if ui.input_text("##bring-text", &mut b.text).build() {
        b.preview = None;
    }
    ui.same_line();
    let count = super::controls::action(ui, "Count", "bring-count");
    let ready = matches!(&b.preview, Some(Ok(p)) if p.ok());
    let mut write = false;
    if ready {
        ui.same_line();
        write = super::controls::action(ui, "Write", "bring-write");
    }
    ui.same_line();
    let cancel = super::controls::action(ui, "Cancel", "bring-cancel");
    match &b.preview {
        Some(Ok(p)) => {
            for (i, line) in p.text().lines().enumerate() {
                if line.contains("cannot write") {
                    ui.text_colored(theme::ERROR, line);
                } else if i == 0 {
                    ui.text(line);
                } else {
                    ui.text_disabled(line);
                }
            }
        }
        Some(Err(e)) => ui.text_colored(theme::ERROR, e),
        None => ui.text_disabled("Count first: the strip lists what the write adds before it writes."),
    }
    app.patch_state.bring = Some(b);
    if cancel {
        app.patch_state.bring = None;
    } else if count {
        app.bring_count();
    } else if write && let Err(e) = app.bring_finish() {
        app.error(e);
    }
}
