//! Drafts, reference provenance and fitted results on the Make page.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tags::{PixelFormat, repo::TagKey};

use super::{App, Traits, View};
use crate::app::map_pack::Picture;
use crate::asset_maker::references::{
    Draft, MAX_REFERENCES, Media, Origin, Output, Part, Reference, Role, Run, Send, Target, access,
};
use crate::imagegen::{Alpha, RefOrigin, Reference as Attachment, Spec, fit};

const MAX_PNG: u64 = 72 * 1024 * 1024;

impl App {
    pub fn make_picture_open(
        &mut self,
        target: Option<Target>,
        update: bool,
    ) -> Result<(), String> {
        self.make_picture_open_rect(target, update, None)
    }

    pub(crate) fn make_picture_open_rect(
        &mut self,
        target: Option<Target>,
        update: bool,
        rect: Option<[u32; 4]>,
    ) -> Result<(), String> {
        if rect.is_some() && !matches!(&target, Some(Target::Bitmap { .. })) {
            return Err("Pick a bitmap image for the rectangle".into());
        }
        if update && target.is_none() {
            return Err("Pick a picture or material to update".into());
        }
        let world = self.session.world_rev();
        let mut references = Vec::new();
        let mut tag = String::new();
        match &target {
            Some(Target::Material { material }) => {
                let slots = self.make_material_slots(material)?;
                for (_, slot, _) in slots {
                    references.push(self.make_target_reference(&slot, Role::Shape)?);
                }
                tag = suggested_path(material, update);
            }
            Some(target @ Target::Bitmap { .. }) => {
                let reference = self.make_target_reference(target, Role::Shape)?;
                let reference = if let Some(rect) = rect {
                    let (width, height, rgba) =
                        bitmap_edit::decode_png(&reference.bytes).map_err(|why| why.to_string())?;
                    let crop = atlas_rect(rect, width, height)?;
                    let rgba = bitmap_edit::crop(&rgba, width, crop);
                    let png = bitmap_edit::encode_png(crop.w, crop.h, &rgba)
                        .map_err(|why| why.to_string())?;
                    self.make_reference(
                        &reference.name,
                        reference.role,
                        reference.origin,
                        &png,
                        reference.format,
                        reference.traits.mips,
                        reference.target,
                    )?
                } else {
                    reference
                };
                tag = suggested_path(&reference.name, update);
                references.push(reference);
            }
            None => {}
        }
        let original = references.first().cloned();
        let target = match target {
            Some(Target::Bitmap { .. }) => original.as_ref().and_then(|r| r.target.clone()),
            other => other,
        };
        let package = match &target {
            Some(Target::Bitmap {
                package: Some(package),
                ..
            }) => package.clone(),
            _ => String::new(),
        };
        self.open_page("make")?;
        self.make_show(View::Like);
        self.maker.ui.route = crate::asset_maker::Route::References;
        self.maker.ui.said = None;
        self.maker.ui.picture = Some(Draft {
            target,
            update,
            references,
            original,
            tag,
            package,
            world,
            rect,
            ..Draft::default()
        });
        Ok(())
    }

    pub fn make_picture_add(&mut self, target: Target, role: Role) -> Result<(), String> {
        self.picture_reference_room()?;
        let reference = match target {
            Target::Material { material } => {
                let slots = self.make_material_slots(&material)?;
                let (_, colour, _) = slots.first().ok_or("This material has no picture")?;
                self.make_target_reference(colour, role)?
            }
            bitmap => self.make_target_reference(&bitmap, role)?,
        };
        self.push_picture_reference(reference)
    }

    pub fn make_picture_add_file(&mut self, path: &Path, role: Role) -> Result<(), String> {
        self.picture_reference_room()?;
        let path = path
            .canonicalize()
            .map_err(|why| format!("{}: {why}", path.display()))?;
        let bytes = read_reference(&path)?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Picture");
        let origin = self.picture_file_origin(&path);
        let reference = self.make_reference(name, role, origin, &bytes, None, 0, None)?;
        self.push_picture_reference(reference)
    }

    /// The window hands over the original clipboard bytes, before decoding
    /// would lose the mark on a picture from the disc.
    pub(crate) fn make_picture_add_bytes(
        &mut self,
        name: &str,
        bytes: &[u8],
        role: Role,
    ) -> Result<(), String> {
        self.picture_reference_room()?;
        let reference = self.make_reference(name, role, Origin::Own, bytes, None, 0, None)?;
        self.push_picture_reference(reference)
    }

