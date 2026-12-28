//! Level > Lightmaps. The page observes the app's queue, which also runs
//! with the page closed. See docs/apps/studio/light-lens.md.
use super::{Studio, kit};
use kit::{bar, button::{Button, Tone}, field::Combo, form::{self, Property}, pane, tabs, icon::Icon, menu::MenuRow, row::Row, tokens::{size, space}, touch, words};
use crate::app::shell::{Dest, LinkPage};
use crate::viewport::Gpu;
use dear_imgui_rs::Key;
use geometry_edit::Target;
use scenario_edit::geometry::Camera;
use std::collections::BTreeSet;

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::light_bake::{Bsps, TIERS};
use crate::app::light_queue::{Dialog, ItemState, MEMORIES, SECONDS_PER_BSP, Scope, Section};
use crate::theme;
use crate::ui::kit::selection::{self, Drag, Follow};
use crate::ui::kit::tips;
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad, Stick};

pub(super) type MapSweep = Option<Drag<BTreeSet<String>>>;

const SCOPE_LABELS: [&str; 3] = ["Current", "Pick levels…", "All custom"];
const BSP_LABELS: [&str; 2] = ["All areas", "One area"];
const TIER_LABELS: [&str; 3] = ["Draft", "Standard", "Final"];
const TIER_DOES: [&str; 3] = [
    "Quick preview at the level's own density",
    "Bake at the level's own density",
    "Use the density in the level's lighting recipe",
];
const MEMORY_LABELS: [&str; 3] = ["Low", "Balanced", "High"];
const MEMORY_DOES: [&str; 3] = [
    "Use one 384 MiB group at a time to leave memory for other apps",
    "Holds larger groups than Low, for a quicker bake",
    "Holds the largest groups, for the quickest bake",
];

pub(super) fn status(app: &App) -> super::shell::Status {
    let d = &app.light_bake.dialog;
    let q = &app.light_bake.queue;
    let queued = !q.items.is_empty() && !d.setup;
    let quality = if queued {
        TIERS.iter().position(|&tier| tier == q.tier).unwrap_or(d.tier)
    } else {
        d.tier
    };
    let hint = if app.session.is_open() {
        "Select a room to inspect its light. Closing this tab leaves the queue running."
    } else if q.active() {
        "Closing this tab leaves the queue running."
    } else {
        "Open a level to see its rooms."
    };
    super::shell::Status {
        hint: hint.to_owned(),
        cells: vec![super::shell::Cell {
            id: "lq-quality-status",
            words: TIER_LABELS[quality].to_owned(),
            does: "The quality used for this bake",
            acts: false,
        }],
    }
}

#[derive(Default)]
pub(super) struct View {
    width: f32,
    sweep: MapSweep,
    hide_names: bool,
    has_camera: bool,
    light: bool,
    hide_quality: bool,
    hide_queue: bool,
    hide_baking: bool,
    hide_levels: bool,
    hide_rooms: bool,
    properties: bool,
    pick_levels: bool,
    inspect: Option<String>,
    selected: Option<Target>,
    rev: Option<u64>,
    rooms: Vec<Room>,
}

const QUALITY_LABELS: [&str; 3] = ["lq-tier", "lq-tier-1", "lq-tier-2"];
const SCOPE_DOES: [&str; 3] = [
    "Bake the open level",
    "Choose custom levels to bake",
    "Bake every custom level",
];

struct Room {
    target: Target,
    area: u16,
    sheet: Option<usize>,
    name: String,
}

impl View {
    fn read(&mut self, app: &mut App) {
        let rev = app.session.world_rev();
        if self.rev == Some(rev) { return; }
        self.rev = Some(rev);
        self.has_camera = false;
        self.rooms.clear();
        self.selected = None;
        let groups = app.bsp_groups();
        let Some(mut map) = app.session.source().and_then(|s| s.open().ok()) else { return };
        let Ok(pairs) = tags::lighting::bsp_lightmaps(&mut map) else { return };
        for (area,(tag,light)) in pairs.into_iter().enumerate() {
            let Some(group) = groups.iter().find(|g| g.tag == tag) else { continue };
            // Same order as lighting/solver/input.rs, including sheets
            // used only by instances. Several rooms can use one sheet.
            let lightmap = light.and_then(|id| tags::structure::Lightmap::read(&mut map, id).ok());
            let data = lightmap.as_ref().and_then(|l| l.groups.first());
            let keys: Vec<_> = data.into_iter()
                .flat_map(|g| g.cluster_render_info.iter().chain(&g.instance_render_info))
                .filter(|r| r.bitmap_index >= 0)
                .map(|r| (r.bitmap_index, r.palette_index))
                .collect::<BTreeSet<_>>().into_iter().collect();
            for row in &group.clusters {
                let target = row.target;
                let sheet = data.and_then(|g| g.cluster_render_info.get(target.index as usize))
                    .and_then(|r| keys.binary_search(&(r.bitmap_index,r.palette_index)).ok());
                let name = format!("Room {}.{}", area+1, target.index+1);
                self.rooms.push(Room { target, area: area as u16, sheet, name });
            }
        }
    }

    fn step(&mut self, by: isize) {
        if self.rooms.is_empty() { return; }
        let i = self.rooms.iter().position(|r| Some(r.target) == self.selected)
            .map_or(0, |i| i.saturating_add_signed(by).min(self.rooms.len()-1));
        self.selected = Some(self.rooms[i].target);
    }
}

