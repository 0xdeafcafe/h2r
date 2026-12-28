//! The change beside the comparison: its source, its reach and its values.

use std::sync::Arc;

use dear_imgui_rs::{TableColumnWidth, Ui};

use super::{Ask, Pack, Picked, RowKey, Side, band, fact, said, said_with_detail};
use crate::app::changes_disc::{Coverage, CoverageNote, DiscKey, LevelResult, PictureSource};
use crate::app::changes_view::{Part, Saved};
use crate::app::map_pack::Picture as Art;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::picture;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field;
use crate::ui::kit::form::Property;
use crate::ui::kit::icon;
use crate::ui::kit::layout::{Area, Stick};
use crate::ui::kit::row::Table;
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::{tokens::{size, space}, words};
use crate::ui::map_list::MapListUi;
use crate::ui::screens::package::kinds;
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Picture {
    read: Option<(DiscKey, RowKey, Option<Arc<Art>>)>,
    textures: MapListUi,
}

impl Side {
    pub(super) fn one(
        &mut self,
        cx: &mut Cx<'_, '_>,
        pack: &Pack,
        key: &RowKey,
        picked: &Picked,
    ) -> Option<Ask> {
        let held = cx.app.changes_held();
        let disc = cx.app.changes_disc();
        let (coverage, error) = match &*disc {
            Ok(view) => (view.coverage(key), None),
            Err(error) => (None, Some(error.as_str())),
        };
        let saved = held.saved(key);
        let name = if let Some((part, saved)) = saved {
            self.tag(cx, pack, part, saved, key);
            part.name.as_str()
        } else if let Some(item) = held.item(key) {
            let ui = cx.ui;
            let name = item.name.rsplit(['/', '\\']).next().unwrap_or(&item.name);
            if band(ui, &mut self.shut, "changes-file-band", name, "") {
                named_fact(
                    ui,
                    "changes-file-name",
                    "File",
                    "The source kept in this package",
                    name,
                    &item.name,
                );
                fact(
                    ui,
                    "changes-file-kind",
                    "Kind",
                    "What the game makes of it",
                    kinds::words_of(&item.kind).0,
                );
                if let Some(scope) = coverage.and_then(|c| c.item_scope.as_ref()) {
                    let scope =
                        crate::app::changes_history::levels(scope, |map| cx.app.name_of_map(map));
                    fact(
                        ui,
                        "changes-scope",
                        "Scope",
                        "Where the package lists this file",
                        &scope,
                    );
                }
                fact(
                    ui,
                    "changes-package",
                    "Package",
                    "The package that holds this file",
                    &pack.name,
                );
            }
            name
        } else {
            return self.acts(cx.ui, key, picked);
        };
        let open = self.picture(cx, pack, key, name, coverage);
        self.levels(cx, pack, coverage, error);
        let ask = self.acts(cx.ui, key, picked).or(open);
        if let Some((_, saved)) = saved {
            self.values(cx.ui, saved);
        }
        ask
    }

    fn tag(&mut self, cx: &Cx<'_, '_>, pack: &Pack, part: &Part, saved: &Saved, key: &RowKey) {
        let ui = cx.ui;
        let row = &saved.row;
        if !band(
            ui,
            &mut self.shut,
            "changes-tag-band",
            row.label.as_deref().unwrap_or(&part.name),
            "",
        ) {
            return;
        }
        named_fact(
            ui,
            "changes-tag",
            "Tag",
            "The tag this change edits",
            &part.name,
            &part.tag,
        );
        let kind = match part.group {
            Some(group) if group == map::FourCC(*b"bitm") => "Texture",
            Some(group) => crate::app::kinds::group_word(group).unwrap_or("Tag"),
            None => "Tag",
        };
        fact(
            ui,
            "changes-kind",
            "Kind",
            "The type of tag it changes",
            kind,
        );
        let on = match (pack.on, row.on) {
            (_, false) => "Change is off",
            (false, true) => "Package is off",
            (true, true) => "Yes",
        };
        fact(
            ui,
            "changes-on",
            "In the game",
            "Whether this change and its package are turned on",
            on,
        );
        fact(
            ui,
            "changes-package",
            "Package",
            "The package that holds this change",
            &pack.name,
        );
        fact(
            ui,
            "changes-scope",
            "Scope",
            "The levels the change is intended for",
            &saved.levels,
        );
        if cx.app.changes_waits(&pack.id, key) {
            said(
                ui,
                Level::Info,
                "The running game gets this change when its level is loaded again.",
            );
        }
    }

