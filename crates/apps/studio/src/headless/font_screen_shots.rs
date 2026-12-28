//! The Fonts page (docs/apps/studio/fonts.md) as pictures, over invented
//! fonts: the sheet, a character with the lines it is placed by, a line on
//! the game's screen, a search that finds nothing, and the page with no
//! fonts. One PNG each in `<temp>/studio-frame-shots/` (`fonts-*.png`).
use super::*;
use crate::app::App;
use crate::app::font_edit::Origin;
use crate::app::font_edit::tests::invented;
use crate::script::{Button, Step};
use dear_imgui_rs::Key;

fn shot(h: &mut Headless, app: &mut App, name: &str) {
    let dir = super::frame_shots::out_dir();
    let _ = std::fs::create_dir_all(&dir);
    h.screenshot(app, 4, &dir.join(format!("fonts-{name}.png"))).unwrap();
}

#[test]
fn the_fonts_page_in_each_of_its_states() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let t = crate::app::shell_tests::Temp::new("fonts-shots");
    let mut app = App::new();
    app.open_page("fonts").unwrap();
    shot(&mut h, &mut app, "none");
    for name in ["small", "title"] {
        std::fs::write(t.0.join(name), invented()).unwrap();
    }
    std::fs::write(t.0.join("font_table.txt"), b"title\r\nsmall\r\n").unwrap();
    app.font_edit.set_origin(Some(Origin::Folder(t.0.clone())));
    app.font_edit.pinned = true;
    shot(&mut h, &mut app, "sheet");
    let click = |h: &mut Headless, app: &mut App, part: &str| {
        h.step(app, &Step::Click(part.into(), Button::Left)).unwrap();
        h.frames(app, 3).unwrap();
    };
    // Painting is among what can be done with the character.
    click(&mut h, &mut app, "pane-fonts-about>###font-character-more");
    click(&mut h, &mut app, "###font-paint");
    assert!(h.scene.find("screen-fonts>###font-glyph").is_ok());
    shot(&mut h, &mut app, "glyph");
    click(&mut h, &mut app, "pane-fonts-line>##fonts-text");
    h.step(&mut app, &Step::Type("ABBA AB".into())).unwrap();
    click(&mut h, &mut app, "tools-fonts>###fonts-lens-2");
    shot(&mut h, &mut app, "screen");
    click(&mut h, &mut app, "tools-fonts>###fonts-lens-0");
    click(&mut h, &mut app, "tools-fonts>##fonts-find");
    h.step(&mut app, &Step::Type("zzz".into())).unwrap();
    h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
    shot(&mut h, &mut app, "no-match");
}
