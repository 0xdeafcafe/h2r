//! The map's Dynamic exposure envelope, in stops.
use dear_imgui_rs::Ui;
use sky_light::exposure::{ExposureDoc, RATE_MAX, RATE_MIN, STOPS_MAX, TARGET_MAX, TARGET_MIN};

use crate::app::App;
use crate::app::environment as env;
use crate::theme::{self, ValueBar};
use crate::ui::controls;

pub(super) fn draw(ui: &Ui, app: &mut App) {
    if env::ensure(app).is_err() {
        return;
    }
    theme::group_header(ui, "Adaptive exposure");
    ui.text_wrapped(
        "Dynamic adjusts brightness within these limits. Retail keeps the original lighting.",
    );
    let current = app.pairing.environment.draft.exposure;
    let mut next = current;
    let width = ui.content_region_avail()[0].clamp(100.0, 420.0);
    let mut bar = |id: &str,
                   label: &'static str,
                   v: &mut f32,
                   lo: f32,
                   hi: f32,
                   decimals,
                   unit: &'static str| {
        if lo >= hi {
            ui.text_disabled(format!("{label}   {lo:.2}{unit}"));
        } else if controls::value_bar(
            ui,
            id,
            v,
            width,
            ValueBar {
                label,
                lo,
                hi,
                decimals,
                unit,
            },
        ) {
            *v = v.clamp(lo, hi);
        }
    };
    bar(
        "exp-target",
        "Target",
        &mut next.target,
        TARGET_MIN,
        TARGET_MAX,
        2,
        " log₂",
    );
    bar(
        "exp-night-lo",
        "Night min",
        &mut next.night_min,
        -STOPS_MAX,
        next.day_min,
        2,
        " stops",
    );
    bar(
        "exp-day-lo",
        "Day min",
        &mut next.day_min,
        next.night_min,
        next.day_max,
        2,
        " stops",
    );
    bar(
        "exp-day-hi",
        "Day max",
        &mut next.day_max,
        next.day_min,
        next.night_max,
        2,
        " stops",
    );
    bar(
        "exp-night-hi",
        "Night max",
        &mut next.night_max,
        next.day_max,
        STOPS_MAX,
        2,
        " stops",
    );
    bar(
        "exp-rate",
        "Adaptation",
        &mut next.rate,
        RATE_MIN,
        RATE_MAX,
        3,
        " / tick",
    );
    ui.set_item_tooltip("Fraction of the remaining adjustment per tick at 30 Hz");
    if controls::action(ui, "Reset exposure", "exp-reset") {
        next = ExposureDoc::default();
    }
    if next != current {
        if let Err(why) = next.check() {
            app.pairing.environment.said = Some(why);
            return;
        }
        crate::app::environment_undo::note_draft(app);
        app.pairing.environment.draft.exposure = next;
    }
}
