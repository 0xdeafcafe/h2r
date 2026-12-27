//! Game > Objects (docs/apps/studio/frame-world.md, "Engine pages"): a
//! live memory view of the paired game's engine, never of the open
//! scenario. The process footprint against its limit and the named probes
//! (`host.memory`), the data arrays' use against their capacity
//! (`world.pools`), one page of the game's object table (`world.query`,
//! filtered by the game) and the selected object as the game holds it
//! (`world.object`). Read about once a second while the page is shown, one
//! read at a time, on a connection of its own (`play::engine::live`);
//! nothing is written to the game.
use std::time::Instant;

use dear_imgui_rs::{ListClipper, SelectableFlags, TableColumnFlags, TableColumnWidth, TableFlags, Ui};
use serde_json::Value;

use super::engine_page;
use crate::app::App;
use crate::play::engine::live::{Live, PAGE, Selected, Which, bytes, span};
use crate::theme;
use crate::ui::controls;
use crate::ui::kit::tips;

/// Height kept under the table for the selected object.
const DETAIL_H: f32 = 180.0;
/// What Hold freezes and what it still reads (`live::Live::hold`).
const HOLD_TIP: &str = "Pause the once-a-second refresh and keep what is shown. Choosing a row, filtering or paging still reads once.";
/// The line beside Hold while it is on.
const HELD: &str = "Held: no refresh; a row, filter or page you choose is read once";

/// The Objects page.
pub fn draw(ui: &Ui, app: &mut App) {
    let now = Instant::now();
    app.pairing.engine_live.want(Which::Objects);
    if !engine_page::frame(ui, app, Which::Objects, now) {
        return;
    }
    let mut hold = app.pairing.engine_live.hold;
    if controls::toggle(ui, "Hold", "engine-objects-hold", &mut hold) {
        app.pairing.engine_live.hold = hold;
    }
    tips::says(ui, HOLD_TIP);
    if hold {
        ui.same_line();
        ui.text_disabled(HELD);
    }
    memory(ui, app, now);
    pools(ui, app, now);
    table(ui, app, now);
    selected(ui, app, now);
}

fn age(now: Instant, at: Instant) -> String {
    format!("{:.1} s ago", now.saturating_duration_since(at).as_secs_f32())
}

fn memory(ui: &Ui, app: &App, now: Instant) {
    theme::group_header(ui, "Process memory");
    let Some(m) = &app.pairing.engine_live.objects.memory else {
        ui.text_disabled("Not read: the game offers no host.memory, or it failed (above)");
        return;
    };
    let v = &m.value;
    let overlay = format!("{} footprint", bytes(v.footprint));
    match v.fraction() {
        Some((f, of)) => {
            let limit = match of {
                "soft limit" => v.soft,
                "hard limit" => v.hard,
                _ => v.peak,
            };
            engine_page::bar(ui, f, &format!("{overlay} of {} {of}", bytes(limit)));
        }
        None => ui.text(&overlay),
    }
    let growth = v.growth_per_min.map_or_else(String::new, |g| {
        let sign = if g < 0.0 { "-" } else { "+" };
        format!(" · {sign}{} a minute", bytes(g.abs() as u64))
    });
    let uptime = v.uptime_ms.map_or_else(String::new, |u| format!(" · watched {}", span(u)));
    ui.text_disabled(format!("Peak {}{growth}{uptime} · read {}", bytes(v.peak), age(now, m.at)));
    if !v.probes.is_empty()
        && let Some(_n) = theme::tree_node(ui, "engine-probes", &format!("Probes ({})", v.probes.len()), dear_imgui_rs::TreeNodeFlags::empty())
        && let Some(_t) = ui.begin_table_with_flags("##engine-probes", 2, theme::table_flags())
    {
        ui.table_setup_column("Probe", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(3.0)));
        ui.table_setup_column("Value", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
        theme::table_head(ui, &[1]);
        for (name, value) in &v.probes {
            ui.table_next_row();
            ui.table_next_column();
            ui.text(name);
            ui.table_next_column();
            let text = if name.ends_with("_bytes") { bytes(*value as u64) } else { format!("{value}") };
            theme::cell_right(ui, &text);
        }
    }
}

fn pools(ui: &Ui, app: &App, now: Instant) {
    theme::group_header(ui, "Data arrays");
    let Some(p) = &app.pairing.engine_live.objects.pools else {
        ui.text_disabled("Not read: the game offers no world.pools, or it failed (above)");
        return;
    };
    for pool in &p.value {
        let used = pool.used.map_or_else(|| "not allocated".to_owned(), |u| u.to_string());
        match (pool.fraction(), pool.capacity) {
            (Some(f), Some(c)) => engine_page::bar(ui, f, &format!("{}: {used} of {c}", pool.name)),
            _ => ui.text(format!("{}: {used}", pool.name)),
        }
    }
    ui.text_disabled(format!("Read {}", age(now, p.at)));
}

