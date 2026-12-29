//! The preview: a HUD drawn as the engine places it on a 640 by 480
//! canvas, from the map's own bitmaps and the disc's fonts, with where
//! each widget landed and which pixels it covers (for the checks).

use std::collections::HashMap;
use std::io::{BufReader, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use assets::ResourceFiles;
use map::{Map, TagId};

use crate::layout::{self, Mode, SPECIAL_SHIELD};
use crate::model::{Hud, Widget, WidgetKey, WidgetKind};
use crate::place::{self, Frame, Rect, SCREEN};
use crate::state::HudState;

pub const W: u32 = SCREEN[0] as u32;
pub const H: u32 = SCREEN[1] as u32;

/// RGBA, top-left origin. A plain HUD uses 640 by 480.
#[derive(Clone)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Canvas {
    /// A dim, game-like backdrop so light HUD art reads.
    pub fn backdrop() -> Canvas {
        Self::matte(W, H)
    }

    pub(crate) fn matte(width: u32, height: u32) -> Canvas {
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&Canvas::behind(x, y));
            }
        }
        Canvas { width, height, rgba }
    }

    /// The backdrop's pixel at `(x, y)`, on any width.
    pub fn behind(x: u32, y: u32) -> [u8; 4] {
        let t = y as f32 / H as f32;
        let g = ((x / 32 + y / 32) % 2) as f32 * 4.0;
        [
            (38.0 + 20.0 * t + g) as u8,
            (46.0 + 18.0 * t + g) as u8,
            (40.0 + 8.0 * t + g) as u8,
            255,
        ]
    }
    /// Blends `c` over the pixel at `(x, y)`; `false` off the canvas or
    /// for a clear colour.
    pub fn blend(&mut self, x: i32, y: i32, c: [u8; 4]) -> bool {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 || c[3] == 0 {
            return false;
        }
        let i = ((y as u32 * self.width + x as u32) * 4) as usize;
        let a = u32::from(c[3]);
        for (d, s) in self.rgba[i..i + 3].iter_mut().zip(c) {
            *d = ((u32::from(s) * a + u32::from(*d) * (255 - a)) / 255) as u8;
        }
        true
    }
    pub fn write_png(&self, path: &Path) -> anyhow::Result<()> {
        let file = std::io::BufWriter::new(hostfs::File::create(path)?);
        let mut enc = png::Encoder::new(file, self.width, self.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()?.write_image_data(&self.rgba)?;
        Ok(())
    }
}

/// What a widget draws of its bitmap.
#[derive(Clone, Debug)]
pub struct Sprite {
    /// In HUD pixels.
    pub size: [f32; 2],
    /// The sprite's texels (`size` rounded), when its image decoded.
    pub rgba: Option<Vec<u8>>,
    pub px: [u32; 2],
    /// Why the texels are missing, or what was assumed.
    pub note: Option<String>,
}

impl Sprite {
    /// The part `[u0, u1, v0, v1]` (fractions of the sprite) of it: as a
    /// HUD shader quad draws a sprite whose texture rectangle is narrowed
    /// (`0x0022a664` takes the rectangle at EAX).
    pub fn cropped(&self, [u0, u1, v0, v1]: [f32; 4]) -> Sprite {
        let [u0, u1, v0, v1] = [u0, u1, v0, v1].map(|v| v.clamp(0.0, 1.0));
        let [pw, ph] = self.px;
        let x0 = (u0 * pw as f32).round() as u32;
        let x1 = ((u1 * pw as f32).round() as u32).max(x0);
        let y0 = (v0 * ph as f32).round() as u32;
        let y1 = ((v1 * ph as f32).round() as u32).max(y0);
        let rgba = self.rgba.as_ref().map(|rgba| {
            let mut out = Vec::with_capacity(((x1 - x0) * (y1 - y0) * 4) as usize);
            for y in y0..y1 {
                let i = ((y * pw + x0) * 4) as usize;
                out.extend_from_slice(&rgba[i..i + ((x1 - x0) * 4) as usize]);
            }
            out
        });
        let part = |n: u32, of: u32, size: f32| {
            if of == 0 {
                0.0
            } else {
                size * n as f32 / of as f32
            }
        };
        Sprite {
            size: [
                part(x1 - x0, pw, self.size[0]),
                part(y1 - y0, ph, self.size[1]),
            ],
            rgba,
            px: [x1 - x0, y1 - y0],
            note: self.note.clone(),
        }
    }
}

/// Where a widget's sprite is in its bitmap ([`sprite_at`]).
#[derive(Clone, Debug, PartialEq)]
pub struct SpriteAt {
    pub image: usize,
    /// `[u0, u1, v0, v1]` in the image.
    pub bounds: [f32; 4],
    /// In HUD pixels.
    pub size: [f32; 2],
    pub note: Option<String>,
}

/// Bitmap `b`'s sequence `seq` as a widget draws it (E `0x22ae21`): the
/// sequence's first sprite (its bounds in its image), or with no sprites
/// its first image whole; a bitmap without sequences (or a sequence out
/// of range) draws image 0.
pub fn sprite_at(b: &tags::Bitmap, seq: i8) -> Result<SpriteAt, String> {
    sprite_in(b, seq, 0)
}

