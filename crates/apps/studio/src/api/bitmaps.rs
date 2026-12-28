//! The Textures tool as the agent API's `bitmap.*` ([`super::Provider`],
//! registered in [`super::seams`]): the open map's bitmaps, their images,
//! PNG export and import, strokes (a clone stamp with `source`), fills,
//! adjustments, channel copy and the turns, and a read of pixels. Every
//! edit goes through `Action::Bitmap`, so an agent's edit is the
//! window's undo step; docs/tools/mesh-edit/modeling.md ("Texture editing"),
//! docs/apps/studio/agent-api/agent-api.md.
//!
//! Edits stay in the editor until a save: `doc.save` and `doc.save_as` on
//! the `bitmaps` document are the map's, and encode every edited image
//! (`assets::write`) into the file. `bitmap.reshape` and
//! `bitmap.image.resize` ask for a new size or format, `bitmap.image.add`
//! and `bitmap.sequence.add` grow the bitmap (the save then moves the tag),
//! `bitmap.sequence.set` and `bitmap.sprite.*` edit its sequences and
//! sprites (the sprite editor, which also moves the tag),
//! `bitmap.spans` shows the stored bytes an edit changes.
//!
//! The Bitmaps tab's editor (docs/apps/studio/texture-editor.md) adds
//! `bitmap.move` (the selection moved or copied), `bitmap.adjust.preview`
//! (an adjustment shown on the canvas before it is made) and `bitmap.save`
//! (an image into a package as a `raw` patch).

use std::path::PathBuf;

use agent_proto::RpcError;
use bitmap_edit::{Adjust, BitmapOp, Brush, Channel, Channels, LayerId, Recolour, Rect, Turn};
use map::TagId;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::docs::{hex, outside_git};
use super::scenario::refused;
use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::app::Action;
use crate::app::textures::BitmapAction;
use tags::PixelFormat;

/// The Textures tool's provider.
#[derive(Default)]
pub struct Bitmaps;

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

/// Most pixels `bitmap.pixels` returns in one call.
const MAX_PIXELS: u64 = 65_536;

