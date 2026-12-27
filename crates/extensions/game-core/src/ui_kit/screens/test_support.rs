//! What `screens`' tests share with the whole-game tests of the `game`
//! crate, which draw the screens the leaf modes register.

use super::*;

/// Our settings dialogs: the pages that are Quick Options inside.
pub const QUICK_PAGES: [&str; 5] = [
    "clankers",
    "h1-options",
    crate::firefight_options::SCREEN,
    crate::custom_games::browser_filters::SCREEN,
    crate::variant_quick::page::SCREEN,
];

/// Screen `name` drawn from `from` has every widget the kit's own
/// Quick Options sample (`kit.dialog`) has where that sample has it:
/// the panel, the title, the header's lines, the rows' bars, labels
/// and values, the help under the rows and the legend, each the same
/// art or font and justification.
pub fn assert_quick_options_inside(from: &crate::ui_kit::preview::From<'_>, name: &str) {
    use crate::ui_kit::view::Kind;
    let (quick, _) = from.draw(&sample("kit.dialog").unwrap(), "q").unwrap();
    let (v, _) = from.draw(&sample(name).unwrap(), "q").unwrap();
    let mut compared = 0;
    for w in &quick.widgets {
        let same = w.id.starts_with("panel.")
            || ["title", "header.name", "header.about", "description", "legend"]
                .contains(&w.id.as_str())
            || ["row.0.", "row.1."].iter().any(|p| w.id.starts_with(p));
        if !same {
            continue;
        }
        // A one-row dialog (Sandbox) has no second row to compare.
        let Some(ours) = v.widget(&w.id) else {
            if w.id.starts_with("row.1.") && v.widget("row.1").is_none() {
                continue;
            }
            panic!("{name}: no {}", w.id)
        };
        assert_eq!(ours.rect, w.rect, "{name}: {}", w.id);
        assert_eq!(ours.layer, w.layer, "{name}: {}", w.id);
        match (&ours.kind, &w.kind) {
            (Kind::Art { art: a, .. }, Kind::Art { art: b, .. }) => {
                assert_eq!(a, b, "{name}: {}", w.id)
            }
            (
                Kind::Text {
                    font: a,
                    justify: ja,
                    ..
                },
                Kind::Text {
                    font: b,
                    justify: jb,
                    ..
                },
            ) => assert_eq!((a, ja), (b, jb), "{name}: {}", w.id),
            _ => panic!("{name}: {} is another kind", w.id),
        }
        compared += 1;
    }
    for id in [
        "panel.0",
        "title",
        "header.name",
        "header.about",
        "description",
        "legend",
        "row.0.label",
        "row.0.value",
    ] {
        assert!(quick.widget(id).is_some(), "kit.dialog has {id}");
    }
    assert!(compared >= 8, "{name}: {compared} widgets compared");
    assert_eq!(v.list, quick.list, "{name}");
}

