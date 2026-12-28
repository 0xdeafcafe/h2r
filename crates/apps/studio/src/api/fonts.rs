//! `font.*`: the Font editor (docs/apps/studio/fonts.md) over the agent
//! API. Halo 2's fonts are packed files under `maps/fonts`, not tags; the
//! document is `app::font_edit`, which the bench window edits too.
//!
//! Every call names the fonts the same way: `disc` (a disc image or a
//! folder of font files) or `path` (one font file) chooses where they are
//! read from and pins it; without either they are the open source's.
//! `font` names the file to open; another font with unsaved edits is
//! dropped only with `discard`.

use std::path::{Path, PathBuf};

use agent_proto::RpcError;
use font::KernPair;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::font_edit::{self, Origin, SLANT, argb4444, label, parse_units};

const LIST: MethodDef = def(
    m::FONT_LIST,
    "The fonts ick reads: the open source's maps/fonts (a disc image's, a maps folder's `fonts`), or the disc image, folder or font file `disc` or `path` names (which then stays chosen). Each with its size and the font_table.txt lines (engine font ids) that name it; and the open font. Halo 2's fonts are packed files, not tags (docs/formats/font/fonts.md)",
    r#"{"disc?":"string","path?":"string"}"#,
    r#"{"origin":"{kind:disc|folder|file,path}|null","fonts":"[{name,bytes,slots}]","unavailable?":"string","open":"{name,edited,rev,saved}|null"}"#,
    "{}",
);

const READ: MethodDef = def(
    m::FONT_READ,
    "A font: its header (ascent, descent, leading, record count), kerning pairs and the glyph rows of `units` (all drawn units by default, the first 512 listed) with record index, size, advance and bearings. With `out`, a PNG: `text` laid out as the game draws it (font::render), else the first unit's bitmap",
    r#"{"font?":"string","disc?":"string","path?":"string","discard?":"boolean","units?":"string (all, A-Z, U+0020-U+007E, commas)","text?":"string","out?":"string (PNG path)","show?":"glyph (opens the first listed character in Fonts with text as Your line)","scale?":"integer (1 to 3)"}"#,
    r#"{"name":"string","origin":"{kind,path}","ascent":"integer","descent":"integer","leading":"integer","records":"integer","kerning":"[[first,second,amount]]","glyphs":"[{unit,char,index,width,height,advance,x_offset,y_offset}]","more":"integer","edited":"boolean","rev":"integer","png?":"{path,width,height}"}"#,
    r#"{"font":"conduit-13","units":"A-C"}"#,
);

const GLYPH_SET: MethodDef = def(
    m::FONT_GLYPH_SET,
    "Edit one glyph of the open font, each part one undo step: its pixels (`pixels`: width, height and a 0-255 alpha per pixel, drawn white; or `png`, its RGBA), its metrics (advance; x_offset, the bearing; y_offset, rows above the baseline to the top row) and the font's whole kerning table (`kerning`: [first, second, amount], units 1 to 255, at most 96). Alphas snap to the eight a glyph stream holds. A unit sharing its record gets one of its own; a shared record without pixels (record 0) takes metrics only after it has pixels",
    r#"{"font?":"string","disc?":"string","path?":"string","discard?":"boolean","unit":"string (one character, U+XXXX) | integer","pixels?":"{width,height,alpha:[0-255]}","png?":"string","advance?":"integer","x_offset?":"integer","y_offset?":"integer","kerning?":"[[first,second,amount]]"}"#,
    r#"{"unit":"integer","char":"string","index":"integer","width":"integer","height":"integer","advance":"integer","x_offset":"integer","y_offset":"integer","kerning":"integer","edited":"boolean","rev":"integer"}"#,
    r#"{"font":"conduit-13","unit":"A","advance":9}"#,
);

