//! Buildings put together from single pieces (`building_rooms`), off a disc:
//! a style's pieces, what each material looks like, and a finished building
//! as a level takes one.
//!
//! The pieces are kept a level at a time ([`crate::ready`]), so a style can
//! be built with as soon as one of its levels is there.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use building_chunks::Standing;
use building_kit::picture::Rgb;
use building_kit::{Library, Style};
use building_rooms::{Body, Building, Names, Stood};
use content_hash::Sha256;
use editor_core::MapSource;
use structure_import::Picture;
use structure_pack::Style as People;

use crate::chunks::{recipes, textures};
use crate::looks::Looks;
use crate::ready::{self, Shelf};

/// A style's pieces, of the levels that are there.
pub struct Pieces {
    pub library: Library,
    /// What a kind of piece is called.
    pub names: Names,
    /// The middle colour of each material that has a picture, by name.
    pub colours: BTreeMap<String, Rgb>,
    /// The levels they are of, in the style's order.
    pub levels: Vec<String>,
}

impl Pieces {
    fn new(style: &Style, read: Vec<(String, building_kit::Kept)>) -> Pieces {
        let mut colours = BTreeMap::new();
        for (material, _, colour) in read.iter().flat_map(|(_, k)| &k.materials) {
            if let Some(colour) = colour {
                colours.entry(material.name.clone()).or_insert(*colour);
            }
        }
        let (levels, kept) = read.into_iter().unzip();
        let library = Library::of_modules(style, kept);
        Pieces {
            names: Names::new(&library),
            library,
            colours,
            levels,
        }
    }

    /// What is on the shelf of a style. It reads no disc.
    pub fn on_the_shelf(shelf: &Shelf, style: &Style) -> Pieces {
        let read = style.levels.iter().filter_map(|l| Some((l.clone(), shelf.pieces(l)?)));
        Pieces::new(style, read.collect())
    }

    /// All of a style, off the disc where a level is not kept in `out_dir`.
    pub fn whole(source: &MapSource, style: &Style, out_dir: &Path) -> Result<Pieces> {
        let read = |level: &String| {
            let kept = ready::pieces(source, level, out_dir);
            Ok((level.clone(), kept.with_context(|| format!("reading {level}"))?))
        };
        let read: Result<Vec<_>> = style.levels.iter().map(read).collect();
        Ok(Pieces::new(style, read?))
    }
}

/// Who built most of a level.
fn people(level: &str) -> Result<People> {
    let recipes = recipes()?;
    let row = recipes.levels.iter().find(|r| r.name == level);
    row.map(|r| r.style).with_context(|| format!("nothing is known of who built {level}"))
}

/// What the geometry of a building is kept under: its name, and what its file
/// says.
pub fn key(name: &str, building: &Building) -> Result<String> {
    let sum = Sha256::of(building.to_yaml()?.as_bytes()).to_string();
    Ok(format!("{name}-{}", &sum[..12]))
}

/// A building as a level takes one, the pictures of its materials written to
/// `dir`.
pub fn standing(
    source: &MapSource,
    pieces: &Pieces,
    building: &Building,
    [key, name]: [&str; 2],
    dir: &Path,
) -> Result<Standing> {
    let library = &pieces.library;
    let body = Body::new(building, &Stood::new(building, library)?, library)?;
    anyhow::ensure!(!body.mass.skins.is_empty(), "{name} has no pieces yet");
    let names: Vec<&str> = body.materials.iter().map(|m| m.name.as_str()).collect();
    let drawn = textures(source, &library.style.levels, dir, &names)?;
    let picture = |m: u16| drawn.get(names[usize::from(m)]).cloned();
    let level = library.style.levels.first().context("a style has a level")?;
    Ok(body.standing([key, name], level, people(level)?, &picture))
}

/// The picture each material of a style is drawn with, the most used first and
/// one at a time: `each` is handed one and says whether to go on.
pub fn pictures(
    source: &MapSource,
    pieces: &Pieces,
    each: &mut dyn FnMut(&str, Picture) -> bool,
) -> Result<()> {
    let mut left: Vec<&str> = pieces.library.materials.iter().map(|(m, _)| m.name.as_str()).collect();
    for level in &pieces.levels {
        let mut looks = Looks::open(source, level)?;
        let mut other = Vec::new();
        for name in left {
            let shader = looks.shader(name);
            let Some(picture) = shader.and_then(|shader| looks.picture(shader, name)) else {
                other.push(name);
                continue;
            };
            if !each(name, picture) {
                return Ok(());
            }
        }
        left = other;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_building_of_pieces_is_known_by_its_name_and_its_file() {
        let mut building = Building::new("delta-stone");
        let first = key("temple", &building).unwrap();
        assert!(first.starts_with("temple-") && first.len() == "temple-".len() + 12, "{first}");
        assert_eq!(first, key("temple", &building).unwrap());
        building.seed = 2;
        assert_ne!(first, key("temple", &building).unwrap());
        assert_ne!(first, key("gate", &Building::new("delta-stone")).unwrap());
    }

    #[test]
    fn an_empty_shelf_has_a_library_of_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let source = MapSource::Folder(dir.path().to_path_buf());
        let style = Style::named("delta-stone").unwrap();
        let shelf = Shelf::new(&source, &style.levels, dir.path());
        let pieces = Pieces::on_the_shelf(&shelf, &style);
        assert!(pieces.library.modules.is_empty() && pieces.levels.is_empty());
        assert_eq!(pieces.names.of(0), "Piece");
        let building = Building::new("delta-stone");
        assert!(standing(&source, &pieces, &building, ["a-1", "a"], dir.path()).is_err());
    }

    #[test]
    fn a_level_has_a_builder() {
        assert!(people("05a_deltaapproach").is_ok());
        assert!(people("invented").is_err());
    }
}