/// `bitmap` is a tag id (`0x…`), the bitmap's path, the end of its path
/// (`floor`) or a part of it that names one bitmap. `image` (default 0),
/// `face` (cube maps) and `slice` (volumes) pick the layer.
const METHODS: &[MethodDef] = &[
    def(
        m::BITMAP_LIST,
        "The open map's bitmap tags: id, path, whether it is open for editing and edited, and its image count once open. `name` keeps those whose path has it",
        r#"{"name?":"string"}"#,
        r#"[{"bitmap":"string","name":"string","open":"boolean","edited":"boolean","images":"integer|null"}]"#,
        r#"{}"#,
    ),
    def(
        m::BITMAP_READ,
        "One bitmap's images (opening it decodes them): size, depth, format, kind (D2, D3, Cube), mips stored, where LOD 0's pixels are, the layers each has, why one is read only, the write class (`in_place`: every stored LOD is in this map and a save patches the touched bytes; `appended`: a LOD is in a shared cache and a save copies it into the map; `new`: an added image, written whole; `none`: read only), any `reshape` asked for, and the bitmap's sequences (label, first image, image count, sprites; `added` for one added in ick). `grown` says a save writes the whole tag again (images or sequences added); `movable` is null, or why it cannot gain any",
        r#"{"bitmap":"string","image?":"integer"}"#,
        r#"{"bitmap":"string","name":"string","edited":"boolean","grown":"boolean","movable":"string|null","images":"[{image,width,height,depth,format,kind,mips,pixels,layers,write,reshape,locked,error,edited,added_from}]","sequences":"[{sequence,label,first,count,sprites,added}]"}"#,
        r#"{"bitmap":"floor"}"#,
    ),
    def(
        m::BITMAP_EXPORT,
        "Write a layer as an 8-bit RGBA PNG (`mip` halves it that many times, box filtered). Never into a Git checkout: maps and renders from your disc stay out of repositories",
        r#"{"bitmap":"string","image?":"integer","face?":"integer","slice?":"integer","mip?":"integer","out":"string"}"#,
        r#"{"bitmap":"string","layer":"string","width":"integer","height":"integer","path":"string"}"#,
        r#"{"bitmap":"floor","out":"$OUT/floor.png"}"#,
    ),
    def(
        m::BITMAP_IMPORT,
        "Replace a layer, or `rect` of it, from a PNG (grey, RGB, RGBA, palette; 8 or 16 bit); resampled to the target when the sizes differ (box down, bilinear up, in linear light). One undo step",
        r#"{"bitmap":"string","image?":"integer","face?":"integer","slice?":"integer","path":"string","rect?":"{x,y,w,h}"}"#,
        r#"{"bitmap":"string","layer":"string","dirty":"{x,y,w,h}|null","tiles":"integer","edited":"boolean"}"#,
        r#"{"bitmap":"floor","path":"$OUT/in.png"}"#,
    ),
    def(
        m::BITMAP_PAINT,
        "One stroke through `points` (pixel coordinates; a pixel's centre is at x + 0.5): a stamp at every point and at most `spacing` apart between them (the spacing as a fraction of the size, 0.25), so two points are a line. A round brush of `size` pixels, `hardness` 0 to 1 (default 0.8), `opacity` 0 to 1 of each stamp (default 1), blended in linear light. `erase` takes alpha away instead. `channels` limits it (`rgba`, `a`, `rgb`, ...). With `source` ([x, y]) the stroke is a clone stamp: each stamp copies the pixels under it from the layer `from` (`image`, `face`, `slice`; the layer painted without it) at the offset from `source` to the first point, and `color` is not needed. One undo step",
        r#"{"bitmap":"string","image?":"integer","face?":"integer","slice?":"integer","points":"[[x,y]]","color?":"[r,g,b,a?]|#rrggbb[aa]","size":"number","hardness?":"number","opacity?":"number","spacing?":"number","erase?":"boolean","channels?":"string","source?":"[x,y]","from?":"{image?,face?,slice?}"}"#,
        r#"{"bitmap":"string","layer":"string","dirty":"{x,y,w,h}|null","tiles":"integer","edited":"boolean"}"#,
        r#"{"bitmap":"floor","points":[[1,1],[2,2]],"color":[255,0,0,255],"size":2}"#,
    ),
    def(
        m::BITMAP_FILL,
        "Flood from `at` ([x, y]; by `tolerance` 0 to 1 of each channel's range, within `rect` when given), or fill every pixel of `rect`, with `color`; `channels` limits what is written. One undo step",
        r#"{"bitmap":"string","image?":"integer","face?":"integer","slice?":"integer","at?":"[x,y]","rect?":"{x,y,w,h}","color":"[r,g,b,a?]|#rrggbb[aa]","tolerance?":"number","channels?":"string"}"#,
        r#"{"bitmap":"string","layer":"string","dirty":"{x,y,w,h}|null","tiles":"integer","edited":"boolean"}"#,
        r##"{"bitmap":"floor","rect":{"x":0,"y":0,"w":2,"h":2},"color":"#336699"}"##,
    ),
    def(
        m::BITMAP_ADJUST,
        "One adjustment over `rect` (the whole layer by default) on `channels`: `invert` (true), `levels` ({black, white, gamma}: 0 <= black < white <= 1, gamma in (0, 10]), `hsv` ({hue in degrees, saturation and value as multipliers}), `brightness_contrast` ({brightness -1 to 1, contrast -1 to under 1}), `tint` ({color [r,g,b] or #rrggbb, amount 0 to 1}: the grey times the colour, mixed in), `blur` ({radius 1 to 64, wrap?}: the box mean, colour weighted by alpha; `wrap` reads across the opposite edge) or `sharpen` ({amount 0 to 10, radius?, wrap?}: unsharp mask). One undo step",
        r#"{"bitmap":"string","image?":"integer","face?":"integer","slice?":"integer","invert?":"boolean","levels?":"{black?,white?,gamma?}","hsv?":"{hue?,saturation?,value?}","brightness_contrast?":"{brightness?,contrast?}","tint?":"{color,amount?}","blur?":"{radius,wrap?}","sharpen?":"{amount?,radius?,wrap?}","rect?":"{x,y,w,h}","channels?":"string"}"#,
        r#"{"bitmap":"string","layer":"string","dirty":"{x,y,w,h}|null","tiles":"integer","edited":"boolean"}"#,
        r#"{"bitmap":"floor","invert":true,"channels":"rgb"}"#,
    ),
    def(
        m::BITMAP_ADJUST_PREVIEW,
        "Show an adjustment (bitmap.adjust's params) on the window's canvas as it would be, without editing: no undo step, the layer and the level view unchanged until bitmap.adjust (or the window's Apply) makes it. Answers the pixels it would change and each channel's mean there before and after. `clear` (true, no other params needed) stops showing one",
        r#"{"bitmap?":"string","image?":"integer","face?":"integer","slice?":"integer","invert?":"boolean","levels?":"{black?,white?,gamma?}","hsv?":"{hue?,saturation?,value?}","brightness_contrast?":"{brightness?,contrast?}","tint?":"{color,amount?}","blur?":"{radius,wrap?}","sharpen?":"{amount?,radius?,wrap?}","rect?":"{x,y,w,h}","channels?":"string","clear?":"boolean"}"#,
        r#"{"showing":"boolean","bitmap?":"string","layer?":"string","kind?":"string","rect?":"{x,y,w,h}|null","before?":"[r,g,b,a]","after?":"[r,g,b,a]"}"#,
        r#"{"bitmap":"floor","blur":{"radius":1}}"#,
    ),
    def(
        m::BITMAP_MOVE,
        "Move the pixels of `rect` by `by` ([dx, dy]) or to `to` ([x, y], the new top left), whole pixels, leaving `fill` (default transparent black) where they were; with `copy` they stay too. What lands off the layer is dropped. The window's selection, when it is `rect`, follows the pixels. One undo step (none for a move by nothing)",
        r#"{"bitmap":"string","image?":"integer","face?":"integer","slice?":"integer","rect":"{x,y,w,h}","by?":"[dx,dy]","to?":"[x,y]","copy?":"boolean","fill?":"[r,g,b,a?]|#rrggbb[aa]"}"#,
        r#"{"bitmap":"string","layer":"string","dirty":"{x,y,w,h}|null","tiles":"integer","edited":"boolean","moved_to":"{x,y,w,h}|null"}"#,
        r#"{"bitmap":"floor","rect":{"x":0,"y":0,"w":2,"h":2},"by":[1,1]}"#,
    ),
    def(
        m::BITMAP_SAVE,
        "Save image `image` (default 0; its first face and slice, a 2D image) as painted into `package` (default the edit target, else `scratch`): its pixels as `sources/<name>.png` (`sources/<name>.image<n>.png` for another image) and one `raw` patch for the tag in the edit strip's scope; a second save rewrites the PNG and keeps the patch. The package's `bitmap` builder puts the picture in that image's place, in its format while that holds the picture's alpha, with the mips it had. The map's own save (doc.save) is apart",
        r#"{"bitmap":"string","image?":"integer","package?":"string"}"#,
        r#"{"bitmap":"string","image":"integer","package":"string","patch":"string","source":"string","width":"integer","height":"integer"}"#,
        r#"{"bitmap":"floor"}"#,
    ),
    def(
        m::BITMAP_RECOLOUR,
        "The open level's own pictures in other colours. `set` keeps a recipe for each picture it names, all or none, in the level's package, as one step of Undo; one with no numbers takes the picture's out. Written at once, and the World shows it; the package build makes the pixels in the format, mips and alpha the picture has, for this level alone. A recipe: `hue` (degrees), `richness`, `light` and `contrast` (-1 to 1), `tint` ({colour: [r,g,b] 0 to 1, how_far, keep_brightness}), `gradient` ({how_far, stops: [[how bright, [r,g,b]], ...]} darkest first), done in that order. Answers every recipe kept. REFUSED with why for a normal, height, detail or mask picture, a light map, and one kept as greys",
        r#"{"set?":"[{bitmap,hue?,richness?,light?,contrast?,tint?,gradient?}]"}"#,
        r#"{"said":"[string]","pictures":"[{bitmap,name,recipe}]"}"#,
        r#"{}"#,
    ),
    def(
        m::BITMAP_CHANNEL_COPY,
        "Copy one channel of every pixel of `rect` (the whole layer by default) into the channels `to` (letters of rgba); `from` is `r`, `g`, `b`, `a` or `luma` (Rec. 601 of the colour, as an L8 image stores it). The other channels stay. One undo step",
        r#"{"bitmap":"string","image?":"integer","face?":"integer","slice?":"integer","from":"string","to":"string","rect?":"{x,y,w,h}"}"#,
        r#"{"bitmap":"string","layer":"string","dirty":"{x,y,w,h}|null","tiles":"integer","edited":"boolean"}"#,
        r#"{"bitmap":"floor","from":"luma","to":"a"}"#,
    ),
    def(
        m::BITMAP_TURN,
        "Flip or turn the pixels of `rect` (the whole layer by default) in place, without resampling; the rest of the layer stays. `by` is `flip_horizontal`, `flip_vertical`, `quarter` (clockwise), `half` or `three_quarters`; a quarter turn needs a square rectangle and is refused otherwise. One undo step",
        r#"{"bitmap":"string","image?":"integer","face?":"integer","slice?":"integer","by":"string","rect?":"{x,y,w,h}"}"#,
        r#"{"bitmap":"string","layer":"string","dirty":"{x,y,w,h}|null","tiles":"integer","edited":"boolean"}"#,
        r#"{"bitmap":"floor","by":"flip_horizontal"}"#,
    ),
    def(
        m::BITMAP_RESHAPE,
        "Ask for a new size and/or format for an image (`format`: a8, y8, ay8, a8y8, rgb565, argb1555, argb4444, xrgb8888, argb8888, dxt1, dxt3, dxt5, p8bump, or `auto`, which keeps the image's format when it holds the painted alpha and otherwise takes dxt1 for opaque and cut-out pictures and dxt5 for blended ones, or x8r8g8b8/a8r8g8b8 when a side is not a power of two; bumps are p8bump, one byte a pixel into the game's list of 256 directions, where a disc is open and their sides are powers of two, and argb8888 otherwise; what is left out keeps its value). A save writes the image whole at that size: every layer resampled (its colour weighed by its alpha only where that says how clear it is), every LOD it stores re-encoded and appended to the map, the record's size, format, flags and mips patched. A cube stays square, DXT needs power of two sides, a side that is not a power of two is linear without mips. Refused now when the save would refuse. One undo step; `doc.close` with `discard` drops it. Giving the image's own size and format clears it",
        r#"{"bitmap":"string","image?":"integer","width?":"integer","height?":"integer","format?":"string"}"#,
        r#"{"bitmap":"string","image":"integer","reshape":"{width,height,format}|null","edited":"boolean"}"#,
        r#"{"bitmap":"floor","width":8,"height":8,"format":"dxt1"}"#,
    ),
    def(
        m::BITMAP_SPANS,
        "The stored bytes the edits change, as the encoder writes them (nothing is written): per LOD, `offset` into the LOD's bytes and `len`, with the bytes as hex up to 65,536 in all. `rect` (with `face` and `slice`) asks for that region of mip 0 instead of the edited tiles. The unit a live push sends",
        r#"{"bitmap":"string","image?":"integer","face?":"integer","slice?":"integer","rect?":"{x,y,w,h}"}"#,
        r#"{"bitmap":"string","image":"integer","write":"string","spans":"[{lod,offset,len,bytes}]","bytes":"integer"}"#,
        r#"{"bitmap":"floor"}"#,
    ),
    def(
        m::BITMAP_IMAGE_ADD,
        "Add an image after the bitmap's last: its record copied from image `from` (default 0; a 2D image), at `size` and `format` (default `from`'s), its pixels transparent black until painted, imported or generated into. Answers the new index. One undo step. A save writes the whole tag again at the end of the map's metadata, the new image's pixels as new raw blocks, and points the tag's index entry at the copy; the other images keep their pixels and every other tag its bytes",
        r#"{"bitmap":"string","from?":"integer","size?":"[w,h]","format?":"string"}"#,
        r#"{"bitmap":"string","image":"integer","width":"integer","height":"integer","format":"string","images":"integer"}"#,
        r#"{"bitmap":"floor","size":[8,8]}"#,
    ),
    def(
        m::BITMAP_IMAGE_RESIZE,
        "Give an image a new size and/or format, as bitmap.reshape, as one undo step: every layer resampled and every LOD written whole by the save. An added image is resized the same way",
        r#"{"bitmap":"string","image?":"integer","size?":"[w,h]","width?":"integer","height?":"integer","format?":"string"}"#,
        r#"{"bitmap":"string","image":"integer","reshape":"{width,height,format}|null","edited":"boolean"}"#,
        r#"{"bitmap":"floor","size":[8,8]}"#,
    ),
    def(
        m::BITMAP_SEQUENCE_ADD,
        "Add a sequence of `count` images (default 1) from image `first` after the bitmap's last sequence, labelled `label` (31 bytes at most), shaped like its first sequence and with one sprite per image when that one has sprites. Answers the new index and the bitmap's sequences. One undo step; the save moves the tag as bitmap.image.add does",
        r#"{"bitmap":"string","first":"integer","count?":"integer","label?":"string"}"#,
        r#"{"bitmap":"string","sequence":"integer","sequences":"[{sequence,label,first,count,sprites,added}]"}"#,
        r#"{"bitmap":"floor","first":0,"label":"floor"}"#,
    ),
    def(
        m::BITMAP_SEQUENCE_SET,
        "Change a sequence (the tag's own or one added): its `label` (31 bytes at most), `first` image and image `count`; a field left out stays. Its sprites are not touched. Answers the bitmap's sequences. One undo step (none when nothing changes); the save moves the tag as bitmap.image.add does. Refused when the tag cannot be laid out again (`bitmap.read`'s `movable`)",
        r#"{"bitmap":"string","sequence":"integer","label?":"string","first?":"integer","count?":"integer"}"#,
        r#"{"bitmap":"string","sequence":"integer","sequences":"[{sequence,label,first,count,sprites,added}]"}"#,
        r#"{"bitmap":"floor","sequence":0,"label":"icons 2"}"#,
    ),
    def(
        m::BITMAP_SPRITES,
        "The sprites of the bitmap's sequences (or of `sequence`): each one's image, its bounds on that image as fractions (`left`, `right`, `top`, `bottom`) and its registration point. Opens the bitmap; nothing is written",
        r#"{"bitmap":"string","sequence?":"integer"}"#,
        r#"{"bitmap":"string","sequences":"[{sequence,label,sprites:[{sprite,image,left,right,top,bottom,registration:[x,y]}]}]"}"#,
        r#"{"bitmap":"floor"}"#,
    ),
    def(
        m::BITMAP_SPRITE_ADD,
        "Append a sprite to `sequence`: a copy of its last sprite, or over all of the sequence's first image when it has none, then `image`, `bounds` ([left, right, top, bottom], fractions of the image, left <= right and top <= bottom) and `registration` ([x, y]) as given. Answers the new sprite's index and the sequence's sprites. One undo step; the save moves the tag",
        r#"{"bitmap":"string","sequence":"integer","image?":"integer","bounds?":"[left,right,top,bottom]","registration?":"[x,y]"}"#,
        r#"{"bitmap":"string","sequence":"integer","sprite":"integer","sprites":"[{sprite,image,left,right,top,bottom,registration}]"}"#,
        r#"{"bitmap":"floor","sequence":0,"bounds":[0,0.5,0,0.5]}"#,
    ),
    def(
        m::BITMAP_SPRITE_SET,
        "Change sprite `sprite` of `sequence`: its `image`, `bounds` and/or `registration`, as bitmap.sprite.add takes them; a field left out stays. A bounds pair that is inverted or a number that is not finite is refused and nothing changes. One undo step (none when nothing changes); the save moves the tag",
        r#"{"bitmap":"string","sequence":"integer","sprite":"integer","image?":"integer","bounds?":"[left,right,top,bottom]","registration?":"[x,y]"}"#,
        r#"{"bitmap":"string","sequence":"integer","sprite":"integer","sprites":"[{sprite,image,left,right,top,bottom,registration}]"}"#,
        r#"{"bitmap":"floor","sequence":0,"sprite":0,"registration":[0.5,0.5]}"#,
    ),
    def(
        m::BITMAP_SPRITE_REMOVE,
        "Remove sprite `sprite` from `sequence`; the sprites after it move down one. One undo step; the save moves the tag",
        r#"{"bitmap":"string","sequence":"integer","sprite":"integer"}"#,
        r#"{"bitmap":"string","sequence":"integer","sprites":"[{sprite,image,left,right,top,bottom,registration}]"}"#,
        r#"{"bitmap":"floor","sequence":0,"sprite":0}"#,
    ),
    def(
        m::BITMAP_PIXELS,
        "The pixels of `rect` (clipped to the layer; at most 65,536) as hex RGBA, row by row: for tests and checks",
        r#"{"bitmap":"string","image?":"integer","face?":"integer","slice?":"integer","rect":"{x,y,w,h}"}"#,
        r#"{"bitmap":"string","layer":"string","rect":"{x,y,w,h}","width":"integer","height":"integer","rgba":"string"}"#,
        r#"{"bitmap":"floor","rect":{"x":0,"y":0,"w":2,"h":2}}"#,
    ),
];

