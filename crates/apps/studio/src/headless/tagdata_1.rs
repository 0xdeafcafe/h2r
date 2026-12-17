//! Tag data on three disc layouts, plus the same sheet in a narrow pane.
use super::*;
use crate::app::frame::{Link, Scope};
use crate::app::{Action, Doc, ToolKind};
use map::{FourCC, TagId};

const MAPS: [&str; 4] = ["03a_oldmombasa", "01b_spacestation", "lockout", "05a_deltaapproach"];

pub(super) fn disc_map(iso: &Path, map: &str) -> (crate::app::shell_tests::Temp, App) {
    let temp = crate::app::shell_tests::Temp::new(&format!("tagdata-1-{map}"));
    let mut app = App::new();
    app.set_data_root(temp.0.join("data"));
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(iso.to_owned()));
    app.dispatch(Action::SelectMap(map.into()));
    app.dispatch(Action::SetTool(ToolKind::Tags));
    (temp, app)
}

pub(super) fn find_tag(app: &App, group: [u8; 4], name: &str) -> Option<TagId> {
    app.tags.tags().iter().find(|t| {
        t.group == FourCC(group)
            && (t.name.eq_ignore_ascii_case(name) || t.name.rsplit('\\').next().is_some_and(|s| s.eq_ignore_ascii_case(name)))
    }).map(|t| t.id)
}

fn page(h: &mut Headless, app: &mut App, id: TagId, path: &Path) -> Result<()> {
    capture_page(h, app, id, path, false)
}

pub(super) fn open_data(h: &mut Headless, app: &mut App, id: TagId, beside: bool) -> Result<()> {
    let address = app.tag_address(id).ok_or_else(|| anyhow!("no address for {id:?}"))?;
    app.frame.world_beside = Some(beside);
    app.frame.chain.restore(None);
    app.frame.chain.hop(Link { address, lens: "data".into(), selection: None, scope: Scope::Everywhere });
    h.frames(app, 2)?;
    if app.front_doc() != Some(Doc::Tag(id)) {
        app.dispatch(Action::OpenDoc(Doc::Tag(id)));
    }
    // Opening the document can choose its kind tab. Request Tag data
    // through the same command a capture session uses.
    let tab = crate::api::Api::new().call(app, "tag.view", serde_json::json!({"tag": id.0, "tab": "data"}));
    tab.map_err(|e| anyhow!("tag.view: {e:?}"))?;
    Ok(())
}

fn capture_page(h: &mut Headless, app: &mut App, id: TagId, path: &Path, beside: bool) -> Result<()> {
    open_data(h, app, id, beside)?;
    h.screenshot(app, 8, path)?;
    anyhow::ensure!(app.front_doc() == Some(Doc::Tag(id)), "wrong document");
    anyhow::ensure!(app.tag_tab_shown(id).is_some_and(|s| s.tab == "data"), "wrong tab");
    let form = app.tag_views.live.drawn.form.ok_or_else(|| anyhow!("no form"))?;
    anyhow::ensure!(form[2] - form[0] <= 800.5, "form too wide: {form:?}");
    anyhow::ensure!(h.scene.items.iter().any(|i| i.label.contains("row-more") || i.label.contains("block-more")), "no row menus");
    Ok(())
}

/// The review window, with the library folded and World beside the
/// inspector. Keep the opening view too, then fold the switch grid so
/// the first numbers are visible at the same scroll position.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_tag_data_narrow_inspector() -> Result<()> {
    use crate::script::{Button, Step};

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let (_temp, mut app) = disc_map(&iso, "lockout");
    let id = find_tag(&app, *b"weap", "sniper_rifle").ok_or_else(|| anyhow!("missing sniper_rifle on lockout"))?;
    let out = super::frame_shots::out_dir().join("tagdata-2");
    std::fs::create_dir_all(&out)?;
    let mut h = Headless::new([1100.0, 760.0], 1.0)?;
    h.frames(&mut app, 4)?;
    let opened = capture_page(&mut h, &mut app, id, &out.join("tag-data-1100-initial.png"), true);
    let fold = if h.scene.find("##tag-form>##b0").is_ok() {
        h.step(&mut app, &Step::Click("##tag-form>flags-well".into(), Button::Left))
    } else {
        Ok(())
    };
    let path = out.join("tag-data-1100-rows.png");
    h.screenshot(&mut app, 4, &path)?;
    eprintln!("Narrow inspector in {}", path.display());
    opened?;
    fold?;
    let form = app.tag_views.live.drawn.form.ok_or_else(|| anyhow!("no form"))?;
    anyhow::ensure!((368.0..480.0).contains(&(form[2] - form[0])), "expected the narrow inspector: {form:?}");
    // At 28 pt pitch, Ready time sits one row below the fold at 1100x760.
    h.mouse([(form[0] + form[2]) * 0.5, (form[1] + form[3]) * 0.5], false);
    h.step(&mut app, &Step::Wheel(-1.0))?;
    h.frames(&mut app, 2)?;
    let turn = h.scene.find("##tag-form>Turn on time##label")?.0;
    let ready = h.scene.find("##tag-form>Ready time##label")?.0;
    let number = h.scene.find("##tag-form>##v-0")?.0;
    anyhow::ensure!(number[0] > turn[2] && number[1] < turn[3] && number[3] > turn[1], "{turn:?} {number:?}");
    anyhow::ensure!((ready[1] - turn[1] - 28.0).abs() < 0.5, "expected 28 pt pitch: {turn:?} {ready:?}");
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
/// any wrong page, missing control or departure from the 28 pt pitch.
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
        if !rows.windows(2).any(|p| (p[1] - p[0] - 28.0).abs() < 0.5) {
            failures.push(format!("{}: no rows at 28 pt pitch", path.display()));
        }
    }
    eprintln!("Lined Tag data shots in {}", out.display());
    anyhow::ensure!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

