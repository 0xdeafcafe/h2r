//! Read the same donor that the compiler can see, then replace the
//! asset's marks and drive settings as one edit of the asset tab.

use asset_flow::Kind;
use map::FourCC;

use super::{App, tag_of};

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn asset_marks_copy_off(&self, id: u64) -> Result<(), String> {
        let open = self.asset_docs.get(id)?;
        if open.asset().kind != Kind::Vehicle {
            return Err("Only vehicles can use another vehicle's marks".into());
        }
        if open.loaded().is_none() {
            return Err("Make the model first".into());
        }
        if self.session.map_name().is_none() {
            return Err("Open a Halo 2 level to look up the vehicle's marks".into());
        }
        Ok(())
    }

    pub(crate) fn asset_marks_copy(&mut self, id: u64, from: &str) -> Result<(), String> {
        self.asset_marks_copy_off(id)?;
        let key = tag_of(from).filter(|key| key.group == FourCC(*b"vehi") && !key.path.is_empty())
            .ok_or("Choose a vehicle by its vehi: tag address")?;
        let path = key.path.replace('/', "\\");
        let map = self.session.map_name().ok_or("Open a Halo 2 level first")?;
        let open = self.asset_docs.get(id)?;
        let loaded = open.loaded().ok_or("Make the model first")?;
        let disc = self.tags_root();
        let physics = self.on_map(map, |base| ::workspace::brought::vehicle_marks(base, &disc, &path, open.asset(), &loaded.shapes))?;
        self.asset_change(id, "Copy a vehicle's marks", |asset| asset.physics = physics)
    }
}
