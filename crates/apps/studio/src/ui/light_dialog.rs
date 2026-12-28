//! Level > Lightmaps. The page observes the app's queue, which also runs
//! with the page closed. See docs/apps/studio/light-lens.md.
use super::{Studio, kit};
use kit::{bar, button::Button, icon::Icon, menu::MenuRow, row::Row, tokens::{size, space}, touch, words};
use crate::app::shell::{Dest, LinkPage};
use crate::viewport::Gpu;
use dear_imgui_rs::Key;
use geometry_edit::Target;
use scenario_edit::geometry::Camera;
use std::collections::BTreeSet;

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::light_queue::{Dialog, ItemState, Scope, Section};
use crate::theme;
use crate::ui::kit::selection::{self, Drag, Follow};
use crate::ui::kit::tips;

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

#[derive(Default)]
pub(super) struct View {
    width: f32,
    sweep: MapSweep,
    hide_names: bool,
    has_camera: bool,
    light: bool,
    hide_quality: bool,
    hide_levels: bool,
    hide_rooms: bool,
    inspect: Option<String>,
    selected: Option<Target>,
    rev: Option<u64>,
    rooms: Vec<Room>,
}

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
    let job = app.light_bake.run_for(&map).map(|r| r.job);
    let [x,y] = ui.cursor_screen_pos();
    let [w,h] = ui.content_region_avail();
    let ends = [size::RIGHT.0, (w * 0.52).clamp(size::EMPTY_WIDTH, size::RIGHT.1[1])];
    let usual = (w * 0.275).clamp(ends[0], ends[1]);
    let side = if view.width == 0.0 { usual } else { view.width }.clamp(ends[0], ends[1]).min(w);
    let stacked = w < size::EMPTY_WIDTH + ends[0] + size::PANE_GAP;
    let width = if stacked { w } else { w-side-size::PANE_GAP };
    let height = if stacked { h*0.44 } else { h };
    touch::still(ui, "##bake-scene", [width,height], || {
        scene(ui, app, studio, gpu, &mut view, &map, here, job);
    });
    if stacked {
        ui.set_cursor_screen_pos([x,y+height]);
    } else {
        ui.set_cursor_screen_pos([x+width,y]);
        let mut next = side;
        kit::pane::Splitter { id: "lq-divider", upright: true, length: h, after: true, usual: &[usual], ends }
            .show(ui, &mut next);
        if next != side { view.width = if next == usual { 0.0 } else { next }; }
        ui.set_cursor_screen_pos([x+w-side,y]);
    }
    kit::form::form(ui, "bake-settings", || {
        words::section(ui,"Bake lightmaps");
        if !app.light_bake.queue.items.is_empty() && !app.light_bake.dialog.setup {
            queue_view(ui,app,&mut view,&map);
        } else if form(ui, app, &mut view) {
            app.close_tool_page(LinkPage::GenerateLightmaps);
        }
        if here && !view.rooms.is_empty() {
            let n = view.rooms.len().to_string();
            let mut open = !view.hide_rooms;
            kit::form::section(ui,"lq-rooms","Rooms",&n,&mut open,|| {
                touch::tight(ui, || {
                    for (i,r) in view.rooms.iter().enumerate() {
                        let note = r.sheet.map_or_else(|| "No sheet".into(), |p| format!("Sheet {}",p+1));
                        let hit = Row::new(&format!("lq-room-{i}"),&r.name).list().icon(Icon::Light)
                            .selected(view.selected == Some(r.target),true).note(&note).does("Selects this room. Return frames it").show(ui);
                        if hit.clicked || hit.opened || hit.at.focused { view.selected = Some(r.target); }
                        if hit.opened { frame(app,studio,r.target); }
                    }
                });
            });
            view.hide_rooms = !open;
        }
    });
    if ui.is_key_pressed(Key::Escape) && !ui.io().want_text_input()
        && !ui.is_popup_open_with_flags("",dear_imgui_rs::PopupQueryFlags::ANY_POPUP) {
        view.sweep = None;
        view.inspect = None;
        app.close_tool_page(LinkPage::GenerateLightmaps);
    }
    studio.light_view = view;
}

