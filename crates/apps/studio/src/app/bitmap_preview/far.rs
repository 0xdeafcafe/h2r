//! What is painted on a thing, on the small picture its model from far away
//! has too (docs/apps/studio/design/picture.md, "Everywhere it is seen").
//! The two models are laid on their pictures each in its own way, so the
//! paint is taken over by its place on the thing
//! ([`bitmap_edit::MeshMap::taken_to`]) and lies there as a layer.

use bitmap_edit::{Canvas, LayerId, MeshFace, MeshMap, Place};
use hostfs::PathExt;

use super::{App, Mesh, Worn};
use crate::app::in_hands::seen::{Way, Wears};
use crate::app::into_package::package_dir;
use crate::app::pixels::{file_name, tag_text};
use ::workspace::pixels::sidecar_path;

/// Rings of pixels round each piece that have what is beside them.
const PAD: u32 = 2;
/// A corner farther from the picture than this many copies of it is a fault
/// of the model's.
const FAR: f32 = 1024.0;

/// Whether the picture from far has what is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FarPaint {
    Not,
    /// It was taken over, and more was painted since.
    Behind,
    There,
}

/// One that was taken over: from which picture to which, and how the first
/// one was then.
pub(super) struct Over {
    from: String,
    to: String,
    was: Canvas,
}

impl super::BitmapPreview {
    /// The pictures that have what is painted on picture `tag` too.
    pub(crate) fn taken_to(&self, tag: &str) -> Vec<String> {
        let each = self.far.iter().filter(|o| o.from == tag);
        each.map(|o| o.to.clone()).collect()
    }
}

/// The faces of `mesh` of a material in `on`.
fn faces(mesh: &Mesh, on: &[u16]) -> Vec<MeshFace> {
    let of = mesh
        .triangles
        .iter()
        .filter(|(_, m)| m.is_some_and(|m| on.contains(&m)));
    let each = of.filter_map(|(t, _)| {
        let t = t.map(|i| i as usize);
        let at = |n: usize| Some((*mesh.positions.get(t[n])?, *mesh.uvs.get(t[n])?));
        let [a, b, c] = [at(0)?, at(1)?, at(2)?];
        let face = MeshFace {
            corners: [a.0, b.0, c.0],
            uv: [a.1, b.1, c.1],
        };
        let sound = face.corners.iter().flatten().all(|v| v.is_finite())
            && face.uv.iter().flatten().all(|v| v.abs() <= FAR);
        sound.then_some(face)
    });
    each.collect()
}

fn laid(worn: &Worn, on: &[u16], [w, h]: [u32; 2]) -> Result<MeshMap, String> {
    MeshMap::new(&faces(&worn.mesh, on), w, h, PAD).map_err(|e| e.to_string())
}

impl App {
    /// The picture in front as it shows and as the game has it, which is its
    /// lowest layer. None when they are the same, or the game has none.
    fn far_paint(&self) -> Option<(&Canvas, &Canvas)> {
        let (id, _) = self.pixels.live?;
        let image = self.textures.open.get(&id)?.images.first()?;
        if image.added.is_some() || self.pixels.copy > 0 || self.pixels.at != LayerId::default() {
            return None;
        }
        let shown = self.pixels.canvas()?;
        let was = self.pixels.doc.as_ref()?.layers().first()?.canvas()?;
        (shown != was).then_some((shown, was))
    }

    /// The paint of the picture in front: its pixels that are not as the game
    /// has them, whole, and the others clear.
    fn painted_alone(&self) -> Option<Vec<u8>> {
        let (shown, was) = self.far_paint()?;
        let mut paint = shown.to_rgba();
        for (now, was) in paint.chunks_exact_mut(4).zip(was.to_rgba().chunks_exact(4)) {
            now[3] = if now[..3] == was[..3] { 0 } else { 255 };
        }
        Some(paint)
    }