fn table(ui: &Ui, app: &mut App, now: Instant) {
    theme::group_header(ui, "Objects");
    let mut filter = app.pairing.engine_live.filter.clone();
    ui.set_next_item_width(ui.content_region_avail()[0].min(360.0));
    if tips::told(ui, ui.input_text("##engine-objects-filter", &mut filter).hint("Filter: a kind (weapon, vehicle) or part of a tag name").build(), "Filter: shows the objects of one kind, or with these letters in their tag's name")
    {
        app.pairing.engine_live.set_filter(&filter);
    }
    let live = &app.pairing.engine_live;
    let Some(t) = &live.objects.table else {
        ui.text_disabled("Not read: world.query failed (above)");
        return;
    };
    let table = &t.value;
    let first = table.offset + 1;
    let last = table.offset + table.rows.len() as u64;
    let mut line = if table.empty() && table.query.filtered() {
        "No objects match the filter".to_owned()
    } else if table.empty() {
        "The game's world holds no objects".to_owned()
    } else if table.truncated() || table.offset > 0 {
        format!("Rows {first} to {last} of {}", table.total)
    } else {
        format!("{} objects", table.total)
    };
    if let Some(tick) = table.tick {
        line.push_str(&format!(" · tick {tick}"));
    }
    line.push_str(&format!(" · read {}", age(now, t.at)));
    let current = table.query.kinds == live.query.kinds && table.query.tag == live.query.tag && table.query.offset == live.query.offset;
    if !current {
        line.push_str(" · updating");
    }
    ui.text_disabled(&line);
    let (offset, more, total) = (live.query.offset, table.more, table.total);
    let mut go = None;
    if offset > 0 {
        ui.same_line();
        if tips::told(ui, controls::action(ui, "Previous", "engine-objects-prev"), format!("Shows the {PAGE} objects before these")) {
            go = Some(offset.saturating_sub(PAGE));
        }
    }
    if more || total > offset + PAGE {
        ui.same_line();
        if tips::told(ui, controls::action(ui, "Next", "engine-objects-next"), format!("Shows the {PAGE} objects after these")) {
            go = Some(offset + PAGE);
        }
    }
    if table.rows.is_empty() {
        if let Some(o) = go {
            app.pairing.engine_live.set_offset(o);
        }
        return;
    }
    let reserve = if live.query.selected.is_some() { DETAIL_H } else { 0.0 };
    let height = (ui.content_region_avail()[1] - reserve).max(120.0);
    let flags = theme::table_flags().flags(TableFlags::ROW_BG | TableFlags::BORDERS_INNER_H | TableFlags::PAD_OUTER_X | TableFlags::SCROLL_Y);
    let selected = live.query.selected.clone();
    let mut picked: Option<String> = None;
    if let Some(_t) = ui.begin_table_with_sizing("##engine-objects", 5, flags, [0.0, height], 0.0) {
        ui.table_setup_scroll_freeze(0, 1);
        ui.table_setup_column("Kind", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
        ui.table_setup_column("Definition", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(3.0)));
        ui.table_setup_column("Id", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.6)));
        ui.table_setup_column("Position", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(2.0)));
        ui.table_setup_column("Team", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(0.6)));
        theme::table_head(ui, &[4]);
        for i in ListClipper::new(table.rows.len()).begin(ui).iter() {
            let r = &table.rows[i];
            ui.table_next_row();
            ui.table_next_column();
            let on = selected.as_deref() == Some(r.id.as_str());
            if tips::told(ui, ui.selectable_config(format!("{}###engine-object-{}", r.kind, r.id)).selected(on).flags(SelectableFlags::SPAN_ALL_COLUMNS).build(), "Object: shows its place, health and links below, read from the running game")
            {
                picked = Some(r.id.clone());
            }
            ui.table_next_column();
            ui.text(&r.definition);
            ui.table_next_column();
            ui.text_disabled(&r.id);
            ui.table_next_column();
            match r.position {
                Some([x, y, z]) => ui.text(format!("{x:.1}, {y:.1}, {z:.1}")),
                None => ui.text_disabled("-"),
            }
            ui.table_next_column();
            theme::cell_right(ui, &r.team.map_or_else(|| "-".to_owned(), |t| t.to_string()));
        }
    }
    let live = &mut app.pairing.engine_live;
    if let Some(o) = go {
        live.set_offset(o);
    }
    if let Some(id) = picked {
        live.select(Some(id));
    }
}

/// The selected object: kept by its id through refreshes, pages and
/// filters, read with `world.object` each refresh; when it leaves the
/// world it says so and stays selected until cleared.
fn selected(ui: &Ui, app: &mut App, now: Instant) {
    let live = &app.pairing.engine_live;
    let Some(id) = live.query.selected.clone() else { return };
    theme::group_header(ui, &format!("Selected: {id}"));
    let clear = tips::told(ui, controls::action(ui, "Clear", "engine-objects-clear"), "Lets go of the object, so its values are no longer read from the game");
    match &live.objects.selected {
        None => ui.text_disabled(unread(live)),
        Some(p) => match &p.value {
            Selected::Gone => {
                controls::note(ui, &format!("Gone {}: the object left the world, or its slot holds another", age(now, p.at)), Some(theme::WARN));
            }
            Selected::Object(object) => {
                ui.text_disabled(format!("Read {}", age(now, p.at)));
                let fields: Vec<(&str, String)> = object
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter(|(k, _)| k.as_str() != "id")
                    .map(|(k, v)| (k.as_str(), field(v)))
                    .collect();
                engine_page::rows(ui, "##engine-object-fields", &fields);
            }
        },
    }
    if clear {
        app.pairing.engine_live.select(None);
    }
}