    fn picture_reference_room(&self) -> Result<(), String> {
        let draft = self.maker.ui.picture.as_ref().ok_or("Open Make first")?;
        if draft.references.len() >= MAX_REFERENCES {
            return Err(format!("Make takes up to {MAX_REFERENCES} references"));
        }
        Ok(())
    }

    fn push_picture_reference(&mut self, reference: Reference) -> Result<(), String> {
        let draft = self.maker.ui.picture.as_mut().ok_or("Open Make first")?;
        if draft.tag.is_empty() && reference.target.is_some() {
            draft.tag = suggested_path(&reference.name, false);
        }
        draft.references.push(reference);
        draft.run = None;
        Ok(())
    }

    /// Legacy APIs take files too. Recognise known Studio data by the
    /// canonical origin even when a caller gives it another name.
    pub(crate) fn picture_file_origin(&self, path: &Path) -> Origin {
        if crate::api::reference::is_reference_data(self, path) {
            return Origin::Disc;
        }
        if path
            .parent()
            .is_some_and(|dir| made_from_halo(&dir.join("make-picture.json")))
            || made_from_halo(&path.with_extension("provenance.json"))
        {
            return Origin::Disc;
        }
        let data = self.data_root();
        let data = data.canonicalize().unwrap_or(data);
        let Ok(relative) = path.strip_prefix(data) else {
            return Origin::Own;
        };
        if let Ok(inside) = relative.strip_prefix("packages") {
            if let Some(directory) = inside.components().next() {
                let manifest = self
                    .data_root()
                    .join("packages")
                    .join(directory.as_os_str())
                    .join(content::package::MANIFEST_FILE);
                if let Ok(text) = std::fs::read_to_string(manifest)
                    && let Ok(manifest) = content::package::Manifest::from_toml(&text)
                {
                    return if manifest.package.built_from_disc {
                        Origin::Disc
                    } else {
                        Origin::Own
                    };
                }
            }
        }
        Origin::Unknown
    }

    /// The Library picker can choose an image from a menu atlas even
    /// when the menu's map is not in front.
    pub(crate) fn make_bitmap_images(&mut self, bitmap: &str) -> Result<usize, String> {
        if let Ok(id) = self.resolve_bitmap(bitmap) {
            self.ensure_bitmap(id)?;
            return Ok(self.textures.open[&id].images.len());
        }
        let key = TagKey::new(map::FourCC(*b"bitm"), bitmap.replace('/', "\\"));
        let (mut map, _, id) = match self.tag_preview_source(&key) {
            Ok(found) => found,
            Err(_) => self.tag_locator_anywhere(&key)?.open(&key)?,
        };
        match tags::DecodedTag::read(&mut map, id)
            .map_err(|why| why.to_string())?
            .data
        {
            tags::TagData::Bitmap(b) => Ok(b.images.len()),
            _ => Err("This tag has no bitmap images".into()),
        }
    }