const IMPORT: MethodDef = def(
    m::FONT_IMPORT,
    "Rasterise a TTF or OTF at `size` pixels into the open font, white with coverage as alpha, on the font's baseline: the units of `range` (default all units the font draws), as one undo step. `italic` slants them (a number of pixels right per pixel up, or true for 0.2, the lean of Halo 1's HUD digits). Units the file lacks or that pass 128 pixels are left out with why. With `ttf` absent and `italic` set, the font's own glyphs of `range` are slanted instead",
    r#"{"font?":"string","disc?":"string","path?":"string","discard?":"boolean","ttf?":"string","size?":"number (4-128)","range?":"string","italic?":"number|boolean"}"#,
    r#"{"imported":"[unit]","left":"[{unit,why}]","edited":"boolean","rev":"integer"}"#,
    r#"{"font":"conduit-13","ttf":"$OUT/face.ttf","size":13,"range":"A-Z","italic":true}"#,
);

const SAVE: MethodDef = def(
    m::FONT_SAVE,
    "Write the open font, as edited, to `out`: refused over the disc image and inside a Git checkout. The game reads fonts from maps/fonts by font_table.txt line, so a folder copy of the disc takes the saved file there",
    r#"{"font?":"string","out":"string"}"#,
    r#"{"out":"string","bytes":"integer","edited":"boolean"}"#,
    r#"{"out":"$OUT/conduit-13"}"#,
);

/// The provider.
pub struct Fonts;

impl Provider for Fonts {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, READ, GLYPH_SET, IMPORT, SAVE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::FONT_LIST => list(app, &p),
            m::FONT_READ => read(app, &p),
            m::FONT_GLYPH_SET => glyph_set(app, &p),
            m::FONT_IMPORT => import(app, &p),
            m::FONT_SAVE => save(app, &p),
            _ => return None,
        })
    }
}

fn refused(why: impl Into<String>) -> RpcError {
    err(code::REFUSED, why)
}
fn invalid(why: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, why)
}

fn origin_json(o: &Origin) -> Value {
    json!({"kind": o.kind(), "path": o.path().display().to_string()})
}

/// Choose the origin `disc` or `path` names, else follow the source.
fn place(app: &mut App, p: &P) -> Result<(), RpcError> {
    if let Some(path) = p.opt_str("path")? {
        let path = PathBuf::from(path);
        if !path.is_file() {
            return Err(invalid(format!("{} is not a file", path.display())));
        }
        // Listed again each time: files come and go.
        app.font_edit.set_origin(Some(Origin::File(path)));
        app.font_edit.pinned = true;
    } else if let Some(disc) = p.opt_str("disc")? {
        let path = PathBuf::from(disc);
        if !path.exists() {
            return Err(invalid(format!("{} does not exist", path.display())));
        }
        app.font_edit.set_origin(Some(Origin::of(&path)));
        app.font_edit.pinned = true;
    } else {
        app.sync_fonts();
    }
    Ok(())
}

/// Place, then open `font` (or the one file of a `path`, or keep the open
/// font when none is named).
fn select(app: &mut App, p: &P) -> Result<(), RpcError> {
    place(app, p)?;
    let discard = p.bool("discard")?;
    let name = match p.opt_str("font")? {
        Some(n) => Some(n.to_owned()),
        None => match &app.font_edit.origin {
            Some(Origin::File(f)) => f.file_name().map(|n| n.to_string_lossy().into_owned()),
            _ => None,
        },
    };
    match name {
        Some(n) => app.font_edit.open_font(&n, discard).map_err(|e| {
            if e.contains("unsaved") { err(code::UNSAVED, e) } else { refused(e) }
        }),
        None if app.font_edit.open.is_some() => Ok(()),
        None => Err(refused("name a font (font.list lists them)")),
    }
}

fn list(app: &mut App, p: &P) -> Reply {
    place(app, p)?;
    let fe = &app.font_edit;
    let mut out = json!({
        "origin": fe.origin.as_ref().map(origin_json),
        "fonts": [],
        "open": fe.open.as_ref().map(|o| json!({
            "name": o.name,
            "edited": o.edited(),
            "rev": o.rev,
            "saved": o.saved.as_ref().map(|s| s.display().to_string()),
        })),
    });
    match &fe.list {
        Ok(l) => {
            out["fonts"] = l
                .iter()
                .map(|f| json!({"name": f.name, "bytes": f.bytes, "slots": f.slots}))
                .collect();
        }
        Err(e) => out["unavailable"] = json!(e),
    }
    Ok(out)
}

