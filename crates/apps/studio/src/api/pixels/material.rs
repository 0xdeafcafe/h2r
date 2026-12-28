//! `pixels.material`: the material the picture in front is in, which of its
//! pictures is painted, and how it glows (`app::picture_material`). The
//! Picture page has the same in Paint on, How it glows and Under it.
//! docs/apps/studio/agent-api/agent-api-workspace.md, "Pixels".

use serde_json::{Value, json};
use shader_edit::instance::{GlowEdit, Swing};
use studio_proto::method as m;

use super::{bad, color_of, no_doc, open};
use crate::App;
use crate::api::{MethodDef, P, Reply, RpcError, def};
use crate::app::picture_material::{Material, PaintOn};
use crate::app::pixels::tag_text;

pub(super) const MATERIAL: MethodDef = def(
    m::PIXELS_MATERIAL,
    "The material the picture in front is in, on what the page shows it on. `pictures` are the ones it is made of, by what each is to it (Colour, Glow, Bumps, Shine, Detail): `on` is what `paint` calls it, null for one that is not painted from here, and `layers` how many of yours are on it. `paint` has another of them in front, in the same tab: `tag` is that one, and pixels.stroke and the others work on it from then. A glow picture is only grey, how much it glows and where; `glow` has the colours it is seen in, from its start to its end, and null says it glows in the picture's own. `dark` and `bright` set the two it swings between, `bright` alone a glow that stands still; `swing` is still, gently (slower at the ends), evenly or jumps (there, then at once at the start again), and own is a curve of its own, which stays until another is chosen; `seconds` is how long it takes there and back. A glow the object moves has `by`, what of it does, and no time. `put` gives the material another picture in one of its places, or none. Each change is a step of the material's, for doc.undo; every thing with the material has it. See it with bitmap.preview, mode game",
    r##"{"tag?":"string (bitm:<path>; opened when it is not the document)","paint?":"colour|glow|bumps","dark?":"[r,g,b] or #rrggbb","bright?":"[r,g,b] or #rrggbb","swing?":"still|gently|evenly|jumps","seconds?":"number","put?":"{slot: integer (of pictures), bitmap: string|null}"}"##,
    r##"{"tag":"string","material":"string (shad:<path>)","paint":"colour|glow|bumps|null","pictures":"[{is,on:colour|glow|bumps|null,slot,bitmap:string|null,layers}]","glow":"{colours:[#rrggbb],dark,bright,swing:still|gently|evenly|jumps|own,seconds:number|null,by:string|null}|null"}"##,
    r#"{"tag":"bitm:levels\\test\\bitmaps\\floor","paint":"glow","swing":"gently","seconds":8}"#,
);

fn swing_of(id: &str) -> Result<Swing, RpcError> {
    let named = Swing::ALL.into_iter().find(|s| json!(s) == json!(id));
    named.ok_or_else(|| bad(format!("swing {id:?}: still, gently, evenly or jumps")))
}

/// The colour in `k`, `0xrrggbb`.
fn colour(p: &P, k: &str) -> Result<Option<u32>, RpcError> {
    let Some(v) = p.get(k).filter(|v| !v.is_null()) else { return Ok(None) };
    let [r, g, b, _] = color_of(v)?;
    Ok(Some(u32::from_be_bytes([0, r, g, b])))
}

/// Which of the glow's colours is its darkest and which its brightest.
pub(super) fn ends(made: &Material) -> Option<[usize; 2]> {
    let glow = made.glow.as_ref()?;
    let last = glow.colours.len().checked_sub(1)?;
    Some(if glow.dark_first() { [0, last] } else { [last, 0] })
}

pub(super) fn material(app: &mut App, p: &P) -> Reply {
    open(app, p)?;
    app.pixels_doc().map_err(no_doc)?;
    let paint = match p.opt_str("paint")? {
        Some(id) => Some(PaintOn::parse(id).ok_or_else(|| bad(format!("paint {id:?}: colour, glow or bumps")))?),
        None => None,
    };
    let swing = p.opt_str("swing")?.map(swing_of).transpose()?;
    let (dark, bright, seconds) = (colour(p, "dark")?, colour(p, "bright")?, p.opt_f32("seconds")?);
    if let Some(put) = p.get("put") {
        put_under(app, put)?;
    }
    if let Some(swing) = swing {
        app.picture_glow(&GlowEdit::Swing(swing), None).map_err(bad)?;
    }
    for (rgb, end) in [(dark, 0), (bright, 1)] {
        let Some(rgb) = rgb else { continue };
        let made = app.picture_material_now().map_err(bad)?;
        let ends = ends(&made).ok_or_else(|| bad("this material has no colour of its own for a glow"))?;
        if end == 0 && ends[0] == ends[1] {
            return Err(bad("its glow stands still in one colour, `bright`: give it a `swing` first"));
        }
        app.picture_glow(&GlowEdit::Colour { n: ends[end], rgb }, None).map_err(bad)?;
    }
    if let Some(seconds) = seconds {
        app.picture_glow(&GlowEdit::Seconds(seconds), None).map_err(bad)?;
    }
    if let Some(on) = paint {
        app.picture_paint_on(on).map_err(bad)?;
    }
    let made = app.picture_material_now().map_err(bad)?;
    Ok(said(app, &made))
}

fn put_under(app: &mut App, put: &Value) -> Result<(), RpcError> {
    let want = || bad("put: {slot, bitmap}, a slot of `pictures` and bitm:<path>, or null for none");
    let slot = put["slot"].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(want)?;
    let path = match put.get("bitmap") {
        Some(Value::Null) => None,
        Some(Value::String(s)) => Some(tag_text(s)),
        _ => return Err(want()),
    };
    let made = app.picture_material_now().map_err(bad)?;
    if !made.pictures.iter().any(|u| u.slot == slot) {
        return Err(bad(format!("{} has no picture {slot}", made.path)));
    }
    let path = path.as_deref().map(|p| p.strip_prefix("bitm:").ok_or_else(want)).transpose()?;
    app.picture_put_under(slot, path).map_err(bad)
}

fn said(app: &App, made: &Material) -> Value {
    let hex = |c: u32| format!("#{:06x}", c & 0x00ff_ffff);
    let pictures: Vec<Value> = made
        .pictures
        .iter()
        .map(|u| {
            let tag = u.path.as_deref().map(tag_text);
            let layers = tag.as_deref().map_or(0, |t| app.picture_layers(t, u.image));
            json!({"is": u.words, "on": u.on.map(PaintOn::id), "slot": u.slot, "bitmap": tag, "layers": layers})
        })
        .collect();
    let glow = made.glow.as_ref().zip(ends(made)).map(|(g, [dark, bright])| {
        json!({
            "colours": g.colours.iter().map(|c| hex(*c)).collect::<Vec<_>>(),
            "dark": hex(g.colours[dark]),
            "bright": hex(g.colours[bright]),
            "swing": g.swing,
            "seconds": g.seconds,
            "by": g.by,
        })
    });
    json!({
        "tag": app.pixels.tag,
        "material": format!("shad:{}", made.path),
        "paint": made.on.map(PaintOn::id),
        "pictures": pictures,
        "glow": glow,
    })
}
