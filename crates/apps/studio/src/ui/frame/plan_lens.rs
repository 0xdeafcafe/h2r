//! The Plan bench (docs/apps/studio/concepts.md, "Flow 1: sketch to
//! block-out"; docs/apps/studio/blockout.md, "The Plan layer"):
//! `plan:<map>`, the open block-out's draft. What it shows and every edit
//! is `app::plan_marks` and `app::plan_draft`; this draws them with the
//! shared controls only: the Plan tool's kind as a segmented control, the
//! tips as a picker dialog, the marks with their status, the sketch's
//! import and two-point scale, and Generate, Accept and Discard.

use std::path::PathBuf;

use dear_imgui_rs::{StyleColor, Ui, WindowFlags};
use plan_gen::Section;

use super::{Rect, pinned};
use crate::app::App;
use crate::app::plan_draft::{Lineage, Status};
use crate::app::plan_marks::{self, Bench, Op};
use crate::theme::{self, Fonts};
use crate::ui::controls;

const KINDS: [&str; 4] = ["Off", "Region", "Path", "Point"];

/// What a click in the bench asks for.
#[derive(Debug, PartialEq)]
enum Edit {
    Tool(Option<Section>),
    /// The tip new marks of a kind take.
    NewTip(Section, String),
    Pick(String),
    MarkTip(String, String),
    Remove(String),
    Import(PathBuf),
    ScaleStart,
    ScaleLength(f32),
    ScaleApply,
    ScaleCancel,
    Generate,
    Accept(u64),
    Discard(u64),
}

/// The bench of `rest` (a package) in `r`.
pub(super) fn window(ui: &Ui, app: &mut App, r: Rect, rest: &str, fonts: &Fonts, dialogs: bool) {
    let window = pinned(ui.window("Plan###bench-plan"), r, WindowFlags::empty());
    window.build(|| {
        if app.blockout.map() != Some(rest) {
            {
                let _title = ui.push_font(fonts.title);
                ui.text_wrapped(rest);
            }
            ui.text_colored(theme::WARN, "Open this package's block-out to draw its plan");
            return;
        }
        let bench = app.plan_bench(rest);
        let Some(edit) = body(ui, &bench, fonts, dialogs) else { return };
        let done = match edit {
            Edit::Tool(kind) => {
                app.plan_tool(kind);
                Ok(())
            }
            Edit::NewTip(s, tip) => {
                app.plan.tool.set_tip(s, &tip);
                Ok(())
            }
            Edit::Pick(id) => {
                app.plan.tool.picked = Some(id);
                Ok(())
            }
            Edit::MarkTip(id, tip) => app.desk_mut().plan_gesture(&Op::Tip { id, tip }).map(|_| ()),
            Edit::Remove(id) => app.desk_mut().plan_gesture(&Op::Remove { id }).map(|_| ()),
            Edit::Import(path) => app.plan_import_sketch(&path),
            Edit::ScaleStart => {
                app.plan_scale_start();
                Ok(())
            }
            Edit::ScaleLength(v) => {
                if let Some(s) = app.plan.tool.scale.as_mut() {
                    s.length = v;
                }
                Ok(())
            }
            Edit::ScaleApply => app.plan_scale_apply(),
            Edit::ScaleCancel => {
                app.plan.tool.scale = None;
                Ok(())
            }
            Edit::Generate => app.plan_bench_generate().map(|_| ()),
            Edit::Accept(id) => app.plan_accept(id).map_err(|e| e.message),
            Edit::Discard(id) => app.plan_discard(id).map_err(|e| e.message),
        };
        if let Err(e) = done {
            app.error(format!("plan: {e}"));
        }
    });
}

fn wrapped(ui: &Ui, text: &str, colour: Option<[f32; 4]>) {
    let _wrap = ui.push_text_wrap_pos(0.0);
    controls::readout(ui, text, colour);
}

fn status_colour(s: Status) -> [f32; 4] {
    match s {
        Status::Makes => theme::OK,
        Status::Unsupported => theme::DIM,
        Status::Unread => theme::WARN,
    }
}

/// The tip picker's dialog: the vocabulary of `section`, each with what
/// the generator does with it. The tip picked.
fn tip_dialog(ui: &Ui, id: &str, section: Section, current: &str) -> Option<String> {
    let _popup = crate::ui::controls::begin_popup_below(ui, id)?;
    let mut picked = None;
    ui.text_disabled(format!("Tips of a {}", plan_marks::kind_name(section)));
    for tip in section.vocabulary() {
        let s = crate::app::plan_draft::status(section, tip);
        if controls::option_row(ui, format!("{tip}###{id}-{tip}"), *tip == current) {
            picked = Some((*tip).to_owned());
        }
        if ui.is_item_hovered() {
            ui.tooltip_text(match s {
                Status::Makes => "Generates brushes",
                _ => "Kept in the plan; not generated yet",
            });
        }
    }
    picked
}