/// [`sprite_at`] for the sequence's sprite `frame`. Only the first has a
/// stand-in.
fn sprite_in(b: &tags::Bitmap, seq: i8, frame: u8) -> Result<SpriteAt, String> {
    let mut note = None;
    let pick = usize::try_from(seq).ok().and_then(|s| b.sequences.get(s));
    if pick.is_none() && !b.sequences.is_empty() {
        note = Some(format!("sequence {seq} is not in the bitmap: image 0 drawn"));
    }
    let frame = usize::from(frame);
    let (image, bounds) = match pick {
        _ if frame > 0 && pick.is_none_or(|s| s.sprites.len() <= frame) => {
            return Err(format!("sequence {seq} has no picture of the digit {frame}"));
        }
        Some(s) if !s.sprites.is_empty() => {
            let p = &s.sprites[frame];
            (usize::try_from(p.image_index).unwrap_or(0), p.bounds)
        }
        Some(s) => (
            usize::try_from(s.wire.first_image).unwrap_or(0),
            [0.0, 1.0, 0.0, 1.0],
        ),
        None => (0, [0.0, 1.0, 0.0, 1.0]),
    };
    let img = b
        .images
        .get(image)
        .ok_or_else(|| format!("image {image} is not in the bitmap"))?;
    let [iw, ih, _] = img.dimensions.map(f32::from);
    Ok(SpriteAt {
        image,
        bounds,
        size: [(bounds[1] - bounds[0]) * iw, (bounds[3] - bounds[2]) * ih],
        note,
    })
}

/// The map's bitmaps, decoded once each.
pub struct Art {
    files: ResourceFiles,
    materials: crate::material::Materials,
    bitmaps: HashMap<TagId, Option<tags::Bitmap>>,
    images: HashMap<(TagId, usize), Result<(u32, u32, Vec<u8>), String>>,
}

impl Art {
    pub fn new(files: ResourceFiles) -> Self {
        Art {
            files,
            materials: Default::default(),
            bitmaps: HashMap::new(),
            images: HashMap::new(),
        }
    }

    /// Lets go of what was read. It is read again when it is next drawn.
    pub fn forget(&mut self) {
        self.materials = Default::default();
        self.bitmaps.clear();
        self.images.clear();
    }

    fn bitmap<R: Read + Seek>(&mut self, map: &mut Map<R>, id: TagId) -> Option<&tags::Bitmap> {
        self.bitmaps
            .entry(id)
            .or_insert_with(|| match tags::DecodedTag::read(map, id).ok()?.data {
                tags::TagData::Bitmap(b) => Some(*b),
                _ => None,
            })
            .as_ref()
    }

    /// Where bitmap `id`'s sequence `seq` is ([`sprite_at`]), without
    /// decoding its pixels: what the overlay stage names
    /// ([`crate::overlay`]).
    pub fn sprite_place<R: Read + Seek>(
        &mut self,
        map: &mut Map<R>,
        id: TagId,
        seq: i8,
        frame: u8,
    ) -> Result<SpriteAt, String> {
        let b = self
            .bitmap(map, id)
            .ok_or_else(|| format!("{id} is not a readable bitmap"))?;
        sprite_in(b, seq, frame)
    }

    /// Image `image` of bitmap `id` whole, decoded once: its top level's
    /// width, height and RGBA texels (straight alpha). What a renderer
    /// that names the image (the overlay stage) uploads.
    pub fn image<R: Read + Seek>(
        &mut self,
        map: &mut Map<R>,
        id: TagId,
        image: usize,
    ) -> Result<(u32, u32, &[u8]), String> {
        let img = self
            .bitmap(map, id)
            .ok_or_else(|| format!("{id} is not a readable bitmap"))?
            .images
            .get(image)
            .ok_or_else(|| format!("image {image} is not in the bitmap"))?
            .clone();
        let files = &mut self.files;
        let decoded = self.images.entry((id, image)).or_insert_with(|| {
            let d = assets::decode_image(&img, files).map_err(|e| e.to_string())?;
            let l = d
                .levels
                .into_iter()
                .find(|l| l.face == 0 && l.level == 0)
                .ok_or("no top level")?;
            let n = (l.width * l.height * 4) as usize;
            Ok((l.width, l.height, l.rgba.get(..n).ok_or("short level")?.to_vec()))
        });
        match decoded {
            Ok((w, h, rgba)) => Ok((*w, *h, rgba.as_slice())),
            Err(e) => Err(e.clone()),
        }
    }

    /// Bitmap `id`'s sequence `seq` as a widget draws it ([`sprite_at`]).
    pub fn sprite<R: Read + Seek>(
        &mut self,
        map: &mut Map<R>,
        id: TagId,
        seq: i8,
    ) -> Result<Sprite, String> {
        self.sprite_frame(map, id, seq, 0)
    }

    /// [`Art::sprite`] for the sequence's sprite `frame` ([`digit`]).
    fn sprite_frame<R: Read + Seek>(
        &mut self,
        map: &mut Map<R>,
        id: TagId,
        seq: i8,
        frame: u8,
    ) -> Result<Sprite, String> {
        let b = self
            .bitmap(map, id)
            .ok_or_else(|| format!("{id} is not a readable bitmap"))?;
        let SpriteAt {
            image,
            bounds,
            size,
            mut note,
        } = sprite_in(b, seq, frame)?;
        let px = size.map(|v| v.round().max(0.0) as u32);
        let rgba = match self.image(map, id, image) {
            Ok((w, h, rgba)) => {
                let x0 = (bounds[0] * w as f32).round() as u32;
                let y0 = (bounds[2] * h as f32).round() as u32;
                let mut out = Vec::with_capacity((px[0] * px[1] * 4) as usize);
                for y in 0..px[1] {
                    for x in 0..px[0] {
                        let (sx, sy) = ((x0 + x).min(w - 1), (y0 + y).min(h - 1));
                        let i = ((sy * w + sx) * 4) as usize;
                        out.extend_from_slice(&rgba[i..i + 4]);
                    }
                }
                Some(out)
            }
            Err(e) => {
                note = Some(format!("pixels not decoded ({e})"));
                None
            }
        };
        Ok(Sprite {
            size,
            rgba,
            px,
            note,
        })
    }
}

/// The disc's fonts by `font_table.txt` line (the engine's font index:
/// docs/extensions/game/ui-builder.md, `boot::ui_kit::preview::Fonts`).
#[derive(Clone)]
pub struct Fonts {
    pub table: Vec<String>,
    files: Arc<HashMap<String, Vec<u8>>>,
}

