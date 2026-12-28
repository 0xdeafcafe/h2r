//! `pixels.import`, `pixels.stroke`, `pixels.layer`, `pixels.mips`,
//! `pixels.save`, `pixels.rename`, `pixels.keep`, `pixels.view` and
//! `pixels.stripe`
//! ([`super::Provider`], registered in [`super::seams`]): the Pixels bench's
//! document over `app::pixels` and `workspace::pixels`, the same calls the
//! bench's pointer makes. `bitmap.preview` draws the document on an object
//! that uses it, or on a shape (`app::bitmap_preview`), the bench's 3D
//! preview. docs/apps/studio/agent-api/agent-api.md,
//! "Pixels", docs/apps/studio/pixels.md.

mod material;
mod seen;
mod stripe;

use std::path::Path;

use ::workspace::picture_output::{format_name, format_named};
use ::workspace::stored_picture::Stored;
use bitmap_edit::unwrap::Look;
use bitmap_edit::{BlendMode, Change, LayerId, MaskStart, Place};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::app::in_hands::seen::Way;
use super::structure::opt_bool;
use super::{MethodDef, P, Provider, Reply, RpcError, def, err};
use crate::App;
use crate::app::bitmap_preview::{Mode, Shape, Subject, User, is_across, role_json};
use crate::app::model_view::{Orbit, Preset};
use crate::app::pixels::{Pen, Sides, View, tag_text};
use crate::app::{Action, Doc, tag_api};

/// Most texels a `level` read returns.
const MAX_TEXELS: usize = 16_384;

/// The provider.
#[derive(Default)]
pub struct Pixels;

const IMPORT: MethodDef = def(
    m::PIXELS_IMPORT,
    "Open a bitmap tag in the Pixels bench, or put a PNG into it. Without `file` the bitmap opens as the package's saved layers, else as image 0 of the open map's copy; with `file` (a PNG, or anything the PNG reader takes) it becomes the image at its own size (the paint layers are resampled to it), or with `layer` a new paint layer of that name, resampled to the document. Answers the document's shape; `live` says whether strokes reach the paired game (the tag is in the open map at the document's size). `copy` 1 and up opens a smaller copy, which the game draws from farther away: `copies` says how many there are, itself the first. A copy is a document of its own: its layer 0 is made from the full size and is not painted, a stroke without a layer goes into one over it, and a `file` goes on a `layer`. The paired game shows its paint and the open map does not (`live` is false). A save of the picture saves its copies. `copies_kept` says how many of them, from the first, the game has pixels of: a compressed picture has none under one block of 4 by 4 pixels, and those are refused here and for a stroke. `note` says so where the package has paint on one: the paint stays there and is never seen, until the picture is kept whole",
    r#"{"tag":"string (bitm:<path> or the path)","copy?":"integer (0, the full size)","file?":"string (a PNG)","layer?":"string (a new paint layer's name)","package?":"string (where saved layers are read from)"}"#,
    r#"{"tag":"string","copy":"integer","copies":"integer","copies_kept":"integer","note":"string|null","width":"integer","height":"integer","format":"string","layer":"integer","layers":"[{index,name,visible}]","live":"boolean","history":"{undo,redo}"}"#,
    r#"{"tag":"bitm:ui\\test\\pixels","file":"$OUT/pixels.png"}"#,
);
const STROKE: MethodDef = def(
    m::PIXELS_STROKE,
    "One edit of the document, one undo step. `op` brush or erase: a stroke through `points` ([x, y] in pixels, a pixel's centre at x + 0.5) with `size` (diameter), `hardness` (0 to 1) and `color` ([r,g,b,a] or \"#rrggbb[aa]\"); fill: flood `color` from `at` within `tolerance` (0 to 255); pick: the composite's texel at `at`, which becomes the brush colour; undo, redo; layer.add {name?}, layer.remove, layer.show, layer.hide (of `layer`). Strokes go to `layer` (the active one by default; 0 is the image). Answers the pixels changed, the history, whether the paired game takes the change on its next frame (`live`), and `read` ([[x, y], ...]) as the composite's texels. With `press` true a brush stroke sinks into the bumps of the material the picture is in too, by how much it covers, on a layer of theirs called Pressed in, and undoing the stroke takes that off again; refused where the material has no bumps of its own beside this picture, or they repeat another number of times. With `piece` true a brush or erase stroke stays inside the piece of the wrap its first point is in, on what the preview shows the picture on (`pixels.seen` picks another); refused where the point is beside every piece. `copy` picks a smaller copy as in pixels.import, and one past `copies_kept` is refused; `tag` without it is the full size",
    r#"{"op":"brush|erase|fill|pick|undo|redo|layer.add|layer.remove|layer.show|layer.hide","tag?":"string (opened if it is not the document)","copy?":"integer","layer?":"integer","points?":"[[x,y]]","at?":"[x,y]","color?":"[r,g,b,a]|string","size?":"number","hardness?":"number","tolerance?":"integer","press?":"boolean","piece?":"boolean","name?":"string","read?":"[[x,y]]"}"#,
    r#"{"tag":"string","copy":"integer","copies":"integer","copies_kept":"integer","note":"string|null","op":"string","changed":"integer","layer":"integer","layers":"integer","history":"{undo,redo}","live":"boolean","status":"string","color?":"[r,g,b,a]","texels?":"[{x,y,rgba}]"}"#,
    r##"{"tag":"bitm:ui\\test\\pixels","op":"brush","points":[[1.5,1.5],[4.5,1.5]],"color":"#ff0000","size":1,"hardness":1,"read":[[1,1]]}"##,
);
const LAYER: MethodDef = def(
    m::PIXELS_LAYER,
    "Change how a layer of the document sits in the picture, or read them all. `op` read (the default) changes nothing; set: any of `name`, `opacity` (0 to 1), `mix` (normal, multiply, screen, overlay and the rest `mixes` lists), `lock` (its clear pixels stay clear), `alpha` (its paint goes into the picture's own alpha, by how light it is, not into its colours) and `relief` (on a picture of bumps, where a new layer has it: white stands out and black sinks in; off, its pixels are directions), one undo step each; move: to place `to` in the stack (1 is just over the image); duplicate; join: into the layer under it; mask: hide nothing yet (`hide` true: hide it all); unmask; clear: all its pixels. `layer` is the active one by default, 0 is the image, which is not moved or joined. `apart` true or false says whether the picture's alpha is a channel of its own (shine, team colour) or how clear it is. `image` picks another image of the bitmap with `tag`, and `copy` a smaller copy, whose layer 0 is made from the full size. Edits are steps of the bitmap's undo list and reach the paired game as strokes do",
    r#"{"op?":"read|set|move|duplicate|join|mask|unmask|clear","tag?":"string (opened if it is not the document)","image?":"integer (with tag)","copy?":"integer","layer?":"integer","name?":"string","opacity?":"number","mix?":"string","lock?":"boolean","alpha?":"boolean","relief?":"boolean","to?":"integer","hide?":"boolean","apart?":"boolean"}"#,
    r#"{"tag":"string","image":"integer","copy":"integer","copies":"integer","layer":"integer","apart":"boolean","bumps":"boolean","layers":"[{index,name,visible,opacity,mix,lock,alpha,relief,mask}]","mixes":"[string]","history":"{undo,redo}","live":"boolean"}"#,
    r#"{"tag":"bitm:ui\\test\\pixels","op":"set","layer":0,"name":"Picture"}"#,
);
const MIPS: MethodDef = def(
    m::PIXELS_MIPS,
    "Regenerate the mip chain of the composite (each level the mean of the 2 x 2 above it, down to 1 x 1) and answer it; with `size` or `format` the document is resized (every layer resampled, and what is painted from then on as fine; a size the game takes no picture of is refused) or given the format first, one undo step each, and the patch reloads the map instead of reaching the game: until then the open map shows it at the size it had. `level` also answers that level's texels as hex RGBA (at most 16,384)",
    r#"{"size?":"[w, h]","format?":"argb8888|dxt1|dxt3|dxt5|a8|y8","level?":"integer"}"#,
    r#"{"width":"integer","height":"integer","format":"string","effect":"live|reload","levels":"[{level,width,height,first}]","rgba?":"string"}"#,
    r#"{"size":[4,4],"format":"dxt1","level":1}"#,
);
const SAVE: MethodDef = def(
    m::PIXELS_SAVE,
    "Save the document into a local package: the flattened PNG as `sources/<name>.png` (`<name>` is the last part of the tag, with `-2` and on after it where another picture of the package has that), the layers beside it (`<name>.pixels.json` and a PNG per layer, which pixels.import reads back), and one `raw` patch for the tag (`image` 0, `source` the PNG) in `maps` (the edit strip's scope by default), updating the patch of the same tag and maps. Its smaller copies that have paint are saved with it (`<name>.copy<n>.png`), whichever is in front. `effect` is live when nothing but texels changed, else reload",
    r#"{"package?":"string (the write target by default)","maps?":"all|multiplayer|campaign|[map]"}"#,
    r#"{"package":"string","patch":"string|null (null when the package adds the bitmap itself: its own PNG is written)","tag":"string","source":"string","files":"[string]","effect":"live|reload","sha":"string (the FNV-1a hash of the PNG of what is in front)"}"#,
    r#"{"package":"mine"}"#,
);

