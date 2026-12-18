//! The Map home's Outliner (docs/apps/studio/frame.md, "The Outliner"):
//! the level's card, the filter, then one pane that scrolls the **Level
//! details** and the placement tree (`outliner/tree.rs`). With something
//! selected, its Properties take the panel's lower part, a grip between
//! them; neither scrolls the panel itself. The placement list here is the
//! one Find placements shows (docs/apps/studio/editor-scenario.md, "The
//! level card").
use scenario_edit::{BlockKind, Scenario};

pub(super) use crate::app::{commands::placement_matches as matches, tag_api::placement_label as label};

pub(super) mod tree;

use dear_imgui_rs::{MouseCursor, StyleVar, Ui};
use crate::app::panel_state::Panel;
use crate::app::{Action, App};
use crate::theme::{self, icon};
use crate::ui::controls::{self, drawer};
use crate::viewport::Gpu;

/// The tree's share of the room it shares with Properties, until the grip
/// is dragged.
const TREE_SHARE: f32 = 0.38;
/// Preferred sizes when the side panel is tall enough for both.
const PROPS_PREFERRED: f32 = 280.0;
const TREE_ROWS: f32 = 5.0;
/// The parent supplies both outer insets. The tree rows touch, while
/// the six Properties rows have five gaps below the head and its rule.
const PROPS_MIN: f32 = theme::PANE_HEAD_H + 1.0 + theme::GAP
    + 6.0 * theme::ROW_H_COMPACT + 5.0 * theme::TIGHT;
const TREE_MIN: f32 = 3.0 * theme::ROW_H_COMPACT;
const GRIP: f32 = theme::GAP;
const FILTER: f32 = theme::CONTROL_H_COMPACT + theme::GAP;

/// Leave this much above the drawer for the Outliner and a selection.
pub(super) const SELECTED_MIN: f32 = theme::PANE_HEAD_H + 2.0 * theme::WINDOW_PADDING[1]
    + FILTER + TREE_MIN + GRIP + PROPS_MIN;

/// Keep the usual five rows until they would crowd out the six field rows.
fn split_height(avail: f32, share: f32) -> f32 {
    let tree = (avail - PROPS_MIN).clamp(TREE_MIN, TREE_ROWS * theme::ROW_H_COMPACT);
    let most = (avail - PROPS_PREFERRED).max(tree);
    (avail * share).clamp(tree, most).round()
}

impl super::Studio {
    /// The Outliner keeps the same scene selection and field transactions as the viewport.
    pub(super) fn scenario_panel(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, actions: &mut Vec<Action>) {
        let _compact = theme::density(ui, theme::Density::Compact);
        let selected = super::inspector::has_scene_pick(app);
        let mut folded = false;
        if app.halo1_view().is_none() {
            if let Some(c) = app.compare() {
                super::compare_banner(ui, c);
            }
            if app.session.scenario().is_some() {
                let full = THUMB_H_MAX + theme::GAP + FILTER + GRIP
                    + TREE_ROWS * theme::row_h() + PROPS_MIN;
                folded = selected && ui.content_region_avail()[1] < full;
                if !folded {
                    self.level_card(ui, app, gpu);
                    theme::gap_after_item(ui, theme::GAP);
                }
            }
            if !super::states::panel(ui, app, Panel::Scene) {
                return;
            }
            super::placement_filter(ui, app);
            theme::gap_after_item(ui, theme::GAP);
        }
        let avail = ui.content_region_avail()[1];
        let tree_h = if selected {
            split_height(avail - GRIP, self.outline[1].split.unwrap_or(TREE_SHARE))
        } else {
            avail.max(theme::row_h())
        };
        // The parent owns the inset. Keep its child windows flush with
        // the grip, restoring normal item spacing inside each pane.
        let _flush = ui.push_style_var(StyleVar::ItemSpacing([0.0; 2]));
        theme::fixed_pane(ui, "##placement-hierarchy", [0.0, tree_h], || {
            let _spacing = ui.push_style_var(StyleVar::ItemSpacing(theme::space().item_spacing));
            let _face = theme::panel_face(ui, false);
            super::interact::panel(ui, super::interact::Panel::Outliner);
            if app.halo1_view().is_none() && app.session.scenario().is_some() {
                self.level_details_fold(ui, app, gpu, folded);
            }
            // The World's pick and what is under it (`ui/world_pick.rs`).
            super::world_pick::outliner_rows(ui, app);
            self.placement_picker(ui, app, actions, true);
        });
        if !selected {
            return;
        }
        split_grip(ui, &mut self.outline[1], avail - GRIP);
        let height = ui.content_region_avail()[1].max(1.0);
        theme::fixed_pane(ui, "##outliner-properties", [0.0, height], || {
            let _spacing = ui.push_style_var(StyleVar::ItemSpacing(theme::space().item_spacing));
            let _face = theme::panel_face(ui, false);
            super::interact::panel(ui, super::interact::Panel::TagData);
            drawer::head(ui, "Properties", None).end();
            if let Some(view) = app.halo1_view() {
                self.halo1_inspector(ui, app, view);
            } else {
                super::inspector::draw(ui, &self.fonts, app, &mut self.inspector);
            }
        });
    }
}

