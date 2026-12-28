//! A sky as it is seen from outside of it, and by itself from the level
//! (docs/apps/studio/design/skybox.md, "The picture"): pictures Studio draws
//! without the renderer, for the corner of the Skybox screen, its Open window
//! and a level whose own picture is still on its way.
//!
//! From outside, the paint is on the far half of a ball round the level's
//! eye, as far off as the furthest piece, and the pieces stand in it.

use std::borrow::Cow;
use std::sync::Arc;

use sky_edit::{Kind, Layer, Sky, angles, way};
use skybox::{Camera, Canvas, Scene, Shape, draw};
use starter_map::sky::shown as display;

use super::App;
use super::map_pack::Picture;
use super::sky_scene::Shown;
use super::sky_screen::{Outsides, same_face};
use super::sky_shelf::{picture_of, tile_of};

/// A transparent texel on the border, independent of fading the whole layer.
fn clear_edge(picture: &skybox::Picture) -> bool {
    let (w, h) = (picture.width as usize, picture.height as usize);
    if w == 0 || h == 0 || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(picture.rgba.len()) {
        return false;
    }
    let clear = |x: usize, y: usize| picture.rgba[(y * w + x) * 4 + 3] == 0;
    (0..w).any(|x| clear(x, 0) || clear(x, h - 1)) || (1..h - 1).any(|y| clear(0, y) || clear(w - 1, y))
}

/// Degrees from the left of a picture from outside to its right.
const ACROSS: f32 = 50.0;
/// The ball round a sky with nothing but paint in it, in units.
const LEAST: f32 = 60.0;
/// Behind the ball.
const DARK: [f32; 3] = [0.07, 0.075, 0.09];
/// How much of the paint is left under the horizon.
const UNDER: f32 = 0.35;
/// Rows of the paint: at rest, and while something is dragged.
const ROWS: [usize; 2] = [256, 128];
/// A layer's small picture.
const FACE: [usize; 2] = [104, 64];

/// A picture from outside, and where it is from.
#[derive(Clone, Debug)]
pub struct Outside {
    pub camera: Camera,
    pub radius: f32,
    pub size: [usize; 2],
    pub picture: Arc<Picture>,
    /// What is not in it, a line each.
    pub notes: Vec<String>,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The camera that looks at the middle of a ball of `radius` from
/// `orbit[0]` round and `orbit[1]` up, `far` of its radii off.
pub fn camera(orbit: [f32; 2], far: f32, radius: f32) -> Camera {
    let [round, up] = [orbit[0], orbit[1].clamp(-89.0, 89.0)];
    Camera { eye: way(round, up).map(|v| v * far * radius), azimuth: round + 180.0, up: -up, across: ACROSS }
}

/// Which way from the ball's middle the far side of it is that a look from
/// `eye` along `to` meets; nothing for one that goes past it.
pub fn onto(eye: [f32; 3], to: [f32; 3], radius: f32) -> Option<[f32; 3]> {
    let along = dot(eye, to);
    let inside = along * along - dot(eye, eye) + radius * radius;
    let far = -along + inside.max(0.0).sqrt();
    (inside >= 0.0 && far > 0.0).then(|| std::array::from_fn(|i| (eye[i] + to[i] * far) / radius))
}

/// How far off the furthest of `shown` is, for the ball round it.
pub fn reach(shown: &Shown) -> f32 {
    let points = shown.scene.pieces.iter().flat_map(|p| &p.shape.points);
    points.map(|p| dot(p.at, p.at)).fold(0.0, f32::max).sqrt().max(LEAST) * 1.02
}

/// The shape with what stands between `eye` and the middle left out, when
/// it goes all round: a dome is looked into.
pub(crate) fn opened(shape: &Shape, eye: [f32; 3]) -> Cow<'_, Shape> {
    let middle = shape.middle();
    let round = shape.points.iter().map(|p| (0..3).map(|i| (p.at[i] - middle[i]).powi(2)).sum::<f32>()).fold(0.0, f32::max).sqrt();
    if dot(middle, middle).sqrt() >= round * 0.8 {
        return Cow::Borrowed(shape);
    }
    let behind = |t: &[u32; 3]| dot(shape.corners(*t).iter().fold([0.0; 3], |sum, p| std::array::from_fn(|i| sum[i] + p.at[i])), eye) <= 0.0;
    Cow::Owned(shape.only(shape.triangles.iter().copied().filter(behind)))
}

