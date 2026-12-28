//! Picture AI. Put a proposed finish in the bitmap's material slot on the
//! object that wears it. Neither choosing a finish nor orbiting it touches
//! the bitmap document, its preview camera or anything in the package.

use std::sync::{Arc, Weak};

use super::{App, GraphKey, HashMap, Orbit, Painted, Picture, Role, Skin, Subject, TagId};
use super::{Texels, User, Worn, render_in, shading};
use crate::app::art_reads::{Got, READING};
use crate::app::object_light;

const NO_MODEL: &str = "No model in this level uses this picture. Try Flat picture.";
const NO_PART: &str = "Pick a part that uses this picture.";

/// The original and four finishes in the strip and one large view.
const VIEWS: usize = 6;

#[derive(Default)]
pub(super) struct Kept {
    source: Option<(GraphKey, String, Got<Arc<Model>>)>,
    views: Vec<View>,
}

struct Model {
    user: User,
    worn: Arc<Worn>,
    role: Role,
}

struct View {
    source: Weak<Picture>,
    others: Vec<Painted>,
    orbit: Orbit,
    size: [u32; 2],
    part: Option<usize>,
    result: Arc<Picture>,
}

fn frame(size: [u32; 2]) -> [u32; 2] {
    size.map(|n| n.clamp(16, 2048))
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Use a real object even if the paint editor is previewing a swatch.
    /// Keep the same wearer across all results and the Before view.
    fn maker_wearer(&mut self, tag: &str) -> Option<Got<Arc<Model>>> {
        let map = self.anim_graph_key(TagId::NULL);
        if let Some((was, name, model)) = &self.bitmap_preview.maker.source
            && *was == map && name == tag
        {
            return Some(model.clone());
        }
        if self.bitmap_users_wait(tag) {
            return None;
        }
        let users = self.bitmap_users(tag).unwrap_or_default();
        let wanted = if self.pixels.tag.as_deref() == Some(tag) {
            Some(self.bitmap_preview_subject(&users))
        } else {
            self.bitmap_preview.picks.get(tag).cloned()
        };
        let mut objects = users.iter().filter(|u| u.surface.is_none() && !u.materials.is_empty());
        let chosen = objects.clone().find(|u| matches!(&wanted, Some(Subject::User(k)) if *k == u.key()));
        let model = if let Some(user) = chosen.or_else(|| objects.next()) {
            let key = user.worn_key();
            let read = match &self.bitmap_preview.worn {
                Some(((place, name), worn)) if place == &map && name == &key => worn.clone(),
                _ => self.art_read(
                    &key,
                    |art| &mut art.worn_by,
                    |app| app.bitmap_worn_job(user),
                )?.map(Arc::new),
            };
            let role = self.bitmap_role(tag).0;
            read.map(|worn| Arc::new(Model { user: user.clone(), worn, role }))
                .map_err(|_| NO_MODEL.to_owned())
        } else {
            Err(NO_MODEL.to_owned())
        };
        self.bitmap_preview.maker = Kept {
            source: Some((map, tag.to_owned(), model.clone())),
            views: Vec::new(),
        };
        Some(model)
    }

    /// The caller retains the decoded originals and candidates. Weak keys
    /// let the editor discard them as soon as the draft changes.
    pub(crate) fn maker_model(
        &mut self,
        tag: &str,
        picture: Arc<Picture>,
        size: [u32; 2],
        orbit: Orbit,
        part: Option<usize>,
    ) -> Got<Option<Arc<Picture>>> {
        let Some(model) = self.maker_wearer(tag) else { return Ok(None) };
        let model = model?;
        let size = frame(size);
        let source = Arc::downgrade(&picture);
        let others = self.painted(&model.worn);
        let views = &mut self.bitmap_preview.maker.views;
        if let Some(i) = views.iter().position(|v| {
            v.source.ptr_eq(&source) && v.orbit == orbit && v.size == size
                && v.part == part && v.others == others
        }) {
            // Keep the strip in the cache while the camera turns.
            let view = views.remove(i);
            let result = view.result.clone();
            views.push(view);
            return Ok(Some(result));
        }
        let selected = match part {
            None => None,
            Some(part) => {
                let dimensions = [picture.width, picture.height];
                let Some(skin) = self.bitmap_lies_on(tag, dimensions, &model.user, &model.worn) else {
                    return Ok(None);
                };
                Some((skin.map_err(|_| NO_PART.to_owned())?, part))
            }
        };
        let over = self.painted_over(others.iter());
        let result = Arc::new(model.draw(&picture, size, orbit, &over, selected)?);
        let views = &mut self.bitmap_preview.maker.views;
        // Discard the previous angle as the model turns. Leave the strip's
        // static small pictures alone.
        views.retain(|v| v.source.strong_count() > 0 && !(v.source.ptr_eq(&source) && v.size == size));
        if views.len() >= VIEWS {
            views.remove(0);
        }
        views.push(View { source, others, orbit, size, part, result: result.clone() });
        Ok(Some(result))
    }

    fn maker_skin(&mut self, tag: &str, dimensions: [u32; 2]) -> Got<Arc<Skin>> {
        let model = self.maker_wearer(tag).ok_or(READING)??;
        self.bitmap_lies_on(tag, dimensions, &model.user, &model.worn)
            .ok_or(READING)?
            .map_err(|_| NO_PART.to_owned())
    }

    /// A part is a connected piece of the model on the texture, the same
    /// unit the paint editor confines strokes to. Numbers start at zero.
    pub(crate) fn maker_part_count(&mut self, tag: &str, dimensions: [u32; 2]) -> Got<usize> {
        Ok(self.maker_skin(tag, dimensions)?.unwrap.pieces() as usize)
    }

    /// 'at' is measured in render pixels from the top left. A closer
    /// surface of another material blocks the pick, just as in Wrap.
    pub(crate) fn maker_pick_part(
        &mut self,
        tag: &str,
        dimensions: [u32; 2],
        size: [u32; 2],
        orbit: Orbit,
        at: [f32; 2],
    ) -> Got<Option<usize>> {
        let skin = self.maker_skin(tag, dimensions)?;
        Ok(pick(&skin, size, orbit, at))
    }

    /// Local coverage at the destination resolution. It includes the
    /// padding needed to sample the selected island at its edges.
    pub(crate) fn maker_part_mask(
        &mut self,
        tag: &str,
        dimensions: [u32; 2],
        part: usize,
    ) -> Got<Arc<[u8]>> {
        let skin = self.maker_skin(tag, dimensions)?;
        mask(&skin, part)
    }
}

