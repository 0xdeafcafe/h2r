//! Slice 3 of docs/apps/studio/visual-bible.md, measure: `reference.sample`
//! (a picture's colour shares, `reference_kit::sample`), `geometry.survey`
//! (each material's surface area on the open map, `reference_kit::survey`)
//! and `reference.measure` (one row into `measures.json`,
//! `reference_kit::measure`).

use std::path::PathBuf;

use agent_proto::RpcError;
use reference_kit::card::{Row, Source};
use reference_kit::sample::{PALETTE_MAX, Rect, Rgba};
use serde_json::{Value, json};
use studio_proto::code;

use super::{card_of, cards, disc_digest, local};
use crate::App;
use crate::api::{P, Reply, err};

pub(super) fn invalid(msg: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, msg)
}

fn xywh(v: &Value, at: &str) -> Result<[u32; 4], RpcError> {
    let a: Option<Vec<u32>> = v
        .as_array()
        .filter(|a| a.len() == 4)
        .and_then(|a| a.iter().map(|x| x.as_u64().and_then(|n| u32::try_from(n).ok())).collect());
    a.map(|a| [a[0], a[1], a[2], a[3]])
        .ok_or_else(|| invalid(format!("{at}: [x, y, w, h] in whole pixels, not {v}")))
}

pub(super) fn sample(p: &P) -> Reply {
    let path = PathBuf::from(p.str("path")?);
    let pic = crate::api::stage_checks::Picture::read(&path).map_err(invalid)?;
    let img = Rgba { width: pic.w, height: pic.h, pixels: &pic.rgba };
    let n = p.opt_usize("palette")?.unwrap_or(6);
    if !(1..=PALETTE_MAX).contains(&n) {
        return Err(invalid(format!("palette: 1 to {PALETTE_MAX} colours, not {n}")));
    }
    let mut regions = Vec::new();
    if let Some(v) = p.get("regions") {
        let list = v.as_array().ok_or_else(|| invalid("regions: a list of {id, rect}"))?;
        for (i, r) in list.iter().enumerate() {
            let id = r["id"].as_str().map_or_else(|| i.to_string(), str::to_owned);
            let rect = img
                .inside(Rect::from_xywh(xywh(&r["rect"], &format!("regions[{i}].rect"))?))
                .map_err(|e| invalid(format!("regions[{i}].rect: {e}")))?;
            regions.push(json!({
                "id": id,
                "rect": [rect.x, rect.y, rect.w, rect.h],
                "mean": img.mean(rect),
                "palette": img.palette(rect, n),
            }));
        }
    }
    let mut picks = Vec::new();
    if let Some(v) = p.get("picks") {
        let list = v.as_array().ok_or_else(|| invalid("picks: a list of [x, y]"))?;
        for (i, xy) in list.iter().enumerate() {
            let at = match xy.as_array().map(Vec::as_slice) {
                Some([x, y]) => x
                    .as_u64()
                    .and_then(|x| u32::try_from(x).ok())
                    .zip(y.as_u64().and_then(|y| u32::try_from(y).ok())),
                _ => None,
            };
            let (x, y, px) = at
                .and_then(|(x, y)| Some((x, y, img.at(x, y)?)))
                .ok_or_else(|| invalid(format!("picks[{i}]: [x, y] inside the {}x{} picture, not {xy}", pic.w, pic.h)))?;
            picks.push(json!({
                "x": x,
                "y": y,
                "srgb": reference_kit::sample::hex([px[0], px[1], px[2]]),
                "alpha": px[3],
            }));
        }
    }
    Ok(json!({
        "width": pic.w,
        "height": pic.h,
        "palette": img.palette(img.all(), n),
        "regions": regions,
        "picks": picks,
    }))
}

/// The most materials `geometry.survey` lists.
const SURVEY_LIMIT: usize = 256;

