//! The Library's local picture pack, shared with the upscale.* socket calls.
use crate::App;
use crate::ui::kit::{
    button::{self, Button, Tone},
    feedback::{self, Level},
    tabs,
    tips::Tip,
    words::{self, Words},
};
use dear_imgui_rs::Ui;
use texture_upscale::Kind;

fn space(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.2} GiB", bytes as f64 / 1073741824.)
    } else {
        format!("{} MiB", bytes.div_ceil(1 << 20))
    }
}

pub(crate) fn panel(ui: &Ui, app: &mut App, w: f32) {
    let say = |text: &str| words::paragraph(ui, text, Words::Body.colour(), w);
    let note = |text: &str| words::paragraph(ui, text, Words::Dim.colour(), w);
    let mut enabled = app.upscale.selection.enabled;
    if button::toggle(
        ui,
        "use-large",
        &Tip::new(
            "Use larger pictures",
            "Use your pack on the next level load",
        ),
        &mut enabled,
        false,
        None,
    ) && let Err(why) = app.upscale.enable(enabled)
    {
        app.error(why);
    }
    note("Built from your disc. Stays on this computer.");
    let busy = app.upscale.job().busy;
    if busy {
        crate::perf::keep_drawing("larger-pictures");
        {
            let job = app.upscale.job();
            let p = &job.progress;
            let total = job
                .report
                .as_ref()
                .map(|r| r.all.images + r.skipped + r.refused);
            let action = if job.phase == "checking" {
                "Checking"
            } else {
                "Building"
            };
            say(&format!("{action} · {} seen", p.visited));
            feedback::progress(
                ui,
                w,
                total.map(|n| (p.visited as f32 / n.max(1) as f32).min(1.)),
            );
            say(&format!(
                "{} made · {} kept · {} refused",
                p.written, p.reused, p.refused
            ));
            note(&p.map);
            note(&p.tag);
        }
        if Button::new(
            "stop-large",
            "Stop",
            "Keep finished pictures for the next build",
        )
        .show(ui)
        {
            let _ = app.upscale.cancel();
        }
        return;
    }

    let s = &mut app.upscale.settings;
    say("Size");
    if let Some(i) = tabs::switch(
        ui,
        "large-size",
        &[
            ("2x", "Twice as wide and high"),
            ("4x", "Four times as wide and high"),
        ],
        usize::from(s.scale == 4),
    ) {
        s.scale = [2, 4][i];
    }
    say("Colour detail");
    if let Some(i) = tabs::switch(
        ui,
        "large-method",
        &[
            ("Sharpen", "Use the processor, even offline"),
            ("Model", "Use Real-ESRGAN on your graphics card"),
        ],
        usize::from(s.network),
    ) {
        s.network = i == 1;
    }
    if s.network {
        note("Build fetches the 4.7 MiB model once. No pictures leave this computer.")
    }
    say("Pictures");
    for (kind, name, help) in [
        (
            Kind::Colour,
            "Colour",
            "Enlarge surface colour and keep separate alpha",
        ),
        (
            Kind::Cutout,
            "Cut-outs",
            "Keep clear edges on leaves, grilles and smoke",
        ),
        (Kind::Normal, "Bumps", "Keep the direction of each surface"),
        (Kind::Mask, "Masks", "Keep the channels of a mask separate"),
        (Kind::Hud, "HUD", "Enlarge sights and other HUD pictures"),
        (
            Kind::Font,
            "Font pictures",
            "Keep the game's own text pages separate",
        ),
        (Kind::Menu, "Menus", "Enlarge menu art and buttons"),
    ] {
        let mut on = s.kinds.contains(&kind);
        if button::check(ui, name, &Tip::new(name, help), &mut on, false, None) {
            if on {
                s.kinds.insert(kind);
            } else {
                s.kinds.remove(&kind);
            }
        }
    }
    let settings = s.clone();
    if Button::new(
        "check-large",
        "Check space and time",
        "Count pictures on your disc without building",
    )
    .width(w)
    .off(
        settings
            .kinds
            .is_empty()
            .then_some("Choose a kind of picture"),
    )
    .show(ui)
        && let Err(why) = app.start_upscale(settings.clone(), false)
    {
        app.error(why);
    }
    let ready = app.upscale.ready();
    {
        let job = app.upscale.job();
        if let Some(error) = &job.error {
            feedback::explain(ui, Level::Error, error, w);
        }
        if job.phase == "stopped" {
            say("Stopped. Check again to carry on.")
        }
        if let Some(r) = &job.report
            && job.settings.as_ref() == Some(&settings)
        {
            if job.phase == "done" {
                say(&format!(
                    "{} made · {} kept · {}",
                    r.written,
                    r.reused,
                    space(r.all.stored_bytes)
                ));
                note("Open a picture and choose Upscale to compare.");
            } else if job.phase == "estimated" {
                say(&format!(
                    "{} pictures · allow {}",
                    r.all.images,
                    space(r.additional_bytes)
                ));
                say(&format!(
                    "Roughly {} to {} min plus reading",
                    r.seconds[0].div_ceil(60),
                    r.seconds[1].div_ceil(60)
                ));
                if let Some((name, cost)) = r.maps.iter().max_by_key(|(_, c)| c.gpu_bytes) {
                    note(&format!(
                        "Largest level · {name}\n{} on the card, or {} unpacked",
                        space(cost.gpu_bytes),
                        space(cost.rgba_bytes)
                    ));
                }
            }
            if r.refused > 0 {
                say(&format!("{} refused", r.refused));
                if let Some(one) = r.examples.first() {
                    note(one)
                }
            }
        }
    }
    if ready
        && Button::new(
            "make-large",
            "Build pack",
            "Make the missing pictures and use this list",
        )
        .width(w)
        .tone(Tone::Primary)
        .show(ui)
        && let Err(why) = app.start_upscale(settings, true)
    {
        app.error(why);
    }
}