pub(super) fn page(ui: &Ui, app: &mut App, studio: &mut Studio, gpu: &mut Gpu<'_>) {
    let mut view = std::mem::take(&mut studio.light_view);
    view.read(app);
    let current = app.light_bake_map(None);
    if let Some((map, area, sheet)) = app.light_bake.dialog.inspect.take() {
        view.inspect = Some(map);
        view.selected = view.rooms.iter().find(|r| Some(r.area) == area && sheet.is_none_or(|n| r.sheet == Some(n)))
            .map(|r| r.target);
        view.light = false;
        view.hide_rooms = false;
    }
    let queue = &app.light_bake.queue;
    let active = queue.running().map(|i| queue.items[i].map.as_str());
    let map = view.inspect.as_deref().or(active).or(current.as_deref()).unwrap_or_default().to_owned();
    let here = current.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(&map)) && app.session.is_open();
    app.light_queue_count_current();
    let bake = Bake::read(app, &map, if here { &view.rooms } else { &[] });
    let area = Area::here(ui, ui.content_region_avail());
    let mut dock = Dock::new(ui, area);
    let inspector = if area.width() < size::DOC_MIN + size::RIGHT.0 + size::PANE_GAP {
        dock.cut(Edge::Bottom, Len::Part { share: 0.56, least: size::PANE_TITLE, most: area.height() })
    } else {
        let available = area.columns(&[Len::Is(size::DOC_MIN), Len::REST], size::PANE_GAP)[1].width();
        let ends = [size::RIGHT.0, available.clamp(size::RIGHT.0, size::RIGHT.1[1])];
        let usual = size::WORLD_SIDE.min(ends[1]);
        let side = if view.width == 0.0 { usual } else { view.width.clamp(ends[0], ends[1]) };
        let right = dock.cut(Edge::Right, Len::Is(side));
        dock.right(Len::Is(size::PANE_GAP), |rail| {
            let splitter = pane::Splitter { id: "lq-divider", upright: true, length: rail.height(), after: true, usual: &[usual], ends };
            let mut next = side;
            if splitter.show(ui, &mut next) {
                view.width = if next == usual { 0.0 } else { next };
            }
        });
        right
    };
    dock.fill(|stage| touch::still(ui, "##bake-scene", stage.size(), || {
        scene(ui, app, studio, gpu, &mut view, &map, here, &bake);
    }));
    inspector.draw(ui, |right| touch::still(ui, "##lq-inspector", right.size(), || {
        let pane = Area::here(ui, ui.content_region_avail());
        let mut dock = Dock::new(ui, pane);
        pane::ground(ui, pane.size(), false);
        dock.top(size::PANE_TITLE, |title| pane_title(ui, app, &mut view, title.width()));
        dock.bottom(size::FOOT_TAB, |foot| {
            if let Some(tab) = tabs::foot_tabs_told(ui, "lq-pane", &["Lightmaps", "Properties"],
                &["Choose the bake settings and follow the queue", "Choose a room and inspect its light sheet"],
                usize::from(view.properties), foot.width())
            {
                view.properties = tab == 1;
            }
        });
        dock.rest().scroll(ui, "##bake-settings", |column| {
            if view.properties {
                column.put(|_| properties(ui, app, studio, &mut view, here));
            } else {
                column.put(|_| settings(ui, app, studio, gpu, &mut view, &map, here, &bake));
            }
        });
    }));
    if ui.is_key_pressed(Key::Escape) && !ui.io().want_text_input()
        && !ui.is_popup_open_with_flags("",dear_imgui_rs::PopupQueryFlags::ANY_POPUP) {
        view.sweep = None;
        view.inspect = None;
        app.close_tool_page(LinkPage::GenerateLightmaps);
    }
    studio.light_view = view;
}

fn pane_title(ui: &Ui, app: &mut App, view: &mut View, width: f32) {
    let hit = pane::Title {
        id: "lq-title", words: "Bake lightmaps", focused: ui.is_window_focused(),
        pin: pane::Pin::None, menu: true, closes: true, moves: false, fills: false,
        key: tips::Bound::None,
    }.show(ui, width);
    let mut close = hit == Some(pane::PaneHit::Close);
    kit::button::fly_out(ui, "lq-pane-menu", hit == Some(pane::PaneHit::Menu), || {
        let queue = &app.light_bake.queue;
        if !queue.items.is_empty() {
            let d = &mut app.light_bake.dialog;
            if MenuRow::new("lq-show-queue", "Show queue").does("Goes back to the levels baking or waiting").show(ui) {
                view.properties = false;
                d.setup = false;
                view.hide_queue = false;
            }
        }
        close |= MenuRow::new("lq-cancel", "Cancel").does("Closes without baking anything").show(ui);
    });
    if close {
        app.close_tool_page(LinkPage::GenerateLightmaps);
    }
}

fn settings(ui: &Ui, app: &mut App, studio: &mut Studio, gpu: &mut Gpu<'_>, view: &mut View, map: &str, here: bool, bake: &Bake) {
    if ui.is_window_appearing() {
        app.light_bake.dialog.note = None;
    }
    let picture = catalogue_picture(app, map, here)
        .and_then(|pic| studio.map_list.picture(gpu, "lq-quality-picture", pic).map(|id| (id, [pic.width, pic.height])));
    quality(ui, app, view, map, here, picture, bake);
    if !app.light_bake.queue.items.is_empty() {
        queue_view(ui,app,studio,gpu,view,map);
    }
    baking(ui, app, view, map, here, bake);
    levels(ui, app, view);
}

fn properties(ui: &Ui, app: &mut App, studio: &Studio, view: &mut View, here: bool) {
    let current = app.light_bake_map(None);
    if app.light_bake.dialog.scope == Scope::Current && app.light_bake_custom_map().is_some() {
        let d = &mut app.light_bake.dialog;
        let count = current.as_ref().and_then(|map| d.counts.get(map)).copied();
        current_map(ui, d, count);
    }
    if here && !view.rooms.is_empty() {
        let n = view.rooms.len().to_string();
        let mut open = !view.hide_rooms;
        form::band(ui, "lq-rooms", "Rooms", &n, &mut open);
        if open {
            touch::tight(ui, || {
                for (i,r) in view.rooms.iter().enumerate() {
                    let note = r.sheet.map_or_else(|| "No sheet".into(), |p| format!("Sheet {}",p+1));
                    let hit = Row::new(&format!("lq-room-{i}"),&r.name).list().icon(Icon::Light)
                        .selected(view.selected == Some(r.target),true).note(&note).does("Selects this room. Return frames it").show(ui);
                    if hit.clicked || hit.opened || hit.at.focused { view.selected = Some(r.target); }
                    if hit.opened { frame(app,studio,r.target); }
                }
            });
        }
        view.hide_rooms = !open;
    } else {
        inset(ui, |_| words::muted(ui, "Open the level to select a room"));
    }
}

/// Keep the same choice ids in the compact menu and in the segmented row.
fn options(ui: &Ui, label: &str, id: &str, labels: &[&str], help: &[&str], selected: usize, width: f32) -> usize {
    let choices: Vec<_> = labels.iter().copied().zip(help.iter().copied()).collect();
    if tabs::switch_width(ui, &choices) <= width {
        let ids = [id, &format!("{id}-1"), &format!("{id}-2")];
        return tabs::named_choices(ui, id, &ids, &choices, &[], selected, None).unwrap_or(selected);
    }
    let mut at = selected;
    let tip = tips::Tip::new(label, help[selected]);
    Combo::new(id, tip, labels[selected], width).list(ui, || {
        for (i, &name) in labels.iter().enumerate() {
            if MenuRow::new(&format!("{id}-{i}"), name).does(help[i]).radio(i == selected).show(ui) {
                at = i;
            }
        }
    });
    at
}

fn property(ui: &Ui, id: &str, label: &str, help: &str, draw: impl FnOnce(f32)) {
    Property { id, tip: tips::Tip::new(label, help), fixed: true, ..Default::default() }
        .show(ui, |width, _| draw(width));
}

fn inset(ui: &Ui, draw: impl FnOnce(f32)) {
    layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |body| body.put(draw)));
}

