//! The Library and Settings edit one proposed pack. An estimate belongs
//! to the exact choices and disc it counted. The progress bar always
//! belongs to the running job, even while another pack is being checked.

use crate::App;
use crate::ui::kit::{
    button::{self, Button, Tone},
    feedback::{self, Level},
    field::Shown,
    form::Property,
    layout::{Len, Stick, across, column_wide, flow},
    tabs,
    tips::Tip,
    tokens::{self as t, size, space},
    touch::disabled,
    words::{self, Words},
};
use dear_imgui_rs::Ui;
use texture_upscale::{Kind, Settings};

pub(crate) fn amount(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.2} GiB", bytes as f64 / 1073741824.)
    } else {
        format!("{} MiB", bytes.div_ceil(1 << 20))
    }
}

/// The narrow Library puts the value under the name. Settings uses the
/// same property columns as the surrounding form.
fn field(ui: &Ui, w: f32, id: &str, tip: Tip, body: impl FnOnce(f32)) {
    if w >= size::form_label_w() + size::FORM_INLINE_MIN {
        Property { id, tip, ..Property::default() }.form(ui, |room, _| body(room));
    } else {
        column_wide(ui, w, |column| {
            column.gap(space::GROUP);
            column.put(|width| words::paragraph(ui, tip.name, Words::Dim.colour(), width));
            column.put(body);
        });
    }
}

fn fact(ui: &Ui, w: f32, id: &str, tip: Tip, value: &str) {
    field(ui, w, id, tip, |room| {
        Shown::new(&format!("{id}-value"), tip, value, room).show(ui);
    });
}

const KINDS: [(Kind, &str, &str); 7] = [
    (Kind::Colour, "Colour", "Enlarge surface colour and keep separate alpha"),
    (Kind::Cutout, "Cut-outs", "Keep clear edges on leaves, grilles and smoke"),
    (Kind::Normal, "Bumps", "Keep the direction of each surface"),
    (Kind::Mask, "Masks", "Keep the channels of a mask separate"),
    (Kind::Hud, "HUD", "Enlarge sights and other HUD pictures"),
    (Kind::Font, "Font pictures", "Keep the game's own text pages separate"),
    (Kind::Menu, "Menus", "Enlarge menu art and buttons"),
];

fn kinds(ui: &Ui, room: f32, s: &mut Settings) {
    // The four surface maps share a row. Interface pictures start below them.
    column_wide(ui, room, |column| {
        column.gap(space::GROUP);
        let (surfaces, interface) = KINDS.split_at(4);
        for group in [surfaces, interface] {
            column.put(|width| {
                let sizes = group.iter().map(|(_, name, _)| [
                    (size::CHECK + space::tab() + ui.calc_text_size(name)[0]).ceil(),
                    size::button(),
                ]).collect::<Vec<_>>();
                flow(ui, width, [space::word(), space::GROUP], &sizes, |index, _| {
                    let (kind, name, help) = group[index];
                    let mut on = s.kinds.contains(&kind);
                    if button::check(ui, &format!("large-{kind:?}"), &Tip::new(name, help), &mut on, false, None) {
                        if on {
                            s.kinds.insert(kind);
                        } else {
                            s.kinds.remove(&kind);
                        }
                    }
                });
            });
        }
    });
}

/// Keep the action on the right while its readout fits on the same line.
fn action(ui: &Ui, room: f32, readout: Option<&str>, button: Button<'_>) -> bool {
    let button_w = button.natural(ui);
    let Some(readout) = readout else {
        return button.width(button_w.min(room)).show(ui);
    };
    let words_w = ui.calc_text_size(readout)[0].ceil();
    if words_w + space::word() + button_w > room {
        return column_wide(ui, room, |column| {
            column.gap(space::GROUP);
            column.put(|width| words::paragraph(ui, readout, t::TEXT, width));
            column.put(|width| button.width(button_w.min(width)).show(ui))
        });
    }

    let mut pressed = false;
    across(ui, [room, size::button()], &[Len::REST, Len::Is(button_w)], space::word(), |index, cell| {
        if index == 0 {
            cell.stick(Stick::Left, [cell.width(), ui.text_line_height()]).draw(ui, |words| {
                words::paragraph(ui, readout, t::TEXT, words.width());
            });
        } else {
            pressed = button.width(cell.width()).show(ui);
        }
    });
    pressed
}