pub(super) fn survey(app: &mut App, p: &P) -> Reply {
    crate::api::scenario::open(app)?;
    if let Some(want) = p.opt_str("map")?
        && app.loaded_map() != Some(want)
    {
        return Err(err(
            code::NO_DOCUMENT,
            format!("{want} is not the open map ({:?}): open it first (doc.open)", app.loaded_map()),
        ));
    }
    let within = match p.get("box") {
        None => None,
        Some(b) => {
            let b = P(b);
            let (min, max) = (b.vec3("min")?, b.vec3("max")?);
            if (0..3).any(|i| min[i] > max[i]) {
                return Err(invalid("box: each of min is at most max"));
            }
            Some(reference_kit::survey::Aabb { min, max })
        }
    };
    let source = app
        .session
        .source()
        .cloned()
        .ok_or_else(|| err(code::NO_DOCUMENT, "no map is open: source.open a map, or doc.open {\"map\": ...}"))?;
    let mut map = source.open().map_err(|e| err(code::FAILED, format!("reading the map: {e}")))?;
    let mut raw = scenario_edit::geometry::RawFiles::open(&source)
        .map_err(|e| err(code::FAILED, format!("reading the map's resources: {e}")))?;
    let lit = scenario_edit::geometry::world_parts_lit(&mut map, &mut raw)
        .map_err(|e| err(code::FAILED, format!("reading the structure: {e}")))?;
    let bsp = p.opt_usize("bsp")?;
    let parts = match bsp {
        None => &lit.parts[..],
        Some(i) => {
            let id = lit
                .bsps
                .get(i)
                .map(|b| b.bsp)
                .ok_or_else(|| invalid(format!("bsp: the scenario has {} BSPs, so {i} is not one", lit.bsps.len())))?;
            let range = lit
                .bsp_parts
                .iter()
                .find(|(b, _)| *b == id)
                .map(|(_, r)| r.clone())
                .ok_or_else(|| err(code::FAILED, format!("bsp {i} did not read")))?;
            &lit.parts[range]
        }
    };
    let names: std::collections::HashMap<map::TagId, String> = map
        .tags()
        .iter()
        .map(|t| (t.id, t.name.clone().unwrap_or_else(|| format!("{:#010x}", t.id.0))))
        .collect();
    let none = String::from("(no shader)");
    let tris = parts.iter().flat_map(|part| {
        let name = names.get(&part.shader).unwrap_or(&none).as_str();
        part.tris.iter().filter_map(move |t| {
            let at = |i: u32| part.positions.get(i as usize).copied();
            Some((name, [at(t[0])?, at(t[1])?, at(t[2])?]))
        })
    });
    let s = reference_kit::survey::survey(tris, within, SURVEY_LIMIT);
    Ok(json!({
        "map": app.loaded_map(),
        "bsp": bsp,
        "bounds": s.bounds,
        "area": s.area,
        "materials": s.materials,
        "truncated": s.truncated,
        "failed": lit.failed,
    }))
}

pub(super) fn measure(app: &mut App, p: &P) -> Reply {
    let (_, loaded) = cards(p)?;
    let lc = card_of(&loaded, p)?;
    let source = match p.str("source")? {
        "measured" => Source::Measured,
        "estimated" => Source::Estimated,
        "authored" => return Err(invalid("source: an authored value lives in the card, not in measures.json")),
        other => return Err(invalid(format!("source: measured or estimated, not {other:?}"))),
    };
    let row = Row {
        key: p.str("key")?.to_owned(),
        value: p.get("value").cloned().ok_or_else(|| invalid("value is required"))?,
        unit: p.str("unit")?.to_owned(),
        source,
        method: p.str("method")?.to_owned(),
        capture: p.opt_str("capture")?.map(str::to_owned),
        region: p.get("region").cloned(),
        note: p.opt_str("note")?.map(str::to_owned),
    };
    let disc = disc_digest(app).ok_or_else(|| err(code::NO_DOCUMENT, "no source is open, so there is no disc to measure"))?;
    let here = local(app, Some(&disc), &lc.card.id)?;
    let rows = reference_kit::measure::put(&lc.card, here.rows.as_deref().unwrap_or(&[]), row.clone()).map_err(invalid)?;
    let dir = app.data_root().join("reference").join(&disc).join(&lc.card.id);
    let path = dir.join("measures.json");
    crate::api::docs::outside_git(&path)?;
    std::fs::create_dir_all(&dir).map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    std::fs::write(&path, reference_kit::measure::to_json(&rows))
        .map_err(|e| err(code::FAILED, format!("{}: {e}", path.display())))?;
    Ok(json!({
        "row": serde_json::to_value(&row).map_err(|e| err(code::FAILED, e.to_string()))?,
        "rows": rows.len(),
        "path": path.display().to_string(),
        "disc": disc,
    }))
}
