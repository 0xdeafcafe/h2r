//! History, Saved entries and the tag's last save, over an invented map.
//! Each state writes one PNG under `<temp>/studio-frame-shots/history-tab/`
//! at 1440x900 and 1100x760 before the test reports missing UI.
use super::*;

use ::workspace::journal;
use dear_imgui_rs::Key;

use content::package::{Kind, Maps};
use crate::app::changes_view::By;
use crate::app::edit_target::TagsOf;
use crate::app::graph::{Address, tests::Temp};
use crate::app::shell::{LinkPage, Page};
use crate::app::{Action, Doc, TagAction, TagWrite};
use crate::script::{Button, Step};

const PACKAGE: &str = "reach-br";
const SIZES: [[f32; 2]; 2] = [[1440.0, 900.0], [1100.0, 760.0]];

fn save_speed(app: &mut App, speed: f32, author: &str) -> Option<String> {
    let tag = crate::app::tag_tests::weap_id();
    app.dispatch(Action::Tag(TagAction::Write(TagWrite {
        tag, address: crate::app::tag_tests::WEAP, bytes: speed.to_le_bytes().to_vec(), label: "Speed".into(), merge: None,
    })));
    app.dispatch(Action::Tag(TagAction::Seal));
    crate::app::package_journal::as_by(author, || {
        app.save_tags(TagsOf::Open, PACKAGE, Some(tag), Some(Maps::Names(vec!["example".into()])))
            .ok()?.change.map(|c| c.id)
    })
}

fn open_tag(h: &mut Headless, app: &mut App) {
    let tag = crate::app::tag_tests::weap_id();
    app.frame.chain.restore(None);
    app.hop_to(app.tag_address(tag).expect("fixture tag"), "data");
    if app.front_doc() != Some(Doc::Tag(tag)) {
        app.dispatch(Action::OpenDoc(Doc::Tag(tag)));
    }
    let _ = h.frames(app, 4);
}

fn open_saved_entry(h: &mut Headless, app: &mut App, package: &str, change: &str) {
    let address = Address::Other { kind: "pkg".into(), rest: package.into() };
    app.hop_to(address, &format!("change/{change}"));
    app.open_package_saves(package);
    let _ = h.frames(app, 4);
}

fn picked_from_tag(app: &App, change: &str) -> bool {
    let key = format!("change:{PACKAGE}/{change}");
    app.front_page() == Page::Link(LinkPage::History)
        && app.past.page.picked.as_deref() == Some(key.as_str())
        && app.changes_page.entry.as_deref() == Some(change)
        && !app.past.page.saves_open
}

fn click(h: &mut Headless, app: &mut App, id: &str, context: &str, missing: &mut Vec<String>) {
    if let Err(e) = h.step(app, &Step::Click(id.into(), Button::Left)).and_then(|()| h.frames(app, 3)) {
        missing.push(format!("{context}: {id}: {e}"));
    }
}

fn expect(h: &Headless, id: &str, context: &str, missing: &mut Vec<String>) {
    if h.scene.find(id).is_err() {
        missing.push(format!("{context}: no {id}"));
    }
}

fn shot(h: &mut Headless, app: &mut App, dir: &Path, name: &str, [w, height]: [f32; 2], missing: &mut Vec<String>) {
    let path = dir.join(format!("{name}-{w}x{height}.png"));
    if let Err(e) = h.screenshot(app, 4, &path) {
        missing.push(format!("{}: {e}", path.display()));
    }
}

fn text_change(app: &App) {
    crate::app::package_journal::as_by("chat", || {
        for score in [25, 50] {
            crate::app::package_doc::put_item_file(
                &app.data_root(), PACKAGE, Kind::Rules, "rules/slayer.rules", Maps::default(),
                &format!("rules \"Slayer\" 1\ntype slayer\nuses slayer\nsettings {{\n    score_limit = {score}\n}}\n"),
            ).unwrap();
        }
    });
    app.packages_changed();
}

pub(super) fn with_changes(h: &mut Headless, dir: &Path, context: &str, missing: &mut Vec<String>) -> App {
    let (mut app, ..) = crate::app::tag_tests::app(dir);
    app.frame.world_beside = Some(false);
    app.frame.aside_folded = false;
    for (id, name) in [(PACKAGE, "Reach BR"), ("empty", "New tuning")] {
        crate::app::package_doc::new(&app.data_root(), id, name).unwrap();
    }
    app.packages_changed();
    open_tag(h, &mut app);
    let first = save_speed(&mut app, 3.0, journal::OWNER);
    let agent = save_speed(&mut app, 4.0, "agent:weapon-tuning");
    if (first.as_deref(), agent.as_deref()) != (Some("c-0001"), Some("c-0002")) {
        missing.push(format!("{context}: tag saves wrote {first:?} and {agent:?}"));
    }
    text_change(&app);
    app
}

