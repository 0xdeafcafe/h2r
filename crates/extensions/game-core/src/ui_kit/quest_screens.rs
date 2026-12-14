//! The Quest apps' own screens (the app menu, the status cards, the game's
//! loading and error card) drawn through the game's own dialog path
//! (`dialog_view`, `render_overlay`) from the disc's tags, bitmaps and fonts,
//! so they are Halo 2's dialogs and not a copy of them
//! (docs/extensions/game/vr-menu-panel.md, "The app's own screens").
//!
//! The menu is Quick Options (`DialogBase::QuickOptions`, header layout 1,
//! `setting_lists` rows); a card is `error_dialog_large`
//! (`DialogBase::Large`). Both come out of the 640 by 480 canvas cropped to
//! their panel (604 by 410 and 604 by 314 units) over the disc's overlay
//! colour ([`DIM`]), at two pixels a unit. Nothing is kept: the caller owns
//! the pixels.

use anyhow::{Result, bail};
use tags::ui::Rect;
use ui_raster::Canvas;

use crate::ui_kit::dialog::{DialogBase, DialogSpec, dialog_view};
use crate::ui_kit::input::{Glyph, Prompt};
use crate::ui_kit::preview::{Disc, render_overlay};
use crate::ui_kit::spec::{PaneText, RowSpec, ScreenSpec};
use crate::ui_kit::view::{Backing, Opener};

/// The disc's overlay colour, the fill under every dialog
/// ([`crate::ui_kit::preview::SYNTHETIC_DIM`]).
pub const DIM: [u8; 4] = [0, 20, 44, 217];
/// Pixels to a unit of the game's screen.
pub const SCALE: usize = 2;
/// Quick Options' panel in units: 604 by 410.
pub const MENU_UNITS: [usize; 2] = [604, 410];
/// The large dialog's panel in units: 604 by 314.
pub const DIALOG_UNITS: [usize; 2] = [604, 314];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Quick Options: the title, a name line, a help line, rows, a legend.
    Menu,
    /// The large dialog: the title, a body, a status line, a legend.
    Dialog,
}

/// One row of the menu: its label, and its value when it has one.
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub label: String,
    pub value: Option<String>,
    /// Drawn at 40 % as the game draws what cannot be pressed.
    pub disabled: bool,
}

/// What a screen says. Text is as the app has it (the bitmap font's capitals
/// are folded to the words' own case here).
#[derive(Clone, Debug)]
pub struct Screen {
    pub kind: Kind,
    pub title: String,
    /// The dialog's body.
    pub body: String,
    /// The dialog's status line, under the body.
    pub status: String,
    /// The menu's white name line and pale help line.
    pub name: String,
    pub about: String,
    pub rows: Vec<Row>,
    pub focus: usize,
    /// The legend: a button (`A`, `B`, `X`, `Y`, `S` for Start) and its words.
    pub prompts: Vec<(char, String)>,
}

/// Capitals folded to words: the app writes everything in upper case for its
/// own font. Title case for a title or row, sentence case for text; the
/// product's own names stay as written.
pub fn fold(text: &str, title: bool) -> String {
    const KEEP: [&str; 9] = ["H2", "VR", "USB", "A", "B", "FPS", "MS", "MBPS", "CPU"];
    let mut out = String::with_capacity(text.len());
    let mut start = true;
    for (i, word) in text.split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let bare = word.trim_matches(|c: char| !c.is_alphanumeric());
        let upper = bare.chars().filter(|c| c.is_alphabetic()).all(char::is_uppercase)
            && bare.chars().any(char::is_alphabetic);
        if !upper || KEEP.contains(&bare) {
            out.push_str(word);
        } else if bare == "MAC" {
            out.push_str(&word.replace("MAC", "Mac"));
        } else {
            let lower = word.to_lowercase();
            if title || start {
                let mut c = lower.chars();
                out.extend(c.next().into_iter().flat_map(char::to_uppercase));
                out.push_str(c.as_str());
            } else {
                out.push_str(&lower);
            }
        }
        start = word.ends_with(['.', '!', '?', ':']);
    }
    out
}

