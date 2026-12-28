//! The models of people and things of the open level before they are in it,
//! under the names of the native build's (`app/piece_models.rs`). A page
//! reads only the open level, so a thing of another map has none here.

use std::sync::Arc;

use scenario_edit::native_view::preview::{self, Piece};
use tags::defs::parse_fourcc;
use tags::object::Context;
use tags::repo::TagKey;

use super::App;
use super::art_reads::is_reading;
use super::tag_api::find_key;

/// Models held: a cinematic's cast, and a few more.
const HELD: usize = 12;

/// A piece's model, as far as it is read.
#[derive(Clone)]
pub(crate) enum Model {
    Reading,
    Ready(Arc<Piece>),
    /// It has none, and why.
    None(String),
}

#[derive(Default)]
pub(crate) struct PieceModels {
    /// The last asked for last. The level that goes takes them with it.
    models: Vec<(String, Result<Arc<Piece>, String>)>,
}

impl App {
    /// Half the longer side of piece `id`'s model across the floor, once it
    /// is read.
    pub(crate) fn piece_reach(&self, id: &str) -> Option<f32> {
        let (_, model) = self.piece_models.models.iter().find(|(of, _)| of.eq_ignore_ascii_case(id))?;
        let (min, max) = model.as_ref().ok()?.bounds()?;
        Some(0.5 * (max[0] - min[0]).max(max[1] - min[1]))
    }

    /// The model of piece `id` (`tag:<group>:<path>`), read from the disc the
    /// first time it is wanted.
    pub(crate) fn piece_model(&mut self, id: &str) -> Model {
        let held = &mut self.piece_models.models;
        let read = match held.iter().position(|(of, _)| of == id) {
            Some(at) => held.remove(at).1,
            None => match self.read_piece(id) {
                Err(why) if is_reading(&why) => return Model::Reading,
                read => read.map(Arc::new),
            },
        };
        let held = &mut self.piece_models.models;
        if held.len() >= HELD {
            held.remove(0);
        }
        held.push((id.to_owned(), read.clone()));
        match read {
            Ok(piece) => Model::Ready(piece),
            Err(why) => Model::None(why),
        }
    }

    fn read_piece(&self, id: &str) -> Result<Piece, String> {
        let tag = id.strip_prefix("tag:").ok_or("it is not a tag")?;
        let (group, path) = tag.split_once(':').and_then(|(g, p)| Some((parse_fourcc(g)?, p.replace('/', "\\")))).ok_or("it is not a tag")?;
        let object = find_key(self.shown_tags(), &TagKey::new(group, &path)).ok_or("the open level does not have it")?;
        let disc = self.disc();
        let piece = disc.read(("piece", u64::from(object.0)), || {
            let (mut map, mut files) = self.shown_map()?.open()?;
            let ctx = Context::read(&mut map).map_err(|e| format!("the map's tags: {e}"))?;
            preview::object(&mut map, &ctx, &mut files, object, None)
        })?;
        match piece.bounds() {
            Some(_) => Ok(piece),
            None => Err("its model has no vertices".to_owned()),
        }
    }
}
