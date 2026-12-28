//! The Library and Settings edit one proposed pack. An estimate belongs
//! to the exact choices and disc it counted. The progress bar always
//! belongs to the running job, even while another pack is being checked.

use crate::App;
use crate::ui::kit::{
    bar,
    button::{self, Button, Tone},
    feedback::{self, Level},
    field::{Boxed, Shown},
    form::Property,
    icon::{self, Icon},
    tabs,
    tips::Tip,
    tokens::{self as t, size, space},
    touch::{disabled, mid, text},
    words::{self, Words},
};
use dear_imgui_rs::Ui;
use texture_upscale::{Kind, Settings};

fn amount(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.2} GiB", bytes as f64 / 1073741824.)
    } else {
        format!("{} MiB", bytes.div_ceil(1 << 20))
    }
}

/// The narrow Library puts the value under the name. Settings uses the
/// same property columns as the surrounding form.
fn field(ui: &Ui, w: f32, id: &str, tip: Tip, body: impl FnOnce(f32)) {
    if w >= size::form_label_w() + 180.0 {
        Property { id, tip, ..Property::default() }.form(ui, |room, _| body(room));
    } else {
        if !tip.name.is_empty() {
            words::paragraph(ui, tip.name, Words::Dim.colour(), w);
        }
        body(w);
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

fn kinds(ui: &Ui, s: &mut Settings, kinds: &[(Kind, &str, &str)]) {
    bar::action_group_spaced(ui, space::word(), |items| {
        for &(kind, name, help) in kinds {
            let width = (size::CHECK + space::tab() + ui.calc_text_size(name)[0]).ceil();
            let id = format!("large-{kind:?}");
            let mut on = s.kinds.contains(&kind);
            if items.item(width, |ui| button::check(ui, &id, &Tip::new(name, help), &mut on, false, None)) {
                if on {
                    s.kinds.insert(kind);
                } else {
                    s.kinds.remove(&kind);
                }
            }
        }
    });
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
        let labels = [("Sharpen", "Use the processor, even offline"), ("Model", "Use Real-ESRGAN on your graphics card")];
        if let Some(i) = tabs::switch(ui, "large-method", &labels, usize::from(s.network)) {
            s.network = i == 1;
        }
        if s.network {
            let note = if super::model_program().is_some() {
                "The first build downloads the model. Your pictures stay here."
            } else {
                super::MISSING_RUNNER
            };
            words::paragraph(ui, note, t::DIM, room);
        }
    });
    let tip = Tip::new("Include", "Which kinds of picture go into the pack");
    field(ui, w, "large-kinds", tip, |_| kinds(ui, s, &KINDS[..4]));
    field(ui, w, "large-kinds-interface", Tip { name: "", ..tip }, |_| kinds(ui, s, &KINDS[4..]));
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
    let ready = app.upscale.ready();
    let job = app.upscale.job();
    let wanted = job.proposal.as_deref().unwrap_or(&job);
    let matching = wanted.phase == "estimated" && wanted.settings.as_ref() == Some(&settings) && wanted.disc == disc;
    let failed = wanted.phase == "failed" && job.proposal.is_some();
    let estimate = wanted.report.as_ref().filter(|_| matching).map(|report| {
        let count = format!("{} pictures", words::thousands(report.all.images as usize));
        let skipped = format!("{} included, {} skipped, {} refused", report.all.images, report.skipped, report.refused);
        let largest = report.maps.iter().max_by_key(|(_, c)| c.gpu_bytes)
            .map(|(name, c)| (name.clone(), c.gpu_bytes, c.rgba_bytes));
        (count, skipped, report.examples.first().cloned(), report.additional_bytes, report.seconds.map(|s| s.div_ceil(60)), largest)
    });
    drop(job);

    let mut counted_inline = false;
    field(ui, w, "large-disc", Tip::new("Disc", "Count the matching pictures without building"), |room| {
        let check = Button::new("check-large", "Check space and time", "Checks the selected size, method and kinds on the open disc")
            .beside_field().off(off);
        let x = ui.cursor_screen_pos()[0];
        let check_width = check.natural(ui);
        let lead = size::ICON + space::icon();
        let disc_width = lead + ui.calc_text_size("Halo 2")[0].ceil() + space::FIELD;
        if disc.is_some() && room >= check_width + disc_width + space::word() {
            let tip = Tip::new("Halo 2", "The disc used to build this pack");
            let disc = Shown { lead, ink: t::TEXT, ..Shown::new("large-disc-name", tip, "Halo 2", disc_width) };
            let at = disc.show(ui);
            icon::draw_at(ui, Icon::Disc, [at.min[0], mid(at.min[1], size::field(), size::ICON)], size::ICON, 1.0);
            if let Some((count, skipped, issue, ..)) = &estimate {
                let count_width = ui.calc_text_size(count)[0].ceil() + space::FIELD;
                let gap = room - check_width - count_width - disc_width - space::word();
                if gap >= space::word() {
                    ui.same_line_with_spacing(0.0, gap);
                    let tip = Tip::new("Pictures", skipped).note(issue.as_deref().unwrap_or_default());
                    Shown::new("large-count-value", tip, count, count_width).show(ui);
                    counted_inline = true;
                }
            }
            ui.same_line_with_spacing(0.0, (x + room - check_width - ui.item_rect_max()[0]).max(space::word()));
        }
        if check.show(ui) && let Err(why) = app.start_upscale(settings.clone(), false) {
            app.error(why);
        }
        if let Some(reason) = off {
            words::paragraph(ui, reason, t::DIM, room);
        }
    });
    if checking {
        crate::perf::keep_drawing("larger-pictures");
        return;
    }
    if failed {
        feedback::explain(ui, Level::Error, "The next pack could not be checked. Check the disc and try again.", w);
    }
    let Some((_, skipped, issue, extra, minutes, largest)) = estimate else { return };
    if !counted_inline {
        let tip = Tip::new("Pictures", "The last check of this disc").note(issue.as_deref().unwrap_or_default());
        fact(ui, w, "large-count", tip, &skipped);
    }
    let free = app.upscale.free_bytes();
    let disk = free.map(|bytes| format!("of {} free", amount(bytes))).unwrap_or_default();
    cost(ui, w, "large-disk", Tip::new("Extra disk space", "Space needed for the pictures still to make"), extra, free, &disk);
    if let Some((name, gpu, unpacked)) = largest {
        let tip = Tip::new("Graphics memory", "The largest level with the new pictures loaded").note(&name);
        cost(ui, w, "large-gpu", tip, gpu, None, "Largest level");
        let tip = Tip::new("Unpacked", "Memory for that level with each picture expanded to four channels");
        let ram = host_shell::machine().memory.total;
        let note = ram.map(|bytes| format!("of {} memory", amount(bytes))).unwrap_or_default();
        cost(ui, w, "large-rgba", tip, unpacked, ram, &note);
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
    let action = if active { "Queue" } else { "Build" };
    let label = format!("{action} {}× pack", settings.scale);
    field(ui, w, "large-time", Tip::new("Estimated time", "Time to build, plus reading the disc"), |room| {
        let time = format!("{} to {} min plus reading", minutes[0], minutes[1]);
        let build = Button::new("make-large", &label, "Make the missing pictures on this computer").tone(Tone::Primary).off(blocked);
        let button_w = build.natural(ui);
        let x = ui.cursor_screen_pos()[0];
        let together = room > button_w + space::word() + ui.calc_text_size(&time)[0];
        let time_w = if together { room - button_w - space::word() } else { room };
        Shown { ink: t::TEXT, ..Shown::new("large-time-value", Tip::new("Estimated time", "The disc also needs time to be read"), &time, time_w) }.show(ui);
        if together {
            ui.same_line_with_spacing(0.0, (x + room - button_w - ui.item_rect_max()[0]).max(space::word()));
        }
        if build.show(ui) && let Err(why) = app.start_upscale(settings, true) {
            app.error(why);
        }
    });
}

/// Draw the cost in a filled value field when its capacity is known.
fn cost(ui: &Ui, w: f32, id: &str, tip: Tip<'_>, bytes: u64, capacity: Option<u64>, context: &str) {
    field(ui, w, id, tip, |room| {
        let value = amount(bytes);
        let along = capacity.filter(|&total| total > 0).map(|total| bytes as f32 / total as f32);
        let context_width = ui.calc_text_size(context)[0].ceil() + space::FIELD;
        let fits = room >= ui.calc_text_size(&value)[0] + context_width + 2.0 * space::word();
        Boxed { tip, width: room, along, ..Default::default() }.show(ui, |room| {
            let id = format!("{id}-value");
            let value = Shown {
                lead: space::FIELD,
                ink: if capacity.is_some_and(|total| bytes > total) { t::ERROR } else { t::TEXT },
                ..Shown::new(&id, tip, &value, room)
            };
            let at = value.show(ui);
            if fits {
                text(ui, &crate::theme::paint(), at.max[0] - context_width, at.min[1], size::field(), context_width, t::DIM, context);
            }
        });
    });
}

/// Progress is never inferred from the editable size or the next check.
pub(crate) fn progress(ui: &Ui, app: &mut App, w: f32, queue: Option<map::TagId>) {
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
        let (caption, count, ratio) = match totals {
            Some((total, _)) if phase == "building" => {
                let fraction = (done as f32 / total.max(1) as f32).min(1.0);
                let count = format!("{} of {} · {:.0}%", words::thousands(done as usize), words::thousands(total as usize), fraction * 100.0);
                (format!("Building the {scale}× pack"), count, Some(fraction))
            }
            _ => (format!("Checking the {scale}× pack"), format!("{} seen", p.visited), None),
        };
        let name = p.tag.rsplit(['/', '\\']).next().unwrap_or_default();
        let caption = if name.is_empty() { caption } else { format!("{caption} · {name}") };
        let show = Button::new("settings-show-queue", "Show queue", "Open the picture and its queue in Upscale");
        let stop = Button::new("stop-large", "Stop", "Stop this job and clear the queue. Finished pictures are kept").icon(Icon::Stop);
        let actions = stop.natural(ui) + queue.map_or(0.0, |_| show.natural(ui) + space::word());
        let inline = w - actions >= size::FORM_INLINE_MIN + 2.0 * space::word();
        let room = if inline { w - actions - space::word() } else { w };
        bar::action_group_spaced(ui, space::word(), |items| {
            items.item(room, |ui| {
                ui.group(|| {
                    let tip = Tip::new(&p.map, "Stopping keeps finished pictures for the next build").note(&p.tag);
                    let count_w = ui.calc_text_size(&count)[0].ceil() + space::FIELD;
                    let together = room >= count_w + size::FORM_INLINE_MIN;
                    let name_w = if together { room - count_w - space::word() } else { room };
                    Shown { ink: t::TEXT, ..Shown::new("large-progress", tip, &caption, name_w) }.show(ui);
                    if together {
                        ui.same_line_with_spacing(0.0, space::word());
                    }
                    Shown::new("large-progress-count", tip, &count, count_w.min(room)).show(ui);
                    feedback::progress(ui, room.max(1.0), ratio);
                });
            });
            if let Some(tag) = queue && items.show(show) && let Err(why) = app.open_upscale_picture(tag, 0) {
                app.error(why);
            }
            if items.show(stop) && let Err(why) = app.upscale.cancel() {
                app.error(why);
            }
        });
    } else {
        match (phase, totals) {
            ("done", Some((_, stored))) => {
                let words = format!("{scale}× · {} made, {} kept, {} refused · {}", p.written, p.reused, p.refused, amount(stored));
                let tip = Tip::new("On this computer", "Only completed packs replace the previous one");
                Shown::new("large-done-value", tip, &words, w).show(ui);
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
                Shown::new("large-error-value", tip, "Check the disc and free space, then try again.", w).show(ui);
            }
            _ => {}
        }
    }
}

pub(crate) fn panel(ui: &Ui, app: &mut App, w: f32) {
    choices(ui, app, w);
    estimate(ui, app, w);
    progress(ui, app, w, None);
    words::paragraph(ui, "Built from your disc. Stays on this computer.", t::DIM, w);
}
