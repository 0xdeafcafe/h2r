//! The HUD tool as the agent API's `hud.*` ([`super::Provider`],
//! registered in [`super::seams`]): a map's HUDs, one HUD's widgets with
//! their fields and where they land, edits, the picture and its checks,
//! the state strip (`hud.state`). An edit is a patch of the write target
//! (`App::hud_sync_patches`); nothing here writes a map. Edits go through the HUD tool's actions (`Action::Hud*`), so
//! an agent's edit is the window's undo step and the window's save;
//! docs/tools/hud-edit/hud-editor.md, docs/apps/studio/agent-api/agent-api.md.

use std::path::PathBuf;

use agent_proto::RpcError;
use hud_edit::checks::Severity;
use hud_edit::layout::{Field, Kind};
use hud_edit::shapes::{Cell, Sheet};
use hud_edit::state::{Grenade, WeaponPass};
use hud_edit::{HudState, Mode, Value as HudValue, WidgetKey, WidgetKind};
use map::{FourCC, TagId};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::scenario::{group_text, refused, tag_id};
use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::app::Action;
use crate::app::shapes::frame_of;

/// The cells of a sheet of every shape, with the safe area of each (`safe`
/// is a menu's at 640 by 480).
pub(super) fn cells(sheet: &Sheet, safe: Option<[f32; 4]>) -> Value {
    let cell = |c: &Cell| {
        json!({
            "window": c.of.name, "mode": mode_name(c.mode),
            "at": c.at, "size": c.size, "frame": frame_of(c, sheet.pinned, safe).map(|v| v.round() as i32),
        })
    };
    sheet.cells.iter().map(cell).collect()
}

/// The HUD tool's provider.
#[derive(Default)]
pub struct Hud;

const fn def(
    name: &'static str,
    summary: &'static str,
    params: &'static str,
    result: &'static str,
    example: &'static str,
) -> MethodDef {
    MethodDef {
        name,
        summary,
        params,
        result,
        example,
        planned: None,
    }
}

/// `hud` picks the HUD (its tag name, or id); the HUD shown otherwise.
/// `widget` is `bitmap:<i>`, `text:<i>` or the widget's name.
const METHODS: &[MethodDef] = &[
    def(
        m::HUD_LIST,
        "The HUDs (nhdt) of the map the HUD page shows, who names them and which are edited. `map` (a map of the source) or `package` (a Maps list key) opens one first; with neither and nothing open, the open level's, whose edits are its tags'",
        r#"{"map?":"string","package?":"string","discard?":"boolean"}"#,
        r#"{"map":"string","current":"string|null","huds":"[{id,name,category,halo1,owners:[{group,name,at}],edited}]","dirty":"boolean"}"#,
        r#"{"map":"hudtest"}"#,
    ),
    def(
        m::HUD_READ,
        "One HUD's widgets (shown and edited from now on): key, name, every field by its key, and where each lands at the HUD state (point, rect, shown, drawn, text)",
        r#"{"hud?":"string","state?":"object"}"#,
        r#"{"hud":"string","id":"string","state":"object","widgets":"[{widget,kind,index,name,fields:{key: value},placed}]","fields":"{bitmap:[{key,label,group,kind,mode}],text:[...]}"}"#,
        r#"{"hud":"invented\\hud\\player"}"#,
    ),
    def(
        m::HUD_SET,
        "Set a widget's field by its key (hud.read lists them): integers, numbers, tag references as a tag name, id or null. One undo step; `merge` joins the last step of the same field",
        r#"{"hud?":"string","widget":"string","field":"string","value":"any","merge?":"boolean"}"#,
        r#"{"widget":"string","field":"string","value":"any"}"#,
        r#"{"widget":"bitmap:0","field":"anchor","value":2}"#,
    ),
    def(
        m::HUD_MOVE,
        "Move a widget to an offset in a screen mode (full, half, quarter; default the state's), one undo step; `merge` joins a drag's moves",
        r#"{"hud?":"string","widget":"string","x":"integer","y":"integer","mode?":"string","merge?":"boolean"}"#,
        r#"{"widget":"string","mode":"string","offset":"[x,y]"}"#,
        r#"{"widget":"bitmap:0","x":12,"y":-40}"#,
    ),
    def(
        m::HUD_SELECT,
        "Pick a widget on the HUD and menu screen, or clear the selection without `widget`. Optional `with` replaces the read-only companion HUDs drawn alongside it, in order",
        r#"{"hud?":"string","widget?":"string","with?":"[HUD tag name]"}"#,
        r#"{"widget":"string|null","with":"[HUD tag name]"}"#,
        r#"{"widget":"bitmap:0"}"#,
    ),
    def(
        m::HUD_ANCHOR,
        "Hold a widget to another corner of the screen and leave it where it is: its anchor and its offset in every shape of the screen, as one undo step. 0 is the top right corner, 1 the top left, 2 the bottom left, 3 the bottom right, 4 the middle",
        r#"{"hud?":"string","widget":"string","anchor":"integer 0..4"}"#,
        r#"{"widget":"string","anchor":"integer","offsets":"{full:[x,y],half:[x,y],quarter:[x,y]}"}"#,
        r#"{"widget":"bitmap:0","anchor":4}"#,
    ),
    def(
        m::HUD_REVERT,
        "Put a widget back as its map has it, as one undo step",
        r#"{"hud?":"string","widget":"string"}"#,
        r#"{"widget":"string","offset":"[x,y]"}"#,
        r#"{"widget":"bitmap:0"}"#,
    ),
    def(
        m::HUD_RENDER,
        "Draw the HUD at a state (hud.state lists the keys) to a PNG (default: the cache directory's studio/hud/; never into a Git checkout). `before` draws it without the edits. `shapes` draws it at 4:3, 16:9 and 21:9 as one player, two and four see it, side by side, as the game's setting HUD Position puts it: at the window's edges, or `centred`",
        r#"{"hud?":"string","state?":"object","out?":"string","before?":"boolean","shapes?":"boolean","centred?":"boolean"}"#,
        r#"{"path":"string","width":"integer","height":"integer","findings":"integer","fonts_found":"boolean","cells?":"[{window,mode,at:[x,y],size:[w,h],frame:[left,top,right,bottom]}]","state":"object"}"#,
        r#"{"out":"$OUT/hud.png","state":{"mode":"half"}}"#,
    ),
    def(
        m::HUD_STATE,
        "The HUD bench's state strip (docs/apps/studio/benches.md, \"1. HUD\"): the state the HUD tool draws at. With `state` (the keys hud.render takes) it sets those keys first, so the Draft is redrawn; without, it only reads. Needs no map open. Game holds use shield, body, frag and plasma counts, heat, rounds and battery",
        r#"{"state?":"object"}"#,
        r#"{"state":"{mode,shield,extra_shield,body,grenade,frags,plasmas,spikes?,firebombs?,rounds_loaded,magazine,rounds_reserve,heat,battery,charge?,zoomed,sight_stage?,weapon_pass?,clock_seconds,gate,words,inputs}"}"#,
        r#"{"state":{"shield":0.6,"sight_stage":0}}"#,
    ),
    def(
        m::HUD_CHECK,
        "The layout checks at a state: overlaps, art off the screen, text spilling out of its art",
        r#"{"hud?":"string","state?":"object"}"#,
        r#"[{"severity":"note|warning","code":"off_screen|outside_frame|art_overlap|text_overlap|text_spills","text":"string","widgets":"[{hud,widget}]"}]"#,
        r#"{"state":{"gate":true}}"#,
    ),
];

