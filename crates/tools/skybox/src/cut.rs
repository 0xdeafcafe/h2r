//! Finding what a cut names.

use std::collections::BTreeMap;
use std::sync::Arc;

use sky_edit::{GameCut, Panorama};
use tags::repo::TagKey;

use crate::{Look, Model, Picture, Result, Shape, Sources, bad, of};

/// A mesh of the map's own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub shape: Shape,
    /// Laid by its own places; plain white when there is none.
    pub picture: Option<Picture>,
}

/// A piece cut out of a sky of the game's.
#[derive(Clone, Debug, PartialEq)]
pub struct Cutout {
    /// About its own middle.
    pub shape: Shape,
    /// Where that middle is in the model it is from.
    pub middle: [f32; 3],
    pub shader: TagKey,
    pub look: Arc<Look>,
}

type Named = (String, String);

/// Finds pieces, and keeps what it has read: opening a sky, drawing it and
/// building it ask for the same ones. What an open map does not have, or has
/// and cannot be read, is kept as that; a map that did not open is asked for
/// again. A clone has all of it, and reads on by itself.
#[derive(Clone, Default)]
pub struct Cutter {
    models: BTreeMap<Named, Result<Arc<Model>>>,
    looks: BTreeMap<Named, Result<Option<Arc<Look>>>>,
    cuts: BTreeMap<GameCut, Arc<Cutout>>,
    pictures: BTreeMap<Named, Result<Arc<Picture>>>,
    meshes: BTreeMap<String, Arc<Mesh>>,
    own: BTreeMap<String, Arc<Picture>>,
    rounds: BTreeMap<String, Arc<Panorama>>,
}

impl Cutter {
    /// Forgets the map's own meshes and pictures, for when a file of one has
    /// changed. The game's do not.
    pub fn forget_own(&mut self) {
        self.meshes.clear();
        self.own.clear();
        self.rounds.clear();
    }

    /// A picture of the map's own that goes all round.
    pub(crate) fn round(&mut self, sources: &mut dyn Sources, name: &str) -> Result<Arc<Panorama>> {
        if let Some(round) = self.rounds.get(name) {
            return Ok(round.clone());
        }
        let p = sources.picture(name)?;
        let round = Panorama::from_rgba8(p.width as usize, p.height as usize, &p.rgba).map_err(of(name))?;
        let round = Arc::new(round);
        self.rounds.insert(name.to_owned(), round.clone());
        Ok(round)
    }

    /// A mesh of the map's own, about its own middle.
    pub fn mesh(&mut self, sources: &mut dyn Sources, name: &str) -> Result<Arc<Mesh>> {
        if let Some(mesh) = self.meshes.get(name) {
            return Ok(mesh.clone());
        }
        let Mesh { shape, picture } = sources.mesh(name)?;
        if shape.triangles.is_empty() {
            return Err(bad(format!("the mesh {name} has no triangles")));
        }
        let middle = shape.middle();
        let mesh = Arc::new(Mesh { shape: shape.moved(middle.map(|v| -v)), picture });
        self.meshes.insert(name.to_owned(), mesh.clone());
        Ok(mesh)
    }

    /// A picture of the map's own.
    pub fn own_picture(&mut self, sources: &mut dyn Sources, name: &str) -> Result<Arc<Picture>> {
        if let Some(picture) = self.own.get(name) {
            return Ok(picture.clone());
        }
        let picture = Arc::new(sources.picture(name)?.fitted()?);
        self.own.insert(name.to_owned(), picture.clone());
        Ok(picture)
    }

    pub fn model(&mut self, sources: &mut dyn Sources, map: &str, path: &str) -> Result<Arc<Model>> {
        let name = (map.to_owned(), path.to_owned());
        if let Some(model) = self.models.get(&name) {
            return model.clone();
        }
        let model = Model::read(sources.map(map)?, path).map(Arc::new);
        self.models.insert(name, model.clone());
        model
    }

    /// What `shader` draws in the sky; nothing when it has no pass there.
    pub fn look(&mut self, sources: &mut dyn Sources, map: &str, shader: &TagKey) -> Result<Option<Arc<Look>>> {
        let name = (map.to_owned(), shader.path.clone());
        if let Some(look) = self.looks.get(&name) {
            return look.clone();
        }
        let look = Look::read(sources.map(map)?, shader).map(|look| look.map(Arc::new));
        self.looks.insert(name, look.clone());
        look
    }

    pub fn picture(&mut self, sources: &mut dyn Sources, map: &str, bitmap: &TagKey) -> Result<Arc<Picture>> {
        let name = (map.to_owned(), bitmap.path.clone());
        if let Some(picture) = self.pictures.get(&name) {
            return picture.clone();
        }
        let picture = Picture::read(sources.map(map)?, bitmap).map(Arc::new);
        self.pictures.insert(name, picture.clone());
        picture
    }

    /// The piece `cut` names. Refused when this disc's is another.
    pub fn cut(&mut self, sources: &mut dyn Sources, cut: &GameCut) -> Result<Arc<Cutout>> {
        if let Some(out) = self.cuts.get(cut) {
            return Ok(out.clone());
        }
        let model = self.model(sources, &cut.map, &cut.model)?;
        let part = model.parts.iter().find(|p| (p.section, p.part) == (cut.section, cut.part));
        let part =
            part.ok_or_else(|| bad(format!("{} has no part {} in section {}", cut.model, cut.part, cut.section)))?;
        if part.shader.path != cut.shader {
            return Err(bad(format!(
                "part {} of section {} of {} is {}, not {}: this disc's sky is another",
                cut.part, cut.section, cut.model, part.shader.path, cut.shader
            )));
        }
        let look = self.look(sources, &cut.map, &part.shader)?;
        let look = look.ok_or_else(|| bad(format!("{} is not drawn in a sky", part.shader)))?;
        let shape = match cut.bit {
            None => part.shape.clone(),
            Some(bit) => {
                let mut bits = part.shape.bits();
                if usize::from(bit) >= bits.len() {
                    return Err(bad(format!(
                        "{} falls into {} bits, and bit {} is asked for",
                        cut.shader,
                        bits.len(),
                        bit + 1
                    )));
                }
                bits.swap_remove(usize::from(bit))
            }
        };
        let middle = shape.middle();
        let shape = shape.moved(middle.map(|v| -v));
        let out = Arc::new(Cutout { shape, middle, shader: part.shader.clone(), look });
        self.cuts.insert(cut.clone(), out.clone());
        Ok(out)
    }
}
