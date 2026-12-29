//! The Textures tool on the app (docs/tools/mesh-edit/modeling.md, "Texture
//! editing"): the open map's bitmaps decoded into `bitmap-edit` canvases,
//! the edits made to them with undo, and PNG in and out.
//!
//! A bitmap is decoded when it is first selected or named
//! (`assets::decode_image`, every face and depth slice at mip 0) and kept,
//! with its edits, until another map opens. Edits stay in the editor until
//! a save: the map's save ([`App::push_bitmap_changes`] runs first) encodes
//! what changed (`assets::write`, docs/tools/mesh-edit/modeling.md, "Texture
//! editing") and hands it to the scenario session, which writes it with the
//! map: bytes patched in place for pixels in this map, new raw blocks for
//! pixels in a shared cache or for a new size or format.
//!
//! Every edit is an [`Action::Bitmap`], dispatched by the window and
//! performed by the API alike. A drag in the canvas is `StrokeBegin`,
//! `StrokeTo` and `StrokeEnd`: many touched rectangles (each a dirty
//! rectangle for the live preview and the later live push), one undo step.
//! The undo stack is across bitmaps: `history` names which bitmap each step
//! belongs to, and whether it changed pixels or the bitmap's shape (an
//! image added, an image resized, a sequence added). Each step is numbered
//! among the steps of its bitmap's document (`TagDoc::next_step`), so a
//! bitmap's tab undoes its own in the order they were made beside the
//! bitmap's own writes (docs/apps/studio/studio-flow.md, "Shared patterns").
//!
//! A bitmap that gained images or sequences no longer fits where it is
//! stored: the save writes the whole tag again at the end of the metadata
//! and points its index entry there (`tags::bitmap_grow`,
//! `scenario_edit::TagMove`, docs/tools/mesh-edit/modeling.md, "Adding images"),
//! with every image record's writes made in the new copy.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use assets::encode::{Dirty, PixelRect, Planes, Span};
use assets::write::{Class, Edit, Reshape, plan_image};
use bitmap_edit::{
    Applied, Bitmap, BitmapOp, Brush, Canvas, Channels, LayerId, Rect, decode_png,
    encode_png, place, resample, resample_part,
};
use map::TagId;
use scenario_edit::{GeometryChanges, MapSource as EditSource, MovedRaw, RawAppend, RawPatch, TagMove};
use tags::bitmap_grow::{self, IMAGE_LEN, Parts, Sequence, SpriteView};
use tags::{PixelFormat, TagData};

use super::{App, tag_api};
use super::model_view::wrap_paint::{Repaint, Repainted};
use super::modeling::ModelAction;
use super::side_reads::{Kind, Then, Want};
use super::texture_editor::Clip;

/// A picture that is painted at another size than the map has it.
struct OwnSize {
    canvas: bitmap_edit::Canvas,
    /// It is not in a package as it is.
    made: bool,
}
/// The 256 ways a `P8Bump` picture's numbers stand for ([`App::bump_table`]).
/// Its canvas has those, and what it is written by has the table.
pub(crate) use ::workspace::bumps::Table as BumpTable;

/// Why a picture that was painted with the faces of a model can't be stepped
/// from its own page: the model's next step is another.
pub(crate) fn on_the_model(undo: bool) -> &'static str {
    if undo {
        "This was painted when its faces were moved, and the model was changed since. Take it back on the model's page"
    } else {
        "This was painted when its faces were moved, and the model has another step to redo first. Redo it on the model's page"
    }
}

/// Why an export is refused inside a Git checkout.
#[cfg(feature = "native")]
const GIT_REFUSAL: &str =
    "maps and renders from your disc stay out of repositories; pick a path outside it";

/// The canvas tools (docs/apps/studio/texture-editor.md, the keys: B, E, S, G,
/// I, M; the selection is a rectangle that fill, adjust, import, channel
/// copy and the turns are limited to, and whose pixels move, copy and
/// paste). With a brush, the eraser or the clone,
/// Shift+click is a straight stroke from the last point painted
/// ([`BitmapAction::Line`]); the clone tool's source is a click with Alt
/// held (`Textures::clone_source`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaintTool {
    #[default]
    Brush,
    Eraser,
    /// The brush, copying from [`Textures::clone_source`].
    Clone,
    Fill,
    Eyedropper,
    Select,
}

impl PaintTool {
    pub const ALL: [PaintTool; 6] = [
        PaintTool::Brush,
        PaintTool::Eraser,
        PaintTool::Clone,
        PaintTool::Fill,
        PaintTool::Eyedropper,
        PaintTool::Select,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PaintTool::Brush => "Brush",
            PaintTool::Eraser => "Eraser",
            PaintTool::Clone => "Clone",
            PaintTool::Fill => "Fill",
            PaintTool::Eyedropper => "Eyedropper",
            PaintTool::Select => "Select",
        }
    }
}

/// One image of a bitmap tag, as it was read.
#[derive(Clone, Debug)]
pub struct ImageInfo {
    pub index: usize,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub format: String,
    /// `D2`, `D3` or `Cube`.
    pub kind: String,
    pub mips: u16,
    /// Where LOD 0's pixels are: `local`, `shared`, `mainmenu`...
    pub pixels: String,
    pub layers: Vec<LayerId>,
    /// Why it cannot be edited, or `None`.
    pub locked: Option<String>,
    /// Why it could not be decoded, or `None`.
    pub error: Option<String>,
    /// The image record as the map has it: what its write is planned from.
    /// For an added image, the record it starts as.
    pub source: Option<tags::Image>,
    /// `Some` for an image added in Studio, not yet in the file.
    pub added: Option<Added>,
}

/// An image added in Studio: the image it was made from and its record
/// (`tags::bitmap_grow::added_image`, at the size and format asked).
#[derive(Clone, Debug)]
pub struct Added {
    pub from: usize,
    pub record: Vec<u8>,
}

impl ImageInfo {
    /// How saving the image would write: `none` (read only), `in_place`
    /// (every stored LOD is in this map), `appended` (a LOD in a shared
    /// cache is copied into this map) or `new` (an added image: written
    /// whole, its record in the moved tag).
    pub fn write_class(&self) -> &'static str {
        if self.locked.is_some() || self.error.is_some() {
            return "none";
        }
        if self.added.is_some() {
            return "new";
        }
        let shared = self.source.as_ref().is_some_and(|i| {
            i.lods
                .iter()
                .flatten()
                .any(|r| r.pointer.file != map::ResourceFile::Local)
        });
        let class = if shared {
            Class::Appended
        } else {
            Class::InPlace
        };
        class.name()
    }
}

/// A bitmap tag opened for editing.
pub struct OpenBitmap {
    pub tag: TagId,
    pub name: String,
    pub images: Vec<ImageInfo>,
    pub bitmap: Bitmap,
    /// The virtual address of the tag's first `BitmapImage` record.
    pub images_at: u32,
    /// The tag's records as stored, which a save that moves it lays out
    /// again, or why it cannot move (`tags::bitmap_grow::Parts::split`).
    pub parts: Result<Parts, String>,
    /// Sequences added in Studio, after the tag's own.
    pub new_sequences: Vec<Sequence>,
    /// The tag's sequences as stored, so an edit to one (its label, range
    /// or sprites) is known by comparison.
    pub stored_sequences: Vec<Sequence>,
    /// What the tag says it is used for (`bitmap_preview::USAGES`).
    pub usage: Option<u16>,
    /// The images whose small copy for far away another picture of the map
    /// has too (`tags::low_detail_places`).
    pub far_shared: Vec<usize>,
}

/// Bitmap `tag` of `source`, named `name`, every image decoded. Touches no
/// app state, so a worker can run it (`app::side_reads`).
/// The bumps of a `P8Bump` image are read as the directions its numbers stand
/// for in `table`; without one they are shown and not edited.
pub(super) fn read_bitmap(source: &EditSource, tag: TagId, name: String, table: Option<&BumpTable>) -> Result<OpenBitmap, String> {
    let mut map = source.open().map_err(|e| e.to_string())?;
    let mut files = assets::ResourceFiles::new();
    scenario_edit::scene::set_resource_files(&mut files, source).map_err(|e| e.to_string())?;
    let decoded = tags::DecodedTag::read(&mut map, tag).map_err(|e| e.to_string())?;
    let TagData::Bitmap(b) = decoded.data else {
        return Err(format!("{name} is not a bitmap"));
    };
    let parts = (|| {
        let address = map
            .tag(tag)
            .ok()
            .and_then(|t| t.location)
            .map(|l| l.address)
            .ok_or_else(|| "it has no payload".to_owned())?;
        let bytes = map.read_tag_bytes(tag).map_err(|e| e.to_string())?;
        Parts::split(&bytes, address)
    })()
    .map_err(|why| format!("{name} cannot be laid out again: {why}"));
    let usage = map.read_tag_bytes(tag).ok().and_then(|b| Some(u16::from_le_bytes([*b.get(4)?, *b.get(5)?])));
    let mut bitmap = Bitmap::new();
    let mut images = Vec::new();
    for (i, img) in b.images.iter().enumerate() {
        let mut info = ImageInfo {
            index: i,
            width: u32::from(img.dimensions[0]),
            height: u32::from(img.dimensions[1]),
            depth: u32::from(img.dimensions[2]).max(1),
            format: format!("{:?}", img.format),
            kind: format!("{:?}", img.kind),
            mips: img.mip_count,
            pixels: img.lods.iter().flatten().next().map_or_else(
                || "none".to_owned(),
                |r| format!("{:?}", r.pointer.file).to_lowercase(),
            ),
            layers: Vec::new(),
            locked: locked_reason(img.format, table.is_some()),
            error: None,
            source: Some(img.clone()),
            added: None,
        };
        match assets::decode_image(img, &mut files) {
            Err(e) => info.error = Some(e.to_string()),
            Ok(d) => {
                if d.lod != 0 && info.locked.is_none() {
                    info.locked = Some(format!(
                        "only a lower mip (LOD {}) of the image is stored in this map",
                        d.lod
                    ));
                }
                for l in d.levels.iter().filter(|l| l.level == 0) {
                    let plane = l.width as usize * l.height as usize * 4;
                    for s in 0..l.depth.max(1) {
                        let at = s as usize * plane;
                        let Some(px) = l.rgba.get(at..at + plane) else {
                            info.error = Some("a depth slice is short".to_owned());
                            continue;
                        };
                        let ways = table.filter(|_| img.format == PixelFormat::P8Bump);
                        let ways = ways.map(|t| px.chunks_exact(4).flat_map(|p| t[usize::from(p[0])]).collect::<Vec<u8>>());
                        match Canvas::from_rgba(l.width, l.height, ways.as_deref().unwrap_or(px)) {
                            Ok(c) => {
                                let id = LayerId::new(i as u32, l.face, s);
                                bitmap.add_layer(id, c, info.locked.clone());
                                info.layers.push(id);
                            }
                            Err(e) => info.error = Some(e.to_string()),
                        }
                    }
                }
            }
        }
        images.push(info);
    }
    let stored_sequences = parts
        .as_ref()
        .map_or_else(|_| Vec::new(), |p| p.sequences.clone());
    let places = match b.images.iter().any(|i| i.low_detail.is_some()) {
        true => tags::low_detail_places(&mut map).map_err(|e| e.to_string())?,
        false => BTreeMap::new(),
    };
    let shared = |i: &tags::Image| i.low_detail.is_some() && places.get(&i.wire.low_detail_offset).is_some_and(|n| *n > 1);
    let far_shared = b.images.iter().enumerate().filter(|(_, i)| shared(i)).map(|(n, _)| n).collect();
    Ok(OpenBitmap {
        tag,
        name,
        images,
        far_shared,
        bitmap,
        images_at: b.header.images.address,
        parts,
        new_sequences: Vec::new(),
        stored_sequences,
        usage,
    })
}

/// A bitmap that gained images or sequences as a save writes it: the whole
/// tag with its new pixels, and what changes of those that are stored.
pub(super) type Grown = Arc<(TagMove, Vec<RawPatch>)>;

