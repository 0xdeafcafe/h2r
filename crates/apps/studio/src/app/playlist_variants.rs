//! The Forge map variants a playlist entry can be given
//! (docs/live/live-server/admin/live-admin.md, "Map variants on entries"):
//! the ones the Browser's **Forge variants** kind lists, which are the
//! package set's `map-variant` items and the variants saved in the game or
//! fetched from Live. An entry keeps the id of the map a variant builds
//! (`MapId`), so the same document in two places is one choice.

use content::MapId;
use hopper_edit::map_variants::MapVariantChoice;
use hopper_edit::model::EditRecord;
use serde_json::{Value, json};

use super::{App, forge_variants};

impl App {
    /// Read again the map variants the entries' picker offers.
    pub fn refresh_playlist_map_variants(&mut self) {
        let mut out: Vec<MapVariantChoice> = Vec::new();
        let mut add = |choice: MapVariantChoice| {
            if out.iter().all(|c| c.id != choice.id) {
                out.push(choice);
            }
        };
        for p in forge_variants::packaged(&self.package_set()) {
            // One without an id does not validate, so it builds no map.
            let Ok(id) = p.doc.id() else { continue };
            add(MapVariantChoice {
                id: MapId::forge(p.doc.base.sha256, id),
                name: p.doc.title,
                map: p.doc.base.map,
                asset: p.asset,
            });
        }
        match forge_variants::stored(&self.data_root()) {
            Ok(stored) => {
                for s in stored {
                    add(MapVariantChoice {
                        id: MapId::forge(s.base, s.id),
                        asset: forge_variants::asset_id(&s.map, &s.file),
                        name: s.name,
                        map: s.map,
                    });
                }
            }
            Err(e) => self.info(format!("the map variants saved in the game: {e}")),
        }
        self.hoppers.set_map_variants(out);
    }

    /// The map variant `name` names: its asset id, or the id of the map it
    /// builds.
    pub fn playlist_map_variant(&self, name: &str) -> Result<MapVariantChoice, String> {
        self.hoppers
            .map_variants()
            .iter()
            .find(|c| c.asset == name || c.id.to_string().eq_ignore_ascii_case(name))
            .cloned()
            .ok_or_else(|| format!("no map variant {name} (forge.variant.list lists them)"))
    }
}

/// An entry's map variant as `playlist.get` answers it: null for none, and
/// only its id for one this Studio does not have.
pub fn json_of(choices: &[MapVariantChoice], r: &EditRecord) -> Value {
    let Some(id) = r.map_variant else {
        return Value::Null;
    };
    let known = choices.iter().find(|c| c.id == id);
    json!({
        "id": id.to_string(),
        "name": known.map(|c| &c.name),
        "asset": known.map(|c| &c.asset),
    })
}

/// How an entry's map variant reads in its row.
pub fn label(choices: &[MapVariantChoice], id: Option<MapId>) -> String {
    match id {
        None => "No map variant".to_owned(),
        Some(id) => match choices.iter().find(|c| c.id == id) {
            Some(c) => c.name.clone(),
            None => format!("Map variant {:.8} (not on {})", id.to_string(), host_shell::words::this_computer()),
        },
    }
}