fn glyph_json(r: &font_edit::GlyphRow) -> Value {
    json!({
        "unit": r.unit,
        "char": char::from_u32(u32::from(r.unit)).map(String::from),
        "index": r.index,
        "width": r.width,
        "height": r.height,
        "advance": r.advance,
        "x_offset": r.x_offset,
        "y_offset": r.y_offset,
    })
}

fn write_png(out: &str, width: u32, height: u32, rgba: &[u8]) -> Result<Value, RpcError> {
    let path = Path::new(out);
    super::docs::outside_git(path)?;
    let png = bitmap_edit::encode_png(width, height, rgba).map_err(|e| err(code::FAILED, e.to_string()))?;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    }
    std::fs::write(path, png).map_err(|e| err(code::FAILED, format!("{out}: {e}")))?;
    Ok(json!({"path": out, "width": width, "height": height}))
}

const LISTED: usize = 512;

fn read(app: &mut App, p: &P) -> Reply {
    let show = match p.opt_str("show")? {
        None => false,
        Some("glyph") => true,
        _ => return Err(invalid("show must be glyph")),
    };
    let scale = p.opt_usize("scale")?.unwrap_or(3);
    if !(1..=3).contains(&scale) {
        return Err(invalid("scale must be 1, 2 or 3"));
    }
    select(app, p)?;
    let o = app.font_edit.open.as_ref().ok_or_else(|| refused("no font is open"))?;
    let f = o.font();
    let units = match p.opt_str("units")? {
        Some(r) => parse_units(r, &o.rows).map_err(invalid)?,
        None => o.rows.iter().map(|r| r.unit).collect(),
    };
    let rows: Vec<&font_edit::GlyphRow> = units
        .iter()
        .filter_map(|u| o.rows.iter().find(|r| r.unit == *u))
        .collect();
    let mut out = json!({
        "name": o.name,
        "origin": origin_json(&o.origin),
        "ascent": f.header.ascent,
        "descent": f.header.descent,
        "leading": f.header.leading,
        "records": f.header.glyph_count,
        "kerning": f.header.kerning.iter().map(|k| json!([k.first, k.second, k.amount])).collect::<Vec<_>>(),
        "glyphs": rows.iter().take(LISTED).map(|r| glyph_json(r)).collect::<Vec<_>>(),
        "more": rows.len().saturating_sub(LISTED),
        "edited": o.edited(),
        "rev": o.rev,
    });
    if let Some(dest) = p.opt_str("out")? {
        let png = match p.opt_str("text")? {
            Some(t) => {
                let pic = o.sample(t).map_err(refused)?;
                write_png(dest, pic.width, pic.height, &pic.rgba)?
            }
            None => {
                let u = *units.first().ok_or_else(|| invalid("name a unit or a text to draw"))?;
                let (w, h, rgba) = o.glyph_rgba(u).ok_or_else(|| refused(format!("{} has no pixels", label(u))))?;
                write_png(dest, w, h, &rgba)?
            }
        };
        out["png"] = png;
    }
    if show {
        let unit = rows.first().ok_or_else(|| invalid("choose a character this font draws"))?.unit;
        let text = p.opt_str("text")?.map(str::to_owned);
        app.open_page("fonts").map_err(refused)?;
        app.font_edit.show_glyph = Some((unit, text, scale));
    }
    Ok(out)
}

fn unit_of(p: &P) -> Result<u16, RpcError> {
    match p.get("unit") {
        Some(Value::String(s)) => match parse_units(s, &[]).map_err(invalid)?.as_slice() {
            [u] => Ok(*u),
            _ => Err(invalid("unit names one unit")),
        },
        Some(v) => v
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .ok_or_else(|| invalid("unit is one character, U+XXXX or 0 to 65535")),
        None => Err(invalid("unit is required")),
    }
}