impl Provider for Hud {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if !METHODS.iter().any(|d| d.name == method) {
            return None;
        }
        Some(call(app, method, &P(params)))
    }
}

fn run(app: &mut App, a: Action, discard: bool) -> Result<Vec<String>, RpcError> {
    app.perform(a, discard).map_err(refused)
}

fn call(app: &mut App, method: &str, p: &P) -> Reply {
    if method == m::HUD_LIST {
        return list(app, p);
    }
    if method == m::HUD_STATE {
        state(app, p)?;
        return Ok(json!({ "state": state_json(&app.hud.state) }));
    }
    app.hud_follow();
    need_open(app)?;
    pick(app, p)?;
    state(app, p)?;
    match method {
        m::HUD_READ => read(app),
        m::HUD_SET => {
            let key = widget(app, p.str("widget")?)?;
            let name = p.str("field")?;
            let f = *key.kind.fields().iter().find(|f| f.key == name).ok_or_else(|| {
                err(
                    code::INVALID_PARAMS,
                    format!(
                        "field: no {name:?} on a {} widget ({})",
                        kind_name(key.kind),
                        key.kind.fields().iter().map(|f| f.key).collect::<Vec<_>>().join(", ")
                    ),
                )
            })?;
            let v = to_value(app, &f, p.get("value").unwrap_or(&Value::Null))?;
            run(app, Action::HudSet(key, name.to_owned(), v, p.bool("merge")?), false)?;
            app.hud_sync_patches();
            let w = current_widget(app, key)?;
            Ok(json!({
                "widget": widget_name(key),
                "field": name,
                "value": field_json(app, &f, w.get_field(&f)),
            }))
        }
        m::HUD_MOVE => {
            let key = widget(app, p.str("widget")?)?;
            let coord = |k: &str| -> Result<i16, RpcError> {
                i16::try_from(p.i64(k)?)
                    .map_err(|_| err(code::INVALID_PARAMS, format!("{k}: out of range")))
            };
            let to = (coord("x")?, coord("y")?);
            if let Some(mode) = p.opt_str("mode")? {
                let mode = parse_mode(mode)?;
                if mode != app.hud.state.mode {
                    let mut st = app.hud.state.clone();
                    st.mode = mode;
                    run(app, Action::HudState(Box::new(st)), false)?;
                }
            }
            run(app, Action::HudMove(key, to, p.bool("merge")?), false)?;
            app.hud_sync_patches();
            let mode = app.hud.state.mode;
            let (x, y) = app.hud.offset(key).unwrap_or(to);
            Ok(json!({ "widget": widget_name(key), "mode": mode_name(mode), "offset": [x, y] }))
        }
        m::HUD_SELECT => {
            let key = p.opt_str("widget")?.map(|name| widget(app, name)).transpose()?;
            if let Some(value) = p.get("with") {
                let names = value.as_array().ok_or_else(|| err(code::INVALID_PARAMS, "with: an array of HUD tag names"))?;
                let session = app.hud.session.as_ref().ok_or_else(nothing_open)?;
                let mut ids = Vec::new();
                for name in names {
                    let name = name.as_str().ok_or_else(|| err(code::INVALID_PARAMS, "with: expected a HUD tag name"))?;
                    let h = session.huds.iter().find(|h| h.name == name)
                        .ok_or_else(|| err(code::INVALID_PARAMS, format!("with: no HUD called {name}")))?;
                    if Some(h.id) == session.current || ids.contains(&h.id) {
                        return Err(err(code::INVALID_PARAMS, format!("with: {name} is already included")));
                    }
                    ids.push(h.id);
                }
                let previous = session.with.clone();
                if previous != ids {
                    for id in &ids {
                        run(app, Action::HudWith(*id, true), false)?;
                    }
                    for id in previous {
                        if !ids.contains(&id) {
                            run(app, Action::HudWith(id, false), false)?;
                        }
                    }
                }
            }
            run(app, Action::HudSelect(key), false)?;
            let session = app.hud.session.as_ref().ok_or_else(nothing_open)?;
            let with: Vec<_> = session.with.iter().filter_map(|&id| session.entry(id).map(|h| &h.name)).collect();
            Ok(json!({ "widget": key.map(widget_name), "with": with }))
        }
        m::HUD_ANCHOR => {
            let key = widget(app, p.str("widget")?)?;
            let w = current_widget(app, key)?;
            let to = u16::try_from(p.i64("anchor")?).ok();
            let fields = to.and_then(|to| crate::app::hud_doc::held_to(&w, to)).ok_or_else(|| {
                err(code::INVALID_PARAMS, "anchor: 0 to 4, on a widget the game places by one of them")
            })?;
            run(app, Action::HudPut(key, fields, "anchor".into(), None), false)?;
            let w = current_widget(app, key)?;
            let offsets: serde_json::Map<String, Value> = Mode::ALL.into_iter().map(|m| (mode_name(m).to_owned(), json!(w.offset(m)))).collect();
            Ok(json!({ "widget": widget_name(key), "anchor": w.anchor(), "offsets": offsets }))
        }
        m::HUD_REVERT => {
            let key = widget(app, p.str("widget")?)?;
            run(app, Action::HudPutBack(key), false)?;
            Ok(json!({ "widget": widget_name(key), "offset": app.hud.offset(key) }))
        }
        m::HUD_RENDER => {
            let out = match p.opt_str("out")? {
                Some(o) => PathBuf::from(o),
                None => {
                    let s = app.hud.session.as_ref().expect("open");
                    let stem = s
                        .hud()
                        .map(|h| h.name.replace(['\\', '/'], "_"))
                        .unwrap_or_else(|| "hud".into());
                    studio_proto::output_dir().join("hud").join(format!("{stem}.png"))
                }
            };
            super::docs::outside_git(&out)?;
            if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir)
                    .map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
            }
            if p.bool("shapes")? {
                if p.bool("before")? {
                    return Err(err(code::INVALID_PARAMS, "shapes: it is drawn with the edits, so not with `before`"));
                }
                let drawn = app.hud.shot().map(|s| (s.findings.len(), s.picture.fonts_found));
                let (Some((findings, fonts)), Some((sheet, _))) = (drawn, app.hud_sheet(&app.menus.windows(), &hud_edit::Mode::ALL, !p.bool("centred")?)) else {
                    return Err(err(code::FAILED, "the HUD could not be drawn"));
                };
                sheet.canvas.write_png(&out).map_err(|e| err(code::FAILED, format!("{}: {e:#}", out.display())))?;
                return Ok(json!({
                    "path": out.display().to_string(),
                    "width": sheet.canvas.width,
                    "height": sheet.canvas.height,
                    "findings": findings,
                    "fonts_found": fonts,
                    "cells": cells(&sheet, None),
                    "state": state_json(&app.hud.state),
                }));
            }
            let shot = if p.bool("before")? { app.hud.before() } else { app.hud.shot() };
            let Some(shot) = shot else {
                return Err(err(code::FAILED, "the HUD could not be drawn"));
            };
            shot.picture
                .canvas
                .write_png(&out)
                .map_err(|e| err(code::FAILED, format!("{}: {e:#}", out.display())))?;
            Ok(json!({
                "path": out.display().to_string(),
                "width": shot.picture.canvas.width,
                "height": shot.picture.canvas.height,
                "findings": shot.findings.len(),
                "fonts_found": shot.picture.fonts_found,
                "state": state_json(&app.hud.state),
            }))
        }
        m::HUD_CHECK => {
            let Some(shot) = app.hud.shot() else {
                return Err(err(code::FAILED, "the HUD could not be drawn"));
            };
            Ok(Value::Array(
                shot.findings
                    .iter()
                    .map(|f| {
                        json!({
                            "severity": match f.severity {
                                Severity::Note => "note",
                                Severity::Warning => "warning",
                            },
                            "code": f.code,
                            "text": f.text,
                            "widgets": f.widgets.iter().map(|(hud, k)| json!({"hud": hud, "widget": widget_name(*k)})).collect::<Vec<_>>(),
                        })
                    })
                    .collect(),
            ))
        }
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