fn glyph(c: char) -> Glyph {
    match c {
        'B' => Glyph::B,
        'X' => Glyph::X,
        'Y' => Glyph::Y,
        'S' => Glyph::Start,
        _ => Glyph::A,
    }
}

fn spec(s: &Screen) -> (ScreenSpec, DialogSpec) {
    let base = match s.kind {
        Kind::Menu => DialogBase::QuickOptions,
        Kind::Dialog => DialogBase::Large,
    };
    let mut sp = ScreenSpec::new("quest", &fold(&s.title, true));
    sp.style = base.style();
    sp.prompts = s
        .prompts
        .iter()
        .map(|(g, w)| Prompt::new(&[glyph(*g)], &fold(w, true)))
        .collect();
    sp.focus = s.focus;
    if s.kind == Kind::Menu {
        sp.rows = s
            .rows
            .iter()
            .map(|r| match &r.value {
                Some(v) => RowSpec::info(&fold(&r.label, true), &fold(v, true)),
                None => RowSpec::action(&fold(&r.label, true)),
            })
            .collect();
        for (id, block, text) in [
            ("quest.name", base.name_line(), &s.name),
            ("quest.about", base.about(), &s.about),
        ] {
            if let (Some(b), false) = (block, text.is_empty()) {
                sp.texts.push(PaneText {
                    id: id.into(),
                    rect: b.rect,
                    font: b.font,
                    colour: b.colour,
                    right: false,
                    text: fold(text, false),
                });
            }
        }
    }
    let mut d = DialogSpec::new(&fold(&s.body, false), Opener::MAIN_MENU);
    d.base = base;
    d.rows = sp.rows.clone();
    d.status = (!s.status.is_empty()).then(|| fold(&s.status, false));
    sp.dialog = Some(d.clone());
    (sp, d)
}

/// `over` on `under`, straight alpha, as `Canvas` blends.
fn over(under: [u8; 4], over: [u8; 4]) -> [u8; 4] {
    let (sa, da) = (u32::from(over[3]), u32::from(under[3]));
    let oa = sa * 255 + da * (255 - sa);
    if oa == 0 {
        return [0; 4];
    }
    let mut out = [0u8; 4];
    for i in 0..3 {
        out[i] = ((u32::from(over[i]) * sa * 255 + u32::from(under[i]) * da * (255 - sa)) / oa) as u8;
    }
    out[3] = (oa / 255) as u8;
    out
}

