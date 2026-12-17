//! Tag data on three disc layouts, plus the same sheet in a narrow pane.
use super::*;
use crate::app::frame::{Link, Scope};
use crate::app::{Action, Doc, ToolKind};
use map::{FourCC, TagId};

const MAPS: [&str; 4] = ["03a_oldmombasa", "01b_spacestation", "lockout", "05a_deltaapproach"];

fn disc_map(iso: &Path, map: &str) -> (crate::app::shell_tests::Temp, App) {
    let temp = crate::app::shell_tests::Temp::new(&format!("tagdata-1-{map}"));
    let mut app = App::new();
    app.set_data_root(temp.0.join("data"));
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(iso.to_owned()));
    app.dispatch(Action::SelectMap(map.into()));
    app.dispatch(Action::SetTool(ToolKind::Tags));
    (temp, app)
}

fn find_tag(app: &App, group: [u8; 4], name: &str) -> Option<TagId> {
    app.tags.tags().iter().find(|t| {
        t.group == FourCC(group)
            && (t.name.eq_ignore_ascii_case(name) || t.name.rsplit('\\').next().is_some_and(|s| s.eq_ignore_ascii_case(name)))
    }).map(|t| t.id)
}

fn page(h: &mut Headless, app: &mut App, id: TagId, path: &Path) -> Result<()> {
    let address = app.tag_address(id).ok_or_else(|| anyhow!("no address for {id:?}"))?;
    app.frame.world_beside = Some(false);
    app.frame.chain.restore(None);
    app.frame.chain.hop(Link { address, lens: "data".into(), selection: None, scope: Scope::Everywhere });
    h.frames(app, 2)?;
    if app.front_doc() != Some(Doc::Tag(id)) {
        app.dispatch(Action::OpenDoc(Doc::Tag(id)));
    }
    // Opening the document can choose its kind tab. Request Tag data
    // through the same command a capture session uses.
    let tab = crate::api::Api::new().call(app, "tag.view", serde_json::json!({"tag": id.0, "tab": "data"}));
    h.screenshot(app, 8, path)?;
    tab.map_err(|e| anyhow!("tag.view: {e:?}"))?;
    anyhow::ensure!(app.front_doc() == Some(Doc::Tag(id)), "wrong document");
    anyhow::ensure!(app.tag_tab_shown(id).is_some_and(|s| s.tab == "data"), "wrong tab");
    let form = app.tag_views.live.drawn.form.ok_or_else(|| anyhow!("no form"))?;
    anyhow::ensure!(form[2] - form[0] <= 800.5, "form too wide: {form:?}");
    anyhow::ensure!(h.scene.items.iter().any(|i| i.label.contains("row-more") || i.label.contains("block-more")), "no row menus");
    Ok(())
}

fn side_panel(app: &App, id: TagId, path: &Path) -> Result<()> {
    use dear_imgui_rs::{Condition, WindowFlags};

    let mut h = Headless::new([380.0, 800.0], 1.0)?;
    let mut panel = crate::fields::PanelState::default();
    for _ in 0..5 {
        h.draw(|ui| {
            ui.window("Tag data###side-panel")
                .position([0.0, 0.0], Condition::Always)
                .size([380.0, 800.0], Condition::Always)
                .flags(WindowFlags::NO_TITLE_BAR | WindowFlags::NO_SAVED_SETTINGS)
                .build(|| {
                    crate::fields::tag_panel(ui, &app.tags, id, None, &mut panel, &mut Vec::new());
                });
        })?;
    }
    h.save_drawn(path)
}

/// Save every size and scale before reporting any failed frame checks.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_tag_data_sections() -> Result<()> {
    capture_pages(false)
}

/// All four summaries at both widths and both pixel densities. Check
/// each frame only after its PNG is on disk and collect failures.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_tag_data_summary() -> Result<()> {
    capture_pages(true)
}

