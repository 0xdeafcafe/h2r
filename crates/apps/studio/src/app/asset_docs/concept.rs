//! The pictures of an asset: four tries at once from its words, more like
//! one of them, the model sheet, and pictures of the person's own.
//!
//! A picture from the disc leaves this computer only by a press in the
//! window ([`Send::WindowMake`]): picking it and pressing Make is the yes. A
//! picture made from one says so in the file beside it, and is held to the
//! same rule.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use asset_flow::doc::UNITS_PER_METRE;
use asset_flow::{Asset, Kind, Sheet, Try, Way, sheet};
use serde_json::json;
use tags::repo::TagKey;

use super::super::App;
use super::super::asset_maker::picture_references::{marked_picture, read_reference};
use super::super::graph::Address;
use super::super::map_pack::Picture;
use super::super::object_pictures::Stands;
use super::decode;
use crate::asset_maker::references::{Media, Origin, Send, access};
use crate::codex_link::{LinkError, STALE};
use crate::imagegen::{Alpha, RefOrigin, Reference, Spec};

/// How many tries are made at once.
pub(crate) const TRIES: usize = 4;
/// The most pictures it goes by.
pub(crate) const LIKES: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JobSort {
    Try,
    Sheet,
}

/// A picture that is being made.
#[derive(Clone, Debug)]
pub(crate) struct Asked {
    pub job: u64,
    pub sort: JobSort,
    words: String,
    /// A picture from the disc was sent for it.
    from_the_disc: bool,
}

/// What a picture is asked for with.
struct Attached {
    says: String,
    png: Vec<u8>,
    origin: Origin,
}

/// The tag a picture to go by names, when it is not a file of the package.
pub(crate) fn tag_of(like: &str) -> Option<TagKey> {
    let (group, path) = like.split_once(':')?;
    Some(TagKey::new(tags::defs::parse_fourcc(group)?, path))
}

fn thing(asset: &Asset) -> &'static str {
    match asset.kind {
        Kind::Vehicle => "vehicle",
        Kind::Weapon => "weapon",
        Kind::Skybox => "sky",
    }
}

