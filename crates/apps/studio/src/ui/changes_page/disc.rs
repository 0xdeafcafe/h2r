//! The Changes page's **Against disc** tab: the maps the package reaches at
//! the left, and for the picked one the fields that differ from the disc,
//! its other changes, and what it skips with why. The rows are
//! `app::changes_disc`'s.
use dear_imgui_rs::{ChildFlags, StyleColor, TableColumnFlags, TableColumnWidth, Ui, WindowFlags};

use super::history::field_value;
use crate::App;
use crate::app::changes_disc::{DiscKey, DiscView, FieldDiff, MapDiff};
use crate::app::field_addr::FieldPath;
use crate::app::frame::plural;
use crate::theme::{self, icon};
use crate::ui::{controls, controls::drawer, message};

/// Below this width the map list sits above the detail.
const SIDE_BY_SIDE: f32 = 590.0;

#[derive(Default)]
pub(super) struct Disc {
    cache: Option<(DiscKey, Result<DiscView, String>)>,
    /// The map picked; the first one when it is not listed.
    map: Option<String>,
}

impl Disc {
    #[cfg(test)]
    pub(super) fn pick(&mut self, map: &str) {
        self.map = Some(map.to_owned());
    }
}

/// The tab's first line: `4 maps · 2 tags and files · 1 change off`.
fn summary(view: &DiscView) -> String {
    let changed = view.maps.iter().filter(|m| m.count() > 0).count();
    let mut parts = vec![
        format!("{} changed", plural(changed, "map", "maps")),
        plural(view.assets(), "tag or file", "tags and files"),
    ];
    if view.off > 0 {
        parts.push(format!("{} off", plural(view.off, "change", "changes")));
    }
    parts.join(" \u{b7} ")
}

/// A map row's count: `3`, or `3 · 1 skipped`.
fn map_meta(m: &MapDiff) -> String {
    match m.skipped.len() {
        0 => m.count().to_string(),
        n => format!("{} \u{b7} {n} skipped", m.count()),
    }
}

/// A field's cells: the tag and the field in words, the disc's value, the
/// package's.
fn field_cells(f: &FieldDiff) -> [String; 3] {
    [
        format!("{}\n{}", f.name, FieldPath::new(f.path.as_str()).words()),
        field_value(f.disc.as_ref()),
        field_value(Some(&f.package)),
    ]
}

pub(super) fn draw(ui: &Ui, app: &mut App, state: &mut Disc, package: &str) {
    let key = app.against_disc_key(package);
    if state.cache.as_ref().is_none_or(|(cached, _)| *cached != key) {
        state.cache = Some((key, app.package_against_disc(package)));
    }
    let Some((_, view)) = &state.cache else { return };
    let view = match view {
        Ok(view) => view,
        Err(error) => {
            message::line(ui, "disc-error", error, theme::ERROR);
            return;
        }
    };
    if !view.tree {
        let _colour = ui.push_style_color(StyleColor::Text, theme::WARN);
        ui.text_wrapped("The tag tree is not read: only the open map and the maps the changes name are listed, and no value is checked against the disc.");
    }
    for (i, error) in view.errors.iter().enumerate() {
        message::line(ui, &format!("disc-patch-error-{i}"), error, theme::ERROR);
    }
    let Some(open) = view.maps.iter().find(|m| state.map.as_deref() == Some(m.map.as_str())).or_else(|| view.maps.first()) else {
        let hint = if view.off > 0 {
            "Every change in this package is off. Turn one on in Now."
        } else {
            "Nothing in this package changes a map."
        };
        drawer::empty(ui, icon::DIFF, "As the disc has it", hint, None);
        return;
    };
    let line = summary(view);
    ui.align_text_to_frame_padding();
    ui.text_disabled(&line);
    controls::record(controls::Kind::Readout, &line);

    let mut choose = None;
    let width = ui.content_region_avail()[0];
    let mut list_body = || {
        for m in &view.maps {
            let _id = ui.push_id(m.map.as_str());
            let meta = map_meta(m);
            let hit = drawer::Row::new("##disc-map", &m.map)
                .glyph(icon::MAP, if m.count() > 0 { theme::DIM } else { theme::FAINT })
                .meta(&meta, if m.skipped.is_empty() { theme::FAINT } else { theme::WARN })
                .selected(m.map == open.map)
                .draw(ui);
            if hit.clicked {
                choose = Some(m.map.clone());
            }
        }
    };
    if width >= SIDE_BY_SIDE {
        let list_width = (width * 0.3).clamp(190.0, 280.0);
        theme::scroll_region(ui, "##disc-maps", [list_width, 0.0], WindowFlags::empty(), ChildFlags::NONE, "Maps the package reaches", || {
            let _face = theme::panel_face(ui, false);
            list_body();
        });
        drawer::beside(ui);
    } else {
        theme::bounded_list(ui, "##disc-maps", 0.0, theme::row_h(), view.maps.len(), 5, list_body);
        ui.separator();
    }
    let _id = ui.push_id(open.map.as_str());
    theme::panel_body(ui, "##disc-detail", || detail(ui, open));
    if choose.is_some() {
        state.map = choose;
    }
}