fn nothing_open() -> RpcError {
    err(code::NO_DOCUMENT, "no map with a HUD is open: hud.list {\"map\": ...}")
}

/// A HUD is open, the open level's when none was asked for.
fn need_open(app: &mut App) -> Result<(), RpcError> {
    if app.hud.session.is_none()
        && let Some(name) = app.hud_level()
    {
        app.hud_show_tag(&name);
    }
    match (&app.hud.session, &app.hud.why) {
        (Some(_), _) => Ok(()),
        (None, Some(why)) => Err(err(code::FAILED, why.clone())),
        (None, None) => Err(nothing_open()),
    }
}

fn list(app: &mut App, p: &P) -> Reply {
    let discard = p.bool("discard")?;
    let open = match (p.opt_str("map")?, p.opt_str("package")?) {
        (Some(_), Some(_)) => {
            return Err(err(code::INVALID_PARAMS, "hud.list takes map or package, not both"));
        }
        (Some(map), None) => Some(Action::HudOpenMap(map.to_owned())),
        (None, Some(key)) => Some(Action::HudOpenPackage(key.to_owned())),
        // The open level's, whose edits are its tags'. One with no HUD
        // still lists as what it is: none.
        (None, None) if app.hud.session.is_none() => match (app.hud_level(), app.loaded_map()) {
            (Some(_), _) => None,
            (None, Some(map)) => Some(Action::HudOpenMap(map.to_owned())),
            (None, None) => {
                return Err(err(
                    code::NO_DOCUMENT,
                    "no map is open: hud.list {\"map\": ...} (source.maps lists them)",
                ));
            }
        },
        (None, None) => None,
    };
    if let Some(a) = open {
        run(app, a, discard)?;
    }
    need_open(app)?;
    let s = app.hud.session.as_ref().expect("open");
    // One of the level is edited in its tag document.
    let tags = app.hud.follows.is_some().then(|| app.shown_tags());
    let edited: Vec<TagId> = match tags {
        Some(tags) => s.huds.iter().map(|h| h.id).filter(|id| tags.is_changed(*id)).collect(),
        None => s.edited(),
    };
    let huds: Vec<Value> = s
        .huds
        .iter()
        .map(|h| {
            json!({
                "id": tag_id(h.id),
                "name": h.name,
                "category": h.category(),
                "halo1": h.halo1,
                "owners": h.owners.iter().map(|o| json!({
                    "group": group_text(o.group),
                    "name": o.name,
                    "at": o.at,
                })).collect::<Vec<_>>(),
                "edited": edited.contains(&h.id),
            })
        })
        .collect();
    Ok(json!({
        "map": s.name,
        "current": s.hud().map(|h| h.name.clone()),
        "huds": huds,
        "dirty": s.is_dirty() || (tags.is_some() && !edited.is_empty()),
    }))
}