    fn make_target_reference(&mut self, target: &Target, role: Role) -> Result<Reference, String> {
        let Target::Bitmap {
            bitmap,
            image,
            package,
        } = target
        else {
            return Err("Pick a bitmap image".into());
        };
        let bitmap = bitmap.strip_prefix("bitm:").unwrap_or(bitmap);
        if let Some(package) = package {
            if *image != 0 {
                return Err("A package picture has one image".into());
            }
            let dir = crate::app::into_package::package_dir(&self.data_root(), package)
                .map_err(crate::app::into_package::words)?;
            let loaded = ::workspace::Loaded::from_dir(&dir).map_err(|e| e.to_string())?;
            let key = TagKey::new(map::FourCC(*b"bitm"), bitmap.replace('/', "\\"));
            let source = loaded
                .package
                .manifest
                .items
                .iter()
                .find_map(|item| {
                    (::workspace::added_tag(item).as_ref() == Some(&key))
                        .then_some(item.source.as_deref())
                        .flatten()
                })
                .ok_or_else(|| format!("{package} has no picture called {bitmap}"))?;
            let bytes = loaded
                .files
                .get(source)
                .ok_or("The picture file is missing")?;
            let sidecar = Path::new(source).with_extension("provenance.json");
            let made_from_halo = sidecar
                .to_str()
                .and_then(|path| loaded.files.get(path))
                .is_some_and(|record| provenance_has_halo(record));
            let origin = if loaded.package.manifest.package.built_from_disc || made_from_halo {
                Origin::Disc
            } else {
                Origin::Own
            };
            return self.make_reference(bitmap, role, origin, bytes, None, 0, Some(target.clone()));
        }
        let (name, format, mips, bytes) = if let Ok(id) = self.resolve_bitmap(bitmap) {
            self.ensure_bitmap(id)?;
            let open = &self.textures.open[&id];
            let info = open
                .images
                .get(*image)
                .ok_or_else(|| format!("{} has no image {image}", open.name))?;
            if info.depth > 1 || info.kind == "Cube" {
                return Err("Pick a flat, two-dimensional picture".into());
            }
            let name = open.name.clone();
            let format = self
                .textures
                .wanted(id, *image)
                .map(|w| w.format)
                .or_else(|| info.source.as_ref().map(|s| s.format));
            let mips = info.mips;
            let png = if let Some(canvas) = self.textures.at_its_size(id, *image) {
                bitmap_edit::encode_png(canvas.width(), canvas.height(), &canvas.to_rgba())
                    .map_err(|e| e.to_string())?
            } else {
                self.bitmap_png(id, bitmap_edit::LayerId::new(*image as u32, 0, 0), 0)?
                    .0
            };
            (name, format, mips, png)
        } else {
            // Menus, icons and Library tags can be shown with another map
            // open. Look up their source without switching the editor's map.
            let name = bitmap.replace('/', "\\");
            let key = TagKey::new(map::FourCC(*b"bitm"), name.clone());
            let (mut map, mut files, id) = match self.tag_preview_source(&key) {
                Ok(found) => found,
                Err(_) => self.tag_locator_anywhere(&key)?.open(&key)?,
            };
            let info = tags::Image::read(&mut map, id, *image).map_err(|e| e.to_string())?;
            if info.kind != tags::TextureKind::D2 {
                return Err("Pick a flat, two-dimensional picture".into());
            }
            let (picture, format) =
                crate::app::flat_picture::bitmap_picture_in(&mut map, &mut files, id, *image)?;
            let png = bitmap_edit::encode_png(picture.width, picture.height, &picture.rgba)
                .map_err(|e| e.to_string())?;
            (name, Some(format), info.mip_count, png)
        };
        let picked = Target::Bitmap {
            bitmap: name.clone(),
            image: *image,
            package: None,
        };
        self.make_reference(
            &name,
            role,
            Origin::Disc,
            &bytes,
            format,
            mips,
            Some(picked),
        )
    }

