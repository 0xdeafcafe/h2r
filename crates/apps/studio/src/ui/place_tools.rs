//! The Scatter and Launcher sections of the World toolbar's Add placement
//! list (docs/apps/studio/editor-scenario.md, "Scatter" and "Launchers"),
//! under the placeable kinds, laid out as icon strips, bars and badges
//! (docs/apps/studio/design-standards.md, "Visual tools"): a number is set
//! by dragging a bar, or on the level. The state and the writes are
//! `app::place_tools`; the viewport draws the area, the points and the arc
//! (`viewport::place_tools`). `place.scatter` and `place.launcher` run
//! the same functions.

use crate::ui::kit::{bar, words};
use dear_imgui_rs::Ui;
use scenario_edit::{BlockKind, Role};

use crate::ui::kit::tools::Mark;
use crate::ui::kit::tools::ToolItem;
use crate::app::App;
use crate::app::place_tools::{AreaKind, Item};
use crate::{theme::{self, icon}, ui::kit::button::ButtonKind, ui::kit::number::ValueBar};
use crate::ui::kit::tips;
use crate::viewport::launch::{self, Axis};
use crate::viewport::scatter::{self, Yaw};

/// The blocks a scatter offers, in the order the list shows them.
pub const SCATTER_BLOCKS: [BlockKind; 9] = [
    BlockKind::Scenery,
    BlockKind::Crates,
    BlockKind::Weapons,
    BlockKind::Equipment,
    BlockKind::Vehicles,
    BlockKind::Machines,
    BlockKind::Creatures,
    BlockKind::StartingLocations,
    BlockKind::NetgameEquipment,
];

/// A bar of the small kind: two sit side by side in the pane.
const BAR: f32 = 120.0;
/// A bar that is the section's one main amount.
const WIDE_BAR: f32 = 160.0;

/// Both sections, folded at rest.
pub(super) fn section(ui: &Ui, app: &mut App) {
    if app.session.scenario().is_none() {
        return;
    }
    if crate::ui::kit::disclosure::fold(ui, "Scatter", false) {
        scatter_section(ui, app);
    }
    if crate::ui::kit::disclosure::fold(ui, "Launcher", false) {
        launcher_section(ui, app);
    }
}

/// A block's glyph: its type's, as the type table gives it.
pub(super) fn block_mark(block: BlockKind) -> Mark {
    Mark::Font(match block {
        BlockKind::Scenery => icon::MOUNTAIN,
        BlockKind::Crates => icon::BOX,
        BlockKind::Weapons => icon::SWORDS,
        BlockKind::Equipment => icon::SHIELD,
        BlockKind::Vehicles => icon::CAR,
        BlockKind::Machines => icon::COG,
        // The bundled icons have no animal, and the people are the spawns'.
        BlockKind::Creatures => icon::SPARKLES,
        BlockKind::StartingLocations => icon::USERS,
        BlockKind::NetgameEquipment => icon::ZAP,
        _ => icon::BOX,
    })
}

/// An area kind's glyph.
fn area_mark(kind: AreaKind) -> Mark {
    Mark::Font(match kind {
        AreaKind::Box => icon::BOX,
        AreaKind::Circle => icon::CROSSHAIR,
        AreaKind::Volume => icon::LAYERS,
        AreaKind::Flag => icon::FLAG,
        AreaKind::Brush => icon::PALETTE,
    })
}

/// An area kind's tooltip: its name, then how it is made.
fn area_tip(kind: AreaKind) -> String {
    let how = match kind {
        AreaKind::Box => "drag a box on the level",
        AreaKind::Circle => "drag a circle out from its centre",
        AreaKind::Volume => "a trigger volume's box",
        AreaKind::Flag => "a netgame flag's area",
        AreaKind::Brush => "paint along a drag, each stroke one undo step",
    };
    format!("{}: {how}", kind.label())
}

