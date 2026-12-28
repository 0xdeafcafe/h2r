//! New from this and Bring into (docs/tools/workspace/tag-workspace.md).
//! The menu and shell.dialog share the draft. Count changes only the
//! preview. Write is offered only for the text and package that passed Count.
use dear_imgui_rs::Ui;

use super::kit::dialog::{Body, Dialog, close_popup_unshown};
use super::kit::feedback::{self, Level};
use super::kit::field::Shown;
use super::kit::tips::{self, Tip};
use super::kit::{tokens as t, words};
use crate::app::App;
use crate::app::patch_store::bring::BringOpen;

const DIALOG: &str = "###bring-dialog";

pub(super) fn open(app: &mut App, tag: &str, copy: bool) {
    app.patch_state.ask_bring(tag, copy, None);
}

#[cfg(feature = "native")]
pub(super) fn from_levels(app: &mut App, tag: &str, levels: &[String]) {
    app.patch_state.ask_bring(tag, false, levels.first().map(String::as_str));
    if let Some(open) = &mut app.patch_state.bring {
        open.donors = levels.to_vec();
    }
}

/// Ask where a new camera track goes ([`App::ask_camera_track`]).
#[cfg(not(feature = "native"))]
pub(crate) fn camera_track(app: &mut App) {
    app.ask_camera_track();
}

pub(super) fn draw(ui: &Ui, app: &mut App) {
    #[cfg(feature = "native")]
    app.bring_wait();
    let Some(b) = app.patch_state.bring.as_ref() else {
        // The socket may have closed it between frames.
        if ui.is_popup_open(DIALOG) {
            close_popup_unshown(DIALOG);
        }
        return;
    };
    let title = match b {
        #[cfg(not(feature = "native"))]
        b if b.track => "New camera track".to_owned(),
        b if b.copy => "New from this".to_owned(),
        _ => format!("Bring into {}", app.loaded_map().unwrap_or("the open level")),
    };
    let mut want = true;
    Dialog::new(DIALOG).title(&title).show(ui, &mut want, |d| {
        // Counting a tag can yield a large tree. Move it, never copy it to paint a frame.
        let Some(draft) = app.patch_state.bring.take() else { return true };
        body(ui, d, app, draft)
    });
    if !want {
        app.patch_state.bring = None;
    }
}

/// What was counted is of other words or another package now.
fn ask_again(b: &mut BringOpen) {
    b.preview = None;
    #[cfg(feature = "native")]
    {
        b.waits = None;
    }
}

/// How far the levels' tags are that a pressed Count waits for. A page reads
/// them when it is told to, so there nothing waits.
fn waits(b: &BringOpen) -> Option<&str> {
    #[cfg(feature = "native")]
    return b.waits.as_deref();
    #[cfg(not(feature = "native"))]
    {
        let _ = b;
        None
    }
}

fn body(ui: &Ui, d: &Body<'_>, app: &mut App, mut b: BringOpen) -> bool {
    d.body(|| {
        let path = b.tag.split_once(':').map_or(b.tag.as_str(), |(_, p)| p);
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        d.form("Tag", |w| {
            Shown::new("bring-tag", Tip::new("Source tag", &b.tag), name, w).show(ui);
        });
        let (label, does, hint) = if b.copy {
            ("New tag path", "Where the copy goes in the package", "")
        } else {
            ("Take it from", "The level to copy the tag from", "The first level that has it")
        };
        let changed = {
            #[cfg(feature = "native")]
            if !b.donors.is_empty() {
                let levels: Vec<_> = b.donors.iter().map(|map| app.name_of_map(map)).collect();
                let labels: Vec<_> = levels.iter().map(String::as_str).collect();
                let on = b.donors.iter().position(|map| map == &b.text).unwrap_or(0);
                let next = d.form(label, |w| {
                    crate::ui::kit::field::Combo::new("bring-source-level", Tip::new(label, does), labels[on], w)
                        .choose(ui, &labels, on)
                });
                if let Some(next) = next.filter(|&next| next != on) {
                    b.text.clone_from(&b.donors[next]);
                    true
                } else {
                    false
                }
            } else {
                d.input(label, "bring-text", Tip::new(label, does), hint, &mut b.text, None)
            }
            #[cfg(not(feature = "native"))]
            d.input(label, "bring-text", Tip::new(label, does), hint, &mut b.text, None)
        };
        if changed {
            ask_again(&mut b);
        }
        let target = b.package.get_or_insert_with(|| {
            b.preview.as_ref().and_then(|p| p.as_ref().ok())
                .map_or_else(|| app.patch_package(None), |p| p.destination().to_owned())
        });
        if b.destination.draw_for_edits(ui, app, d, target) {
            ask_again(&mut b);
        }
        let counted = b.preview.as_ref().and_then(|p| p.as_ref().ok());
        if let Some(p) = counted {
            let problems = p.problems();
            let (level, state) = if problems.is_empty() {
                (Level::Done, "Ready to write")
            } else {
                (Level::Error, "Fix these problems before writing")
            };
            d.form("Count", |w| {
                feedback::explain(ui, level, state, w);
                if ui.is_item_hovered() {
                    tips::last(ui, &Tip::new("Full count", &p.text()));
                }
            });
            for line in p.details() {
                d.form("", |w| words::paragraph(ui, &line, t::LABEL, w));
            }
            for why in problems {
                d.form("", |_| d.error(&why));
            }
        } else if let Some(Err(why)) = &b.preview {
            d.form("Count", |_| d.error(why));
        } else if let Some(how_far) = waits(&b) {
            let words = format!("{how_far}. Then it counts by itself");
            d.form("Count", |w| feedback::explain(ui, Level::Info, &words, w));
        } else {
            d.form("Count", |w| {
                let info = "Check what will be added before writing.";
                Shown::new("bring-count", Tip::new("Count", info), info, w).show(ui);
            });
        }
    });
    let ready = b.preview.as_ref().and_then(|p| p.as_ref().ok()).filter(|p| p.ok());
    let saved_to = ready.map(|p| app.package_name(p.destination()));
    let off = (b.copy && b.text.trim().is_empty()).then_some("Type a path first")
        .or_else(|| waits(&b).map(|_| "It counts by itself once the levels' tags are read"))
        .or_else(|| b.destination.blocked(b.package.as_deref().unwrap_or_default()));
    app.patch_state.bring = Some(b);
    let primary = if saved_to.is_some() { "Write" } else { "Count" };
    match d.action("bring", primary, false, off) {
        Some(false) => true,
        Some(true) => {
            let Some(name) = saved_to else {
                app.bring_count();
                return false;
            };
            match app.bring_finish() {
                Ok(()) => {
                    app.info(format!("Wrote the tag to {name}"));
                    true
                }
                Err(why) => {
                    // A stale donor needs a fresh count. Retain the typed path.
                    if let Some(draft) = &mut app.patch_state.bring {
                        draft.preview = Some(Err(why));
                    }
                    false
                }
            }
        }
        None => false,
    }
}