    fn make_reference(
        &mut self,
        name: &str,
        role: Role,
        origin: Origin,
        bytes: &[u8],
        format: Option<PixelFormat>,
        mips: u16,
        target: Option<Target>,
    ) -> Result<Reference, String> {
        if bytes.len() as u64 > MAX_PNG {
            return Err("The reference is too large".into());
        }
        let origin = if content::disc_mark::holds(bytes) {
            Origin::Disc
        } else {
            origin
        };
        let protected = access(origin, bytes, Media::Picture, Send::Api).is_err();
        let crate::app::texture_editor::Clip {
            width,
            height,
            rgba,
        } = crate::app::picture_files::read(bytes).map_err(|e| format!("{name}: {e}"))?;
        check_size((width, height))?;
        let format_name = format.map_or_else(|| "PNG".to_owned(), |f| format!("{f:?}"));
        let traits = Traits::measure_of(&rgba, width, height, &format_name, mips);
        let bytes = bitmap_edit::encode_png(width, height, &rgba).map_err(|e| e.to_string())?;
        let thumb = crate::app::flat_picture::shrink(
            &Picture {
                width,
                height,
                rgba,
            },
            112,
        );
        let thumbnail = bitmap_edit::encode_png(thumb.width, thumb.height, &thumb.rgba)
            .map_err(|e| e.to_string())?;
        // A thumbnail can itself be copied or chosen in another draft.
        let thumbnail = if protected {
            marked_picture(&thumbnail)?
        } else {
            thumbnail
        };
        self.maker.next_reference += 1;
        let root = self
            .data_root()
            .join("studio")
            .join("make")
            .join("references");
        std::fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
        let path = root.join(format!(
            "{}-{}.png",
            std::process::id(),
            self.maker.next_reference
        ));
        std::fs::write(&path, thumbnail).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Reference {
            name: name.into(),
            role,
            path,
            words_only: protected,
            send_pixels: true,
            traits,
            bytes: bytes.into(),
            origin,
            format,
            target,
        })
    }

    pub fn make_picture_source_account(&self) -> &'static str {
        match self.imagegen.source_name() {
            "codex" => "Your Codex account",
            "claude" => "Your Claude account",
            "openai" => "Your OpenAI API account",
            "fake" => "Local test source",
            id => id,
        }
    }

    pub fn make_picture_quote(&mut self) -> Result<Value, String> {
        let draft = self.maker.ui.picture.as_ref().ok_or("Open Make first")?;
        let size = draft_size(draft)?;
        let map_available = self.session.is_open();
        let update = draft.target.as_ref().filter(|_| draft.update).cloned();
        let (used_by, limitation) = match update {
            Some(target) => {
                self.sync_tags();
                let stamp = (
                    target.clone(),
                    self.session.world_rev(),
                    self.tags.rev(),
                    self.package_sets.rev(),
                );
                let cached = self
                    .maker
                    .picture_uses
                    .as_ref()
                    .filter(|(at, _)| at == &stamp);
                let uses = if let Some((_, used)) = cached {
                    used.clone()
                } else {
                    let used = self.make_picture_used_by(&target);
                    self.maker.picture_uses = Some((stamp, used.clone()));
                    used
                };
                match uses {
                    Ok(count) => (Some(count), None),
                    Err(why) => (None, Some(why)),
                }
            }
            None => (None, None),
        };
        Ok(json!({
            "source": self.imagegen.source_name(), "account": self.make_picture_source_account(),
            "size": size, "count": 1, "cost": self.imagegen.picture_cost(),
            "map_available": map_available, "used_by": used_by, "limitation": limitation,
        }))
    }

    /// An API caller may use owners' pictures or opt into measured words.
    pub fn make_picture_start(&mut self) -> Result<u64, String> {
        self.start_picture_draft(Send::Api, false)
    }

    pub fn make_picture_start_words(&mut self) -> Result<u64, String> {
        self.start_picture_draft(Send::Api, true)
    }

    /// Only the window's Make button or its keyboard shortcut uses this.
    pub(crate) fn make_picture_start_window(&mut self) -> Result<u64, String> {
        self.start_picture_draft(Send::WindowMake, false)
    }

    fn start_picture_draft(&mut self, send: Send, protected_words: bool) -> Result<u64, String> {
        let draft = self
            .maker
            .ui
            .picture
            .as_ref()
            .ok_or("Open Make first")?
            .clone();
        let size = draft_size(&draft)?;
        let candidates = draft
            .references
            .iter()
            .map(|r| {
                let mode = if !r.send_pixels || (r.words_only && protected_words) {
                    Send::Words
                } else {
                    send
                };
                access(r.origin, &r.bytes, Media::Picture, mode)
            })
            .collect::<Result<Vec<_>, _>>()?;
        if self.image_jobs().busy() {
            return Err("A picture is still being made".into());
        }
        if map_target(draft.target.as_ref()) && self.session.world_rev() != draft.world {
            return Err("The open map changed. Pick the target again".into());
        }
        if draft.update
            && let Some(target) = &draft.target
        {
            self.make_picture_used_by(target)?;
        }
        let material = match &draft.target {
            Some(Target::Material { material }) => Some(material.clone()),
            _ => None,
        };
        let mut parts = Vec::new();
        if let Some(material) = &material {
            for (role, slot, tile) in self.make_material_slots(material)? {
                let picked = if let Some(reference) = draft
                    .references
                    .iter()
                    .find(|r| r.target.as_ref() == Some(&slot))
                {
                    reference.clone()
                } else {
                    self.make_target_reference(&slot, Role::Shape)?
                };
                parts.push(Part {
                    role,
                    slot: Some(slot),
                    traits: Some(picked.traits),
                    format: picked.format,
                    tile,
                });
            }
        } else {
            let shape = sizing_reference(&draft);
            parts.push(Part {
                role: "picture".into(),
                slot: shape.and_then(|r| r.target.clone()),
                traits: shape.map(|r| r.traits.clone()),
                format: shape.and_then(|r| r.format),
                tile: false,
            });
        }
        if parts.is_empty() || parts.len() > MAX_REFERENCES {
            return Err("This material needs one to ten pictures".into());
        }
        let grid = atlas_grid(parts.len());
        let target_game = draft
            .original
            .as_ref()
            .map(|r| crate::api::tag_search_game_of(&r.name));
        let brief = if target_game.is_none_or(|game| game == "halo2") {
            crate::api::reference::image_brief(self, None)
                .ok()
                .flatten()
        } else {
            None
        };
        let (id, dir) = self.imagegen.next_dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut prompt = brief
            .as_ref()
            .map_or_else(String::new, |b| format!("{}\n\n", b.text));
        let notes = draft.notes.trim();
        prompt.push_str(if notes.is_empty() {
            "Make original artwork that follows the references and the intended use."
        } else {
            notes
        });
        let mut attachments = Vec::new();
        let mut reference_records = Vec::new();
        let mut disc_sent = Vec::new();
        for (reference, pixels) in draft.references.iter().zip(candidates) {
            if pixels {
                // Use the bytes snapshotted when this reference was picked.
                // Strip metadata while retaining the source in provenance.
                let path = dir.join(format!("picked-{}.png", attachments.len() + 1));
                let (w, h, rgba) =
                    bitmap_edit::decode_png(&reference.bytes).map_err(|e| e.to_string())?;
                let png = bitmap_edit::encode_png(w, h, &rgba).map_err(|e| e.to_string())?;
                let png = if reference.words_only {
                    marked_picture(&png)?
                } else {
                    png
                };
                std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display()))?;
                attachments.push(Attachment {
                    path,
                    origin: RefOrigin::Picked,
                });
                prompt.push_str(&format!(
                    "\nAttachment {} is for {}.",
                    attachments.len(),
                    reference.role.label().to_lowercase()
                ));
                if reference.origin == Origin::Disc {
                    disc_sent.push(json!({"name": reference.name, "target": reference.target, "role": reference.role}));
                }
            }
            prompt.push_str(&format!(
                "\nReference for {}. {}",
                reference.role.label().to_lowercase(),
                reference.traits.sentences()
            ));
            reference_records.push(json!({
                "name": reference.name, "target": reference.target, "role": reference.role, "sent_pixels": pixels,
                "origin": match reference.origin { Origin::Own => "own", Origin::Disc => "disc", Origin::Unknown => "unknown" },
                "traits": reference.traits.json(),
            }));
        }
        let props = parts.first().and_then(|part| part.traits.as_ref());
        let alpha = if material.is_some() || props.is_some_and(|p| p.transparent == 0.0) {
            Alpha::Opaque
        } else {
            Alpha::Auto
        };
        if material.is_some() {
            material_prompt(&mut prompt, &parts, grid);
        } else {
            prompt.push_str("\nDraw a single bitmap with no border or caption.");
            if alpha != Alpha::Opaque {
                prompt.push_str(" Keep the background genuinely transparent around the subject.");
            }
        }
        let spec = Spec {
            prompt,
            references: attachments,
            slot: None,
            size: Some((
                size.0.saturating_mul(grid.0).min(4096),
                size.1.saturating_mul(grid.1).min(4096),
            )),
            alpha,
            out: None,
            from: None,
            edit: None,
            tile: false,
            brief: brief.as_ref().map(|b| b.stamp()),
        };
        let provenance = json!({
            "kind": "Studio Make picture", "rect": draft.rect,
            "references": reference_records, "disc_sent": disc_sent,
            "made_from_halo_picture": !disc_sent.is_empty(),
            "recipient": self.imagegen.source_name(),
            "account": self.make_picture_source_account(),
            "sent_unix": crate::ai::budget::now(),
            "brief": brief.as_ref().map(|b| json!({"stamp": b.stamp(), "cards": b.cards})),
        });
        std::fs::write(dir.join("make-picture.json"), provenance.to_string())
            .map_err(|e| e.to_string())?;
        let job = self.imagegen.start(spec)?;
        debug_assert_eq!(id, job);
        self.maker.pictures.push(Run {
            job,
            parts,
            size,
            grid,
            material,
            outputs: Vec::new(),
            preview: None,
            why: None,
            kept: None,
            provenance,
            world: draft.world,
        });
        // The image jobs retain this many results. Avoid keeping empty
        // shells of jobs that are no longer available.
        let imagegen = &self.imagegen;
        self.maker
            .pictures
            .retain(|run| imagegen.job(run.job).is_some());
        if let Some(draft) = self.maker.ui.picture.as_mut() {
            draft.run = Some(job);
        }
        Ok(job)
    }

    pub fn make_picture_result(&mut self, id: u64) -> Result<Value, String> {
        self.imagegen.poll();
        let run = self
            .maker
            .pictures
            .iter()
            .position(|run| run.job == id)
            .ok_or_else(|| format!("No picture run {id}"))?;
        self.finish_picture_draft(run)?;
        let run = &self.maker.pictures[run];
        let job = self.imagegen.job(id).ok_or("The image job is gone")?;
        let why = run
            .why
            .as_deref()
            .or_else(|| job.error().map(|e| e.message()));
        let state = if why.is_some() {
            "failed"
        } else if run.preview.is_some() {
            "done"
        } else {
            "running"
        };
        let outputs = run
            .parts
            .iter()
            .enumerate()
            .map(|(i, part)| {
                json!({
                    "role": part.role, "state": state, "path": run.outputs.get(i).map(|o| &o.path),
                })
            })
            .collect::<Vec<_>>();
        Ok(
            json!({"id": id, "state": state, "outputs": outputs, "preview": run.preview, "why": why, "kept": run.kept}),
        )
    }

    fn finish_picture_draft(&mut self, index: usize) -> Result<(), String> {
        let run = &self.maker.pictures[index];
        if run.preview.is_some() || run.why.is_some() {
            return Ok(());
        }
        let job = self.imagegen.job(run.job).ok_or("The image job is gone")?;
        let Some(outcome) = job.outcome() else {
            return Ok(());
        };
        let mut provenance = run.provenance.clone();
        provenance["job"] = job.provenance();
        let baked = draft_outputs(run, &outcome.raw, &job.dir).and_then(|outputs| {
            let preview = if let Some(material) = &run.material {
                if !material.starts_with("graph:") && self.session.world_rev() != run.world {
                    return Err("The map changed before the material could be previewed".into());
                }
                self.make_material_preview(material, &outputs)?
            } else {
                outputs[0].path.clone()
            };
            Ok((outputs, preview))
        });
        let run = &mut self.maker.pictures[index];
        match baked {
            Ok((outputs, preview)) => {
                run.outputs = outputs;
                run.preview = Some(preview);
                run.provenance = provenance;
            }
            Err(why) => run.why = Some(why),
        }
        Ok(())
    }

    pub fn make_picture_keep(
        &mut self,
        id: u64,
        accept_used_by: Option<usize>,
    ) -> Result<Value, String> {
        let index = self
            .maker
            .pictures
            .iter()
            .position(|run| run.job == id)
            .ok_or_else(|| format!("No picture run {id}"))?;
        let run = &self.maker.pictures[index];
        if let Some(kept) = &run.kept {
            return Ok(kept.clone());
        }
        if run.preview.is_none() {
            return Err("Preview the finished picture first".into());
        }
        let draft = self
            .maker
            .ui
            .picture
            .as_ref()
            .filter(|d| d.run == Some(id))
            .ok_or("The draft changed. Make it again")?
            .clone();
        if let Some(target) = draft.control {
            let output = run.outputs.first().ok_or("No picture to keep")?;
            let png = read_reference(&output.path).map_err(|_| "Could not read the finished picture")?;
            target.keep(self, &png)?;
            let kept = json!({"control": target.label()});
            self.maker.pictures[index].kept = Some(kept.clone());
            return Ok(kept);
        }
        let mut outputs = run.outputs.clone();
        let provenance = run.provenance.clone();
        if (map_target(draft.target.as_ref()) || draft.map_only)
            && draft.world != self.session.world_rev()
        {
            return Err("The open map changed. Pick the target again".into());
        }
        if draft.update {
            let count =
                self.make_picture_used_by(draft.target.as_ref().ok_or("Pick what to update")?)?;
            if count > 1 && accept_used_by != Some(count) {
                return Err(format!(
                    "This picture is used by {count} things. Confirm the replacement"
                ));
            }
        }
        if draft.update
            && let Some(rect) = draft.rect
        {
            let target = draft.target.as_ref().ok_or("Pick the atlas to update")?;
            let current = self.make_target_reference(target, Role::Shape)?;
            let (width, height, mut rgba) =
                bitmap_edit::decode_png(&current.bytes).map_err(|e| e.to_string())?;
            let region = atlas_rect(rect, width, height)?;
            let output = outputs.first_mut().ok_or("No picture to keep")?;
            let (w, h, painted) = bitmap_edit::decode_png(&read_reference(&output.path)?)
                .map_err(|e| e.to_string())?;
            put_sprite(&mut rgba, width, region, (w, h), &painted)?;
            let bytes = bitmap_edit::encode_png(width, height, &rgba).map_err(|e| e.to_string())?;
            let path = output.path.with_file_name("updated-atlas.png");
            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
            output.path = path;
            output.traits = Some(current.traits);
        }
        let package =
            if draft.map_only {
                if !self.session.is_open() {
                    return Err("Open a map to keep it there".into());
                }
                None
            } else if draft.update && draft.package.trim().is_empty() {
                None
            } else {
                Some(self.save_package(
                    (!draft.package.trim().is_empty()).then_some(draft.package.trim()),
                )?)
            };
        let kept = self.keep_made_pictures(
            &outputs,
            draft.target.as_ref(),
            draft.update,
            package.as_deref(),
            draft.tag.trim(),
            provenance,
        )?;
        self.maker.pictures[index].kept = Some(kept.clone());
        Ok(kept)
    }
}

