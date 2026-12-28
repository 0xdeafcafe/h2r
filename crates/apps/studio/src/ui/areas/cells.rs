//! The Level structure picker shared by the desktop and browser.

use dear_imgui_rs::{TreeNodeFlags, Ui};
use geometry_edit::TargetKind;
use geometry_edit::areas::{AreaRow, BspGroup, faces_label};
use scenario_edit::volumes::VolumeKind;
use tags::repo::TagKey;

use crate::app::bsp_areas::AreaAction;
use crate::app::bsp_edit::BspAction;
use crate::app::bsp_whole::{WholeAction, WholeSelect};
use crate::app::graph::Address;
use crate::app::shortcuts::Command;
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App};
use crate::ui::kit::button::Button;
use crate::ui::kit::disclosure::{fold_count, tree_node};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::words;

pub(in crate::ui) const BSP_WIDTH: f32 = crate::ui::kit::tokens::size::BSP_CHOOSER;

pub(in crate::ui) fn bsp_menu(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    use crate::ui::kit::{bar, bsp_map::{Picker, Region}, field::Combo, tips::Tip};
    let list = app.scenario_bsps();
    if list.len() < 2 { return; }
    let r = &mut app.areas.rendered;
    let shown = r.label();
    let note = if r.follow { "Following the game, shot, selection or camera" } else { "Held here until Follow me is on again" };
    let tip = Tip::new(&shown, "Choose which part of the level to work in").note(note).key(Bound::Shell(Command::Tool("bsps")));
    let menu = r.open_menu.take();
    let mut hover = None;
    Combo::new("world-bsp", tip, &shown, BSP_WIDTH).bar().open(menu == Some(true)).list(ui, || {
        if menu == Some(false) {
            ui.close_current_popup();
            return;
        }
        app.areas.rendered.pictures.open = true;
        let current = app.bsp_now();
        let pictures = &app.areas.rendered.pictures;
        let view = pictures.frame(current);
        let atlas = app.bsp_atlas();
        let regions: Vec<_> = list.iter().map(|b| {
            let layer = pictures.layers.get(usize::from(b.index));
            Region {
                index: b.index,
                name: b.plain(),
                picture: layer.and_then(|l| l.row),
                layer,
            }
        }).collect();
        let picker = Picker {
            regions: &regions,
            view,
            marker: atlas.map(|a| {
                let camera = app.session.camera();
                (view.uv(a.project(camera.eye())), camera.forward())
            }),
            error: app.areas.rendered.pictures.error(),
            current: app.bsp_now(),
            previous: app.areas.rendered.hover,
            follow: app.areas.rendered.follow,
        };
        let choice = picker.show(ui, |xy| app.bsp_hits(xy), |xy| app.bsp_cycle(xy));
        let following = picker.follow;
        let next = choice.view.or_else(|| {
            let i = usize::from(choice.frame?);
            Some(atlas?.parts.get(i)?.frame.with_margin())
        }).unwrap_or(view);
        if atlas.is_some() {
            if next != view { crate::perf::keep_drawing("BSP framing"); }
            app.areas.rendered.pictures.set_frame(current, next);
        }
        hover = choice.hover;
        if choice.toggle {
            actions.push(Action::Area(AreaAction::Follow(!following)));
        }
        if let Some(index) = choice.pick {
            actions.push(Action::Area(AreaAction::Render(index)));
        }
    });
    if app.areas.rendered.hover != hover || (app.areas.rendered.pictures.open && app.areas.rendered.pictures.pending) {
        crate::perf::keep_drawing("BSP preview");
    }
    app.areas.rendered.hover = hover;
    bar::next(ui);
}

/// The supplied ID keeps the tree's folds with the pane that owns it.
pub(in crate::ui) fn picker(ui: &Ui, app: &mut App, id: &str, actions: &mut Vec<Action>) {
    let _id = ui.push_id(id);
    let groups = app.bsp_groups();
    let list = app.scenario_bsps();
    if list.len() > 1 {
        switch_volume(ui, app);
    }
    let edit_off = app.world_tool_off(WorldTool::Geometry);
    for group in groups.iter() {
        let here = list.iter().any(|b| b.tag == group.tag && Some(b.index) == app.bsp_now());
        if app.bsp_only() && !here { continue; }
        let picked = app.areas.selected.is_some_and(|t| t.tag == group.tag);
        let mut flags = TreeNodeFlags::empty();
        if groups.len() == 1 || picked || app.bsp.whole.as_ref().is_some_and(|w| w.tag == group.tag) {
            flags |= TreeNodeFlags::DEFAULT_OPEN;
        }
        let mark = if here && list.len() > 1 { " · current" } else { "" };
        let areas = group.clusters.iter().chain(&group.instances);
        let faces = areas.fold(group.faces(), |n, area| app.faces_now(area.target, n));
        let label = format!("{} · {}{mark}", group.label, faces_label(faces));
        let Some(_tree) = tree_node(ui, &format!("structure-{:08x}", group.tag.0), &label, flags) else {
            continue;
        };
        if groups.len() > 1 && group.clusters.iter().any(|r| r.local)
            && app.bsp.whole.as_ref().is_none_or(|w| w.tag != group.tag)
            && Button::new("structure-open", "Open this structure", "Works on all the rooms of this part of the level together")
                .off(edit_off.as_deref()).show(ui)
        {
            let instances = app.bsp.whole.as_ref().is_some_and(|w| w.instances);
            actions.push(Action::Bsp(BspAction::Whole(WholeAction::Open { tag: Some(group.tag), instances })));
        }
        rows(ui, app, "Clusters", &group.clusters, true, edit_off.as_deref(), actions);
        rows(ui, app, "Instance definitions", &group.instances, false, edit_off.as_deref(), actions);
    }
    if !tag_fields(ui, app, &groups) && groups.is_empty() {
        words::muted(ui, "No structure areas or tags are available");
    }
}

