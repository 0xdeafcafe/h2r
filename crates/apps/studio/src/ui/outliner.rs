//! The Map home's Outliner (the scenario's placements, then the
//! selection's Properties) and the placement list shared with Find placements.
//! The level sits on top as a compact card (a thumbnail, the name, one
//! summary line and the description's first lines) with every fact in the
//! **Level details** fold under it, so the placement search stays in reach
//! (docs/apps/studio/editor-scenario.md, "The level card").
use scenario_edit::{BlockKind, Scenario};

pub(super) use crate::app::{commands::placement_matches as matches, tag_api::placement_label as label};

use dear_imgui_rs::{TableColumnFlags, TableColumnWidth, TableFlags, Ui};
use crate::app::{Action, App};
use crate::theme;
use crate::ui::controls;
use crate::viewport::Gpu;

impl super::Studio {
    /// The Outliner keeps the same scene selection and field transactions as the viewport.
    pub(super) fn scenario_panel(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, actions: &mut Vec<Action>) {
        let _compact = theme::density(ui, theme::Density::Compact);
        if app.halo1_view().is_some() {
            self.placement_picker(ui, app, actions, true);
            if let Some(view) = app.halo1_view() && app.session.selected().is_some() {
                theme::group_header(ui, "Properties");
                self.halo1_inspector(ui, app, view);
            }
            return;
        }
        if let Some(c) = app.compare() {
            super::compare_banner(ui, c);
        }
        // The card stays a few lines high, so the placement filter is in
        // reach; what reads more (the map's header, the scripts, the
        // cutscenes, the bounds) waits in the details.
        if app.session.scenario().is_some() {
            self.level_card(ui, app, gpu);
        }
        // The inspector's own check, so a sky, clouds or sun pick (which
        // clears the placement selection) still shows its Properties.
        let selected = super::inspector::has_scene_pick(app);
        if selected {
            super::interact::panel(ui, super::interact::Panel::Fields);
        }
        self.placement_picker(ui, app, actions, true);
        if !selected {
            self.placement_tools(ui, app, gpu, actions);
            return;
        }
        // Properties scroll on their own under the Hierarchy, their
        // heading pinned: the two scroll regions stack, so no scrollbar
        // sits beside another and the panel itself does not scroll.
        theme::group_header(ui, "Properties");
        let height = ui.content_region_avail()[1].max(4.0 * theme::row_h());
        theme::fixed_pane(ui, "##outliner-properties", [0.0, height], || {
            super::interact::panel(ui, super::interact::Panel::Fields);
            super::inspector::draw(ui, &self.fonts, app, &mut self.inspector);
            self.placement_tools(ui, app, gpu, actions);
        });
    }

    /// The placing options, place tools and modeling under the Outliner.
    fn placement_tools(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, actions: &mut Vec<Action>) {
        super::tool_options::placement_group(ui, app, &mut self.viewport);
        super::place_tools::section(ui, app);
        super::modeling::section(ui, app, &mut self.modeling, gpu, &mut self.map_list, actions);
    }
}

/// The card's text keeps this much beside the thumbnail; a row narrower
/// than that leaves the thumbnail to the details.
const CARD_TEXT_MIN: f32 = 120.0;
/// The thumbnail's narrowest and widest, and its tallest.
const THUMB_W: (f32, f32) = (48.0, 96.0);
const THUMB_H_MAX: f32 = 64.0;
/// The description's lines on the card; the details hold all of it.
const CARD_LINES: usize = 2;
/// The tallest the details' picture is.
const PICTURE_H_MAX: f32 = 180.0;

/// The card's thumbnail `[w, h]` for a picture of `pic` pixels in a row
/// `avail` wide: 30 % of the row within [`THUMB_W`], no taller than
/// [`THUMB_H_MAX`], its aspect kept. `None` with no picture, or where the
/// text beside it would keep less than [`CARD_TEXT_MIN`].
fn thumb_size(avail: f32, pic: Option<[u32; 2]>, gap: f32) -> Option<[f32; 2]> {
    let [pw, ph] = pic?;
    if pw == 0 || ph == 0 {
        return None;
    }
    let aspect = ph as f32 / pw as f32;
    let mut w = (avail * 0.3).clamp(THUMB_W.0, THUMB_W.1);
    let mut h = w * aspect;
    if h > THUMB_H_MAX {
        h = THUMB_H_MAX;
        w = h / aspect;
    }
    (avail - w - gap >= CARD_TEXT_MIN).then(|| [w.round(), h.round()])
}