pub(crate) fn marked_picture(png: &[u8]) -> Result<Vec<u8>, String> {
    if content::disc_mark::holds(png) {
        return Ok(png.to_vec());
    }
    content::disc_mark::seal_png(png).ok_or_else(|| "The picture could not be marked".into())
}

pub(crate) fn read_reference(path: &Path) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_PNG + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() as u64 > MAX_PNG {
        return Err("The reference is too large".into());
    }
    Ok(bytes)
}

pub(crate) fn provenance_has_halo(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Value>(bytes).is_ok_and(|v| v["made_from_halo_picture"] == true)
}

fn made_from_halo(path: &Path) -> bool {
    std::fs::read(path).is_ok_and(|bytes| provenance_has_halo(&bytes))
}

fn suggested_path(name: &str, update: bool) -> String {
    let name = name.split_once(':').map_or(name, |(_, path)| path);
    if update {
        name.to_owned()
    } else {
        format!("{name}_made")
    }
}

fn map_target(target: Option<&Target>) -> bool {
    match target {
        Some(Target::Bitmap { package, .. }) => package.is_none(),
        Some(Target::Material { material }) => !material.starts_with("graph:"),
        None => false,
    }
}

fn sizing_reference(draft: &Draft) -> Option<&Reference> {
    draft
        .original
        .as_ref()
        .or_else(|| draft.references.iter().find(|r| r.role == Role::Shape))
        .or_else(|| draft.references.first())
}