fn opt_i16(p: &P, k: &str) -> Result<Option<i16>, RpcError> {
    p.get(k)
        .map(|v| {
            v.as_i64()
                .and_then(|n| i16::try_from(n).ok())
                .ok_or_else(|| invalid(format!("{k} is a whole number from -32768 to 32767")))
        })
        .transpose()
}

fn kern_unit(v: &Value) -> Option<u8> {
    let unit = match v {
        Value::String(s) => {
            let mut cs = s.chars();
            match (cs.next(), cs.next()) {
                (Some(c), None) => u8::try_from(u32::from(c)).ok(),
                _ => None,
            }
        }
        v => v.as_u64().and_then(|n| u8::try_from(n).ok()),
    };
    unit.filter(|u| *u != 0)
}

fn glyph_set(app: &mut App, p: &P) -> Reply {
    let unit = unit_of(p)?;
    let (advance, x, y) = (opt_i16(p, "advance")?, opt_i16(p, "x_offset")?, opt_i16(p, "y_offset")?);
    let pixels: Option<(u16, u16, Vec<u16>)> = if let Some(px) = p.get("pixels") {
        let dim = |k: &str| {
            px.get(k)
                .and_then(Value::as_u64)
                .filter(|n| (1..=128).contains(n))
                .map(|n| n as u16)
                .ok_or_else(|| invalid(format!("pixels.{k} is 1 to 128")))
        };
        let (w, h) = (dim("width")?, dim("height")?);
        let alpha = px
            .get("alpha")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("pixels.alpha is an array of 0-255"))?;
        if alpha.len() != usize::from(w) * usize::from(h) {
            return Err(invalid(format!("pixels.alpha has {} values, not {w} * {h}", alpha.len())));
        }
        let mut out = Vec::with_capacity(alpha.len());
        for a in alpha {
            let a = a
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .ok_or_else(|| invalid("pixels.alpha is an array of 0-255"))?;
            out.push(argb4444([255, 255, 255, a]));
        }
        Some((w, h, out))
    } else if let Some(png) = p.opt_str("png")? {
        let bytes = std::fs::read(png).map_err(|e| invalid(format!("{png}: {e}")))?;
        let (w, h, rgba) = bitmap_edit::decode_png(&bytes).map_err(|e| invalid(format!("{png}: {e}")))?;
        if !(1..=128).contains(&w) || !(1..=128).contains(&h) {
            return Err(invalid(format!("{png} is {w} by {h}: a glyph is 1 to 128 pixels each way")));
        }
        let px = rgba.chunks_exact(4).map(|c| argb4444([c[0], c[1], c[2], c[3]])).collect();
        Some((w as u16, h as u16, px))
    } else {
        None
    };
    let kerning = match p.get("kerning") {
        Some(k) => {
            let rows = k.as_array().ok_or_else(|| invalid("kerning is [[first, second, amount]]"))?;
            let mut pairs = Vec::with_capacity(rows.len());
            for r in rows {
                let bad = || invalid("kerning is [[first, second, amount]], units 1 to 255");
                let r = r.as_array().filter(|r| r.len() == 3).ok_or_else(bad)?;
                pairs.push(KernPair {
                    first: kern_unit(&r[0]).ok_or_else(bad)?,
                    second: kern_unit(&r[1]).ok_or_else(bad)?,
                    amount: r[2].as_i64().and_then(|n| i16::try_from(n).ok()).ok_or_else(bad)?,
                });
            }
            Some(pairs)
        }
        None => None,
    };
    if pixels.is_none() && kerning.is_none() && (advance, x, y) == (None, None, None) {
        return Err(invalid("nothing to set: give pixels, png, a metric or kerning"));
    }
    select(app, p)?;
    let o = app.font_edit.open.as_mut().ok_or_else(|| refused("no font is open"))?;
    match pixels {
        Some((w, h, px)) => {
            let metrics = if (advance, x, y) == (None, None, None) {
                None
            } else {
                let f = o.font();
                let r = f.record(f.glyph_index(unit)).map_err(|e| refused(e.to_string()))?;
                let has = f.has_glyph(unit);
                Some(font::edit::Metrics {
                    advance: advance.unwrap_or(if has { r.advance } else { w as i16 + 1 }),
                    x_offset: x.unwrap_or(if has { r.x_offset } else { 0 }),
                    y_offset: y.unwrap_or(if has { r.y_offset } else { f.header.ascent }),
                })
            };
            o.set_pixels(unit, w, h, px, metrics).map_err(refused)?;
        }
        None => o.set_metrics(unit, advance, x, y).map_err(refused)?,
    }
    if let Some(pairs) = kerning {
        o.set_kerning(&pairs).map_err(refused)?;
    }
    let f = o.font();
    let index = f.glyph_index(unit);
    let r = f.record(index).map_err(|e| refused(e.to_string()))?;
    let row = font_edit::GlyphRow {
        unit,
        index,
        width: r.width,
        height: r.height,
        advance: r.advance,
        x_offset: r.x_offset,
        y_offset: r.y_offset,
    };
    let mut out = glyph_json(&row);
    out["kerning"] = json!(f.header.kerning.len());
    out["edited"] = json!(o.edited());
    out["rev"] = json!(o.rev);
    // The window's painting starts again from the edited glyph.
    app.font_edit.painting = None;
    Ok(out)
}

