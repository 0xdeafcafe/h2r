//! Where the pictures of a film read the disc: any of its levels by name,
//! and the open one with the edits that are in its file.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use film_view::Discs;
use level_view::wire::OpenParams;

use crate::app::App;

/// Every level of the source, as the drawing side opens it.
struct Levels(HashMap<String, OpenParams>);

impl Discs for Levels {
    fn level(&self, map: &str) -> Result<OpenParams, String> {
        self.0.get(&map.to_ascii_lowercase()).cloned().ok_or_else(|| format!("This disc has no level called {map}"))
    }
}

impl App {
    /// What the lists, the sounds and the pictures of a film are of: another
    /// disc has its own.
    pub(crate) fn film_source(&self) -> Option<PathBuf> {
        self.source().map(|s| s.path().to_path_buf())
    }

    /// The levels of the disc that is open.
    pub(crate) fn film_discs(&self) -> Result<Arc<dyn Discs>, String> {
        let source = self.source().ok_or("Open a Halo 2 disc first: who and what is in a film comes from it")?;
        let bakes = self.bake_roots().map(|r| level_view::wire::Bakes { checkout: r.checkout, data: r.data });
        let one = |name: String| {
            let (map, bounds) = source.location(&name).ok()?;
            let open = OpenParams {
                name: name.clone(),
                map,
                region: bounds,
                store: None,
                shared: None,
                discs: self.halo2_sources(),
                bakes: bakes.clone(),
                data: Some(self.data_root()),
                custom: false,
                objects: Vec::new(),
                keep: false,
            };
            Some((name.to_ascii_lowercase(), open))
        };
        Ok(Arc::new(Levels(source.map_names().into_iter().filter_map(one).collect())))
    }
}
