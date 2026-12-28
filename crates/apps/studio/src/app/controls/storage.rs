//! The working package owns one editable document. Packaged pictures are
//! bytes in that document, so copying or moving it never loses a source.
use ::workspace::controls::{self, FILE};
use content::controls::Sets;
use content::package::{Kind, Maps};
use hostfs::PathExt;

use crate::app::{App, package_doc, patch_store::SCRATCH};

pub(crate) fn load(app: &App) -> Result<(String, Sets), String> {
    let key = app.patch_package(None);
    let data = app.data_root();
    let packages = app.package_set();
    let sets = if let Some(active) = packages.on.iter().find(|p| p.loaded.package.name() == key) {
        controls::read(&active.loaded)?
    } else if key == SCRATCH
        && !packages.listed.iter().any(|p| p.id == key)
        && !data.join(::workspace::PACKAGES_DIR).join(SCRATCH).fs_exists()
    {
        // Looking at the built-in sets must not create Unsorted.
        None
    } else {
        // Turning a package off in the game still leaves it editable.
        let (local, _) = package_doc::loaded_local(&data, &key).map_err(|e| e.to_string())?;
        controls::read(&local)?
    };
    Ok((key, sets.unwrap_or_default()))
}

pub(crate) fn save(app: &mut App, key: &str, sets: &Sets) -> Result<(), String> {
    if app.patch_package(None) != key {
        return Err("The working package changed. Open the set in its own package before saving.".into());
    }
    let text = controls::encode(sets)?;
    app.save_package(Some(key))?;
    let changed = package_doc::put_item_file(&app.data_root(), key, Kind::Data, FILE, Maps::default(), &text)
        .map_err(|e| e.to_string())?;
    if changed {
        app.packages_changed();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::level_file::tests::Temp;
    use content::controls::{ButtonSet, CursorSet, Headset};

    #[test]
    fn cursor_and_button_sets_round_trip_through_the_working_package() {
        let temp = Temp::with("controls-round-trip", &scenario_edit::fixture::fixture_at_end());
        let mut app = temp.open();
        let (key, mut sets) = load(&app).unwrap();
        assert_eq!(key, "mine");
        assert_eq!(sets, Sets::default());
        let art = crate::app::plan_draft::encode_png(&vec![255; 128 * 128 * 4], [128, 128]).unwrap();
        sets.cursors.push(CursorSet {
            name: "Violet".into(), rest: art.clone(), pressed: art.clone(),
            size: 24, hot: [[8, 8], [9, 9]], same: false, spartan: true, elite: false,
        });
        let mut pad = ButtonSet {
            name: "Arcade".into(), device: "Test Pad".into(), mapping: std::array::from_fn(|i| i as u8),
            pictures: Default::default(), copied: Default::default(),
        };
        pad.assign(0, 1).unwrap();
        pad.pictures[0] = Some(art);
        pad.copied[1] = Some("xbox360".into());
        sets.buttons.push(pad);
        sets.headset = Some(Headset { dominant_left: true, ..Headset::default() });

        save(&mut app, &key, &sets).unwrap();
        let dir = temp.package(&key);
        let package = ::workspace::Loaded::from_dir(&dir).unwrap();
        assert!(::workspace::check_package(&package).is_empty());
        assert_eq!(::workspace::read_lock(&dir).unwrap().as_ref(), Some(&package.package.lock));
        assert_eq!(controls::read(&package).unwrap(), Some(sets.clone()));
        assert_eq!(load(&temp.open()).unwrap().1, sets);

        // A bad mapping, or an edit left over from a different target,
        // cannot overwrite the last good package.
        let mut bad = sets.clone();
        bad.buttons[0].mapping[0] = 0;
        assert!(save(&mut app, &key, &bad).is_err());
        assert!(save(&mut app, "elsewhere", &sets).is_err());
        assert_eq!(load(&temp.open()).unwrap().1, sets);
        save(&mut app, &key, &Sets::default()).unwrap();
        assert!(!dir.join(FILE).exists());
        assert_eq!(load(&temp.open()).unwrap().1, Sets::default());
    }
}