/// One sequence of a bitmap, as `bitmap.read` and the pickers show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SequenceInfo {
    pub index: usize,
    pub label: String,
    pub first: i16,
    pub count: u16,
    pub sprites: usize,
    pub added: bool,
}

impl OpenBitmap {
    /// Images the tag has in the file (the rest are added).
    pub fn stored_images(&self) -> usize {
        self.images.iter().filter(|i| i.added.is_none()).count()
    }

    /// The bitmap has images or sequences the file does not: a save moves
    /// the tag.
    pub fn grown(&self) -> bool {
        self.images.iter().any(|i| i.added.is_some())
            || !self.new_sequences.is_empty()
            || self
                .parts
                .as_ref()
                .is_ok_and(|p| p.sequences != self.stored_sequences)
    }

    /// Sequence `index` (the tag's own, then the added ones).
    pub fn sequence(&self, index: usize) -> Option<&Sequence> {
        let stored = self.parts.as_ref().map_or(0, |p| p.sequences.len());
        match index.checked_sub(stored) {
            None => self.parts.as_ref().ok()?.sequences.get(index),
            Some(k) => self.new_sequences.get(k),
        }
    }

    fn sequence_mut(&mut self, index: usize) -> Option<&mut Sequence> {
        let stored = self.parts.as_ref().map_or(0, |p| p.sequences.len());
        match index.checked_sub(stored) {
            None => self.parts.as_mut().ok()?.sequences.get_mut(index),
            Some(k) => self.new_sequences.get_mut(k),
        }
    }

    /// Sprite `sprite` of sequence `index`, as the sprite editor shows it.
    pub fn sprite(&self, index: usize, sprite: usize) -> Option<SpriteView> {
        self.sequence(index)?
            .sprites
            .get(sprite)
            .map(|r| SpriteView::read(r))
    }

    /// The tag's sequences, then the added ones.
    pub fn sequences(&self) -> Vec<SequenceInfo> {
        let stored = self.parts.as_ref().map_or(&[][..], |p| &p.sequences[..]);
        stored
            .iter()
            .map(|s| (s, false))
            .chain(self.new_sequences.iter().map(|s| (s, true)))
            .enumerate()
            .map(|(index, (s, added))| SequenceInfo {
                index,
                label: s.label(),
                first: s.first_image(),
                count: s.image_count(),
                sprites: s.sprites.len(),
                added,
            })
            .collect()
    }
}

/// One undo step of the Textures tool: the bitmap it belongs to, what it
/// changed, and its number among the steps of the bitmap's document
/// (`TagDoc::next_step`).
#[derive(Clone, Debug)]
struct Step {
    serial: u64,
    kind: EditKind,
}

#[derive(Clone, Debug)]
enum EditKind {
    /// A pixel edit, in the bitmap's own history.
    Pixels(TagId),
    /// A change to the bitmap's shape.
    Shape(TagId, Shape),
    /// An edit of the layers of one of its pictures, in that document's own
    /// history ([`super::pixels`]). `painted` when it changed the bitmap's
    /// pixels too: then it is a step of the bitmap's history as well.
    Picture {
        tag: TagId,
        at: LayerId,
        painted: bool,
    },
}

impl Step {
    fn tag(&self) -> TagId {
        match &self.kind {
            EditKind::Pixels(t) | EditKind::Shape(t, _) | EditKind::Picture { tag: t, .. } => *t,
        }
    }
}

#[derive(Clone, Debug)]
enum Shape {
    /// The last image was added. `kept` holds it while it is undone.
    AddImage {
        kept: Option<Box<(ImageInfo, Vec<bitmap_edit::Layer>)>>,
    },
    /// An image's size or format asked for (`None`: as stored).
    Reshape {
        image: usize,
        was: Option<Reshape>,
        now: Option<Reshape>,
    },
    /// The last sequence was added. `kept` holds it while it is undone.
    AddSequence { kept: Option<Sequence> },
    /// Sequence `index` (its label, range or sprites) changed from `was`
    /// to `now`.
    EditSequence {
        index: usize,
        was: Box<Sequence>,
        now: Box<Sequence>,
    },
}

/// The Textures tool's state.
pub struct Textures {
    /// The bitmaps decoded so far, with their edits.
    pub open: HashMap<TagId, OpenBitmap>,
    /// The bitmap on the canvas, its image, face and depth slice.
    pub selected: Option<TagId>,
    pub image: usize,
    pub face: u32,
    pub slice: u32,
    pub tool: PaintTool,
    /// Size, hardness, opacity and spacing; the colour and the eraser
    /// come from `fg` and `tool` (`paint_brush`).
    pub brush: Brush,
    pub fg: [u8; 4],
    pub channels: Channels,
    /// The rectangle fill, adjust and import are limited to.
    pub selection: Option<Rect>,
    /// The clone tool's source: the pixel centre it copies from, on the
    /// layer it was set on. Kept while that layer is the one on the
    /// canvas; forgotten with the edits.
    pub clone_source: Option<(LayerId, [f32; 2])>,
    /// An edit shown on the canvas before it is made (an adjustment with
    /// its sliders moving): no edit, no undo step
    /// ([`BitmapAction::Preview`]).
    pub preview: Option<(TagId, BitmapOp)>,
    /// The colours painted, filled with or picked, newest first
    /// ([`Textures::remember`]).
    pub recent: Vec<[u8; 4]>,
    /// The selection's pixels as copied ([`BitmapAction::Copy`]).
    pub clipboard: Option<Clip>,
    /// Changes when a bitmap is decoded again or dropped, so a texture
    /// uploaded from the old pixels is not taken for the new.
    pub generation: u64,
    /// The bitmap a drag is painting into.
    pub stroke: Option<TagId>,
    /// The undo steps, oldest first, each naming its bitmap, and the same
    /// for redo.
    history: Vec<Step>,
    redo: Vec<Step>,
    /// The bitmaps that were repainted with a step of a model's meshes, or
    /// gained images with one of the tags, by its number, which their steps
    /// have too: the two are one step.
    carried: HashMap<u64, Vec<TagId>>,
    /// The steps of another bitmap that go back and again with a step, by
    /// its number: a stroke that sank into the bumps too.
    along: HashMap<u64, (TagId, u64)>,
    /// The last edit's outcome, for the API.
    pub last: Option<(TagId, Applied)>,
    for_rev: Option<u64>,
    /// A new size or format asked for an image (`bitmap.reshape`,
    /// `bitmap.image.resize`), which the save writes whole. An undo step;
    /// [`BitmapAction::Revert`] drops it.
    pub reshape: HashMap<(TagId, usize), Reshape>,
    /// The pictures the Picture page has at another size than the map's.
    sized: HashMap<(TagId, usize), OwnSize>,
    reshape_rev: u64,
    /// The bitmaps that gained images or sequences, laid out
    /// ([`App::grown_pictures`]) as they were at a [`Textures::stamp`].
    laid_out: HashMap<TagId, ((u64, u64), Option<Grown>)>,
    /// The images whose size or format was asked about since the map was
    /// opened: one with nothing asked now is to be as it is stored.
    pub(super) asked: HashSet<(TagId, usize)>,
    /// What each bitmap was when its changes were last handed to the save
    /// ([`Textures::stamp`]): the tool is unsaved while the bitmap differs
    /// from it, or the map holds changes it has not written.
    pushed: HashMap<TagId, (u64, u64)>,
    /// What each bitmap was when a package was last given all of it
    /// ([`App::save_pictures`]).
    pub(super) kept: HashMap<TagId, (u64, u64)>,
}

impl Default for Textures {
    fn default() -> Self {
        Textures {
            open: HashMap::new(),
            selected: None,
            image: 0,
            face: 0,
            slice: 0,
            tool: PaintTool::Brush,
            brush: Brush::default(),
            fg: [255, 255, 255, 255],
            channels: Channels::ALL,
            selection: None,
            clone_source: None,
            preview: None,
            recent: Vec::new(),
            clipboard: None,
            generation: 0,
            stroke: None,
            history: Vec::new(),
            redo: Vec::new(),
            carried: HashMap::new(),
            along: HashMap::new(),
            last: None,
            for_rev: None,
            reshape: HashMap::new(),
            sized: HashMap::new(),
            asked: HashSet::new(),
            reshape_rev: 0,
            laid_out: HashMap::new(),
            pushed: HashMap::new(),
            kept: HashMap::new(),
        }
    }
}

impl Textures {
    /// Any open bitmap differs from how it was read, or has a new size or
    /// format asked for.
    pub fn is_edited(&self) -> bool {
        self.open.values().any(|o| self.edited(o))
    }

    /// Bitmap `o` differs from how it was read.
    pub fn edited(&self, o: &OpenBitmap) -> bool {
        o.bitmap.is_edited() || o.grown() || self.reshaped(o.tag)
    }

    /// Whether a picture of bitmap `tag` is to be another size or format.
    pub(crate) fn reshaped(&self, tag: TagId) -> bool {
        let sized = self.sized.iter().any(|((t, _), s)| *t == tag && s.made);
        sized || self.reshape.keys().any(|(t, _)| *t == tag)
    }

    /// The size and format image `image` of bitmap `tag` is written in, when
    /// they are not the stored ones: what was asked for, else the size it is
    /// painted at.
    pub(crate) fn wanted(&self, tag: TagId, image: usize) -> Option<Reshape> {
        let asked = self.reshape.get(&(tag, image)).copied();
        let Some(sized) = self.sized.get(&(tag, image)) else {
            return asked;
        };
        let info = self.open.get(&tag)?.images.get(image)?;
        let src = info.source.as_ref()?;
        let was = (u32::from(src.dimensions[0]), u32::from(src.dimensions[1]));
        match asked {
            Some(r) if (r.width, r.height) != was => Some(r),
            _ => {
                let (width, height) = (sized.canvas.width(), sized.canvas.height());
                // Bumps kept as numbers are locked without the table of them.
                let table = info.locked.is_none();
                let format = asked.map_or(src.format, |r| r.format);
                let format = assets::write::made_as(format, [width, height], table);
                Some(Reshape { width, height, format })
            }
        }
    }

    /// Image `image` of bitmap `tag` as it is painted, when that is at another
    /// size than the map's copy of it.
    pub(super) fn at_its_size(&self, tag: TagId, image: usize) -> Option<&bitmap_edit::Canvas> {
        self.sized.get(&(tag, image)).map(|s| &s.canvas)
    }

    /// Image `image` of bitmap `tag` is painted at another size than the
    /// map's, as `canvas`; none says it is not. `made` when that is not saved
    /// yet.
    pub(super) fn size_is(&mut self, tag: TagId, image: usize, canvas: Option<bitmap_edit::Canvas>, made: bool) {
        let was = self.sized.get(&(tag, image));
        let made = made || was.is_some_and(|w| w.made);
        let same = match (was, &canvas) {
            (None, None) => true,
            (Some(w), Some(c)) => {
                w.made == made && (w.canvas.width(), w.canvas.height()) == (c.width(), c.height()) && w.canvas.changed_rect(c).is_empty()
            }
            _ => false,
        };
        if same {
            return;
        }
        match canvas {
            Some(canvas) => self.sized.insert((tag, image), OwnSize { canvas, made }),
            None => self.sized.remove(&(tag, image)),
        };
        self.reshape_rev += 1;
    }

    /// An edit counter for a bitmap: its pixels' revision and the shape
    /// changes' (reshapes, images and sequences added).
    pub(crate) fn stamp(&self, o: &OpenBitmap) -> (u64, u64) {
        (o.bitmap.rev(), self.reshape_rev)
    }

    /// Whether any bitmap that is open is edited, kept in a package or not.
    pub(crate) fn changed(&self) -> bool {
        self.open.values().any(|o| self.edited(o))
    }

    /// The edited bitmaps no package was given as they are.
    pub(super) fn not_kept(&self) -> Vec<TagId> {
        let open = self.open.values().filter(|o| self.edited(o) && self.kept.get(&o.tag) != Some(&self.stamp(o)));
        let mut tags: Vec<TagId> = open.map(|o| o.tag).collect();
        tags.sort_by_key(|t| t.0);
        tags
    }

