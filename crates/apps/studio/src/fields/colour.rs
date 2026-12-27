//! A tag's colour fields (docs/apps/studio/rich-editors.md, "Colours"):
//! the forms they are stored in, and the kit's colour field over them
//! ([`edit`]).
//!
//! A colour field is one with a colour `view=` word, or a three-float
//! field whose name says colour (`registry::Hint::Colour`, shown as
//! `rgb`). The words name the stored form ([`form`]); [`decode`] and
//! [`encode`] go between the stored bytes and a [`Colour`]. The packed
//! forms without alpha keep their top byte as it is. Whether the numbers
//! are the screen's or light is the field's to say ([`kept`]).
//!
//! Every write is a same-length byte write through `TagDoc` with the
//! field panel's merge key, so a drag is one undo step. `tag.set` takes
//! `"#aarrggbb"` or `{rgba, intensity?}` ([`from_json`]), `tag.data` rows
//! carry [`row_json`] and `tag.colours` lists them.

use dear_imgui_rs::Ui;
use map::TagId;
use serde_json::{Value, json};
use tags::registry::{Field, FieldView, Hint, Kind};

use super::{Cx, Row};
use crate::app::{Action, TagAction, TagDoc};
use crate::ui::kit::colour::{Colour as Picked, ColourField, Kept};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::tokens::space;

/// Recent colours kept, newest first.
pub const RECENT: usize = 24;

/// A colour as the picker holds it: red, green, blue and alpha in 0 to 1
/// (alpha 1 for a form without it), and for `hdr_rgb` the intensity the
/// colour is multiplied by when stored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour {
    pub rgba: [f32; 4],
    pub intensity: Option<f32>,
}

impl Colour {
    /// The colour at intensity `intensity` (`None` for every form but
    /// `hdr_rgb`).
    pub fn new(rgba: [f32; 4], intensity: Option<f32>) -> Colour {
        Colour { rgba, intensity }
    }
}

/// The form a field's colour is stored in: its colour `view=` word, else
/// `rgb` for a three-float field whose name says colour (the name match
/// kept from before the words). `None` for a field that is not a colour.
pub fn form(f: &Field) -> Option<FieldView> {
    if f.reserved {
        return None;
    }
    match (f.view, &f.kind) {
        (Some(v), _) if v.is_colour() => Some(v),
        (
            None,
            Kind::Float {
                count: 3,
                hint: Hint::Colour,
            },
        ) => Some(FieldView::Rgb),
        _ => None,
    }
}

/// How the field got its colour form: `view` (a definition word) or
/// `name` (the name match).
pub fn source(f: &Field) -> &'static str {
    if f.view.is_some() { "view" } else { "name" }
}

/// Whether the form stores alpha.
pub fn has_alpha(form: FieldView) -> bool {
    matches!(form, FieldView::Argb | FieldView::Argb8)
}

/// How many times stronger than white a picked colour of a form that has
/// strength can be made. One already stronger keeps what it has.
pub(crate) const STRONGEST: f32 = 16.0;

/// How strong a colour of `form` can be.
pub(crate) fn most(form: FieldView) -> f32 {
    if form == FieldView::HdrRgb { STRONGEST } else { 1.0 }
}

/// How a field's numbers are kept. The game's own tags hold what the screen
/// is sent; a definition whose words say its colour is linear (the cloud
/// layer's light) holds light.
pub(crate) fn kept(f: &Field) -> Kept {
    if f.doc.as_deref().is_some_and(|says| says.contains("linear")) { Kept::Light } else { Kept::Screen }
}

/// The four numbers `bytes` hold in `form`, as they are: an `hdr_rgb` is not
/// split.
fn raw(form: FieldView, bytes: &[u8]) -> [f32; 4] {
    match form {
        FieldView::Rgb | FieldView::HdrRgb => [f32_at(bytes, 0), f32_at(bytes, 1), f32_at(bytes, 2), 1.0],
        _ => decode(form, bytes).rgba,
    }
}

/// The colour `bytes` hold in `form`, as a person picks one
/// ([`kit::colour`]).
///
/// [`kit::colour`]: crate::ui::kit::colour
pub(crate) fn seen(form: FieldView, kept: Kept, bytes: &[u8]) -> Picked {
    kept.read(raw(form, bytes))
}

/// The bytes a picked colour is in `form`, over the `old` ones. The colour
/// they already are leaves them to the bit, and a form with no alpha keeps
/// the byte it has there.
pub(crate) fn stored(form: FieldView, kept: Kept, c: Picked, old: &[u8]) -> Vec<u8> {
    let was = seen(form, kept, old);
    let c = Picked { alpha: if has_alpha(form) { c.alpha } else { was.alpha }, ..c };
    if c == was {
        return old.to_vec();
    }
    encode(form, Colour::new(kept.put(raw(form, old), c), None), old)
}