/// The screen as the game draws it: straight-alpha RGBA, `units[0] * SCALE`
/// by `units[1] * SCALE`, the dim under the panel's units and transparent
/// outside them. A disabled row is drawn at 40 %.
pub fn draw(disc: &Disc, s: &Screen) -> Result<(Vec<u8>, [usize; 2])> {
    let units = match s.kind {
        Kind::Menu => MENU_UNITS,
        Kind::Dialog => DIALOG_UNITS,
    };
    let base = match s.kind {
        Kind::Menu => DialogBase::QuickOptions,
        Kind::Dialog => DialogBase::Large,
    };
    let (sp, d) = spec(s);
    let g = disc.dialog_geometry_for(base)?;
    let mut v = dialog_view(&sp, &d, &g, disc, "quest");
    // The dim is drawn here, over the panel's rectangle only, not over the
    // whole screen: a panel in the world has no screen to dim.
    v.backing = Backing::None;
    let mut canvas: Canvas = render_overlay(&v, disc);
    let (cw, ch) = (canvas.width as usize, canvas.height as usize);
    // The panel in canvas pixels: x from -273, y from the top (205 or 153).
    let top = match s.kind {
        Kind::Menu => 205,
        Kind::Dialog => 153,
    };
    let (x0, y0) = ((cw as i32 / 2 - 273) as usize, (ch as i32 / 2 - top) as usize);
    // The panel is [-273, 331] wide and the screen ends at 320: its right 11
    // units are off the canvas in the game too, so there is no art there, and
    // they are the dim alone. Its height must be on the canvas.
    if y0 + units[1] > ch || x0 >= cw {
        bail!("the panel's rows are off the canvas ({cw}x{ch}, panel at {x0},{y0})");
    }
    if s.kind == Kind::Menu {
        // Row i's bar starts 4 units over its item: from y 87 down, 26 a row.
        for (i, r) in s.rows.iter().enumerate().filter(|(_, r)| r.disabled) {
            let band = (ch as i32 / 2 - 87 + 26 * i as i32 - 4) as usize;
            for y in band..(band + 26).min(ch) {
                for x in 0..cw {
                    let p = &mut canvas.rgba[(y * cw + x) * 4 + 3];
                    *p = (u32::from(*p) * 40 / 255) as u8;
                }
            }
        }
    }
    // Crop, dim, and scale by bilinear taps to SCALE pixels a unit.
    let mut crop = Vec::with_capacity(units[0] * units[1]);
    for y in 0..units[1] {
        for x in 0..units[0] {
            let px = if x0 + x < cw {
                let i = ((y0 + y) * cw + x0 + x) * 4;
                [canvas.rgba[i], canvas.rgba[i + 1], canvas.rgba[i + 2], canvas.rgba[i + 3]]
            } else {
                [0; 4]
            };
            crop.push(over(DIM, px));
        }
    }
    let (w, h) = (units[0] * SCALE, units[1] * SCALE);
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            // the centre of the output pixel in crop units, minus half a unit
            let fx = ((x as f32 + 0.5) / SCALE as f32 - 0.5).clamp(0.0, units[0] as f32 - 1.0);
            let fy = ((y as f32 + 0.5) / SCALE as f32 - 0.5).clamp(0.0, units[1] as f32 - 1.0);
            let (ix, iy) = (fx as usize, fy as usize);
            let (tx, ty) = (fx - ix as f32, fy - iy as f32);
            let (jx, jy) = ((ix + 1).min(units[0] - 1), (iy + 1).min(units[1] - 1));
            for c in 0..4 {
                let at = |px: usize, py: usize| f32::from(crop[py * units[0] + px][c]);
                let top = at(ix, iy) * (1.0 - tx) + at(jx, iy) * tx;
                let bottom = at(ix, jy) * (1.0 - tx) + at(jx, jy) * tx;
                out[(y * w + x) * 4 + c] = (top * (1.0 - ty) + bottom * ty).round() as u8;
            }
        }
    }
    Ok((out, [w, h]))
}