/// A sky from `camera`, in a ball of `radius`. `alone`: only that piece is
/// bright.
pub fn draw_outside(paint: &skybox::Picture, shown: &Shown, camera: &Camera, radius: f32, [w, h]: [usize; 2], alone: Option<&str>) -> Canvas {
    let mut canvas = Canvas::new(w, h, DARK);
    let much = if alone.is_some() { 0.25 } else { 1.0 };
    canvas.backdrop(camera, |to| match onto(camera.eye, to, radius) {
        None => DARK,
        Some(at) => {
            let k = much * if at[2] < 0.0 { UNDER } else { 1.0 };
            let c = draw::towards(paint, at);
            std::array::from_fn(|i| DARK[i] + (c[i] - DARK[i]) * k)
        }
    });
    for (piece, paint) in shown.scene.pieces.iter().zip(&shown.paints) {
        if alone.is_none_or(|id| id == piece.id) {
            canvas.shape(camera, &opened(&piece.shape, camera.eye), paint);
        }
    }
    canvas
}

/// All that is painted of `sky` at `hour`, once round.
pub fn paint_of(sky: &Sky, hour: f32, pictures: sky_edit::Pictures<'_>, rows: usize) -> Result<skybox::Picture, String> {
    let paint = sky.drawn(hour, 0.0, pictures).and_then(|now| now.panorama(rows, true)).map_err(|e| e.to_string())?;
    Ok(skybox::Picture { width: paint.width() as u32, height: paint.height() as u32, rgba: paint.to_rgba8() })
}

