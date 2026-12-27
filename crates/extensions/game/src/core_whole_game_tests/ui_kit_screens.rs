//! Every screen drawn and checked (moved from `game-core`'s `ui_kit::screens::tests`): it needs the leaves' screens.

use crate::ui_kit::screens::test_support::*;
use crate::ui_kit::screens::{NAMES, sample, states};
use crate::ui_kit::spec::{Finding, ScreenSpec, check_fallback};

/// The disc the drawn checks read: `H2_DISC`, else the checkout's own.
fn disc_iso() -> Option<std::path::PathBuf> {
    let iso = std::env::var_os("H2_DISC").map_or_else(
        || std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"),
        std::path::PathBuf::from,
    );
    if !iso.exists() {
        eprintln!("no disc at {}; skipped", iso.display());
        return None;
    }
    Some(iso)
}

/// Every screen, without the disc: ids in families, presses handled.
/// Widths are the disc test's (`preview_and_check_against_the_disc`).
#[test]
fn every_screen_passes_the_fallback_checks_but_the_known_ones() {
    for name in NAMES {
        let s = sample(name).unwrap();
        let f: Vec<Finding> = check_fallback(&s)
            .into_iter()
            .filter(|f| !matches!(f, Finding::Wide { .. } | Finding::Description { .. }))
            .collect();
        assert_eq!(f, vec![], "{name}: {f:#?}");
    }
}

/// Without a disc: every screen in every state drawn from the synthetic
/// source, a PNG and a JSON each, and the sheet, in parts by screen that run
/// side by side.
mod every_state_draws {
    use super::*;
    use crate::ui_kit::{layout, preview};

    /// A test for each part, and the parts there are.
    macro_rules! parts {
        ($($test:ident: $part:literal),* $(,)?) => {
            const PARTS: &[usize] = &[$($part),*];
            $(
                #[test]
                fn $test() {
                    draws($part);
                }
            )*
        };
    }
    parts! {
        part_0: 0, part_1: 1, part_2: 2, part_3: 3,
        part_4: 4, part_5: 5, part_6: 6, part_7: 7,
    }

    /// The screens of part `part`: one in [`PARTS`] of them, so that a
    /// family of large ones is shared out.
    fn screens_of(part: usize) -> Vec<&'static str> {
        NAMES.into_iter().skip(part).step_by(PARTS.len()).collect()
    }

    /// Every screen is in one part, and has one picture per state, none
    /// overwritten by another screen built from the same spec (skulls and
    /// skulls.h1).
    #[test]
    fn the_parts_are_every_screen_and_every_states_files_are_its_own() {
        let mut drawn: Vec<_> = PARTS.iter().flat_map(|p| screens_of(*p)).collect();
        let mut names = NAMES.to_vec();
        drawn.sort_unstable();
        names.sort_unstable();
        assert_eq!(drawn, names);
        let mut stems = std::collections::BTreeSet::new();
        for name in NAMES {
            for (state, _) in states(name).unwrap() {
                let stem = format!("{name}-{state}");
                assert!(stems.insert(stem.clone()), "{stem} is two states' file");
            }
        }
    }

    /// Part `part`'s states: their files, and the layout checks that need no
    /// art.
    fn draws(part: usize) {
        let dir = std::env::temp_dir().join(format!("h2-ui-sheet-{part}-{}", timeline::process_id()));
        let from = preview::From::Synthetic;
        let names = screens_of(part);
        let sheet = preview::write_sheet_of(&from, &dir, &names).unwrap();
        assert!(sheet.exists());
        let mut issues = Vec::new();
        for name in &names {
            let all = states(name).unwrap();
            assert!(!all.is_empty(), "{name}");
            for (state, spec) in all {
                let stem = format!("{name}-{state}");
                assert!(dir.join(format!("{stem}.png")).exists(), "{stem}");
                let json = std::fs::read(dir.join(format!("{stem}.json"))).unwrap();
                let json: serde_json::Value = serde_json::from_slice(&json).unwrap();
                assert_eq!(json["state"], state.as_str(), "{stem}");
                if stem == "signin-code-code-wrong" {
                    assert!(json["widgets"].as_array().unwrap().iter().any(|w| w["id"] == "title"));
                }
                let v = from.view(&spec, &state).unwrap();
                let r = layout::check(&v, from.source(), &layout::Rules::for_spec(&spec));
                issues.extend(r.issues.iter().filter(|i| !known(name, i)).map(|i| format!("{name}/{state}: {i}")));
            }
        }
        assert!(issues.is_empty(), "{issues:#?}");
        std::fs::remove_dir_all(&dir).ok();
    }
}