    /// The tool has edits no package was given, and that the map's save has
    /// not been handed, or the map has changes it has not written
    /// (`map_dirty`).
    pub fn is_unsaved(&self, map_dirty: bool) -> bool {
        self.open.values().any(|o| {
            self.edited(o) && self.kept.get(&o.tag) != Some(&self.stamp(o)) && (map_dirty || self.pushed.get(&o.tag) != Some(&self.stamp(o)))
        })
    }

    pub fn can_undo(&self) -> bool {
        self.stroke.is_none() && !self.history.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        self.stroke.is_none() && !self.redo.is_empty()
    }

    /// The bitmap the newest undo step belongs to, when that step changed
    /// pixels.
    pub fn last_step(&self) -> Option<TagId> {
        match &self.history.last()?.kind {
            EditKind::Pixels(t) => Some(*t),
            EditKind::Picture { tag, painted: true, .. } => Some(*tag),
            EditKind::Shape(..) | EditKind::Picture { .. } => None,
        }
    }

    /// Has step `its` of bitmap `tag` go back and again with step `serial` of
    /// another one.
    pub(super) fn goes_with(&mut self, serial: u64, tag: TagId, its: u64) {
        self.along.insert(serial, (tag, its));
    }

    /// The number of bitmap `tag`'s newest step not undone. `None` while a
    /// stroke is being drawn: it is a step when it ends.
    pub fn step_serial(&self, tag: TagId) -> Option<u64> {
        if self.stroke.is_some() {
            return None;
        }
        let i = self.history.iter().rposition(|s| s.tag() == tag)?;
        Some(self.history[i].serial)
    }

    /// Drops the undone steps of bitmap `tag` older than step `before`, which
    /// was made in its fields after they were undone. One that goes with
    /// another tag's step goes again with that.
    pub(super) fn forget_undone(&mut self, tag: TagId, before: u64) {
        let carried = &self.carried;
        self.redo.retain(|s| s.tag() != tag || s.serial >= before || carried.contains_key(&s.serial));
    }

    /// The number of bitmap `tag`'s oldest undone step, the next a redo of
    /// its tab takes.
    pub fn redo_serial(&self, tag: TagId) -> Option<u64> {
        if self.stroke.is_some() {
            return None;
        }
        let i = self.redo.iter().rposition(|s| s.tag() == tag)?;
        Some(self.redo[i].serial)
    }

    /// The bitmap's newest step (`undo`) or oldest undone one that was
    /// painted on it alone since a mesh's step repainted it: that has to go
    /// before the mesh's can. The number of the first there is, and its
    /// bitmap.
    pub(super) fn painted_since(&self, undo: bool) -> Option<(TagId, u64)> {
        let mut tags: Vec<TagId> = self.carried.values().flatten().copied().collect();
        tags.sort_unstable_by_key(|t| t.0);
        tags.dedup();
        let found = tags.into_iter().filter_map(|tag| {
            let next = if undo { self.step_serial(tag) } else { self.redo_serial(tag) }?;
            let along = self.history.iter().any(|s| s.tag() == tag && s.serial < next && self.carried.contains_key(&s.serial));
            (along && !self.carried.contains_key(&next)).then_some((tag, next))
        });
        if undo { found.max_by_key(|f| f.1) } else { found.min_by_key(|f| f.1) }
    }

    /// Of [`Self::steps`], those painted on a picture alone since a mesh's
    /// step repainted it: what [`Self::painted_since`] gives one after
    /// another.
    pub(super) fn painted_steps(&self, undo: bool) -> impl Iterator<Item = (u64, &'static str)> {
        let tag_of = move |serial: u64| self.history.iter().chain(&self.redo).find(|s| s.serial == serial).map(|s| s.tag());
        self.steps(undo, None).filter(move |(serial, _)| {
            let after = |along: &u64, tags: &[TagId]| along < serial && tag_of(*serial).is_some_and(|tag| tags.contains(&tag));
            !self.carried.contains_key(serial) && self.carried.iter().any(|(along, tags)| after(along, tags))
        })
    }

    /// The pixels of each bitmap that is painted or has new images, by a
    /// number that changes with them.
    pub(crate) fn painted(&self) -> Vec<(TagId, u64)> {
        let painted = self.open.values().filter(|o| o.bitmap.is_edited() || o.grown());
        let mut out: Vec<(TagId, u64)> = painted.map(|o| (o.tag, o.bitmap.rev())).collect();
        out.sort_unstable_by_key(|(t, _)| t.0);
        out
    }

    /// Whether step `serial` of the meshes or the tags repainted a bitmap,
    /// so that the two go back together.
    pub(super) fn carries(&self, serial: u64) -> bool {
        self.carried.contains_key(&serial)
    }

    /// The steps painted on a bitmap alone, the newest first: its number, the
    /// bitmap and what it did.
    pub(super) fn painted_alone(&self) -> impl Iterator<Item = (u64, TagId, &'static str)> {
        let tag_of = move |serial: u64| self.history.iter().find(|s| s.serial == serial).map(|s| s.tag());
        self.steps(true, None).filter(|(serial, _)| !self.carries(*serial)).filter_map(move |(serial, does)| Some((serial, tag_of(serial)?, does)))
    }

    /// The number of each step Undo (`undo`), or Redo, takes, the next one
    /// first, and what it did: of bitmap `tag`, or of any.
    pub fn steps(&self, undo: bool, tag: Option<TagId>) -> impl Iterator<Item = (u64, &'static str)> {
        let stack = if undo { &self.history } else { &self.redo };
        let steps = stack.iter().rev().filter(move |s| self.stroke.is_none() && tag.is_none_or(|t| s.tag() == t));
        steps.map(|s| {
            let does = match &s.kind {
                EditKind::Pixels(_) => "paint the picture",
                EditKind::Shape(..) => "change the picture's shape",
                EditKind::Picture { painted: true, .. } => "paint a layer",
                EditKind::Picture { .. } => "change the layers",
            };
            (s.serial, does)
        })
    }

    /// A number that changes when a bitmap gains or loses an image, or one of
    /// those has another size or format, and not with what is painted. 0
    /// while none has any.
    pub(super) fn grown_rev(&self) -> u64 {
        let mut grown: Vec<&OpenBitmap> = self.open.values().filter(|o| o.grown()).collect();
        if grown.is_empty() {
            return 0;
        }
        grown.sort_unstable_by_key(|o| o.tag.0);
        let mut hash = std::hash::DefaultHasher::new();
        for o in grown {
            (o.tag.0, o.new_sequences.len()).hash(&mut hash);
            for image in &o.images {
                let wanted = self.wanted(o.tag, image.index).map(|r| (r.width, r.height, format!("{:?}", r.format)));
                (image.added.is_some(), image.width, image.height, &image.format, wanted).hash(&mut hash);
            }
        }
        hash.finish()
    }

    /// The brush a stroke paints with: the settings, the foreground colour
    /// and the eraser when that tool is active.
    pub fn paint_brush(&self) -> Brush {
        let mut b = self.brush.clone();
        b.color = self.fg;
        b.erase = self.tool == PaintTool::Eraser;
        b.channels = self.channels;
        b
    }

    /// The layer on the canvas: the selected bitmap, image, face and
    /// slice.
    pub fn layer(&self) -> Option<(TagId, LayerId)> {
        let tag = self.selected?;
        Some((tag, LayerId::new(self.image as u32, self.face, self.slice)))
    }

    /// Drop every open bitmap and its edits (they are decoded again when
    /// next needed).
    pub fn discard_edits(&mut self) {
        self.clear();
    }

    fn clear(&mut self) {
        self.generation += 1;
        self.open.clear();
        self.reshape.clear();
        self.sized.clear();
        self.asked.clear();
        self.pushed.clear();
        self.kept.clear();
        self.selected = None;
        self.image = 0;
        self.face = 0;
        self.slice = 0;
        self.selection = None;
        self.clone_source = None;
        self.preview = None;
        self.stroke = None;
        self.history.clear();
        self.redo.clear();
        self.carried.clear();
        self.along.clear();
        self.laid_out.clear();
        self.last = None;
    }
}

/// One Textures command.
#[derive(Clone, Debug, PartialEq)]
pub enum BitmapAction {
    /// Show an image of a bitmap (decoding the bitmap first).
    Select {
        tag: TagId,
        image: usize,
    },
    /// Show another face or depth slice of the image.
    Layer {
        face: u32,
        slice: u32,
    },
    /// An edit as a value, one undo step.
    Apply {
        tag: TagId,
        op: BitmapOp,
    },
    /// A drag in the canvas: begin, extend and end. One undo step.
    StrokeBegin {
        tag: TagId,
        layer: LayerId,
    },
    StrokeTo {
        x: f32,
        y: f32,
    },
    StrokeEnd,
    /// A clone drag: as `StrokeBegin`, each stamp copying from `at` of the
    /// layer `from` (the layer painted without one), as it is now. The
    /// brush is the tool's; `StrokeTo` and `StrokeEnd` finish it.
    CloneBegin {
        tag: TagId,
        layer: LayerId,
        from: Option<LayerId>,
        at: [f32; 2],
    },
    /// A straight stroke with the tool's brush from the last point painted
    /// (`from`) to `to`, pixel coordinates: what `bitmap.paint` does with
    /// two points. With the clone tool the stroke copies from the tool's
    /// source, and is refused while there is none. One undo step.
    Line {
        tag: TagId,
        layer: LayerId,
        from: [f32; 2],
        to: [f32; 2],
    },
    /// Replace a layer, or a rectangle of it, from a PNG.
    Import {
        tag: TagId,
        layer: LayerId,
        rect: Option<Rect>,
        path: PathBuf,
    },
    /// Write a layer's mip as a PNG (never into a Git checkout).
    Export {
        tag: TagId,
        layer: LayerId,
        mip: u32,
        path: PathBuf,
    },
    Undo,
    Redo,
    /// Reload a bitmap from the map, dropping its paint and shape edits.
    Revert(TagId),
    /// Ask for a new size and/or format for an image; the save writes it
    /// whole. `None` keeps that one. One undo step.
    Reshape {
        tag: TagId,
        image: usize,
        width: Option<u32>,
        height: Option<u32>,
        format: Option<PixelFormat>,
    },
    /// Add an image after the bitmap's last, its record made from image
    /// `from` (default 0) at `width`, `height` and `format` (default
    /// `from`'s), its pixels transparent black. It is selected. One undo
    /// step; the save moves the tag.
    AddImage {
        tag: TagId,
        from: Option<usize>,
        width: Option<u32>,
        height: Option<u32>,
        format: Option<PixelFormat>,
    },
    /// Add a sequence of `count` images from `first`, labelled `label`,
    /// after the bitmap's last (shaped like its first sequence, with a
    /// sprite per image when that one has sprites). One undo step; the
    /// save moves the tag.
    AddSequence {
        tag: TagId,
        first: usize,
        count: u16,
        label: String,
    },
    /// Change a sequence's label, first image and/or image count (`None`
    /// keeps that one). One undo step; the save moves the tag.
    SetSequence {
        tag: TagId,
        sequence: usize,
        label: Option<String>,
        first: Option<usize>,
        count: Option<u16>,
    },
    /// Change sprite `sprite` of a sequence, or add one after its last
    /// (`sprite: None`; it starts as a copy of the last, or over all of
    /// its first image). `None` keeps that field. One undo step; the save
    /// moves the tag.
    SetSprite {
        tag: TagId,
        sequence: usize,
        sprite: Option<usize>,
        image: Option<usize>,
        /// Left, right, top, bottom.
        bounds: Option<[f32; 4]>,
        registration: Option<[f32; 2]>,
    },
    /// Remove a sprite from a sequence. One undo step; the save moves the
    /// tag.
    RemoveSprite {
        tag: TagId,
        sequence: usize,
        sprite: usize,
    },
    /// Show an op (an adjustment) on the canvas as it would be, or stop
    /// (`None`). No edit and no undo step: `Apply` makes it.
    Preview(Option<(TagId, BitmapOp)>),
    /// Copy the selection's pixels (the whole layer without one) to the
    /// tool's clipboard.
    Copy {
        tag: TagId,
        layer: LayerId,
    },
    /// Copy, then clear the copied pixels to transparent black. One undo
    /// step.
    Cut {
        tag: TagId,
        layer: LayerId,
    },
    /// The clipboard's pixels with their top left at `at` (default the
    /// selection's, else the layer's), unresampled, cropped to the layer;
    /// the selection becomes what landed. One undo step.
    Paste {
        tag: TagId,
        layer: LayerId,
        at: Option<[i64; 2]>,
    },
    /// Write an image as a PNG into a package (the edit target by default)
    /// with a `raw` patch for it (`App::save_bitmap_to_package`).
    SaveToPackage {
        tag: TagId,
        image: usize,
        package: Option<String>,
    },
}

