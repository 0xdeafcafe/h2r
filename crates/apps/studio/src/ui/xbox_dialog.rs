//! File > Export > Original Xbox (docs/apps/studio/xbox-export.md): what the
//! file will have of the level and what it will not, a line for each, before
//! a person says where it goes. What stops it names what to change
//! (`app::xbox`). In the browser it says first what the work takes, and
//! begins when it is told to (`app/browser/xbox.rs`).
use dear_imgui_rs::Ui;

#[cfg(feature = "native")]
use super::file_dialog;
use super::kit::button::Button;
use super::kit::dialog::{Body, Dialog, Foot};
use super::kit::feedback::{self, Level};
use super::kit::words;
#[cfg(feature = "native")]
use super::problems::ProblemsUi;
use super::states;
use crate::app::App;
#[cfg(feature = "native")]
use crate::app::frame::Drawer;
#[cfg(feature = "native")]
use crate::app::xbox::AREA;
use crate::app::xbox::{Made, State};
use crate::ui::kit::bar;
use crate::ui::kit::tokens as t;
use ::workspace::xbox::{Check, Fate};

const POPUP: &str = "Export for the original Xbox (2004)###xbox-export";

fn level(fate: Fate) -> Level {
    match fate {
        Fate::Stops => Level::Error,
        Fate::LeftOut => Level::Warning,
        Fate::Turned | Fate::Kept => Level::Info,
    }
}

/// Why no file is written of what was checked.
fn stopped(check: &Check) -> Option<&'static str> {
    (!check.fits()).then_some("Change what is listed first, then export it again")
}

/// Draws the window while `app.xbox.asks`.
#[cfg(not(feature = "native"))]
pub(super) fn modal(ui: &Ui, app: &mut App) {
    if !app.xbox.asks {
        return;
    }
    let mut shown = true;
    let working = matches!(app.xbox_state(), State::Step(..));
    let mut stop = false;
    let level = app.xbox.level().or_else(|| app.session.map_name()).unwrap_or("the open level");
    let lead = format!("Export *{level}* for the original Xbox.");
    Dialog::new(POPUP).lead(&lead).show(ui, &mut shown, |d| {
        let offered = matches!(app.xbox_state(), State::Offered(_));
        let off = d.body_named("##xbox-rows", || body(ui, d, app));
        if working {
            let picked = d.background(Some(Button::new("xbox-export-cancel", "Stop", "Stops making the Xbox file")));
            stop = picked == Some(Foot::Other);
            return picked.is_some();
        }
        let does = if offered { "Make the file" } else { "Save to downloads" };
        match d.action("xbox-export", does, false, off) {
            Some(true) if offered => {
                app.begin_xbox();
                false
            }
            Some(true) => {
                app.save_xbox();
                true
            }
            picked => picked.is_some(),
        }
    });
    if !shown {
        if working && !stop {
            app.xbox.asks = false;
        } else {
            app.leave_xbox_export();
        }
    }
}

/// Draws the window while `app.xbox.asks`.
#[cfg(feature = "native")]
pub(super) fn modal(ui: &Ui, app: &mut App, problems: &mut ProblemsUi) {
    if !app.xbox.asks {
        return;
    }
    let mut shown = true;
    let working = matches!(app.xbox_state(), State::Working);
    Dialog::new(POPUP).title("Export level").show(ui, &mut shown, |d| {
        let destinations = [
            ("This game", "Export the full level for this game"),
            ("Original Xbox (2004)", "Check what the original console can use before exporting"),
        ];
        let mut target = d.cursor(destinations.len(), 1);
        let off = d.body_named("##xbox-rows", || {
            let map = app.session.map_name().unwrap_or("Open level");
            let name = match app.level_package().filter(|_| target == 1) {
                Some(package) => format!("{map} · {}", package.name),
                None => map.to_owned(),
            };
            d.form("Level", |w| words::paragraph(ui, &name, t::TEXT, w));
            d.form("Export for", |_| {
                if let Some(to) = super::kit::tabs::switch(ui, "export-target", &destinations, target) {
                    target = to;
                    d.select(to);
                }
            });
            if target == 0 {
                d.form("File", |w| words::paragraph(ui, &app.suggested_save_name(), t::LABEL, w));
                let why = app.open_map_stays(::content::disc_mark::Way::Export);
                if let Some(reason) = why.as_deref() {
                    d.error(reason);
                }
                return why;
            }
            d.form("File", |w| words::paragraph(ui, &app.xbox_save_name(), t::LABEL, w));
            body(ui, d, app).map(str::to_owned)
        });
        if target == 0 {
            return match d.action("xbox-export", "Choose where to save…", false, off.as_deref()) {
                Some(true) => {
                    app.ask_export();
                    true
                }
                picked => picked.is_some(),
            };
        }
        if working {
            return d.background(None).is_some();
        }
        let problems_button = Button::new("xbox-problems", "Show in Problems", "Lists the checks in Problems and watches for changes");
        match d.actions("xbox-export", "Choose where to save…", false, off.as_deref(), Some(problems_button)) {
            Some(Foot::Does) => save(app),
            Some(Foot::Other) => {
                app.watch_xbox(true);
                app.frame.drawer = Some(Drawer::Problems);
                problems.only(AREA, "");
                true
            }
            picked => picked.is_some(),
        }
    });
    if !shown {
        if working {
            app.xbox.asks = false;
        } else {
            app.leave_xbox_export();
        }
    }
}

