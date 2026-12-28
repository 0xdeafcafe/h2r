//! The Map home's Outliner (docs/apps/studio/frame.md, "The Level pane"):
//! the level's card, the filter, then one pane that scrolls the **Level
//! details** and the placement tree (`outliner/tree.rs`). With something
//! selected, its Properties take the panel's lower part, a grip between
//! them; neither scrolls the panel itself. The placement list here is the
//! one Find placements shows (docs/apps/studio/editor-scenario.md, "The
//! level card").
mod rows;
pub(super) mod tree;
pub use rows::{Click, click, folds};
pub(crate) use rows::placement_matches;
pub(super) use rows::{instance_columns, matches};

use crate::ui::kit::words;
use dear_imgui_rs::{StyleVar, Ui};
use crate::app::panel_state::Panel;
use crate::app::{Action, App};
use crate::theme::{self, icon};
use crate::ui::kit::drawer;
use crate::ui::kit::{pane::Splitter, tips, tokens::{size, space}};
use crate::viewport::Gpu;

/// The tree's share of the room it shares with Properties, until the grip
/// is dragged.
const TREE_SHARE: f32 = 0.38;
/// Preferred sizes when the side panel is tall enough for both.
const PROPS_PREFERRED: f32 = 280.0;
const TREE_ROWS: f32 = 5.0;
/// The parent supplies both outer insets. The tree rows touch, while
/// the six Properties rows have five gaps below the head and its rule.
#[inline(always)]
fn props_min() -> f32 {
    let space = crate::ui::kit::tokens::density::space();
    theme::PANE_HEAD_H + 1.0 + space.section_gap + 6.0 * space.row_h + 5.0 * space.item_spacing[1]
}

const GRIP: f32 = size::PANE_GAP;

/// Keep the usual five rows until they would crowd out the six field rows.
fn split_height(avail: f32, share: f32) -> f32 {
    let tree = (avail - props_min()).clamp(3.0 * crate::ui::kit::tokens::density::row_h(), TREE_ROWS * crate::ui::kit::tokens::density::row_h());
    let most = (avail - PROPS_PREFERRED).max(tree);
    (avail * share).clamp(tree, most).round()
}

impl super::Studio {
    /// The Outliner keeps the same scene selection and field transactions as the viewport.
    pub(super) fn scenario_panel(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, actions: &mut Vec<Action>) {
        let _compact = crate::ui::kit::tokens::density::density(ui, crate::ui::kit::tokens::density::Density::Compact);
        let gap = crate::ui::kit::tokens::density::space().section_gap;
        let selected = app.halo1_view().is_some() && app.session.selected().is_some();
        let mut folded = false;
        if app.halo1_view().is_none() {
            if let Some(c) = app.compare() {
                super::compare_banner(ui, c);
            }
            if app.session.scenario().is_some() {
                let full = THUMB_H_MAX + gap + crate::ui::kit::tokens::density::control_h() + gap + GRIP
                    + TREE_ROWS * crate::ui::kit::tokens::density::row_h() + props_min();
                folded = selected && ui.content_region_avail()[1] < full;
                if !folded {
                    self.level_card(ui, app, gpu);
                    crate::ui::kit::words::gap_after_item(ui, gap);
                }
            }
            if !super::states::panel(ui, app, Panel::Scene) {
                return;
            }
            super::placement_filter(ui, app);
            crate::ui::kit::words::gap_after_item(ui, gap);
        }
        let avail = ui.content_region_avail()[1];
        let tree_h = if selected {
            split_height(avail - GRIP, self.outline[1].split.unwrap_or(TREE_SHARE))
        } else {
            avail.max(crate::ui::kit::tokens::density::row_h())
        };
        // The parent owns the inset. Keep its child windows flush with
        // the grip, restoring normal item spacing inside each pane.
        let _flush = ui.push_style_var(StyleVar::ItemSpacing([0.0; 2]));
        crate::ui::kit::pane::window::fixed(ui, "##placement-hierarchy", [0.0, tree_h], || {
            let _spacing = ui.push_style_var(StyleVar::ItemSpacing(crate::ui::kit::tokens::density::space().item_spacing));
            let _face = crate::ui::kit::pane::window::face(ui);
            super::interact::panel(ui, super::interact::Panel::Outliner);
            if app.halo1_view().is_none() && app.session.scenario().is_some() {
                self.level_details_fold(ui, app, gpu, folded);
            }
            self.placement_picker(ui, app, actions, true);
        });
        if !selected {
            return;
        }
        split_grip(ui, &mut self.outline[1], avail - GRIP);
        let height = ui.content_region_avail()[1].max(1.0);
        crate::ui::kit::pane::window::fixed(ui, "##outliner-properties", [0.0, height], || {
            let _spacing = ui.push_style_var(StyleVar::ItemSpacing(crate::ui::kit::tokens::density::space().item_spacing));
            let _face = crate::ui::kit::pane::window::face(ui);
            super::interact::panel(ui, super::interact::Panel::TagData);
            drawer::head(ui, "Properties");
            if let Some(view) = app.halo1_view() {
                self.halo1_inspector(ui, app, view);
            }
        });
    }
}