/// Shows the HUD `hud` names, if given.
fn pick(app: &mut App, p: &P) -> Result<(), RpcError> {
    let Some(want) = p.opt_str("hud")? else {
        if app.hud.session.as_ref().is_some_and(|s| s.current.is_none()) {
            return Err(err(code::NO_DOCUMENT, "the map has no HUD shown: give hud"));
        }
        return Ok(());
    };
    let s = app.hud.session.as_ref().expect("open");
    let parsed = want
        .strip_prefix("0x")
        .and_then(|h| u32::from_str_radix(h, 16).ok());
    let id = s
        .huds
        .iter()
        .find(|h| h.name == want || Some(h.id.0) == parsed)
        .or_else(|| {
            let lower = want.to_ascii_lowercase();
            let mut hits = s.huds.iter().filter(|h| h.name.to_ascii_lowercase().contains(&lower));
            match (hits.next(), hits.next()) {
                (Some(h), None) => Some(h),
                _ => None,
            }
        })
        .map(|h| h.id)
        .ok_or_else(|| {
            err(
                code::INVALID_PARAMS,
                format!(
                    "hud: no one HUD {want:?} ({})",
                    s.huds.iter().map(|h| h.name.as_str()).collect::<Vec<_>>().join(", ")
                ),
            )
        })?;
    if s.current != Some(id) {
        run(app, Action::HudPick(id), false)?;
    }
    Ok(())
}