fn quality(ui: &Ui, app: &mut App, view: &mut View, map: &str, here: bool, picture: Option<kit::card::Shown>, bake: &Bake) {
    let name = app.name_of_map(map);
    let q = &app.light_bake.queue;
    let locked = !q.items.is_empty() && !app.light_bake.dialog.setup;
    let off = locked.then_some("The settings used for this queue");
    let custom = here && app.light_bake_custom_map().is_some();
    let d = &mut app.light_bake.dialog;
    let mut tier = if locked { TIERS.iter().position(|&t| t == q.tier).unwrap_or(d.tier) } else { d.tier };
    let mut memory = if locked { MEMORIES.iter().position(|&m| m == q.memory).unwrap_or(d.memory) } else { d.memory };
    let mut skip = if locked { q.skip_up_to_date } else { d.skip_up_to_date };
    let mut open = !view.hide_quality;
    let note = if open { name.as_str() } else { TIER_LABELS[tier] };
    form::band(ui, "lq-quality", "Quality", note, &mut open);
    view.hide_quality = !open;
    if !open { return; }
    let count = q.items.iter().find(|item| item.map.eq_ignore_ascii_case(map)).map(|item| item.total)
        .or_else(|| custom.then(|| d.counts.get(map).copied()).flatten());
    let standard = count.map(|count| format!("About {}", duration(count as f64 * SECONDS_PER_BSP)));
    let measured = bake.status.as_ref().filter(|status| status.state == "success")
        .filter(|status| status.bsps.iter().any(|bsp| bsp.state == "baked"))
        .zip(bake.tier.as_deref())
        .filter(|_| bake.bsps == Some(Bsps::All))
        .map(|(status, tier)| (format!("Last bake {}", duration(status.seconds)), tier));
    layout::column(ui, |column| {
        column.inset(Pad::sides(space::EDGE, space::GROUP), |cards| {
            cards.beside(&[Len::REST; 3], space::edge(), |i, column| {
                column.put(|width| {
                    let time = measured.as_ref().filter(|(_, t)| *t == TIERS[i]).map(|(time, _)| time.as_str())
                        .or_else(|| if TIERS[i] == "standard" { standard.as_deref() } else { None });
                    let tip = tips::Tip::new(TIER_LABELS[i], TIER_DOES[i]).note(time.unwrap_or_default());
                    let card = kit::card::Shot {
                        id: if locked && i == tier { "lq-running-tier" } else { QUALITY_LABELS[i] },
                        tip,
                        note: time.unwrap_or_default(),
                        picture,
                        icon: Icon::Light,
                        off,
                    };
                    if card.pick_as(ui, width, i == tier, "", kit::card::ShotSize::Shelf).clicked && !locked {
                        tier = i;
                    }
                });
            });
        });
    });
    let memory_id = if locked { "lq-running-memory" } else { "lq-memory" };
    property(ui, memory_id, "Memory", MEMORY_DOES[memory], |width| {
        let _off = touch::disabled::off(ui, off);
        memory = options(ui, "Memory", memory_id, &MEMORY_LABELS, &MEMORY_DOES, memory, width);
    });
    let skip_id = if locked { "lq-running-skip" } else { "lq-skip" };
    let help = "Keep areas already baked at this quality or higher";
    property(ui, skip_id, "", help, |_| {
        let tip = tips::Tip::new("Skip levels already up to date", help);
        kit::button::check(ui, skip_id, &tip, &mut skip, false, off);
    });
    if !locked {
        (d.tier, d.memory, d.skip_up_to_date) = (tier, memory, skip);
    }
}

fn levels(ui: &Ui, app: &mut App, view: &mut View) {
    let current = app.light_bake_map(None);
    let queued = app.light_bake.queue.active() || app.light_bake_running();
    let locked = !app.light_bake.queue.items.is_empty() && !app.light_bake.dialog.setup;
    let custom = app.light_bake_custom_map().is_some();
    let mut levels = !view.hide_levels;
    let note = if levels { "" } else { SCOPE_LABELS[app.light_bake.dialog.scope as usize] };
    form::band(ui, "lq-levels", "Levels", note, &mut levels);
    view.hide_levels = !levels;
    if !levels {
        view.sweep = None;
        return;
    }
    let mut start = None;
    let mut plan = None;
    let generate = Button::new("lq-generate", "Generate", "Adds these levels to the queue and starts baking")
        .tone(Tone::Primary).beside_field();
    let button = generate.natural(ui);
    let options = SCOPE_LABELS.into_iter().zip(SCOPE_DOES).collect::<Vec<_>>();
    layout::column(ui, |column| {
        column.inset(Pad::sides(space::EDGE, space::GROUP), |line| {
            line.beside(&[Len::REST, Len::Is(button)], space::edge(), |i, column| {
                column.put(|width| {
                    if i == 0 {
                        let d = &mut app.light_bake.dialog;
                        let scope = d.scope as usize;
                        let picked = if tabs::switch_width(ui, &options) <= width {
                            tabs::named_choices(ui, "lq-scope", &["lq-scope", "lq-scope-1", "lq-scope-2"], &options, &[], scope, None)
                        } else {
                            Combo::new("lq-scope", tips::Tip::new("Include", "Choose which levels to bake"), SCOPE_LABELS[scope], width)
                                .choose(ui, &SCOPE_LABELS, scope)
                        };
                        if let Some(pick) = picked {
                            d.note = None;
                            d.scope = [Scope::Current, Scope::Maps, Scope::All][pick];
                            view.pick_levels = d.scope == Scope::Maps && (scope != pick || !view.pick_levels);
                        }
                    } else {
                        let next = plan_levels(app, current.as_deref(), custom);
                        let off = if queued { Some("A bake is running") }
                            else if locked { Some("Choose New bake to change the queue settings") }
                            else { next.as_ref().err().map(String::as_str) };
                        let enter = ui.is_window_focused() && !ui.io().want_text_input() && !ui.is_any_item_focused()
                            && ui.is_key_pressed(Key::Enter);
                        let pressed = generate.off(off).show(ui);
                        if (pressed || enter) && off.is_none() {
                            start = next.ok();
                        } else {
                            plan = Some(next);
                        }
                    }
                });
            });
        });
    });
    if app.light_bake.dialog.scope == Scope::Maps && view.pick_levels {
        let query = app.light_bake.dialog.query.trim().to_lowercase();
        let sections = app.light_queue_sections(&query);
        map_list(ui, &mut app.light_bake.dialog, &sections, &mut view.sweep);
    } else {
        view.sweep = None;
    }
    if let Some(plan) = start {
        match app.light_queue_start(plan) {
            Ok(_) => {
                view.inspect = None;
                view.pick_levels = false;
                app.light_bake.dialog.setup = false;
                app.light_bake.dialog.note = None;
            }
            Err(why) => app.light_bake.dialog.note = Some(why),
        }
    }
    let d = &app.light_bake.dialog;
    if let Some(note) = &d.note {
        inset(ui, |_| words::warning(ui, note));
    } else if !queued && !locked && let Some(plan) = plan {
        if let Ok(plan) = &plan {
            inset(ui, |_| words::note(ui, &d.summary_of(plan), None));
        } else if let Err(why) = plan {
            inset(ui, |_| words::note(ui, &why, None));
        }
    }
}

fn plan_levels(app: &App, current: Option<&str>, custom: bool) -> Result<crate::app::light_queue::Plan, String> {
    let d = &app.light_bake.dialog;
    if d.scope == Scope::Current && current.is_some() && !custom {
        return Err("This level keeps its original lighting. Use Pick levels to bake a custom level.".to_owned());
    }
    if d.scope == Scope::Maps && d.picked.is_empty() && d.query.trim().is_empty() && app.light_queue_all_maps().is_empty() {
        return Err("Create a custom level with File > New to bake its lighting.".to_owned());
    }
    let all = if d.scope == Scope::All { app.light_queue_all_maps() } else { Vec::new() };
    d.plan(current, &all)
}

