//! What a look carries, in the picture: the turret on the point it is
//! fitted to, and what the turret carries itself. Each thing is read once
//! as it stands on its own point ([`attach::hung`]) and kept with the
//! model, so a pose or another look only places it.

use std::sync::Arc;

use map::TagId;
use scenario_edit::native_view::posed_nodes;
use scenario_edit::native_view::preview::{self, Matrix, Piece};
use tags::object::Context;

use super::{Framing, Setup, tag_api};
use crate::app::anim::{player, sphere_of};
use crate::app::art_reads::is_reading;
use crate::app::tag_browse::ShownMap;
use crate::app::{App, attach};

/// A thing's pieces, placed from the point it hangs on, each with its
/// points that stand out furthest.
pub(super) type Pieces = Vec<(Arc<Piece>, Matrix, Arc<[[f32; 3]]>)>;
/// Those with what was said of them.
pub(super) type Hung = (Pieces, Vec<String>);
type Bounds = ([f32; 3], [f32; 3]);

/// One piece of what is carried, where it is in the picture.
pub struct Thing {
    /// The point of the model it is fitted to.
    pub marker: String,
    pub piece: Arc<Piece>,
    /// Where it stands, at rest.
    pub place: Matrix,
    pub nodes: Vec<Matrix>,
    pub sphere: ([f32; 3], f32),
}

/// What the picture shows beside the model: the things, and the box they
/// and the model take while it rests, with the points that stand out.
pub(super) struct Carried {
    pub things: Vec<Thing>,
    pub bounds: Bounds,
    pub reach: Vec<[f32; 3]>,
}

impl App {
    /// What the look of `setup` carries, on `body` posed as `nodes`. What
    /// cannot be drawn is said in `notes`.
    pub(super) fn model_carried(&mut self, setup: &Setup, body: &Piece, nodes: &[Matrix], (bounds, reach): &Framing, notes: &mut Vec<String>) -> Result<Carried, String> {
        let mut out = Carried { things: Vec::new(), bounds: *bounds, reach: reach.to_vec() };
        if !self.model_view.state.fitted {
            return Ok(out);
        }
        let state = &self.model_view.state;
        let hurt = (state.show_damage && !state.blows.is_empty()).then(|| self.model_hurt_of(setup).ok()).flatten();
        let off = |marker: &str| hurt.as_ref().is_some_and(|(_, h)| h.broken_off(marker));
        let look = setup.variant.and_then(|v| setup.variants.get(v));
        for o in look.iter().flat_map(|v| &v.objects) {
            let Some(object) = o.object.as_deref().filter(|_| !off(&o.marker)) else { continue };
            let point = self.model_view.source.as_ref().and_then(|s| s.markers.iter().find(|m| m.name == o.marker));
            let (at, rest) = match point {
                Some(m) => (preview::posed_marker_frame(m, nodes), preview::marker_frame(body, m)),
                None if o.marker.is_empty() => (Matrix::IDENTITY, Matrix::IDENTITY),
                None => {
                    notes.push(format!("{} is not drawn: the model has no point {}", short(object), o.marker));
                    continue;
                }
            };
            let pieces = match self.model_hung(object, &o.child_marker, notes) {
                Ok(pieces) => pieces,
                Err(why) if is_reading(&why) => return Err(why),
                Err(why) => {
                    notes.push(format!("{} is not drawn: {why}", short(object)));
                    continue;
                }
            };
            for (piece, place, reach) in pieces {
                let stands = at.compose(&place);
                let Ok(nodes) = posed_nodes(&piece.skeleton, &player::rest(piece.skeleton.len()), &stands) else { continue };
                let rests = rest.compose(&place);
                if let Some(b) = preview::placed_bounds(&[(&*piece, rests)]) {
                    out.bounds = around(out.bounds, b);
                    out.reach.extend(reach.iter().map(|&p| rests.point(p)));
                }
                let sphere = sphere_of(preview::posed_bounds(&piece, &nodes));
                out.things.push(Thing { marker: o.marker.clone(), piece, place: stands, nodes, sphere });
            }
        }
        Ok(out)
    }

    /// `object`, a tag as `group:name`, as it stands on its point `child`.
    fn model_hung(&mut self, object: &str, child: &str, notes: &mut Vec<String>) -> Result<Pieces, String> {
        let key = (object.to_owned(), child.to_owned());
        let source = self.model_view.source.as_ref().ok_or("no model read")?;
        if let Some((kept, said)) = source.hung.get(&key) {
            notes.extend_from_slice(said);
            return kept.clone();
        }
        let mut said = Vec::new();
        let read = self.read_hung(object, child, &mut said);
        if read.as_ref().is_err_and(|why| is_reading(why)) {
            return read;
        }
        notes.extend_from_slice(&said);
        if let Some(source) = self.model_view.source.as_mut() {
            source.hung.insert(key, (read.clone(), said));
        }
        read
    }

    fn read_hung(&mut self, object: &str, child: &str, notes: &mut Vec<String>) -> Result<Pieces, String> {
        let id: TagId = tag_api::find_tag(self.shown_tags(), object).ok_or("this level does not have it")?;
        #[cfg(feature = "native")]
        if self.reads_kept_aside() {
            let (pieces, said) = self.model_hung_aside(id, child)?;
            notes.extend(said);
            return Ok(pieces);
        }
        let shown = self.painted_shown_map()?;
        let (pieces, said) = self.disc().read(("model thing", u64::from(id.0)), || hang(shown, id, child))?;
        notes.extend(said);
        Ok(pieces)
    }
}

/// The thing `id` as it hangs on its point `child`.
pub(super) fn hang(shown: ShownMap, id: TagId, child: &str) -> Result<Hung, String> {
    crate::perf::reads_files("a thing a model carries");
    let mut said = Vec::new();
    let (mut map, mut files) = shown.open()?;
    let ctx = Context::read(&mut map).map_err(|e| format!("the map's tags: {e}"))?;
    let pieces = attach::hung(&mut map, &ctx, &mut files, id, child, (Matrix::IDENTITY, 1), &mut said)?;
    let kept = |(piece, at): (Piece, Matrix)| {
        let reach = piece.reach().into();
        (Arc::new(piece), at, reach)
    };
    Ok((pieces.into_iter().map(kept).collect(), said))
}

fn short(object: &str) -> &str {
    object.rsplit(['\\', ':']).next().unwrap_or(object)
}

/// The box around two.
fn around(a: Bounds, b: Bounds) -> Bounds {
    (std::array::from_fn(|k| a.0[k].min(b.0[k])), std::array::from_fn(|k| a.1[k].max(b.1[k])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thing_is_named_without_its_folders() {
        assert_eq!(short(r"vehi:objects\warthog\chaingun"), "chaingun");
        assert_eq!(short("vehi:gauss"), "gauss");
    }

    #[test]
    fn a_box_takes_in_what_stands_out_of_it() {
        let hull = ([-1.0, -1.0, 0.0], [1.0, 1.0, 1.0]);
        let gun = ([-0.2, -0.2, 0.8], [0.4, 0.2, 1.6]);
        assert_eq!(around(hull, gun), ([-1.0, -1.0, 0.0], [1.0, 1.0, 1.6]));
    }
}