impl Provider for Bitmaps {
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

fn run(app: &mut App, a: BitmapAction) -> Result<Vec<String>, RpcError> {
    app.perform(Action::Bitmap(a), false).map_err(refused)
}

fn bad(e: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, e)
}

/// Keeps the recipes of `bitmap.recolour`'s `set`, and what was said of it.
fn recolour(app: &mut App, set: &Value) -> Result<Vec<String>, RpcError> {
    let rows = set
        .as_array()
        .ok_or_else(|| bad("set is a list of {bitmap, ...}"))?;
    let mut recipes = Vec::with_capacity(rows.len());
    for row in rows {
        let mut row = row.clone();
        let key = row.as_object_mut().and_then(|r| r.remove("bitmap"));
        let key = key
            .as_ref()
            .and_then(Value::as_str)
            .ok_or_else(|| bad("each of set names a bitmap"))?;
        let how: Recolour = serde_json::from_value(row).map_err(|e| bad(format!("{key}: {e}")))?;
        recipes.push((named(app, key)?, how));
    }
    app.pictures_change(&recipes)
        .map_err(|e| err(code::REFUSED, e))
}

/// The `bitmap` param as a tag of the open map.
fn bitmap(app: &mut App, p: &P) -> Result<TagId, RpcError> {
    named(app, p.str("bitmap")?)
}

