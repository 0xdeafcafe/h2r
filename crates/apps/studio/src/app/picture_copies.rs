//! The smaller copies of a picture, which the game draws from farther away,
//! and how a picture that a package adds is kept
//! (docs/apps/studio/design/picture.md, "How it is kept").
//!
//! A copy is made from the full size, and can be painted on: it is a
//! document of its own ([`super::pixels::Pixels::copy`]) whose lowest layer
//! is what is made. That layer stays, and follows the full size: it is made
//! again when the copy is opened and when the picture is saved. No open map
//! shows a copy's paint. A paired game is sent it (`play::raw_sync`), and the
//! build puts it in the level.
//!
//! A save of a picture writes the copies that have paint with it
//! (`workspace::stored_picture`).

use std::path::PathBuf;

use ::workspace::picture_names::{COPIES as MOST, Home, layer_files};
use ::workspace::picture_output::smaller;
use ::workspace::pixels::Doc;
use ::workspace::stored_picture::{
    Files, Kept, Stored, copy_file, is_even, keep, kept_as, settings_file,
};
use assets::bitmap::stored_dxt_levels;
use assets::write::compressed;
use bitmap_edit::{Canvas, LayerId, mip_levels};
use hostfs::PathExt as _;
use map::TagId;
use tags::PixelFormat;

use super::App;
use super::into_package::package_dir;
use super::new_asset::keep_words;
use super::own_picture::OwnPicture;
use super::picture_home::{Flat, PictureHome};
use super::pixels::{Draft, OnMap, kept, kind_words, tag_text};

/// Why a change to the lowest layer of a copy is not made.
pub(super) const STAYS: &str =
    "what is made from the full size stays as it is: paint on a layer over it";

/// Why nobody paints on a copy that the game has no pixels of.
pub const UNDER_A_BLOCK: &str =
    "A compressed picture has no copies under one block of 4 by 4 pixels in the game";

/// What a package has beside a picture that was read from it.
#[derive(Clone, Debug, Default)]
pub(super) struct Beside {
    /// Whether it says to keep the picture compressed, where it says.
    packed: Option<bool>,
    /// The copies under one block that have paint there.
    painted: Vec<u32>,
}

/// The picture, how often the packages changed, where it is and which copy
/// is the first under one block; and what is beside it.
pub(super) type BesideSeen = (((String, LayerId), u64, PathBuf, Home, u32), Beside);

/// Whether a picture that has smaller copies is compressed, kept as `stored`:
/// what suits it is always.
fn is_packed(stored: Stored) -> bool {
    stored.format.is_none_or(compressed)
}

/// How many of `all` copies of a picture the game has pixels of, itself the
/// first. The others it only counts.
fn copies_kept(all: u32, packed: bool, (w, h): (u32, u32)) -> u32 {
    if packed {
        all.min(stored_dxt_levels(w, h))
    } else {
        all
    }
}

/// The picture that the copy in front is made from.
#[derive(Clone, Copy, Debug)]
pub(super) struct Whole {
    size: (u32, u32),
    /// The open map's bitmap that has it.
    live: Option<TagId>,
}

/// How a picture that a package adds is kept.
#[derive(Clone, Debug)]
pub(super) struct Own {
    /// What its settings say, `None` with none, or why they do not read.
    said: Result<Option<Stored>, String>,
    /// What that came to, for which picture.
    facts: Option<(Canvas, Stored, Kept)>,
}

impl Own {
    pub(super) fn new(said: Result<Option<Stored>, String>) -> Own {
        Own { said, facts: None }
    }
}

/// Has the lowest layer of copy `doc` be `made`, now and in each of its
/// steps: they are what was painted, whatever it is over. Whether it was not.
fn follow(doc: &mut Doc, (w, h, rgba): &Flat) -> Result<bool, String> {
    let base = doc.layers().first().ok_or("the copy has no layers")?;
    let same = base
        .canvas()
        .is_some_and(|c| (c.width(), c.height()) == (*w, *h) && c.to_rgba() == *rgba);
    if same {
        return Ok(false);
    }
    let id = base.id;
    let picture = doc.picture_mut();
    picture
        .put_under(id, *w, *h, rgba)
        .map_err(|e| e.to_string())?;
    Ok(true)
}