impl App {
    /// Drop the tool's bitmaps when another map (or none) opens.
    pub(crate) fn sync_textures(&mut self) {
        let rev = Some(self.picture_world());
        if self.textures.for_rev != rev {
            self.textures.clear();
            self.textures.for_rev = rev;
        }
    }

    /// The number of the map whose bitmaps are open: another map has another.
    #[cfg(feature = "native")]
    pub(crate) fn picture_world(&self) -> u64 {
        self.session.world_rev()
    }

    /// Whether a map is open whose bitmaps there are.
    #[cfg(feature = "native")]
    pub(crate) fn has_bitmaps(&self) -> bool {
        self.session.is_open()
    }

    /// The open map's bitmap tags, by id and path.
    pub fn texture_tags(&mut self) -> Vec<(TagId, String)> {
        self.sync_tags();
        self.tags
            .tags()
            .iter()
            .filter(|t| t.group.0 == *b"bitm")
            .map(|t| (t.id, t.name.clone()))
            .collect()
    }

    /// A bitmap named by tag id (`0x…`), by its path, by the end of its
    /// path (`floor` for `levels\test\bitmaps\floor`) or, when that is
    /// one tag, by a part of it.
    pub fn resolve_bitmap(&mut self, key: &str) -> Result<TagId, String> {
        let all = self.texture_tags();
        if all.is_empty() {
            return Err(if self.has_bitmaps() {
                "the open scenario has no bitmaps".to_owned()
            } else {
                "no level is open".to_owned()
            });
        }
        if let Ok(n) = u32::from_str_radix(key.strip_prefix("0x").unwrap_or(key), 16)
            && let Some((id, _)) = all.iter().find(|(id, _)| id.0 == n)
        {
            return Ok(*id);
        }
        let key = key.replace('/', "\\");
        if let Some((id, _)) = all.iter().find(|(_, n)| *n == key) {
            return Ok(*id);
        }
        let tail = format!("\\{key}");
        let mut m: Vec<&(TagId, String)> = all.iter().filter(|(_, n)| n.ends_with(&tail)).collect();
        if m.is_empty() {
            m = all.iter().filter(|(_, n)| n.contains(&key)).collect();
        }
        match m.len() {
            0 => Err(format!("no bitmap is named {key:?}")),
            1 => Ok(m[0].0),
            n => Err(format!(
                "{key:?} names {n} bitmaps ({}, ...): name more of the path or give the tag id",
                m[0].1
            )),
        }
    }

    /// Decode bitmap `tag` and keep it, unless it is already open.
    pub(crate) fn ensure_bitmap(&mut self, tag: TagId) -> Result<(), String> {
        self.sync_textures();
        if self.textures.open.contains_key(&tag) {
            return Ok(());
        }
        let open = self.load_bitmap(tag)?;
        self.textures.generation += 1;
        self.textures.open.insert(tag, open);
        Ok(())
    }

    fn load_bitmap(&mut self, tag: TagId) -> Result<OpenBitmap, String> {
        self.sync_tags();
        let (source, name) = self.bitmap_source(tag)?;
        let want = Want::Bitmap { rev: self.picture_world(), tag };
        let table = self.bump_table();
        self.take_bitmap(&want).unwrap_or_else(|| read_bitmap(&source, tag, name, table.as_ref()))
    }

    /// The open map's source and the name of its bitmap `tag`, or why it
    /// cannot be opened for editing.
    pub(super) fn bitmap_source(&self, tag: TagId) -> Result<(EditSource, String), String> {
        let source = self.bitmap_base()?;
        let name = self
            .tags
            .tag(tag)
            .filter(|t| t.group.0 == *b"bitm")
            .map(|t| t.name.clone())
            .ok_or_else(|| format!("{:#010x} is not a bitmap of the open scenario", tag.0))?;
        Ok((source, name))
    }

    /// The file the open map's bitmaps are read from.
    #[cfg(feature = "native")]
    pub(super) fn bitmap_base(&self) -> Result<EditSource, String> {
        if self.tag_browse.is_some() {
            return Err(
                "a shared cache is open in the Tags tool: close it to edit the map's bitmaps"
                    .to_owned(),
            );
        }
        self.session.source().cloned().ok_or_else(|| "no level is open".to_owned())
    }

    /// Hand the map's save what the Textures tool has changed: every edited
    /// bitmap's images encoded (`assets::write::plan_image`) and set as the
    /// session's bitmap changes, replacing whatever it held. An edit that
    /// cannot be written (a locked image, a size or format the file cannot
    /// take) is the session's refusal, so the save fails by name before it
    /// writes. Nothing edited hands an empty set (undo back to the source
    /// is the source again). Runs before every map save.
    pub(crate) fn push_bitmap_changes(&mut self) {
        self.sync_textures();
        if !self.session.is_open() {
            return;
        }
        let changes = self.written_bitmaps();
        self.hand_bitmap_changes(changes);
        // Every save runs this first: the redrawn mouth curves ride with it.
        #[cfg(feature = "native")]
        self.push_sound_changes();
    }

    /// [`Self::bitmap_changes`]. In the browser it waits for the disc.
    #[cfg(feature = "native")]
    fn written_bitmaps(&self) -> GeometryChanges {
        self.bitmap_changes()
    }

    /// Hands the session `changes`, what the bitmaps as they are now write.
    pub(super) fn hand_bitmap_changes(&mut self, changes: GeometryChanges) {
        let stamps: Vec<_> = self
            .textures
            .open
            .values()
            .map(|o| (o.tag, self.textures.stamp(o)))
            .collect();
        self.textures.pushed = stamps.into_iter().collect();
        let r = self.session.set_bitmap_changes(changes);
        self.ok_or_log(r);
    }

    /// What [`Self::push_bitmap_changes`] hands the save.
    pub fn bitmap_changes(&self) -> GeometryChanges {
        let mut c = GeometryChanges::default();
        let mut tags: Vec<TagId> = self
            .textures
            .open
            .values()
            .filter(|o| self.textures.edited(o))
            .map(|o| o.tag)
            .collect();
        if tags.is_empty() {
            return c;
        }
        tags.sort_by_key(|t| t.0);
        let table = self.bump_table();
        let mut files = match self.shown_raw_files() {
            Ok(f) => f,
            Err(e) => {
                c.refusal = Some(e);
                return c;
            }
        };
        for tag in tags {
            let open = &self.textures.open[&tag];
            if open.grown() {
                match self.moved_bitmap(open, table.as_ref(), &mut files) {
                    Ok((moved, raw)) => {
                        c.raw_patches.extend(raw);
                        c.moved.push(moved);
                    }
                    Err(e) => {
                        c.refusal = Some(format!("{}: {e}", open.name));
                        return c;
                    }
                }
                continue;
            }
            for info in &open.images {
                let how = self.as_asked(open, info.index);
                let image_at = open.images_at + IMAGE_LEN as u32 * info.index as u32;
                match plan_for(open, info, how, image_at, table.as_ref(), &mut files) {
                    Ok(None) => {}
                    Ok(Some(plan)) => {
                        c.raw_patches.extend(plan.raw.into_iter().map(|w| RawPatch {
                            block: w.block,
                            block_size: w.block_size,
                            offset: w.offset,
                            bytes: w.bytes,
                        }));
                        c.raw_appends
                            .extend(plan.appended.into_iter().map(|a| RawAppend {
                                bytes: a.bytes,
                                align: a.align,
                                pointer_space: None,
                                pointer_address: a.pointer_address,
                            }));
                        c.patches.extend(plan.tag);
                    }
                    Err(e) => {
                        c.refusal = Some(format!("{}: {e}", open.name));
                        return c;
                    }
                }
            }
        }
        c
    }

    /// How many images bitmap `id` of the shown map gained that are not saved.
    pub(crate) fn new_images(&self, id: TagId) -> usize {
        let open = self.textures.open.get(&id).filter(|_| self.browsing().is_none());
        open.map_or(0, |o| o.images.len() - o.stored_images())
    }

    /// How many images the bitmap at `path` of the shown map has, with those
    /// that are not saved; 1 when it is not there.
    pub(crate) fn image_count(&self, path: &str) -> u16 {
        let doc = self.shown_tags();
        let new = tag_api::find_tag(doc, &format!("bitm:{path}")).map_or(0, |id| self.new_images(id));
        tag_api::bitmap_images(doc, path).saturating_add(u16::try_from(new).unwrap_or(u16::MAX))
    }

    /// Each bitmap that gained images or sequences as a save writes it
    /// ([`Self::moved_bitmap`]), by its tag. One that can't be written is not
    /// among them: its save says why.
    pub(super) fn grown_pictures(&mut self) -> Vec<Grown> {
        let grown = self.textures.open.values().filter(|o| o.grown());
        let mut tags: Vec<(TagId, (u64, u64))> = grown.map(|o| (o.tag, self.textures.stamp(o))).collect();
        tags.sort_unstable_by_key(|(tag, _)| tag.0);
        let mut out = Vec::new();
        for (tag, stamp) in tags {
            let kept = self.textures.laid_out.get(&tag).filter(|(at, _)| *at == stamp);
            let laid = match kept {
                Some((_, laid)) => laid.clone(),
                None => {
                    let table = self.bump_table();
                    let read = self.shown_raw_files().and_then(|mut files| self.moved_bitmap(&self.textures.open[&tag], table.as_ref(), &mut files));
                    let laid = read.ok().map(Arc::new);
                    self.textures.laid_out.insert(tag, (stamp, laid.clone()));
                    laid
                }
            };
            out.extend(laid);
        }
        out
    }

