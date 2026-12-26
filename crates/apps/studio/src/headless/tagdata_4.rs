//! Exercise the real key route and click the menu buttons at their drawn positions.
use super::tagdata_1::{disc_map, find_tag, open_data};
use super::*;
use crate::app::tag_tests;
use dear_imgui_rs::Key;
use map::TagId;
use serde_json::json;

#[test]
fn down_five_edit_tab_and_escape_keeps_the_value_and_cursor() -> Result<()> {
    use tags::registry::Registry;
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    let registry = R.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group scnr 0x10 align 4\ngroup weap 0x40 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into("walk", "group weap 0x40
  0x0 f32 first
  0x4 u32 second
  0x8 u32 third
  0xc u32 fourth
  0x10 u32 fifth
  0x14 u32 sixth
  0x18 u32 seventh
  0x1c unknown 0x24
").unwrap();
        Registry::build(&schema, &defs)
    });
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else { return Ok(()) };
    let temp = crate::app::shell_tests::Temp::new("tagdata-4-walk");
    let (mut app, ..) = tag_tests::app_with_registry(&temp.0, tag_tests::map(), registry);
    let tag = tag_tests::weap_id();
    let base = tag_tests::WEAP;
    h.frames(&mut app, 4)?;
    open_data(&mut h, &mut app, tag, false)?;
    h.frames(&mut app, 6)?;
    // The page opens with no cursor row: no outline, and the help line
    // holds the row keys.
    assert!(!h.studio.tags.panel.cursor_on(base), "a row is the cursor's at open");
    assert!(!h.studio.tags.panel.cursor_by_keys());
    assert!(h.studio.tags.panel.help_line.contains("every key"), "{}", h.studio.tags.panel.help_line);
    h.step(&mut app, &Step::Key(Key::DownArrow, 5))?;
    // From no row, five steps land on the fifth field, outlined.
    assert!(h.studio.tags.panel.cursor_on(base + 0x10));
    assert!(h.studio.tags.panel.cursor_by_keys());
    let sixth = app.tags.read(tag, base + 0x14, 4).unwrap();
    h.step(&mut app, &Step::Key(Key::Enter, 1))?;
    h.step(&mut app, &Step::Type("42".into()))?;
    h.step(&mut app, &Step::Key(Key::Tab, 1))?;
    assert!(h.studio.tags.panel.editing_row());
    h.step(&mut app, &Step::Key(Key::Escape, 1))?;
    assert_eq!(app.tags.read(tag, base + 0x10, 4).unwrap(), 42u32.to_le_bytes());
    assert_eq!(app.tags.read(tag, base + 0x14, 4).unwrap(), sixth, "Escape cancels the next row's edit");
    assert!(h.studio.tags.panel.cursor_on(base + 0x14));
    assert!(!h.studio.tags.panel.editing_row());
    Ok(())
}

