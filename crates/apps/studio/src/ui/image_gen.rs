//! The image editor page (docs/apps/studio/guide/editor-guide.md, "Generating an
//! image"): a prompt, the references the user picks (the other images of
//! the slot's bitmap, and PNG files), then the job's state and Apply,
//! Accept, Discard and Regenerate. The Textures tool's inspector, a HUD
//! bitmap widget and a UI Screens picture open it on their slot. State
//! lives in [`crate::app::image_gen::Panel`]; everything goes back as
//! [`ImageAction`]s, the commands `image.*` runs.
//!
mod editor;
use crate::ui::controls;
use crate::app::image_gen::EditMask;
use crate::viewport::Gpu;
pub(super) use editor::Editor;
pub(super) use editor::{picture, sample};
use std::path::PathBuf;

use dear_imgui_rs::{Ui};

use crate::app::asset_maker::{MakeKind, MakeRoute};
use crate::app::image_gen::{GenInput, ImageAction, RefInput};
use crate::app::{Action, App};
use crate::imagegen::Alpha;
use crate::theme::{self, icon};

const ALPHAS: [Alpha; 5] = [Alpha::Auto, Alpha::Image, Alpha::Luma, Alpha::Key, Alpha::Opaque];

fn alpha_label(a: Alpha) -> &'static str {
    match a {
        Alpha::Auto => "Auto",
        Alpha::Image => "The picture's own",
        Alpha::Luma => "From brightness",
        Alpha::Key => "Cut out the background",
        Alpha::Opaque => "Opaque",
    }
}

/// The image editor page's body (`LinkPage::ImageEditor`,
/// docs/apps/studio/frame.md, "Tool pages").
pub fn page(
    ui: &Ui,
    app: &mut App,
    dialogs: bool,
    actions: &mut Vec<Action>,
    editor: &mut Editor,
    gpu: &mut Gpu<'_>,
) {
    app.imagegen.poll();
    body(ui, app, dialogs, actions, editor, gpu);
    super::reference::style_aside(ui, app, "image-editor", &[], true);
}