/// The bytes a form takes.
pub fn width(form: FieldView) -> usize {
    match form {
        FieldView::Rgb | FieldView::HdrRgb => 12,
        FieldView::Argb => 16,
        _ => 4,
    }
}

fn f32_at(b: &[u8], i: usize) -> f32 {
    f32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]])
}

fn u32_at(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// A channel as a byte: rounded, clamped to 0 to 1.
fn byte(x: f32) -> u32 {
    let x = if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) };
    (x * 255.0).round() as u32
}

/// The colour `bytes` hold in `form`. An `hdr_rgb` value is split into a
/// colour at intensity 1 and the intensity: its largest channel when that
/// is above 1, else 1.
pub fn decode(form: FieldView, bytes: &[u8]) -> Colour {
    match form {
        FieldView::Rgb => Colour::new(
            [f32_at(bytes, 0), f32_at(bytes, 1), f32_at(bytes, 2), 1.0],
            None,
        ),
        FieldView::HdrRgb => {
            let [r, g, b] = [f32_at(bytes, 0), f32_at(bytes, 1), f32_at(bytes, 2)];
            let top = r.max(g).max(b);
            let i = if top > 1.0 { top } else { 1.0 };
            Colour::new([r / i, g / i, b / i, 1.0], Some(i))
        }
        FieldView::Argb => Colour::new(
            [
                f32_at(bytes, 1),
                f32_at(bytes, 2),
                f32_at(bytes, 3),
                f32_at(bytes, 0),
            ],
            None,
        ),
        _ => {
            let v = u32_at(bytes);
            let ch = |shift: u32| ((v >> shift) & 0xff) as f32 / 255.0;
            let a = if form == FieldView::Argb8 {
                ch(24)
            } else {
                1.0
            };
            Colour::new([ch(16), ch(8), ch(0), a], None)
        }
    }
}

/// Decode the same packed word for the hex picker and curve stops.
pub(super) fn unpack_argb(word: u32) -> [f32; 4] {
    decode(FieldView::Argb8, &word.to_le_bytes()).rgba
}

/// Packed ARGB shared by the picker, hex display and gradient stops.
pub(super) fn packed_argb([r, g, b, a]: [f32; 4]) -> u32 {
    byte(a) << 24 | byte(r) << 16 | byte(g) << 8 | byte(b)
}

/// The bytes `c` is stored as in `form`. `old` is the field's bytes now:
/// a packed form without alpha keeps its top byte. Float forms store the
/// channels as given (`hdr_rgb` times the intensity); byte forms round.
pub fn encode(form: FieldView, c: Colour, old: &[u8]) -> Vec<u8> {
    let [r, g, b, a] = c.rgba;
    let floats = |v: &[f32]| -> Vec<u8> { v.iter().flat_map(|x| x.to_le_bytes()).collect() };
    match form {
        FieldView::Rgb => floats(&[r, g, b]),
        FieldView::HdrRgb => {
            let i = c.intensity.unwrap_or(1.0);
            floats(&[r * i, g * i, b * i])
        }
        FieldView::Argb => floats(&[a, r, g, b]),
        _ => {
            let top = match form {
                FieldView::Argb8 => byte(a),
                _ => old.get(3).copied().map_or(0, u32::from),
            };
            (top << 24 | byte(r) << 16 | byte(g) << 8 | byte(b))
                .to_le_bytes()
                .to_vec()
        }
    }
}

/// `c` as `form` holds it: after quantisation for a byte form, alpha 1
/// for a form without alpha, intensity only for `hdr_rgb`.
pub fn held(form: FieldView, c: Colour) -> Colour {
    let mut c = c;
    if !has_alpha(form) {
        c.rgba[3] = 1.0;
    }
    c.intensity = match form {
        FieldView::HdrRgb => Some(c.intensity.unwrap_or(1.0)),
        _ => None,
    };
    match form {
        FieldView::Rgb8 | FieldView::Argb8 | FieldView::Xrgb8 => {
            decode(form, &encode(form, c, &[0; 4]))
        }
        _ => c,
    }
}

/// `#aarrggbb` of a colour (alpha `ff` for a form without it; an
/// `hdr_rgb` colour at intensity 1).
pub fn hex(c: Colour) -> String {
    format!("#{:08x}", packed_argb(c.rgba))
}