pub(super) fn show_history(h: &mut Headless, app: &mut App) {
    open_saved_entry(h, app, PACKAGE, "c-0002");
}

#[test]
fn saved_entries_renames_the_focused_save_and_escape_cancels_the_draft() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer(SIZES[0], 1.0) else { return };
    let fixture = Temp::new("rename-saved-entry");
    let mut missing = Vec::new();
    let mut app = with_changes(&mut h, &fixture.path("."), "rename save", &mut missing);
    assert!(missing.is_empty(), "{missing:?}");
    show_history(&mut h, &mut app);
    let name = |app: &App| app.change_read(PACKAGE, "c-0002").unwrap().name;
    let before = name(&app);
    let mut step = |step: Step, app: &mut App| {
        h.step(app, &step).unwrap();
        h.frames(app, 3).unwrap();
    };
    let row = || Step::Click("##changes-entry-c-0002".into(), Button::Left);
    step(row(), &mut app);
    step(Step::Key(Key::F2, 1), &mut app);
    step(Step::Type("Discard this name".into()), &mut app);
    step(Step::Key(Key::Escape, 1), &mut app);
    assert_eq!(name(&app), before);
    assert!(app.past.page.saves_open);
    step(row(), &mut app);
    step(Step::Key(Key::F2, 1), &mut app);
    step(Step::Type("Replace this draft".into()), &mut app);
    step(Step::Key(Key::F2, 1), &mut app);
    step(Step::Type("Reach tuning".into()), &mut app);
    step(Step::Key(Key::Enter, 1), &mut app);
    assert_eq!(name(&app), "Reach tuning");

    step(Step::Click("##history-saves-find".into(), Button::Left), &mut app);
    step(Step::Type("Reach".into()), &mut app);
    assert!(!app.changes_page.find.is_empty());
    step(Step::Key(Key::Escape, 1), &mut app);
    assert!(app.changes_page.find.is_empty());
    assert!(app.past.page.saves_open);
}