/// The disc image fonts were read of last: its path, size and time.
type Image = (PathBuf, u64, Option<SystemTime>);

impl Fonts {
    /// From a disc image (`/maps/fonts`) or a folder holding a `fonts`
    /// folder beside the map.
    pub fn find(map_path: &Path, in_image: bool) -> Option<Fonts> {
        if in_image {
            return Self::of_image(map_path);
        }
        let dir = map_path.parent()?.join("fonts");
        Self::from_files(|name| hostfs::read(dir.join(name)).ok())
    }
    /// Those of a disc image, rewritten once for as long as it is the same
    /// one: serving them takes most of a second, and every HUD opened asks.
    fn of_image(path: &Path) -> Option<Fonts> {
        static KEPT: Mutex<Option<(Image, Fonts)>> = Mutex::new(None);
        let meta = hostfs::metadata(path).ok()?;
        let image = (path.to_owned(), meta.len(), meta.modified().ok());
        // Held while they are read: another that asks takes the same ones.
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, fonts)) = kept.as_ref().filter(|(of, _)| *of == image) {
            return Some(fonts.clone());
        }
        let mut x = xiso::Xiso::open(BufReader::new(hostfs::File::open(path).ok()?)).ok()?;
        let entries = x.entries().ok()?;
        let fonts = Self::from_files(|name| {
            let path = format!("/maps/fonts/{name}");
            let e = entries.iter().find(|e| e.path.eq_ignore_ascii_case(&path))?.clone();
            x.read(&e).ok()
        })?;
        *kept = Some((image, fonts.clone()));
        Some(fonts)
    }

    /// From the files `read` has, by their names in the disc's `fonts`
    /// folder.
    pub fn from_files(mut read: impl FnMut(&str) -> Option<Vec<u8>>) -> Option<Fonts> {
        let table = Self::table(&read("font_table.txt")?);
        let mut files = HashMap::new();
        for name in &table {
            if let Some(bytes) = read(name) {
                files.insert(name.clone(), Self::as_served(name, bytes));
            }
        }
        Some(Fonts { table, files: Arc::new(files) })
    }
    /// The fonts as a running game serves them: `table` is
    /// `font_table.txt` and `files` each font by the name the table gives
    /// it, already as the guest reads them (the game's font rewrites
    /// applied), so patched no further. A name without a file is a line
    /// without a font.
    pub fn served(table: &[u8], files: impl IntoIterator<Item = (String, Vec<u8>)>) -> Fonts {
        Fonts { table: Self::table(table), files: Arc::new(files.into_iter().collect()) }
    }
    /// Font file `name` as the game's font rewrite serves it: the message
    /// fonts with the superbounce medals added (`font::medals`,
    /// docs/tools/hud-kit/hud-kit.md, "The medals"), and every font with the
    /// HUD's direction arrows (`font::arrows`, "Direction arrows") and
    /// the charge ring's arcs (`font::ring`, "The charge segments") and the
    /// Firefight HUD's badges, pips and lives' mark (`font::skulls`).
    fn as_served(name: &str, bytes: Vec<u8>) -> Vec<u8> {
        let bytes = font::medals::patch(name, &bytes).unwrap_or(bytes);
        let bytes = font::arrows::patch(&bytes).unwrap_or(bytes);
        let bytes = font::ring::patch(&bytes).unwrap_or(bytes);
        font::skulls::patch(&bytes).unwrap_or(bytes)
    }
    fn table(b: &[u8]) -> Vec<String> {
        String::from_utf8_lossy(b)
            .split(['\r', '\n'])
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect()
    }
    /// Engine font `index` (a line of the table, from 0), parsed: what
    /// lays a text out ([`font::layout`]) and decodes its glyphs by index
    /// ([`font::Font::glyph_by_index`]). `None` for a line the table
    /// lacks, a file not read or one that is not a font.
    pub fn font(&self, index: i16) -> Option<font::Font<'_>> {
        let name = self.table.get(usize::try_from(index).ok()?)?;
        font::Font::parse(self.files.get(name)?).ok()
    }
    /// Whether engine font `index` has a glyph of its own for UTF-16 unit
    /// `unit`, not the stand-in box it draws for a unit it lacks
    /// ([`font::Font::has_glyph`]). `None`: no such font.
    pub fn has_glyph(&self, index: i16, unit: u16) -> Option<bool> {
        Some(self.font(index)?.has_glyph(unit))
    }
    /// `text` in engine font `index`: its picture and the line height. A
    /// glyph in colour (a medal) keeps its own colours and the rest takes
    /// `colour`, as the game's font draw leaves them (S: that the engine
    /// keeps a coloured glyph's colours; docs/tools/hud-kit/hud-kit.md, "Not
    /// verified"): a pixel whose own colour is not white is drawn in it.
    pub fn render(&self, index: i16, text: &str, colour: [u8; 4]) -> Option<(font::Bitmap, i32)> {
        let f = self.font(index)?;
        let units: Vec<u16> = text.encode_utf16().collect();
        let draw = |glyph_colors| {
            font::render(
                &f,
                &units,
                font::RenderOptions {
                    color: colour,
                    glyph_colors,
                },
            )
            .ok()
        };
        let mut b = draw(false)?;
        // Only a line with a private-use glyph can hold a coloured one.
        if units.iter().any(|u| (0xe000..=0xe3ff).contains(u))
            && let Some(own) = draw(true)
            && own.rgba.len() == b.rgba.len()
        {
            for (t, o) in b.rgba.chunks_exact_mut(4).zip(own.rgba.chunks_exact(4)) {
                if o[3] != 0 && o[..3] != [255, 255, 255] {
                    t.copy_from_slice(o);
                }
            }
        }
        Some((b, f.line_height()))
    }
}