/// The bitmap `key` names in the open map.
fn named(app: &mut App, key: &str) -> Result<TagId, RpcError> {
    app.resolve_bitmap(key).map_err(|e| {
        if e.starts_with("no map") || e.starts_with("no scenario") {
            err(code::NO_DOCUMENT, e)
        } else {
            bad(e)
        }
    })
}

/// `image`, `face` and `slice`.
fn layer(p: &P) -> Result<LayerId, RpcError> {
    let n = |k: &str| -> Result<u32, RpcError> {
        Ok(p.opt_u64(k)?.unwrap_or(0).min(u64::from(u32::MAX)) as u32)
    };
    Ok(LayerId::new(n("image")?, n("face")?, n("slice")?))
}

/// One of a `from` layer's `image`, `face` and `slice`: 0 when left out.
fn part(v: &Value, k: &str) -> Result<u32, RpcError> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(0),
        Some(n) => n
            .as_u64()
            .filter(|n| *n <= u64::from(u32::MAX))
            .map(|n| n as u32)
            .ok_or_else(|| bad(format!("from.{k}: a whole number of 0 or more"))),
    }
}

fn rect_of(v: &Value) -> Result<Rect, RpcError> {
    let n = |x: &Value| {
        x.as_u64()
            .filter(|n| *n <= u64::from(u32::MAX))
            .map(|n| n as u32)
            .ok_or_else(|| bad("rect: x, y, w and h are whole numbers of 0 or more"))
    };
    if let Some(a) = v.as_array() {
        let [x, y, w, h] = &a[..] else {
            return Err(bad("rect: [x, y, w, h] or {x, y, w, h}"));
        };
        return Ok(Rect::new(n(x)?, n(y)?, n(w)?, n(h)?));
    }
    let f = |k: &str| {
        v.get(k)
            .ok_or_else(|| bad(format!("rect: {k} is required")))
    };
    Ok(Rect::new(
        n(f("x")?)?,
        n(f("y")?)?,
        n(f("w")?)?,
        n(f("h")?)?,
    ))
}

fn opt_rect(p: &P) -> Result<Option<Rect>, RpcError> {
    p.get("rect").map(rect_of).transpose()
}

fn rect_json(r: Rect) -> Value {
    json!({ "x": r.x, "y": r.y, "w": r.w, "h": r.h })
}