const RENAME: MethodDef = def(
    m::PIXELS_RENAME,
    "Give a picture that a package adds itself another name: its item's tag, its PNG and its layers, and every place its package names it. `name` is the last part of the path, or the whole path. What is painted and not saved stays so. Without `tag`, the picture in front. Refused for a picture of the game, and for a name its package has already",
    r#"{"name":"string","tag?":"string (bitm:<path>; the picture in front)"}"#,
    r#"{"tag":"string","source":"string","said":"string"}"#,
    r#"{"name":"moss_wet"}"#,
);
const KEEP: MethodDef = def(
    m::PIXELS_KEEP,
    "How a picture that a package adds itself is kept in the game, or keep it another way. With none of `format`, `copies` and `usual` it is only read. `format` auto is the smallest that holds what the picture has; `copies` says whether it has smaller copies, which the game draws from far away; `usual` true goes back to the usual way: compressed with its copies, bumps as p8bump (one byte a pixel into the game's list of 256 directions), and whole at one size for the interface's and for a side that is no power of two. `p8bump` is for bumps alone; argb8888 keeps their directions whole, at four times the space, and so does a build with no disc, as `format` then says. Written at once beside the picture (`<stem>.stored.toml`). Answers what that comes to: the format, the smaller copies and the bytes it takes of a level. Without `tag`, the picture in front",
    r#"{"tag?":"string (bitm:<path>; the picture in front)","format?":"auto|dxt1|dxt3|dxt5|argb8888|xrgb8888|rgb565|argb1555|argb4444|a8|y8|ay8|a8y8|p8bump","copies?":"boolean","usual?":"boolean"}"#,
    r#"{"tag":"string","asked":"string (auto, or a format)","format":"string","copies":"integer","bytes":"integer","usual":"boolean"}"#,
    r#"{"format":"dxt5","copies":true}"#,
);
const VIEW: MethodDef = def(
    m::PIXELS_VIEW,
    "What the Picture page shows of the picture in front, or show something else: for a capture with `shell.capture`, which has it from the next frame. With no params it is only read. `view` paint is the picture to paint on, wrap has how what wears it lies on it over the picture, and make has pictures made. `sides`, of paint and of wrap each on its own, is flat (the picture alone), both (what wears it beside it) or model (that alone); paint starts flat and wrap with both. `look` is what the faces in Wrap show: own (the picture), checker (squares) or stretch (how far each pulls it); nothing can be painted with the last two. `subject` picks what wears it, as in bitmap.preview, whose camera this is too: `side` looks at one side of it and shows all of it again, then `yaw` and `pitch` (radians) and `zoom` (times the framing distance, 0.05 to 5) turn it. `way` has the object that wears it as it is seen in one of the ways of pixels.seen, and `player` says who holds it there; `way` is null on a shape or a surface of the level. `tag` opens the page on a bitmap of the open map. `in_front` says whether the page was drawn in the last frame with a picture on it; `side` is null for a camera that was turned",
    r#"{"tag?":"string (bitm:<path> or the path)","view?":"paint|wrap|make","sides?":"flat|both|model","look?":"own|checker|stretch","subject?":"auto|first|sphere|cube|plane|<user tag>","way?":"hands|held|ground|far","player?":"integer","side?":"three_quarter|front|back|left|right|top","yaw?":"number","pitch?":"number","zoom?":"number"}"#,
    r#"{"tag":"string","image":"integer","copy":"integer","view":"paint|wrap|make","sides":"flat|both|model","look":"own|checker|stretch","subject":"{kind:shape,shape}|{kind:user,tag}","way":"hands|held|ground|far|null","side":"string|null","yaw":"number","pitch":"number","zoom":"number","in_front":"boolean"}"#,
    r#"{"view":"wrap","look":"checker","side":"left"}"#,
);
const PREVIEW: MethodDef = def(
    m::BITMAP_PREVIEW,
    "The Pixels bench's 3D preview: the document (edits included, alpha ignored) wrapped on an object of the shown map that draws the bitmap, or on a shape. `users` are the objects whose render model has a material whose shader names the bitmap (bitmap, shader, render model, object), objects first, then render models no object draws, then the level's surfaces (`surface`, the BSP's tag with the shader's path behind a `#`); the first 64 of `users_total`. `subject` picks what is drawn: a user's tag, `sphere`, `cube` or `plane`, `first` (the first user, else the plane) or `auto` (the default: the user the bitmap was opened from, else the bench's last pick for it, else the first); `why` says how an unpicked subject was chosen. `way` has the object as it is seen in one of the ways of pixels.seen (your hands, someone else's, on the ground, from far), and `player` says who holds it there. `from` (tags as `group:path`, nearest first) stands in for the frame chain the bitmap was opened along: the object, its render model or one of its shaders picks that user. The pick and the mode are the bench's too. `mode` `mapping` (the default) draws the draft's colour on every face of a material that names it, lit from the eye; `shaded` puts it in the slot it fills (`slot`: base, detail, bump or other, from the bitmap's usage and name), bump maps as tangent-space normals, under a key light; `game` is the game's own renderer on the open level's objects, with what is painted on them, saved or not: their glow, shine and bumps, in the light of view.object_light, `seconds` on the clock of what moves by itself in them (`swing` is how long that takes to come round), in its place the picture of the bench's mode and `rendered.why` when it cannot draw that. `look` `checker` draws squares in the bitmap's place and `stretch` colours each face by how wide the bitmap's pixels are on it (red wider than usual, blue narrower), both unlit; `lies` says it in numbers: the faces that show it, the pieces they hang together in, and the widest and narrowest its pixels are against the usual 1, and in `shared` what of it is worn in more places than one (`faces`; `all` of them; `most` places of one dot; `sides` when they are the two sides of a mirrored thing), null on ground it repeats over; with `at`, a pixel of it, `at` there has every place that is worn (nine at most). `rendered` says whether the game's renderer draws it, `limits` what the picture leaves out. `yaw`, `pitch` (radians) and `zoom` (times the framing distance) turn the camera; `out` writes the picture as a PNG (outside Git). `mapping` and `shaded` are drawn on the CPU, so they need no GPU; faces of other materials keep their own base maps. `painted` counts the triangles of the materials that name the bitmap, `covered` the pixels the subject covers. With no map open there are no users and the shapes draw",
    r#"{"tag?":"string (bitm:<path>; opened in Pixels when it is not the document)","subject?":"auto|first|sphere|cube|plane|<user tag>","way?":"hands|held|ground|far","player?":"integer","mode?":"mapping|shaded|game","seconds?":"number (default 0)","look?":"own|checker|stretch","both?":"boolean (bumps kept both ways, on two balls)","at?":"[x, y] (a pixel)","from?":"string|[string] (group:path, nearest first)","yaw?":"number","pitch?":"number","zoom?":"number","size?":"[w, h] (16 to 2048, default [480, 360])","out?":"string (a PNG path outside Git)"}"#,
    r#"{"tag":"string","subject":"{kind:shape,shape}|{kind:user,tag}","why":"string|null","way":"hands|held|ground|far|null","from":"[string]","mode":"mapping|shaded|game","look":"own|checker|stretch","both":"across|down|null","lies":"{faces,pieces,widest,narrowest,shared:{faces,all,most,sides,words}|null,at?:[{face,at}]}|{why}|null","renderer":"cpu-mapping|cpu-shaded|game","slot":"{role:base|detail|bump|other,usage:string|null,applied,how}","rendered":"{available,why:string|null}","light":"string|null","seconds":"number|null","swing":"number|null","limits":"[string]","users":"[{tag,group,name,model,materials,shaders,surface}]","users_total":"integer","shapes":"[string]","width":"integer","height":"integer","triangles":"integer","painted":"integer","covered":"integer","notes":"[string]","file?":"string","sha":"string (the picture's FNV-1a hash)"}"#,
    r#"{"subject":"cube","mode":"shaded","yaw":0.6,"out":"$OUT/preview.png"}"#,
);