    fn picture(
        &mut self,
        cx: &mut Cx<'_, '_>,
        pack: &Pack,
        key: &RowKey,
        name: &str,
        coverage: Option<&Coverage>,
    ) -> Option<Ask> {
        let source = coverage?.picture.as_ref()?;
        let ui = cx.ui;
        if !band(ui, &mut self.shut, "changes-picture", "Picture", "") {
            return None;
        }
        let art = self.picture.texture(cx, pack, key, source);
        let Some(table) = Table::plain(
            ui,
            "changes-picture-source",
            2,
            [ui.content_region_avail()[0], 0.0],
        ) else {
            return None;
        };
        let side = size::SCREEN_THUMB[0];
        table.column("Picture", Some(TableColumnWidth::fixed(side)));
        table.column("Source", Some(TableColumnWidth::stretch(1.0)));
        table.row(side);
        table.cell(0);
        if let Some((tex, [w, h])) = art {
            picture::in_well(ui, side, [w as f32, h as f32], tex);
        } else {
            picture::unavailable(ui, side, "No picture", "");
        }
        table.cell(1);
        let width = ui.content_region_avail()[0];
        {
            let _bold = words::push_bold(ui);
            words::body(ui, words::fit_middle(ui, name, width));
        }
        if let Some((_, [w, h])) = art {
            words::caption_label(
                ui,
                &format!(
                    "{} by {}",
                    words::thousands(w as usize),
                    words::thousands(h as usize)
                ),
            );
            if source.sizes > 1 {
                words::caption_label(ui, &format!("{} saved sizes", source.sizes));
            }
        } else {
            words::wrapped(ui, "The saved picture could not be read.");
        }
        Button::new(
            "changes-open-picture",
            "Open picture",
            "Opens the selected picture in its editor",
        )
        .tone(Tone::Link)
        .key(Bound::Focused("Return"))
        .show(ui)
        .then(|| Ask::Open(key.clone()))
    }

    fn levels(
        &mut self,
        cx: &mut Cx<'_, '_>,
        pack: &Pack,
        coverage: Option<&Coverage>,
        error: Option<&str>,
    ) {
        let ui = cx.ui;
        let count = coverage
            .filter(|c| !c.levels.is_empty())
            .map_or_else(String::new, |c| c.levels.len().to_string());
        if !band(
            ui,
            &mut self.shut,
            "changes-skips",
            "Levels for this change",
            &count,
        ) {
            return;
        }
        let Some(coverage) = coverage else {
            said_with_detail(ui, Level::Warning, "Level coverage is unknown.", error);
            return;
        };
        match &coverage.note {
            Some(CoverageNote::Off) => said(ui, Level::Info, "This change is off on every level."),
            Some(CoverageNote::NoTagTree) => said(
                ui,
                Level::Warning,
                "Level coverage is unknown until the game's tags have been read.",
            ),
            Some(CoverageNote::OutsideLevelCheck) => said(
                ui,
                Level::Info,
                "The level comparison does not check this kind of file.",
            ),
            Some(CoverageNote::Unreadable(detail)) => said_with_detail(
                ui,
                Level::Warning,
                "The levels for this change could not be checked.",
                Some(detail),
            ),
            None if coverage.levels.is_empty() => said(
                ui,
                Level::Info,
                "No level in the tag tree takes this change.",
            ),
            None => {}
        }
        if !coverage.levels.is_empty() {
            level_rows(cx, pack.on, coverage);
        }
    }

    fn values(&mut self, ui: &Ui, saved: &Saved) {
        if !saved.lines.is_empty()
            && band(
                ui,
                &mut self.shut,
                "changes-sets",
                "What it sets",
                &saved.lines.len().to_string(),
            )
        {
            for (n, line) in saved.lines.iter().enumerate() {
                let Some(own) = line.package.as_deref() else {
                    crate::ui::screens::parts::words_in(ui, &line.words);
                    continue;
                };
                let value = line
                    .game
                    .as_ref()
                    .map_or_else(|| own.to_owned(), |game| format!("{game} \u{2192} {own}"));
                let detail = line
                    .path
                    .as_ref()
                    .map_or_else(|| value.clone(), |path| format!("{value}\n{path}"));
                named_fact(
                    ui,
                    &format!("changes-set-{n}"),
                    &line.words,
                    "The game's value followed by the package's",
                    &value,
                    &detail,
                );
            }
        }
        if !saved.over.is_empty()
            && band(
                ui,
                &mut self.shut,
                "changes-over",
                "Set by others too",
                &saved.over.len().to_string(),
            )
        {
            for (n, over) in saved.over.iter().enumerate() {
                let winner = if over.wins {
                    "This package"
                } else {
                    over.package.as_str()
                };
                let detail = if over.wins {
                    format!("This package loads after {}", over.package)
                } else {
                    format!("{} loads after this package", over.package)
                };
                named_fact(
                    ui,
                    &format!("changes-over-{n}"),
                    &over.field,
                    "The package whose value the game gets",
                    winner,
                    &detail,
                );
            }
        }
    }
}