/// The row outline comes with a key and goes with a click, as on the Games
/// page. A clicked row stays the cursor's, so the next key moves on from it,
/// and its help stays in the line.
#[test]
fn a_clicked_row_wears_no_outline_until_a_key_moves_the_cursor() -> Result<()> {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else { return Ok(()) };
    let temp = crate::app::shell_tests::Temp::new("tagdata-4-outline");
    let (mut app, ..) = tag_tests::app(&temp.0);
    let tag = tag_tests::weap_id();
    let base = tag_tests::WEAP;
    let out = std::env::var_os("RUSH_KEEP").map(std::path::PathBuf::from)
        .unwrap_or_else(super::frame_shots::out_dir).join("tagdata-4");
    std::fs::create_dir_all(&out)?;
    let file = |name: &str| out.join(format!("outline-{name}.png"));
    let row = |h: &Headless, at: u32, outline: bool| {
        let p = &h.studio.tags.panel;
        assert!(p.cursor_on(at), "cursor at {}", p.cursor_at());
        assert_eq!(p.cursor_by_keys(), outline, "outline");
    };
    h.frames(&mut app, 4)?;
    open_data(&mut h, &mut app, tag, false)?;
    h.screenshot(&mut app, 6, &file("rest"))?;
    assert_eq!(h.studio.tags.panel.cursor_at(), "None", "a row is the cursor's at open");

    // A click on the Speed label makes that row current: its help shows,
    // with no outline.
    h.step(&mut app, &Step::Click("###speed-name".into(), Button::Left))?;
    h.screenshot(&mut app, 2, &file("off-after-click"))?;
    assert!(h.studio.tags.panel.cursor_on(base), "the clicked row is the cursor's");
    assert!(!h.studio.tags.panel.cursor_by_keys(), "a clicked row wears no outline");
    let help = h.studio.tags.panel.help_line.clone();
    assert!(help.contains("Disc ") && help.contains("Saved "), "{help}");

    // Down moves the cursor from the clicked row: the Flags row wears the outline.
    h.step(&mut app, &Step::Key(Key::DownArrow, 1))?;
    h.screenshot(&mut app, 2, &file("on-after-key"))?;
    row(&h, base + 4, true);

    // A click takes the outline off; its row is the cursor's again.
    h.step(&mut app, &Step::Click("###speed-name".into(), Button::Left))?;
    assert!(h.studio.tags.panel.cursor_on(base));
    assert!(!h.studio.tags.panel.cursor_by_keys(), "a click hides the outline");

    // Escape clears the cursor, and the line holds the row keys again.
    h.step(&mut app, &Step::Key(Key::DownArrow, 1))?;
    h.step(&mut app, &Step::Key(Key::Escape, 1))?;
    assert_eq!(h.studio.tags.panel.cursor_at(), "None", "Escape clears the cursor");
    assert!(h.studio.tags.panel.help_line.contains("every key"), "{}", h.studio.tags.panel.help_line);
    Ok(())
}

#[test]
fn jump_to_flags_then_shift_tab_edits_speed() -> Result<()> {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1100.0, 800.0], 1.0) else { return Ok(()) };
    let temp = crate::app::shell_tests::Temp::new("tagdata-4-jump");
    let (mut app, ..) = tag_tests::app(&temp.0);
    h.frames(&mut app, 4)?;
    open_data(&mut h, &mut app, tag_tests::weap_id(), false)?;
    h.frames(&mut app, 6)?;
    h.ctx.io_mut().add_key_event(Key::ModCtrl, true);
    h.step(&mut app, &Step::Key(Key::J, 1))?;
    h.ctx.io_mut().add_key_event(Key::ModCtrl, false);
    h.frames(&mut app, 3)?;
    h.scene.find("##jump-filter")?;
    h.step(&mut app, &Step::Type("flags".into()))?;
    h.step(&mut app, &Step::Key(Key::Enter, 1))?;
    h.frames(&mut app, 5)?;
    assert!(h.studio.tags.panel.cursor_on(tag_tests::WEAP + 4));
    h.ctx.io_mut().add_key_event(Key::ModShift, true);
    h.step(&mut app, &Step::Key(Key::Tab, 1))?;
    h.ctx.io_mut().add_key_event(Key::ModShift, false);
    h.frames(&mut app, 2)?;
    assert!(h.studio.tags.panel.cursor_on(tag_tests::WEAP));
    assert!(h.studio.tags.panel.editing_row());
    h.step(&mut app, &Step::Type("19".into()))?;
    h.step(&mut app, &Step::Key(Key::Escape, 1))?;
    assert_eq!(app.tags.read(tag_tests::weap_id(), tag_tests::WEAP, 4).unwrap(), 2.5f32.to_le_bytes());
    Ok(())
}