const LEVELS: MethodDef = def(
    m::PIXELS_LEVELS,
    "Which levels what is painted on the picture in front changes: with `everywhere` false the open one alone, which then has a copy of its own, and with true every level that has the picture. It holds for the saves after it, and what the package that takes the edits has of the picture already moves with it at once, the small picture from far that was painted too (`paint_far` of pixels.seen) as well. With no `everywhere` it is only read. `level` is the open level, `levels` how many have the picture (null while the maps are being read). `maps` of pixels.save says it for one save. Refused for a picture that a package adds, which has no `everywhere`, and while no level is open",
    r#"{"tag?":"string (bitm:<path>; opened when it is not the document)","everywhere?":"boolean"}"#,
    r#"{"tag":"string","everywhere":"boolean|null","level":"string|null","levels":"integer|null"}"#,
    r#"{}"#,
);

fn levels(app: &mut App, p: &P) -> Reply {
    open(app, p)?;
    app.pixels_doc().map_err(no_doc)?;
    let tag = app.pixels.tag.clone().unwrap_or_default();
    if p.has("everywhere") {
        app.picture_change_in(&tag, p.bool("everywhere")?).map_err(bad)?;
    }
    let is = app.picture_changes(&tag);
    Ok(json!({
        "tag": tag,
        "everywhere": is.as_ref().map(|c| c.everywhere),
        "level": is.as_ref().and_then(|c| c.level.clone()),
        "levels": is.and_then(|c| c.levels),
    }))
}

