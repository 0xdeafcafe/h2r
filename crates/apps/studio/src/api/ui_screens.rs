//! `ui.*`: the UI Screens tool. Our screens drawn offline (from the disc
//! when one is open, else the synthetic source), stepped by pad presses,
//! their widgets' rects, and a PNG of the screen (CPU drawn: no GPU).
//! Also `ui.palette`, the window's the command pane search and actions.

use std::path::PathBuf;

use boot::ui_kit::input::Input;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::scenario::refused;
use super::{P, Reply, err};
use crate::App;
use crate::app::commands::{self, Kind};
use crate::app::{Action, Pick, ToolKind};

pub(super) fn pick_json(p: Option<&Pick>) -> Value {
    match p {
        Some(Pick::Native { screen, state }) => json!({ "screen": screen, "state": state }),
        Some(Pick::Retail { tag, sample: None }) => json!({ "retail": tag }),
        Some(Pick::Retail {
            tag,
            sample: Some(s),
        }) => json!({ "retail": tag, "sample": s }),
        None => Value::Null,
    }
}

/// Refuses a `sample` that retail screen `tag` has no sample variant of,
/// with the names it has.
fn retail_sample_named(tag: &str, sample: Option<&str>) -> Result<(), agent_proto::RpcError> {
    use boot::ui_kit::preview::retail_sample;
    let Some(name) = sample else { return Ok(()) };
    let found = retail_sample::for_screen_variant(tag, name).map_err(|e| err(code::FAILED, e))?;
    if found.is_some() {
        return Ok(());
    }
    let names = retail_sample::variants(tag).map_err(|e| err(code::FAILED, e))?;
    Err(err(
        code::INVALID_PARAMS,
        format!(
            "{tag} has no sample named {name:?} (its samples: {})",
            if names.is_empty() {
                "none".to_owned()
            } else {
                names.join(", ")
            }
        ),
    ))
}

/// `ui.pick`'s `title` and `rows`: the offer a picker screen is shown with.
/// Both or neither (`title` alone is refused); at least one and at most 16
/// rows; only on `kit.picker` and `kit.picker.game`.
fn picker_offer(p: &P) -> Result<Option<(String, Vec<String>)>, agent_proto::RpcError> {
    let title = p.opt_str("title")?;
    let Some(rows) = p.0.get("rows") else {
        return match title {
            None => Ok(None),
            Some(_) => Err(err(code::INVALID_PARAMS, "title goes with rows: ui.pick {\"screen\": ..., \"title\": ..., \"rows\": [...]}")),
        };
    };
    let rows: Vec<String> = rows
        .as_array()
        .and_then(|a| a.iter().map(|r| r.as_str().map(str::to_owned)).collect())
        .ok_or_else(|| err(code::INVALID_PARAMS, "rows: an array of strings"))?;
    if rows.is_empty() || rows.len() > 16 {
        return Err(err(code::INVALID_PARAMS, "rows: 1 to 16 rows"));
    }
    let screen = p.opt_str("screen")?;
    if !matches!(screen, Some("kit.picker" | "kit.picker.game")) {
        return Err(err(code::INVALID_PARAMS, "rows and title are for the picker screens: ui.pick {\"screen\": \"kit.picker.game\", ...}"));
    }
    Ok(Some((title.unwrap_or("").to_owned(), rows)))
}