/// The first `max` of `lines`, and whether any were left out.
fn clip_lines(mut lines: Vec<String>, max: usize) -> (Vec<String>, bool) {
    let cut = lines.len() > max;
    lines.truncate(max);
    (lines, cut)
}

/// A picture `[w, h]` across `avail`, no taller than `h_max`, its aspect
/// kept and never grown past its pixels.
fn fit_picture(avail: f32, [pw, ph]: [u32; 2], h_max: f32) -> [f32; 2] {
    let (pw, ph) = (pw.max(1) as f32, ph.max(1) as f32);
    let scale = (avail / pw).min(h_max / ph).min(1.0);
    [(pw * scale).round(), (ph * scale).round()]
}

impl super::Studio {
    /// The level's card: the thumbnail, the name in bold, one summary
    /// line (BSPs and faces) and the description's first
    /// [`CARD_LINES`] lines, whole on hover; then the **Level details**
    /// fold. A narrow row keeps the text and leaves the thumbnail to the
    /// details.
    fn level_card(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>) {
        let Some(map) = app.loaded_map().map(str::to_owned) else { return };
        let card = app.level_card().map(|c| (c.name.clone(), c.description.clone(), c.picture.clone()));
        let (name, description, picture) = card.unwrap_or_else(|| (map.clone(), String::new(), None));
        let summary = app.level_outline().summary();
        let gap = theme::space().item_spacing[0];
        let avail = ui.content_region_avail()[0].max(1.0);
        let thumb = thumb_size(avail, picture.as_ref().map(|p| [p.width, p.height]), gap);
        let tex = match (thumb, &picture) {
            (Some(_), Some(pic)) => self.map_list.picture(gpu, "outliner-level", pic),
            _ => None,
        };
        let has_thumb = thumb.is_some() && tex.is_some();
        if let (Some(size), Some(tex)) = (thumb, tex) {
            ui.image(tex, size);
            ui.set_item_tooltip(&name);
            ui.same_line_with_spacing(0.0, gap);
        }
        let mut cut = false;
        ui.group(|| {
            let room = ui.content_region_avail()[0].max(1.0);
            {
                let _bold = ui.push_font(self.fonts.bold);
                let shown = controls::fit_text(ui, &name, room);
                ui.text(&shown);
                if shown != name {
                    ui.set_item_tooltip(&name);
                }
            }
            theme::caption_label(ui, &controls::fit_text(ui, &summary, room));
            if !description.is_empty() {
                let lines = controls::wrap_value(&description, room, |s| ui.calc_text_size(s)[0]);
                let (lines, more) = clip_lines(lines, CARD_LINES);
                cut = more;
                let last = lines.len().saturating_sub(1);
                for (i, line) in lines.iter().enumerate() {
                    let line = if more && i == last { theme::fit(ui, &format!("{line}{}", theme::ELLIPSIS), room) } else { line.clone() };
                    ui.text_colored(theme::DIM, &line);
                }
            }
        });
        if cut {
            ui.set_item_tooltip(&description);
        }
        if controls::page_section(ui, "outliner-level-details", "Level details", None, false) {
            let picture = picture.filter(|_| !has_thumb);
            self.level_details(ui, app, gpu, &map, picture, cut.then_some(description.as_str()));
        }
    }