impl Provider for Pixels {
    fn methods(&self) -> Vec<MethodDef> {
        vec![IMPORT, STROKE, LAYER, MIPS, SAVE, RENAME, KEEP, VIEW, stripe::STRIPE, seen::SEEN, LEVELS, material::MATERIAL, PREVIEW]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::PIXELS_IMPORT => import(app, &p),
            m::PIXELS_STROKE => stroke(app, &p),
            m::PIXELS_LAYER => layer(app, &p),
            m::PIXELS_MIPS => mips(app, &p),
            m::PIXELS_SAVE => save(app, &p),
            m::PIXELS_RENAME => rename(app, &p),
            m::PIXELS_KEEP => keep(app, &p),
            m::PIXELS_VIEW => view(app, &p),
            m::PIXELS_STRIPE => stripe::stripe(app, &p),
            m::PIXELS_SEEN => seen::seen(app, &p),
            m::PIXELS_LEVELS => levels(app, &p),
            m::PIXELS_MATERIAL => material::material(app, &p),
            m::BITMAP_PREVIEW => preview(app, &p),
            _ => return None,
        })
    }
}

fn bad(e: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, e)
}

fn no_doc(e: String) -> RpcError {
    err(code::NO_DOCUMENT, e)
}

/// `[r, g, b, a?]` or `"#rrggbb[aa]"`.
fn color_of(v: &Value) -> Result<[u8; 4], RpcError> {
    let want = || bad("color: [r, g, b, a?] of 0 to 255, or \"#rrggbb[aa]\"");
    if let Some(s) = v.as_str() {
        let h = s.strip_prefix('#').ok_or_else(want)?;
        if (h.len() != 6 && h.len() != 8) || !h.is_ascii() {
            return Err(want());
        }
        let byte = |i: usize| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).map_err(|_| want());
        return Ok([byte(0)?, byte(1)?, byte(2)?, if h.len() == 8 { byte(3)? } else { 255 }]);
    }
    let a = v.as_array().ok_or_else(want)?;
    if a.len() != 3 && a.len() != 4 {
        return Err(want());
    }
    let mut out = [0, 0, 0, 255];
    for (o, x) in out.iter_mut().zip(a) {
        *o = x.as_u64().filter(|n| *n <= 255).ok_or_else(want)? as u8;
    }
    Ok(out)
}

fn hex(c: [u8; 4]) -> String {
    format!("#{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], c[3])
}

fn point(v: &Value, what: &str) -> Result<[f32; 2], RpcError> {
    let a = v.as_array().filter(|a| a.len() == 2);
    match a.map(|a| (a[0].as_f64(), a[1].as_f64())) {
        Some((Some(x), Some(y))) if x.is_finite() && y.is_finite() => Ok([x as f32, y as f32]),
        _ => Err(bad(format!("{what}: [x, y], numbers"))),
    }
}

fn points(p: &P, key: &str) -> Result<Vec<[f32; 2]>, RpcError> {
    let list = p
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| bad(format!("{key}: a list of [x, y]")))?;
    list.iter().map(|v| point(v, key)).collect()
}

/// `tag`, when given, becomes the document, or the smaller copy of it that
/// `copy` says; `copy` alone is one of the picture in front.
fn open(app: &mut App, p: &P) -> Result<(), RpcError> {
    let image = LayerId::new(p.opt_usize("image")?.unwrap_or(0) as u32, 0, 0);
    let copy = p.opt_usize("copy")?.map(|n| n as u32);
    match (p.opt_str("tag")?, copy) {
        (Some(tag), copy) => app.picture_open_copy(tag, image, copy.unwrap_or(0), p.opt_str("package")?),
        (None, Some(copy)) => app.picture_copy_show(copy),
        (None, None) => Ok(()),
    }
    .map_err(bad)
}

fn shape(app: &mut App) -> Result<Value, RpcError> {
    let live = app.pixels.live.is_some();
    let (copy, copies) = (app.pixels.copy, app.picture_copies());
    let (kept, note) = (app.picture_copies_kept(), app.picture_unseen_paint());
    let tag = app.pixels.tag.clone().unwrap_or_default();
    let active = app.pixels.active;
    let d = app.pixels_doc().map_err(no_doc)?;
    let layers: Vec<Value> = d
        .layers()
        .iter()
        .enumerate()
        .map(|(i, l)| json!({"index": i, "name": l.name, "visible": l.visible}))
        .collect();
    Ok(json!({
        "tag": tag,
        "copy": copy,
        "copies": copies,
        "copies_kept": kept,
        "note": note,
        "width": d.width(),
        "height": d.height(),
        "format": d.format(),
        "layer": active,
        "layers": layers,
        "live": live,
        "history": {"undo": d.undo_len(), "redo": d.redo_len()},
    }))
}

fn import(app: &mut App, p: &P) -> Reply {
    let tag = p.str("tag")?;
    match p.opt_str("file")? {
        Some(file) => {
            let bytes = std::fs::read(Path::new(file)).map_err(|e| bad(format!("{file}: {e}")))?;
            let layer = p.opt_str("layer")?;
            if p.opt_usize("copy")?.is_some_and(|n| n > 0) {
                if layer.is_none() {
                    return Err(bad("a smaller copy is made from the full size: say which `layer` of it the file goes on"));
                }
                open(app, p)?;
                let tag = app.pixels.tag.clone().unwrap_or_default();
                app.pixels_import(&tag, &bytes, layer).map_err(bad)?;
            } else {
                if app.pixels.copy > 0 {
                    app.picture_copy_show(0).map_err(bad)?;
                }
                app.pixels_import(tag, &bytes, layer).map_err(bad)?;
            }
        }
        None => {
            open(app, p)?;
            if app.pixels.doc.is_none() {
                return Err(no_doc(format!(
                    "{}: not in the open map and not saved in a package: give a PNG as `file`",
                    tag_text(tag)
                )));
            }
        }
    }
    if app.pixels.doc.is_some() {
        app.pixels_send().map_err(bad)?;
    }
    shape(app)
}