/// Asks where the file goes and writes it. Whether it was written.
#[cfg(feature = "native")]
fn save(app: &mut App) -> bool {
    let dialog = file_dialog::FileDialog::new()
        .set_title("Export for the original Xbox")
        .add_filter("Map", &["map"]);
    let Some(path) = dialog.set_file_name(app.xbox_save_name()).save_file() else {
        return false;
    };
    match app.write_xbox(&path) {
        Ok(_) => true,
        Err(why) => {
            app.error(why);
            false
        }
    }
}

/// What the file is. Why it can't be written yet, if it can't.
fn body(ui: &Ui, d: &Body<'_>, app: &App) -> Option<&'static str> {
    let width = d.width();
    match app.xbox_state() {
        #[cfg(not(feature = "native"))]
        State::Offered(says) => {
            words::paragraph(ui, &says, t::LABEL, width);
            let waits = app.xbox_waits();
            if let Some(why) = waits {
                feedback::explain(ui, Level::Warning, why, width);
            }
            waits
        }
        #[cfg(not(feature = "native"))]
        State::Step(doing, share) => {
            words::body(ui, doing);
            d.working(Some(share), app.xbox.elapsed(), "Open Export again to save the file.");
            Some("The level is being made")
        }
        #[cfg(feature = "native")]
        State::Working => {
            words::body(ui, "Making the level for the original Xbox");
            d.working(None, app.xbox.elapsed(), "Open Export again to save the file.");
            // Its width as it will be, so the window does not jump.
            ui.dummy([width, 0.0]);
            Some("The level is being made")
        }
        State::Failed(why) => {
            states::failed(ui, "The level was not made", why);
            ui.dummy([width, 0.0]);
            Some("The level was not made")
        }
        State::Done(made) => told(ui, made, width),
    }
}

/// What came of it: the room it takes, and a line for each thing that is not
/// there as it is here. Why no file is written of it, if none is.
fn told(ui: &Ui, made: &Made, width: f32) -> Option<&'static str> {
    let (tone, verdict) = if made.check.fits() {
        (Level::Done, "Fits on the original Xbox")
    } else if made.check.gauges.iter().take(2).any(|g| g.over()) {
        (Level::Error, "Too large for the original Xbox")
    } else {
        (Level::Error, "Changes needed for the original Xbox")
    };
    feedback::explain(ui, tone, verdict, width);
    // The first two gauges are the file and tag memory. The rest are
    // placement counts, which have their own rows in Problems.
    let gap = t::space::edge();
    let half = ((width - gap) * 0.5).floor();
    let w = if half >= ui.calc_text_size("Tag memory  100.0 of 100.0 MB")[0] { half } else { width };
    bar::action_group_spaced(ui, gap, |row| {
        for g in made.check.gauges.iter().take(2) {
            let text = format!("{}   {}", g.what, g.told());
            let fill = if g.over() { t::DANGER_LINE } else { t::VALUE };
            let share = g.used as f32 / g.most.max(1) as f32;
            row.item(w, |ui| {
                feedback::progress_labelled(ui, [w, t::size::field()], Some(share), fill, &text);
                super::kit::tips::last(ui, &super::kit::tips::Tip::new(&g.what, &g.told()));
            });
        }
    });
    for fate in Fate::ALL {
        let count = made.check.of(fate).count();
        if count == 0 {
            continue;
        }
        words::group_header(ui, &format!("{}  {count}", fate.label()));
        for row in made.check.of(fate) {
            feedback::explain(ui, level(fate), &row.told(), width);
        }
    }
    if made.of_disc {
        let says = "This level uses geometry from your disc. Keep it on your own Xbox. The checklist goes beside the map.";
        feedback::explain(ui, Level::Info, says, width);
    }
    stopped(&made.check)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::workspace::xbox::{Place, Row};

    #[test]
    fn a_file_with_something_to_change_is_not_offered() {
        let row = |fate| Row {
            fate,
            what: "x".into(),
            why: "y".into(),
            place: Place::Map,
        };
        let of = |fates: &[Fate]| Check {
            rows: fates.iter().map(|f| row(*f)).collect(),
            gauges: Vec::new(),
        };
        assert_eq!(stopped(&of(&[Fate::LeftOut, Fate::Turned, Fate::Kept])), None);
        assert!(stopped(&of(&[Fate::Stops, Fate::Kept])).is_some());
        assert_eq!(Fate::ALL.map(level).map(|l| l == Level::Error), [true, false, false, false]);
    }
}