/// A small picture of a layer that is painted, by itself and with nothing to
/// hide it.
fn face(sky: &Sky, layer: &Layer, pictures: sky_edit::Pictures<'_>) -> Option<Picture> {
    let kind = &layer.kind;
    let hour = if matches!(kind, Kind::Clouds(_) | Kind::Far(_)) { 12.0 } else { 0.0 };
    let body = matches!(kind, Kind::Moon(_) | Kind::Planet(_));
    let alone = Sky { layers: vec![Layer { hidden: false, ..layer.clone() }], horizon: !body, fog: Vec::new(), ..sky.clone() };
    let [round, up] = match (alone.way_to(&layer.id, hour), kind) {
        (Some(to), _) => angles(to),
        (None, Kind::Ring(ring)) => [ring.azimuth + sky.turn, 35.0],
        (None, Kind::Far(_)) => [180.0, 6.0],
        (None, _) => [180.0, 45.0],
    };
    let across = match kind {
        Kind::Moon(orb) | Kind::Planet(orb) => sky_edit::day::at(&orb.size, hour).max(0.2) * 1.9,
        Kind::Stars(_) => 30.0,
        Kind::Far(_) => 60.0,
        _ => 90.0,
    };
    let camera = Camera { eye: [0.0; 3], azimuth: round, up, across };
    let now = alone.drawn(hour, 0.0, pictures).ok()?;
    let mut canvas = Canvas::new(FACE[0], FACE[1], [0.0; 3]);
    canvas.backdrop(&camera, |to| now.colour_without_sun(to).map(display));
    Some(picture_of(&canvas))
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The paint of the level's own sky at the hour it stands at, made again
    /// only when it changed.
    fn sky_paint(&mut self, rows: usize) -> Result<Arc<skybox::Picture>, String> {
        let hour = self.sky_hour_drawn();
        let mut sky = self.level_sky().cloned().ok_or(super::environment::level_sky::NONE)?;
        sky.layers.retain(|l| !matches!(l.kind, Kind::Piece(_)));
        let made = &self.sky_screen.outsides;
        if let Some((_, _, _, paint)) = made.paint.as_ref().filter(|p| p.0 == sky && p.1 == hour && p.2 >= rows) {
            return Ok(Arc::clone(paint));
        }
        let loaded = Arc::clone(self.pairing.environment.own.loaded());
        let paint = Arc::new(paint_of(&sky, hour, loaded.pictures(), rows)?);
        self.sky_screen.outsides.paint = Some((sky, hour, rows, Arc::clone(&paint)));
        Ok(paint)
    }

    /// The level's own sky from outside of it, `size` in pixels. `quick`: it
    /// is dragged, and the next one is wanted at once.
    pub fn sky_outside(&mut self, size: [usize; 2], quick: bool) -> Result<Arc<Outside>, String> {
        let paint = self.sky_paint(ROWS[usize::from(quick)])?;
        // A sky whose pieces cannot be cut is painted all the same.
        let (shown, trouble) = match self.sky_seen() {
            Ok(shown) => (shown, None),
            Err(why) => (Arc::default(), Some(why)),
        };
        let radius = reach(&shown);
        let camera = camera(self.sky_screen.orbit, self.sky_screen.far, radius);
        let Outsides { last, .. } = &self.sky_screen.outsides;
        if let Some((of, by, out)) = last
            && Arc::ptr_eq(of, &paint)
            && same(by, &shown)
            && out.camera == camera
            && out.size == size
        {
            return Ok(Arc::clone(out));
        }
        let canvas = draw_outside(&paint, &shown, &camera, radius, size, None);
        let mut notes: Vec<String> = shown.scene.missing.iter().map(|(id, why)| format!("{}: {why}", super::pools::words(id))).collect();
        notes.extend(trouble);
        let out = Arc::new(Outside { camera, radius, size, picture: Arc::new(picture_of(&canvas)), notes });
        self.sky_screen.outsides.last = Some((paint, shown, Arc::clone(&out)));
        Ok(out)
    }

    /// The level's own sky from its own eye with no level in it, for a level
    /// that has no picture yet.
    pub fn sky_by_itself(&mut self, camera: &Camera, size: [usize; 2]) -> Result<Arc<Picture>, String> {
        let paint = self.sky_paint(ROWS[0])?;
        let shown = self.sky_seen().unwrap_or_default();
        if let Some((of, by, from, picture)) = &self.sky_screen.outsides.alone
            && Arc::ptr_eq(of, &paint)
            && same(by, &shown)
            && from == camera
            && [picture.width as usize, picture.height as usize] == size
        {
            return Ok(Arc::clone(picture));
        }
        let picture = Arc::new(from_the_eye(&paint, &shown, camera, size));
        self.sky_screen.outsides.alone = Some((paint, shown, *camera, Arc::clone(&picture)));
        Ok(picture)
    }

    /// The original pictures behind this layer, before thumbnail rendering.
    pub(crate) fn sky_picture_sizes(&mut self, layer: &Layer) -> String {
        match &layer.kind {
            Kind::Piece(_) => {
                let Ok(shown) = self.sky_seen() else { return String::new() };
                let Some(n) = shown.scene.pieces.iter().position(|p| p.id == layer.id) else { return String::new() };
                let mut sizes = super::sky_shelf::picture_sizes(&super::sky_shelf::dimensions(&shown, n));
                if shown.paints.get(n).is_some_and(|p| !p.adds && p.pictures.iter().any(|coat| clear_edge(&coat.picture))) {
                    sizes.push_str(", clear edge");
                }
                sizes
            }
            Kind::Moon(orb) | Kind::Planet(orb) => {
                let pictures = &self.pairing.environment.own.loaded().art;
                orb.art.as_ref().and_then(|name| pictures.get(name))
                    .map(|art| format!("{} by {}", art.width(), art.height())).unwrap_or_default()
            }
            _ => String::new(),
        }
    }

    /// A small picture of the layer `id` as it is now, and the name it goes
    /// by where the window keeps its pictures. Made again when its look
    /// changes, and not while it is dragged.
    pub fn sky_small_picture(&mut self, id: &str) -> Option<(String, Arc<Picture>)> {
        // The mark after it: no name begins with another's key.
        let key = format!("sky-face-{id}#");
        let layer = self.level_sky()?.layer(id)?.clone();
        let held = self.sky_holds();
        if let Some((_, face)) = self.sky_screen.outsides.faces.get(id).filter(|(was, _)| held || same_face(was, &layer)) {
            return Some((key, Arc::clone(face)));
        }
        let made = if matches!(layer.kind, Kind::Piece(_)) {
            let shown = self.sky_seen().ok()?;
            let at = shown.scene.pieces.iter().position(|p| p.id == id)?;
            tile_of(&Shown { scene: Scene { pieces: vec![shown.scene.pieces[at].clone()], ..Scene::default() }, paints: vec![shown.paints[at].clone()], ..Shown::default() })?
        } else {
            let loaded = Arc::clone(self.pairing.environment.own.loaded());
            face(self.level_sky()?, &layer, loaded.pictures())?
        };
        let made = Arc::new(made);
        self.sky_screen.outsides.faces.insert(id.to_owned(), (layer, Arc::clone(&made)));
        Some((key, made))
    }
}