/// The rows, and the edit asked for.
fn body(ui: &Ui, b: &Bench, fonts: &Fonts, dialogs: bool) -> Option<Edit> {
    let mut edit = None;
    {
        let _title = ui.push_font(fonts.title);
        ui.text_wrapped("Plan");
    }
    {
        let _caption = ui.push_font(fonts.caption);
        let _muted = ui.push_style_color(StyleColor::Text, theme::DIM);
        let who = match b.lineage {
            None => "no draft yet",
            Some(Lineage::Hand) => "hand-drawn draft",
            Some(Lineage::Agent) => "agent's read",
        };
        ui.text_wrapped(format!("{} \u{b7} {who} \u{b7} {} marks", b.map, b.rows.len()));
    }

    super::brush_lens::heading(ui, "Tool", fonts);
    let on = match b.tool.kind {
        None => 0,
        Some(Section::Regions) => 1,
        Some(Section::Paths) => 2,
        Some(Section::Points) => 3,
    };
    if let Some(i) = controls::segmented(ui, &KINDS, "plan-tool", on) {
        edit = Some(Edit::Tool(match i {
            1 => Some(Section::Regions),
            2 => Some(Section::Paths),
            3 => Some(Section::Points),
            _ => None,
        }));
    }
    if let Some(kind) = b.tool.kind {
        let tip = b.tool.tip(kind);
        if controls::picker(ui, &format!("New {} \u{b7} {tip}", plan_marks::kind_name(kind)), "plan-new-tip") {
            crate::ui::controls::open_popup_below(ui, "plan-new-tips");
        }
        ui.set_item_tooltip("The tip the next mark takes");
        if let Some(t) = tip_dialog(ui, "plan-new-tips", kind, tip) {
            edit = Some(Edit::NewTip(kind, t));
        }
    }
    if let Some(hint) = b.tool.hint() {
        wrapped(ui, &hint, None);
    }

    super::brush_lens::heading(ui, "Marks", fonts);
    if b.rows.is_empty() {
        wrapped(ui, "None yet: turn the tool on and draw on the World", None);
    }
    for row in &b.rows {
        let picked = b.tool.picked.as_deref() == Some(row.id.as_str());
        let label = format!("{}  {} \u{b7} {}###plan-mark-{}", row.id, row.tip, row.status.name(), row.id);
        let ink = ui.push_style_color(StyleColor::Text, status_colour(row.status));
        let clicked = ui.selectable_config(label).selected(picked).build();
        drop(ink);
        if clicked {
            edit = Some(Edit::Pick(row.id.clone()));
        }
    }
    let picked = b.tool.picked.as_ref().and_then(|id| b.rows.iter().find(|r| &r.id == id));
    if let Some(row) = picked {
        if controls::picker(ui, &format!("Tip \u{b7} {}", row.tip), "plan-mark-tip") {
            crate::ui::controls::open_popup_below(ui, "plan-mark-tips");
        }
        ui.set_item_tooltip("Set the picked mark's tip");
        if let Some(t) = tip_dialog(ui, "plan-mark-tips", row.section, &row.tip) {
            edit = Some(Edit::MarkTip(row.id.clone(), t));
        }
        ui.same_line();
        if controls::action(ui, "Delete mark", "plan-mark-delete") {
            edit = Some(Edit::Remove(row.id.clone()));
        }
    }
    if b.undo != (0, 0) {
        wrapped(ui, &format!("Undo {} \u{b7} Redo {}", b.undo.0, b.undo.1), None);
    }

    super::brush_lens::heading(ui, "Sketch", fonts);
    match b.sketch {
        Some((size, upp)) => wrapped(ui, &format!("{} x {} px \u{b7} {upp:.3} u a pixel", size[0], size[1]), None),
        None => wrapped(ui, "No sketch: import a PNG or JPEG to draw over", None),
    }
    {
        let _off = theme::off_if(ui, !dialogs, "File dialogs are not available here");
        if controls::picker(ui, "Import sketch", "plan-import") && dialogs {
            let file = crate::ui::file_dialog::FileDialog::new()
                .set_title("Choose a sketch")
                .add_filter("PNG or JPEG", &["png", "jpg", "jpeg"])
                .pick_file();
            if let Some(path) = file {
                edit = Some(Edit::Import(path));
            }
        }
    }
    if b.sketch.is_some() {
        match &b.tool.scale {
            None => {
                ui.same_line();
                if controls::action(ui, "Set scale", "plan-scale") {
                    edit = Some(Edit::ScaleStart);
                }
                ui.set_item_tooltip("Click two points a known length apart on the sketch");
            }
            Some(pick) => {
                if pick.points.len() == 2 {
                    ui.align_text_to_frame_padding();
                    ui.text_colored(theme::DIM, "Length");
                    ui.same_line();
                    let mut v = pick.length;
                    if theme::number_f32(ui, "plan-scale-length", &mut v, 96.0, 0.05, 2) && v.is_finite() {
                        edit = Some(Edit::ScaleLength(v.max(0.01)));
                    }
                    ui.same_line();
                    ui.text_colored(theme::DIM, "u");
                    let off = (pick.length <= 0.0).then_some("Give a length above zero");
                    if controls::action_off(ui, "Apply scale", "plan-scale-apply", off) {
                        edit = Some(Edit::ScaleApply);
                    }
                    ui.same_line();
                }
                if controls::ghost(ui, "Cancel scale", "plan-scale-cancel") {
                    edit = Some(Edit::ScaleCancel);
                }
            }
        }
    }

    super::brush_lens::heading(ui, "Generate", fonts);
    match b.lineage {
        Some(Lineage::Agent) if b.approved => wrapped(ui, "The owner approved this read", Some(theme::OK)),
        Some(Lineage::Agent) => wrapped(ui, "An agent's read: the owner approves it in Review first", Some(theme::WARN)),
        _ => wrapped(ui, "Hand-drawn: no read to approve", None),
    }
    if controls::action_off(ui, "Generate", "plan-generate", b.generate_off) {
        edit = Some(Edit::Generate);
    }
    if let Some(p) = &b.proposal {
        wrapped(ui, &format!("Proposal {} \u{b7} {}", p.id, p.state), None);
        wrapped(ui, &p.line, None);
        if p.ready {
            if controls::primary_action_off(ui, "Accept", "plan-accept", None) {
                edit = Some(Edit::Accept(p.id));
            }
            ui.same_line();
            if controls::ghost(ui, "Discard", "plan-discard") {
                edit = Some(Edit::Discard(p.id));
            }
        }
    }
    edit
}