impl Picture {
    fn texture(
        &mut self,
        cx: &mut Cx<'_, '_>,
        pack: &Pack,
        key: &RowKey,
        source: &PictureSource,
    ) -> Option<(dear_imgui_rs::TextureId, [u32; 2])> {
        let of = cx.app.against_disc_key(&pack.id);
        if self
            .read
            .as_ref()
            .is_none_or(|(was, row, _)| *was != of || row != key)
        {
            self.textures.forget(cx.gpu, "source");
            self.read = Some((
                of,
                key.clone(),
                cx.app.read_change_picture(&pack.id, source),
            ));
        }
        let art = self.read.as_ref()?.2.as_ref()?;
        let tex = self.textures.picture(cx.gpu, "source", art)?;
        Some((tex, [art.width, art.height]))
    }
}

fn named_fact(ui: &Ui, id: &str, name: &str, does: &str, text: &str, detail: &str) {
    let tip = Tip::new(name, does).note(detail);
    Property {
        id,
        tip,
        fixed: true,
        ..Property::default()
    }
    .show(ui, |width, _| {
        field::note(ui, &words::fit_middle(ui, text, width));
        tips::last(ui, &tip);
    });
}

fn level_rows(cx: &mut Cx<'_, '_>, package_on: bool, coverage: &Coverage) {
    // The browser's disc reader fills in campaign pictures as it finishes.
    let _ = cx.app.campaign_levels_from();
    let ui = cx.ui;
    let Some(table) = Table::plain(
        ui,
        "changes-inspector-levels",
        3,
        [ui.content_region_avail()[0], 0.0],
    ) else {
        return;
    };
    let photo = 2.0 * size::ROW;
    table.column("Picture", Some(TableColumnWidth::fixed(size::FORM_LABEL_MIN)));
    table.column("Level", Some(TableColumnWidth::stretch(1.0)));
    table.column("Status", Some(TableColumnWidth::fixed(size::ICON)));
    for (map, result) in &coverage.levels {
        table.row(photo + space::edge() + space::icon());
        table.cell(0);
        let art = cx.app.campaign_level_picture("halo2", map);
        let tex = art.as_ref().and_then(|art| {
            cx.studio
                .map_list
                .picture(cx.gpu, &format!("changes-inspector-level/{map}"), art)
                .map(|tex| (tex, [art.width as f32, art.height as f32]))
        });
        if let Some((tex, size)) = tex {
            picture::in_well(ui, photo, size, tex);
        } else {
            words::caption_label(ui, "No picture");
        }
        table.cell(1);
        let name = cx.app.name_of_map(map);
        let (mark, status, detail) = level_status(result, package_on);
        let tip = Tip::new(&name, status)
            .note(detail)
            .picture(tex.map(|(tex, _)| tex));
        let width = ui.content_region_avail()[0];
        words::body(ui, words::fit_middle(ui, &name, width));
        tips::last(ui, &tip);
        let _caption = words::push_caption(ui);
        words::readout(ui, &words::fit(ui, status, width), mark.map(Level::colour));
        tips::last(ui, &tip);
        table.cell(2);
        if let Some(mark) = mark {
            let cell = Area::here(ui, [ui.content_region_avail()[0], photo]);
            cell.stick(Stick::Centre, [size::ICON; 2]).draw(ui, |area| {
                icon::draw(ui, mark.icon(), area.corners().0);
            });
        }
    }
}

fn level_status(result: &LevelResult, package_on: bool) -> (Option<Level>, &str, &str) {
    let warning = Some(Level::Warning);
    match result {
        LevelResult::Applies | LevelResult::FileInScope if !package_on => {
            (None, "Package is off", "")
        }
        LevelResult::Applies => (
            Some(Level::Done),
            "In the game",
            "This change applies on this level within the selected package",
        ),
        LevelResult::FileInScope => (
            None,
            "File is in scope",
            "The package lists this file for the level",
        ),
        LevelResult::MissingTag => (
            warning,
            "Skipped · Tag is missing",
            "The level does not hold the edited tag",
        ),
        LevelResult::MissingLevel => (
            warning,
            "Skipped · Level is missing",
            "The named level is absent from the tag tree",
        ),
        LevelResult::KeptOriginal => (
            None,
            "Original value kept",
            "The values this change leaves match the disc",
        ),
        LevelResult::Replaced => (
            warning,
            "Skipped · Replaced in this package",
            "Another change in this package sets the same values later",
        ),
        LevelResult::Rejected(why) if why.starts_with("was ") => {
            (warning, "Skipped · Original value differs", why)
        }
        LevelResult::Rejected(why) if why == "the map holds it already" => {
            (warning, "Skipped · Tag is already here", why)
        }
        LevelResult::Rejected(why) => (warning, "Skipped · Change could not apply", why),
        LevelResult::Unchecked => (
            None,
            "Coverage unknown",
            "This level is named by the change and its tags have not been verified",
        ),
    }
}
