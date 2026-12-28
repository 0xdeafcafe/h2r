//! A building of single pieces, and the piece in hand, as models the picture
//! draws, and a piece's card.

use std::collections::BTreeMap;
use std::sync::Arc;

use building_chunks::card::Card;
use building_chunks::{Mass, Skin, outline};
use building_kit::Corner;
use building_kit::geom::Transform;
use building_rooms::Way;
use level_read::rooms::Pieces;
use native_render::gpu::Image;
use native_render::model::{Model, ModelDraw, ModelVertex, NodeMatrix};
use native_render::world::Aabb;
use scenario_edit::geometry::Vec3;
use scenario_edit::native_view::NativeModel;
use scenario_edit::native_view::preview::Piece;

use super::super::job::Shown;
use super::super::{CARD, picture};
use super::InRooms;
use crate::app::world_tool::BuildingView;

/// What was drawn last, and what it was drawn of.
#[derive(Default)]
pub(super) struct Drawn {
    whole: Option<(Arc<InRooms>, BuildingView, usize, Option<Arc<Piece>>)>,
    piece: Option<(Arc<InRooms>, Way, Option<Arc<Piece>>)>,
    lines: Vec<[Vec3; 2]>,
    /// More of the materials have a picture.
    pub(super) is_stale: bool,
}

impl Drawn {
    pub(super) fn lines(&self) -> &[[Vec3; 2]] {
        if self.piece.is_some() { &self.lines } else { &[] }
    }

    pub(super) fn get(
        &mut self,
        hand: &Arc<InRooms>,
        view: BuildingView,
        floor: usize,
        way: Option<&Way>,
        images: &BTreeMap<String, Image>,
    ) -> [Option<Arc<Piece>>; 2] {
        if std::mem::take(&mut self.is_stale) {
            (self.whole, self.piece) = (None, None);
        }
        let is_same = |had: &(Arc<InRooms>, BuildingView, usize, Option<Arc<Piece>>)| {
            Arc::ptr_eq(&had.0, hand) && had.1 == view && (had.2 == floor || view == BuildingView::Outside)
        };
        if !self.whole.as_ref().is_some_and(is_same) {
            self.whole = Some((hand.clone(), view, floor, whole(hand, view, floor, images)));
        }
        let is_same = |had: &(Arc<InRooms>, Way, _)| Arc::ptr_eq(&had.0, hand) && Some(&had.1) == way;
        if !self.piece.as_ref().is_some_and(is_same) {
            self.piece = way.map(|way| (hand.clone(), way.clone(), one(hand, way, images)));
            self.lines = way.and_then(|way| lines(hand, way)).unwrap_or_default();
        }
        [self.whole.as_ref().and_then(|w| w.3.clone()), self.piece.as_ref().and_then(|p| p.2.clone())]
    }
}

/// The pieces that are shown, as one model with its middle over 0,0.
fn whole(hand: &InRooms, view: BuildingView, floor: usize, images: &BTreeMap<String, Image>) -> Option<Arc<Piece>> {
    let mut shown: BTreeMap<u32, bool> = BTreeMap::new();
    let body = &hand.body;
    let faces = body.mass.skins.iter().zip(&body.piece);
    let own: Vec<(u16, [Corner; 3])> = faces
        .filter(|(_, piece)| *shown.entry(**piece).or_insert_with(|| hand.shows(**piece, view, floor)))
        .map(|(skin, _)| (skin.material, skin.corners))
        .collect();
    let names: Vec<&str> = body.materials.iter().map(|m| m.name.as_str()).collect();
    model(hand, own, &names, images)
}

/// The piece in hand where it would go.
fn one(hand: &InRooms, way: &Way, images: &BTreeMap<String, Image>) -> Option<Arc<Piece>> {
    let module = hand.pieces.library.module(&way.module)?;
    let own = faces(module, &way.at);
    let names: Vec<&str> = module.materials.iter().map(|m| m.name.as_str()).collect();
    model(hand, own, &names, images)
}

