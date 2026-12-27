//! The `links` item (docs/extensions/game/ui-game-buttons.md): where buttons
//! of the game's own menus go while the package is on. It changes no map: the
//! game takes the set's items as it boots ([`publish`]).

use ::game::ui_kit::data::game_links::{FILE, parse};
use ::game::ui_kit::game_links::{self, Sent};
use content::package::Kind;

use crate::build::{Cx, Failure, Loaded};
use crate::builders::Job;

/// Refuses a file that names a button that can't be sent elsewhere, or a
/// screen it can't open, by its place in the file.
pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    let source = job.item.source.as_deref().unwrap_or_default();
    if source != FILE {
        return Err(format!("a links item's source is {FILE}, not {source:?}").into());
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("{FILE}: {e}"))?;
    parse(text).map(drop).map_err(|e| e.to_string().into())
}

/// Changes nothing in the map. The source is read again so a build stops on
/// a bad one.
pub fn apply(_cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    check(job)
}

/// The buttons `packages` (on, in load order) send elsewhere, the last to
/// name one having it, and what was wrong with a file, which then sends
/// none.
pub fn sent(packages: &[Loaded]) -> (Vec<Sent>, Vec<String>) {
    game_links::read(packages.iter().flat_map(|l| {
        let items = l.package.manifest.items.iter().filter(|i| i.kind == Kind::Links);
        items.filter_map(move |i| Some((l.package.name(), l.files.get(i.source.as_deref()?)?.as_slice())))
    }))
}

/// Gives the game the buttons of `packages`, in place of any it had.
pub fn publish(packages: &[Loaded]) {
    let (sent, wrong) = sent(packages);
    for why in wrong {
        eprintln!("packages: {why}");
    }
    game_links::publish(sent);
}

#[cfg(test)]
mod tests {
    use super::*;

    const MENUS: &[(&str, &[u8])] = &[
        (
            "package.toml",
            b"[package]\nformat = 1\nid = \"menus\"\nname = \"Menus\"\nfeatures = [\"menus\"]\n\n[[item]]\nkind = \"links\"\nsource = \"links.yaml\"\nmaps = \"all\"\n",
        ),
        ("links.yaml", b"\"game:6\":\n  row.4: { text: \"Settings\", open: video }\n"),
    ];

    fn set(on: bool) -> crate::GameSet {
        let (loaded, problems) = crate::baked(&[("menus", MENUS)]);
        assert!(problems.is_empty(), "{problems:?}");
        crate::GameSet::baked_only(loaded, &|_| on)
    }

    /// A package that is off sends no button, so the game has none to hook.
    #[test]
    fn a_packages_links_count_only_while_it_is_on() {
        let (on, wrong) = sent(&set(true).loaded());
        assert!(wrong.is_empty(), "{wrong:?}");
        assert_eq!(on.iter().map(|s| (s.button.text, s.to.name(), s.package.as_str())).collect::<Vec<_>>(), [("Settings", "video", "menus")]);
        assert!(sent(&set(false).loaded()).0.is_empty());
    }

    /// The links leave every map as it was.
    #[test]
    fn a_links_item_changes_no_map() {
        let set = set(true);
        let rewrite = crate::serve::rewrite(set.loaded().into(), crate::serve::strict(&set), crate::KitInputs::default());
        assert!(rewrite.is_empty());
    }
}