fn need_pick(app: &App) -> Result<(), agent_proto::RpcError> {
    match app.ui_screens.pick {
        Some(_) => Ok(()),
        None => Err(err(
            code::NO_DOCUMENT,
            "no screen is shown: ui.pick {\"screen\": ...}",
        )),
    }
}

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::UI_PALETTE => palette(app, p),
        m::UI_SELECT_FOLDER | m::UI_SHEET => super::ui_browse::call(app, method, p),
        m::UI_SCREENS => {
            app.sync_ui_disc();
            let retail = if app.ui_screens.has_disc() {
                app.ui_screens.retail()
            } else {
                Vec::new()
            };
            Ok(json!({
                "screens": app.ui_screens.all().into_iter().map(|(s, states)| json!({"screen": s, "states": states})).collect::<Vec<_>>(),
                "retail": retail,
                "pick": pick_json(app.ui_screens.pick.as_ref()),
                "disc": app.ui_screens.has_disc(),
                "folders": super::ui_browse::folders(app),
            }))
        }
        m::UI_PICK => {
            let sample = p.opt_str("sample")?;
            let offer = picker_offer(p)?;
            let pick = match (p.opt_str("screen")?, p.opt_str("retail")?) {
                (Some(screen), None) => {
                    if sample.is_some() {
                        return Err(err(
                            code::INVALID_PARAMS,
                            "sample names a retail screen's sample state: ui.pick {\"retail\": ..., \"sample\": ...}",
                        ));
                    }
                    let tree = app.ui_screens.all();
                    let Some((_, states)) = tree.iter().find(|(n, _)| n == screen) else {
                        return Err(err(
                            code::INVALID_PARAMS,
                            format!("no screen {screen:?} (ui.screens lists them)"),
                        ));
                    };
                    let state = match p.opt_str("state")? {
                        Some(s) if states.iter().any(|x| x == s) => s.to_owned(),
                        Some(s) => {
                            return Err(err(
                                code::INVALID_PARAMS,
                                format!("{screen} has no state {s:?} ({})", states.join(", ")),
                            ));
                        }
                        None => states.first().cloned().unwrap_or_default(),
                    };
                    Pick::Native {
                        screen: screen.to_owned(),
                        state,
                    }
                }
                (None, Some(tag)) => {
                    retail_sample_named(tag, sample)?;
                    Pick::Retail {
                        tag: tag.to_owned(),
                        sample: sample.map(str::to_owned),
                    }
                }
                _ => {
                    return Err(err(
                        code::INVALID_PARAMS,
                        "ui.pick takes screen (and state) or retail",
                    ));
                }
            };
            app.perform(Action::SetTool(ToolKind::UiScreens), false)
                .map_err(refused)?;
            app.ui_screens.offer = offer;
            app.perform(Action::UiPick(pick), false).map_err(refused)?;
            app.ui_screens.offer = None;
            Ok(
                json!({ "pick": pick_json(app.ui_screens.pick.as_ref()), "summary": app.ui_screens.summary() }),
            )
        }
        m::UI_PRESS => {
            need_pick(app)?;
            let name = p.str("input")?;
            let input = Input::named(name).ok_or_else(|| {
                err(
                    code::INVALID_PARAMS,
                    format!("no input {name:?} (up down left right a b x y start back ...)"),
                )
            })?;
            let log = app
                .perform(Action::UiPress(input), false)
                .map_err(refused)?;
            Ok(json!({ "line": log.last(), "summary": app.ui_screens.summary() }))
        }
        m::UI_WIDGETS => {
            need_pick(app)?;
            if app.ui_screens.shot().is_none() {
                return Err(err(code::FAILED, app_last(app)));
            }
            let shot = if p.bool("before")? { app.ui_screens.before() } else { app.ui_screens.shot() };
            let shot = shot.ok_or_else(|| err(code::FAILED, "it could not be drawn without the edits"))?;
            Ok(json!({
                "widgets": shot.view.as_ref().map(|v| v.json()["widgets"].clone()).unwrap_or(json!([])),
                "findings": shot.findings.iter().map(|f| json!({"text": f.text, "ids": f.pieces})).collect::<Vec<_>>(),
                "from_disc": shot.from_disc,
            }))
        }
        m::UI_RENDER => {
            need_pick(app)?;
            let out = match p.opt_str("out")? {
                Some(o) => PathBuf::from(o),
                None => {
                    let stem = match app.ui_screens.pick.as_ref().expect("picked") {
                        Pick::Native { screen, state } => format!("{screen}-{state}"),
                        Pick::Retail { tag: t, .. } => t.replace(['\\', '/'], "_"),
                    };
                    studio_proto::output_dir()
                        .join("ui")
                        .join(format!("{stem}.png"))
                }
            };
            super::docs::outside_git(&out)?;
            if let Some(dir) = out.parent() {
                std::fs::create_dir_all(dir)
                    .map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
            }
            // The 3D scene's parts, when it is on: no picture is written without
            // them.
            if !app.menu_scene_settle() {
                return Err(err(code::FAILED, "the 3D scene is still being read: ask again, or turn it off with menu.scene {\"on\": false}"));
            }
            if app.ui_screens.shot().is_none() {
                return Err(err(code::FAILED, app_last(app)));
            }
            if p.bool("shapes")? {
                if p.bool("before")? {
                    return Err(err(code::INVALID_PARAMS, "shapes: it is drawn with the edits, so not with `before`"));
                }
                let findings = app.ui_screens.shot().map_or(0, |s| s.findings.len());
                let sheet = app.menu_sheet(&app.menus.windows()).ok_or_else(|| err(code::FAILED, app_last(app)))?;
                sheet.canvas.write_png(&out).map_err(|e| err(code::FAILED, format!("{e:#}")))?;
                return Ok(json!({
                    "path": out.display().to_string(),
                    "width": sheet.canvas.width,
                    "height": sheet.canvas.height,
                    "findings": findings,
                    "cells": super::hud::cells(&sheet, Some(app.menu_safe())),
                }));
            }
            let shot = if p.bool("before")? { app.ui_screens.before() } else { app.ui_screens.shot() };
            let shot = shot.ok_or_else(|| err(code::FAILED, "it could not be drawn without the edits"))?;
            shot.canvas
                .write_png(&out)
                .map_err(|e| err(code::FAILED, format!("{e:#}")))?;
            Ok(json!({
                "path": out.display().to_string(),
                "width": shot.canvas.width,
                "height": shot.canvas.height,
                "findings": shot.findings.len(),
            }))
        }
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

fn palette(app: &mut App, p: &P) -> Reply {
    let index = p.opt_usize("run")?;
    let results = commands::palette(app, p.str("query")?);
    let entries: Vec<_> = results
        .entries
        .iter()
        .map(|e| json!({"kind": e.kind.name(), "label": e.label, "detail": e.detail}))
        .collect();
    let totals: serde_json::Map<String, Value> = Kind::ALL
        .into_iter()
        .map(|kind| (kind.name().to_owned(), json!(results.total(kind))))
        .collect();
    let mut reply = json!({ "entries": entries, "totals": totals });
    if let Some(index) = index {
        let entry = results.entries.into_iter().nth(index).ok_or_else(|| {
            err(code::INVALID_PARAMS, format!("palette index {index} is out of range"))
        })?;
        app.perform(entry.action, false).map_err(refused)?;
        reply["ran"] = json!(index);
    }
    Ok(reply)
}

fn app_last(app: &App) -> String {
    app.ui_screens
        .last
        .clone()
        .unwrap_or_else(|| "the screen did not draw".into())
}
