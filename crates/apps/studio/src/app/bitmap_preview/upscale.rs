//! Picture's comparison. Read the map again, so strokes, a smaller copy
//! being painted and a package's saved layers cannot become the original.
//! Only the current sizes and one camera angle are kept. Moving the divider
//! changes neither of them.

use super::{App, GraphKey, LayerId, Mode, Orbit, Picture, Role, Subject, Texels, Way};
use super::{HashMap, Mesh, TagId, render_in, shading, shape_mesh};
use std::sync::Arc;

type Samples = [Option<Arc<Picture>>; 3];
type Input = (GraphKey, String, LayerId, u64, bool);
type View = (u64, String, bool, f32);

#[derive(Default)]
pub(super) struct Comparison {
    view: Option<View>,
    zoom: Option<f32>,
    flat: Option<(Input, Result<Samples, String>)>,
    drawn: Option<(Angle, Samples)>,
}

#[derive(PartialEq)]
struct Angle {
    subject: Subject,
    orbit: Orbit,
    mode: Mode,
    seen: Option<(Way, Option<usize>)>,
    size: [u32; 2],
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Seed the comparison cache for an isolated tour's authored picture.
    pub(crate) fn tour_upscale_samples(&mut self, images: Samples) -> Result<(), String> {
        let (tag, at, _) = self.pixels.front().ok_or("Open the stand-in picture first")?;
        let key = (
            self.anim_graph_key(TagId::NULL),
            tag.clone(),
            at,
            self.upscale.revision(),
            self.upscale.completed(self.shown_map_name().unwrap_or_default(), &tag, at.image),
        );
        self.bitmap_preview.comparison.flat = Some((key, Ok(images)));
        self.bitmap_preview.comparison.drawn = None;
        Ok(())
    }

    /// Compare the picture in front. A frame change keeps the divider in
    /// place. A different level or picture has its own editing view.
    pub(crate) fn upscale_view(&mut self, model: Option<bool>, line: f32) {
        let view = model.and_then(|m| {
            let at = if line.is_finite() {
                line.clamp(0.02, 0.98)
            } else {
                0.5
            };
            Some((self.picture_world(), self.pixels.tag.clone()?, m, at))
        });
        if view.is_none() {
            self.bitmap_preview.comparison = Comparison::default();
        } else {
            self.bitmap_preview.comparison.view = view;
        }
    }

    /// A socket request to set the magnification, relative to Fit.
    /// The screen consumes it once and keeps subsequent local changes.
    pub(crate) fn upscale_zoom(&mut self, zoom: Option<f32>) -> Option<f32> {
        std::mem::replace(&mut self.bitmap_preview.comparison.zoom, zoom)
    }

    pub(crate) fn upscale_showing(&self) -> Option<(bool, f32)> {
        let (world, tag, model, line) = self.bitmap_preview.comparison.view.as_ref()?;
        (*world == self.picture_world() && self.pixels.tag.as_ref() == Some(tag))
            .then_some((*model, *line))
    }

    /// The three sizes in the same order as the page, original on the
    /// left. A model uses the Preview pane's object, orbit and studio light.
    pub(crate) fn upscale_samples(&mut self, model: Option<[u32; 2]>) -> Result<Samples, String> {
        if !self.upscale.desktop() {
            return Err("Open this picture in the desktop app to compare it".into());
        }
        let (tag, at, _) = self
            .pixels
            .front()
            .ok_or("Open a picture from a level first")?;
        let key = (
            self.anim_graph_key(TagId::NULL),
            tag.clone(),
            at,
            self.upscale.revision(),
            self.upscale.completed(self.shown_map_name().unwrap_or_default(), &tag, at.image),
        );
        let flat = match &self.bitmap_preview.comparison.flat {
            Some((old, pair)) if old == &key => pair.clone(),
            _ => {
                let read = self.read_samples(&tag, at);
                let kept = &mut self.bitmap_preview.comparison;
                kept.drawn = None;
                kept.flat = Some((key, read.clone()));
                read
            }
        }?;
        let Some(size) = model else { return Ok(flat) };
        let users = self.bitmap_users(&tag)?;
        let angle = Angle {
            subject: self.bitmap_preview_subject(&users),
            orbit: self.bitmap_preview.orbit,
            mode: self.bitmap_preview.mode,
            seen: self.bitmap_preview.seen_as(),
            size: size.map(|n| n.clamp(16, 2048)),
        };
        if let Some((was, pair)) = &self.bitmap_preview.comparison.drawn
            && *was == angle
        {
            return Ok(pair.clone());
        }
        let role = self.bitmap_role(&tag).0;
        let drawn = match &angle.subject {
            Subject::Shape(shape) => {
                angle.project(flat, &shape_mesh(*shape), &[], &HashMap::new(), &role)
            }
            Subject::User(name) => {
                let user = users
                    .iter()
                    .find(|u| u.key() == *name)
                    .ok_or("Pick another object in Preview")?;
                let worn = self.bitmap_worn(user)?;
                angle.project(
                    flat,
                    &worn.mesh,
                    &worn.painted,
                    &worn.others(&HashMap::new()),
                    &role,
                )
            }
        };
        self.bitmap_preview.comparison.drawn = Some((angle, drawn.clone()));
        Ok(drawn)
    }