/// The faults our screens have today, `screen: kind widgets`: a picture at
/// a size that is not its own (`soft`), one frame picture over another
/// (`frames_overlap`), a legend that does not say how to leave
/// (`no_back`). It only gets shorter: a new fault is mended, and one that is
/// mended comes off.
const FAULTS: &[&str] = &[];

/// The faults of `kinds` over every state of every screen drawn from
/// `from`, against [`FAULTS`].
fn hold_faults(from: &crate::ui_kit::preview::From<'_>, kinds: &[&str]) {
    let mut found = std::collections::BTreeMap::new();
    for name in NAMES {
        for (state, spec) in states(name).unwrap() {
            let view = from.view(&spec, &state).unwrap();
            for f in crate::ui_kit::findings::of_state(from, &spec, &view).unwrap().findings {
                if kinds.contains(&f.kind.as_str()) {
                    let fault = format!("{name}: {} {}", f.kind, f.ids.join(" "));
                    found.entry(fault).or_insert_with(|| format!("{state}: {}", f.text));
                }
            }
        }
    }
    let new: Vec<_> = found.iter().filter(|(fault, _)| !FAULTS.contains(&fault.as_str())).collect();
    assert!(new.is_empty(), "mend these (docs/extensions/game/ui-builder.md \"The checks\"): {new:#?}");
    let listed = |fault: &&&str| kinds.iter().any(|k| fault.contains(&format!(": {k} ")));
    let mended: Vec<_> = FAULTS.iter().filter(listed).filter(|f| !found.contains_key(**f)).collect();
    assert!(mended.is_empty(), "these are mended: take them off FAULTS: {mended:#?}");
}

/// Every screen of ours, on a view or placed by hand, says how to leave it.
#[test]
fn every_screen_says_how_to_leave() {
    hold_faults(&crate::ui_kit::preview::From::Synthetic, &["no_back"]);
}

/// With the disc: no screen of ours has a picture at the wrong size, or a
/// frame over another.
#[test]
fn every_picture_is_its_own_size_and_clear_of_the_others() {
    let Some(iso) = disc_iso() else { return };
    let disc = crate::ui_kit::preview::Disc::open(&iso).unwrap();
    hold_faults(&crate::ui_kit::preview::From::Disc(&disc), &["soft", "frames_overlap"]);
}

