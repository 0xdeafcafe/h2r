//! The map's build with the building in hand in it, in the browser: the page
//! builds the map in a worker of its own, which reads the building's pictures
//! off the disc first ([`crate::app::made_maps`]). The native twin is
//! `app/building/stand/build.rs`.

use starter_map::Kind;
use starter_map::placed::{self, Placements};

use super::{Ground, Kept, New, Past, Placing, SUFFIX, Stood};
use crate::app::App;
use crate::app::structure::StructureError::{self, Failed, NoDocument, Refused};
use crate::web::start::Ask;

/// The page has the disc, and the build reads it there.
pub(super) struct Disc;

impl App {
    pub(super) fn standing_disc(&self) -> Result<Disc, StructureError> {
        let there = self.start.disc.as_ref().map(|_| Disc);
        there.ok_or_else(|| NoDocument("a building's pictures are read off your Halo 2 disc: open it first".into()))
    }

    /// Starts the build of `map` with exactly the structures of `to`: `new`
    /// is the one of them this browser may not have yet. It is kept without
    /// its pictures, which the build finds.
    pub(super) fn start_standing(&mut self, map: &str, _kind: Kind, _doing: String, to: Placements, new: Option<New>) -> Result<(), String> {
        let mut building = None;
        if let Some(New { disc: Disc, hand, key, name }) = new {
            // The page takes none of single pieces in hand (`building_rooms`).
            let Kept::Whole(hand) = hand else { return Err("a building of single pieces is built by ick on your computer".into()) };
            let data = self.data_root();
            if !placed::has_building(&data, &key) {
                let standing = hand.ready.styled.standing(&hand.held, &key, &name, &|_| None);
                placed::keep_building(&data, &standing.packed).map_err(|e| e.to_string())?;
            }
            building = Some((key, hand.ready.style.levels.clone()));
        }
        self.start_build_with(map, &to, building).map_err(|e| e.to_string())
    }

    /// The page bakes no light.
    pub(super) fn light_when_built(&mut self) {}

    /// Nothing else moves a building here.
    pub(in crate::app::building) fn follow_standing(&mut self) {}

    /// Takes the building in hand out of the level it stands in. It stays in
    /// hand.
    pub(crate) fn building_take_out(&mut self) -> Result<(), StructureError> {
        self.building.free()?;
        let id = self.building.stands().ok_or_else(|| Refused("the building does not stand in the level".into()))?;
        let map = self.opened_package().ok_or_else(|| Refused("open the map it stands in first".into()))?.to_owned();
        let (_, kind) = self.made_by_new_map(&map, "a building is taken out of")?;
        self.saved_before(&map, "the building is taken out")?;
        self.ground_there()?;
        let before = self.structures_placed(&map)?;
        let mut after = before.clone();
        after.remove(id).ok_or_else(|| Refused("the building is not in the level any more".into()))?;

        let (step, ops, was) = ("Take a building away".to_owned(), self.let_go(id), self.joins_with(id));
        let ground = self.ground_does(&step, ops.clone()).then(|| Ground { step, ops, was });
        if let Err(why) = self.start_standing(&map, kind, String::new(), after.clone(), None) {
            if let Some(ground) = &ground {
                self.ground_back(id, ground);
            }
            return Err(Refused(why));
        }
        self.level_waits(&map);
        let stood = Stood { map, id, before, after, stood: Some(id), taken: true, ground };
        self.building.remember(Past::Stood(Box::new(stood)));
        self.building.names.stands = None;
        self.building.stood = None;
        self.building.placing = Some(Placing::First);
        Ok(())
    }

    /// Gives the visitor the file of the building in hand. It names the
    /// structures and the steps, and holds nothing of the disc.
    pub(crate) fn building_download(&mut self) -> Result<(), StructureError> {
        let hand = self.building.in_hand()?;
        let text = hand.form().to_yaml().map_err(|e| Failed(e.to_string()))?;
        let name = format!("{}{SUFFIX}", self.building.name());
        self.start.ask(Ask::Download { name, bytes: text.into_bytes() });
        Ok(())
    }
}
