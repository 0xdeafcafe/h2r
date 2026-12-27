//! The game's own tables, which its materials and models are drawn with
//! (`App::install_retail_tables` natively): read from the `default.xbe` of
//! the open disc, which the page is sent once and keeps the tables of.

use std::path::Path;

use h2_web::on_demand::Wait;
use level_view::scene;
use scenario_edit::native_view::{self, ScenePalette};

use super::App;
use crate::web::shell::EXECUTABLE;

/// The tables of the open disc.
#[derive(Default)]
pub(crate) struct Tables {
    wait: Wait,
    /// The number of the disc they are of (`Start::discs`), and whether they
    /// were looked for.
    of: Option<u32>,
    /// What puts them in a session.
    lay: Option<Lay>,
    /// What the layers of a level's scene are read with.
    level: Option<scene::Tables>,
}

type Lay = Box<dyn Fn(&mut scenario_edit::Session)>;

impl App {
    /// Whether what is drawn with the tables has them, or there are none.
    pub(crate) fn tables_in(&self) -> bool {
        self.tables.of == Some(self.start.discs)
    }

    /// What the layers of a level's scene are read with, when they are in.
    pub(super) fn level_tables(&self) -> Option<scene::Tables> {
        self.tables.level.clone()
    }

    /// Reads the tables of the open disc, and gives them to the level that
    /// is open. Called once a frame.
    pub(crate) fn read_tables(&mut self) {
        let Some(disc) = self.start.bytes.clone() else { return };
        if !self.tables_in() {
            let path = Path::new(h2_web::scenario::MAPS).join(EXECUTABLE);
            let got = if disc.has(EXECUTABLE) {
                disc.read(&mut self.tables.wait, || hostfs::portable::read(&path).map_err(|e| e.to_string()).and_then(|bytes| parse(&bytes)))
            } else {
                Some(Err("the open disc or folder has no default.xbe".to_owned()))
            };
            let Some(got) = got else { return };
            match got.and_then(|got| got) {
                Ok((lay, level)) => (self.tables.lay, self.tables.level) = (Some(lay), Some(level)),
                Err(why) => {
                    (self.tables.lay, self.tables.level) = (None, None);
                    ::workspace::bumps::lend(None);
                    self.info(format!("Materials are drawn without the game's own tables: {why}"));
                }
            }
            self.tables.of = Some(self.start.discs);
        }
        if self.session.scene_palette.is_none()
            && let Some(lay) = &self.tables.lay
        {
            lay(&mut self.session);
            // What is saved here keeps bumps as the game does.
            ::workspace::bumps::lend(self.bump_table());
        }
    }
}

fn parse(bytes: &[u8]) -> Result<(Lay, scene::Tables), String> {
    let xbe = xbe::Xbe::parse(bytes).map_err(|e| e.to_string())?;
    let palette = ScenePalette::read(&xbe)?;
    native_view::install_wave_tables(&xbe)?;
    let formats = native_view::stream_formats(&xbe);
    let defaults = native_view::object_defaults(&xbe);
    let sky = native_view::sky_constants(&xbe);
    let level = scene::Tables::read(bytes, &xbe, Some(&palette));
    let lay: Lay = Box::new(move |session| {
        session.scene_palette = Some(palette.clone());
        session.stream_formats = formats.clone();
        session.object_defaults = defaults;
        session.sky_constants = sky.clone();
    });
    Ok((lay, level))
}