/// Applies the same state patch for hud.render, hud.read, hud.check and hud.state.
pub(super) fn state(app: &mut App, p: &P) -> Result<(), RpcError> {
    let Some(value) = p.get("state") else {
        return Ok(());
    };
    let st = parse_state(&app.hud.state, value)?;
    if st != app.hud.state {
        run(app, Action::HudState(Box::new(st)), false)?;
    }
    Ok(())
}

/// What `state` takes, as [`state_json`] answers it.
const STATE_FIELDS: [&str; 22] = [
    "mode", "shield", "extra_shield", "body", "heat", "battery", "charge", "grenade", "frags", "plasmas", "spikes",
    "firebombs", "rounds_loaded", "magazine", "rounds_reserve", "zoomed", "sight_stage", "weapon_pass",
    "clock_seconds", "gate", "words", "inputs",
];

/// Whether `state` is one [`state`] takes, without taking it.
pub(super) fn state_fits(app: &App, p: &P) -> Result<(), RpcError> {
    p.get("state").map_or(Ok(()), |value| parse_state(&app.hud.state, value).map(|_| ()))
}

fn parse_state(current: &HudState, value: &Value) -> Result<HudState, RpcError> {
    let Some(object) = value.as_object() else {
        return Err(err(code::INVALID_PARAMS, "state: an object"));
    };
    let mut st = current.clone();
    // Load the underlying values first, regardless of JSON key order.
    let base = ["words", "inputs", "zoomed", "shield"];
    let entries = base
        .into_iter()
        .filter_map(|k| object.get(k).map(|v| (k, v)))
        .chain(
            object.iter()
                .filter(|(k, _)| !base.contains(&k.as_str()))
                .map(|(k, v)| (k.as_str(), v)),
        );
    for (k, v) in entries {
        let bad = || err(code::INVALID_PARAMS, format!("state.{k}: {v} does not fit"));
        let number = |max: f64| {
            v.as_f64()
                .filter(|x| (0.0..=max).contains(x))
                .map(|x| x as f32)
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("state.{k}: 0 to {max}")))
        };
        let int = |max: u64| v.as_u64().filter(|n| *n <= max).ok_or_else(bad);
        match k {
            "mode" => st.mode = parse_mode(v.as_str().ok_or_else(bad)?)?,
            "shield" => st.shield = number(1.0)?,
            "extra_shield" => st.set_extra_shield(number(3.0)?),
            "body" => st.body = number(1.0)?,
            "heat" => st.heat = number(1.0)?,
            "battery" => st.battery = number(1.0)?,
            "charge" => {
                let charge = number(1.0)?;
                if st.charge() != charge {
                    st.set_charge(charge);
                }
            }
            "grenade" => {
                st.grenade = match v.as_str() {
                    Some("frag") => Grenade::Frag,
                    Some("plasma") => Grenade::Plasma,
                    Some("spike") => Grenade::Spike,
                    Some("firebomb") => Grenade::Firebomb,
                    _ => return Err(err(code::INVALID_PARAMS, "state.grenade: frag, plasma, spike or firebomb")),
                };
            }
            "frags" => st.frags = int(u8::MAX.into())? as u8,
            "plasmas" => st.plasmas = int(u8::MAX.into())? as u8,
            "spikes" => {
                let count = int(u8::MAX.into())? as u8;
                if st.spikes() != f32::from(count) {
                    st.set_spikes(count);
                }
            }
            "firebombs" => {
                let count = int(u8::MAX.into())? as u8;
                if st.firebombs() != f32::from(count) {
                    st.set_firebombs(count);
                }
            }
            "rounds_loaded" => st.rounds_loaded = int(u16::MAX.into())? as u16,
            "magazine" => st.magazine = int(u16::MAX.into())? as u16,
            "rounds_reserve" => st.rounds_reserve = int(u16::MAX.into())? as u16,
            "zoomed" => {
                st.zoomed = v.as_bool().ok_or_else(bad)?;
                if !st.zoomed && !object.contains_key("words") {
                    st.set_sight_stage(0);
                }
            }
            "sight_stage" => {
                let stage = int(2)? as u8;
                st.set_sight_stage(stage);
            }
            "weapon_pass" => st.set_weapon_pass(match v {
                Value::Null => None,
                Value::String(s) if s == "primary" => Some(WeaponPass::Primary),
                Value::String(s) if s == "off_hand" => Some(WeaponPass::OffHand),
                Value::String(s) if s == "backpack" => Some(WeaponPass::Backpack),
                _ => return Err(err(code::INVALID_PARAMS, "state.weapon_pass: primary, off_hand, backpack or null")),
            }),
            "clock_seconds" => {
                st.clock_seconds = if v.is_null() { None } else { Some(int(u16::MAX.into())? as u16) };
            }
            "gate" => st.gate = v.as_bool().ok_or_else(bad)?,
            "words" => {
                let a = v.as_array().filter(|a| a.len() == 4).ok_or_else(bad)?;
                for (i, w) in a.iter().enumerate() {
                    st.words[i] = w
                        .as_u64()
                        .and_then(|n| u16::try_from(n).ok())
                        .ok_or_else(bad)?;
                }
            }
            "inputs" => {
                let m = v.as_object().ok_or_else(bad)?;
                st.inputs.clear();
                for (i, x) in m {
                    let i: u8 = i.parse().map_err(|_| bad())?;
                    let x = x.as_f64()
                        .map(|x| x as f32)
                        .filter(|x| x.is_finite())
                        .ok_or_else(bad)?;
                    st.inputs.insert(i, x);
                }
            }
            _ => {
                return Err(err(code::INVALID_PARAMS, format!("state: no {k:?}. It takes {}", STATE_FIELDS.join(", "))));
            }
        }
    }
    Ok(st)
}