/// The current level may be baked a single area at a time.
fn current_map(ui: &Ui, d: &mut Dialog, count: Option<usize>) {
    let help = ["Bakes every part of the level", "Bakes the part whose number you give"];
    property(ui, "lq-bsps", "Bake", "Choose which areas to bake", |width| {
        d.all_bsps = options(ui, "Bake", "lq-bsps", &BSP_LABELS, &help, usize::from(!d.all_bsps), width) == 0;
    });
    if !d.all_bsps {
        property(ui, "lq-bsp", "Area", "The area number in the room list", |width| {
            let tip = tips::Tip::new("Area", "The first number in the room list, starting at 1");
            let mut area = d.bsp.saturating_add(1);
            kit::field::input_i32(ui, "###lq-bsp", tip, &mut area, width);
            d.bsp = area_index(area, count);
        });
    }
}

fn area_index(number: i32, count: Option<usize>) -> i32 {
    let last = count.unwrap_or(usize::MAX).saturating_sub(1).min(usize::from(u16::MAX));
    number.saturating_sub(1).clamp(0, last as i32)
}

#[test]
fn lightmap_area_numbers_follow_the_room_list() {
    assert_eq!(area_index(1, Some(3)), 0);
    assert_eq!(area_index(2, Some(3)), 1);
    assert_eq!(area_index(9, Some(3)), 2);
    assert_eq!(area_index(i32::MIN, None), 0);
}

/// The searchable multi-select of maps, grouped as the level picker
/// groups them, each group with a select all.
fn map_list(ui: &Ui, d: &mut Dialog, sections: &[Section], sweep: &mut MapSweep) {
    let count = format!("{} selected", d.picked.len());
    property(ui, "lq-search", &count, "Search the custom levels", |width| {
        kit::field::Search::new("lq-search", "Find a level", width).show(ui, &mut d.query, &mut false);
    });
    if sections.is_empty() {
        *sweep = None;
        if !d.query.trim().is_empty() {
            words::note(ui, "No matching levels. Clear the search to see them all.", None);
        }
        return;
    }
    let row = size::row();
    let rows: usize = sections.iter().map(|s| s.maps.len() + 1).sum();
    let width = ui.content_region_avail()[0];
    crate::ui::kit::pane::window::bounded(ui, "##lq-maps", width, row, rows, 12, || {
        let (origin, _) = Area::here(ui, ui.content_region_avail()).corners();
        let view = selection::window(ui);
        let drag = sweep.take().map(|mut drag| {
            let state = drag.follow(ui);
            (drag, state)
        });
        let swept = matches!(&drag, Some((_, Follow::Box { .. } | Follow::Cancelled)));
        let marked = match &drag {
            Some((drag, Follow::Box { point, done })) => {
                if !done {
                    selection::scroll(ui, *point, view);
                }
                let from = [origin[0] + drag.from[0], origin[1] + drag.from[1]];
                Some(selection::bounds(from, selection::clamp(*point, view)))
            }
            _ => None,
        };
        let mut hits = Vec::new();
        for (n, section) in sections.iter().enumerate() {
            let all_on = section.maps.iter().all(|(stem, _)| d.picked.contains(stem));
            let mut toggle = false;
            let label = if all_on { "Clear" } else { "Select all" };
            let reserved = kit::button::button_width(ui, label);
            crate::ui::kit::bar::ends(ui, width, reserved, |end| match end {
                crate::ui::kit::bar::End::Left => words::readout(ui, &section.label, None),
                crate::ui::kit::bar::End::Right => {
                    toggle = tips::told(
                        ui,
                        crate::ui::kit::button::ghost(ui, label, &format!("lq-section-{n}")),
                        "Select or clear every level in this group",
                    );
                }
            });
            if toggle && !swept {
                for (stem, _) in &section.maps {
                    if all_on {
                        d.picked.remove(stem);
                    } else {
                        d.picked.insert(stem.clone());
                    }
                }
            }
            for (stem, title) in &section.maps {
                let on = d.picked.contains(stem);
                let note = if title.eq_ignore_ascii_case(stem) { "" } else { stem.as_str() };
                let hit = Row::new(&format!("lq-map-{n}-{stem}"), title).list().tick(on).note(note)
                    .does("Tick this level or drag a box to select several levels").show(ui);
                let bounds = [hit.at.min, hit.at.max];
                if drag.is_none() && sweep.is_none() && selection::pressed(ui, bounds) {
                    let [x, y] = ui.io().mouse_pos();
                    *sweep = Some(Drag::new(ui, [x - origin[0], y - origin[1]], d.picked.clone()));
                }
                if marked.is_some_and(|rect| selection::overlaps(rect, bounds)) {
                    hits.push(stem.clone());
                }
                if hit.clicked && !swept {
                    if on {
                        d.picked.remove(stem);
                    } else {
                        d.picked.insert(stem.clone());
                    }
                }
            }
        }
        if let Some((drag, state)) = drag {
            match state {
                Follow::Waiting => *sweep = Some(drag),
                Follow::Click => {}
                Follow::Cancelled => d.picked = drag.before,
                Follow::Box { done, .. } => {
                    d.picked = drag.mode.apply(&drag.before, hits);
                    if !done {
                        *sweep = Some(drag);
                        if let Some(rect) = marked {
                            selection::paint(view, rect);
                        }
                    }
                }
            }
        }
    });
}

fn frame(app: &mut App, studio: &Studio, target: Target) {
    if app.frame_area(target) {
        let camera = *app.session.camera();
        app.pairing.level_view.look_from(&camera,std::time::Instant::now());
        studio.play.play.camera_moved(app);
    } else {
        app.notice("This room has no visible surfaces to frame");
    }
}

fn duration(seconds: f64) -> String {
    let seconds = seconds.round().max(1.0) as u64;
    match (seconds / 60, seconds % 60) {
        (0, seconds) => format!("{seconds} s"),
        (minutes, 0) => format!("{minutes} min"),
        (minutes, seconds) => format!("{minutes} min {seconds} s"),
    }
}

fn remaining(item: &crate::app::light_queue::Item) -> f64 {
    item.total as f64 * SECONDS_PER_BSP * f64::from(100 - item.percent) / 100.0
}

