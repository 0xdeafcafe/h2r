//! The Pixels bench's document (docs/apps/studio/pixels.md): one bitmap tag
//! being painted, as a stack of layers over the image (`workspace::pixels`).
//! Every edit goes through [`App`]'s `pixels_*` methods, the ones the bench's
//! mouse and the `pixels.*` methods both call.
//!
//! A stroke reaches a paired game on the next frame the way every bitmap
//! edit does: the composite is written into the open map's copy of the
//! bitmap (`bitmap_edit::BitmapOp::Import`), and the pairing's raw sync sends
//! the changed tiles (`play::raw_sync`). That needs the tag in the open map
//! at the document's size; a resize or a format is a patch that reloads.
//! Save writes the flattened PNG and the layers into the package and puts
//! one `raw` patch in the package's list, in the scope the edit strip names.
use ::workspace::patches::{self, Patch, RawOp};
use ::workspace::pixels::{self as px, Brush, Doc, Tool};
use bitmap_edit::{BitmapOp, LayerId, Rect};
use content::package::Maps;
use map::TagId;

use super::sound_import::package_dir;
use super::textures::BitmapAction;
use super::{Action, App};

/// What the bench is doing with its pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pen {
    Brush,
    Erase,
    Fill,
    Picker,
}

impl Pen {
    pub const ALL: [Pen; 4] = [Pen::Brush, Pen::Erase, Pen::Fill, Pen::Picker];

    pub fn label(self) -> &'static str {
        match self {
            Pen::Brush => "Brush",
            Pen::Erase => "Erase",
            Pen::Fill => "Fill",
            Pen::Picker => "Picker",
        }
    }
}

/// The bench's state.
pub struct Pixels {
    /// The tag being painted as `bitm:<path>`.
    pub tag: Option<String>,
    pub doc: Option<Doc>,
    /// Other edited documents, with the layer that was active. Live map
    /// handles are resolved again when the tag comes back into view.
    drafts: std::collections::BTreeMap<String, (Doc, usize)>,
    /// The open map's bitmap the strokes are sent to, with its size.
    pub live: Option<(TagId, (u32, u32))>,
    pub pen: Pen,
    pub brush: Brush,
    pub tolerance: u8,
    /// The layer strokes go to.
    pub active: usize,
    pub zoom: f32,
    pub mip: usize,
    pub show_wires: bool,
    /// The UV edges of the model open in edit mode, as (u0, v0, u1, v1).
    pub wires: Vec<[f32; 4]>,
    /// The typed import path, resize fields and format of the panel.
    pub path: String,
    pub size: [i32; 2],
    /// What the last action said.
    pub status: String,
    /// The points of the drag in progress, in pixels; the stroke is made
    /// when the button is released.
    pub drag: Vec<[f32; 2]>,
    /// The composite the canvas shows, with the revision it was made at.
    pub shown: Option<(u64, Vec<u8>)>,
    /// The revision last sent to the game.
    sent: u64,
}

impl Default for Pixels {
    fn default() -> Self {
        Self {
            tag: None,
            doc: None,
            drafts: Default::default(),
            live: None,
            pen: Pen::Brush,
            brush: Brush::default(),
            tolerance: 0,
            active: 0,
            zoom: 4.0,
            mip: 0,
            show_wires: true,
            wires: Vec::new(),
            path: String::new(),
            size: [0, 0],
            status: String::new(),
            drag: Vec::new(),
            shown: None,
            sent: 0,
        }
    }
}

impl Pixels {
    pub(crate) fn unsaved(&self) -> impl Iterator<Item = &str> {
        self.tag.as_deref().filter(|_| self.doc.as_ref().is_some_and(Doc::is_edited))
            .into_iter().chain(self.drafts.keys().map(String::as_str))
    }
}

/// `tag` as `bitm:<path>`, a bare path taken as a bitmap.
pub fn tag_text(tag: &str) -> String {
    match tag.split_once(':') {
        Some(_) => tag.replace('/', "\\"),
        None => format!("bitm:{}", tag.replace('/', "\\")),
    }
}

impl App {
    /// The document, or why there is none.
    pub fn pixels_doc(&mut self) -> Result<&mut Doc, String> {
        self.pixels
            .doc
            .as_mut()
            .ok_or_else(|| "no bitmap is open in Pixels: import a PNG (pixels.import) or open a bitmap".to_owned())
    }

