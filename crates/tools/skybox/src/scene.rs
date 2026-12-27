//! A document's pieces where they stand at an hour: what the preview draws,
//! what a click hits, and what a build writes.

use std::sync::Arc;

use sky_edit::{Backdrop, Cut, Sky, Stands, day};

use crate::cut::{Cutout, Cutter, Mesh};
use crate::haze::{self, Haze};
use crate::look::Laid;
use crate::picture::{Dye, Picture};
use crate::shape::{Shape, hit};
use crate::{Result, Sources};

/// What a piece is made of.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Game { map: String, cutout: Arc<Cutout> },
    Own { mesh: Arc<Mesh> },
}

/// A piece where it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// Its layer's.
    pub id: String,
    pub what: What,
    pub stands: Stands,
    pub dye: Dye,
    /// The map's own picture in place of its first.
    pub art: Option<String>,
    /// The air before it.
    pub haze: Option<Haze>,
    /// Seen from the eye, and drawn in this order.
    pub shape: Shape,
}

/// The pieces of a sky at an hour, the furthest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub pieces: Vec<Placed>,
    /// The pieces that are left out, each with why.
    pub missing: Vec<(String, String)>,
    /// What of a piece that is there is not as the document has it.
    pub notes: Vec<(String, String)>,
}

impl Placed {
    /// It is where, and as, its own sky has it, so its triangles are in an
    /// order that somebody chose.
    /// `turn` is the whole sky's, which leaves the order as it is.
    fn is_as_it_was(&self, turn: f32) -> bool {
        let What::Game { cutout, .. } = &self.what else { return false };
        let Stands { at, axes, times } = self.stands;
        let same = |a: f32, b: f32| (a - b).abs() <= 1e-4 * b.abs().max(1.0);
        let (s, c) = turn.to_radians().sin_cos();
        let [x, y, z] = cutout.middle;
        let was = [x * c - y * s, x * s + y * c, z];
        axes == sky_edit::piece::axes([turn, 0.0, 0.0])
            && times[0] == times[1]
            && times[1] == times[2]
            && (0..3).all(|i| same(at[i], was[i] * times[0]))
    }

    /// Whether it is light, added to what is behind it.
    pub fn adds(&self) -> bool {
        matches!(&self.what, What::Game { cutout, .. } if cutout.look.adds)
    }

    /// Whether its shader and its pictures are its own sky's.
    pub fn is_untouched(&self) -> bool {
        self.dye == Dye::NONE && self.art.is_none() && self.haze.is_none() && matches!(self.what, What::Game { .. })
    }

    /// What it is drawn with.
    pub fn paint(&self, cutter: &mut Cutter, sources: &mut dyn Sources) -> Result<Paint> {
        const PLAINLY: ([f32; 4], [f32; 4]) = ([1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]);
        let art = self.art.as_ref().map(|name| cutter.own_picture(sources, name)).transpose()?;
        let mut pictures: Vec<Coat> = Vec::new();
        match &self.what {
            What::Game { map, cutout } => {
                for (i, Laid { picture, across, down }) in cutout.look.pictures.iter().enumerate() {
                    let picture = match &art {
                        Some(art) if i == 0 => art.clone(),
                        _ => cutter.picture(sources, map, picture)?,
                    };
                    pictures.push(Coat { picture, across: *across, down: *down });
                }
            }
            What::Own { mesh } => {
                let own = || mesh.picture.clone().unwrap_or_else(|| Picture::plain([255; 4]));
                let picture = art.unwrap_or_else(|| Arc::new(own()));
                pictures.push(Coat { picture, across: PLAINLY.0, down: PLAINLY.1 });
            }
        }
        let adds = self.adds();
        let light = if adds { self.dye.strength } else { self.dye.strength.max(1.0) };
        Ok(Paint {
            pictures,
            adds,
            times: self.dye.tint.map(|t| (t * light).max(0.0).powf(1.0 / 2.2)),
            cover: if adds { 1.0 } else { self.dye.strength.clamp(0.0, 1.0) },
            haze: self.haze.clone(),
        })
    }
}

/// A picture and how it is laid on.
#[derive(Clone, Debug, PartialEq)]
pub struct Coat {
    pub picture: Arc<Picture>,
    pub across: [f32; 4],
    pub down: [f32; 4],
}

/// What a piece is drawn with: its pictures multiplied, in the game's bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub pictures: Vec<Coat>,
    pub adds: bool,
    pub times: [f32; 3],
    pub cover: f32,
    pub haze: Option<Haze>,
}

impl Paint {
    /// The colour at a place on the piece and how much it hides, each 0 to 1.
    pub fn at(&self, [u, v]: [f32; 2]) -> [f32; 4] {
        let mut out = [self.times[0], self.times[1], self.times[2], self.cover];
        let mut first = None;
        for laid in &self.pictures {
            let place = [&laid.across, &laid.down].map(|r| r[0] * u + r[1] * v + r[3]);
            first = first.or(Some(place));
            let s = laid.picture.sample(place);
            out = std::array::from_fn(|i| out[i] * s[i]);
        }
        let Some(haze) = &self.haze else { return out };
        let [r, g, b] = haze.before([out[0], out[1], out[2]], first.unwrap_or([u, v]), self.adds);
        [r, g, b, out[3]]
    }

