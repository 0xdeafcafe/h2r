//! Crop contact-sheet parts and their equivalent Studio windows in points.

use std::{fs, path::Path};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use super::Rect;

type Bounds = [u32; 4];

pub(super) fn window(windows: &[Value], anchor: &str, size: [u32; 2]) -> Result<Bounds> {
    let name = |window: &Value| window["name"].as_str().unwrap_or_default().to_owned();
    let exact = windows
        .iter()
        .find(|window| name(window).eq_ignore_ascii_case(anchor));
    let found = if let Some(exact) = exact {
        exact
    } else {
        let anchor = anchor.to_lowercase();
        let mut matches = windows
            .iter()
            .filter(|w| name(w).to_lowercase().contains(&anchor));
        let found = matches
            .next()
            .with_context(|| format!("No Studio window matches {anchor:?}"))?;
        ensure!(
            matches.next().is_none(),
            "More than one Studio window matches {anchor:?}"
        );
        found
    };
    let [l, t, r, b]: Rect = serde_json::from_value(found["rect"].clone())?;
    let rect = [
        l.floor().clamp(0.0, f64::from(size[0])) as u32,
        t.floor().clamp(0.0, f64::from(size[1])) as u32,
        r.ceil().clamp(0.0, f64::from(size[0])) as u32,
        b.ceil().clamp(0.0, f64::from(size[1])) as u32,
    ];
    ensure!(
        rect[0] < rect[2] && rect[1] < rect[3],
        "Studio window {anchor:?} is outside the viewport"
    );
    Ok(rect)
}

fn clip_item(item: &mut Value, crop: Rect) -> bool {
    let Ok([l, t, r, b]) = serde_json::from_value::<Rect>(item["rect"].clone()) else {
        return false;
    };
    let [x, y, right, bottom] = crop;
    let clip = [
        l.max(x) - x,
        t.max(y) - y,
        r.min(right) - x,
        b.min(bottom) - y,
    ];
    if clip[0] >= clip[2] || clip[1] >= clip[3] {
        return false;
    }
    item["rect"] = json!(clip);
    true
}

pub(super) fn scope(paint: &mut Value, bounds: Bounds) -> [u32; 2] {
    let [l, t, r, b] = bounds;
    let size = [r - l, b - t];
    let crop = bounds.map(f64::from);
    for key in ["text", "boxes", "structures"] {
        if let Some(items) = paint[key].as_array_mut() {
            items.retain_mut(|item| clip_item(item, crop));
        }
    }
    let has_role = |role: &str| {
        ["text", "boxes"].iter().any(|key| {
            paint[*key]
                .as_array()
                .is_some_and(|items| items.iter().any(|item| item["role"] == role))
        })
    };
    let (shows_tabs, shows_menu, shows_status, shows_title) = (
        has_role("tab"),
        has_role("menu"),
        has_role("status"),
        has_role("title"),
    );
    if let Some(state) = paint["state"].as_object_mut() {
        if !shows_tabs {
            state.insert("tabs".into(), json!([]));
        }
        if !shows_menu {
            state.insert("menu".into(), Value::Null);
            state.insert("options".into(), Value::Null);
        }
        if !shows_status {
            state.insert("game".into(), Value::Null);
        }
        if !shows_title {
            state.insert("lights".into(), json!(false));
        }
        if let Some(panes) = state.get_mut("panes").and_then(Value::as_array_mut) {
            panes.retain_mut(|pane| clip_item(pane, crop));
            let focused = state.get("focused_pane").and_then(Value::as_str);
            if let Some(focused) = focused
                && !state["panes"]
                    .as_array()
                    .is_some_and(|panes| panes.iter().any(|p| p["id"] == focused))
            {
                state.insert("focused_pane".into(), Value::Null);
            }
        }
        // A document selection behind the cropped popup is not in this specimen.
        state.insert("selection".into(), Value::Null);
    }
    paint["size"] = json!(size);
    size
}

pub(super) fn keep_picture(
    source: &Path,
    destination: &Path,
    bounds: Option<Bounds>,
    canvas: [u32; 2],
) -> Result<()> {
    let mut image = image::open(source)?.to_rgba8();
    if let Some([l, t, r, b]) = bounds {
        image =
            image::imageops::crop_imm(&image, 2 * l, 2 * t, 2 * (r - l), 2 * (b - t)).to_image();
    }
    let mut padded = image::RgbaImage::new(2 * canvas[0], 2 * canvas[1]);
    image::imageops::replace(&mut padded, &image, 0, 0);
    if let Some(folder) = destination.parent() {
        fs::create_dir_all(folder)?;
    }
    padded
        .save(destination)
        .with_context(|| format!("writing {}", destination.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_match_crop_keeps_the_front_popup_and_translates_visible_paint() {
        let windows = [json!({"name":"New level##dialog", "rect":[20.0,30.0,140.0,160.0]})];
        let region = window(&windows, "New level", [1440, 900]).unwrap();
        let mut frame = json!({
            "text":[{"role":"heading","rect":[35,40,130,50]},{"role":"menu","rect":[0,0,15,12]}],
            "boxes":[], "structures":[],
            "state":{"tabs":[{"title":"Home"}],"panes":[],"menu":"File","popups":["New level##dialog"]}
        });
        assert_eq!(scope(&mut frame, region), [120, 130]);
        assert_eq!(frame["text"][0]["rect"], json!([15.0, 10.0, 110.0, 20.0]));
        assert_eq!(frame["text"].as_array().unwrap().len(), 1);
        assert!(frame["state"]["tabs"].as_array().unwrap().is_empty());
        assert_eq!(frame["state"]["popups"], json!(["New level##dialog"]));
    }
}