/// What entry `i` of `block`'s palette is called.
pub(super) fn palette_name(app: &App, block: BlockKind, i: usize) -> String {
    let Some(s) = app.session.scenario() else { return format!("{i}") };
    s.block(block)
        .palette
        .get(i)
        .and_then(|r| s.tag_name(r.id))
        .map_or_else(|| format!("item {i}"), str::to_owned)
}

/// How many trigger volumes or netgame flags a scatter area can name.
fn source_count(app: &App, kind: AreaKind) -> usize {
    match kind {
        AreaKind::Volume => app.session.volumes().map_or(0, |v| v.triggers.len()),
        _ => app.session.scenario().map_or(0, |s| s.block(BlockKind::NetgameFlags).len()),
    }
}

/// Continue the line when a control `width` wide still fits, else the next.
fn flow(ui: &Ui, width: f32) {
    crate::ui::kit::bar::same_line_with_room(ui, width + ui.clone_style().item_spacing()[0]);
}

fn scatter_section(ui: &Ui, app: &mut App) {
    let _density = crate::ui::kit::tokens::density::density(ui, crate::ui::kit::tokens::density::Density::Compact);
    let mut tool = app.place_tools.scatter.clone();

    // The strip: show, the area's kind, random yaw.
    crate::ui::kit::tools::icon_toggle(ui, Mark::Font(icon::EYE), "scatter-show", "Show the area and its points on the level", &mut tool.armed);
    crate::ui::kit::bar::strip_rule(ui);
    let areas: Vec<ToolItem> = AreaKind::ALL
        .iter()
        .enumerate()
        .map(|(i, k)| ToolItem::new(area_mark(*k), format!("scatter-area-{i}"), area_tip(*k)).on(*k == tool.kind))
        .collect();
    if let Some(i) = crate::ui::kit::tools::icon_modes(ui, &areas) {
        tool.kind = AreaKind::ALL[i];
        tool.region = None;
    }
    crate::ui::kit::bar::strip_rule(ui);
    let mut random = tool.spec.yaw == Yaw::Random;
    if crate::ui::kit::tools::icon_toggle(ui, Mark::Font(icon::ROTATE), "scatter-yaw", "Random yaw: each point turns at random", &mut random) {
        tool.spec.yaw = if random { Yaw::Random } else { Yaw::Fixed(0.0) };
    }

    // The area: drawn on the level, or one of the map's own.
    match tool.kind {
        AreaKind::Box | AreaKind::Circle => {
            words::muted(ui, if tool.region.is_some() { "Drag on the level to draw it again" } else { "Drag on the level to draw it" });
        }
        AreaKind::Brush => {
            let bar = ValueBar { label: "Brush", lo: 0.25, hi: 25.0, decimals: 2, unit: "wu" };
            tips::told(ui, crate::ui::kit::number::value_bar(ui, "scatter-brush", &mut tool.brush.radius, WIDE_BAR, bar), "How far the brush reaches from its centre");
            words::muted(ui, "Paint on the level; Esc drops the stroke");
            // Things given to the brush are laid in place of the item below.
            let things = tool.brush.pieces.len();
            if things > 0 {
                let words = format!("It lays {things} things from the palettes");
                bar::action_group(ui, |row| {
                    row.item(ui.calc_text_size(&words)[0], |ui| words::muted(ui, &words));
                    if row.action_off("One thing", "scatter-brush-one", None) {
                        tool.brush.pieces.clear();
                    }
                    tips::says(ui, "Lay the item below instead");
                });
            }
        }
        AreaKind::Volume | AreaKind::Flag => {
            let (noun, none) = if tool.kind == AreaKind::Volume {
                ("Volume", "This scenario has no trigger volumes")
            } else {
                ("Flag", "This scenario has no netgame flags")
            };
            let n = source_count(app, tool.kind);
            if n == 0 {
                words::muted(ui, none);
            } else {
                let mut i = tool.source.min(n - 1) as u32;
                bar::action_group(ui, |row| {
                    if row.item(BAR, |ui| tips::told(ui, crate::ui::kit::adjust::count_bar(ui, "scatter-source", noun, &mut i, 0, (n - 1) as u32, BAR), format!("Which {} of the level to fill, by its number", noun.to_lowercase()))) {
                        tool.source = i as usize;
                    }
                    if tips::told(ui, row.action_off("Use", "scatter-use", None), "Takes that one as the area to fill") {
                        let r = if tool.kind == AreaKind::Volume { app.scatter_volume(tool.source) } else { app.scatter_flag(tool.source) };
                        match r {
                            Ok(region) => tool.region = Some(region),
                            Err(e) => app.error(e),
                        }
                    }
                });
            }
        }
    }

    // The item: its block as glyphs, its palette entry, or a copy of the selection.
    let blocks: Vec<ToolItem> = SCATTER_BLOCKS
        .iter()
        .enumerate()
        .map(|(i, b)| ToolItem::new(block_mark(*b), format!("scatter-block-{i}"), scatter_block_label(*b)).on(*b == tool.item.block))
        .collect();
    if let Some(i) = crate::ui::kit::tools::icon_modes(ui, &blocks) {
        tool.item = Item { block: SCATTER_BLOCKS[i], ..Item::default() };
    }
    let has_palette = scenario_edit::layout::block(tool.item.block).role(Role::PaletteIndex).is_some();
    let palette_len = app.session.scenario().map_or(0, |s| s.block(tool.item.block).palette.len());
    bar::action_group(ui, |row| {
        if has_palette && tool.item.like.is_none() {
            let current = tool.item.palette.unwrap_or(0);
            row.item(150.0, |ui| {
                if let Some(_c) = tips::told(ui, crate::ui::kit::field::combo(ui, "##scatter-palette", &palette_name(app, tool.item.block, current), 150.0), "Object: what is placed at each point") {
                    for i in 0..palette_len {
                        if crate::ui::kit::row::option_row(ui, format!("{}##p{i}", palette_name(app, tool.item.block, i)), i == current) {
                            (tool.item.palette, tool.item.tag) = (Some(i), None);
                        }
                    }
                }
            });
        }
        let selected = app.session.selected().filter(|(b, _)| *b == tool.item.block);
        let mut copy = tool.item.like.is_some();
        let tip = match tool.item.like {
            Some(i) => format!("Each point copies entry #{i} of the block"),
            None => "Copy the selected entry: each point copies it (spawns need one)".to_owned(),
        };
        if row.item(crate::ui::kit::tokens::density::control_h(), |ui| crate::ui::kit::tools::icon_toggle(ui, Mark::Font(icon::COPY), "scatter-copy", &tip, &mut copy)) {
            tool.item.like = if copy { selected.map(|(_, i)| i) } else { None };
            tool.item.tag = None;
        }
    });

    // How many and how far apart. A brush has no count: it is drawn as far
    // as it is drawn.
    let brush = tool.kind == AreaKind::Brush;
    if !brush {
        if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &["Count", "Density"], &["Places a number of them you choose", "Places as many as the size of the area asks for"], "scatter-amount", usize::from(tool.by_density)) {
            tool.by_density = i == 1;
        }
        flow(ui, WIDE_BAR);
    }
    if tool.by_density || brush {
        let bar = ValueBar { label: "Per 100 wu\u{b2}", lo: 0.0, hi: 100.0, decimals: 2, unit: "" };
        tips::told(ui, crate::ui::kit::number::value_bar(ui, "scatter-density", &mut tool.density, WIDE_BAR, bar), "How many to place on each 100 square world units of ground");
    } else {
        let mut n = tool.count.clamp(1, scatter::MAX_POINTS) as u32;
        if tips::told(ui, crate::ui::kit::adjust::count_bar(ui, "scatter-count", "Count", &mut n, 1, scatter::MAX_POINTS as u32, WIDE_BAR), "How many to place in the area") {
            tool.count = n as usize;
        }
    }
    let spacing = ValueBar { label: "Spacing", lo: 0.0, hi: 25.0, decimals: 2, unit: "wu" };
    tips::told(ui, crate::ui::kit::number::value_bar(ui, "scatter-spacing", &mut tool.spec.spacing, BAR, spacing), "The least room left between one and the next");
    if scenario_edit::layout::block(tool.item.block).role(Role::Scale).is_some() {
        flow(ui, BAR);
        let jitter = ValueBar { label: "Scale jitter", lo: 0.0, hi: scatter::MAX_JITTER, decimals: 2, unit: "" };
        tips::told(ui, crate::ui::kit::number::value_bar(ui, "scatter-jitter", &mut tool.spec.scale_jitter, BAR, jitter), "How much sizes differ from each other. At 0.2 they are up to a fifth larger or smaller");
    }

    // How each sits.
    if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &["Upright", "Normal"], &["Stands each one straight up", "Leans each one with the slope it is on"], "scatter-align", usize::from(tool.spec.align)) {
        tool.spec.align = i == 1;
    }
    if crate::ui::kit::button::switch(ui, "Snap to ground", "scatter-ground", tool.spec.ground) {
        tool.spec.ground = !tool.spec.ground;
    }
    tips::says(ui, "Each point rests on the first surface below the area's top; points with none are left out");
    let mut avoid = tool.spec.avoid > 0.0;
    flow(ui, crate::ui::kit::button::switch_width(ui, "Avoid placements"));
    if crate::ui::kit::button::switch(ui, "Avoid placements", "scatter-avoid-on", avoid) {
        avoid = !avoid;
        tool.spec.avoid = if avoid { tool.spec.spacing.max(0.5) } else { 0.0 };
    }
    tips::says(ui, "Keep points this far from every other placement");
    if avoid {
        let bar = ValueBar { label: "Keep away", lo: 0.01, hi: 25.0, decimals: 2, unit: "wu" };
        tips::told(ui, crate::ui::kit::number::value_bar(ui, "scatter-avoid", &mut tool.spec.avoid, BAR, bar), "How far each stays from what is placed already");
    }

    app.place_tools.scatter = tool;
    let item = app.place_tools.scatter.item;
    let refusal = app.scatter_item_refusal(&item);
    if brush {
        if let Some(why) = refusal.filter(|_| app.place_tools.scatter.brush.pieces.is_empty()) {
            words::muted(ui, why);
        }
        reroll_button(ui, app);
        return;
    }
    let (points, short) = match app.desk_mut().scatter_preview() {
        Some(s) => (s.points.clone(), s.short()),
        None => (Vec::new(), None),
    };
    match (&refusal, app.place_tools.scatter.region.is_some(), &short) {
        (Some(why), _, _) => words::muted(ui, why),
        (None, false, _) => words::muted(ui, "Draw or pick an area"),
        (None, true, Some(s)) => words::muted(ui, s),
        (None, true, None) => {}
    }
    let off = match (&refusal, points.is_empty()) {
        (Some(why), _) => Some(why.as_str()),
        (None, true) => Some("no points: draw or pick an area with ground in it"),
        (None, false) => None,
    };
    bar::action_group(ui, |row| {
        if tips::told(ui, row.primary_action_off(&format!("Place {}", points.len()), "scatter-place", off), "Adds these to the map as one edit, which one Undo takes back") {
            if let Err(e) = app.scatter_commit(&item, &points) {
                app.error(e);
            } else {
                // The next scatter starts from a new seed.
                let seed = app.place_tools.scatter.spec.seed;
                app.place_tools.scatter.spec.seed = scatter::reroll(seed) & 0x7fff_ffff_ffff_ffff;
            }
        }
        let width = bar::action_width(ui, "Re-roll", ButtonKind::Ghost);
        row.item(width, |ui| reroll_button(ui, app));
    });
}