fn check_size(size: (u32, u32)) -> Result<(u32, u32), String> {
    if (1..=4096).contains(&size.0) && (1..=4096).contains(&size.1) {
        Ok(size)
    } else {
        Err("Each side must be between 1 and 4096 pixels".into())
    }
}

fn draft_size(draft: &Draft) -> Result<(u32, u32), String> {
    let from = |r: &Reference| (r.traits.width, r.traits.height);
    check_size(
        draft
            .original
            .as_ref()
            .map(from)
            .or(draft.size)
            .or_else(|| sizing_reference(draft).map(from))
            .unwrap_or((512, 512)),
    )
}

fn atlas_rect(
    [x, y, w, h]: [u32; 4],
    width: u32,
    height: u32,
) -> Result<bitmap_edit::Rect, String> {
    if w == 0 || h == 0 || x >= width || y >= height || w > width - x || h > height - y {
        return Err("The sprite rectangle is outside the picture".into());
    }
    Ok(bitmap_edit::Rect::new(x, y, w, h))
}

fn put_sprite(
    atlas: &mut [u8],
    width: u32,
    rect: bitmap_edit::Rect,
    size: (u32, u32),
    sprite: &[u8],
) -> Result<(), String> {
    if (rect.w, rect.h) != size {
        return Err("The preview no longer fits the sprite rectangle".into());
    }
    for (row, pixels) in sprite.chunks_exact((rect.w * 4) as usize).enumerate() {
        let at = ((rect.y as usize + row) * width as usize + rect.x as usize) * 4;
        atlas[at..at + pixels.len()].copy_from_slice(pixels);
    }
    Ok(())
}

