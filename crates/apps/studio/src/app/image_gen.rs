//! Image generation on the app (docs/apps/studio/agent-api/agent-api-media.md,
//! "Generating images"): the slot and the references read from the open map, a job
//! started on [`crate::imagegen::ImageGen`], and the picture applied,
//! accepted or discarded through the bitmap's own edits, so the page,
//! `image.*` and `bitmap.*` make the same undo steps and saves.
//!
//! - **Apply** writes the fitted picture into its slot as one undo step
//!   (`App::picture_replace`: into the picture's document where it has one,
//!   else a `BitmapOp::Import`), after keeping the slot's pixels as
//!   `original.png` in the job's directory. From there it shows
//!   where the slot is used: the picture's page, the UI Screens tool's
//!   picture and `ui.render` (through the disc's picture of the bitmap,
//!   `UiScreens::show_image`), and the paired game (the Textures tool's
//!   live sync, `play::raw_sync`).
//! - **Accept** keeps it: an applied picture stays as the bitmap's edit
//!   and saves with the map (`doc.save`). The provenance is written into
//!   the job's directory, logged, and with `save` copied beside the art.
//! - **Discard** takes it out: the import's undo step while it is still
//!   the newest step of that bitmap, else the original pixels imported
//!   back.

use std::path::{Path, PathBuf};

use bitmap_edit::LayerId;
use map::TagId;

use super::{App, Doc};
use super::pixels::MakeFrom;
use super::shell::Dest;
use super::textures::BitmapAction;
use crate::imagegen::{Alpha, Applied, RefOrigin, Reference, Slot, Spec};

/// The layer of a document that has a picture made for it.
const MADE: &str = "Made";

/// A reference as asked: a PNG file, or an image of a bitmap of the open
/// map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefInput {
    File(PathBuf),
    Map { bitmap: String, image: usize },
}

/// A generation as the picture's page or `image.generate` asks for it.
#[derive(Clone, Debug, PartialEq)]
pub struct GenInput {
    pub prompt: String,
    pub references: Vec<RefInput>,
    /// The bitmap (named as `bitmap.*` names one) and image the picture
    /// is for.
    pub slot: Option<(String, usize)>,
    pub size: Option<(u32, u32)>,
    pub alpha: Alpha,
    pub out: Option<PathBuf>,
    pub from: Option<u64>,
}

pub use crate::imagegen::edit::EditMask;

/// What another page asks of a picture it shows.
#[derive(Clone, Debug, PartialEq)]
pub enum ImageAction {
    /// Have an image of a bitmap made, on the picture's own page.
    Open { bitmap: String, image: usize },
    /// Add an image to the bitmap, shaped like image `like`, and have it
    /// made.
    NewSlot { bitmap: String, like: usize },
}

impl App {
    /// The image generation jobs; finished ones collected first.
    pub fn image_jobs(&mut self) -> &crate::imagegen::ImageGen {
        self.imagegen.poll();
        &self.imagegen
    }

    /// Image `image` of bitmap `bitmap` of the open map as a slot: the size
    /// it is painted at, which its document may have made another than the
    /// map's, and the format a save writes it in.
    pub fn image_slot(&mut self, bitmap: &str, image: usize) -> Result<Slot, String> {
        self.sync_textures();
        let tag = self.resolve_bitmap(bitmap)?;
        self.ensure_bitmap(tag)?;
        let open = &self.textures.open[&tag];
        let info = open.images.get(image).ok_or_else(|| {
            format!("image {image}: {} has {} images", open.name, open.images.len())
        })?;
        if let Some(why) = info.locked.as_ref().or(info.error.as_ref()) {
            return Err(format!("image {image} of {} is not written: {why}", open.name));
        }
        if info.depth > 1 || info.kind == "Cube" {
            return Err(format!(
                "image {image} of {} is a {} image: a generated picture goes into a 2D one",
                open.name, info.kind
            ));
        }
        let format = match self.textures.wanted(tag, image) {
            Some(r) => r.format,
            None => info
                .source
                .as_ref()
                .map(|s| s.format)
                .ok_or_else(|| format!("image {image} of {} has no record", open.name))?,
        };
        // Bumps kept as numbers have the table of them here, or were refused.
        if format != tags::PixelFormat::P8Bump && !crate::imagegen::fit::writable(format) {
            return Err(format!(
                "image {image} of {} is {format:?}, not a picture format ick writes",
                open.name
            ));
        }
        let own = self.textures.at_its_size(tag, image).map(|c| (c.width(), c.height()));
        let (width, height) = own.unwrap_or((info.width, info.height));
        Ok(Slot {
            tag,
            bitmap: open.name.clone(),
            image,
            width,
            height,
            format,
            bumps: self.are_bumps(&open.name, Some(tag), image),
        })
    }