fn rows(
    ui: &Ui,
    app: &mut App,
    title: &str,
    areas: &[AreaRow],
    default_open: bool,
    edit_off: Option<&str>,
    actions: &mut Vec<Action>,
) {
    let picked = app.areas.selected;
    let open = default_open || areas.iter().any(|row| picked == Some(row.target));
    if areas.is_empty() || !fold_count(ui, title, areas.len(), open) {
        return;
    }
    for area in areas {
        let target = area.target;
        let id = target.id();
        let faces = faces_label(app.faces_now(target, area.faces));
        let off = if area.local {
            edit_off
        } else {
            Some("This part belongs to a shared map and cannot be edited here")
        };
        let (icon, select) = if target.kind == TargetKind::InstanceDef {
            (Icon::Mesh, "Selects this definition. Edits affect every placement.")
        } else {
            (Icon::Room, "Selects and frames this cluster in the World.")
        };
        let kind = app.desk().geometry_kind(target);
        let tip = match off {
            Some(why) => format!("{select} {why}"),
            None => format!("{select} Double-click or Return edits it. {}", kind.about()),
        };
        let selected = if app.bsp.whole.as_ref().is_some_and(|w| w.tag == target.tag && target.kind == TargetKind::Cluster) {
            app.modeling.session.mesh(target).is_some_and(|mesh| !mesh.selection().is_empty())
        } else {
            picked == Some(target)
        };
        let mut row = Row::new(&id, &area.name)
            .list()
            .icon(icon)
            .note(&faces)
            .selected(selected, ui.is_window_focused())
            .dim(!area.local)
            .does(&tip);
        if off.is_none() {
            row = row.trail_on_hover(Icon::Open, "Edit this part", "Opens just this part in Geometry");
        }
        let hit = row.show(ui);
        if hit.at.hovered {
            app.areas.geoms(&app.session);
            app.areas.hover = None;
            app.areas.list_hover = Some((target, ui.frame_count()));
        }
        if off.is_none() && (hit.opened || hit.trail) {
            actions.push(Action::Area(AreaAction::Edit(target)));
        } else if hit.clicked || hit.opened {
            // AreaAction::Select also opens the mesh when Geometry is in hand.
            // In the open structure a cluster is also a room selection.
            if area.local && target.kind == TargetKind::Cluster && app.bsp.whole.as_ref().is_some_and(|w| w.tag == target.tag) {
                actions.push(Action::Bsp(BspAction::Whole(WholeAction::Select(WholeSelect::Room(target.index)))));
            }
            app.frame_area(target);
            app.areas.selected = Some(target);
            app.areas.hover = None;
        }
    }
}

fn tag_fields(ui: &Ui, app: &mut App, groups: &[BspGroup]) -> bool {
    app.sync_tags();
    let mut tags = app.tags.tags().iter().filter(|t| t.group.0 == *b"sbsp");
    let count = tags.clone().count();
    if count == 0 {
        return false;
    }
    if fold_count(ui, "Structure tags", count, groups.is_empty()) {
        let open = tags.find_map(|tag| {
            let id = format!("structure-tag-{:08x}", tag.id.0);
            let hit = Row::new(&id, &tag.name)
                .list()
                .icon(Icon::Mesh)
                .does("Opens the structure tag in Tag data")
                .show(ui);
            (hit.clicked || hit.opened).then(|| TagKey::new(tag.group, &tag.name))
        });
        if let Some(key) = open {
            app.hop_to(Address::tag(&key), "data");
        }
    }
    true
}

fn switch_volume(ui: &Ui, app: &mut App) {
    let tool = WorldTool::Volume;
    let off = app.world_tool_off(tool).or_else(|| app.session.volume_add_refusal(VolumeKind::Trigger));
    if Button::new("draw-bsp-switch-volume", "Draw BSP switch volume", "Draw a trigger in the World, then use Change structure here in its Properties")
        .icon(Icon::Volume)
        .key(Bound::Shell(Command::Take(tool)))
        .off(off.as_deref())
        .show(ui)
        && let Err(why) = app.take_world_tool(tool)
    {
        app.info(why);
    }
}

/// The same standing view the picker uses, beside a row naming the part.
pub(in crate::ui) fn bsp_tip(app: &crate::app::App, on: &crate::ui::kit::touch::Touch, index: u16, detail: &str) {
    if on.hovered && let Some(texture) = app.bsp_thumbnail(index) {
        let name = app.areas.rendered.name_of(index);
        crate::ui::kit::tips::cutout(on, &name, detail, Some((texture, [192., 108.])));
    }
}