    fn read_samples(&self, tag: &str, at: LayerId) -> Result<Samples, String> {
        let map = self
            .shown_map_name()
            .ok_or("Open the picture's level first")?;
        let path = tag
            .strip_prefix("bitm:")
            .ok_or("Pick a picture from a level")?;
        let id = crate::app::tag_api::find_tag(self.shown_tags(), tag)
            .ok_or("Pick a picture on the disc")?;
        let stem = map.to_ascii_lowercase();
        let stem = stem.strip_suffix(".map").unwrap_or(&stem);
        let mut source = self.open_shown_map()?;
        let decoded = tags::DecodedTag::read(&mut source, id).map_err(|e| e.to_string())?;
        let tags::TagData::Bitmap(b) = decoded.data else {
            return Err("Pick a picture from a level".into());
        };
        let image = b
            .images
            .get(at.image as usize)
            .ok_or("Pick a frame on the disc")?;
        let decoded =
            assets::decode_image(image, &mut self.shown_raw_files()?).map_err(|e| e.to_string())?;
        if decoded.lod != 0 {
            return Err("Open the full-size copy on the game disc".into());
        }
        let mut faces: Vec<_> = decoded
            .levels
            .into_iter()
            .filter(|l| l.level == 0 && l.depth <= 1 && at.slice == 0)
            .collect();
        faces.sort_by_key(|l| l.face);
        if image.format == tags::PixelFormat::P8Bump {
            let table = self
                .bump_table()
                .ok_or("Open the game disc to read the bump directions")?;
            for level in &mut faces {
                for px in level.rgba.chunks_exact_mut(4) {
                    px.copy_from_slice(&table[usize::from(px[0])]);
                }
            }
        }
        let pixels: Vec<_> = faces.iter().map(|l| l.rgba.as_slice()).collect();
        let frame = faces.iter().find(|l| l.face == at.face)
            .ok_or("Pick a flat picture or a side of a cube")?;
        let bytes = u64::from(frame.width) * u64::from(frame.height);
        if bytes == 0 || bytes.checked_mul(4) != Some(frame.rgba.len() as u64) {
            return Err("The original size does not match the picture".into());
        }
        let [twice, four] = self.upscale.preview(
            stem, path, at.image, at.face, &pixels, [frame.width, frame.height],
        )?;
        let base = faces
            .into_iter()
            .find(|l| l.face == at.face)
            .ok_or("Pick a flat picture or a side of a cube")?;
        let old = Picture {
            width: base.width,
            height: base.height,
            rgba: base.rgba,
        };
        Ok([Some(Arc::new(old)), twice, four])
    }
}

impl Angle {
    fn project(
        &self,
        pair: Samples,
        mesh: &Mesh,
        painted: &[u16],
        others: &HashMap<u16, Texels<'_>>,
        role: &Role,
    ) -> Samples {
        let camera = mesh.bounds().map(|b| self.orbit.camera(b, self.size));
        pair.map(|input| input.map(|p| {
            let bitmap = Texels {
                width: p.width,
                height: p.height,
                rgba: &p.rgba,
            };
            // Masks have no slot in the studio light. Show their channels.
            let drawn = if self.mode == Mode::Shaded && role.applied() {
                shading::render_shaded(mesh, painted, role, bitmap, others, camera, self.size)
            } else {
                render_in(mesh, painted, bitmap, others, None, camera, self.size)
            };
            let c = drawn.canvas;
            Arc::new(Picture {
                width: c.width,
                height: c.height,
                rgba: c.rgba,
            })
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::bitmap_preview::Shape;

    fn patch(width: u32, colour: [u8; 4]) -> Picture {
        Picture {
            width,
            height: 2 * width,
            rgba: colour.repeat((width * width * 2) as usize),
        }
    }

    #[test]
    fn both_copies_have_the_same_camera_and_only_the_chosen_material_changes() {
        let flat = [Some(Arc::new(patch(4, [255, 0, 0, 255]))), Some(Arc::new(patch(8, [0, 255, 0, 255]))), None];
        let angle = Angle {
            subject: Subject::User("invented".into()),
            orbit: Orbit::default(),
            mode: Mode::Shaded,
            seen: None,
            size: [120, 80],
        };
        let mut model = shape_mesh(Shape::Cube);
        for (_, material) in &mut model.triangles {
            *material = Some(7);
        }
        let draw = |m| angle.project(flat.clone(), &model, &[m], &HashMap::new(), &Role::Base);
        let [Some(a), Some(b), None] = draw(7) else { panic!("Missing comparison") };
        assert_ne!(a, b);
        assert_eq!((a.width, a.height), (120, 80));
        let [a, b, _] = draw(8);
        assert_eq!(a, b);
    }
}