fn capture_pages(summary: bool) -> Result<()> {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let out = super::frame_shots::out_dir().join(if summary { "tagdata-5" } else { "tagdata-1" });
    std::fs::create_dir_all(&out)?;
    let mut pending = vec![
        (*b"weap", "sniper_rifle", "sniper_rifle"),
        (*b"bipd", "bugger", "bugger"),
        (*b"styl", r"ai\all", "ai-all"),
    ];
    if summary {
        pending.push((*b"trak", "default_unit_camera_track", "trak"));
    }
    let mut failures = Vec::new();
    for map in MAPS {
        let (_temp, mut app) = disc_map(&iso, map);
        let mut found = Vec::new();
        pending.retain(|&(group, name, stem)| {
            let tag = find_tag(&app, group, name).or_else(|| {
                if group != *b"trak" {
                    return None;
                }
                app.tags.tags().iter().find(|t| t.group == FourCC(group) && t.size > 0).map(|t| t.id)
            });
            if let Some(id) = tag {
                found.push((id, stem));
            }
            tag.is_none()
        });
        if found.is_empty() {
            continue;
        }
        for [w, height] in [[1440, 900], [1100, 800]] {
            for scale in [1, 2] {
                let size = format!("{w}x{height}@{scale}x");
                let mut h = match Headless::new([w as f32, height as f32], scale as f32) {
                    Ok(h) => h,
                    Err(e) => {
                        failures.push(format!("{size}: {e:#}"));
                        continue;
                    }
                };
                // Let the map's own page come forward before the first hop.
                if let Err(e) = h.frames(&mut app, 4) {
                    failures.push(format!("{size}: {e:#}"));
                }
                for &(id, stem) in &found {
                    let path = out.join(format!("{stem}-{size}.png"));
                    if let Err(e) = page(&mut h, &mut app, id, &path) {
                        failures.push(format!("{}: {e:#}", path.display()));
                    } else if summary && let Err(e) = check_summary(&h, &app, stem) {
                        failures.push(format!("{}: {e:#}", path.display()));
                    }
                }
            }
        }
        if !summary && let Some(&(id, _)) = found.iter().find(|(_, stem)| *stem == "sniper_rifle") {
            if let Err(e) = side_panel(&app, id, &out.join("sniper_rifle-panel-380.png")) {
                failures.push(format!("380 pt panel: {e:#}"));
            }
        }
        if pending.is_empty() {
            break;
        }
    }
    for (_, name, _) in pending {
        failures.push(format!("missing tag {name}"));
    }
    eprintln!("Tag data shots in {}", out.display());
    anyhow::ensure!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

fn check_summary(h: &Headless, app: &App, stem: &str) -> Result<()> {
    let paths: &[&str] = match stem {
        "sniper_rifle" => &["weapon_class", "magazines[0].rounds_loaded_maximum", "autoaim_angle",
            "magnification_levels", "triggers", "barrels"],
        "bugger" => &["model", "default_team", "bounding_radius", "camera_field_of_view", "seats", "weapons"],
        "ai-all" => &["attitude", "combat_status_decay_options", "behaviors_1", "special_movement"],
        _ => &["control_points"],
    };
    let form = app.tag_views.live.drawn.form.ok_or_else(|| anyhow!("missing form"))?;
    let changed = h.scene.find("###summary-changed")?.0;
    let first = h.scene.find("###card-fold")?.0;
    anyhow::ensure!(changed[3] < first[1], "summary overlaps first section");
    let mut rects: Vec<[f32; 4]> = Vec::new();
    for path in paths {
        let r = h.scene.find(&format!("###summary-{path}"))?.0;
        anyhow::ensure!(r[0] >= form[0] - 0.5 && r[2] <= form[2] + 0.5
            && r[1] >= form[1] - 0.5 && r[3] <= changed[1], "{path} outside summary: {r:?}");
        for other in &rects {
            anyhow::ensure!(r[2] <= other[0] || other[2] <= r[0] || r[3] <= other[1] || other[3] <= r[1],
                "{path} overlaps another tile: {r:?} {other:?}");
        }
        rects.push(r);
    }
    Ok(())
}

/// The real weapon at both widths. Save both pictures before reporting
/// any wrong page, missing control or departure from the 26 pt pitch.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_tag_data_lined() -> Result<()> {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let out = super::frame_shots::out_dir().join("tagdata-look");
    std::fs::create_dir_all(&out)?;
    let (_temp, mut app, id) = MAPS.into_iter().find_map(|map| {
        let (temp, app) = disc_map(&iso, map);
        let id = find_tag(&app, *b"weap", "sniper_rifle")?;
        Some((temp, app, id))
    }).ok_or_else(|| anyhow!("missing sniper_rifle"))?;
    let mut failures = Vec::new();
    for [w, height] in [[1440, 900], [1100, 800]] {
        let size = format!("{w}x{height}");
        let mut h = match Headless::new([w as f32, height as f32], 1.0) {
            Ok(h) => h,
            Err(e) => {
                failures.push(format!("{size}: {e:#}"));
                continue;
            }
        };
        if let Err(e) = h.frames(&mut app, 4) {
            failures.push(format!("{size}: {e:#}"));
        }
        let path = out.join(format!("look-lined-{size}.png"));
        if let Err(e) = page(&mut h, &mut app, id, &path) {
            failures.push(format!("{}: {e:#}", path.display()));
            continue;
        }
        let rows = &h.studio.tags.panel.drawn_y;
        if !rows.windows(2).any(|p| (p[1] - p[0] - 26.0).abs() < 0.5) {
            failures.push(format!("{}: no rows at 26 pt pitch", path.display()));
        }
    }
    eprintln!("Lined Tag data shots in {}", out.display());
    anyhow::ensure!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}
