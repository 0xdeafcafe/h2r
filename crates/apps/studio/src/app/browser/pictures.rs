//! The bitmaps of the open map and the pictures of the packages, painted on
//! a page: what `app::textures`, `app::pixels` and `app::own_picture` ask of
//! the native build's side, by its names. The map's pixels come from the disc
//! as they are needed (`super::disc_reads`), a picked file is a file of the
//! page's memory while it is opened, and what is written out is a download.

use std::path::{Path, PathBuf};

use h2_web::scenario::maps_path;
use map::TagId;
use scenario_edit::{GeometryChanges, MapSource};

use super::art_reads::is_reading;
use super::shell::{Doc, Page};
use super::side_reads::Want;
use super::assets::camera_track::TRAK;
use super::source_asset::{SourceAsset, SourceView, source_asset};
use super::textures::{BitmapAction, OpenBitmap, read_bitmap};
use super::{App, picture_files, tag_api};
use crate::web::start::Ask;

/// Where a file that was picked or dropped is until it is opened. It is not
/// kept from one visit to the next.
const PICKED: &str = "/picked";

/// What the writes of the painted bitmaps read of the disc.
const WRITES: (&str, u64) = ("picture writes", 0);

impl App {
    /// The number of the map whose bitmaps are open. The level opens beside
    /// the tags of the same map, and its bitmaps are the ones they were.
    pub(crate) fn picture_world(&self) -> u64 {
        if self.tags.is_open() { self.tags.for_rev.unwrap_or(0) } else { 0 }
    }

    /// Whether a map is open whose bitmaps there are.
    pub(crate) fn has_bitmaps(&self) -> bool {
        self.tags.is_open()
    }

    /// The file the open map's bitmaps are read from.
    pub(super) fn bitmap_base(&self) -> Result<MapSource, String> {
        let file = self.start.file.as_deref().ok_or("no map is open")?;
        Ok(MapSource::on(hostfs::portable::installed(), maps_path(file)))
    }