fn atlas_grid(count: usize) -> (u32, u32) {
    let columns = match count {
        1 => 1,
        2..=4 => 2,
        _ => 3,
    };
    (columns, (count as u32).div_ceil(columns))
}

fn material_prompt(prompt: &mut String, parts: &[Part], (columns, rows): (u32, u32)) {
    prompt.push_str(&format!(
        "\nMake a texture atlas with exactly {columns} columns and {rows} rows of equal cells, flush to the edges. No gutter, borders, captions, labels or lighting. Every cell shows the same surface with its features aligned pixel for pixel."));
    for (index, part) in parts.iter().enumerate() {
        let channel = match part.role.split('-').next().unwrap_or_default() {
            "bumps" => "grayscale height, with white high and black low",
            "shine" => "grayscale shine mask, with white shiny and black matte",
            "glow" => "self-light colour on black",
            "opacity" => "grayscale opacity, with white opaque",
            "detail" => "detail texture",
            _ => "base colour",
        };
        let col = index as u32 % columns + 1;
        let row = index as u32 / columns + 1;
        prompt.push_str(&format!("\nRow {row}, column {col}: {channel}."));
        if part.tile {
            prompt.push_str(" It repeats seamlessly on both axes.");
        }
    }
}

fn draft_outputs(run: &Run, raw: &Path, dir: &Path) -> Result<Vec<Output>, String> {
    let bytes = read_reference(raw)?;
    let (width, height, source) = bitmap_edit::decode_png(&bytes).map_err(|e| e.to_string())?;
    run.parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            let (width, height, pixels) = atlas_cell(&source, (width, height), run.grid, index)?;
            let size = if run.material.is_some() {
                part.traits
                    .as_ref()
                    .map_or(run.size, |t| (t.width, t.height))
            } else {
                run.size
            };
            let (w, h) = check_size(size)?;
            let bumps = part.role.starts_with("bumps") || part.format == Some(PixelFormat::P8Bump);
            let alpha = if part.traits.as_ref().is_some_and(|p| p.transparent == 0.0)
                || run.material.is_some()
            {
                Alpha::Opaque
            } else if part.traits.as_ref().is_some_and(|p| p.transparent > 0.0)
                && pixels.chunks_exact(4).all(|p| p[3] == 255)
            {
                if matches!(part.format, Some(PixelFormat::A8 | PixelFormat::Ay8)) {
                    Alpha::Luma
                } else {
                    Alpha::Key
                }
            } else {
                Alpha::Auto
            };
            let mut pixels = if run.material.is_some() {
                bitmap_edit::resample(&pixels, width, height, w, h).map_err(|e| e.to_string())?
            } else {
                fit::fit(
                    &pixels,
                    width,
                    height,
                    w,
                    h,
                    part.format.filter(|f| fit::writable(*f)),
                    alpha,
                )?
                .rgba
            };
            if part.tile {
                match_edges(&mut pixels, w as usize, h as usize);
            }
            if bumps {
                pixels = bitmap_edit::bumps_of(w, h, &pixels).map_err(|e| e.to_string())?;
                if part.tile {
                    match_edges(&mut pixels, w as usize, h as usize);
                }
            }
            let png = bitmap_edit::encode_png(w, h, &pixels).map_err(|e| e.to_string())?;
            let path = dir.join(format!("made-{index}.png"));
            std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(Output {
                role: part.role.clone(),
                path,
                slot: part.slot.clone(),
                traits: part.traits.clone(),
            })
        })
        .collect()
}