fn list(h: &mut Headless, app: &mut App, tag: TagId, path: &str) -> Result<()> {
    let mut api = crate::api::Api::new();
    api.call(app, "tag.view", json!({"tag": tag.0, "tab": "data", "field": path}))
        .map_err(|e| anyhow!("tag.view: {e:?}"))?;
    api.call(app, "tag.form", json!({"tag": tag.0, "all": "closed", "element": {"path": path, "index": 0}}))
        .map_err(|e| anyhow!("tag.form: {e:?}"))?;
    h.frames(app, 8)
}

/// What opens a menu on the page: its kind, where it is, and the button
/// that opens it (a section, a row, a list and an entry have theirs on a
/// right-click).
fn menus(h: &Headless, app: &App) -> Vec<(&'static str, String, Button)> {
    let form = app.tag_views.live.drawn.form.expect("data form");
    h.scene.items.iter().filter_map(|i| {
        let id = i.label.rsplit_once("##").map_or("", |(_, id)| id).trim_start_matches('#');
        // `list-<address>`, or `list-<address>-<entry>`.
        let mut list = id.strip_prefix("list-").into_iter().flat_map(|l| l.split('-').skip(1));
        let menu = match id {
            "tag-head-more" => "page",
            "tag-view" => "view",
            _ if id.starts_with("section-") => "section",
            _ if id.ends_with("-name") => "row",
            _ if id.starts_with("list-") => match (list.next().map(str::parse::<u32>), list.next()) {
                (None, _) => "list",
                (Some(Ok(_)), None) => "element",
                _ => return None,
            },
            _ => return None,
        };
        let button = if matches!(menu, "page" | "view") { Button::Left } else { Button::Right };
        let [l, t, r, b] = i.rect;
        let (x, y) = ((l + r) * 0.5, (t + b) * 0.5);
        let inside = |[x0, y0, x1, y1]: [f32; 4]| x >= x0 && x < x1 && y >= y0 && y < y1;
        if button == Button::Right && !inside(form) {
            return None;
        }
        let win = h.scene.windows.iter().find(|w| w.name == i.window)?;
        inside(if win.inner == [0.0; 4] { win.rect } else { win.inner }).then(|| (menu, format!("{x},{y}"), button))
    }).collect()
}

fn popup(h: &mut Headless, app: &mut App, at: &str, button: Button) -> Result<Vec<String>> {
    h.step(app, &Step::Click(at.into(), button))?;
    let win = h.scene.windows.iter().rev().find(|w| w.name.starts_with("##Popup"))
        .ok_or_else(|| anyhow!("no popup at {at}"))?;
    let mut labels: Vec<_> = h.scene.items.iter()
        .filter(|i| i.window == win.name && !i.label.is_empty() && !i.label.starts_with("##Popup"))
        .map(|i| i.label.clone()).collect();
    labels.sort();
    labels.dedup();
    anyhow::ensure!(labels.len() >= 2, "menu at {at} has {labels:?}");
    Ok(labels)
}

