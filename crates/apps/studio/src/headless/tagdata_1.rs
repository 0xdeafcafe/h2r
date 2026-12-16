//! Tag data on three disc layouts, plus the same sheet in a narrow pane.
use super::*;
use crate::app::frame::{Link, Scope};
use crate::app::{Action, Doc, ToolKind};
use map::{FourCC, TagId};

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
                    let _quiet = crate::theme::quiet_fields(ui);
                    crate::fields::tag_panel(ui, &app.tags, id, None, &mut panel, &mut Vec::new());
                });
        })?;
    }
    h.save_drawn(path)
}

/// Save every size and scale before reporting any failed frame checks.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_tag_data_cards() -> Result<()> {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let out = super::frame_shots::out_dir().join("tagdata-1");
    std::fs::create_dir_all(&out)?;
    let mut pending = vec![
        (*b"weap", "sniper_rifle", "sniper_rifle"),
        (*b"bipd", "bugger", "bugger"),
        (*b"styl", r"ai\all", "ai-all"),
    ];
    let mut failures = Vec::new();
    for map in ["03a_oldmombasa", "01b_spacestation", "lockout", "05a_deltaapproach"] {
        let temp = crate::app::shell_tests::Temp::new(&format!("tagdata-1-{map}"));
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        app.session.build_scenes = false;
        app.dispatch(Action::OpenSource(iso.clone()));
        app.dispatch(Action::SelectMap(map.into()));
        app.dispatch(Action::SetTool(ToolKind::Tags));
        let mut found = Vec::new();
        pending.retain(|&(group, name, stem)| {
            let tag = app.tags.tags().iter().find(|t| {
                t.group == FourCC(group)
                    && (t.name.eq_ignore_ascii_case(name) || t.name.rsplit('\\').next().is_some_and(|s| s.eq_ignore_ascii_case(name)))
            });
            if let Some(t) = tag {
                found.push((t.id, stem));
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
                    }
                }
            }
        }
        if let Some(&(id, _)) = found.iter().find(|(_, stem)| *stem == "sniper_rifle") {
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