fn atlas_cell(
    source: &[u8],
    (width, height): (u32, u32),
    (columns, rows): (u32, u32),
    index: usize,
) -> Result<(u32, u32, Vec<u8>), String> {
    let (col, row) = (index as u32 % columns, index as u32 / columns);
    let (left, top) = (width * col / columns, height * row / rows);
    let (right, bottom) = (width * (col + 1) / columns, height * (row + 1) / rows);
    if right <= left || bottom <= top || bottom > height || right > width {
        return Err("The generated picture is too small for the material's maps".into());
    }
    let pixels = (top..bottom)
        .flat_map(|y| {
            let range = ((y * width + left) * 4) as usize..((y * width + right) * 4) as usize;
            source[range].iter().copied()
        })
        .collect();
    Ok((right - left, bottom - top, pixels))
}

fn match_edges(pixels: &mut [u8], w: usize, h: usize) {
    // At the seam the pair agrees; fade the adjustment into the image.
    fn pair(pixels: &mut [u8], a: usize, b: usize, distance: usize, band: usize) {
        for channel in 0..4 {
            let (a, b) = (a * 4 + channel, b * 4 + channel);
            let first = usize::from(pixels[a]);
            let second = usize::from(pixels[b]);
            let centre = (first + second).div_ceil(2);
            pixels[a] = ((centre * (band - distance) + first * distance) / band) as u8;
            pixels[b] = ((centre * (band - distance) + second * distance) / band) as u8;
        }
    }
    let band_x = (w / 2).min((w / 12).max(1));
    let band_y = (h / 2).min((h / 12).max(1));
    for y in 0..h {
        for x in 0..band_x {
            pair(pixels, y * w + x, y * w + w - 1 - x, x, band_x);
        }
    }
    for y in 0..band_y {
        for x in 0..w {
            pair(pixels, y * w + x, (h - 1 - y) * w + x, y, band_y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updating_one_sprite_keeps_other_atlas_pixels() {
        let mut atlas = vec![255; 4 * 3 * 4];
        let region = atlas_rect([1, 1, 2, 1], 4, 3).unwrap();
        put_sprite(&mut atlas, 4, region, (2, 1), &[0; 8]).unwrap();
        assert_eq!(&atlas[..20], &[255; 20]);
        assert_eq!(&atlas[20..28], &[0; 8]);
        assert_eq!(&atlas[28..], &[255; 20]);
        assert!(atlas_rect([3, 0, 2, 1], 4, 3).is_err());
    }

    #[test]
    fn material_cells_keep_their_order_and_close_both_seams() {
        let sheet = (0..35).flat_map(|i| [i, 0, 0, 255]).collect::<Vec<u8>>();
        let (w, h, mut cell) = atlas_cell(&sheet, (7, 5), (2, 2), 3).unwrap();
        assert_eq!((w, h), (4, 3));
        assert_eq!((cell[0], cell[4 * 11]), (17, 34));
        match_edges(&mut cell, w as usize, h as usize);
        assert!(
            cell.chunks_exact((w * 4) as usize)
                .all(|r| r[..4] == r[r.len() - 4..])
        );
        assert_eq!(cell[..16], cell[32..]);
    }
}