fn queue_view(ui: &Ui, app: &mut App, studio: &mut Studio, gpu: &mut Gpu<'_>, view: &mut View, map: &str) {
    let q = &app.light_bake.queue;
    let active = q.active();
    let count = crate::app::frame::plural(q.items.len(), "level", "levels");
    let mut open = !view.hide_queue;
    form::band(ui, "lq-queue-band", "Queue", &count, &mut open);
    view.hide_queue = !open;
    if !open { return; }
    let standard = q.tier == "standard";
    let status = if q.state_name() == "cancelled" {
        "Queue stopped".to_owned()
    } else if !active {
        "Queue ended".to_owned()
    } else if standard {
        let seconds = q.items.iter().filter(|item| !item.state.terminal()).map(remaining).sum();
        format!("About {} left", duration(seconds))
    } else {
        "Baking lightmaps".to_owned()
    };
    progress(ui, &status, Some(q.percent()), "");
    let width = ui.content_region_avail()[0];
    kit::pane::window::bounded(ui,"##lq-queue",width,kit::tile::BAKE_QUEUE_ROW,q.items.len(),6,|| {
        touch::tight(ui,|| {
            for (i,item) in q.items.iter().enumerate() {
                let (icon, state) = match &item.state {
                    ItemState::Queued => (Icon::Clock, "Waiting"),
                    ItemState::Running => (Icon::Light, "Baking"),
                    ItemState::Done => (Icon::Done, "Baked"),
                    ItemState::Kept => (Icon::Done, "Up to date"),
                    ItemState::Failed(_) => (Icon::Error, "Failed"),
                    ItemState::Cancelled => (Icon::Stop, "Stopped"),
                };
                let tip = if let ItemState::Failed(why) = &item.state { why.as_str() } else { "Shows this level" };
                let name = app.name_of_map(&item.map);
                let loaded = app.loaded_map().is_some_and(|open| open.eq_ignore_ascii_case(&item.map));
                let picture = catalogue_picture(app, &item.map, loaded)
                    .and_then(|p| studio.map_list.picture(gpu, &format!("lq-level-{i}"), p));
                let time = match item.state {
                    ItemState::Done => duration(item.seconds),
                    ItemState::Running | ItemState::Queued if standard => format!("~{}", duration(remaining(item))),
                    ItemState::Running => format!("{}%", item.percent),
                    _ => String::new(),
                };
                let detail = match item.bsps {
                    Bsps::One(n) => format!("Area {} · {state}", usize::from(n) + 1),
                    Bsps::All if item.state == ItemState::Running =>
                        format!("Area {} of {} · {state}", item.finished.saturating_add(1), item.total.max(item.finished.saturating_add(1))),
                    Bsps::All => format!("{} · {state}", crate::app::frame::plural(item.total, "area", "areas")),
                };
                let hit = kit::tile::Layer {
                    id: &format!("lq-view-{i}"), tip: tips::Tip::new(&name, tip),
                    note: &detail, share: &time, picture, icon, selected: item.map.eq_ignore_ascii_case(map),
                    focused: ui.is_window_focused(), shown: None,
                }.bake_queue(ui);
                if hit.clicked { view.inspect = Some(item.map.clone()); }
            }
        });
    });
    let mut stop = false;
    let mut again = false;
    let mut output = None;
    let action = if active {
        Button::new("lq-cancel-queue", "Stop queue", "Stops this bake and clears waiting levels").icon(Icon::Stop)
    } else {
        Button::new("lq-new", "New bake", "Chooses levels and quality for another bake")
    };
    inset(ui, |width| {
        bar::ends(ui, width, action.natural(ui), |end| match end {
            bar::End::Left => {
                let job = q.items.iter().find(|i| i.map.eq_ignore_ascii_case(map)).and_then(|i| i.job);
                if Button::new("lq-output", "Show in Output", "Opens the selected bake's steps and log")
                    .tone(Tone::Link).off(job.is_none().then_some("This level has no job yet")).show(ui) { output = job; }
            }
            bar::End::Right if action.show(ui) => {
                stop = active;
                again = !active;
            }
            bar::End::Right => {}
        });
    });
    if stop { app.light_bake.dialog.note = app.light_queue_cancel().err(); }
    if again { app.light_bake.dialog.setup = true; view.inspect = None; }
    if output.is_some() { app.light_bake.show_log = output; }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RoomLight {
    Untracked,
    Waiting,
    Baking,
    Baked,
}

#[derive(Default)]
struct Bake {
    job: Option<u64>,
    tier: Option<String>,
    bsps: Option<Bsps>,
    requested: BTreeSet<usize>,
    status: Option<crate::app::light_bake::BakeStatus>,
    sheets: BTreeSet<(u16, usize)>,
    area: Option<u16>,
    last_sheet: Option<(usize, usize)>,
    running_sheet: Option<(u16, usize)>,
}

impl Bake {
    fn read(app: &App, map: &str, rooms: &[Room]) -> Self {
        let Some(run) = app.light_bake.run_for(map) else { return Self::default() };
        let job = run.job;
        let status = app.light_bake_status(job).ok();
        let area = status.as_ref().filter(|status| !status.done)
            .and_then(|status| status.bsps.iter().find(|bsp| bsp.state == "running")).map(|bsp| bsp.bsp);
        let pages = || app.jobs.bake_pages(job).filter(|page| page.tier == run.ask.tier);
        let mut bake = Self {
            job: Some(job),
            tier: Some(run.ask.tier.clone()),
            bsps: Some(run.ask.bsps),
            requested: run.ask.pages.iter().map(|&page| page as usize).collect(),
            status,
            sheets: pages().map(|page| (page.area, page.index)).collect(),
            area,
            last_sheet: pages().rfind(|page| Some(page.area) == area).map(|p| (p.done, p.total)),
            running_sheet: None,
        };
        if let Some(area) = area {
            let mut unfinished = rooms.iter().filter(|room| room.area == area)
                .filter(|room| bake.room(room) == RoomLight::Waiting).filter_map(|room| room.sheet);
            if let Some(sheet) = unfinished.next() && unfinished.all(|n| n == sheet) {
                bake.running_sheet = Some((area, sheet));
            }
        }
        bake
    }

    fn room(&self, room: &Room) -> RoomLight {
        let Some(sheet) = room.sheet else { return RoomLight::Untracked };
        if !self.requested.is_empty() && !self.requested.contains(&sheet) {
            return RoomLight::Untracked;
        }
        let bsp = self.status.as_ref()
            .and_then(|status| status.bsps.iter().find(|bsp| bsp.bsp == room.area))
            .map(|bsp| bsp.state.as_str());
        let key = (room.area, sheet);
        if matches!(bsp, Some("baked" | "kept")) || self.sheets.contains(&key) {
            RoomLight::Baked
        } else if self.running_sheet == Some(key) {
            RoomLight::Baking
        } else if matches!(bsp, None | Some("running")) && self.status.as_ref().is_some_and(|status| !status.done)
            && self.bsps.is_some_and(|bsps| bsps == Bsps::All || bsps == Bsps::One(room.area))
        {
            RoomLight::Waiting
        } else {
            RoomLight::Untracked
        }
    }
}

fn progress(ui: &Ui, line: &str, percent: Option<u8>, detail: &str) {
    layout::column(ui, |column| {
        column.inset(Pad::sides(space::EDGE, space::GROUP), |body| {
            body.gap(space::edge());
            body.put(|width| {
                let percent = percent.map(|p| format!("{p}%")).unwrap_or_default();
                bar::ends(ui, width, ui.calc_text_size(&percent)[0], |end| match end {
                    bar::End::Left => words::body(ui, line),
                    bar::End::Right if !percent.is_empty() => words::body(ui, &percent),
                    bar::End::Right => {}
                });
            });
            body.put(|width| kit::feedback::progress(ui, width, percent.map(|p| f32::from(p) / 100.0)));
            if !detail.is_empty() {
                body.put(|_| words::muted(ui, detail));
            }
        });
    });
}

fn baking(ui: &Ui, app: &App, view: &mut View, map: &str, here: bool, bake: &Bake) {
    let live = app.light_bake.queue.running().map(|i| &app.light_bake.queue.items[i])
        .filter(|item| item.map.eq_ignore_ascii_case(map));
    if !bake.status.as_ref().is_some_and(|status| !status.done) && live.is_none() {
        return;
    }
    let room = here.then(|| {
        view.rooms.iter().find(|room| Some(room.target) == view.selected && Some(room.area) == bake.area
            && matches!(bake.room(room), RoomLight::Baking | RoomLight::Waiting))
            .or_else(|| view.rooms.iter().find(|r| r.sheet.is_some_and(|sheet| bake.running_sheet == Some((r.area, sheet)))))
    }).flatten();
    let area = bake.area.map(|area| format!("Area {}", usize::from(area) + 1)).unwrap_or_default();
    let title = room.map_or("Baking", |room| room.name.as_str());
    let mut open = !view.hide_baking;
    form::band(ui, "lq-baking", title, &area, &mut open);
    view.hide_baking = !open;
    if open {
        let detail = bake.last_sheet.map(|(done, total)| format!("{done} of {total} sheets finished")).unwrap_or_default();
        let percent = if let Some(job) = bake.job {
            (bake.area.is_some()).then(|| app.light_bake_percent(job))
        } else {
            live.map(|item| item.percent)
        };
        let line = if bake.status.as_ref().is_some_and(|status| status.getting_ready) { "Getting the game ready, the first time only" }
            else if bake.area.is_some() { "Baking light sheets" } else if live.is_some() { "Baking level" } else { "Starting the bake" };
        progress(ui, line, percent, &detail);
    }
}

fn catalogue_picture<'a>(app: &'a App, map: &str, here: bool) -> Option<&'a std::sync::Arc<crate::app::map_pack::Picture>> {
    if map.is_empty() { return None; }
    if let Some(pic) = here.then(|| app.level_card()).flatten().and_then(|c| c.picture.as_ref())
        .or_else(|| app.package_picture(map))
    {
        return Some(pic);
    }
    let catalog = app.level_catalog("");
    catalog.tabs.iter().flat_map(|t| &t.groups).flat_map(|g| &g.entries)
        .find(|e| e.stem.eq_ignore_ascii_case(map) && e.picture.is_some())?.picture
}

