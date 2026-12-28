//! The shared tour project's authored fixtures. Only the RPCs write to the
//! isolated Studio's data directory. A failed asset does not prevent the
//! remaining assets from using the same open level and package.

use serde_json::{Value, json};
use sky_edit::{Backdrop, Clock, Clouds, Day, Kind, Layer, Op, Orb, Place};
use studio_proto::method as m;

const PACKAGE: &str = "canyon-night";
const CINEMATIC_TITLE: &str = "The canyon arrival";
const VEHICLE_BITMAP: &str = r"objects\vehicles\warthog\bitmaps\warthog";

/// Run after the level is open and the private package is the edit target.
/// The caller records the result of each RPC, including refusals.
pub(super) fn seed(mut call: impl FnMut(&'static str, Value) -> Option<Value>) {
    let _ = sky(&mut call);
    let _ = cinematic(&mut call);
    let _ = paint(&mut call);
    let _ = hud(&mut call);
    let _ = menu(&mut call);
}

fn sky(call: &mut impl FnMut(&'static str, Value) -> Option<Value>) -> Option<()> {
    call(m::LEVEL_SKY_START, json!({}))?;
    let fills = vec![
        Op::Day {
            day: Day {
                clock: Clock::Still { hour: 18.75 },
                ..Day::default()
            },
        },
        Op::Backdrop {
            backdrop: Backdrop::Plain([0.11, 0.18, 0.29].into()),
        },
        Op::PutLayer {
            layer: Layer {
                tint: [0.83, 0.88, 0.96].into(),
                ..Layer::new(
                    "moon",
                    Kind::Moon(Orb::new(
                        Place::At {
                            azimuth: 72.0.into(),
                            up: 28.0.into(),
                        },
                        3.4,
                    )),
                )
            },
            at: None,
        },
        Op::PutLayer {
            layer: Layer::new(
                "clouds",
                Kind::Clouds(Clouds {
                    cover: 0.23.into(),
                    height: 190.0.into(),
                    ..Clouds::default()
                }),
            ),
            at: None,
        },
    ];
    call(m::LEVEL_SKY_DO, json!({ "ops": fills }))?;
    Some(())
}

fn cinematic(call: &mut impl FnMut(&'static str, Value) -> Option<Value>) -> Option<()> {
    let made = call(
        m::CINE_NEW,
        json!({ "title": CINEMATIC_TITLE, "template": "two-shot" }),
    )?;
    let name = made["name"].as_str()?;
    let point = made["cinematic"]["points"].get(0)?;
    let position: [f64; 3] = serde_json::from_value(point["position"].clone()).ok()?;
    let orientation: [f64; 3] = serde_json::from_value(point["orientation"].clone()).ok()?;
    for (point_name, offset) in [("ridge", [5.0, -3.0, 3.0]), ("approach", [10.0, 2.0, -1.0])] {
        let shifted = std::array::from_fn::<_, 3, _>(|axis| position[axis] + offset[axis]);
        call(
            m::CINEMATIC_POINT_ADD,
            json!({
                "cinematic": name, "name": point_name, "position": shifted, "orientation": orientation
            }),
        )?;
    }
    call(m::CINE_SET, json!({ "name": name, "shot": 1, "ticks": 60 }))?;
    for (after, point) in [(1, "ridge"), (2, "approach")] {
        call(
            m::CINE_SET,
            json!({
                "name": name,
                "add_shot": { "after": after, "point": point, "ticks": 60 }
            }),
        )?;
    }
    call(
        m::CINEMATIC_TITLE_SET,
        json!({
            "cinematic": name, "name": "arrival_title", "text": "The canyon arrival", "tick": 12
        }),
    )?;
    // The title and chapter mark exercise the timeline without requiring
    // an actor, an audio take or any rendered game input.
    call(
        m::CINE_EDIT,
        json!({
            "cinematic": name,
            "changes": [{ "do": "add_mark", "from": 135, "text": "Approach" }]
        }),
    )?;
    call(m::CINE_SAVE, json!({ "name": name }))?;
    Some(())
}

fn paint(call: &mut impl FnMut(&'static str, Value) -> Option<Value>) -> Option<()> {
    let bitmaps = call(
        m::BITMAP_LIST,
        json!({ "name": r"objects\vehicles\warthog" }),
    )?;
    let tag = format!(
        "bitm:{}",
        paint_bitmap(bitmaps.as_array()?).unwrap_or(VEHICLE_BITMAP)
    );
    let picture = call(m::PIXELS_IMPORT, json!({ "tag": tag, "package": PACKAGE }))?;
    let width = picture["width"].as_u64()? as f64;
    let height = picture["height"].as_u64()? as f64;
    let size = (width.min(height) * 0.065).max(1.0);
    for (name, colour, y) in [
        ("Panel stripe", "#b46533", 0.36),
        ("Edge stripe", "#ddd2b1", 0.48),
    ] {
        call(m::PIXELS_STROKE, json!({ "op": "layer.add", "name": name }))?;
        call(
            m::PIXELS_STROKE,
            json!({
                "op": "brush", "color": colour, "size": size, "hardness": 0.8,
                "points": [[width * 0.25, height * y], [width * 0.75, height * y]]
            }),
        )?;
    }
    call(m::PIXELS_SAVE, json!({ "package": PACKAGE }))?;
    Some(())
}

fn paint_bitmap(bitmaps: &[Value]) -> Option<&str> {
    let names = bitmaps.iter().filter_map(|row| row["name"].as_str());
    names
        .clone()
        .find(|name| name.eq_ignore_ascii_case(VEHICLE_BITMAP))
        .or_else(|| {
            names
                .filter(|name| {
                    let leaf = name
                        .rsplit('\\')
                        .next()
                        .unwrap_or(name)
                        .to_ascii_lowercase();
                    !["bump", "normal", "mask", "detail", "damage"]
                        .into_iter()
                        .any(|part| leaf.contains(part))
                })
                .min()
        })
}

fn hud(call: &mut impl FnMut(&'static str, Value) -> Option<Value>) -> Option<()> {
    let list = call(m::HUD_LIST, json!({}))?;
    let names = list["huds"]
        .as_array()?
        .iter()
        .filter_map(|hud| hud["name"].as_str());
    let name = names
        .clone()
        .find(|name| name.to_ascii_lowercase().contains("masterchief"))
        .or_else(|| list["current"].as_str())
        .or_else(|| names.min())?;
    let hud = call(m::HUD_READ, json!({ "hud": name }))?;
    let widget = hud["widgets"].as_array()?.iter().find(|widget| {
        widget["widget"].is_string()
            && widget["fields"]["x0"].is_i64()
            && widget["fields"]["y0"].is_i64()
    })?;
    let x = widget["fields"]["x0"].as_i64()?;
    let y = widget["fields"]["y0"].as_i64()?;
    let moved_x = if x <= i64::from(i16::MAX) - 6 {
        x + 6
    } else {
        x - 6
    };
    call(
        m::HUD_MOVE,
        json!({
            "hud": name, "widget": widget["widget"], "x": moved_x, "y": y, "mode": "full"
        }),
    )?;
    Some(())
}

fn menu(call: &mut impl FnMut(&'static str, Value) -> Option<Value>) -> Option<()> {
    let catalogue = call(m::MENUS_LIST, json!({"place":"main-menu"}))?;
    let screens = catalogue["places"]
        .as_array()?
        .iter()
        .flat_map(|place| place["screens"].as_array().into_iter().flatten())
        .filter_map(|row| row["screen"].as_str())
        .filter(|screen| screen.starts_with("menu:"));
    // The stock menu's text becomes a package string patch. A native kit
    // screen's Save would instead go to the repository.
    for screen in screens {
        let Some(texts) = call(m::MENUS_TEXTS, json!({"screen":screen})) else {
            continue;
        };
        let Some(row) = texts["texts"].as_array().into_iter().flatten().find(|row| {
            row["piece"].is_string()
                && row["words"]["en"]
                    .as_str()
                    .is_some_and(|text| !text.trim().is_empty())
        }) else {
            continue;
        };
        call(
            m::MENUS_TYPE,
            json!({
                "screen":screen,"piece":row["piece"],"language":"en","words":"Canyon relay"
            }),
        )?;
        call(
            m::STRINGS_DRAFT_SAVE,
            json!({
                "package":PACKAGE,"map": row["map"],"id":row["id"],"language":"en"
            }),
        )?;
        return Some(());
    }
    // A source without main-menu strings can still show the local edit
    // until the workspace closes its native menu tab.
    call(
        m::MENUS_SET,
        json!({ "screen": "ours:kit.example", "view": "design" }),
    )?;
    call(
        m::UI_SET_TEXT,
        json!({ "id": "title", "text": "Canyon relay" }),
    )?;
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tour_example_plain_sky_writes_a_moon_and_no_picture_file() {
        let mut calls = Vec::new();
        assert_eq!(
            sky(&mut |method, params| {
                calls.push((method, params));
                Some(Value::Null)
            }),
            Some(())
        );
        assert_eq!(calls[0], (m::LEVEL_SKY_START, json!({})));
        let ops: Vec<Op> = serde_json::from_value(calls[1].1["ops"].clone()).unwrap();
        assert!(ops.iter().any(|op| matches!(
            op,
            Op::PutLayer {
                layer: Layer {
                    kind: Kind::Moon(Orb { art: None, .. }),
                    ..
                },
                ..
            }
        )));
        assert_eq!(calls.len(), 2);
    }

    #[test]
    fn tour_example_bitmap_prefers_the_vehicle_colour_map() {
        let rows = [
            json!({ "name": r"objects\vehicles\warthog\bitmaps\warthog_bump" }),
            json!({ "name": VEHICLE_BITMAP }),
        ];
        assert_eq!(paint_bitmap(&rows), Some(VEHICLE_BITMAP));
        assert_eq!(paint_bitmap(&rows[..1]), None);
    }
}