/// The red, green, blue and alpha of `#rrggbb` or `#aarrggbb` (the `#`
/// optional; alpha 1 when left out).
pub fn parse_hex(text: &str) -> Option<[f32; 4]> {
    parse_word(text).map(unpack_argb)
}

/// The same alpha-first convention for tag values and curve stops.
pub(crate) fn parse_word(text: &str) -> Option<u32> {
    let t = text.trim();
    let t = t.strip_prefix('#').unwrap_or(t);
    if !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(t, 16).ok()?;
    match t.len() {
        6 => Some(v | 0xff00_0000),
        8 => Some(v),
        _ => None,
    }
}

/// A pasted hex colour in `form`, over the field's colour now: alpha is
/// dropped for a form without it, and an `hdr_rgb` field keeps its
/// intensity.
pub fn paste(form: FieldView, text: &str, now: Colour) -> Option<Colour> {
    let rgba = parse_hex(text)?;
    Some(held(form, Colour::new(rgba, now.intensity)))
}

/// The `colour` key of a `tag.data` row: `{form, by, hex, rgba,
/// intensity?}`.
pub fn colour_json(form: FieldView, by: &str, c: Colour) -> Value {
    let mut out = json!({
        "form": form.word(),
        "by": by,
        "hex": hex(c),
        "rgba": c.rgba,
    });
    if let Some(i) = c.intensity {
        out["intensity"] = json!(i);
    }
    out
}

/// The `colour` key of the row of `f` at `address`, or `None` when `f` is
/// not a colour field or its bytes do not read.
pub fn row_json(doc: &TagDoc, tag: TagId, address: u32, f: &Field) -> Option<Value> {
    let form = form(f)?;
    let bytes = doc.read(tag, address, width(form) as u32)?;
    Some(colour_json(form, source(f), decode(form, &bytes)))
}

/// The bytes a `tag.set` value writes to a colour field: `"#aarrggbb"`
/// (or `#rrggbb`) or `{rgba: [r, g, b, a], intensity?}`. `Ok(None)` for
/// any other value (numbers go the plain way). Alpha is ignored by a form
/// without it; channels outside 0 to 1 and an intensity on a form
/// without one are refused by name.
pub fn from_json(form: FieldView, v: &Value, old: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let now = decode(form, old);
    let c = match v {
        Value::String(s) => paste(form, s, now)
            .ok_or_else(|| format!("{s:?} is not a hex colour (#aarrggbb or #rrggbb)"))?,
        Value::Object(o) => {
            let list = o
                .get("rgba")
                .and_then(Value::as_array)
                .filter(|a| a.len() == 4)
                .ok_or("rgba: four numbers, red, green, blue and alpha")?;
            let mut rgba = [0f32; 4];
            for (k, x) in list.iter().enumerate() {
                let x = x
                    .as_f64()
                    .filter(|x| x.is_finite())
                    .ok_or("rgba: four numbers, red, green, blue and alpha")?
                    as f32;
                if !(0.0..=1.0).contains(&x) {
                    return Err(format!("rgba: {x} is outside 0 to 1"));
                }
                rgba[k] = x;
            }
            let intensity = match o.get("intensity") {
                None => now.intensity,
                Some(_) if form != FieldView::HdrRgb => {
                    return Err(format!(
                        "intensity: only an hdr_rgb colour has one, this is {}",
                        form.word()
                    ));
                }
                Some(x) => Some(
                    x.as_f64()
                        .filter(|x| x.is_finite() && *x >= 0.0)
                        .ok_or("intensity: a number, 0 or more")? as f32,
                ),
            };
            held(form, Colour::new(rgba, intensity))
        }
        _ => return Ok(None),
    };
    Ok(Some(encode(form, c, old)))
}

/// Remember `hex` (as [`to_remember`] writes one) as the newest recent colour (once, at most [`RECENT`]).
pub fn remember(recent: &mut Vec<String>, hex: &str) {
    recent.retain(|h| h != hex);
    recent.insert(0, hex.to_owned());
    recent.truncate(RECENT);
}

/// A picked colour as [`Settings::recent_colours`] keeps it: `#aarrggbb`,
/// and ` x2.5` after one that is so many times as strong as white.
pub(crate) fn to_remember(c: Picked) -> String {
    let [r, g, b] = c.shown;
    let mut text = format!("#{:08x}", packed_argb([r, g, b, c.alpha]));
    if c.strength > 1.0 {
        text.push_str(&format!(" x{}", c.strength));
    }
    text
}