/// The setup form; whether it was closed.
fn form(ui: &Ui, app: &mut App, view: &mut View) -> bool {
    let sweep = &mut view.sweep;
    app.light_queue_count_current();
    let current = app.light_bake_map(None);
    let query = app.light_bake.dialog.query.trim().to_lowercase();
    let queued = app.light_bake.queue.active() || app.light_bake_running();
    let custom = app.light_bake_custom_map().is_some();
    let d = &mut app.light_bake.dialog;
    let mut quality = !view.hide_quality;
    let note = if quality { "" } else { TIER_LABELS[d.tier] };
    kit::form::section(ui, "lq-quality", "Quality", note, &mut quality, || {
        let fields = kit::form::Settings::new(ui, &["Detail", "Memory"]);
        fields.show(ui, "Detail", |w| {
            if let Some(i) = kit::tabs::choice(ui, "Detail", &TIER_LABELS, &TIER_DOES, "lq-tier", d.tier, w) {
                d.tier = i;
            }
        });
        fields.show(ui, "Memory", |w| {
            if let Some(i) = kit::tabs::choice(ui, "Memory", &MEMORY_LABELS, &MEMORY_DOES, "lq-memory", d.memory, w) {
                d.memory = i;
            }
        });
        let skip = tips::Tip::new("Skip levels already up to date", "Keep areas already baked at this quality or higher");
        kit::button::check(ui, "lq-skip", &skip, &mut d.skip_up_to_date, false, None);
    });
    view.hide_quality = !quality;
    let mut levels = !view.hide_levels;
    let note = if levels { "" } else { SCOPE_LABELS[d.scope as usize] };
    kit::form::section(ui, "lq-levels", "Levels", note, &mut levels, || {
        let tips = ["Bake the open level", "Choose which levels to bake", "Bake every custom level"];
        if let Some(i) = kit::tabs::choice(ui, "Levels", &SCOPE_LABELS, &tips, "lq-scope", d.scope as usize, ui.content_region_avail()[0]) {
            d.scope = [Scope::Current, Scope::Maps, Scope::All][i];
            d.note = None;
        }
    });
    view.hide_levels = !levels;
    let scope = d.scope;
    let sections = if scope == Scope::Maps { app.light_queue_sections(&query) } else { Vec::new() };
    let all = if scope == Scope::All { app.light_queue_all_maps() } else { Vec::new() };
    let d = &mut app.light_bake.dialog;
    if !levels || d.scope != Scope::Maps {
        *sweep = None;
    }
    if levels {
        match d.scope {
            Scope::Current if custom => {
                let count = current.as_ref().and_then(|map| d.counts.get(map)).copied();
                current_map(ui, d, count);
            }
            Scope::Maps => map_list(ui, d, &sections, sweep),
            _ => {}
        }
    }
    let plan = if scope == Scope::Current && current.is_some() && !custom {
        Err("This level keeps its original lighting. Use Pick levels to bake a custom level.".to_owned())
    } else if scope == Scope::Maps && query.is_empty() && sections.is_empty() && d.picked.is_empty() {
        Err("Create a custom level with File > New to bake its lighting.".to_owned())
    } else { d.plan(current.as_deref(), &all) };
    match &plan {
        Ok(p) => words::note(ui, &d.summary_of(p), None),
        Err(why) => words::note(ui, why, Some(theme::WARN)),
    }
    if let Some(note) = &d.note {
        words::note(ui, note, Some(theme::WARN));
    }
    let off = match &plan {
        _ if queued => Some("A bake queue is running"),
        Err(why) => Some(why.as_str()),
        Ok(_) => None,
    };
    let has_queue = !app.light_bake.queue.items.is_empty();
    let (generate, cancel) = crate::ui::kit::bar::action_group(ui, |row| {
        let generate = tips::told(ui, row.primary_action_off("Generate", "lq-generate", off), "Queue these levels and start baking");
        let cancel = tips::told(ui, row.ghost("Cancel", "lq-cancel"), "Closes this without baking anything");
        if has_queue && tips::told(ui, row.ghost("Show queue", "lq-show-queue"), "Goes back to the maps that are baking or waiting") {
            d.setup = false;
        }
        (generate, cancel)
    });
    let enter = ui.is_window_focused() && !ui.io().want_text_input() && !ui.is_any_item_focused()
        && ui.is_key_pressed(Key::Enter);
    if (generate || enter && off.is_none()) && let Ok(plan) = plan {
        match app.light_queue_start(plan) {
            Ok(_) => {
                view.inspect = None;
                app.light_bake.dialog.setup = false;
                app.light_bake.dialog.note = None;
            }
            Err(why) => app.light_bake.dialog.note = Some(why),
        }
    }
    cancel
}