/// The grip between the tree and Properties: a dragged grip moves the
/// split, kept for the session.
fn split_grip(ui: &Ui, state: &mut tree::TreeState, room: f32) {
    let room = room.max(1.0);
    let mut height = state.split.unwrap_or(TREE_SHARE) * room;
    let splitter = Splitter {
        id: "outliner-split",
        upright: false,
        length: ui.content_region_avail()[0].max(1.0),
        after: false,
        usual: &[room * TREE_SHARE],
        ends: [room * 0.1, room * 0.9],
    };
    if splitter.show(ui, &mut height) {
        state.split = Some(height / room);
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
        let gap = space::edge();
        let avail = ui.content_region_avail()[0].max(1.0);
        let thumb = thumb_size(avail, picture.as_ref().map(|p| [p.width, p.height]), gap);
        let tex = match (thumb, &picture) {
            (Some(_), Some(pic)) => self.map_list.picture(gpu, "outliner-level", pic),
            _ => None,
        };
        let mut cut = false;
        crate::ui::kit::bar::action_group_spaced(ui, gap, |row| {
            let mut room = avail;
            if let (Some(size), Some(tex)) = (thumb, tex) {
                row.item(size[0], |ui| {
                    crate::ui::kit::tile::media_image(ui, tex, size);
                    tips::says(ui, &name);
                });
                room -= size[0] + gap;
            }
            row.item(room, |ui| ui.group(|| {
                let room = ui.content_region_avail()[0].max(1.0);
                {
                    let _bold = ui.push_font(self.fonts.bold);
                    let shown = crate::ui::kit::words::fit_key(ui, &name, room);
                    words::body(ui, &shown);
                    if shown != name {
                        tips::says(ui, &name);
                    }
                }
                crate::ui::kit::words::caption_label(ui, &crate::ui::kit::overlay::fit_text(ui, &summary, room));
                if !description.is_empty() {
                    let lines = crate::ui::kit::form::layout::wrap_value(&description, room, |s| ui.calc_text_size(s)[0]);
                    let (lines, more) = clip_lines(lines, CARD_LINES);
                    cut = more;
                    let last = lines.len().saturating_sub(1);
                    for (i, line) in lines.iter().enumerate() {
                        let line = if more && i == last { crate::ui::kit::words::fit(ui, &format!("{line}{}", theme::ELLIPSIS), room) } else { line.clone() };
                        words::coloured(ui, theme::DIM, &line);
                    }
                }
            }));
        });
        if cut {
            tips::says(ui, &description);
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
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([crate::ui::kit::tokens::density::space().item_spacing[0], 0.0]));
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
        let indent = crate::ui::kit::tokens::density::space().indent_spacing;
        ui.indent_by(indent);
        let card = app.level_card().map(|c| (c.description.clone(), c.picture.clone()));
        let (description, picture) = card.unwrap_or_default();
        let avail = ui.content_region_avail()[0].max(1.0);
        let had_thumb = thumb_size(avail + indent, picture.as_ref().map(|p| [p.width, p.height]), theme::EDGE).is_some();
        if let Some(pic) = picture.filter(|_| !had_thumb)
            && let Some(tex) = self.map_list.picture(gpu, "outliner-level", &pic)
        {
            crate::ui::kit::tile::media_image(ui, tex, fit_picture(avail, [pic.width, pic.height], PICTURE_H_MAX));
        }
        let room = avail;
        let wrapped = crate::ui::kit::form::layout::wrap_value(&description, room, |s| ui.calc_text_size(s)[0]);
        if wrapped.len() > CARD_LINES {
            let _ink = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::look_colour(theme::DIM));
            words::wrapped(ui, &description);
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
            ("Faces", Ok(crate::ui::kit::words::thousands(counts.faces))),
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
        let column = crate::ui::kit::form::layout::section_column(ui, &labels);
        let fact = |label: &str, value: &Result<String, String>| match value {
            Ok(v) => crate::ui::kit::form::layout::fact_row(ui, label, "", v, column, None),
            Err(why) => crate::ui::kit::form::layout::fact_row(ui, label, "", why, column, Some(theme::DIM)),
        };
        for (label, value) in &rows {
            fact(label, value);
        }
        if crate::ui::kit::disclosure::fold(ui, "File###outliner-level-file", false) {
            for (label, value) in &file {
                fact(label, value);
            }
        }
        // Which BSP the game draws, read back from it, and the switch.
        super::areas::level_details_row(ui, app);
        ui.unindent_by(indent);
        crate::ui::kit::words::gap_after_item(ui, crate::ui::kit::tokens::density::space().section_gap);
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
            // The meta of a tree row is cut by `crate::ui::kit::words::fit_key`: two tags
            // that differ only at their end still differ when cut.
            let (a, b) = ("cov_fleet_ships_rest_delta_a", "cov_fleet_ships_rest_delta_b");
            let room = ui.calc_text_size(a)[0] * 0.6;
            let (ca, cb) = (crate::ui::kit::words::fit_key(ui, a, room), crate::ui::kit::words::fit_key(ui, b, room));
            assert!(ca.contains(theme::ELLIPSIS), "{ca}");
            assert!(ca.ends_with("_a") && cb.ends_with("_b"), "{ca} {cb}");
            assert!(ui.calc_text_size(&ca)[0] <= room);
            // The plain cut loses the end, which is why rows do not use it.
            assert_eq!(crate::ui::kit::words::fit(ui, a, room), crate::ui::kit::words::fit(ui, b, room));
            assert_eq!(crate::ui::kit::words::fit_key(ui, "bubbles", 400.0), "bubbles");
            for suffix in ["_lower", "_upper"] {
                let name = format!("plasma_screen{suffix}");
                let shown = crate::ui::kit::words::fit_key(ui, &name, 72.0);
                assert!(shown.contains(theme::ELLIPSIS) && shown.ends_with(suffix), "{shown}");
                assert!(ui.calc_text_size(&shown)[0] <= 72.0);
            }
        });
        let _ = ctx.render_legacy();
    }

    #[test]
    fn properties_keep_a_readable_height_and_the_tree_its_rows() {
        let tree_min = 3.0 * crate::ui::kit::tokens::density::row_h();
        assert_eq!((tree_min, props_min()), (60.0, 205.0));
        // The default share, with room for both.
        assert_eq!(split_height(1000.0, 0.38), 380.0);
        // Dragged down: Properties keep their least.
        assert_eq!(split_height(1000.0, 0.9), 720.0);
        // Dragged up: the tree keeps its rows.
        assert_eq!(split_height(1000.0, 0.05), 100.0);
        // A short panel: the share, short of Properties' least.
        assert_eq!(split_height(500.0, 0.38), 190.0);
        // Even a dragged grip leaves the head and six rows above the drawer.
        for room in [tree_min + props_min(), 300.0, 320.0] {
            let tree = split_height(room, 0.9);
            assert!(tree >= tree_min && room - tree >= props_min());
        }
    }
}
