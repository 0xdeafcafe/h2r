//! Which of the launch's main menu work a boot does
//! (docs/apps/studio/game-view.md, "Menu work at launch").

/// Whether the launch adds the campaign level pictures to mainmenu.
///
/// A host without a menu (a light or levels-only one) has no use for them.
/// Nor has an editor game that boots into a level: it opens no level select,
/// and Studio replaces one that falls back to the menu. A game the editor
/// starts with no level, or with bots (its lobby is on the main menu), keeps
/// them.
///
/// Only the pictures: the map list install, the map select, the campaign
/// records and the other kits also serve the level that loads.
pub(crate) fn campaign_pictures(has_menu: bool, editor: bool, level: bool, bots: bool) -> bool {
    has_menu && !(editor && level && !bots)
}

#[cfg(test)]
mod tests {
    use super::campaign_pictures;

    #[test]
    fn only_an_editor_boot_into_a_level_skips_the_pictures_of_a_host_with_a_menu() {
        for editor in [false, true] {
            for level in [false, true] {
                for bots in [false, true] {
                    let skipped = editor && level && !bots;
                    assert_eq!(
                        campaign_pictures(true, editor, level, bots),
                        !skipped,
                        "editor {editor}, level {level}, bots {bots}"
                    );
                    assert!(!campaign_pictures(false, editor, level, bots));
                }
            }
        }
    }
}
