//! The map's Dynamic exposure envelope, in stops.
use dear_imgui_rs::Ui;
use sky_light::exposure::{ExposureDoc, RATE_MAX, RATE_MIN, STOPS_MAX, TARGET_MAX, TARGET_MIN};

use crate::app::App;
use crate::app::environment as env;
use crate::theme::{self, ValueBar};
use crate::ui::controls;

/// The widest a value bar grows (design-standards.md, "Visual tools").
const BAR_MAX: f32 = 220.0;
/// Each value's label and unit, in the order drawn.
const FIELDS: [(&str, &str); 6] = [
    ("Target", "log2"),
    ("Night min", "stops"),
    ("Day min", "stops"),
    ("Day max", "stops"),
    ("Night max", "stops"),
    ("Adaptation", "/ tick"),
];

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
    let column = controls::field_column(ui, &FIELDS);
    let bar = |id: &str, field: usize, v: &mut f32, lo: f32, hi: f32, decimals| {
        let (label, unit) = FIELDS[field];
        controls::field_row(ui, label, unit, column, |width| {
            if lo >= hi {
                ui.align_text_to_frame_padding();
                ui.text_disabled(format!("{lo:.2}"));
                return;
            }
            // The row shows the label and unit, so the bar holds the number.
            let number = ValueBar {
                label: "",
                lo,
                hi,
                decimals,
                unit: "",
            };
            if controls::value_bar(ui, id, v, width.min(BAR_MAX), number) {
                *v = v.clamp(lo, hi);
            }
            // The probe still names the bar by its label.
            #[cfg(feature = "native")]
            crate::probe::label_last_item(&format!("{label}##{id}"));
        });
    };
    bar("exp-target", 0, &mut next.target, TARGET_MIN, TARGET_MAX, 2);
    bar(
        "exp-night-lo",
        1,
        &mut next.night_min,
        -STOPS_MAX,
        next.day_min,
        2,
    );
    bar(
        "exp-day-lo",
        2,
        &mut next.day_min,
        next.night_min,
        next.day_max,
        2,
    );
    bar(
        "exp-day-hi",
        3,
        &mut next.day_max,
        next.day_min,
        next.night_max,
        2,
    );
    bar(
        "exp-night-hi",
        4,
        &mut next.night_max,
        next.day_max,
        STOPS_MAX,
        2,
    );
    bar("exp-rate", 5, &mut next.rate, RATE_MIN, RATE_MAX, 3);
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
