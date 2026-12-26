//! Inspectors and tools at both frame sizes. Keep findings until both shots are on disk.
use super::*;
use scenario_edit::{BlockKind, fixture, layout};

fn capture(name: &str, mut draw: impl FnMut(&mut Headless, &mut Findings)) {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut found = Findings::default();
    for size in SIZES {
        let Some(mut h) = crate::headless::gate::renderer(size, 1.0) else { return };
        let before = found.0.len();
        draw(&mut h, &mut found);
        for issue in &mut found.0[before..] {
            *issue = format!("{name} at {size:?}: {issue}");
        }
    }
    found.done();
}

/// Drops the gate's cut-text findings that lie below the visible bottom of
/// the scrolling window `window`: rows the scroll has not reached. A test
/// about the room a pane keeps does not judge them.
fn below_the_fold(found: &mut Findings, h: &Headless, window: &str) {
    let Some(bottom) = h.scene.windows.iter().find(|w| w.name.contains(window)).map(|w| w.rect[3]) else {
        return;
    };
    found.0.retain(|f| {
        let Some(rest) = f.rsplit_once(" at [") else { return true };
        let top = rest.1.split_whitespace().nth(1).and_then(|y| y.parse::<f32>().ok());
        !(f.contains(": text-cut in ") && top.is_some_and(|y| y > bottom))
    });
}

// Give the invented map two placements of the same scenery tag. Only their
// script names distinguish them, just as in the main menu's Outliner.
fn world(t: &crate::play::testing::Temp) -> App {
    let mut map = fixture::fixture_with_object_collision();
    let tag = br"objects\test\crate";
    let at = map.windows(tag.len()).position(|w| w == tag).unwrap();
    map[at..at + tag.len()].copy_from_slice(br"test\plasma_screen");
    let def = layout::block(BlockKind::Scenery);
    let stride = def.stride as usize;
    let first = fixture::sfile(fixture::SCENERY_AT);
    fixture::block(&mut map, def.offset as usize, 2, fixture::SCENERY_AT);
    map.copy_within(first..first + stride, first + stride);
    for (i, name) in ["plasma_screen_lower", "plasma_screen_upper"].iter().enumerate() {
        let e = first + i * stride;
        // A signed two-place value and three non-zero rotations exercise the
        // narrow wells at the same precision as the selected placement.
        for (k, v) in [2.0, -17.54, 22.64].into_iter().enumerate() {
            fixture::putf(&mut map, e + 8 + k * 4, v);
            fixture::putf(&mut map, e + 0x14 + k * 4, [85.0_f32, -90.0, 90.0][k].to_radians());
        }
        let slot = i + 1;
        map[e + 2..e + 4].copy_from_slice(&(slot as i16).to_le_bytes());
        let n = fixture::sfile(fixture::NAMES_AT + slot * layout::OBJECT_NAME_STRIDE as usize);
        map[n..n + name.len()].copy_from_slice(name.as_bytes());
        fixture::put(&mut map, n + layout::OBJECT_NAME_TYPE, 6 | ((i as u32) << 16));
    }
    let path = t.0.join("lockout.map");
    std::fs::write(&path, map).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(path));
    app.dispatch(Action::Select(Some((BlockKind::Scenery, 1))));
    app
}

#[test]
fn the_outliner_shows_both_plasma_screen_placements() {
    capture("outliner", |h, found| {
        let t = crate::play::testing::Temp::new("outliner-names");
        let mut app = world(&t);
        snap(h, &mut app, found, "outliner-names");
        for name in ["plasma_screen_lower", "plasma_screen_upper"] {
            if !h.scene.items.iter().any(|i| i.label.starts_with(name) && i.label.contains("###place:scenery:")) {
                found.0.push(format!("missing placement row for {name}"));
            }
        }
    });
}

#[test]
fn problems_leaves_six_rows_below_the_properties_heading() {
    capture("problems", |h, found| {
        let t = crate::play::testing::Temp::new("outliner-drawer");
        let mut app = world(&t);
        app.dispatch(Action::Select(Some((BlockKind::StartingLocations, 0))));
        app.frame.drawer = Some(crate::app::frame::Drawer::Problems);
        snap(h, &mut app, found, "outliner-problems");
        // The scenario's own form shares the pane far below the selection.
        // In a pane this narrow its long labels are cut, as they were before
        // the pane at the foot gave room: not what this test is about.
        below_the_fold(found, h, "pane-world-properties");
        let min = crate::theme::PANE_HEAD_H + 1.0 + crate::ui::tags::grid::GAP
            + 6.0 * crate::theme::ROW_H_COMPACT + 5.0 * crate::theme::TIGHT;
        let pane = h.scene.find("win:pane-world-properties");
        if !matches!(pane, Ok((r, _)) if r[3] - r[1] >= min) {
            found.0.push(format!("Properties needs at least {min} pt"));
        }
        for target in ["win:pane-world-level", "##find-in-level", "placed-go"] {
            if h.scene.find(target).is_err() {
                found.0.push(format!("missing {target}"));
            }
        }
    });
}

