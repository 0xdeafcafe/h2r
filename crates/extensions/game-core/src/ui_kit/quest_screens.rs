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
use crate::ui_kit::view::{Backing, Kind as WidgetKind, Opener};

/// The disc's overlay colour, the fill under every dialog
/// ([`crate::ui_kit::preview::SYNTHETIC_DIM`]).
pub const DIM: [u8; 4] = [0, 20, 44, 217];
/// `pale_blue` (0.388, 0.580, 0.757): the colour of Quick Options' help line
/// and of a unit that is there but quiet.
pub const PALE: [u8; 3] = [99, 148, 193];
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
    /// Cannot be used now: the bar is an unlit row's, the label and value are
    /// in pale blue, the dimmer text colour of the dialog's help lines
    /// (`content/ui/design.yaml` `pale_blue`, [`PALE`]).
    pub disabled: bool,
}

/// What a screen says, in the words' own case as the app writes them. The
/// app keeps the selection off a row that cannot be used.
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
    let mut sp = ScreenSpec::new("quest", &&s.title);
    sp.style = base.style();
    sp.prompts = s
        .prompts
        .iter()
        .map(|(g, w)| Prompt::new(&[glyph(*g)], w))
        .collect();
    // A focus past the rows is none lit; the kit always lights one, so the
    // first is drawn lit and then given its neighbour's unlit alphas (`draw`).
    sp.focus = if s.focus < s.rows.len() { s.focus } else { 0 };
    if s.kind == Kind::Menu {
        sp.rows = s
            .rows
            .iter()
            .map(|r| match &r.value {
                Some(v) => RowSpec::info(&r.label, v),
                None => RowSpec::action(&r.label),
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
                    text: text.clone(),
                });
            }
        }
    }
    let mut d = DialogSpec::new(&s.body, Opener::MAIN_MENU);
    d.base = base;
    d.rows = sp.rows.clone();
    d.status = (!s.status.is_empty()).then(|| s.status.clone());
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
/// outside them. 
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
    if s.kind == Kind::Menu && s.focus >= s.rows.len() && s.rows.len() > 1 {
        let unlit: Vec<(String, u8)> = v
            .widgets
            .iter()
            .filter_map(|w| Some((w.id.strip_prefix("row.1.")?.to_string(), w.alpha)))
            .collect();
        for w in v.widgets.iter_mut() {
            if let Some(rest) = w.id.strip_prefix("row.0.")
                && let Some((_, a)) = unlit.iter().find(|(id, _)| id == rest)
            {
                w.alpha = *a;
            }
        }
        v.focus = None;
    }
    // A row that cannot be used keeps its bar; its label and value take the
    // help-text blue in place of white (the unfocused alpha stays).
    for (i, r) in s.rows.iter().enumerate().filter(|(_, r)| r.disabled) {
        for w in v.widgets.iter_mut() {
            let mine = w.id == format!("row.{i}.label") || w.id == format!("row.{i}.value");
            if let (true, WidgetKind::Text { colour, .. }) = (mine, &mut w.kind) {
                *colour = PALE;
            }
        }
    }
    // The dim is drawn here, over the panel's rectangle only, not over the
    // whole screen: a panel in the world has no screen to dim.
    v.backing = Backing::None;
    let canvas: Canvas = render_overlay(&v, disc);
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

    fn disc() -> Option<Disc> {
        let iso = std::env::var_os("H2_DISC")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"));
        if !iso.is_file() {
            eprintln!("skipped: no disc at {}", iso.display());
            return None;
        }
        Some(Disc::open(&iso).expect("the disc opens"))
    }

    /// Row 0's bar in the panel's units from its top: the list is anchored at
    /// y 87 and the bar (`hilite`, 26 high) at (-12, -4) from it, so it spans
    /// y 83 to 109 and the panel starts at y 205: 205 - 109 = 96. Row i is
    /// 26 units lower.
    const BAR0: usize = 205 - (87 + 22);

    fn row(l: &str, v: Option<&str>) -> Row {
        Row { label: l.into(), value: v.map(String::from), disabled: false }
    }

    /// The app menu as `ui_draw.c` lays it out, online or offline, with row
    /// `focus` lit (or none).
    fn menu(offline: bool, focus: usize) -> Screen {
        Screen {
            kind: Kind::Menu,
            title: "H2 Quest".into(),
            body: String::new(),
            status: String::new(),
            name: if offline { "H2 offline" } else { "H2 connected" }.into(),
            about: if offline { "Game controls are off without H2." } else { "The game is paused." }.into(),
            rows: [
                row("Resume game", None),
                row("Recenter", None),
                row(if offline { "Ask to switch to VR" } else { "Reconnect" }, None),
                row("Stats", Some("On")),
                row("Quality", Some("Auto")),
                row("Game menu", None),
                row("Back to flat screen", None),
                row("Quit app", None),
            ]
            .into_iter()
            .enumerate()
            // offline, as `ui_row_enabled` (ui_state.h) has it: only Recenter (1), Reconnect (2), Stats (3) and Quit (7) can be used
            .map(|(i, r)| Row { disabled: offline && matches!(i, 0 | 4 | 5 | 6), ..r })
            .collect(),
            focus,
            prompts: vec![('A', "Select".into()), ('B', "Back".into())],
        }
    }

    fn card(title: &str, body: &str, status: &str, prompts: &[(char, &str)]) -> Screen {
        Screen {
            kind: Kind::Dialog,
            title: title.into(),
            body: body.into(),
            status: status.into(),
            name: String::new(),
            about: String::new(),
            rows: Vec::new(),
            focus: 0,
            prompts: prompts.iter().map(|(g, w)| (*g, w.to_string())).collect(),
        }
    }

    fn screens() -> Vec<(&'static str, Screen)> {
        let options = ('S', "Options");
        vec![
            ("menu", menu(false, 3)),
            ("menu-offline", menu(true, 2)),
            ("card-first-launch", card("Play from your Mac", "1. Open H2 on your Mac.\n2. Connect Quest by USB.", "Cannot reach the video port", &[('A', "Ask for VR"), options])),
            ("card-received", card("H2 received your request", "On your Mac, choose Switch to VR if H2 asks.\nCheck VR headset in Display Settings if it doesn't.", "Waiting for video...", &[options])),
            ("card-unreachable", card("Cannot reach H2", "Check H2 is open on your Mac.\nAllow USB debugging if asked.", "Try again in 12 s", &[options])),
            ("card-stalled", card("No new picture", "Check H2 on your Mac.\nIf a level is loading, wait.", "Waiting for video for 12 s", &[options])),
            ("game-loading", card("Loading game", "Playing from local storage.\nNo computer or stream needed.", "", &[('S', "Start"), ('S', "Hold to recenter")])),
            ("game-error", card("Cannot start game", "Game files missing. Run just quest-run on your Mac, then press A.", "", &[('A', "Retry"), ('B', "Quit")])),
        ]
    }

    fn px(buf: &[u8], w: usize, x: usize, y: usize) -> [u8; 4] {
        let i = (y * w + x) * 4;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    }

    /// A row that cannot be used keeps an unlit row's bar and has only its
    /// label and value dimmed; nothing else moves between the online and the
    /// offline menu.
    #[test]
    fn a_row_that_cannot_be_used_has_only_its_text_dimmed() {
        let Some(disc) = disc() else { return };
        let (on, [w, h]) = draw(&disc, &menu(false, 3)).unwrap();
        let (off, [w2, h2]) = draw(&disc, &menu(true, 3)).unwrap();
        assert_eq!([w, h], [w2, h2]);
        assert_eq!([w, h], [MENU_UNITS[0] * SCALE, MENU_UNITS[1] * SCALE]);
        // the frame: a ring 6 units wide round the panel is the same in both
        let ring = 6 * SCALE;
        for y in 0..h {
            for x in 0..w {
                if x < ring || y < ring || x >= w - ring || y >= h - ring {
                    assert_eq!(px(&on, w, x, y), px(&off, w, x, y), "frame at {x},{y}");
                }
            }
        }
        // the rows stay where they are: row i's bar is 26 units from row i-1's
        // (the bar's left edge, a column of pixels left of the label)
        let bar = |buf: &[u8], i: usize, y: usize| px(buf, w, 20, (BAR0 + 26 * i) * SCALE + y);
        for y in 0..(22 * SCALE) {
            // the offline menu's disabled Resume row (0) against its enabled,
            // unlit Recenter (1): the same bar
            assert_eq!(bar(&off, 0, y), bar(&off, 1, y), "bar row {y}");
            assert_eq!(bar(&on, 0, y), bar(&off, 0, y), "online and offline bars row {y}");
        }
        // dimming the label only: the same menu with every row enabled differs
        // in a disabled row's label and value, and nowhere else
        let mut enabled = menu(true, 3);
        for r in &mut enabled.rows {
            r.disabled = false;
        }
        let (all, _) = draw(&disc, &enabled).unwrap();
        let disabled = [0usize, 4, 5, 6];
        for i in 0..8 {
            let top = (BAR0 + 26 * i) * SCALE;
            let differs = (top..top + 26 * SCALE)
                .any(|y| (0..w).any(|x| px(&off, w, x, y) != px(&all, w, x, y)));
            assert_eq!(differs, disabled.contains(&i), "row {i}: only a disabled row's text changes");
            // never in the bar's own columns: x under 40 px is bar and frame, not text
            for y in top..top + 26 * SCALE {
                for x in 0..40 {
                    assert_eq!(px(&off, w, x, y), px(&all, w, x, y), "row {i} bar at {x},{y}");
                }
            }
        }
        // and nothing outside the rows moves: above the first row and below the last
        for y in (0..(BAR0 * SCALE)).chain((BAR0 + 26 * 8) * SCALE..h) {
            for x in 0..w {
                assert_eq!(px(&off, w, x, y), px(&all, w, x, y), "outside the rows at {x},{y}");
            }
        }
        // no row is lit when none is focused
        let (none, _) = draw(&disc, &menu(true, usize::MAX)).unwrap(); // focus past the rows: none lit
        for i in 0..8 {
            assert_eq!(bar(&none, i, 2), bar(&none, 0, 2), "an unlit bar, row {i}");
        }
    }

    /// The screens drawn from the owner's disc, to the folder named by
    /// `H2_QUEST_UI_OUT` (the PNGs are never committed). Skipped without the
    /// disc at `disc/halo2.iso` in the checkout or the one `H2_DISC` names.
    #[test]
    fn the_screens_draw_from_the_disc() {
        let Some(disc) = disc() else { return };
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