    /// Nothing here reads aside: `f` as it is.
    pub(crate) fn inline<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        f(self)
    }

    /// Bitmap `tag` as the disc has it, or [`super::art_reads::READING`].
    pub(super) fn read_disc_bitmap(&self, tag: TagId) -> Result<OpenBitmap, String> {
        let (source, name) = self.bitmap_source(tag)?;
        let table = self.bump_table();
        self.disc().read(("picture", u64::from(tag.0)), || read_bitmap(&source, tag, name, table.as_ref()))
    }

    /// The bitmap `want` names, for whoever has asked with
    /// [`App::read_waits`] or has not.
    pub(super) fn take_bitmap(&mut self, want: &Want) -> Option<Result<OpenBitmap, String>> {
        let Want::Bitmap { tag, .. } = *want else { return None };
        Some(self.take_ready_bitmap(want).unwrap_or_else(|| self.read_disc_bitmap(tag)))
    }

    /// What the painted bitmaps change of the map's bytes. While what they
    /// are written beside is on its way, the refusal is [`super::art_reads::READING`].
    pub(super) fn written_bitmaps(&self) -> GeometryChanges {
        let read = self.disc().read(WRITES, || Ok(self.bitmap_changes()));
        read.unwrap_or_else(|why| GeometryChanges { refusal: Some(why), ..GeometryChanges::default() })
    }

    /// Hands the level what is painted, for the copy that is written of it.
    /// Whether that waits for the disc: ask again a frame later.
    pub(crate) fn pictures_wait(&mut self) -> bool {
        if !self.session.is_open() {
            return false;
        }
        let changes = self.written_bitmaps();
        if changes.refusal.as_deref().is_some_and(is_reading) {
            crate::perf::keep_drawing("picture writes");
            return true;
        }
        self.hand_bitmap_changes(changes);
        false
    }

    /// Whether a bitmap of the open map, or a picture painted for it, has
    /// edits that no package has. One that a package adds is a document of
    /// its own.
    pub(crate) fn pictures_edited(&self) -> bool {
        !self.textures.not_kept().is_empty() || self.pixels.unsaved().any(|tag| self.own_picture_of(tag).is_none())
    }

    /// Whether a bitmap's pixels differ from the disc's, saved or not.
    pub(crate) fn pictures_changed(&self) -> bool {
        self.textures.changed()
    }

    /// Saves what is painted into `package`. What it cannot hold.
    pub(super) fn keep_pictures(&mut self, package: &str) -> Vec<String> {
        let (kept, missed) = self.save_pictures(package);
        let what = match kept.as_slice() {
            [] => return missed,
            [one] => format!("the picture {one}"),
            many => format!("{} pictures", many.len()),
        };
        self.info(format!("Saved {what} in {}", self.package_name(package)));
        missed
    }

    /// Opens the picture or the camera track `asset` names,
    /// `item:<package>:<number>`. The other kinds of item have no page here.
    /// Without `authored`, one that the map has is left to its own tab.
    pub(crate) fn open_source_asset(&mut self, asset: &str, authored: bool) -> bool {
        let named = asset.strip_prefix("item:").and_then(|item| item.rsplit_once(':'));
        let Some((package, n)) = named.and_then(|(package, n)| Some((package, n.parse().ok()?))) else {
            return false;
        };
        let read = source_asset(&self.data_root(), package, n);
        let track = |s: &SourceAsset| s.key.as_ref().is_some_and(|key| key.group == TRAK);
        let Some(source) = read.filter(|s| matches!(s.view, SourceView::Picture(_)) || track(s)) else {
            return false;
        };
        let tag = source.key.as_ref().map(::workspace::edits::key_text);
        if !authored && tag.is_some_and(|tag| tag_api::find_tag(&self.tags, &tag).is_some()) {
            return false;
        }
        let doc = self.hold_source_asset(source);
        self.open_doc(doc);
        true
    }

    // ---- undo and saving --------------------------------------------------

    /// The picture in front: a bitmap of the map, or one a package adds.
    pub(super) fn picture_in_front(&self) -> Option<Doc> {
        let Page::Doc(doc) = self.front_page() else { return None };
        self.is_picture(doc).then_some(doc)
    }

    /// The picture in front, when a package adds it.
    pub(crate) fn own_picture_in_front(&self) -> Option<Doc> {
        self.picture_in_front().filter(|doc| matches!(doc, Doc::SourceAsset(_)))
    }

    pub(super) fn is_picture(&self, doc: Doc) -> bool {
        match doc {
            Doc::Tag(id) => self.tags.tag(id).is_some_and(|t| t.group.0 == *b"bitm"),
            _ => self.own_picture(doc).is_some(),
        }
    }

    /// Whether the next step of bitmap `id` is one of its pixels, and not of
    /// its fields. None with no step to take.
    fn bitmap_next(&self, id: TagId, undo: bool) -> Option<bool> {
        let (field, pixels) = (self.tags.step_serial(id), self.textures.step_serial(id));
        let top = field.max(pixels);
        if undo {
            return top.map(|top| pixels == Some(top));
        }
        // A step undone before the newest one was made is wrong by now.
        let floor = top.unwrap_or(0);
        let field = self.tags.redo_serial(id).filter(|s| *s > floor);
        let pixels = self.textures.redo_serial(id).filter(|s| *s > floor);
        match (field, pixels) {
            (Some(field), Some(pixels)) => Some(pixels < field),
            (None, None) => None,
            (_, pixels) => Some(pixels.is_some()),
        }
    }

    /// Whether picture `doc` can undo, and redo.
    pub(super) fn picture_can(&self, doc: Doc) -> (bool, bool) {
        let Doc::Tag(id) = doc else { return self.own_picture_can(doc) };
        if self.copy_of_bitmap(id) {
            return self.pixels.doc.as_ref().map_or((false, false), |d| (d.undo_len() > 0, d.redo_len() > 0));
        }
        (self.bitmap_next(id, true).is_some(), self.bitmap_next(id, false).is_some())
    }

    /// One step of picture `doc` back (`undo`) or again.
    pub(super) fn step_picture(&mut self, doc: Doc, undo: bool) {
        let done = match doc {
            Doc::Tag(id) if self.copy_of_bitmap(id) => self.pixels_undo(!undo),
            Doc::Tag(id) => match self.bitmap_next(id, undo) {
                Some(true) => Ok(self.textures_undo_in(id, undo)),
                Some(false) => {
                    let step = if undo { self.tags.undo_tag(id) } else { self.tags.redo_tag(id) };
                    self.push_tag_patches();
                    step.map(|what| what.is_some())
                }
                None => Ok(false),
            },
            _ => self.own_picture_show(doc).and_then(|()| self.pixels_undo(!undo)),
        };
        match done {
            Ok(true) => {}
            Ok(false) => self.edit_nothing(undo),
            Err(why) => self.error(why),
        }
    }

    // ---- files ------------------------------------------------------------

    /// The file `name` of the visitor's own as a path to open. The ones
    /// before it go, but for those that still wait for a page to take them.
    pub(super) fn picked_file(&mut self, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
        if self.pixels.dropped.is_empty() {
            let _ = hostfs::remove_dir_all(PICKED);
        }
        let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let path = Path::new(PICKED).join(name);
        hostfs::create_dir_all(PICKED).and_then(|()| hostfs::write(&path, bytes)).map_err(|e| format!("{name}: {e}"))?;
        Ok(path)
    }

    /// The picture that was picked for `id` ([`App::ask_picture`]), once, as
    /// a path to open.
    pub(crate) fn picked_picture(&mut self, id: &str) -> Option<PathBuf> {
        let (name, bytes) = self.take_picture(id)?;
        match self.picked_file(&name, &bytes) {
            Ok(path) => Some(path),
            Err(why) => {
                self.error(why);
                None
            }
        }
    }

    /// A picture was dropped on the page: the picture in front takes it.
    pub(crate) fn picture_dropped(&mut self, name: &str, bytes: &[u8]) {
        if let Some(id) = self.cover_drop_target().map(str::to_owned) {
            return self.drop_package_cover(&id, name, bytes);
        }
        let taken = match self.picked_file(name, bytes) {
            Ok(path) => self.picture_drop(&path),
            Err(why) => return self.error(why),
        };
        if !taken {
            self.error(format!("{name}: open a picture first, or File > New picture, and drop it there"));
        }
    }

    /// Shows the picker for a clip's file.
    pub(crate) fn ask_clip(&mut self) {
        self.model_view.mesh_for = None;
        self.start.ask(Ask::Clip);
    }

    /// Shows the picker for a mesh file, the model of `tag`.
    pub(crate) fn ask_mesh(&mut self, tag: TagId) {
        self.model_view.mesh_for = Some(tag);
        self.start.ask(Ask::Mesh);
    }

    /// A mesh file came, `asked` for or dropped. It is looked at as the
    /// model of the thing it was asked for, or of the one in front that has
    /// none, and else its clip is brought in.
    pub(crate) fn mesh_came(&mut self, name: &str, bytes: &[u8], asked: bool) {
        if Path::new(name).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("jma")) {
            return self.clip_came(name, bytes);
        }
        let on = match asked {
            true => self.model_view.mesh_for.take(),
            false => self.model_drop_target(),
        };
        let Some(tag) = on else { return self.clip_came(name, bytes) };
        let read = self.picked_file(name, bytes).and_then(|path| self.preview_model_file(tag, &path));
        if let Err(why) = read {
            self.error(format!("{name}: {why}"));
        }
    }

    /// The file of a clip came: it is a new clip of the graph in front.
    fn clip_came(&mut self, name: &str, bytes: &[u8]) {
        match self.picked_file(name, bytes) {
            Ok(path) if self.clip_file_drop(&path) => {}
            Ok(_) => self.error(format!("{name}: open an animation, or a thing with no model yet, and drop it there")),
            Err(why) => self.error(why),
        }
    }

    /// Gives the visitor `png` as the file `name`.
    pub(crate) fn download_picture(&mut self, name: &str, png: Vec<u8>) {
        let name = format!("{name}.png");
        self.info(format!("Wrote {name}. Your browser downloads it"));
        self.start.ask(Ask::Download { name, bytes: png });
    }

    /// Gives the visitor `bytes` as the file `name`.
    #[cfg(feature = "web-screens")]
    pub(crate) fn download_file(&mut self, name: &str, bytes: Vec<u8>) {
        self.info(format!("Wrote {name}. Your browser downloads it"));
        self.start.ask(Ask::Download { name: name.to_owned(), bytes });
    }

    /// Whether the file `name` is a picture's.
    pub(crate) fn takes_picture(name: &str) -> bool {
        picture_files::is_picture(Path::new(name))
    }

    /// See the native build's `App::run_bitmap`: a bitmap whose bytes are on
    /// their way is asked for again.
    pub(super) fn bitmap_again(&mut self, action: &BitmapAction, why: &str) -> bool {
        let waits = is_reading(why);
        if waits {
            self.reads.again(super::Action::Bitmap(action.clone()));
        }
        waits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::art_reads::READING;

    #[test]
    fn a_write_that_waits_is_told_from_one_that_is_refused() {
        assert!(is_reading(READING));
        assert!(!is_reading("image 0: not written: it is locked"));
    }
}