/// Pair the retail pages with a fixed set of fields. The latter guarantees
/// an open dropdown, all three reference states and the same thirty bits at
/// both widths, without writing anything to the disc tags.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_tag_field_kinds() -> Result<()> {
    use crate::app::tag_tests;
    use crate::script::{Button, Step};

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let out = super::frame_shots::out_dir().join("tagdata-2");
    std::fs::create_dir_all(&out)?;
    let mut failures = Vec::new();
    let mut pending = vec![(*b"weap", "sniper_rifle", "sniper_rifle"), (*b"styl", r"ai\all", "ai-all")];
    const SIZES: [[u32; 2]; 2] = [[1440, 900], [1100, 800]];
    for map in MAPS {
        let (_temp, mut app) = disc_map(&iso, map);
        pending.retain(|&(group, name, stem)| {
            let Some(id) = find_tag(&app, group, name) else { return true };
            for [w, height] in SIZES {
                let path = out.join(format!("{stem}-{w}x{height}.png"));
                let mut shot = || -> Result<()> {
                    let mut h = Headless::new([w as f32, height as f32], 1.0)?;
                    h.frames(&mut app, 4)?;
                    page(&mut h, &mut app, id, &path)
                };
                if let Err(e) = shot() {
                    failures.push(format!("{}: {e:#}", path.display()));
                }
            }
            false
        });
        if pending.is_empty() {
            break;
        }
    }
    for (_, name, _) in pending {
        failures.push(format!("missing tag {name}"));
    }

    for [w, height] in SIZES {
        let size = format!("{w}x{height}");
        let mut h = match Headless::new([w as f32, height as f32], 1.0) {
            Ok(h) => h,
            Err(e) => {
                failures.push(format!("{size}: {e:#}"));
                continue;
            }
        };
        let temp = crate::app::shell_tests::Temp::new(&format!("field-kinds-{size}"));
        let (mut app, ..) = tag_tests::app_with_registry(&temp.0, tag_tests::kinds_source(), tag_tests::kinds_registry());
        crate::probe::want(vec!["##enum-dropdown".into()]);
        app.frame.aside_folded = true;
        if let Err(e) = super::tag_fixes_shots::tag_data(&mut h, &mut app) {
            failures.push(format!("opening fixture {size}: {e:#}"));
        }
        let view = serde_json::json!({"tag": tag_tests::weap_id().0, "tab": "data"});
        if let Err(e) = crate::api::Api::new().call(&mut app, "tag.view", view) {
            failures.push(format!("tag.view {size}: {e:?}"));
        }
        let click = |label: &str| Step::Click(label.into(), Button::Left);
        let mut pose = |name: &str, steps: &[Step], wanted: &[&str], absent: &[&str]| {
            let path = out.join(format!("{name}-{size}.png"));
            for step in steps {
                if let Err(e) = h.step(&mut app, step) {
                    failures.push(format!("{name} {size}: {e:#}"));
                }
            }
            if let Err(e) = h.screenshot(&mut app, 4, &path) {
                failures.push(format!("{}: {e:#}", path.display()));
            }
            for &label in wanted {
                if h.scene.find(label).is_err() {
                    failures.push(format!("{name} {size}: missing {label}"));
                }
            }
            for &label in absent {
                if h.scene.find(label).is_ok() {
                    failures.push(format!("{name} {size}: unexpected {label}"));
                }
            }
        };
        pose("fields", &[], &[
            "Name##label", "##v", "None###choose-0", "###choose-4", "##enum-dropdown",
            "kit###ref-pick", "##ref-open", "None###ref-pick", "Missing 0x12345678###ref-pick",
            "###swatch", "flags-well", "##b0",
        ], &["###ref-clear", "###choose-3"]);
        pose("flags-folded", &[click("flags-well")], &["flags-well"], &["##b0"]);
        pose("dropdown", &[click("##enum-dropdown")], &["Undefined##pick-0", "Shotgun##pick-1", "Rocket launcher##pick-5"], &[]);
        pose("flags-grid", &[
            Step::Key(dear_imgui_rs::Key::Escape, 1),
            click("flags-well"),
            Step::Move("flags-well".into()),
            Step::Wheel(-30.0),
        ], &["##b0", "##b29", "All on", "All off"], &[]);
        crate::probe::want(Vec::new());
    }
    eprintln!("Tag field shots in {}", out.display());
    anyhow::ensure!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}