fn stroke(app: &mut App, p: &P) -> Reply {
    open(app, p)?;
    let op = p.str("op")?;
    if let Some(l) = p.opt_usize("layer")? {
        app.pixels.active = l;
    }
    if let Some(v) = p.get("color") {
        app.pixels.brush.color = color_of(v)?;
    }
    if let Some(s) = p.opt_f32("size")? {
        app.pixels.brush.size = s;
    }
    if let Some(h) = p.opt_f32("hardness")? {
        app.pixels.brush.hardness = h;
    }
    if let Some(t) = p.opt_u64("tolerance")? {
        app.pixels.tolerance = t.min(255) as u8;
    }
    app.pixels_doc().map_err(no_doc)?;
    let active = app.pixels.active;
    let mut changed = 0usize;
    match op {
        "brush" | "erase" => {
            let pen = if op == "brush" { Pen::Brush } else { Pen::Erase };
            let (points, press) = (points(p, "points")?, opt_bool(p, "press")? == Some(true));
            if press && op == "erase" {
                return Err(bad("press: paint sinks in, and rubbing it out does not"));
            }
            if press {
                app.picture_can_sink().map_err(|why| bad(format!("press: {why}")))?;
            }
            let within = match (opt_bool(p, "piece")? == Some(true), points.first()) {
                (true, Some(first)) => {
                    let skin = app.bitmap_skin_now().map_err(|why| bad(format!("piece: what wears it takes no paint: {why}")))?;
                    let piece = skin.cover_at(*first, false).map_err(bad)?;
                    Some(piece.ok_or_else(|| bad("piece: the first point is beside every piece of what wears the picture"))?)
                }
                _ => None,
            };
            let was = std::mem::replace(&mut app.pixels.press, press);
            let done = app.pixels_pen_in(pen, &points, within);
            app.pixels.press = was;
            changed = done.map_err(bad)?;
        }
        "fill" | "pick" => {
            let at = point(p.get("at").ok_or_else(|| bad("at: [x, y]"))?, "at")?;
            let pen = if op == "fill" { Pen::Fill } else { Pen::Picker };
            changed = app.pixels_pen(pen, &[at]).map_err(bad)?;
        }
        "undo" | "redo" => {
            changed = usize::from(app.pixels_undo(op == "redo").map_err(bad)?);
        }
        "layer.add" => {
            let name = p.opt_str("name")?.unwrap_or("paint").to_owned();
            let at = app.pixels_doc().map_err(no_doc)?.add_layer(&name);
            app.pixels.active = at;
        }
        "layer.remove" | "layer.show" | "layer.hide" => {
            let d = app.pixels_doc().map_err(no_doc)?;
            match op {
                "layer.remove" => d.remove_layer(active),
                "layer.show" => d.set_visible(active, true),
                _ => d.set_visible(active, false),
            }
            .map_err(bad)?;
            let n = app.pixels_doc().map_err(no_doc)?.layers().len();
            app.pixels.active = app.pixels.active.min(n - 1);
            app.pixels_send().map_err(bad)?;
        }
        _ => {
            return Err(bad(format!(
                "op {op:?}: brush, erase, fill, pick, undo, redo, layer.add, layer.remove, layer.show or layer.hide"
            )));
        }
    }
    let mut out = shape(app)?;
    out["op"] = json!(op);
    out["changed"] = json!(changed);
    out["layers"] = json!(app.pixels_doc().map_err(no_doc)?.layers().len());
    out["layer"] = json!(app.pixels.active);
    out["status"] = json!(app.pixels.status);
    if op == "pick" {
        out["color"] = json!(app.pixels.brush.color);
    }
    if let Some(list) = p.get("read").and_then(Value::as_array) {
        let d = app.pixels_doc().map_err(no_doc)?;
        let mut texels = Vec::new();
        for v in list {
            let [x, y] = point(v, "read")?;
            let c = d.pick([x as u32, y as u32]).map_err(bad)?;
            texels.push(json!({"x": x as u32, "y": y as u32, "rgba": hex(c)}));
        }
        out["texels"] = json!(texels);
    }
    Ok(out)
}

/// The mixes' names, as `mix` takes them.
fn mix_name(m: BlendMode) -> String {
    m.name().to_ascii_lowercase()
}

fn layer(app: &mut App, p: &P) -> Reply {
    open(app, p)?;
    let count = app.pixels_doc().map_err(no_doc)?.layers().len();
    let at = p.opt_usize("layer")?.unwrap_or(app.pixels.active);
    if at >= count {
        return Err(bad(format!("layer {at}: the document has {count}")));
    }
    app.pixels.active = at;
    if let Some(apart) = opt_bool(p, "apart")? {
        app.picture_edit(None, |d| {
            if d.is_apart() != apart {
                d.set_apart(apart);
            }
            Ok(())
        })
        .map_err(bad)?;
    }
    let ids: Vec<_> = app.pixels_doc().map_err(no_doc)?.layers().iter().map(|l| l.id).collect();
    let id = ids[at];
    let over_the_image = || if at == 0 { Err(bad("the image is layer 0: it stays under the others")) } else { Ok(()) };
    match p.opt_str("op")?.unwrap_or("read") {
        "read" => {}
        "set" => {
            let mut changes = Vec::new();
            if let Some(name) = p.opt_str("name")? {
                changes.push(Change::Name(name.to_owned()));
            }
            if let Some(v) = p.opt_f32("opacity")? {
                if !(0.0..=1.0).contains(&v) {
                    return Err(bad("opacity: 0 to 1"));
                }
                changes.push(Change::Opacity(v));
            }
            if let Some(name) = p.opt_str("mix")? {
                let mix = BlendMode::ALL.into_iter().find(|m| mix_name(*m) == name.to_ascii_lowercase());
                changes.push(Change::Blend(mix.ok_or_else(|| bad(format!("mix {name:?}: one of `mixes`")))?));
            }
            if let Some(on) = opt_bool(p, "lock")? {
                changes.push(Change::LockAlpha(on));
            }
            if let Some(on) = opt_bool(p, "alpha")? {
                changes.push(Change::Fourth(on));
            }
            if let Some(on) = opt_bool(p, "relief")? {
                changes.push(Change::Relief(on));
            }
            if changes.is_empty() {
                return Err(bad("set: name, opacity, mix, lock, alpha or relief"));
            }
            for change in changes {
                app.picture_edit(None, |d| d.set(id, change)).map_err(bad)?;
            }
        }
        "move" => {
            over_the_image()?;
            let to = p.opt_usize("to")?.filter(|to| (1..count).contains(to));
            let to = to.ok_or_else(|| bad(format!("to: 1 to {}", count - 1)))?;
            let under: Vec<_> = ids.iter().copied().filter(|i| *i != id).collect();
            app.picture_edit(None, |d| d.move_layer(id, Place::Above(under[to - 1]))).map_err(bad)?;
            app.pixels.active = to;
        }
        "duplicate" => {
            app.picture_edit(None, |d| d.duplicate(id)).map_err(bad)?;
            app.pixels.active = at + 1;
        }
        "join" => {
            over_the_image()?;
            app.picture_edit(None, |d| d.merge_down(id)).map_err(bad)?;
            app.pixels.active = at - 1;
        }
        "mask" => {
            let start = if opt_bool(p, "hide")?.unwrap_or(false) { MaskStart::HideAll } else { MaskStart::RevealAll };
            app.picture_edit(None, |d| d.add_mask(id, start)).map_err(bad)?;
        }
        "unmask" => app.picture_edit(None, |d| d.set_mask(id, None)).map_err(bad)?,
        "clear" => {
            app.picture_edit(None, |d| {
                let r = d.bounds();
                d.write_pixels(id, r, &vec![0; r.w as usize * r.h as usize * 4]).map(drop)
            })
            .map_err(bad)?;
        }
        op => return Err(bad(format!("op {op:?}: read, set, move, duplicate, join, mask, unmask or clear"))),
    }
    let mut out = shape(app)?;
    let image = app.pixels.at.image;
    let d = app.pixels_doc().map_err(no_doc)?;
    let layers: Vec<Value> = d
        .layers()
        .iter()
        .enumerate()
        .map(|(i, l)| {
            json!({
                "index": i,
                "name": l.name,
                "visible": l.visible,
                "opacity": l.opacity,
                "mix": mix_name(l.blend),
                "lock": l.lock_alpha,
                "alpha": l.fourth,
                "relief": l.relief,
                "mask": l.mask.is_some(),
            })
        })
        .collect();
    out["image"] = json!(image);
    out["apart"] = json!(d.picture().is_apart());
    out["bumps"] = json!(d.picture().has_reliefs());
    out["layers"] = json!(layers);
    out["mixes"] = json!(BlendMode::ALL.map(mix_name).to_vec());
    Ok(out)
}