pub(crate) fn choices(ui: &Ui, app: &mut App, w: f32) {
    let mut enabled = app.upscale.selection.enabled;
    let tip = Tip::new("On level load", "Packs are made from your disc and stay on this computer");
    field(ui, w, "large-enabled", tip, |_| {
        let tip = Tip::new("Use larger pictures", "Use your local pack the next time a level loads");
        if button::check(ui, "use-large", &tip, &mut enabled, false, None)
            && let Err(why) = app.upscale.enable(enabled)
        {
            app.error(why);
        }
    });
    let queued = app.upscale.job().queued;
    let _locked = disabled::off(ui, queued.then_some("The next pack is already in the queue"));
    let s = &mut app.upscale.settings;
    field(ui, w, "large-scale", Tip::new("Size", "How much larger to make each side"), |_| {
        let labels = [("2×", "Twice as wide and high"), ("4×", "Four times as wide and high")];
        if let Some(i) = tabs::switch(ui, "large-size", &labels, usize::from(s.scale == 4)) {
            s.scale = [2, 4][i];
        }
    });
    field(ui, w, "large-detail", Tip::new("Colour detail", "How to enlarge colour pictures"), |room| {
        column_wide(ui, room, |column| {
            column.gap(space::GROUP);
            column.put(|_| {
                let labels = [("Sharpen", "Use the processor, even offline"), ("Model", "Use Real-ESRGAN on your graphics card")];
                if let Some(i) = tabs::switch(ui, "large-method", &labels, usize::from(s.network)) {
                    s.network = i == 1;
                }
            });
            if s.network {
                let note = if super::model_program().is_some() {
                    "The first build downloads the model. Your pictures stay here."
                } else {
                    super::MISSING_RUNNER
                };
                column.put(|width| words::paragraph(ui, note, t::DIM, width));
            }
        });
    });
    field(ui, w, "large-kinds", Tip::new("Include", "Which kinds of picture go into the pack"), |room| kinds(ui, room, s));
}

pub(crate) fn estimate(ui: &Ui, app: &mut App, w: f32) {
    let settings = app.upscale.settings.clone();
    let disc = app.play_disc();
    let (active, checking, queued) = {
        let job = app.upscale.job();
        let wanted = job.proposal.as_deref().unwrap_or(&job);
        (
            job.busy && job.phase == "building",
            wanted.busy && wanted.phase == "checking",
            job.queued,
        )
    };
    let off = if queued {
        Some("The next pack is already in the queue")
    } else if checking {
        Some("A check is in progress")
    } else if settings.kinds.is_empty() {
        Some("Choose a kind of picture")
    } else if disc.is_none() {
        Some("Open a game disc first")
    } else {
        None
    };
    field(ui, w, "large-disc", Tip::new("Disc", "Count the matching pictures without building"), |room| {
        let check = Button::new("check-large", "Check space and time", "Checks the selected size, method and kinds on the open disc").off(off);
        column_wide(ui, room, |column| {
            column.gap(space::GROUP);
            if column.put(|width| action(ui, width, disc.is_some().then_some("Halo 2"), check))
                && let Err(why) = app.start_upscale(settings.clone(), false)
            {
                app.error(why);
            }
            if let Some(reason) = off {
                column.put(|width| words::paragraph(ui, reason, t::DIM, width));
            }
        });
    });
    if checking {
        crate::perf::keep_drawing("larger-pictures");
        return;
    }
    let ready = app.upscale.ready();
    let job = app.upscale.job();
    let wanted = job.proposal.as_deref().unwrap_or(&job);
    let matches = wanted.settings.as_ref() == Some(&settings) && wanted.disc == disc;
    if wanted.phase == "failed" && job.proposal.is_some() {
        feedback::explain(ui, Level::Error, "The next pack could not be checked. Check the disc and try again.", w);
    }
    if !matches || wanted.phase != "estimated" {
        return;
    }
    let Some(report) = &wanted.report else { return };
    let count = format!("{} included, {} skipped, {} refused", report.all.images, report.skipped, report.refused);
    let extra = report.additional_bytes;
    let minutes = report.seconds.map(|s| s.div_ceil(60));
    let largest = report.maps.iter().max_by_key(|(_, c)| c.gpu_bytes)
        .map(|(name, c)| (name.clone(), c.gpu_bytes, c.rgba_bytes));
    let issue = report.examples.first().cloned();
    drop(job);
    let tip = Tip::new("Pictures", "The last check of this disc").note(issue.as_deref().unwrap_or_default());
    fact(ui, w, "large-count", tip, &count);
    let free = app.upscale.free_bytes();
    field(ui, w, "large-disk", Tip::new("Extra disk space", "Space needed for the pictures still to make"), |room| {
        if let Some(free) = free {
            let ratio = (extra as f32 / free.max(1) as f32).min(1.0);
            let ink = if extra > free { t::ERROR } else { t::ACCENT };
            let label = format!("{} of {} free", amount(extra), amount(free));
            feedback::progress_labelled(ui, [room, size::field()], Some(ratio), ink, &label);
        } else {
            words::paragraph(ui, &format!("{} needed. Free space unavailable.", amount(extra)), t::DIM, room);
        }
    });
    if let Some((name, gpu, unpacked)) = largest {
        let tip = Tip::new("Graphics memory", "The largest level with the new pictures loaded");
        fact(ui, w, "large-gpu", tip, &format!("{} for {name}", amount(gpu)));
        let tip = Tip::new("Unpacked", "Memory for that level with each picture expanded to four channels");
        fact(ui, w, "large-rgba", tip, &amount(unpacked));
    }
    let blocked = if queued {
        Some("The next pack is already in the queue")
    } else if !ready {
        Some("No matching pictures to build")
    } else if free.is_some_and(|bytes| bytes < extra) {
        Some("Free some space or check a smaller pack")
    } else {
        None
    };
    let verb = if active { "Queue" } else { "Build" };
    let label = format!("{verb} {}× pack", settings.scale);
    field(ui, w, "large-time", Tip::new("Estimated time", "Time to build, plus reading the disc"), |room| {
        let time = format!("{} to {} min plus reading", minutes[0], minutes[1]);
        let build = Button::new("make-large", &label, "Make the missing pictures on this computer").tone(Tone::Primary).off(blocked);
        if action(ui, room, Some(&time), build) && let Err(why) = app.start_upscale(settings, true) {
            app.error(why);
        }
    });
}