pub(super) fn state_json(st: &HudState) -> Value {
    let mut value = json!({
        "mode": mode_name(st.mode),
        "shield": st.shield.min(1.0),
        "extra_shield": st.extra_shield(),
        "body": st.body,
        "grenade": match st.grenade {
            Grenade::Frag => "frag",
            Grenade::Plasma => "plasma",
            Grenade::Spike => "spike",
            Grenade::Firebomb => "firebomb",
        },
        "frags": st.frags,
        "plasmas": st.plasmas,
        "rounds_loaded": st.rounds_loaded,
        "magazine": st.magazine,
        "rounds_reserve": st.rounds_reserve,
        "heat": st.heat,
        "battery": st.battery,
        "zoomed": st.zoomed,
        "clock_seconds": st.clock_seconds,
        "gate": st.gate,
        "words": st.words,
        "inputs": st.inputs.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<serde_json::Map<_, _>>(),
    });
    let count = |n: f32| {
        (n.fract() == 0.0 && (0.0..=f32::from(u8::MAX)).contains(&n)).then(|| json!(n as u8))
    };
    let charge = st.charge();
    let pass = st.weapon_pass().map(|p| match p {
        WeaponPass::Primary => "primary",
        WeaponPass::OffHand => "off_hand",
        WeaponPass::Backpack => "backpack",
    });
    for (name, alias) in [
        ("spikes", count(st.spikes())),
        ("firebombs", count(st.firebombs())),
        ("charge", (0.0..=1.0).contains(&charge).then(|| json!(charge))),
        ("sight_stage", st.sight_stage().map(|s| json!(s))),
        ("weapon_pass", pass.map(|s| json!(s))),
    ] {
        if let Some(alias) = alias {
            value[name] = alias;
        }
    }
    value
}

fn parse_mode(s: &str) -> Result<Mode, RpcError> {
    match s {
        "full" | "fullscreen" => Ok(Mode::Full),
        "half" => Ok(Mode::Half),
        "quarter" => Ok(Mode::Quarter),
        _ => Err(err(code::INVALID_PARAMS, format!("mode: full, half or quarter, not {s:?}"))),
    }
}

fn mode_name(m: Mode) -> &'static str {
    match m {
        Mode::Full => "full",
        Mode::Half => "half",
        Mode::Quarter => "quarter",
    }
}

fn kind_name(k: WidgetKind) -> &'static str {
    match k {
        WidgetKind::Bitmap => "bitmap",
        WidgetKind::Text => "text",
    }
}

pub fn widget_name(k: WidgetKey) -> String {
    format!("{}:{}", kind_name(k.kind), k.index)
}

/// `bitmap:<i>`, `text:<i>` or a widget's name, on the HUD shown.
fn widget(app: &App, text: &str) -> Result<WidgetKey, RpcError> {
    let hud = app
        .hud
        .session
        .as_ref()
        .and_then(|s| s.hud())
        .ok_or_else(|| err(code::NO_DOCUMENT, "no HUD shown"))?;
    let by_key = text.split_once(':').and_then(|(k, i)| {
        let kind = match k {
            "bitmap" => WidgetKind::Bitmap,
            "text" => WidgetKind::Text,
            _ => return None,
        };
        Some(WidgetKey { kind, index: i.parse().ok()? })
    });
    let found = match by_key {
        Some(key) => hud.widget(key).map(|w| w.key),
        None => {
            let mut hits = hud.widgets.iter().filter(|w| w.name == text);
            match (hits.next(), hits.next()) {
                (Some(w), None) => Some(w.key),
                _ => None,
            }
        }
    };
    found.ok_or_else(|| {
        err(
            code::INVALID_PARAMS,
            format!(
                "widget: no one {text:?} on {} ({})",
                hud.name,
                hud.widgets
                    .iter()
                    .map(|w| format!("{} {}", widget_name(w.key), w.name))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )
    })
}

fn current_widget(app: &App, key: WidgetKey) -> Result<hud_edit::Widget, RpcError> {
    app.hud
        .session
        .as_ref()
        .and_then(|s| s.hud())
        .and_then(|h| h.widget(key))
        .cloned()
        .ok_or_else(|| err(code::NO_DOCUMENT, "no HUD shown"))
}

/// The group a reference field takes.
fn ref_group(f: &Field) -> Option<FourCC> {
    match f.key {
        "bitmap" => Some(FourCC(*b"bitm")),
        "shader" => Some(FourCC(*b"shad")),
        _ => None,
    }
}

fn kind_text(k: Kind) -> &'static str {
    match k {
        Kind::I8 => "i8",
        Kind::U8 => "u8",
        Kind::I16 => "i16",
        Kind::U16 => "u16",
        Kind::Hex16 => "flags16",
        Kind::F32 => "f32",
        Kind::TagRef => "tag_ref",
        Kind::StringId => "string_id",
    }
}