    /// How the save is to write image `image` of `open`.
    fn as_asked<'a>(&'a self, open: &OpenBitmap, image: usize) -> AsAsked<'a> {
        AsAsked {
            full: self.textures.at_its_size(open.tag, image),
            reshape: self.textures.wanted(open.tag, image),
            apart: self.alpha_apart(&open.name, open.tag, image),
        }
    }

    /// The write of a bitmap that gained images or sequences: the whole
    /// tag laid out again (`tags::bitmap_grow`) with every image's record
    /// writes made in the copy and its new pixel blocks pointed from it,
    /// and the in-place pixel patches of its stored images.
    fn moved_bitmap(
        &self,
        open: &OpenBitmap,
        table: Option<&BumpTable>,
        files: &mut assets::ResourceFiles,
    ) -> Result<(TagMove, Vec<RawPatch>), String> {
        let mut parts = open.parts.clone()?;
        parts.images.extend(
            open.images
                .iter()
                .filter_map(|i| i.added.as_ref().map(|a| a.record.clone())),
        );
        parts.sequences.extend(open.new_sequences.iter().cloned());
        let layout = parts.layout();
        let mut bytes = layout.bytes;
        let mut raw = Vec::new();
        let mut patches = Vec::new();
        for info in &open.images {
            let how = self.as_asked(open, info.index);
            let image_at = layout.images_at + IMAGE_LEN as u32 * info.index as u32;
            let Some(plan) = plan_for(open, info, how, image_at, table, files)? else {
                continue;
            };
            patches.extend(plan.raw.into_iter().map(|w| RawPatch {
                block: w.block,
                block_size: w.block_size,
                offset: w.offset,
                bytes: w.bytes,
            }));
            for (at, b) in plan.tag {
                let at = at as usize;
                bytes
                    .get_mut(at..at + b.len())
                    .ok_or_else(|| {
                        format!("image {}: a record write lies past the tag", info.index)
                    })?
                    .copy_from_slice(&b);
            }
            raw.extend(plan.appended.into_iter().map(|a| MovedRaw {
                bytes: a.bytes,
                align: a.align,
                pointer: a.pointer_address,
            }));
        }
        Ok((
            TagMove {
                tag: open.tag,
                bytes,
                rebase: layout.rebase,
                raw,
            },
            patches,
        ))
    }

    /// The stored bytes that changing `dirty` (rectangles of mip 0 pixels,
    /// by layer) of image `image` of bitmap `tag` changes, as the encoder
    /// writes them: byte spans per LOD, the same a save patches in place
    /// and a live push sends. The image keeps its size and format here;
    /// nothing is written.
    pub fn bitmap_tile_spans(
        &mut self,
        tag: TagId,
        image: usize,
        dirty: &[(LayerId, Rect)],
    ) -> Result<Vec<Span>, String> {
        self.ensure_bitmap(tag)?;
        let table = self.bump_table();
        let open = &self.textures.open[&tag];
        let info = open
            .images
            .get(image)
            .ok_or_else(|| format!("the bitmap has no image {image}"))?;
        if let Some(why) = info.locked.as_ref().or(info.error.as_ref()) {
            return Err(format!("image {image} is not written: {why}"));
        }
        if info.added.is_some() {
            return Err(format!(
                "image {image} is new: the save writes it whole, so it has no stored bytes to patch"
            ));
        }
        let src = info.source.as_ref().ok_or("the image has no record")?;
        let (data, depth) = plane_data(open, info, AsAsked::default())?;
        let refs: Vec<&[u8]> = data.iter().map(Vec::as_slice).collect();
        let planes = Planes {
            width: u32::from(src.dimensions[0]),
            height: u32::from(src.dimensions[1]),
            depth,
            planes: &refs,
            palette: table.as_ref(),
        };
        let dirty: Vec<Dirty> = dirty
            .iter()
            .filter(|(l, _)| l.image as usize == image)
            .map(|(l, r)| Dirty {
                face: l.face,
                slice: l.slice,
                rect: PixelRect::new(r.x, r.y, r.w, r.h),
            })
            .collect();
        assets::encode::encode_tiles(src, &planes, &dirty).map_err(|e| e.to_string())
    }

    /// The format a save should write image `image` of bitmap `tag` in at
    /// `size` (default: the size it saves at now): the one it has when
    /// that holds the picture's alpha, else the smallest that does
    /// (`assets::write::suggest_format`). The layers are looked at as
    /// they are painted, at the new size when it differs.
    pub fn suggest_bitmap_format(
        &mut self,
        tag: TagId,
        image: usize,
        size: Option<(u32, u32)>,
    ) -> Result<PixelFormat, String> {
        self.ensure_bitmap(tag)?;
        let asked = self.textures.wanted(tag, image);
        let open = &self.textures.open[&tag];
        let info = open
            .images
            .get(image)
            .ok_or_else(|| format!("the bitmap has no image {image}"))?;
        if let Some(why) = info.locked.as_ref().or(info.error.as_ref()) {
            return Err(format!("image {image} is not written: {why}"));
        }
        let src = info.source.as_ref().ok_or("the image has no record")?;
        let current = asked.map_or(src.format, |r| r.format);
        let (w, h) = size
            .or_else(|| asked.map(|r| (r.width, r.height)))
            .unwrap_or((u32::from(src.dimensions[0]), u32::from(src.dimensions[1])));
        // Blocks of four colours show on bumps: they are numbers, or whole.
        if self.are_bumps(&open.name, Some(tag), image) {
            let table = self.bump_table().is_some();
            return Ok(assets::write::made_as(PixelFormat::P8Bump, [w, h], table));
        }
        let to = Reshape {
            width: w,
            height: h,
            format: current,
        };
        let how = AsAsked { reshape: Some(to), ..self.as_asked(open, image) };
        let (data, depth) = plane_data(open, info, how)?;
        let refs: Vec<&[u8]> = data.iter().map(Vec::as_slice).collect();
        Ok(assets::write::suggest_format(
            &Planes {
                width: w,
                height: h,
                depth,
                planes: &refs,
                palette: None,
            },
            current,
        ))
    }

    pub(super) fn run_bitmap(&mut self, action: BitmapAction) {
        self.sync_textures();
        if let BitmapAction::Select { tag, .. } = &action {
            // The bitmap picked last is the one shown.
            self.reads.forget(Kind::Bitmap);
            let want = Want::Bitmap { rev: self.picture_world(), tag: *tag };
            if !self.textures.open.contains_key(tag) {
                self.sync_tags();
                if self.read_waits(&want, Some(Then::Run(super::Action::Bitmap(action.clone())))) {
                    return;
                }
            }
        }
        #[cfg(not(feature = "native"))]
        let again = action.clone();
        if let Err(e) = self.bitmap_action(action) {
            #[cfg(not(feature = "native"))]
            if self.bitmap_again(&again, &e) {
                return;
            }
            self.error(format!("textures: {e}"));
        }
    }

    fn open_mut(&mut self, tag: TagId) -> Result<&mut OpenBitmap, String> {
        self.textures
            .open
            .get_mut(&tag)
            .ok_or_else(|| format!("{:#010x} is not open", tag.0))
    }

    fn note_edit(&mut self, tag: TagId, applied: Applied) {
        if !applied.dirty.is_empty() {
            self.textures.history.push(Step {
                serial: self.tags.next_step(),
                kind: EditKind::Pixels(tag),
            });
            self.textures.redo.clear();
        }
        self.textures.last = Some((tag, applied));
    }

    /// Makes the last two steps of the layers of picture `at` of `tag` one,
    /// when the first of them changed no pixel. Whether it did.
    pub(super) fn join_pictures(&mut self, tag: TagId, at: LayerId) -> bool {
        let history = &mut self.textures.history;
        let of = |step: &Step, paints: bool| matches!(step.kind, EditKind::Picture { tag: t, at: a, painted } if (t, a) == (tag, at) && (paints || !painted));
        let joins = matches!(history.as_slice(), [.., first, last] if of(first, false) && of(last, true));
        if joins {
            history.remove(history.len() - 2);
        }
        joins
    }

    /// Puts `steps` edits of the layers of picture `at` of bitmap `tag` into
    /// the undo list. `applied` is what they changed of the bitmap's own
    /// pixels; without a step it is an edit of those alone.
    pub(super) fn note_picture(&mut self, tag: TagId, at: LayerId, steps: u64, applied: Option<Applied>) {
        let applied = applied.filter(|a| !a.dirty.is_empty());
        for left in (0..steps).rev() {
            let kind = EditKind::Picture { tag, at, painted: left == 0 && applied.is_some() };
            self.textures.history.push(Step { serial: self.tags.next_step(), kind });
        }
        if steps > 0 {
            self.textures.redo.clear();
        }
        match applied {
            Some(a) if steps == 0 => self.note_edit(tag, a),
            Some(a) => self.textures.last = Some((tag, a)),
            None => {}
        }
    }

    /// What an applied op leaves beside its pixels: the colour it painted
    /// with among the recent ones, a moved selection where its pixels went,
    /// and no preview of the bitmap (it is made, or out of date).
    fn after_apply(&mut self, tag: TagId, op: &BitmapOp, bounds: Option<Rect>) {
        match op {
            BitmapOp::Fill { color, .. } => self.textures.remember(*color),
            BitmapOp::Paint { brush, .. } if !brush.erase => self.textures.remember(brush.color),
            BitmapOp::Move { rect, by, .. } if self.textures.selection == Some(*rect) => {
                self.textures.selection = bounds.and_then(|b| {
                    place(
                        b,
                        i64::from(rect.x) + i64::from(by[0]),
                        i64::from(rect.y) + i64::from(by[1]),
                        rect.w,
                        rect.h,
                    )
                    .map(|(dest, _)| dest)
                });
            }
            _ => {}
        }
        if self.textures.preview.as_ref().is_some_and(|(t, _)| *t == tag) {
            self.textures.preview = None;
        }
    }

    /// The clone tool's source is a point of the layer it was set on: once
    /// another image, face or slice is on the canvas, there is none.
    fn forget_clone_source_of_another_layer(&mut self) {
        let shown = LayerId::new(
            self.textures.image as u32,
            self.textures.face,
            self.textures.slice,
        );
        if self.textures.clone_source.is_some_and(|(l, _)| l != shown) {
            self.textures.clone_source = None;
        }
    }

    /// What the numbers of a `P8Bump` picture stand for, from the game's
    /// executable. `None` with no disc to read it from.
    pub(crate) fn bump_table(&self) -> Option<BumpTable> {
        let words = self.session.scene_palette.as_ref()?.words();
        Some(::workspace::bumps::table_of(words))
    }

    /// Puts pictures repainted with step `serial` of a model's meshes into
    /// their bitmaps, which are open: a part of that step.
    pub(super) fn repaint_with(&mut self, serial: u64, pictures: Repaint) -> Result<(), String> {
        for (tag, layer, made) in pictures {
            let from = self.textures.history.len();
            match made {
                Repainted::Flat(rgba) => {
                    let applied = self.open_mut(tag)?.bitmap.repaint(layer, &rgba).map_err(|e| e.to_string())?;
                    if !applied.dirty.is_empty() {
                        self.textures.history.push(Step { serial, kind: EditKind::Pixels(tag) });
                        self.textures.redo.clear();
                        self.textures.last = Some((tag, applied));
                    }
                }
                Repainted::Layers(made) => {
                    let name = super::pixels::tag_text(&self.open_mut(tag)?.name);
                    self.picture_become(&name, layer, *made)?;
                }
            }
            let steps = self.textures.history.get_mut(from..).unwrap_or_default();
            if steps.is_empty() {
                continue;
            }
            steps.iter_mut().for_each(|s| s.serial = serial);
            let with = self.textures.carried.entry(serial).or_default();
            if !with.contains(&tag) {
                with.push(tag);
            }
            self.textures.preview.take_if(|(t, _)| *t == tag);
        }
        Ok(())
    }

    /// Why step `serial` of the meshes or the tags can't be taken back
    /// (`undo`) or made again: a bitmap that goes with it was painted since.
    pub(super) fn carried_refusal(&self, serial: u64, undo: bool) -> Option<String> {
        let next = |tag: TagId| if undo { self.textures.step_serial(tag) } else { self.textures.redo_serial(tag) };
        let tag = self.textures.carried.get(&serial)?.iter().find(|t| next(**t) != Some(serial))?;
        let name = self.textures.open.get(tag).map_or("Its picture", |o| o.name.rsplit('\\').next().unwrap_or(&o.name));
        Some(if undo { format!("{name} was painted since. Undo that first") } else { format!("{name} was painted since") })
    }

    /// The bitmaps' part of step `serial` of the meshes or the tags, back or
    /// again.
    pub(super) fn carried_follow(&mut self, serial: u64, undo: bool) {
        loop {
            let list = if undo { &mut self.textures.history } else { &mut self.textures.redo };
            let Some(i) = list.iter().rposition(|s| s.serial == serial) else { return };
            let step = list.remove(i);
            if !self.textures_take(step, undo) {
                return;
            }
        }
    }

    /// Step `serial` of the meshes or the tags, asked for from one of its
    /// bitmaps.
    fn carried_step(&mut self, serial: u64, undo: bool) -> bool {
        if self.tags.has_step(serial, undo) {
            return self.map_tags_step(serial, undo);
        }
        let mesh = &self.modeling.session;
        let next = if undo { mesh.step_serial() } else { mesh.redo_serial() };
        if next != Some(serial) {
            self.error(on_the_model(undo));
            return false;
        }
        self.run_model(if undo { ModelAction::Undo } else { ModelAction::Redo });
        true
    }

    /// Records a change to a bitmap's shape as an undo step. The redo
    /// steps, the Textures tool's and the bitmap's own, are dropped.
    fn note_shape(&mut self, tag: TagId, shape: Shape) {
        self.textures.history.push(Step {
            serial: self.tags.next_step(),
            kind: EditKind::Shape(tag, shape),
        });
        self.textures.redo.clear();
        for o in self.textures.open.values_mut() {
            o.bitmap.clear_redo();
        }
        self.textures.reshape_rev += 1;
        self.textures.generation += 1;
    }

    /// Adds an image to bitmap `tag` (see [`BitmapAction::AddImage`]) and
    /// shows it. Its index.
    fn add_image(
        &mut self,
        tag: TagId,
        from: Option<usize>,
        width: Option<u32>,
        height: Option<u32>,
        format: Option<PixelFormat>,
    ) -> Result<usize, String> {
        let index = self.new_image(tag, from, [width, height], format, None)?;
        self.textures.selected = Some(tag);
        self.textures.image = index;
        self.textures.face = 0;
        self.textures.slice = 0;
        self.textures.selection = None;
        let open = &self.textures.open[&tag];
        let info = &open.images[index];
        let from = info.added.as_ref().map_or(0, |a| a.from);
        let line = format!("{}: image {index} added, {}x{} {} from image {from}; the save moves the tag", open.name, info.width, info.height, info.format);
        self.info(line);
        Ok(index)
    }

    /// Adds each of `of`, an image of a bitmap, to that bitmap again as it is
    /// painted, each as a step: the new ones' indices. None is added when one
    /// can't be.
    pub(super) fn copy_images(&mut self, of: &[(TagId, usize)]) -> Result<Vec<usize>, String> {
        self.sync_textures();
        if self.textures.stroke.is_some() {
            return Err("Finish the stroke first".to_owned());
        }
        let mut out = Vec::with_capacity(of.len());
        for (tag, image) in of {
            match self.copy_image(*tag, *image) {
                Ok(index) => out.push(index),
                Err(why) => {
                    self.drop_images(out.len());
                    return Err(why);
                }
            }
        }
        Ok(out)
    }

    fn copy_image(&mut self, tag: TagId, image: usize) -> Result<usize, String> {
        self.ensure_bitmap(tag)?;
        let open = self.open_mut(tag)?;
        let info = open.images.get(image).ok_or_else(|| format!("{} has no image {image}", open.name))?;
        if let Some(why) = info.locked.as_ref().or(info.error.as_ref()) {
            return Err(format!("{}: {why}", open.name));
        }
        let layer = open.bitmap.layer(LayerId::new(image as u32, 0, 0)).ok_or_else(|| format!("{} has no pixels", open.name))?;
        let pixels = layer.canvas.clone();
        let size = [pixels.width(), pixels.height()].map(Some);
        self.new_image(tag, Some(image), size, None, Some(pixels))
    }

    /// Takes the newest `many` steps out again, each an image that was added,
    /// with nothing to do again.
    pub(super) fn drop_images(&mut self, many: usize) {
        for _ in 0..many {
            if let Some(Step { kind: EditKind::Shape(tag, shape), .. }) = self.textures.history.pop() {
                self.swap_shape(tag, shape, true);
            }
        }
    }

    /// Makes the newest `many` steps a part of step `serial` of the tags:
    /// they go back and again with it.
    pub(super) fn carry_with(&mut self, serial: u64, many: usize) {
        let from = self.textures.history.len().saturating_sub(many);
        let mut tags = Vec::new();
        for step in &mut self.textures.history[from..] {
            step.serial = serial;
            if !tags.contains(&step.tag()) {
                tags.push(step.tag());
            }
        }
        self.textures.carried.insert(serial, tags);
    }

    /// Adds an image to bitmap `tag` shaped like image `from` of it (the
    /// first by default), with `pixels` or blank: its index.
    fn new_image(
        &mut self,
        tag: TagId,
        from: Option<usize>,
        [width, height]: [Option<u32>; 2],
        format: Option<PixelFormat>,
        pixels: Option<bitmap_edit::Canvas>,
    ) -> Result<usize, String> {
        self.ensure_bitmap(tag)?;
        let table = self.bump_table().is_some();
        let open = self.open_mut(tag)?;
        let name = open.name.clone();
        if let Err(why) = &open.parts {
            return Err(format!("no image can be added: {why}"));
        }
        let from = from.unwrap_or(0);
        let src_info = open.images.get(from).ok_or_else(|| {
            format!(
                "image {from}: {name} has {} images to copy a new one from",
                open.images.len()
            )
        })?;
        let src = src_info
            .source
            .clone()
            .ok_or_else(|| format!("image {from} has no record"))?;
        if src.kind != tags::TextureKind::D2 {
            return Err(format!(
                "image {from} is not a flat picture: a new image copies one that is"
            ));
        }
        if src.lods[0].is_none() {
            return Err(format!(
                "image {from} stores only a lower mip in this map: copy another image"
            ));
        }
        let record = match &src_info.added {
            Some(a) => a.record.clone(),
            None => open
                .parts
                .as_ref()
                .ok()
                .and_then(|p| p.images.get(from))
                .cloned()
                .ok_or_else(|| format!("image {from} has no stored record"))?,
        };
        let width = width.unwrap_or(u32::from(src.dimensions[0]));
        let height = height.unwrap_or(u32::from(src.dimensions[1]));
        let format = format.unwrap_or(src.format);
        let format = assets::write::made_as(format, [width, height], table);
        let want = Reshape { width, height, format };
        bitmap_edit::check_size(want.width, want.height).map_err(|e| e.to_string())?;
        let (mut record, img) = bitmap_grow::added_image(&record, &src)?;
        let (img, fields) = assets::write::reshaped(&img, want).map_err(|e| e.to_string())?;
        for (at, b) in fields {
            let at = at as usize;
            record[at..at + b.len()].copy_from_slice(&b);
        }
        let index = open.images.len();
        let canvas = match pixels {
            Some(pixels) => pixels,
            None => bitmap_edit::Canvas::new(want.width, want.height, [0, 0, 0, 0])
                .map_err(|e| e.to_string())?,
        };
        let id = LayerId::new(index as u32, 0, 0);
        open.bitmap.add_layer(id, canvas, None);
        open.images.push(ImageInfo {
            index,
            width: want.width,
            height: want.height,
            depth: 1,
            format: format!("{:?}", want.format),
            kind: "D2".to_owned(),
            mips: img.mip_count,
            pixels: "new".to_owned(),
            layers: vec![id],
            locked: None,
            error: None,
            source: Some(img),
            added: Some(Added { from, record }),
        });
        self.note_shape(tag, Shape::AddImage { kept: None });
        Ok(index)
    }

    /// Adds a sequence to bitmap `tag` (see [`BitmapAction::AddSequence`]).
    fn add_sequence(
        &mut self,
        tag: TagId,
        first: usize,
        count: u16,
        label: &str,
    ) -> Result<usize, String> {
        self.ensure_bitmap(tag)?;
        let open = self.open_mut(tag)?;
        let parts = open
            .parts
            .as_ref()
            .map_err(|why| format!("no sequence can be added: {why}"))?;
        let images = open.images.len();
        if count == 0 || first + usize::from(count) > images {
            return Err(format!(
                "images {first} to {}: the bitmap has {images}",
                (first + usize::from(count)).saturating_sub(1)
            ));
        }
        if label.len() > 31 {
            return Err(format!("label {label:?} is over 31 bytes"));
        }
        let first16 = i16::try_from(first)
            .map_err(|_| format!("image {first} is past a sequence's reach"))?;
        let like = parts
            .sequences
            .first()
            .or(open.new_sequences.first())
            .cloned();
        let s = bitmap_grow::sequence(like.as_ref(), label, first16, count);
        let index = parts.sequences.len() + open.new_sequences.len();
        open.new_sequences.push(s);
        let name = open.name.clone();
        self.note_shape(tag, Shape::AddSequence { kept: None });
        self.info(format!(
            "{name}: sequence {index} {label:?} added, images {first} to {}",
            first + usize::from(count) - 1
        ));
        Ok(index)
    }

    /// Changes sequence `index` of bitmap `tag` with `edit`, as one undo
    /// step. An edit that changes nothing makes no step.
    fn edit_sequence(
        &mut self,
        tag: TagId,
        index: usize,
        edit: impl FnOnce(&mut Sequence, usize) -> Result<String, String>,
    ) -> Result<(), String> {
        self.ensure_bitmap(tag)?;
        let open = self.open_mut(tag)?;
        if let Err(why) = &open.parts {
            return Err(format!("no sequence can be edited: {why}"));
        }
        let images = open.images.len();
        let name = open.name.clone();
        let count = open.stored_sequences.len() + open.new_sequences.len();
        let seq = open
            .sequence_mut(index)
            .ok_or_else(|| format!("sequence {index}: the bitmap has {count}"))?;
        let was = seq.clone();
        let what = match edit(seq, images) {
            Ok(w) => w,
            Err(e) => {
                *seq = was;
                return Err(e);
            }
        };
        if *seq == was {
            return Ok(());
        }
        let now = seq.clone();
        self.note_shape(
            tag,
            Shape::EditSequence {
                index,
                was: Box::new(was),
                now: Box::new(now),
            },
        );
        self.info(format!("{name}: sequence {index} {what}"));
        Ok(())
    }

    fn set_sequence(
        &mut self,
        tag: TagId,
        index: usize,
        label: Option<String>,
        first: Option<usize>,
        count: Option<u16>,
    ) -> Result<(), String> {
        if label.as_ref().is_some_and(|l| l.len() > 31) {
            return Err("label is over 31 bytes".to_owned());
        }
        self.edit_sequence(tag, index, |s, images| {
            let f = first.map_or(Ok(i32::from(s.first_image())), |f| {
                i16::try_from(f)
                    .map(i32::from)
                    .map_err(|_| format!("image {f} is past a sequence's reach"))
            })?;
            let c = count.unwrap_or(s.image_count());
            if f < 0 || f as usize + usize::from(c) > images {
                return Err(format!("images {f} for {c}: the bitmap has {images}"));
            }
            let label = label.unwrap_or_else(|| s.label());
            let e = bitmap_grow::sequence(Some(s), &label, f as i16, c).entry;
            s.entry = e;
            Ok(format!("now {label:?}, images {f} for {c}"))
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn set_sprite(
        &mut self,
        tag: TagId,
        index: usize,
        sprite: Option<usize>,
        image: Option<usize>,
        bounds: Option<[f32; 4]>,
        registration: Option<[f32; 2]>,
    ) -> Result<(), String> {
        self.edit_sequence(tag, index, |s, images| {
            let target = match sprite {
                Some(k) if k < s.sprites.len() => k,
                Some(k) => return Err(format!("sprite {k}: the sequence has {}", s.sprites.len())),
                None => {
                    let base = match s.sprites.last() {
                        Some(last) => last.clone(),
                        None => bitmap_grow::new_sprite(s.first_image().max(0)),
                    };
                    s.sprites.push(base);
                    s.sprites.len() - 1
                }
            };
            let mut v = SpriteView::read(&s.sprites[target]);
            if let Some(i) = image {
                if i >= images {
                    return Err(format!("image {i}: the bitmap has {images}"));
                }
                v.image = i16::try_from(i).map_err(|_| format!("image {i} is too far"))?;
            }
            if let Some([l, r, t, b]) = bounds {
                (v.left, v.right, v.top, v.bottom) = (l, r, t, b);
            }
            if let Some(g) = registration {
                v.registration = g;
            }
            v.check()?;
            v.write(&mut s.sprites[target]);
            Ok(format!("sprite {target}: image {}", v.image))
        })
    }

    fn remove_sprite(&mut self, tag: TagId, index: usize, sprite: usize) -> Result<(), String> {
        self.edit_sequence(tag, index, |s, _| {
            if sprite >= s.sprites.len() {
                return Err(format!(
                    "sprite {sprite}: the sequence has {}",
                    s.sprites.len()
                ));
            }
            s.sprites.remove(sprite);
            Ok(format!("sprite {sprite} removed"))
        })
    }

    /// Undoes (or redoes) a shape step of bitmap `tag`; the step to put
    /// on the other stack.
    fn swap_shape(&mut self, tag: TagId, shape: Shape, undo: bool) -> Option<Shape> {
        let open = self.textures.open.get_mut(&tag)?;
        let out = match shape {
            Shape::AddImage { kept } => {
                if undo {
                    let info = open.images.pop()?;
                    let layers = open.bitmap.remove_image(info.index as u32);
                    self.textures.reshape.remove(&(tag, info.index));
                    #[cfg(feature = "native")]
                    let (name, index) = (open.name.clone(), info.index);
                    #[cfg(feature = "native")]
                    self.ui_screens.show_image(&name, index, None);
                    Shape::AddImage {
                        kept: Some(Box::new((info, layers))),
                    }
                } else {
                    let (info, layers) = *kept?;
                    open.bitmap.restore_layers(layers);
                    open.images.push(info);
                    Shape::AddImage { kept: None }
                }
            }
            Shape::Reshape { image, was, now } => {
                let set = if undo { was } else { now };
                match set {
                    Some(r) => self.textures.reshape.insert((tag, image), r),
                    None => self.textures.reshape.remove(&(tag, image)),
                };
                Shape::Reshape { image, was, now }
            }
            Shape::AddSequence { kept } => {
                if undo {
                    Shape::AddSequence {
                        kept: Some(open.new_sequences.pop()?),
                    }
                } else {
                    open.new_sequences.push(kept?);
                    Shape::AddSequence { kept: None }
                }
            }
            Shape::EditSequence { index, was, now } => {
                let set = if undo { &was } else { &now };
                *open.sequence_mut(index)? = (**set).clone();
                Shape::EditSequence { index, was, now }
            }
        };
        if let Some(open) = self.textures.open.get(&tag)
            && self.textures.image >= open.images.len()
            && self.textures.selected == Some(tag)
        {
            self.textures.image = open.images.len().saturating_sub(1);
            self.textures.face = 0;
            self.textures.slice = 0;
        }
        self.textures.reshape_rev += 1;
        self.textures.generation += 1;
        Some(out)
    }

    pub(crate) fn bitmap_action(&mut self, action: BitmapAction) -> Result<(), String> {
        match action {
            BitmapAction::Select { tag, image } => {
                self.ensure_bitmap(tag)?;
                let n = self.open_mut(tag)?.images.len();
                let image = image.min(n.saturating_sub(1));
                // The image already on the canvas keeps its selection,
                // preview and view: the API's reads select what they read.
                if self.textures.selected == Some(tag) && self.textures.image == image {
                    self.forget_clone_source_of_another_layer();
                    return Ok(());
                }
                self.textures.selected = Some(tag);
                self.textures.image = image;
                self.textures.face = 0;
                self.textures.slice = 0;
                self.textures.selection = None;
                self.textures.preview = None;
                self.forget_clone_source_of_another_layer();
            }
            BitmapAction::Layer { face, slice } => {
                self.textures.face = face;
                self.textures.slice = slice;
                self.textures.preview = None;
                self.forget_clone_source_of_another_layer();
            }
            BitmapAction::Apply { tag, op } => {
                self.ensure_bitmap(tag)?;
                let open = self.open_mut(tag)?;
                let applied = open.bitmap.apply(&op).map_err(|e| e.to_string())?;
                let bounds = open.bitmap.layer(op.layer()).map(|l| l.canvas.bounds());
                let (name, dirty) = (open.name.clone(), applied.dirty);
                self.note_edit(tag, applied);
                self.after_apply(tag, &op, bounds);
                self.info(format!(
                    "{name}: changed {}x{} pixels at {},{}",
                    dirty.w, dirty.h, dirty.x, dirty.y
                ));
            }
            BitmapAction::StrokeBegin { tag, layer } => {
                self.ensure_bitmap(tag)?;
                let brush = self.textures.paint_brush();
                if !brush.erase {
                    self.textures.remember(brush.color);
                }
                self.open_mut(tag)?
                    .bitmap
                    .begin_stroke(layer, brush)
                    .map_err(|e| e.to_string())?;
                self.textures.stroke = Some(tag);
            }
            BitmapAction::StrokeTo { x, y } => {
                // A drag whose begin was refused has no stroke: nothing to extend.
                let Some(tag) = self.textures.stroke else {
                    return Ok(());
                };
                self.open_mut(tag)?
                    .bitmap
                    .stroke_to(x, y)
                    .map_err(|e| e.to_string())?;
            }
            BitmapAction::StrokeEnd => {
                if let Some(tag) = self.textures.stroke.take()
                    && let Some(applied) = self
                        .textures
                        .open
                        .get_mut(&tag)
                        .and_then(|o| o.bitmap.end_stroke())
                {
                    self.note_edit(tag, applied);
                }
            }
            BitmapAction::CloneBegin {
                tag,
                layer,
                from,
                at,
            } => {
                self.ensure_bitmap(tag)?;
                let brush = self.textures.paint_brush();
                self.open_mut(tag)?
                    .bitmap
                    .begin_clone(layer, brush, from, at)
                    .map_err(|e| e.to_string())?;
                self.textures.stroke = Some(tag);
            }
            BitmapAction::Line {
                tag,
                layer,
                from,
                to,
            } => {
                self.ensure_bitmap(tag)?;
                let (tool, source, brush) = (
                    self.textures.tool,
                    self.textures.clone_source,
                    self.textures.paint_brush(),
                );
                let op = match (tool, source) {
                    (PaintTool::Clone, Some((source_layer, at))) => BitmapOp::Clone {
                        layer,
                        from: (source_layer != layer).then_some(source_layer),
                        source: at,
                        points: vec![from, to],
                        brush,
                    },
                    (PaintTool::Clone, None) => {
                        return Err(
                            "no clone source yet: click the canvas with the clone tool to set one"
                                .to_owned(),
                        );
                    }
                    _ => BitmapOp::Paint {
                        layer,
                        points: vec![from, to],
                        brush,
                    },
                };
                return self.bitmap_action(BitmapAction::Apply { tag, op });
            }
            BitmapAction::Import {
                tag,
                layer,
                rect,
                path,
            } => {
                let bytes = hostfs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                let (width, height, rgba) =
                    decode_png(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
                return self.bitmap_action(BitmapAction::Apply {
                    tag,
                    op: BitmapOp::Import {
                        layer,
                        rect,
                        width,
                        height,
                        rgba,
                    },
                });
            }
            BitmapAction::Export {
                tag,
                layer,
                mip,
                path,
            } => self.export_bitmap(tag, layer, mip, &path)?,
            BitmapAction::Undo => {
                if !self.textures_undo(true) {
                    self.info("nothing to undo");
                }
            }
            BitmapAction::Redo => {
                if !self.textures_undo(false) {
                    self.info("nothing to redo");
                }
            }
            BitmapAction::Reshape {
                tag,
                image,
                width,
                height,
                format,
            } => {
                self.ensure_bitmap(tag)?;
                let table = self.bump_table().is_some();
                if format == Some(PixelFormat::P8Bump) {
                    let name = &self.textures.open[&tag].name;
                    if !self.are_bumps(name, Some(tag), image) {
                        return Err("p8bump is for bumps, whose pixels are directions".to_owned());
                    }
                    if !table {
                        return Err("p8bump needs the game's list of directions, and no disc is open".to_owned());
                    }
                }
                self.textures.asked.insert((tag, image));
                let was = self.textures.reshape.get(&(tag, image)).copied();
                let open = self.open_mut(tag)?;
                let info = open
                    .images
                    .get(image)
                    .ok_or_else(|| format!("the bitmap has no image {image}"))?;
                if let Some(why) = info.locked.as_ref().or(info.error.as_ref()) {
                    return Err(format!("image {image} is not written: {why}"));
                }
                let src = info.source.clone().ok_or("the image has no record")?;
                let current = was.unwrap_or(Reshape {
                    width: u32::from(src.dimensions[0]),
                    height: u32::from(src.dimensions[1]),
                    format: src.format,
                });
                let (w, h) = (width.unwrap_or(current.width), height.unwrap_or(current.height));
                let its_size = [w, h] == [0, 1].map(|i| u32::from(src.dimensions[i]));
                let want = Reshape {
                    width: w,
                    height: h,
                    format: format.unwrap_or_else(|| assets::write::made_as(current.format, [w, h], table)),
                };
                let same = its_size && want.format == src.format;
                // Refuse now what the save would refuse later.
                if !same {
                    assets::write::reshaped(&src, want).map_err(|e| e.to_string())?;
                    bitmap_edit::check_size(w, h).map_err(|e| e.to_string())?;
                }
                let now = (!same).then_some(want);
                if was == now {
                    return Ok(());
                }
                match now {
                    Some(r) => self.textures.reshape.insert((tag, image), r),
                    None => self.textures.reshape.remove(&(tag, image)),
                };
                self.note_shape(tag, Shape::Reshape { image, was, now });
                self.info(format!(
                    "image {image}: {w}x{h} {:?} when saved",
                    want.format
                ));
            }
            BitmapAction::AddImage {
                tag,
                from,
                width,
                height,
                format,
            } => {
                self.add_image(tag, from, width, height, format)?;
            }
            BitmapAction::AddSequence {
                tag,
                first,
                count,
                label,
            } => {
                self.add_sequence(tag, first, count, &label)?;
            }
            BitmapAction::SetSequence {
                tag,
                sequence,
                label,
                first,
                count,
            } => {
                self.set_sequence(tag, sequence, label, first, count)?;
            }
            BitmapAction::SetSprite {
                tag,
                sequence,
                sprite,
                image,
                bounds,
                registration,
            } => {
                self.set_sprite(tag, sequence, sprite, image, bounds, registration)?;
            }
            BitmapAction::RemoveSprite {
                tag,
                sequence,
                sprite,
            } => {
                self.remove_sprite(tag, sequence, sprite)?;
            }
            BitmapAction::Preview(p) => self.bitmap_op_preview(p)?,
            BitmapAction::Copy { tag, layer } => {
                let r = self.bitmap_copy(tag, layer)?;
                self.info(format!("copied {}x{} pixels", r.w, r.h));
            }
            BitmapAction::Cut { tag, layer } => self.bitmap_cut(tag, layer)?,
            BitmapAction::Paste { tag, layer, at } => self.bitmap_paste(tag, layer, at)?,
            BitmapAction::SaveToPackage {
                tag,
                image,
                package,
            } => {
                let s = self.save_bitmap_to_package(tag, image, package.as_deref())?;
                self.info(format!(
                    "saved {} into {} as patch {}",
                    s.source, s.package, s.patch
                ));
            }
            BitmapAction::Revert(tag) => {
                let Some(open) = self.textures.open.get(&tag) else { return Ok(()) };
                if !self.textures.edited(open) {
                    return Ok(());
                }
                // Read first. A missing source or unreadable resource must
                // leave both the working copy and its history intact.
                let original = self.load_bitmap(tag)?;
                let open = self.textures.open.get(&tag).ok_or("bitmap closed during reload")?;
                for (image, old) in original.images.iter().zip(&open.images) {
                    if old.error.is_none() && let Some(error) = &image.error {
                        return Err(format!("Cannot reload {}: {error}", original.name));
                    }
                }
                let selected = self.textures.selected == Some(tag);
                let image = self.textures.image.min(original.images.len().saturating_sub(1));
                if self.textures.preview.as_ref().is_some_and(|(t, _)| *t == tag) {
                    self.textures.preview = None;
                }
                if self.textures.stroke == Some(tag) {
                    self.textures.stroke = None;
                }
                self.textures.generation += 1;
                self.textures.open.insert(tag, original);
                self.textures.reshape.retain(|(t, _), _| *t != tag);
                self.textures.sized.retain(|(t, _), _| *t != tag);
                let pushed = self.textures.pushed.remove(&tag).is_some();
                self.textures.kept.remove(&tag);
                let name = super::pixels::tag_text(&self.textures.open[&tag].name);
                self.pixels.forget(&name);
                if self.textures.last.as_ref().is_some_and(|(last, _)| *last == tag) {
                    self.textures.last = None;
                }
                self.textures.history.retain(|s| s.tag() != tag);
                self.textures.redo.retain(|s| s.tag() != tag);
                self.textures.carried.values_mut().for_each(|with| with.retain(|t| *t != tag));
                self.textures.reshape_rev += 1;
                if selected {
                    self.textures.selected = None;
                    self.bitmap_action(BitmapAction::Select { tag, image })?;
                }
                if pushed {
                    // Replace the session's queued writes too. The generation
                    // change above makes raw sync restore any live tiles.
                    self.push_bitmap_changes();
                }
            }
        }
        Ok(())
    }

    fn export_bitmap(
        &mut self,
        tag: TagId,
        layer: LayerId,
        mip: u32,
        path: &Path,
    ) -> Result<(), String> {
        #[cfg(feature = "native")]
        {
            let dir = path
                .parent()
                .filter(|d| !d.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            if let Some(repo) = super::ui_screens::git_checkout(dir) {
                return Err(format!(
                    "refused: {} is inside the Git checkout {}: {GIT_REFUSAL}",
                    path.display(),
                    repo.display()
                ));
            }
        }
        let (png, [ow, oh]) = self.bitmap_png(tag, layer, mip)?;
        if let Some(parent) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            hostfs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        hostfs::write(path, png).map_err(|e| format!("{}: {e}", path.display()))?;
        self.info(format!("exported {ow}x{oh} to {}", path.display()));
        Ok(())
    }

    /// Level `mip` of `layer` of bitmap `tag`, as it is painted, as a PNG, and
    /// its size.
    pub(crate) fn bitmap_png(&mut self, tag: TagId, layer: LayerId, mip: u32) -> Result<(Vec<u8>, [u32; 2]), String> {
        self.ensure_bitmap(tag)?;
        let open = self.open_mut(tag)?;
        let l = open
            .bitmap
            .layer(layer)
            .ok_or_else(|| format!("the bitmap has no layer {layer}"))?;
        let (w, h) = (l.canvas.width(), l.canvas.height());
        let mut rgba = l.canvas.to_rgba();
        let (mut ow, mut oh) = (w, h);
        if mip > 0 {
            let m = mip.min(15);
            ow = (w >> m).max(1);
            oh = (h >> m).max(1);
            rgba = resample(&rgba, w, h, ow, oh).map_err(|e| e.to_string())?;
        }
        let png = encode_png(ow, oh, &rgba).map_err(|e| e.to_string())?;
        let png = ::content::disc_mark::seal_png(&png).ok_or("The picture could not be marked")?;
        Ok((png, [ow, oh]))
    }

    /// Undo (or redo) the last Textures edit, whichever bitmap it was in.
    pub(crate) fn textures_undo(&mut self, undo: bool) -> bool {
        self.sync_textures();
        if self.textures.stroke.is_some() {
            return false;
        }
        let list = if undo {
            &mut self.textures.history
        } else {
            &mut self.textures.redo
        };
        let Some(step) = list.pop() else {
            return false;
        };
        if self.textures.carried.contains_key(&step.serial) {
            let serial = step.serial;
            let list = if undo { &mut self.textures.history } else { &mut self.textures.redo };
            list.push(step);
            return self.carried_step(serial, undo);
        }
        self.textures_take(step, undo)
    }

    /// Undo (or redo) the last Textures edit of bitmap `tag`, a step of its
    /// tab's document (docs/apps/studio/studio-flow.md, "Shared patterns"): the
    /// newest not undone, wherever it lies under other bitmaps' steps, or
    /// the oldest undone. Whether one moved.
    pub(super) fn textures_undo_in(&mut self, tag: TagId, undo: bool) -> bool {
        self.sync_textures();
        if self.textures.stroke.is_some() {
            return false;
        }
        let list = if undo {
            &mut self.textures.history
        } else {
            &mut self.textures.redo
        };
        let Some(i) = list.iter().rposition(|s| s.tag() == tag) else {
            return false;
        };
        let serial = list[i].serial;
        if self.textures.carried.contains_key(&serial) {
            return self.carried_step(serial, undo);
        }
        let list = if undo { &mut self.textures.history } else { &mut self.textures.redo };
        let step = list.remove(i);
        let done = self.textures_take(step, undo);
        // What went with it goes too, unless more was done there since.
        if done && let Some((other, its)) = self.textures.along.get(&serial).copied() {
            let next = if undo { self.textures.step_serial(other) } else { self.textures.redo_serial(other) };
            if next == Some(its) {
                self.textures_undo_in(other, undo);
            }
        }
        done
    }

    /// Move `step` to the other stack, taking the bitmap with it: a pixel
    /// edit is undone (or redone) in the bitmap's own history, and a shape
    /// step is swapped for its opposite. A step whose bitmap has lost its
    /// side of it is dropped. Whether the step was taken.
    fn textures_take(&mut self, step: Step, undo: bool) -> bool {
        let tag = step.tag();
        let moved = match step.kind {
            EditKind::Shape(_, shape) => {
                let Some(other) = self.swap_shape(tag, shape, undo) else {
                    return false;
                };
                Step {
                    serial: step.serial,
                    kind: EditKind::Shape(tag, other),
                }
            }
            EditKind::Picture { at, painted, .. } => {
                let bitmap = self.textures.open.get_mut(&tag).filter(|_| painted).map(|o| &mut o.bitmap);
                let applied = bitmap.and_then(|b| if undo { b.undo() } else { b.redo() });
                if painted && applied.is_none() {
                    return false;
                }
                if let Some(applied) = applied {
                    self.textures.last = Some((tag, applied));
                }
                self.picture_step(tag, at, undo);
                Step { serial: step.serial, kind: EditKind::Picture { tag, at, painted } }
            }
            EditKind::Pixels(_) => {
                let applied = self.textures.open.get_mut(&tag).and_then(|o| {
                    if undo {
                        o.bitmap.undo()
                    } else {
                        o.bitmap.redo()
                    }
                });
                let Some(applied) = applied else {
                    return false;
                };
                self.textures.last = Some((tag, applied));
                Step {
                    serial: step.serial,
                    kind: EditKind::Pixels(tag),
                }
            }
        };
        if undo {
            self.textures.redo.push(moved);
        } else {
            self.textures.history.push(moved);
        }
        true
    }
}

/// The pixels a layer changed since it was read, as one tight rectangle
/// per changed tile (the bounding box of the differing pixels), so a
/// block is re-encoded only where a pixel really changed.
pub(crate) fn tight_changes(l: &bitmap_edit::Layer) -> Vec<Rect> {
    let mut out = Vec::new();
    for (tx, ty) in l.changed_tiles() {
        let r = l.canvas.tile_rect(tx, ty);
        let (_, now) = l.canvas.read_rect(r);
        let (_, was) = l.source.read_rect(r);
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for (i, (a, b)) in now.chunks_exact(4).zip(was.chunks_exact(4)).enumerate() {
            if a != b {
                let (x, y) = (r.x + i as u32 % r.w, r.y + i as u32 / r.w);
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
        if x1 > x0 {
            out.push(Rect::new(x0, y0, x1 - x0, y1 - y0));
        }
    }
    out
}

/// How an image is written.
#[derive(Clone, Copy, Default)]
pub(super) struct AsAsked<'a> {
    /// A flat image as it is painted, at a size of its own.
    full: Option<&'a bitmap_edit::Canvas>,
    /// Another size or format than the stored ones.
    reshape: Option<Reshape>,
    /// Its alpha is a channel of its own, which weighs no colour when the
    /// size is another ([`App::alpha_apart`]).
    apart: bool,
}

/// An image's layers as RGBA planes in `(face, slice)` order, resampled to
/// the new size when `how` has one, and the volume depth.
pub(super) fn plane_data(
    open: &OpenBitmap,
    info: &ImageInfo,
    how: AsAsked<'_>,
) -> Result<(Vec<Vec<u8>>, u32), String> {
    let AsAsked { full, reshape, apart } = how;
    let src = info.source.as_ref().ok_or("the image has no record")?;
    let mut layers: Vec<&bitmap_edit::Layer> = info
        .layers
        .iter()
        .filter_map(|id| open.bitmap.layer(*id))
        .collect();
    layers.sort_by_key(|l| (l.id.face, l.id.slice));
    let depth = if src.kind == tags::TextureKind::D3 {
        u32::from(src.dimensions[2]).max(1)
    } else {
        1
    };
    let mut data = Vec::with_capacity(layers.len());
    let full = full.filter(|_| reshape.is_some() && layers.len() == 1);
    for l in layers {
        let canvas = full.unwrap_or(&l.canvas);
        data.push(match reshape {
            Some(r) => {
                let made = resample_part(canvas, canvas.bounds(), (r.width, r.height), apart);
                made.map_err(|e| e.to_string())?.1
            }
            None => canvas.to_rgba(),
        });
    }
    Ok((data, depth))
}

/// The write of one image of an open bitmap, its record at `image_at` (a
/// virtual address, or an offset into a moved tag's layout): `None` when
/// nothing about it changed. An added image is always written whole, at
/// the size and format asked.
fn plan_for(
    open: &OpenBitmap,
    info: &ImageInfo,
    how: AsAsked<'_>,
    image_at: u32,
    table: Option<&BumpTable>,
    files: &mut assets::ResourceFiles,
) -> Result<Option<assets::write::Plan>, String> {
    let layers: Vec<&bitmap_edit::Layer> = info
        .layers
        .iter()
        .filter_map(|id| open.bitmap.layer(*id))
        .collect();
    let src = info.source.as_ref().ok_or("the image has no record")?;
    let reshape = match (how.reshape, &info.added) {
        (None, Some(_)) => Some(Reshape {
            width: u32::from(src.dimensions[0]),
            height: u32::from(src.dimensions[1]),
            format: src.format,
        }),
        (r, _) => r,
    };
    if reshape.is_none() && !layers.iter().any(|l| l.is_edited()) {
        return Ok(None);
    }
    if let Some(why) = info.locked.as_ref().or(info.error.as_ref()) {
        return Err(format!("image {}: not written: {why}", info.index));
    }
    let (data, depth) = plane_data(open, info, AsAsked { reshape, ..how })?;
    let refs: Vec<&[u8]> = data.iter().map(Vec::as_slice).collect();
    let (width, height) = reshape.map_or(
        (u32::from(src.dimensions[0]), u32::from(src.dimensions[1])),
        |r| (r.width, r.height),
    );
    let dirty: Vec<Dirty> = layers
        .iter()
        .flat_map(|l| {
            tight_changes(l).into_iter().map(move |r| Dirty {
                face: l.id.face,
                slice: l.id.slice,
                rect: PixelRect::new(r.x, r.y, r.w, r.h),
            })
        })
        .collect();
    let edit = Edit {
        image: src,
        image_at,
        planes: Planes {
            width,
            height,
            depth,
            planes: &refs,
            palette: table,
        },
        dirty: &dirty,
        reshape,
        far_shared: open.far_shared.contains(&info.index),
    };
    plan_image(&edit, files)
        .map(Some)
        .map_err(|e| format!("image {}: {e}", info.index))
}

/// Why a format's image is shown but not edited, or `None`. Bumps kept as
/// numbers are when the game's `table` of them is there.
fn locked_reason(format: PixelFormat, table: bool) -> Option<String> {
    match format {
        PixelFormat::P8Bump if table => None,
        PixelFormat::P8Bump => Some("its bumps are numbers into a list in the game's program, which is not open".to_owned()),
        PixelFormat::P8 | PixelFormat::V8U8 | PixelFormat::G8B8 => Some(
            format!("{format:?} is data, not colour: its channels are not decoded as a picture"),
        ),
        _ => None,
    }
}