/// Progress is never inferred from the editable size or the next check.
pub(crate) fn progress(ui: &Ui, app: &mut App, w: f32) {
    let state = app.upscale.job();
    let job = if !state.busy && state.proposal.as_ref().is_some_and(|p| p.busy) {
        state.proposal.as_deref().unwrap_or(&state)
    } else {
        &*state
    };
    let phase = job.phase;
    let busy = job.busy;
    let scale = job.settings.as_ref().map(|s| s.scale);
    let p = job.progress.clone();
    let totals = job.report.as_ref().map(|r| (r.all.images, r.all.stored_bytes));
    let error = job.error.clone();
    drop(state);
    let Some(scale) = scale else {
        if error.is_some() {
            feedback::explain(ui, Level::Error, "Could not read the local pack settings.", w);
        }
        return;
    };
    if busy {
        crate::perf::keep_drawing("larger-pictures");
        let done = p.written + p.reused;
        let (words, ratio) = match totals {
            Some((total, _)) if phase == "building" => {
                let fraction = (done as f32 / total.max(1) as f32).min(1.0);
                (format!("Building {scale}× · {done} of {total} · {:.0}%", fraction * 100.0), Some(fraction))
            }
            _ => (format!("Checking {scale}× · {} seen", p.visited), None),
        };
        let name = p.tag.rsplit(['/', '\\']).next().unwrap_or_default();
        let tip = Tip::new("On this computer", "Stopping keeps finished pictures for the next build").note(&p.tag);
        field(ui, w, "large-progress", tip, |room| {
            let stop = column_wide(ui, room, |column| {
                column.gap(space::GROUP);
                column.put(|width| {
                    feedback::progress_labelled(ui, [width, size::field()], ratio, t::ACCENT, &words);
                });
                if !name.is_empty() {
                    column.put(|width| words::paragraph(ui, &format!("{} · {name}", p.map), t::DIM, width));
                }
                column.put(|width| {
                    let stop = Button::new("stop-large", "Stop", "Stop this job and clear the queue. Finished pictures are kept");
                    stop.width(stop.natural(ui).min(width)).show(ui)
                })
            });
            if stop && let Err(why) = app.upscale.cancel() {
                app.error(why);
            }
        });
    } else {
        match (phase, totals) {
            ("done", Some((_, stored))) => {
                let words = format!("{scale}× · {} made, {} kept, {} refused · {}", p.written, p.reused, p.refused, amount(stored));
                fact(ui, w, "large-done", Tip::new("On this computer", "Only completed packs replace the previous one"), &words);
            }
            ("stopped", _) => words::paragraph(ui, "Stopped. Check again to carry on.", t::DIM, w),
            ("failed", _) if error.as_deref() == Some(super::MISSING_RUNNER) => {
                if super::model_program().is_some() {
                    words::paragraph(ui, "Check space and time again to carry on.", t::DIM, w);
                } else if !app.upscale.settings.network {
                    words::paragraph(ui, super::MISSING_RUNNER, t::DIM, w);
                }
            }
            ("failed", _) => {
                let tip = Tip::new("Pack stopped", "Check the disc and free space, then try again").note(error.as_deref().unwrap_or_default());
                fact(ui, w, "large-error", tip, "Check the disc and free space, then try again.");
            }
            _ => {}
        }
    }
}

pub(crate) fn panel(ui: &Ui, app: &mut App, w: f32) {
    choices(ui, app, w);
    estimate(ui, app, w);
    progress(ui, app, w);
    words::paragraph(ui, "Built from your disc. Stays on this computer.", t::DIM, w);
}
