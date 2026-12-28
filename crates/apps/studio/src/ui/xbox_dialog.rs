//! File > Export. Both commands open the same level and select a target.
//! Choosing another target never starts a save. Only the Xbox writer needs
//! a prepared file and a checklist (docs/apps/studio/xbox-export.md).
use dear_imgui_rs::{TableColumnWidth, Ui};

use super::export_host;
use super::kit::card::picture;
use super::kit::dialog::Body;
use super::kit::feedback::{self, Level};
use super::kit::row::Table;
use super::kit::tokens::{self as t, size, space};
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
    (!check.fits()).then_some("Change what is listed first, then export it again")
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
    let columns = if width < 2.0 * (ui.calc_text_size("Tag memory   100.0 of 100.0 MB")[0] + space::edge() * 2.0) { 1 } else { available.len() };
    let Some(table) = Table::plain(ui, "xbox-room", columns, [width, 0.0]) else { return };
    for (i, gauge) in available.into_iter().enumerate() {
        if i % columns == 0 {
            table.row(size::row());
        }
        table.cell(i % columns);
        let fraction = gauge.used as f32 / gauge.most.max(1) as f32;
        let colour = if gauge.over() { t::DIALOG_DANGER } else { t::VALUE };
        let text = format!("{}   {}", gauge.what, gauge.told());
        feedback::progress_labelled(ui, [ui.content_region_avail()[0], size::row()], Some(fraction), colour, &text);
        tips::says(ui, format!("{} of {} bytes", gauge.used, gauge.most));
    }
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
        feedback::explain(ui, status, words, width);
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
        let [x, y] = ui.cursor_screen_pos();
        let mut left = x;
        let height = 72.0;
        if width >= 470.0 && let Some(pic) = art
            && let Some(tex) = pictures.picture(gpu, "export-level", &pic)
        {
            picture::fitted(ui, tex, [pic.width as f32, pic.height as f32], [[x, y], [128.0, height]], f32::INFINITY, t::MARK);
            left += 128.0 + space::edge();
        }
        let room = (width - (left - x)).max(1.0);
        ui.set_cursor_screen_pos([left, y]);
        {
            let _title = words::push_bold(ui);
            words::body(ui, words::fit_middle(ui, &app.name_of_map(map), room));
        }
        ui.set_cursor_screen_pos([left, y + size::row()]);
        words::muted(ui, words::fit_middle(ui, &caption, room));
        tips::says(ui, &caption);
        ui.set_cursor_screen_pos([left, y + 2.0 * size::row()]);
        let off = [(!app.session.is_open()).then_some("Open a level first"), app.xbox_export_off()];
        let change = tabs::segmented_all(ui, &TARGETS, &TIPS, &off, "export-target", usize::from(!this));
        super::kit::touch::end_at(ui, [x, (y + height).max(ui.item_rect_max()[1]) + space::edge()]);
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
            words::paragraph(ui, &file, t::LABEL, width);
            if let Some(reason) = &off {
                feedback::explain(ui, Level::Error, reason, width);
            } else {
                feedback::explain(ui, Level::Done, "Save a copy of the open level for this game.", width);
            }
            return off;
        }
        let file = app.xbox_save_name();
        words::paragraph(ui, &file, t::LABEL, width);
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