/// The grip between the tree and Properties: a dragged grip moves the
/// split, kept for the session.
fn split_grip(ui: &Ui, state: &mut tree::TreeState, room: f32) {
    let w = ui.content_region_avail()[0].max(1.0);
    let [x, y] = ui.cursor_screen_pos();
    ui.invisible_button("##outliner-split", [w, GRIP]);
    let active = ui.is_item_active();
    let hot = active || ui.is_item_hovered();
    if hot {
        ui.set_mouse_cursor(Some(MouseCursor::ResizeNS));
        ui.set_item_tooltip("Drag to share the panel between the tree and Properties");
    }
    if active && room > 1.0 {
        let share = state.split.unwrap_or(TREE_SHARE);
        state.split = Some((share + ui.io().mouse_delta()[1] / room).clamp(0.1, 0.9));
    }
    let mid = (y + GRIP * 0.5).round() + 0.5;
    theme::splitter_line(&ui.get_window_draw_list(), [x, mid], [x + w, mid], hot, active);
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

/// A fact's words with its unit after the value (`204.0 MB`,
/// `1200 x 1200 x 630 wu`); a fact not read keeps its reason alone.
fn with_unit(value: Result<String, String>, unit: &str) -> Result<String, String> {
    value.map(|v| if unit.is_empty() { v } else { format!("{v} {unit}") })
}

impl super::Studio {
    /// The level's card: the thumbnail, the name in bold, one summary
    /// line (BSPs and faces) and the description's first
    /// [`CARD_LINES`] lines, whole on hover. A narrow row keeps the text
    /// and leaves the thumbnail to the details.
    fn level_card(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>) {
        let Some(map) = app.loaded_map().map(str::to_owned) else { return };
        let card = app.level_card().map(|c| (c.name.clone(), c.description.clone(), c.picture.clone()));
        let (name, description, picture) = card.unwrap_or_else(|| (map.clone(), String::new(), None));
        let summary = app.level_outline().summary();
        let gap = theme::EDGE;
        let avail = ui.content_region_avail()[0].max(1.0);
        let thumb = thumb_size(avail, picture.as_ref().map(|p| [p.width, p.height]), gap);
        let tex = match (thumb, &picture) {
            (Some(_), Some(pic)) => self.map_list.picture(gpu, "outliner-level", pic),
            _ => None,
        };
        if let (Some(size), Some(tex)) = (thumb, tex) {
            controls::media_image(ui, tex, size);
            ui.set_item_tooltip(&name);
            ui.same_line_with_spacing(0.0, gap);
        }
        let mut cut = false;
        ui.group(|| {
            let room = ui.content_region_avail()[0].max(1.0);
            {
                let _bold = ui.push_font(self.fonts.bold);
                let shown = theme::fit_key(ui, &name, room);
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
    }

    /// The **Level details** fold, the tree's first row: the picture when
    /// the card had no room for it, the whole description when the card
    /// cut it, the map's facts with their units after the values, and the
    /// file's facts (scenario path, checksum, game types) folded under them.
    fn level_details_fold(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, folded: bool) {
        let Some(map) = app.loaded_map().map(str::to_owned) else { return };
        let open = self.outline_details;
        let hit = {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([theme::space().item_spacing[0], 0.0]));
            drawer::Row::new("Level details###outliner-level-details", "Level details")
                .glyph(icon::MAP, theme::DIM)
                .fold(open)
                .meta(if open { "" } else { "size, scripts, file" }, theme::FAINT)
                .draw(ui)
        };
        if hit.clicked {
            self.outline_details = !open;
        }
        if !open {
            return;
        }
        if folded {
            self.level_card(ui, app, gpu);
        }
        let indent = theme::GROUP_GAP;
        ui.indent_by(indent);
        let card = app.level_card().map(|c| (c.description.clone(), c.picture.clone()));
        let (description, picture) = card.unwrap_or_default();
        let avail = ui.content_region_avail()[0].max(1.0);
        let had_thumb = thumb_size(avail + indent, picture.as_ref().map(|p| [p.width, p.height]), theme::EDGE).is_some();
        if let Some(pic) = picture.filter(|_| !had_thumb)
            && let Some(tex) = self.map_list.picture(gpu, "outliner-level", &pic)
        {
            controls::media_image(ui, tex, fit_picture(avail, [pic.width, pic.height], PICTURE_H_MAX));
        }
        let room = avail;
        let wrapped = controls::wrap_value(&description, room, |s| ui.calc_text_size(s)[0]);
        if wrapped.len() > CARD_LINES {
            let _ink = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::DIM);
            ui.text_wrapped(&description);
        }
        let rev = app.session.world_rev();
        if self.map_facts.as_ref().is_none_or(|(m, r, _)| m != &map || *r != rev) {
            self.map_facts = Some((map.clone(), rev, app.map_facts()));
        }
        let counts = app.level_counts();
        let facts = self.map_facts.as_ref().and_then(|(_, _, f)| f.as_ref());
        // A value not read is dim, and says why.
        let header = |read: Option<String>| read.ok_or_else(|| "Not read: the map file did not open".to_owned());
        let rows: [(&str, Result<String, String>); 6] = [
            ("Size", with_unit(header(facts.map(|f| f.megabytes())), "MB")),
            ("Dimensions", with_unit(counts.size.map(|_| counts.size_words()).ok_or_else(|| counts.size_words()), "wu")),
            ("BSPs", Ok(counts.bsps.to_string())),
            ("Faces", Ok(theme::thousands(counts.faces))),
            ("Scripts", counts.scripts.map(|_| counts.scripts_words()).ok_or_else(|| counts.scripts_words())),
            ("Cinematics", counts.cinematics.map(|_| counts.cinematics_words()).ok_or_else(|| counts.cinematics_words())),
        ];
        let file: [(&str, Result<String, String>); 3] = [
            ("Scenario", header(facts.map(|f| f.scenario_path.clone()))),
            ("Checksum", header(facts.map(|f| f.checksum_hex()))),
            ("Game types", header(facts.map(|f| match f.game_types.as_slice() {
                [] => "None: no game type's markers are placed".to_owned(),
                types => types.join(", "),
            }))),
        ];
        let labels: Vec<(&str, &str)> = rows.iter().chain(&file).map(|(l, _)| (*l, "")).collect();
        let column = controls::section_column(ui, &labels);
        let fact = |label: &str, value: &Result<String, String>| match value {
            Ok(v) => controls::fact_row(ui, label, "", v, column, None),
            Err(why) => controls::fact_row(ui, label, "", why, column, Some(theme::DIM)),
        };
        for (label, value) in &rows {
            fact(label, value);
        }
        if theme::fold(ui, "File###outliner-level-file", false) {
            for (label, value) in &file {
                fact(label, value);
            }
        }
        // Which BSP the game draws, read back from it, and the switch.
        super::areas::level_details_row(ui, app);
        ui.unindent_by(indent);
        theme::gap_after_item(ui, theme::GAP);
    }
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

/// Fit the name and its index inside the Name cell. The suffix is painted
/// over the selectable so it shares the row's click, drag and context menu.
pub(super) fn instance_row(ui: &Ui, id: &str, name: &str, suffix: Option<&str>, dim: bool, selected: bool) -> bool {
    const GAP: f32 = 4.0;
    let [x, y] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0];
    let suffix = suffix.filter(|s| theme::caption_width(ui, s) + GAP < width);
    let reserve = suffix.map_or(0.0, |s| theme::caption_width(ui, s) + GAP);
    let text = theme::fit_key(ui, name, width - reserve);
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
        assert_eq!(thumb_size(300.0, Some(wide), theme::EDGE), Some([90.0, 51.0]));
        // Never wider than 96 nor taller than 64.
        assert_eq!(thumb_size(900.0, Some(wide), theme::EDGE), Some([96.0, 54.0]));
        assert_eq!(thumb_size(900.0, Some([100, 200]), theme::EDGE), Some([32.0, 64.0]));
        // A row that would keep the text under 120 pt has no thumbnail.
        assert_eq!(thumb_size(188.0, Some(wide), theme::EDGE), None);
        assert!(thumb_size(189.0, Some(wide), theme::EDGE).is_some());
        assert_eq!(thumb_size(300.0, None, theme::EDGE), None);
        assert_eq!(thumb_size(300.0, Some([0, 10]), theme::EDGE), None);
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
    fn long_placement_and_tag_names_keep_their_distinctive_ends() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut ctx, _fonts) = crate::context(None);
        ctx.font_atlas().try_claim_legacy_renderer().unwrap().build();
        ctx.io_mut().set_display_size([640.0, 480.0]);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        let ui = ctx.frame();
        ui.window("Outliner").size([300.0, 200.0], dear_imgui_rs::Condition::Always).build(|| {
            // The meta of a tree row is cut by `theme::fit_key`: two tags
            // that differ only at their end still differ when cut.
            let (a, b) = ("cov_fleet_ships_rest_delta_a", "cov_fleet_ships_rest_delta_b");
            let room = ui.calc_text_size(a)[0] * 0.6;
            let (ca, cb) = (theme::fit_key(ui, a, room), theme::fit_key(ui, b, room));
            assert!(ca.contains(theme::ELLIPSIS), "{ca}");
            assert!(ca.ends_with("_a") && cb.ends_with("_b"), "{ca} {cb}");
            assert!(ui.calc_text_size(&ca)[0] <= room);
            // The plain cut loses the end, which is why rows do not use it.
            assert_eq!(theme::fit(ui, a, room), theme::fit(ui, b, room));
            assert_eq!(theme::fit_key(ui, "bubbles", 400.0), "bubbles");
            for suffix in ["_lower", "_upper"] {
                let name = format!("plasma_screen{suffix}");
                let shown = theme::fit_key(ui, &name, 72.0);
                assert!(shown.contains(theme::ELLIPSIS) && shown.ends_with(suffix), "{shown}");
                assert!(ui.calc_text_size(&shown)[0] <= 72.0);
            }
        });
        let _ = ctx.render_legacy();
    }

    #[test]
    fn properties_keep_a_readable_height_and_the_tree_its_rows() {
        assert_eq!((TREE_MIN, PROPS_MIN, SELECTED_MIN), (66.0, 217.0, 393.0));
        // The default share, with room for both.
        assert_eq!(split_height(1000.0, 0.38), 380.0);
        // Dragged down: Properties keep their least.
        assert_eq!(split_height(1000.0, 0.9), 720.0);
        // Dragged up: the tree keeps its rows.
        assert_eq!(split_height(1000.0, 0.05), 110.0);
        // A short panel: the share, short of Properties' least.
        assert_eq!(split_height(500.0, 0.38), 190.0);
        // Even a dragged grip leaves the head and six rows above the drawer.
        for room in [TREE_MIN + PROPS_MIN, 300.0, 320.0] {
            let tree = split_height(room, 0.9);
            assert!(tree >= TREE_MIN && room - tree >= PROPS_MIN);
        }
    }

    #[test]
    fn objective_instances_show_the_maps_flag_type_and_team() {
        let (_dir, session) = crate::play::testing::session("hierarchy-cells");
        let s = session.scenario().unwrap();
        let flags = BlockKind::NetgameFlags;
        let (ty, team) = instance_columns(s, flags, 0);
        assert_eq!((ty.as_str(), team.as_str()), ("Bomb spawn", "1"));
        assert!(placement_matches("bomb spawn #0", s, flags, 0));

        let weapons = BlockKind::Weapons;
        let (ty, team) = instance_columns(s, weapons, 0);
        let tag = s.object_tag(weapons, 0).unwrap();
        assert_eq!(Some(ty.as_str()), s.tag_name(tag.id).and_then(crate::app::tag_api::path_leaf));
        assert_eq!(team, "—");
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
    fn one_tag_placed_many_times_folds_and_a_named_placement_keeps_its_row() {
        let tags = [Some(7), Some(7), None, Some(3), Some(7)];
        let f = folds(&[0, 1, 2, 3, 4], |i| tags[i]);
        assert_eq!(f, vec![(Some(7), vec![0, 1, 4]), (None, vec![2]), (Some(3), vec![3])]);
        // The tree folds only unnamed placements (a named one has no key),
        // so fleet01 and fleet02 keep their rows beside the fold.
        let named = [false, true, false, false, false];
        let f = folds(&[0, 1, 2, 3, 4], |i| tags[i].filter(|_| !named[i]));
        assert_eq!(f, vec![(Some(7), vec![0, 4]), (None, vec![1]), (None, vec![2]), (Some(3), vec![3])]);
        // A filter folds what it shows: one match left is a row alone.
        assert_eq!(folds(&[4], |i| tags[i]), vec![(Some(7), vec![4])]);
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