/// A mod's page is the pregame lobby's layout, drawn from `from`: its
/// one row (the action) where the lobby's buttons are, the lobby's
/// panels under it, the body and status on them, the map's picture
/// under them, and the table column's facts (white names left, pale
/// values right, 22 apart) and checklist; nothing but the action is a
/// row, so nothing else takes the focus.
pub fn assert_lobby_inside(from: &crate::ui_kit::preview::From<'_>) {
    use crate::mods_screen::page_layout as l;
    use crate::ui_kit::view::{Art, Justify, Kind, Layer};
    let s = sample("mods.detail").unwrap();
    assert_eq!(s.rows.len(), 1, "one row: the action");
    assert_eq!(s.rows[0].press, Press::Act);
    assert!(!s.scrolls);
    assert_eq!(s.texts.len(), l::TEXTS);
    let (v, _) = from.draw(&s, "lobby").unwrap();
    assert_eq!(v.focus.as_deref(), Some("row.0"));
    assert!(v.widget("row.1.label").is_none());
    // The action's bar on the lobby buttons' band (153 to 174).
    let bar = v.widget("row.0.art.0").unwrap().rect;
    assert!(bar[0] <= 174 && bar[2] >= 153, "{bar:?}");
    // The lobby's backings, at the lobby's own places, as panels.
    for (k, spec) in l::ART.iter().enumerate() {
        let w = v.widget(&format!("panel.{k}")).unwrap();
        assert_eq!(w.layer, Layer::Panel);
        assert_eq!([w.rect[1], w.rect[0]], spec.at);
        assert!(matches!(
            w.kind,
            Kind::Art {
                art: Art::Screen {
                    screen_id: 14,
                    pane: 0,
                    ..
                },
                ..
            }
        ));
    }
    // The picture: the lobby's picture widget, nothing over it.
    let pic = v.widget("art.0").unwrap();
    assert_eq!([pic.rect[1], pic.rect[0]], l::picture().at);
    let text = |id: &str| {
        let w = v.widget(id).unwrap_or_else(|| panic!("no {id}"));
        match &w.kind {
            Kind::Text { font, justify, .. } => (w.rect, *font, *justify),
            _ => panic!("{id} is not a text"),
        }
    };
    let view = l::view();
    let placed = |id: &str| view.rect(id).unwrap_or_else(|| panic!("the view has no {id}"));
    assert_eq!(text("page.body").0, placed("page.body"));
    assert_eq!(text("description").0, l::status().rect);
    // The words, the picture and the action's label share one left edge.
    let label = v.widget("row.0.label").unwrap().rect[1];
    assert_eq!([text("page.body").0[1], text("description").0[1], pic.rect[1]], [label; 3]);
    for k in 0..l::FACT_ROWS {
        let (r, font, j) = text(&format!("page.fact.{k}.label"));
        let id = format!("page.fact.{k}.label");
        assert_eq!((r, font, j), (placed(&id), 1, Justify::Left), "fact {k}");
        let (r, _, j) = text(&format!("page.fact.{k}.value"));
        assert_eq!(
            (r, j),
            (placed(&format!("page.fact.{k}.value")), Justify::Right),
            "fact {k}"
        );
    }
    // The facts are beside the panel; the ticks, under it, have the whole
    // right column.
    let column = crate::ui_kit::data::active_design().spacing("column_right").unwrap() as i16;
    assert_eq!([text("page.check.heading").0[1], text("page.check.0.0").0[1]], [column; 2]);
    assert!(text("page.fact.0.label").0[1] > text("page.body").0[3], "beside the words");
    assert!(text("page.body").0[2] > l::status().rect[0]);
    for w in v.widgets.iter().filter(|w| w.id.starts_with("page.")) {
        let r = w.rect;
        assert!(r[1] >= column || w.id == "page.body", "{}: in the table column", w.id);
        assert!(
            r[2] > pic.rect[0] || r[3] < pic.rect[1] || r[1] > pic.rect[3],
            "{}: off the picture",
            w.id
        );
    }
}

/// Findings left on purpose, each with its reason.
///
/// - The dialog samples' unfocused rows (white at 40%) against what
///   is under them: the large dialog's panel is see-through, retail's
///   way, and the sample opens it over the main menu, whose logo is
///   under its rows (its real users open it over a pause menu); the
///   Quick Options dialogs (the sample, Clankers, Halo 1 Options) pass
///   on the disc's art, but the synthetic source has no `fs_dialog` to
///   cover their opener's rows.
/// - The same for the dialogs opened over another page: the browser's
///   filters and the Clanker card (Quick Options), and the Theater
///   pause menu's pickers (the large dialog, over the menu's own rows;
///   its camera picker's title also lands on them).
/// - The Forge screens on the large dialog (the object menu, Tools,
///   Link and the questions): they open over the running game, which
///   no preview draws, so the sample opens them over the main menu as
///   `kit.picker.game`'s does.
pub fn known(screen: &str, issue: &crate::ui_kit::layout::Issue) -> bool {
    use crate::ui_kit::layout::Issue;
    matches!(
        (screen, issue),
        (
            "kit.dialog" | "kit.dialog.large" | "clankers" | "firefight" | "h1-options" | "kit.picker" | "kit.picker.game"
            | crate::variant_quick::page::SCREEN
            | MAP_VARIANT_PICKER
            | MODE_PICKER
            | "browser.filters" | "clanker_player_options" | "theater.pause-menu"
            | "forge.objects" | "forge.tools" | "forge.link" | "forge.question" | "forge.games"
            | "forge.variant" | "forge.rounds" | "forge.squads" | "forge.wave-problems"
            | crate::ui_kit::screen_ids::OBJECT_ACTIONS,
            Issue::Contrast { id, .. }
        )
            if id.starts_with("row.")
    ) || matches!(
        (screen, issue),
        // A page over the live picture: its header has no band under it.
        ("theater.pause-menu" | crate::ui_kit::screen_ids::OBJECT_ACTIONS, Issue::Contrast { id, .. })
            if id == "title" || id == "legend"
    ) || (
        // The specimens and layouts on a dialog's rows: kit.dialog's.
        (screen.starts_with("design.") || screen.starts_with("layout."))
            && matches!(issue, Issue::Contrast { id, .. } if id.starts_with("row."))
    )
}

