//! The working package's cursor and button sets. Their one data item is
//! client input and art. The map stays intact, including on the web.

use content::controls::Sets;
use content::package::{Kind, Maps};

use crate::Loaded;

/// The source of a package's controls, with both states and the button art
/// inside it so that the package lock and the journal cover the whole edit.
pub const FILE: &str = "ui/controls.json";

/// Empty text asks Studio to remove the item and its file together.
pub fn encode(sets: &Sets) -> Result<String, String> {
    if *sets == Sets::default() {
        return Ok(String::new());
    }
    sets.validate()?;
    let text = serde_json::to_string(sets).map_err(|_| "Cannot save the cursor and button sets.")?;
    check_size(text.len())?;
    Ok(text)
}

fn check_size(bytes: usize) -> Result<(), String> {
    if bytes as u64 > crate::MAX_FILE_BYTES {
        return Err("The pictures take more than 64 MB. Use smaller pictures or move a set to another package.".into());
    }
    Ok(())
}

pub(crate) fn decode(maps: &Maps, bytes: &[u8]) -> Result<Sets, String> {
    if *maps != Maps::default() {
        return Err("Cursors and buttons apply to every map. Set maps to all.".into());
    }
    check_size(bytes.len())?;
    let sets: Sets = serde_json::from_slice(bytes).map_err(|e| {
        format!("Cannot read the cursors and buttons. Check line {} of {FILE}.", e.line())
    })?;
    sets.validate()?;
    Ok(sets)
}

/// Read only the declared controls item. Another item's input, even one
/// with the same file name, cannot change a player's controls.
pub fn read(package: &Loaded) -> Result<Option<Sets>, String> {
    let Some(item) = package.package.manifest.items.iter()
        .find(|i| i.kind == Kind::Data && i.source.as_deref() == Some(FILE))
    else {
        return Ok(None);
    };
    let bytes = package.files.get(FILE).ok_or("The cursor and button file is missing.")?;
    decode(&item.maps, bytes).map(Some)
}

#[cfg(feature = "game")]
fn active(packages: &[Loaded]) -> Vec<Sets> {
    packages.iter().filter_map(|p| match read(p) {
        Ok(sets) => sets,
        Err(why) => {
            eprintln!("packages: {}: {why}", p.package.name());
            None
        }
    }).collect()
}

/// Both hosts pass the enabled packages in load order. Install even an
/// empty list so a second session cannot inherit the first one's controls.
#[cfg(feature = "game")]
pub(crate) fn publish(packages: &[Loaded]) {
    ::game::pointer_cursor::install(active(packages));
    // The first menu can precede a map load. The map loader applies these
    // same fields over the VR tuning document when it reads the grips.
    if let Some(settings) = ::game::pointer_cursor::headset_settings() {
        let mut tuning = ::vr_tuning::get();
        tuning.menu.cursor_deg = settings.cursor_deg;
        tuning.menu.dominant_left = settings.dominant_left;
        tuning.menu.ray_width_m = settings.ray_width_m;
        tuning.menu.distance_m = settings.distance_m;
        tuning.menu.width_m = settings.width_m;
        ::vr_tuning::set(tuning);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use content::controls::Headset;

    fn package(id: &str, data: Vec<u8>) -> Loaded {
        let manifest = format!(
            "[package]\nformat = 1\nid = \"{id}\"\nname = \"{id}\"\nfeatures = [\"menus\"]\n\n\
             [[item]]\nkind = \"data\"\nsource = \"{FILE}\"\nmaps = \"all\"\n"
        );
        Loaded::from_files(id, &[
            ("package.toml".into(), manifest.into_bytes()),
            (FILE.into(), data),
        ].into()).unwrap()
    }

    #[test]
    fn only_enabled_valid_packages_reach_the_game_in_load_order() {
        let first = Sets { headset: Some(Headset::default()), ..Sets::default() };
        let last = Sets { headset: Some(Headset { cursor_deg: 1.2, ..Headset::default() }), ..Sets::default() };
        let a = package("a", serde_json::to_vec(&first).unwrap());
        let b = package("b", serde_json::to_vec(&last).unwrap());
        let bad = package("bad", b"{".to_vec());
        assert_eq!(crate::check_package(&bad).len(), 1);
        assert!(crate::check_package(&a).is_empty());
        let local = crate::GameSet::assemble(
            Vec::new(), vec![Ok(("packages/a".into(), a.clone()))], Ok(Default::default()), &|_| true,
        );
        assert!(local.network_refusal().is_none());
        assert_eq!(active(&local.loaded()), [first.clone()]);
        let off = crate::GameSet::baked_only(vec![a.clone()], &|_| false);
        assert!(active(&off.loaded()).is_empty());
        assert_eq!(active(&[b, bad, a]), [last, first]);
    }
}