fn level(ui: &Ui, studio: &mut Studio, app: &mut App, gpu: &mut Gpu<'_>, map: &str,
    here: bool, size: [f32;2]) -> Option<(kit::card::Shown,Option<Camera>)> {
    if here {
        studio.play.prepare_world(app);
        studio.play.size_world(ui,app);
        let shown = studio.take_world_picture(app);
        // The World's draft view can be selected independently. This page
        // still needs the renderer and its camera for projected rooms.
        let mut rendered = shown.level;
        if !rendered && !shown.engine {
            let now = std::time::Instant::now();
            if let Some(picture) = app.pairing.level_view.place(now) {
                picture.poll(now);
            }
            rendered = app.pairing.level_view.shows(app.session.world_rev());
        }
        if rendered {
            let scale = ui.io().display_framebuffer_scale();
            let px = std::array::from_fn(|i| (size[i] * scale[i]).round() as u32);
            let camera = *app.session.camera();
            app.pairing.level_view.draw_from(&camera, px, std::time::Instant::now());
        }
        let source = if shown.engine {
            app.pairing.picture.as_ref().map(|p| (p,&mut studio.play.game_view,app.pairing.view.drawn()))
        } else if rendered && app.pairing.level_view.by_camera() {
            let pose = crate::play::camera::Pose::of(app.session.camera(),size[0]/size[1]);
            app.pairing.level_view.picture().map(|p| (p,&mut studio.play.level_view,pose))
        } else { None };
        if let Some((picture,display,pose)) = source
            && let Some(f) = picture.frame() && let Some(id) = display.upload(picture,gpu) {
            let dims = [f.width,f.height];
            let cam = pose.map(|p| super::game_view::picture_camera(p,f.camera,dims,crate::play::pane_size::cover(size,dims)));
            return Some(((id,dims),cam));
        }
    }
    let pic = catalogue_picture(app, map, here)?;
    let id = studio.map_list.picture(gpu,"lq-level",pic)?;
    Some(((id,[pic.width,pic.height]),None))
}

fn light(studio: &mut Studio, app: &mut App, gpu: &mut Gpu<'_>, map: &str,
    job: Option<u64>, area: Option<u16>) -> Option<kit::card::Shown> {
    let pic = job.and_then(|id| app.jobs.bake_pages(id).rev()
        .filter(|p| area.is_none_or(|a| a == p.area)).find_map(|p| p.picture.clone()))
        .or_else(|| {
            let b = app.lightmaps_on_disk(map).into_iter().find(|b| area.is_none_or(|a| a == b.bsp))?;
            app.lightmaps_view.thumb(&b.bundle)
        })?;
    Some((studio.map_list.picture(gpu,"lq-light",&pic)?,[pic.width,pic.height]))
}

#[allow(clippy::too_many_arguments)]
fn scene(ui: &Ui, app: &mut App, studio: &mut Studio, gpu: &mut Gpu<'_>, view: &mut View,
    map: &str, here: bool, bake: &Bake) {
    let mut dock = Dock::new(ui, Area::here(ui, ui.content_region_avail()));
    dock.top(size::PANE_TOOLS, |bar| scene_tools(ui, app, studio, view, map, here, bake, bar.width()));
    dock.fill(|stage| scene_picture(ui, app, studio, gpu, view, map, here, bake, stage));
}

