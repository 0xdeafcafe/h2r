//! The optional Map Review lives above both level readiness and run results.
use crate::app::App;
use crate::theme;
use crate::ui::controls;
use dear_imgui_rs::Ui;

#[derive(Default, Copy, Clone, PartialEq, Eq, Debug)]
pub(super) enum Filter {
    #[default]
    All,
    Starts,
    Bsp,
    Lighting,
    Navigation,
}

impl Filter {
    fn category(kind: &str) -> Self {
        match kind {
            "lighting" | "dark" => Self::Lighting,
            "off_mesh" | "unreachable" | "island" | "one_way" | "in_sight" => Self::Navigation,
            k if k.contains("collision") || k.contains("geometry") => Self::Bsp,
            _ => Self::Starts,
        }
    }

    fn matches(self, kind: &str) -> bool {
        self == Self::All || self == Self::category(kind)
    }

    fn tabs(&mut self, ui: &Ui, report: &crate::app::map_review::Report) {
        let count = |f: Filter| report.findings.iter().filter(|row| f.matches(row.kind)).count();
        if count(*self) == 0 {
            *self = Self::All;
        }
        let choices = [
            (Self::Starts, "Starts"),
            (Self::Bsp, "BSP"),
            (Self::Lighting, "Light"),
            (Self::Navigation, "Nav"),
        ];
        if choices.iter().filter(|(f, _)| count(*f) > 0).count() < 2 {
            *self = Self::All;
            return;
        }
        for (f, label) in std::iter::once((Self::All, "All")).chain(choices) {
            let n = count(f);
            if n == 0 {
                continue;
            }
            let title = format!("{label} {n}");
            if f != Self::All {
                controls::same_line_if_fits(ui, &title);
            }
            if controls::tab(ui, &title, label, f == *self) {
                *self = f;
            }
        }
    }
}

pub(super) fn draw(ui: &Ui, app: &mut App, filter: &mut Filter) -> bool {
    let closed = !app.map_review.open;
    let title = if closed { "Map Review" } else { "Back to Playtest" };
    controls::same_line_if_fits(ui, title);
    let off = (!app.session.is_open()).then_some("Open a level to review it");
    if controls::action_off(ui, title, "playtest-review", off) {
        app.map_review.open = closed;
        *filter = Filter::All;
        if closed
            && !app.map_review.running()
            && (app.review_stale() || app.map_review.report.is_none())
            && let Err(why) = app.review_map()
        {
            app.error(why);
        }
    }
    if !app.map_review.open || off.is_some() {
        return false;
    }
    if let Err(why) = app.poll_map_review(false) {
        app.error(why);
    }
    let busy = app.map_review.running();
    controls::same_line_if_fits(ui, "Check again");
    if controls::action_off(
        ui,
        "Check again",
        "review-rerun",
        busy.then_some("Review in progress"),
    ) && let Err(why) = app.review_map()
    {
        app.error(why);
    }
    ui.separator();
    let mut go = None;
    theme::panel_body(ui, "##map-review-results", || {
        theme::group_header(
            ui,
            &format!("Map Review · {}", app.session.map_name().unwrap_or_default()),
        );
        if app.review_stale() {
            controls::note(
                ui,
                "The map changed. Check again for current locations.",
                Some(theme::WARN),
            );
            return;
        }
        let Some(report) = &app.map_review.report else {
            ui.text_wrapped(if app.map_review.running() {
                "Checking starts, navigation, BSP surfaces and lightmaps…"
            } else {
                "No report available. Choose Check again."
            });
            return;
        };
        let (errors, warnings) = report.counts();
        ui.text_wrapped(format!(
            "{errors} errors  ·  {warnings} warnings  ·  {} starts",
            report.starts
        ));
        controls::note(
            ui,
            "Current starts · Loaded BSP · Lightmap samples exclude dynamic lighting and exposure.",
            Some(theme::DIM),
        );
        filter.tabs(ui, report);
        if !report.skipped.is_empty() {
            theme::group_header(ui, "Not checked");
            for why in &report.skipped {
                ui.text_wrapped(why);
            }
        }
        for (severity, title, colour) in [
            ("error", "Errors", theme::ERROR),
            ("warning", "Warnings", theme::WARN),
        ] {
            let mut heading = false;
            for (index, f) in report
                .findings
                .iter()
                .enumerate()
                .filter(|(_, f)| f.severity == severity && filter.matches(f.kind))
            {
                if !heading {
                    ui.text_colored(colour, title);
                    heading = true;
                }
                let _row = ui.push_id(index.to_string());
                if f.at.is_some() {
                    if controls::action(
                        ui,
                        if app.map_review.selected == Some(index) {
                            "Here"
                        } else {
                            "Go to"
                        },
                        "review-go",
                    ) {
                        go = Some(index);
                    }
                    controls::same_line_if_fits(ui, "Starting location");
                }
                ui.text_wrapped(&f.message);
                ui.separator();
            }
        }
    });
    if let Some(index) = go
        && let Err(why) = app.review_go(index)
    {
        app.error(why);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::Filter;

    #[test]
    fn filters_keep_the_reports_original_indices() {
        let rows = [
            "low_headroom",
            "dark",
            "broken_collision",
            "lighting",
            "unreachable",
        ];
        let indices = |filter: Filter| {
            rows.iter()
                .enumerate()
                .filter_map(|(i, k)| filter.matches(k).then_some(i))
                .collect::<Vec<_>>()
        };
        assert_eq!(indices(Filter::All), [0, 1, 2, 3, 4]);
        assert_eq!(indices(Filter::Starts), [0]);
        assert_eq!(indices(Filter::Lighting), [1, 3]);
        assert_eq!(indices(Filter::Bsp), [2]);
        assert_eq!(indices(Filter::Navigation), [4]);
    }
}