    /// The details under the card: the picture when the card had no room
    /// for it, the whole description when the card cut it, then the map's
    /// facts in one label column, each value wrapped. The map's header is
    /// read once a level and edit (`app.session.world_rev`).
    fn level_details(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        map: &str,
        picture: Option<std::sync::Arc<crate::app::map_pack::Picture>>,
        description: Option<&str>,
    ) {
        if let Some(pic) = picture
            && let Some(tex) = self.map_list.picture(gpu, "outliner-level", &pic)
        {
            ui.image(tex, fit_picture(ui.content_region_avail()[0], [pic.width, pic.height], PICTURE_H_MAX));
        }
        if let Some(description) = description {
            let _ink = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::DIM);
            ui.text_wrapped(description);
        }
        let rev = app.session.world_rev();
        if self.map_facts.as_ref().is_none_or(|(m, r, _)| m != map || *r != rev) {
            self.map_facts = Some((map.to_owned(), rev, app.map_facts()));
        }
        let counts = app.level_counts();
        let facts = self.map_facts.as_ref().and_then(|(_, _, f)| f.as_ref());
        // A value not read is dim, and says why.
        let header = |read: Option<String>| read.ok_or_else(|| "Not read: the map file did not open".to_owned());
        let rows: [(&str, &str, Result<String, String>); 9] = [
            ("Scenario", "", header(facts.map(|f| f.scenario_path.clone()))),
            ("Size", "MB", header(facts.map(|f| f.megabytes()))),
            ("Checksum", "", header(facts.map(|f| f.checksum_hex()))),
            ("Game types", "", header(facts.map(|f| match f.game_types.as_slice() {
                [] => "None: no game type's markers are placed".to_owned(),
                types => types.join(", "),
            }))),
            ("Dimensions", "wu", counts.size.map(|_| counts.size_words()).ok_or_else(|| counts.size_words())),
            ("BSPs", "", Ok(counts.bsps.to_string())),
            ("Faces", "", Ok(theme::thousands(counts.faces))),
            ("Scripts", "", counts.scripts.map(|_| counts.scripts_words()).ok_or_else(|| counts.scripts_words())),
            ("Cinematics", "", counts.cinematics.map(|_| counts.cinematics_words()).ok_or_else(|| counts.cinematics_words())),
        ];
        let labels: Vec<(&str, &str)> = rows.iter().map(|(l, u, _)| (*l, *u)).collect();
        let column = controls::section_column(ui, &labels);
        for (label, unit, value) in &rows {
            match value {
                Ok(v) => controls::fact_row(ui, label, unit, v, column, None),
                Err(why) => controls::fact_row(ui, label, "", why, column, Some(theme::DIM)),
            }
        }
        // Which BSP the game draws, read back from it, and the switch.
        super::areas::level_details_row(ui, app);
    }
}

/// Fit short trees to their contents, and scroll long trees above Properties.
pub(super) fn hierarchy_body(ui: &Ui, selected: bool, body: impl FnOnce()) {
    bounded_body(ui, "##placement-hierarchy", selected, body);
}

/// The Outliner's list pane `id`: it
/// fits a short list and scrolls a long one, a third of the panel while
/// something is selected so its Properties stay close.
pub(super) fn bounded_body(ui: &Ui, id: &str, selected: bool, body: impl FnOnce()) {
    let fraction = if selected { 0.32 } else { 0.72 };
    let height = (ui.window_size()[1] * fraction).max(4.0 * theme::row_h());
    super::controls::next_popup_size([0.0, 0.0], [f32::MAX, height]);
    theme::content_height_pane(ui, id, body);
}

/// The height of a scrolling table showing a `theme::table_head` head and
/// `rows` text rows. The head is a `theme::row_h` row, taller than a text
/// row: sized as a text row, the last row was half hidden and its lower
/// half took no clicks.
pub(super) fn table_height(ui: &Ui, rows: usize) -> f32 {
    let pad = ui.clone_style().cell_padding()[1];
    let row = ui.text_line_height() + 2.0 * pad;
    theme::row_h().max(row) + rows as f32 * row + 2.0 * pad
}

/// Fit a block label before its count. The tree reserves 20 pt for its
/// chevron, 4 after the glyph and 4 at the trailing edge.
pub(super) fn block_heading(ui: &Ui, label: &str, count: &str, glyph: &str) -> String {
    let suffix = format!("  ({count})");
    let available = ui.content_region_avail()[0] - 28.0 - ui.calc_text_size(glyph)[0];
    let room = available - ui.calc_text_size(&suffix)[0];
    if room < ui.calc_text_size(theme::ELLIPSIS)[0] {
        return format!("({count})");
    }
    format!("{}{suffix}", theme::fit(ui, label, room))
}

/// Keep the name and index readable. Teams apply only to blocks with a
/// team field. At narrow widths the type travels with the name on hover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Columns {
    pub ty: bool,
    pub team: bool,
}

impl Columns {
    pub fn for_width(width: f32, team: bool) -> Self {
        Self { ty: width >= if team { 270.0 } else { 218.0 }, team }
    }
}

/// A block's placements as a table with no scroll of its own: the
/// Hierarchy pane is the one scroll region around every block, so a long
/// block never puts a second scrollbar beside the pane's.
pub(super) fn instance_table(ui: &Ui, cols: Columns) -> Option<impl Drop + '_> {
    let n = 1 + usize::from(cols.ty) + usize::from(cols.team);
    let table = ui.begin_table_with_sizing("##instances", n, TableFlags::NONE, [0.0, 0.0], 0.0)?;
    ui.table_setup_column("Name", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.3)));
    if cols.ty {
        ui.table_setup_column("Type", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
    }
    if cols.team {
        ui.table_setup_column("Team", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(ui.calc_text_size("Neutral")[0])));
    }
    theme::table_head(ui, &[]);
    Some(table)
}

