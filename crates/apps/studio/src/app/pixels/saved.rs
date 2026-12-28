//! The pictures the packages have for the level that opens, put on its own
//! copies of them, so the level and everything that wears them show what was
//! painted before (docs/apps/studio/design/picture.md).

use std::collections::BTreeMap;

use bitmap_edit::LayerId;

use super::super::App;

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Puts every saved picture of `map` on the open level: of two packages
    /// that have the same one, the later one's. None is an unsaved change or a
    /// step to undo, and what was in front stays there. Answers what could not
    /// be put on it.
    pub(crate) fn lay_saved_pictures(&mut self, map: &str) -> Vec<String> {
        let mut last = BTreeMap::new();
        for (pkg, p) in self.patches_on(map) {
            let Some(raw) = p.raw.as_ref().filter(|_| p.tag.starts_with("bitm:")) else { continue };
            let at = LayerId::new(raw.image.unwrap_or(0), 0, 0);
            last.insert((p.tag.clone(), at), (pkg, p.id));
        }
        let mut failed = Vec::new();
        for ((tag, at), (pkg, id)) in last {
            if let Err(why) = self.lay_saved_picture(&pkg, &tag, at) {
                failed.push(format!("{pkg} {id}: {why}"));
            }
        }
        failed
    }

    /// Puts picture `at` of `tag`, as `package` has it, on the open level.
    pub(crate) fn lay_saved_picture(&mut self, package: &str, tag: &str, at: LayerId) -> Result<(), String> {
        let (front, active) = (self.pixels.front(), self.pixels.active);
        self.picture_open(tag, at, Some(package))?;
        let laid = self.lay_front();
        match front {
            Some((tag, at, copy)) => {
                let from = self.picture_package(&tag, at);
                self.picture_copy_put_back((&tag, at, copy), from.as_deref())?;
                self.pixels.active = active;
            }
            None => self.pixels.park(),
        }
        laid
    }

    /// Writes the picture in front into the open level's copy of it as it is
    /// saved.
    fn lay_front(&mut self) -> Result<(), String> {
        // One the open level does not have shows nowhere in it.
        let Some((id, _)) = self.pixels.live else { return Ok(()) };
        if self.pixels.map.same {
            return Ok(());
        }
        let at = self.pixels.at;
        let begun = self.textures.open.get_mut(&id).ok_or("the bitmap closed")?.bitmap.begin_show(at);
        begun.map_err(|e| e.to_string())?;
        let sent = self.picture_go_on(id);
        let name = {
            let open = self.textures.open.get_mut(&id).ok_or("the bitmap closed")?;
            open.bitmap.end_stroke();
            open.bitmap.forget_history();
            super::tag_text(&open.name)
        };
        self.picture_now_kept(&name, at.image);
        sent
    }
}