fn mips(app: &mut App, p: &P) -> Reply {
    app.pixels_doc().map_err(no_doc)?;
    let mut reload = false;
    if let Some(s) = p.get("size") {
        let a = s.as_array().filter(|a| a.len() == 2);
        let (w, h) = match a.map(|a| (a[0].as_u64(), a[1].as_u64())) {
            Some((Some(w), Some(h))) if w <= u64::from(u32::MAX) && h <= u64::from(u32::MAX) => {
                (w as u32, h as u32)
            }
            _ => return Err(bad("size: [w, h]")),
        };
        if app.pixels.copy > 0 {
            return Err(bad("size: a smaller copy is as large as the full size makes it: give that one a size (copy 0)"));
        }
        let d = app.pixels_doc().map_err(no_doc)?;
        reload |= (w, h) != (d.width(), d.height());
        app.picture_resize([w, h]).map_err(bad)?;
    }
    if let Some(f) = p.opt_str("format")? {
        let d = app.pixels_doc().map_err(no_doc)?;
        reload |= !d.format().eq_ignore_ascii_case(f);
        d.set_format(f).map_err(bad)?;
    }
    let d = app.pixels_doc().map_err(no_doc)?;
    let chain = d.mips();
    let levels: Vec<Value> = chain
        .iter()
        .enumerate()
        .map(|(i, m)| {
            json!({
                "level": i,
                "width": m.width,
                "height": m.height,
                "first": hex([m.rgba[0], m.rgba[1], m.rgba[2], m.rgba[3]]),
            })
        })
        .collect();
    let mut out = json!({
        "width": d.width(),
        "height": d.height(),
        "format": d.format(),
        "effect": if reload { "reload" } else { "live" },
        "levels": levels,
    });
    if let Some(l) = p.opt_usize("level")? {
        let m = chain
            .get(l)
            .ok_or_else(|| bad(format!("level {l}: the chain has {}", chain.len())))?;
        let texels = m.width as usize * m.height as usize;
        if texels > MAX_TEXELS {
            return Err(bad(format!("level {l} is {texels} texels: at most {MAX_TEXELS}")));
        }
        out["rgba"] = json!(
            m.rgba
                .chunks_exact(4)
                .map(|c| hex([c[0], c[1], c[2], c[3]]))
                .collect::<Vec<_>>()
                .join("")
        );
    }
    app.pixels_send().map_err(bad)?;
    Ok(out)
}