impl Fonts {
    /// `text` in engine font `index` laid out as [`Fonts::render`] draws
    /// it ([`font::layout`]), and the line height: where each glyph goes,
    /// for a renderer with its own glyph atlas.
    pub fn layout(&self, index: i16, text: &str) -> Option<(font::Layout, i32)> {
        let f = self.font(index)?;
        let units: Vec<u16> = text.encode_utf16().collect();
        Some((font::layout(&f, &units).ok()?, f.line_height()))
    }
}

/// Whether widget `w` of HUD `h` is shown, and the point it is placed
/// from (the frame's centre, with a note, when its anchor is not a
/// corner): the start of the preview's walk and the overlay's.
#[allow(clippy::too_many_arguments)]
pub(crate) fn shown_and_point<R: Read + Seek>(
    map: &mut Map<R>,
    frame: &Frame,
    mode: Mode,
    masks: [u16; 4],
    st: &HudState,
    (h, answers): (usize, &dyn Answers),
    w: &Widget,
    notes: &mut Vec<String>,
) -> (bool, Option<[f32; 2]>) {
    let shown = answers.shown(h, w).unwrap_or_else(|| {
        st.visible(w.state(), masks, answers.weapon(h))
            && (!st.gate || w.key.kind != WidgetKind::Bitmap
                || hud_kit_core::walk::target_shown(&w.bytes, &st.values(w.inputs())))
            && (!st.gate || told(map, w, st, notes))
    });
    let point = place::widget_point(frame, w.anchor(), w.offset(mode));
    let point = point.or_else(|| {
        notes.push(format!(
            "anchor {} is not a corner: drawn at the frame's centre",
            w.anchor()
        ));
        place::widget_point(frame, 4, w.offset(mode))
    });
    (shown, point)
}

/// Whether the game has something to say in a converted weapon widget: a
/// warning whose condition holds, a readout with a target.
fn told<R: Read + Seek>(map: &mut Map<R>, w: &Widget, st: &HudState, notes: &mut Vec<String>) -> bool {
    use tags::weapon_hud as weapon;
    let [kind, warning, ..] = w.inputs();
    match kind {
        weapon::WARNING => match crate::effects::warning_lows(map, w) {
            Ok(low) => st.warns(warning, low),
            Err(e) => {
                notes.push(format!("hidden: this warning cannot be read ({e})"));
                false
            }
        },
        weapon::RANGE | weapon::ELEVATION => st.values(w.inputs())[0].is_finite(),
        _ => true,
    }
}

/// The sprite of its sequence widget `w` draws, and how many of its own
/// widths it moves: a digit widget (`tags::hud_digit`) draws its place's
/// digit as that sprite, and a centred number moves with its length.
/// `None`: a digit widget with no digit at this value.
pub(crate) fn digit(w: &Widget, st: &HudState) -> Option<(u8, f32)> {
    let Some((place, pad)) = tags::hud_digit::parse(w.special()) else { return Some((0, 0.0)) };
    let [value, ..] = st.values(w.inputs());
    Some((tags::hud_digit::digit(value, place, pad)?, tags::hud_digit::centre_shift(w.special(), value)))
}

/// The fill a bitmap widget shows when it is a meter, 0 to 1: a meter
/// shader reads `hud_input1`; the shield meter (special type 5) the
/// shield, through its shader's span of the arc's gradient
/// (docs/games/h1-runtime/health.md). `None` for a widget that is not a meter.
pub(crate) fn meter_fill<R: Read + Seek>(
    map: &Map<R>,
    w: &Widget,
    st: &HudState,
    (h, answers): (usize, &dyn Answers),
) -> Option<f32> {
    if let Some(f) = answers.fill(h, w) {
        return Some(f);
    }
    if w.special() == SPECIAL_SHIELD {
        return Some(0.2156 + st.shield.clamp(0.0, 1.0) * (0.992 - 0.2156));
    }
    let shader = w
        .shader()
        .and_then(|s| map.tag(s).ok().and_then(|t| t.name.clone()))
        .unwrap_or_default();
    shader.contains("meter").then(|| st.values(w.inputs())[0])
}

/// Text colour for an unavailable material or an unshaded overlay list.
pub const TEXT_COLOUR: [u8; 4] = [140, 200, 255, 255];

/// Fallback text metrics without the disc's fonts: per character and line.
pub const FALLBACK_CHAR: [f32; 2] = [7.0, 12.0];

/// The size `text` takes in engine font `font`, as the preview places it:
/// the rendered width and the line height (or the picture's height, if
/// taller); without the disc's fonts, [`FALLBACK_CHAR`] per character.
pub fn text_size(fonts: Option<&Fonts>, font: i16, text: &str) -> [f32; 2] {
    match fonts.and_then(|f| f.render(font, text, [255; 4])) {
        Some((b, line)) => [b.width as f32, line.max(b.height as i32) as f32],
        None => [FALLBACK_CHAR[0] * text.chars().count() as f32, FALLBACK_CHAR[1]],
    }
}

/// What the game's hooks answer for a widget in place of its bytes: the
/// HUD kit's runtime answers its own widgets' gate, input, string, colour
/// and turn (docs/tools/hud-kit/hud-kit.md, "The runtime"), and its preview draws
/// them through [`draw_answered`] with the same answers. `hud` is the
/// widget's HUD's index in the list drawn. `None` keeps what the bytes
/// and the [`HudState`] say.
pub trait Answers {
    /// Whether the HUD has the held weapon's state record.
    fn weapon(&self, _hud: usize) -> bool {
        false
    }