/// A smaller copy with paint on it, as the running game is to have it.
#[cfg(feature = "native")]
pub(crate) struct PaintedCopy {
    pub image: u32,
    pub copy: u32,
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
}

/// Whether the lowest layer of a copy is what it `was`, after an edit, and
/// so is what its alpha is for.
pub(super) fn follows(was: &Doc, now: &Doc) -> bool {
    if was.picture().is_apart() != now.picture().is_apart() {
        return false;
    }
    let base = |d: &Doc| {
        d.layers()
            .first()
            .and_then(|n| Some((n.id, n.canvas()?.clone())))
    };
    match (base(was), base(now)) {
        (Some((a, was)), Some((b, now))) => {
            a == b && was.bounds() == now.bounds() && now.changed_rect(&was).is_empty()
        }
        _ => false,
    }
}

/// Whether anything was put on copy `doc`, seen or not.
fn has_paint(doc: &Doc) -> bool {
    let layers = doc.layers();
    layers.len() > 1 || layers.iter().any(|n| n.mask.is_some() || !n.visible)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Whether a smaller copy of picture `at` of `tag` is in front.
    pub(super) fn copy_in_front(&self, tag: &str, at: LayerId) -> bool {
        let front = self.pixels.front();
        front.is_some_and(|(t, a, copy)| copy > 0 && a == at && t == tag)
    }

    /// The bitmap of the open map that the picture in front is in, whichever
    /// copy of it is shown.
    fn picture_on_map(&self) -> Option<TagId> {
        let px = &self.pixels;
        px.live
            .map(|(id, _)| id)
            .or_else(|| px.whole.and_then(|w| w.live))
    }

    /// No game is paired with a page.
    #[cfg(not(feature = "native"))]
    pub fn picture_sending(&self) -> Option<u64> {
        None
    }

    /// How many bytes of what was painted the paired game still has to be
    /// sent: `None` while it has it all, takes no edits or refused them.
    #[cfg(feature = "native")]
    pub fn picture_sending(&self) -> Option<u64> {
        let tag = format!("{:#010x}", self.picture_on_map()?.0);
        if self.play_edits_blocked().is_some() {
            return None;
        }
        let rows = self.pairing.pending.iter().filter(|r| {
            r["doc"] == "bitmaps"
                && r["target"]["bitmap"] == tag.as_str()
                && r["effect"] == "now"
                && r["conflict"] != true
        });
        let left: u64 = rows.filter_map(|r| r["left_bytes"].as_u64()).sum();
        (left > 0).then_some(left)
    }

    /// Whether what is in front is a smaller copy of a picture of bitmap
    /// `id`: its steps are its own.
    pub(super) fn copy_of_bitmap(&self, id: TagId) -> bool {
        self.pixels.copy > 0 && self.picture_on_map() == Some(id)
    }

    /// The smaller copies that are open and were worked on, with what they
    /// are copies of.
    #[cfg(feature = "native")]
    fn copies_open(&self) -> impl Iterator<Item = (&str, LayerId, u32, &Doc)> {
        let px = &self.pixels;
        let front = px.tag.as_deref().zip(px.doc.as_ref());
        let front = front.map(|(tag, doc)| (tag, px.at, px.copy, doc));
        let others = px.drafts.iter();
        let others = others.map(|((tag, at, copy), d)| (tag.as_str(), *at, *copy, &d.doc));
        let copies = front.into_iter().chain(others);
        copies.filter(|(_, at, copy, doc)| {
            let worked_on = doc.is_edited() || doc.undo_len() + doc.redo_len() > 0;
            *copy > 0 && (at.face, at.slice) == (0, 0) && worked_on
        })
    }

    /// What tells [`App::painted_copies`] to be asked for again, beside the
    /// open bitmaps.
    #[cfg(feature = "native")]
    pub(crate) fn copies_rev(&self) -> Vec<(&str, u32, u32, [u64; 3])> {
        let each = self.copies_open().map(|(tag, at, copy, doc)| {
            let steps = [doc.undo_len() as u64, doc.redo_len() as u64];
            let made = doc.picture().steps_made();
            (tag, at.image, copy, [made, steps[0], steps[1]])
        });
        let mut all: Vec<_> = each.collect();
        all.sort_unstable();
        all
    }

    /// The smaller copies of bitmap `id`'s pictures that are painted, over
    /// what the open map's copy of each makes now. A stroke in progress is
    /// not in them.
    #[cfg(feature = "native")]
    pub(crate) fn painted_copies(&self, id: TagId) -> Vec<PaintedCopy> {
        let Some(open) = self.textures.open.get(&id) else {
            return Vec::new();
        };
        let name = tag_text(&open.name);
        let ours = self.copies_open().filter(|(tag, ..)| *tag == name);
        let each = ours.filter_map(|(_, at, copy, doc)| {
            let made = smaller(&open.bitmap.layer(at)?.canvas, copy);
            let mut doc = doc.clone();
            doc.picture_mut().cancel_stroke();
            follow(&mut doc, &made).ok()?;
            let rgba = doc.picture().composite_kept();
            (rgba != made.2).then_some(PaintedCopy {
                image: at.image,
                copy,
                size: [made.0, made.1],
                rgba,
            })
        });
        each.collect()
    }

    /// How many smaller copies of picture `at` of `tag` have paint of their
    /// own, open or in the package it is kept in.
    pub(super) fn copies_with_paint(&mut self, tag: &str, at: LayerId) -> usize {
        let home = self.picture_home_of(tag, at);
        let mut painted = 0;
        for copy in 1..=MOST {
            let has = match (self.pixels.find(tag, at, copy), &home) {
                (Some((doc, _)), _) => has_paint(doc),
                (None, Some(home)) => {
                    let kept = home.copy(copy, None).ok().flatten();
                    kept.is_some_and(|doc| has_paint(&doc))
                }
                (None, None) => false,
            };
            painted += usize::from(has);
        }
        painted
    }

    /// The full size of the picture in front.
    pub fn picture_whole(&self) -> Option<(u32, u32)> {
        let px = &self.pixels;
        let doc = px.doc.as_ref()?;
        Some(px.whole.map_or((doc.width(), doc.height()), |w| w.size))
    }

    /// How large the picture in front is in the game, how many copies it has
    /// and how many of them the game has pixels of, itself the first.
    fn copies_now(&self) -> Option<((u32, u32), u32, u32)> {
        let (w, h) = self.picture_whole()?;
        let id = self.picture_on_map();
        let at = self.pixels.at;
        let asked = id.and_then(|id| self.textures.wanted(id, at.image as usize));
        let size = asked.map_or((w, h), |r| (r.width, r.height));
        let own = self.own_stored().ok().map(|(stored, _)| stored);
        let packed = own.map_or_else(|| self.level_is_packed(id, at, size), is_packed);
        let all = self.copies_of(id, own, at, size).min(mip_levels(w, h));
        Some((size, all, copies_kept(all, packed, size)))
    }

    /// Whether picture `at` of a level's bitmap, `id` in the open one, is
    /// compressed: as was asked for, as its package says, or as the level has
    /// it. One of another level that nothing is said of may not be.
    fn level_is_packed(&self, id: Option<TagId>, at: LayerId, size: (u32, u32)) -> bool {
        let key = id.map(|id| (id, at.image as usize));
        let asked = key.and_then(|key| self.textures.reshape.get(&key));
        if let Some(asked) = asked {
            return compressed(asked.format);
        }
        let back = key.is_some_and(|key| self.textures.asked.contains(&key));
        let said = if back {
            None
        } else {
            self.picture_beside(size).and_then(|b| b.packed)
        };
        said.unwrap_or_else(|| {
            let open = id.and_then(|id| self.textures.open.get(&id));
            let info = open.and_then(|o| o.images.get(at.image as usize));
            let was = info.and_then(|i| i.source.as_ref());
            was.is_some_and(|i| compressed(i.format))
        })
    }

    /// What the package that the picture in front was read from has beside
    /// it. The files are looked at again when the packages change.
    fn picture_beside(&self, (w, h): (u32, u32)) -> Option<Beside> {
        let tag = self.pixels.tag.clone()?;
        let key = (tag, self.pixels.at);
        let home = self.pixels.homes.get(&key)?;
        let from = stored_dxt_levels(w, h);
        let rev = self.package_sets.rev();
        let of = (key, rev, home.dir.clone(), home.home.clone(), from);
        let mut seen = self.pixels.beside_seen.borrow_mut();
        if let Some((was, beside)) = &*seen
            && *was == of
        {
            return Some(beside.clone());
        }
        let painted = |copy: &u32| {
            let layers = home.copy(*copy, None).ok().flatten();
            let png = copy_file(&home.home.png, *copy);
            layers.is_some_and(|doc| has_paint(&doc)) || home.dir.join(png).fs_is_file()
        };
        let beside = Beside {
            packed: home.stored().filter(|_| !home.item).map(is_packed),
            painted: (from..=MOST).filter(painted).collect(),
        };
        *seen = Some((of, beside.clone()));
        Some(beside)
    }

    /// How many copies the picture in front has, itself the first.
    pub fn picture_copies(&self) -> u32 {
        self.copies_now().map_or(1, |(_, all, _)| all)
    }

    /// How many of those the game has pixels of: the first ones.
    pub fn picture_copies_kept(&self) -> u32 {
        self.copies_now().map_or(1, |(.., kept)| kept)
    }

    /// Why nobody paints on copy `copy` of the picture in front, which has
    /// it, where the others are painted on.
    pub fn picture_copy_why(&self, copy: u32) -> Option<&'static str> {
        if copy == 0 {
            return None;
        }
        let (_, all, kept) = self.copies_now()?;
        (kept..all).contains(&copy).then_some(UNDER_A_BLOCK)
    }

    /// What there is to say of paint on copies that the game has no pixels
    /// of: it stays in the package, and nobody sees it.
    pub fn picture_unseen_paint(&self) -> Option<String> {
        let (tag, at, front) = self.pixels.front()?;
        let (size, all, kept) = self.copies_now()?;
        if kept >= all {
            return None;
        }
        let beside = self.picture_beside(size).unwrap_or_default();
        let px = &self.pixels;
        let painted = |copy: &u32| {
            let open = if front == *copy {
                px.doc.as_ref()
            } else {
                let draft = px.drafts.get(&(tag.clone(), at, *copy));
                draft.map(|d| &d.doc)
            };
            open.map_or_else(|| beside.painted.contains(copy), has_paint)
        };
        let sides = |copy: u32| {
            let [w, h] = [size.0, size.1].map(|n| (n >> copy).max(1));
            format!("{w} by {h}")
        };
        let found: Vec<String> = (kept..all).filter(painted).map(sides).collect();
        let which = match found.as_slice() {
            [] => return None,
            [one] => format!("the copy of {one}"),
            many => format!("the copies of {}", many.join(" and ")),
        };
        Some(format!(
            "The paint on {which} is kept and never seen. {UNDER_A_BLOCK}. Keep the picture whole to have it back"
        ))
    }

    /// How many copies picture `at` has at `size`, itself the first: as many
    /// as it is said to with `own`, or as the game keeps of bitmap `id`'s. One
    /// that nothing says it of has what its size allows.
    fn copies_of(
        &self,
        id: Option<TagId>,
        own: Option<Stored>,
        at: LayerId,
        (w, h): (u32, u32),
    ) -> u32 {
        let all = if is_even([w, h]) { mip_levels(w, h) } else { 1 };
        if let Some(own) = own {
            return if own.copies {
                own.mip_count.map_or(all, |count| all.min(u32::from(count) + 1))
            } else {
                1
            };
        }
        let info = id
            .and_then(|id| self.textures.open.get(&id))
            .and_then(|o| o.images.get(at.image as usize));
        let Some(was) = info.and_then(|i| i.source.as_ref()) else {
            return all;
        };
        if was.mip_count == 0 {
            1
        } else if [was.dimensions[0], was.dimensions[1]].map(u32::from) == [w, h] {
            u32::from(was.mip_count) + 1
        } else {
            all
        }
    }

    /// Why nobody paints on the smaller copies of the picture in front.
    pub fn picture_copies_stay(&self) -> Option<String> {
        let open = self.textures.open.get(&self.picture_on_map()?)?;
        let info = open.images.get(self.pixels.at.image as usize)?;
        let what = match kind_words(&info.kind) {
            Some(what) => what,
            None if info.added.is_some() => "a picture that was added here",
            None => return None,
        };
        Some(format!(
            "The smaller copies of {what} are made from it. Paint on the full size"
        ))
    }

    /// Has copy `copy` of picture `at` of `tag` in front, as
    /// [`App::picture_open`] does the picture, which is copy 0.
    pub fn picture_open_copy(
        &mut self,
        tag: &str,
        at: LayerId,
        copy: u32,
        package: Option<&str>,
    ) -> Result<(), String> {
        self.bring_copy(tag, at, copy, package, false)
    }

    /// [`App::picture_open_copy`] of what was in front a moment ago, which may
    /// be one that is painted on no more.
    pub(super) fn picture_copy_put_back(
        &mut self,
        (tag, at, copy): (&str, LayerId, u32),
        package: Option<&str>,
    ) -> Result<(), String> {
        self.bring_copy(tag, at, copy, package, true)
    }

    fn bring_copy(
        &mut self,
        tag: &str,
        at: LayerId,
        copy: u32,
        package: Option<&str>,
        back: bool,
    ) -> Result<(), String> {
        let here = self.pixels.copy == copy && self.copy_in_front(&tag_text(tag), at);
        if here && self.pixels.world_is(self.picture_world()) {
            return Ok(());
        }
        self.picture_open(tag, at, package)?;
        // One that is nowhere has no document, and no copies.
        if copy == 0 {
            Ok(())
        } else {
            self.copy_show(copy, back)
        }
    }

    /// Has copy `copy` of the picture in front in front. Its paint is the
    /// document's that was put away, or the package's.
    pub fn picture_copy_show(&mut self, copy: u32) -> Result<(), String> {
        self.copy_show(copy, false)
    }

    fn copy_show(&mut self, copy: u32, back: bool) -> Result<(), String> {
        let (tag, at, now) = self.pixels.front().ok_or("no picture is open")?;
        if now == copy {
            return Ok(());
        }
        if self.picture_painting() {
            return Err("a stroke is being painted: finish it first".into());
        }
        if now > 0 {
            let from = self.picture_package(&tag, at);
            self.picture_open(&tag, at, from.as_deref())?;
        }
        if copy == 0 {
            return Ok(());
        }
        if let Some(why) = self.picture_copies_stay() {
            return Err(why);
        }
        match self.picture_copies() {
            1 => return Err("this picture has no smaller copies".into()),
            all if copy >= all => {
                return Err(format!(
                    "copy {copy}: this picture has {} smaller copies",
                    all - 1
                ));
            }
            _ => {}
        }
        if let Some(why) = self.picture_copy_why(copy).filter(|_| !back) {
            return Err(why.to_owned());
        }
        // What the whole takes is worked out while it is in front.
        if self.pixels.own.is_some() {
            let _ = self.own_kept();
        }
        let doc = self.pixels.doc.as_ref().ok_or("no picture is open")?;
        let (apart, edited) = (doc.picture().is_apart(), doc.is_edited());
        let reliefs = doc.picture().has_reliefs();
        let whole = Whole {
            size: (doc.width(), doc.height()),
            live: self.pixels.live.map(|(id, _)| id),
        };
        let made = smaller(&kept(doc).ok_or("the picture could not be drawn")?, copy);
        let key = (tag.clone(), at, copy);
        let alpha = self.pixels.alpha;
        let next = if let Some(d) = self.pixels.drafts.get_mut(&key) {
            follow(&mut d.doc, &made)?;
            None
        } else {
            let saved = match self.picture_home_of(&tag, at) {
                Some(home) => home.copy(copy, Some(&made))?,
                None => None,
            };
            let doc = match saved {
                Some(mut doc) => {
                    // The package has it over another picture.
                    if follow(&mut doc, &made)? && !edited {
                        doc.picture_mut().mark_unsaved();
                    }
                    doc
                }
                None => Doc::new(made.0, made.1, made.2)?,
            };
            let active = doc.layers().len() - 1;
            Some(Draft {
                doc,
                active,
                alpha,
                map: OnMap::default(),
            })
        };
        let px = &mut self.pixels;
        px.park();
        let Some(mut draft) = next.or_else(|| px.drafts.remove(&key)) else {
            return Err("the copy is gone".into());
        };
        draft.doc.picture_mut().open_apart(apart);
        draft.doc.picture_mut().set_reliefs(reliefs);
        px.map = OnMap::new(&draft.doc, None);
        px.tag = Some(tag);
        px.doc = Some(draft.doc);
        px.active = draft.active;
        px.alpha = alpha;
        px.copy = copy;
        px.whole = Some(whole);
        px.status.clear();
        Ok(())
    }

    /// The files of the smaller copies of `flat`, which is picture `at` of
    /// `tag` and goes `to` a package: it has `all` copies, and those of the
    /// first `kept` that have paint are what the game is built from too. The
    /// others keep their layers. One that is not open is as the first of
    /// `from` that has it does.
    fn copy_files(
        &mut self,
        tag: &str,
        at: LayerId,
        from: &[PictureHome],
        to: &PictureHome,
        flat: &Canvas,
        (all, kept): (u32, u32),
    ) -> Result<Files, String> {
        let mut out = Files::default();
        let moves = from.iter().any(|f| !f.is_at(to));
        let is_new = !from.iter().any(|f| f.is_at(to));
        for copy in 1..=MOST {
            let name = format!("{}.copy{copy}", to.home.name);
            let mut doc = self.pixels.find(tag, at, copy).map(|(d, _)| d.clone());
            let made = (copy < all).then(|| smaller(flat, copy));
            let file = copy_file(&to.home.png, copy);
            if doc.is_none() && (made.is_some() || moves) {
                for home in from {
                    doc = home.copy(copy, made.as_ref())?;
                    if doc.is_some() {
                        break;
                    }
                }
            }
            let Some(mut doc) = doc else {
                if is_new {
                    out.gone.push(file);
                    out.gone.extend(layer_files(&to.dir, &name));
                }
                continue;
            };
            let mut painted = false;
            if let Some(made) = &made {
                follow(&mut doc, made)?;
                painted = copy < kept && doc.picture().composite_kept() != made.2;
            }
            if !has_paint(&doc) {
                out.gone.push(file);
                out.gone.extend(layer_files(&to.dir, &name));
                continue;
            }
            // The PNG is the first, and the layers are after it.
            let files = doc.files_of(&name, tag)?.into_iter();
            if painted {
                out.write.extend(
                    files
                        .enumerate()
                        .map(|(n, (f, bytes))| (if n == 0 { file.clone() } else { f }, bytes)),
                );
                out.inputs.push(file);
            } else {
                out.write.extend(files.skip(1));
                out.gone.push(file);
            }
        }
        Ok(out)
    }

    /// Every document of picture `at` of `tag` is in a package now.
    pub(super) fn copies_saved(&mut self, tag: &str, at: LayerId) {
        for copy in 0..=MOST {
            if let Some((doc, _)) = self.pixels.find(tag, at, copy) {
                doc.mark_saved();
            }
        }
    }

    /// What goes beside picture `at` of a level's bitmap `tag` as `flat` is,
    /// where it goes `to`: its painted copies, and the format that was asked
    /// for. What is not open is as it is in `from`.
    pub(super) fn patch_files(
        &mut self,
        tag: &str,
        at: LayerId,
        from: &[PictureHome],
        to: &PictureHome,
        flat: &Canvas,
    ) -> Result<Files, String> {
        let open = self
            .textures
            .open
            .values()
            .find(|o| tag_text(&o.name) == tag);
        let id = open.map(|o| o.tag);
        let was = open
            .and_then(|o| o.images.get(at.image as usize)?.source.as_ref())
            .map(|i| i.format);
        let asked = id.and_then(|id| self.textures.reshape.get(&(id, at.image as usize)));
        let asked = asked.map(|r| r.format);
        // Asked for and taken back, it is as it was.
        let back = id.is_some_and(|id| self.textures.asked.contains(&(id, at.image as usize)));
        let first = from.first().filter(|f| !f.item && !back);
        let said = first.and_then(PictureHome::stored).map(is_packed);
        let packed = asked.map(compressed).or(said);
        let packed = packed.unwrap_or_else(|| was.is_some_and(compressed));
        let size = (flat.width(), flat.height());
        let all = self.copies_of(id, None, at, size);
        let copies = (all, copies_kept(all, packed, size));
        let mut files = self.copy_files(tag, at, from, to, flat, copies)?;
        let settings = settings_file(&to.home.png);
        // Kept where it goes the way it was kept where it was.
        let first = first.filter(|f| !f.is_at(to));
        let kept = first.and_then(|f| hostfs::read(f.dir.join(settings_file(&f.home.png))).ok());
        match asked {
            None if kept.is_some() => {
                files
                    .write
                    .extend(kept.map(|text| (settings.clone(), text)));
                files.inputs.insert(0, settings);
            }
            Some(format) if Some(format) != was => {
                let stored = Stored {
                    format: Some(format),
                    copies: all > 1,
                    ..Stored::WHOLE
                };
                files
                    .write
                    .push((settings.clone(), stored.to_toml().into_bytes()));
                files.inputs.insert(0, settings);
            }
            None if !back => {}
            _ => files.gone.push(settings),
        }
        Ok(files)
    }

    /// What the settings of picture `own` say.
    pub(super) fn own_said(&self, own: &OwnPicture) -> Result<Option<Stored>, String> {
        // A package that is built in has no files to read.
        let Ok(dir) = package_dir(&self.data_root(), &own.package) else {
            return Ok(None);
        };
        let file = settings_file(&own.source);
        match hostfs::read_to_string(dir.join(&file)) {
            Ok(text) => Stored::parse(&text)
                .map(Some)
                .map_err(|e| format!("{file}: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{file}: {e}")),
        }
    }

    /// How the picture in front, which a package adds, is kept, and whether
    /// that was said and is not the usual way.
    pub fn own_stored(&self) -> Result<(Stored, bool), String> {
        let px = &self.pixels;
        let own = px
            .own
            .as_ref()
            .ok_or("no picture that a package adds is in front")?;
        let (w, h) = self.picture_whole().ok_or("no picture is open")?;
        let said = own.said.clone()?;
        let path = px.tag.as_deref().unwrap_or_default();
        let path = path.split_once(':').map_or(path, |(_, p)| p);
        Ok((
            said.unwrap_or_else(|| Stored::usual(path, [w, h])),
            said.is_some(),
        ))
    }

    /// What the picture in front, which a package adds, is in the game. While
    /// a stroke is painted, and on a smaller copy, it is what it was.
    pub fn own_kept(&mut self) -> Result<Kept, String> {
        let (stored, _) = self.own_stored()?;
        let table = self.bump_table();
        let still = self.pixels.copy > 0 || self.picture_painting();
        let now = self.pixels.canvas().cloned().ok_or("no picture is open")?;
        let of_copy = self.pixels.copy > 0;
        let own = self
            .pixels
            .own
            .as_mut()
            .ok_or("no picture that a package adds is in front")?;
        // Whether there is a list of directions changes with the disc.
        let numbers = stored.format == Some(PixelFormat::P8Bump);
        let same = |was: &Canvas| was.bounds() == now.bounds() && now.changed_rect(was).is_empty();
        if let Some((was, how, kept)) = &own.facts
            && *how == stored
            && (still || !numbers && same(was))
        {
            return Ok(*kept);
        }
        if of_copy {
            return Err("What it takes is worked out on the full size".into());
        }
        // Its pixels are looked at only where they say the format.
        let rgba = if stored.format.is_none() {
            now.to_rgba()
        } else {
            Vec::new()
        };
        let size = [now.width(), now.height()];
        let kept = kept_as(size, stored, &rgba, table.as_ref())?;
        own.facts = Some((now, stored, kept));
        Ok(kept)
    }

    /// Has the picture that a package adds as `tag` be kept as `stored`, or
    /// the usual way. It is written at once.
    pub(crate) fn own_picture_keep(
        &mut self,
        tag: &str,
        stored: Option<Stored>,
    ) -> Result<Kept, String> {
        let own = self
            .own_picture_of(tag)
            .ok_or_else(|| format!("{tag} is not a picture a package adds"))?;
        if self.picture_painting() {
            return Err("a stroke is being painted: finish it first".into());
        }
        let at = LayerId::default();
        let copy = self
            .pixels
            .front()
            .filter(|_| self.copy_in_front(&own.tag, at))
            .map(|f| f.2);
        self.picture_open(&own.tag, at, Some(&own.package))?;
        let open = self.picture_whole().ok_or("its file did not read")?;
        let (w, h, rgba) = self
            .own_pixels(&own.tag)?
            .ok_or("its package is built in")?;
        if open != (w, h) {
            return Err("save it at its new size first".into());
        }
        let path = own.tag.split_once(':').map_or(own.tag.as_str(), |(_, p)| p);
        let usual = Stored::usual(path, [w, h]);
        let said = stored.filter(|s| *s != usual);
        let now = said.unwrap_or(usual);
        now.suits([w, h])?;
        if now.format == Some(PixelFormat::P8Bump) && !self.are_bumps(&own.tag, None, 0) {
            return Err(
                "only bumps, whose pixels are directions, are kept by the game's list".into(),
            );
        }

        let dir = package_dir(&self.data_root(), &own.package).map_err(|e| keep_words(&e))?;
        let flat = Canvas::from_rgba(w, h, &rgba).map_err(|e| e.to_string())?;
        let all = self.copies_of(None, Some(now), at, (w, h));
        let to = self.own_picture_goes(&own)?;
        let from: Vec<PictureHome> = self.picture_home_of(&own.tag, at).into_iter().collect();
        let copies = (all, copies_kept(all, is_packed(now), (w, h)));
        let mut files = self.copy_files(&own.tag, at, &from, &to, &flat, copies)?;
        if !from.iter().any(|f| f.home.ours) && !files.write.is_empty() {
            // The copies' layers are found by the picture's own.
            let doc = Doc::new(w, h, rgba)?;
            let layers = doc.files_of(&to.home.name, &own.tag)?;
            files.write.extend(layers.into_iter().skip(1));
        }
        let settings = settings_file(&own.source);
        match said {
            Some(said) => {
                files
                    .write
                    .push((settings.clone(), said.to_toml().into_bytes()));
                files.inputs.insert(0, settings);
            }
            None => files.gone.push(settings),
        }
        keep(&dir, own.index()?, files).map_err(|e| e.to_string())?;
        self.pixels.homes.insert((own.tag.clone(), at), to);
        self.pixels.own = Some(Own::new(Ok(said)));
        self.packages_changed();
        self.refresh_package_document();
        let kept = self.own_kept()?;
        if let Some(copy) = copy.filter(|c| *c < self.picture_copies_kept()) {
            self.picture_copy_show(copy)?;
        }
        Ok(kept)
    }

    /// What a save of picture `own`, which is `flat` now, writes beside its
    /// own files, which go `to` its package.
    pub(super) fn own_files(
        &mut self,
        own: &OwnPicture,
        to: &PictureHome,
        flat: &Canvas,
    ) -> Result<Files, String> {
        let size = [flat.width(), flat.height()];
        let path = own.tag.split_once(':').map_or(own.tag.as_str(), |(_, p)| p);
        let said = self.own_said(own)?;
        let stored = said.unwrap_or_else(|| Stored::usual(path, size));
        stored.suits(size)?;
        let at = LayerId::default();
        let all = self.copies_of(None, Some(stored), at, (size[0], size[1]));
        let from: Vec<PictureHome> = self.picture_home_of(&own.tag, at).into_iter().collect();
        let kept = copies_kept(all, is_packed(stored), (size[0], size[1]));
        let mut files = self.copy_files(&own.tag, at, &from, to, flat, (all, kept))?;
        if said.is_some() {
            files.inputs.insert(0, settings_file(&own.source));
        }
        Ok(files)
    }
}

#[cfg(test)]
#[path = "picture_copies_tests.rs"]
mod tests;