/// What the concept is asked for with.
fn try_words(asset: &Asset) -> String {
    let words = asset.concept.words.trim();
    let kind = thing(asset);
    if asset.kind == Kind::Skybox {
        return format!("Concept picture of one {kind} for a game: {words}\n\nThe whole sky to the horizon, no ground, no people and no words.");
    }
    format!("Concept picture of one {kind} for a game: {words}\n\nOne {kind} alone, all of it in the picture, seen from the front left and a little above, on a plain light grey floor in even light. No people and no words.")
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The picture of a thing of the game, and none while it is drawn.
    pub(crate) fn asset_tag_picture(&mut self, key: &TagKey) -> Result<Arc<Picture>, String> {
        let maps = |app: &mut App| {
            let shown = app.shown_map_name().map(str::to_owned);
            let mut maps = app.index().ok().and_then(|index| index.reach(&Address::tag(key))).unwrap_or_default();
            if maps.is_empty() {
                maps.extend(shown.clone());
            }
            maps.sort_by_key(|m| shown.as_deref() != Some(m.as_str()));
            maps
        };
        let name = key.path.rsplit('\\').next().unwrap_or(&key.path);
        match self.tag_picture(key, true, maps) {
            Stands::Ready(picture) => Ok(picture),
            Stands::Coming(_) => Err(format!("The picture of the {name} is still being drawn: try again in a moment")),
            Stands::Never => Err(format!("There is no picture of the {name}: open your disc or a level that has it")),
        }
    }

    /// Why no picture can be asked for; it reads no more than what is known.
    pub(crate) fn asset_pictures_off(&self) -> Option<String> {
        if self.imagegen.busy() {
            return Some("Pictures are being made. Stop them or wait".into());
        }
        if self.imagegen.source_name() != "codex" {
            return None;
        }
        match self.codex.status_cached() {
            None => Some("Asking Codex who is signed in".into()),
            Some((st, _)) => (!st.ready()).then(|| st.fix().unwrap_or_else(|| "Codex is signed out".into())),
        }
    }

    fn asset_attach(&mut self, id: u64, like: &str, says: String) -> Result<Attached, String> {
        let Some(key) = tag_of(like) else {
            let path = self.asset_file(id, like)?;
            let png = read_reference(&path)?;
            return Ok(Attached { says, png, origin: self.picture_file_origin(&path) });
        };
        let picture = self.asset_tag_picture(&key)?;
        let png = bitmap_edit::encode_png(picture.width, picture.height, &picture.rgba).map_err(|e| e.to_string())?;
        Ok(Attached { says, png: marked_picture(&png)?, origin: Origin::Disc })
    }

    /// The pictures the concept goes by.
    fn asset_likes(&mut self, id: u64, asset: &Asset) -> Result<Vec<Attached>, String> {
        let mut out = Vec::new();
        for like in asset.concept.like.iter().take(LIKES) {
            let what = match tag_of(like) {
                Some(key) => format!("shows the {} of the same game. Match how it is built, painted and lit, not what it is", key.path.rsplit('\\').next().unwrap_or(&key.path).replace('_', " ")),
                None => "is one the maker chose. Go by its shapes and its colours".to_owned(),
            };
            out.push(self.asset_attach(id, like, what)?);
        }
        Ok(out)
    }

    /// Starts `count` pictures as one batch. `window` is a press of the
    /// person's own.
    fn asset_ask(&mut self, id: u64, sort: JobSort, mut prompt: String, with: Vec<Attached>, count: usize, window: bool) -> Result<Vec<u64>, String> {
        self.codex_settings();
        if self.imagegen.source_name() == "codex"
            && let Some(why) = LinkError::from_status(&self.codex.status(Some(STALE)))
        {
            return Err(why.message);
        }
        let send = if window { Send::WindowMake } else { Send::Api };
        for a in &with {
            access(a.origin, &a.png, Media::Picture, send).map_err(str::to_owned)?;
        }
        if self.imagegen.busy() {
            return Err("Pictures are being made. Stop them or wait".into());
        }
        let from_the_disc = with.iter().any(|a| a.origin != Origin::Own || content::disc_mark::holds(&a.png));
        let words = self.asset_docs.get(id)?.asset().concept.words.clone();
        let mut references = Vec::new();
        if !with.is_empty() {
            let (_, dir) = self.imagegen.next_dir();
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            for (n, a) in with.iter().enumerate() {
                // The pixels alone: what the file says of itself stays here.
                let (w, h, rgba) = decode(&a.png)?;
                let png = bitmap_edit::encode_png(w, h, &rgba).map_err(|e| e.to_string())?;
                let path = dir.join(format!("picked-{}.png", n + 1));
                std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display()))?;
                prompt.push_str(&format!("\nAttached picture {} {}.", n + 1, a.says));
                references.push(Reference { path, origin: RefOrigin::Picked });
            }
        }
        let spec = Spec { edit: None, tile: false, prompt, references, slot: None, size: None, alpha: Alpha::Opaque, out: None, from: None, brief: None };
        let mut jobs = Vec::new();
        for n in 0..count.clamp(1, 8) {
            let job = if n == 0 { self.imagegen.start(spec.clone())? } else { self.imagegen.start_member(spec.clone())? };
            jobs.push(job);
            self.asset_docs.get_mut(id)?.asked.push(Asked { job, sort, words: words.clone(), from_the_disc });
        }
        self.asset_docs.get_mut(id)?.refused = None;
        Ok(jobs)
    }

    /// Makes tries of the concept, like the try `like` when there is one.
    /// The jobs.
    pub(crate) fn asset_pictures(&mut self, id: u64, count: usize, like: Option<usize>, window: bool) -> Result<Vec<u64>, String> {
        let asset = self.asset_docs.get(id)?.asset().clone();
        if asset.concept.words.trim().is_empty() {
            return Err("Say what you want first".into());
        }
        let mut with = Vec::new();
        if let Some(n) = like {
            let picked = asset.concept.tries.get(n).ok_or_else(|| format!("there is no try {n}"))?;
            with.push(self.asset_attach(id, &picked.picture, "is the one to stay close to. Make another of the same thing with small differences".into())?);
        }
        with.extend(self.asset_likes(id, &asset)?);
        self.asset_ask(id, JobSort::Try, try_words(&asset), with, count, window)
    }

    /// Makes the model sheet of the picture that is picked. The job.
    pub(crate) fn asset_sheet(&mut self, id: u64, window: bool) -> Result<u64, String> {
        let asset = self.asset_docs.get(id)?.asset().clone();
        if asset.kind == Kind::Skybox {
            return Err("A sky has no sides to draw".into());
        }
        let picked = asset.picture().ok_or("Pick a picture first")?;
        let with = vec![self.asset_attach(id, &picked.picture, "is the thing to draw".into())?];
        let prompt = format!("{}\n\nIt is a {} for a game: {}", sheet::WORDS, thing(&asset), asset.concept.words.trim());
        self.asset_ask(id, JobSort::Sheet, prompt, with, 1, window)?.first().copied().ok_or_else(|| "It did not start".into())
    }

    pub(crate) fn asset_stop_pictures(&mut self, id: u64) -> Result<(), String> {
        for asked in std::mem::take(&mut self.asset_docs.get_mut(id)?.asked) {
            self.imagegen.stop(asked.job);
        }
        Ok(())
    }

    /// Puts what was made into the documents that asked.
    pub(super) fn asset_pictures_turn(&mut self) {
        if self.asset_docs.open.iter().all(|o| o.asked.is_empty()) {
            return;
        }
        self.imagegen.poll();
        let mut done = Vec::new();
        for open in &mut self.asset_docs.open {
            let imagegen = &self.imagegen;
            open.asked.retain(|asked| {
                let end = match imagegen.job(asked.job) {
                    None => Some(Err("the picture is gone".to_owned())),
                    Some(job) => match (job.outcome(), job.error()) {
                        (Some(made), _) => Some(Ok(made.raw.clone())),
                        (None, Some(why)) => Some(Err(why.message().to_owned())),
                        (None, None) => None,
                    },
                };
                let waits = end.is_none();
                if let Some(end) = end {
                    done.push((open.id, asked.clone(), end));
                }
                waits
            });
        }
        for (id, asked, end) in done {
            if let Err(why) = end.and_then(|raw| self.asset_take_in(id, &asked, &raw)) {
                if let Ok(open) = self.asset_docs.get_mut(id) {
                    open.refused = Some(why.clone());
                }
                self.error(why);
            }
        }
    }

    fn asset_take_in(&mut self, id: u64, asked: &Asked, raw: &Path) -> Result<(), String> {
        let bytes = std::fs::read(raw).map_err(|e| format!("{}: {e}", raw.display()))?;
        match asked.sort {
            JobSort::Try => {
                let picture = self.asset_put_picture(id, "concept", &bytes, asked.from_the_disc)?;
                let words = asked.words.clone();
                self.asset_change(id, "Picture made", |a| {
                    a.concept.way = Way::Ai;
                    a.concept.tries.push(Try { picture, words });
                })
            }
            JobSort::Sheet => self.asset_put_sheet(id, &bytes, asked.from_the_disc).map(drop),
        }
    }

    /// Keeps a picture in the package. One made from the disc's says so
    /// beside it.
    fn asset_put_picture(&mut self, id: u64, folder: &str, bytes: &[u8], from_the_disc: bool) -> Result<String, String> {
        let (w, h, rgba) = decode(bytes)?;
        let png = bitmap_edit::encode_png(w, h, &rgba).map_err(|e| e.to_string())?;
        let png = if content::disc_mark::holds(bytes) { marked_picture(&png)? } else { png };
        let rel = self.asset_put(id, folder, "png", &png)?;
        if from_the_disc {
            let beside = self.asset_file(id, &rel)?.with_extension("provenance.json");
            let said = json!({ "kind": "New asset picture", "made_from_halo_picture": true });
            std::fs::write(&beside, said.to_string()).map_err(|e| format!("{}: {e}", beside.display()))?;
        }
        Ok(rel)
    }

    fn asset_put_sheet(&mut self, id: u64, bytes: &[u8], from_the_disc: bool) -> Result<String, String> {
        let (w, h, rgba) = decode(bytes)?;
        let views = sheet::views(w, h, &rgba);
        if views.is_empty() {
            return Err("The sheet came back empty. Make it again".into());
        }
        let picture = self.asset_put_picture(id, "sheet", bytes, from_the_disc)?;
        let kept = picture.clone();
        self.asset_change(id, "Model sheet", |a| {
            // A length that is known already gives this sheet its scale.
            let wide = views.get(&asset_flow::View::Left).map(|v| v[2] as f32);
            let scale = a.concept.length.zip(wide).map_or(0.0, |(long, wide)| long / wide.max(1.0));
            a.concept.sheet = Some(Sheet { picture, views, scale });
        })?;
        Ok(kept)
    }

    fn asset_read_picture(&self, path: &Path, from_game: bool) -> Result<(Vec<u8>, bool), String> {
        let bytes = read_reference(path)?;
        let origin = self.picture_file_origin(path);
        use super::super::asset_maker::picture_references::provenance_has_halo;
        let derived = [Some(path.with_extension("provenance.json")), path.parent().map(|dir| dir.join("make-picture.json"))]
            .into_iter().flatten().any(|sidecar| std::fs::read(sidecar).is_ok_and(|bytes| provenance_has_halo(&bytes)));
        let protected = origin != Origin::Own || content::disc_mark::holds(&bytes);
        // An imported disc picture keeps its mark even if the original
        // path was its only protection. A generated drawing gets a sidecar.
        let bytes = if protected && !derived && !content::disc_mark::holds(&bytes) {
            let (w, h, rgba) = decode(&bytes)?;
            let png = bitmap_edit::encode_png(w, h, &rgba).map_err(|why| why.to_string())?;
            marked_picture(&png)?
        } else {
            bytes
        };
        Ok((bytes, from_game || protected || derived))
    }

    /// The editable drawing in Picture and the PNG it saves.
    pub(crate) fn asset_draw_concept(&mut self, id: u64) -> Result<(String, PathBuf), String> {
        let open = self.asset_docs.get(id)?;
        let package = open.package.clone();
        let path = format!(r"concepts\{}\drawing", open.asset().name);
        let (loaded, dir) = super::super::package_doc::loaded_local(&self.data_root(), &package)
            .map_err(|why| why.to_string())?;
        let item = loaded.package.manifest.items.iter().position(|item| {
            item.kind == content::package::Kind::Bitmap
                && ::workspace::added_tag(item).is_some_and(|tag| tag.path.eq_ignore_ascii_case(&path))
        });
        let doc = match item {
            Some(item) => self.own_picture_go(&package, item as u64)?,
            None => self.own_picture_new(&package, &path, (1024, 512), &vec![255; 1024 * 512 * 4])?,
        };
        let own = self.own_picture(doc).ok_or("Picture did not open the concept drawing")?;
        Ok((own.tag, dir.join(own.source)))
    }

    /// A picture of the person's own, picked as the concept. Its place.
    pub(crate) fn asset_own_picture(&mut self, id: u64, path: &Path) -> Result<usize, String> {
        self.asset_import_picture(id, path, false)
    }

    pub(crate) fn asset_import_picture(&mut self, id: u64, path: &Path, from_game: bool) -> Result<usize, String> {
        let (bytes, disc) = self.asset_read_picture(path, from_game)?;
        let picture = self.asset_put_picture(id, "concept", &bytes, disc)?;
        let at = self.asset_change(id, "Own picture", |a| {
            a.concept.way = Way::Import;
            a.concept.tries.push(Try { picture, words: String::new() });
            let at = a.concept.tries.len() - 1;
            a.concept.picked = Some(at);
            at
        })?;
        self.asset_docs.get_mut(id)?.looks_at = at;
        Ok(at)
    }

    /// A picture of the person's own as the colours of `material`. Its file.
    pub(crate) fn asset_colour(&mut self, id: u64, material: &str, path: &Path) -> Result<String, String> {
        let (bytes, disc) = self.asset_read_picture(path, false)?;
        let picture = self.asset_put_picture(id, "materials", &bytes, disc)?;
        let kept = picture.clone();
        self.asset_change(id, "Colours of a material", |a| {
            let m = a.materials.entry(material.to_owned()).or_default();
            (m.colour, m.shader, m.way) = (Some(picture), None, Way::Import);
        })?;
        Ok(kept)
    }

    /// The model sheet from a file of the person's own.
    pub(crate) fn asset_own_sheet(&mut self, id: u64, path: &Path) -> Result<String, String> {
        self.asset_import_sheet(id, path, false)
    }

    pub(crate) fn asset_import_sheet(&mut self, id: u64, path: &Path, from_game: bool) -> Result<String, String> {
        let (bytes, disc) = self.asset_read_picture(path, from_game)?;
        self.asset_put_sheet(id, &bytes, disc)
    }

    pub(crate) fn asset_like_file(&mut self, id: u64, path: &Path) -> Result<(), String> {
        let (bytes, disc) = self.asset_read_picture(path, false)?;
        let picture = self.asset_put_picture(id, "like", &bytes, disc)?;
        self.asset_like(id, picture)
    }

    /// Goes by one more picture: a file of the package, or a tag.
    pub(crate) fn asset_like(&mut self, id: u64, like: String) -> Result<(), String> {
        let asset = self.asset_docs.get(id)?.asset();
        if asset.concept.like.contains(&like) {
            return Err("It goes by that one already".into());
        }
        if asset.concept.like.len() >= LIKES {
            return Err(format!("It goes by up to {LIKES} pictures: take one out first"));
        }
        self.asset_change(id, "Picture to go by", |a| a.concept.like.push(like))
    }

    /// Says the line from `from` to `to` of the sheet, in its pixels, is
    /// `metres` long.
    pub(crate) fn asset_scale(&mut self, id: u64, from: [f32; 2], to: [f32; 2], metres: f32) -> Result<f32, String> {
        let mut next = self.asset_docs.get(id)?.asset().clone();
        if next.concept.sheet.is_none() {
            return Err("Make the model sheet first".into());
        }
        if !next.known_length(from, to, metres) {
            return Err("Drag a longer line, and give it a length over nothing".into());
        }
        let long = next.concept.length.unwrap_or_default() / UNITS_PER_METRE;
        self.asset_edit(id, "Real size", None, next)?;
        Ok(long)
    }
}