fn scene_tools(ui: &Ui, app: &mut App, studio: &mut Studio, view: &mut View, map: &str, here: bool, bake: &Bake, width: f32) {
    let selected = view.selected.filter(|_| here);
    let game = here && matches!(app.game_at(),crate::app::world::GameAt::Here);
    let show_names = !view.light && here && view.has_camera;
    let names = if show_names { ui.calc_text_size("Room names")[0] + size::CHECK + space::tab() } else { 0.0 };
    let mut counts = [0; 3];
    if show_names {
        for room in &view.rooms {
            match bake.room(room) {
                RoomLight::Baked => counts[0] += 1,
                RoomLight::Baking => counts[1] += 1,
                RoomLight::Waiting => counts[2] += 1,
                RoomLight::Untracked => {}
            }
        }
    }
    let statuses = ["baked", "baking", "waiting"];
    let summary = statuses.into_iter().zip(counts)
        .filter(|&(_, count)| count > 0).map(|(state, count)| format!("{count} {state}"))
        .collect::<Vec<_>>().join("   ");
    let summary_width = ui.calc_text_size(&summary)[0] + bar::DOCUMENT_GAP;
    let show_summary = !summary.is_empty() && width - names - summary_width >= size::DOC_MIN;
    let right = names + if show_summary { summary_width } else { 0.0 };
    bar::ground(ui, width, size::PANE_TOOLS);
    bar::document_tools(|| bar::tools(ui, "lq-tools", width, right, |end, room| {
        if matches!(end, bar::End::Right) {
            if show_names {
                let tip = tips::Tip::new("Room names", "Label the rooms in the level view");
                let mut names = !view.hide_names;
                kit::button::check(ui, "lq-names", &tip, &mut names, false, None);
                view.hide_names = !names;
            }
            if show_summary {
                bar::gap(ui);
                bar::said(ui, &summary);
            }
            return;
        }
        if !map.is_empty() {
            let name = app.name_of_map(map);
            let tip = tips::Tip::new("Level", "Inspect a level in the queue");
            Combo::new("lq-map", tip, &name, size::LEVEL_CHOOSER.min(room)).icon(Icon::Level).bar().list(ui, || {
                for (i, item) in app.light_bake.queue.items.iter().enumerate() {
                    let name = app.name_of_map(&item.map);
                    if MenuRow::new(&format!("lq-map-{i}"), &name).radio(item.map == map).does("Shows this level").show(ui) {
                        view.inspect = Some(item.map.clone());
                    }
                }
                if let Some(current) = app.light_bake_map(None)
                    && !app.light_bake.queue.items.iter().any(|i| i.map == current)
                    && MenuRow::new("lq-map-open", &app.name_of_map(&current)).radio(current == map).does("Shows the open level").show(ui)
                {
                    view.inspect = Some(current);
                }
            });
            bar::gap(ui);
        }
        let choices = [
            ("Rooms", "Shows the level and the rooms it contains"),
            ("Light only", "Shows the latest ambient sheet for the area"),
            ("In game", "Inspects the open level in the game"),
        ];
        let ids = ["lq-mode-0", "lq-mode-1", "lq-game"];
        let off = [None, None, (!game).then_some("Connect the game to this level first")];
        let picked = tabs::named_choices(ui, "lq-mode", &ids, &choices, &off, usize::from(view.light), None);
        if let Some(i @ 0..=1) = picked {
            view.light = i == 1;
        } else if picked == Some(2) {
            if let Some(r) = selected { frame(app,studio,r); }
            if let Err(why) = app.go(Dest::Level) { app.error(why); } else { studio.play.focus_level_game(app); }
        }
        if !view.light && here {
            bar::next(ui);
            if kit::button::Tool::new("#lq-frame", Icon::Fit, "Frame room", "Centres the selected room in the view")
                .off(selected.is_none().then_some("Pick a room first")).show(ui)
                && let Some(r) = selected { frame(app,studio,r); }
        }
    }));
}

#[allow(clippy::too_many_arguments)]
fn scene_picture(ui: &Ui, app: &mut App, studio: &mut Studio, gpu: &mut Gpu<'_>, view: &mut View,
    map: &str, here: bool, bake: &Bake, frame_area: Area) {
    let job = bake.job;
    let size = frame_area.size();
    let area = view.rooms.iter().find(|r| here && Some(r.target) == view.selected).map(|r| r.area);
    let picture = if view.light {
        light(studio,app,gpu,map,job,area).map(|p| (p,None))
    } else { level(ui,studio,app,gpu,map,here,size) };
    let empty = if map.is_empty() { "Open a level to see its rooms" } else if view.light {
        "No light sheet is available for this area yet"
    } else if here { "Waiting for the level picture" } else { "Open this level to see its rooms" };
    view.has_camera = picture.is_some_and(|(_, camera)| camera.is_some());
    let help = if view.light { "Latest light sheet for this area" }
        else if view.has_camera { "Click a room or use the arrow keys to select it" }
        else if here { "Choose a room in Properties or use the arrow keys" }
        else { "Open the level to select a room" };
    let stage = kit::stage::Stage {
        id:"lq-scene", icon:Icon::Light, picture:picture.map(|p| p.0.0),
        tip:tips::Tip::new("Lightmaps",help), words:if picture.is_some() { "" } else { empty }, busy:false,
    };
    let ([x, y], _) = frame_area.corners();
    let hit = if let Some(((_,dims),camera)) = picture {
        if camera.is_none() && !view.light {
            let (from, to) = kit::card::cover_uv(dims, size, [0.5; 2]);
            stage.show_part(ui, size, &[], [from, to])
        } else if camera.is_none() {
            let scale = (size[0]/dims[0].max(1) as f32).min(size[1]/dims[1].max(1) as f32);
            let draw = dims.map(|d| (scale*d as f32).max(1.0));
            frame_area.stick(Stick::Centre, draw).draw(ui, |sheet| stage.show(ui, sheet.size())).unwrap_or_default()
        } else {
            let [l,t,r,b] = crate::play::pane_size::cover(size,dims);
            stage.show_part(ui,size,&[],[[l,t],[r,b]])
        }
    } else { stage.show(ui,size) };
    if here && !view.light {
        if hit.touch.key(ui,Key::RightArrow) || hit.touch.key(ui,Key::DownArrow) { view.step(1); }
        if hit.touch.key(ui,Key::LeftArrow) || hit.touch.key(ui,Key::UpArrow) { view.step(-1); }
        if let Some((_,Some(camera))) = picture {
            let geoms = app.areas.geoms(&app.session);
            let aspect = size[0]/size[1];
            if let Some([u,v]) = hit.at {
                let ray = camera.ray(u,v,aspect);
                view.selected = geometry_edit::areas::pick_area(&geoms,ray.origin,ray.dir)
                    .map(|p| p.0).filter(|t| view.rooms.iter().any(|r| r.target == *t));
            }
            let mut labels = Vec::new();
            let mut placed = Vec::new();
            let (min, max) = frame_area.pad(Pad::all(space::edge())).corners();
            let picked = |r: &&Room| Some(r.target) == view.selected;
            let baking = |r: &&Room| bake.room(r) == RoomLight::Baking;
            for r in view.rooms.iter().filter(picked)
                .chain(view.rooms.iter().filter(|r| !picked(r) && baking(r)))
                .chain(view.rooms.iter().filter(|r| !picked(r) && !baking(r)))
            {
                let picked = view.selected == Some(r.target);
                let state = bake.room(r);
                let bright = picked || state == RoomLight::Baking;
                let Some(g) = geoms.iter().find(|g| g.target == r.target) else { continue };
                let at = |s: [f32;2]| [x+s[0]*size[0],y+s[1]*size[1]];
                let stride = (g.tris.len()*3).div_ceil(800).max(1);
                let points: Vec<_> = g.tris.iter().flatten().step_by(stride)
                    .filter_map(|p| camera.project(*p,aspect)).map(at).collect();
                let hull = geometry_edit::areas::convex_hull(&points);
                if hull.len() < 3 { continue; }
                let ink = if bright { kit::tokens::STAGE_LINK } else { theme::white(0.32) };
                kit::overlay::region(ui, &hit.touch, &hull, ink, bright, state == RoomLight::Waiting, None);
                if (bright || !view.hide_names) && let Some(point) = camera.project(g.center(), aspect) {
                    let [x, y] = at(point);
                    let width = ui.calc_text_size(&r.name)[0].ceil() + 2.0 * space::WORD;
                    if x - width * 0.5 >= min[0] && x + width * 0.5 <= max[0]
                        && y >= min[1] && y + 2.0 * size::TOOL < max[1]
                        && reserve_label(&mut labels, [x, y], [width, size::TOOL])
                    {
                        placed.push((r.name.as_str(), Area::new([x - width * 0.5, y], [width, size::TOOL])));
                    }
                }
            }
            for (name, label) in placed {
                label.overlay(ui, |area| {
                    let ([left, _], [_, foot]) = area.corners();
                    bar::facts(ui, [left, foot], area.width(), name, "");
                });
            }
        }
    }
    if let Some(_menu) = kit::menu::context(ui,"lq-here",&hit.touch) {
        if MenuRow::new("frame-light-room","Frame room").does("Centres this room")
            .off((!here || view.selected.is_none()).then_some("Select a room in the open level first")).show(ui)
            && let Some(t) = view.selected { frame(app,studio,t); }
        if MenuRow::new("light-output","Show in Output").does("Opens this bake's steps")
            .off(job.is_none().then_some("This level has no bake in Output")).show(ui) { app.light_bake.show_log = job; }
        if MenuRow::new("lq-scene-properties", "Properties").does("Shows the room list and light sheet numbers").show(ui) {
            view.properties = true;
        }
    }
    let level = app.name_of_map(map);
    let room = view.rooms.iter().find(|r| here && Some(r.target) == view.selected);
    let name = room.map_or_else(|| level.clone(), |r| format!("{level}  ·  {}", r.name));
    let last = job.and_then(|id| app.jobs.bake_pages(id).next_back());
    let facts = if let Some(p) = last {
        format!("Area {}    {} of {} sheets at {}", usize::from(p.area)+1, p.done, p.total, p.tier)
    } else if here && !view.has_camera && !view.light {
        "Level preview. Choose a room in Properties.".to_owned()
    } else if !here { format!("Open {level} to select rooms") } else { String::new() };
    if !map.is_empty() {
        let inner = frame_area.pad(Pad::all(space::edge()));
        let chip = [inner.width(), size::CHIP];
        let show = |place, name: &str, facts: &str| {
            inner.stick(place, chip).overlay(ui, |area| {
                let ([left, _], [_, foot]) = area.corners();
                bar::facts(ui, [left, foot], area.width(), name, facts);
            });
        };
        show(Stick::BottomLeft, &name, &facts);
    }
}