fn instance_int(scene: &Scenario, kind: BlockKind, index: usize, field: &str) -> Option<i64> {
    scene.get(kind, index, field).ok().and_then(scenario_edit::Value::as_int)
}

fn instance_type(scene: &Scenario, kind: BlockKind, index: usize) -> Option<String> {
    use crate::app::kinds::{group_id, group_word};
    let int = |field| instance_int(scene, kind, index, field);
    match scene.object_tag(kind, index).filter(|r| !r.is_none()) {
        Some(r) => Some(scene.tag_name(r.id)
            .and_then(crate::app::tag_api::path_leaf)
            .or_else(|| group_word(r.group))
            .map(str::to_owned)
            .unwrap_or_else(|| group_id(r.group))),
        None if kind == BlockKind::NetgameFlags => int("type").map(|v| {
            scenario_edit::geometry::flag_type_name(v).map(str::to_owned).unwrap_or_else(|| format!("Flag {v}"))
        }),
        None if kind == BlockKind::StartingLocations => int("player type").map(|v| v.to_string()),
        None => None,
    }
}

pub(super) fn instance_columns(scene: &Scenario, kind: BlockKind, index: usize) -> (String, String) {
    let ty = instance_type(scene, kind, index).unwrap_or_else(|| "—".into());
    let team = match scene.block(kind).def.field("team").and_then(|_| instance_int(scene, kind, index, "team")) {
        Some(8) => "Neutral".into(),
        Some(raw) => raw.to_string(),
        None => "—".into(),
    };
    (ty, team)
}

pub(super) fn instance_name<'a>(scene: &'a Scenario, kind: BlockKind, index: usize, ty: &'a str) -> (&'a str, Option<String>) {
    if let Some(name) = crate::app::tag_api::placement_name(scene, kind, index) {
        (name, None)
    } else {
        let name = if ty == "—" { scene.block(kind).def.label } else { ty };
        (name, Some(format!("#{index}")))
    }
}

/// Fit the name and its index inside the Name cell. The suffix is painted
/// over the selectable so it shares the row's click, drag and context menu.
pub(super) fn instance_row(ui: &Ui, id: &str, name: &str, suffix: Option<&str>, dim: bool, selected: bool) -> bool {
    const GAP: f32 = 4.0;
    let [x, y] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0];
    let suffix = suffix.filter(|s| theme::caption_width(ui, s) + GAP < width);
    let reserve = suffix.map_or(0.0, |s| theme::caption_width(ui, s) + GAP);
    let text = super::controls::fit_text(ui, name, width - reserve);
    let _dim = dim.then(|| ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::DIM));
    let clicked = ui.selectable_config(format!("{text}###{id}"))
        .span_all_columns(true)
        .selected(selected)
        .allow_double_click(true)
        .build();
    if let Some(suffix) = suffix {
        let left = x + ui.calc_text_size(&text)[0] + GAP;
        if left + theme::caption_width(ui, suffix) <= x + width {
            theme::caption_text(ui, &theme::paint(), [left, y + 1.0], theme::FAINT, suffix);
        }
    }
    if text != name {
        ui.set_item_tooltip(name);
    }
    clicked
}

/// Searches match script names, palette paths, instance types and indices.
/// Whether the outliner's filter `query` names a placement row; the
/// viewport draws the rows it names filtered in (`viewport/gameplay.rs::filtered`).
pub(crate) fn placement_matches(query: &str, scene: &Scenario, kind: BlockKind, index: usize) -> bool {
    if query.is_empty() { return true; }
    let block = scene.block(kind).def.label;
    let name = label(scene, kind, index);
    let palette = scene.object_tag(kind, index).and_then(|r| scene.tag_name(r.id)).unwrap_or("");
    let ty = instance_type(scene, kind, index).unwrap_or_default();
    matches(query, block, &format!("{name} {palette} {ty}"), index)
}

/// The tag group every row shares, if they share one: the type a block's
/// rows stand for, which their chips then leave out.
pub fn common_group<G: PartialEq>(mut rows: impl Iterator<Item = Option<G>>) -> Option<G> {
    let first = rows.next()??;
    rows.all(|g| g.as_ref() == Some(&first)).then_some(first)
}