fn field_json(app: &App, _f: &Field, v: HudValue) -> Value {
    let s = app.hud.session.as_ref();
    match v {
        HudValue::Int(i) => json!(i),
        HudValue::Float(x) => json!(x),
        HudValue::Tag(id) if id == TagId::NULL => Value::Null,
        HudValue::Tag(id) => json!({
            "id": tag_id(id),
            "name": s.map(|s| s.tag_name(id)),
        }),
        HudValue::String(sid) => json!(s.and_then(|s| s.string(sid)).unwrap_or_else(|| format!("{sid:#x}"))),
    }
}

/// A JSON value as field `f`'s.
fn to_value(app: &App, f: &Field, v: &Value) -> Result<HudValue, RpcError> {
    let bad = |why: &str| err(code::INVALID_PARAMS, format!("{}: {why}", f.key));
    match f.kind {
        Kind::I8 | Kind::U8 | Kind::I16 | Kind::U16 | Kind::Hex16 => {
            let n = match v {
                Value::Number(n) => n.as_i64(),
                // Flag words read best in hex.
                Value::String(s) => s.strip_prefix("0x").and_then(|h| i64::from_str_radix(h, 16).ok()),
                _ => None,
            };
            n.map(HudValue::Int).ok_or_else(|| bad("a whole number"))
        }
        Kind::F32 => v
            .as_f64()
            .filter(|x| x.is_finite())
            .map(|x| HudValue::Float(x as f32))
            .ok_or_else(|| bad("a number")),
        Kind::TagRef => {
            if v.is_null() {
                return Ok(HudValue::Tag(TagId::NULL));
            }
            let s = app.hud.session.as_ref().expect("open");
            let tags = ref_group(f).map(|g| s.tags_of(g)).unwrap_or_default();
            let id = match v {
                Value::Number(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()).map(TagId),
                Value::String(t) => t
                    .strip_prefix("0x")
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .map(TagId)
                    .or_else(|| tags.iter().find(|(_, n)| n == t).map(|(id, _)| *id)),
                _ => None,
            }
            .ok_or_else(|| bad("a tag name, id or null"))?;
            if !tags.is_empty() && !tags.iter().any(|(t, _)| *t == id) {
                return Err(bad(&format!(
                    "{} is not a tag of the field's group ({})",
                    tag_id(id),
                    tags.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join(", ")
                )));
            }
            Ok(HudValue::Tag(id))
        }
        Kind::StringId => Err(err(
            code::REFUSED,
            format!("{}: string IDs are not edited here (the Tags tool edits them)", f.key),
        )),
    }
}

fn read(app: &mut App) -> Reply {
    let Some(placed) = app.hud.shot().map(|s| s.picture.placed.clone()) else {
        return Err(err(code::FAILED, "the HUD could not be drawn"));
    };
    let s = app.hud.session.as_ref().expect("open");
    let hud = s.hud().ok_or_else(|| err(code::NO_DOCUMENT, "no HUD shown"))?;
    let widgets: Vec<Value> = hud
        .widgets
        .iter()
        .map(|w| {
            let fields: serde_json::Map<String, Value> = w
                .key
                .kind
                .fields()
                .iter()
                .map(|f| (f.key.to_owned(), field_json(app, f, w.get_field(f))))
                .collect();
            let at = placed.iter().find(|p| p.hud == 0 && p.key == w.key).map(|p| {
                json!({
                    "point": p.point,
                    "rect": p.rect.map(|r| [r.x0, r.y0, r.x1, r.y1]),
                    "shown": p.shown,
                    "drawn": p.drawn,
                    "text": p.text,
                })
            });
            json!({
                "widget": widget_name(w.key),
                "kind": kind_name(w.key.kind),
                "index": w.key.index,
                "name": w.name,
                "edited": w.is_dirty(),
                "fields": fields,
                "placed": at,
            })
        })
        .collect();
    let table = |k: WidgetKind| {
        k.fields()
            .iter()
            .map(|f| {
                json!({
                    "key": f.key,
                    "label": f.label,
                    "group": f.group,
                    "kind": kind_text(f.kind),
                    "mode": f.mode.map(mode_name),
                })
            })
            .collect::<Vec<_>>()
    };
    Ok(json!({
        "hud": hud.name,
        "id": tag_id(hud.id),
        "state": state_json(&app.hud.state),
        "widgets": widgets,
        "fields": { "bitmap": table(WidgetKind::Bitmap), "text": table(WidgetKind::Text) },
    }))
}