/// Draws the next points: another seed.
fn reroll_button(ui: &Ui, app: &mut App) {
    if crate::ui::kit::button::ghost(ui, "Re-roll", "scatter-reroll") {
        let seed = app.place_tools.scatter.spec.seed;
        app.place_tools.scatter.spec.seed = scatter::reroll(seed) & 0x7fff_ffff_ffff_ffff;
    }
    tips::says(ui, format!("Draw the next points: the same seed makes the same ones (seed {})", app.place_tools.scatter.spec.seed));
}

fn scatter_block_label(block: BlockKind) -> String {
    scenario_edit::layout::block(block).label.to_owned()
}

/// A read-only fact as a badge, after the last one when it fits.
fn fact(ui: &Ui, first: &mut bool, mark: Mark, text: &str, colour: [f32; 4], tip: &str) {
    if !*first {
        let w = 6.0 + 16.0 + 3.0 + crate::ui::kit::words::caption_width(ui, text) + 7.0;
        crate::ui::kit::bar::same_line_with_room(ui, w + 4.0);
    }
    *first = false;
    crate::ui::kit::tools::mark_badge(ui, mark, text, colour);
    if !tip.is_empty() {
        tips::says(ui, tip);
    }
}

fn launcher_section(ui: &Ui, app: &mut App) {
    let _density = crate::ui::kit::tokens::density::density(ui, crate::ui::kit::tokens::density::Density::Compact);
    let Some((block, index)) = app.session.selected() else {
        crate::ui::states::empty(ui, "Select a lift or jump pad to aim it");
        return;
    };
    let info = match app.launcher_info(block, index) {
        Ok(info) => info,
        Err(e) => {
            words::muted(ui, e);
            return;
        }
    };
    let name = app.session.scenario().map_or_else(String::new, |s| s.label(block, index));
    let name = crate::ui::kit::words::fit(ui, &name, (ui.content_region_avail()[0] - 40.0).max(60.0));
    crate::ui::kit::tools::mark_badge(ui, block_mark(block), &name, theme::DIM);
    tips::says(ui, format!("{} {index}", scatter_block_label(block)));

    // What it pushes with.
    let mut first = true;
    match (&info.phmo_name, info.phantom()) {
        (Some(phmo), Some(p)) => {
            let tip = format!("{phmo}, phantom type {}; acceleration {:.2}", p.index, p.direction_acceleration.unwrap_or(0.0));
            let push = format!("{:.1} wu/s", p.direction_max_velocity.unwrap_or(0.0));
            fact(ui, &mut first, Mark::Font(icon::ZAP), &push, theme::ACCENT, &tip);
        }
        _ => {
            words::muted(ui, info.speed_refusal().unwrap_or("no physics model"));
        }
    }
    if info.shared > 0 {
        let tip = format!("{} other placements share its physics model and its speed", info.shared);
        fact(ui, &mut first, Mark::Font(icon::LAYERS), &format!("Shared \u{d7}{}", info.shared + 1), theme::WARN, &tip);
    }

    let mut tool = app.place_tools.launcher;
    let mine = tool.of == Some((block, index));

    // The strip: pick the landing, the push axis.
    let pick_tip = if tool.picking {
        "Click the level where it should land"
    } else {
        "Pick target: click where it should land; drag the landing and apex handles"
    };
    let pick = ToolItem::new(Mark::Font(icon::CROSSHAIR), "launcher-pick", pick_tip).on(tool.picking);
    if crate::ui::kit::tools::icon_tool(ui, &pick) {
        tool.picking = !tool.picking;
        tool.of = Some((block, index));
        if !mine {
            tool.target = None;
            tool.apex = None;
        }
    }
    crate::ui::kit::bar::strip_rule(ui);
    let axes = [Axis::Up, Axis::Forward];
    let at = axes.iter().position(|a| *a == tool.axis).unwrap_or(0);
    if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &["Up", "Forward"], &["Pushes along the launcher's upward axis, as a lift does", "Pushes the way the launcher faces, as a cannon does"], "launcher-axis", at) {
        tool.axis = axes[i];
    }


    // The apex: the default, or a height over the higher end.
    let mut auto = tool.apex.is_none();
    if tips::told(ui, crate::ui::kit::button::switch(ui, "Auto apex", "launcher-apex-auto", auto), "Lets the tool choose how high the jump goes, enough to clear both ends") {
        auto = !auto;
        tool.apex = if auto { None } else { tool.target.map(|_| 2.0) };
    }
    if let Some(mut over) = tool.apex {
        flow(ui, BAR);
        let bar = ValueBar { label: "Apex", lo: launch::MIN_APEX, hi: 40.0, decimals: 2, unit: "wu over the higher end" };
        if tips::told(ui, crate::ui::kit::number::value_bar(ui, "launcher-apex", &mut over, BAR, bar), "How high the jump goes over its higher end") {
            tool.apex = Some(over.max(launch::MIN_APEX));
        }
    }
    app.place_tools.launcher = tool;

    let (Some(target), true) = (tool.target, mine) else {
        words::muted(ui, "No target yet");
        return;
    };
    let plan = app.desk().launcher_plan(info.position, info.ypr[0], target, tool.apex, tool.axis, launch::GRAVITY);
    match &plan {
        Ok(plan) => {
            let l = &plan.launch;
            let mut first = true;
            fact(ui, &mut first, Mark::Font(icon::ZAP), &format!("{:.1} wu/s", l.speed), theme::ACCENT, "Launch speed");
            fact(ui, &mut first, Mark::Font(icon::ROTATE), &format!("{:.0}\u{b0}", l.elevation), theme::ACCENT, "Launch elevation");
            fact(ui, &mut first, Mark::Font(icon::PLAY), &format!("{:.1} s", l.flight), theme::ACCENT, "Flight time");
            fact(ui, &mut first, Mark::Font(icon::MOUNTAIN), &format!("{:.1}", l.apex), theme::ACCENT, "Apex height over the higher end");
            match plan.clearance.blocked {
                Some((_, at)) => fact(
                    ui,
                    &mut first,
                    Mark::Font(icon::ALERT),
                    "Blocked",
                    theme::ERROR,
                    &format!("The arc hits the level at {:.1}, {:.1}, {:.1}", at[0], at[1], at[2]),
                ),
                None => fact(ui, &mut first, Mark::Font(icon::CHECK), "Clear", theme::OK, "The arc is clear of the level"),
            }
        }
        Err(e) => words::muted(ui, e),
    }
    let Ok(plan) = plan else { return };
    if tips::told(ui, crate::ui::kit::button::Button::from_label("Aim launcher##launcher-apply", ButtonKind::Primary).show(ui), "Sets the launcher's push so a player lands on the target") {
        match app.launcher_write(&info, &plan) {
            Ok(w) => {
                let mut said = format!("aimed {} {index}", block.name());
                if w.speed {
                    said.push_str(&format!(" at {:.2} wu/s", plan.launch.speed));
                }
                if let Some(why) = &w.why {
                    said.push_str(&format!("; speed not written: {why}"));
                }
                if let Some(warning) = &w.warning {
                    said.push_str(&format!("; {warning}"));
                }
                app.info(said);
            }
            Err(e) => app.error(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_block_has_its_own_glyph() {
        let marks: Vec<Mark> = SCATTER_BLOCKS.iter().map(|b| block_mark(*b)).collect();
        for (i, m) in marks.iter().enumerate() {
            assert!(!marks[..i].contains(m), "{:?} repeats a glyph", SCATTER_BLOCKS[i]);
        }
    }

    #[test]
    fn every_area_has_its_own_glyph_and_a_short_tooltip() {
        let marks: Vec<Mark> = AreaKind::ALL.iter().map(|k| area_mark(*k)).collect();
        for (i, m) in marks.iter().enumerate() {
            assert!(!marks[..i].contains(m), "{:?} repeats a glyph", AreaKind::ALL[i]);
        }
        for k in AreaKind::ALL {
            let tip = area_tip(k);
            assert!(tip.chars().count() <= 90, "{tip}");
            assert!(tip.starts_with(k.label()), "{tip}");
        }
    }
}
