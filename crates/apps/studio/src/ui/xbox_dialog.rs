//! File > Export. Both commands open the same level and select a target.
//! Choosing another target never starts a save. Only the Xbox writer needs
//! a prepared file and a checklist (docs/apps/studio/xbox-export.md).
use dear_imgui_rs::{StyleColor, StyleVar, TableColumnWidth, Ui};

use super::export_host;
use super::kit::bar;
use super::kit::card;
use super::kit::dialog::Body;
use super::kit::feedback::{self, Level};
use super::kit::row::{Rows, Table};
use super::kit::tokens::{self as t, size, space};
use super::kit::{form, tabs, tips, touch, words};
use super::map_list::MapListUi;
use super::states;
use crate::app::App;
use crate::app::xbox::Made;
use crate::theme;
use crate::viewport::Gpu;
use ::workspace::xbox::{Check, Fate, Gauge, Row, Unit};

pub(super) const POPUP: &str = "Export level###xbox-export";
const TARGETS: [&str; 2] = ["This game", "Original Xbox (2004)"];
const TIPS: [&str; 2] = ["Make a copy for this build of the game", "Check the file against the original Xbox limits"];

#[derive(Default)]
pub(super) struct ExportUi {
    folded: [bool; 4],
    pub(super) refused: bool,
    pub(super) failed: Option<String>,
}

fn level(fate: Fate) -> Level {
    match fate {
        Fate::Stops => Level::Error,
        Fate::LeftOut => Level::Warning,
        Fate::Turned | Fate::Kept => Level::Info,
    }
}

fn stopped(check: &Check) -> Option<&'static str> {
    (!check.fits()).then_some("Fix the listed issues first")
}

/// Keep the verdict and the filename on one line. The file can lose
/// its middle on a narrow window, but its extension stays visible.
fn verdict(ui: &Ui, status: Level, message: &str, file: &str, width: f32) {
    let gap = space::edge();
    let text = {
        let _bold = words::push_bold(ui);
        size::ICON + space::icon() + ui.calc_text_size(message)[0].ceil()
    };
    let room = width - text - gap;
    if room < ui.calc_text_size("level_xbox.map")[0] {
        {
            let _bold = words::push_bold(ui);
            feedback::explain(ui, status, message, width);
        }
        words::muted(ui, words::fit_middle(ui, file, width));
    } else {
        let name = words::fit_middle(ui, file, room);
        let right = ui.calc_text_size(&name)[0].ceil();
        let left = width - right - gap;
        bar::action_group(ui, |row| {
            row.item(left, |ui| {
                let _bold = words::push_bold(ui);
                feedback::message(ui, status, message, left);
            });
            row.item(right, |ui| {
                ui.align_text_to_frame_padding();
                words::muted(ui, name);
            });
        });
    }
    tips::says(ui, file);
}

// Subtract bytes before rounding. Rounding each endpoint can hide an overrun.
fn excess(g: &Gauge) -> String {
    let n = g.used.saturating_sub(g.most);
    match g.unit {
        Unit::Count => n.to_string(),
        Unit::Bytes if n == 1 => "1 byte".into(),
        Unit::Bytes if n < 1 << 20 => format!("{} bytes", words::thousands(n as usize)),
        Unit::Bytes => {
            let tenths = (u128::from(n) * 10).div_ceil(1 << 20);
            format!("{}.{} MB", tenths / 10, tenths % 10)
        }
    }
}

