//! The Library and Settings edit one proposed pack. An estimate belongs
//! to the exact choices and disc it counted. The progress bar always
//! belongs to the running job, even while another pack is being checked.

use crate::App;
use crate::ui::kit::{
    button::{self, Button, Tone},
    feedback::{self, Level},
    field::{Boxed, Shown},
    form::Property,
    icon::{self, Icon},
    layout::{self, Area, Len, Stick},
    tabs,
    tips::Tip,
    tokens::{self as t, size, space},
    touch::disabled,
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
    if w >= size::form_label_w() + size::LEVEL_CARD {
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

fn kinds(ui: &Ui, width: f32, s: &mut Settings, kinds: &[(Kind, &str, &str)]) {
    let sizes: Vec<_> = kinds.iter().map(|(_, name, _)| {
        [(size::CHECK + space::tab() + ui.calc_text_size(name)[0]).ceil(), size::button()]
    }).collect();
    layout::flow(ui, width, [space::word(), space::GROUP], &sizes, |i, _| {
        let (kind, name, help) = kinds[i];
        let id = format!("large-{kind:?}");
        let mut on = s.kinds.contains(&kind);
        if button::check(ui, &id, &Tip::new(name, help), &mut on, false, None) {
            if on {
                s.kinds.insert(kind);
            } else {
                s.kinds.remove(&kind);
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
    field(ui, w, "large-kinds", tip, |width| kinds(ui, width, s, &KINDS[..4]));
    field(ui, w, "large-kinds-interface", Tip { name: "", ..tip }, |width| kinds(ui, width, s, &KINDS[4..]));
}

struct Estimate {
    count: String,
    skipped: String,
    issue: Option<String>,
    extra: u64,
    minutes: [u64; 2],
    largest: Option<(String, u64, u64)>,
}

fn disc_row(ui: &Ui, room: f32, disc_open: bool, estimate: Option<&Estimate>, off: Option<&str>) -> (bool, bool) {
    let check = Button::new("check-large", "Check space and time", "Checks the selected size, method and kinds on the open disc")
        .beside_field().off(off);
    let check_width = check.natural(ui);
    let lead = size::ICON + space::icon();
    let disc_width = lead + ui.calc_text_size("Halo 2")[0].ceil() + space::FIELD;
    let show_disc = disc_open && room >= check_width + disc_width + space::word();
    let count = estimate.filter(|report| {
        let wide = ui.calc_text_size(&report.count)[0].ceil() + space::FIELD;
        show_disc && room >= check_width + wide + disc_width + 2.0 * space::word()
    });
    let mut checked = false;
    if show_disc {
        let mut cells = vec![Len::REST];
        if let Some(report) = count {
            cells.push(Len::Is(ui.calc_text_size(&report.count)[0].ceil() + space::FIELD));
        }
        cells.push(Len::Is(check_width));
        layout::across(ui, [room, size::field()], &cells, space::word(), |i, cell| match (i, count) {
            (0, _) => {
                let tip = Tip::new("Halo 2", "The disc used to build this pack");
                let disc = Shown { lead, ink: t::TEXT, ..Shown::new("large-disc-name", tip, "Halo 2", disc_width) };
                disc.show(ui);
                let (at, _) = cell.stick(Stick::Left, [size::ICON; 2]).corners();
                icon::draw_at(ui, Icon::Disc, at, size::ICON, 1.0);
            }
            (1, Some(report)) => {
                let tip = Tip::new("Pictures", &report.skipped).note(report.issue.as_deref().unwrap_or_default());
                Shown::new("large-count-value", tip, &report.count, cell.width()).show(ui);
            }
            _ => checked = check.width(cell.width()).show(ui),
        });
    } else {
        checked = check.width(check_width.min(room)).show(ui);
    }
    if let Some(reason) = off {
        words::paragraph(ui, reason, t::DIM, room);
    }
    (checked, count.is_some())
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
        Estimate {
            count,
            skipped,
            issue: report.examples.first().cloned(),
            extra: report.additional_bytes,
            minutes: report.seconds.map(|s| s.div_ceil(60)),
            largest,
        }
    });
    drop(job);

    let mut counted_inline = false;
    field(ui, w, "large-disc", Tip::new("Disc", "Count the matching pictures without building"), |room| {
        let (checked, inline) = disc_row(ui, room, disc.is_some(), estimate.as_ref(), off);
        counted_inline = inline;
        if checked && let Err(why) = app.start_upscale(settings.clone(), false) {
            app.error(why);
        }
    });
    if checking {
        crate::perf::keep_drawing("larger-pictures");
        return;
    }
    if failed {
        feedback::explain(ui, Level::Error, "The next pack could not be checked. Check the disc and try again.", w);
    }
    let Some(Estimate { skipped, issue, extra, minutes, largest, .. }) = estimate else { return };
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
        let build = Button::new("make-large", &label, "Make the missing pictures on this computer").tone(Tone::Primary).beside_field().off(blocked);
        let button_w = build.natural(ui);
        let together = room > button_w + space::word() + ui.calc_text_size(&time)[0];
        let mut pressed = false;
        let mut draw = |i, cell: Area| {
            if i == 0 {
                let tip = Tip::new("Estimated time", "The disc also needs time to be read");
                Shown { ink: t::TEXT, ..Shown::new("large-time-value", tip, &time, cell.width()) }.show(ui);
            } else {
                pressed = build.width(cell.width()).show(ui);
            }
        };
        if together {
            layout::across(ui, [room, size::field()], &[Len::REST, Len::Is(button_w)], space::word(), draw);
        } else {
            let sizes = [[room, size::field()], [button_w.min(room), size::field()]];
            layout::flow(ui, room, [space::word(), space::GROUP], &sizes, &mut draw);
        }
        if pressed && let Err(why) = app.start_upscale(settings, true) {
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
            let ink = if capacity.is_some_and(|total| bytes > total) { t::ERROR } else { t::TEXT };
            let with_context = [Len::REST, Len::Is(context_width)];
            let amount_only = [Len::REST];
            let cells: &[_] = if fits { &with_context } else { &amount_only };
            layout::across(ui, [room, size::field()], cells, space::word(), |i, cell| {
                if i == 0 {
                    Shown {
                        lead: space::FIELD,
                        ink,
                        ..Shown::new(&id, tip, &value, cell.width())
                    }.show(ui);
                } else {
                    cell.stick(Stick::Left, [cell.width(), ui.text_line_height()]).draw(ui, |_| {
                        words::readout(ui, context, None);
                    });
                }
            });
        });
    });
}

fn progress_readout(ui: &Ui, width: f32, tip: Tip<'_>, caption: &str, count: &str, ratio: Option<f32>) {
    let count_width = (ui.calc_text_size(count)[0].ceil() + space::FIELD).min(width);
    let mut draw = |i, cell: Area| {
        if i == 0 {
            Shown { ink: t::TEXT, ..Shown::new("large-progress", tip, caption, cell.width()) }.show(ui);
        } else {
            Shown::new("large-progress-count", tip, count, cell.width()).show(ui);
        }
    };
    if width >= count_width + size::FORM_INLINE_MIN + space::word() {
        let cells = [Len::REST, Len::Is(count_width)];
        layout::across(ui, [width, size::field()], &cells, space::word(), draw);
    } else {
        let sizes = [[width, size::field()], [count_width, size::field()]];
        layout::flow(ui, width, [space::word(), space::GROUP], &sizes, &mut draw);
    }
    feedback::progress(ui, width, ratio);
}

fn running(ui: &Ui, app: &mut App, width: f32, tip: Tip<'_>, caption: &str, count: &str, ratio: Option<f32>, queue: Option<map::TagId>) {
    let show = Button::new("settings-show-queue", "Show queue", "Open the picture and its queue in Upscale").beside_field();
    let stop = Button::new("stop-large", "Stop", "Stop this job and clear the queue. Finished pictures are kept")
        .icon(Icon::Stop).beside_field();
    let buttons = [show, stop];
    let buttons = if queue.is_some() { &buttons[..] } else { &buttons[1..] };
    let wide = buttons.iter().map(|button| button.natural(ui)).sum::<f32>()
        + space::word() * buttons.len().saturating_sub(1) as f32;
    let names = size::FORM_INLINE_MIN + ui.calc_text_size(count)[0].ceil() + space::FIELD + space::word();
    let buttons_width = |room: f32| buttons.iter().map(|button| [button.natural(ui).min(room), size::field()]).collect::<Vec<_>>();
    let mut actions = |room| {
        layout::flow(ui, room, [space::word(), space::GROUP], &buttons_width(room), |i, cell| {
            if buttons[i].width(cell.width()).show(ui) {
                let result = match (i, queue) {
                    (0, Some(tag)) => app.open_upscale_picture(tag, 0),
                    _ => app.upscale.cancel(),
                };
                if let Err(why) = result {
                    app.error(why);
                }
            }
        });
    };
    if width >= wide + names + space::word() {
        let cells = [Len::REST, Len::Is(wide)];
        layout::across(ui, [width, size::form_row()], &cells, space::word(), |i, cell| {
            if i == 0 {
                progress_readout(ui, cell.width(), tip, caption, count, ratio);
            } else {
                cell.stick(Stick::Right, [cell.width(), size::field()]).draw(ui, |cell| actions(cell.width()));
            }
        });
    } else {
        layout::column_wide(ui, width, |column| {
            column.gap(space::GROUP);
            column.put(|width| progress_readout(ui, width, tip, caption, count, ratio));
            column.put(actions);
        });
    }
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
        let tip = Tip::new(&p.map, "Stopping keeps finished pictures for the next build").note(&p.tag);
        running(ui, app, w, tip, &caption, &count, ratio, queue);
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
    layout::column_wide(ui, w, |column| {
        column.put(|width| choices(ui, app, width));
        column.put(|width| estimate(ui, app, width));
        column.put(|width| progress(ui, app, width, None));
        column.put(|width| words::paragraph(ui, "Built from your disc. Stays on this computer.", t::DIM, width));
    });
}