/// `[r, g, b]`, `[r, g, b, a]` or `"#rrggbb"` / `"#rrggbbaa"`.
pub(super) fn color_of(v: &Value) -> Result<[u8; 4], RpcError> {
    let want = || bad("color: [r, g, b, a?] of 0 to 255, or \"#rrggbb[aa]\"");
    if let Some(s) = v.as_str() {
        let h = s.strip_prefix('#').ok_or_else(want)?;
        if (h.len() != 6 && h.len() != 8) || !h.is_ascii() {
            return Err(want());
        }
        let byte = |i: usize| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).map_err(|_| want());
        return Ok([
            byte(0)?,
            byte(1)?,
            byte(2)?,
            if h.len() == 8 { byte(3)? } else { 255 },
        ]);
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

fn channels(p: &P) -> Result<Channels, RpcError> {
    match p.opt_str("channels")? {
        None => Ok(Channels::ALL),
        Some(s) => Channels::parse(s).ok_or_else(|| {
            bad(format!(
                "channels: {s:?} is not letters of rgba (\"rgb\", \"a\")"
            ))
        }),
    }
}

fn num(v: &Value, k: &str) -> Result<f32, RpcError> {
    v.as_f64()
        .filter(|f| f.is_finite())
        .map(|f| f as f32)
        .ok_or_else(|| bad(format!("{k}: expected a number, not {v}")))
}

fn sprite_json(k: usize, v: tags::bitmap_grow::SpriteView) -> Value {
    json!({
        "sprite": k,
        "image": v.image,
        "left": v.left,
        "right": v.right,
        "top": v.top,
        "bottom": v.bottom,
        "registration": v.registration,
    })
}

/// The sprites of sequence `sequence`, as `bitmap.sprites` lists them.
fn sprites_json(app: &App, tag: TagId, sequence: usize) -> Value {
    let Some(open) = app.textures.open.get(&tag) else {
        return Value::Null;
    };
    let n = open.sequence(sequence).map_or(0, |s| s.sprites.len());
    Value::Array(
        (0..n)
            .filter_map(|k| open.sprite(sequence, k).map(|v| sprite_json(k, v)))
            .collect(),
    )
}

/// A fixed-length array of numbers.
fn nums<const N: usize>(p: &P, k: &str) -> Result<Option<[f32; N]>, RpcError> {
    let Some(v) = p.get(k) else {
        return Ok(None);
    };
    let a = v
        .as_array()
        .filter(|a| a.len() == N)
        .ok_or_else(|| bad(format!("{k}: expected {N} numbers")))?;
    let mut out = [0.0; N];
    for (o, x) in out.iter_mut().zip(a) {
        *o = num(x, k)?;
    }
    Ok(Some(out))
}

fn opt_num(obj: &Value, k: &str) -> Result<Option<f32>, RpcError> {
    obj.get(k)
        .filter(|v| !v.is_null())
        .map(|v| num(v, k))
        .transpose()
}

fn layer_name(l: LayerId) -> String {
    l.to_string()
}

/// What an edit changed, as the last action recorded it.
fn edit_result(app: &App, tag: TagId, l: LayerId) -> Value {
    let (dirty, tiles) = match &app.textures.last {
        Some((t, a)) if *t == tag && a.layer == l && !a.dirty.is_empty() => {
            (rect_json(a.dirty), a.tiles.len())
        }
        _ => (Value::Null, 0),
    };
    let edited = app
        .textures
        .open
        .get(&tag)
        .is_some_and(|o| o.bitmap.is_edited());
    json!({
        "bitmap": super::scenario::tag_id(tag),
        "layer": layer_name(l),
        "dirty": dirty,
        "tiles": tiles,
        "edited": edited,
        "can_undo": app.textures.can_undo(),
    })
}

/// Performs `op` as one undo step and answers what it changed.
fn edit(app: &mut App, tag: TagId, l: LayerId, op: BitmapOp) -> Reply {
    app.textures.last = None;
    run(app, BitmapAction::Apply { tag, op })?;
    Ok(edit_result(app, tag, l))
}

/// A pixel format by the name its tag gives it, case blind (`dxt5`).
fn format_of(s: &str) -> Result<PixelFormat, RpcError> {
    use PixelFormat as F;
    const ALL: [F; 13] = [
        F::A8,
        F::Y8,
        F::Ay8,
        F::A8Y8,
        F::Rgb565,
        F::Argb1555,
        F::Argb4444,
        F::Xrgb8888,
        F::Argb8888,
        F::Dxt1,
        F::Dxt3,
        F::Dxt5,
        F::P8Bump,
    ];
    let key = s.to_ascii_lowercase().replace(['_', '-'], "");
    ALL.into_iter()
        .find(|f| format!("{f:?}").to_ascii_lowercase() == key)
        .ok_or_else(|| {
            bad(format!(
                "format: {s:?} is not one of {}",
                ALL.map(|f| format!("{f:?}").to_ascii_lowercase())
                    .join(", ")
            ))
        })
}

/// A `format` parameter: a format's name, or `auto` for what
/// `App::suggest_bitmap_format` picks at the size asked for.
fn auto_or_format(
    app: &mut App,
    tag: TagId,
    image: usize,
    format: Option<&str>,
    width: Option<u32>,
    height: Option<u32>,
) -> Result<Option<PixelFormat>, RpcError> {
    let Some(f) = format else {
        return Ok(None);
    };
    if !f.eq_ignore_ascii_case("auto") {
        return format_of(f).map(Some);
    }
    app.ensure_bitmap(tag).map_err(bad)?;
    let size = match (width, height) {
        (None, None) => None,
        (Some(w), Some(h)) => Some((w, h)),
        (w, h) => {
            let (cw, ch) = app
                .textures
                .reshape
                .get(&(tag, image))
                .map(|r| (r.width, r.height))
                .or_else(|| {
                    app.textures.open.get(&tag).and_then(|o| {
                        let d = o.images.get(image)?.source.as_ref()?.dimensions;
                        Some((u32::from(d[0]), u32::from(d[1])))
                    })
                })
                .ok_or_else(|| bad("the bitmap is not open"))?;
            Some((w.unwrap_or(cw), h.unwrap_or(ch)))
        }
    };
    app.suggest_bitmap_format(tag, image, size)
        .map(Some)
        .map_err(bad)
}

fn images_json(app: &App, tag: TagId, only: Option<usize>) -> Value {
    let Some(open) = app.textures.open.get(&tag) else {
        return Value::Null;
    };
    Value::Array(
        open.images
            .iter()
            .filter(|i| only.is_none_or(|n| n == i.index))
            .map(|i| {
                let edited = i
                    .layers
                    .iter()
                    .any(|id| open.bitmap.layer(*id).is_some_and(|l| l.is_edited()));
                json!({
                    "image": i.index,
                    "width": i.width,
                    "height": i.height,
                    "depth": i.depth,
                    "format": i.format,
                    "kind": i.kind,
                    "mips": i.mips,
                    "pixels": i.pixels,
                    "layers": i.layers.iter().map(|l| layer_name(*l)).collect::<Vec<_>>(),
                    "write": i.write_class(),
                    "reshape": app.textures.reshape.get(&(tag, i.index)).map(|r| json!({
                        "width": r.width,
                        "height": r.height,
                        "format": format!("{:?}", r.format),
                    })),
                    "locked": i.locked,
                    "error": i.error,
                    "edited": edited,
                    "added_from": i.added.as_ref().map(|a| a.from),
                })
            })
            .collect(),
    )
}

fn sequences_json(app: &App, tag: TagId) -> Value {
    let Some(open) = app.textures.open.get(&tag) else {
        return Value::Null;
    };
    Value::Array(
        open.sequences()
            .into_iter()
            .map(|s| {
                json!({
                    "sequence": s.index,
                    "label": s.label,
                    "first": s.first,
                    "count": s.count,
                    "sprites": s.sprites,
                    "added": s.added,
                })
            })
            .collect(),
    )
}

/// `size` as `[w, h]`, else `width` and `height`.
fn size_of(p: &P) -> Result<(Option<u32>, Option<u32>), RpcError> {
    let dim = |k: &str| -> Result<Option<u32>, RpcError> {
        p.opt_u64(k)?
            .map(|n| u32::try_from(n).map_err(|_| bad(format!("{k}: too large"))))
            .transpose()
    };
    match p.get("size") {
        None | Some(Value::Null) => Ok((dim("width")?, dim("height")?)),
        Some(v) => match v.as_array().map(Vec::as_slice) {
            Some([w, h]) => match (w.as_u64(), h.as_u64()) {
                (Some(w), Some(h)) if (1..=4096).contains(&w) && (1..=4096).contains(&h) => {
                    Ok((Some(w as u32), Some(h as u32)))
                }
                _ => Err(bad("size is [w, h], each 1 to 4096")),
            },
            _ => Err(bad("size is [w, h]")),
        },
    }
}

fn reshape_json(app: &App, tag: TagId, image: usize) -> Value {
    json!({
        "bitmap": super::scenario::tag_id(tag),
        "image": image,
        "reshape": app.textures.reshape.get(&(tag, image)).map(|r| json!({
            "width": r.width,
            "height": r.height,
            "format": format!("{:?}", r.format),
        })),
        "edited": app.textures.open.get(&tag).is_some_and(|o| app.textures.edited(o)),
    })
}

/// `doc.diff` of the `bitmaps` document: which layers differ from how
/// they were read, by tile.
pub fn diff(app: &App) -> Value {
    let mut edited = Vec::new();
    let mut tags: Vec<&TagId> = app.textures.open.keys().collect();
    tags.sort_by_key(|t| t.0);
    for tag in tags {
        let open = &app.textures.open[tag];
        let layers: Vec<Value> = open
            .bitmap
            .layers()
            .iter()
            .filter(|l| l.is_edited())
            .map(|l| json!({ "layer": layer_name(l.id), "tiles": l.changed_tiles().len() }))
            .collect();
        if !layers.is_empty() {
            edited.push(json!({
                "bitmap": super::scenario::tag_id(*tag),
                "name": open.name,
                "layers": layers,
            }));
        }
    }
    let reshaped: Vec<Value> = {
        let mut keys: Vec<_> = app.textures.reshape.iter().collect();
        keys.sort_by_key(|((t, i), _)| (t.0, *i));
        keys.into_iter()
            .map(|((t, i), r)| {
                json!({
                    "bitmap": super::scenario::tag_id(*t),
                    "image": i,
                    "width": r.width,
                    "height": r.height,
                    "format": format!("{:?}", r.format),
                })
            })
            .collect()
    };
    json!({
        "doc": "bitmaps",
        "dirty": app.tool_dirty(crate::ToolKind::Textures),
        "edited": edited,
        "reshape": reshaped,
    })
}

/// The one adjustment `bitmap.adjust` and `bitmap.adjust.preview` name.
fn adjust_of(p: &P) -> Result<Adjust, RpcError> {
    let invert = p.bool("invert")?;
    let given: Vec<&str> = [
        "levels",
        "hsv",
        "brightness_contrast",
        "tint",
        "blur",
        "sharpen",
    ]
    .into_iter()
    .filter(|k| p.has(k))
    .collect();
    let radius = |v: &Value, default: Option<u32>| -> Result<u32, RpcError> {
        match v.get("radius").filter(|r| !r.is_null()) {
            None => default.ok_or_else(|| bad("radius is required")),
            Some(r) => r
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| bad("radius: a whole number")),
        }
    };
    let flag = |v: &Value, k: &str| -> Result<bool, RpcError> {
        match v.get(k).filter(|r| !r.is_null()) {
            None => Ok(false),
            Some(b) => b.as_bool().ok_or_else(|| bad(format!("{k}: true or false"))),
        }
    };
    let adjust = match (invert, given.as_slice()) {
        (true, []) => Adjust::Invert,
        (false, [k]) => {
            let v = p.get(k).expect("given");
            match *k {
                "levels" => Adjust::Levels {
                    black: opt_num(v, "black")?.unwrap_or(0.0),
                    white: opt_num(v, "white")?.unwrap_or(1.0),
                    gamma: opt_num(v, "gamma")?.unwrap_or(1.0),
                },
                "hsv" => Adjust::Hsv {
                    hue: opt_num(v, "hue")?.unwrap_or(0.0),
                    saturation: opt_num(v, "saturation")?.unwrap_or(1.0),
                    value: opt_num(v, "value")?.unwrap_or(1.0),
                },
                "brightness_contrast" => Adjust::BrightnessContrast {
                    brightness: opt_num(v, "brightness")?.unwrap_or(0.0),
                    contrast: opt_num(v, "contrast")?.unwrap_or(0.0),
                },
                "tint" => {
                    let c = color_of(v.get("color").ok_or_else(|| bad("tint: color is required"))?)?;
                    Adjust::Tint {
                        color: [c[0], c[1], c[2]],
                        amount: opt_num(v, "amount")?.unwrap_or(1.0),
                    }
                }
                "blur" => Adjust::Blur {
                    radius: radius(v, None)?,
                    wrap: flag(v, "wrap")?,
                },
                _ => Adjust::Sharpen {
                    amount: opt_num(v, "amount")?.unwrap_or(1.0),
                    radius: radius(v, Some(1))?,
                    wrap: flag(v, "wrap")?,
                },
            }
        }
        _ => {
            return Err(bad(
                "give exactly one of invert, levels, hsv, brightness_contrast, tint, blur, sharpen",
            ));
        }
    };
    adjust.validate().map_err(|e| bad(e.to_string()))?;
    Ok(adjust)
}