/// The selected object's line before it is read: "Reading" only while a
/// read is asked or under way, so it never promises one that is not coming.
fn unread(live: &Live) -> &'static str {
    let gate = live.gate(Which::Objects);
    if gate.in_flight() || gate.dirty {
        "Reading the object"
    } else if live.hold {
        "Not read: Hold is on; turn it off to read the object again"
    } else {
        "Not read: world.object failed (above); read again in a second"
    }
}

/// One field of `world.object`, on one line.
fn field(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) if a.len() <= 4 && a.iter().all(Value::is_number) => {
            a.iter().map(|n| n.as_f64().map_or_else(|| n.to_string(), |f| format!("{f:.2}"))).collect::<Vec<_>>().join(", ")
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::play::engine::live::{Answer, Job, Query};

    fn ok(method: &'static str, v: Value) -> Answer {
        Answer { method, result: Ok(v) }
    }

    /// Held, a new selection is still read, and the line under it says
    /// "Reading" only while that read is asked or under way: a read that
    /// answered without the object says why, never "Reading" for ever.
    #[test]
    fn the_selected_line_says_reading_only_while_a_read_is_coming() {
        let nowhere = agent_proto::Endpoint::Unix(std::env::temp_dir().join(format!("h2e-objects-held-{}.sock", std::process::id())));
        let mut live = Live::default();
        live.select(Some("weapon.e0000002".into()));
        live.hold = true;
        assert_eq!(unread(&live), "Reading the object", "asked");
        live.want(Which::Objects);
        live.pump(Some((1, nowhere)), Instant::now());
        assert!(live.gate(Which::Objects).in_flight(), "held, the selection is read");
        assert_eq!(unread(&live), "Reading the object", "under way");
        let page = json!({"at": {"tick": 9}, "total": 0, "offset": 0, "more": false, "objects": []});
        live.answer_for_test(1, Job::Objects(live.query.clone()), vec![ok("world.query", page)]);
        assert!(live.objects.selected.is_none(), "the answer held no world.object");
        assert_eq!(unread(&live), "Not read: Hold is on; turn it off to read the object again");
        live.hold = false;
        assert_eq!(unread(&live), "Not read: world.object failed (above); read again in a second");
    }

    /// Each Engine page draws offline, then over a read of a populated game
    /// with a selected object, without a Dear ImGui assertion; a click is
    /// not needed for the selection to stay.
    #[test]
    fn the_engine_pages_draw_offline_and_over_a_populated_read() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut ctx, _fonts) = crate::context(None);
        ctx.font_atlas().try_claim_legacy_renderer().unwrap().build();
        ctx.io_mut().set_display_size([900.0, 700.0]);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        let mut app = App::new();
        for populated in [false, true] {
            if populated {
                let live = &mut app.pairing.engine_live;
                let objects = json!([
                    {"id": "weapon.e0000002", "kind": "weapon", "tag_name": "objects\\weapons\\rifle", "pos": [1.0, 2.0, 3.5], "team": 0},
                    {"id": "scenery.e0000001", "kind": "scenery", "tag": "00001234"},
                ]);
                live.select(None);
                live.answer_for_test(1, Job::Objects(Query::default()), vec![
                    ok("world.pools", json!({"actors": 12, "decals": 300, "particles": null, "capacity": {"decals": 1024, "particles": 2048}})),
                    ok("host.memory", json!({"footprint_bytes": 3_000_000, "peak_bytes": 4_000_000, "soft": 3_500_000, "probes": {"native.decoded_image_bytes": 1_048_576}})),
                    ok("world.query", json!({"at": {"tick": 9}, "total": 600, "offset": 0, "more": true, "objects": objects})),
                ]);
                live.select(Some("weapon.e0000002".into()));
                live.answer_for_test(1, Job::Session, vec![ok("session.status", json!({"at": {"map": "ascension", "phase": "gameplay", "tick": 4}}))]);
                live.answer_for_test(1, Job::Rendering, vec![ok("host.memory.gpu", json!({"native.display_target_bytes": 8_388_608, "pipelines": 40}))]);
            }
            let ui = ctx.frame();
            let pages: [(&str, fn(&Ui, &mut App)); 3] =
                [("Objects", draw), ("Session", super::super::engine_session::draw), ("Rendering", super::super::engine_rendering::draw)];
            for (name, page) in pages {
                ui.window(name).size([860.0, 640.0], dear_imgui_rs::Condition::Always).build(|| page(ui, &mut app));
            }
            let _ = ctx.render_legacy();
            let live = &app.pairing.engine_live;
            assert!(Which::ALL.iter().all(|w| live.gate(*w).wanted), "a drawn page is a shown page");
            if populated {
                assert_eq!(live.query.selected.as_deref(), Some("weapon.e0000002"));
            }
        }
    }
}
