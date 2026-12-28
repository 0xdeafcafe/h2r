//! File > Export. Both commands open the same level and select a target.
//! Choosing another target never starts a save. Only the Xbox writer needs
//! a prepared file and a checklist (docs/apps/studio/xbox-export.md).
use dear_imgui_rs::{StyleColor, TableColumnWidth, Ui};

use super::export_host;
use super::kit::card;
use super::kit::dialog::Body;
use super::kit::feedback::{self, Level};
use super::kit::layout::{self, Area, Dock, Len, Pad, Stick};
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

// The report sets its content widths. The kit supplies the frame and control heights.
const LEVEL_PREVIEW_WIDTH: f32 = 104.0;
const FILE_COLUMN: f32 = 256.0;
const METER_WIDTH: f32 = 180.0;
const FINDING_NAME_WIDTH: f32 = 136.0;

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
    let message_width = {
        let _bold = words::push_bold(ui);
        size::ICON + space::WORD + ui.calc_text_size(message)[0].ceil()
    };
    let file_min = ui.calc_text_size("….map")[0].ceil();
    if width < message_width + gap + file_min {
        layout::column_wide(ui, width, |column| {
            column.put(|width| {
                let _bold = words::push_bold(ui);
                feedback::explain(ui, status, message, width);
            });
            column.put(|width| {
                words::muted(ui, words::fit_key(ui, file, width));
                tips::says(ui, file);
            });
        });
    } else {
        layout::across(ui, [width, size::MESSAGE_ROW], &[Len::Is(message_width), Len::REST], gap, |n, cell| {
            if n == 0 {
                let _bold = words::push_bold(ui);
                feedback::message(ui, status, message, cell.width());
            } else {
                let name = words::fit_key(ui, file, cell.width());
                cell.stick(Stick::Right, ui.calc_text_size(&name)).draw(ui, |_| {
                    words::muted(ui, name);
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
    let bars: Vec<_> = check.gauges.iter().filter(|g| g.unit == Unit::Bytes).take(2).collect();
    let gap = space::edge();
    let labels: Vec<_> = bars.iter().map(|g| ui.calc_text_size(&*g.what)[0].ceil()).collect();
    let cells: Vec<_> = labels.iter().enumerate().map(|(i, label)| {
        let wanted = label + gap + METER_WIDTH;
        [if i == 0 { wanted.max(FILE_COLUMN) } else { wanted }, size::field()]
    }).collect();
    layout::flow(ui, width, [gap; 2], &cells, |n, tile| {
        let label = labels[n].min(tile.width() / 2.0);
        let mut row = Dock::new(ui, tile);
        row.gap(gap);
        row.left(Len::Is(label), |cell| {
            let name = words::fit(ui, &bars[n].what, cell.width());
            cell.stick(Stick::Left, ui.calc_text_size(&name)).draw(ui, |_| words::body(ui, name));
        });
        row.fill(|cell| meter(ui, bars[n], cell.stick(Stick::Left, [METER_WIDTH, size::field()])));
    });
}

fn meter(ui: &Ui, gauge: &Gauge, field: Area) {
    field.draw(ui, |field| {
        let value = gauge.told();
        let (used, limit) = value.split_once(' ').unwrap_or((&value, ""));
        let fraction = gauge.used as f32 / gauge.most.max(1) as f32;
        let (fill, edge) = if gauge.over() { (t::LIMIT_FULL, t::DIALOG_DANGER) } else { (t::VALUE, t::FIELD_LINE) };
        feedback::progress_labelled(ui, field.size(), Some(fraction), fill, "");
        let (a, b) = field.corners();
        let dl = theme::paint();
        touch::line(&dl, a, b, edge);
        tips::says(ui, format!("{value} ({} of {} bytes)", gauge.used, gauge.most));
        let inset = field.pad(Pad::sides(space::FIELD, 0.0));
        let (left, right) = inset.corners();
        let limit_width = ui.calc_text_size(limit)[0].ceil();
        let used_width = ui.calc_text_size(used)[0].ceil();
        if used_width + space::FIELD + limit_width <= inset.width() {
            touch::text(ui, &dl, left[0], left[1], inset.height(), used_width, t::TEXT, used);
            touch::text(ui, &dl, right[0] - limit_width, left[1], inset.height(), limit_width, t::DIM, limit);
        } else {
            touch::text(ui, &dl, left[0], left[1], inset.height(), inset.width(), t::TEXT, &value);
        }
    });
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
    let inset = if of_disc { size::ICON + space::WORD } else { 0.0 };
    let start = ui.cursor_screen_pos();
    layout::column_wide(ui, width, |column| {
        column.inset(Pad { left: inset, ..Pad::default() }, |body| {
            if of_disc {
                body.put(|width| {
                    words::paragraph(ui, "This level uses geometry from your disc. Keep it on your own Xbox.", t::TEXT, width);
                });
            }
            body.put(|width| {
                words::paragraph(ui, &note, t::DIM, width);
                tips::says(ui, "A successful file check cannot confirm play on hardware.");
            });
        });
    });
    if of_disc {
        let height = ui.cursor_screen_pos()[1] - start[1];
        let icon = Area::new(start, [size::ICON, height]).stick(Stick::Left, [size::ICON; 2]);
        super::kit::icon::draw_at(ui, Level::Info.icon(), icon.corners().0, size::ICON, 1.0);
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
        layout::column_wide(ui, width, |column| {
            column.gap(space::edge());
            column.put(|width| verdict(ui, status, words, file, width));
            if check.gauges.iter().any(|g| g.unit == Unit::Bytes) {
                column.put(|width| gauges(ui, check, width));
            }
            if !check.rows.is_empty() {
                column.put(|width| self.findings(ui, check, width));
            }
            column.put(|width| checklist_note(ui, made.of_disc, file, width));
        });
        off
    }

    fn findings(&mut self, ui: &Ui, check: &Check, width: f32) {
        let start = ui.cursor_screen_pos();
        Rows::default().within(ui, || {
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
                let name_width = (FINDING_NAME_WIDTH + size::ICON + space::WORD).min(width / 2.0);
                table.column("What", Some(TableColumnWidth::Fixed(name_width)));
                table.column("Why", Some(TableColumnWidth::stretch(1.0)));
                for row in check.of(fate) {
                    let over = check.gauges.iter().find(|g| {
                        fate == Fate::Stops && g.over() && g.place == row.place && row.what == format!("{}: {}", g.what, g.told())
                    });
                    let (name, advice) = finding(row, over);
                    table.row(size::dialog_row());
                    table.cell(0);
                    feedback::explain(ui, level(fate), name, ui.content_region_avail()[0]);
                    table.cell(1);
                    words::paragraph(ui, &advice, t::LABEL, ui.content_region_avail()[0]);
                }
            }
        });
        let bottom = ui.cursor_screen_pos()[1];
        touch::line(&theme::paint(), start, [start[0] + width, bottom], t::LINE);
    }

    /// The switch is always reachable, including during preparation and after a refusal.
    fn target(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, width: f32) {
        let this = app.xbox.this_game;
        let (map, art, caption) = export_host::level(app);
        let image_w = LEVEL_PREVIEW_WIDTH;
        let height = 2.0 * (size::BODY_LINE + space::GROUP) + size::field();
        let controls = tabs::segmented_width(ui, &TARGETS.map(str::to_owned));
        let off = [(!app.session.is_open()).then_some("Open a level first"), app.xbox_export_off()];
        let mut header = Dock::new(ui, Area::here(ui, [width, height]));
        header.gap(space::edge());
        if width >= image_w + space::edge() + controls
            && let Some(pic) = &art
            && let Some(tex) = pictures.picture(gpu, "export-level", pic)
        {
            header.left(Len::Is(image_w), |preview| {
                let (min, max) = preview.corners();
                touch::still(ui, "##export-picture", preview.size(), || {
                    card::cover(ui, (tex, [pic.width, pic.height]), min, max, [0.5; 2]);
                });
                touch::line(&theme::paint(), min, max, t::LINE);
            });
        }
        let change = header.fill(|head| target_details(ui, head, &app.name_of_map(map), &caption, &off, this)).flatten();
        if change.is_some_and(|n| n != usize::from(!this)) {
            *self = Self::default();
            if this { app.ask_xbox_export() } else { app.ask_game_export() }
        }
    }

    pub(super) fn body(&mut self, ui: &Ui, d: &Body<'_>, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) -> Option<String> {
        layout::column_wide(ui, d.width(), |column| {
            column.gap(space::edge());
            column.put(|width| self.target(ui, app, gpu, pictures, width));
            if let Some(why) = &self.failed {
                column.put(|_| states::failed(ui, "The map could not be saved", why));
            }
            column.put(|width| {
                if app.xbox.this_game {
                    let (file, off) = export_host::game_copy(app);
                    verdict(ui, Level::Info, "Copy of the open level for this game", &file, width);
                    return off;
                }
                let file = app.xbox_save_name();
                self.xbox_rows(ui, d, app, &file).map(str::to_owned)
            })
        })
    }
}

fn target_details(ui: &Ui, head: Area, name: &str, caption: &str, off: &[Option<&str>], this: bool) -> Option<usize> {
    let mut details = Dock::new(ui, head);
    details.gap(space::GROUP);
    details.top(size::BODY_LINE, |line| {
        let _title = words::push_bold(ui);
        words::body(ui, words::fit_middle(ui, name, line.width()));
    });
    details.top(size::BODY_LINE, |line| {
        words::muted(ui, words::fit_middle(ui, caption, line.width()));
        tips::says(ui, caption);
    });
    details.fill(|_| tabs::segmented_all(ui, &TARGETS, &TIPS, off, "export-target", usize::from(!this))).flatten()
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