    /// Make `tag` the one being painted. The document is the open map's
    /// image 0 of that bitmap when there is one (its pixels as the disc has
    /// them); otherwise the package's saved layers, when `package` has them;
    /// otherwise there is none until a PNG is imported.
    pub fn pixels_open(&mut self, tag: &str, package: Option<&str>) -> Result<(), String> {
        let tag = tag_text(tag);
        if self.pixels.tag.as_deref() == Some(&tag) && self.pixels.doc.is_some() {
            return Ok(());
        }
        // Prepare the next document before moving anything out of the old
        // one. A malformed package cannot strand the user's active work.
        let mut next = None;
        let mut live = None;
        let path = tag.split_once(':').map_or(tag.as_str(), |(_, p)| p).to_owned();
        if let Ok(id) = self.resolve_bitmap(&path)
            && self
                .perform(Action::Bitmap(BitmapAction::Select { tag: id, image: 0 }), false)
                .is_ok()
        {
            let layer = LayerId::new(0, 0, 0);
            let read = self.textures.open.get(&id).and_then(|o| {
                let l = o.bitmap.layer(layer)?;
                let (w, h) = (l.canvas.width(), l.canvas.height());
                let (_, rgba) = o.bitmap.pixels(layer, Rect::new(0, 0, w, h)).ok()?;
                Some((w, h, rgba))
            });
            if let Some((w, h, rgba)) = read {
                live = Some((id, (w, h)));
                if !self.pixels.drafts.contains_key(&tag) {
                    next = Some(Doc::new(w, h, rgba)?);
                }
            }
        }
        if !self.pixels.drafts.contains_key(&tag)
            && let Some(pkg) = package.map(str::to_owned).or_else(|| self.edit_target())
            && let Ok(dir) = package_dir(&self.data_root(), &pkg)
        {
            let read = |p: &str| std::fs::read(dir.join(p)).ok();
            if let Some(saved) = Doc::load(&px::name_of(&tag), &read)? {
                // The saved layers win over the disc's pixels: they are what
                // the package patches the tag to.
                next = Some(saved);
            }
        }
        let px = &mut self.pixels;
        if let (Some(previous), Some(doc)) = (px.tag.take(), px.doc.take())
            && doc.is_edited()
        {
            px.drafts.insert(previous, (doc, px.active));
        }
        px.active = 0;
        if let Some((draft, layer)) = px.drafts.remove(&tag) {
            next = Some(draft);
            px.active = layer;
        }
        px.tag = Some(tag);
        px.doc = next;
        px.live = live;
        px.shown = None;
        px.sent = 0;
        px.mip = 0;
        px.drag.clear();
        px.status.clear();
        self.pixels_sync_size();
        Ok(())
    }

    /// Read the UV edges of the model open in the Modeling tool's edit mode
    /// into `pixels.wires` (none when no model is in edit mode).
    pub fn pixels_wires(&mut self) {
        self.pixels.wires.clear();
        let g = &self.modeling.session;
        let Some(t) = g.active else {
            return;
        };
        let Some(mesh) = g.mesh(t) else {
            return;
        };
        for f in mesh.face_ids() {
            for l in mesh.face_loops(f) {
                let (a, b) = (mesh.corner(l).uv, mesh.corner(mesh.loop_next(l)).uv);
                self.pixels.wires.push([a[0], a[1], b[0], b[1]]);
            }
        }
    }

    fn pixels_sync_size(&mut self) {
        if let Some(d) = &self.pixels.doc {
            self.pixels.size = [d.width() as i32, d.height() as i32];
        }
    }

    /// Start a document from a PNG (the image), or add it as a layer.
    /// Answers the layer it went to.
    pub fn pixels_import(
        &mut self,
        tag: &str,
        png: &[u8],
        as_layer: Option<&str>,
    ) -> Result<usize, String> {
        let tag = tag_text(tag);
        if self.pixels.tag.as_deref() != Some(&tag) {
            self.pixels_open(&tag, None)?;
        }
        let layer = match (self.pixels.doc.as_mut(), as_layer) {
            (None, _) => {
                self.pixels.doc = Some(Doc::from_png(png)?);
                0
            }
            (Some(d), Some(name)) => d.import_layer(name, png)?,
            (Some(d), None) => {
                d.import_base(png)?;
                0
            }
        };
        self.pixels.active = layer;
        self.pixels_sync_size();
        Ok(layer)
    }

    /// Send the composite to the paired game when the document is the open
    /// map's bitmap at its size and something changed since the last send.
    /// Answers `Ok(true)` when it went, `Ok(false)` with the reason in the
    /// status when it cannot.
    pub fn pixels_send(&mut self) -> Result<bool, String> {
        let Some((id, size)) = self.pixels.live else {
            self.pixels.status = "not in the open scenario: saved edits reload".into();
            return Ok(false);
        };
        let Some(d) = self.pixels.doc.as_ref() else {
            return Ok(false);
        };
        if (d.width(), d.height()) != size {
            self.pixels.status = "resized: the patch reloads the map".into();
            return Ok(false);
        }
        if d.rev() == self.pixels.sent {
            return Ok(true);
        }
        let (rev, rgba) = (d.rev(), d.composite());
        let op = BitmapOp::Import {
            layer: LayerId::new(0, 0, 0),
            rect: None,
            width: size.0,
            height: size.1,
            rgba,
        };
        self.perform(Action::Bitmap(BitmapAction::Apply { tag: id, op }), false)
            .map_err(|e| e.to_string())?;
        self.pixels.sent = rev;
        Ok(true)
    }