pub(super) fn body(
    ui: &Ui,
    app: &mut App,
    dialogs: bool,
    actions: &mut Vec<Action>,
    editor: &mut Editor,
    gpu: &mut Gpu<'_>,
) {
    let Some((bitmap, image)) = app.image_panel.slot.clone() else {
        ui.text_disabled("Pick an image: Generate in the Textures tool, a HUD bitmap widget or a UI screen's picture.");
        return;
    };
    ui.text(format!("{} {bitmap}", icon::FILE));
    let slot = app.image_slot(&bitmap, image);
    let images = app
        .resolve_bitmap(&bitmap)
        .ok()
        .and_then(|t| app.textures.open.get(&t))
        .map_or(0, |o| o.images.len());
    ui.set_next_item_width(120.0);
    let mut n = image as i32;
    if ui.input_int("Image##gen-image", &mut n) {
        let n = n.clamp(0, images.saturating_sub(1) as i32) as usize;
        if n != image {
            app.image_panel.slot = Some((bitmap.clone(), n));
            app.image_panel.picked.retain(|i| *i != n);
            app.image_panel.job = None;
            return;
        }
    }
    ui.same_line();
    if crate::theme::ButtonKind::Secondary.draw(ui, format!("{} New image##gen-new-slot", icon::PLUS)) {
        actions.push(Action::Image(ImageAction::NewSlot {
            bitmap: bitmap.clone(),
            like: image,
        }));
    }
    ui.set_item_tooltip(
        "Add an image to this bitmap, the size and format of this one, and generate into it",
    );
    match &slot {
        Ok(s) => ui.text_disabled(format!(
            "{} by {}, {:?}: the picture is fitted to this",
            s.width, s.height, s.format
        )),
        Err(e) => {
            crate::ui::states::failed(ui, "This slot cannot take a generated picture", e);
        }
    }
    if let Ok(slot) = &slot {
        editor.canvas(ui, gpu, app, slot);
    }
    if crate::theme::ButtonKind::Secondary.draw(ui, format!("{} Make one like this##gen-make-like", icon::ZAP)) {
        app.maker.ui.like = Some((bitmap.clone(), image));
        app.maker.ui.open = true;
        if let Err(why) = app.make_choose(MakeKind::Bitmap, MakeRoute::Ai) {
            app.maker.ui.line = why;
        }
    }
    ui.set_item_tooltip("Open the Make page on this image: a brief from its measured traits, candidates beside it");
    ui.same_line();
    if crate::theme::ButtonKind::Secondary.draw(ui, "Make with code##gen-make-code") {
        app.maker.ui.like = Some((bitmap.clone(), image));
        app.maker.ui.open = true;
        if let Err(why) = app.make_choose(MakeKind::Bitmap, MakeRoute::Classic) {
            app.maker.ui.line = why;
        }
    }
    ui.set_item_tooltip("Open the Make page: ask the Chat for a generator script");
    theme::section(ui, "Prompt");
    ui.input_text_multiline("##gen-prompt", &mut app.image_panel.prompt, [-1.0, 80.0])
        .build();
    theme::section(ui, "References");
    ui.text_wrapped(
        "Pick the images whose style the new one should match, such as the icons beside it. They are your choice: they go to the generator as they are.",
    );
    for i in (0..images).filter(|i| *i != image) {
        let mut on = app.image_panel.picked.contains(&i);
        if theme::checkbox(ui, &format!("Image {i} of this bitmap##gen-ref-{i}"), &mut on) {
            if on {
                app.image_panel.picked.push(i);
            } else {
                app.image_panel.picked.retain(|x| *x != i);
            }
        }
    }
    let mut drop_file = None;
    for (i, f) in app.image_panel.files.iter().enumerate() {
        if controls::ghost(ui, icon::CLOSE, &format!("gen-file-{i}")) {
            drop_file = Some(i);
        }
        ui.same_line();
        ui.text(f.display().to_string());
    }
    if let Some(i) = drop_file {
        app.image_panel.files.remove(i);
    }
    if crate::theme::ButtonKind::Secondary.draw(ui, format!("{} Add PNG…##gen-add", icon::PLUS))
        && let Some(path) = super::textures::import_dialog(dialogs)
    {
        app.image_panel.files.push(path);
    }
    if let Some(_c) = theme::combo(ui, "Alpha##gen-alpha", alpha_label(app.image_panel.alpha), 200.0) {
        for a in ALPHAS {
            if ui
                .selectable_config(alpha_label(a))
                .selected(a == app.image_panel.alpha)
                .build()
            {
                app.image_panel.alpha = a;
            }
        }
    }
    ui.separator();
    let busy = app.imagegen.busy();
    let p = &app.image_panel;
    let mut references: Vec<RefInput> = p
        .picked
        .iter()
        .map(|i| RefInput::Map {
            bitmap: bitmap.clone(),
            image: *i,
        })
        .collect();
    references.extend(p.files.iter().cloned().map(RefInput::File));
    let input = GenInput {
        prompt: p.prompt.clone(),
        references,
        slot: Some((bitmap.clone(), image)),
        size: None,
        alpha: p.alpha,
        out: None,
        from: p.job,
    };
    let why = if busy {
        Some("Wait for the running picture to finish")
    } else if slot.is_err() {
        Some("Open a bitmap with an image first")
    } else if p.prompt.trim().is_empty() {
        Some("Write a prompt first")
    } else {
        None
    };
    let d = theme::off(ui, why);
    let label = if p.job.is_some() {
        "Regenerate"
    } else {
        "Generate"
    };
    if crate::theme::ButtonKind::Primary.draw(ui, format!("{} {label}##gen-go", icon::ZAP)) {
        actions.push(Action::Image(ImageAction::Generate(Box::new(
            input.clone(),
        ))));
    }
    d.end();
    ui.same_line();
    ui.text_disabled(format!("with {}", app.imagegen.source_name()));
    let why = if busy {
        Some("Wait for the running picture to finish")
    } else if slot.is_err() {
        Some("Open a bitmap with an image first")
    } else {
        None
    };
    let d = theme::off(ui, why);
    let mut edit = None;
    let why = if input.prompt.trim().is_empty() {
        Some("Write a prompt first")
    } else if !editor.has_mask() {
        Some("Paint the area to change first")
    } else {
        None
    };
    let painted = theme::off(ui, why);
    if crate::theme::ButtonKind::Secondary.draw(ui, "Edit painted area") {
        edit = Some(EditMask::Coverage(editor.coverage.clone()));
    }
    painted.end();
    for (label, mask, instruction) in [
        (
            "Variation",
            EditMask::Full,
            "Create a variation of this texture, retaining its subject and material.",
        ),
        (
            "Extend",
            EditMask::Extend,
            "Extend the existing texture naturally into the empty border.",
        ),
        (
            "Make tileable",
            EditMask::Tile,
            "Blend the seams to make the texture repeat seamlessly.",
        ),
    ] {
        ui.same_line();
        if crate::theme::ButtonKind::Secondary.draw(ui, label) {
            let mut input = input.clone();
            input.prompt = format!("{instruction} {}", input.prompt);
            actions.push(Action::Image(ImageAction::Edit(Box::new(input), mask)));
        }
    }
    d.end();
    if let Some(mask) = edit {
        actions.push(Action::Image(ImageAction::Edit(Box::new(input), mask)));
    }
    if let Ok(slot) = &slot {
        editor.history(ui, gpu, app, slot);
    }
    let Some(id) = app.image_panel.job else {
        return;
    };
    let Some(job) = app.imagegen.job(id) else {
        return;
    };
    let report = job.report();
    theme::section(ui, format!("Image {id}"));
    match job.state_name() {
        "running" => crate::ui::states::loading_step(
            ui,
            &format!(
                "Generating the picture, {} s so far",
                report["elapsed_ms"].as_u64().unwrap_or(0) / 1000
            ),
        ),
        "failed" => {
            crate::ui::states::failed(
                ui,
                "The picture was not generated",
                report["why"].as_str().unwrap_or("the generator gave no reason"),
            );
        }
        _ => {
            ui.text(format!(
                "Made {} by {}, fitted to {} by {} ({} alpha)",
                report["raw"]["width"],
                report["raw"]["height"],
                report["fitted"]["width"],
                report["fitted"]["height"],
                report["fitted"]["alpha"].as_str().unwrap_or("")
            ));
            ui.text_disabled(report["fitted"]["path"].as_str().unwrap_or(""));
            let applied = job.applied.as_ref().is_some_and(|a| {
                app.textures.open.get(&a.tag).is_some_and(|o| o.bitmap.rev() == a.rev)
            });
            let accepted = applied && job.accepted.is_some();
            if !applied {
                if crate::theme::ButtonKind::Secondary.draw(ui, format!("{} Apply (preview in place)##gen-apply", icon::EYE)) {
                    actions.push(Action::Image(ImageAction::Apply(id)));
                }
                ui.same_line();
            }
            if !accepted && crate::theme::ButtonKind::Primary.draw(ui, format!("{} Accept##gen-accept", icon::CHECK)) {
                actions.push(Action::Image(ImageAction::Accept { id, save: None }));
            }
            if !accepted {
                ui.same_line();
            }
            if crate::theme::ButtonKind::Secondary.draw(ui, format!(
                "{} Accept and save art to…##gen-save",
                icon::SAVE
            )) && let Some(dir) = save_dialog(dialogs)
            {
                actions.push(Action::Image(ImageAction::Accept {
                    id,
                    save: Some(dir),
                }));
            }
            if applied {
                if crate::theme::ButtonKind::Danger.draw(ui, format!("{} Discard##gen-discard", icon::UNDO)) {
                    actions.push(Action::Image(ImageAction::Discard(id)));
                }
                ui.text_disabled(
                    "In its slot now: the Textures canvas, the UI Screens picture and a paired game show it. Accept keeps it; the map's save writes it.",
                );
            }
            if accepted {
                ui.text_colored(
                    theme::OK,
                    format!("{} Accepted: saves with the map", icon::CHECK),
                );
            }
        }
    }
}

/// A directory to save the art and its provenance in.
fn save_dialog(dialogs: bool) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    crate::ui::file_dialog::FileDialog::new()
        .set_title("Save the art and its provenance")
        .pick_folder()
}