#[test]
fn package_saves_and_tag_links_at_two_windows() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = super::frame_shots::out_dir().join("history-tab");
    std::fs::create_dir_all(&dir).unwrap();
    let mut missing = Vec::new();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else { continue };
        let context = format!("{}x{}", size[0], size[1]);
        let fixture = Temp::new(&format!("history-shot-{}", size[0]));
        let mut app = with_changes(&mut h, &fixture.path("."), &context, &mut missing);

        h.frames(&mut app, 4).unwrap();
        click(&mut h, &mut app, "##status-row>###tag-save-outcome", &context, &mut missing);
        expect(&h, "win:###pane-tag-changes", &context, &mut missing);
        click(&mut h, &mut app, "###tag-last-save", &context, &mut missing);
        shot(&mut h, &mut app, &dir, "receipt", size, &mut missing);
        for id in ["###menu-tag-receipt-rename", "###menu-tag-receipt-move", "###menu-tag-receipt-history"] {
            expect(&h, id, &context, &mut missing);
        }
        click(&mut h, &mut app, "###menu-tag-receipt-move", &context, &mut missing);
        shot(&mut h, &mut app, &dir, "move", size, &mut missing);
        expect(&h, "##changes-move-ok", &context, &mut missing);
        click(&mut h, &mut app, "##changes-move-cancel", &context, &mut missing);
        click(&mut h, &mut app, "###tag-last-save", &context, &mut missing);
        click(&mut h, &mut app, "###menu-tag-receipt-rename", &context, &mut missing);
        shot(&mut h, &mut app, &dir, "rename", size, &mut missing);
        expect(&h, "##changes-rename-name", &context, &mut missing);
        click(&mut h, &mut app, "##changes-rename-cancel", &context, &mut missing);
        click(&mut h, &mut app, "###tag-last-save", &context, &mut missing);
        click(&mut h, &mut app, "###menu-tag-receipt-history", &context, &mut missing);
        shot(&mut h, &mut app, &dir, "fields", size, &mut missing);
        expect(&h, "win:history-values", &context, &mut missing);
        if !picked_from_tag(&app, "c-0002") {
            missing.push(format!("{context}: receipt did not open its own change"));
        }

        click(&mut h, &mut app, "##status-row>###saves", &context, &mut missing);
        shot(&mut h, &mut app, &dir, "saved-entries", size, &mut missing);
        expect(&h, "##history-save-name", &context, &mut missing);
        if !app.past.page.saves_open || app.past.page.picked.as_deref() != Some("change:reach-br/c-0002") {
            missing.push(format!("{context}: opening Saved entries changed the History comparison"));
        }
        app.changes_page.by = By::Agents;
        shot(&mut h, &mut app, &dir, "by-agents", size, &mut missing);
        expect(&h, "##changes-entry-c-0002", &context, &mut missing);
        if h.scene.find("##changes-entry-c-0001").is_ok() {
            missing.push(format!("{context}: the owner's change is listed with the agents'"));
        }

        // Open the older tag change from its own History pane.
        click(&mut h, &mut app, "###history-saved-close", &context, &mut missing);
        open_tag(&mut h, &mut app);
        click(&mut h, &mut app, "History###tag-below-3", &context, &mut missing);
        let older = "##tag-history-reach-br-c-0001";
        shot(&mut h, &mut app, &dir, "tag-history", size, &mut missing);
        // The probe also reports clipped items. Check the first entry
        // before scrolling, then wheel over the pane to reach the older one.
        if let Ok(([left, top, right, bottom], _)) = h.scene.find("win:###pane-tag-history") {
            let first = h.scene.find("##tag-history-reach-br-c-0002");
            if !first.is_ok_and(|(r, _)| r[1] >= top && r[3] <= bottom) {
                missing.push(format!("{context}: first History row is outside the pane"));
            }
            if !h.scene.find(older).is_ok_and(|(r, _)| r[3] <= bottom) {
                let at = format!("{},{}", (left + right) * 0.5, (top + bottom) * 0.5);
                if let Err(e) = h.step(&mut app, &Step::Move(at)).and_then(|()| h.step(&mut app, &Step::Wheel(-3.0))) {
                    missing.push(format!("{context}: scrolling the pane: {e}"));
                }
            }
        }
        click(&mut h, &mut app, older, &context, &mut missing);
        if !picked_from_tag(&app, "c-0001") {
            missing.push(format!("{context}: History did not open the older change"));
            app.open_change(PACKAGE, "c-0001");
            let _ = h.frames(&mut app, 4);
        }
        click(&mut h, &mut app, "##status-row>###saves", &context, &mut missing);
        let refusal = app.change_read(PACKAGE, "c-0002").ok().and_then(|c| {
            Some(format!("c-0002 (\"{}\") changed {} after c-0001: revert c-0002 first", c.name, c.rows.first()?.what()))
        });
        click(&mut h, &mut app, "##changes-undo-it", &context, &mut missing);
        shot(&mut h, &mut app, &dir, "refused", size, &mut missing);
        if refusal.is_none() || app.unseen_error() != refusal.as_deref() {
            missing.push(format!("{context}: undoing c-0001 did not say that c-0002 is in the way"));
        }

        open_saved_entry(&mut h, &mut app, PACKAGE, "c-0004");
        shot(&mut h, &mut app, &dir, "text-diff", size, &mut missing);
        expect(&h, "win:##changes-text", &context, &mut missing);
        open_saved_entry(&mut h, &mut app, PACKAGE, "c-0002");
        click(&mut h, &mut app, "##changes-undo-it", &context, &mut missing);
        shot(&mut h, &mut app, &dir, "reverted", size, &mut missing);
        if !app.change_list(PACKAGE).is_ok_and(|list| list.last().is_some_and(|c| c.reverts.as_deref() == Some("c-0002"))) {
            missing.push(format!("{context}: the revert did not append its change"));
        }
        if !app.changes_entry().is_some_and(|e| e.change.reverts.as_deref() == Some("c-0002")) {
            missing.push(format!("{context}: the change that undoes c-0002 did not open"));
        }

        app.open_package_saves("empty");
        shot(&mut h, &mut app, &dir, "empty", size, &mut missing);
        if app.changes_entry().is_some() {
            missing.push(format!("{context}: an empty package has a change to undo"));
        }
    }
    assert!(missing.is_empty(), "captures in {}; missing:\n{}", dir.display(), missing.join("\n"));
}