    /// `behind` with the piece's colour at a place over it.
    pub fn over(&self, uv: [f32; 2], behind: [f32; 3]) -> [f32; 3] {
        let [r, g, b, a] = self.at(uv);
        let under = if self.adds { 1.0 } else { 1.0 - a };
        let mine = if self.adds { [r, g, b] } else { [r * a, g * a, b * a] };
        std::array::from_fn(|i| (behind[i] * under + mine[i]).min(1.0))
    }

    /// Whether anything of it is to be seen at a place.
    fn shows(&self, uv: [f32; 2]) -> bool {
        const LEAST: f32 = 0.08;
        let [r, g, b, a] = self.at(uv);
        if self.adds { r.max(g).max(b) > LEAST } else { a > LEAST }
    }
}

impl Scene {
    /// The pieces of `sky` at `hour`. One that cannot be found is left out
    /// and is in [`Scene::missing`].
    pub fn at(sky: &Sky, hour: f32, cutter: &mut Cutter, sources: &mut dyn Sources) -> Scene {
        let mut out = Scene::default();
        // The air is asked for only where a piece has some before it.
        let shown = |strength: &sky_edit::Number| day::at(strength, hour) > 0.0;
        let hazy = sky.pieces().any(|(layer, piece)| shown(&layer.strength) && haze::has(piece, hour));
        let round = match &sky.backdrop {
            Backdrop::Picture(picture) if hazy => cutter.round(sources, &picture.name).map(Some),
            _ => Ok(None),
        };
        let air = match &round {
            _ if !hazy => None,
            Ok(round) => Some(sky.at(hour, 0.0, round.as_deref()).map_err(|e| e.to_string())),
            Err(why) => Some(Err(why.to_string())),
        };
        for (layer, piece) in sky.pieces() {
            let strength = day::at(&layer.strength, hour);
            if strength <= 0.0 {
                continue;
            }
            let what = match &piece.from {
                Cut::Game(cut) => cutter.cut(sources, cut).map(|cutout| What::Game { map: cut.map.clone(), cutout }),
                Cut::Own { mesh } => cutter.mesh(sources, mesh).map(|mesh| What::Own { mesh }),
            };
            let what = match what {
                Ok(what) => what,
                Err(why) => {
                    out.missing.push((layer.id.clone(), why.to_string()));
                    continue;
                }
            };
            let stands = sky.stands(piece, hour);
            let made = match &what {
                What::Game { cutout, .. } => &cutout.shape,
                What::Own { mesh } => &mesh.shape,
            };
            let mut shape = made.clone();
            for p in &mut shape.points {
                p.at = stands.point(p.at);
                p.normal = stands.normal(p.normal);
            }
            let dye = Dye { tint: day::at(&layer.tint, hour), strength };
            let laid = match &what {
                What::Game { cutout, .. } => cutout.look.pictures.first().cloned(),
                What::Own { .. } => None,
            };
            let mut note = |why: String| out.notes.push((layer.id.clone(), why));
            let haze = match &air {
                Some(Ok(now)) if haze::has(piece, hour) => {
                    let place = |uv: [f32; 2]| laid.as_ref().map_or(uv, |laid| laid.place(uv));
                    let (haze, why) = Haze::of(piece, hour, now, &shape, place);
                    if let Some(why) = why {
                        note(format!("there is no more haze at its foot: {why}"));
                    }
                    Some(haze)
                }
                Some(Err(why)) if haze::has(piece, hour) => {
                    note(format!("there is no haze before it: {why}"));
                    None
                }
                _ => None,
            };
            let art = piece.art.clone();
            let mut placed = Placed { id: layer.id.clone(), what, stands, dye, art, haze, shape };
            if !placed.is_as_it_was(sky.turn) {
                placed.shape.sort_far_first();
            }
            out.pieces.push(placed);
        }
        out
    }

    /// The pieces that are to be seen the way `way` from the eye, the
    /// nearest first, each with how far off it is there. `paints` are the
    /// pieces' own, in their order.
    pub fn hits(&self, paints: &[Paint], way: [f32; 3]) -> Vec<(usize, f32)> {
        self.hits_from([0.0; 3], paints, way)
    }

    /// [`Scene::hits`] from somewhere else.
    pub fn hits_from(&self, from: [f32; 3], paints: &[Paint], way: [f32; 3]) -> Vec<(usize, f32)> {
        let mut out = Vec::new();
        for (i, (piece, paint)) in self.pieces.iter().zip(paints).enumerate().rev() {
            let nearest = piece
                .shape
                .triangles
                .iter()
                .filter_map(|&t| {
                    let corners = piece
                        .shape
                        .corners(t)
                        .map(|p| crate::Point { at: std::array::from_fn(|k| p.at[k] - from[k]), ..*p });
                    let (far, uv) = hit([&corners[0], &corners[1], &corners[2]], way)?;
                    paint.shows(uv).then_some(far)
                })
                .reduce(f32::min);
            if let Some(far) = nearest {
                out.push((i, far));
            }
        }
        out
    }
}
