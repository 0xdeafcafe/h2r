//! The Map home's Outliner (the scenario's placements, then the
//! selection's Properties) and the placement list shared with Find placements.
use scenario_edit::{BlockKind, Scenario};

pub(super) use crate::app::{commands::placement_matches as matches, tag_api::placement_label as label};

use dear_imgui_rs::{TableColumnFlags, TableColumnWidth, TableFlags, Ui};
use crate::app::{Action, App};
use crate::theme;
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
        // Keep the placement filter in reach. Reading the level card, script
        // table and cinematic rows is only useful while the details are open.
        if app.session.scenario().is_some() && theme::fold(ui, "Level details##outliner-level-details", false) {
            self.map_header(ui, app, gpu);
            level_facts(ui, app);
        }
        let selected = app.session.selected().is_some() || app.session.selected_volume().is_some()
            || app.session.selected_surface().is_some() || app.session.selected_nav().is_some();
        if selected {
            super::interact::panel(ui, super::interact::Panel::Fields);
        }
        self.placement_picker(ui, app, actions, true);
        if selected {
            theme::group_header(ui, "Properties");
            super::inspector::draw(ui, &self.fonts, app, &mut self.inspector);
        }
        super::tool_options::placement_group(ui, app, &mut self.viewport);
        super::place_tools::section(ui, app);
        super::modeling::section(ui, app, &mut self.modeling, gpu, &mut self.map_list, actions);
    }
}

impl super::Studio {
    /// The level's name, picture and description, then the map's own
    /// facts. Read from the map's header and card, kept until the level or
    /// its edits change (`app.session.world_rev`).
    fn map_header(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>) {
        let Some(map) = app.loaded_map().map(str::to_owned) else { return };
        let rev = app.session.world_rev();
        if self.map_facts.as_ref().is_none_or(|(m, r, _)| *m != map || *r != rev) {
            self.map_facts = Some((map.clone(), rev, app.map_facts()));
        }
        let card = app.level_card().map(|c| (c.name.clone(), c.description.clone(), c.picture.clone()));
        let (name, description, picture) = card.unwrap_or_else(|| (map.clone(), String::new(), None));
        if let Some(pic) = picture
            && let Some(tex) = self.map_list.picture(gpu, "outliner-level", &pic)
        {
            let fit = (ui.content_region_avail()[0] / pic.width.max(1) as f32).min(1.0);
            ui.image(tex, [pic.width as f32 * fit, pic.height as f32 * fit]);
        }
        theme::bold_text(ui, &self.fonts, &name);
        if !description.is_empty() {
            ui.text_disabled(crate::ui::controls::fit_text(ui, &description, ui.content_region_avail()[0]));
            if ui.is_item_hovered() {
                ui.set_item_tooltip(&description);
            }
        }
        let Some((_, _, Some(facts))) = &self.map_facts else { return };
        ui.spacing();
        theme::kv(ui, "Scenario", &facts.scenario_path);
        theme::kv(ui, "Size", &format!("{:.1} MB", f64::from(facts.size) / (1024.0 * 1024.0)));
        theme::kv(ui, "Checksum", &format!("{:08X}", facts.checksum));
        if !facts.game_types.is_empty() {
            theme::kv(ui, "Game types", &facts.game_types.join(", "));
        }
        ui.spacing();
    }
}

fn level_facts(ui: &Ui, app: &mut App) {
    app.sync_cinematics();
    let groups = app.bsp_groups();
    let faces: usize = groups.iter().map(|g| g.faces()).sum();
    let mut bounds = scenario_edit::geometry::Bounds::EMPTY;
    for geom in app.bsp_geoms().iter().filter(|g| !g.is_empty()) {
        bounds.add(geom.min);
        bounds.add(geom.max);
    }
    let size = if !bounds.is_empty() {
        let [x, y, z] = std::array::from_fn(|i| bounds.max[i] - bounds.min[i]);
        format!("{x:.0} × {y:.0} × {z:.0} wu")
    } else {
        "Size unavailable".into()
    };
    theme::kv(ui, "BSPs", &groups.len().to_string());
    ui.text_disabled(format!("{size}   ·   {faces} faces"));
    let count = |n: Option<usize>, noun: &str| match n {
        Some(1) => format!("1 {noun}"),
        Some(n) => format!("{n} {noun}s"),
        None => format!("{noun}s unavailable"),
    };
    let scripts = app.scripts_loaded().ok().map(|l| l.entries.iter().filter(|e| e.kind != "global").count());
    let cinematics = app.cinematics.rows.as_ref().and_then(|r| r.as_ref().ok()).map(Vec::len);
    ui.text_disabled(format!("{}   ·   {}", count(scripts, "script"), count(cinematics, "cinematic")));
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

pub(super) fn instance_table(ui: &Ui, count: usize, cols: Columns) -> Option<impl Drop + '_> {
    let height = table_height(ui, count.min(6));
    let n = 1 + usize::from(cols.ty) + usize::from(cols.team);
    let table = ui.begin_table_with_sizing("##instances", n, TableFlags::SCROLL_Y, [0.0, height], 0.0)?;
    ui.table_setup_column("Name", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.3)));
    if cols.ty {
        ui.table_setup_column("Type", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
    }
    if cols.team {
        ui.table_setup_column("Team", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(ui.calc_text_size("Neutral")[0])));
    }
    ui.table_setup_scroll_freeze(0, 1);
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