/// FNV-1a of `bytes`, as hex.
fn fnv(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn rename(app: &mut App, p: &P) -> Reply {
    let tag = p.opt_str("tag")?.map(tag_text).or_else(|| app.pixels.tag.clone());
    let tag = tag.ok_or_else(|| no_doc("no bitmap is open in Pixels: say which with `tag`".to_owned()))?;
    let (own, said) = app.own_picture_called(&tag, p.str("name")?).map_err(|e| err(code::REFUSED, e))?;
    Ok(json!({"tag": own.tag, "source": own.source, "said": said}))
}

fn keep(app: &mut App, p: &P) -> Reply {
    let refused = |e: String| err(code::REFUSED, e);
    let tag = p.opt_str("tag")?.map(tag_text).or_else(|| app.pixels.tag.clone());
    let tag = tag.ok_or_else(|| no_doc("no bitmap is open in Pixels: say which with `tag`".to_owned()))?;
    if app.pixels.tag.as_deref() != Some(&tag) {
        app.pixels_open(&tag, None).map_err(bad)?;
    }
    let usual = opt_bool(p, "usual")?.unwrap_or(false);
    let (format, copies) = (p.opt_str("format")?, opt_bool(p, "copies")?);
    let to = if usual {
        None
    } else {
        let (now, _) = app.own_stored().map_err(refused)?;
        let format = match format {
            None => now.format,
            Some("auto") => None,
            Some(name) => Some(format_named(name).ok_or_else(|| bad(format!("format {name:?} is not one a picture is written in")))?),
        };
        let mip_count = if copies.is_some() { None } else { now.mip_count };
        Some(Stored { format, copies: copies.unwrap_or(now.copies), mip_count, ..now })
    };
    let kept = if usual || format.is_some() || copies.is_some() { app.own_picture_keep(&tag, to) } else { app.own_kept() };
    let kept = kept.map_err(refused)?;
    let (now, said) = app.own_stored().map_err(refused)?;
    Ok(json!({
        "tag": tag,
        "asked": now.format.and_then(format_name).unwrap_or("auto"),
        "format": format_name(kept.format),
        "copies": kept.copies,
        "bytes": kept.bytes,
        "usual": !said,
    }))
}

fn save(app: &mut App, p: &P) -> Reply {
    let doc = app.pixels_doc().map_err(no_doc)?;
    let png = doc.png().map_err(bad)?;
    let sized = (doc.width(), doc.height());
    let argb = doc.format() == "argb8888";
    let maps = p
        .get("maps")
        .map(|v| ::workspace::patches::maps_from_json(v).map_err(|e| bad(format!("maps: {e}"))))
        .transpose()?;
    let (pkg, id) = app
        .pixels_save(p.opt_str("package")?, maps)
        .map_err(|e| err(code::REFUSED, e))?;
    let tag = app.pixels.tag.clone().unwrap_or_default();
    let own = app.own_picture_saved(&tag, &id);
    let (source, layers) = app.picture_files().ok_or_else(|| err(code::REFUSED, "the save did not say where it went"))?;
    let live = argb && app.pixels.live.is_some_and(|(_, s)| s == sized);
    Ok(json!({
        "package": pkg,
        "patch": own.is_none().then_some(id),
        "tag": tag,
        "source": source,
        "files": [
            source,
            layers,
        ],
        "effect": if live { "live" } else { "reload" },
        "sha": fnv(&png),
    }))
}

/// How many of a bitmap's users an answer names.
const USERS: usize = 64;

/// How the picture in front lies on its subject: the faces that show it, the
/// pieces they hang together in, and how wide its pixels are where they are
/// widest and narrowest, 1 being usual. Null while it is worked out.
/// With `at`, a pixel of it, everywhere that is worn too.
fn lies(app: &mut App, at: Option<[f32; 2]>) -> Value {
    let skin = match app.bitmap_skin() {
        Some(Ok(skin)) => skin,
        Some(Err(why)) => return json!({"why": why}),
        None => return Value::Null,
    };
    let [narrowest, widest] = skin.spread;
    let shared = skin.shared().map(|s| json!({"faces": s.faces.len(), "all": s.all, "most": s.most, "sides": s.sides, "words": s.words().0}));
    let mut out = json!({"faces": skin.unwrap.faces().len(), "pieces": skin.unwrap.pieces(), "widest": widest, "narrowest": narrowest, "shared": shared});
    if let Some(at) = at {
        out["at"] = skin.worn_at(at).iter().map(|m| json!({"face": m.hit.face, "at": m.at})).collect();
    }
    out
}

/// Which user or shape `subject` asks for; `None` for the usual one.
fn subject_of(users: &[User], s: &str) -> Result<Option<Subject>, RpcError> {
    if s == "auto" {
        return Ok(None);
    }
    if s == "first" {
        return Ok(Some(users.first().map_or(Subject::Shape(Shape::Plane), |u| Subject::User(u.key()))));
    }
    if let Some(shape) = Shape::parse(s) {
        return Ok(Some(Subject::Shape(shape)));
    }
    let key = tag_text_any(s);
    if users.iter().any(|u| u.key() == key) {
        return Ok(Some(Subject::User(key)));
    }
    let known: Vec<String> = users.iter().take(USERS).map(|u| u.key()).collect();
    let known = if known.is_empty() { "it has none in the shown map".to_owned() } else { known.join(", ") };
    Err(bad(format!("subject {s:?}: auto, first, sphere, cube, plane or a user of the bitmap ({known})")))
}

/// `orbit` turned as `yaw`, `pitch` and `zoom` say, no farther off than `far`.
fn turned(mut orbit: Orbit, p: &P, far: f32) -> Result<Orbit, RpcError> {
    if let Some(v) = p.opt_f32("yaw")? {
        orbit.yaw = v;
    }
    if let Some(v) = p.opt_f32("pitch")? {
        orbit.pitch = v.clamp(-1.5, 1.5);
    }
    if let Some(v) = p.opt_f32("zoom")? {
        orbit.zoom = v.clamp(0.05, far);
    }
    Ok(orbit)
}

fn view(app: &mut App, p: &P) -> Reply {
    // All of it is read before any of it is done: a refusal changes nothing.
    let to = p.opt_str("view")?.map(|v| View::parse(v).ok_or_else(|| bad(format!("view {v:?}: paint, wrap or make")))).transpose()?;
    let sides = p.opt_str("sides")?.map(|v| Sides::parse(v).ok_or_else(|| bad(format!("sides {v:?}: flat, both or model")))).transpose()?;
    if sides.is_some() && to.unwrap_or(app.pixels.page.view) == View::Make {
        return Err(bad("sides: Make has the picture alone, paint and wrap have two sides"));
    }
    let look = p.opt_str("look")?.map(look_of).transpose()?;
    let side = p.opt_str("side")?;
    let side = side.map(|s| Preset::parse(s).ok_or_else(|| bad(format!("side {s:?}: {}", Preset::ALL.map(Preset::id).join(", "))))).transpose()?;
    let way = seen::way_of(p)?;
    // One side of it as it is seen that way, or the usual look at that.
    let orbit = side.map(Orbit::from).or(way.map(|(_, orbit)| orbit));
    let orbit = turned(orbit.unwrap_or(app.bitmap_preview.orbit), p, 5.0)?;
    let tag = match p.opt_str("tag")?.map(tag_text) {
        Some(tag) => {
            let id = tag_api::find_tag(app.shown_tags(), &tag);
            let id = id.ok_or_else(|| bad(format!("{tag} is not in the open map: shell.open shows a picture that a package adds")))?;
            app.dispatch(Action::OpenDoc(Doc::Tag(id)));
            app.show_tag_tab(id, "bitmap", None).map_err(|why| err(code::REFUSED, why))?;
            if app.pixels.tag.as_deref() != Some(&tag) {
                app.pixels_open(&tag, None).map_err(bad)?;
                app.bitmap_preview.recall(&tag);
            }
            tag
        }
        None => app.pixels.tag.clone().unwrap_or_default(),
    };
    app.pixels_doc().map_err(no_doc)?;
    let users = app.bitmap_users(&tag).unwrap_or_default();
    match p.opt_str("subject")?.map(|s| subject_of(&users, s)).transpose()? {
        Some(Some(subject)) => app.bitmap_preview.pick(&tag, subject),
        Some(None) => app.bitmap_preview.on(None),
        None => {}
    }
    seen::show(app, p, way.map(|(way, _)| way))?;
    app.bitmap_preview.orbit = orbit;
    if to.is_some() { app.upscale_view(None, 0.5); }
    let page = &mut app.pixels.page;
    page.view = to.unwrap_or(page.view);
    page.look = look.unwrap_or(page.look);
    if let Some(sides) = sides {
        page.show(sides);
    }
    let page = *page;
    Ok(json!({
        "tag": tag,
        "image": app.pixels.at.image,
        "copy": app.pixels.copy,
        "view": page.view.id(),
        "sides": page.sides().id(),
        "look": page.look.id(),
        "subject": app.bitmap_preview_subject(&users).json(),
        "way": app.bitmap_way(&users).map(Way::id),
        "side": Preset::of(&orbit).map(Preset::id),
        "yaw": orbit.yaw,
        "pitch": orbit.pitch,
        "zoom": orbit.zoom,
        "in_front": page.is_in_front(),
    }))
}

/// How large a picture is asked for.
fn size_of(p: &P, usual: [u32; 2]) -> Result<[u32; 2], RpcError> {
    let Some(v) = p.get("size") else { return Ok(usual) };
    let a = v.as_array().filter(|a| a.len() == 2);
    match a.map(|a| (a[0].as_u64(), a[1].as_u64())) {
        Some((Some(w), Some(h))) if (16..=2048).contains(&w) && (16..=2048).contains(&h) => Ok([w as u32, h as u32]),
        _ => Err(bad("size: [w, h], each 16 to 2048")),
    }
}

/// Writes a picture at `file`, which is outside Git.
pub(super) fn write_png(file: &str, png: &[u8]) -> Result<(), RpcError> {
    let path = Path::new(file);
    super::docs::outside_git(path)?;
    if let Some(parent) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| err(code::FAILED, format!("{}: {e}", parent.display())))?;
    }
    std::fs::write(path, png).map_err(|e| err(code::FAILED, format!("{file}: {e}")))
}