    /// Shown or hidden, in place of the state gate.
    fn shown(&self, _hud: usize, _w: &Widget) -> Option<bool> {
        None
    }
    /// A meter's fill (`hud_input1`), 0 to 1.
    fn fill(&self, _hud: usize, _w: &Widget) -> Option<f32> {
        None
    }
    /// A text widget's text, in place of its string.
    fn text(&self, _hud: usize, _w: &Widget) -> Option<String> {
        None
    }
    /// A text widget's colour (RGBA).
    fn colour(&self, _hud: usize, _w: &Widget) -> Option<[u8; 4]> {
        None
    }
    /// The colour the text widget's bound shader gives a fully covered
    /// glyph, from the capture of its state at the draw (RGBA): what the
    /// engine shading draws text in, in place of a stand-in.
    fn shader_colour(&self, _hud: usize, _w: &Widget) -> Option<[u8; 4]> {
        None
    }
    /// A bitmap widget's turn about its centre, radians clockwise.
    fn angle(&self, _hud: usize, _w: &Widget) -> Option<f32> {
        None
    }
    /// How a bitmap widget's texels are drawn, in place of as they are.
    fn look(&self, _hud: usize, _w: &Widget) -> Option<Look> {
        None
    }
    /// The part of a bitmap widget's sprite drawn, `[u0, u1, v0, v1]` in
    /// fractions of it ([`Sprite::cropped`]).
    fn crop(&self, _hud: usize, _w: &Widget) -> Option<[f32; 4]> {
        None
    }
}

/// A bitmap widget's texels as an [`Answers::look`] draws them: alpha
/// scaled, and greyed (each texel its luma) or not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub alpha: f32,
    pub grey: bool,
}

impl Look {
    pub fn apply(self, [r, g, b, a]: [u8; 4]) -> [u8; 4] {
        let [r, g, b] = if self.grey {
            let l = (0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)).round() as u8;
            [l, l, l]
        } else {
            [r, g, b]
        };
        let a = (f32::from(a) * self.alpha.clamp(0.0, 1.0)).round() as u8;
        [r, g, b, a]
    }
}

/// No answers: every widget as its bytes say.
pub struct Retail;
impl Answers for Retail {}

/// Where one widget landed.
#[derive(Clone, Debug)]
pub struct Placed {
    /// 0 the HUD edited; 1.. the HUDs drawn with it (weapon, vehicle).
    pub hud: usize,
    pub key: WidgetKey,
    pub name: String,
    /// What holds it on a window that is not 4:3 ([`crate::shapes`]).
    pub held: canvas_fit::Anchor,
    /// The anchor point plus the offset and any effect translation.
    pub point: Option<[f32; 2]>,
    pub rect: Option<Rect>,
    /// The gate let it through (always, with the gate off).
    pub shown: bool,
    /// Drawn (shown and something to draw).
    pub drawn: bool,
    /// What it draws, for text widgets.
    pub text: Option<String>,
    /// Which screen pixels it covers with alpha above a quarter.
    pub cover: Option<Cover>,
    pub notes: Vec<String>,
}

impl Placed {
    /// What it is called in words a person reads: its number in its list
    /// where the tag gives it no name.
    pub fn called(&self) -> String {
        if !self.name.is_empty() {
            return called(&self.name);
        }
        let sort = if self.key.kind == WidgetKind::Bitmap { "Picture" } else { "Text" };
        format!("{sort} {}", self.key.index + 1)
    }
}

/// The tag's name of a widget as a person says it.
pub fn called(name: &str) -> String {
    match name {
        "frag_grenade_default" => "Frag grenade".into(),
        "plasma_grenade_default" => "Plasma grenade".into(),
        "shield_mask" => "Shield backing".into(),
        "motion_tracker_background" => "Motion tracker".into(),
        _ => {
            let words = name.replace(['_', '-', '.'], " ");
            let mut letters = words.chars();
            letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
        }
    }
}

/// A set of screen pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Cover(Vec<u64>);

impl Cover {
    pub fn new() -> Self {
        Cover(vec![0; (W * H).div_ceil(64) as usize])
    }
    pub fn set(&mut self, x: i32, y: i32) {
        if x >= 0 && y >= 0 && (x as u32) < W && (y as u32) < H {
            let i = y as usize * W as usize + x as usize;
            self.0[i / 64] |= 1 << (i % 64);
        }
    }
    pub fn count(&self) -> u32 {
        self.0.iter().map(|w| w.count_ones()).sum()
    }
    pub fn overlap(&self, o: &Cover) -> u32 {
        self.0.iter().zip(&o.0).map(|(a, b)| (a & b).count_ones()).sum()
    }
    /// The number of each of its pixels, from the top left, row by row.
    pub fn pixels(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(|(n, word)| {
            let mut left = *word;
            std::iter::from_fn(move || {
                let bit = left.trailing_zeros() as usize;
                left &= left.checked_sub(1)?;
                Some(n * 64 + bit)
            })
        })
    }
    /// [`Cover::overlap`] with `o` moved by `by`, and the box they share, in
    /// this one's pixels: left, top, right, bottom.
    pub fn meets(&self, o: &Cover, by: [i32; 2]) -> (u32, Option<Rect>) {
        let mut count = 0;
        let mut both: Option<[i32; 4]> = None;
        for n in o.pixels() {
            let [x, y] = [(n % W as usize) as i32 + by[0], (n / W as usize) as i32 + by[1]];
            if !self.has(x, y) {
                continue;
            }
            count += 1;
            let b = both.get_or_insert([x, y, x + 1, y + 1]);
            *b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
        }
        (count, both.map(whole))
    }
    /// Whether it has the pixel at `(x, y)`.
    pub fn has(&self, x: i32, y: i32) -> bool {
        if x < 0 || y < 0 || x as u32 >= W || y as u32 >= H {
            return false;
        }
        let i = y as usize * W as usize + x as usize;
        self.0[i / 64] >> (i % 64) & 1 != 0
    }
    /// The box round its pixels.
    pub fn bounds(&self) -> Option<Rect> {
        let mut out: Option<[i32; 4]> = None;
        for n in self.pixels() {
            let [x, y] = [(n % W as usize) as i32, (n / W as usize) as i32];
            let b = out.get_or_insert([x, y, x + 1, y + 1]);
            *b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
        }
        out.map(whole)
    }
    /// Adds `o`'s pixels.
    pub fn add(&mut self, o: &Cover) {
        for (a, b) in self.0.iter_mut().zip(&o.0) {
            *a |= b;
        }
    }
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|w| *w == 0)
    }
    /// Every pixel of `r` (clipped to the screen).
    pub fn rect(r: &Rect) -> Self {
        let mut c = Cover::new();
        let [x0, y0, x1, y1] = r.pixels();
        for y in y0..y1 {
            for x in x0..x1 {
                c.set(x, y);
            }
        }
        c
    }
}