    /// One pointer action of the bench's pen over `points` of the active
    /// layer. Answers the pixels changed (the picker answers 0 and sets the
    /// brush colour).
    pub fn pixels_pen(&mut self, pen: Pen, points: &[[f32; 2]]) -> Result<usize, String> {
        let (active, brush, tol) = (self.pixels.active, self.pixels.brush, self.pixels.tolerance);
        let d = self.pixels_doc()?;
        let first = *points.first().ok_or("a stroke needs a point")?;
        let texel = |p: [f32; 2]| [p[0].max(0.0) as u32, p[1].max(0.0) as u32];
        let n = match pen {
            Pen::Brush => d.stroke(active, Tool::Brush, &brush, points)?,
            Pen::Erase => d.stroke(active, Tool::Erase, &brush, points)?,
            Pen::Fill => d.fill(active, texel(first), brush.color, tol)?,
            Pen::Picker => {
                let c = d.pick(texel(first))?;
                self.pixels.brush.color = c;
                0
            }
        };
        if n > 0 {
            self.pixels_send()?;
        }
        Ok(n)
    }

    pub fn pixels_undo(&mut self, redo: bool) -> Result<bool, String> {
        let d = self.pixels_doc()?;
        let done = if redo { d.redo() } else { d.undo() }.is_some();
        if done {
            let n = d.layers().len();
            self.pixels.active = self.pixels.active.min(n - 1);
            self.pixels_sync_size();
            self.pixels_send()?;
        }
        Ok(done)
    }

    /// Save the Pixels draft of `tag` (a tag of [`Pixels::unsaved`]) as
    /// the bench's Save does, into the write target: the unsaved-edits
    /// list's Save. The draft comes into the bench to be saved, and the
    /// bitmap the bench had open comes back after.
    pub fn pixels_save_draft(&mut self, tag: &str) -> Result<(), String> {
        let tag = tag_text(tag);
        let before = self.pixels.tag.clone().filter(|t| *t != tag);
        self.pixels_open(&tag, None)?;
        let saved = self.pixels_save(None, None).map(|_| ());
        if let Some(back) = before {
            let _ = self.pixels_open(&back, None);
        }
        saved
    }

    /// Save into `package` (the write target by default): the PNG and the
    /// layers under `sources/`, and one `raw` patch for the tag in `maps`
    /// (the edit strip's scope by default). The patch updates the one of the
    /// same tag and maps. Answers the patch's id.
    pub fn pixels_save(&mut self, package: Option<&str>, maps: Option<Maps>) -> Result<(String, String), String> {
        let tag = self.pixels.tag.clone().ok_or("no bitmap is open in Pixels")?;
        let pkg = self.patch_package(package);
        let data = self.data_root();
        if package_dir(&data, &pkg).is_err() && pkg == "scratch" {
            super::package_doc::new(&data, "scratch", "Scratch").map_err(|e| e.to_string())?;
        }
        let dir = package_dir(&data, &pkg).map_err(|e| format!("{e:?}"))?;
        let name = px::name_of(&tag);
        let files = self.pixels_doc()?.files(&name)?;
        for (rel, bytes) in &files {
            let path = dir.join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
            }
            content::store::write_atomic(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        let maps = maps.unwrap_or_else(|| self.default_maps(&tag));
        let source = px::source_path(&name);
        let mut id = String::new();
        self.patches_edit(&pkg, |list| {
            let same = list
                .iter_mut()
                .find(|p| p.tag == tag && p.maps == maps && p.raw.is_some());
            match same {
                Some(p) => {
                    id = p.id.clone();
                    if let Some(r) = p.raw.as_mut() {
                        r.source = source.clone();
                    }
                }
                None => {
                    id = patches::next_id(list);
                    list.push(Patch {
                        id: id.clone(),
                        label: Some(format!("{name} painted")),
                        tag: tag.clone(),
                        maps: maps.clone(),
                        on: true,
                        block: Vec::new(),
                        set: Vec::new(),
                        raw: Some(RawOp {
                            image: Some(0),
                            source: source.clone(),
                            was: None,
                        }),
                        new: None,
                        take: None,
                    });
                }
            }
            Ok(())
        })?;
        if let Some(d) = self.pixels.doc.as_mut() {
            d.mark_saved();
        }
        Ok((pkg, id))
    }
}