/// The panel's rectangle of a screen kind in game units, y up from the
/// centre: where [`draw`]'s dim goes.
pub fn panel(kind: Kind) -> Rect {
    match kind {
        Kind::Menu => Rect { top: 205, left: -273, bottom: -205, right: 331 },
        Kind::Dialog => Rect { top: 153, left: -273, bottom: -161, right: 331 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn capitals_fold_to_the_words_own_case() {
        assert_eq!(fold("RESUME GAME", true), "Resume Game");
        assert_eq!(fold("CHECK H2 IS OPEN ON YOUR MAC.", false), "Check H2 is open on your Mac.");
        assert_eq!(fold("PRESS A TO ASK FOR VR", false), "Press A to ask for VR");
        assert_eq!(fold("Missing disc.", false), "Missing disc.");
    }

    fn screens() -> Vec<(&'static str, Screen)> {
        let row = |l: &str, v: Option<&str>, d: bool| Row {
            label: l.into(),
            value: v.map(String::from),
            disabled: d,
        };
        let menu = |offline: bool, focus: usize| Screen {
            kind: Kind::Menu,
            title: "H2 QUEST".into(),
            body: String::new(),
            status: String::new(),
            name: if offline { "H2 OFFLINE" } else { "H2 CONNECTED" }.into(),
            about: if offline { "GAME CONTROLS ARE OFF WITHOUT H2." } else { "THE GAME IS PAUSED." }.into(),
            rows: vec![
                row("RESUME GAME", None, offline),
                row("RECENTER", None, false),
                row(if offline { "ASK TO SWITCH TO VR" } else { "RECONNECT" }, None, false),
                row("STATS", Some("ON"), false),
                row("QUALITY", Some("AUTO"), offline),
                row("GAME MENU", None, offline),
                row("BACK TO FLAT SCREEN", None, offline),
                row("QUIT APP", None, false),
            ],
            focus,
            prompts: vec![('A', "SELECT".into()), ('B', "BACK".into())],
        };
        let card = |title: &str, body: &str, status: &str, prompts: Vec<(char, String)>| Screen {
            kind: Kind::Dialog,
            title: title.into(),
            body: body.into(),
            status: status.into(),
            name: String::new(),
            about: String::new(),
            rows: Vec::new(),
            focus: 0,
            prompts,
        };
        let a = |w: &str| vec![('A', w.to_string()), ('S', "OPTIONS".to_string())];
        vec![
            ("menu", menu(false, 3)),
            ("menu-offline", menu(true, 2)),
            ("card-first-launch", card("PLAY FROM YOUR MAC", "1. OPEN H2 ON YOUR MAC. 2. CONNECT QUEST BY USB.", "", a("ASK FOR VR"))),
            ("card-received", card("H2 RECEIVED YOUR REQUEST", "ON YOUR MAC, CHOOSE SWITCH TO VR IF H2 ASKS. CHECK VR HEADSET IN DISPLAY SETTINGS IF IT DOESN'T.", "WAITING FOR VIDEO...", vec![('S', "OPTIONS".into())])),
            ("card-unreachable", card("CANNOT REACH H2", "CHECK H2 IS OPEN ON YOUR MAC. ALLOW USB DEBUGGING IF ASKED.", "TRY AGAIN IN 12 S", vec![('S', "OPTIONS".into())])),
            ("card-stalled", card("NO NEW PICTURE", "CHECK H2 ON YOUR MAC. IF A LEVEL IS LOADING, WAIT.", "WAITING FOR VIDEO FOR 12 S", vec![('S', "OPTIONS".into())])),
            ("game-loading", card("LOADING GAME", "PLAYING FROM LOCAL STORAGE. NO COMPUTER OR STREAM NEEDED.", "", vec![('S', "START".into())])),
            ("game-error", card("CANNOT START GAME", "Game files missing. Run push-game.sh and press A.", "", vec![('A', "RETRY".into()), ('B', "QUIT".into())])),
        ]
    }

    /// The screens drawn from the owner's disc, to the folder named by
    /// `H2_QUEST_UI_OUT` (the PNGs are never committed). Skipped without the
    /// disc at `disc/halo2.iso` in the checkout or the one `H2_DISC` names.
    #[test]
    fn the_screens_draw_from_the_disc() {
        let iso = std::env::var_os("H2_DISC")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"));
        if !iso.is_file() {
            eprintln!("skipped: no disc at {}", iso.display());
            return;
        }
        let disc = Disc::open(&iso).expect("the disc opens");
        let out = std::env::var_os("H2_QUEST_UI_OUT").map(std::path::PathBuf::from);
        let mut failures = Vec::new();
        for (name, s) in screens() {
            let (rgba, [w, h]) = match draw(&disc, &s) {
                Ok(v) => v,
                Err(e) => {
                    failures.push(format!("{name}: {e:#}"));
                    continue;
                }
            };
            // Every screen it can draw is written before anything is asserted.
            if let Some(dir) = &out {
                std::fs::create_dir_all(dir).unwrap();
                // composite over a flat grey world so the translucency shows
                let mut flat = Vec::with_capacity(rgba.len());
                for p in rgba.chunks_exact(4) {
                    let a = u32::from(p[3]);
                    for c in 0..3 {
                        flat.push(((u32::from(p[c]) * a + 90 * (255 - a)) / 255) as u8);
                    }
                    flat.push(255);
                }
                let mut f = std::fs::File::create(dir.join(format!("{name}.png"))).unwrap();
                crate::png_out::encode_png(&mut f, &flat, w as u32, h as u32).unwrap();
            }
            // the dim fills the panel
            let mid = (h / 2 * w + w / 2) * 4;
            if rgba[mid + 3] < 200 {
                failures.push(format!("{name}: the panel is not dimmed"));
            }
            // and the game's blues are on it: some pixel is clearly bluer than the dim
            if !rgba.chunks_exact(4).any(|p| p[3] > 200 && p[1] > 120 && p[2] > 150) {
                failures.push(format!("{name}: no text or art drawn"));
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }
}
