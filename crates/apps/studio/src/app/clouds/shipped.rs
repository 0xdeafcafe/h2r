//! The clouds the game gives its own levels (`content/sky`), for the page,
//! which has no folder of ours to read: a level of the disc has them in the
//! game whether or not its file does.

use content::package::{Kind, Manifest};
use sky_clouds::SkyClouds;

const PACKAGE: &str = include_str!("../../../../../../content/sky/package.toml");

/// The end of a cloud tag's source.
const CLDS: &str = ".clds.yaml";

macro_rules! sources {
    ($($name:literal),* $(,)?) => {
        [$((
            concat!("tags/", $name, ".clds.yaml"),
            include_str!(concat!("../../../../../../content/sky/tags/", $name, ".clds.yaml")),
        )),*]
    };
}

/// Every one the package names, with its text.
const SOURCES: [(&str, &str); 7] =
    sources!["coagulation", "containment", "ascension", "sentinelwalls", "floodzone", "deltacliffs", "deltacontrol"];

/// The clouds the game gives `map`, by its bare name, and the shaders of the
/// painted ones they stand in for.
pub(in crate::app) fn of(map: &str) -> Result<Option<(SkyClouds, Vec<String>)>, String> {
    let package = Manifest::from_toml(PACKAGE).map_err(|e| e.to_string())?;
    // The last item that takes the map, as the package's build has it.
    let item = package.items.iter().rfind(|i| i.kind == Kind::Tag && i.source.as_deref().is_some_and(|s| s.ends_with(CLDS)) && i.maps.takes(map));
    let Some(source) = item.and_then(|i| i.source.as_deref()) else { return Ok(None) };
    let (_, text) = SOURCES.iter().find(|(name, _)| *name == source).ok_or_else(|| format!("{source} is not in the page"))?;
    sky_clouds::tag::read_source(text).map(Some).map_err(|e| format!("{source}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_has_every_cloud_source_of_the_game_s() {
        let package = Manifest::from_toml(PACKAGE).unwrap();
        let named: Vec<&str> = package.items.iter().filter_map(|i| i.source.as_deref()).filter(|s| s.ends_with(CLDS)).collect();
        assert_eq!(named, SOURCES.map(|(name, _)| name), "one that is not in the page is not in its pictures");
    }

    #[test]
    fn a_level_the_game_gives_clouds_has_them_and_another_none() {
        for map in ["ascension", "coagulation", "08a_deltacliffs"] {
            assert!(of(map).unwrap().is_some_and(|(layer, painted)| layer.coverage > 0.0 && !painted.is_empty()), "{map}");
        }
        assert_eq!(of("lockout"), Ok(None));
    }
}