/// Whether they are the same pieces: most often they are the same ones.
fn same(a: &Arc<Shown>, b: &Arc<Shown>) -> bool {
    Arc::ptr_eq(a, b) || a.scene == b.scene
}

/// A sky from the level's own eye.
pub fn from_the_eye(paint: &skybox::Picture, shown: &Shown, camera: &Camera, [w, h]: [usize; 2]) -> Picture {
    let mut canvas = Canvas::new(w, h, [0.0; 3]);
    canvas.backdrop(camera, |to| draw::towards(paint, to));
    canvas.scene(camera, &shown.scene, &shown.paints);
    picture_of(&canvas)
}

#[cfg(test)]
mod tests {
    use sky_edit::apart;

    use super::*;

    #[test]
    fn an_open_middle_is_not_a_clear_edge() {
        let mut picture = skybox::Picture { width: 3, height: 3, rgba: vec![255; 36] };
        picture.rgba[19] = 0;
        assert!(!clear_edge(&picture));
        picture.rgba[15] = 0;
        assert!(clear_edge(&picture));
    }

    #[test]
    fn the_far_side_of_the_ball_is_what_a_look_from_outside_meets() {
        let camera = camera([90.0, 0.0], 3.0, 100.0);
        assert!((camera.eye[1] - 300.0).abs() < 1e-3, "west of it: {:?}", camera.eye);
        let to = onto(camera.eye, camera.way([50.0, 50.0], [100, 100]), 100.0).unwrap();
        assert!(apart(to, way(270.0, 0.0)) < 0.1, "through the middle to the east side: {to:?}");
        assert_eq!(onto(camera.eye, way(90.0, 0.0), 100.0), None, "away from it");
        assert_eq!(onto(camera.eye, way(180.0, 0.0), 100.0), None, "past it");
    }

    #[test]
    fn a_ball_with_only_paint_in_it_has_a_size() {
        assert!(reach(&Shown::default()) >= LEAST);
    }

    #[test]
    fn the_paint_is_in_the_ball_and_dark_is_round_it() {
        let paint = skybox::Picture::plain([200, 100, 50, 255]);
        let camera = camera([0.0, 20.0], 3.0, 100.0);
        let canvas = draw_outside(&paint, &Shown::default(), &camera, 100.0, [64, 64], None);
        assert_eq!(canvas.pixels[0], DARK, "a corner");
        let up = canvas.pixels[20 * 64 + 32];
        assert!(up[0] > 0.5 && up[0] > up[2], "{up:?}");
    }

    #[test]
    fn every_kind_that_is_painted_has_a_small_picture_with_something_in_it() {
        let sky = Sky::default();
        let kinds = [
            Kind::Moon(sky_edit::Orb::new(sky_edit::Place::At { azimuth: 0.0.into(), up: 30.0.into() }, 6.0)),
            Kind::Stars(sky_edit::Stars::default()),
            Kind::Ring(sky_edit::Ring::default()),
            Kind::Clouds(sky_edit::Clouds::default()),
            Kind::Far(sky_edit::Far::default()),
        ];
        for kind in kinds {
            let layer = Layer::new("one", kind);
            let made = face(&sky, &layer, sky_edit::Pictures::default()).unwrap();
            assert_eq!([made.width as usize, made.height as usize], FACE);
            assert!(made.rgba.chunks(4).any(|p| p[..3] != made.rgba[..3]), "{:?} is one colour", layer.kind);
        }
    }
}