/// Nearby rooms can project to the same point. Reserve the picked name
/// first, then fit the other names without obscuring it.
fn reserve_label(labels: &mut Vec<[f32; 4]>, [x, y]: [f32; 2], [w, h]: [f32; 2]) -> bool {
    let left = x - w * 0.5;
    let right = x + w * 0.5;
    if labels.iter().any(|&[l, t, r, b]| left < r && right > l && y < b && y + h > t) {
        return false;
    }
    labels.push([left, y, right, y + h]);
    true
}

#[test]
fn lightmap_labels_leave_the_selected_name_clear() {
    let mut labels = Vec::new();
    assert!(reserve_label(&mut labels, [80.0, 40.0], [60.0, 24.0]));
    assert!(!reserve_label(&mut labels, [100.0, 50.0], [70.0, 24.0]));
    assert!(reserve_label(&mut labels, [80.0, 64.0], [60.0, 24.0]));
    assert_eq!(labels.len(), 2);
}

#[test]
fn lightmap_settings_share_one_grid_in_both_themes() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::layout_check;
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for width in [1000.0, 1440.0] {
        for palette in [theme::Theme::Dark, theme::Theme::Light] {
            let _shot = theme::photograph(palette);
            let size = [width, 800.0];
            let Ok(mut h) = Headless::new(size, 1.0) else { return };
            let mut app = App::new();
            app.open_tool_page(LinkPage::GenerateLightmaps);
            for _ in 0..4 { h.frame(&mut app, 1.0/60.0).unwrap(); }
            let bounds = |id: &str| h.scene.find(id).unwrap().0;
            let title = bounds("Bake lightmaps###lq-title");
            assert_eq!(title[3] - title[1], size::PANE_TITLE);
            let memory = bounds("###lq-memory");
            let skip = bounds("###lq-skip");
            assert_eq!(memory[0], skip[0], "Memory and Skip share the inspector column");
            for id in ["###lq-memory", "###lq-scope", "###lq-generate"] {
                let bounds = bounds(id);
                assert_eq!(bounds[3] - bounds[1], size::FIELD, "{id}");
            }
            let first = bounds("###lq-tier");
            let last = bounds("###lq-tier-2");
            assert!(last[0] > first[0]);
            assert!(((first[2] - first[0]) - (last[2] - last[0])).abs() <= 1.0);
            assert!(first[3] - first[1] > size::FIELD);
            assert!(bounds("###lq-scope-2")[0] > bounds("###lq-scope")[0]);
            assert_eq!(bounds("###lq-scope")[1], bounds("###lq-generate")[1]);
            assert!(bounds("###lq-pane-0")[1] > bounds("###lq-generate")[1]);
            assert!(app.light_bake.dialog.note.is_none());
            let found: Vec<_> = layout_check::check(&h.scene.items, &h.scene.windows, size).into_iter()
                .chain(layout_check::check_items(&h.scene.items, &h.scene.windows))
                .filter(|f| f.window.contains("bake-settings")).collect();
            assert!(found.is_empty(), "{palette:?} {width}: {found:#?}");
        }
    }
}

#[test]
fn cancel_leaves_lightmaps_without_starting_a_job() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button as Mouse, Step};
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut app = App::new();
    app.open_tool_page(LinkPage::GenerateLightmaps);
    for _ in 0..4 { h.frame(&mut app, 1.0/60.0).unwrap(); }
    let top = |id: &str| h.scene.find(id).unwrap().0[1];
    assert!(top("###lq-quality") < top("###lq-tier"));
    assert!(top("###lq-tier") < top("###lq-memory"));
    assert!(top("###lq-skip") < top("###lq-levels"));
    assert!(top("###lq-levels") < top("###lq-scope"));
    assert!(h.scene.find("###lq-bsps").is_err(), "no area picker without a custom level");
    assert!(h.scene.find("###lq-generate").is_ok());
    h.step(&mut app, &Step::Click("##lq-title-Pane menu".into(), Mouse::Left)).unwrap();
    h.step(&mut app, &Step::Click("###menu-lq-cancel".into(), Mouse::Left)).unwrap();
    h.frame(&mut app, 1.0/60.0).unwrap();
    assert!(!app.light_bake.dialog.open);
    assert!(!app.light_bake.queue.active());
    assert!(h.scene.find("###lq-generate").is_err());
}
