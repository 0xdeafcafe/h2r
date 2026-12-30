use std::path::Path;
use std::sync::Arc;

use super::{KINDS, Made, check_target, keep_tag, name_from};
use crate::app::patch_store::SCRATCH;
use crate::app::pixels::tag_text;
use crate::app::{App, picture_files, tag_api, tag_tree};
use hostfs::PathExt;

/// A picture held in memory while its destination is chosen.
#[derive(Clone, Debug)]
pub struct Staged {
    /// The source filename, including its extension.
    pub file: String,
    /// What the bytes are, whatever the name says.
    pub format: &'static str,
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
    /// Changes on every successful stage, including after clearing the draft.
    pub revision: u64,
    /// Whether any pixel is less than fully opaque.
    pub alpha: bool,
}

impl App {
    /// Replaces the preview with the decoded picture. A failed read leaves
    /// the current draft available.
    pub fn stage_picture(&mut self, path: &Path) -> Result<(), String> {
        let file = path.file_name().ok_or("Choose a picture file")?.to_string_lossy();
        let bytes = hostfs::read(path).map_err(|_| format!("Could not read {file}. Check that the file is still there."))?;
        // Check the bytes that will be decoded: a PNG's disc mark is lost
        // when it is turned into pixels.
        if content::disc_mark::holds(&bytes) {
            return Err(format!("{file} is built from your disc. Choose a picture of your own."));
        }
        let clip = picture_files::read(&bytes).map_err(|_| format!("Could not open {file} as a picture. Choose a readable PNG, JPG, TGA, PSD or DDS file."))?;
        let alpha = clip.rgba.chunks_exact(4).any(|pixel| pixel[3] < 255);

        let new = &mut self.new_asset;
        if new.form.name.trim().is_empty() {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            new.form.name = name_from(&stem);
        }
        new.staged_revision = new.staged_revision.wrapping_add(1);
        new.staged_check.get_mut().clear();
        new.staged = Some(Staged {
            file: file.into_owned(),
            format: picture_files::format(&bytes),
            width: clip.width,
            height: clip.height,
            rgba: clip.rgba.into(),
            revision: new.staged_revision,
            alpha,
        });
        Ok(())
    }

    /// The destination shown by Make, using the save target when the form
    /// has no package selected.
    pub fn staged_package(&self) -> String {
        let picked = &self.new_asset.form.package;
        if picked.is_empty() { self.write_target_name() } else { picked.clone() }
    }

    /// The available bitmap tag path (such as `textures\rust`), or why
    /// the current draft cannot be kept.
    pub fn staged_target(&self) -> Result<String, String> {
        self.check_staged_target(false).map(|(_, path)| path)
    }

    /// Checks the current destination again, writes the staged pixels, and
    /// opens the new Picture document.
    pub fn keep_staged_picture(&mut self) -> Result<(), String> {
        self.new_asset.staged_check.get_mut().clear();
        let (package, path) = self.check_staged_target(true)?;
        let staged = self.new_asset.staged.clone().ok_or("Choose a picture first")?;
        let package = self.save_package(Some(&package))?;
        self.own_picture_new(&package, &path, (staged.width, staged.height), &staged.rgba)?;
        self.new_asset.staged = None;
        self.new_asset.form.name.clear();
        Ok(())
    }

    fn check_staged_target(&self, fresh: bool) -> Result<(String, String), String> {
        if self.new_asset.staged.is_none() {
            return Err("Choose a picture first".into());
        }
        let form = &self.new_asset.form;
        if form.name.trim().is_empty() {
            return Err("Give it a name first".into());
        }
        let kind = &KINDS[form.kind.min(KINDS.len() - 1)];
        let path = keep_tag(&format!("{}\\picture", kind.folder), &form.name)?;
        let package = self.staged_package();
        let own = self.own_path_shown(Some(&package), &path)?;
        if tag_api::find_tag(self.shown_tags(), &tag_text(&own)).is_some() {
            let leaf = tag_tree::leaf(&path);
            return Err(format!("This level has a picture called {leaf} already"));
        }
        let data = self.data_root();
        // Unsorted can be created on Keep, provided there is no package
        // already using the name or directory.
        let new_unsorted = package == SCRATCH
            && !data.join(::workspace::PACKAGES_DIR).join(SCRATCH).fs_exists()
            && !self.package_set().listed.iter().any(|entry| entry.id == SCRATCH);
        if !new_unsorted {
            if fresh {
                check_target(&data, &package, Made::Bitmap, &path)?;
            } else {
                self.new_asset.staged_check.borrow_mut().get(&data, &package, Made::Bitmap, &path)?;
            }
        }
        Ok((package, path))
    }
}