fn gauges(ui: &Ui, check: &Check, width: f32) {
    let available: Vec<_> = check.gauges.iter().filter(|g| g.unit == Unit::Bytes).take(2).collect();
    if available.is_empty() {
        return;
    }
    let label = available.iter().map(|g| ui.calc_text_size(&*g.what)[0]).fold(0.0, f32::max).ceil();
    let value = available.iter().map(|g| ui.calc_text_size(g.told())[0]).fold(0.0, f32::max).ceil();
    let needed = label + value + space::edge() + 2.0 * space::icon()
        + 2.0 * t::density::space().cell_padding[0];
    let columns = if width < needed * available.len() as f32 { 1 } else { available.len() };
    let Some(table) = Table::plain(ui, "xbox-room", columns, [width, 0.0]) else { return };
    for i in 0..columns {
        table.column(format!("Limit {i}"), Some(TableColumnWidth::stretch(1.0)));
    }
    for (i, gauge) in available.into_iter().enumerate() {
        if i % columns == 0 {
            table.row(size::field());
        }
        table.cell(i % columns);
        let name_w = ui.calc_text_size(&*gauge.what)[0].ceil();
        let bar_w = (ui.content_region_avail()[0] - label - space::edge()).max(1.0);
        let fraction = gauge.used as f32 / gauge.most.max(1) as f32;
        let colour = if gauge.over() { t::DIALOG_DANGER } else { t::VALUE };
        bar::action_group(ui, |row| {
            row.item(name_w, |ui| {
                ui.align_text_to_frame_padding();
                words::body(ui, &*gauge.what);
            });
            row.item(bar_w, |ui| {
                feedback::progress_labelled(ui, [bar_w, size::field()], Some(fraction), colour, &gauge.told());
                tips::says(ui, format!("{} of {} bytes", gauge.used, gauge.most));
            });
        });
    }
}

fn finding<'a>(row: &'a Row, over: Option<&'a Gauge>) -> (&'a str, String) {
    if let Some(gauge) = over {
        let (name, advice) = match (gauge.unit, gauge.what.as_ref()) {
            (Unit::Bytes, "File") => ("File size", "Use smaller pictures or fewer models and sounds.".to_owned()),
            (Unit::Bytes, name) => (name, sentence(&row.why)),
            _ => (row.what.as_str(), sentence(&row.why)),
        };
        return (name, format!("Remove at least {}. {advice}", excess(gauge)));
    }
    (&row.what, sentence(&row.why))
}

fn checklist_note(ui: &Ui, of_disc: bool, file: &str, width: f32) {
    let note = format!("The checklist goes beside the map as {file}.txt.");
    ui.group(|| touch::tight(ui, || {
        if of_disc {
            feedback::explain(ui, Level::Info, "This level uses geometry from your disc. Keep it on your own Xbox.", width);
            let lead = size::ICON + space::icon();
            ui.indent_by(lead);
            words::paragraph(ui, &note, t::DIM, (width - lead).max(1.0));
            ui.unindent_by(lead);
        } else {
            words::paragraph(ui, &note, t::DIM, width);
        }
        tips::says(ui, "A successful file check cannot confirm play on hardware.");
    }));
}

