//! The level's pictures before anybody recoloured them.
//!
//! A level opened off the disc has them. A map that lies loose may be one a
//! build wrote, whose pictures have their recolour in them and say nothing
//! of it: the disc's map of the same name has those, when a disc is at hand.

use std::fs::File;
use std::io::{BufReader, Read, Seek};

use assets::ResourceFiles;
use editor_core::MapSource as Whole;
use map::{Map, TagId, TagQuery};
use scenario_edit::MapSource;

use crate::app::App;
use crate::app::halo2_disc::source_disc;
use crate::app::map_pack::Picture;
use crate::app::flat_picture::bitmap_picture;

/// Where the level's pictures are read from.
pub(super) struct Origin {
    /// The level that is open.
    pub open: MapSource,
    /// Its name, as the disc has it.
    pub name: String,
    /// All of the disc, when one is at hand.
    pub whole: Option<Whole>,
    /// It is a file of its own, not in the disc or a copy of it.
    loose: bool,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(super) fn pictures_from(&self) -> Option<Origin> {
        let open = self.session.source()?.clone();
        let loose = open.region.is_none() && source_disc(&Whole::Loose(open.path.clone())).is_none();
        let name = self.session.map_name()?.to_owned();
        Some(Origin { open, name, whole: self.whole_disc(), loose })
    }
}

/// The disc's own map of the level.
pub(super) struct Disc {
    map: Map<BufReader<File>>,
    files: ResourceFiles,
}

impl Origin {
    /// None for a level off the disc, and for one the disc does not have.
    pub(super) fn disc(&self) -> Option<Disc> {
        let source = self.whole.as_ref().filter(|_| self.loose)?;
        let map = source.open_map(&self.name).ok()?;
        let files = level_read::looks::files(source, &self.name).ok()?;
        Some(Disc { map, files })
    }
}

/// The first image of `tag` of the open level's `map`, as the disc has it.
/// One the disc does not have is the map's own.
pub(super) fn original<R: Read + Seek>(map: &mut Map<R>, files: &mut ResourceFiles, disc: Option<&mut Disc>, tag: TagId) -> Result<Picture, String> {
    let path = map.tag(tag).ok().and_then(|t| t.name.clone());
    if let (Some(disc), Some(path)) = (disc, path)
        && let Ok(there) = disc.map.tag(TagQuery::NameInGroup(&path, tags::shader::BITM)).map(|t| t.id)
        && let Ok(picture) = bitmap_picture(&mut disc.map, &mut disc.files, there, 0)
    {
        return Ok(picture);
    }
    bitmap_picture(map, files, tag, 0)
}
