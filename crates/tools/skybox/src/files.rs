//! What a sky has of its own beside its document, decoded: the pictures and
//! the meshes it names. And, with a way to open the game's maps, all that a
//! build of it is made from.

use std::collections::BTreeMap;

use sky_edit::{Art, Panorama, Pictures, Sky};
use tags::repo::TagSource;

use crate::{Mesh, Picture, Result, Sources, bad, of};

/// The files a sky names, by their names with no ending.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Files {
    pub pictures: BTreeMap<String, Picture>,
    pub meshes: BTreeMap<String, Mesh>,
    /// What is named and is not there, or cannot be read, and why.
    pub missing: Vec<String>,
}

/// The files `sky` names, hidden layers left out: each picture's name and
/// `png`, each mesh's and `glb`.
pub fn named(sky: &Sky) -> Vec<(String, &'static str)> {
    let wants = sky.wants();
    let mut out: Vec<(String, &'static str)> = Vec::new();
    let pictures = wants.backdrop.into_iter().chain(wants.art).map(|n| (n.to_owned(), "png"));
    let meshes = sky.meshes().into_iter().map(|n| (n.to_owned(), "glb"));
    for file in pictures.chain(meshes) {
        if !out.contains(&file) {
            out.push(file);
        }
    }
    out
}

impl Files {
    fn picture(&self, name: &str) -> Result<&Picture> {
        self.pictures.get(name).ok_or_else(|| bad(format!("there is no picture {name}")))
    }

    /// What `sky` paints all round at `hour`, in so many rows, a power of
    /// two; nothing for one that paints nothing.
    pub fn painted(&self, sky: &Sky, hour: f32, rows: usize) -> Result<Option<Picture>> {
        if !sky.is_painted(hour) {
            return Ok(None);
        }
        self.with(sky, |pictures| painted(sky, hour, rows, pictures))
    }

    /// The light `sky` gives a level at `hour`.
    pub fn light(&self, sky: &Sky, hour: f32) -> Result<sky_edit::Light> {
        self.with(sky, |pictures| sky.drawn(hour, 0.0, pictures).map(|now| now.light()).map_err(|e| bad(e.to_string())))
    }

    /// `f` with the pictures `sky` names, as the document takes them.
    fn with<T>(&self, sky: &Sky, f: impl FnOnce(Pictures<'_>) -> Result<T>) -> Result<T> {
        let wants = sky.wants();
        let backdrop = match wants.backdrop {
            Some(name) => {
                let p = self.picture(name)?;
                Some(Panorama::from_rgba8(p.width as usize, p.height as usize, &p.rgba).map_err(of(name))?)
            }
            None => None,
        };
        let mut art = BTreeMap::new();
        for name in wants.art {
            let p = self.picture(name)?;
            art.insert(
                name.to_owned(),
                Art::from_rgba8(p.width as usize, p.height as usize, &p.rgba).map_err(of(name))?,
            );
        }
        f(Pictures { backdrop: backdrop.as_ref(), art: Some(&art) })
    }
}

/// [`Files::painted`] with the pictures already as the document takes them.
pub fn painted(sky: &Sky, hour: f32, rows: usize, pictures: Pictures<'_>) -> Result<Option<Picture>> {
    if !sky.is_painted(hour) {
        return Ok(None);
    }
    let now = sky.drawn(hour, 0.0, pictures).map_err(|e| bad(e.to_string()))?;
    let round = now.panorama(rows, true).map_err(|e| bad(e.to_string()))?;
    Ok(Some(Picture { width: round.width() as u32, height: round.height() as u32, rgba: round.to_rgba8() }))
}

type Opens<'a> = dyn FnMut(&str) -> Result<Box<dyn TagSource + 'a>> + 'a;

/// A sky's own files and the game's maps, each opened once.
pub struct Held<'a> {
    files: &'a Files,
    open: Box<Opens<'a>>,
    maps: BTreeMap<String, Box<dyn TagSource + 'a>>,
}

impl<'a> Held<'a> {
    pub fn new(files: &'a Files, open: impl FnMut(&str) -> Result<Box<dyn TagSource + 'a>> + 'a) -> Held<'a> {
        Held { files, open: Box::new(open), maps: BTreeMap::new() }
    }
}

impl Sources for Held<'_> {
    fn map(&mut self, map: &str) -> Result<&mut dyn TagSource> {
        if !self.maps.contains_key(map) {
            let opened = (self.open)(map)?;
            self.maps.insert(map.to_owned(), opened);
        }
        match self.maps.get_mut(map) {
            Some(source) => Ok(source.as_mut()),
            None => Err(bad(format!("{map} did not stay open"))),
        }
    }

    fn mesh(&mut self, name: &str) -> Result<Mesh> {
        self.files.meshes.get(name).cloned().ok_or_else(|| bad(format!("there is no mesh {name}")))
    }

    fn picture(&mut self, name: &str) -> Result<Picture> {
        self.files.picture(name).cloned()
    }
}