fn whole([x0, y0, x1, y1]: [i32; 4]) -> Rect {
    let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(|v| v as f32);
    Rect { x0, y0, x1, y1 }
}

impl Default for Cover {
    fn default() -> Self {
        Cover::new()
    }
}

/// The drawing and where everything landed.
pub struct Picture {
    pub canvas: Canvas,
    pub placed: Vec<Placed>,
    pub frame: Frame,
    pub fonts_found: bool,
}

/// The text a text widget draws (E `0x22a871`): with flag 1 the number
/// its string names (`hud_input1`..`4`: the inputs), padded to two
/// digits with flag 2 and three with 4; flag 8 the player's name;
/// scoreboard tokens use sample values, and other string IDs stand for
/// their localized text.
pub fn widget_text(w: &Widget, string: Option<&str>, st: &HudState) -> String {
    let flags = w.flags();
    if flags & 8 != 0 {
        return "Chief".to_owned();
    }
    let name = string.unwrap_or("");
    if flags & 1 != 0 {
        let n = name
            .strip_prefix("hud_input")
            .and_then(|d| d.parse::<usize>().ok())
            .filter(|d| (1..=4).contains(d));
        let v = match n {
            Some(d) => st.values(w.inputs())[d - 1],
            None => 0.0,
        };
        let v = v.max(0.0).round() as u32;
        let pad = if flags & 4 != 0 {
            3
        } else if flags & 2 != 0 {
            2
        } else {
            1
        };
        return format!("{v:0pad$}");
    }
    // Runtime scoreboard tokens stand for short values. Measure sample
    // values in the offline preview just as we do for the player name.
    match name {
        "scoreboard_playerscore" => "12".to_owned(),
        "scoreboard_otherplayerscore" => "9".to_owned(),
        "scoreboard_timeleft" => st.clock_text().unwrap_or_else(|| "5:00".to_owned()),
        "scoreboard_variantname" => "Slayer".to_owned(),
        _ => format!("<{name}>"),
    }
}

/// The texel at `(x, y)` of a meter, as `widget_legacy_meter` leaves it:
/// full where the texture's blue is below the fill, faint elsewhere so the
/// empty part still shows in the editor.
fn meter(p: [u8; 4], fill: f32) -> [u8; 4] {
    if f32::from(p[2]) / 255.0 < fill {
        p
    } else {
        [p[0], p[1], p[2], p[3] / 5]
    }
}

/// Draws `huds` (the edited one first; the others drawn with it, as the
/// engine draws a unit's and its weapon's `nhdt`s together, E `0x1394b9`).
pub fn draw<R: Read + Seek>(
    map: &mut Map<R>,
    art: &mut Art,
    fonts: Option<&Fonts>,
    huds: &[&Hud],
    st: &HudState,
) -> Picture {
    draw_answered(map, art, fonts, huds, st, &Retail)
}

/// [`draw`], with `answers` taking the place of the bytes and the state
/// where they answer.
pub fn draw_answered<R: Read + Seek>(
    map: &mut Map<R>,
    art: &mut Art,
    fonts: Option<&Fonts>,
    huds: &[&Hud],
    st: &HudState,
    answers: &dyn Answers,
) -> Picture {
    draw_on(map, art, fonts, huds, st, answers, None)
}

/// A single view. Blend the actual shader passes over the photograph at
/// their final positions. The plain preview is already opaque, so copying
/// its pixels here would leave the checker showing through glass.
pub(crate) struct Backdrop {
    pub canvas: Canvas,
    pub window: crate::shapes::Window,
    pub pinned: bool,
}

pub(crate) fn draw_on<R: Read + Seek>(
    map: &mut Map<R>,
    art: &mut Art,
    fonts: Option<&Fonts>,
    huds: &[&Hud],
    st: &HudState,
    answers: &dyn Answers,
    backdrop: Option<Backdrop>,
) -> Picture {
    let mode: Mode = st.mode;
    let frame = Frame::for_mode(mode);
    let view = backdrop.as_ref().map(|b| (b.window, b.pinned));
    let mut canvas = backdrop.map_or_else(Canvas::backdrop, |b| b.canvas);
    let mut placed = Vec::new();
    let masks = st.masks();
    for (h, hud) in huds.iter().enumerate() {
        for w in &hud.widgets {
            let mut notes = Vec::new();
            let (shown, point) =
                shown_and_point(map, &frame, mode, masks, st, (h, answers), w, &mut notes);
            let mut p = Placed {
                hud: h,
                key: w.key,
                name: w.name.clone(),
                held: crate::shapes::held_by(w.anchor(), w.flags()),
                point,
                rect: None,
                shown,
                drawn: false,
                text: None,
                cover: None,
                notes,
            };
            if let Some((window, pinned)) = view && let Some(point) = &mut p.point {
                point[0] += crate::shapes::shift(window, mode, p.held, pinned) as f32;
            }
            match w.key.kind {
                WidgetKind::Bitmap => {
                    draw_bitmap(map, art, &mut canvas, w, st, (h, answers), &mut p)
                }
                WidgetKind::Text => {
                    draw_text(map, art, fonts, &mut canvas, w, st, (h, answers), &mut p)
                }
            }
            placed.push(p);
        }
    }
    Picture {
        canvas,
        placed,
        frame,
        fonts_found: fonts.is_some(),
    }
}