/// Which areas of the open custom level to bake.
fn current_map(ui: &Ui, d: &mut Dialog, count: Option<usize>) {
    let choices = [
        (BSP_LABELS[0], "Bakes every part of the level"),
        (BSP_LABELS[1], "Bakes the one part whose number you give"),
    ];
    crate::ui::kit::bar::action_group(ui, |row| {
        let selected = row.item(crate::ui::kit::tabs::switch_width(ui, &choices), |ui| {
            crate::ui::kit::tabs::segmented_tips(
                ui, &BSP_LABELS, &choices.map(|(_, does)| does), "lq-bsps", usize::from(!d.all_bsps),
            )
        });
        if let Some(i) = selected {
            d.all_bsps = i == 0;
        }
        if !d.all_bsps {
            let tip = tips::Tip::new("Area", "The first number in the room list, starting at 1");
            let width = size::FORM_VALUE_MIN;
            let mut area = d.bsp.saturating_add(1);
            row.item(width, |ui| kit::field::input_i32(ui, "Area###lq-bsp", tip, &mut area, width));
            d.bsp = area_index(area, count);
        }
    });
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
    kit::field::Search::new("lq-search", "Find a level", ui.content_region_avail()[0]).show(ui, &mut d.query, &mut false);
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
        let origin = ui.cursor_screen_pos();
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

fn queue_view(ui: &Ui, app: &mut App, view: &mut View, map: &str) {
    let q = &app.light_bake.queue;
    let active = q.active();
    let remaining = if active { format!("    About {:.0} s left", q.estimate_seconds().ceil()) } else { String::new() };
    words::section(ui, format!("Queue · {}", crate::app::frame::plural(q.items.len(), "level", "levels")));
    words::body(ui,format!("{}   {}%{remaining}", q.tier, q.percent()));
    kit::feedback::progress(ui,ui.content_region_avail()[0],Some(f32::from(q.percent())/100.0));
    let mut stop = false;
    let mut again = false;
    let mut output = None;
    bar::action_group(ui,|row| {
        if active {
            stop = row.show(Button::new("lq-cancel-queue","Stop queue","Stops this bake and clears waiting levels"));
        } else {
            again = row.show(Button::new("lq-new","New bake","Chooses levels and quality for another bake"));
        }
        let job = q.items.iter().find(|i| i.map == map).and_then(|i| i.job);
        if row.show(Button::new("lq-output","Show in Output","Opens the selected bake's steps and log")
            .off(job.is_none().then_some("This level has no job yet"))) { output = job; }
    });
    if active { words::muted(ui,"Closing this page leaves the queue running."); }
    let width = ui.content_region_avail()[0];
    kit::pane::window::bounded(ui,"##lq-queue",width,size::row(),q.items.len(),10,|| {
        touch::tight(ui,|| {
            for (i,item) in q.items.iter().enumerate() {
                let (icon,note) = match &item.state {
                    ItemState::Queued => (Icon::Clock,"Waiting".into()),
                    ItemState::Running => (Icon::Play,format!("{}%", item.percent)),
                    ItemState::Done => (Icon::Done,format!("Baked in {:.1} s",item.seconds)),
                    ItemState::Kept => (Icon::Done,"Up to date".into()),
                    ItemState::Failed(_) => (Icon::Error,"Failed".into()),
                    ItemState::Cancelled => (Icon::Stop,"Stopped".into()),
                };
                let tip = if let ItemState::Failed(why) = &item.state { why.as_str() } else { "Shows this level" };
                let name = app.name_of_map(&item.map);
                let hit = Row::new(&format!("lq-view-{i}"),&name).list().icon(icon).note(&note)
                    .selected(item.map == map,true).does(tip).show(ui);
                if hit.clicked || hit.opened { view.inspect = Some(item.map.clone()); }
            }
        });
    });
    if stop { app.light_bake.dialog.note = app.light_queue_cancel().err(); }
    if again { app.light_bake.dialog.setup = true; view.inspect = None; }
    if output.is_some() { app.light_bake.show_log = output; }
    if let Some(reason) = &app.light_bake.dialog.note { words::warning(ui,reason); }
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
        let source = if shown.engine {
            app.pairing.picture.as_ref().map(|p| (p,&mut studio.play.game_view,app.pairing.view.drawn()))
        } else if rendered && app.pairing.level_view.by_camera() {
            let pose = crate::play::camera::Pose::of(app.session.camera(),size[0]/size[1]);
            app.pairing.level_view.picture().map(|p| (p,&mut studio.play.level_view,pose))
        } else { None };
        if let Some((picture,display,pose)) = source
            && let Some(f) = picture.frame() && let Some(id) = display.upload(picture,gpu) {
            let dims = [f.width,f.height];
            let cam = pose.map(|p| super::game_view::picture_camera(p,f.camera,dims,crate::play::pane_size::crop(size,dims,1.0)));
            return Some(((id,dims),cam));
        }
    }
    let catalog = app.level_catalog("");
    let pic = here.then(|| app.level_card()).flatten().and_then(|c| c.picture.as_ref()).or_else(||
        catalog.tabs.iter().flat_map(|t| &t.groups).flat_map(|g| &g.entries)
            .find(|e| e.stem.eq_ignore_ascii_case(map) && e.picture.is_some())?.picture)?;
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
    map: &str, here: bool, job: Option<u64>) {
    let selected = view.rooms.iter().find(|r| here && Some(r.target) == view.selected);
    let area = selected.map(|r| r.area);
    let game = here && matches!(app.game_at(),crate::app::world::GameAt::Here);
    bar::action_group(ui,|row| {
        let choices = [("Rooms","Shows the level and the rooms it contains"),("Light only","Shows the latest ambient sheet for the area")];
        if let Some(i) = row.item(kit::tabs::switch_width(ui,&choices),|ui|
            kit::tabs::segmented_tips(ui,&choices.map(|p|p.0),&choices.map(|p|p.1),"lq-mode",usize::from(view.light))) {
            view.light = i == 1;
        }
        if row.show(Button::new("lq-game","In game","Inspects the open level in the game")
            .off((!game).then_some("Connect the game to this level first"))) {
            if let Some(r) = selected { frame(app,studio,r.target); }
            if let Err(why) = app.go(Dest::Level) { app.error(why); } else { studio.play.focus_level_game(app); }
        }
        if !view.light && here {
            if row.show(Button::new("lq-frame","Frame room","Centres the selected room in the view")
                .off(selected.is_none().then_some("Pick a room first"))) && let Some(r) = selected { frame(app,studio,r.target); }
            if view.has_camera {
                let tip = tips::Tip::new("Room names", "Label the rooms in the level view");
                let mut names = !view.hide_names;
                let width = ui.calc_text_size(tip.name)[0] + size::CHECK + space::tab();
                row.item(width, |ui| kit::button::check(ui, "lq-names", &tip, &mut names, false, None));
                view.hide_names = !names;
            }
        }
    });
    let [w,h] = ui.content_region_avail();
    let size = [w.max(1.0),(h-size::BAND).max(1.0)];
    let picture = if view.light {
        light(studio,app,gpu,map,job,area).map(|p| (p,None))
    } else { level(ui,studio,app,gpu,map,here,size) };
    let empty = if map.is_empty() { "Open a level to see its rooms" } else if view.light {
        "No light sheet is available for this area yet"
    } else if here { "Waiting for the level picture" } else { "Open this level to see its rooms" };
    view.has_camera = picture.is_some_and(|(_, camera)| camera.is_some());
    let help = if view.light { "Latest light sheet for this area" }
        else if view.has_camera { "Click a room or use the arrow keys to select it" }
        else if here { "Choose a room from the list or use the arrow keys" }
        else { "Open the level to select a room" };
    let stage = kit::stage::Stage {
        id:"lq-scene", icon:Icon::Light, picture:picture.map(|p| p.0.0),
        tip:tips::Tip::new("Lightmaps",help), words:if picture.is_some() { "" } else { empty }, busy:false,
    };
    let [x,y] = ui.cursor_screen_pos();
    let hit = if let Some(((_,dims),camera)) = picture {
        if camera.is_none() && !view.light {
            let (from, to) = kit::card::cover_uv(dims, size, [0.5; 2]);
            stage.show_part(ui, size, &[], [from, to])
        } else if camera.is_none() {
            let scale = (size[0]/dims[0].max(1) as f32).min(size[1]/dims[1].max(1) as f32);
            let draw = dims.map(|d| (scale*d as f32).max(1.0));
            ui.set_cursor_screen_pos([x+(w-draw[0])*0.5,y+(size[1]-draw[1])*0.5]);
            stage.show(ui,draw)
        } else {
            let [l,t,r,b] = crate::play::pane_size::crop(size,dims,1.0);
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
            let status = job.and_then(|id| app.light_bake_status(id).ok());
            let pages: BTreeSet<_> = job.into_iter().flat_map(|id| app.jobs.bake_pages(id))
                .filter(|p| job.and_then(|id| app.light_bake.run(id)).is_some_and(|run| run.ask.tier == p.tier))
                .map(|p| (p.area,p.index)).collect();
            let mut labels = Vec::new();
            let selected = view.selected;
            let picked = |r: &&Room| Some(r.target) == selected;
            for r in view.rooms.iter().filter(picked).chain(view.rooms.iter().filter(|r| !picked(r))) {
                let picked = view.selected == Some(r.target);
                let state = status.as_ref().and_then(|s| s.bsps.iter().find(|b| b.bsp == r.area)).map(|b| b.state.as_str());
                let done = matches!(state,Some("baked"|"kept")) || r.sheet.is_some_and(|n| pages.contains(&(r.area,n)));
                let waiting = !done && r.sheet.is_some() && status.as_ref().is_some_and(|s| !s.done)
                    && job.and_then(|id| app.light_bake.run(id)).is_some_and(|run| match run.ask.bsps {
                        crate::app::light_bake::Bsps::One(n) => n == r.area,
                        crate::app::light_bake::Bsps::All => true,
                    });
                if !picked && view.hide_names && !waiting && !done { continue; }
                let Some(g) = geoms.iter().find(|g| g.target == r.target) else { continue };
                let at = |s: [f32;2]| [x+s[0]*size[0],y+s[1]*size[1]];
                let stride = (g.tris.len()*3).div_ceil(800).max(1);
                let points: Vec<_> = g.tris.iter().flatten().step_by(stride)
                    .filter_map(|p| camera.project(*p,aspect)).map(at).collect();
                let hull = geometry_edit::areas::convex_hull(&points);
                let ink = if picked { kit::tokens::LINK } else if done { theme::OK } else { kit::tokens::LABEL };
                let name = camera.project(g.center(),aspect).filter(|_| picked || !view.hide_names)
                    .map(at).filter(|&p| {
                        let width = ui.calc_text_size(&r.name)[0] + 2.0 * space::edge();
                        reserve_label(&mut labels, p, [width, size::BAND])
                    }).map(|p| (r.name.as_str(), p));
                kit::overlay::region(ui,&hit.touch,&hull,ink,picked,waiting,name);
            }
        }
    }
    if let Some(_menu) = kit::menu::context(ui,"lq-here",&hit.touch) {
        if MenuRow::new("frame-light-room","Frame room").does("Centres this room")
            .off((!here || view.selected.is_none()).then_some("Select a room in the open level first")).show(ui)
            && let Some(t) = view.selected { frame(app,studio,t); }
        if MenuRow::new("light-output","Show in Output").does("Opens this bake's steps")
            .off(job.is_none().then_some("This level has no bake in Output")).show(ui) { app.light_bake.show_log = job; }
    }
    ui.set_cursor_screen_pos([x,y+size[1]]);
    let level = app.name_of_map(map);
    let room = view.rooms.iter().find(|r| here && Some(r.target) == view.selected);
    let name = room.map_or_else(|| level.clone(), |r| format!("{level}  ·  {}", r.name));
    let last = job.and_then(|id| app.jobs.bake_pages(id).next_back());
    if let Some(p) = last {
        words::body(ui,format!("{name}    Area {}    {} of {} sheets at {}",usize::from(p.area)+1,p.done,p.total,p.tier));
    } else if here && !view.has_camera && !view.light {
        words::muted(ui,format!("{name}  ·  Level preview. Choose a room from the list."));
    } else if here { words::muted(ui,name); }
    else if !map.is_empty() { words::muted(ui,format!("Open {level} to select rooms")); }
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
fn cancel_leaves_lightmaps_without_starting_a_job() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button as Mouse, Step};
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut app = App::new();
    app.open_tool_page(LinkPage::GenerateLightmaps);
    for _ in 0..4 { h.frame(&mut app, 1.0/60.0).unwrap(); }
    let top = |id: &str| h.scene.find(id).unwrap().0[1];
    assert!(top("###lq-tier-0") < top("###lq-memory-0"));
    assert!(top("###lq-skip") < top("###lq-scope-0"));
    assert!(h.scene.find("###lq-bsps-0").is_err(), "no area picker without a custom level");
    assert!(h.scene.find("###lq-generate").is_ok());
    h.step(&mut app, &Step::Click("###lq-cancel".into(), Mouse::Left)).unwrap();
    h.frame(&mut app, 1.0/60.0).unwrap();
    assert!(!app.light_bake.dialog.open);
    assert!(!app.light_bake.queue.active());
    assert!(h.scene.find("###lq-generate").is_err());
}