/// One map: the field table, the other changes, the skipped ones.
fn detail(ui: &Ui, m: &MapDiff) {
    if !m.fields.is_empty() {
        drawer::section(ui, "Fields", Some(m.fields.len()));
        field_table(ui, &m.fields);
    }
    if !m.others.is_empty() {
        drawer::section(ui, "Other changes", Some(m.others.len()));
        for (i, o) in m.others.iter().enumerate() {
            let _id = ui.push_id(i);
            let tip = o.patch.as_deref().unwrap_or("An item of the package");
            drawer::Row::new("##disc-other", &o.name).glyph(icon::FILE, theme::DIM).meta(&o.what, theme::FAINT).tip(tip).draw(ui);
        }
    }
    if !m.skipped.is_empty() {
        drawer::section(ui, "Skipped on this map", Some(m.skipped.len()));
        for s in &m.skipped {
            ui.text_wrapped(format!("{} \u{b7} {}", s.name, s.what));
            let why = format!("{}: {}", s.patch, s.why);
            let _colour = ui.push_style_color(StyleColor::Text, theme::WARN);
            ui.text_wrapped(&why);
            controls::record(controls::Kind::Readout, &why);
        }
    }
}

fn field_table(ui: &Ui, fields: &[FieldDiff]) {
    let Some(_table) = ui.begin_table_with_flags("##disc-fields", 3, theme::table_flags()) else { return };
    for (name, width) in [("Field", 2.0), ("Disc", 1.0), ("This package", 1.0)] {
        ui.table_setup_column(name, TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(width)));
    }
    theme::table_head(ui, &[]);
    for f in fields {
        ui.table_next_row();
        for (i, cell) in field_cells(f).iter().enumerate() {
            ui.table_next_column();
            ui.text_wrapped(cell);
            if i == 0 {
                ui.set_item_tooltip(format!("{} \u{b7} {} \u{b7} {}", f.tag, f.path, f.patch));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::changes_disc::{OtherDiff, SkippedDiff};
    use super::super::history::MISSING;

    fn field(disc: Option<f64>, package: f64) -> FieldDiff {
        FieldDiff {
            tag: "weap:objects\\battle_rifle".into(),
            name: "battle_rifle".into(),
            path: "rounds_per_second".into(),
            disc: disc.map(|v| serde_yaml_ng::to_value(v).unwrap()),
            package: serde_yaml_ng::to_value(package).unwrap(),
            patch: "p-0001".into(),
        }
    }

    #[test]
    fn the_disc_table_shows_the_disc_beside_the_package_and_a_dash_for_no_disc_value() {
        assert_eq!(field_cells(&field(Some(2.4), 3.0)), ["battle_rifle\nRounds per second", "2.4000", "3.0000"]);
        assert_eq!(field_cells(&field(None, 3.0))[1], MISSING);
    }

    #[test]
    fn the_disc_summary_counts_the_maps_changed_and_the_changes_off() {
        let other = OtherDiff { name: "shot.wav".into(), what: "sound".into(), patch: None };
        let skipped = SkippedDiff { name: "a".into(), what: "b".into(), patch: "p-0002".into(), why: "was 6".into() };
        let view = DiscView {
            maps: vec![
                MapDiff { map: "05a".into(), skipped: vec![skipped], ..MapDiff::default() },
                MapDiff { map: "lockout".into(), fields: vec![field(Some(2.4), 3.0)], others: vec![other], ..MapDiff::default() },
            ],
            off: 1,
            tree: true,
            errors: Vec::new(),
        };
        assert_eq!(summary(&view), "1 map changed \u{b7} 2 tags and files \u{b7} 1 change off");
        assert_eq!(map_meta(&view.maps[0]), "0 \u{b7} 1 skipped");
        assert_eq!(map_meta(&view.maps[1]), "2");
    }
}