impl ExportUi {
    pub(super) fn checklist(&mut self, ui: &Ui, made: &Made, file: &str, width: f32) -> Option<&'static str> {
        let check = &made.check;
        let off = stopped(check);
        let (status, words) = if check.gauges.iter().any(|g| g.unit == Unit::Bytes && g.over()) {
            (Level::Error, "Too large for the original Xbox")
        } else if off.is_some() {
            (Level::Error, "The level needs changes")
        } else {
            (Level::Done, "Fits on the original Xbox")
        };
        verdict(ui, status, words, file, width);
        ui.group(|| gauges(ui, check, width));
        ui.group(|| Rows::default().within(ui, || {
            let _surface = theme::Around::default().colour(StyleColor::TableRowBg, t::PANE)
                .colour(StyleColor::TableRowBgAlt, t::PANE);
            for (i, fate) in Fate::ALL.into_iter().enumerate() {
                let count = check.of(fate).count();
                if count == 0 {
                    continue;
                }
                let mut open = !self.folded[i];
                let id = format!("xbox-{}", fate.word());
                form::band(ui, &id, fate.label(), &count.to_string(), &mut open);
                self.folded[i] = !open;
                if !open {
                    continue;
                }
                let Some(table) = Table::data(ui, &format!("{id}-rows"), 2, [width, 0.0]) else { continue };
                table.column("What", Some(TableColumnWidth::fixed(form::PAGE_FIELD.min(width / 2.0))));
                table.column("Why", Some(TableColumnWidth::stretch(1.0)));
                for row in check.of(fate) {
                    let over = check.gauges.iter().find(|g| {
                        fate == Fate::Stops && g.over() && g.place == row.place && row.what == format!("{}: {}", g.what, g.told())
                    });
                    let (name, advice) = finding(row, over);
                    table.row(size::row() + 2.0 * space::GROUP);
                    table.cell(0);
                    feedback::explain(ui, level(fate), name, ui.content_region_avail()[0]);
                    table.cell(1);
                    words::paragraph(ui, &advice, t::LABEL, ui.content_region_avail()[0]);
                }
            }
        }));
        checklist_note(ui, made.of_disc, file, width);
        off
    }

    /// The switch is always reachable, including during preparation and after a refusal.
    fn target(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, width: f32) {
        let this = app.xbox.this_game;
        let (map, art, caption) = export_host::level(app);
        let [image_w, image_h] = [104.0, 60.0];
        let controls = tabs::segmented_width(ui, &TARGETS.map(str::to_owned));
        let off = [(!app.session.is_open()).then_some("Open a level first"), app.xbox_export_off()];
        let change = bar::action_group(ui, |row| {
            if width >= image_w + space::edge() + controls
                && let Some(pic) = &art
                && let Some(tex) = pictures.picture(gpu, "export-level", pic)
            {
                row.item(image_w, |ui| {
                    let min = ui.cursor_screen_pos();
                    let max = [min[0] + image_w, min[1] + image_h];
                    touch::still(ui, "##export-picture", [image_w, image_h], || {
                        card::cover(ui, (tex, [pic.width, pic.height]), min, max, [0.5; 2]);
                    });
                    touch::line(&theme::paint(), min, max, t::LINE);
                });
            }
            row.item(controls, |ui| ui.group(|| {
                let _spacing = ui.push_style_var(StyleVar::ItemSpacing([space::edge(), space::GROUP]));
                let room = ui.content_region_avail()[0];
                {
                    let _title = words::push_bold(ui);
                    words::body(ui, words::fit_middle(ui, &app.name_of_map(map), room));
                }
                words::muted(ui, words::fit_middle(ui, &caption, room));
                tips::says(ui, &caption);
                tabs::segmented_all(ui, &TARGETS, &TIPS, &off, "export-target", usize::from(!this))
            }))
        });
        if change.is_some_and(|n| n != usize::from(!this)) {
            *self = Self::default();
            if this { app.ask_xbox_export() } else { app.ask_game_export() }
        }
    }

    pub(super) fn body(&mut self, ui: &Ui, d: &Body<'_>, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) -> Option<String> {
        self.target(ui, app, gpu, pictures, d.width());
        let width = d.width();
        if let Some(why) = &self.failed {
            states::failed(ui, "The map could not be saved", why);
        }
        if app.xbox.this_game {
            let (file, off) = export_host::game_copy(app);
            verdict(ui, Level::Info, "Copy of the open level for this game", &file, width);
            return off;
        }
        let file = app.xbox_save_name();
        self.xbox_rows(ui, d, app, &file).map(str::to_owned)
    }
}

fn sentence(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else { return String::new() };
    let mut text = format!("{}{}", first.to_uppercase(), chars.as_str());
    if !text.ends_with(['.', '!', '?']) {
        text.push('.');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::workspace::xbox::Place;

    #[test]
    fn show_the_excess_even_when_the_rounded_totals_match() {
        let most = (80 << 20) + 1;
        let mut gauge = Gauge { what: "File".into(), used: most + 1, most, unit: Unit::Bytes, place: Place::Map };
        let row = Row { fate: Fate::Stops, what: gauge.what.to_string(), why: String::new(), place: Place::Map };
        assert_eq!(finding(&row, Some(&gauge)), ("File size", "Remove at least 1 byte. Use smaller pictures or fewer models and sounds.".to_owned()));
        gauge.used = most + 2_500_000;
        assert_eq!(excess(&gauge), "2.4 MB");
        gauge.unit = Unit::Count;
        assert_eq!(excess(&gauge), "2500000");
    }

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