fn pick(skin: &Skin, size: [u32; 2], orbit: Orbit, at: [f32; 2]) -> Option<usize> {
    let point = [0, 1].map(|i| at[i] / size[i] as f32);
    if !point.iter().all(|n| (0.0..1.0).contains(n)) {
        return None;
    }
    let hit = skin.met(&orbit, frame(size), point)?.hit;
    skin.unwrap.piece_of(hit.face as usize).map(|p| p as usize)
}

fn piece(skin: &Skin, part: usize) -> Got<u32> {
    if part >= skin.unwrap.pieces() as usize {
        return Err(NO_PART.into());
    }
    Ok(part as u32)
}

fn mask(skin: &Skin, part: usize) -> Got<Arc<[u8]>> {
    let faces = skin.unwrap.piece(piece(skin, part)?).map(|f| f as u32);
    let coverage = skin.map.cover_of(faces).map_err(|_| NO_PART.to_owned())?;
    if coverage.is_empty() {
        return Err(NO_PART.into());
    }
    Ok(coverage.to_bytes().into())
}

impl Model {
    fn draw(
        &self,
        picture: &Picture,
        size: [u32; 2],
        orbit: Orbit,
        over: &HashMap<(TagId, usize), Arc<Picture>>,
        selected: Option<(Arc<Skin>, usize)>,
    ) -> Got<Picture> {
        let worn = &self.worn;
        let mesh = &worn.mesh;
        let camera = Some(orbit.camera(mesh.bounds().ok_or(NO_MODEL)?, size));
        let bitmap = Texels { width: picture.width, height: picture.height, rgba: &picture.rgba };
        let others = worn.others(over);
        let drawn = if self.role.applied() {
            let gain = object_light::auto_brightness(worn.base_value) / object_light::DEFAULT_BRIGHTNESS;
            shading::render_lit(mesh, &worn.painted, &self.role, bitmap, &others, camera, size, false, gain)
        } else {
            render_in(mesh, &worn.painted, bitmap, &others, None, camera, size)
        };
        if drawn.painted == 0 {
            return Err(NO_MODEL.into());
        }
        let mut canvas = drawn.canvas;
        if let Some((skin, part)) = selected {
            // A depth-tested second pass keeps hidden edges and interior
            // triangle seams out of the outline. Every face occludes it.
            let mut tints = vec![[0; 3]; mesh.triangles.len()];
            for face in skin.unwrap.piece(piece(&skin, part)?) {
                tints[skin.triangles[face]] = [255, 0, 0];
            }
            let ids = render_in(mesh, &worn.painted, bitmap, &others, Some(&tints), camera, size);
            outline(&mut canvas.rgba, &ids.canvas.rgba, size);
        }
        Ok(Picture { width: canvas.width, height: canvas.height, rgba: canvas.rgba })
    }
}

