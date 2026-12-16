//! Package History, the tag's receipt and its aside, over an invented map.
//! Each state writes one PNG under `<temp>/studio-frame-shots/history-tab/`
//! at 1440x900 and 1100x760 before the test reports missing UI.
use super::*;

use ::workspace::journal;
use content::package::{Kind, Maps};
use crate::app::edit_target::TagsOf;
use crate::app::graph::{Address, tests::Temp};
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

fn open_history(h: &mut Headless, app: &mut App, package: &str, change: &str) {
    let address = Address::Other { kind: "pkg".into(), rest: package.into() };
    app.hop_to(address, &format!("change/{change}"));
    let _ = h.frames(app, 4);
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
    crate::ui::changes_page::reset();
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
    open_history(h, app, PACKAGE, "c-0002");
}

#[test]
fn the_package_history_tab_and_tag_links_at_two_windows() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = super::frame_shots::out_dir().join("history-tab");
    std::fs::create_dir_all(&dir).unwrap();
    let mut missing = Vec::new();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else { continue };
        let context = format!("{}x{}", size[0], size[1]);
        let fixture = Temp::new(&format!("history-shot-{}", size[0]));
        let mut app = with_changes(&mut h, &fixture.path("."), &context, &mut missing);

        shot(&mut h, &mut app, &dir, "receipt", size, &mut missing);
        for id in ["###tag-receipt-rename", "###tag-receipt-move", "###tag-receipt-history"] {
            expect(&h, id, &context, &mut missing);
        }
        click(&mut h, &mut app, "###tag-receipt-move", &context, &mut missing);
        shot(&mut h, &mut app, &dir, "move", size, &mut missing);
        expect(&h, "###move-go", &context, &mut missing);
        click(&mut h, &mut app, "Cancel##move-cancel", &context, &mut missing);
        click(&mut h, &mut app, "###tag-receipt-history", &context, &mut missing);
        shot(&mut h, &mut app, &dir, "fields", size, &mut missing);
        if app.frame.chain.current().map(|l| l.lens.as_str()) != Some("change/c-0002") {
            missing.push(format!("{context}: receipt did not open its own change"));
        }

        click(&mut h, &mut app, "###history-rename", &context, &mut missing);
        shot(&mut h, &mut app, &dir, "rename", size, &mut missing);
        expect(&h, "##history-change-name", &context, &mut missing);
        click(&mut h, &mut app, "###history-rename-cancel", &context, &mut missing);
        click(&mut h, &mut app, "###history-show-1", &context, &mut missing);
        shot(&mut h, &mut app, &dir, "by-agents", size, &mut missing);
        if h.scene.find("##history-c-0001").is_ok() {
            missing.push(format!("{context}: the owner change is visible with by agents selected"));
        }

        // Open the older tag change from its own aside. On the smaller
        // page the aside is under Preview.
        open_tag(&mut h, &mut app);
        if h.scene.find("tag-drawer-preview").is_ok() {
            click(&mut h, &mut app, "tag-drawer-preview", &context, &mut missing);
        }
        let older = "##tag-history-reach-br-c-0001";
        if h.scene.find(older).is_err() {
            let fold = if h.scene.find("tag-history").is_ok() { "tag-history" } else { "History" };
            click(&mut h, &mut app, fold, &context, &mut missing);
        }
        shot(&mut h, &mut app, &dir, "tag-aside", size, &mut missing);
        // The probe also reports clipped items. Check the first entry
        // before scrolling, then wheel over the aside to reach the older one.
        let panes = &app.tag_views.live.drawn;
        if let Some([left, top, right, bottom]) = panes.aside.or(panes.drawer) {
            let first = h.scene.find("##tag-history-reach-br-c-0002");
            if !first.is_ok_and(|(r, _)| r[1] >= top && r[3] <= bottom) {
                missing.push(format!("{context}: first History row is outside the aside"));
            }
            if !h.scene.find(older).is_ok_and(|(r, _)| r[3] <= bottom) {
                let at = format!("{},{}", (left + right) * 0.5, (top + bottom) * 0.5);
                if let Err(e) = h.step(&mut app, &Step::Move(at)).and_then(|()| h.step(&mut app, &Step::Wheel(-3.0))) {
                    missing.push(format!("{context}: scrolling the tag aside: {e}"));
                }
            }
        }
        click(&mut h, &mut app, older, &context, &mut missing);
        if app.frame.chain.current().map(|l| l.lens.as_str()) != Some("change/c-0001") {
            missing.push(format!("{context}: tag aside did not open the older change"));
            open_history(&mut h, &mut app, PACKAGE, "c-0001");
        }
        let refusal = app.change_read(PACKAGE, "c-0002").ok().and_then(|c| {
            Some(format!("c-0002 (\"{}\") changed {} after c-0001: revert c-0002 first", c.name, c.rows.first()?.what()))
        });
        click(&mut h, &mut app, "###history-revert", &context, &mut missing);
        shot(&mut h, &mut app, &dir, "refused", size, &mut missing);
        if !refusal.as_ref().is_some_and(|why| h.controls.iter().any(|c| c.label == *why)) {
            missing.push(format!("{context}: full revert refusal is missing"));
        }

        open_history(&mut h, &mut app, PACKAGE, "c-0004");
        shot(&mut h, &mut app, &dir, "text-diff", size, &mut missing);
        if !h.controls.iter().any(|c| c.label == "Saved rules/slayer.rules") {
            missing.push(format!("{context}: the text change's detail is missing"));
        }
        open_history(&mut h, &mut app, PACKAGE, "c-0002");
        click(&mut h, &mut app, "###history-revert", &context, &mut missing);
        shot(&mut h, &mut app, &dir, "reverted", size, &mut missing);
        if !app.change_list(PACKAGE).is_ok_and(|list| list.last().is_some_and(|c| c.reverts.as_deref() == Some("c-0002"))) {
            missing.push(format!("{context}: the revert did not append its change"));
        }
        if !h.controls.iter().any(|c| c.label.starts_with("Reverted \"")) {
            missing.push(format!("{context}: the revert did not open its new detail"));
        }

        open_history(&mut h, &mut app, "empty", "c-0001");
        shot(&mut h, &mut app, &dir, "empty", size, &mut missing);
        if h.scene.find("###history-revert").is_ok() {
            missing.push(format!("{context}: an empty package draws a Revert action"));
        }
        crate::ui::changes_page::reset();
    }
    assert!(missing.is_empty(), "captures in {}; missing:\n{}", dir.display(), missing.join("\n"));
}