fn draw_bitmap<R: Read + Seek>(
    map: &mut Map<R>,
    art: &mut Art,
    canvas: &mut Canvas,
    w: &Widget,
    st: &HudState,
    (h, answers): (usize, &dyn Answers),
    p: &mut Placed,
) {
    let mode = st.mode;
    let Some(mut point) = p.point else { return };
    let scale = crate::effects::apply(map, w, st, &mut point, &mut p.notes);
    p.point = Some(point);
    let Some(bitmap) = w.bitmap() else {
        p.notes.push("no bitmap".into());
        return;
    };
    let digit = digit(w, st);
    let (frame, shift) = digit.unwrap_or_default();
    let sprite = match art.sprite_frame(map, bitmap, w.sequence(mode), frame) {
        Ok(s) => s,
        Err(e) => {
            p.notes.push(e);
            return;
        }
    };
    let sprite = match answers.crop(h, w) {
        Some(c) => sprite.cropped(c),
        None => sprite,
    };
    p.notes.extend(sprite.note.clone());
    let size = [sprite.size[0] * scale[0], sprite.size[1] * scale[1]];
    point[0] += shift * size[0];
    let rect = place::bitmap_rect(point, size, w.registration(mode));
    p.rect = Some(rect);
    if !p.shown || digit.is_none() {
        return;
    }
    if w.shader().is_none() {
        p.notes.push("This picture has no material".into());
        return;
    }
    let mut passes = match art.materials.bitmap(map, w, st, answers.fill(h, w)) {
        Ok(passes) if passes.is_empty() => return,
        Ok(passes) => passes,
        Err(why) => {
            p.notes.push(format!("Showing the image without its material ({why})"));
            Vec::new()
        }
    };
    let fill = if passes.is_empty() { meter_fill(map, w, st, (h, answers)) } else { None };
    let flags = w.flags();
    let [x0, y0] = [rect.x0.round() as i32, rect.y0.round() as i32];
    let [sw, sh] = sprite.px;
    let [pw, ph] = size.map(|v| v.round().max(0.0) as u32);
    if sw == 0 || sh == 0 || pw == 0 || ph == 0 {
        return;
    }
    // A turn about the sprite's centre: each pixel reads the texel turned
    // back, within the sprite's own rectangle (corners turned out of it
    // are not drawn).
    let look = answers.look(h, w);
    let turn = answers
        .angle(h, w)
        .filter(|a| *a != 0.0)
        .map(|a| (a.sin(), a.cos()));
    let mut cover = Cover::new();
    // Bound the work by the canvas, even for a very large authored scale.
    let visible = |origin: i32, len: u32, limit: u32| {
        let edge = |v: u32| (i64::from(v) - i64::from(origin)).clamp(0, i64::from(len)) as u32;
        edge(0)..edge(limit)
    };
    for y in visible(y0, ph, canvas.height) {
        for x in visible(x0, pw, canvas.width) {
            // The texel this pixel shows, before mirroring.
            let (tx, ty) = match turn {
                None => (x, y),
                Some((sin, cos)) => {
                    let (cx, cy) = (pw as f32 / 2.0, ph as f32 / 2.0);
                    let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                    let sx = cos * dx + sin * dy + cx;
                    let sy = -sin * dx + cos * dy + cy;
                    if sx < 0.0 || sy < 0.0 || sx >= pw as f32 || sy >= ph as f32 {
                        continue;
                    }
                    (sx as u32, sy as u32)
                }
            };
            // Flags bits 0 and 1 mirror the texture (0x22b29c).
            let sample = |d: u32, dst: u32, src: u32| {
                (((d as f32 + 0.5) * src as f32 / dst as f32) as u32).min(src - 1)
            };
            let (sx, sy) = (sample(tx, pw, sw), sample(ty, ph, sh));
            let sx = if flags & 1 != 0 { sw - 1 - sx } else { sx };
            let sy = if flags & 2 != 0 { sh - 1 - sy } else { sy };
            let cx = (i64::from(x0) + i64::from(x)) as i32;
            let cy = (i64::from(y0) + i64::from(y)) as i32;
            let c = match &sprite.rgba {
                Some(rgba) => {
                    let i = ((sy * sw + sx) * 4) as usize;
                    let t = [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]];
                    if !passes.is_empty() {
                        let at = (cy as usize * canvas.width as usize + cx as usize) * 4;
                        for pass in &mut passes {
                            let Some(c) = pass.shade(t) else { continue };
                            let c = look.map_or(c, |l| l.apply(c));
                            if c[3] > 64 {
                                cover.set(cx, cy);
                            }
                            pass.blend(&mut canvas.rgba[at..at + 4], c);
                        }
                        continue;
                    }
                    let t = match fill {
                        Some(f) => meter(t, f),
                        None => t,
                    };
                    look.map_or(t, |l| l.apply(t))
                }
                // No texels: a hatched stand-in of the sprite's size.
                None => {
                    if (x % 6 + y % 6) % 6 < 2 {
                        [255, 80, 200, 160]
                    } else {
                        [255, 80, 200, 40]
                    }
                }
            };
            if c[3] > 64 {
                cover.set(cx, cy);
            }
            canvas.blend(cx, cy, c);
        }
    }
    p.drawn = true;
    p.cover = Some(cover);
}