/// The red pass has ambient light of at least 35%. Black and the
/// background are outside the selection.
fn outline(rgba: &mut [u8], ids: &[u8], [width, height]: [u32; 2]) {
    let w = width as usize;
    let h = height as usize;
    let inside = |n: usize| ids[4 * n] > 64 && ids[4 * n + 1] == 0;
    for (n, colour) in rgba.chunks_exact_mut(4).enumerate() {
        let (x, y) = (n % w, n / w);
        if inside(n) && (x == 0 || y == 0 || x + 1 == w || y + 1 == h
            || !inside(n - 1) || !inside(n + 1) || !inside(n - w) || !inside(n + w))
        {
            colour.copy_from_slice(&[85, 170, 255, 255]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{FourCC, Mesh, model_view};

    // Two separated panels of one material on opposite halves of a texture.
    fn panels() -> Model {
        let mut mesh = Mesh::default();
        for (x, u) in [(0.0, 0.125), (1.5, 0.625)] {
            let square = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
            mesh.quad(
                square.map(|[a, b]| [0.0, x + a, b]),
                square.map(|[a, b]| [u + a * 0.25, 0.25 + b * 0.5]),
            );
        }
        for (_, material) in &mut mesh.triangles {
            *material = Some(3);
        }
        let worn = Worn {
            mesh,
            base_value: Some(0.12),
            painted: vec![3],
            others: HashMap::new(),
            bases: Vec::new(),
            bones: Vec::new(),
            names: Vec::new(),
            stood: Vec::new(),
        };
        let user = User {
            tag: TagId(12),
            group: FourCC(*b"weap"),
            name: "test".into(),
            mode: TagId(14),
            model: "test".into(),
            materials: vec![3],
            shaders: Vec::new(),
            in_scenario: true,
            weapon: None,
            surface: None,
        };
        Model { user, worn: Arc::new(worn), role: Role::Base }
    }

    #[test]
    fn the_visible_part_and_the_pixels_kept_agree_after_turning() {
        let model = panels();
        let skin = Skin::of_worn(&model.worn, [64, 32]).unwrap();
        assert_eq!(skin.unwrap.pieces(), 2);
        let size = [320, 160];
        for yaw in [0.0, 0.35] {
            let orbit = Orbit { yaw, pitch: 0.0, ..Orbit::default() };
            for (part, y) in [0.5, 2.0].into_iter().enumerate() {
                let camera = skin.camera(&orbit, size);
                let (uv, _) = model_view::project(&camera, 2.0, [0.0, y, 0.5]).unwrap();
                let at = [0, 1].map(|i| uv[i] * size[i] as f32);
                assert_eq!(pick(&skin, size, orbit, at), Some(part));
                let pixels = mask(&skin, part).unwrap();
                assert_eq!(pixels.len(), 64 * 32);
                assert_eq!(pixels[16 * 64 + 16 + 32 * part], 255);
                assert_eq!(pixels[16 * 64 + 16 + 32 * (1 - part)], 0);
            }
            let (gap, _) = model_view::project(&skin.camera(&orbit, size), 2.0, [0.0, 1.25, 0.5]).unwrap();
            assert_eq!(pick(&skin, size, orbit, [gap[0] * 320.0, gap[1] * 160.0]), None);
            assert_eq!(pick(&skin, size, orbit, [-1.0, 0.0]), None);
        }
        assert!(mask(&skin, 2).is_err());
    }

    #[test]
    fn a_result_changes_the_model_and_only_the_picked_panel_is_outlined() {
        let model = panels();
        let skin = Arc::new(Skin::of_worn(&model.worn, [64, 32]).unwrap());
        let orbit = Orbit { yaw: 0.0, pitch: 0.0, ..Orbit::default() };
        for size in [[128, 64], [480, 240]] {
            let draw = |ink: [u8; 4], part: Option<usize>| {
                let flat = Picture { width: 64, height: 32, rgba: ink.repeat(64 * 32) };
                model.draw(&flat, size, orbit, &HashMap::new(), part.map(|p| (skin.clone(), p))).unwrap()
            };
            let before = draw([150, 40, 10, 255], None);
            let after = draw([5, 90, 200, 255], None);
            assert_ne!(before.rgba, after.rgba);
            let picked = draw([5, 90, 200, 255], Some(0));
            let (uv, _) = model_view::project(&skin.camera(&orbit, size), 2.0, [0.0, 0.5, 0.5]).unwrap();
            let width = size[0] as usize;
            let mut changed = 0;
            for (n, (a, b)) in after.rgba.chunks_exact(4).zip(picked.rgba.chunks_exact(4)).enumerate() {
                if a != b {
                    assert_eq!(b, &[85, 170, 255, 255]);
                    assert_eq!(n % width < width / 2, uv[0] < 0.5);
                    changed += 1;
                }
            }
            assert!(changed > 0);
            assert_eq!(draw([150, 40, 10, 255], None).rgba, before.rgba);
        }
    }
}