fn look_of(id: &str) -> Result<Look, RpcError> {
    Look::parse(id).ok_or_else(|| bad(format!("look {id:?}: own, checker or stretch")))
}

fn preview(app: &mut App, p: &P) -> Reply {
    let before = app.pixels.tag.clone();
    open(app, p)?;
    let tag = app.pixels.tag.clone().unwrap_or_default();
    if before.as_deref() != Some(tag.as_str()) {
        // A new bitmap starts its visit as the bench's does.
        app.bitmap_preview.recall(&tag);
    }
    app.pixels_doc().map_err(no_doc)?;
    let users = app.bitmap_users(&tag).unwrap_or_default();
    let game = p.opt_str("mode")? == Some("game");
    if let Some(m) = p.opt_str("mode")?.filter(|_| !game) {
        app.bitmap_preview.mode = Mode::parse(m).ok_or_else(|| bad(format!("mode {m:?}: mapping, shaded or game")))?;
    }
    let seconds = p.opt_f32("seconds")?.unwrap_or(0.0).max(0.0);
    if let Some(v) = p.get("from") {
        let one = v.as_str().map(|s| vec![tag_text_any(s)]);
        let many = v.as_array().and_then(|a| a.iter().map(|s| s.as_str().map(tag_text_any)).collect::<Option<Vec<_>>>());
        app.bitmap_preview.from = Some(one.or(many).ok_or_else(|| bad("from: a tag or a list of tags (group:path)"))?);
    }
    if let Some(s) = p.opt_str("subject")? {
        let subject = subject_of(&users, s)?;
        app.bitmap_preview.on(subject);
    }
    seen::show(app, p, seen::way_of(p)?.map(|(way, _)| way))?;
    app.bitmap_preview.orbit = turned(app.bitmap_preview.orbit, p, 20.0)?;
    let size = size_of(p, [480, 360])?;
    let look = match p.opt_str("look")? {
        None => Look::Own,
        Some(l) => look_of(l)?,
    };
    let at = p.get("at").map(|v| point(v, "at")).transpose()?;
    if game && p.get("both").is_some() {
        return Err(bad("both is a picture of the bench's own: leave mode game out"));
    }
    if game && look != Look::Own {
        return Err(bad("mode game draws the picture itself: leave look out"));
    }
    let both = opt_bool(p, "both")?.unwrap_or(false);
    let both = both.then(|| app.bitmap_both_ways(size)).transpose().map_err(|e| err(code::REFUSED, e))?;
    let shown = app.bitmap_preview_as(size, look).map_err(bad)?;
    let still = game.then(|| app.bitmap_game_still(size, f64::from(seconds)));
    let why = match &still {
        Some(still) => still.as_ref().err().cloned(),
        None => app.bitmap_in_game(size, None).err(),
    };
    let drawn = still.as_ref().and_then(|s| s.as_ref().ok());
    let plain = both.as_ref().unwrap_or(&shown.picture);
    let (rgba, [width, height]) = drawn.map_or((&plain.rgba, [plain.width, plain.height]), |s| (&s.rgba, s.size));
    let png = crate::app::plan_draft::encode_png(rgba, [width, height]).map_err(bad)?;
    let mut out = json!({
        "tag": tag,
        "subject": shown.subject.json(),
        "why": shown.why,
        "way": app.bitmap_way(&users).map(Way::id),
        "from": app.bitmap_preview_from(),
        "mode": if drawn.is_some() { "game" } else { shown.mode.id() },
        "look": look.id(),
        "both": both.is_some().then(|| if is_across(size) { "across" } else { "down" }),
        "lies": lies(app, at),
        "renderer": if drawn.is_some() { "game" } else { shown.mode.renderer() },
        "slot": role_json(&shown.role, shown.usage),
        "rendered": {"available": why.is_none(), "why": why},
        "light": drawn.and_then(|s| s.light.as_ref()),
        "seconds": drawn.map(|s| s.seconds),
        "swing": drawn.and_then(|s| s.swing),
        "limits": if let Some(s) = drawn { s.left_out.clone() } else { shown.mode.limits().iter().map(|l| (*l).to_owned()).collect() },
        "users": users.iter().take(USERS).map(|u| u.json()).collect::<Vec<_>>(),
        "users_total": users.len(),
        "shapes": Shape::ALL.iter().map(|s| s.id()).collect::<Vec<_>>(),
        "width": width,
        "height": height,
        "triangles": shown.triangles,
        "painted": shown.painted,
        "covered": shown.covered,
        "notes": shown.notes,
        "sha": fnv(rgba),
    });
    if let Some(file) = p.opt_str("out")? {
        write_png(file, &png)?;
        out["file"] = json!(file);
    }
    Ok(out)
}

/// A user's tag as `group:path` with backslashes, as [`crate::app::bitmap_preview::User::key`] has it.
fn tag_text_any(s: &str) -> String {
    s.replace('/', "\\")
}
