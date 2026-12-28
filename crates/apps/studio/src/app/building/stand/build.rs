//! The map's build with the building in hand in it, on a thread of its own.
//! The browser's twin is `app/browser/building_stand.rs`.

use editor_core::MapSource;
use level_read::rooms;
use starter_map::Kind;
use starter_map::placed::{self, Placements};

use super::{Kept, New};
use crate::app::App;
use crate::app::structure::StructureError::{self, Refused};

/// What a building's pictures are read off.
pub(super) type Disc = MapSource;

impl App {
    pub(super) fn standing_disc(&self) -> Result<Disc, StructureError> {
        self.whole_disc().ok_or_else(|| Refused("a building's pictures are read off your Halo 2 disc: open it first".into()))
    }

    /// Starts the build of `map` with exactly the structures of `to`: `new`
    /// is the one of them this machine may not have yet.
    pub(super) fn start_standing(&mut self, map: &str, kind: Kind, doing: String, to: Placements, new: Option<New>) -> Result<(), String> {
        self.start_map_work(map, kind, doing, move |data, map, shared| {
            if let Some(New { disc, hand, key, name }) = new
                && !placed::has_building(data, &key)
            {
                let broke = |e: anyhow::Error| starter_map::Error::Structure(format!("{e:#}"));
                let dir = data.join(placed::BUILDINGS);
                let standing = match &hand {
                    Kept::Whole(hand) => {
                        let (ready, held) = (&hand.ready, &hand.held);
                        let files = ready.textures(&disc, &dir, &ready.styled.materials_of(held)).map_err(broke)?;
                        ready.styled.standing(held, &key, &name, &|m| files.get(&m).cloned())
                    }
                    Kept::Pieces(hand) => {
                        rooms::standing(&disc, &hand.pieces, &hand.building, [&key, &name], &dir).map_err(broke)?
                    }
                };
                placed::keep_building(data, &standing.packed)?;
            }
            starter_map::place_structures(data, map, &to, shared)
        })
    }

    /// The map's light is baked once it is built.
    pub(super) fn light_when_built(&mut self) {
        self.bake_when_built();
    }
}