fn import(app: &mut App, p: &P) -> Reply {
    let slant = match p.get("italic") {
        None => 0.0,
        Some(Value::Bool(b)) => if *b { SLANT } else { 0.0 },
        Some(v) => v
            .as_f64()
            .filter(|s| s.is_finite() && s.abs() <= 2.0)
            .map(|s| s as f32)
            .ok_or_else(|| invalid("italic is true, false or a slant from -2 to 2"))?,
    };
    let ttf = p.opt_str("ttf")?.map(str::to_owned);
    let size = p.opt_f32("size")?;
    if ttf.is_none() && slant == 0.0 {
        return Err(invalid("give ttf (and size) to import, or italic to slant the font's own glyphs"));
    }
    if ttf.is_some() && size.is_none() {
        return Err(invalid("size is required with ttf"));
    }
    select(app, p)?;
    let o = app.font_edit.open.as_mut().ok_or_else(|| refused("no font is open"))?;
    let units = parse_units(p.opt_str("range")?.unwrap_or("all"), &o.rows).map_err(invalid)?;
    let (imported, left) = match ttf {
        Some(path) => {
            let bytes = std::fs::read(&path).map_err(|e| invalid(format!("{path}: {e}")))?;
            o.import(&bytes, size.unwrap_or(13.0), &units, slant).map_err(refused)?
        }
        None => {
            let drawn: Vec<u16> = units.iter().copied().filter(|u| o.glyph_rgba(*u).is_some()).collect();
            o.italic(&units, slant).map_err(refused)?;
            (drawn, Vec::new())
        }
    };
    let out = json!({
        "imported": imported,
        "left": left.iter().map(|(u, why)| json!({"unit": u, "why": why})).collect::<Vec<_>>(),
        "edited": o.edited(),
        "rev": o.rev,
    });
    app.font_edit.painting = None;
    Ok(out)
}

fn save(app: &mut App, p: &P) -> Reply {
    let out = PathBuf::from(p.str("out")?);
    let o = app.font_edit.open.as_mut().ok_or_else(|| refused("no font is open: font.read opens one"))?;
    if let Some(name) = p.opt_str("font")?
        && !o.name.eq_ignore_ascii_case(name)
    {
        return Err(refused(format!("{name} is not the open font ({})", o.name)));
    }
    o.save(&out).map_err(refused)?;
    Ok(json!({"out": out.display().to_string(), "bytes": o.bytes.len(), "edited": o.edited()}))
}

#[cfg(test)]
mod tests;