/// The shown rows folded by the tag each places, in first-seen order:
/// a tag placed many times is one fold. A row with no tag is a fold alone.
pub fn folds<K: Eq + std::hash::Hash + Copy>(shown: &[usize], tag: impl Fn(usize) -> Option<K>) -> Vec<(Option<K>, Vec<usize>)> {
    let mut out: Vec<(Option<K>, Vec<usize>)> = Vec::new();
    let mut at: std::collections::HashMap<K, usize> = std::collections::HashMap::new();
    for &i in shown {
        match tag(i) {
            Some(k) => match at.get(&k) {
                Some(&f) => out[f].1.push(i),
                None => {
                    at.insert(k, out.len());
                    out.push((Some(k), vec![i]));
                }
            },
            None => out.push((None, vec![i])),
        }
    }
    out
}

/// What a click on entry `(kind, index)` selects: Ctrl/Cmd adds or takes
/// it away, Shift takes the run from the primary selection to it (in the
/// same block, the shown entries only), anything else selects it alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Click {
    One((BlockKind, usize)),
    Toggle((BlockKind, usize)),
    Many(Vec<(BlockKind, usize)>),
}

pub fn click(
    entry: (BlockKind, usize),
    toggle: bool,
    range: bool,
    primary: Option<(BlockKind, usize)>,
    shown: &[usize],
) -> Click {
    if toggle {
        return Click::Toggle(entry);
    }
    match primary {
        Some((kind, from)) if range && kind == entry.0 => {
            let (lo, hi) = (from.min(entry.1), from.max(entry.1));
            let mut run: Vec<_> = shown
                .iter()
                .copied()
                .filter(|i| (lo..=hi).contains(i))
                .map(|i| (kind, i))
                .collect();
            // The clicked entry becomes the primary.
            run.retain(|e| *e != entry);
            run.insert(0, entry);
            Click::Many(run)
        }
        _ => Click::One(entry),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_keeps_its_text_and_leaves_a_narrow_rows_thumbnail_to_the_details() {
        let wide = [400, 225];
        // A side panel: 30 % of the row, its aspect kept.
        assert_eq!(thumb_size(300.0, Some(wide), 6.0), Some([90.0, 51.0]));
        // Never wider than 96 nor taller than 64.
        assert_eq!(thumb_size(900.0, Some(wide), 6.0), Some([96.0, 54.0]));
        assert_eq!(thumb_size(900.0, Some([100, 200]), 6.0), Some([32.0, 64.0]));
        // A row that would keep the text under 120 pt has no thumbnail.
        assert_eq!(thumb_size(179.0, Some(wide), 6.0), None);
        assert!(thumb_size(180.0, Some(wide), 6.0).is_some());
        assert_eq!(thumb_size(300.0, None, 6.0), None);
        assert_eq!(thumb_size(300.0, Some([0, 10]), 6.0), None);
    }

    #[test]
    fn a_long_description_shows_its_first_lines_and_says_it_was_cut() {
        let lines = |n: usize| (0..n).map(|i| format!("line {i}")).collect::<Vec<_>>();
        assert_eq!(clip_lines(lines(5), CARD_LINES), (lines(2), true));
        assert_eq!(clip_lines(lines(2), CARD_LINES), (lines(2), false));
        assert_eq!(clip_lines(Vec::new(), CARD_LINES), (Vec::new(), false));
    }

    #[test]
    fn the_details_picture_fits_the_width_and_never_grows() {
        assert_eq!(fit_picture(200.0, [400, 225], 180.0), [200.0, 113.0]);
        assert_eq!(fit_picture(900.0, [640, 360], 180.0), [320.0, 180.0]);
        assert_eq!(fit_picture(900.0, [50, 20], 180.0), [50.0, 20.0]);
    }

    #[test]
    fn a_narrow_block_keeps_its_whole_match_count() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut ctx, _fonts) = crate::context(None);
        ctx.font_atlas().try_claim_legacy_renderer().unwrap().build();
        ctx.io_mut().set_display_size([640.0, 480.0]);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        let ui = ctx.frame();
        ui.window("Outliner")
            .size([170.0, 220.0], dear_imgui_rs::Condition::Always)
            .build(|| {
                let glyph = theme::type_glyph::placement(BlockKind::NetgameEquipment).0;
                let label = block_heading(ui, "Netgame equipment", "19 of 75", glyph);
                assert!(label.ends_with("(19 of 75)"));
                assert!(ui.calc_text_size(&label)[0] + 28.0 + ui.calc_text_size(glyph)[0] <= ui.content_region_avail()[0]);
            });
        let _ = ctx.render_legacy();
    }

    #[test]
    fn a_narrow_instance_table_preserves_names_and_applicable_teams() {
        assert_eq!(Columns::for_width(162.0, false), Columns { ty: false, team: false });
        assert_eq!(Columns::for_width(162.0, true), Columns { ty: false, team: true });
        assert_eq!(Columns::for_width(232.0, false), Columns { ty: true, team: false });
        assert_eq!(Columns::for_width(232.0, true), Columns { ty: false, team: true });
        assert_eq!(Columns::for_width(270.0, true), Columns { ty: true, team: true });
    }

    #[test]
    fn objective_instances_show_the_maps_flag_type_and_team() {
        let (_dir, session) = crate::play::testing::session("hierarchy-cells");
        let s = session.scenario().unwrap();
        let flags = BlockKind::NetgameFlags;
        let (ty, team) = instance_columns(s, flags, 0);
        assert_eq!((ty.as_str(), team.as_str()), ("Bomb spawn", "1"));
        assert_eq!(instance_name(s, flags, 0, &ty), ("Bomb spawn", Some("#0".into())));
        assert!(placement_matches("bomb spawn #0", s, flags, 0));

        let weapons = BlockKind::Weapons;
        let (ty, team) = instance_columns(s, weapons, 0);
        let tag = s.object_tag(weapons, 0).unwrap();
        assert_eq!(Some(ty.as_str()), s.tag_name(tag.id).and_then(crate::app::tag_api::path_leaf));
        assert_eq!(team, "—");
        assert_eq!(instance_name(s, weapons, 0, &ty), ("nm", None));

        let equipment = BlockKind::NetgameEquipment;
        let (ty, _) = instance_columns(s, equipment, 0);
        assert_eq!(instance_name(s, equipment, 0, &ty), ("kit", Some("#0".into())));
    }

    #[test]
    fn every_word_must_match_somewhere() {
        assert!(matches("", "Weapons", "0: battle_rifle", 0));
        assert!(matches("rifle", "Weapons", "0: battle_rifle", 0));
        assert!(matches("WEAP rifle", "Weapons", "0: battle_rifle", 0));
        assert!(!matches("weap sniper", "Weapons", "0: battle_rifle", 0));
        assert!(matches("#12", "Netgame flags", "12", 12));
        assert!(!matches("#12", "Netgame flags", "3", 3));
    }

    #[test]
    fn one_tag_placed_many_times_folds_and_a_shared_type_is_the_blocks() {
        let tags = [Some(7), Some(7), None, Some(3), Some(7)];
        let f = folds(&[0, 1, 2, 3, 4], |i| tags[i]);
        assert_eq!(f, vec![(Some(7), vec![0, 1, 4]), (None, vec![2]), (Some(3), vec![3])]);
        assert_eq!(common_group([Some("eqip"), Some("eqip")].into_iter()), Some("eqip"));
        assert_eq!(common_group([Some("eqip"), Some("weap")].into_iter()), None);
        assert_eq!(common_group([Some("eqip"), None].into_iter()), None);
        assert_eq!(common_group(std::iter::empty::<Option<&str>>()), None);
    }

    #[test]
    fn clicks_select_one_toggle_or_take_a_run() {
        let w = |i| (BlockKind::Weapons, i);
        assert_eq!(click(w(3), false, false, Some(w(1)), &[]), Click::One(w(3)));
        assert_eq!(
            click(w(3), true, false, Some(w(1)), &[]),
            Click::Toggle(w(3))
        );
        // Shift: the run between, as shown (a filter hides 2).
        assert_eq!(
            click(w(4), false, true, Some(w(1)), &[0, 1, 3, 4, 5]),
            Click::Many(vec![w(4), w(1), w(3)])
        );
        // Upward too.
        assert_eq!(
            click(w(0), false, true, Some(w(2)), &[0, 1, 2]),
            Click::Many(vec![w(0), w(1), w(2)])
        );
        // Another block, or nothing selected: just the one.
        let s = (BlockKind::Scenery, 0);
        assert_eq!(click(s, false, true, Some(w(1)), &[0]), Click::One(s));
        assert_eq!(click(s, false, true, None, &[0]), Click::One(s));
    }
}
