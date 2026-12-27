//! The map a level's light is kept for, in both builds.

use crate::app::App;

/// The map's bare name: `ascension` for `maps/Ascension.map`.
pub fn bare(map: &str) -> String {
    let file = map.rsplit(['/', '\\']).next().unwrap_or(map);
    file.strip_suffix(".map").unwrap_or(file).to_ascii_lowercase()
}

/// The map sets are kept for: the open level, else the paired game's.
pub fn map_of(app: &App) -> Option<String> {
    #[cfg(not(feature = "native"))]
    let here = app.loaded_map().map(str::to_owned);
    #[cfg(feature = "native")]
    let here = {
        let game = || app.pairing.published.as_ref().and_then(|p| p["map"].as_str()).map(str::to_owned);
        crate::app::places::here_map(app).or_else(game)
    };
    here.map(|m| bare(&m)).filter(|m| !m.is_empty())
}