    /// Writes image `image` of bitmap `tag` to `path` as it is painted, at
    /// the size it is painted at.
    pub(super) fn slot_export(&mut self, tag: TagId, image: usize, path: &Path) -> Result<(), String> {
        let Some(own) = self.textures.at_its_size(tag, image) else {
            let layer = LayerId::new(image as u32, 0, 0);
            return self.bitmap_action(BitmapAction::Export { tag, layer, mip: 0, path: path.to_owned() });
        };
        let png = bitmap_edit::encode_png(own.width(), own.height(), &own.to_rgba()).map_err(|e| e.to_string())?;
        std::fs::write(path, png).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Has image `image` of bitmap `tag` be the picture at `path`, as one
    /// step.
    fn slot_import(&mut self, tag: TagId, image: usize, path: &Path) -> Result<(), String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (w, h, rgba) = bitmap_edit::decode_png(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        self.picture_replace(tag, LayerId::new(image as u32, 0, 0), MADE, (w, h), rgba)
    }

    /// A new slot for a picture: an image added to `bitmap` after its last
    /// (`BitmapAction::AddImage`, one Textures undo step), shaped like
    /// image `like` or at `size`. Its index; `image.generate` with
    /// `image: "new"` makes one, then generates into it.
    pub fn image_new_slot(
        &mut self,
        bitmap: &str,
        like: usize,
        size: Option<(u32, u32)>,
    ) -> Result<usize, String> {
        self.sync_textures();
        let tag = self.resolve_bitmap(bitmap)?;
        self.bitmap_action(BitmapAction::AddImage {
            tag,
            from: Some(like),
            width: size.map(|s| s.0),
            height: size.map(|s| s.1),
            format: None,
        })?;
        Ok(self.textures.open[&tag].images.len() - 1)
    }

    /// Starts a generation: the slot read, map references exported into
    /// the job's directory, the job started. Its id.
    pub fn image_generate(&mut self, input: GenInput) -> Result<u64, String> {
        self.start_image(input, None, false, None, None)
    }

    /// [`Self::image_generate`] steered by a reference brief: the caller
    /// has put its text before the prompt and refused disc references
    /// (`image.generate {brief}`); the provenance records the stamp.
    pub fn image_generate_briefed(
        &mut self,
        input: GenInput,
        brief: reference_kit::brief::Stamp,
    ) -> Result<u64, String> {
        self.start_image(input, None, false, Some(brief), None)
    }

    /// `n` candidates of one request as one batch (a set of "make one like
    /// this"): the first starts the batch, the rest join it. Each is a job
    /// of its own, steered by `brief` when there is one.
    pub fn image_generate_set(
        &mut self,
        input: GenInput,
        n: usize,
        brief: Option<reference_kit::brief::Stamp>,
    ) -> Result<Vec<u64>, String> {
        self.image_generate_set_by(input, n, brief, None)
    }

    /// As [`Self::image_generate_set`], made by `source` in place of the one
    /// that is set ([`Self::image_source`]).
    pub(crate) fn image_generate_set_by(
        &mut self,
        input: GenInput,
        n: usize,
        brief: Option<reference_kit::brief::Stamp>,
        source: Option<std::sync::Arc<dyn crate::imagegen::ImageSource>>,
    ) -> Result<Vec<u64>, String> {
        let mut ids = Vec::with_capacity(n);
        for _ in 0..n {
            match self.start_image(input.clone(), None, !ids.is_empty(), brief.clone(), source.clone()) {
                Ok(id) => ids.push(id),
                Err(e) if ids.is_empty() => return Err(e),
                Err(e) => return Err(format!("candidates {ids:?} started; the rest could not: {e}")),
            }
        }
        Ok(ids)
    }

    /// What makes pictures by the name `id`: `None` when that is what is set
    /// already.
    pub(crate) fn image_source(
        &self,
        id: &str,
    ) -> Result<Option<std::sync::Arc<dyn crate::imagegen::ImageSource>>, String> {
        match id {
            id if id == self.imagegen.source_name() => Ok(None),
            "claude" => Ok(Some(std::sync::Arc::new(crate::imagegen::claude::ClaudeCli::default()))),
            "codex" => Ok(Some(std::sync::Arc::new(crate::codex_link::Linked(self.codex.clone())))),
            id => Err(format!("unknown picture source {id:?}, choose codex or claude")),
        }
    }

    pub fn image_edit(&mut self, input: GenInput, mask: EditMask) -> Result<u64, String> {
        self.start_image(input, Some(mask), false, None, None)
    }

    pub fn image_variations(&mut self, input: GenInput, n: usize) -> Result<Vec<u64>, String> {
        if !(1..=8).contains(&n) {
            return Err("request between one and eight variations".into());
        }
        let mut ids = Vec::with_capacity(n);
        for _ in 0..n {
            match self.start_image(input.clone(), Some(EditMask::Full), !ids.is_empty(), None, None) {
                Ok(id) => ids.push(id),
                Err(e) if ids.is_empty() => return Err(e),
                Err(e) => return Err(format!("variation jobs {ids:?} started; remaining jobs could not start: {e}")),
            }
        }
        Ok(ids)
    }

    pub(super) fn start_image(
        &mut self,
        input: GenInput,
        mask: Option<EditMask>,
        batch_member: bool,
        brief: Option<reference_kit::brief::Stamp>,
        source: Option<std::sync::Arc<dyn crate::imagegen::ImageSource>>,
    ) -> Result<u64, String> {
        self.imagegen.poll();
        if !batch_member && self.imagegen.busy() {
            return Err("an image is still being generated: wait for it (image.result)".into());
        }
        let slot = match &input.slot {
            Some((bitmap, image)) => Some(self.image_slot(bitmap, *image)?),
            None => None,
        };
        if let Some((w, h)) = input.size
            && (w == 0 || h == 0 || w > 4096 || h > 4096)
        {
            return Err("size is [w, h], each 1 to 4096".into());
        }
        let (_, dir) = self.imagegen.next_dir();
        let tile = matches!(&mask, Some(EditMask::Tile));
        let mut edit = None;
        if let Some(slot) = &slot {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let path = dir.join("input.png");
            self.slot_export(slot.tag, slot.image, &path)?;
            if let Some(mask) = mask {
                edit = Some(crate::imagegen::edit::prepare(&dir, &path, mask)?);
            }
        } else if mask.is_some() {
            return Err("an edit needs a bitmap slot".into());
        }
        let refs_dir = dir.join("references");
        let mut references = Vec::new();
        for (i, r) in input.references.iter().enumerate() {
            references.push(match r {
                RefInput::File(path) => {
                    if !path.is_file() {
                        return Err(format!("reference {} is not a file", path.display()));
                    }
                    Reference {
                        path: path.clone(),
                        origin: RefOrigin::File,
                    }
                }
                RefInput::Map { bitmap, image } => {
                    let tag = self.resolve_bitmap(bitmap)?;
                    self.ensure_bitmap(tag)?;
                    let name = self.textures.open[&tag].name.clone();
                    std::fs::create_dir_all(&refs_dir)
                        .map_err(|e| format!("{}: {e}", refs_dir.display()))?;
                    let path = refs_dir.join(format!("{i}-{}-{image}.png", short(&name)));
                    self.bitmap_action(BitmapAction::Export {
                        tag,
                        layer: LayerId::new(*image as u32, 0, 0),
                        mip: 0,
                        path: path.clone(),
                    })?;
                    Reference {
                        path,
                        origin: RefOrigin::Map {
                            bitmap: name,
                            image: *image,
                        },
                    }
                }
            });
        }
        let spec = Spec {
            edit,
            tile,
            prompt: input.prompt,
            references,
            slot,
            size: input.size,
            alpha: input.alpha,
            out: input.out,
            from: input.from,
            brief,
        };
        let what = spec
            .slot
            .as_ref()
            .map(|s| format!(" for {} image {}", s.bitmap, s.image))
            .unwrap_or_default();
        let n = spec.references.len();
        let provider = source.as_ref().map_or(self.imagegen.source_name(), |s| s.name());
        let id = if batch_member {
            self.imagegen.start_member(spec)?
        } else if let Some(source) = source {
            self.imagegen.start_with(spec, source)?
        } else {
            self.imagegen.start(spec)?
        };
        self.info(format!(
            "image {id}: generating{what} with {} and {n} reference{}",
            provider,
            if n == 1 { "" } else { "s" }
        ));
        Ok(id)
    }

    /// A finished job's slot (none for a job made to a size), or why it
    /// has no picture.
    fn done(&mut self, id: u64) -> Result<Option<Slot>, String> {
        self.imagegen.poll();
        let job = self
            .imagegen
            .job(id)
            .ok_or_else(|| format!("no image {id} (image.result lists the last ones)"))?;
        if let Some(e) = job.error() {
            return Err(format!("image {id} failed: {e}"));
        }
        if job.outcome().is_none() {
            return Err(format!("image {id} is still being generated"));
        }
        Ok(job.spec.slot.clone())
    }

    /// A finished job's slot and fitted picture, or why there is none.
    fn finished(&mut self, id: u64) -> Result<(Slot, PathBuf), String> {
        let slot = self.done(id)?.ok_or_else(|| {
            format!("image {id} has no slot: generate it with a bitmap to write it into one")
        })?;
        let fitted = self
            .imagegen
            .job(id)
            .and_then(|j| j.outcome())
            .map(|o| o.fitted.clone())
            .ok_or_else(|| format!("image {id} has no picture"))?;
        Ok((slot, fitted))
    }

    /// Writes job `id`'s fitted picture into its slot as one undo step.
    pub fn image_apply(&mut self, id: u64) -> Result<String, String> {
        let (slot, fitted) = self.finished(id)?;
        let tag = self.slot_tag(&slot)?;
        let job = self.imagegen.job(id).expect("finished checked it");
        let rev = self.textures.open[&tag].bitmap.rev();
        if job.applied.as_ref().is_some_and(|a| a.tag == tag && a.rev == rev) {
            return Ok(format!("image {id} is already in {} image {}", slot.bitmap, slot.image));
        }
        let original = job.dir.join("original.png");
        self.bitmap_action(BitmapAction::Select {
            tag,
            image: slot.image,
        })?;
        self.slot_export(tag, slot.image, &original)?;
        self.slot_import(tag, slot.image, &fitted)?;
        let rev = self.textures.open.get(&tag).map_or(0, |o| o.bitmap.rev());
        self.show_in_ui(&slot, Some(&fitted));
        if let Some(job) = self.imagegen.job_mut(id) {
            job.applied = Some(Applied {
                tag,
                image: slot.image,
                rev,
                original,
            });
            job.discarded = false;
        }
        let line = format!(
            "image {id}: in {} image {} ({}x{} {:?}); accept keeps it, discard takes it out",
            slot.bitmap, slot.image, slot.width, slot.height, slot.format
        );
        self.info(line.clone());
        Ok(line)
    }

    /// Keeps job `id`'s picture (applying it first when it has a slot and
    /// is not in it yet) and records its provenance; with `save`, copies
    /// the generator's picture, the fitted one and the provenance into
    /// that directory. A job made to a size has no slot: accepting it
    /// keeps the art and its provenance for a slot made later. The files
    /// written.
    pub fn image_accept(&mut self, id: u64, save: Option<&Path>) -> Result<Vec<PathBuf>, String> {
        let slot = self.done(id)?;
        if slot.is_some() {
            self.image_apply(id)?;
        }
        let job = self.imagegen.job_mut(id).expect("finished checked it");
        job.accepted = Some(Vec::new());
        let mut written = vec![job.write_provenance()?];
        if let Some(dir) = save {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let o = job.outcome().expect("finished checked it").clone();
            let stem = match &slot {
                Some(s) => format!("{}-{}", short(&s.bitmap), s.image),
                None => format!("image-{id}"),
            };
            for (from, name) in [
                (&o.raw, format!("{stem}.png")),
                (&o.fitted, format!("{stem}.fitted.png")),
            ] {
                let to = dir.join(name);
                std::fs::copy(from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
                written.push(to);
            }
            let prov = dir.join(format!("{stem}.provenance.json"));
            let text = serde_json::to_string_pretty(&job.provenance()).map_err(|e| e.to_string())?;
            std::fs::write(&prov, text + "\n").map_err(|e| format!("{}: {e}", prov.display()))?;
            written.push(prov);
        }
        job.accepted = Some(written.clone());
        let _ = job.write_provenance();
        let refs = job.spec.references.len();
        let generator = job.outcome().map(|o| o.generator.clone()).unwrap_or_default();
        let prompt = job.spec.prompt.clone();
        let into = match &slot {
            Some(s) => format!("into {} image {} (saves with the map)", s.bitmap, s.image),
            None => "with no slot (the art and its provenance are kept)".to_owned(),
        };
        self.info(format!(
            "image {id}: accepted {into}; generator {generator}, {refs} reference{}, prompt {prompt:?}",
            if refs == 1 { "" } else { "s" },
        ));
        Ok(written)
    }

    /// Fits job `id`'s kept picture again with `alpha` (`image.refit`).
    /// The fitted picture is rewritten in place, so a review candidate
    /// shows it at once; a job in its slot has the new fit written as an
    /// undo step of its own: when its import is still the bitmap's newest
    /// step it is undone first, so the slot's original pixels stay the
    /// original, else the fit is imported over the slot and a discard
    /// imports the original back.
    pub fn image_refit(&mut self, id: u64, alpha: Alpha) -> Result<String, String> {
        self.imagegen.poll();
        let job = self
            .imagegen
            .job_mut(id)
            .ok_or_else(|| format!("no image {id} (image.result lists the last ones)"))?;
        job.refit(alpha)?;
        let used = job.outcome().map_or(alpha, |o| o.alpha);
        let applied = job.applied.clone();
        let slot = job.spec.slot.clone();
        let mut how = "the fitted picture is rewritten";
        if let (Some(applied), Some(slot)) = (applied, slot) {
            self.sync_textures();
            let rev = self.textures.open.get(&applied.tag).map(|o| o.bitmap.rev());
            if rev == Some(applied.rev) && self.textures.last_step() == Some(applied.tag) {
                self.bitmap_action(BitmapAction::Undo)?;
                if let Some(job) = self.imagegen.job_mut(id) {
                    job.applied = None;
                }
                self.image_apply(id)?;
            } else {
                let fitted = self
                    .imagegen
                    .job(id)
                    .and_then(|j| j.outcome())
                    .map(|o| o.fitted.clone())
                    .ok_or_else(|| format!("image {id} has no picture"))?;
                self.slot_import(applied.tag, applied.image, &fitted)?;
                self.show_in_ui(&slot, Some(&fitted));
                // Never the bitmap's revision: a discard imports the
                // original back, as after any later edit.
                if let Some(a) = self.imagegen.job_mut(id).and_then(|j| j.applied.as_mut()) {
                    a.rev = u64::MAX;
                }
            }
            how = "the slot has the new fit as one undo step";
        }
        let line = format!("image {id}: fitted again with alpha {}; {how}", used.name());
        self.info(line.clone());
        Ok(line)
    }

    /// Takes job `id`'s picture out of its slot.
    pub fn image_discard(&mut self, id: u64) -> Result<String, String> {
        self.imagegen.poll();
        let job = self
            .imagegen
            .job(id)
            .ok_or_else(|| format!("no image {id} (image.result lists the last ones)"))?;
        let Some(applied) = job.applied.clone() else {
            if let Some(job) = self.imagegen.job_mut(id) {
                job.discarded = true;
            }
            return Ok(format!("image {id} was not in a slot: nothing to take out"));
        };
        let slot = job.spec.slot.clone();
        self.sync_textures();
        let rev = self
            .textures
            .open
            .get(&applied.tag)
            .map(|o| o.bitmap.rev());
        let how = if rev == Some(applied.rev) && self.textures.last_step() == Some(applied.tag) {
            self.bitmap_action(BitmapAction::Undo)?;
            "undone"
        } else {
            self.slot_import(applied.tag, applied.image, &applied.original)?;
            "its original pixels imported back (later edits came after it)"
        };
        if let Some(slot) = &slot {
            self.show_in_ui(slot, None);
        }
        if let Some(job) = self.imagegen.job_mut(id) {
            job.applied = None;
            job.accepted = None;
            job.discarded = true;
            let _ = job.write_provenance();
        }
        let line = format!("image {id}: taken out, {how}");
        self.info(line.clone());
        Ok(line)
    }

    /// The slot's tag in the open map now (the map may have been opened
    /// again since the job started).
    fn slot_tag(&mut self, slot: &Slot) -> Result<TagId, String> {
        let tag = self.resolve_bitmap(&slot.bitmap)?;
        self.ensure_bitmap(tag)?;
        Ok(tag)
    }

    /// Shows `png` for the slot in the UI Screens tool's pictures, or the
    /// disc's pixels again with `None`. A bitmap the disc's
    /// `mainmenu.map` does not have is left alone.
    fn show_in_ui(&mut self, slot: &Slot, png: Option<&Path>) {
        let rgba = png.and_then(|p| {
            let bytes = std::fs::read(p).ok()?;
            bitmap_edit::decode_png(&bytes).ok()
        });
        self.ui_screens.show_image(&slot.bitmap, slot.image, rgba);
    }

    /// Runs one [`ImageAction`], logging why it failed.
    pub(super) fn run_image(&mut self, action: ImageAction) {
        let done = match action {
            ImageAction::Open { bitmap, image } => self.picture_make(&bitmap, image),
            ImageAction::NewSlot { bitmap, like } => {
                self.image_new_slot(&bitmap, like, None).and_then(|image| self.picture_make(&bitmap, image))
            }
        };
        if let Err(e) = done {
            self.error(format!("image: {e}"));
        }
    }

    /// Brings image `image` of `bitmap` forward on its page, to have it made.
    fn picture_make(&mut self, bitmap: &str, image: usize) -> Result<(), String> {
        let tag = self.resolve_bitmap(bitmap)?;
        self.ensure_bitmap(tag)?;
        self.go(Dest::Doc(Doc::Tag(tag)))?;
        self.pixels.make_from = Some(MakeFrom {
            at: Some(LayerId::new(image as u32, 0, 0)),
            ..MakeFrom::default()
        });
        Ok(())
    }
}

/// The last part of a tag path, for file names.
fn short(path: &str) -> String {
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect()
}