#[allow(clippy::too_many_arguments)]
fn draw_text<R: Read + Seek>(
    map: &mut Map<R>,
    art: &mut Art,
    fonts: Option<&Fonts>,
    canvas: &mut Canvas,
    w: &Widget,
    st: &HudState,
    (h, answers): (usize, &dyn Answers),
    p: &mut Placed,
) {
    let mode = st.mode;
    let Some(mut point) = p.point else { return };
    crate::effects::apply(map, w, st, &mut point, &mut p.notes);
    p.point = Some(point);
    if w.shader().is_none() {
        p.notes.push("no shader: the engine draws nothing (0x22aa2f)".into());
        return;
    }
    let Some(font) = layout::text_font(w.font(mode)) else {
        p.notes
            .push(format!("font byte {} names no font: not drawn", w.font(mode)));
        return;
    };
    let text = answers.text(h, w).unwrap_or_else(|| {
        let string = crate::model::string(map, w.string());
        widget_text(w, string.as_deref(), st)
    });
    let colour = answers.colour(h, w).or_else(|| answers.shader_colour(h, w)).unwrap_or_else(|| {
        if !p.shown {
            return TEXT_COLOUR;
        }
        art.materials.text(map, w, st).unwrap_or_else(|why| {
            p.notes.push(format!("Showing the text without its material ({why})"));
            TEXT_COLOUR
        })
    });
    let rendered = fonts.and_then(|f| f.render(font, &text, colour));
    let size = match &rendered {
        Some((b, line)) => [b.width as f32, (*line).max(b.height as i32) as f32],
        None => {
            p.notes
                .push("the disc's fonts were not found: text measured with a stand-in".into());
            [FALLBACK_CHAR[0] * text.chars().count() as f32, FALLBACK_CHAR[1]]
        }
    };
    let rect = place::text_rect(point, size, w.justification());
    p.rect = Some(rect);
    p.text = Some(text);
    if !p.shown {
        return;
    }
    let [x0, y0] = [rect.x0.round() as i32, rect.y0.round() as i32];
    let mut cover = Cover::new();
    match rendered {
        Some((b, _)) => {
            for y in 0..b.height {
                for x in 0..b.width {
                    let i = ((y * b.width + x) * 4) as usize;
                    let c = [b.rgba[i], b.rgba[i + 1], b.rgba[i + 2], b.rgba[i + 3]];
                    let (cx, cy) = (x0.saturating_add(x as i32), y0.saturating_add(y as i32));
                    if c[3] > 64 {
                        cover.set(cx, cy);
                    }
                    canvas.blend(cx, cy, c);
                }
            }
        }
        None => {
            let [rw, rh] = size.map(|v| v as i32);
            for y in 2..rh - 2 {
                for x in 0..rw {
                    if x % FALLBACK_CHAR[0] as i32 != 6 {
                        // Opaque only as the glyphs are (`c[3] > 64`).
                        if colour[3] > 64 {
                            cover.set(x0.saturating_add(x), y0.saturating_add(y));
                        }
                        canvas.blend(x0.saturating_add(x), y0.saturating_add(y), colour);
                    }
                }
            }
        }
    }
    p.drawn = true;
    p.cover = Some(cover);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An invented font: a blank record every unit maps to, with one
    /// glyph of its own for `unit`, `wide` by `high` pixels each of alpha
    /// `alpha` (over 15) in the font's ascent of 12.
    fn font_with(unit: u16, wide: u16, high: u16, alpha: u16) -> Vec<u8> {
        let mut base = vec![0; font::RECORDS_OFFSET + font::RECORD_LEN];
        let mut put = |at: usize, bytes: &[u8]| base[at..at + bytes.len()].copy_from_slice(bytes);
        put(font::HEADER_OFFSET, &font::MAGIC.to_le_bytes());
        put(font::HEADER_OFFSET + 4, &12u16.to_le_bytes());
        put(font::HEADER_OFFSET + 0xc, &1u32.to_le_bytes());
        let glyph = font::patch::Replacement {
            unit,
            width: wide,
            height: high,
            advance: wide as i16 + 1,
            x_offset: 0,
            y_offset: None,
            pixels: vec![(alpha << 12) | 0x0fff; usize::from(wide) * usize::from(high)],
        };
        font::patch::apply(&base, &[glyph]).unwrap()
    }

    #[test]
    fn covers_meet_where_one_is_moved_onto_the_other() {
        let at = |x0: f32| Cover::rect(&Rect { x0, y0: 10.0, x1: x0 + 20.0, y1: 20.0 });
        let (a, b) = (at(0.0), at(100.0));
        assert_eq!(a.bounds(), Some(Rect { x0: 0.0, y0: 10.0, x1: 20.0, y1: 20.0 }));
        assert_eq!(a.meets(&b, [0, 0]), (0, None));
        assert_eq!(a.meets(&b, [-85, 0]), (50, Some(Rect { x0: 15.0, y0: 10.0, x1: 20.0, y1: 20.0 })));
        assert_eq!(Cover::new().bounds(), None);
    }

    /// Fonts as a game serves them are found by their table line: parsed,
    /// to lay a text out and to decode a glyph by its index.
    #[test]
    fn served_fonts_are_found_by_their_table_line() {
        let a = font_with(u16::from(b'A'), 2, 2, 15);
        let fonts = Fonts::served(
            b"first\r\n\r\nthird",
            [
                ("third".to_owned(), font_with(u16::from(b'3'), 3, 1, 8)),
                ("first".to_owned(), a),
            ],
        );
        assert_eq!(fonts.table, ["first", "third"]);
        let first = fonts.font(0).unwrap();
        assert_eq!(first.header.ascent, 12);
        assert_eq!(first.glyph(u16::from(b'A')).unwrap().pixels, [0xffff; 4]);
        assert_eq!(fonts.font(1).unwrap().glyph_by_index(1).unwrap().pixels, [0x8fff; 3]);
        assert!(fonts.font(2).is_none(), "no such line");
        assert!(fonts.font(-1).is_none());
        assert_eq!(fonts.has_glyph(0, u16::from(b'Z')), Some(false), "a unit the font lacks");
        assert!(Fonts::served(b"", Vec::new()).table.is_empty());
    }
}