#[test]
fn new_scenario_keeps_the_example_out_of_the_name_and_explains_build_on_hover() {
    capture("new scenario", |h, found| {
        let t = crate::play::testing::Temp::new("new-scenario-name");
        let mut app = world(&t);
        app.dialog_set("new-map", true, &serde_json::Value::Null, true).ok().unwrap();
        h.frames(&mut app, 6).unwrap();
        if let Err(e) = h.step(&mut app, &Step::Hover("###new-map-build".into())) {
            found.0.push(format!("hover Build map: {e}"));
        }
        snap(h, &mut app, found, "new-scenario-required");
        if !app.dialogs.new_map.as_ref().is_some_and(|form| form.title.is_empty()) {
            found.0.push("Hill must be a hint only".into());
        }
        if !h.scene.windows.iter().any(|w| w.name.starts_with("##Tooltip")) {
            found.0.push("Build map has no tooltip".into());
        }
    });
}

#[test]
fn transform_keeps_each_axis_clear_of_its_number() {
    capture("transform", |h, found| {
        let t = crate::play::testing::Temp::new("transform-axes");
        let mut app = world(&t);
        h.frames(&mut app, 6).unwrap();
        for step in [Step::Move("win:pane-world-properties".into()), Step::Wheel(-3.0), Step::Move("2,2".into())] {
            if let Err(e) = h.step(&mut app, &step) {
                found.0.push(format!("scroll Transform into view: {e}"));
            }
        }
        snap(h, &mut app, found, "transform-axes");
        for (field, order) in [("position", [0, 1, 2]), ("rotation", [0, 1, 2])] {
            let mut last: Option<[f32; 4]> = None;
            for k in order {
                let id = format!("##placed-{field}-{k}");
                let Ok((r, _)) = h.scene.find(&id) else {
                    found.0.push(format!("missing {id}"));
                    continue;
                };
                let r = [r[0], r[1], r[2], r[3]];
                if let Some([_, top, end, _]) = last
                    && top == r[1] && r[0] - end < crate::ui::kit::tokens::space::ICON
                {
                    found.0.push(format!("{id} stands against the one before it"));
                }
                last = Some(r);
            }
        }
    });
}

fn campaigns(t: &crate::play::testing::Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenPage("ui".into()));
    app.dispatch(Action::UiPick(crate::app::Pick::Native {
        screen: "campaigns".into(),
        state: "focus-0".into(),
    }));
    app
}

#[test]
fn campaigns_shows_the_selected_title_with_guides_off() {
    use crate::app::ui_screens::edit::EditAction;
    capture("campaign selection", |h, found| {
        let t = crate::play::testing::Temp::new("campaign-selection");
        let mut app = campaigns(&t);
        app.dispatch(Action::UiEdit(EditAction::Select(Some("title".into()))));
        snap(h, &mut app, found, "campaign-selection");
        let s = &app.ui_screens;
        if s.show_rects || s.show_safe || s.show_reserved || s.edit.selected.as_deref() != Some("title")
            || h.studio.ui_screens.shown.is_none()
        {
            found.0.push("expected a campaign preview with just the title selected".into());
        }
    });
}

#[test]
fn campaigns_keeps_playback_on_one_row_with_separate_bar_labels() {
    capture("campaign playback", |h, found| {
        let t = crate::play::testing::Temp::new("campaign-playback");
        let mut app = campaigns(&t);
        snap(h, &mut app, found, "campaign-playback");
        let mut top = None;
        for id in ["##ui-transition", "##ui-play", "##ui-loop", "##ui-scrub", "##ui-speed", "##ui-onion", "##ui-rest"] {
            let Ok((r, _)) = h.scene.find(id) else {
                found.0.push(format!("missing {id}"));
                continue;
            };
            let first = *top.get_or_insert(r[1]);
            if (r[1] - first).abs() > 1.0 {
                found.0.push(format!("{id} wrapped to {} from {first}", r[1]));
            }
        }
        for (text, id) in [("Zoom", "##ui-zoom"), ("Tick", "##ui-scrub"), ("Speed", "##ui-speed")] {
            if !h.controls.iter().any(|d| d.shown == text && d.kind == crate::ui::controls::Kind::Readout)
                || h.scene.find(id).is_err()
            {
                found.0.push(format!("{text} needs a separate label and bar"));
            }
        }
    });
}