/// With the disc (`disc/halo2.iso`, or `H2_DISC`): every screen checked
/// against the real list geometry and fonts, and, with
/// `H2_UI_PREVIEW_DIR` set, drawn there. Skipped without a disc.
#[test]
fn preview_and_check_against_the_disc() {
    let Some(iso) = disc_iso() else { return };
    let disc = crate::ui_kit::preview::Disc::open(&iso).unwrap();
    // The geometry without a disc is the disc's, layout for layout.
    for name in ["coop", "skulls"] {
        let place = sample(name).unwrap().list;
        let d = disc.geometry(place).unwrap();
        let f = crate::ui_kit::view::Geometry::fallback(place);
        assert_eq!(f, d, "{name}: Geometry::fallback differs from the disc");
    }
    for base in [
        crate::ui_kit::dialog::DialogBase::Large,
        crate::ui_kit::dialog::DialogBase::Small,
        crate::ui_kit::dialog::DialogBase::QuickOptions,
        crate::ui_kit::dialog::DialogBase::ValuePicker,
    ] {
        assert_eq!(
            crate::ui_kit::dialog::DialogGeometry::fallback_for(base),
            disc.dialog_geometry_for(base).unwrap(),
            "DialogGeometry::fallback_for({base:?}) differs from the disc"
        );
    }
    // The value picker's description block and list are
    // `low_level_settings`' own.
    {
        use crate::ui_kit::dialog::{
            PICKER_ANIMATION, PICKER_HELP_TEXT, PICKER_LIST, PICKER_LIST_ROWS,
            VALUE_PICKER_SCREEN_ID,
        };
        let picker = disc
            .screen(VALUE_PICKER_SCREEN_ID)
            .expect("low_level_settings");
        assert_eq!(picker.header_layout(), 2, "the large dialog's header");
        let pane = &picker.panes[0];
        assert_eq!(pane.animation.0, PICKER_ANIMATION);
        let help = &pane.text_blocks[0];
        let r = help.rect;
        assert_eq!([r.top, r.left, r.bottom, r.right], PICKER_HELP_TEXT.rect);
        assert_eq!(help.font, PICKER_HELP_TEXT.font);
        assert_eq!(help.text_color, PICKER_HELP_TEXT.colour);
        assert_eq!(help.animation.0, PICKER_HELP_TEXT.animation);
        let list = &pane.lists[0];
        assert_eq!(list.skin, PICKER_LIST.skin);
        assert_eq!([list.anchor.x, list.anchor.y], PICKER_LIST.anchor);
        assert_eq!(list.visible_items as usize, PICKER_LIST_ROWS);
    }
    // Quick Options' help line, name line and list, which our settings
    // dialogs' header and rows use, are its tag's own, and those pages
    // are laid out as Quick Options on the disc's geometry too.
    {
        use crate::ui_kit::dialog::{
            QUICK_ANIMATION, QUICK_HELP_TEXT, QUICK_LIST, QUICK_LIST_ROWS,
            QUICK_OPTIONS_SCREEN_ID,
        };
        let quick = disc.screen(QUICK_OPTIONS_SCREEN_ID).expect("quick_options");
        let pane = &quick.panes[0];
        assert_eq!(pane.animation.0, QUICK_ANIMATION);
        let help = &pane.text_blocks[0];
        let r = help.rect;
        assert_eq!([r.top, r.left, r.bottom, r.right], QUICK_HELP_TEXT.rect);
        assert_eq!(help.font, QUICK_HELP_TEXT.font);
        assert_eq!(help.text_color, QUICK_HELP_TEXT.colour);
        assert_eq!(help.animation.0, QUICK_HELP_TEXT.animation);
        assert_eq!(
            help.flags & 3,
            1,
            "left-justified, as TextBlock::bytes writes"
        );
        // The variant-name line, where a settings dialog of ours names
        // what its window changes.
        let name = &pane.text_blocks[1];
        let r = name.rect;
        let q = crate::ui_kit::dialog::QUICK_NAME_TEXT;
        assert_eq!([r.top, r.left, r.bottom, r.right], q.rect);
        assert_eq!((name.font, name.animation.0), (q.font, q.animation));
        assert!(
            name.text_color.iter().all(|c| (c - 1.0).abs() < 0.02),
            "white: {:?}",
            name.text_color
        );
        // A settings dialog's about block is the help line's own
        // block, in its font, colour and animation.
        {
            use crate::ui_kit::dialog::SETTINGS_ABOUT_TEXT as ABOUT;
            assert_eq!(ABOUT.rect, [help.rect.top, help.rect.left, help.rect.bottom, help.rect.right]);
            assert_eq!(
                (ABOUT.font, ABOUT.colour, ABOUT.animation),
                (help.font, help.text_color, help.animation.0)
            );
        }
        let list = &pane.lists[0];
        assert_eq!(list.skin, QUICK_LIST.skin);
        assert_eq!([list.anchor.x, list.anchor.y], QUICK_LIST.anchor);
        assert_eq!(list.visible_items as usize, QUICK_LIST_ROWS);
        // Its game type picture, where our pages show their icons:
        // the block, and `mp_games2`'s icons, 40 x 40 each.
        {
            use crate::ui_kit::dialog::{
                QUICK_PICTURE, QUICK_PICTURE_DEPTH, QUICK_PICTURE_SIZE, icon,
            };
            assert_eq!(QUICK_PICTURE.screen_id, QUICK_OPTIONS_SCREEN_ID as u32);
            assert_eq!(QUICK_PICTURE.pane, 0);
            let pic = &pane.bitmaps[QUICK_PICTURE.bitmap as usize];
            assert_eq!([pic.top_left.x, pic.top_left.y], QUICK_PICTURE.at);
            assert_eq!(pic.animation.0, QUICK_PICTURE.animation);
            assert_eq!(pic.image, QUICK_PICTURE.image);
            assert_eq!(pic.render_depth_bias, QUICK_PICTURE_DEPTH);
            assert_eq!(
                crate::ui_kit::dialog::DialogBase::QuickOptions.content_bitmaps(),
                [QUICK_PICTURE.bitmap as u16],
                "the base's own picture is left out; ours goes there"
            );
            for i in 0..icon::COUNT {
                let img = disc
                    .image(pic.bitmap, i as i16)
                    .unwrap_or_else(|| panic!("mp_games2 has no image {i}"));
                assert_eq!(img.height as u16, QUICK_PICTURE_SIZE[1], "image {i}");
                assert!(
                    (img.width as u16).abs_diff(QUICK_PICTURE_SIZE[0]) <= 1,
                    "image {i}: {} wide",
                    img.width
                );
            }
            assert!(disc.image(pic.bitmap, icon::COUNT as i16).is_none());
            // Our settings dialogs' copy in the disc's font: the name
            // and the about one line each, each row's help two at most.
            use crate::ui_kit::dialog::{QUICK_NAME_TEXT, SETTINGS_ABOUT_TEXT, SETTINGS_HELP_TEXT};
            let lines = |text: &str, b: crate::list_class::TextBlock| {
                let width = i32::from(b.rect[3]) - i32::from(b.rect[1]);
                crate::ui_kit::spec::wrap(text, width, &|t| disc.fonts.width(b.font, t)).len()
            };
            for name in QUICK_PAGES {
                let s = sample(name).unwrap();
                assert_eq!(lines(&s.texts[0].text, QUICK_NAME_TEXT), 1, "{name}: the name");
                assert_eq!(lines(&s.texts[1].text, SETTINGS_ABOUT_TEXT), 1, "{name}: the about");
                for r in s.rows {
                    let help = r.description.unwrap_or_default();
                    assert!(lines(&help, SETTINGS_HELP_TEXT) <= 2, "{name}: {help:?}");
                }
            }
        }
        for name in QUICK_PAGES {
            assert_quick_options_inside(&crate::ui_kit::preview::From::Disc(&disc), name);
        }
    }
    // A mod's page: the pregame lobby's own blocks (pane 0), and the
    // page laid out as the lobby on the disc's geometry too.
    {
        use crate::mods_screen::page_layout as l;
        let lobby = disc
            .screen(l::LOBBY_SCREEN_ID as i16)
            .expect("pregame_lobby");
        let pane = &lobby.panes[0];
        let body = &pane.text_blocks[0];
        let r = body.rect;
        assert_eq!([r.top, r.left, r.right], [135, -258, 45]);
        assert_eq!(l::BODY.rect[..2], [r.top, r.left]);
        // The lobby's status text is conduit-13 (font 4); the page sets
        // its body in conduit-12 (font 1) on purpose, so the body and its hint fit.
        assert_eq!((body.font, l::BODY.font), (4, 1));
        assert_eq!(
            (body.text_color, body.animation.0),
            (l::BODY.colour, l::BODY.animation)
        );
        assert_eq!(body.render_depth_bias, l::TEXT_BIAS);
        // The table column's first row: a value (right) and a name. The
        // page's facts start level with it and keep its pitch.
        let value = &pane.text_blocks[11];
        let r = value.rect;
        let view = l::view();
        let fact = |k: usize| view.rect(&l::text_id(l::fact_label(k))).unwrap();
        assert_eq!([r.top, r.left, r.bottom], [fact(0)[0], 118, fact(0)[2]]);
        assert_eq!(value.flags & 3, 2, "right-justified");
        assert_eq!(value.text_color, l::PALE_BLUE);
        let next = &pane.text_blocks[12];
        assert_eq!(value.rect.top - next.rect.top, fact(0)[0] - fact(1)[0]);
        for (spec, size) in l::ART.iter().zip(l::ART_SIZES) {
            let b = &pane.bitmaps[spec.bitmap as usize];
            assert_eq!([b.top_left.x, b.top_left.y], spec.at);
            assert_eq!(b.animation.0, spec.animation);
            assert_eq!(b.image, spec.image);
            let _ = size;
        }
        let pic = &pane.bitmaps[l::PICTURE.bitmap as usize];
        assert_eq!(pic.animation.0, l::PICTURE.animation);
        assert_eq!(pic.image, l::PICTURE.image);
        assert_lobby_inside(&crate::ui_kit::preview::From::Disc(&disc));
    }
    // Every state passes the layout checks on the disc's art and fonts,
    // the art ones included, with our art where the package appends it.
    let art = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/ui/art");
    assert!(disc.add_package_art(&art) > 0, "no art in {}", art.display());
    let mut issues = Vec::new();
    for name in NAMES {
        for (state, spec) in states(name).unwrap() {
            let v = disc.view(&spec, &state).unwrap();
            let r = crate::ui_kit::layout::check(
                &v,
                &disc,
                &crate::ui_kit::layout::Rules::for_spec(&spec),
            );
            assert!(r.skipped.is_empty(), "{name}/{state}: {:?}", r.skipped);
            for n in &r.notes {
                eprintln!("note: {name}/{state}: {n}");
            }
            issues.extend(
                r.issues
                    .iter()
                    .filter(|i| !known(name, i))
                    .map(|i| format!("{name}/{state}: {i}")),
            );
        }
    }
    for i in &issues {
        logging::info!(target: "layout", "{i}");
    }
    // The sheet first, so a finding can be looked at.
    if let Some(dir) = std::env::var_os("H2_UI_SHEET_DIR") {
        let from = crate::ui_kit::preview::From::Disc(&disc);
        let path =
            crate::ui_kit::preview::write_sheet(&from, std::path::Path::new(&dir)).unwrap();
        eprintln!("wrote {}", path.display());
    }
    assert!(issues.is_empty(), "{} layout findings", issues.len());
    let out = std::env::var_os("H2_UI_PREVIEW_DIR").map(std::path::PathBuf::from);
    let mut report = Vec::new();
    for name in NAMES {
        let s = sample(name).unwrap();
        let g = disc.geometry(s.list).unwrap();
        eprintln!(
            "{name}: list at {:?}, {} visible, items {} high, label {:?} font {} ({:?}), value {:?}",
            g.anchor,
            g.visible,
            g.item_height,
            g.label.0,
            g.label.1,
            disc.fonts.file(g.label.1).map(|f| f.0),
            g.value
        );
        for f in disc.check(&s).unwrap() {
            report.push(format!("{name}: {f}"));
        }
        if let Some(dir) = &out {
            std::fs::create_dir_all(dir).unwrap();
            for focus in [0, s.rows.len().saturating_sub(1)] {
                let f = ScreenSpec { focus, ..s.clone() };
                let path = dir.join(format!("{name}-focus{focus}.png"));
                disc.render(&f).unwrap().write_png(&path).unwrap();
                eprintln!("wrote {}", path.display());
            }
        }
    }
    for r in &report {
        logging::info!(target: "finding", "{r}");
    }
    assert!(report.is_empty(), "{} findings", report.len());
}


