//! Everything of the level that wears the picture in front, for the row of
//! small cards (docs/apps/studio/design/picture.md, "Worn by"): each drawn as
//! it stands, with what is painted on it, and where its faces lie on the
//! picture.

use std::sync::Arc;

use map::TagId;

use super::skin::SkinKey;
use super::{App, GraphKey, Mode, Painted, Picture, Skin, Texels, User, Worn, ways};
use crate::app::art_reads::Got;
use crate::app::model_view::Orbit;

/// What the page keeps of them (`BitmapPreview::worn_by`).
#[derive(Default)]
pub(super) struct Kept {
    /// The level and the picture they wear.
    of: Option<(GraphKey, String)>,
    read: Vec<(String, Got<Arc<Worn>>)>,
    small: Vec<(String, Small)>,
    /// How the last one that was pointed at lies on the picture.
    lies: Option<(SkinKey, Got<Arc<Skin>>)>,
}

/// A small picture of one, and what it was drawn from.
struct Small {
    of: Arc<Worn>,
    changes: u64,
    others: Vec<Painted>,
    mode: Mode,
    size: [u32; 2],
    picture: Arc<Picture>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// What each of `who` is drawn as, once it is read on a worker. Those
    /// that are not asked for any more are let go.
    pub(crate) fn bitmap_worn_by(&mut self, who: &[&User]) -> Vec<Option<Got<Arc<Worn>>>> {
        let Some(tag) = self.pixels.tag.clone() else {
            return vec![None; who.len()];
        };
        let of = (self.anim_graph_key(TagId::NULL), tag);
        let kept = &mut self.bitmap_preview.worn_by;
        if kept.of.as_ref() != Some(&of) {
            if kept.of.as_ref().is_none_or(|was| was.1 != of.1) {
                kept.small.clear();
            }
            kept.read.clear();
            kept.of = Some(of);
        }
        let wanted = |key: &String| who.iter().any(|u| u.worn_key() == *key);
        kept.read.retain(|(key, _)| wanted(key));
        kept.small.retain(|(key, _)| wanted(key));
        let each = who.iter().map(|user| {
            let key = user.worn_key();
            let read = &self.bitmap_preview.worn_by.read;
            if let Some((_, worn)) = read.iter().find(|(k, _)| *k == key) {
                return Some(worn.clone());
            }
            let worn = self.art_read(
                &key,
                |art| &mut art.worn_by,
                |app| app.bitmap_worn_job(user),
            )?;
            let worn = worn.map(Arc::new);
            self.bitmap_preview.worn_by.read.push((key, worn.clone()));
            Some(worn)
        });
        each.collect()
    }

    /// `user`, which is drawn as `worn`, `size` large with what is painted on
    /// it. One that is behind what is painted now is drawn again when `again`
    /// says so. And whether it is as it should be.
    pub(crate) fn bitmap_small(
        &mut self,
        user: &User,
        worn: &Arc<Worn>,
        size: [u32; 2],
        again: bool,
    ) -> Result<(Arc<Picture>, bool), String> {
        let now = self.pixels.canvas().ok_or("no picture is open")?;
        self.bitmap_preview.follow(now);
        let others = self.painted(worn);
        let key = user.worn_key();
        let preview = &self.bitmap_preview;
        let (changes, mode) = (preview.changes, preview.mode);
        let kept = preview.worn_by.small.iter().find(|(k, _)| *k == key);
        if let Some((_, small)) = kept {
            let is_now = Arc::ptr_eq(&small.of, worn)
                && (small.changes, small.mode, small.size) == (changes, mode, size)
                && small.others == others;
            if is_now || !again {
                return Ok((small.picture.clone(), is_now));
            }
        }
        let camera = Orbit::default().camera(worn.mesh.bounds().ok_or("It has no faces")?, size);
        let tag = self.pixels.tag.clone().ok_or("no picture is open")?;
        let (role, _) = self.bitmap_role(&tag);
        let over = self.painted_over(others.iter());
        let (now, rgba) = self
            .bitmap_preview
            .flat
            .as_ref()
            .ok_or("no picture is open")?;
        let bitmap = Texels {
            width: now.width(),
            height: now.height(),
            rgba,
        };
        let picture = ways::taken(worn, (mode, &role), bitmap, &over, camera, size);
        let small = Small {
            of: worn.clone(),
            changes,
            others,
            mode,
            size,
            picture: picture.clone(),
        };
        let kept = &mut self.bitmap_preview.worn_by.small;
        kept.retain(|(k, _)| *k != key);
        kept.push((key, small));
        Ok((picture, true))
    }

    /// How `user`, which is drawn as `worn`, lies on the picture in front,
    /// once a worker has laid it out.
    pub(crate) fn bitmap_lies(&mut self, user: &User, worn: &Arc<Worn>) -> Option<Got<Arc<Skin>>> {
        let tag = self.pixels.tag.clone()?;
        let now = self.pixels.canvas()?;
        let size = [now.width(), now.height()];
        self.bitmap_lies_on(&tag, size, user, worn)
    }

    /// The same mapping for a draft that is not open in the paint editor.
    pub(super) fn bitmap_lies_on(
        &mut self,
        tag: &str,
        size: [u32; 2],
        user: &User,
        worn: &Arc<Worn>,
    ) -> Option<Got<Arc<Skin>>> {
        // What the page's own is called, so that the one it has does too.
        let name = format!("{tag} {}", user.key());
        let key: SkinKey = (self.anim_graph_key(TagId::NULL), name, size);
        let preview = &self.bitmap_preview;
        let mut held = preview.skin.iter().chain(&preview.worn_by.lies);
        if let Some((_, skin)) = held.find(|(k, _)| *k == key) {
            return Some(skin.clone());
        }
        let worn = worn.clone();
        let job = move || Skin::of_worn(&worn, size).map(Arc::new);
        let want = (key.1.clone(), size);
        let skin = self.art_read(&want, |art| &mut art.skins, move |_| Ok(job))?;
        self.bitmap_preview.worn_by.lies = Some((key, skin.clone()));
        Some(skin)
    }
}