/// Its edges, for the line round it.
fn lines(hand: &InRooms, way: &Way) -> Option<Vec<[Vec3; 2]>> {
    const MOST: usize = 240;
    let module = hand.pieces.library.module(&way.module)?;
    let skins = faces(module, &way.at).into_iter().map(|(material, corners)| Skin { corners, material, object: None });
    let mass = Mass { skins: skins.collect(), ..Mass::default() };
    Some(outline(&mass, MOST).into_iter().map(|ends| ends.map(|p| hand.frame.point(p))).collect())
}

/// A piece's faces where it stands, glowing strips unlit.
fn faces(module: &building_kit::Module, at: &Transform) -> Vec<(u16, [Corner; 3])> {
    let all = module.faces.iter().enumerate();
    all.map(|(i, face)| {
        let corner = |c: Corner| Corner { position: at.point(c.position), normal: at.vector(c.normal), uv: c.uv };
        let [a, b, c] = face.corners.map(corner);
        let material = module.unlit.get(&(i as u32)).unwrap_or(&face.material);
        (*material, if at.mirror { [a, c, b] } else { [a, b, c] })
    })
    .collect()
}

fn model(hand: &InRooms, mut own: Vec<(u16, [Corner; 3])>, names: &[&str], images: &BTreeMap<String, Image>) -> Option<Arc<Piece>> {
    if own.is_empty() {
        return None;
    }
    own.sort_by_key(|(material, _)| *material);
    let mut out = Model { inverse_binds: vec![NodeMatrix::IDENTITY], ..Model::default() };
    let (mut low, mut high): (Vec3, Vec3) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    let mut looks: Vec<u16> = Vec::new();
    for (material, corners) in own {
        if looks.last() != Some(&material) {
            looks.push(material);
            out.draws.push(ModelDraw { material, first_index: out.indices.len() as u32, index_count: 0 });
        }
        for c in corners {
            let position = hand.frame.point(c.position);
            for k in 0..3 {
                (low[k], high[k]) = (low[k].min(position[k]), high[k].max(position[k]));
            }
            out.indices.push(out.vertices.len() as u32);
            out.vertices.push(ModelVertex {
                position,
                uv: c.uv,
                normal: hand.frame.vector(c.normal),
                nodes: [0; 4],
                weights: std::array::from_fn(|n| f32::from(n == 0)),
            });
        }
        if let Some(draw) = out.draws.last_mut() {
            draw.index_count += 3;
        }
    }
    out.bounds = Some(Aabb { min: low, max: high });
    let mut native = NativeModel::of_model(map::TagId(0), out);
    let mut untextured = Vec::new();
    for material in looks {
        match names.get(usize::from(material)).and_then(|name| images.get(*name)) {
            Some(image) => native = native.with_base(material, image.clone()),
            None => untextured.push(material),
        }
    }
    Some(Arc::new(Piece {
        model: native,
        mode: map::TagId(0),
        untextured,
        picked: Vec::new(),
        left_off: Vec::new(),
        skeleton: Vec::new(),
        node_names: Vec::new(),
    }))
}

/// A kind of piece by itself.
pub(super) fn card(pieces: &Pieces, kind: usize) -> Shown {
    let library = &pieces.library;
    let module = library.modules.get(library.kinds.get(kind)?.first)?;
    let up = Transform { offset: [0.0, 0.0, -module.bounds[0][2]], ..Transform::default() };
    let skins = faces(module, &up).into_iter().map(|(material, corners)| Skin { corners, material, object: None });
    let mass = Mass { skins: skins.collect(), ..Mass::default() };
    let colours: Vec<_> = module.materials.iter().map(|m| pieces.colours.get(&m.name).copied()).collect();
    // From before its wider side.
    let [x, y, _] = module.size();
    let front = if x >= y { [0.0, 1.0] } else { [1.0, 0.0] };
    picture(CARD, &Card { mass: &mass, front, colours: &colours }.standing(CARD))
}