/// The colour [`to_remember`] wrote.
pub(crate) fn remembered(text: &str) -> Option<Picked> {
    let (hex, strength) = match text.split_once(" x") {
        Some((hex, strength)) => (hex, strength.parse::<f32>().ok().filter(|s| s.is_finite() && *s >= 1.0)?),
        None => (text, 1.0),
    };
    let [r, g, b, alpha] = parse_hex(hex)?;
    Some(Picked { shown: [r, g, b], strength, alpha })
}

/// How many times as strong as white the field of a colour lets it be.
fn strongest(form: FieldView, bytes: &[u8]) -> f32 {
    most(form).max(Kept::Screen.read(raw(form, bytes)).strength)
}

/// The numbers the field of a colour has after its hex, in their order, by
/// the names they are drawn under: the row's parts after the colour itself.
pub(super) fn numbers(form: FieldView, bytes: &[u8]) -> Vec<&'static str> {
    let shown = [(strongest(form, bytes) > 1.0, "##colour-strength"), (has_alpha(form), "##colour-alpha")];
    shown.into_iter().filter(|(on, _)| *on).map(|(_, id)| id).collect()
}

/// The kit's field over a colour a tag keeps in `form`. The bytes to write
/// when it changed, and whether the change is over. How strong a colour is
/// is the same either way it is kept.
pub(super) fn edit(ui: &Ui, field: ColourField<'_>, form: FieldView, bytes: &[u8]) -> (Option<Vec<u8>>, bool) {
    let was = raw(form, bytes);
    let field = field.strong(strongest(form, bytes));
    let mut now = was;
    let hit = if has_alpha(form) {
        field.show(ui, &mut now)
    } else {
        let [r, g, b, a] = was;
        let mut rgb = [r, g, b];
        let hit = field.show(ui, &mut rgb);
        now = [rgb[0], rgb[1], rgb[2], a];
        hit
    };
    let wrote = hit.changed.then(|| encode(form, Colour::new(now, None), bytes)).filter(|new| new != bytes);
    (wrote, hit.done)
}

/// The row's own field for a colour: the kit's, with an `hdr_rgb` colour's
/// strength, and how much there is of one that has it.
pub(super) fn row(cx: &mut Cx<'_, '_>, r: &Row, b: &[u8]) {
    let f = r.field;
    let Some(form) = form(f) else {
        return;
    };
    let facts = format!("{}\n{}", cx.facts(r), super::rich::stored_form(form));
    let opens = cx.form && r.read_only.is_none() && cx.st.cursor.entering(r.address);
    let field = ColourField::new("colour", super::rows::tip(r, &facts), cx.value_width().max(1.0), kept(f))
        .change(cx.change(r))
        .off(r.read_only)
        .opens(opens);
    let (wrote, done) = edit(cx.ui, field, form, b);
    // The numbers stand one after another, the last one drawn last.
    let count = numbers(form, b).len();
    let [x, y] = cx.ui.item_rect_min();
    for n in 0..count {
        let back = (count - 1 - n) as f32 * (ColourField::NUMBER + space::ICON);
        cx.part(r, n + 1, [x - back, y], ColourField::NUMBER);
    }
    if let Some(bytes) = wrote {
        cx.write(r.address, bytes, &f.name);
    }
    if done {
        cx.actions.push(Action::Tag(TagAction::Seal));
    }
}

/// A colour's own rows of the row menu: its hex, copied and pasted.
pub(super) fn menu_rows(cx: &mut Cx<'_, '_>, r: &Row) {
    let ui = cx.ui;
    let f = r.field;
    let Some(form) = form(f) else { return };
    let Some(b) = cx.doc.read(cx.tag, r.address, f.kind.width()) else { return };
    let c = decode(form, &b);
    if MenuRow::new("colour-copy", &format!("Copy {}", hex(c))).does("Copies the colour, for another colour").icon(Icon::Colour).show(ui) {
        let mut s = cx.st.settings.clone();
        s.colour_clip = hex(c);
        cx.st.set_settings(s);
    }
    let clip = cx.st.settings.colour_clip.clone();
    let pasted = paste(form, &clip, c);
    let why = r.read_only.or(pasted.is_none().then_some("Copy a colour first"));
    let words = if pasted.is_some() { format!("Paste {clip}") } else { "Paste colour".to_owned() };
    if MenuRow::new("colour-paste", &words).does("Puts the copied colour here").icon(Icon::Paste).off(why).show(ui)
        && let Some(p) = pasted
    {
        cx.write(r.address, encode(form, p, &b), &f.name);
        cx.actions.push(Action::Tag(TagAction::Seal));
        let mut s = cx.st.settings.clone();
        remember(&mut s.recent_colours, &hex(p));
        cx.st.set_settings(s);
    }
}

#[cfg(test)]
mod tests;