    /// Whether the picture the thing has from far away, one of its own, has
    /// what is painted on the one in front. None when nothing is painted.
    pub(crate) fn bitmap_far(&self, picture: &str) -> Option<FarPaint> {
        let (shown, _) = self.far_paint()?;
        let (from, to) = (self.pixels.tag.as_deref()?, tag_text(picture));
        if !self.pixels.is_edited(&to) && !self.picture_is_kept(&to) {
            return Some(FarPaint::Not);
        }
        let mut all = self.bitmap_preview.far.iter();
        let over = all.find(|o| o.from == from && o.to == to);
        let same = over.is_none_or(|o| *shown == o.was);
        Some(if same {
            FarPaint::There
        } else {
            FarPaint::Behind
        })
    }

    /// Whether the package that takes the edits has layers of `tag`'s picture.
    fn picture_is_kept(&self, tag: &str) -> bool {
        let package = self.edit_target();
        let dir = package.and_then(|p| package_dir(&self.data_root(), &p).ok());
        dir.is_some_and(|dir| dir.join(sidecar_path(&file_name(tag, 0))).fs_is_file())
    }

    /// Puts what is painted on the picture in front on the one the thing has
    /// from far away too, in a layer of its own there. What it is called.
    pub(crate) fn bitmap_paint_far(&mut self) -> Result<String, String> {
        let tag = self.pixels.tag.clone().ok_or("no picture is open")?;
        if self.pixels.copy > 0 {
            return Err("This is a smaller copy. Go to the full size first".to_owned());
        }
        if self.pixels.at != LayerId::default() {
            return Err("Only the first picture of a tag is worn from far".to_owned());
        }
        let ways = self.bitmap_ways_now()?;
        let far = ways.way(Way::Far)?;
        let Wears::Other { picture, on, .. } = &far.wears else {
            return Err("From far it has no picture of its own".to_owned());
        };
        let near = &ways.way(Way::Ground)?.worn;
        if near.painted.is_empty() {
            return Err("Its own model does not wear this picture".to_owned());
        }
        let paint = self.painted_alone().ok_or("Nothing is painted on it yet")?;
        let was = self.pixels.canvas().cloned().ok_or("no picture is open")?;
        let size = [was.width(), was.height()];
        let from = laid(near, &near.painted, size)?;

        // The other picture is in front for as long as this takes.
        let to = tag_text(picture);
        let done = self
            .picture_open(&to, LayerId::default(), None)
            .and_then(|()| {
                let doc = self
                    .pixels_doc()
                    .map_err(|_| format!("{picture} does not open"))?;
                let [w, h] = [doc.width(), doc.height()];
                let made = from
                    .taken_to(&paint, &laid(&far.worn, on, [w, h])?)
                    .map_err(|e| e.to_string())?;
                if made.chunks_exact(4).all(|p| p[3] == 0) {
                    return Err("None of what is painted shows from far".to_owned());
                }
                let name = format!("From {}", tag.rsplit('\\').next().unwrap_or(&tag));
                self.picture_edit(None, |d| {
                    d.as_one(|d| {
                        let was = d.nodes().iter().position(|n| n.name == name);
                        let place = match was {
                            Some(n) => {
                                let (old, under) =
                                    (d.nodes()[n].id, n.checked_sub(1).map(|n| d.nodes()[n].id));
                                d.remove(old)?;
                                under.map_or(Place::Bottom, Place::Above)
                            }
                            None => Place::Top,
                        };
                        d.add_pixels(&name, w, h, &made, place)
                    })
                })
            });
        self.picture_open(&tag, LayerId::default(), None)?;
        done?;
        self.picture_changes_with(&tag, &to);
        let kept = &mut self.bitmap_preview.far;
        kept.retain(|o| (&o.from, &o.to) != (&tag, &to));
        kept.push(Over {
            from: tag,
            to: to.clone(),
            was,
        });
        Ok(to)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::Ways;
    use super::*;
    use crate::api::models::tests::{open_court, with_first_person};

    const NEAR: &str = r"bitm:objects\weapons\multiplayer\pogo\unsc\pogo_unsc";
    const SMALL: &str = r"shaders\default_bitmaps\bitmaps\color_white";
    const INK: [u8; 4] = [255, 0, 255, 255];

    /// The kit's weapon has no small copy: the model in its owner's hands is
    /// made to be one, that wears a white picture.
    fn small_copy(app: &mut App) {
        drop(app.bitmap_ways_now().unwrap());
        let Some((_, Ok(kept))) = &mut app.bitmap_preview.ways.read else {
            panic!("they were read")
        };
        let ways: &mut Ways = Arc::get_mut(kept).unwrap();
        ways.each.retain(|(way, _)| *way != Way::Far);
        let hands = ways.each.iter_mut().find(|(way, _)| *way == Way::Hands);
        let (way, sight) = hands.unwrap();
        *way = Way::Far;
        let sight = sight.as_mut().unwrap();
        let worn = Arc::get_mut(&mut sight.worn).unwrap();
        sight.wears = Wears::Other {
            picture: SMALL.to_owned(),
            size: [4, 4],
            on: std::mem::take(&mut worn.painted),
        };
    }

    fn ink(app: &mut App, name: &str) {
        let doc = app.pixels_doc().unwrap();
        let (w, h) = (doc.width(), doc.height());
        let all = INK.repeat((w * h) as usize);
        app.picture_edit(None, |d| d.add_pixels(name, w, h, &all, Place::Top))
            .unwrap();
    }

    #[test]
    fn what_is_painted_goes_on_the_small_picture_it_has_from_far_away() {
        let dir = std::env::temp_dir().join(format!("h2s-far-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = App::new();
        app.set_data_root(dir.join("data"));
        open_court(&mut app, &dir.join("court.map"), &with_first_person());
        app.picture_open(NEAR, LayerId::default(), None).unwrap();
        assert!(app.bitmap_paint_far().is_err(), "it has no small copy");
        small_copy(&mut app);
        assert_eq!(app.bitmap_far(SMALL), None, "nothing is painted");
        assert!(app.bitmap_paint_far().is_err());

        ink(&mut app, "ink");
        assert_eq!(app.bitmap_far(SMALL), Some(FarPaint::Not));
        let to = app.bitmap_paint_far().unwrap();
        assert_eq!(to, format!("bitm:{SMALL}"));
        assert_eq!(app.pixels.tag.as_deref(), Some(NEAR));
        assert_eq!(app.bitmap_far(SMALL), Some(FarPaint::There));

        // More paint, and it is behind until it is taken over again: into the
        // same layer, which is one step.
        app.picture_edit(None, |d| {
            let top = d.nodes().last().unwrap().id;
            d.remove(top)?;
            let half = [INK, [0; 4]].concat();
            let (w, h) = (d.width(), d.height());
            let all = half.repeat((w * h / 2) as usize);
            d.add_pixels("half", w, h, &all, Place::Top)
        })
        .unwrap();
        assert_eq!(app.bitmap_far(SMALL), Some(FarPaint::Behind));
        app.bitmap_paint_far().unwrap();
        assert_eq!(app.bitmap_far(SMALL), Some(FarPaint::There));

        app.picture_open(&to, LayerId::default(), None).unwrap();
        let doc = app.pixels_doc().unwrap();
        let names: Vec<&str> = doc.layers().iter().map(|n| n.name.as_str()).collect();
        assert_eq!((names.len(), names[1]), (2, "From pogo_unsc"));
        assert_eq!(doc.undo_len(), 2);
        app.pixels_undo(false).unwrap();
        let shown = app.pixels.canvas().unwrap().to_rgba();
        assert!(shown.chunks_exact(4).any(|p| p == INK));
        app.pixels_undo(false).unwrap();
        let shown = app.pixels.canvas().unwrap().to_rgba();
        assert!(shown.chunks_exact(4).all(|p| p[..3] == [128; 3]));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