fn call(app: &mut App, method: &str, p: &P) -> Reply {
    app.sync_textures();
    match method {
        m::BITMAP_LIST => {
            let name = p.opt_str("name")?;
            let mut out = Vec::new();
            for (tag, path) in app.texture_tags() {
                if name.is_some_and(|n| !path.contains(&n.replace('/', "\\"))) {
                    continue;
                }
                let open = app.textures.open.get(&tag);
                out.push(json!({
                    "bitmap": super::scenario::tag_id(tag),
                    "name": path,
                    "open": open.is_some(),
                    "edited": open.is_some_and(|o| app.textures.edited(o)),
                    "images": open.map(|o| o.images.len()),
                }));
            }
            Ok(Value::Array(out))
        }
        m::BITMAP_READ => {
            let tag = bitmap(app, p)?;
            let only = p.opt_usize("image")?;
            run(
                app,
                BitmapAction::Select {
                    tag,
                    image: only.unwrap_or(0),
                },
            )?;
            let open = &app.textures.open[&tag];
            if let Some(n) = only
                && n >= open.images.len()
            {
                return Err(bad(format!(
                    "image {n}: the bitmap has {} images",
                    open.images.len()
                )));
            }
            Ok(json!({
                "bitmap": super::scenario::tag_id(tag),
                "name": open.name,
                "edited": app.textures.edited(open),
                "grown": open.grown(),
                "movable": open.parts.as_ref().err(),
                "images": images_json(app, tag, only),
                "sequences": sequences_json(app, tag),
            }))
        }
        m::BITMAP_IMAGE_ADD => {
            let tag = bitmap(app, p)?;
            let from = p.opt_usize("from")?;
            let (width, height) = size_of(p)?;
            let format = auto_or_format(app, tag, from.unwrap_or(0), p.opt_str("format")?, width, height)?;
            run(
                app,
                BitmapAction::AddImage {
                    tag,
                    from,
                    width,
                    height,
                    format,
                },
            )?;
            let open = &app.textures.open[&tag];
            let i = open
                .images
                .last()
                .ok_or_else(|| bad("the bitmap has no image"))?;
            Ok(json!({
                "bitmap": super::scenario::tag_id(tag),
                "image": i.index,
                "width": i.width,
                "height": i.height,
                "format": i.format,
                "images": open.images.len(),
            }))
        }
        m::BITMAP_IMAGE_RESIZE => {
            let tag = bitmap(app, p)?;
            let image = p.opt_usize("image")?.unwrap_or(0);
            let (width, height) = size_of(p)?;
            let format = auto_or_format(app, tag, image, p.opt_str("format")?, width, height)?;
            if width.is_none() && height.is_none() && format.is_none() {
                return Err(bad("give size, width, height and/or format"));
            }
            run(
                app,
                BitmapAction::Reshape {
                    tag,
                    image,
                    width,
                    height,
                    format,
                },
            )?;
            Ok(reshape_json(app, tag, image))
        }
        m::BITMAP_SEQUENCE_ADD => {
            let tag = bitmap(app, p)?;
            let first = p
                .opt_usize("first")?
                .ok_or_else(|| bad("first is required"))?;
            let count = p.opt_u64("count")?.unwrap_or(1);
            let count = u16::try_from(count).map_err(|_| bad("count: too large"))?;
            let label = p.opt_str("label")?.unwrap_or("").to_owned();
            run(
                app,
                BitmapAction::AddSequence {
                    tag,
                    first,
                    count,
                    label,
                },
            )?;
            let n = app.textures.open[&tag].sequences().len();
            Ok(json!({
                "bitmap": super::scenario::tag_id(tag),
                "sequence": n - 1,
                "sequences": sequences_json(app, tag),
            }))
        }
        m::BITMAP_SEQUENCE_SET => {
            let tag = bitmap(app, p)?;
            let sequence = p.usize("sequence")?;
            let label = p.opt_str("label")?.map(str::to_owned);
            let first = p.opt_usize("first")?;
            let count = p
                .opt_u64("count")?
                .map(|c| u16::try_from(c).map_err(|_| bad("count: too large")))
                .transpose()?;
            run(
                app,
                BitmapAction::SetSequence {
                    tag,
                    sequence,
                    label,
                    first,
                    count,
                },
            )?;
            Ok(json!({
                "bitmap": super::scenario::tag_id(tag),
                "sequence": sequence,
                "sequences": sequences_json(app, tag),
            }))
        }
        m::BITMAP_SPRITES => {
            let tag = bitmap(app, p)?;
            app.ensure_bitmap(tag).map_err(bad)?;
            let only = p.opt_usize("sequence")?;
            let n = app.textures.open[&tag].sequences().len();
            if let Some(i) = only.filter(|i| *i >= n) {
                return Err(bad(format!("sequence {i}: the bitmap has {n}")));
            }
            let list: Vec<Value> = (0..n)
                .filter(|i| only.is_none_or(|o| o == *i))
                .map(|i| {
                    let label = app.textures.open[&tag]
                        .sequence(i)
                        .map(|s| s.label())
                        .unwrap_or_default();
                    json!({"sequence": i, "label": label, "sprites": sprites_json(app, tag, i)})
                })
                .collect();
            Ok(json!({"bitmap": super::scenario::tag_id(tag), "sequences": list}))
        }
        m::BITMAP_SPRITE_ADD | m::BITMAP_SPRITE_SET => {
            let tag = bitmap(app, p)?;
            let sequence = p.usize("sequence")?;
            let sprite = if method == m::BITMAP_SPRITE_SET {
                Some(p.usize("sprite")?)
            } else {
                None
            };
            run(
                app,
                BitmapAction::SetSprite {
                    tag,
                    sequence,
                    sprite,
                    image: p.opt_usize("image")?,
                    bounds: nums::<4>(p, "bounds")?,
                    registration: nums::<2>(p, "registration")?,
                },
            )?;
            let sprites = sprites_json(app, tag, sequence);
            let sprite = sprite.unwrap_or_else(|| sprites.as_array().map_or(0, |a| a.len()) - 1);
            Ok(json!({
                "bitmap": super::scenario::tag_id(tag),
                "sequence": sequence,
                "sprite": sprite,
                "sprites": sprites,
            }))
        }
        m::BITMAP_SPRITE_REMOVE => {
            let tag = bitmap(app, p)?;
            let sequence = p.usize("sequence")?;
            let sprite = p.usize("sprite")?;
            run(
                app,
                BitmapAction::RemoveSprite {
                    tag,
                    sequence,
                    sprite,
                },
            )?;
            Ok(json!({
                "bitmap": super::scenario::tag_id(tag),
                "sequence": sequence,
                "sprites": sprites_json(app, tag, sequence),
            }))
        }
        m::BITMAP_EXPORT => {
            let tag = bitmap(app, p)?;
            let l = layer(p)?;
            let out = PathBuf::from(p.str("out")?);
            outside_git(&out)?;
            let mip = p.opt_u64("mip")?.unwrap_or(0).min(15) as u32;
            run(
                app,
                BitmapAction::Export {
                    tag,
                    layer: l,
                    mip,
                    path: out.clone(),
                },
            )?;
            let c = app.textures.open[&tag]
                .bitmap
                .layer(l)
                .map(|x| (x.canvas.width(), x.canvas.height()));
            let (w, h) = c.unwrap_or((0, 0));
            Ok(json!({
                "bitmap": super::scenario::tag_id(tag),
                "layer": layer_name(l),
                "width": (w >> mip).max(1),
                "height": (h >> mip).max(1),
                "path": out.display().to_string(),
            }))
        }
        m::BITMAP_IMPORT => {
            let tag = bitmap(app, p)?;
            let l = layer(p)?;
            let path = PathBuf::from(p.str("path")?);
            let rect = opt_rect(p)?;
            app.textures.last = None;
            run(
                app,
                BitmapAction::Import {
                    tag,
                    layer: l,
                    rect,
                    path,
                },
            )?;
            Ok(edit_result(app, tag, l))
        }
        m::BITMAP_PAINT => {
            let tag = bitmap(app, p)?;
            let l = layer(p)?;
            let points = p
                .get("points")
                .and_then(Value::as_array)
                .ok_or_else(|| bad("points: [[x, y], ...] is required"))?
                .iter()
                .map(|pt| match pt.as_array().map(Vec::as_slice) {
                    Some([x, y]) => Ok([num(x, "points")?, num(y, "points")?]),
                    _ => Err(bad("points: each is [x, y]")),
                })
                .collect::<Result<Vec<_>, _>>()?;
            let erase = p.bool("erase")?;
            let source = match p.get("source") {
                None => None,
                Some(v) => match v.as_array().map(Vec::as_slice) {
                    Some([x, y]) => Some([num(x, "source")?, num(y, "source")?]),
                    _ => return Err(bad("source: [x, y]")),
                },
            };
            let from = match p.get("from") {
                None => None,
                Some(v) if v.is_object() => Some(LayerId::new(
                    part(v, "image")?,
                    part(v, "face")?,
                    part(v, "slice")?,
                )),
                Some(_) => return Err(bad("from: {image?, face?, slice?}")),
            };
            if erase && source.is_some() {
                return Err(bad("a clone stroke copies: give source or erase, not both"));
            }
            let color = match p.get("color") {
                Some(v) => color_of(v)?,
                None if erase || source.is_some() => [0, 0, 0, 255],
                None => {
                    return Err(bad(
                        "color is required (unless erase is true or source is given)",
                    ));
                }
            };
            let size = p.opt_f32("size")?.ok_or_else(|| bad("size is required"))?;
            let d = Brush::default();
            let brush = Brush {
                size,
                hardness: p.opt_f32("hardness")?.unwrap_or(d.hardness),
                opacity: p.opt_f32("opacity")?.unwrap_or(d.opacity),
                spacing: p.opt_f32("spacing")?.unwrap_or(d.spacing),
                color,
                erase,
                channels: channels(p)?,
            };
            brush.validate().map_err(|e| bad(e.to_string()))?;
            let op = match source {
                Some(source) => BitmapOp::Clone {
                    layer: l,
                    from,
                    source,
                    points,
                    brush,
                },
                None => BitmapOp::Paint {
                    layer: l,
                    points,
                    brush,
                },
            };
            edit(app, tag, l, op)
        }
        m::BITMAP_FILL => {
            let tag = bitmap(app, p)?;
            let l = layer(p)?;
            let at = match p.get("at") {
                None => None,
                Some(v) => match v.as_array().map(Vec::as_slice) {
                    Some([x, y]) => match (x.as_u64(), y.as_u64()) {
                        (Some(x), Some(y))
                            if x <= u64::from(u32::MAX) && y <= u64::from(u32::MAX) =>
                        {
                            Some([x as u32, y as u32])
                        }
                        _ => return Err(bad("at: [x, y] whole numbers of 0 or more")),
                    },
                    _ => return Err(bad("at: [x, y]")),
                },
            };
            let rect = opt_rect(p)?;
            if at.is_none() && rect.is_none() {
                return Err(bad("a fill needs `at` (a flood) or `rect`"));
            }
            let color = color_of(p.get("color").ok_or_else(|| bad("color is required"))?)?;
            let tolerance = p.opt_f32("tolerance")?.unwrap_or(0.0);
            edit(
                app,
                tag,
                l,
                BitmapOp::Fill {
                    layer: l,
                    at,
                    rect,
                    color,
                    tolerance,
                    channels: channels(p)?,
                },
            )
        }
        m::BITMAP_ADJUST => {
            let tag = bitmap(app, p)?;
            let l = layer(p)?;
            let adjust = adjust_of(p)?;
            edit(
                app,
                tag,
                l,
                BitmapOp::Adjust {
                    layer: l,
                    adjust,
                    rect: opt_rect(p)?,
                    channels: channels(p)?,
                },
            )
        }
        m::BITMAP_ADJUST_PREVIEW => {
            if p.bool("clear")? {
                run(app, BitmapAction::Preview(None))?;
                return Ok(json!({ "showing": false }));
            }
            let tag = bitmap(app, p)?;
            let l = layer(p)?;
            let adjust = adjust_of(p)?;
            let kind = adjust.name();
            let op = BitmapOp::Adjust {
                layer: l,
                adjust,
                rect: opt_rect(p)?,
                channels: channels(p)?,
            };
            run(app, BitmapAction::Preview(Some((tag, op.clone()))))?;
            let open = &app.textures.open[&tag];
            let (after, dirty) = open.bitmap.preview(&op).map_err(|e| bad(e.to_string()))?;
            let before = &open
                .bitmap
                .layer(l)
                .ok_or_else(|| bad(format!("the bitmap has no layer {l}")))?
                .canvas;
            let means = crate::app::texture_editor::preview_means(before, &after, dirty);
            Ok(json!({
                "showing": true,
                "bitmap": super::scenario::tag_id(tag),
                "layer": layer_name(l),
                "kind": kind,
                "rect": (!dirty.is_empty()).then(|| rect_json(dirty)),
                "before": means["before"],
                "after": means["after"],
            }))
        }
        m::BITMAP_MOVE => {
            let tag = bitmap(app, p)?;
            let l = layer(p)?;
            let rect = rect_of(p.get("rect").ok_or_else(|| bad("rect is required"))?)?;
            let pair = |k: &str| -> Result<Option<[i64; 2]>, RpcError> {
                match p.get(k) {
                    None => Ok(None),
                    Some(v) => match v.as_array().map(Vec::as_slice) {
                        Some([x, y]) => match (x.as_i64(), y.as_i64()) {
                            (Some(x), Some(y)) => Ok(Some([x, y])),
                            _ => Err(bad(format!("{k}: [x, y] whole numbers"))),
                        },
                        _ => Err(bad(format!("{k}: [x, y]"))),
                    },
                }
            };
            let by = match (pair("by")?, pair("to")?) {
                (Some(by), None) => by,
                (None, Some(to)) => [to[0] - i64::from(rect.x), to[1] - i64::from(rect.y)],
                _ => return Err(bad("give by ([dx, dy]) or to ([x, y]), one of them")),
            };
            let by = [
                i32::try_from(by[0]).map_err(|_| bad("by: too far"))?,
                i32::try_from(by[1]).map_err(|_| bad("by: too far"))?,
            ];
            let fill = match p.get("fill") {
                Some(v) => color_of(v)?,
                None => [0; 4],
            };
            let mut out = edit(
                app,
                tag,
                l,
                BitmapOp::Move {
                    layer: l,
                    rect,
                    by,
                    copy: p.bool("copy")?,
                    fill,
                },
            )?;
            let bounds = app.textures.open[&tag]
                .bitmap
                .layer(l)
                .map(|x| x.canvas.bounds());
            let moved = bounds.and_then(|b| {
                bitmap_edit::place(
                    b,
                    i64::from(rect.x) + i64::from(by[0]),
                    i64::from(rect.y) + i64::from(by[1]),
                    rect.w,
                    rect.h,
                )
            });
            out["moved_to"] = moved.map_or(Value::Null, |(d, _)| rect_json(d));
            Ok(out)
        }
        m::BITMAP_SAVE => {
            let tag = bitmap(app, p)?;
            let image = p.opt_usize("image")?.unwrap_or(0);
            let package = p.opt_str("package")?.map(str::to_owned);
            let s = app
                .save_bitmap_to_package(tag, image, package.as_deref())
                .map_err(|e| err(code::REFUSED, e))?;
            Ok(json!({
                "bitmap": super::scenario::tag_id(tag),
                "image": image,
                "package": s.package,
                "patch": s.patch,
                "source": s.source,
                "width": s.width,
                "height": s.height,
            }))
        }
        m::BITMAP_RECOLOUR => {
            let said = match p.get("set") {
                Some(set) => recolour(app, set)?,
                None => Vec::new(),
            };
            app.sync_tags();
            let name = |id| app.tags.tag(id).map(|t| t.name.clone());
            let kept = app.recolours_kept().into_iter().map(|(id, how)| {
                json!({"bitmap": super::scenario::tag_id(id), "name": name(id), "recipe": how})
            });
            Ok(json!({"said": said, "pictures": kept.collect::<Vec<_>>()}))
        }
        m::BITMAP_CHANNEL_COPY => {
            let tag = bitmap(app, p)?;
            let l = layer(p)?;
            let from = p
                .opt_str("from")?
                .ok_or_else(|| bad("from is required: r, g, b, a or luma"))?;
            let from = Channel::parse(from)
                .ok_or_else(|| bad(format!("from: {from:?} is not r, g, b, a or luma")))?;
            let to = p
                .opt_str("to")?
                .ok_or_else(|| bad("to is required: letters of rgba (\"a\", \"rgb\")"))?;
            let to = Channels::parse(to).ok_or_else(|| {
                bad(format!(
                    "to: {to:?} is not letters of rgba (\"rgb\", \"a\")"
                ))
            })?;
            edit(
                app,
                tag,
                l,
                BitmapOp::CopyChannel {
                    layer: l,
                    from,
                    to,
                    rect: opt_rect(p)?,
                },
            )
        }
        m::BITMAP_TURN => {
            let tag = bitmap(app, p)?;
            let l = layer(p)?;
            let by = p.opt_str("by")?.ok_or_else(|| {
                bad("by is required: flip_horizontal, flip_vertical, quarter, half or three_quarters")
            })?;
            let turn = Turn::parse(by).ok_or_else(|| {
                bad(format!(
                    "by: {by:?} is not one of {}",
                    Turn::ALL
                        .into_iter()
                        .map(|t| t.name())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            })?;
            edit(
                app,
                tag,
                l,
                BitmapOp::Turn {
                    layer: l,
                    turn,
                    rect: opt_rect(p)?,
                },
            )
        }
        m::BITMAP_RESHAPE => {
            let tag = bitmap(app, p)?;
            let image = p.opt_usize("image")?.unwrap_or(0);
            let dim = |k: &str| -> Result<Option<u32>, RpcError> {
                p.opt_u64(k)?
                    .map(|n| u32::try_from(n).map_err(|_| bad(format!("{k}: too large"))))
                    .transpose()
            };
            let (width, height) = (dim("width")?, dim("height")?);
            let format = auto_or_format(app, tag, image, p.opt_str("format")?, width, height)?;
            if width.is_none() && height.is_none() && format.is_none() {
                return Err(bad("give width, height and/or format"));
            }
            run(
                app,
                BitmapAction::Reshape {
                    tag,
                    image,
                    width,
                    height,
                    format,
                },
            )?;
            Ok(json!({
                "bitmap": super::scenario::tag_id(tag),
                "image": image,
                "reshape": app.textures.reshape.get(&(tag, image)).map(|r| json!({
                    "width": r.width,
                    "height": r.height,
                    "format": format!("{:?}", r.format),
                })),
                "edited": app.textures.open.get(&tag).is_some_and(|o| app.textures.edited(o)),
            }))
        }
        m::BITMAP_SPANS => {
            let tag = bitmap(app, p)?;
            let l = layer(p)?;
            run(
                app,
                BitmapAction::Select {
                    tag,
                    image: l.image as usize,
                },
            )?;
            let rects: Vec<(LayerId, Rect)> = match opt_rect(p)? {
                Some(r) => vec![(l, r)],
                None => app.textures.open[&tag]
                    .bitmap
                    .layers()
                    .iter()
                    .filter(|x| x.id.image == l.image)
                    .flat_map(|x| {
                        crate::app::textures::tight_changes(x)
                            .into_iter()
                            .map(move |r| (x.id, r))
                    })
                    .collect(),
            };
            let spans = app
                .bitmap_tile_spans(tag, l.image as usize, &rects)
                .map_err(bad)?;
            let total: usize = spans.iter().map(|s| s.bytes.len()).sum();
            let mut left = 65_536usize;
            let list: Vec<Value> = spans
                .iter()
                .map(|s| {
                    let bytes = (s.bytes.len() <= left).then(|| {
                        left -= s.bytes.len();
                        hex(&s.bytes)
                    });
                    json!({ "lod": s.lod, "offset": s.offset, "len": s.bytes.len(), "bytes": bytes })
                })
                .collect();
            let write = app.textures.open[&tag]
                .images
                .get(l.image as usize)
                .map_or("none", |i| i.write_class());
            Ok(json!({
                "bitmap": super::scenario::tag_id(tag),
                "image": l.image,
                "write": write,
                "spans": list,
                "bytes": total,
            }))
        }
        m::BITMAP_PIXELS => {
            let tag = bitmap(app, p)?;
            let l = layer(p)?;
            let r = rect_of(p.get("rect").ok_or_else(|| bad("rect is required"))?)?;
            if u64::from(r.w) * u64::from(r.h) > MAX_PIXELS {
                return Err(err(
                    code::REFUSED,
                    format!(
                        "refused: {}x{} is over {MAX_PIXELS} pixels: read less",
                        r.w, r.h
                    ),
                ));
            }
            run(
                app,
                BitmapAction::Select {
                    tag,
                    image: l.image as usize,
                },
            )?;
            let open = &app.textures.open[&tag];
            let (got, rgba) = open.bitmap.pixels(l, r).map_err(|e| bad(e.to_string()))?;
            Ok(json!({
                "bitmap": super::scenario::tag_id(tag),
                "layer": layer_name(l),
                "rect": rect_json(got),
                "width": got.w,
                "height": got.h,
                "rgba": hex(&rgba),
            }))
        }
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}