fn dismiss(h: &mut Headless, app: &mut App) -> Result<()> {
    h.step(app, &Step::Key(Key::Escape, 1))?;
    h.frames(app, 3)?;
    let left: Vec<String> = h
        .scene
        .windows
        .iter()
        .filter(|w| w.name.starts_with("##Popup"))
        .map(|w| {
            let first: Vec<String> = h.scene.items.iter().filter(|i| i.window == w.name && !i.label.starts_with("##Popup") && !i.label.is_empty()).map(|i| i.label.clone()).take(3).collect();
            format!("{} at {:?} {:?}", w.name, w.rect, first)
        })
        .collect();
    anyhow::ensure!(left.is_empty(), "Escape left a popup open: {left:?}");
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn every_menu_in_view_opens_at_least_two_items_on_three_tags() -> Result<()> {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let mut pending = vec![(*b"weap", "sniper_rifle"), (*b"bipd", "bugger"), (*b"styl", r"ai\all")];
    for map in ["03a_oldmombasa", "01b_spacestation", "lockout", "05a_deltaapproach"] {
        let (_temp, mut app) = disc_map(&iso, map);
        for (group, name) in pending.clone() {
            let Some(tag) = find_tag(&app, group, name) else { continue };
            let mut h = Headless::new([1440.0, 900.0], 1.0)?;
            h.frames(&mut app, 4)?;
            open_data(&mut h, &mut app, tag, false)?;
            h.frames(&mut app, 8)?;
            let extra = match &group {
                b"weap" => Some("first_person"),
                b"styl" => Some("behavior_list"),
                _ => None,
            };
            for path in [None].into_iter().chain(extra.map(Some)) {
                if let Some(path) = path {
                    list(&mut h, &mut app, tag, path)?;
                }
                let buttons = menus(&h, &app);
                let has = |kind| buttons.iter().any(|(m, ..)| *m == kind);
                assert!(has("page") && (has("row") || has("list")), "{name}: {buttons:?}");
                if path.is_some() {
                    assert!(has("element"), "{name}: {buttons:?}");
                }
                for (menu, at, button) in buttons {
                    popup(&mut h, &mut app, &at, button).map_err(|e| anyhow!("{name} {path:?} {menu}: {e:#}"))?;
                    dismiss(&mut h, &mut app).map_err(|e| anyhow!("{name} {path:?} {menu} opened at {at}: {e:#}"))?;
                }
            }
            pending.retain(|p| p.0 != group);
        }
        if pending.is_empty() { break }
    }
    anyhow::ensure!(pending.is_empty(), "missing {pending:?}");
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn cursor_help_menus_and_shortcuts_at_1440_and_1100() -> Result<()> {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let out = std::env::var_os("RUSH_KEEP").map(std::path::PathBuf::from)
        .unwrap_or_else(super::frame_shots::out_dir).join("tagdata-4");
    std::fs::create_dir_all(&out)?;
    for [w, height] in [[1440, 900], [1100, 800]] {
        let (_temp, mut app) = disc_map(&iso, "lockout");
        let tag = find_tag(&app, *b"weap", "sniper_rifle").ok_or_else(|| anyhow!("no sniper_rifle"))?;
        let mut h = Headless::new([w as f32, height as f32], 1.0)?;
        let file = |name| out.join(format!("{w}x{height}-{name}.png"));
        h.frames(&mut app, 4)?;
        open_data(&mut h, &mut app, tag, false)?;
        // At rest no row is the cursor's: the status bar holds the row keys.
        h.screenshot(&mut app, 8, &file("rest"))?;
        assert!(h.studio.tags.panel.help_line.contains("every key"), "{}", h.studio.tags.panel.help_line);
        // A key brings the outline and the row's help.
        h.step(&mut app, &Step::Key(Key::DownArrow, 1))?;
        h.screenshot(&mut app, 2, &file("cursor-help"))?;
        assert!(h.studio.tags.panel.help_line.contains("Saved "));
        for name in ["page", "section", "row", "list", "element", "shortcuts"] {
            if name == "list" {
                list(&mut h, &mut app, tag, "first_person")?;
            }
            if name == "shortcuts" {
                h.ctx.io_mut().add_key_event(Key::ModShift, true);
                h.step(&mut app, &Step::Key(Key::Slash, 1))?;
                h.ctx.io_mut().add_key_event(Key::ModShift, false);
                h.frames(&mut app, 3)?;
                assert_eq!(app.front_page(), crate::app::shell::Page::Link(crate::app::shell::LinkPage::Shortcuts));
                h.screenshot(&mut app, 4, &file(name))?;
                continue;
            } else {
                let (_, at, button) = menus(&h, &app).into_iter().find(|(kind, ..)| *kind == name)
                    .ok_or_else(|| anyhow!("{w}: no {name} menu"))?;
                popup(&mut h, &mut app, &at, button)?;
            }
            h.screenshot(&mut app, 4, &file(name))?;
            dismiss(&mut h, &mut app)?;
        }
    }
    Ok(())
}