/// Every screen on a view, in every state, on the disc's own fonts and
/// pictures: nothing is cut off, meets, leaves its panel or the safe area,
/// or goes soft. With words a third longer, as a translation's may be, each
/// thing wrong is a text's length, which the finding offers to mend. The
/// menus are one size at every window and are never split.
#[test]
fn the_screens_on_a_view_are_clean_and_say_what_longer_words_do() {
    use crate::ui_kit::findings::{Mend, of_state, of_view};
    use crate::ui_kit::layout::Rules;
    use crate::ui_kit::preview::{Disc, From, words};
    let Some(iso) = disc_iso() else { return };
    let disc = Disc::open(&iso).unwrap();
    let from = From::Disc(&disc);
    let mut wrong = Vec::new();
    for name in NAMES {
        if crate::ui_kit::data::screen(name).is_none_or(|d| d.view.is_none()) {
            continue;
        }
        for (state, spec) in states(name).unwrap() {
            let view = from.view(&spec, &state).unwrap();
            let r = of_state(&from, &spec, &view).unwrap();
            assert_eq!(r.skipped, Vec::<&str>::new(), "{name}/{state}");
            wrong.extend(
                r.findings
                    .iter()
                    .filter(|f| f.kind != "contrast" || !f.ids.iter().all(|id| id.starts_with("row.")))
                    .map(|f| format!("{name}/{state}: {f}")),
            );
            // The state filled to the brim has no room for longer words.
            if state == crate::ui_kit::views::FULL {
                continue;
            }
            let mut long = view.clone();
            words::say_over(&mut long, tags::say::Say::Stretched, from.source());
            let faults = disc.faults(&long, false);
            let r = of_view(&long, from.source(), Rules::for_spec(&spec), faults);
            for f in r.findings.iter().filter(|f| f.kind == "cut_off") {
                assert!(f.at.is_some() && f.past.is_some_and(|p| p.by > 0), "{name}/{state}: {f:?}");
                assert!(f.mends.iter().any(|m| matches!(m, Mend::Words { .. })), "{name}/{state}: {f:?}");
            }
            // A description breaks its lines, and has the lines to.
            wrong.extend(
                r.findings
                    .iter()
                    .filter(|f| f.kind == "cut_off" && f.ids == ["description"])
                    .map(|f| format!("{name}/{state}, longer words: {f}")),
            );
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The catalogue's pictures are on the disc, at the sizes it gives them; the
/// ones a match alone has are not in the main menu's map, and the glyphs we
/// draw into the fonts are not in the disc's.
#[test]
fn the_catalogues_icons_are_on_the_disc_at_their_sizes() {
    use crate::ui_kit::icons::{self, Art, Place};
    let Some(iso) = disc_iso() else { return };
    let disc = crate::ui_kit::preview::Disc::open(&iso).unwrap();
    let ours = |tag: &str, image: i16| {
        crate::ui_art::ALL.iter().any(|set| {
            let named = tag == set.bitmap || tag.rsplit('\\').next() == Some(set.bitmap);
            named && set.retail_images.map_or(tag.ends_with("difficulty_options") && image >= 4, |n| image >= n)
        }) || tag == crate::ui_art::VR_CONTROLS.bitmap
    };
    let mut wrong = Vec::new();
    for icon in icons::all() {
        let drawn = [(icon.art(), Some(icon.size))].into_iter().chain(icon.small.iter().map(|a| (a, None)));
        for (art, size) in drawn {
            let Art::Picture { tag, image } = art else { continue };
            if ours(tag, *image) {
                continue;
            }
            let got = disc.icon(art).map(|i| [i.width as u16, i.height as u16]);
            let right = match icon.place {
                Place::Match => got.is_none(),
                _ => got.is_some() && size.is_none_or(|s| got == Some(s)),
            };
            if !right {
                wrong.push(format!("{}: {tag} {image} is {got:?}, not {:?}", icon.name, icon.size));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Each picture of the catalogue that a page can have is drawn through a
/// block of the game's that shows its bitmap, with the image the block has.
#[test]
fn an_icon_on_a_page_has_a_block_of_the_games() {
    use crate::ui_kit::parts::BLOCKS;
    use crate::ui_kit::preview::Disc;
    let Some(iso) = disc_iso() else { return };
    let disc = Disc::open(&iso).unwrap();
    let mut wrong = Vec::new();
    for b in BLOCKS {
        let screen = disc.screen(b.screen);
        let block = screen.as_ref().and_then(|s| s.panes.get(usize::from(b.pane))?.bitmaps.get(usize::from(b.index)));
        let art = crate::ui_kit::view::Art::Screen { screen_id: b.screen, pane: b.pane, index: b.index, image: b.image };
        let tag = disc.art_bitmap(&art).map(|(tag, _)| tag);
        if tag.as_deref() != Some(b.tag) || block.map(|x| x.image) != Some(b.image) {
            wrong.push(format!("{b:?}: {tag:?}, image {:?}", block.map(|x| x.image)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