/// `doc.diff {"doc":"hud"}`: the patches a save writes, by widget.
pub fn diff(app: &App) -> Reply {
    let s = app.hud.session.as_ref().ok_or_else(nothing_open)?;
    let patches: Vec<Value> = s
        .patches()
        .iter()
        .map(|(address, bytes)| {
            let mut v = json!({
                "address": format!("{address:#010x}"),
                "len": bytes.len(),
                "bytes": super::docs::hex(bytes),
            });
            for id in s.edited() {
                if let Some(h) = s.hud_by(id)
                    && let Some(w) = h.widgets.iter().find(|w| {
                        *address >= w.address && (*address as usize) < w.address as usize + w.bytes.len()
                    })
                {
                    let off = (address - w.address) as usize;
                    let end = off + bytes.len();
                    v["hud"] = json!(h.name);
                    v["widget"] = json!(widget_name(w.key));
                    v["fields"] = json!(
                        w.key
                            .kind
                            .fields()
                            .iter()
                            .filter(|f| f.offset < end && off < f.offset + f.kind.size())
                            .map(|f| f.key)
                            .collect::<Vec<_>>()
                    );
                }
            }
            v
        })
        .collect();
    Ok(json!({ "doc": "hud", "dirty": s.is_dirty(), "patches": patches }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_render_applies_the_preview_state_and_returns_a_reusable_patch() {
        let temp = tempfile::tempdir().unwrap();
        let map = temp.path().join("hudtest.map");
        let out = temp.path().join("hud.png");
        std::fs::write(&map, hud_edit::fixture::build().0).unwrap();
        let mut app = App::new();
        app.set_data_root(temp.path().join("data"));
        app.dispatch(Action::OpenSource(map));
        call(&mut app, m::HUD_LIST, &P(&json!({"map": "hudtest"}))).unwrap();

        let params = json!({
            "out": out.to_str().unwrap(),
            "state": {
                "grenade": "firebomb",
                "spikes": 3,
                "firebombs": 2,
                "sight_stage": 2,
                "charge": 0.625,
                "extra_shield": 0.5,
                "weapon_pass": "backpack",
                "clock_seconds": 125,
                "gate": true,
                "words": [16, 0, 8, 128],
                "inputs": {"42": 0.25}
            }
        });
        let result = call(&mut app, m::HUD_RENDER, &P(&params)).unwrap();
        assert!(out.is_file());
        assert_eq!(result["state"]["grenade"], "firebomb");
        assert_eq!(result["state"]["sight_stage"], 2);
        assert_eq!(result["state"]["clock_seconds"], 125);
        assert_eq!(app.hud.state.input(0x2a).0, 0.625);
        assert_eq!(app.hud.state.masks(), [0x9110, 0, 12, 64]);

        let read = call(&mut app, m::HUD_READ, &P(&json!({}))).unwrap();
        assert_eq!(read["state"], result["state"]);
        let count = read["widgets"].as_array().unwrap().iter().find(|w| w["name"] == "count").unwrap();
        assert_eq!(count["placed"]["shown"], false);

        let mut other = App::new();
        let read_back = call(&mut other, m::HUD_STATE, &P(&json!({"state": result["state"]}))).unwrap();
        assert_eq!(read_back["state"], result["state"]);
        assert_eq!(other.hud.state, app.hud.state);
    }

    #[test]
    fn preview_aliases_validate_and_preserve_unrestricted_raw_state() {
        let start = HudState::default();
        for bad in [
            json!({"grenade": "none"}),
            json!({"spikes": 256}),
            json!({"firebombs": 1.5}),
            json!({"sight_stage": 3}),
            json!({"charge": -0.5}),
            json!({"extra_shield": 4}),
            json!({"shield": 2}),
            json!({"weapon_pass": "left"}),
            json!({"clock_seconds": 65536}),
            json!({"inputs": {"42": 1e100}}),
        ] {
            assert_eq!(parse_state(&start, &bad).unwrap_err().code, code::INVALID_PARAMS);
        }

        let raw = parse_state(&start, &json!({
            "words": [384, 0, 7, 128],
            "inputs": {"40": 1.5, "41": 300, "42": 2.0}
        })).unwrap();
        assert_eq!(parse_state(&start, &state_json(&raw)).unwrap(), raw);

        let set = parse_state(&start, &json!({
            "sight_stage": 1, "weapon_pass": "off_hand", "clock_seconds": 0
        })).unwrap();
        let cleared = parse_state(&set, &json!({
            "sight_stage": 0, "weapon_pass": null, "clock_seconds": null
        })).unwrap();
        assert_eq!(cleared, start);
    }
}
