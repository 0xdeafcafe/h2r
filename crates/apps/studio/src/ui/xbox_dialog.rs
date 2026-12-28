//! File > Export. Both commands open the same level and select a target.
//! Choosing another target never starts a save. Only the Xbox writer needs
//! a prepared file and a checklist (docs/apps/studio/xbox-export.md).
use dear_imgui_rs::{TableColumnWidth, Ui};

use super::export_host;
use super::kit::card;
use super::kit::dialog::Body;
use super::kit::feedback::{self, Level};
use super::kit::layout::{self, Area, Dock, Edge, Len, Pad, Stick};
use super::kit::row::Table;
use super::kit::tokens::{self as t, density, size, space};
use super::kit::{form, tabs, tips, words};
use super::map_list::MapListUi;
use super::states;
use crate::app::App;
use crate::app::xbox::Made;
use crate::viewport::Gpu;
use ::workspace::xbox::{Check, Fate, Gauge, Unit};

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
    let text = size::ICON + space::icon() + ui.calc_text_size(message)[0].ceil();
    let row = [width, size::row()];
    let parts = Area::here(ui, row).columns(&[Len::Is(text), Len::REST], gap);
    let room = parts[1].width();
    if room < ui.calc_text_size("level_xbox.map")[0] {
        layout::column_wide(ui, width, |column| {
            column.put(|width| feedback::explain(ui, status, message, width));
            column.put(|width| {
                words::muted(ui, words::fit_middle(ui, file, width));
                tips::says(ui, file);
            });
        });
    } else {
        let name = words::fit_middle(ui, file, room);
        let right = ui.calc_text_size(&name)[0].ceil();
        layout::across(ui, row, &[Len::REST, Len::Is(right)], gap, |n, cell| {
            if n == 0 {
                feedback::message(ui, status, message, cell.width());
            } else {
                cell.stick(Stick::Left, [cell.width(), ui.text_line_height()]).draw(ui, |_| {
                    words::muted(ui, &name);
                    tips::says(ui, file);
                });
            }
        });
    }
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
    let [beside, over] = density::space().cell_padding;
    let needed = label + ui.calc_text_size("100.0 of 100.0 MB")[0] + beside * 4.0;
    let row = size::row();
    let tall = row + 2.0 * over;
    layout::tiles(ui, width, [needed, tall], 0.0, available.len(), |n, tile| {
        let gauge = available[n];
        tile.pad(Pad::sides(beside, over)).draw(ui, |area| {
            layout::across(ui, area.size(), &[Len::Is(label), Len::REST], 2.0 * beside, |n, cell| {
                if n == 0 {
                    cell.stick(Stick::Left, [cell.width(), ui.text_line_height()]).draw(ui, |line| {
                        words::muted(ui, words::fit(ui, &gauge.what, line.width()));
                    });
                } else {
                    let fraction = gauge.used as f32 / gauge.most.max(1) as f32;
                    let colour = if gauge.over() { t::DIALOG_DANGER } else { t::VALUE };
                    feedback::progress_labelled(ui, cell.size(), Some(fraction), colour, &gauge.told());
                    tips::says(ui, format!("{} of {} bytes", gauge.used, gauge.most));
                }
            });
        });
    });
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
        gauges(ui, check, width);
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
            let Some(table) = Table::plain(ui, format!("{id}-rows"), 2, [width, 0.0]) else { continue };
            table.column("What", Some(TableColumnWidth::stretch(1.0)));
            table.column("Why", Some(TableColumnWidth::stretch(2.4)));
            for row in check.of(fate) {
                let over = check.gauges.iter().find(|g| {
                    fate == Fate::Stops && g.over() && g.place == row.place && row.what == format!("{}: {}", g.what, g.told())
                });
                table.row(size::row());
                table.cell(0);
                let name = over.filter(|g| g.unit == Unit::Bytes).map_or(row.what.as_str(), |g| g.what.as_ref());
                feedback::explain(ui, level(fate), name, ui.content_region_avail()[0]);
                table.cell(1);
                let why = match over {
                    Some(g) => format!("Remove at least {}. {}", excess(g), sentence(&row.why)),
                    None => sentence(&row.why),
                };
                words::paragraph(ui, &why, t::LABEL, ui.content_region_avail()[0]);
            }
        }
        if made.of_disc {
            feedback::explain(ui, Level::Info, "This level uses geometry from your disc. Keep it on your own Xbox.", width);
        }
        words::paragraph(ui, &format!("The checklist goes beside the map as {file}.txt. This file check cannot confirm play on a console."), t::DIM, width);
        off
    }

    /// The switch is always reachable, including during preparation and after a refusal.
    fn target(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, width: f32) {
        let this = app.xbox.this_game;
        let (map, art, caption) = export_host::level(app);
        let line = size::dialog_row();
        let height = line * 3.0;
        let image_w = (height * 16.0 / 9.0).round();
        let controls = tabs::segmented_width(ui, &TARGETS.map(str::to_owned));
        let change = layout::column_wide(ui, width, |column| {
            let change = column.band(height, |area| {
                let mut header = Dock::new(ui, area);
                if area.width() >= image_w + space::edge() + controls
                    && let Some(pic) = art
                    && let Some(tex) = pictures.picture(gpu, "export-level", &pic)
                {
                    header.gap(space::edge());
                    let image = header.cut(Edge::Left, Len::Is(image_w));
                    let (a, b) = image.corners();
                    card::cover(ui, (tex, [pic.width, pic.height]), a, b, [0.5; 2]);
                }
                let off = [(!app.session.is_open()).then_some("Open a level first"), app.xbox_export_off()];
                header.fill(|area| target_switch(ui, area, &app.name_of_map(map), &caption, &off, usize::from(!this))).flatten()
            }).flatten();
            column.space(space::edge());
            change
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

fn target_switch(ui: &Ui, area: Area, name: &str, caption: &str, off: &[Option<&str>], selected: usize) -> Option<usize> {
    let mut details = Dock::new(ui, area);
    let switch = details.cut(Edge::Bottom, Len::Is(size::TOOL));
    details.top(size::dialog_row(), |title| {
        let _title = words::push_bold(ui);
        words::body(ui, words::fit_middle(ui, name, title.width()));
    });
    details.fill(|place| {
        words::muted(ui, words::fit_middle(ui, caption, place.width()));
        tips::says(ui, caption);
    });
    switch.draw(ui, |_| tabs::segmented_all(ui, &TARGETS, &TIPS, off, "export-target", selected)).flatten()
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
    use ::workspace::xbox::{Place, Row};

    #[test]
    fn show_the_excess_even_when_the_rounded_totals_match() {
        let most = (80 << 20) + 1;
        let mut gauge = Gauge { what: "File".into(), used: most + 1, most, unit: Unit::Bytes, place: Place::Map };
        assert_eq!(excess(&gauge), "1 byte");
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
